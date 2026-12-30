//! A single versioned component distinguishes a complete bank chunk from
//! the current program and its normalized parameters. The rack verifies the
//! bytes after startup, explicit save and undo under its processing gate.
use super::{Component, Instance, Snapshot, abi::*};
use std::{ffi::c_void, ptr::null_mut};

const LIMIT: usize = 64 * 1024 * 1024;
const BANK: &[u8; 4] = b"V2C1";
const PARAMS: &[u8; 4] = b"V2P1";

impl Component {
    pub(super) fn value(&self, index: i32) -> Result<f32, String> {
        self.check_configuration()?;
        let raw = self.handle.raw;
        // SAFETY: the caller walks the validated parameter range.
        let value = unsafe { ((*raw).get.ok_or("Missing VST2 parameter reader")?)(raw, index) };
        if !(0.0..=1.0).contains(&value) {
            return Err(format!("Invalid VST2 parameter value at index {index}"));
        }
        Ok(value)
    }

    fn program_layout(&self) -> Result<(i32, i32, Option<Set>), String> {
        self.check_configuration()?;
        let raw = self.handle.raw;
        // SAFETY: program and parameter access is serialized on the main thread.
        let (programs, count, set) = unsafe { ((*raw).programs, (*raw).params, (*raw).set) };
        if (count == 0 && programs <= 1) || (count != 0 && set.is_none()) {
            return Err("VST2 program and parameter state unavailable".into());
        }
        Ok((programs, count, set))
    }

    fn bank(&self) -> bool {
        // SAFETY: the open effect owns the capability flags.
        unsafe { (*self.handle.raw).flags & CHUNKS != 0 }
    }
}

impl Instance {
    pub(in super::super) fn capture(&self, mode: u32) -> Result<Option<Snapshot>, String> {
        if mode == 1 {
            return Ok(None);
        }
        self.plugin.check_configuration()?;
        let result = self.read_state(mode);
        // Even an unsupported startup snapshot can mutate the live header.
        // Binding::probe may ignore the snapshot error, so latch that change.
        self.plugin.check_configuration()?;
        result.map(Some)
    }

    fn read_state(&self, mode: u32) -> Result<Snapshot, String> {
        let plugin = &self.plugin;
        let handle = plugin.handle;
        let mut component = Vec::new();
        if plugin.bank() {
            let mut ptr: *mut u8 = null_mut();
            // SAFETY: index zero requests the whole bank. The returned span
            // belongs to the effect. Copy it before any further dispatcher call.
            let size = unsafe { handle.send(Op::GetChunk, 0, 0, (&raw mut ptr).cast(), 0.) };
            if ptr.is_null() || size <= 0 || size as usize > LIMIT - BANK.len() {
                return Err("Invalid VST2 bank chunk or snapshot exceeds 64 MiB".into());
            }
            component.reserve_exact(BANK.len() + size as usize);
            component.extend_from_slice(BANK);
            component.extend_from_slice(unsafe { std::slice::from_raw_parts(ptr, size as usize) });
        } else {
            let (programs, count, _) = plugin.program_layout()?;
            let program = if programs == 0 {
                -1
            } else {
                let current = handle.command(Op::GetProgram, 0, 0);
                if !(0..programs as isize).contains(&current) {
                    return Err("Invalid current VST2 program".into());
                }
                current as i32
            };
            component.extend_from_slice(PARAMS);
            component.extend_from_slice(&program.to_le_bytes());
            let start = component.len();
            for index in 0..count {
                component.extend_from_slice(&plugin.value(index)?.to_le_bytes());
            }
            if !plugin.host.offline {
                self.history.capture(
                    &plugin.host.writes,
                    mode,
                    program,
                    &mut component[start..],
                )?;
            }
        }
        Ok(Snapshot {
            component,
            controller: None,
        })
    }

    pub(in super::super) fn restore(&self, state: &Snapshot) -> Result<(), String> {
        if state.controller.is_some() || state.component.len() > LIMIT {
            return Err("Expected one VST2 component of at most 64 MiB".into());
        }
        // At launch create() has just checked the role. Undo/redo must check
        // it again under the rack gate before handing any bytes to the effect.
        if self.active {
            self.check_role()?;
        } else {
            self.plugin.check_configuration()?;
        }
        let result = self.apply_state(state);
        self.check_role()?;
        result
    }

    fn apply_state(&self, state: &Snapshot) -> Result<(), String> {
        let plugin = &self.plugin;
        let handle = plugin.handle;
        if plugin.bank() {
            let bytes = state
                .component
                .strip_prefix(BANK)
                .filter(|b| !b.is_empty())
                .ok_or("Expected a nonempty VST2 bank chunk")?;
            // SAFETY: lend a private writable copy only for this call. Some
            // implementations return zero on success. Readback is authoritative.
            let mut copy = bytes.to_vec();
            let result = unsafe {
                handle.send(
                    Op::SetChunk,
                    0,
                    copy.len() as isize,
                    copy.as_mut_ptr().cast::<c_void>(),
                    0.,
                )
            };
            if result < 0 {
                return Err("VST2 rejected the bank chunk".into());
            }
        } else {
            let (programs, count, set) = plugin.program_layout()?;
            let bytes = state
                .component
                .strip_prefix(PARAMS)
                .filter(|b| b.len() == 4 + count as usize * 4)
                .ok_or("VST2 parameter snapshot layout mismatch")?;
            let program = i32::from_le_bytes(bytes[..4].try_into().unwrap());
            let values = bytes[4..]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
            if !(programs == 0 && program == -1 || (0..programs).contains(&program))
                || !values.clone().all(|v| (0.0..=1.0).contains(&v))
            {
                return Err("Invalid VST2 program or normalized parameter".into());
            }
            // No previous curve may explain away a failed restore readback.
            self.history.reset(&plugin.host.writes, program);
            if program >= 0 {
                handle.command(Op::SetProgram, 0, program as isize);
                plugin.check_configuration()?;
            }
            if let Some(set) = set {
                for (index, value) in values.enumerate() {
                    // SAFETY: validate the entire array before applying any edit.
                    unsafe { set(handle.raw, index as i32, value) };
                    plugin.check_configuration()?;
                }
            }
        }
        Ok(())
    }
}
