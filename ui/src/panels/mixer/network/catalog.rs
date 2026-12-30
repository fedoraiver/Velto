//! Only the desktop's published, available, unambiguous versions can create devices.
use super::*;
use crate::plugins::placement::{self, Version};
use std::collections::HashSet;
use velto_protocol::plugins::{
    PluginCatalog, PluginClass, PluginDevice, PluginFormat, PluginModule, PluginRole, ScanOutcome,
};

const MISSING: &str = "The plug-in list changed. Refresh the list and choose again.";

fn key(format: PluginFormat, cid: &str) -> (PluginFormat, String) {
    (
        format,
        if format == PluginFormat::Clap {
            cid.into()
        } else {
            cid.to_ascii_uppercase()
        },
    )
}

fn ambiguous(catalog: &PluginCatalog) -> HashSet<(PluginFormat, String)> {
    let mut seen = HashSet::new();
    let mut blocked = HashSet::new();
    for module in &catalog.modules {
        for class in &module.classes {
            let id = key(module.format, &class.cid);
            if !seen.insert(id.clone()) {
                blocked.insert(id);
            }
        }
        blocked.extend(module.duplicates.iter().map(|cid| key(module.format, cid)));
    }
    blocked
}

fn available(catalog: &PluginCatalog) -> bool {
    catalog.discovered && !catalog.busy && catalog.error.is_none()
}

fn pinned(
    module: &PluginModule,
    class: &PluginClass,
    instance: &str,
) -> Option<(Kind, PluginDevice)> {
    if module.error.is_some()
        || module
            .scan
            .is_none_or(|s| s.outcome != ScanOutcome::Success)
    {
        return None;
    }
    let kind = match class.role {
        PluginRole::Effect => Kind::Effect,
        PluginRole::Instrument => Kind::Instrument,
        PluginRole::Unknown => return None,
    };
    let pin = module.fingerprint.as_deref()?;
    let device =
        PluginDevice::new(module.format, instance.into(), &class.cid, Some(pin), false).ok()?;
    Some((kind, device))
}

fn choice(
    row: &Version<'_>,
    blocked: &HashSet<(PluginFormat, String)>,
    instance: &str,
) -> Option<(Kind, PluginDevice)> {
    if row.problem.is_some() || blocked.contains(&key(row.module.format, &row.class.cid)) {
        return None;
    }
    pinned(row.module, row.class, instance)
}

// Re-check the precise pin at the last click. A display name or a linked product
// in a different format cannot silently take the place of the selected device.
pub(super) fn check(ui: &Ui, base: &Network, graph: &Network) -> Result<(), String> {
    let mut added = graph
        .nodes
        .iter()
        .filter_map(|node| {
            let device = node.device.as_ref()?;
            let existing = base.nodes.iter().any(|old| {
                old.id == node.id
                    && old.kind == node.kind
                    && old.device.as_ref().is_some_and(|d| {
                        d.instance_id == device.instance_id
                            && d.format == device.format
                            && d.class_id == device.class_id
                            && d.fingerprint == device.fingerprint
                    })
            });
            (!existing).then_some((node.kind, device))
        })
        .peekable();
    if added.peek().is_none() {
        return Ok(());
    }
    let index = placement::index(ui.ctx()).ok_or(MISSING)?;
    if !available(&index.catalog) {
        return Err(MISSING.into());
    }
    let blocked = ambiguous(&index.catalog);
    for (kind, device) in added {
        if !index
            .rows(ui, &device.class_id.to_lowercase())
            .iter()
            .any(|row| {
                choice(row, &blocked, &device.instance_id).is_some_and(|(role, mut candidate)| {
                    candidate.bypassed = device.bypassed;
                    role == kind && candidate == *device
                })
            })
        {
            return Err(MISSING.into());
        }
    }
    Ok(())
}

pub(super) fn picker(
    ui: &mut Ui,
    zh: bool,
    query: &mut String,
    draft: &mut Draft,
    snapshot: &Snapshot,
    how: &Insert,
) -> Option<Node> {
    ui.set_width((ui.ctx().content_rect().width() - 32.).clamp(170., 360.));
    let Some(index) = placement::index(ui.ctx()).filter(|i| available(&i.catalog)) else {
        ui.weak(tr(zh, "No available pinned plug-ins."));
        return None;
    };
    widgets::text_field(
        ui,
        TextEdit::singleline(query)
            .hint_text(tr(zh, "Find name, path or class ID"))
            .desired_width(ui.available_width()),
    );
    let blocked = ambiguous(&index.catalog);
    let instrument = !matches!(how, Insert::Parallel(_))
        && !draft.graph.nodes.iter().any(|n| n.kind == Kind::Instrument);
    let rows: Vec<_> = index
        .rows(ui, &query.trim().to_lowercase())
        .into_iter()
        .filter(|row| {
            choice(row, &blocked, "choice")
                .is_some_and(|(kind, _)| kind == Kind::Effect || instrument)
        })
        .collect();
    if rows.is_empty() {
        ui.weak(tr(zh, "No available pinned plug-ins."));
    }
    let mut selected = None;
    let height = ui.spacing().interact_size.y;
    ScrollArea::vertical()
        .max_height(225.)
        .show_rows(ui, height, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (m, c) = (row.module, row.class);
                let role = if c.role == PluginRole::Instrument {
                    "Instrument"
                } else {
                    "Effect"
                };
                let label = format!(
                    "{} · {} · {} · {}",
                    tr(zh, role),
                    c.name,
                    m.format.key().to_uppercase(),
                    c.vendor
                );
                let clicked = ui
                    .push_id((m.format, &c.cid, &m.fingerprint), |ui| {
                        row.show(ui, zh, |ui| {
                            ui.add(
                                Button::new(label.as_str())
                                    .truncate()
                                    .min_size(vec2(ui.available_width(), height)),
                            )
                            .on_hover_text(format!(
                                "{label}\n{}\n{}",
                                c.cid,
                                m.fingerprint.as_deref().unwrap_or_default()
                            ))
                            .clicked()
                        })
                    })
                    .inner;
                if clicked
                    && let Some((kind, device)) =
                        choice(row, &blocked, &draft.fresh(snapshot, "instance"))
                {
                    selected = Some(Node {
                        id: draft.fresh(snapshot, "module"),
                        name: c.name.clone(),
                        kind,
                        device: Some(device),
                    });
                    ui.close();
                }
            }
        });
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use velto_protocol::plugins::{PluginScan, PluginSource};

    #[test]
    fn only_unambiguous_pinned_classes_with_known_role_are_offered() {
        let class = PluginClass {
            plugin_id: String::new(),
            cid: "org.example.room".into(),
            name: "Room".into(),
            vendor: "Test".into(),
            role: PluginRole::Effect,
        };
        let mut module = PluginModule {
            format: PluginFormat::Clap,
            id: "room".into(),
            path: String::new(),
            fingerprint: Some("a".repeat(64)),
            source: PluginSource::Cache,
            classes: vec![class.clone()],
            duplicates: vec![],
            error: None,
            scan: None,
        };
        let mut catalog = PluginCatalog {
            discovered: true,
            modules: vec![module.clone()],
            ..Default::default()
        };
        assert!(available(&catalog));
        assert!(ambiguous(&catalog).is_empty());
        assert!(pinned(&module, &class, "room_1").is_none());
        module.scan = Some(PluginScan {
            outcome: ScanOutcome::Success,
            stage: None,
            elapsed_ms: None,
            limit_ms: None,
            declared_io: None,
        });
        let (kind, d) = pinned(&module, &class, "room_1").unwrap();
        assert_eq!(kind, Kind::Effect);
        assert_eq!(d.fingerprint, module.fingerprint);
        catalog.busy = true;
        assert!(!available(&catalog));
        catalog.modules.push(module.clone());
        assert!(ambiguous(&catalog).contains(&key(module.format, &class.cid)));
        catalog.modules.pop();
        catalog.modules[0].duplicates.push(class.cid.clone());
        assert!(ambiguous(&catalog).contains(&key(module.format, &class.cid)));
        assert!(
            pinned(
                &module,
                &PluginClass {
                    role: PluginRole::Unknown,
                    ..class.clone()
                },
                "room"
            )
            .is_none()
        );
        module.scan = Some(PluginScan {
            outcome: ScanOutcome::Crash,
            stage: None,
            elapsed_ms: None,
            limit_ms: None,
            declared_io: None,
        });
        assert!(pinned(&module, &class, "room").is_none());
        module.scan.as_mut().unwrap().outcome = ScanOutcome::Success;
        for pin in [None, Some("z".repeat(64)), Some("0".repeat(63))] {
            module.fingerprint = pin;
            assert!(pinned(&module, &class, "room").is_none());
        }
    }
}
