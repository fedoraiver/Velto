//! Device discovery and stream negotiation run on the control thread.
use super::{Audio, capture::Capture, channels::Layout};
use crate::model::{
    Project,
    devices::{AudioSettings, DeviceList, Endpoint, Format, StreamInfo},
};
use cpal::{
    BufferSize, Device, SampleFormat, StreamConfig, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

#[cfg(all(target_os = "windows", feature = "asio"))]
mod asio;
#[cfg(any(target_os = "macos", test))]
pub(super) mod coreaudio;
#[cfg(test)]
mod tests;

pub(crate) trait Provider {
    fn list(&self) -> Result<DeviceList, String>;
    #[cfg(all(target_os = "windows", feature = "asio"))]
    /// Only an authorized, explicit refresh may load native drivers for discovery.
    fn refresh(&mut self) -> Result<DeviceList, String> {
        self.list()
    }
    fn output(&self, settings: &AudioSettings) -> Result<Audio, String>;
    fn input(&self, settings: &AudioSettings) -> Result<Capture, String>;

    fn open_output(&self, settings: &AudioSettings, project: &Project) -> Result<Audio, String> {
        settings.validate()?;
        settings.validate_project_outputs(project)?;
        let selected = settings.for_project(Some(&project.id));
        let audio = self.output(&selected)?;
        let info = audio
            .stream_info()
            .ok_or_else(|| Direction::Output.unavailable())?;
        if audio.failed() {
            return Err(Direction::Output.unavailable());
        }
        Direction::Output.verify_opened(&info, &selected, Some(&project.id))?;
        Ok(audio)
    }
}

#[derive(Default)]
pub(crate) struct System {
    #[cfg(all(target_os = "windows", feature = "asio"))]
    asio: asio::Catalog,
}

fn is_asio(id: &str) -> bool {
    // CPAL's Display for DeviceId uses the lowercase host followed by a colon.
    // The rest is opaque and can itself contain colons.
    id.starts_with("asio:")
}

fn is_coreaudio(id: &str) -> bool {
    id.starts_with("coreaudio:")
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) frames: AtomicU32,
    timestamp_latency_ns: AtomicU64,
    pub(super) failed: AtomicBool,
    pub(super) xruns: AtomicU64,
    pub(super) misses: AtomicU64,
}

impl Stats {
    #[cfg(any(target_os = "windows", target_os = "macos", test))]
    pub(super) fn timing(&self, earlier: cpal::StreamInstant, later: cpal::StreamInstant) {
        // CPAL ASIO substitutes zero for unknown driver latency and clamps
        // capture to the clock origin on underflow. Never infer time from size.
        let ns = if earlier == cpal::StreamInstant::ZERO {
            0
        } else {
            u64::try_from(later.as_nanos().saturating_sub(earlier.as_nanos())).unwrap_or(0)
        };
        self.timestamp_latency_ns.store(ns, Relaxed);
    }

    pub(super) fn error(&self, err: cpal::Error) {
        match err.kind() {
            cpal::ErrorKind::Xrun => {
                self.xruns.fetch_add(1, Relaxed);
            }
            cpal::ErrorKind::RealtimeDenied => {}
            _ => self.failed.store(true, Relaxed),
        }
    }

    pub(super) fn update(&self, info: &mut StreamInfo) {
        let frames = self.frames.load(Relaxed);
        info.callback_frames = (frames > 0).then_some(frames);
        let ns = self.timestamp_latency_ns.load(Relaxed);
        info.timestamp_latency_ns = (ns > 0).then_some(ns);
        info.xruns = self.xruns.load(Relaxed);
    }
}

pub(super) fn buffer_frames(stream: &cpal::Stream) -> Option<u32> {
    // Query once on the control thread. ASIO's buffer_size takes a stream lock.
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        stream.buffer_size().ok().filter(|&frames| frames > 0)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Input,
    Output,
}

impl Direction {
    fn label(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }

    fn default_device(self, host: &cpal::Host) -> Option<Device> {
        match self {
            Self::Input => host.default_input_device(),
            Self::Output => host.default_output_device(),
        }
    }

    fn devices(self, host: &cpal::Host) -> Result<Vec<Device>, String> {
        match self {
            Self::Input => host.input_devices().map(Iterator::collect),
            Self::Output => host.output_devices().map(Iterator::collect),
        }
        .map_err(|e| e.to_string())
    }

    fn id(self, s: &AudioSettings) -> Option<&str> {
        match self {
            Self::Input => s.input.as_deref(),
            Self::Output => s.output.as_deref(),
        }
    }

    fn endpoint(self, device: &Device, is_default: bool) -> Result<Endpoint, String> {
        let id = device.id().map_err(|e| e.to_string())?.to_string();
        // CoreAudio's Display implementation returns fmt::Error on hot unplug,
        // which would panic inside to_string().
        #[cfg(target_os = "macos")]
        let name = device
            .description()
            .map_err(|e| e.to_string())?
            .name()
            .to_owned();
        #[cfg(not(target_os = "macos"))]
        let name = device.to_string();
        let default = match self {
            Self::Input => device.default_input_config(),
            Self::Output => device.default_output_config(),
        }
        .ok();
        let ranges = match self {
            Self::Input => device.supported_input_configs().map(Iterator::collect),
            Self::Output => device.supported_output_configs().map(Iterator::collect),
        };
        self.describe(id, name, is_default, default, ranges.unwrap_or_default())
    }

    fn describe(
        self,
        id: String,
        name: String,
        is_default: bool,
        default: Option<SupportedStreamConfig>,
        ranges: Vec<SupportedStreamConfigRange>,
    ) -> Result<Endpoint, String> {
        let asio = is_asio(&id);
        let coreaudio = is_coreaudio(&id);
        if id
            .strip_prefix("coreaudio:")
            .is_some_and(|uid| uid.trim().is_empty())
        {
            return Err(self.unavailable());
        }
        // ASIO advertises every channel count at every supported rate.
        let mut seen = HashSet::new();
        let mut formats = vec![];
        let mut add = |channels, min_rate, max_rate, format: SampleFormat, size| {
            // CPAL 0.18.2 can enumerate ASIO f64 but rejects it in check_config.
            let supported = match format {
                SampleFormat::F64 | SampleFormat::U16 => !asio,
                SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I24 | SampleFormat::I32 => {
                    true
                }
                _ => false,
            };
            if !supported || channels == 0 || max_rate == 0 {
                return;
            }
            if coreaudio && (min_rate == 0 || min_rate > max_rate) {
                return;
            }
            let buffer_frames = match size {
                SupportedBufferSize::Unknown => None,
                SupportedBufferSize::Range { min, max } => Some([min, max]),
            };
            if !seen.insert((channels, min_rate, max_rate, format, buffer_frames)) {
                return;
            }
            formats.push(Format {
                channels,
                sample_format: format.to_string(),
                min_rate,
                max_rate,
                buffer_frames,
            });
        };
        // CPAL's CoreAudio default describes one stream. Only the supported
        // ranges count all buffers in an aggregate device, in HAL channel order.
        if !coreaudio && let Some(c) = &default {
            add(
                c.channels(),
                c.sample_rate(),
                c.sample_rate(),
                c.sample_format(),
                *c.buffer_size(),
            );
        }
        for c in ranges {
            add(
                c.channels(),
                c.min_sample_rate(),
                c.max_sample_rate(),
                c.sample_format(),
                *c.buffer_size(),
            );
        }
        if formats.is_empty() {
            return Err(format!("No supported {} format for {name}.", self.label()));
        }
        Ok(Endpoint {
            id,
            name,
            is_default: is_default && !asio,
            formats,
            default_rate: default
                .map(|c| c.sample_rate())
                .filter(|&rate| !(asio || coreaudio) || rate != 0),
        })
    }

    fn unavailable(self) -> String {
        format!(
            "Audio {} unavailable. Refresh devices and select again.",
            self.label()
        )
    }

    // The same opaque ID must identify exactly one device in this direction,
    // both when preferences are validated and when the host is queried again.
    fn unique_match<T>(self, mut matches: impl Iterator<Item = T>) -> Result<T, String> {
        let device = matches.next().ok_or_else(|| self.unavailable())?;
        if matches.next().is_some() {
            return Err(format!(
                "Ambiguous audio {} device ID. Refresh devices and select again.",
                self.label()
            ));
        }
        Ok(device)
    }

    fn resolve_default_host(
        self,
        settings: &AudioSettings,
    ) -> Result<(Device, StreamInfo), String> {
        let host = cpal::default_host();
        let requested = self.id(settings);
        // CPAL's DefaultOutput unit can switch devices before notifying us.
        // Bind the layout to the enumerated UID for the life of this stream.
        #[cfg(target_os = "macos")]
        let default_id = if requested.is_none() && matches!(self, Self::Output) {
            Some(
                self.default_device(&host)
                    .ok_or_else(|| self.unavailable())?
                    .id()
                    .map_err(|e| e.to_string())?
                    .to_string(),
            )
        } else {
            None
        };
        #[cfg(target_os = "macos")]
        let requested = requested.or(default_id.as_deref());
        let device = match requested {
            Some(id) => self.unique_match(
                self.devices(&host)?
                    .into_iter()
                    .filter(|d| d.id().is_ok_and(|v| v.to_string() == id)),
            )?,
            #[cfg(not(target_os = "macos"))]
            None if matches!(self, Self::Output) => self
                .default_device(&host)
                .ok_or_else(|| self.unavailable())?,
            None => return Err(self.unavailable()),
        };
        let info = self.choose(&self.endpoint(&device, false)?, settings)?;
        #[cfg(target_os = "macos")]
        if requested != Some(info.id.as_str()) {
            return Err(self.unavailable());
        }
        Ok((device, info))
    }

    pub(crate) fn select(
        self,
        list: &DeviceList,
        settings: &AudioSettings,
    ) -> Result<StreamInfo, String> {
        let devices = match self {
            Self::Input => &list.inputs,
            Self::Output => &list.outputs,
        };
        let endpoint = match self.id(settings) {
            Some(id) => self.unique_match(devices.iter().filter(|d| d.id == id))?,
            None if matches!(self, Self::Output) => {
                let default =
                    self.unique_match(devices.iter().filter(|d| d.is_default && !is_asio(&d.id)))?;
                // A second entry can have the same Core Audio UID without the default flag.
                if is_coreaudio(&default.id) {
                    self.unique_match(devices.iter().filter(|d| d.id == default.id))?;
                }
                default
            }
            None => return Err(self.unavailable()),
        };
        self.choose(endpoint, settings)
    }

    fn choose(self, endpoint: &Endpoint, settings: &AudioSettings) -> Result<StreamInfo, String> {
        settings.validate()?;
        // Probe reads the ID again after enumeration. Hotplug may have changed it.
        if self.id(settings).is_some_and(|id| id != endpoint.id) {
            return Err(self.unavailable());
        }
        let asio = is_asio(&endpoint.id);
        if is_coreaudio(&endpoint.id)
            && settings.sample_rate.is_none()
            && endpoint.default_rate.is_none()
        {
            return Err(
                "Core Audio reported no default sample rate. Select a supported rate.".into(),
            );
        }
        if asio {
            if let (Some(input), Some(output)) = (&settings.input, &settings.output)
                && is_asio(input)
                && is_asio(output)
                && input != output
            {
                return Err("ASIO input and output must use the same driver.".into());
            }
            if settings.sample_rate.is_none() && endpoint.default_rate.is_none() {
                return Err(
                    "The ASIO driver reported no default sample rate. Select a supported rate."
                        .into(),
                );
            }
        }
        let route = match self {
            Self::Input => &settings.input_channels,
            Self::Output => &settings.output_channels,
        };
        let mut required = route.iter().copied().max().unwrap_or(1);
        if matches!(self, Self::Output) {
            for bus in &settings.bus_outputs {
                for &channel in &bus.channels {
                    required = required.max(channel);
                }
            }
        }
        let candidates = endpoint
            .compatible_formats(settings.sample_rate, settings.buffer_frames)
            .filter(|(format, _)| format.channels >= required);
        let automatic_stereo = route.is_empty() && matches!(self, Self::Output);
        // Preserve host preference order except for automatic stereo and
        // prefix-based ASIO layouts. Do not open extra capture channels.
        let selected = candidates.min_by_key(|(f, _)| {
            (
                automatic_stereo && f.channels == 1,
                if asio || matches!(self, Self::Input) {
                    f.channels
                } else {
                    0
                },
            )
        });
        let Some((f, rate)) = selected else {
            return Err(format!(
                "Unsupported {} channels, sample rate or buffer size for {}.",
                self.label(),
                endpoint.name
            ));
        };
        let route = match self {
            Self::Input => settings.input_route().to_vec(),
            Self::Output => settings.master_route(f.channels).to_vec(),
        };
        Ok(StreamInfo {
            id: endpoint.id.clone(),
            name: endpoint.name.clone(),
            sample_rate: rate,
            sample_format: f.sample_format.clone(),
            channels: f.channels,
            route,
            requested_frames: settings.buffer_frames,
            buffer_frames: None,
            callback_frames: None,
            timestamp_latency_ns: None,
            xruns: 0,
        })
    }

    /// Repeat the identity and layout checks on the reported stream before
    /// publishing it to a consumer. A different valid pair is still a mismatch.
    pub(crate) fn verify_opened(
        self,
        info: &StreamInfo,
        settings: &AudioSettings,
        project_id: Option<&str>,
    ) -> Result<(), String> {
        let route = match self {
            Self::Input => settings.input_route(),
            Self::Output => settings.master_route(info.channels),
        };
        if self
            .id(settings)
            .map_or(matches!(self, Self::Input) || is_asio(&info.id), |id| {
                id != info.id
            })
            || info.id.is_empty()
            || info.route != route
            || !(1..=768000).contains(&info.sample_rate)
            || settings
                .sample_rate
                .is_some_and(|rate| rate != info.sample_rate)
            || settings.buffer_frames != info.requested_frames
        {
            return Err(self.unavailable());
        }
        Layout::new(info.channels, route)?;
        if let (Self::Output, Some(id)) = (self, project_id) {
            for bus in settings.outputs_for(id) {
                Layout::new(info.channels, &bus.channels)?;
            }
        }
        Ok(())
    }

    /// CPAL does not offer a stream layout getter. Re-probe the exact device
    /// after building the stopped stream, without enumerating another host.
    #[cfg(not(target_os = "macos"))]
    pub(super) fn recheck(self, device: &Device, info: &StreamInfo) -> Result<(), String> {
        let endpoint = self.endpoint(device, false)?;
        if endpoint.id != info.id
            || !endpoint
                .compatible_formats(Some(info.sample_rate), info.requested_frames)
                .any(|(format, _)| {
                    format.channels == info.channels && format.sample_format == info.sample_format
                })
        {
            return Err(self.unavailable());
        }
        Ok(())
    }
}

pub(super) fn config(info: &StreamInfo) -> StreamConfig {
    StreamConfig {
        channels: info.channels,
        sample_rate: info.sample_rate,
        buffer_size: info
            .requested_frames
            .map_or(BufferSize::Default, BufferSize::Fixed),
    }
}

impl System {
    fn resolve(
        &self,
        direction: Direction,
        settings: &AudioSettings,
    ) -> Result<(Device, StreamInfo), String> {
        if let Some(id) = direction.id(settings).filter(|id| is_asio(id)) {
            #[cfg(all(target_os = "windows", feature = "asio"))]
            return self.asio.resolve(direction, id, settings);
            #[cfg(not(all(target_os = "windows", feature = "asio")))]
            return Err(format!("This build has no ASIO support for {id}."));
        }
        direction.resolve_default_host(settings)
    }
}

impl Provider for System {
    #[cfg(all(target_os = "windows", feature = "asio"))]
    fn refresh(&mut self) -> Result<DeviceList, String> {
        self.asio = asio::Catalog::scan();
        self.list()
    }

    fn list(&self) -> Result<DeviceList, String> {
        let host = cpal::default_host();
        let mut list = DeviceList::default();
        for direction in [Direction::Output, Direction::Input] {
            let target = match direction {
                Direction::Input => &mut list.inputs,
                Direction::Output => &mut list.outputs,
            };
            let default = direction.default_device(&host).and_then(|d| d.id().ok());
            let devices = match direction.devices(&host) {
                Ok(devices) => devices,
                Err(e) => {
                    list.warnings.push(format!(
                        "Cannot enumerate {} devices: {e}",
                        direction.label()
                    ));
                    continue;
                }
            };
            for device in devices {
                let is_default = default.is_some() && default == device.id().ok();
                match direction.endpoint(&device, is_default) {
                    Ok(endpoint) => target.push(endpoint),
                    Err(e) => list.warnings.push(e),
                }
            }
        }
        #[cfg(all(target_os = "windows", feature = "asio"))]
        self.asio.append_to(&mut list);
        Ok(list)
    }

    fn output(&self, settings: &AudioSettings) -> Result<Audio, String> {
        let (device, info) = self.resolve(Direction::Output, settings)?;
        match info.sample_format.as_str() {
            "f32" => Audio::open::<f32>(device, info),
            "f64" => Audio::open::<f64>(device, info),
            "i16" => Audio::open::<i16>(device, info),
            "i24" => Audio::open::<cpal::I24>(device, info),
            "i32" => Audio::open::<i32>(device, info),
            "u16" => Audio::open::<u16>(device, info),
            _ => Err("Unsupported audio output format.".into()),
        }
    }

    fn input(&self, settings: &AudioSettings) -> Result<Capture, String> {
        let (device, info) = self.resolve(Direction::Input, settings)?;
        match info.sample_format.as_str() {
            "f32" => Capture::open::<f32>(device, info),
            "f64" => Capture::open::<f64>(device, info),
            "i16" => Capture::open::<i16>(device, info),
            "i24" => Capture::open::<cpal::I24>(device, info),
            "i32" => Capture::open::<i32>(device, info),
            "u16" => Capture::open::<u16>(device, info),
            _ => Err("Unsupported audio input format.".into()),
        }
    }
}
