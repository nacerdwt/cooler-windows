//! Apps from the taskbar corner (the "hidden icons" area), for the Control
//! Center.
//!
//! Windows keeps a list of every app that has put an icon there, with a
//! snapshot of the icon, under HKCU\Control Panel\NotifyIconSettings. We show
//! the ones that are running now. Windows doesn't let other programs open
//! those icons' own menus, so a click opens the app itself.

use crate::data;
use crate::gfx::Image;
use std::collections::HashSet;
use std::path::Path;
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SHCreateMemStream, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

pub struct TrayApp {
    pub name: String,
    /// Full path of the program.
    pub exe: String,
    pub icon: Option<Image>,
}

impl TrayApp {
    /// What a click opens.
    pub fn open(&self) -> String {
        let file = Path::new(&self.exe).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        match file.as_str() {
            // The Windows Security shield: its program shows nothing by itself.
            "securityhealthsystray.exe" => "windowsdefender:".into(),
            _ => self.exe.clone(),
        }
    }
}

const KEY: &str = r"Control Panel\NotifyIconSettings";

/// Tray apps that are running now, sorted by name, one per program.
pub fn running() -> Vec<TrayApp> {
    let live = running_exes();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for sub in subkeys(KEY) {
        let path = format!("{KEY}\\{sub}");
        let Some(raw) = read_string(&path, "ExecutablePath") else { continue };
        let exe = expand_known_folder(&raw);
        let key = exe.to_lowercase();
        let file = Path::new(&key).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        if !live.contains(&key) || file.starts_with("cooler-") || !seen.insert(key) {
            continue;
        }
        let name = read_string(&path, "InitialTooltip")
            .map(|t| t.lines().next().unwrap_or("").trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| Path::new(&exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        // The icon as the tray shows it right now; else the program's own icon.
        let icon = read_binary(&path, "IconSnapshot").and_then(|b| decode(&b)).or_else(|| crate::apps::icon(&exe, 64));
        out.push(TrayApp { name, exe, icon });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn decode(bytes: &[u8]) -> Option<Image> {
    if bytes.is_empty() {
        return None;
    }
    let stream = unsafe { SHCreateMemStream(Some(bytes))? };
    data::decode(&stream, 64).ok()
}

/// Paths are stored like "{6D809377-...}\App\app.exe": the part in braces is
/// a Windows folder (Program Files and so on).
fn expand_known_folder(raw: &str) -> String {
    let Some(rest) = raw.strip_prefix('{') else { return raw.to_string() };
    let Some(end) = rest.find('}') else { return raw.to_string() };
    let Ok(guid) = GUID::try_from(&rest[..end]) else { return raw.to_string() };
    let tail = rest[end + 1..].trim_start_matches('\\');
    unsafe {
        match SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let base = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                Path::new(&base).join(tail).to_string_lossy().into_owned()
            }
            Err(_) => raw.to_string(),
        }
    }
}

/// Full paths (lower case) of every running program we can see.
fn running_exes() -> HashSet<String> {
    let mut pids = vec![0u32; 4096];
    let mut bytes = 0u32;
    let mut out = HashSet::new();
    unsafe {
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut bytes).is_err() {
            return out;
        }
        for &pid in &pids[..(bytes as usize / 4).min(pids.len())] {
            if pid == 0 {
                continue;
            }
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { continue };
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                out.insert(String::from_utf16_lossy(&buf[..len as usize]).to_lowercase());
            }
            let _ = CloseHandle(h);
        }
    }
    out
}

// ---------------- registry ----------------

fn subkeys(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), Some(0), KEY_READ, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None).is_err() {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    out
}

fn read_raw(path: &str, value: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (p, v) = (HSTRING::from(path), HSTRING::from(value));
    unsafe {
        let mut size = 0u32;
        if RegGetValueW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()), PCWSTR(v.as_ptr()), kind, None, None, Some(&mut size)).is_err() || size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if RegGetValueW(HKEY_CURRENT_USER, PCWSTR(p.as_ptr()), PCWSTR(v.as_ptr()), kind, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).is_err() {
            return None;
        }
        buf.truncate(size as usize);
        Some(buf)
    }
}

fn read_string(path: &str, value: &str) -> Option<String> {
    let b = read_raw(path, value, RRF_RT_REG_SZ)?;
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    let s = String::from_utf16_lossy(&w[..n]);
    (!s.is_empty()).then_some(s)
}

fn read_binary(path: &str, value: &str) -> Option<Vec<u8>> {
    read_raw(path, value, RRF_RT_REG_BINARY)
}
