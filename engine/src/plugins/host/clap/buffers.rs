//! CLAP requires a buffer for every declared port, including unwired ports.
//! Only the routed buses occupy slots in the shared packet.
use super::{
    abi::Audio,
    ports::{AudioInputs, Declaration, direction, reserve, unique},
};
use crate::plugins::host::{
    Buses,
    shared::{Bus, FRAMES},
};
use std::ptr::null_mut;

type Plane = [f32; FRAMES];
const BUDGET: usize = 64 * 1024 * 1024;
const EMPTY: Audio = Audio {
    data32: null_mut(),
    data64: null_mut(),
    channel_count: 0,
    latency: 0,
    constant_mask: 0,
};

#[derive(Clone, Copy)]
enum Route {
    Main,
    Aux(usize),
    Unconnected,
}

struct Port {
    first: usize,
    channels: usize,
    route: Route,
}

// Only routed main pairs are fixed overhead. Charge both directions
// together, including native descriptors, route records and channel pointers.
fn check_budget(ports: usize, channels: usize) -> Result<(), String> {
    let metadata = ports.checked_mul(size_of::<Port>() + size_of::<Audio>());
    let planes = channels.checked_mul(size_of::<Plane>() + size_of::<*mut f32>());
    let bytes = metadata
        .zip(planes)
        .and_then(|(a, b)| a.checked_add(b))
        .ok_or("CLAP auxiliary buffer size overflow")?;
    if bytes > BUDGET {
        return Err(format!(
            "CLAP auxiliary port metadata and audio planes require {bytes} bytes, exceeding the 64 MiB per-instance budget"
        ));
    }
    Ok(())
}

#[test]
fn clap_ports_budget_counts_metadata_and_every_channel_across_both_directions() {
    let per_port = size_of::<Port>() + size_of::<Audio>();
    let per_channel = size_of::<Plane>() + size_of::<*mut f32>();
    let mono = BUDGET / (per_port + per_channel);
    let stereo = BUDGET / (per_port + 2 * per_channel);
    assert!(check_budget(mono, mono).is_ok());
    assert!(check_budget(mono + 1, mono + 1).is_err());
    // There is no free main input pair on an instrument. Reject this count
    // before asking for even the first declaration.
    let inputs = AudioInputs::Instrument((mono + 1) as u32);
    let error = Buffers::new(inputs, 1, Buses::default(), |_, _| unreachable!())
        .err()
        .unwrap();
    assert!(error.contains("64 MiB"));
    assert!(check_budget(stereo, stereo * 2).is_ok());
    assert!(check_budget(stereo + 1, (stereo + 1) * 2).is_err());
    for (ports, channels) in [(usize::MAX, 1), (1, usize::MAX)] {
        let error = check_budget(ports, channels).unwrap_err();
        assert!(error.contains("overflow"));
    }
}

pub(super) struct Buffers {
    inputs: usize,
    aux: usize,
    ports: Vec<Port>,
    audio: Vec<Audio>,
    pointers: Vec<*mut f32>,
    planes: Vec<Plane>,
}

impl Buffers {
    pub(super) fn new(
        inputs: AudioInputs,
        outputs: u32,
        buses: Buses,
        mut get: impl FnMut(bool, u32) -> Result<Declaration, String>,
    ) -> Result<Self, String> {
        if outputs == 0 {
            return Err("Missing CLAP main audio output".into());
        }
        let silent = inputs.is_instrument();
        if silent && !buses.inputs.is_empty() {
            return Err("CLAP instrument audio inputs cannot be routed".into());
        }
        let total = inputs
            .native()
            .checked_add(outputs)
            .ok_or("CLAP audio port count overflow")? as usize;
        let auxiliary = total - 1 - usize::from(inputs.routed() != 0);
        // Reject impossible counts before allocating or enumerating. Even a
        // mono declaration needs one independent plane for each auxiliary.
        check_budget(auxiliary, auxiliary)?;
        let aux = buses.inputs.len().max(buses.outputs.len());
        let mut ports = reserve(total)?;
        let mut channels = 0;
        let mut main_channels = 0;
        for (input, count, wired) in [
            (true, inputs.native(), &buses.inputs),
            (false, outputs, &buses.outputs),
        ] {
            let side = direction(input);
            let mut last = 0;
            for &bus in wired {
                if bus <= last {
                    return Err(format!(
                        "Invalid CLAP auxiliary {side} {bus}. Bus numbers must be positive and strictly increasing"
                    ));
                }
                if bus >= count {
                    return Err(format!(
                        "CLAP auxiliary {side} {bus} is unavailable. The declared {side} count is {count} including main"
                    ));
                }
                last = bus;
            }
            let mut ids = reserve(count as usize)?;
            let mut slot = 0;
            for index in 0..count {
                let port = get(input, index)?;
                ids.push(port.id);
                let route = if input && silent {
                    if port.main {
                        return Err(
                            "CLAP instruments with a main audio input are unsupported".into()
                        );
                    }
                    Route::Unconnected
                } else if index == 0 {
                    if input && !port.main {
                        return Err("CLAP effect requires a main audio input at port 0".into());
                    }
                    main_channels += port.channels;
                    Route::Main
                } else if wired.get(slot) == Some(&index) {
                    slot += 1;
                    Route::Aux(slot - 1)
                } else {
                    Route::Unconnected
                };
                ports.push(Port {
                    first: channels,
                    channels: port.channels,
                    route,
                });
                channels += port.channels;
            }
            unique(&mut ids, side)?;
        }
        // All routing is now encoded in the port records. Release the
        // temporary bus lists before reserving the native working storage.
        drop(buses);
        check_budget(auxiliary, channels - main_channels)?;
        let mut audio = reserve(total)?;
        audio.resize(total, EMPTY);
        let mut pointers = reserve(channels)?;
        pointers.resize(channels, null_mut());
        let mut planes = reserve(channels)?;
        planes.resize(channels, [0.; FRAMES]);
        Ok(Self {
            inputs: inputs.native() as usize,
            aux,
            ports,
            audio,
            pointers,
            planes,
        })
    }

    pub(super) fn prepare(
        &mut self,
        frames: usize,
        main: &Bus,
        aux: &[Bus],
    ) -> Option<(&[Audio], &mut [Audio])> {
        if !(1..=FRAMES).contains(&frames) || aux.len() != self.aux {
            return None;
        }
        // Gather all inputs before any output can overwrite a shared slot.
        // Reset descriptors and pointer tables too. Never reuse values written
        // by the plug-in, even for an output it left unconnected last time.
        for (i, port) in self.ports.iter().enumerate() {
            let src = match (i < self.inputs, port.route) {
                (true, Route::Main) => Some(main),
                (true, Route::Aux(slot)) => Some(&aux[slot]),
                _ => None,
            };
            let planes = &mut self.planes[port.first..port.first + port.channels];
            match (src, planes) {
                (Some(bus), [mono]) => {
                    for (to, &[l, r]) in mono.iter_mut().zip(&bus[..frames]) {
                        *to = l * 0.5 + r * 0.5;
                    }
                }
                (Some(bus), [left, right]) => {
                    for (i, &sample) in bus[..frames].iter().enumerate() {
                        [left[i], right[i]] = sample;
                    }
                }
                (_, planes) => {
                    for plane in planes {
                        plane[..frames].fill(0.);
                    }
                }
            }
        }
        for (pointer, plane) in self.pointers.iter_mut().zip(&mut self.planes) {
            *pointer = plane.as_mut_ptr();
        }
        let pointers = self.pointers.as_mut_ptr();
        for (port, audio) in self.ports.iter().zip(&mut self.audio) {
            *audio = Audio {
                data32: pointers.wrapping_add(port.first),
                channel_count: port.channels as u32,
                ..EMPTY
            };
        }
        let (inputs, outputs) = self.audio.split_at_mut(self.inputs);
        Some((inputs, outputs))
    }

    pub(super) fn write(&self, frames: usize, main: &mut Bus, aux: &mut [Bus]) -> bool {
        if !(1..=FRAMES).contains(&frames) || aux.len() != self.aux {
            return false;
        }
        for port in &self.ports[self.inputs..] {
            let dst = match port.route {
                Route::Main => &mut *main,
                Route::Aux(slot) => &mut aux[slot],
                Route::Unconnected => continue,
            };
            // Read only owned planes, never pointers returned by the plug-in.
            let left = &self.planes[port.first];
            let right = &self.planes[port.first + port.channels - 1];
            for (i, sample) in dst[..frames].iter_mut().enumerate() {
                if !left[i].is_finite() || !right[i].is_finite() {
                    return false;
                }
                *sample = [left[i], right[i]];
            }
        }
        true
    }
}
