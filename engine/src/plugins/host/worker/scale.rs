//! Verify the editor's physical client, independently of the wrapper viewport.
use super::transport::HANDOFF;
use std::time::Instant;
use velto_protocol::editor_surface::ScaleStatus;

type Size = (i32, i32);

#[derive(Clone, Copy, Debug)]
struct Reference {
    size: Size,
    dpi: u32,
    zoom: f32,
}

impl Reference {
    fn ratio(self, dpi: u32, zoom: f32) -> f64 {
        let factor = |dpi, zoom| f64::from(dpi) * f64::from(zoom);
        let ratio = factor(dpi, zoom) / factor(self.dpi, self.zoom);
        if (ratio - 1.).abs() <= f64::from(f32::EPSILON) {
            1.
        } else {
            ratio
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Negotiation {
    pub dpi: u32,
    pub zoom: f32,
    response: ScaleStatus,
    reference: Reference,
    before: Size,
    pending: Option<Instant>,
}

impl Negotiation {
    /// The frame starts at its own monitor's DPI and 100% zoom. Once embedded,
    /// the verified desktop supplies the DPI even if the frame never moves.
    pub fn update(
        previous: Option<Self>,
        dpi: u32,
        zoom: f32,
        measure: impl FnOnce() -> (u32, Option<Size>),
        apply: impl FnOnce(u32, f32) -> ScaleStatus,
    ) -> Self {
        if let Some(mut p) = previous.filter(|p| p.dpi == dpi && p.zoom == zoom) {
            // A CLAP request_resize or VST3 resizeView can arrive on a later
            // pump. Never call the plug-in again or attribute a much later
            // independent resize to an ignored scale request.
            if let Some(start) = p.pending {
                if start.elapsed() >= HANDOFF {
                    p.response = ScaleStatus::Unsupported;
                    p.pending = None;
                } else if measure()
                    .1
                    .is_some_and(|size| p.status(size) == ScaleStatus::Applied)
                {
                    p.pending = None;
                }
            }
            return p;
        }

        let (frame_dpi, size) = measure();
        let before = size.unwrap_or_default();
        let mut reference = Reference {
            size: before,
            dpi: frame_dpi,
            zoom: 1.,
        };
        let mut refused = false;
        if let Some(p) = previous {
            if p.status(before) == ScaleStatus::Applied {
                reference.dpi = p.dpi;
                reference.zoom = p.zoom;
            } else {
                // A rejected percentage never becomes the next size baseline.
                reference = p.reference;
                refused = true;
            }
        }
        let mut response = apply(dpi, zoom);
        let changed = reference.ratio(dpi, zoom) != 1.;
        if response == ScaleStatus::Applied {
            if reference.dpi == 0
                || reference.size.0 <= 0
                || reference.size.1 <= 0
                || size.is_none()
            {
                response = ScaleStatus::Error;
            } else if refused && (!changed || zoom == reference.zoom) {
                // Returning to the original zoom (even on another display)
                // cannot prove that a previously ignored zoom now works.
                response = ScaleStatus::Unsupported;
            }
        }
        Self {
            dpi,
            zoom,
            response,
            reference,
            before,
            pending: (response == ScaleStatus::Applied && changed).then(Instant::now),
        }
    }

    /// Query with the very same live client reported in EditorMetrics. At the
    /// native scale we can check the real callback and size without sending a
    /// speculative resize. A different content factor must also change pixels.
    pub fn status(self, size: Size) -> ScaleStatus {
        if self.response != ScaleStatus::Applied {
            return self.response;
        }
        if self.pending.is_some_and(|start| start.elapsed() >= HANDOFF) {
            return ScaleStatus::Unsupported;
        }
        let base = self.reference;
        let ratio = base.ratio(self.dpi, self.zoom);
        // Both the original and the scaled extent can be rounded to whole
        // pixels. Check both axes so an arbitrary resize cannot confirm zoom.
        let agrees = |old: i32, new: i32| {
            let expected = f64::from(old) * ratio;
            new > 0 && (f64::from(new) - expected).abs() <= ratio.max(1.)
        };
        if ratio != 1. && (size == self.before || size == base.size)
            || !agrees(base.size.0, size.0)
            || !agrees(base.size.1, size.1)
        {
            ScaleStatus::Unsupported
        } else {
            ScaleStatus::Applied
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ScaleStatus::*;

    const NATIVE: Size = (800, 600);

    fn request(previous: Option<Negotiation>, before: Size, dpi: u32, zoom: f32) -> Negotiation {
        Negotiation::update(previous, dpi, zoom, || (96, Some(before)), |_, _| Applied)
    }

    #[test]
    fn scale_negotiation_requires_a_real_acknowledgement_even_at_native_zoom() {
        for response in [Unrequested, Unsupported, Error] {
            for zoom in [1., 1.25] {
                let n = Negotiation::update(None, 96, zoom, || (96, Some(NATIVE)), |_, _| response);
                // A resize alone, even to the exact target, cannot enable zoom.
                assert_eq!(n.status(NATIVE), response);
                assert_eq!(n.status((1000, 750)), response);
                let cached = Negotiation::update(Some(n), 96, zoom, || panic!(), |_, _| panic!());
                assert_eq!(cached.status(NATIVE), response);
            }
        }
        for measurement in [(0, Some(NATIVE)), (96, None)] {
            let n = Negotiation::update(None, 96, 1., || measurement, |_, _| Applied);
            assert_eq!(n.status(NATIVE), Error);
        }
        let n = request(None, NATIVE, 96, 1.);
        assert_eq!(n.status(NATIVE), Applied);
    }

    #[test]
    fn scale_negotiation_rejects_no_op_wrong_axis_and_wrong_factor() {
        let original = request(None, NATIVE, 96, 1.);
        let zoom = request(Some(original), NATIVE, 96, 1.25);
        for size in [NATIVE, (1000, 600), (800, 750), (960, 720), (600, 450)] {
            assert_eq!(zoom.status(size), Unsupported, "{size:?}");
        }
        let reset = request(Some(zoom), NATIVE, 96, 1.);
        assert_eq!(reset.status(NATIVE), Unsupported);
        let compensated = request(Some(zoom), NATIVE, 192, 0.5);
        assert_eq!(compensated.status(NATIVE), Unsupported);
        let clamped = request(Some(zoom), (960, 720), 96, 1.2);
        assert_eq!(clamped.status((960, 720)), Unsupported);
        let moved = request(Some(reset), NATIVE, 144, 1.);
        assert_eq!(moved.status((1200, 900)), Unsupported);
        let retry = request(Some(moved), (1200, 900), 144, 0.75);
        assert_eq!(retry.status((900, 675)), Applied);
    }

    #[test]
    fn scale_negotiation_uses_frame_dpi_once_then_tracks_desktop_and_rounding() {
        let first = request(None, (801, 601), 144, 1.25);
        assert_eq!(first.status((1202, 902)), Unsupported); // DPI only.
        assert_eq!(first.status((1502, 1127)), Applied);
        let second = request(Some(first), (1502, 1127), 192, 0.75);
        assert_eq!(second.status((1502, 1127)), Unsupported);
        assert_eq!(second.status((1202, 902)), Applied);
        // The effective factor remains 1.5 across this monitor change.
        let third = request(Some(second), (1202, 902), 144, 1.);
        assert_eq!(third.status((1202, 902)), Applied);
        let reset = request(Some(third), (1202, 902), 96, 1.);
        assert_eq!(reset.status((1202, 902)), Unsupported);
        assert_eq!(reset.status((801, 601)), Applied);
    }

    #[test]
    fn scale_negotiation_accepts_late_measurements_without_resending_or_rebasing() {
        let zoom = request(None, NATIVE, 96, 1.25);
        let poll = |last, size| {
            Negotiation::update(Some(last), 96, 1.25, || (96, Some(size)), |_, _| panic!())
        };
        let waiting = poll(zoom, NATIVE);
        assert_eq!(waiting.status(NATIVE), Unsupported);
        assert_eq!(waiting.status((1000, 750)), Applied);
        let ready = poll(waiting, (1000, 750));
        assert!(ready.pending.is_none());
        assert_eq!(ready.status((1000, 750)), Applied);

        // An old callback must not satisfy a superseding request.
        let next = request(Some(waiting), NATIVE, 96, 0.75);
        assert_eq!(next.status((1000, 750)), Unsupported);
        assert_eq!(next.status((600, 450)), Applied);
        let mut expired = waiting;
        expired.pending = Some(Instant::now() - HANDOFF);
        assert_eq!(expired.status((1000, 750)), Unsupported);
        let failed = poll(expired, NATIVE);
        assert_eq!(failed.status((1000, 750)), Unsupported);
        assert!(failed.pending.is_none());
    }
}
