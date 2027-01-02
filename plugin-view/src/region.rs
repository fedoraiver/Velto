use super::Source;
use crate::{FramePixels, Viewport};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgn, HRGN, NULLREGION, RGN_DIFF,
        RGN_ERROR, SetWindowRgn,
    },
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::IsWindowVisible,
};

impl Source {
    fn local_window(self) -> Option<HWND> {
        // SAFETY: read the current thread ID without acquiring the window.
        (unsafe { GetCurrentThreadId() } == self.owner && self.valid())
            .then_some(self.handle as HWND)
    }

    /// Restore the original unshaped frame. Only use for a window which
    /// was unshaped before embedding and is already hidden or cloaked.
    pub fn clear_region(self) -> bool {
        let Some(root) = self.local_window() else {
            return false;
        };
        // SAFETY: SetWindowRgn does not assume ownership of a null handle.
        unsafe { SetWindowRgn(root, std::ptr::null_mut(), 1) != 0 }
    }
}

/// An owned, clipped region for a borderless editor. All incoming occlusions
/// are in physical client pixels, including scroll and origin correction.
pub struct Region(HRGN);

impl Region {
    fn rect((left, top, right, bottom): (i32, i32, i32, i32)) -> Option<Self> {
        // SAFETY: all coordinates are bounded by the verified client.
        let handle = unsafe { CreateRectRgn(left, top, right, bottom) };
        (!handle.is_null()).then(|| Self(handle))
    }

    pub fn build(
        view: Viewport,
        pixels: FramePixels,
        guard: u8,
        holes: impl IntoIterator<Item = (i32, i32, i32, i32)>,
    ) -> Option<Self> {
        let guard = i32::from(guard);
        let region = Self::rect(pixels.region(view.bounds, false, guard))?;
        // Scroll and clip in the original physical space before rounding.
        for bounds in holes {
            let hole = Self::rect(pixels.region(bounds, true, guard))?;
            // SAFETY: both regions are live and owned locally.
            if unsafe { CombineRgn(region.0, region.0, hole.0, RGN_DIFF) } == RGN_ERROR {
                return None;
            }
        }
        Some(region)
    }

    /// Transfer the region only while the original source is hidden.
    /// Recheck the window after this operation, which can run user code.
    pub fn apply(self, source: Source) -> Option<()> {
        let root = source.local_window()?;
        // SAFETY: the caller owns the hidden frame, and Windows takes the
        // region handle only if the operation succeeds.
        unsafe {
            if IsWindowVisible(root) != 0 || SetWindowRgn(root, self.0, 1) == 0 {
                return None;
            }
        }
        std::mem::forget(self);
        Some(())
    }

    pub fn contains_window(&self, source: Source) -> Option<bool> {
        let root = source.local_window()?;
        let actual = Self::rect((0, 0, 0, 0))?;
        // SAFETY: GetWindowRgn copies into a private region. Subtract the
        // permitted pixels from that copy without mutating the window.
        unsafe {
            if GetWindowRgn(root, actual.0) == RGN_ERROR {
                return None;
            }
            let result = CombineRgn(actual.0, actual.0, self.0, RGN_DIFF);
            (result != RGN_ERROR).then_some(result == NULLREGION)
        }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: successfully transferred regions are no longer held here.
        unsafe { DeleteObject(self.0) };
    }
}
