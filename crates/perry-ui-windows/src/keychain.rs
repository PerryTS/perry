//! Secrets, in `%APPDATA%\Perry\<program>\keychain.dat`, protected by DPAPI.

use perry_ui::storage::{Cipher, FileStore};
use std::cell::RefCell;

thread_local! {
    static KEYCHAIN: RefCell<FileStore> = RefCell::new({
        let (shared, own) = crate::storage::folders();
        let cipher = Cipher {
            seal: crate::dpapi::protect,
            open: crate::dpapi::unprotect,
        };
        FileStore::open(own.join("keychain.dat"), &shared.join("keychain"), cipher)
    });
}

pub fn save(key: &str, value: &str) {
    KEYCHAIN.with_borrow_mut(|keychain| keychain.set(key, value.to_string()));
}

pub fn get(key: &str) -> Option<String> {
    KEYCHAIN.with_borrow(|keychain| keychain.get(key).map(str::to_string))
}

pub fn delete(key: &str) {
    KEYCHAIN.with_borrow_mut(|keychain| keychain.remove(key));
}
