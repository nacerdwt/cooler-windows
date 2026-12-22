//! Registry access, plus a backup of every value we change, so
//! "Restore normal Windows" puts back exactly what you had before.

use crate::util::wide;
use serde_free::Backup;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;

#[derive(Clone, Copy)]
pub enum Root {
    User,
    Machine,
}

fn hkey(root: Root) -> HKEY {
    match root {
        Root::User => HKEY_CURRENT_USER,
        Root::Machine => HKEY_LOCAL_MACHINE,
    }
}

pub fn get_dword(root: Root, path: &str, name: &str) -> Option<u32> {
    let (p, n) = (wide(path), wide(name));
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(hkey(root), p.as_ptr(), n.as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut size)
    };
    (r == ERROR_SUCCESS).then_some(v)
}

pub fn get_string(root: Root, path: &str, name: &str) -> Option<String> {
    let (p, n) = (wide(path), wide(name));
    let mut buf = [0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(hkey(root), p.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut size)
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn open_or_create(path: &str) -> Option<HKEY> {
    let p = wide(path);
    let mut key: HKEY = null_mut();
    let r = unsafe {
        RegCreateKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, null(), &mut key, null_mut())
    };
    (r == ERROR_SUCCESS).then_some(key)
}

fn write_dword(path: &str, name: &str, value: u32) -> bool {
    let Some(key) = open_or_create(path) else { return false };
    let n = wide(name);
    let r = unsafe { RegSetValueExW(key, n.as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4) };
    unsafe { RegCloseKey(key) };
    r == ERROR_SUCCESS
}

fn delete_value(path: &str, name: &str) {
    let (p, n) = (wide(path), wide(name));
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr()) };
}

pub fn set_string(path: &str, name: &str, value: &str) -> bool {
    let Some(key) = open_or_create(path) else { return false };
    let n = wide(name);
    let v = wide(value);
    let r = unsafe { RegSetValueExW(key, n.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32) };
    unsafe { RegCloseKey(key) };
    r == ERROR_SUCCESS
}

pub fn key_exists(path: &str) -> bool {
    let p = wide(path);
    let mut key: HKEY = null_mut();
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, KEY_READ, &mut key) };
    if r == ERROR_SUCCESS {
        unsafe { RegCloseKey(key) };
    }
    r == ERROR_SUCCESS
}

pub fn delete_tree(path: &str) {
    let p = wide(path);
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr());
        RegDeleteKeyW(HKEY_CURRENT_USER, p.as_ptr());
    }
}

/// Sets a HKCU DWORD, remembering the original value the first time.
/// Returns true if the value actually changed.
pub fn set_dword_tracked(path: &str, name: &str, value: u32) -> bool {
    let before = get_dword(Root::User, path, name);
    let mut backup = Backup::load();
    backup.remember(path, name, before);
    if before == Some(value) {
        return false;
    }
    write_dword(path, name, value)
}

/// Puts a HKCU DWORD back to what it was before Cooler Windows touched it.
/// Returns true if something changed.
pub fn restore_dword(path: &str, name: &str) -> bool {
    let backup = Backup::load();
    let Some(original) = backup.original(path, name) else { return false };
    let now = get_dword(Root::User, path, name);
    if now == original {
        return false;
    }
    match original {
        Some(v) => write_dword(path, name, v),
        None => {
            delete_value(path, name);
            true
        }
    }
}

/// The backup lives in `%APPDATA%\CoolerWindows\registry-backup.txt`, one
/// line per value: `path|name|value` (value empty = "did not exist").
/// Plain text on purpose, so you can read or fix it by hand.
mod serde_free {
    use std::collections::BTreeMap;

    pub struct Backup {
        values: BTreeMap<(String, String), Option<u32>>,
    }

    fn file() -> std::path::PathBuf {
        cw_core::config_dir().join("registry-backup.txt")
    }

    impl Backup {
        pub fn load() -> Self {
            let mut values = BTreeMap::new();
            if let Ok(text) = std::fs::read_to_string(file()) {
                for line in text.lines() {
                    let mut parts = line.splitn(3, '|');
                    if let (Some(p), Some(n), Some(v)) = (parts.next(), parts.next(), parts.next()) {
                        values.insert((p.to_string(), n.to_string()), v.parse().ok());
                    }
                }
            }
            Self { values }
        }

        /// Records the original value only the first time we see it.
        pub fn remember(&mut self, path: &str, name: &str, value: Option<u32>) {
            let k = (path.to_string(), name.to_string());
            if self.values.contains_key(&k) {
                return;
            }
            self.values.insert(k, value);
            let _ = std::fs::create_dir_all(cw_core::config_dir());
            let text: String = self
                .values
                .iter()
                .map(|((p, n), v)| format!("{p}|{n}|{}\n", v.map(|x| x.to_string()).unwrap_or_default()))
                .collect();
            let _ = std::fs::write(file(), text);
        }

        pub fn original(&self, path: &str, name: &str) -> Option<Option<u32>> {
            self.values.get(&(path.to_string(), name.to_string())).copied()
        }
    }
}
