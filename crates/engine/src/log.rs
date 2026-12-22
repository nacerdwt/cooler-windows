//! A tiny log at `%APPDATA%\CoolerWindows\engine.log`, capped at 256 KB.
//! Send it to Claude when something doesn't work.

use std::io::Write;

pub fn line(text: &str) {
    let path = cw_core::config_dir().join("engine.log");
    let _ = std::fs::create_dir_all(cw_core::config_dir());
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{secs}] {text}");
    }
}
