//! Only the verified desktop reaches these operations. The role check is
//! additional to device ownership, per-request approval and script trust.
use super::*;
use crate::{
    api::{PluginEditorAction, PluginHostAction},
    model::{devices::TakeAction, live::RecordingAction},
};

const SEPARATION: &[&str] = &["files", "edit", "structure"];
const AUDIO_RECORDING: &[&str] = &["devices", "files", "edit"];

impl Session {
    pub(in crate::session) fn desktop_audio_access(&self, connection: u64) -> (bool, bool) {
        let Some(p) = self.participant(connection).filter(|p| p.desktop()) else {
            return (false, false);
        };
        (
            p.grant.needs(&["devices"]).is_ok(),
            p.grant.needs(AUDIO_RECORDING).is_ok(),
        )
    }

    pub(in crate::session) fn separation_epoch(&self, owner: u64) -> Option<u64> {
        if self.desktop_connection != Some(owner) {
            return None;
        }
        if self.managed.is_none() {
            return Some(0);
        }
        let p = self.participant(owner).filter(|p| p.desktop())?;
        p.grant.needs(SEPARATION).ok()?;
        Some(self.participants.desktop_epoch)
    }

    pub(in crate::session) fn desktop_media_access(&self, connection: u64) -> bool {
        self.participant(connection)
            .is_some_and(|p| p.desktop() && p.grant.needs(&["files"]).is_ok())
    }
}

impl Grant {
    fn needs(&self, keys: &[&str]) -> Outcome<()> {
        require(self.global() && keys.iter().all(|key| self.has(key)))
    }

    pub(super) fn check_local(&self, doc: &Document, command: &Command) -> Outcome<()> {
        use Command::*;
        match command {
            // Window preferences and action discovery are private to this desktop.
            CheckPluginExit { .. }
            | GetSettings {}
            | GetKeymaps(_)
            | SetKeymap(_)
            | ListActions { .. }
            | DescribeAction { .. }
            | GetActionsStatus { .. }
            | CancelAction { .. }
            | GetChanges { .. }
            | SubscribeEvents { .. }
            | UnsubscribeEvents { .. } => Ok(()),
            SetSettings { backups: None, .. } => Ok(()),
            Query { entity, .. } if entity == "actions" => Ok(()),

            Play {} => self.needs(&["transport", "devices"]),
            SetRealtimeMode { .. }
            | ListAudioDevices {}
            | ConfigureAudio { .. }
            | SetAudioInput { .. }
            | MidiInput(_)
            | ListMidiPorts {}
            | ConnectMidiPort { .. }
            | RememberMidiInput { .. }
            | DisconnectMidiPort { .. }
            | ReadMidiEvents { .. } => self.needs(&["devices"]),
            AudioRecording(request) => match request.action {
                TakeAction::Status | TakeAction::Cancel => self.needs(&["devices"]),
                TakeAction::Start | TakeAction::Stop => self.needs(AUDIO_RECORDING),
            },
            MidiRecording(request) => match request.action {
                RecordingAction::Status | RecordingAction::Cancel => self.needs(&["devices"]),
                RecordingAction::Start | RecordingAction::Stop | RecordingAction::Commit => {
                    self.needs(&["devices", "edit"])
                }
            },

            Separation(_) => self.needs(SEPARATION),
            EditAraClip { .. } => self.needs(&["plugins", "edit", "files"]),
            ControlPluginHost {
                action: PluginHostAction::SaveState,
                ..
            }
            | ControlPluginEditor {
                action: PluginEditorAction::EnableAutoSave,
                ..
            } => self.needs(&["plugins", "edit"]),
            ControlPluginHost { .. }
            | ControlPluginEditor { .. }
            | PlacePluginEditor { .. }
            | ListPlugins {}
            | ListPluginHosts {}
            | ListAraEditors {}
            | ListPluginEditors {}
            | ListPluginDevices {} => self.needs(&["plugins"]),
            SetPluginPaths { .. }
            | DiscoverPlugins { .. }
            | ScanPlugin { .. }
            | CancelPluginScan { .. } => self.needs(&["plugins", "files"]),
            Query { entity, .. } if entity == "parameters" => self.needs(&["plugins"]),
            GetParameter { address, .. } if address.starts_with("plugin:") => {
                self.needs(&["plugins"])
            }

            Query { entity, .. } if entity == "resources" => self.needs(&["files"]),
            QueueExports(batch) if batch.request_plugin_hosts => self.needs(&["files", "plugins"]),
            ExportWav { .. }
            | QueueExports(_)
            | CancelExport { .. }
            | RetryExport { .. }
            | ExportMidi { .. }
            | PreviewCurveImport(_)
            | ExportCurve(_)
            | CheckMedia { .. }
            | PrepareMedia { .. }
            | ReadMediaPeaks(_)
            | ReadMediaTransients(_)
            | ListResources { .. }
            | PreviewPurgeUnusedData { .. }
            | ListBackups {}
            | RecoverBackup { .. }
            | ListTemplates {}
            | SaveTemplate { .. }
            | NewFromTemplate { .. }
            | CollectProject { .. }
            | PackProject { .. }
            | SetSettings { .. } => self.needs(&["files"]),
            RelinkMediaLink { .. } | ProtectResource { .. } | ImportMidiControls { .. } => {
                self.needs(&["files", "edit"])
            }
            Consolidate { clips, .. }
                if crate::audio::ara::selection_requires_host(self.project(doc)?, clips) =>
            {
                self.needs(&["files", "edit", "structure", "plugins"])
            }
            ImportMidi { .. } | Consolidate { .. } | FreezeTrack { .. } => {
                self.needs(&["files", "edit", "structure"])
            }
            ReuseResource { id, instance, .. } => {
                self.needs(&["files", "edit", "structure"])?;
                if let Some(crate::api::ResourceInstance::Curve(curve)) = instance {
                    self.check_curves(
                        self.project(doc)?,
                        &[crate::model::curves::CurveChange::AddInstance {
                            instance: curve.clone(),
                        }],
                    )?;
                }
                if id.starts_with("plugin_state:") {
                    self.needs(&["plugins"])?;
                }
                Ok(())
            }
            PurgeUnusedData { .. } => self.needs(&["files", "edit", "structure", "undo", "manage"]),
            _ => self.direct_edit(doc, command, true),
        }
    }

    // Resolve the actual built-in handler from the engine catalog. An action
    // name, UI hint or client-supplied origin never confers authority.
    pub(super) fn action_command(
        &self,
        info: &Value,
        arguments: Option<&Value>,
        revision: u64,
    ) -> Outcome<Option<Command>> {
        if info["kind"] != "builtin" {
            // Scripts and macros may produce further commands after dispatch.
            // Their independent manifest and runtime checks still apply.
            self.needs(OWNER_CAPABILITIES)?;
            return Ok(None);
        }
        let handler = info["handler"].as_str().ok_or_else(denied)?;
        match handler {
            "keyboard" | "workspace" => {}
            "tap_tempo" => {
                if arguments.is_some_and(|args| args["mode"] == "apply") {
                    self.needs(&["edit", "structure"])?;
                }
            }
            "project_edit" | "selection_edit" | "note_clipboard" => self.needs(&["edit"])?,
            "timed_midi" | "midi_input" => self.needs(&["devices"])?,
            op => {
                let mut request =
                    crate::model::command(op, arguments.cloned().unwrap_or_else(|| json!({})))
                        .map_err(invalid)?;
                if info["inputSchema"]["properties"].get("revision").is_some()
                    && request.get("revision").is_none()
                    && (!matches!(op, "audio_recording" | "midi_recording")
                        || matches!(
                            request["action"].as_str(),
                            Some("start" | "stop" | "commit")
                        ))
                {
                    request["revision"] = revision.into();
                }
                return serde_json::from_value(request)
                    .map(Some)
                    .map_err(|_| denied());
            }
        }
        Ok(None)
    }
}

#[test]
fn clear_mute_solo_requires_global_edit_access() {
    let project = crate::format::parse(
        "velto 1\ntitle \"Mix\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish",
    )
    .unwrap();
    let info = crate::session::automation::Runtime::default()
        .describe("velto.clear_mute_solo", false)
        .unwrap();
    for (role, tracks, allowed) in [
        ("viewer", vec![], false),
        ("contributor", vec!["a".to_owned()], false),
        ("editor", vec![], true),
    ] {
        let grant = Grant::for_project(Some(&project), role, &tracks, None).unwrap();
        let result = grant.action_command(&info, None, 1);
        if allowed {
            assert!(result.unwrap().is_none());
        } else {
            assert!(matches!(result, Err(("denied", _))));
        }
    }
}

#[test]
fn separation_requires_global_desktop_grants_and_rejects_nested_requests() {
    let text = "velto 1 id synthetic\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish";
    let doc = Document {
        file: "fixture.velto".into(),
        project: Some(crate::format::parse(text).unwrap()),
        revision: 1,
        source: text.into(),
        error: None,
    };
    let request = json!({"op":"separation","action":"status","job":"one"});
    let command: Command = serde_json::from_value(request.clone()).unwrap();
    for (actor, tracks, keys, allowed) in [
        (actors::DESKTOP_ID, vec![], SEPARATION, true),
        ("other", vec![], SEPARATION, false),
        (actors::DESKTOP_ID, vec!["a".to_owned()], SEPARATION, false),
        (actors::DESKTOP_ID, vec![], &["files", "edit"][..], false),
        (
            actors::DESKTOP_ID,
            vec![],
            &["structure", "edit"][..],
            false,
        ),
        (
            actors::DESKTOP_ID,
            vec![],
            &["files", "structure"][..],
            false,
        ),
    ] {
        let keys = keys.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let participant = Participant {
            actor_id: actor.into(),
            actor: "Test".into(),
            session_id: "session".into(),
            client_id: "one".into(),
            grant: Grant::new(&doc, "owner", &tracks, Some(&keys)).unwrap(),
        };
        assert_eq!(
            participant.check_draft_command(&doc, &command).is_ok(),
            allowed
        );
        assert!(
            participant
                .grant
                .check_edits(&doc, std::slice::from_ref(&request))
                .is_err()
        );
    }
}
