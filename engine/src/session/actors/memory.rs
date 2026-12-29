//! Unit tests never open HKCU or use the user's DPAPI keys. Each test thread
//! has an isolated vault that survives opening another session on that thread.
use super::{Outcome, unavailable};
use std::{cell::RefCell, collections::BTreeMap};

thread_local! {
    static VALUES: RefCell<BTreeMap<String, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) };
    static FAIL_HEAD: RefCell<bool> = const { RefCell::new(false) };
}

pub(in crate::session::actors) struct Vault;

impl Vault {
    pub(in crate::session::actors) fn open() -> Outcome<Self> {
        Ok(Self)
    }

    pub(in crate::session::actors) fn read(&self, name: &str) -> Outcome<Option<Vec<u8>>> {
        Ok(VALUES.with_borrow(|values| values.get(name).cloned()))
    }

    pub(in crate::session::actors) fn write(&self, name: &str, bytes: &[u8]) -> Outcome<()> {
        if !name.contains('.') && FAIL_HEAD.with(|fail| fail.replace(false)) {
            return Err(unavailable());
        }
        VALUES.with_borrow_mut(|values| values.insert(name.into(), bytes.to_vec()));
        Ok(())
    }

    pub(in crate::session::actors) fn remove(&self, name: &str) {
        VALUES.with_borrow_mut(|values| values.remove(name));
    }

    pub(in crate::session::actors) fn fail_next_commit(&self) {
        FAIL_HEAD.with(|fail| fail.replace(true));
    }
}

// Keep serialized contents inspectable for secret-leak tests. Production
// authentication and decryption are exclusively the platform's responsibility.
pub(super) fn protect(data: &mut [u8], _: bool) -> Outcome<Vec<u8>> {
    Ok(data.to_vec())
}
