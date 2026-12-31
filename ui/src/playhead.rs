//! Interpolate the two most recent sync positions for painting only.
//! Never advance beyond the last engine observation, even if sync stalls.
use std::time::{Duration, Instant};
use velto_protocol::{Project, Status};

#[derive(Clone, Copy)]
struct Sample {
    at: Instant,
    seconds: f64,
    region: Option<(f64, f64)>,
}

#[derive(Default)]
pub(crate) struct Playhead {
    latest: Option<Sample>,
    // Start in project seconds, forward distance including any wrap, sync interval.
    segment: Option<(f64, f64, Duration)>,
}

impl Playhead {
    pub fn observe(&mut self, at: Instant, project: &Project, status: &Status) {
        self.segment = None;
        if !status.playing || !(0.0..=project.beats()).contains(&status.beat) {
            self.latest = None;
            return;
        }
        let region = status.looping.then(|| {
            let end = if status.loop_end == 0. {
                project.beats()
            } else {
                status.loop_end
            };
            (
                project.seconds_at(status.loop_start),
                project.seconds_at(end),
            )
        });
        let seconds = project.seconds_at(status.beat);
        let Some(prev) = self.latest.replace(Sample {
            at,
            seconds,
            region,
        }) else {
            return;
        };
        let elapsed = at.saturating_duration_since(prev.at);
        if region != prev.region || elapsed.is_zero() || elapsed > Duration::from_millis(120) {
            return;
        }
        let mut distance = seconds - prev.seconds;
        if let Some((start, end)) = region {
            // A short loop may have wrapped any number of times between samples.
            if end - start <= elapsed.as_secs_f64() || prev.seconds >= end || seconds >= end {
                return;
            }
            if distance < 0. && seconds >= start {
                distance += end - start;
            }
        }
        // Allow modest polling jitter, but snap on seeks, stalls and discontinuities.
        if distance > 0. && (distance - elapsed.as_secs_f64()).abs() <= 0.020 {
            self.segment = Some((prev.seconds, distance, elapsed));
        }
    }

    pub fn beat(&self, now: Instant, project: &Project) -> Option<f64> {
        let (from, distance, interval) = self.segment?;
        let latest = self.latest?;
        let age = now.checked_duration_since(latest.at)?;
        if age >= interval {
            return None;
        }
        let mut seconds = from + distance * age.div_duration_f64(interval);
        if let Some((start, limit)) = latest.region
            && seconds >= limit
        {
            seconds = start + (seconds - limit);
        }
        Some(project.beat_at_seconds(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::tests::document;
    use velto_protocol::time_map::Curve;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn check(actual: Option<f64>, expected: f64) {
        let beat = actual.expect("Expected an interpolated beat");
        assert!(
            (beat - expected).abs() < 1e-8,
            "Got {beat}, expected {expected}"
        );
    }

    #[test]
    fn seconds_follow_tempo_ramps_and_meter_changes_without_extrapolation() {
        let (doc, mut status) = document();
        let mut p = doc.project.unwrap();
        p.push_meter("meter".into(), 2, (7, 8)).unwrap();
        p.push_tempo("ramp".into(), 8., 220., Curve::Linear)
            .unwrap();
        let crossing = p.seconds_at(4.);
        let mut cursor = Playhead::default();
        let now = Instant::now();
        status.playing = true;
        status.beat = p.beat_at_seconds(crossing - 0.02);
        cursor.observe(now, &p, &status);
        assert!(cursor.beat(now, &p).is_none());
        status.beat = p.beat_at_seconds(crossing + 0.02);
        cursor.observe(now + ms(40), &p, &status);
        check(cursor.beat(now + ms(60), &p), 4.);
        check(
            cursor.beat(now + ms(70), &p),
            p.beat_at_seconds(crossing + 0.01),
        );
        assert!(cursor.beat(now + ms(80), &p).is_none());
        assert!(cursor.beat(now + ms(4000), &p).is_none());
    }

    #[test]
    fn wrap_follows_the_loop_interval_and_zero_end_follows_project_length() {
        let (doc, mut status) = document();
        let p = doc.project.unwrap();
        status.playing = true;
        status.looping = true;
        status.loop_start = 2.;
        let now = Instant::now();
        for end in [8., 0.] {
            let mut cursor = Playhead::default();
            status.loop_end = end;
            let limit = if end == 0. { p.beats() } else { end };
            status.beat = limit - 0.04;
            cursor.observe(now, &p, &status);
            status.beat = 2.04;
            cursor.observe(now + ms(40), &p, &status);
            check(cursor.beat(now + ms(50), &p), limit - 0.02);
            check(cursor.beat(now + ms(70), &p), 2.02);
            status.loop_start = 1.;
            status.beat = 2.12;
            cursor.observe(now + ms(80), &p, &status);
            assert!(cursor.beat(now + ms(90), &p).is_none());
            status.loop_start = 2.;
        }
    }

    #[test]
    fn jumps_pauses_and_delayed_snapshots_snap_to_engine_position() {
        let (doc, mut status) = document();
        let p = doc.project.unwrap();
        let mut cursor = Playhead::default();
        let now = Instant::now();
        for (at, beat, playing) in [
            (0, 1., true),
            (30, 6., true),
            (60, 2., true),
            (90, 2., true),
            (120, 2.06, false),
            (150, 2.12, true),
            (400, 2.62, true),
            (400, 2.64, true),
        ] {
            status.beat = beat;
            status.playing = playing;
            cursor.observe(now + ms(at), &p, &status);
            assert!(cursor.beat(now + ms(at + 5), &p).is_none());
        }
    }

    #[test]
    fn interpolated_line_uses_clip_offset_without_changing_the_edit_position() {
        use crate::{Canvas, actions::Hints, theme::Theme};
        use egui::{Context, Pos2, RawInput, Rect, Shape, vec2};

        let (doc, mut status) = document();
        let p = doc.project.as_ref().unwrap();
        let mut cursor = Playhead::default();
        let now = Instant::now();
        status.playing = true;
        status.beat = 5.;
        cursor.observe(now, p, &status);
        status.beat = 5.08;
        cursor.observe(now + ms(40), p, &status);
        let mut canvas = Canvas::default();
        canvas.display_beat = cursor.beat(now + ms(60), p);
        let mut theme = Theme::default();
        let hints = Hints::default();
        for piano in [false, true] {
            let mut expected = 0.;
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 330.))),
                ..Default::default()
            };
            let mut output = Context::default().run_ui(raw, |ui| {
                let r = ui.available_rect_before_wrap();
                let (header, fraction) = if piano {
                    (64., 1.04 / 4.)
                } else {
                    (r.width() * 0.19, 5.04 / 16.)
                };
                expected = r.left() + header + fraction * (r.width() - header - crate::zoom::BAR);
                let command = if piano {
                    canvas.piano(ui, &doc, &status, false, &mut theme, 0.25, &hints)
                } else {
                    canvas.arrangement(
                        ui, &doc, &status, false, &theme, 0.25, 60., &mut None, &hints,
                    )
                };
                assert!(command.is_none());
            });
            output.textures_delta.clear();
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                Shape::Path(path) if path.fill == theme.accent && path.points.len() == 5
                    && (path.points[3].x - expected).abs() < 0.001)));
        }
        assert_eq!(status.beat, 5.08);
        assert_eq!(doc.revision, 3);
    }
}
