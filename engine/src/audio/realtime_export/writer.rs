//! The export worker prepares a private online graph, then only consumes
//! callback frames. It never advances playback to catch up with the device.
use super::*;
use crate::{
    audio::{channels, export_format::FileSpec, loudness::Pcm},
    model::{ExportJob, Status},
    plugins::host::{
        Hosts,
        offline::{self, Frozen},
    },
};
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const STALL: Duration = Duration::from_secs(3);

// A failed write, cancellation or panic must also stop a graph still in flight.
struct Capture {
    watch: Arc<Watch>,
    media: media::Monitor,
    frames: HeapCons<Stereo>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.watch.finish(STOPPED);
    }
}

impl Capture {
    fn check(&self) -> Result<bool, String> {
        let watch = &self.watch;
        if !watch.binding.valid() {
            return Err("The realtime export device or plan changed.".into());
        }
        if watch.cancelled.load(Ordering::Relaxed) {
            return Err("Export cancelled.".into());
        }
        if watch.binding.counters() != watch.counters {
            return Err("Realtime export lost input or output frames.".into());
        }
        if let Some(error) = self.media.error() {
            return Err(error);
        }
        match watch.state.load(Ordering::Acquire) {
            RUNNING => Ok(false),
            COMPLETE => Ok(true),
            OVERFLOW => Err("The realtime export writer fell behind the device.".into()),
            MEDIA_GAP => Err("Realtime export missed a media deadline.".into()),
            INPUT_GAP => Err("Realtime export lost the monitored input.".into()),
            INVALID_SAMPLE => Err("Realtime export received a non-finite sample.".into()),
            _ => Err("Realtime export stopped or lost device frames.".into()),
        }
    }

    fn drain(
        &mut self,
        hosts: &mut Hosts,
        total: u64,
        mut write: impl FnMut(&[Stereo]) -> std::io::Result<()>,
    ) -> Result<(), String> {
        let mut last = Instant::now();
        let mut heartbeat = 0;
        let mut received = 0;
        let mut block = [[0.; 2]; BLOCK * 8];
        loop {
            let complete = self.check()?;
            hosts.verify_realtime_export(false)?;
            let n = self.frames.pop_slice(&mut block);
            if n != 0 {
                write(&block[..n]).map_err(|e| e.to_string())?;
                received += n as u64;
                last = Instant::now();
            } else if complete {
                if received != total {
                    return Err("Incomplete realtime export.".into());
                }
                return Ok(());
            } else {
                // Priming can occupy many callbacks without yielding PCM.
                let callbacks = self.watch.callbacks.load(Ordering::Acquire);
                if callbacks != heartbeat {
                    heartbeat = callbacks;
                    last = Instant::now();
                } else if last.elapsed() > STALL {
                    return Err("The realtime export device stopped delivering frames.".into());
                }
                std::thread::park_timeout(Duration::from_millis(1));
            }
        }
    }
}

fn prepare(
    source: &str,
    job: &ExportJob,
    progress: &wav::Progress,
    media: &media::Snapshot,
    frozen: Option<&Frozen>,
    binding: Binding,
) -> Result<(Hosts, Box<Pass>, Capture), String> {
    if !job.realtime || job.consolidation.is_some() || progress.package_freeze {
        return Err("Expected a realtime mix or stem.".into());
    }
    let (mut project, states) = crate::format::parse_with_states(source)?;
    let (first, frames) = wav::frame_range(&project, job.start, job.end, job.sample_rate)?;
    if first != job.first_frame
        || job.frames != frames + u64::from(job.tail_frames)
        || job.tail_frames > 30 * job.sample_rate
        || job.realtime_input.is_some() != binding.input.is_some()
    {
        return Err("Realtime export bounds or input disagree with the snapshot.".into());
    }
    let end = first + frames;
    let rate = f64::from(job.sample_rate);
    let (mut hosts, mut hosted) = if let Some(frozen) = frozen {
        let (hosts, plan) = frozen.prepare(&project, &states, job, progress.cancellation())?;
        (hosts, Some(plan))
    } else {
        (Hosts::default(), None)
    };
    let target = hosted.as_mut().map_or(&mut project, |p| &mut p.project);
    let routing = if let Some(id) = &job.source {
        wav::isolate(target, id, job.through_master)?
    } else {
        target.routing().map_err(|(_, message)| message)?
    };
    let project = hosted.as_ref().map_or(&project, |p| &p.project);
    if hosted.is_none() && !offline::required(project, &routing)?.is_empty() {
        return Err("Missing separate plugin export approval.".into());
    }
    let state = Status {
        playing: true,
        beat: job.start,
        master_gain: if job.through_master {
            job.master_gain
        } else {
            0.
        },
        ..Default::default()
    };
    let priming = routing.latency_frames;
    // Strict frozen media validation is independent of scheduling policy.
    // Offline graph helpers can wait at a join. Device helpers never may.
    let media = media::Input::Export(media, progress).compile(
        project,
        &routing,
        rate,
        first..end,
        first,
        false,
        None,
    )?;
    if let Some(error) = media.warning {
        return Err(error);
    }
    let alignment = binding
        .physical
        .as_ref()
        .map(|_| channels::alignment(&routing));
    let mut graph = Graph::compile(
        project,
        &state,
        rate,
        first,
        0,
        end,
        routing,
        media.tracks,
        hosted.as_ref(),
        false,
    )?;
    if let Some((outputs, alignment)) = binding.physical.as_ref().zip(alignment) {
        graph.outputs =
            channels::BusOutputs::prepare(project, &outputs.0, &outputs.1, &alignment, |track| {
                graph.output_slot(track)
            })?;
    }
    if let Some(plan) = hosted {
        graph.attach(plan, &state, rate);
    }
    if let Some(input) = &binding.input
        && !graph.routes.contains_key(&input.track)
    {
        return Err("The monitored input is outside the exported route.".into());
    }
    media.stream.prime(first)?;
    hosts.verify_realtime_export(false)?;
    let (_, monitor) = triple_buffer::TripleBuffer::default().split();
    let (_, voices) = live::queue(rate, monitor);
    let (frames, reader) = HeapRb::new(job.sample_rate as usize * 2).split();
    let watch = Arc::new(Watch::new(binding, progress));
    let capture = Capture {
        watch: watch.clone(),
        media: media.stream.monitor(),
        frames: reader,
    };
    let pass = Box::new(Pass {
        graph,
        media: media.stream,
        voices,
        input_frame: first,
        end,
        priming,
        remaining: job.frames,
        frames,
        watch,
    });
    Ok((hosts, pass, capture))
}

/// A synced file has no authority to publish itself. Recheck counters after
/// the worker joins, even if the callback retired its graph long ago.
pub(crate) struct Publication {
    temp: NamedTempFile,
    watch: Arc<Watch>,
}

impl Publication {
    pub(crate) fn checked_file(self) -> Result<NamedTempFile, String> {
        if self.watch.state.load(Ordering::Acquire) != COMPLETE
            || !self.watch.binding.valid()
            || self.watch.binding.counters() != self.watch.counters
        {
            return Err("Realtime export lost device frames before publication.".into());
        }
        Ok(self.temp)
    }
}

pub(crate) fn write(
    source: &str,
    job: &ExportJob,
    progress: &wav::Progress,
    media: &media::Snapshot,
    frozen: Option<&Frozen>,
    binding: Binding,
    mut control: impl FnMut(Option<Box<Pass>>) -> Result<(), String>,
) -> Result<Publication, String> {
    if progress.cancelled() || !binding.valid() {
        return Err("Realtime export cancelled or the device changed.".into());
    }
    let path = Path::new(&job.path);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("The destination already exists. Choose a new file.".into());
    }
    let parent = path.parent().ok_or("Invalid export directory.")?;
    let mut temp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let spec = FileSpec::new(job.format, job.bit_depth, job.frames)?;
    let mut out = BufWriter::new(&mut temp);
    spec.header(&mut out, job.sample_rate)
        .map_err(|e| e.to_string())?;
    let (mut hosts, pass, mut capture) = prepare(source, job, progress, media, frozen, binding)?;
    // Allocate scratch space before the device starts. Only the writer
    // consumes the captured blocks, even when normalization needs a second pass.
    let mut pcm = Pcm::new(
        job.loudness,
        job.sample_rate,
        job.bit_depth,
        job.frames,
        progress,
        |block| spec.write_block(&mut out, block),
    )
    .map_err(|e| e.to_string())?;
    control(Some(pass))?;
    capture.drain(&mut hosts, job.frames, |block| pcm.write_block(block))?;
    pcm.finish().map_err(|e| e.to_string())?;
    // Keep the final count for the session after its no-clobber publication.
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    hosts.verify_realtime_export(true)?;
    capture.check()?;
    Ok(Publication {
        temp,
        watch: capture.watch.clone(),
    })
}
