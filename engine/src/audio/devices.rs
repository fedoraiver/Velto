//! Device discovery and stream negotiation run on the control thread.
use super::{Audio, capture::Capture};
use crate::model::devices::{AudioSettings, DeviceList, Endpoint, Format, StreamInfo};
use cpal::{
    BufferSize, Device, SampleFormat, StreamConfig, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait},
};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

pub(crate) trait Provider {
    fn list(&self) -> Result<DeviceList, String>;
    fn output(&self, settings: &AudioSettings) -> Result<Audio, String>;
    fn input(&self, settings: &AudioSettings) -> Result<Capture, String>;
}

pub(crate) struct System;

#[derive(Default)]
pub(super) struct Stats {
    pub(super) frames: AtomicU32,
    pub(super) failed: AtomicBool,
    pub(super) xruns: AtomicU64,
    pub(super) misses: AtomicU64,
}

impl Stats {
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
        info.xruns = self.xruns.load(Relaxed);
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
        let default = match self {
            Self::Input => device.default_input_config(),
            Self::Output => device.default_output_config(),
        }
        .ok();
        let mut formats = vec![];
        let mut add = |channels, min_rate, max_rate, format: SampleFormat, size| {
            if !matches!(
                format,
                SampleFormat::F32
                    | SampleFormat::F64
                    | SampleFormat::I16
                    | SampleFormat::I24
                    | SampleFormat::I32
                    | SampleFormat::U16
            ) || channels == 0
                || max_rate == 0
            {
                return;
            }
            let entry = Format {
                channels,
                sample_format: format.to_string(),
                min_rate,
                max_rate,
                buffer_frames: match size {
                    SupportedBufferSize::Unknown => None,
                    SupportedBufferSize::Range { min, max } => Some([min, max]),
                },
            };
            if !formats.contains(&entry) {
                formats.push(entry);
            }
        };
        if let Some(c) = &default {
            add(
                c.channels(),
                c.sample_rate(),
                c.sample_rate(),
                c.sample_format(),
                *c.buffer_size(),
            );
        }
        let ranges: Result<Vec<_>, _> = match self {
            Self::Input => device.supported_input_configs().map(Iterator::collect),
            Self::Output => device.supported_output_configs().map(Iterator::collect),
        };
        for c in ranges.unwrap_or_default() {
            add(
                c.channels(),
                c.min_sample_rate(),
                c.max_sample_rate(),
                c.sample_format(),
                *c.buffer_size(),
            );
        }
        if formats.is_empty() {
            return Err(format!(
                "No supported {} format for {device}.",
                self.label()
            ));
        }
        Ok(Endpoint {
            id,
            name: device.to_string(),
            is_default,
            formats,
            default_rate: default.map(|c| c.sample_rate()),
        })
    }

    fn resolve(self, settings: &AudioSettings) -> Result<(Device, StreamInfo), String> {
        let host = cpal::default_host();
        let device = match self.id(settings) {
            Some(id) => self
                .devices(&host)?
                .into_iter()
                .find(|d| d.id().is_ok_and(|v| v.to_string() == id)),
            None if matches!(self, Self::Output) => self.default_device(&host),
            None => None,
        }
        .ok_or_else(|| {
            format!(
                "Audio {} unavailable. Refresh devices and select again.",
                self.label()
            )
        })?;
        let info = self.choose(&self.endpoint(&device, false)?, settings)?;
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
        let id = self.id(settings);
        let endpoint = devices
            .iter()
            .find(|d| match id {
                None => matches!(self, Self::Output) && d.is_default,
                Some(id) => id == d.id,
            })
            .ok_or_else(|| {
                format!(
                    "Audio {} unavailable. Refresh devices and select again.",
                    self.label()
                )
            })?;
        self.choose(endpoint, settings)
    }

    fn choose(self, endpoint: &Endpoint, settings: &AudioSettings) -> Result<StreamInfo, String> {
        let route = match self {
            Self::Input => &settings.input_channels,
            Self::Output => &settings.output_channels,
        };
        let required = route.iter().copied().max().unwrap_or(1);
        for f in &endpoint.formats {
            let rate = settings
                .sample_rate
                .or(endpoint.default_rate)
                .unwrap_or(f.max_rate);
            if f.channels < required
                || !(f.min_rate..=f.max_rate).contains(&rate)
                || rate == 0
                || (settings.sample_rate.is_none() && rate > 768000)
            {
                continue;
            }
            if let (Some(frames), Some([min, max])) = (settings.buffer_frames, f.buffer_frames)
                && !(min..=max).contains(&frames)
            {
                continue;
            }
            let route = if route.is_empty() {
                if matches!(self, Self::Output) && f.channels >= 2 {
                    vec![1, 2]
                } else {
                    vec![1]
                }
            } else {
                route.clone()
            };
            return Ok(StreamInfo {
                id: endpoint.id.clone(),
                name: endpoint.name.clone(),
                sample_rate: rate,
                sample_format: f.sample_format.clone(),
                channels: f.channels,
                route,
                requested_frames: settings.buffer_frames,
                callback_frames: None,
                xruns: 0,
            });
        }
        Err(format!(
            "Unsupported {} channels, sample rate or buffer size for {}.",
            self.label(),
            endpoint.name
        ))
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

impl Provider for System {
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
        Ok(list)
    }

    fn output(&self, settings: &AudioSettings) -> Result<Audio, String> {
        let (device, info) = Direction::Output.resolve(settings)?;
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
        let (device, info) = Direction::Input.resolve(settings)?;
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
