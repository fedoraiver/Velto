//! Device ownership lives on the control thread. Only an explicit reservation
//! or an admitted live operation can acquire it. Reading status never probes a device.
use super::{Command, Outcome, Session, Value, invalid, json};
use crate::{
    api::{PluginEditorAction, PluginHostAction},
    audio::{Audio, devices::Provider, live::Input},
    model::Status,
};

#[cfg(all(windows, target_arch = "x86_64"))]
mod system {
    use super::Outcome;
    use std::{
        fmt::Write,
        io,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError},
        Security::{
            GetLengthSid, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
            TokenUser,
        },
        System::Threading::{
            CreateMutexW, GetCurrentProcess, OpenMutexW, OpenProcessToken,
            SYNCHRONIZATION_SYNCHRONIZE,
        },
    };

    pub(super) type Lease = OwnedHandle;

    fn name() -> io::Result<String> {
        // Use the account SID, independent of the logon session, environment,
        // executable location, selected settings file and project.
        #[repr(C)]
        #[derive(Default)]
        struct User {
            token: TOKEN_USER,
            sid: [u32; SECURITY_MAX_SID_SIZE as usize / 4],
        }
        let mut user = User::default();
        let mut token = ptr::null_mut();
        let mut size = 0;
        // SAFETY: the token handle is owned on success. TokenUser points into
        // the aligned buffer, which stays live while we copy the SID bytes.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::from_mut(&mut user).cast(),
                size_of::<User>() as u32,
                &mut size,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sid = user.token.User.Sid;
            let bytes = std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize);
            let mut name = String::from(r"Global\Velto.Realtime.v1.");
            for byte in bytes {
                write!(name, "{byte:02x}").unwrap();
            }
            Ok(name)
        }
    }

    fn lease_name() -> Outcome<Vec<u16>> {
        let name = name().map_err(super::super::io_error)?;
        // Unit tests share only their own thread's namespace, never a live engine's.
        #[cfg(test)]
        let name = format!(
            "{name}.test.{}.{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        Ok(name.encode_utf16().chain([0]).collect())
    }

    // A status read must never create the mutex, even briefly. Treat access
    // failures as busy and let acquire arbitrate races with another engine.
    pub(super) fn available() -> bool {
        let Ok(wide) = lease_name() else {
            return false;
        };
        // SAFETY: the name is terminated and a successful open returns an
        // owned, non-inheritable handle. Never wait on or modify the mutex.
        unsafe {
            let raw = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr());
            if raw.is_null() {
                return GetLastError() == ERROR_FILE_NOT_FOUND;
            }
            drop(OwnedHandle::from_raw_handle(raw));
            false
        }
    }

    pub(super) fn acquire() -> Outcome<Lease> {
        let wide = lease_name()?;
        // SAFETY: the name is terminated. Null attributes make this handle
        // non-inheritable. Creation, not recursive thread ownership, elects
        // the owner. The kernel closes the last handle even on process death.
        unsafe {
            let raw = CreateMutexW(ptr::null(), 0, wide.as_ptr());
            if raw.is_null() {
                return Err(super::super::io_error(io::Error::last_os_error()));
            }
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = OwnedHandle::from_raw_handle(raw);
            if exists {
                return Err(("busy", "Another engine owns the realtime devices.".into()));
            }
            Ok(handle)
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use velto_local::user_data;
    pub(super) type Lease = std::fs::File;

    pub(super) fn available() -> bool {
        user_data::realtime_available()
    }

    pub(super) fn acquire() -> super::Outcome<Lease> {
        user_data::acquire_realtime().map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                ("busy", "Another engine owns the realtime devices.".into())
            } else {
                super::super::io_error(error)
            }
        })
    }
}

// Engine fixtures must never resolve the login account's device lease.
// The local crate exercises contention and permission checks with temporary homes.
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", not(test))
)))]
mod system {
    pub(super) struct Lease;
    pub(super) fn available() -> bool {
        true
    }
    pub(super) fn acquire() -> super::Outcome<Lease> {
        Ok(Lease)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Foreground,
    Background,
    Realtime,
    Sleeping,
}

impl Mode {
    fn allows_realtime_export(self) -> bool {
        matches!(self, Self::Foreground | Self::Realtime)
    }
}

#[test]
fn realtime_export_requires_foreground_or_reserved_mode() {
    assert!(Mode::Foreground.allows_realtime_export());
    assert!(Mode::Realtime.allows_realtime_export());
    assert!(!Mode::Background.allows_realtime_export());
    assert!(!Mode::Sleeping.allows_realtime_export());
}

#[derive(Default)]
pub(super) struct Realtime {
    mode: Mode,
    lease: Option<system::Lease>,
}

impl Realtime {
    pub(super) fn can_auto_connect(&self) -> bool {
        matches!(self.mode, Mode::Foreground | Mode::Realtime)
            && (self.lease.is_some() || system::available())
    }

    /// Enumeration may load a driver. Borrow the exclusive device slot only
    /// for the duration of an explicit refresh, including early error returns.
    #[cfg(all(target_os = "windows", feature = "asio"))]
    pub(super) fn enumerate<T>(&self, refresh: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
        let _lease = if self.lease.is_none() {
            Some(system::acquire()?)
        } else {
            None
        };
        refresh()
    }

    pub(super) fn acquire(&mut self) -> Outcome<()> {
        if self.mode == Mode::Sleeping {
            return Err((
                "busy",
                "Wake this session before using realtime devices.".into(),
            ));
        }
        if self.lease.is_none() {
            self.lease = Some(system::acquire()?);
        }
        Ok(())
    }

    pub(super) fn output<'a>(
        &mut self,
        output: &'a mut Option<Audio>,
        provider: &dyn Provider,
        state: &mut Status,
        pending: &mut Input,
        project: &crate::model::Project,
    ) -> Outcome<&'a mut Audio> {
        if let Some(audio) = output {
            return Ok(audio);
        }
        self.acquire()?;
        let mut audio = provider
            .open_output(&state.devices.settings, project)
            .map_err(|e| {
                state.audio_error = Some(e.clone());
                ("audio", e)
            })?;
        audio.live.attach(pending);
        Ok(output.insert(audio))
    }
}

impl Session {
    pub(super) fn recording_active(&self) -> bool {
        self.take.is_some() || self.recordings.is_recording()
    }

    pub(super) fn realtime_active(&self) -> bool {
        self.ports.has_connections() || self.realtime_processing()
    }

    // Idle MIDI ports still own the device lease. Only final managed shutdown
    // can release them after the remaining realtime work has finished.
    pub(super) fn realtime_processing(&self) -> bool {
        self.state.playing
            || self.export.realtime_pending()
            || self.separation.playing()
            || self.capture.is_some()
            || self.recording_active()
            || self.audio.as_ref().is_some_and(|a| a.live.has_notes())
    }

    pub(super) fn realtime_status(&self) -> Value {
        let blocked = self.managed_work_busy();
        json!({
            "mode": self.realtime.mode,
            "owns_devices": self.realtime.lease.is_some(),
            "active": self.realtime_active(),
            "recording": self.recording_active(),
            "can_sleep": blocked.is_none(),
            "sleep_blocked_by": blocked,
        })
    }

    pub(super) fn set_realtime_mode(&mut self, mode: &str) -> Outcome<Value> {
        let mode = match mode {
            "foreground" => Mode::Foreground,
            "background" => Mode::Background,
            "realtime" => Mode::Realtime,
            "sleeping" => Mode::Sleeping,
            _ => {
                return Err(invalid(
                    "Expected foreground, background, realtime or sleeping.",
                ));
            }
        };
        if mode == Mode::Sleeping
            && let Some(reason) = self.managed_work_busy()
        {
            return Err(("busy", reason));
        }
        if !mode.allows_realtime_export() && self.export.realtime_pending() {
            return Err(("busy", "Finish or cancel realtime export first.".into()));
        }
        if mode == Mode::Background && self.hosts.busy() {
            return Err(("busy", "A plugin start is pending.".into()));
        }
        if mode == Mode::Realtime && self.realtime.lease.is_none() {
            // Explicit preparation reserves the slot without opening streams.
            // A failed reservation must leave the old mode intact, even on wake.
            self.realtime.lease = Some(system::acquire()?);
        }
        self.realtime.mode = mode;
        self.release_idle_realtime();
        Ok(self.realtime_status())
    }

    pub(super) fn release_idle_realtime(&mut self) {
        if self.realtime.lease.is_none() || self.realtime.mode == Mode::Realtime {
            return;
        }
        // A headless engine may receive no requests after Play. Observe its
        // final report before deciding whether the output is still in use.
        if self.state.playing {
            self.refresh();
        }
        if self.realtime_active() {
            return;
        }
        // The last key-up clears control-side holds immediately. Keep the
        // foreground stream until a callback has consumed it and drained
        // delayed output. Explicit handoffs must still release the lease.
        if self.realtime.mode == Mode::Foreground
            && self.state.devices.output.is_some()
            && self.audio.as_mut().is_some_and(Audio::draining)
        {
            return;
        }
        self.release_idle_output();
        self.realtime.lease = None;
    }

    pub(super) fn release_idle_output(&mut self) {
        // Only a negotiated output owns a stream. A standalone live input
        // queue without an endpoint has no device to close.
        if self.state.devices.output.is_some()
            && let Some(mut audio) = self.audio.take()
        {
            audio.live.detach(&mut self.pending_midi);
            audio.finish_levels(&mut self.state.levels);
            self.state.devices.output = None;
            self.state.devices.active_bus_outputs.clear();
            self.state.peaks = [0.; 2];
            self.state.track_peaks.clear();
            self.state.modulation.clear();
        }
    }

    pub(super) fn check_realtime_command(&self, command: &Command) -> Outcome<()> {
        use Command::*;
        if self.export.realtime_pending()
            && (matches!(command, AudioRecording(r) if r.action == crate::model::devices::TakeAction::Start)
                || matches!(command, MidiRecording(r) if r.action == crate::model::live::RecordingAction::Start))
        {
            return Err((
                "busy",
                "Finish or cancel realtime export before recording.".into(),
            ));
        }
        if self.realtime.mode.allows_realtime_export() {
            return Ok(());
        }
        if self.export.realtime_request(command) {
            return Err((
                "busy",
                "Bring this session to the foreground before realtime export.".into(),
            ));
        }
        let starts_plugin = match command {
            EditAraClip { action, .. } => {
                matches!(action.as_str(), "open" | "open_embedded" | "enable")
            }
            ControlPluginHost {
                action: PluginHostAction::Start | PluginHostAction::Restart,
                ..
            }
            | ControlPluginEditor {
                action: PluginEditorAction::Open,
                ..
            }
            | ScanPlugin { .. } => true,
            QueueExports(batch) => batch.request_plugin_hosts,
            FreezeTrack {
                request_plugin_hosts,
                ..
            } => *request_plugin_hosts,
            RetryExport { job, .. } => self.export.needs_hosts(*job),
            _ => false,
        };
        if starts_plugin {
            return Err((
                "busy",
                "Bring this session to the foreground before starting plugins.".into(),
            ));
        }
        if self.realtime.mode == Mode::Sleeping
            && matches!(
                command,
                Play {}
                    | SetAudioInput { armed: true, .. }
                    | ConnectMidiPort { .. }
                    | MidiConsole { .. }
                    | ListAudioDevices {}
                    | ConfigureAudio { .. }
                    | ListMidiPorts {}
                    | DiscoverPlugins { .. }
                    | ExecuteAction { .. }
                    | PrepareMedia { .. }
                    | PreviewMediaRelink { .. }
                    | ApplyMediaRelink { .. }
                    | Separation(
                        crate::model::separation::Request::Start { .. }
                            | crate::model::separation::Request::Audition {
                                listen: Some(_),
                                ..
                            }
                    )
                    | ExportWav { .. }
                    | QueueExports(_)
                    | RetryExport { .. }
                    | Consolidate { .. }
                    | FreezeTrack { .. }
            )
        {
            return Err(("busy", "Wake this session before starting work.".into()));
        }
        Ok(())
    }
}
