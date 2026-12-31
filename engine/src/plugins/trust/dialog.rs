//! A native decision on the engine's prompt thread. No client message
//! is a dialog response. The default button, Escape and failure all deny.
use super::{Choice, Identity, Lang, Purpose, Status};
use serde_json::Value;
use windows_sys::Win32::{
    Foundation::HWND,
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        DialogBoxIndirectParamW, EndDialog, GetDlgItem, WM_CLOSE, WM_COMMAND, WM_INITDIALOG,
        WS_BORDER, WS_CAPTION, WS_CHILD, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
    },
};

const DENY: u16 = 2; // IDCANCEL
const ONCE: u16 = 101;
const TRUST: u16 = 102;

unsafe extern "system" fn respond(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_INITDIALOG {
        return 1;
    }
    let id = w as u16;
    // SAFETY: Windows invokes this callback with the live dialog handle.
    // Accept only a button click from a control belonging to this dialog.
    unsafe {
        if msg == WM_CLOSE || (msg == WM_COMMAND && id == DENY) {
            EndDialog(hwnd, DENY as isize);
            return 1;
        }
        if msg == WM_COMMAND
            && w >> 16 == 0
            && matches!(id, ONCE | TRUST)
            && l != 0
            && GetDlgItem(hwnd, id.into()) as isize == l
        {
            EndDialog(hwnd, id as isize);
            return 1;
        }
    }
    0
}

fn string(words: &mut Vec<u16>, text: &str) {
    words.extend(text.encode_utf16().chain([0]));
}

// Standard DLGTEMPLATE and DLGITEMTEMPLATE use 16-bit dialog units and
// DWORD-aligned controls. Native dialog units scale with the system font.
fn control(words: &mut Vec<u16>, id: u16, class: u16, style: u32, rect: [u16; 4], label: &str) {
    if words.len() % 2 != 0 {
        words.push(0);
    }
    let style = style | WS_CHILD | WS_VISIBLE;
    words.extend([style as u16, (style >> 16) as u16, 0, 0]);
    words.extend(rect);
    words.extend([id, 0xffff, class]);
    string(words, label);
    words.push(0);
    words[4] += 1;
}

pub(super) fn ask(
    lang: Lang,
    purpose: &Purpose,
    plugin: &Identity,
    instance: &str,
    status: Status,
) -> Choice {
    let table: Value = serde_json::from_str(include_str!(
        "../../../../assets/locales/plugin-trust.zh-CN.json"
    ))
    .unwrap_or_default();
    let t = |key: &'static str| {
        if lang == Lang::Zh {
            table[key].as_str().unwrap_or(key)
        } else {
            key
        }
    };
    let title = t("Velto · Local plug-in approval");
    let question = match purpose {
        Purpose::Load => t("Load this plug-in with your Windows account privileges?"),
        Purpose::Editor => {
            t("Open this plug-in's native editor with your Windows account privileges?")
        }
    };
    let warning = match status {
        Status::Unavailable => {
            t("Velto could not verify persistent trust. Only one-time approval is available.")
        }
        Status::New => t(
            "Trust allows eligible local clients to load this exact version and open its editor. This is not a sandbox.",
        ),
        Status::Updated => t(
            "The fingerprint changed. Trust replaces the old version for both local loading and editor access.",
        ),
    };
    let path = plugin.path.escape_debug().to_string().replace("\\\\", "\\");
    let details = format!(
        "{}   {}   {}\r\n{}\r\n{}   {}\r\n{}   {}\r\nSHA-256   {}\r\n{}   {}",
        plugin.format.key().to_ascii_uppercase(),
        instance.escape_debug(),
        plugin.plugin_id.escape_debug(),
        path,
        t("Plug-in class"),
        plugin.class_id.escape_debug(),
        t("Plug-in module"),
        plugin.module_id.escape_debug(),
        plugin.fingerprint.escape_debug(),
        t("Trust scope"),
        t("Local loading and editor access only. No exports, shortcuts or automatic saving."),
    );
    // DS_MODALFRAME | DS_SETFONT | DS_CENTER. The normal caption permits dragging.
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | 0x0840 | 0x0080;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        0,
        0,
        0,
        362,
        216,
        0,
        0,
    ];
    string(&mut words, title);
    words.push(9);
    string(&mut words, "Segoe UI");
    let button = 0x80;
    let edit = 0x81;
    let label = 0x82;
    control(
        &mut words,
        DENY,
        button,
        WS_TABSTOP | 1,
        [10, 184, 64, 21],
        t("Deny"),
    );
    control(
        &mut words,
        ONCE,
        button,
        WS_TABSTOP,
        [80, 184, 80, 21],
        t("Allow once"),
    );
    if status != Status::Unavailable {
        control(
            &mut words,
            TRUST,
            button,
            WS_TABSTOP,
            [166, 184, 186, 21],
            t("Trust this plug-in and don't ask again"),
        );
    }
    control(&mut words, 103, label, 0x80, [10, 9, 342, 22], question);
    control(&mut words, 104, label, 0x80, [10, 32, 342, 32], warning);
    // ES_MULTILINE | ES_READONLY, with scrolling for long paths and IDs.
    control(
        &mut words,
        105,
        edit,
        WS_BORDER | WS_TABSTOP | WS_VSCROLL | 0x0804,
        [10, 65, 342, 111],
        &details,
    );
    words.push(0);
    let aligned: Vec<u32> = words
        .chunks_exact(2)
        .map(|pair| u32::from(pair[0]) | (u32::from(pair[1]) << 16))
        .collect();
    // SAFETY: The DWORD-aligned template and all strings are owned by this
    // synchronous call. There are no external pointers in the template.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(std::ptr::null()),
            aligned.as_ptr().cast(),
            std::ptr::null_mut(),
            Some(respond),
            0,
        )
    };
    match result {
        x if x == ONCE as isize => Choice::Once,
        x if x == TRUST as isize && status != Status::Unavailable => Choice::Remember,
        _ => Choice::Deny,
    }
}
