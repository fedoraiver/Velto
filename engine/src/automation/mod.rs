//! Control-thread automation. Workers have no reference to the live session.
mod common_edits;
mod context;
mod events;
mod input;
mod keyboard;
mod keymaps;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod performance_tests;
mod registry;
#[cfg(test)]
mod score_tests;
mod selection;
mod tap_tempo;
mod timed_midi;

use super::{Command, Outcome, PathBuf, Session, Value, api, invalid, json};
use crate::model::TAP_TEMPO;
use crate::scripts;
use input::Trigger;
use std::{
    collections::{HashMap, VecDeque},
    time::Instant,
};

const TOPICS: &[&str] = &[
    "project",
    "track",
    "note",
    "clip",
    "media",
    "selection",
    "transport",
    "focus",
    "action",
    "settings",
    "export",
    "registry",
    "ui",
];
const PERMISSIONS: &[&str] = &[
    "project.read",
    "selection.read",
    "project.write",
    "resources.purge",
    "templates.read",
    "plugins.read",
    "plugins.write",
    "windows.control",
    "templates.write",
    "backups.read",
    "files.read",
    "files.write",
    "media.read",
    "transport.read",
    "transport.write",
    "devices.read",
    "devices.write",
    "audio.input",
    "audio.record",
    "ui.read",
    "ui.write",
    "keyboard.write",
    "midi.write",
    "graph.read",
    "events.read",
    "actions.invoke",
    "exports.write",
];

pub(super) fn capabilities() -> Value {
    let windows = cfg!(all(windows, target_arch = "x86_64"));
    let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    let editor_api = if windows {
        "win32_embedded"
    } else if mac {
        "cocoa_embedded"
    } else {
        "unavailable"
    };
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let vst3_editor = crate::plugins::host::macos_editor_ready();
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let vst3_editor = windows;
    let platform = if mac {
        "macos_arm64"
    } else if windows {
        "windows_x64"
    } else {
        "unsupported"
    };
    let mut caps = json!({"version":1,"permissions":PERMISSIONS,"topics":TOPICS,"conditions":crate::model::conditions::KEYS,
    "query":["tracks","media","clips","patterns","resources","notes","nodes","actions","parameters","automation","curve_sources","curve_instances","curve_points","curve_presets"],"scopes":["instance","pattern"],
    "selection":selection::FIELDS,"script_preview":true,
    "parameter_macros":{"operation":"edit_parameter_macro","address":"macro:<id>",
        "actions":["add","rename","delete","bind","remap","unbind"],
        "value":"set_parameter","range":[0,1],"automatable":false,
        "max_macros":crate::model::parameter_macros::MAX_MACROS,
        "max_targets":crate::model::parameter_macros::MAX_TARGETS,
        "plugin_binding":"macro_binding_id","write":"project.write","plugin_write":"plugins.write"},
    "modulation":{"operation":"edit_modulation","read":"project.read","write":"project.write",
        "max_nodes":crate::model::modulation::MAX_NODES,"max_connections":crate::model::modulation::MAX_CONNECTIONS},
    "vcas":{"operation":"edit_vca","actions":["create","update","delete"],"read":"project.read",
        "write":"project.write","max_groups":crate::model::vca::MAX_VCAS,"gain_address":"vca:<id>:gain"},
    "mix_snapshots":{"operation":"edit_mix_snapshot","actions":["save","rename","recall","delete"],
        "read":"project.read","write":"project.write","max_snapshots":crate::model::mix_snapshots::MAX_SNAPSHOTS,
        "max_tracks":crate::model::mix_snapshots::MAX_TRACKS,"max_name_bytes":crate::model::mix_snapshots::MAX_NAME_BYTES},
    "track_versions":{"operation":"edit_track_version","actions":["create","duplicate","activate","rename","delete"],
        "max_versions":crate::model::track_versions::MAX_VERSIONS,"read":"project.read","write":"project.write"},
    "track_groups":{"operation":"edit_track","action":"group","links":crate::model::track_groups::Link::ALL,
        "query":"tracks","filter":"track_group","read":"project.read","write":"project.write"},
    "time_snap":{"settings":"desktop.snap_mode","modes":crate::model::time_snap::SnapMode::ALL,
        "context":["grid","snap_mode","snap","snap_bypassed"],"unit":"beats","read":"ui.read",
        "magnet_points":crate::model::time_snap::TimeSnap::MAGNET_POINTS}});
    caps["midi_chain"] = json!({"operation":"set_midi_chain","read":"project.read","write":"project.write",
        "max_processors":crate::model::midi_chain::MAX_PROCESSORS,"controllers":crate::model::midi_chain::CONTROLLERS});
    caps["key_maps"] = json!({"operation":"set_key_map","scopes":["track","instance"],"read":"project.read","write":"project.write",
        "instance_read":"plugins.read","instance_write":"plugins.write"});
    caps["devices"] = json!({"list":"devices.read","configure":"devices.write","arm_and_monitor":"audio.input","requires_engine_opt_in":true,
        "trusted_desktop":["configure_audio","set_audio_input","audio_recording","list_midi_ports","connect_midi_port","remember_midi_input","disconnect_midi_port","midi_console","read_midi_events","midi_input","midi_recording"],
        "recording":{"action":"velto.audio_recording","permission":"audio.record","requires_armed_connection":true}});
    caps["keyboard"] = json!({"actions":["keyboard.activate_layer","keyboard.create_layer","keyboard.bind","velto.set_keymap"],
        "presets":{"query":"get_keymaps","write":"set_keymap","schema":crate::model::keyboard::presets::SCHEMA},
        "read":"ui.read","activate":"ui.write","persist":"keyboard.write"});
    caps["midi_learn"] = json!({"settings":"desktop.midi_bindings","input":"read_midi_events",
        "sources":["note","cc"],"targets":["action","parameter"],"requires_focused_desktop":true,
        "max_bindings":crate::model::midi_learn::MAX_BINDINGS,"max_actions_per_page":crate::model::midi_learn::MAX_ACTIONS,
        "idle_ms":crate::model::midi_learn::IDLE_MS});
    caps["midi"] = json!({"actions":["midi.play_note","midi.cancel"],"permission":"midi.write","clock":"time_us",
        "recording":{"action":"midi.recording","script_actions":["commit"],"overlap":["merge","replace"]},
        "max_notes":timed_midi::LIMIT,"max_delay_ms":timed_midi::MAX_MS,"max_duration_ms":timed_midi::MAX_MS});
    caps["chain_presets"] = json!({"operations":["list_chain_presets","save_chain_preset","preview_chain_preset","apply_chain_preset"],
        "linear_only":true,"native_load":false,"skip_optional":crate::model::chain_presets::SKIP});
    caps["plugin_devices"] = json!({"formats":["vst3","clap","vst2"],"operations":["list_plugin_devices","list_plugin_editors","edit_plugin_device","set_instrument_parts"],
        "instrument_parts":{"channels":16,"output":"positive_u32","owner_output":1,"mixer_insert":"annotation","external_audio_input":false,
            "requires":["first_slot_instrument","midi_channels","available_outputs"]},
        "read":["project.read","plugins.read"],"write":["project.write","plugins.write"],
        "native_load":false,"native_gui":false});
    caps["plugin_hosts"] = json!({"formats":{"vst3":{"editor":vst3_editor,"dynamic_buses":true,
            "bus_layout":"vst3_negotiated_buses","requires_bridge":true},
        "vst2":{"dynamic_buses":true,"bus_layout":"vst2_pin_pairs","final_unpaired_pin":"mono",
            "platform":platform,"editor":windows || mac,"editor_api":editor_api,"requires_bridge":false,
            "main":"stereo_f32","notes":"midi","event_output":false},
        "clap":{"api":"1.x","editor":windows || mac,"editor_api":editor_api,
            "dynamic_buses":true,"bus_layout":"clap_audio_ports","requires_bridge":false,"main":"stereo_f32",
            "native_audio_channels_per_port":[1,2],"notes":"first_compatible_clap_note_or_midi1_input_for_instruments","offline":"requires_clap.render","state":"clap.state","event_output":false}},
        "operations":["list_plugin_hosts","control_plugin_host"],"native_load":"local_confirmation","trusted_desktop":["start","restart"],
        "actions":["start","stop","restart","save_state"],"routing":{"operation":"edit_routing",
            "auxiliary_address":"positive_u32","transport":"routed_buses_only","realtime_budget":"host_validated",
            "input":"track:insert[:bus]","output":"insert:bus","write":["project.write","plugins.write"]},
        "isolation":["chain","instance"],"editor_grant":false,"script_control":false});
    caps["plugin_trust"] = json!({"supported":cfg!(all(windows,target_arch="x86_64")),"desktop_only":["list_plugin_trust","revoke_plugin_trust"],"grant":"native_confirmation","project_history":false});
    caps["plugin_editor"] = json!({"operation":"control_plugin_editor","formats":["vst3","clap","vst2"],
        "clients":["gui","cli"],"trusted_desktop":["open"],"requires":["instance","generation","editor_supported"],
        "actions":["open","focus","close","enable_auto_save","disable_auto_save"],
        "auto_save":{"formats":["vst3"],"default":false,"approval":"local_confirmation","scope":"open_view",
            "requires":["instance","generation","can_auto_save"],"triggers":["focus_loss","explicit_close"]}});
    caps["plugin_discovery"] = json!({"formats":["vst3","clap","vst2"],"supported":windows || mac,
        "operations":["list_plugins","discover_plugins","scan_plugin","cancel_plugin_scan","set_plugin_paths"],"native_scan":"local_confirmation",
        "trusted_desktop":["discover_plugins","scan_plugin","set_plugin_paths"],"desktop_only":["set_plugin_paths"]});
    caps["plugin_parameters"] = json!({"version":crate::model::parameters::Definition::VERSION,
        "binding":"explicit_offline_fixture","address":"plugin:<instance_id>:<key>",
        "offline_mapping":{"version":1,"binding":"local_startup","write_route":"write_source"},
        "clap_automation":{"address":"plugin:<instance_id>:clap_<param_id>","operation":"edit_curves","unit":"normalized","base":"host_start"},
        "vst2_automation":{"address":"plugin:<instance_id>:vst2_<index>","operation":"edit_curves","unit":"normalized","base":"host_start"},
        "vst3_automation":{"address":"plugin:<instance_id>:vst3_<ParamID>","operation":"edit_curves","unit":"normalized","base":"host_start"},
        "native_window":{"provider":"window","permission":"windows.control","scope":"approved_vst3_editor",
            "binding":"--adapter-access","selector":"AutomationId","pattern":"RangeValue","max_fields":1,"writable":false,"realtime":false},
        "window":{"permission":"windows.control","scope":"offline_editor","per_field":true,"realtime":false},
        "read":["project.read","plugins.read"],"write":["project.write","plugins.write"],
        "types":["number","integer","boolean","enum","string","curve","array"],
        "edit":{"operation":"edit_plugin_parameter","version":crate::model::parameters::ParameterChange::VERSION},
        "max_edits":super::plugin_history::parameters::MAX_EDITS});
    if mac {
        caps["plugin_devices"]["formats"] = json!(["vst3", "clap", "vst2", "auv2", "auv3"]);
        for key in ["auv2", "auv3"] {
            caps["plugin_hosts"]["formats"][key] = json!({
                "platform":"macos_arm64","supported":mac,"requires_bridge":false,
                "requires_successful_scan":true,"editor":false,"ara":false,"dynamic_buses":true,
                "bus_layout":"audio_unit_buses","native_audio_channels_per_bus":[1,2],
                "main":"stereo_f32","state":"component_v1","event_output":false
            });
            caps["plugin_parameters"][format!("{key}_automation")] = json!({
                "address":format!("plugin:<instance_id>:{key}_<param_id>"),
                "operation":"edit_curves","unit":"normalized","base":"host_start","max_id":u32::MAX - 1
            });
        }
        caps["plugin_discovery"]["formats"] = json!(["vst3", "clap", "vst2", "auv2", "auv3"]);
        caps["plugin_discovery"]["audio_units"] = json!({
            "source":"macos_registry","default_roots_only":true,
            "fingerprint":"registration_metadata_sha256","directory_scan":false
        });
    }
    caps["piano_overlay"] = json!({"action":"ui.piano_overlay","permission":"ui.write","max_marks":crate::model::MAX_PIANO_MARKS});
    caps["limits"] = json!({"page":500,"edits":8192,"events":events::HISTORY,"event_reads":scripts::events::MAX_READS,
        "script_event_page":scripts::events::MAX_PAGE,"concurrent_jobs":4,"export_jobs":crate::model::MAX_EXPORT_JOBS,"concurrent_exports":1,"live_voices":crate::audio::live::POLYPHONY});
    caps["workers"] = json!(["python", "rust_wasm", "rust_native", "rust_process"]);
    caps["rust_extensions"] = json!({"abi":1,"activation":"on_action","approval":"local_manifest_sha256","native_in_process":windows || mac});
    if mac {
        let editor = &mut caps["plugin_editor"];
        if !vst3_editor {
            editor["formats"] = json!(["clap", "vst2"]);
        }
        editor["trusted_desktop"] = json!([]);
        editor["actions"] = json!(["open", "focus", "close"]);
        editor["auto_save"]["formats"] = json!([]);
    }
    caps
}

#[test]
fn combined_capabilities_keep_project_controls_and_host_permissions() {
    let caps = capabilities();
    for (key, operation) in [
        ("parameter_macros", "edit_parameter_macro"),
        ("modulation", "edit_modulation"),
        ("vcas", "edit_vca"),
        ("mix_snapshots", "edit_mix_snapshot"),
        ("track_versions", "edit_track_version"),
        ("track_groups", "edit_track"),
        ("midi_chain", "set_midi_chain"),
    ] {
        assert_eq!(caps[key]["operation"], operation, "{key}");
        assert_eq!(caps[key]["write"], "project.write", "{key}");
    }
    assert_eq!(caps["plugin_trust"]["project_history"], false);
    assert_eq!(caps["midi"]["permission"], "midi.write");
    assert_eq!(caps["midi_learn"]["input"], "read_midi_events");
    assert!(
        caps["devices"]["trusted_desktop"]
            .as_array()
            .unwrap()
            .contains(&json!("midi_console"))
    );
    assert_eq!(caps["parameter_macros"]["plugin_write"], "plugins.write");
    assert_eq!(caps["chain_presets"]["native_load"], false);
    assert_eq!(caps["plugin_hosts"]["native_load"], "local_confirmation");
    assert_eq!(caps["plugin_hosts"]["script_control"], false);
    assert_eq!(caps["plugin_devices"]["native_gui"], false);
    assert_eq!(caps["plugin_editor"]["operation"], "control_plugin_editor");
    assert_eq!(
        caps["plugin_discovery"]["native_scan"],
        "local_confirmation"
    );
    assert_eq!(
        caps["plugin_parameters"]["binding"],
        "explicit_offline_fixture"
    );
    assert_eq!(caps["piano_overlay"]["permission"], "ui.write");
    assert_eq!(caps["limits"]["concurrent_exports"], 1);
    assert_eq!(caps["workers"][0], "python");
    assert_eq!(caps["rust_extensions"]["approval"], "local_manifest_sha256");
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
#[test]
fn macos_native_capabilities_do_not_advertise_unavailable_editors() {
    let caps = capabilities();
    assert_eq!(caps["plugin_discovery"]["supported"], true);
    assert_eq!(caps["rust_extensions"]["native_in_process"], true);
    let formats = &caps["plugin_hosts"]["formats"];
    assert_eq!(formats["vst2"]["platform"], "macos_arm64");
    for name in ["vst2", "clap"] {
        assert_eq!(formats[name]["editor"], true);
        assert_eq!(formats[name]["editor_api"], "cocoa_embedded");
    }
    assert_eq!(formats["vst3"]["editor"], false);
    assert_eq!(caps["plugin_editor"]["trusted_desktop"], json!([]));
    assert_eq!(
        caps["plugin_editor"]["actions"],
        json!(["open", "focus", "close"])
    );
    assert_eq!(caps["plugin_hosts"]["editor_grant"], false);
}

#[test]
fn plugin_capabilities_list_formats_without_a_single_format_hint() {
    let caps = capabilities();
    let cocoa = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    for key in ["plugin_editor", "plugin_discovery"] {
        let expected = if cocoa && key == "plugin_discovery" {
            json!(["vst3", "clap", "vst2", "auv2", "auv3"])
        } else if cocoa && key == "plugin_editor" {
            json!(["clap", "vst2"])
        } else {
            json!(["vst3", "clap", "vst2"])
        };
        assert_eq!(caps[key]["formats"], expected);
        assert!(caps[key].get("format").is_none());
    }
    assert_eq!(
        caps["plugin_editor"]["auto_save"]["formats"],
        if cocoa { json!([]) } else { json!(["vst3"]) }
    );
}

#[test]
fn audio_unit_capabilities_separate_offline_edits_from_platform_hosting() {
    let caps = capabilities();
    let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    for key in ["auv2", "auv3"] {
        let has = |section: &str| {
            caps[section]["formats"]
                .as_array()
                .unwrap()
                .contains(&json!(key))
        };
        assert_eq!(has("plugin_devices"), mac);
        assert!(!has("plugin_editor"));
        assert_eq!(has("plugin_discovery"), mac);
        let host = &caps["plugin_hosts"]["formats"][key];
        if !mac {
            assert!(host.is_null());
            assert!(caps["plugin_parameters"][format!("{key}_automation")].is_null());
            continue;
        }
        assert_eq!(host["supported"], true);
        assert_eq!(host["editor"], false);
        assert_eq!(host["requires_successful_scan"], true);
        assert_eq!(
            caps["plugin_parameters"][format!("{key}_automation")]["address"],
            format!("plugin:<instance_id>:{key}_<param_id>")
        );
    }
}

#[test]
fn plugin_capabilities_separate_bus_addresses_layouts_and_host_budgets() {
    let caps = capabilities();
    let hosts = &caps["plugin_hosts"];
    let routing = &hosts["routing"];
    for (key, layout) in [
        ("vst2", "vst2_pin_pairs"),
        ("vst3", "vst3_negotiated_buses"),
        ("clap", "clap_audio_ports"),
    ] {
        let format = &hosts["formats"][key];
        assert_eq!(format["dynamic_buses"], true);
        assert_eq!(format["bus_layout"], layout);
        for field in ["auxiliary_buses", "auxiliary_inputs", "auxiliary_outputs"] {
            assert!(format.get(field).is_none() && routing.get(field).is_none());
        }
    }
    assert_eq!(routing["auxiliary_address"], "positive_u32");
    assert_eq!(routing["transport"], "routed_buses_only");
    assert_eq!(routing["realtime_budget"], "host_validated");
    assert_eq!(routing["write"], json!(["project.write", "plugins.write"]));
    let parts = &caps["plugin_devices"]["instrument_parts"];
    assert_eq!(parts["output"], "positive_u32");
    assert_eq!(parts["owner_output"], 1);
    assert!(parts.get("outputs").is_none());
}

fn denied() -> (&'static str, String) {
    ("denied", "Action unavailable or permission denied.".into())
}
fn has(info: &Value, permission: &str) -> bool {
    info["permissions"]
        .as_array()
        .is_some_and(|v| v.iter().any(|p| p == permission))
}

fn can_read_transients(info: &Value) -> bool {
    ["project.read", "media.read", "files.read"]
        .iter()
        .all(|permission| has(info, permission))
}

fn check_script_resource(info: &Value, command: &Command) -> Outcome<()> {
    if let Command::ReuseResource {
        instance: Some(api::ResourceInstance::Curve(instance)),
        ..
    } = command
        && instance.target.starts_with("plugin:")
        && !has(info, "plugins.write")
    {
        return Err(denied());
    }
    Ok(())
}

#[test]
fn script_curve_reuse_requires_plugin_write_only_for_plugin_targets() {
    let plain =
        json!({"permissions":["actions.invoke","project.read","project.write","plugins.read"]});
    let granted =
        json!({"permissions":["actions.invoke","project.read","project.write","plugins.write"]});
    let reuse = |target: &str| -> Command {
        serde_json::from_value(json!({
            "op":"reuse_resource","revision":9,"id":"curve_source:shape","version":"retained",
            "instance":{"id":"lane","source":"shape","start":0,"length":2,"target":target,
                "transform":{"id":"range","from":0,"to":1}}
        }))
        .unwrap()
    };
    for target in ["plugin:fx:vst3_42", "plugin:fx:clap_3", "plugin:fx:vst2_1"] {
        let command = reuse(target);
        assert_eq!(
            check_script_resource(&plain, &command).unwrap_err().0,
            "denied"
        );
        check_script_resource(&granted, &command).unwrap();
    }
    check_script_resource(&plain, &reuse("track:keys:gain")).unwrap();
}

fn check_plugin_edits(session: &Session, info: &Value, edits: &[Value]) -> Outcome<()> {
    if has(info, "plugins.write") {
        if !has(info, "windows.control") {
            for edit in edits {
                if matches!(
                    edit["op"].as_str(),
                    Some("set_parameter" | "edit_plugin_parameter")
                ) && let Some(address) = edit["address"].as_str()
                    && address.starts_with("plugin:")
                {
                    session.check_script_parameter(address)?;
                }
            }
        }
        return Ok(());
    }
    if edits.iter().any(|edit| {
        edit["op"] == "set_instrument_parts"
            || edit["op"] == "edit_network"
            || edit["op"] == "edit_plugin_device"
            || edit["op"] == "set_key_map" && !edit["instance"].is_null()
            || edit["op"] == "edit_plugin_parameter"
            || edit["op"] == "set_parameter"
                && edit["address"]
                    .as_str()
                    .is_some_and(|a| a.starts_with("plugin:"))
    }) {
        return Err(denied());
    }
    // A shared source or linked driver can alter a VST3 queue without naming
    // the plug-in in the edit. Compare the resolved lanes before publication.
    if let Some(p) = session.doc.project.as_ref() {
        if edits.len() > 8192 {
            return Err(invalid("Use at most 8192 edits per transaction."));
        }
        if edits
            .iter()
            .any(|e| changes_plugin_routing(p, e) || macro_requires_plugin_write(p, e))
        {
            return Err(denied());
        }
        let protected = p
            .curves
            .instances
            .iter()
            .any(|i| i.target.starts_with("plugin:"));
        let mut staged = None;
        for (index, edit) in edits
            .iter()
            .filter(|e| e["op"] == "edit_curves")
            .enumerate()
        {
            if index >= 128 {
                return Err(invalid("Too many curve edits for one transaction."));
            }
            if !protected
                && !edit["changes"].as_array().is_some_and(|changes| {
                    changes.iter().any(|c| {
                        [&c["target"], &c["instance"]["target"]]
                            .iter()
                            .any(|a| a.as_str().is_some_and(|s| s.starts_with("plugin:")))
                    })
                })
            {
                continue;
            }
            let current = staged.as_ref().unwrap_or(&p.curves);
            let changes = serde_json::from_value(edit["changes"].clone())
                .map_err(|e| invalid(e.to_string()))?;
            let next = current.edited(p, changes).map_err(invalid)?;
            let mut old = current
                .instances
                .iter()
                .filter(|i| i.target.starts_with("plugin:"));
            for i in next
                .instances
                .iter()
                .filter(|i| i.target.starts_with("plugin:"))
            {
                if old.next() != Some(i)
                    || current.effective_source(i).map_err(invalid)?
                        != next.effective_source(i).map_err(invalid)?
                {
                    return Err(denied());
                }
            }
            if old.next().is_some() {
                return Err(denied());
            }
            staged = Some(next);
        }
    }
    Ok(())
}

fn macro_requires_plugin_write(p: &crate::model::Project, edit: &Value) -> bool {
    let protected = |address: &str| {
        address.starts_with("plugin:")
            || (address.starts_with("send:")
                && changes_plugin_routing(p, &json!({"op":"set_parameter","address":address})))
    };
    let id = match edit["op"].as_str() {
        Some("set_parameter") => edit["address"]
            .as_str()
            .and_then(|a| a.strip_prefix("macro:")),
        Some("edit_parameter_macro") => {
            if edit["change"]["address"].as_str().is_some_and(protected) {
                return true;
            }
            edit["change"]["id"].as_str()
        }
        _ => None,
    };
    id.and_then(|id| p.parameter_macros.iter().find(|m| m.id == id))
        .is_some_and(|m| m.uses_plugins() || m.targets.iter().any(|t| protected(&t.address)))
}

fn changes_plugin_routing(p: &crate::model::Project, e: &Value) -> bool {
    use crate::model::routing::{SendRoute, Tap};
    let inlet = |target: &str| {
        let Some((track, slot)) = target.split_once(':') else {
            return false;
        };
        let slot = slot.split(':').next().unwrap();
        p.tracks
            .iter()
            .any(|t| t.id == track && t.inserts.iter().any(|s| s.id == slot && s.device.is_some()))
    };
    let protected = |s: &SendRoute| matches!(s.tap, Tap::Output { .. }) || inlet(&s.target);
    if e["op"] == "set_parameter" {
        return e["address"]
            .as_str()
            .and_then(|a| SendRoute::resolve(p, a))
            .is_some_and(|(_, s)| protected(s));
    }
    if e["op"] == "edit_track" && matches!(e["action"].as_str(), Some("delete" | "duplicate")) {
        return p.tracks.iter().any(|t| {
            e["track"] == t.id
                && (t.sends.iter().any(protected)
                    || e["action"] == "delete" && t.inserts.iter().any(|s| s.device.is_some()))
        });
    }
    e["op"] == "edit_routing"
        && e["kind"] == "send"
        && (e["tap"].as_str().is_some_and(|s| s.contains(':'))
            || e["target"].as_str().is_some_and(inlet)
            || p.tracks.iter().any(|t| {
                e["track"] == t.id && t.sends.iter().any(|s| e["id"] == s.id && protected(s))
            }))
}

#[cfg(test)]
fn plugin_permission_session(source: &str) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("automation.velto");
    std::fs::write(&path, source).unwrap();
    let session = Session::open(
        path.canonicalize().unwrap(),
        dir.path().join("settings.json"),
    );
    assert_eq!(session.doc.error, None);
    (dir, session)
}

#[test]
fn instrument_parts_require_explicit_plugin_write_in_scripts_and_macros() {
    let (_dir, session) = plugin_permission_session(
        "velto 1\ntitle \"Parts\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish",
    );
    let edit = json!({"op":"set_instrument_parts","instance":"rack","parts":[]});
    let plain = json!({"permissions":["project.write"]});
    let granted = json!({"permissions":["project.write","plugins.write"]});
    assert_eq!(
        check_plugin_edits(&session, &plain, std::slice::from_ref(&edit))
            .unwrap_err()
            .0,
        "denied"
    );
    check_plugin_edits(&session, &granted, &[edit]).unwrap();
    let actions = registry::builtin();
    let action = &actions["velto.set_instrument_parts"].info;
    assert_eq!(action["permissions"], granted["permissions"]);
    assert_eq!(action["undo"], "single");
}

#[test]
fn key_map_script_grants_distinguish_tracks_from_instances() {
    let (_dir, session) = plugin_permission_session(
        "velto 1\ntitle \"Maps\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish",
    );
    let plain = json!({"permissions":["project.write"]});
    let granted = json!({"permissions":["project.write","plugins.write"]});
    let mut edit = json!({"op":"set_key_map","track":"a","map":{"keys":[]}});
    check_plugin_edits(&session, &plain, std::slice::from_ref(&edit)).unwrap();
    edit["instance"] = json!("synth");
    assert_eq!(
        check_plugin_edits(&session, &plain, std::slice::from_ref(&edit))
            .unwrap_err()
            .0,
        "denied"
    );
    check_plugin_edits(&session, &granted, &[edit]).unwrap();
    let actions = registry::builtin();
    let action = &actions["velto.set_key_map"].info;
    assert_eq!(action["permissions"], json!(["project.write"]));
    assert_eq!(action["undo"], "single");
    assert_eq!(action["expose_to_mcp"], true);
}

#[cfg(test)]
#[test]
fn native_bus_edits_and_gain_require_plugin_write() {
    let source = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nsend key post b:slot 0\nend\ntrack b \"B\"\ninsert slot 0\nend\nplugin_device fx b slot vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish";
    let (_dir, session) = plugin_permission_session(source);
    let plain = json!({"permissions":["project.write"]});
    let granted = json!({"permissions":["project.write","plugins.write"]});
    for edit in [
        json!({"op":"edit_track","track":"b","action":"delete"}),
        json!({"op":"edit_routing","track":"a","action":"delete","kind":"send","id":"key"}),
        json!({"op":"edit_routing","track":"a","action":"add","kind":"send","target":"b:slot:64"}),
        json!({"op":"edit_routing","track":"b","action":"add","kind":"send","tap":"slot:128","target":"a"}),
        json!({"op":"set_parameter","address":"send:a:key:gain","value":-4}),
    ] {
        assert_eq!(
            check_plugin_edits(&session, &plain, std::slice::from_ref(&edit))
                .unwrap_err()
                .0,
            "denied"
        );
        check_plugin_edits(&session, &granted, &[edit]).unwrap();
    }
    check_plugin_edits(
        &session,
        &plain,
        &[json!({"op":"edit_routing","track":"a","action":"add","kind":"send","target":"b"})],
    )
    .unwrap();
}

#[cfg(test)]
#[test]
fn plugin_curve_edits_require_permission_even_through_a_shared_source() {
    let source = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 2\ntrack keys \"Keys\"\ninsert slot 0\nend\nplugin_device fx keys slot vst3 0123456789ABCDEF0123456789ABCDEF - on\ncurve_source shared 1\ncurve_point shared a 0 0 linear\ncurve_instance linked shared 0 2 plugin:fx:vst3_42 wet 0 1\nfinish";
    let (_dir, session) = plugin_permission_session(source);
    let edits = [
        json!({"op":"edit_curves","changes":[{"action":"replace_range","source":"shared",
        "start":0,"end":1,"points":[{"id":"b","beat":0,"value":0.7}]}]}),
    ];
    let info = json!({"permissions":["project.write"]});
    assert_eq!(
        check_plugin_edits(&session, &info, &edits).unwrap_err().0,
        "denied"
    );
    let info = json!({"permissions":["project.write","plugins.write"]});
    check_plugin_edits(&session, &info, &edits).unwrap();
}
pub(super) struct Invocation {
    pub id: String,
    pub input: Option<api::ActionInput>,
    pub preview: bool,
    pub arguments: Value,
    pub revision: Option<u64>,
    pub selection: Option<Value>,
    pub window: Option<String>,
    pub ui: Option<Value>,
    pub origin: String,
}
struct Task {
    targets: Option<common_edits::Targets>,
    armed_connection: Option<u64>,
    worker: Option<scripts::Job>,
    status: Value,
    info: Value,
    trigger: Trigger,
    cause: events::Cause,
    catalog: u64,
    stop_epoch: u64,
}
#[derive(Default)]
pub(super) struct WindowViews {
    entries: HashMap<String, (Instant, Value, Option<u64>)>,
    focus: Option<String>,
}

pub(super) struct Runtime {
    started: Instant,
    history: input::History,
    timed: timed_midi::Queue,
    registry: registry::Catalog,
    path: Option<PathBuf>,
    stamp: String,
    catalog: u64,
    pub(super) input_catalog: Option<u64>,
    registry_error: Option<String>,
    rust_approval: Option<String>,
    reload_at: Instant,
    events: VecDeque<events::Record>,
    delta: Vec<(&'static str, Value)>,
    submitting: Option<events::Cause>,
    exports: HashMap<u64, events::Cause>,
    subscriptions: HashMap<u64, events::Subscription>,
    pub(super) cursor: u64,
    next: u64,
    views: WindowViews,
    private_windows: bool,
    jobs: VecDeque<Task>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            history: Default::default(),
            timed: Default::default(),
            registry: registry::builtin(),
            path: None,
            stamp: String::new(),
            catalog: 1,
            input_catalog: None,
            registry_error: None,
            rust_approval: None,
            reload_at: Instant::now(),
            events: VecDeque::new(),
            delta: Vec::new(),
            submitting: None,
            exports: HashMap::new(),
            subscriptions: HashMap::new(),
            cursor: 0,
            next: 0,
            views: Default::default(),
            private_windows: false,
            jobs: VecDeque::new(),
        }
    }
}
impl Runtime {
    pub(super) fn has_running_tasks(&self) -> bool {
        self.jobs.iter().any(|task| task.worker.is_some())
    }

    pub(super) fn tasks(&self, job: Option<u64>, mcp: bool) -> Outcome<Value> {
        let tasks: Vec<_> = self
            .jobs
            .iter()
            .filter(|t| {
                job.is_none_or(|n| t.status["job"] == n) && (!mcp || t.cause.source == "mcp")
            })
            .map(|t| &t.status)
            .collect();
        if job.is_some() && tasks.is_empty() {
            return Err(denied());
        }
        Ok(json!({"tasks":tasks}))
    }
    pub(super) fn cancel(&mut self, job: u64, mcp: bool) -> Outcome<Value> {
        let t = self
            .jobs
            .iter_mut()
            .find(|t| t.status["job"] == job && (!mcp || t.cause.source == "mcp"))
            .ok_or_else(denied)?;
        let mut worker = t
            .worker
            .take()
            .ok_or_else(|| invalid("This job has already finished"))?;
        worker.cancel();
        t.targets = None;
        t.status["state"] = json!("cancelled");
        let cause = t.cause.clone();
        let status = t.status.clone();
        self.action_event(
            &cause,
            "cancelled",
            status["revision"].as_u64().unwrap(),
            Some(job),
        );
        Ok(status)
    }
    fn reload(&mut self) {
        if self.reload_at.elapsed().as_secs() < 1 {
            return;
        }
        self.reload_at = Instant::now();
        if let Some(path) = self.path.clone()
            && let Err(error) = self.load_manifest(path)
            && self.registry_error.as_ref() != Some(&error)
        {
            self.registry = registry::builtin();
            self.catalog += 1;
            self.registry_error = Some(error);
            self.emit(
                "registry",
                "engine",
                json!({"catalog":self.catalog,"revoked":true}),
            );
        }
    }
}

impl Session {
    fn script_input_owner(&self) -> Option<u64> {
        // A private desktop arm alone never authorizes a script. Explicit
        // input-only sessions retain status access but cannot write a take.
        self.connection
            .filter(|id| self.state.devices.input_allowed && Some(*id) == self.input_owner)
    }

    pub(crate) fn trust_actions(&mut self, path: PathBuf) -> Result<(), String> {
        self.automation
            .load_manifest(path.canonicalize().map_err(|e| e.to_string())?)
    }
    pub(crate) fn trust_rust_actions(
        &mut self,
        path: PathBuf,
        approval: String,
    ) -> Result<(), String> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        let previous = self.automation.rust_approval.replace(approval);
        if let Err(error) = self.automation.load_manifest(path) {
            self.automation.rust_approval = previous;
            return Err(error);
        }
        Ok(())
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn desktop_manifest_stamp(
        path: &std::path::Path,
        approval: Option<&str>,
    ) -> Result<String, String> {
        // Validate the current manifest and its pinned scripts in the helper.
        // Never reload or grant permissions as a side effect of reopening.
        registry::load_approved(path, approval).map(|(_, stamp)| stamp)
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn desktop_manifest_matches(&self, requested: Option<&str>) -> bool {
        self.automation.registry_error.is_none()
            && self
                .automation
                .path
                .as_ref()
                .map(|_| self.automation.stamp.as_str())
                == requested
    }
    pub(super) fn invoke(&mut self, input: Invocation) -> Outcome<Value> {
        let info = self.automation.describe(&input.id, input.origin == "mcp")?;
        let mut cause = self.automation.action_cause(&input.origin, &info)?;
        cause.draft_epoch = if info["kind"] == "builtin" {
            self.draft_epoch()
        } else {
            self.draft_authority()
        }
        .ok_or_else(denied)?;
        cause.context_connection = self.contexts.connection();
        let result = self.start_action(input, info, &cause);
        let (state, job) = match &result {
            Ok(value) if value["state"] == "running" => ("running", value["job"].as_u64()),
            Ok(_) => ("completed", None),
            Err(_) => ("failed", None),
        };
        self.automation
            .action_event(&cause, state, self.doc.revision, job);
        result
    }
    fn start_action(
        &mut self,
        input: Invocation,
        info: Value,
        cause: &events::Cause,
    ) -> Outcome<Value> {
        let Invocation {
            id,
            input,
            preview,
            arguments,
            revision,
            selection,
            window,
            ui,
            origin,
        } = input;
        if preview && info["kind"] != "script" {
            return Err(invalid("Action preview requires a script."));
        }
        let mut trigger = Trigger::new(window, ui.as_ref(), input, self.automation.started)?;
        if let Some(r) = revision {
            self.check(r)?;
        }
        if id == TAP_TEMPO {
            let fields = ["project", "selection", "transport", "ui", "trigger"].map(String::from);
            let ctx = self.snapshot(
                trigger.window.as_deref(),
                ui,
                selection,
                &origin,
                Some(&fields),
            )?;
            context::condition(&ctx, info["when"].as_str().unwrap())?;
            return self.tap_tempo(cause, &trigger, &arguments, revision);
        }
        if matches!(
            info["handler"].as_str(),
            Some("workspace" | "project_edit" | "selection_edit" | "note_clipboard")
        ) {
            registry::check_args(&info["inputSchema"], &arguments)?;
            let action = crate::model::keyboard::actions::resolve(&id).ok_or_else(denied)?;
            if info["handler"] == "workspace" {
                let (event, select) =
                    self.workspace_request(action, trigger.window.as_deref(), &arguments)?;
                if let Some(cmd) = select {
                    self.command_events(cmd, cause)?;
                }
                self.automation.record(cause, "ui", event.clone());
                return Ok(event);
            }
            if info["handler"] == "project_edit" {
                return self.project_edit_request(action, ui.as_ref(), cause);
            }
            let targets = self.edit_targets(trigger.window.as_deref(), ui, selection, revision)?;
            if info["handler"] == "note_clipboard" {
                return self.note_action(
                    cause,
                    action,
                    &arguments,
                    &targets,
                    Some(self.state.beat),
                );
            }
            let edits = targets.edits(self.project()?, action)?;
            return self.command_events(
                Command::Transaction {
                    name: None,
                    revision: self.doc.revision,
                    edits,
                },
                cause,
            );
        }
        let supplied_revision = revision;
        let revision = self.doc.revision;
        if info["handler"] == "keyboard" {
            return self.keyboard_actions(
                cause,
                trigger.window.as_deref(),
                &[json!({"id":id,"arguments":arguments})],
            );
        }
        if info["handler"] == "timed_midi" {
            return self.timed_actions(cause, None, &[json!({"id":id,"arguments":arguments})]);
        }
        if info["kind"] == "builtin" {
            let op = info["handler"].as_str().unwrap();
            let mut request = crate::model::command(op, arguments).map_err(invalid)?;
            if op == "midi_input" {
                if id == "midi.note" {
                    if request.get("action").is_none() {
                        request["action"] = json!("note_on");
                    } else if !matches!(
                        request["action"].as_str(),
                        Some("note_on" | "note_off" | "panic")
                    ) {
                        return Err(invalid(
                            "Expected note_on, note_off or panic for midi.note.",
                        ));
                    }
                } else {
                    if request.get("action").is_some() {
                        return Err(invalid("The action is fixed by the MIDI action ID."));
                    }
                    request["action"] = json!(id.trim_start_matches("midi."));
                }
                if request.get("window").is_none() && trigger.window.is_some() {
                    request["window"] = json!(trigger.window);
                }
            }
            if matches!(op, "midi_recording" | "audio_recording") {
                if matches!(
                    request["action"].as_str(),
                    Some("start" | "stop" | "commit")
                ) && request.get("revision").is_none()
                    && let Some(base) = supplied_revision
                {
                    request["revision"] = json!(base);
                }
            } else if info["inputSchema"]["properties"].get("revision").is_some()
                && request.get("revision").is_none()
            {
                request["revision"] = json!(revision);
            }
            return self.command_events(
                serde_json::from_value(request).map_err(|e| invalid(e.to_string()))?,
                cause,
            );
        }
        registry::check_args(&info["inputSchema"], &arguments)?;
        let scope = common_edits::Scope::new(selection.as_ref());
        let mut ctx = self.snapshot(trigger.window.as_deref(), ui, selection, &origin, None)?;
        context::condition(&ctx, info["when"].as_str().unwrap_or_default())?;
        let entry = &self.automation.registry[&id];
        if entry.source.is_none() && entry.extension.is_none() {
            if !has(&info, "project.write") {
                return Err(denied());
            }
            let edits = entry.edits.clone();
            check_plugin_edits(self, &info, &edits)?;
            return self.command_events(
                Command::Transaction {
                    name: None,
                    revision,
                    edits,
                },
                cause,
            );
        };
        let source = entry.source.clone();
        let extension = entry.extension.clone();
        let timeout = entry.timeout;
        if self
            .automation
            .jobs
            .iter()
            .filter(|t| t.worker.is_some())
            .count()
            >= 4
        {
            return Err(invalid("All script workers are busy"));
        }
        if trigger.window.is_none() {
            trigger.window = ctx["ui"]["window"].as_str().map(str::to_owned);
        }
        let targets = common_edits::needs_targets(&info)
            .then(|| scope.targets(&ctx["selection"], &ctx["ui"]));
        for (field, permission) in [
            ("project", "project.read"),
            ("transport", "transport.read"),
            ("selection", "selection.read"),
            ("ui", "ui.read"),
            ("keyboard", "ui.read"),
            ("midi", "midi.write"),
            ("graph", "graph.read"),
            ("events", "events.read"),
        ] {
            if !has(&info, permission) || ctx[field].is_null() {
                ctx.as_object_mut().unwrap().remove(field);
            }
        }
        if !has(&info, "devices.read")
            && let Some(transport) = ctx.get_mut("transport").and_then(Value::as_object_mut)
        {
            transport.remove("devices");
        }
        if !has(&info, "project.read")
            && let Some(jobs) = ctx
                .pointer_mut("/transport/exports")
                .and_then(Value::as_array_mut)
        {
            for job in jobs.iter_mut().filter_map(Value::as_object_mut) {
                job.remove("consolidation");
            }
        }
        if let Some(p) = &self.doc.project
            && has(&info, "project.read")
        {
            ctx["project"]["tracks"] = json!(p.tracks);
            ctx["project"]["mix_snapshots"] = json!(p.mix_snapshots);
            let mut macros = p.parameter_macros.clone();
            if !has(&info, "plugins.read") {
                for control in &mut macros {
                    control.targets.retain(|target| target.binding_id.is_none());
                }
            }
            ctx["project"]["parameter_macros"] = json!(macros);
            ctx["project"]["modulation"] = json!(p.modulation);
            ctx["project"]["vcas"] = json!(p.vcas);
            ctx["project"]["curves"] = json!(p.curves);
            ctx["project"]["media"] = json!(p.media);
            if can_read_transients(&info) {
                ctx["media_generation"] = json!(self.media.generation());
            }
            let mut parameters: Vec<_> = context::parameters(p).collect();
            if has(&info, "plugins.read") {
                ctx["project"]["instrument_parts"] = json!(p.instrument_parts);
                ctx["project"]["plugin_devices"] = Value::Array(self.device_rows(p));
                parameters.extend(self.plugin_parameters(None, has(&info, "windows.control"))?);
            } else if let Some(tracks) = ctx["project"]["tracks"].as_array_mut() {
                for track in tracks {
                    if let Some(maps) = track.get_mut("key_maps") {
                        maps["instances"] = json!({});
                    }
                    for slot in track
                        .get_mut("inserts")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        slot.as_object_mut().unwrap().remove("device");
                    }
                }
                if let Some(instances) = ctx["project"]["curves"]["instances"].as_array_mut() {
                    instances.retain(|i| {
                        !i["target"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("plugin:"))
                    });
                }
            }
            ctx["project"]["parameters"] = Value::Array(parameters);
        }
        if !has(&info, "ui.read") {
            ctx["trigger"] = json!({"origin":origin});
        } else if let (Some(window), Some(sample)) = (&trigger.window, trigger.sample) {
            let history = self
                .automation
                .history
                .stream(&origin, window, &id, revision);
            input::record(history, sample)?;
            ctx["trigger"]["time_us"] = json!(sample.input.time_us);
            ctx["trigger"]["source"] = json!(sample.input.source);
            ctx["trigger"]["history"] = json!(history);
        }
        if let Some(view) = ctx.get_mut("ui").and_then(Value::as_object_mut) {
            for &k in selection::FIELDS {
                view.remove(k);
            }
        }
        ctx["capabilities"] = info["permissions"].clone();
        if has(&info, "templates.read") {
            ctx["templates"] = json!(self.template_ids()?);
        }
        if has(&info, "plugins.read") {
            ctx["plugins"] = self.discovery.list();
        }
        if has(&info, "backups.read") {
            ctx["backups"] = self.list_backups()?["backups"].take();
        }
        ctx["trigger"]["id"] = json!(id);
        let worker = if let Some(extension) = extension {
            if has(&info, "events.read") {
                ctx["events"]["page"] = events::extension_page(&self.automation, &info)?;
            }
            scripts::rust::launch(extension, id.clone(), ctx, arguments, timeout)
        } else {
            scripts::launch(source.ok_or_else(denied)?, ctx, arguments, timeout)
        }
        .map_err(invalid)?;
        self.automation.next += 1;
        let status = json!({"job":self.automation.next,"id":id,"state":"running",
            "revision":revision,"change_id":cause.id,"base_revision":revision,"preview":preview});
        if self.automation.jobs.len() >= 64
            && let Some(i) = self.automation.jobs.iter().position(|t| t.worker.is_none())
        {
            self.automation.jobs.remove(i);
        }
        self.automation.jobs.push_back(Task {
            targets,
            armed_connection: self.script_input_owner(),
            worker: Some(worker),
            status: status.clone(),
            cause: cause.clone(),
            trigger,
            info,
            catalog: self.automation.catalog,
            stop_epoch: self.automation.timed.stop_epoch,
        });
        Ok(status)
    }
    fn complete(&mut self, t: &mut Task, reply: &mut Value) -> Outcome<()> {
        t.cause.check_epoch(self.draft_authority())?;
        let revision = t.status["base_revision"].as_u64().unwrap();
        let mut edits: Vec<Value> =
            serde_json::from_value(reply["edits"].take()).map_err(|e| invalid(e.to_string()))?;
        let calls = reply["actions"].take();
        let calls = calls.as_array().ok_or_else(denied)?;
        // A read-only observer may have seen a newer revision during its run.
        if edits.is_empty() && calls.is_empty() && has(&t.info, "events.read") {
            return Ok(());
        }
        self.check(revision)?;
        if t.status["preview"] == true
            && calls.iter().any(|c| {
                matches!(
                    c["id"].as_str(),
                    Some(
                        TAP_TEMPO
                            | "velto.save_template"
                            | "velto.new_from_template"
                            | "velto.recover_backup"
                            | "velto.collect_project"
                            | "velto.pack_project"
                            | "velto.check_media"
                            | "velto.prepare_media"
                            | "velto.read_media_peaks"
                            | "velto.read_media_transients"
                            | "velto.consolidate"
                            | "velto.freeze_track"
                            | "velto.thaw_track"
                    )
                )
            })
        {
            return Err(invalid("Preview accepts only project edits."));
        }
        if let Some(handler) = calls.iter().find_map(|call| {
            let id = call["id"].as_str()?;
            let action = self.automation.registry.get(id)?;
            match action.info["handler"].as_str()? {
                h @ ("keyboard" | "timed_midi") => Some(h),
                _ => None,
            }
        }) {
            if t.status["preview"] == true || !edits.is_empty() || calls.len() > 64 {
                return Err(invalid(
                    "Send up to 64 keyboard or MIDI requests separately from previews and edits.",
                ));
            }
            for call in calls {
                let id = call["id"].as_str().ok_or_else(denied)?;
                let action = self.automation.describe(id, t.cause.source == "mcp")?;
                if action["handler"] != handler
                    || !has(
                        &t.info,
                        action["permissions"][0].as_str().ok_or_else(denied)?,
                    )
                {
                    return Err(denied());
                }
            }
            if handler == "keyboard" {
                t.status["keyboard"] =
                    self.keyboard_actions(&t.cause, t.trigger.window.as_deref(), calls)?;
            } else {
                if t.stop_epoch != self.automation.timed.stop_epoch {
                    return Err((
                        "cancelled",
                        "Transport stopped during the MIDI action.".into(),
                    ));
                }
                t.status["midi"] = self.timed_actions(&t.cause, t.info["id"].as_str(), calls)?;
            }
            return Ok(());
        }
        if let Some(call) = calls.iter().find(|call| call["id"] == TAP_TEMPO) {
            if !has(&t.info, "actions.invoke")
                || !has(&t.info, "ui.read")
                || (call["arguments"]["mode"] == "apply" && !has(&t.info, "project.write"))
            {
                return Err(denied());
            }
            if calls.len() != 1 || !edits.is_empty() {
                return Err(invalid(
                    "Invoke tap tempo separately from other edits and actions",
                ));
            }
            t.status["tap_tempo"] = self.invoke(Invocation {
                id: TAP_TEMPO.into(),
                arguments: call["arguments"].clone(),
                input: t.trigger.sample.map(|s| s.input),
                preview: false,
                revision: Some(revision),
                selection: None,
                window: t.trigger.window.clone(),
                ui: None,
                origin: t.cause.source.to_owned(),
            })?;
            return Ok(());
        }
        let mut ui = Vec::new();
        let mut effect = None;
        let mut overlay = None;
        for call in calls {
            let action = call["id"].as_str().ok_or_else(denied)?;
            let arguments = &call["arguments"];
            match action {
                "ui.show_panel" | "ui.set_tool" if has(&t.info, "ui.write") => {
                    let key = if action == "ui.show_panel" {
                        "panel"
                    } else {
                        "tool"
                    };
                    let value = arguments[key]
                        .as_str()
                        .filter(|v| v.len() <= 128)
                        .ok_or_else(|| invalid("Invalid desktop action target"))?;
                    ui.push(json!({"window":t.trigger.window,"id":action,"arguments":{(key):value},"revision":revision}));
                }
                "ui.piano_overlay" if has(&t.info, "ui.write") => {
                    if overlay.is_some() {
                        return Err(invalid("Set the piano overlay only once per action."));
                    }
                    overlay = Some(selection::piano_marks(arguments, self.project()?)?);
                }
                _ => {
                    let target = self.automation.describe(action, t.cause.source == "mcp")?;
                    let op = target["handler"].as_str().ok_or_else(denied)?;
                    match op {
                        "list_chain_presets"
                        | "save_chain_preset"
                        | "preview_chain_preset"
                        | "apply_chain_preset"
                            if target["kind"] == "builtin" =>
                        {
                            if t.status["preview"] == true
                                || !target["permissions"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            if calls.len() != 1 || !edits.is_empty() {
                                return Err(invalid(
                                    "Run one chain preset action separately from edits.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if op != "list_chain_presets" {
                                if request.get("revision").is_some_and(|r| r != revision) {
                                    return Err(super::conflict());
                                }
                                request["revision"] = json!(revision);
                            }
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            let mut reply = self.command_events(cmd, &t.cause)?;
                            if let Some(row) = reply.as_object_mut() {
                                row.remove("status");
                            }
                            t.status["chain_presets"] = reply;
                            return Ok(());
                        }
                        "list_transactions" | "list_commits" | "undo" | "redo"
                        | "revert_transaction" | "revert_commit"
                            if target["kind"] == "builtin" =>
                        {
                            let reads = matches!(op, "list_transactions" | "list_commits");
                            if !has(&t.info, "actions.invoke")
                                || !has(&t.info, "project.read")
                                || !reads && !has(&t.info, "project.write")
                            {
                                return Err(denied());
                            }
                            if t.status["preview"] == true || calls.len() != 1 || !edits.is_empty()
                            {
                                return Err(invalid(
                                    "Run one history request separately. Use the reversal's preview flag to inspect it.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if !reads {
                                if request.get("revision").is_some_and(|v| v != revision) {
                                    return Err(super::conflict());
                                }
                                request["revision"] = json!(revision);
                                if matches!(op, "undo" | "redo")
                                    && !request["transaction_id"].is_u64()
                                {
                                    return Err(invalid(
                                        "Supply the expected workspace transaction_id.",
                                    ));
                                }
                                // A history step can span device and media state. A script
                                // must not inherit access to these through an opaque target.
                                if !has(&t.info, "plugins.write")
                                    || !has(&t.info, "plugins.read")
                                    || !has(&t.info, "media.read")
                                {
                                    return Err(denied());
                                }
                            }
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            let previous = self.connection;
                            if self.private_view() {
                                self.connection = Some(self.desktop_connection.ok_or_else(denied)?);
                            }
                            let result = self.command_events(cmd, &t.cause);
                            self.connection = previous;
                            let mut history = result?;
                            if let Some(row) = history.as_object_mut() {
                                row.remove("repository");
                            }
                            t.status["history"] = history;
                            return Ok(());
                        }
                        "project_edit" | "selection_edit" | "workspace" | "note_clipboard"
                            if target["kind"] == "builtin" =>
                        {
                            if !target["permissions"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            registry::check_args(&target["inputSchema"], arguments)?;
                            let action = crate::model::keyboard::actions::resolve(action)
                                .ok_or_else(denied)?;
                            if op == "note_clipboard" {
                                if calls.len() != 1
                                    || !edits.is_empty()
                                    || t.status["preview"] == true
                                {
                                    return Err(invalid(
                                        "Invoke one note clipboard action separately from previews and edits.",
                                    ));
                                }
                                let targets = t.targets.as_ref().ok_or_else(denied)?;
                                let beat =
                                    has(&t.info, "transport.read").then_some(self.state.beat);
                                let mut result =
                                    self.note_action(&t.cause, action, arguments, targets, beat)?;
                                if let Some(data) = result.get_mut("clipboard") {
                                    t.status["clipboard"] = data.take();
                                }
                                return Ok(());
                            }
                            if op == "project_edit" {
                                edits.extend(self.project_edits(action)?);
                            } else if op == "selection_edit" {
                                let targets = t.targets.as_ref().ok_or_else(denied)?;
                                edits.extend(targets.edits(self.project()?, action)?);
                            } else {
                                let (event, select) = self.workspace_request(
                                    action,
                                    t.trigger.window.as_deref(),
                                    arguments,
                                )?;
                                if select.is_some() {
                                    if effect.is_some() {
                                        return Err(invalid(
                                            "Only one session operation per action.",
                                        ));
                                    }
                                    effect = select;
                                }
                                ui.push(event);
                            }
                        }
                        "audio_recording" if target["kind"] == "builtin" => {
                            if (!self.state.devices.recording_allowed
                                && arguments["action"] != "status")
                                || t.armed_connection.is_none()
                                || t.armed_connection != self.input_owner
                                || !target["permissions"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            if t.status["preview"] == true || calls.len() != 1 || !edits.is_empty()
                            {
                                return Err(invalid(
                                    "Run audio recording separately from previews, other actions and edits.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if matches!(request["action"].as_str(), Some("start" | "stop")) {
                                if request.get("revision").is_some_and(|r| r != revision) {
                                    return Err(super::conflict());
                                }
                                request["revision"] = json!(revision);
                            }
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            let previous = self.connection;
                            self.connection = t.armed_connection;
                            let result = self.command_events(cmd, &t.cause);
                            self.connection = previous;
                            let mut result = result?;
                            if arguments["action"] == "start" {
                                self.automation.input_catalog = Some(t.catalog);
                            }
                            result.as_object_mut().unwrap().remove("status");
                            t.status["recording"] = result;
                            return Ok(());
                        }
                        "midi_recording" if target["kind"] == "builtin" => {
                            if arguments["action"] != "commit"
                                || !target["permissions"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            if t.status["preview"] == true || calls.len() != 1 || !edits.is_empty()
                            {
                                return Err(invalid(
                                    "Commit a MIDI take separately from previews, edits and other actions.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if request.get("revision").is_some_and(|r| r != revision) {
                                return Err(super::conflict());
                            }
                            request["revision"] = json!(revision);
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            let result = self.command_events(cmd, &t.cause)?;
                            t.status["recorded"] = result["recorded"].clone();
                            t.status["controls"] = result["controls"].clone();
                            return Ok(());
                        }
                        "list_audio_devices" | "configure_audio" | "set_audio_input"
                            if target["kind"] == "builtin" =>
                        {
                            if !has(&t.info, "actions.invoke")
                                || !has(
                                    &t.info,
                                    target["permissions"][0].as_str().ok_or_else(denied)?,
                                )
                            {
                                return Err(denied());
                            }
                            if t.status["preview"] == true || calls.len() != 1 || !edits.is_empty()
                            {
                                return Err(invalid(
                                    "Run a device action separately from previews, other actions and edits.",
                                ));
                            }
                            let request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            t.status["devices"] = self.command_events(cmd, &t.cause)?;
                            if op == "set_audio_input" && self.capture.is_some() {
                                self.automation.input_catalog = Some(t.catalog);
                            }
                            return Ok(());
                        }
                        "export_curve" if target["kind"] == "builtin" => {
                            if !["actions.invoke", "files.write", "project.read"]
                                .iter()
                                .all(|p| has(&t.info, p))
                            {
                                return Err(denied());
                            }
                            if t.status["preview"] == true
                                || calls.len() != 1
                                || !edits.is_empty()
                                || !arguments["path"].is_string()
                            {
                                return Err(invalid(
                                    "Run one curve file export separately from previews and edits.",
                                ));
                            }
                            let request = serde_json::from_value(arguments.clone())
                                .map_err(|e| invalid(e.to_string()))?;
                            t.status["export_curve"] = self.export_curve(request)?;
                        }
                        "preview_purge_unused_data" | "purge_unused_data"
                            if target["kind"] == "builtin" =>
                        {
                            if t.status["preview"] == true
                                || !target["permissions"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            if calls.len() != 1 || !edits.is_empty() {
                                return Err(invalid(
                                    "Run resource maintenance separately from other actions and edits.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if request.get("revision").is_some_and(|r| r != revision) {
                                return Err(super::conflict());
                            }
                            request["revision"] = json!(revision);
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            let mut result = self.command_events(cmd, &t.cause)?;
                            if !has(&t.info, "plugins.read")
                                && let Some(rows) =
                                    result.get_mut("resources").and_then(Value::as_array_mut)
                            {
                                rows.iter_mut().for_each(context::hide_plugin_details);
                            }
                            t.status["purge"] = result;
                            return Ok(());
                        }
                        "save_template"
                        | "new_from_template"
                        | "recover_backup"
                        | "collect_project"
                        | "pack_project"
                        | "check_media"
                        | "prepare_media"
                        | "read_media_peaks"
                        | "read_media_transients"
                        | "consolidate"
                        | "freeze_track"
                        | "thaw_track"
                        | "reuse_resource"
                        | "protect_resource" => {
                            if matches!(op, "reuse_resource" | "protect_resource")
                                && (!has(&t.info, "actions.invoke") || t.status["preview"] == true)
                            {
                                return Err(denied());
                            }
                            if !target["permissions"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .all(|p| has(&t.info, p.as_str().unwrap()))
                            {
                                return Err(denied());
                            }
                            if calls.len() != 1 || !edits.is_empty() {
                                return Err(invalid(
                                    "Run this operation separately from other actions and edits.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if matches!(
                                op,
                                "read_media_peaks"
                                    | "read_media_transients"
                                    | "consolidate"
                                    | "freeze_track"
                                    | "thaw_track"
                                    | "collect_project"
                                    | "pack_project"
                            ) && request.get("revision").is_some_and(|r| r != revision)
                            {
                                return Err(super::conflict());
                            }
                            request["revision"] = json!(revision);
                            let cmd = serde_json::from_value(request)
                                .map_err(|e| invalid(e.to_string()))?;
                            check_script_resource(&t.info, &cmd)?;
                            let reply = self.command_events(cmd, &t.cause)?;
                            if matches!(op, "collect_project" | "pack_project") {
                                t.status["collection"] = reply;
                            } else if matches!(
                                op,
                                "check_media"
                                    | "prepare_media"
                                    | "read_media_peaks"
                                    | "read_media_transients"
                            ) {
                                t.status["media"] = reply;
                            } else if matches!(op, "consolidate" | "freeze_track") {
                                t.status["export_jobs"] = reply["jobs"].clone();
                            }
                            return Ok(());
                        }
                        "play" | "stop" | "stop_sounds" | "pause" | "seek" | "loop" | "select"
                        | "set_transport" | "reset_levels" | "export_wav" | "queue_exports"
                        | "cancel_export" | "retry_export"
                            if target["kind"] == "builtin" =>
                        {
                            let export = has(&target, "exports.write");
                            if (export
                                && !(has(&t.info, "exports.write")
                                    && has(&t.info, "actions.invoke")))
                                || (!export && !has(&t.info, "transport.write"))
                            {
                                return Err(denied());
                            }
                            if effect.is_some() {
                                return Err(invalid(
                                    "Request a single transport or export operation per action.",
                                ));
                            }
                            let mut request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            if op == "queue_exports" && request.get("revision").is_none() {
                                request["revision"] = json!(revision);
                            }
                            effect = Some(
                                serde_json::from_value(request)
                                    .map_err(|e| invalid(e.to_string()))?,
                            );
                        }
                        "edit_note"
                        | "edit_track"
                        | "edit_mix_snapshot"
                        | "edit_track_version"
                        | "edit_parameter_macro"
                        | "edit_modulation"
                        | "edit_vca"
                        | "edit_media"
                        | "edit_network"
                        | "edit_routing"
                        | "set_instrument_parts"
                        | "edit_plugin_device"
                        | "edit_plugin_parameter"
                        | "edit_clip"
                        | "edit_time_map"
                        | "set_tempo"
                        | "set_track"
                        | "set_key_map"
                        | "set_midi_chain"
                        | "set_parameter"
                        | "edit_automation"
                        | "edit_curves"
                        | "persist_project_id"
                            if has(&t.info, "project.write") =>
                        {
                            edits.push(
                                crate::model::command(op, arguments.clone()).map_err(invalid)?,
                            );
                        }
                        "transaction"
                            if target["kind"] == "macro"
                                && has(&t.info, "actions.invoke")
                                && has(&target, "project.write")
                                && target["when"] == "" =>
                        {
                            registry::check_args(&target["inputSchema"], arguments)?;
                            let nested = &self.automation.registry[action].edits;
                            check_plugin_edits(self, &target, nested)?;
                            edits.extend(nested.iter().cloned());
                        }
                        _ => return Err(denied()),
                    }
                }
            }
        }
        check_plugin_edits(self, &t.info, &edits)?;
        if overlay.is_some() && !edits.is_empty() {
            return Err(invalid("Send piano marks separately from project edits."));
        }
        if t.status["preview"] == true {
            if effect.is_some() || !ui.is_empty() || overlay.is_some() {
                return Err(invalid("Preview accepts only project edits."));
            }
            if !edits.is_empty() {
                if !has(&t.info, "project.write") {
                    return Err(denied());
                }
                self.transaction(revision, edits.clone(), true)?;
            }
            // Retain the exact proposal, never a full project per completed job.
            t.status["edits"] = Value::Array(edits);
            return Ok(());
        }
        if !ui.is_empty() || overlay.is_some() {
            self.require_window(t.trigger.window.as_deref())?;
        }
        if !edits.is_empty() {
            if !has(&t.info, "project.write") {
                return Err(denied());
            }
            if effect.is_some() {
                return Err(invalid(
                    "Separate transport and export operations from project edits.",
                ));
            }
            self.command_events(
                Command::Transaction {
                    name: None,
                    revision,
                    edits,
                },
                &t.cause,
            )?;
        }
        if let Some(cmd) = effect {
            let result = self.command_events(cmd, &t.cause)?;
            if let Some(jobs) = result.get("jobs") {
                reply["export_jobs"] = jobs.clone();
            }
        }
        if let Some(marks) = overlay {
            ui.push(json!({"id":"ui.piano_overlay","window":t.trigger.window,
                "revision":revision,"arguments":{"marks":marks}}));
        }
        for mut data in ui {
            data["revision"] = self.doc.revision.into();
            self.automation.record(&t.cause, "ui", data);
        }
        Ok(())
    }
    pub(super) fn poll_automation(&mut self) {
        self.automation.reload();
        if self
            .automation
            .input_catalog
            .is_some_and(|id| id != self.automation.catalog)
        {
            self.disarm();
        }
        self.poll_timed(self.midi_time_us());
        for i in 0..self.automation.jobs.len() {
            if self.automation.jobs[i].worker.is_none() {
                continue;
            }
            let authority = self.draft_authority();
            let task = &mut self.automation.jobs[i];
            let worker = task.worker.as_mut().unwrap();
            // Reject queued reads and completed replies before touching their
            // payloads, including logs and read-only observer results.
            let result = if let Err(error) = task.cause.check_epoch(authority) {
                worker.cancel();
                Err(error)
            } else if task.catalog != self.automation.catalog {
                worker.cancel();
                Err(("worker", "Action approval changed.".into()))
            } else if let Some(request) = worker.event_request() {
                let info = task.info.clone();
                let base = task.status["base_revision"].clone();
                events::serve(self, &info, &base, request);
                continue;
            } else if let Some(result) = worker.poll() {
                result.map_err(|msg| ("worker", msg))
            } else {
                continue;
            };
            let mut t = self.automation.jobs.remove(i).unwrap();
            t.worker = None;
            let result = result.and_then(|mut reply| {
                t.status["logs"] = reply["logs"].take();
                self.with_deferred_client_context(t.cause.context_connection, |session| {
                    session.complete(&mut t, &mut reply)
                })?;
                if let Some(jobs) = reply.get("export_jobs") {
                    t.status["export_jobs"] = jobs.clone();
                }
                t.status["result"] = reply["result"].take();
                Ok(())
            });
            t.targets = None;
            if let Err((code, msg)) = result {
                t.status["code"] = json!(code);
                t.status["error"] = json!(msg);
                t.status["state"] = json!("failed");
            } else {
                t.status["state"] = json!("completed");
            }
            t.status["revision"] = json!(self.doc.revision);
            self.automation.action_event(
                &t.cause,
                t.status["state"].as_str().unwrap(),
                self.doc.revision,
                t.status["job"].as_u64(),
            );
            self.automation.jobs.insert(i, t);
        }
    }
}

#[cfg(test)]
#[test]
fn midi_script_edits_require_project_write_and_exclude_console_access() {
    let (_dir, mut s) = plugin_permission_session(
        "velto 1\ntitle \"Control\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish",
    );
    let mut run = |permissions: &[&str], edit: Value, invoke: bool, preview: bool| {
        let info = json!({"id":"user.chain","kind":"script","permissions":permissions});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        let mut reply = if invoke {
            let mut args = edit;
            let op = args.as_object_mut().unwrap().remove("op").unwrap();
            let id = format!("velto.{}", op.as_str().unwrap());
            json!({"edits":[],"actions":[{"id":id,"arguments":args}]})
        } else {
            json!({"edits":[edit],"actions":[]})
        };
        s.complete(&mut task, &mut reply).map(|_| task.status)
    };
    let chain = json!({"op":"set_midi_chain","track":"keys","processors":[
        {"id":"shift","operation":{"kind":"transpose","semitones":12}}
    ]});
    let console = json!({"op":"midi_console","action":"connect","input":"in",
        "output":"out","protocol":"mackie_control"});
    let grants = ["project.write", "actions.invoke", "midi.write"];
    for invoke in [false, true] {
        assert!(run(&["actions.invoke"], chain.clone(), invoke, false).is_err());
        assert!(run(&grants, console.clone(), invoke, false).is_err());
        let status = run(&grants, chain.clone(), invoke, true).unwrap();
        assert_eq!(status["edits"][0], chain);
    }
    run(&["project.write"], chain, false, false).unwrap();
    assert_eq!(s.project().unwrap().tracks[0].midi_chain[0].id, "shift");
    assert_eq!(s.undo.len(), 1);
    assert!(!s.ports.has_connections());
}

#[test]
fn device_script_edits_require_both_grants() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    let text = "velto 1\ntitle \"Offline\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish";
    std::fs::write(&path, text).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let mut run = |permissions: &[&str], preview: bool, invoke: bool| {
        let info = json!({"id":"user.device","kind":"script","permissions":permissions,"expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        let mut add = json!({"action":"add","track":"keys","new_instance":"offline",
            "class_id":"00112233445566778899AABBCCDDEEFF"});
        let mut reply = if invoke {
            json!({"edits":[],"actions":[{"id":"velto.edit_plugin_device","arguments":add}]})
        } else {
            add["op"] = json!("edit_plugin_device");
            json!({"edits":[add],"actions":[]})
        };
        s.complete(&mut task, &mut reply).map(|_| task.status)
    };
    for permissions in [
        &["project.write"][..],
        &["plugins.write"][..],
        &["plugins.read", "project.write", "actions.invoke"][..],
    ] {
        for invoke in [false, true] {
            assert_eq!(run(permissions, false, invoke).unwrap_err().0, "denied");
        }
    }
    let grants = ["project.write", "plugins.write", "actions.invoke"];
    assert_eq!(
        run(&grants, true, true).unwrap()["edits"][0]["op"],
        "edit_plugin_device"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    run(&grants, false, false).unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(
        s.list_plugin_devices().unwrap()["devices"][0]["load_authorized"],
        false
    );
    let actions = registry::builtin();
    assert_eq!(
        actions["velto.edit_plugin_device"].info["permissions"],
        json!(["project.write", "plugins.write"])
    );
    assert_eq!(
        actions["velto.list_plugin_devices"].info["permissions"],
        json!(["project.read", "plugins.read"])
    );
}

impl Runtime {
    pub(super) fn release_input(&mut self) {
        self.input_catalog = None;
        // A delayed worker must not inherit a subsequent arm, even on the same socket.
        for task in &mut self.jobs {
            task.armed_connection = None;
        }
    }
}

#[test]
fn script_history_requires_an_explicit_current_target_and_never_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("script.velto");
    let text =
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish\n";
    std::fs::write(&path, text).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    s.save(text.replace("tempo 120", "tempo 128"), super::Change::Edit)
        .unwrap();
    let id = s.undo.last().unwrap().id;
    let mut invoke = |op: &str, arguments: Value, write: bool| {
        let mut info = json!({"id":"user.history","kind":"script","permissions":["actions.invoke","project.read","plugins.read","plugins.write","media.read"]});
        if write {
            info["permissions"]
                .as_array_mut()
                .unwrap()
                .push(json!("project.write"));
        }
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":s.doc.revision,"preview":false}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        let mut reply =
            json!({"edits":[],"actions":[{"id":format!("velto.{op}"),"arguments":arguments}]});
        s.complete(&mut task, &mut reply)
            .map(|_| task.status["history"].take())
    };
    assert_eq!(
        invoke("list_transactions", json!({}), false).unwrap()["transactions"][0]["id"],
        id
    );
    assert_eq!(
        invoke("undo", json!({"transaction_id":id}), false)
            .unwrap_err()
            .0,
        "denied"
    );
    assert_eq!(invoke("undo", json!({}), true).unwrap_err().0, "invalid");
    assert_eq!(
        invoke("undo", json!({"transaction_id":id+1}), true)
            .unwrap_err()
            .0,
        "conflict"
    );
    invoke("undo", json!({"transaction_id":id}), true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    invoke("redo", json!({"transaction_id":id}), true).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        text.replace("tempo 120", "tempo 128")
    );
}

#[test]
fn chain_presets_script_actions_recheck_every_grant_before_touching_the_library() {
    use crate::{reload::Watcher, settings::SettingsStore};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut s = Session::empty(
        root.join("project.velto"),
        SettingsStore::passive(root.join("unused.json")),
        Watcher::passive(),
    );
    for op in [
        "list_chain_presets",
        "preview_chain_preset",
        "save_chain_preset",
        "apply_chain_preset",
    ] {
        let id = format!("velto.{op}");
        let target = s.automation.describe(&id, true).unwrap();
        let mut grants = vec![
            "actions.invoke",
            "project.read",
            "plugins.read",
            "files.read",
        ];
        if matches!(op, "save_chain_preset" | "apply_chain_preset") {
            grants.extend(["plugins.write", "files.write"]);
        }
        if op == "apply_chain_preset" {
            grants.push("project.write");
        }
        assert_eq!(
            target["permissions"].as_array().unwrap().len(),
            grants.len()
        );
        for grant in &grants {
            assert!(has(&target, grant));
        }
        for missing in 0..=grants.len() {
            let mut available = grants.clone();
            let preview = missing == grants.len();
            if !preview {
                available.remove(missing);
            }
            let info = json!({"id":"user.chain","kind":"script","permissions":available,"expose_to_mcp":false});
            let mut task = Task {
                targets: None,
                armed_connection: None,
                worker: None,
                status: json!({"base_revision":s.doc.revision,"preview":preview}),
                cause: s.automation.action_cause("cli", &info).unwrap(),
                info,
                trigger: Trigger {
                    window: None,
                    sample: None,
                },
                catalog: 1,
                stop_epoch: 0,
            };
            let mut reply = json!({"edits":[],"actions":[{"id":id,"arguments":{}}]});
            assert_eq!(s.complete(&mut task, &mut reply).unwrap_err().0, "denied");
        }
    }
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn parameter_macros_require_plugin_write_for_old_new_and_indirect_routes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("macro.velto");
    let source = format!(
        "velto 1 id fake\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\n\
        track a \"A\"\nsend key post b:slot 0\nend\ntrack b \"B\"\ninsert slot 0\nend\n\
        plugin_device fx b slot vst3 0123456789ABCDEF0123456789ABCDEF - on\n\
        parameter_macro level 0 \"Level\"\nmacro_target level track:a:gain -12 0 forward\n\
        parameter_macro bus 0 \"Bus\"\nmacro_target bus send:a:key:gain -12 0 forward\n\
        parameter_macro fx 0 \"Effect\"\nmacro_target fx plugin:fx:level 0 1 forward {}\nfinish",
        "a".repeat(64)
    );
    std::fs::write(&path, &source).unwrap();
    let mut session = Session::empty(
        path,
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    session.external(Ok(source));
    assert_eq!(session.doc.error, None);
    let plain = json!({"permissions":["project.write"]});
    let granted = json!({"permissions":["project.write","plugins.write"]});
    let action = &session.automation.registry["velto.edit_parameter_macro"].info;
    assert_eq!(action["permissions"], plain["permissions"]);
    assert_eq!(action["undo"], "single");
    check_plugin_edits(
        &session,
        &plain,
        &[json!({"op":"set_parameter","address":"macro:level","value":1})],
    )
    .unwrap();
    for edit in [
        json!({"op":"set_parameter","address":"macro:fx","value":1}),
        json!({"op":"set_parameter","address":"macro:bus","value":1}),
        json!({"op":"edit_parameter_macro","change":{"action":"delete","id":"fx"}}),
        json!({"op":"edit_parameter_macro","change":{"action":"unbind","id":"bus","address":"send:a:key:gain"}}),
        json!({"op":"edit_parameter_macro","change":{"action":"bind","id":"level","address":"plugin:fx:level","min":0,"max":1,"reverse":false,"binding_id":"a".repeat(64)}}),
        json!({"op":"edit_parameter_macro","change":{"action":"bind","id":"level","address":"send:a:key:gain","min":-12,"max":0,"reverse":false}}),
    ] {
        assert_eq!(
            check_plugin_edits(&session, &plain, std::slice::from_ref(&edit))
                .unwrap_err()
                .0,
            "denied"
        );
        check_plugin_edits(&session, &granted, &[edit]).unwrap();
    }
}
