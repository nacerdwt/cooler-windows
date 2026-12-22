//! Live data for the pieces: what's playing, CPU, memory, battery, network,
//! storage, volume and the clipboard. Everything is read cheaply and only as
//! often as the screen needs it.

use crate::gfx::Image;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Media::Control::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::System::WinRT::{CreateStreamOverRandomAccessStream, RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

// ---------------- what's playing ----------------

#[derive(Clone, Default, Debug)]
pub struct Media {
    pub has: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds.
    pub pos: f64,
    pub dur: f64,
    /// When `pos` was measured, to keep the bar moving between updates.
    pub at: Option<Instant>,
    /// Changes whenever the album art changes.
    pub art_id: u64,
}

impl Media {
    /// Position now, counting time since the last update while playing.
    pub fn pos_now(&self) -> f64 {
        let mut p = self.pos;
        if self.playing {
            if let Some(at) = self.at {
                p += at.elapsed().as_secs_f64();
            }
        }
        if self.dur > 0.0 {
            p.min(self.dur)
        } else {
            p
        }
    }
}

pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
}

pub struct MediaFeed {
    pub now: Arc<Mutex<Media>>,
    pub art: Arc<Mutex<Option<Image>>>,
    cmds: Sender<MediaCmd>,
}

impl MediaFeed {
    /// Starts the background reader. It posts `msg` to `notify` on changes.
    pub fn start(notify: HWND, msg: u32) -> MediaFeed {
        let now = Arc::new(Mutex::new(Media::default()));
        let art = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let (n2, a2) = (now.clone(), art.clone());
        let hwnd = notify.0 as isize;
        let _ = std::thread::Builder::new().name("media".into()).spawn(move || media_thread(HWND(hwnd as *mut _), msg, n2, a2, rx));
        MediaFeed { now, art, cmds: tx }
    }
    pub fn send(&self, c: MediaCmd) {
        let _ = self.cmds.send(c);
    }
    pub fn get(&self) -> Media {
        self.now.lock().map(|m| m.clone()).unwrap_or_default()
    }
}

fn media_thread(notify: HWND, msg: u32, now: Arc<Mutex<Media>>, art: Arc<Mutex<Option<Image>>>, rx: Receiver<MediaCmd>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut mgr: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_key = String::new();
    let mut art_counter = 0u64;
    let mut last_sent = Media::default();
    loop {
        // Wait up to a second, waking early for button presses.
        let cmd = rx.recv_timeout(Duration::from_millis(1000));
        if matches!(cmd, Err(std::sync::mpsc::RecvTimeoutError::Disconnected)) {
            return;
        }
        if mgr.is_none() {
            mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.join()).ok();
        }
        let Some(m) = mgr.as_ref() else { continue };
        let session = m.GetCurrentSession().ok();
        if let (Ok(c), Some(s)) = (&cmd, &session) {
            let r = match c {
                MediaCmd::PlayPause => s.TryTogglePlayPauseAsync(),
                MediaCmd::Next => s.TrySkipNextAsync(),
                MediaCmd::Prev => s.TrySkipPreviousAsync(),
            };
            if let Ok(op) = r {
                let _ = op.join();
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let mut info = Media::default();
        if let Some(s) = &session {
            if let Ok(props) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
                info.title = props.Title().map(|h| h.to_string()).unwrap_or_default();
                info.artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
                info.has = !info.title.is_empty();
                let key = format!("{}\u{1}{}", info.title, info.artist);
                if key != last_key {
                    last_key = key;
                    let img = props.Thumbnail().ok().and_then(|t| read_art(&t).ok());
                    art_counter += 1;
                    if let Ok(mut a) = art.lock() {
                        *a = img;
                    }
                }
            }
            if let Ok(pb) = s.GetPlaybackInfo() {
                info.playing = pb.PlaybackStatus().map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing).unwrap_or(false);
            }
            if let Ok(tl) = s.GetTimelineProperties() {
                let pos = tl.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                let end = tl.EndTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                let start = tl.StartTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                info.dur = (end - start).max(0.0);
                // The position was measured at LastUpdatedTime; add the time since.
                let mut p = pos - start;
                if info.playing {
                    if let Ok(t) = tl.LastUpdatedTime() {
                        let now_ft = filetime_now();
                        let age = (now_ft - t.UniversalTime) as f64 / 1e7;
                        if (0.0..36_000.0).contains(&age) {
                            p += age;
                        }
                    }
                }
                info.pos = p.max(0.0);
            }
        } else {
            last_key.clear();
        }
        info.at = Some(Instant::now());
        info.art_id = art_counter;
        let changed = info.has != last_sent.has
            || info.title != last_sent.title
            || info.artist != last_sent.artist
            || info.playing != last_sent.playing
            || info.art_id != last_sent.art_id
            || (info.pos - last_sent.pos_now()).abs() > 2.0
            || (info.dur - last_sent.dur).abs() > 1.0;
        if let Ok(mut n) = now.lock() {
            *n = info.clone();
        }
        if changed {
            last_sent = info;
            unsafe {
                let _ = PostMessageW(Some(notify), msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn filetime_now() -> i64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

fn read_art(r: &windows::Storage::Streams::IRandomAccessStreamReference) -> windows::core::Result<Image> {
    let stream = r.OpenReadAsync()?.join()?;
    let istream: IStream = unsafe { CreateStreamOverRandomAccessStream(&stream)? };
    decode(&istream, 120)
}

/// Decodes any image Windows understands into BGRA, scaled to `size`.
pub fn decode(stream: &IStream, size: u32) -> windows::core::Result<Image> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let dec = wic.CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        // Crop to a centered square, then scale.
        let side = w.min(h).max(1);
        let clip = wic.CreateBitmapClipper()?;
        clip.Initialize(&frame, &WICRect { X: ((w - side) / 2) as i32, Y: ((h - side) / 2) as i32, Width: side as i32, Height: side as i32 })?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&clip, size, size, WICBitmapInterpolationModeFant)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut px = vec![0u8; (size * size * 4) as usize];
        conv.CopyPixels(std::ptr::null(), size * 4, &mut px)?;
        Ok(Image { w: size, h: size, px })
    }
}

// ---------------- computer ----------------

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub cpu: f32,
    pub ram: f32,
    /// Battery percent, if the PC has one.
    pub batt: Option<f32>,
    pub charging: bool,
    /// MB/s.
    pub down: f32,
    pub up: f32,
    pub down_hist: Vec<f32>,
    pub up_hist: Vec<f32>,
    pub disk_free_gb: f32,
    pub disk_total_gb: f32,
}

pub struct StatsReader {
    last_cpu: Option<(u64, u64)>,
    last_net: Option<(u64, u64, Instant)>,
    pub now: Stats,
    disk_at: Option<Instant>,
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

impl StatsReader {
    pub fn new() -> StatsReader {
        let mut s = StatsReader { last_cpu: None, last_net: None, now: Stats::default(), disk_at: None };
        s.now.down_hist = vec![0.0; 24];
        s.now.up_hist = vec![0.0; 24];
        s.read();
        s
    }

    pub fn read(&mut self) -> &Stats {
        unsafe {
            let (mut idle, mut kern, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut idle), Some(&mut kern), Some(&mut user)).is_ok() {
                let busy_total = (ft(kern) + ft(user), ft(idle));
                if let Some((t0, i0)) = self.last_cpu {
                    let dt = busy_total.0.saturating_sub(t0);
                    let di = busy_total.1.saturating_sub(i0);
                    if dt > 0 {
                        self.now.cpu = ((dt - di.min(dt)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0);
                    }
                }
                self.last_cpu = Some(busy_total);
            }
            let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut mem).is_ok() {
                self.now.ram = mem.dwMemoryLoad as f32;
            }
            let mut ps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut ps).is_ok() {
                // 128 = no battery, 255 = unknown.
                let has = ps.BatteryFlag & 128 == 0 && ps.BatteryLifePercent <= 100;
                self.now.batt = has.then_some(ps.BatteryLifePercent as f32);
                self.now.charging = ps.ACLineStatus == 1;
            }
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut table).is_ok() && !table.is_null() {
                let t = &*table;
                let rows = std::slice::from_raw_parts(t.Table.as_ptr(), t.NumEntries as usize);
                let (mut rx, mut tx) = (0u64, 0u64);
                for r in rows {
                    // Real, connected adapters only (no loopback or filter copies).
                    let real = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
                    if r.Type != 24 && real && r.OperStatus == windows::Win32::NetworkManagement::Ndis::IfOperStatusUp {
                        rx += r.InOctets;
                        tx += r.OutOctets;
                    }
                }
                FreeMibTable(table as *const _);
                let now = Instant::now();
                if let Some((r0, t0, at)) = self.last_net {
                    let secs = now.duration_since(at).as_secs_f32().max(0.1);
                    self.now.down = rx.saturating_sub(r0) as f32 / secs / 1_048_576.0;
                    self.now.up = tx.saturating_sub(t0) as f32 / secs / 1_048_576.0;
                    push(&mut self.now.down_hist, self.now.down);
                    push(&mut self.now.up_hist, self.now.up);
                }
                self.last_net = Some((rx, tx, now));
            }
            if self.disk_at.map(|t| t.elapsed() > Duration::from_secs(60)).unwrap_or(true) {
                let (mut free, mut total) = (0u64, 0u64);
                let root = HSTRING::from("C:\\");
                if GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut total), None).is_ok() {
                    self.now.disk_free_gb = free as f32 / 1_073_741_824.0;
                    self.now.disk_total_gb = total as f32 / 1_073_741_824.0;
                }
                self.disk_at = Some(Instant::now());
            }
        }
        &self.now
    }
}

fn push(v: &mut Vec<f32>, x: f32) {
    if !v.is_empty() {
        v.remove(0);
    }
    v.push(x);
}

// ---------------- sound ----------------

fn endpoint() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
    }
}

/// Master volume 0..1 and mute.
pub fn volume() -> (f32, bool) {
    endpoint()
        .and_then(|v| unsafe { Ok((v.GetMasterVolumeLevelScalar()?, v.GetMute()?.as_bool())) })
        .unwrap_or((0.5, false))
}

pub fn set_volume(level: f32) {
    if let Ok(v) = endpoint() {
        unsafe {
            let _ = v.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null());
            if level > 0.0 {
                let _ = v.SetMute(false, std::ptr::null());
            }
        }
    }
}

pub fn toggle_mute() {
    if let Ok(v) = endpoint() {
        unsafe {
            if let Ok(m) = v.GetMute() {
                let _ = v.SetMute(!m.as_bool(), std::ptr::null());
            }
        }
    }
}

// ---------------- clipboard ----------------

pub mod clip {
    use windows::Win32::Foundation::*;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;

    const CF_UNICODETEXT: u32 = 13;

    pub fn listen(hwnd: HWND) {
        unsafe {
            let _ = AddClipboardFormatListener(hwnd);
        }
    }

    /// The clipboard's text, if it holds text.
    pub fn read(hwnd: HWND) -> Option<String> {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                return None;
            }
            // Another app may hold the clipboard for a moment.
            let mut opened = false;
            for _ in 0..5 {
                if OpenClipboard(Some(hwnd)).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            if !opened {
                return None;
            }
            let mut out = None;
            if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u16;
                if !p.is_null() {
                    let mut n = 0usize;
                    while *p.add(n) != 0 && n < 1_000_000 {
                        n += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                    let _ = GlobalUnlock(g);
                }
            }
            let _ = CloseClipboard();
            out
        }
    }

    pub fn write(hwnd: HWND, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return;
            }
            let _ = EmptyClipboard();
            if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
                let p = GlobalLock(g) as *mut u16;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                    let _ = GlobalUnlock(g);
                    let _ = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(g.0)));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

// ---------------- time ----------------

#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    /// 0 = Sunday.
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
}

pub fn now() -> Now {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Now { year: t.wYear, month: t.wMonth, day: t.wDay, weekday: t.wDayOfWeek, hour: t.wHour, minute: t.wMinute }
}

pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub fn days_in_month(year: u16, month: u16) -> u16 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let y = year as u32;
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Weekday (0 = Sunday) of the first day of a month.
pub fn first_weekday(n: &Now) -> u16 {
    ((n.weekday as i32 - ((n.day as i32 - 1) % 7) + 7) % 7) as u16
}

pub fn clock(n: &Now) -> String {
    format!("{:02}:{:02}", n.hour, n.minute)
}

pub fn mmss(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
