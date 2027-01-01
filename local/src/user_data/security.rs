//! Security.framework performs the complete authenticated encryption operation.
//! The key is local to one account and shared by separately launched binaries.
use super::denied;
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    data::{CFData, CFDataRef},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::CFStringRef,
};
use std::{io, ptr::null_mut};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecAttrKeyType: CFTypeRef;
    static kSecAttrKeyTypeECSECPrimeRandom: CFTypeRef;
    static kSecAttrKeySizeInBits: CFTypeRef;
    static kSecAttrKeyClass: CFTypeRef;
    static kSecAttrKeyClassPrivate: CFTypeRef;
    static kSecKeyAlgorithmECIESEncryptionStandardVariableIVX963SHA256AESGCM: CFStringRef;

    fn SecKeyCreateRandomKey(attributes: CFDictionaryRef, error: *mut CFTypeRef) -> CFTypeRef;
    fn SecKeyCopyExternalRepresentation(key: CFTypeRef, error: *mut CFTypeRef) -> CFDataRef;
    fn SecKeyCreateWithData(
        data: CFDataRef,
        attributes: CFDictionaryRef,
        error: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn SecKeyCopyPublicKey(key: CFTypeRef) -> CFTypeRef;
    fn SecKeyCreateEncryptedData(
        key: CFTypeRef,
        algorithm: CFStringRef,
        data: CFDataRef,
        error: *mut CFTypeRef,
    ) -> CFDataRef;
    fn SecKeyCreateDecryptedData(
        key: CFTypeRef,
        algorithm: CFStringRef,
        data: CFDataRef,
        error: *mut CFTypeRef,
    ) -> CFDataRef;
}

fn attributes(generate: bool) -> CFDictionary<CFType, CFType> {
    // SAFETY: Security.framework owns the CFString constants. The dictionary
    // retains its entries. No permanent or interactive Keychain item is used.
    unsafe {
        let attr = |value| CFType::wrap_under_get_rule(value);
        let parameter = if generate {
            (
                attr(kSecAttrKeySizeInBits),
                CFNumber::from(256i32).as_CFType(),
            )
        } else {
            (attr(kSecAttrKeyClass), attr(kSecAttrKeyClassPrivate))
        };
        CFDictionary::from_CFType_pairs(&[
            (attr(kSecAttrKeyType), attr(kSecAttrKeyTypeECSECPrimeRandom)),
            parameter,
        ])
    }
}

unsafe fn key(raw: CFTypeRef) -> io::Result<CFType> {
    if raw.is_null() {
        return Err(denied());
    }
    // SAFETY: callers transfer one owned SecKey from a Create or Copy call.
    Ok(unsafe { CFType::wrap_under_create_rule(raw) })
}

unsafe fn bytes(raw: CFDataRef) -> io::Result<Vec<u8>> {
    if raw.is_null() {
        return Err(denied());
    }
    // SAFETY: callers transfer one owned CFData from a Create or Copy call.
    let data = unsafe { CFData::wrap_under_create_rule(raw) };
    Ok(data.bytes().to_vec())
}

pub(super) fn generate() -> io::Result<Vec<u8>> {
    // SAFETY: the attributes live through key creation, and the key remains
    // owned until the framework has returned the external representation.
    unsafe {
        let private = key(SecKeyCreateRandomKey(
            attributes(true).as_concrete_TypeRef(),
            null_mut(),
        ))?;
        bytes(SecKeyCopyExternalRepresentation(
            private.as_CFTypeRef(),
            null_mut(),
        ))
    }
}

pub(super) fn protect(secret: &[u8], data: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
    let secret = CFData::from_buffer(secret);
    let data = CFData::from_buffer(data);
    // SAFETY: all borrowed objects live through the call. A failed import or
    // authentication returns null. Never publish partial output on failure.
    unsafe {
        let private = key(SecKeyCreateWithData(
            secret.as_concrete_TypeRef(),
            attributes(false).as_concrete_TypeRef(),
            null_mut(),
        ))?;
        let algorithm = kSecKeyAlgorithmECIESEncryptionStandardVariableIVX963SHA256AESGCM;
        let input = data.as_concrete_TypeRef();
        if encrypt {
            let public = key(SecKeyCopyPublicKey(private.as_CFTypeRef()))?;
            bytes(SecKeyCreateEncryptedData(
                public.as_CFTypeRef(),
                algorithm,
                input,
                null_mut(),
            ))
        } else {
            bytes(SecKeyCreateDecryptedData(
                private.as_CFTypeRef(),
                algorithm,
                input,
                null_mut(),
            ))
        }
    }
}
