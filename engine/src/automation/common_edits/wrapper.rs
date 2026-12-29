//! Bind a workspace request to a running generation without starting a host or editor.
use super::*;
use crate::model::keyboard::actions::wrapper_instance;

pub(super) fn descriptor(action: Action) -> Value {
    let detail = match action {
        Action::WrapperParameters => "Open or focus the generic parameter page.",
        Action::WrapperNative => "Show the already open native editor in its existing wrapper.",
        Action::WrapperStandalone => "Move the already open editor to a separate window.",
        Action::WrapperClose => "Close the existing wrapper.",
        _ => unreachable!(),
    };
    json!({
        "id":action.id(),"name":action.name(),"kind":"builtin","handler":"workspace",
        "category":"Workspace","when":"hasProject","expose_to_mcp":true,"undo":"session",
        "permissions":["actions.invoke","ui.write","windows.control"],
        "description":format!("{detail} Request a running instance in the focused desktop window or execute_action.window. Omit instance only for a single running plug-in on the selected track. A successful request queues a UI event."),
        "inputSchema":{"type":"object","additionalProperties":false,"properties":{
            "instance":{"type":"string","description":"Plug-in instance ID from the current project."}
        }}
    })
}

impl Session {
    pub(super) fn wrapper_target(
        &self,
        action: Action,
        arguments: &Value,
        track: Option<&str>,
    ) -> Outcome<Value> {
        let instance = wrapper_instance(arguments).map_err(invalid)?;
        let devices = self
            .project()?
            .plugin_devices()
            .map(|(track, _, _, device)| (track.id.as_str(), device.instance_id.as_str()));
        target(action, instance, track, devices, |id| {
            let generation = self.hosts.running_generation(id)?;
            let open = self.hosts.editor_info(id, generation).is_some();
            Some((generation, open))
        })
    }
}

fn target<'a>(
    action: Action,
    instance: Option<&str>,
    track: Option<&str>,
    devices: impl Iterator<Item = (&'a str, &'a str)>,
    running: impl Fn(&str) -> Option<(u64, bool)>,
) -> Outcome<Value> {
    let mut matches = devices
        .filter(|&(owner, id)| match instance {
            Some(requested) => id == requested,
            None => Some(owner) == track,
        })
        .filter_map(|(_, id)| running(id).map(|state| (id, state)));
    let Some((id, (generation, open))) = matches.next() else {
        return Err((
            "unavailable",
            "No matching running plug-in instance.".into(),
        ));
    };
    if matches.next().is_some() {
        return Err(invalid("Specify a plug-in instance on this track."));
    }
    if matches!(action, Action::WrapperNative | Action::WrapperStandalone) && !open {
        return Err((
            "unavailable",
            "Open the native editor locally first.".into(),
        ));
    }
    Ok(json!({"instance":id,"generation":generation}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    #[test]
    fn wrapper_targets_only_running_instances_and_never_opens_native_editors() {
        let devices = [
            ("keys", "a"),
            ("keys", "b"),
            ("pad", "c"),
            ("pad", "stopped"),
        ];
        let resolve = |action, id, track| {
            target(
                action,
                id,
                track,
                devices.into_iter(),
                |instance| match instance {
                    "a" => Some((7, true)),
                    "b" => Some((7, false)),
                    "c" => Some((8, false)),
                    _ => None,
                },
            )
        };
        let pad = json!({"instance":"c","generation":8});
        assert_eq!(resolve(WrapperParameters, None, Some("pad")).unwrap(), pad);
        assert_eq!(resolve(WrapperClose, Some("c"), Some("keys")).unwrap(), pad);
        assert!(resolve(WrapperParameters, None, None).is_err());
        assert!(resolve(WrapperParameters, Some("stopped"), Some("pad")).is_err());
        for action in [WrapperNative, WrapperStandalone] {
            assert!(resolve(action, None, Some("keys")).is_err());
            assert!(resolve(action, Some("b"), None).is_err());
            assert_eq!(
                resolve(action, Some("a"), None).unwrap(),
                json!({"instance":"a","generation":7})
            );
        }
    }
}
