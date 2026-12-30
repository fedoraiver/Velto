//! Only resizing crosses the client boundary of the custom main window.

#[cfg(any(test, windows))]
mod hit_test;
#[cfg(test)]
mod tests;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::install;

#[cfg(not(windows))]
pub(crate) fn install(_: &eframe::CreationContext<'_>) -> Mode {
    Mode::Native
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The system owns the entire caption, including its buttons.
    #[default]
    Native,
    /// Decorations are hidden, but native resize hit testing is unavailable.
    #[cfg(any(windows, test))]
    Client,
    /// The root window subclass handles the resize edges.
    #[cfg(any(windows, test))]
    Subclass(isize),
}

impl Mode {
    /// Only commit to a custom title bar once the native caption is gone.
    /// A failed resize hook can fall back independently of the caption.
    #[cfg(any(windows, test))]
    fn configure(
        mut decorations: impl FnMut(bool),
        client_ready: impl FnOnce() -> bool,
        install_resize: impl FnOnce() -> Option<isize>,
    ) -> Self {
        decorations(false);
        if !client_ready() {
            decorations(true);
            return Self::Native;
        }
        install_resize().map_or(Self::Client, Self::Subclass)
    }

    pub(crate) fn custom_titlebar(self, ctx: &egui::Context) -> bool {
        !matches!(self, Self::Native) && ctx.viewport_id() == egui::ViewportId::ROOT
    }

    pub(crate) fn update(self, ui: &egui::Ui) {
        if !self.custom_titlebar(ui.ctx()) {
            return;
        }
        match self {
            Self::Native => {}
            #[cfg(any(windows, test))]
            Self::Client => hit_test::resize_from_client(ui),
            #[cfg(windows)]
            Self::Subclass(hwnd) => windows::update(hwnd, ui.ctx()),
            #[cfg(all(test, not(windows)))]
            Self::Subclass(_) => {}
        }
    }
}
