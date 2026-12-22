//! How the helper gets into Explorer and talks to the taskbar.
//!
//! The Windows 11 taskbar is built with XAML. Windows has an official way for
//! developer tools to look inside XAML apps ("XAML diagnostics"): the engine
//! asks Windows to load this DLL into Explorer, and Windows hands us a view of
//! the taskbar's parts. TranslucentTB and Windhawk use the same mechanism.
//!
//! Threads: XAML objects may only be touched on the taskbar's own thread. Our
//! watcher callbacks already run there; everything else (the engine changing
//! the look) posts a message to that thread, and a message hook picks it up.
//!
//! Safety rules, because a crash here crashes Explorer: no panics, no
//! unwraps on Windows calls, every callback returns quickly.

#![allow(non_snake_case)]

#[allow(clippy::all, unused, non_camel_case_types, non_upper_case_globals, dead_code)]
mod bindings;
#[allow(clippy::all, unused, non_camel_case_types, non_upper_case_globals, dead_code)]
mod xaml;
mod style;

use crate::geo;
use bindings::*;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows_core::{implement, IUnknown, Interface, Ref, BOOL, GUID, HRESULT};

/// Our helper's ID. Must match `cw_core::TAP_CLSID`.
pub const CLSID_TAP: GUID = GUID::from_u128(0xb55934e0_aa5b_487b_98a2_0e93ef68a1b0);

const CLASS_E_NOAGGREGATION: HRESULT = HRESULT(0x8004_0110_u32 as i32);
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = HRESULT(0x8004_0111_u32 as i32);
const E_FAIL: HRESULT = HRESULT(0x8000_4005_u32 as i32);
const S_FALSE: HRESULT = HRESULT(1);

/// Stop recording the map after this many parts.
const MAX_PARTS: usize = 20_000;

/// Where to write files: `%APPDATA%\CoolerWindows`, as the engine tells us.
static DIR: OnceLock<PathBuf> = OnceLock::new();
/// The parts we've seen, one line each (the taskbar map, for debugging).
static MAP: Mutex<Vec<String>> = Mutex::new(Vec::new());
static STARTED: AtomicBool = AtomicBool::new(false);
/// XAML diagnostics, kept alive for Explorer's lifetime.
static DIAG: OnceLock<Raw> = OnceLock::new();

/// A COM pointer we own forever. Only used on the taskbar thread.
struct Raw(*mut c_void);
unsafe impl Send for Raw {}
unsafe impl Sync for Raw {}
/// Taskbar UI threads we've hooked.
static UI_THREADS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// Our private "restyle now" message.
static MSG_RESTYLE: AtomicU32 = AtomicU32::new(0);
/// A restyle message is already on its way.
static PENDING: AtomicBool = AtomicBool::new(false);
/// What the engine wants, read from `taskbar-style.txt`.
pub(crate) static WANTED: Mutex<Option<geo::Wanted>> = Mutex::new(None);

pub(crate) fn dir() -> PathBuf {
    DIR.get().cloned().unwrap_or_else(|| {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("CoolerWindows")
    })
}

/// One line for the app to show ("on: …", "failed: …").
pub(crate) fn status(text: &str) {
    let _ = std::fs::write(dir().join("hook.txt"), text);
}

/// The XAML diagnostics object, to turn part handles into XAML objects.
pub(crate) fn diag() -> Option<&'static IXamlDiagnostics> {
    // SAFETY: DIAG holds a reference that is never released.
    DIAG.get().and_then(|r| unsafe { IXamlDiagnostics::from_raw_borrowed(&r.0) })
}

// ---------------------------------------------------------------------------
// Entry points Windows calls to create our object.

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || clsid.is_null() {
        return E_FAIL;
    }
    unsafe { *out = std::ptr::null_mut() };
    if unsafe { *clsid } != CLSID_TAP {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    unsafe { factory.query(iid, out) }
}

/// Never unload: Explorer would crash if our code vanished under a callback.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, riid: *const GUID, out: *mut *mut c_void) -> windows_core::Result<()> {
        if out.is_null() {
            return Err(E_FAIL.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let tap: IObjectWithSite = Tap { site: Mutex::new(None) }.into();
        unsafe { tap.query(riid, out).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> windows_core::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// The object XAML diagnostics talks to.

#[implement(IObjectWithSite)]
struct Tap {
    site: Mutex<Option<IUnknown>>,
}

impl IObjectWithSite_Impl for Tap_Impl {
    fn SetSite(&self, site: Ref<'_, IUnknown>) -> windows_core::Result<()> {
        let site = site.cloned();
        if let Ok(mut s) = self.site.lock() {
            *s = site.clone();
        }
        let Some(site) = site else { return Ok(()) };
        if STARTED.swap(true, Ordering::SeqCst) {
            return Ok(()); // already watching this Explorer
        }

        let diag: IXamlDiagnostics = site.cast()?;
        if let Ok(data) = unsafe { diag.GetInitializationData() } {
            let path = data.to_string();
            if !path.is_empty() {
                let _ = DIR.set(PathBuf::from(path));
            }
        }
        mark_loaded();
        let msg = unsafe { RegisterWindowMessageW(windows_core::w!("CoolerWindows.TapRestyle")) };
        MSG_RESTYLE.store(msg, Ordering::SeqCst);
        read_wanted();
        status("loading: reading the taskbar");

        let tree: IVisualTreeService3 = diag.cast()?;
        let _ = DIAG.set(Raw(diag.into_raw())); // kept forever

        // Windows hangs if we start watching from inside SetSite, so do it
        // from our own thread. The pointer is only moved, never shared.
        let raw = tree.into_raw() as usize;
        std::thread::spawn(move || {
            let tree = unsafe { IVisualTreeService3::from_raw(raw as *mut c_void) };
            let watcher: IVisualTreeServiceCallback2 = Watcher.into();
            match unsafe { tree.AdviseVisualTreeChange(&watcher) } {
                Ok(()) => background_loop(),
                Err(e) => status(&format!("failed: Windows wouldn't show the taskbar's parts ({e})")),
            }
            // Keep both alive for as long as Explorer runs.
            std::mem::forget(watcher);
            std::mem::forget(tree);
        });
        Ok(())
    }

    fn GetSite(&self, riid: *const GUID, out: *mut *mut c_void) -> windows_core::Result<()> {
        if out.is_null() {
            return Err(E_FAIL.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        let site = self.site.lock().ok().and_then(|s| s.clone());
        match site {
            Some(s) => unsafe { s.query(riid, out).ok() },
            None => Err(E_FAIL.into()),
        }
    }
}

/// A marker the engine checks, so it never loads us twice into one Explorer.
fn mark_loaded() {
    let name: Vec<u16> = format!("Local\\CoolerWindows.Tap.{}", std::process::id()).encode_utf16().chain([0]).collect();
    // Leaked on purpose: it must live as long as Explorer.
    let _ = unsafe { CreateMutexW(None, false, windows_core::PCWSTR(name.as_ptr())) };
}

// ---------------------------------------------------------------------------
// Watching the taskbar's parts (runs on the taskbar's thread).

#[implement(IVisualTreeServiceCallback2)]
struct Watcher;

impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, rel: &ParentChildRelation, el: &VisualElement, kind: VisualMutationType) -> windows_core::Result<()> {
        hook_this_thread();
        let ty = el.Type.to_string();
        let name = el.Name.to_string();

        if kind == Add {
            if let Ok(mut map) = MAP.lock() {
                if map.len() < MAX_PARTS {
                    map.push(format!("{}\t{}\t{}\t{}\t{}", el.Handle, rel.Parent, ty, name, el.NumChildren));
                }
            }
            if ty == "Taskbar.TaskbarFrame" {
                style::add_frame(el.Handle);
            }
            // The parts we restyle may be (re)built after the frame: restyle again.
            if matches!(name.as_str(), "TaskbarFrame" | "RootGrid" | "BackgroundFill" | "BackgroundStroke" | "TaskbarFrameRepeater" | "SystemTrayFrameGrid") {
                style::invalidate();
                request_restyle();
            }
        } else if kind == Remove && ty == "Taskbar.TaskbarFrame" {
            style::remove_frame(el.Handle);
        }
        Ok(())
    }
}

impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _el: u64, _state: VisualElementState, _ctx: &windows_core::PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }
}

/// Installs our message hook on the current (taskbar) thread, once.
fn hook_this_thread() {
    let tid = unsafe { GetCurrentThreadId() };
    let Ok(mut threads) = UI_THREADS.lock() else { return };
    if threads.contains(&tid) {
        return;
    }
    if unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(on_message), None, tid) }.is_ok() {
        threads.push(tid);
    }
}

/// Asks every taskbar thread to restyle soon (at most one message in flight).
pub(crate) fn request_restyle() {
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let msg = MSG_RESTYLE.load(Ordering::SeqCst);
    let threads = UI_THREADS.lock().map(|t| t.clone()).unwrap_or_default();
    let mut sent = false;
    for tid in threads {
        sent |= unsafe { PostThreadMessageW(tid, msg, WPARAM(0), LPARAM(0)) }.is_ok();
    }
    if !sent {
        PENDING.store(false, Ordering::SeqCst);
    }
}

/// Sees every message the taskbar thread takes from its queue.
unsafe extern "system" fn on_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    const PM_REMOVE: usize = 1;
    if code >= 0 && wparam.0 == PM_REMOVE && lparam.0 != 0 {
        let msg = unsafe { &mut *(lparam.0 as *mut MSG) };
        let ours = MSG_RESTYLE.load(Ordering::Relaxed);
        if ours != 0 && msg.message == ours {
            msg.message = WM_NULL; // nobody else needs to see it
            PENDING.store(false, Ordering::SeqCst);
            style::restyle();
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

// ---------------------------------------------------------------------------
// Background work: follow the engine's wishes, write the map.

/// Reads `taskbar-style.txt`. Returns true when it changed.
fn read_wanted() -> bool {
    let text = std::fs::read_to_string(dir().join("taskbar-style.txt")).unwrap_or_default();
    let new = geo::parse(&text);
    let Ok(mut w) = WANTED.lock() else { return false };
    if w.as_ref() == Some(&new) {
        return false;
    }
    *w = Some(new);
    true
}

fn background_loop() {
    let mut written = usize::MAX;
    let mut tick = 0u32;
    loop {
        std::thread::sleep(Duration::from_millis(300));
        // New wishes from the engine, or the taskbar still being built.
        if read_wanted() || (tick % 8 == 0 && style::WAITING.load(Ordering::Relaxed) > 0) {
            request_restyle();
        }
        tick += 1;
        if tick % 4 != 0 {
            continue;
        }
        // The map, while it's still growing.
        let lines = MAP.lock().map(|m| m.clone()).unwrap_or_default();
        if lines.len() == written {
            continue;
        }
        written = lines.len();
        let mut out = String::from("# Cooler Windows taskbar map: handle, parent, type, name, children\n");
        for l in &lines {
            let _ = writeln!(out, "{l}");
        }
        let _ = std::fs::write(dir().join("taskbar-tree.txt"), out);
    }
}
