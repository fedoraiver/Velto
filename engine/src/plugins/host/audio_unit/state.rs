//! Store a single, bounded document property list. Keep dictionaries in
//! Core Foundation so that data, numbers and arrays retain their plist types.
use super::{Snapshot, abi::*};
use crate::plugins::macos::cf::Owned;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};

type Ref = *const c_void;
const XML: isize = 100;
const MAX: usize = 64 * 1024 * 1024;
const INVALID: &str = "Invalid or unsupported Audio Unit document state";

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, typ: isize, value: *mut c_void) -> u8;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFPropertyListCreateWithData(
        allocator: Ref,
        data: Ref,
        options: usize,
        format: *mut isize,
        error: *mut Ref,
    ) -> Ref;
    fn CFPropertyListCreateData(
        allocator: Ref,
        plist: Ref,
        format: isize,
        options: usize,
        error: *mut Ref,
    ) -> Ref;
}

fn owned(value: Ref) -> Result<Owned, String> {
    Owned::new(value).map_err(|_| INVALID.into())
}

fn validate(dict: &Owned, codes: [u32; 3]) -> Result<(), String> {
    // SAFETY: check each runtime CF type before using its type-specific API.
    // CFDictionaryGetValue borrows for at most the lifetime of dict.
    unsafe {
        if CFGetTypeID(dict.as_ptr()) != CFDictionaryGetTypeID() {
            return Err(INVALID.into());
        }
        let find = |key: &str| {
            let key = Owned::string(key).map_err(|_| INVALID)?;
            Ok::<_, String>(CFDictionaryGetValue(dict.as_ptr(), key.as_ptr()))
        };
        if !find("file-references")?.is_null() {
            return Err(
                "Audio Unit presets requiring external file references are unsupported".into(),
            );
        }
        // Some AUv3 fullState dictionaries omit all three legacy preset keys.
        let mut supplied = 0;
        for (key, code) in ["type", "subtype", "manufacturer"].into_iter().zip(codes) {
            let value = find(key)?;
            if value.is_null() {
                continue;
            }
            let mut number = 0i64;
            if CFGetTypeID(value) != CFNumberGetTypeID()
                || CFNumberGetValue(value, 4, (&raw mut number).cast()) == 0
                || (number != i64::from(code) && number != i64::from(code as i32))
            {
                return Err("Audio Unit preset class mismatch".into());
            }
            supplied += 1;
        }
        if supplied != 0 && supplied != 3 {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

fn encode(dict: &Owned, codes: [u32; 3]) -> Result<Snapshot, String> {
    validate(dict, codes)?;
    // SAFETY: XML serializes dictionary keys in a consistent order, required
    // by the worker's byte-for-byte startup and undo readback checks.
    unsafe {
        let data = owned(CFPropertyListCreateData(
            null(),
            dict.as_ptr(),
            XML,
            0,
            null_mut(),
        ))?;
        let n = CFDataGetLength(data.as_ptr()) as usize;
        if !(1..=MAX).contains(&n) {
            return Err("Audio Unit state exceeds 64 MiB".into());
        }
        let bytes = CFDataGetBytePtr(data.as_ptr());
        if bytes.is_null() {
            return Err(INVALID.into());
        }
        Ok(Snapshot {
            component: std::slice::from_raw_parts(bytes, n).to_vec(),
            controller: None,
        })
    }
}

fn decode(snapshot: &Snapshot, codes: [u32; 3]) -> Result<Owned, String> {
    let bytes = &snapshot.component;
    if snapshot.controller.is_some()
        || !(1..=MAX).contains(&bytes.len())
        || !bytes.starts_with(b"<?xml")
    {
        return Err(INVALID.into());
    }
    // SAFETY: CFData copies the bounded byte slice. Decode immutable objects only.
    let dict = unsafe {
        let data = owned(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize))?;
        let mut format = 0;
        let dict = owned(CFPropertyListCreateWithData(
            null(),
            data.as_ptr(),
            0,
            &mut format,
            null_mut(),
        ))?;
        if format != XML {
            return Err(INVALID.into());
        }
        dict
    };
    validate(&dict, codes)?;
    Ok(dict)
}

pub(super) fn capture(unit: Unit, codes: [u32; 3]) -> Result<Snapshot, String> {
    let raw =
        get::<Ref>(unit, DOCUMENT, GLOBAL, 0).or_else(|_| get(unit, CLASS_INFO, GLOBAL, 0))?;
    encode(&owned(raw)?, codes)
}

pub(super) fn restore(unit: Unit, codes: [u32; 3], snapshot: &Snapshot) -> Result<(), String> {
    let dict = decode(snapshot, codes)?;
    if encode(&dict, codes)?.component != snapshot.component {
        return Err(INVALID.into());
    }
    let raw = dict.as_ptr();
    set(unit, DOCUMENT, GLOBAL, 0, &raw).or_else(|_| set(unit, CLASS_INFO, GLOBAL, 0, &raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(body: &str) -> Snapshot {
        Snapshot {
            component: format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0">{body}</plist>"#
            )
            .into_bytes(),
            controller: None,
        }
    }
    #[test]
    fn document_plist_roundtrips_binary_payload_and_class_in_memory() {
        let codes = [1, 2, 3];
        let s = sample(
            "<dict><key>type</key><integer>1</integer><key>subtype</key><integer>2</integer><key>manufacturer</key><integer>3</integer><key>data</key><data>AP8A</data></dict>",
        );
        let canonical = encode(&decode(&s, codes).unwrap(), codes).unwrap();
        assert_eq!(
            encode(&decode(&canonical, codes).unwrap(), codes).unwrap(),
            canonical
        );
        assert!(decode(&s, [1, 2, 4]).is_err());
    }
    #[test]
    fn document_refuses_controllers_partial_ids_and_external_refs() {
        for body in [
            "<array/>",
            "<dict><key>type</key><integer>1</integer></dict>",
            "<dict><key>file-references</key><dict/></dict>",
        ] {
            assert!(decode(&sample(body), [1, 2, 3]).is_err());
        }
        let mut s = sample("<dict/>");
        assert!(decode(&s, [1, 2, 3]).is_ok());
        s.controller = Some(vec![]);
        assert!(decode(&s, [1, 2, 3]).is_err());
    }
}
