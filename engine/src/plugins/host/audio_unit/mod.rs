//! Audio Units live only inside the isolated macOS worker. The AudioToolbox
//! C API bridges AUv3 and AUv2 to the same render and property contract.
#![cfg_attr(test, allow(dead_code))]
mod abi;
mod parameters;
mod render;
mod state;

use super::{
    Buses, Device, Info, Param, PluginFormat,
    shared::{FRAMES, STAGES},
};
use crate::{
    plugin_state::Snapshot,
    plugins::macos::{
        cf,
        registry::{self, INSTRUMENT, MUSIC_EFFECT, Registration},
    },
};
use abi::*;
use parameters::Range;
pub(super) use render::Processor;
use std::{
    path::Path,
    ptr::null_mut,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

struct Owner {
    unit: Unit,
    initialized: bool,
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: control thread only, after joining the scoped processor.
        unsafe {
            if self.initialized {
                AudioUnitUninitialize(self.unit);
            }
            AudioComponentInstanceDispose(self.unit);
        }
    }
}

// The completion block runs on an arbitrary queue and transfers ownership
// exactly once. Never capture stack addresses in the asynchronous block.
struct Completion(Unit, i32);
// SAFETY: a successful completion hands the new, inactive unit to its owner.
unsafe impl Send for Completion {}

fn instantiate(row: &Registration) -> Result<Owner, String> {
    let Completion(unit, code) = if row.needs_async() {
        let (tx, rx) = mpsc::channel();
        let completion = block2::RcBlock::new(move |unit: Unit, code: i32| {
            if tx.send(Completion(unit, code)).is_err() && !unit.is_null() {
                // SAFETY: timeout or cancellation left no owner.
                unsafe {
                    AudioComponentInstanceDispose(unit);
                }
            }
        });
        let options = u32::from(row.format == PluginFormat::Auv3);
        // SAFETY: AudioComponentInstantiate copies the block. The out-of-process
        // option is a request to Apple, independent of Velto worker isolation.
        unsafe {
            AudioComponentInstantiate(row.component, options, &completion);
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if let Ok(value) = rx.try_recv() {
                break value;
            }
            if Instant::now() >= deadline {
                return Err("Audio Unit instantiation timed out".into());
            }
            cf::service(0.002);
        }
    } else {
        let mut unit = null_mut();
        // SAFETY: a verified synchronous AUv2 registration and an out pointer.
        let code = unsafe { AudioComponentInstanceNew(row.component, &mut unit) };
        Completion(unit, code)
    };
    if unit.is_null() {
        return Err(format!("Missing Audio Unit instance (OSStatus {code})"));
    }
    let owner = Owner {
        unit,
        initialized: false,
    };
    status(code, "instantiation")?;
    // SAFETY: the owner keeps the instance alive through the identity check.
    if unsafe { AudioComponentInstanceGetComponent(unit) } != row.component {
        return Err("Audio Unit instance does not match its registration".into());
    }
    Ok(owner)
}

fn stream(rate: u32, channels: u32) -> Stream {
    Stream {
        rate: rate.into(),
        format: u32::from_be_bytes(*b"lpcm"),
        flags: 1 | 8 | 32,
        packet_bytes: 4,
        frames: 1,
        frame_bytes: 4,
        channels,
        bits: 32,
        reserved: 0,
    }
}

fn bus_counts(unit: Unit) -> Result<[u32; 2], String> {
    let inputs: u32 = get(unit, ELEMENT_COUNT, INPUT, 0)?;
    let outputs: u32 = get(unit, ELEMENT_COUNT, OUTPUT, 0)?;
    if outputs == 0 || inputs > 256 || outputs > 256 {
        return Err("Audio Units require 0..256 input and 1..256 output buses".into());
    }
    Ok([inputs, outputs])
}

fn configure(unit: Unit, scope: u32, count: u32, rate: u32) -> Result<Vec<u32>, String> {
    (0..count)
        .map(|bus| {
            let preferred = get::<Stream>(unit, STREAM_FORMAT, scope, bus)?.channels;
            let choices = if preferred == 1 { [1, 2] } else { [2, 1] };
            for channels in choices {
                let wanted = stream(rate, channels);
                if set(unit, STREAM_FORMAT, scope, bus, &wanted).is_ok()
                    && get::<Stream>(unit, STREAM_FORMAT, scope, bus)? == wanted
                {
                    return Ok(channels);
                }
            }
            Err(format!(
                "Audio Unit bus {scope}/{bus} rejected mono and stereo planar Float32 at {rate} Hz"
            ))
        })
        .collect()
}

fn seconds(unit: Unit, id: u32, rate: u32) -> Result<u32, String> {
    if property(unit, id)?.is_none() {
        return Ok(0);
    }
    let value = get::<f64>(unit, id, GLOBAL, 0)?;
    if id == TAIL && value == f64::INFINITY {
        return Ok(u32::MAX);
    }
    if !value.is_finite() || value < 0. {
        return Err("Invalid Audio Unit latency or tail".into());
    }
    Ok((value * f64::from(rate)).ceil() as u32)
}

pub(super) struct Instance {
    // Keep callback storage alive through the owner's destructor.
    owner: Owner,
    inputs: Arc<render::Inputs>,
    row: Registration,
    rate: u32,
    ports: [Vec<u32>; 2],
    ranges: Vec<Range>,
    params: Vec<Param>,
    processor: Option<Processor>,
}

impl Instance {
    pub(super) fn create(
        device: &Device,
        rate: u32,
        stage: usize,
        offline: bool,
        saved: Option<&Snapshot>,
    ) -> Result<Self, String> {
        let path = Path::new(&device.path);
        if stage >= STAGES
            || rate == 0
            || registry::key(path) != Some((device.format, device.class_id.as_str()))
        {
            return Err("Invalid Audio Unit selection".into());
        }
        let row = registry::resolve(path, &device.fingerprint)?;
        let instrument = row.codes()[0] == INSTRUMENT;
        let midi = instrument || row.codes()[0] == MUSIC_EFFECT;
        if instrument && (stage != 0 || device.position != 0) {
            return Err("An Audio Unit instrument must be the first insert".into());
        }
        let owner = instantiate(&row)?;
        let unit = owner.unit;
        if registry::resolve(path, &device.fingerprint)?.component != row.component {
            return Err("Audio Unit changed during instantiation".into());
        }
        // SAFETY: 0x0101 is kMusicDeviceMIDIEventSelect in MusicDevice.h.
        if midi && unsafe { AudioComponentInstanceCanDo(unit, 0x0101) } == 0 {
            return Err("Audio Unit does not accept MIDI channel events".into());
        }
        if let Some(s) = saved {
            state::restore(unit, row.codes(), s)?;
        }
        if offline && property(unit, OFFLINE)?.is_some() {
            set(unit, OFFLINE, GLOBAL, 0, &1u32)?;
        }
        let max = FRAMES as u32;
        if get::<u32>(unit, MAX_FRAMES, GLOBAL, 0)? < max {
            set(unit, MAX_FRAMES, GLOBAL, 0, &max)?;
        }
        let [ins, outs] = bus_counts(unit)?;
        if !instrument && ins == 0 {
            return Err("Audio Unit effect requires a main audio input".into());
        }
        device
            .buses
            .check(&device.instance, if instrument { 0 } else { ins }, outs)?;
        let outputs = configure(unit, OUTPUT, outs, rate)?;
        let inputs = configure(unit, INPUT, ins, rate)?;
        let context = render::Inputs::new(&inputs);
        let mut instance = Self {
            owner,
            inputs: context,
            row,
            rate,
            ports: [inputs, outputs],
            ranges: vec![],
            params: vec![],
            processor: None,
        };
        for bus in 0..ins {
            set(
                unit,
                RENDER_CALLBACK,
                INPUT,
                bus,
                &instance.inputs.callback(),
            )?;
        }
        // SAFETY: stream formats and all input callbacks are installed and owned.
        status(unsafe { AudioUnitInitialize(unit) }, "initialization")?;
        instance.owner.initialized = true;
        instance.verify_ports()?;
        (instance.ranges, instance.params) = parameters::read(unit)?;
        instance.processor = Some(Processor::new(
            unit,
            stage,
            instrument,
            midi,
            instance.inputs.clone(),
            device.buses.clone(),
            instance.ports[1].clone(),
            instance.ranges.clone(),
        ));
        Ok(instance)
    }

    fn verify_ports(&self) -> Result<(), String> {
        let unit = self.owner.unit;
        if bus_counts(unit)? != self.ports.each_ref().map(|ports| ports.len() as u32)
            || get::<u32>(unit, MAX_FRAMES, GLOBAL, 0)? < FRAMES as u32
        {
            return Err("Audio Unit bus or maximum frame count changed".into());
        }
        for (scope, ports) in [INPUT, OUTPUT].into_iter().zip(&self.ports) {
            for (i, channels) in ports.iter().enumerate() {
                if get::<Stream>(unit, STREAM_FORMAT, scope, i as u32)?
                    != stream(self.rate, *channels)
                {
                    return Err("Audio Unit stream format changed".into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn inspect(&mut self) -> Result<Info, String> {
        if !self.inputs.ready() {
            return Err("Audio Unit render or reset failed".into());
        }
        let unit = self.owner.unit;
        let instrument = self.row.codes()[0] == INSTRUMENT;
        Ok(Info {
            plugin_version: Some(format!("{:08X}", self.row.version)),
            instrument,
            audio_inputs: if instrument {
                0
            } else {
                self.ports[0].len() as u32
            },
            audio_outputs: self.ports[1].len() as u32,
            latency_frames: seconds(unit, LATENCY, self.rate)? as usize,
            tail_frames: seconds(unit, TAIL, self.rate)?,
            parameters: std::mem::take(&mut self.params),
            ..Default::default()
        })
    }

    pub(super) fn processor(&mut self) -> Processor {
        self.processor.take().expect("one processor per Audio Unit")
    }

    pub(super) fn capture(&self, mode: u32) -> Result<Option<Snapshot>, String> {
        if mode == 1 {
            return Ok(None);
        }
        state::capture(self.owner.unit, self.row.codes()).map(Some)
    }

    pub(super) fn restore(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        state::restore(self.owner.unit, self.row.codes(), snapshot)?;
        self.verify_ports()?;
        if parameters::read(self.owner.unit)?.0 != self.ranges {
            return Err("Audio Unit parameter layout changed on restore".into());
        }
        Ok(())
    }
}
