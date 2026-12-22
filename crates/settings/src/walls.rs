//! Wallpapers: the two built in, the pictures and videos you added, and your
//! own wallpaper from before Cooler Windows (so Restore can bring it back).
//!
//! Files you add are copied into `%APPDATA%\CoolerWindows\wallpapers`, so
//! they keep working if you move or delete the original.

use crate::model::{is_video, wall_kind};
use crate::system;
use cw_core::config_dir;
use cw_core::shell::{ShellConfig, WALL_AURORA, WALL_BOW, WALL_DUNES};
use std::path::{Path, PathBuf};

const DUNES: &[u8] = include_bytes!("../../../assets/wallpapers/dunes.jpg");
const AURORA: &[u8] = include_bytes!("../../../assets/wallpapers/aurora.jpg");
const BOW: &[u8] = include_bytes!("../../../assets/wallpapers/pink-bow.jpg");

pub fn dir() -> PathBuf {
    config_dir().join("wallpapers")
}

/// Writes the built-in pictures the first time.
pub fn ensure_builtin() {
    for (rel, bytes) in [(WALL_DUNES, DUNES), (WALL_AURORA, AURORA), (WALL_BOW, BOW)] {
        let p = config_dir().join(rel);
        if !p.exists() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(&p, bytes);
        }
    }
}

pub fn builtin_file(id: &str) -> Option<PathBuf> {
    match id {
        "dunes" => Some(config_dir().join(WALL_DUNES)),
        "aurora" => Some(config_dir().join(WALL_AURORA)),
        "bow" => Some(config_dir().join(WALL_BOW)),
        _ => None,
    }
}

pub struct Entry {
    pub name: String,
    pub meta: String,
    /// What the screens use: "dunes", "aurora", "bow", "black", "current" or a file.
    pub path: String,
    /// The picture to show for it, if there is one.
    pub file: Option<PathBuf>,
    pub video: bool,
}

fn is_picture(p: &Path) -> bool {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["jpg", "jpeg", "png", "bmp", "webp"].contains(&e.as_str())
}

pub fn list() -> Vec<Entry> {
    ensure_builtin();
    let mut out = vec![
        Entry { name: "Sunset dunes".into(), meta: "Built in · 2560 × 1440".into(), path: "dunes".into(), file: builtin_file("dunes"), video: false },
        Entry { name: "Aurora".into(), meta: "Built in · 2560 × 1440".into(), path: "aurora".into(), file: builtin_file("aurora"), video: false },
        Entry { name: "Pink bow".into(), meta: "Built in · 2560 × 1440".into(), path: "bow".into(), file: builtin_file("bow"), video: false },
        Entry { name: "Pure black".into(), meta: "Solid color".into(), path: "black".into(), file: None, video: false },
    ];
    let mine = original().map(|o| o.picture).filter(|p| !p.is_empty()).unwrap_or_else(system::current_wallpaper);
    out.push(Entry {
        name: "Keep my wallpaper".into(),
        meta: "The one you had before Cooler Windows".into(),
        path: "current".into(),
        file: (!mine.is_empty()).then(|| PathBuf::from(mine)),
        video: false,
    });
    let builtin_names = [WALL_DUNES, WALL_AURORA, WALL_BOW].map(|r| Path::new(r).file_name().map(|n| n.to_os_string()));
    let mut added: Vec<PathBuf> = std::fs::read_dir(dir())
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    added.retain(|p| !builtin_names.contains(&p.file_name().map(|n| n.to_os_string())));
    added.retain(|p| is_picture(p) || is_video(&p.to_string_lossy()));
    added.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    for p in added {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let video = is_video(&p.to_string_lossy());
        let meta = if video {
            "Video · plays in a later update".to_string()
        } else {
            match image::image_dimensions(&p) {
                Ok((w, h)) => format!("Your picture · {w} × {h}"),
                Err(_) => "Your picture".into(),
            }
        };
        out.push(Entry { name, meta, path: p.to_string_lossy().into_owned(), file: (!video).then_some(p), video });
    }
    out
}

/// Copies a picture or video into the wallpapers folder. Returns the copy.
pub fn add(src: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir())?;
    let name = src.file_name().ok_or_else(|| std::io::Error::other("no file name"))?;
    let mut dest = dir().join(name);
    if dest.exists() && std::fs::read(&dest)? != std::fs::read(src)? {
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = src.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut n = 2;
        while dest.exists() {
            dest = dir().join(format!("{stem} {n}.{ext}"));
            n += 1;
        }
    }
    if !dest.exists() {
        std::fs::copy(src, &dest)?;
    }
    Ok(dest)
}

/// Deletes a wallpaper you added (never the built-in ones).
pub fn remove(path: &str) {
    let p = PathBuf::from(path);
    if p.parent() == Some(dir().as_path()) && !["dunes", "aurora", "bow"].iter().any(|id| builtin_file(id).as_deref() == Some(p.as_path())) {
        let _ = std::fs::remove_file(p);
    }
}

// ---------------- putting it on Windows ----------------

fn original_file() -> PathBuf {
    config_dir().join("original-wallpaper.txt")
}

fn applied_file() -> PathBuf {
    config_dir().join("wallpaper-set.txt")
}

/// Your background from before Cooler Windows.
struct Original {
    /// The picture ("" when it was a plain color).
    picture: String,
    /// Windows' WallpaperStyle number.
    style: String,
    /// The plain color behind it, 0xRRGGBB (older files don't have it).
    color: Option<u32>,
}

/// Reads "picture|style|color". A file name can't contain "|".
fn read_original(text: &str) -> Original {
    let mut parts = text.trim_end().split('|');
    let picture = parts.next().unwrap_or("").to_string();
    let style = parts.next().filter(|s| !s.is_empty()).unwrap_or("10").to_string();
    let color = parts.next().and_then(|c| u32::from_str_radix(c, 16).ok());
    Original { picture, style, color }
}

fn original() -> Option<Original> {
    std::fs::read_to_string(original_file()).ok().map(|t| read_original(&t))
}

fn remember_original() {
    if original_file().exists() {
        return;
    }
    let mut now = system::current_wallpaper();
    // Never record one of ours as "yours".
    if now.to_lowercase().starts_with(&config_dir().to_string_lossy().to_lowercase()) {
        return;
    }
    let style = system::wallpaper_style().unwrap_or_else(|| "10".into());
    let _ = std::fs::create_dir_all(config_dir());
    // Windows reuses this file for every picture, ours too: keep a copy.
    if now.ends_with("TranscodedWallpaper") {
        let mine = config_dir().join("your-wallpaper.jpg");
        if std::fs::copy(&now, &mine).is_ok() {
            now = mine.to_string_lossy().into_owned();
        }
    }
    let color = system::background_color().map(|c| format!("{c:06X}")).unwrap_or_default();
    let _ = std::fs::write(original_file(), format!("{now}|{style}|{color}"));
}

/// Puts the template's wallpaper on Windows if it changed since last time.
/// Returns a note when something can't be done yet.
pub fn apply(cfg: &ShellConfig) -> Option<String> {
    let key = format!("{}|{}|{}", cfg.wallpaper, cfg.wallpaper_dim, cfg.wallpaper_fit);
    if std::fs::read_to_string(applied_file()).ok().as_deref() == Some(key.as_str()) {
        return None;
    }
    if wall_kind(&cfg.wallpaper) == "video" {
        return Some("Video wallpapers arrive in a later update, so your wallpaper stays as it is.".into());
    }
    remember_original();
    let _ = std::fs::write(applied_file(), &key);
    let (wall, dim, fit) = (cfg.wallpaper.clone(), cfg.wallpaper_dim, cfg.wallpaper_fit.clone());
    // Darkening a big picture takes a moment: keep the window responsive.
    std::thread::spawn(move || set_now(&wall, dim, &fit));
    None
}

fn set_now(wall: &str, dim: u8, fit: &str) {
    match wall_kind(wall) {
        "current" => restore_original_now(),
        "black" => {
            let hex = wall.strip_prefix("solid:").unwrap_or("#000000").trim_start_matches('#');
            system::set_solid(u32::from_str_radix(hex, 16).unwrap_or(0));
        }
        _ => {
            ensure_builtin();
            let src = PathBuf::from(wall);
            let file = if dim > 0 { darken(&src, dim).unwrap_or(src) } else { src };
            system::set_wallpaper(&file, fit);
        }
    }
}

/// A darker copy of a picture, so widgets stay easy to read on it.
fn darken(src: &Path, dim: u8) -> Option<PathBuf> {
    let stem = src.file_stem()?.to_string_lossy().into_owned();
    let out = dir().join("darker").join(format!("{stem} {dim}.jpg"));
    if out.exists() && std::fs::metadata(&out).ok()?.modified().ok()? >= std::fs::metadata(src).ok()?.modified().ok()? {
        return Some(out);
    }
    let mut img = image::open(src).ok()?.to_rgb8();
    let k = 1.0 - dim.min(90) as f32 / 100.0;
    for p in img.pixels_mut() {
        for c in p.0.iter_mut() {
            *c = (*c as f32 * k).round() as u8;
        }
    }
    std::fs::create_dir_all(out.parent()?).ok()?;
    img.save_with_format(&out, image::ImageFormat::Jpeg).ok()?;
    Some(out)
}

fn restore_original_now() {
    let Some(o) = original() else { return };
    let color = o.color.or_else(system::background_color).unwrap_or(0);
    // The plain color goes back first: it also shows around small pictures.
    system::set_solid(color);
    if !o.picture.is_empty() && Path::new(&o.picture).exists() {
        system::set_wallpaper(Path::new(&o.picture), &o.style);
    }
}

/// The same, finished when it returns (for the uninstaller).
pub fn restore_original_and_wait() {
    let _ = std::fs::remove_file(applied_file());
    restore_original_now();
}

/// Brings back your own wallpaper (used by "Restore normal Windows").
pub fn restore_original() {
    let _ = std::fs::remove_file(applied_file());
    std::thread::spawn(restore_original_now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_old_and_new_originals() {
        let o = read_original(r"C:\Pics\sea.jpg|6|1A2B3C");
        assert_eq!((o.picture.as_str(), o.style.as_str(), o.color), (r"C:\Pics\sea.jpg", "6", Some(0x1A2B3C)));
        // Saved by an older version, with a plain color background.
        let o = read_original("|10");
        assert_eq!((o.picture.as_str(), o.style.as_str(), o.color), ("", "10", None));
    }
}
