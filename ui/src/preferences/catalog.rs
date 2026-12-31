//! Settings navigation and search share one table of editable fields and
//! destinations. Never replace the desktop or write an editor's pending data.
mod bindings;
mod controls;
mod registry;
mod search;
#[cfg(test)]
mod tests;

use super::{Desktop, KEYBOARD, MOUSE, PAGES, navigation::group_name};
use crate::{extensions::Extensions, tr};
use egui::Ui;
use registry::SETTINGS;
use std::sync::LazyLock;
use velto_protocol::{BackupSettings, Status};

pub(super) use controls::{number, switch};

static DEFAULTS: LazyLock<Desktop> = LazyLock::new(Desktop::default);

pub(super) struct Sources<'a> {
    pub extensions: &'a Extensions,
    pub backups: &'a BackupSettings,
    pub status: &'a Status,
}

struct Setting {
    id: &'static str,
    page: usize,
    target: &'static str,
    label: &'static str,
    help: &'static str,
    mode: Mode,
}

enum Mode {
    Edit {
        draw: fn(&mut Ui, &mut Desktop, bool, &str, &str),
        changed: fn(&Desktop) -> bool,
        reset: fn(&mut Desktop),
    },
    // The original editor owns validation, confirmation and any engine request.
    Link(fn(&Desktop, &Sources<'_>, bool) -> bool),
}

pub(super) struct Item {
    pub page: usize,
    pub id: String,
    pub target: &'static str,
    pub layer: Option<String>,
    title: String,
    detail: String,
    modified: bool,
    setting: Option<&'static Setting>,
}

fn page_name(page: usize) -> &'static str {
    let page = if page == MOUSE { KEYBOARD } else { page };
    PAGES
        .iter()
        .find(|(id, _)| *id == page)
        .expect("Settings page")
        .1
}

pub(super) fn results(
    d: &Desktop,
    query: &str,
    modified: bool,
    zh: bool,
    sources: Sources<'_>,
) -> Vec<Item> {
    let query = search::Query::new(query);
    let mut hits = Vec::new();
    for (setting, index) in SETTINGS.iter().zip(search::INDEX.iter()) {
        let changed = match setting.mode {
            Mode::Edit { changed, .. } => changed(d),
            Mode::Link(changed) => changed(d, &sources, zh),
        };
        if modified && !changed {
            continue;
        }
        if let Some(score) = query.score(index, &[]) {
            hits.push((
                score,
                Item {
                    id: setting.id.to_owned(),
                    page: setting.page,
                    target: setting.target,
                    layer: None,
                    title: tr(zh, setting.label),
                    detail: tr(zh, setting.help),
                    modified: changed,
                    setting: Some(setting),
                },
            ));
        }
    }
    bindings::append(&mut hits, d, sources.extensions, &query, modified, zh);
    hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    hits.into_iter().map(|(_, item)| item).collect()
}

fn resettable(d: &Desktop, pages: &[usize]) -> impl Iterator<Item = fn(&mut Desktop)> {
    SETTINGS.iter().filter_map(move |s| match s.mode {
        Mode::Edit { changed, reset, .. } if pages.contains(&s.page) && changed(d) => Some(reset),
        _ => None,
    })
}

pub(super) fn can_reset(d: &Desktop, pages: &[usize]) -> bool {
    resettable(d, pages).next().is_some()
}

pub(super) fn reset(d: &mut Desktop, pages: &[usize]) {
    for restore in resettable(d, pages).collect::<Vec<_>>() {
        restore(d);
    }
}

fn editor(ui: &mut Ui, d: &mut Desktop, s: &Setting, zh: bool) {
    let Mode::Edit {
        draw,
        changed,
        reset,
    } = s.mode
    else {
        return;
    };
    let enabled = s.id != "auto_open_plugin_editors" || d.auto_start_plugins;
    ui.add_enabled_ui(enabled, |ui| {
        draw(ui, d, zh, &tr(zh, s.label), &tr(zh, s.help));
    });
    if changed(d) {
        ui.horizontal_wrapped(|ui| {
            ui.weak(tr(zh, "Modified"));
            // Format priority already draws its own reset button.
            if s.id != "plugin_format_order"
                && ui.small_button(tr(zh, "Reset this setting")).clicked()
            {
                reset(d);
            }
        });
    }
}

pub(super) fn page_rows(ui: &mut Ui, d: &mut Desktop, page: usize, zh: bool) {
    let rows = SETTINGS.iter().filter(|s| {
        s.page == page
            && matches!(s.mode, Mode::Edit { .. })
            && matches!(
                s.target,
                "Notification duration (seconds)" | "Mouse" | "Plug-ins"
            )
    });
    for (i, s) in rows.enumerate() {
        if i != 0 {
            ui.separator();
        }
        ui.push_id(s.id, |ui| editor(ui, d, s, zh));
    }
}

pub(super) fn row(ui: &mut Ui, d: &mut Desktop, item: &Item, zh: bool) -> bool {
    ui.push_id(&item.id, |ui| {
        let page = page_name(item.page);
        let mut path = format!("{}  ›  {}", tr(zh, group_name(item.page)), tr(zh, page));
        if item.target != page && tr(zh, item.target) != item.title {
            path.push_str("  ›  ");
            path.push_str(&tr(zh, item.target));
        }
        if let Some(layer) = &item.layer
            && let Some(layer) = d.layers.iter().find(|l| l.id == *layer)
        {
            path.push_str("  ›  ");
            path.push_str(layer.title());
        }
        let mut jump = false;
        ui.horizontal_wrapped(|ui| {
            ui.weak(path);
            jump = ui.small_button(tr(zh, "Go to setting")).clicked();
        });
        if let Some(s) = item.setting
            && matches!(s.mode, Mode::Edit { .. })
        {
            editor(ui, d, s, zh);
        } else {
            ui.horizontal_wrapped(|ui| {
                jump |= ui.link(&item.title).clicked();
                if item.modified {
                    ui.weak(tr(zh, "Modified"));
                }
            });
            if !item.detail.is_empty() {
                ui.weak(&item.detail);
            }
        }
        jump
    })
    .inner
}
