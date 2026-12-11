//! The browser's localStorage: preferences and cursors kept on this device.
//! A failed write (private mode, a full quota) is dropped here: these values
//! are conveniences, and there is nothing a person can do about it.

use serde::Serialize;
use serde::de::DeserializeOwned;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

pub fn set(key: &str, value: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, value);
    }
}

pub fn remove(key: &str) {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(key);
    }
}

/// `None` when nothing is stored, or what is stored no longer reads as `T`.
pub fn get_json<T: DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_str(&get(key)?).ok()
}

pub fn set_json<T: Serialize + ?Sized>(key: &str, value: &T) {
    if let Ok(raw) = serde_json::to_string(value) {
        set(key, &raw);
    }
}
