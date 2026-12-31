//! Overlap font I/O with native window setup. Only the UI thread installs fonts.
use egui::{Context, FontData, FontDefinitions, FontFamily};
use std::thread::{self, JoinHandle};

fn load() -> Option<FontDefinitions> {
    prepare(|path| std::fs::read(path).ok())
}

fn prepare(read: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<FontDefinitions> {
    let bytes = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ]
    .into_iter()
    .find_map(read)?;

    // Keep egui's Latin, monospace and symbol fonts ahead of the CJK fallback.
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("CJK".into(), FontData::from_owned(bytes).into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("CJK".into());
    }
    Some(fonts)
}

pub(crate) struct StartupFonts(Option<JoinHandle<Option<FontDefinitions>>>);

impl StartupFonts {
    pub(crate) fn start() -> Self {
        Self::spawn(load)
    }

    fn spawn(load: impl FnOnce() -> Option<FontDefinitions> + Send + 'static) -> Self {
        Self(
            thread::Builder::new()
                .name("startup-fonts".into())
                .spawn(load)
                .ok(),
        )
    }

    fn finish(
        mut self,
        fallback: impl FnOnce() -> Option<FontDefinitions>,
    ) -> Option<FontDefinitions> {
        match self.0.take() {
            Some(worker) => worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            // A failed spawn needs a synchronous read. A completed search with
            // no matching font is final and must not probe every path again.
            None => fallback(),
        }
    }

    pub(crate) fn install(self, ctx: &Context) {
        if let Some(fonts) = self.finish(load) {
            ctx.set_fonts(fonts);
        }
    }
}

impl Drop for StartupFonts {
    fn drop(&mut self) {
        // Native initialization can fail before the app creator runs.
        if let Some(worker) = self.0.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
pub(crate) fn install_fonts(ctx: &Context) {
    StartupFonts(None).install(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_preserves_font_priority_and_stops_after_the_first_hit() {
        let mut probes = Vec::new();
        let fonts = prepare(|path| {
            probes.push(path.to_owned());
            (probes.len() == 2).then(|| vec![1, 2, 3])
        })
        .unwrap();
        assert_eq!(
            probes,
            ["C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/simhei.ttf"]
        );
        let defaults = FontDefinitions::default();
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let (fallback, prefix) = fonts.families[&family].split_last().unwrap();
            assert_eq!(fallback, "CJK");
            assert_eq!(prefix, defaults.families[&family].as_slice());
        }
    }

    #[test]
    fn startup_joins_one_search_even_when_no_font_matches() {
        let (tx, rx) = std::sync::mpsc::channel();
        let fonts = StartupFonts::spawn(move || {
            let mut probes = 0;
            let result = prepare(|_| {
                probes += 1;
                None
            });
            tx.send(probes).unwrap();
            result
        });
        assert_eq!(rx.recv().unwrap(), 5);
        assert!(fonts.finish(|| panic!("repeated search")).is_none());
    }

    #[test]
    fn startup_reads_synchronously_only_if_the_worker_could_not_start() {
        let fonts = StartupFonts(None).finish(|| prepare(|_| Some(vec![1])));
        assert!(fonts.unwrap().font_data.contains_key("CJK"));
    }

    #[test]
    fn startup_reaps_the_worker_if_window_creation_fails() {
        let (tx, rx) = std::sync::mpsc::channel();
        let fonts = StartupFonts::spawn(move || {
            tx.send(()).unwrap();
            None
        });
        drop(fonts);
        assert_eq!(rx.try_recv(), Ok(()));
    }

    #[test]
    fn startup_records_the_installed_theme_but_not_later_preferences() {
        let mut studio = crate::Studio::default();
        let ctx = Context::default();
        let fonts = StartupFonts(Some(thread::spawn(|| None)));
        studio.install_startup_style(&ctx, fonts);
        let initial = studio.desktop.theme.base;
        assert_eq!(ctx.global_style().visuals.panel_fill, initial.bg);
        assert_eq!(studio.applied, Some(initial));
        studio.desktop.theme.base.zoom_percent += 1;
        assert_ne!(studio.applied, Some(studio.desktop.theme.base));
    }
}
