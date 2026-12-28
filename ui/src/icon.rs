use egui::{IconData, ViewportBuilder};
use std::sync::{Arc, LazyLock};

fn data() -> &'static Arc<IconData> {
    static ICON: LazyLock<Arc<IconData>> = LazyLock::new(|| {
        eframe::icon_data::from_png_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/velto.png")))
            .expect("Invalid Velto icon")
            .into()
    });
    &ICON
}

pub fn viewport() -> ViewportBuilder {
    ViewportBuilder::default().with_icon(Arc::clone(data()))
}

/// Use the same official PNG as the native window, cached per egui context.
pub fn image(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let key = egui::Id::new("velto-f-icon");
    let texture = ui
        .data(|d| d.get_temp::<egui::TextureHandle>(key))
        .unwrap_or_else(|| {
            let icon = data();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture =
                ui.ctx()
                    .load_texture("velto-f-icon", image, egui::TextureOptions::LINEAR);
            ui.data_mut(|d| d.insert_temp(key, texture.clone()));
            texture
        });
    ui.image((texture.id(), egui::Vec2::splat(size)))
}

#[cfg(windows)]
pub fn install_taskbar_icon(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[cfg(target_pointer_width = "64")]
    use windows_sys::Win32::UI::WindowsAndMessaging::SetClassLongPtrW;
    #[cfg(target_pointer_width = "32")]
    use windows_sys::Win32::UI::WindowsAndMessaging::SetClassLongW as SetClassLongPtrW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GCLP_HICON, ICON_BIG, LoadIconW, SendMessageW, WM_SETICON,
    };

    let Ok(RawWindowHandle::Win32(window)) = cc.window_handle().map(|handle| handle.as_raw())
    else {
        return;
    };
    let Some(instance) = window.hinstance else {
        return;
    };
    let hwnd = window.hwnd.get() as _;

    // eframe sets ICON_BIG only on the active window. Set it before the first
    // frame and supply the class default for detached windows created by winit.
    // SAFETY: The creation context owns this live window. LoadIconW returns a
    // shared handle to resource 1 (winresource's application icon) for its lifetime.
    unsafe {
        let icon = LoadIconW(instance.get() as _, std::ptr::without_provenance(1));
        if !icon.is_null() {
            SetClassLongPtrW(hwnd, GCLP_HICON, icon as _);
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as _, icon as _);
        }
    }
}
