//! Only the probe child calls these native VST3 ABI slots.
//! See Steinberg pluginterfaces/base/{funknown,ipluginbase}.h and public.sdk/source/vst/utility/uid.h.
use super::*;
use crate::plugins::library::Library;
use velto_protocol::plugins::PluginRole;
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
struct ClassInfo2 {
    base: ClassInfo,
    flags: u32,
    sub_categories: [u8; 128],
    vendor: [u8; 64],
    version: [u8; 64],
    sdk_version: [u8; 64],
}

impl ClassInfo2 {
    fn role(&self, expected: &[u8; 16]) -> PluginRole {
        if &self.base.cid != expected || string(&self.base.category) != PROCESSOR {
            return PluginRole::Unknown;
        }
        let Ok(categories) = std::ffi::CStr::from_bytes_until_nul(&self.sub_categories) else {
            return PluginRole::Unknown;
        };
        match categories.to_str() {
            Ok(tags) => discovery::vst3_role([tags]),
            Err(_) => PluginRole::Unknown,
        }
    }
}

#[repr(C)]
struct Factory {
    vtable: *const VTable,
}

#[repr(C)]
struct VTable {
    query_interface:
        Option<unsafe extern "system" fn(*mut Factory, *const u8, *mut *mut Factory) -> i32>,
    add_ref: *const (),
    release: unsafe extern "system" fn(*mut Factory) -> u32,
    info: unsafe extern "system" fn(*mut Factory, *mut FactoryInfo) -> i32,
    count: unsafe extern "system" fn(*mut Factory) -> i32,
    class: unsafe extern "system" fn(*mut Factory, i32, *mut ClassInfo) -> i32,
}

#[repr(C)]
struct VTable2 {
    base: VTable,
    create_instance: *const (),
    class2: Option<unsafe extern "system" fn(*mut Factory, i32, *mut ClassInfo2) -> i32>,
}

const _: () = assert!(size_of::<ClassInfo2>() == 440 && size_of::<VTable2>() == 64);

struct Factory2(*mut Factory);

impl Factory2 {
    unsafe fn query(ptr: *mut Factory, vt: &VTable) -> Option<Self> {
        // IPluginFactory2 IID from ipluginbase.h in Windows COM byte order.
        #[cfg(windows)]
        const IID: [u8; 16] = [
            0x50, 0xb6, 0x07, 0x00, 0x4b, 0xf2, 0x0b, 0x4c, 0xa4, 0x64, 0xed, 0xb9, 0xf0, 0x0b,
            0x2a, 0xbb,
        ];
        #[cfg(target_os = "macos")]
        const IID: [u8; 16] = [
            0x00, 0x07, 0xb6, 0x50, 0xf2, 0x4b, 0x4c, 0x0b, 0xa4, 0x64, 0xed, 0xb9, 0xf0, 0x0b,
            0x2a, 0xbb,
        ];
        let mut out = null_mut();
        // SAFETY: queryInterface grants a separate reference on success.
        unsafe {
            if (vt.query_interface?)(ptr, IID.as_ptr(), &mut out) != 0
                || out.is_null()
                || (*out).vtable.is_null()
            {
                return None;
            }
        }
        Some(Self(out))
    }

    fn role(&self, index: i32, expected: &[u8; 16]) -> PluginRole {
        // SAFETY: only the queried IPluginFactory2 has this extended vtable.
        unsafe {
            let vt = &*(*self.0).vtable.cast::<VTable2>();
            let mut info: ClassInfo2 = std::mem::zeroed();
            if vt
                .class2
                .is_some_and(|get| get(self.0, index, &mut info) == 0)
            {
                return info.role(expected);
            }
        }
        PluginRole::Unknown
    }
}

impl Drop for Factory2 {
    fn drop(&mut self) {
        // SAFETY: release the queried reference before the base factory and DLL.
        unsafe { ((*(*self.0).vtable).release)(self.0) };
    }
}

type Lifecycle = unsafe extern "system" fn() -> bool;
type GetFactory = unsafe extern "system" fn() -> *mut Factory;

fn string(data: &[u8]) -> String {
    String::from_utf8_lossy(data.split(|b| *b == 0).next().unwrap()).into_owned()
}

fn cid(bytes: [u8; 16]) -> String {
    // UID::toString uses COM GUID fields on Windows.
    #[cfg(windows)]
    let bytes = {
        let mut bytes = bytes;
        bytes[..4].reverse();
        bytes[4..6].reverse();
        bytes[6..8].reverse();
        bytes
    };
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
        let extended = Factory2::query(ptr, vt);
        let mut classes = Vec::new();
        for index in 0..count {
            let mut item: ClassInfo = std::mem::zeroed();
            if (vt.class)(ptr, index, &mut item) != 0 {
                return Err(format!("getClassInfo failed at index {index}"));
            }
            if string(&item.category) == PROCESSOR {
                let class = PluginClass {
                    role: extended.as_ref().map_or(PluginRole::Unknown, |factory| {
                        factory.role(index, &item.cid)
                    }),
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

pub(super) fn enumerate(_path: &Path, binary: &Path) -> Result<Scan, String> {
    #[cfg(target_os = "macos")]
    let bundle = crate::plugins::macos::cf::bundle(_path, binary).map_err(|e| e.to_string())?;
    let library = Library::open(binary)?;
    // SAFETY: these are the platform VST3 entry points. The library and
    // CFBundle (on macOS) outlive factory release and the exit call.
    unsafe {
        let get: GetFactory = std::mem::transmute(
            library
                .get(c"GetPluginFactory")
                .ok_or("Missing GetPluginFactory")?,
        );
        #[cfg(windows)]
        let exit = {
            if let Some(init) = library.get(c"InitDll") {
                stage(ScanStage::Initializing);
                let init: Lifecycle = std::mem::transmute(init);
                if !init() {
                    return Err("InitDll failed".into());
                }
            }
            library.get(c"ExitDll")
        };
        #[cfg(target_os = "macos")]
        let exit = {
            let init: unsafe extern "C" fn(*const std::ffi::c_void) -> bool =
                std::mem::transmute(library.get(c"bundleEntry").ok_or("Missing bundleEntry")?);
            let exit = library.get(c"bundleExit").ok_or("Missing bundleExit")?;
            stage(ScanStage::Initializing);
            if !init(bundle.as_ptr()) {
                return Err("bundleEntry failed".into());
            }
            Some(exit)
        };
        stage(ScanStage::Factory);
        let ptr = get();
        let result = if ptr.is_null() || (*ptr).vtable.is_null() {
            Err("Invalid VST3 factory".into())
        } else {
            let vt = &*(*ptr).vtable;
            stage(ScanStage::Enumerating);
            let result = classes(ptr, vt);
            if result.is_ok() {
                stage(ScanStage::Unloading);
            }
            (vt.release)(ptr);
            result
        };
        if let Some(exit) = exit {
            let exit: Lifecycle = std::mem::transmute(exit);
            if !exit() {
                return Err("VST3 module exit failed".into());
            }
        }
        result
    }
}

#[test]
fn extended_metadata_must_match_the_processor_and_identify_one_role() {
    // SAFETY: PClassInfo2 contains only integers and byte arrays.
    let mut info: ClassInfo2 = unsafe { std::mem::zeroed() };
    info.base.cid = [1; 16];
    info.base.category[..PROCESSOR.len()].copy_from_slice(PROCESSOR.as_bytes());
    info.sub_categories[..8].copy_from_slice(b"Fx|Delay");
    assert_eq!(info.role(&[1; 16]), PluginRole::Effect);
    assert_eq!(info.role(&[2; 16]), PluginRole::Unknown);
    info.sub_categories[..13].copy_from_slice(b"Fx|Instrument");
    assert_eq!(info.role(&[1; 16]), PluginRole::Unknown);
    info.sub_categories.fill(b'x');
    assert_eq!(info.role(&[1; 16]), PluginRole::Unknown);
}

#[test]
fn vst3_native_class_ids_match_the_sdk_and_moduleinfo_spelling() {
    #[cfg(windows)]
    let bytes = [
        0x33, 0x22, 0x11, 0, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
    ];
    #[cfg(target_os = "macos")]
    let bytes = [
        0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
    ];
    assert_eq!(cid(bytes), "00112233445566778899AABBCCDDEEFF");
}
