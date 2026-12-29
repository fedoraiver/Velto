//! Native hit testing for the main window. The title bar owns client actions.

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod hit_test;
#[cfg(test)]
mod tests;

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use windows::{active, install, maximize_hovered, update};

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub(crate) fn install(_: &eframe::CreationContext<'_>) {}

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub(crate) fn update(_: &egui::Context, _: Option<egui::Rect>) {}

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub(crate) fn active(_: &egui::Context) -> bool {
    false
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub(crate) fn maximize_hovered(_: &egui::Context) -> bool {
    false
}
