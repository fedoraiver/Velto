use std::ptr;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    },
};
// The studio uses "Velto · …" in both languages. Detached viewports use
// "Velto  /  …". The caption distinguishes windows only within the child.
pub(crate) fn studio_title(title: &[u16]) -> bool {
    let mut units = title.iter().copied();
    "Velto · "
        .encode_utf16()
        .all(|unit| units.next() == Some(unit))
}

pub(crate) fn focus(child: &std::process::Child) {
    struct Search {
        pid: u32,
        window: HWND,
    }

    unsafe extern "system" fn find(window: HWND, data: LPARAM) -> i32 {
        // EnumWindows invokes this callback synchronously with our search.
        let search = unsafe { &mut *(data as *mut Search) };
        let mut pid = 0;
        let mut title = [0u16; 32];
        unsafe {
            if GetWindowThreadProcessId(window, &mut pid) == 0
                || pid != search.pid
                || IsWindowVisible(window) == 0
                || !GetWindow(window, GW_OWNER).is_null()
            {
                return 1;
            }
            GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
        }
        if studio_title(&title) {
            search.window = window;
            return 0;
        }
        1
    }

    let mut search = Search {
        pid: child.id(),
        window: ptr::null_mut(),
    };
    // Keep the child handle alive and recheck ownership after enumeration.
    // Windows can decline a foreground request from a background process.
    unsafe {
        EnumWindows(Some(find), ptr::from_mut(&mut search) as LPARAM);
        let window = search.window;
        let mut pid = 0;
        if !window.is_null() && GetWindowThreadProcessId(window, &mut pid) != 0 && pid == search.pid
        {
            if IsIconic(window) != 0 {
                ShowWindowAsync(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
}
