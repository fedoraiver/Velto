//! Only the probe child calls these Windows x64 VST3 ABI slots.
//! See Steinberg pluginterfaces/base/{funknown,ipluginbase}.h and public.sdk/source/vst/utility/uid.h.
use super::*;
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::*,
};

#[repr(C)]
struct FactoryInfo {
    vendor: [u8; 64],
    url: [u8; 256],
    email: [u8; 128],
    flags: i32,
}

#[repr(C)]
struct ClassInfo {
    cid: [u8; 16],
    cardinality: i32,
    category: [u8; 32],
    name: [u8; 64],
}

#[repr(C)]
struct Factory {
    vtable: *const VTable,
}

#[repr(C)]
struct VTable {
    query_interface: *const (),
    add_ref: *const (),
    release: unsafe extern "system" fn(*mut Factory) -> u32,
    info: unsafe extern "system" fn(*mut Factory, *mut FactoryInfo) -> i32,
    count: unsafe extern "system" fn(*mut Factory) -> i32,
    class: unsafe extern "system" fn(*mut Factory, i32, *mut ClassInfo) -> i32,
}

type Lifecycle = unsafe extern "system" fn() -> bool;
type GetFactory = unsafe extern "system" fn() -> *mut Factory;

fn string(data: &[u8]) -> String {
    String::from_utf8_lossy(data.split(|b| *b == 0).next().unwrap()).into_owned()
}

fn cid(mut bytes: [u8; 16]) -> String {
    // UID::toString uses COM GUID fields on Windows.
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    format!("{:032X}", u128::from_be_bytes(bytes))
}

unsafe fn classes(ptr: *mut Factory, vt: &VTable) -> Result<Scan, String> {
    // SAFETY: output records are POD in the base IPluginFactory ABI.
    unsafe {
        let mut info: FactoryInfo = std::mem::zeroed();
        if (vt.info)(ptr, &mut info) != 0 {
            return Err("getFactoryInfo failed".into());
        }
        let count = (vt.count)(ptr);
        if !(0..=MAX_CLASSES as i32).contains(&count) {
            return Err("Invalid VST3 factory class count".into());
        }
        let mut classes = Vec::new();
        for index in 0..count {
            let mut item: ClassInfo = std::mem::zeroed();
            if (vt.class)(ptr, index, &mut item) != 0 {
                return Err(format!("getClassInfo failed at index {index}"));
            }
            if string(&item.category) == PROCESSOR {
                let class = PluginClass {
                    plugin_id: String::new(),
                    cid: cid(item.cid),
                    name: string(&item.name),
                    vendor: string(&info.vendor),
                };
                if !valid(PluginFormat::Vst3, &class) {
                    return Err(format!("Invalid processor at index {index}"));
                }
                classes.push(class);
            }
        }
        Ok(Scan {
            classes,
            discardable: info.flags & 1 != 0,
        })
    }
}

unsafe fn inspect(module: HMODULE) -> Result<Scan, String> {
    // SAFETY: use only documented VST3 entry points while the DLL is loaded. A broken
    // implementation may terminate or hang this child, never the control process.
    unsafe {
        let get = GetProcAddress(module, c"GetPluginFactory".as_ptr().cast())
            .ok_or("Missing GetPluginFactory")?;
        let get: GetFactory = std::mem::transmute(get);
        let init = GetProcAddress(module, c"InitDll".as_ptr().cast());
        let exit = GetProcAddress(module, c"ExitDll".as_ptr().cast());
        if let Some(init) = init {
            let init: Lifecycle = std::mem::transmute(init);
            if !init() {
                return Err("InitDll failed".into());
            }
        }
        let ptr = get();
        let result = if ptr.is_null() || (*ptr).vtable.is_null() {
            Err("Invalid VST3 factory".into())
        } else {
            let vt = &*(*ptr).vtable;
            let result = classes(ptr, vt);
            (vt.release)(ptr);
            result
        };
        if let Some(exit) = exit {
            let exit: Lifecycle = std::mem::transmute(exit);
            if !exit() {
                return Err("ExitDll failed".into());
            }
        }
        result
    }
}

pub(super) fn enumerate(binary: &Path) -> Result<Scan, String> {
    let path = wide(binary.as_os_str());
    // SAFETY: NUL-terminated absolute path, restricted dependency search, no escaping DLL pointers.
    unsafe {
        let module = LoadLibraryExW(
            path.as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return Err(format!(
                "Cannot load VST3 module: {}",
                io::Error::last_os_error()
            ));
        }
        let result = inspect(module);
        FreeLibrary(module);
        result
    }
}
