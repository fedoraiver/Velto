//! A managed root advertises its loaded project. Titles are neither unique
//! nor proof of a completed sync. Detached windows never publish this property.
use super::Studio;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetForegroundWindow, GetPropW, GetWindow, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, RemovePropW, SW_RESTORE, SetForegroundWindow, SetPropW,
        ShowWindowAsync,
    },
};

fn property(id: &str) -> Vec<u16> {
    format!("Velto.Project.{id}\0").encode_utf16().collect()
}

pub(super) struct Published {
    hwnd: isize,
    id: String,
}

impl Drop for Published {
    fn drop(&mut self) {
        let hwnd = self.hwnd as HWND;
        // The frame may already have been destroyed on application exit.
        if owner(hwnd) == std::process::id() {
            // SAFETY: This property belongs to our root. It holds no allocation.
            unsafe { RemovePropW(hwnd, property(&self.id).as_ptr()) };
        }
    }
}

impl Studio {
    pub(crate) fn publish_project_window(&mut self, frame: &eframe::Frame) {
        // Application calls this only for the engine's private desktop.
        self.collection.open.private_desktop = true;
        let id = self.ready_project_id();
        if self.collection.open.window.as_ref().map(|w| w.id.as_str()) == id {
            return;
        }
        let next = id.and_then(|id| {
            let RawWindowHandle::Win32(handle) = frame.window_handle().ok()?.as_raw() else {
                return None;
            };
            let hwnd = handle.hwnd.get() as HWND;
            // SAFETY: The live frame owns this HWND. The key is NUL-terminated
            // and the property value is just the handle, never dereferenced.
            let ok = unsafe { SetPropW(hwnd, property(id).as_ptr(), hwnd) };
            (ok != 0).then(|| Published {
                hwnd: handle.hwnd.get(),
                id: id.to_owned(),
            })
        });
        self.collection.open.window = next;
    }
}

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: The output points to a local DWORD. Stale handles fail closed.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

struct Search {
    pid: u32,
    key: Vec<u16>,
    window: HWND,
}

impl Search {
    fn matches(&self, hwnd: HWND) -> bool {
        // SAFETY: The key stays live throughout the lookup. We compare the
        // opaque property value without reading any other process's memory.
        unsafe {
            owner(hwnd) == self.pid
                && IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetPropW(hwnd, self.key.as_ptr()) == hwnd
        }
    }
}

unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows calls us synchronously with the live search below.
    let search = unsafe { &mut *(data as *mut Search) };
    if search.matches(hwnd) {
        search.window = hwnd;
        return 0;
    }
    1
}

// Run only on the open worker. Wait for startup or asynchronous restoration,
// but issue each native action at most once. Windows can refuse foreground.
pub(super) fn activate(pid: u32, id: &str) -> bool {
    let mut search = Search {
        pid,
        key: property(id),
        window: ptr::null_mut(),
    };
    let start = Instant::now();
    let mut restored = false;
    let mut requested = false;
    while start.elapsed() < Duration::from_secs(10) {
        // SAFETY: Enumeration borrows the search only for this call. Recheck
        // ownership and project identity before acting on a discovered HWND.
        unsafe {
            if search.window.is_null() {
                EnumWindows(Some(find), ptr::from_mut(&mut search) as LPARAM);
            }
            let hwnd = search.window;
            if !hwnd.is_null() {
                if !search.matches(hwnd) {
                    return false;
                }
                if IsIconic(hwnd) != 0 {
                    if !restored {
                        ShowWindowAsync(hwnd, SW_RESTORE);
                        restored = true;
                    }
                } else if GetForegroundWindow() == hwnd {
                    return true;
                } else if !requested {
                    SetForegroundWindow(hwnd);
                    requested = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}
