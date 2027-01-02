//! Search folders are local settings supplied only to a verified desktop.
use crate::tr;
use egui::{Button, Label, ScrollArea, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velto_protocol::plugins::PluginFormat as Format;

// Only these settings diagnostics end with a path supplied by the engine.
pub(crate) fn folder_error(error: &str) -> std::borrow::Cow<'_, str> {
    if let Some((reason, path)) = error.split_once(": ")
        && matches!(
            reason,
            "Choose an absolute local plug-in folder"
                | "Duplicate vst3 folder"
                | "Duplicate vst2 folder"
                | "Duplicate clap folder"
        )
    {
        return format!("{reason}: {}", crate::widgets::UiPath::new(path)).into();
    }
    error.into()
}

fn format_label(format: Format) -> &'static str {
    match format {
        Format::Vst2 => "VST (VST2)",
        Format::Clap => "CLAP",
        Format::Vst3 => "VST3",
        Format::Auv2 => "AUv2",
        Format::Auv3 => "AUv3",
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Source {
    Default,
    Launch,
    Custom,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Folder {
    format: Format,
    path: String,
    enabled: bool,
    #[serde(skip_serializing)]
    source: Source,
}

impl Folder {
    fn draw(&mut self, ui: &mut Ui, zh: bool) -> bool {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.enabled, format_label(self.format));
            let remove = match self.source {
                Source::Custom => ui.small_button(tr(zh, "Remove")).clicked(),
                source => {
                    let label = if source == Source::Launch {
                        "At launch"
                    } else {
                        "Default"
                    };
                    ui.weak(tr(zh, label));
                    false
                }
            };
            let display = crate::widgets::display_path(&self.path);
            ui.add(Label::new(display.clone()).truncate())
                .on_hover_text(display.clone())
                .on_disabled_hover_text(display);
            remove
        })
        .inner
    }
}

#[derive(Deserialize)]
struct Snapshot {
    paths_version: String,
    search_paths: Vec<Folder>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    #[serde(default)]
    check_on_startup: bool,
    #[serde(default)]
    audio_unit_registry: bool,
}

#[derive(Default)]
pub(super) struct Folders {
    saved: Option<Snapshot>,
    draft: Vec<Folder>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    check_on_startup: bool,
    pub(super) stale: bool,
    scan_denied: bool,
}

impl Folders {
    pub(super) fn available(&self) -> bool {
        self.saved.is_some()
    }

    pub(super) fn scan_blocked(&self) -> bool {
        self.stale
            || self.scan_denied
            || (cfg!(all(windows, target_arch = "x86_64"))
                && self
                    .saved
                    .as_ref()
                    .is_some_and(|s| s.paths_version.is_empty()))
    }

    pub(super) fn changed(&self) -> bool {
        self.saved.as_ref().is_some_and(|saved| {
            #[cfg(all(windows, target_arch = "x86_64"))]
            if self.check_on_startup != saved.check_on_startup {
                return true;
            }
            self.draft != saved.search_paths
        })
    }

    fn discard_edits(&mut self) {
        if let Some(saved) = &self.saved {
            self.draft.clone_from(&saved.search_paths);
            #[cfg(all(windows, target_arch = "x86_64"))]
            {
                self.check_on_startup = saved.check_on_startup;
            }
        }
    }

    pub(super) fn receive(&mut self, op: &str, reply: &Value) {
        let write = op == "set_plugin_paths";
        if reply["ok"] != true {
            if (write || op == "discover_plugins")
                && self.available()
                && matches!(reply["code"].as_str(), Some("conflict" | "stale"))
            {
                self.stale = true;
            }
            return;
        }
        // The verified desktop needs the same grants to discover and to scan.
        // A direct GUI without this field still goes through local confirmation.
        if op == "list_plugins" {
            self.scan_denied = reply["result"]["can_discover"] == false;
        }
        let Ok(snapshot) = Snapshot::deserialize(&reply["result"]) else {
            if write || op == "list_plugins" {
                *self = Self {
                    scan_denied: self.scan_denied,
                    ..Self::default()
                };
            }
            return;
        };
        if snapshot
            .search_paths
            .iter()
            .any(|row| row.format.is_audio_unit())
        {
            self.stale = true;
            return;
        }
        // A poll must never rebase unsaved edits onto another desktop's version.
        if !write && self.changed() {
            self.stale |= self
                .saved
                .as_ref()
                .is_some_and(|saved| saved.paths_version != snapshot.paths_version);
            return;
        }
        self.saved = Some(snapshot);
        self.discard_edits();
        self.stale = false;
    }

    #[cfg(any(windows, test))]
    fn add(&mut self, format: Format, path: String) {
        if format.is_audio_unit() {
            return;
        }
        if let Some(row) = self
            .draft
            .iter_mut()
            .find(|row| row.format == format && row.path.eq_ignore_ascii_case(&path))
        {
            row.enabled = true;
        } else {
            self.draft.push(Folder {
                format,
                path,
                enabled: true,
                source: Source::Custom,
            });
        }
    }

    fn save(&self, reset: bool) -> Option<Value> {
        let saved = self.saved.as_ref().filter(|_| !self.scan_blocked())?;
        let mut command = json!({"op": "set_plugin_paths", "paths_version": saved.paths_version, "discover":true});
        if reset {
            command["paths"] = json!([]);
            command["reset"] = true.into();
        } else {
            command["paths"] = json!(self.draft);
            #[cfg(all(windows, target_arch = "x86_64"))]
            if self.check_on_startup != saved.check_on_startup {
                command["check_on_startup"] = self.check_on_startup.into();
                command["discover"] = (self.draft != saved.search_paths).into();
            }
        }
        Some(command)
    }

    pub(super) fn startup_discovery(&self) -> Option<Value> {
        let saved = self.saved.as_ref()?;
        if self.scan_blocked()
            || self.changed()
            || saved.paths_version.is_empty()
            || (!(Format::Auv2.can_add() && saved.audio_unit_registry)
                && !saved.search_paths.iter().any(|row| row.enabled))
        {
            return None;
        }
        let mut request = json!({"op":"discover_plugins", "paths_version":saved.paths_version});
        if cfg!(all(windows, target_arch = "x86_64")) {
            request["startup"] = true.into();
        }
        Some(request)
    }

    pub(super) fn discover(&self) -> Option<Value> {
        if self.scan_blocked() {
            return None;
        }
        if self.changed() {
            let mut request = self.save(false)?;
            request["discover"] = true.into();
            Some(request)
        } else {
            let mut request = json!({"op":"discover_plugins"});
            if let Some(saved) = &self.saved {
                request["paths_version"] = json!(&saved.paths_version);
            }
            Some(request)
        }
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, busy: bool, zh: bool) -> Option<Value> {
        if self.scan_denied {
            ui.weak(tr(zh, "Plug-in scanning is unavailable in this session."));
        }
        self.saved.as_ref()?;
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        ui.strong(t("Plug-in search folders"));
        ui.add_enabled_ui(!busy && !self.scan_blocked(), |ui| {
            #[cfg(all(windows, target_arch = "x86_64"))]
            ui.checkbox(
                &mut self.check_on_startup,
                t("Check for plug-in changes at startup"),
            );
            let mut remove = None;
            ScrollArea::vertical()
                .id_salt("plugin-search-folders")
                .max_height(160.)
                .show(ui, |ui| {
                    for (index, row) in self.draft.iter_mut().enumerate() {
                        let id = ui.id().with((row.format, &row.path));
                        if ui.push_id(id, |ui| row.draw(ui, zh)).inner {
                            remove = Some(index);
                        }
                    }
                });
            if let Some(index) = remove {
                self.draft.remove(index);
            }
            if !self.draft.iter().any(|row| row.enabled) {
                ui.weak(t("No search folders selected."));
            }
            ui.horizontal_wrapped(|ui| {
                #[cfg(windows)]
                ui.menu_button(t("Add folder"), |ui| {
                    for format in [Format::Vst2, Format::Clap, Format::Vst3] {
                        if ui.button(format_label(format)).clicked() {
                            ui.close();
                            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                self.add(format, folder.to_string_lossy().into_owned());
                            }
                        }
                    }
                });
                if ui
                    .add_enabled(self.changed(), Button::new(t("Save folders")))
                    .clicked()
                {
                    request = self.save(false);
                }
                if ui.button(t("Restore defaults")).clicked() {
                    request = self.save(true);
                }
            });
        });
        if self.stale {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("Search folders changed elsewhere. Reload before editing."),
            );
            if ui
                .add_enabled(!busy, Button::new(t("Discard edits and reload")))
                .clicked()
            {
                self.discard_edits();
                request = Some(json!({"op": "list_plugins"}));
            }
        } else if self.changed() && self.draft == self.saved.as_ref()?.search_paths {
            ui.weak(t(
                "Choose Save folders to apply this setting without searching.",
            ));
        } else if self.changed() {
            ui.weak(t("Discover plug-ins will save your folder changes first."));
        }
        ui.separator();
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Studio, editor::live_tests::click, plugins::Manager};
    use egui::Context;

    fn catalog(version: &str, paths: Value) -> Value {
        json!({"ok":true,"result":{
            "busy":false,"discovered":false,"error":null,"modules":[],
            "paths_version":version,"search_paths":paths
        }})
    }

    #[test]
    fn ui_path_folders_preserve_raw_settings_and_only_format_known_errors() {
        let raw = r"\\?\UNC\studio\processors\FX";
        let friendly = if cfg!(windows) {
            r"\\studio\processors\FX"
        } else {
            raw
        };
        let mut folders = Folders::default();
        folders.receive("list_plugins", &catalog("v1", json!([])));
        folders.add(Format::Clap, raw.into());
        let ctx = Context::default();
        for busy in [false, true] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                assert!(folders.draw(ui, busy, false).is_none());
            });
            out.textures_delta.clear();
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t)
                if t.galley.text() == friendly))
            );
        }
        assert_eq!(folders.save(false).unwrap()["paths"][0]["path"], raw);
        for reason in [
            "Duplicate clap folder",
            "Choose an absolute local plug-in folder",
        ] {
            assert_eq!(
                folder_error(&format!("{reason}: {raw}")),
                format!("{reason}: {friendly}")
            );
        }
        let other = format!("Literal: {raw}");
        assert_eq!(folder_error(&other), other);
    }

    fn startup_page() -> Value {
        let mut page = catalog(
            "v1",
            json!([
                {"format":"clap","path":"D:/Extra","enabled":true,"source":"custom"}
            ]),
        );
        page["result"]["can_discover"] = true.into();
        page
    }

    fn startup_manager(page: &Value) -> Manager {
        let mut manager = Manager::default();
        let tools = [json!({"name":"list_plugins"})];
        assert_eq!(
            manager.take_status_request(&tools),
            Some(json!({"op":"list_plugins"}))
        );
        assert_eq!(manager.take_status_request(&tools), None);
        manager.receive("list_plugins", page);
        manager
    }

    #[test]
    fn audio_unit_registry_is_independent_of_folders_and_never_starts_a_scan() {
        let mut reply = startup_page();
        reply["result"]["search_paths"] = json!([]);
        reply["result"]["audio_unit_registry"] = json!(true);
        let mut manager = startup_manager(&reply);
        let request = manager.take_status_request(&[json!({"name":"discover_plugins"})]);
        assert_eq!(request.is_some(), Format::Auv3.can_add());
        assert!(manager.take_scan_request().is_none());
        manager.folders.add(Format::Auv3, "/example.appex".into());
        assert!(manager.folders.draft.is_empty());
    }

    #[test]
    fn startup_restores_the_verified_catalog_once_without_a_native_request() {
        let tools = [
            json!({"name":"list_plugins"}),
            json!({"name":"discover_plugins"}),
        ];
        let mut manager = startup_manager(&startup_page());
        let request = if cfg!(all(windows, target_arch = "x86_64")) {
            json!({"op":"discover_plugins","paths_version":"v1","startup":true})
        } else {
            json!({"op":"discover_plugins","paths_version":"v1"})
        };
        assert_eq!(manager.take_status_request(&tools), Some(request));
        assert_eq!(manager.take_status_request(&tools), None);
        let mut busy = startup_page();
        busy["result"]["busy"] = true.into();
        manager.receive("discover_plugins", &busy);
        manager.next_poll = Some(std::time::Instant::now());
        let first_poll = if cfg!(all(windows, target_arch = "x86_64")) {
            json!({"op":"list_plugins","include_preview":true})
        } else {
            json!({"op":"list_plugins"})
        };
        assert_eq!(manager.take_status_request(&tools), Some(first_poll));
        let mut restored = startup_page();
        restored["result"]["discovered"] = true.into();
        restored["result"]["modules"] = json!([{
            "id":"mock","path":"D:/Extra/mock.clap","format":"clap","source":"cache",
            "fingerprint":"ab".repeat(32),"error":null,"duplicates":[],
            "classes":[{"cid":"fixture","name":"Fixture","vendor":"Test","role":"unknown"}]
        }]);
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            let mut preview = restored.clone();
            preview["result"]["busy"] = true.into();
            manager.receive("list_plugins", &preview);
            assert!(manager.catalog.busy);
            assert_eq!(manager.catalog.modules[0].id, "mock");
            assert!(manager.next_poll.is_some());
            assert_eq!(manager.take_scan_request(), None);
            for _ in 0..3 {
                manager.next_poll = Some(std::time::Instant::now());
                assert_eq!(
                    manager.take_status_request(&tools),
                    Some(json!({"op":"list_plugins"}))
                );
                manager.receive("list_plugins", &busy);
                assert_eq!(manager.catalog.modules[0].id, "mock");
                assert!(manager.catalog.busy);
            }
        }
        manager.receive("list_plugins", &restored);
        assert_eq!(manager.catalog.modules[0].classes[0].name, "Fixture");
        assert_eq!(manager.take_scan_request(), None);
        assert_eq!(manager.take_status_request(&tools), None);
        manager.receive("list_plugins", &startup_page());
        assert_eq!(manager.take_status_request(&tools), None);
        assert_eq!(startup_manager(&restored).take_status_request(&tools), None);
        manager.receive("set_plugin_paths", &busy);
        assert!(manager.catalog.modules.is_empty());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn startup_preference_saves_without_refresh_and_survives_reconnect() {
        let ctx = Context::default();
        let mut studio = Studio {
            doc: Some(Box::new(Document {
                file: "mock.velto".into(),
                revision: 1,
                project: None,
                source: String::new(),
                error: None,
            })),
            ..Default::default()
        };
        studio.settings.open = true;
        let mut page = startup_page();
        page["result"]["discovered"] = true.into();
        page["result"]["modules"] = json!([{
            "id":"fx","path":"D:/Extra/fx.clap","format":"clap","source":"cache",
            "fingerprint":"ab".repeat(32),"classes":[],"duplicates":[],"error":null
        }]);
        studio.settings.plugins = startup_manager(&page);
        assert!(!studio.settings.plugins.folders.check_on_startup);
        assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
        let label = "Check for plug-in changes at startup";
        assert_eq!(click(&ctx, &mut studio, 0, label), None);
        let save = json!({"op":"set_plugin_paths","paths_version":"v1",
            "paths":[{"format":"clap","path":"D:/Extra","enabled":true}],
            "discover":false,"check_on_startup":true});
        assert_eq!(
            click(&ctx, &mut studio, 0, "Save folders"),
            Some(save.clone())
        );
        let manager = &mut studio.settings.plugins;
        manager.saving_paths = true;
        manager.receive(
            "set_plugin_paths",
            &json!({"ok":false,"code":"settings","error":"Write failed"}),
        );
        assert!(!manager.saving_paths);
        assert_eq!(manager.folders.save(false), Some(save.clone()));
        assert_eq!(manager.catalog.modules[0].id, "fx");
        manager.receive("list_plugins", &page);
        assert_eq!(click(&ctx, &mut studio, 0, "Save folders"), Some(save));
        page["result"]["paths_version"] = "v2".into();
        page["result"]["check_on_startup"] = true.into();
        studio.settings.plugins.receive("set_plugin_paths", &page);
        assert!(!studio.settings.plugins.folders.changed());
        assert_eq!(studio.settings.plugins.catalog.modules[0].id, "fx");
        studio.settings.plugins = startup_manager(&page);
        assert!(studio.settings.plugins.folders.check_on_startup);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discover plug-ins"),
            Some(json!({"op":"discover_plugins","paths_version":"v2"}))
        );
        assert_eq!(click(&ctx, &mut studio, 0, label), None);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Save folders"),
            Some(json!({"op":"set_plugin_paths","paths_version":"v2",
                "paths":[{"format":"clap","path":"D:/Extra","enabled":true}],
                "discover":false,"check_on_startup":false}))
        );
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn startup_draft_respects_versions_permissions_and_explicit_refresh() {
        let mut page = startup_page();
        page["result"]["check_on_startup"] = false.into();
        let mut manager = startup_manager(&page);
        let folders = &mut manager.folders;
        let mut invalid = page.clone();
        invalid["result"]["paths_version"] = "".into();
        let mut unversioned = startup_manager(&invalid);
        unversioned.folders.check_on_startup = true;
        assert!(unversioned.folders.save(false).is_none());
        folders.check_on_startup = true;
        assert!(folders.startup_discovery().is_none());
        let refresh = folders.discover().unwrap();
        assert_eq!(refresh["check_on_startup"], true);
        assert_eq!(refresh["discover"], true);
        folders.add(Format::Vst3, "D:/Other".into());
        let combined = folders.save(false).unwrap();
        assert_eq!(combined["discover"], true);
        assert_eq!(combined["check_on_startup"], true);
        assert_eq!(combined["paths"][1]["path"], "D:/Other");
        page["result"]["can_discover"] = false.into();
        folders.receive("list_plugins", &page);
        assert!(folders.save(false).is_none());
        assert!(folders.discover().is_none());
        page["result"]["can_discover"] = true.into();
        page["result"]["paths_version"] = "v2".into();
        folders.receive("list_plugins", &page);
        assert!(folders.stale);
        assert!(folders.check_on_startup);
        assert!(folders.save(false).is_none());
        folders.discard_edits();
        folders.receive("list_plugins", &page);
        assert!(!folders.check_on_startup);
        assert!(!folders.changed());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn empty_startup_result_is_reused_until_explicit_discovery() {
        let tools = [
            json!({"name":"list_plugins"}),
            json!({"name":"discover_plugins"}),
        ];
        for check in [false, true] {
            let mut page = startup_page();
            page["result"]["check_on_startup"] = check.into();
            let mut manager = startup_manager(&page);
            assert_eq!(
                manager.take_status_request(&tools),
                Some(json!({"op":"discover_plugins","startup":true,"paths_version":"v1"}))
            );
            page["result"]["discovered"] = true.into();
            manager.receive("discover_plugins", &page);
            for mut current in [manager, startup_manager(&page)] {
                assert_eq!(current.take_status_request(&tools), None);
                assert_eq!(current.take_scan_request(), None);
                assert_eq!(
                    current.folders.discover(),
                    Some(json!({"op":"discover_plugins","paths_version":"v1"}))
                );
            }
        }
    }

    #[test]
    fn startup_never_saves_drafts_or_discovers_without_current_folder_access() {
        let tools = [
            json!({"name":"list_plugins"}),
            json!({"name":"discover_plugins"}),
        ];
        for (key, value) in [
            ("can_discover", json!(false)),
            ("can_discover", Value::Null),
            ("paths_version", json!("")),
            ("search_paths", Value::Null),
            ("search_paths", json!([])),
            (
                "search_paths",
                json!([{"format":"vst3","path":"D:/VST","enabled":false,"source":"default"}]),
            ),
            ("discovered", json!(true)),
            ("error", json!("Previous failure")),
            ("busy", json!(true)),
        ] {
            let mut page = startup_page();
            page["result"][key] = value;
            let mut manager = startup_manager(&page);
            assert_eq!(manager.take_status_request(&tools), None, "{page}");
            assert_eq!(manager.take_scan_request(), None);
        }
        let mut manager = startup_manager(&startup_page());
        manager.folders.add(Format::Vst2, "D:/Draft".into());
        assert_eq!(manager.take_status_request(&tools), None);
        assert!(manager.folders.changed());
        let mut manager = startup_manager(&startup_page());
        assert_eq!(manager.take_status_request(&tools[..1]), None);
        assert_eq!(manager.take_status_request(&tools), None);
        let mut manager = startup_manager(&startup_page());
        manager.saving_paths = true;
        assert_eq!(manager.take_status_request(&tools), None);
    }

    #[test]
    fn discovery_saves_checked_formats_and_respects_the_returned_catalog() {
        let ctx = Context::default();
        let mut studio = Studio {
            doc: Some(Box::new(Document {
                file: "mock.velto".into(),
                revision: 1,
                project: None,
                source: String::new(),
                error: None,
            })),
            ..Default::default()
        };
        studio.settings.open = true;
        let original = catalog(
            "v1",
            json!([
                {"format":"vst2","path":"D:/VST","enabled":true,"source":"default"},
                {"format":"clap","path":"D:/CLAP","enabled":false,"source":"launch"},
                {"format":"vst3","path":"D:/Extra","enabled":true,"source":"custom"}
            ]),
        );
        studio.settings.plugins.receive("list_plugins", &original);
        assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
        assert_eq!(click(&ctx, &mut studio, 0, "VST (VST2)"), None);
        assert_eq!(click(&ctx, &mut studio, 0, "Remove"), None);
        studio.settings.plugins.receive("list_plugins", &original);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discover plug-ins"),
            Some(
                json!({"op":"set_plugin_paths","paths_version":"v1","discover":true,"paths":[
                    {"format":"vst2","path":"D:/VST","enabled":false},
                    {"format":"clap","path":"D:/CLAP","enabled":false}
                ]})
            )
        );
        studio.settings.plugins.saving_paths = true;
        assert_eq!(click(&ctx, &mut studio, 0, "Save folders"), None);
        let mut accepted = catalog("v2", json!([]));
        accepted["result"]["busy"] = true.into();
        studio
            .settings
            .plugins
            .receive("set_plugin_paths", &accepted);
        assert!(!studio.settings.plugins.saving_paths);
        assert_eq!(click(&ctx, &mut studio, 0, "Discover plug-ins"), None);
        accepted["result"]["busy"] = false.into();
        studio.settings.plugins.receive("list_plugins", &accepted);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discover plug-ins"),
            Some(json!({"op":"discover_plugins","paths_version":"v2"}))
        );
        assert_eq!(
            click(&ctx, &mut studio, 0, "Restore defaults"),
            Some(
                json!({"op":"set_plugin_paths","paths_version":"v2","paths":[],"reset":true,"discover":true})
            )
        );
        studio
            .settings
            .plugins
            .folders
            .add(Format::Clap, "D:/Extra".into());
        assert_eq!(
            click(&ctx, &mut studio, 0, "Save folders"),
            Some(
                json!({"op":"set_plugin_paths","paths_version":"v2","discover":true,"paths":[
                    {"format":"clap","path":"D:/Extra","enabled":true}
                ]})
            )
        );
        studio.settings.plugins.receive(
            "set_plugin_paths",
            &json!({"ok":false,"code":"conflict","error":"Folders changed"}),
        );
        assert_eq!(click(&ctx, &mut studio, 0, "Discover plug-ins"), None);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discard edits and reload"),
            Some(json!({"op":"list_plugins"}))
        );
        studio.settings.plugins.receive("list_plugins", &original);
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discover plug-ins"),
            Some(json!({"op":"discover_plugins","paths_version":"v1"}))
        );
    }

    #[test]
    fn empty_drafts_and_reused_folders_are_distinct_from_reset() {
        let mut folders = Folders::default();
        let rows = json!([
            {"format":"vst2","path":"D:/Shared","enabled":false,"source":"custom"}
        ]);
        folders.receive("list_plugins", &catalog("v1", rows));
        folders.draft.clear();
        assert_eq!(
            folders.save(false),
            Some(json!({"op":"set_plugin_paths","paths_version":"v1","paths":[],"discover":true}))
        );
        folders.add(Format::Vst2, "D:/Shared".into());
        folders.add(Format::Vst2, "d:/shared".into());
        folders.add(Format::Vst3, "D:/Shared".into());
        assert_eq!(
            folders.save(false).unwrap()["paths"],
            json!([
                {"format":"vst2","path":"D:/Shared","enabled":true},
                {"format":"vst3","path":"D:/Shared","enabled":true}
            ])
        );
    }

    #[test]
    fn busy_replies_keep_edits_and_new_versions_never_rebase_them() {
        let mut manager = Manager::default();
        let original = catalog("before", json!([]));
        manager.receive("list_plugins", &original);
        manager.folders.add(Format::Clap, "D:/New".into());
        let draft = manager.folders.save(false).unwrap();
        manager.receive("set_plugin_paths", &json!({"ok":false,"code":"busy"}));
        assert!(manager.catalog.busy);
        assert!(manager.next_poll.is_some());
        manager.receive("list_plugins", &original);
        assert_eq!(manager.folders.save(false), Some(draft));
        manager.receive("list_plugins", &catalog("after", json!([])));
        assert!(manager.folders.stale);
        assert_eq!(manager.folders.draft[0].path, "D:/New");
        assert_eq!(manager.folders.discover(), None);
        assert_eq!(manager.folders.save(false), None);
    }
}
