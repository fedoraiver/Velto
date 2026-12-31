use super::*;

/// Workspace and toolbar restoration are separate, explicit commands. Neither
/// can be reached through the general page, group or global reset menu.
#[derive(Clone, Copy, Debug, Hash)]
pub(super) enum Scope {
    Page(usize),
    Group(usize),
    All,
    Workspace,
    Toolbar,
}

impl Scope {
    fn pages(self) -> Vec<usize> {
        let mut ids = match self {
            Self::Page(page) => vec![top_page(page)],
            Self::Group(page) => GROUPS
                .iter()
                .find(|(_, ids)| ids.contains(&top_page(page)))
                .expect("Settings group")
                .1
                .to_vec(),
            Self::All => PAGES.iter().map(|&(id, _)| id).collect(),
            Self::Workspace | Self::Toolbar => vec![],
        };
        if ids.contains(&KEYBOARD) {
            ids.push(MOUSE);
        }
        ids
    }

    fn title(self) -> &'static str {
        match self {
            Self::Page(_) => "Reset page",
            Self::Group(_) => "Reset group",
            Self::All => "Reset all preferences",
            Self::Workspace => "Reset workspace",
            Self::Toolbar => "Reset toolbar",
        }
    }

    fn affected(self, zh: bool) -> String {
        match self {
            Self::Workspace => tr(
                zh,
                "Restore the default panel arrangement. Saved layouts and custom panel definitions are kept.",
            ),
            Self::Toolbar => tr(
                zh,
                "Replace the current toolbar with the factory actions in their original order.",
            ),
            Self::Page(page) => tr(zh, page_name(page)),
            Self::Group(page) => tr(zh, group_name(page)),
            Self::All => tr(zh, "All settings groups"),
        }
    }

    pub(super) fn apply(self, d: &mut Desktop) {
        match self {
            Self::Workspace => d.workspace = Workspace::default(),
            Self::Toolbar => d.toolbar = actions::toolbar(),
            _ => catalog::reset(d, &self.pages()),
        }
    }
}

impl Preferences {
    pub(super) fn reset_menu(&mut self, ui: &mut Ui, d: &Desktop, page: Option<usize>) {
        let zh = self.zh;
        ui.menu_button(tr(zh, "Reset"), |ui| {
            for scope in [
                page.map(Scope::Page),
                page.map(Scope::Group),
                Some(Scope::All),
            ]
            .into_iter()
            .flatten()
            {
                let enabled = self.error.is_none() && catalog::can_reset(d, &scope.pages());
                if ui
                    .add_enabled(enabled, Button::new(tr(zh, scope.title())))
                    .on_hover_text(scope.affected(zh))
                    .on_disabled_hover_text(tr(zh, "No saved changes can be reset here."))
                    .clicked()
                {
                    self.navigation.reset = Some(scope);
                    ui.close();
                }
            }
        });
    }

    pub(in crate::preferences) fn confirm_reset(&mut self, ctx: &Context, d: &mut Desktop) {
        let Some(scope) = self.navigation.reset else {
            return;
        };
        let zh = self.zh;
        let t = |s| tr(zh, s);
        let id = Id::new(("settings-reset", scope));
        let dialog = widgets::modal(ctx, id).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(1., 450.));
            let title = RichText::new(t(scope.title())).heading();
            if !widgets::modal_title(ui, Label::new(title)) {
                return false;
            }
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 150.).max(40.)).show(ui, |ui| {
                ui.strong(scope.affected(zh));
                if !matches!(scope, Scope::Workspace | Scope::Toolbar) {
                    ui.label(t("Restore the default values of editable preferences in this scope, including items outside your search."));
                    ui.weak(t("Your language, bindings, presets, layouts, toolbar, permissions, device and backup settings, history policies, plug-in folders and drafts are kept."));
                }
                if let Some(error) = &self.error {
                    ui.colored_label(d.theme.warning, error);
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("Cancel")).clicked() {
                    ui.close_kind(UiKind::Modal);
                }
                ui.add_enabled(self.error.is_none(), Button::new(t("Confirm reset"))).clicked()
            }).inner
        });
        if dialog.inner {
            scope.apply(d);
            self.navigation.reset = None;
        } else if dialog.should_close() {
            self.navigation.reset = None;
        }
    }
}
