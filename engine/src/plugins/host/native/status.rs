//! Owner-thread policy for ABI 9. Tests provide only metadata, with no DLL,
//! editor, state stream or processing buffers.
use super::super::Param;
use std::collections::BTreeMap;

pub const MAX_PARAMETERS: usize = 8192;

const RELOAD: u32 = 1;
const IO: u32 = 1 << 1;
const VALUES: u32 = 1 << 2;
const LATENCY: u32 = 1 << 3;
const PARAM_TITLES: u32 = 1 << 4;
const ROUTING: u32 = 1 << 9;
const MAPPING: u32 = 1 << 11;
// MIDI CC, note expression, prefetch and keyswitch notifications invalidate
// no host cache. Acknowledge them without changing the processing contract.
const KNOWN: u32 = (1 << 12) - 1;
const CONFIG: u32 = IO | LATENCY | ROUTING;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KeyData {
    pub epoch_low: u32,
    pub epoch_high: u32,
    pub index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Status {
    pub latency: u32,
    pub tail: u32,
    pub instrument: u32,
    pub open: u32,
    pub focused: u32,
    pub text: u32,
    pub count: u32,
    pub keys: [KeyData; 32],
    pub audio_inputs: u32,
    pub audio_outputs: u32,
    pub flags: u32,
    pub processing: u32,
}

const _: () = assert!(size_of::<Status>() == 428 && std::mem::offset_of!(Status, flags) == 420);

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Poll,
    View,
    Refresh,
    Recheck,
    Negotiate,
    Reject,
}

pub trait Source {
    fn query(&mut self, query: Query) -> (i32, Status);
    fn parameters(&mut self) -> Result<Vec<Param>, i32>;
}

// Api::editor has its own result codes. A view refusal must not latch a
// processor fault or request a restart. See EditorResult in editor.h.
pub fn editor_result(action: &str, code: i32) -> Result<(), String> {
    let reason = match code {
        0 => return Ok(()),
        -1 => "the native bridge caught an exception",
        10 => "the installed bridge declined the request and did not report the stage",
        11 => "the component has no edit controller",
        12 => "createView returned no editor and the controller exposes no IPlugView",
        13 if cfg!(target_os = "macos") => "isPlatformTypeSupported did not accept NSView",
        13 => "isPlatformTypeSupported did not accept HWND",
        14 => "the worker could not register or verify the window class",
        15 if cfg!(target_os = "macos") => "AppKit could not create the hidden editor frame",
        15 => "Windows could not create the hidden editor frame",
        16 => "the worker could not bind the frame to this editor",
        17 => "setFrame rejected the host frame",
        18 if cfg!(target_os = "macos") => "attached rejected the hidden NSView",
        18 => "attached rejected the hidden HWND",
        19 => "getSize supplied no usable size before or after attachment",
        20 => "getSize reported an invalid client extent after attachment",
        21 => "the worker could not size the hidden frame before attachment",
        22 => "the worker could not size the hidden frame after attachment",
        23 => "the frame closed or lost its owner during attachment",
        24 => "resizeView requested an invalid client extent",
        25 => "the worker could not apply the resizeView client extent",
        26 => "onSize rejected the synchronous resizeView request",
        27 => "the editor is already open or opening",
        28 => "the editor frame is hidden, closed or could not receive focus",
        29 => "the call was outside the controller thread",
        30 => "OLE initialization failed on the controller thread",
        31 => "removed rejected editor detachment",
        32 => "setFrame rejected clearing the host frame",
        33 => "the bridge rejected the editor action",
        _ => {
            return Err(format!(
                "VST3 editor {action} failed with unknown bridge code {code}."
            ));
        }
    };
    Err(format!("VST3 editor {action} failed: {reason}."))
}

pub fn diagnostic(stage: &str, reason: &str, flags: u32, detail: &str) -> String {
    let advice = match reason {
        "io_changed" | "routing_changed" => "Check bus layouts and connections before restarting.",
        "latency_changed" | "tail_changed" => "Stop and start the group to rebuild timing.",
        "parameter_mapping_changed" | "parameter_metadata" => {
            "Check parameter mappings before restarting."
        }
        "invalid_gesture" | "invalid_value" | "queue_overflow" => {
            "Check the last saved edit before restarting."
        }
        _ => "Check the plug-in and saved state before restarting the group.",
    };
    format!("VST3 [stage={stage} reason={reason} flags=0x{flags:08X}] {detail}. {advice}")
}

pub fn fault(stage: &str, code: i32, flags: u32) -> String {
    let (reason, detail) = match code {
        1 => (
            "wrong_thread",
            "A callback ran outside the controller thread",
        ),
        2 => (
            "invalid_gesture",
            "An edit was interrupted, unmatched or overlapping",
        ),
        3 => (
            "invalid_value",
            "An edit had an invalid parameter ID or normalized value",
        ),
        4 => (
            "queue_overflow",
            "The parameter queue exceeded its capacity",
        ),
        5 | 7 => ("exception", "A native call raised an exception"),
        6 => (
            "processing_failed",
            "The processor rejected a block or processing transition",
        ),
        8 => (
            "io_changed",
            "The negotiated buses or stereo arrangements are incompatible",
        ),
        9 => (
            "routing_changed",
            "The original bus routing could not be verified",
        ),
        10 => (
            "recheck_failed",
            "Runtime configuration could not be confirmed",
        ),
        12 => (
            "parameter_metadata",
            "Parameter identity, capabilities or values failed validation",
        ),
        _ => ("invalid_status", "The bridge returned invalid status data"),
    };
    let stage = if matches!(code, 6 | 7) {
        "process"
    } else {
        stage
    };
    diagnostic(stage, reason, flags, detail)
}

fn checked(stage: &str, result: (i32, Status), previous: u32) -> Result<Status, String> {
    let (code, s) = result;
    let flags = previous | s.flags;
    if code != 0 {
        return Err(fault(stage, code, flags));
    }
    let fail = |reason, detail| Err(diagnostic(stage, reason, flags, detail));
    if flags & RELOAD != 0 {
        return fail(
            "reload_requested",
            "The plug-in requested a component reload",
        );
    }
    if flags & MAPPING != 0 {
        return fail(
            "parameter_mapping_changed",
            "The plug-in changed its parameter ID mapping",
        );
    }
    if flags & !KNOWN != 0 {
        return fail(
            "unknown_flags",
            "The plug-in requested an unsupported restart action",
        );
    }
    if s.latency > 16_384 {
        return fail("latency_changed", "Latency exceeds the 16384-frame limit");
    }
    if s.audio_inputs > i32::MAX as u32 || !(1..=i32::MAX as u32).contains(&s.audio_outputs) {
        return Err(fault(stage, 8, flags));
    }
    if s.count > 1
        || s.processing > 1
        || s.open > 1
        || s.focused > s.open
        || s.text > s.focused
        || s.instrument != u32::from(s.audio_inputs == 0)
        || (s.count != 0
            && (s.keys[0].index >= 64 || s.keys[0].epoch_low | s.keys[0].epoch_high == 0))
    {
        return Err(fault(stage, 11, flags));
    }
    Ok(s)
}

#[derive(Default)]
pub struct Runtime {
    // Keep the entire native table, including IDs without a usable startup
    // value. Neither refresh nor mapped edits can use a filtered row index.
    indices: BTreeMap<u32, i32>,
    parameters: Vec<Param>,
    publish: bool,
    failure: Option<String>,
}

fn normalized(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

impl Runtime {
    pub fn initialize(&mut self, source: &mut impl Source) -> Result<(), String> {
        let s = checked("create", source.query(Query::Poll), 0)?;
        self.refresh(source, "create", s.flags, true)?;
        self.review(source, "create", false)
    }

    pub fn mapped_index(&self, id: u32) -> Option<i32> {
        let index = *self.indices.get(&id)?;
        (self.failure.is_none() && normalized(self.parameters[index as usize].value))
            .then_some(index)
    }

    fn refresh(
        &mut self,
        source: &mut impl Source,
        stage: &str,
        flags: u32,
        initial: bool,
    ) -> Result<(), String> {
        let invalid = || fault(stage, 12, flags);
        let mut params = source
            .parameters()
            .map_err(|code| fault(stage, code, flags))?;
        if params.len() > MAX_PARAMETERS || (!initial && self.parameters.len() != params.len()) {
            return Err(invalid());
        }
        let mut indices = BTreeMap::new();
        let mut publish = initial;
        for (index, item) in params.iter_mut().enumerate() {
            if item.id == u32::MAX
                || !item.value.is_finite()
                || indices.insert(item.id, index as i32).is_some()
            {
                return Err(invalid());
            }
            if !initial {
                let old =
                    &self.parameters[*self.indices.get(&item.id).ok_or_else(invalid)? as usize];
                if item.steps != old.steps
                    || item.automatable != old.automatable
                    || item.declared_automatable != old.declared_automatable
                    || (normalized(old.value) && !normalized(item.value))
                {
                    return Err(invalid());
                }
                // A later read cannot supply the original automation return
                // value. An unusable row stays private for this generation.
                item.value = old.value;
                publish |= normalized(old.value) && item.title != old.title;
            }
        }
        self.parameters = params;
        self.indices = indices;
        self.publish |= publish;
        Ok(())
    }

    // The processing thread stops itself before packet consumption. Never
    // wait for it while holding the worker gate. The next pump resumes here.
    fn review(
        &mut self,
        source: &mut impl Source,
        stage: &str,
        reactivate: bool,
    ) -> Result<(), String> {
        let mut flags = 0;
        let mut before = checked(stage, source.query(Query::Poll), flags)?;
        if reactivate && before.processing != 0 {
            return Err(fault(stage, 10, before.flags));
        }
        let mut negotiated = false;
        // A negotiation may synchronously request another change. Allow one
        // more readback, without looping on a controller that never settles.
        for _ in 0..2 {
            if (before.flags == 0 && (!reactivate || negotiated))
                || (before.processing != 0 && before.flags & CONFIG != 0)
            {
                return Ok(());
            }
            let action = if !negotiated && (reactivate || before.flags & IO != 0) {
                negotiated = true;
                Query::Negotiate
            } else if before.flags & CONFIG != 0 {
                Query::Recheck
            } else {
                Query::Refresh
            };
            flags |= before.flags;
            let actual = checked(stage, source.query(action), flags)?;
            flags |= actual.flags;
            if before.audio_inputs != actual.audio_inputs
                || before.audio_outputs != actual.audio_outputs
                || before.instrument != actual.instrument
            {
                return Err(fault(stage, 8, flags));
            }
            for (reason, name, old, new) in [
                ("latency_changed", "Latency", before.latency, actual.latency),
                ("tail_changed", "Tail length", before.tail, actual.tail),
            ] {
                if old != new {
                    return Err(diagnostic(
                        stage,
                        reason,
                        flags,
                        &format!("{name} changed from {old} to {new} frames"),
                    ));
                }
            }
            if actual.flags & (PARAM_TITLES | VALUES) != 0 {
                self.refresh(source, stage, flags, false)?;
            }
            before = checked(stage, source.query(Query::Poll), flags)?;
        }
        if before.flags != 0 {
            return Err(fault(stage, 10, flags | before.flags));
        }
        Ok(())
    }

    pub fn service(&mut self, source: &mut impl Source) {
        self.update(source, "inspect", false);
    }

    // ABI 9 Negotiate cycles setActive on the owner after the null block
    // stopped processing. Preserve controller state and recheck the same
    // buses and timing, including changes reported during reactivation.
    pub fn reactivate(&mut self, source: &mut impl Source) -> bool {
        self.update(source, "stop_sounds", true);
        self.failure.is_none()
    }

    fn update(&mut self, source: &mut impl Source, stage: &str, reactivate: bool) {
        if self.failure.is_none()
            && let Err(error) = self.review(source, stage, reactivate)
        {
            source.query(Query::Reject);
            self.failure = Some(error);
        }
    }

    pub fn after_restore(&mut self, source: &mut impl Source) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if self.parameters.iter().all(|p| normalized(p.value)) {
            return Ok(());
        }
        // A preset can silently reorder even the rows we did not publish.
        // Verify the full mapping before the worker confirms the checkpoint.
        checked("restore", source.query(Query::Poll), 0)
            .and_then(|s| self.refresh(source, "restore", s.flags, false))
            .inspect_err(|error| {
                source.query(Query::Reject);
                self.failure = Some(error.clone());
            })
    }

    pub fn state_error(&self, source: &mut impl Source, stage: &str, detail: &str) -> String {
        if let Some(error) = &self.failure {
            return error.clone();
        }
        match checked(stage, source.query(Query::Poll), 0) {
            Err(error) => error,
            Ok(status) => diagnostic(stage, "recheck_failed", status.flags, detail),
        }
    }

    pub fn inspect(&mut self, source: &mut impl Source) -> Result<(Status, Vec<Param>), String> {
        self.service(source);
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let s = checked("inspect", source.query(Query::View), 0).inspect_err(|error| {
            source.query(Query::Reject);
            self.failure = Some(error.clone());
        })?;
        let params = if std::mem::take(&mut self.publish) {
            self.parameters
                .iter()
                .filter(|p| normalized(p.value))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        Ok((s, params))
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
