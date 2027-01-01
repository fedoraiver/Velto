//! Prepare a placement from its immutable AU02 load. No project path, track
//! effects, live input or device handle crosses the handoff boundary.
use super::{Loaded, Pool, Samples, Stereo, decode::Layout, process::Automation};
use crate::{
    audio::export_format::FileSpec,
    model::{Clip, ExportFormat, Project, media::Source},
};
use std::{
    io::{BufWriter, Write},
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
};
use triple_buffer::Output;
use velto_protocol::separation::{Listen, Stem};

const MAX_FRAMES: usize = 128 * 1024 * 1024 / size_of::<Stereo>();
const MAX_TOTAL: usize = 512 * 1024 * 1024 / size_of::<Stereo>();
const TOO_LONG: &str = "Choose a shorter range for UVR6.";

pub(crate) struct Input {
    source: Arc<Loaded>,
    project: Project,
    clip: Clip,
    frames: Range<u64>,
    rate: u32,
}

impl Pool {
    pub(crate) fn separation_input(
        &self,
        project: &Project,
        clip: &Clip,
        local: Range<f64>,
        generation: u64,
        fingerprint: &str,
    ) -> Result<Input, String> {
        let region = clip.media.as_ref().ok_or("Choose a media clip.")?;
        if region.edits.ara.is_some() || region.edits.muted {
            return Err("Use an unmuted media clip without an ARA binding.".into());
        }
        let source = self
            .current
            .0
            .get(&region.source)
            .filter(|s| {
                generation == self.generation()
                    && fingerprint == s.fingerprint
                    && project.media.iter().any(|m| s.matches(m))
            })
            .ok_or("Prepare the current source and authorize the copy again.")?;
        let rate = source.native.sample_rate.ok_or("Missing sample rate.")?;
        let frame = |seconds: f64| (seconds * f64::from(rate)).round() as u64;
        let frames = frame(local.start)..frame(local.end);
        if frames.is_empty() || frames.end - frames.start > MAX_FRAMES as u64 {
            return Err(TOO_LONG.into());
        }
        Ok(Input {
            source: source.clone(),
            project: project.clone(),
            clip: clip.clone(),
            frames,
            rate,
        })
    }
}

fn wave(mut out: impl Write, rate: u32, samples: &[Stereo]) -> Result<(), String> {
    let spec = FileSpec::new(ExportFormat::Wav, 32, samples.len() as u64)?;
    spec.header(&mut out, rate)
        .and_then(|()| spec.write_block(&mut out, samples))
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())
}

impl Input {
    pub(crate) fn copy(self, out: impl Write, cancelled: &AtomicBool) -> Result<Original, String> {
        let mut reader = self.source.reader();
        let mut samples = vec![[0.; 2]; (self.frames.end - self.frames.start) as usize];
        Automation::new(&self.project)?.mix(
            &self.clip,
            self.clip.media.as_ref().unwrap(),
            Some(&mut reader),
            f64::from(self.rate),
            self.frames.start,
            &mut samples,
            &|| {
                if cancelled.load(Ordering::Acquire) {
                    return Err("UVR6 handoff cancelled.".into());
                }
                Ok(())
            },
        )?;
        wave(out, self.rate, &samples)?;
        Ok(Original {
            rate: self.rate,
            samples,
        })
    }
}

pub(crate) struct Original {
    rate: u32,
    samples: Vec<Stereo>,
}

impl Original {
    pub(crate) fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.rate)
    }
}

/// Only decoded audio reaches review. Drop all ancillary chunks, including
/// paths and tags, before publishing anything into the package.
pub(crate) struct ResultAudio {
    pub(crate) stem: Stem,
    pub(crate) loaded: Arc<Loaded>,
}

impl ResultAudio {
    pub(crate) fn read(
        stem: Stem,
        bytes: &[u8],
        seconds: f64,
        total: &mut usize,
    ) -> Result<Self, String> {
        if bytes.get(8..12) != Some(b"WAVE".as_slice()) {
            return Err("Choose WAV output in UVR6.".into());
        }
        let id = format!("import_{:032x}", rand::random::<u128>());
        let mut source = Source {
            path: format!("Media/{id}.wav"),
            id,
            duration_seconds: None,
            frames: None,
            sample_rate: None,
            line: 0,
        };
        let layout = Layout::parse(bytes, &source)?;
        let rate = layout.rate();
        // UVR can change the sample rate. Permit only endpoint rounding,
        // never a short preview, a padded mixture or a different selection.
        if (layout.frames as f64 - seconds * f64::from(rate)).abs() > 1. {
            return Err("UVR6 result duration does not match the authorized copy.".into());
        }
        *total = total.checked_add(layout.frames).ok_or(TOO_LONG)?;
        if layout.frames > MAX_FRAMES || *total > MAX_TOTAL {
            return Err(TOO_LONG.into());
        }
        let at = layout.start as usize;
        let mut samples = Vec::new();
        layout.decode(
            &bytes[at..at + layout.frames * layout.stride()],
            &mut samples,
        )?;
        source.frames = Some(layout.frames as u64);
        source.sample_rate = Some(rate);
        source.duration_seconds = Some(layout.frames as f64 / f64::from(rate));
        let mut digest = sha2::Sha256::default();
        wave(BufWriter::new(&mut digest), rate, &samples)?;
        use sha2::Digest;
        let loaded = Loaded::new(
            source,
            format!("{:x}", digest.finalize()),
            true,
            rate,
            2,
            layout.frames,
            Samples::Resident(samples),
        )?;
        Ok(Self { stem, loaded })
    }

    fn samples(&self) -> &[Stereo] {
        match &self.loaded.samples {
            Samples::Resident(samples) => samples,
            Samples::Paged { .. } => unreachable!("UVR6 auditions are resident"),
        }
    }

    pub(crate) fn package_bytes(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        wave(
            &mut bytes,
            self.loaded.native.sample_rate.unwrap(),
            self.samples(),
        )?;
        Ok(bytes)
    }
}

pub(crate) struct Review {
    pub(crate) original: Arc<Original>,
    pub(crate) results: Vec<ResultAudio>,
}

impl Review {
    pub(crate) fn stems(&self) -> Vec<Stem> {
        self.results.iter().map(|item| item.stem).collect()
    }

    fn mask(&self, listen: &Listen) -> Result<u8, String> {
        match listen {
            Listen::Original => Ok(1),
            Listen::Stems { stems } => {
                let available = self.stems();
                Stem::validate(&available, stems)?;
                let mut mask = 0;
                for (i, stem) in available.iter().enumerate() {
                    if stems.contains(stem) {
                        mask |= 2 << i;
                    }
                }
                Ok(mask)
            }
        }
    }
}

/// The callback reads immutable samples and publishes one time per block.
/// Changing the listen mask never resets the position or changes the transport.
#[derive(Default)]
pub(crate) struct Cursor {
    mask: AtomicU8,
    nanos: AtomicU64,
}

impl Cursor {
    pub(crate) fn playing(&self) -> bool {
        self.mask.load(Ordering::Acquire) != 0
    }

    pub(crate) fn seconds(&self) -> f64 {
        self.nanos.load(Ordering::Acquire) as f64 * 1e-9
    }

    pub(crate) fn pause(&self) {
        self.mask.store(0, Ordering::Release);
    }

    pub(crate) fn set(
        &self,
        review: &Review,
        listen: Option<&Listen>,
        seconds: Option<f64>,
    ) -> Result<(), String> {
        let duration = review.original.seconds();
        let mask = listen.map(|l| review.mask(l)).transpose()?.unwrap_or(0);
        if let Some(time) = seconds {
            if !(0. ..=duration).contains(&time) {
                return Err("Seek inside the UVR6 preview.".into());
            }
            self.nanos.store(nanos(time), Ordering::Release);
        } else if mask != 0 && self.nanos.load(Ordering::Acquire) >= nanos(duration) {
            self.nanos.store(0, Ordering::Release);
        }
        self.mask.store(mask, Ordering::Release);
        Ok(())
    }
}

fn nanos(seconds: f64) -> u64 {
    (seconds * 1e9).round() as u64
}

pub(crate) struct Audition {
    pub(crate) review: Arc<Review>,
    pub(crate) cursor: Arc<Cursor>,
}

fn sample(frames: &[Stereo], rate: u32, seconds: f64) -> Stereo {
    let index = seconds * f64::from(rate);
    let at = index as usize;
    let Some(&a) = frames.get(at) else {
        return [0.; 2];
    };
    let b = frames.get(at + 1).unwrap_or(&a);
    let amount = index.fract() as f32;
    std::array::from_fn(|ch| a[ch] * (1. - amount) + b[ch] * amount)
}

pub(crate) fn mix(
    receiver: &mut Output<Option<Audition>>,
    out: &mut [Stereo],
    rate: f64,
    playing: bool,
) {
    receiver.update();
    let Some(Audition { review, cursor }) = receiver.output_buffer_mut() else {
        return;
    };
    if playing {
        cursor.pause();
        return;
    }
    let mask = cursor.mask.load(Ordering::Acquire);
    if mask == 0 {
        return;
    }
    let start = cursor.nanos.load(Ordering::Acquire);
    let at = start as f64 * 1e-9;
    let original = &review.original;
    let duration = original.seconds();
    for (i, frame) in out.iter_mut().enumerate() {
        let time = at + i as f64 / rate;
        if time >= duration {
            break;
        }
        let mut sum = [0.; 2];
        if mask == 1 {
            sum = sample(&original.samples, original.rate, time);
        } else {
            for (index, result) in review.results.iter().enumerate() {
                if mask & (2 << index) != 0 {
                    let hz = result.loaded.native.sample_rate.unwrap();
                    let pair = sample(result.samples(), hz, time);
                    sum[0] += pair[0];
                    sum[1] += pair[1];
                }
            }
        }
        for (channel, level) in frame.iter_mut().zip(sum) {
            *channel = (*channel + level).clamp(-1., 1.);
        }
    }
    let end = (at + out.len() as f64 / rate).min(duration);
    if cursor
        .nanos
        .compare_exchange(start, nanos(end), Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
        && end >= duration
    {
        cursor.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separation_edited_clip_requires_the_current_source_before_copy() {
        let project = crate::format::parse(
            r#"velto 1 id edited
title "Metadata"
tempo 120
meter 4/4
bars 8
media take "inert.mock" frames 96000 48000
track a "Source"
  media_clip verse 1:1 take 0 2 pitch_semitones 2 stretch_ratio 2 warp middle:1:0.75
end
finish"#,
        )
        .unwrap();
        let clip = &project.tracks[0].clips[0];
        let mut pool = Pool::default();
        let mut source = Loaded::metadata(project.media[0].clone(), false);
        let fingerprint = "a".repeat(64);
        Arc::get_mut(&mut source).unwrap().fingerprint = fingerprint.clone();
        pool.install(source);
        let generation = pool.generation();
        let prepare = |clip: &Clip, epoch, digest: &str| {
            pool.separation_input(&project, clip, 0.25..1., epoch, digest)
        };
        let input = prepare(clip, generation, &fingerprint).unwrap();
        assert_eq!(input.frames, 12000..48000);
        assert_eq!(input.clip.media, clip.media);
        assert!(prepare(clip, generation - 1, &fingerprint).is_err());
        assert!(prepare(clip, generation, &"b".repeat(64)).is_err());
        let mut muted = clip.clone();
        muted.media.as_mut().unwrap().edits.muted = true;
        assert!(prepare(&muted, generation, &fingerprint).is_err());
    }

    #[test]
    fn separation_cursor_switch_preserves_time_and_rejects_unavailable_stems() {
        let source = Source {
            id: "voice".into(),
            path: "marker".into(),
            duration_seconds: Some(1.),
            sample_rate: Some(1),
            frames: Some(1),
            line: 0,
        };
        let review = Review {
            original: Arc::new(Original {
                rate: 1,
                samples: vec![[0.; 2]],
            }),
            results: Stem::PAIR
                .iter()
                .map(|stem| ResultAudio {
                    stem: *stem,
                    loaded: Loaded::metadata(source.clone(), true),
                })
                .collect(),
        };
        let cursor = Cursor::default();
        cursor
            .set(&review, Some(&Listen::Original), Some(0.25))
            .unwrap();
        for stems in [vec![Stem::Vocals], Stem::PAIR.to_vec()] {
            cursor
                .set(&review, Some(&Listen::Stems { stems }), None)
                .unwrap();
            assert_eq!(cursor.seconds(), 0.25);
        }
        let invalid = Listen::Stems {
            stems: vec![Stem::Bass],
        };
        assert!(cursor.set(&review, Some(&invalid), Some(0.5)).is_err());
        assert!(cursor.set(&review, None, Some(f64::NAN)).is_err());
        cursor.pause();
        assert!(!cursor.playing());
        assert_eq!(cursor.seconds(), 0.25);
    }
}
