//! Windows integration for Prism Player:
//! - media keys + the Windows media panel (System Media Transport Controls): title, cover, play/pause/next/prev, seek
//! - taskbar thumbnail buttons (prev · play/pause · next) under the taskbar preview
//! - local clock and the work area of the monitor the window is on
//! Everything runs on the UI thread except the SMTC callbacks, which only post a command and wake the UI.
use prism_shell::eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::StorageFile;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::Shell::{DefSubclassProc, ITaskbarList3, SetWindowSubclass, TaskbarList, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, GetSystemMetrics, RegisterWindowMessageW, HICON, ICONINFO, SM_CXSMICON, WM_COMMAND};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Prev,
    SeekTo(f64),
}

struct Hub {
    tx: Mutex<Sender<Cmd>>,
    ctx: egui::Context,
}
static HUB: OnceLock<Hub> = OnceLock::new();
static TB_MSG: AtomicU32 = AtomicU32::new(0);
/// the taskbar button (re)appeared — thumbnail buttons must be added again
static TB_NEW: AtomicBool = AtomicBool::new(true);

fn send(c: Cmd) {
    if let Some(h) = HUB.get() {
        if let Ok(tx) = h.tx.lock() {
            let _ = tx.send(c);
        }
        h.ctx.request_repaint();
    }
}

/// What the player shows right now (compared each frame; Windows is only told about changes).
#[derive(Clone, PartialEq, Default)]
pub struct State {
    pub loaded: bool,
    pub playing: bool,
    pub title: String,
    pub audio_only: bool,
    pub has_prev: bool,
    pub has_next: bool,
    pub dur: f64,
}

pub struct WinMedia {
    rx: Receiver<Cmd>,
    hwnd: HWND,
    smtc: Option<SystemMediaTransportControls>,
    tb: Option<ITaskbarList3>,
    icons: Vec<HICON>,
    last: Option<State>,
    last_tl: Option<Instant>,
    cover: Option<std::path::PathBuf>,
}

impl WinMedia {
    pub fn new(hwnd: isize, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let _ = HUB.set(Hub { tx: Mutex::new(tx), ctx });
        let hwnd = HWND(hwnd as *mut _);
        let mut s = Self { rx, hwnd, smtc: None, tb: None, icons: vec![], last: None, last_tl: None, cover: None };
        unsafe {
            TB_MSG.store(RegisterWindowMessageW(&HSTRING::from("TaskbarButtonCreated")), Ordering::Relaxed);
            let _ = SetWindowSubclass(hwnd, Some(subclass), 0x5052_4953, 0);
            s.smtc = smtc(hwnd).ok();
            if let Ok(tb) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
                if tb.HrInit().is_ok() {
                    s.tb = Some(tb);
                }
            }
            let px = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
            s.icons = ["prev", "play", "pause", "next"].iter().map(|n| make_icon(n, px)).collect();
        }
        crate::plog(format!("winmedia smtc={} taskbar={} icons={}", s.smtc.is_some(), s.tb.is_some(), s.icons.iter().filter(|i| !i.is_invalid()).count()));
        s
    }

    pub fn commands(&self) -> Vec<Cmd> {
        self.rx.try_iter().collect()
    }

    /// Tell Windows what is playing (cheap when nothing changed).
    pub fn update(&mut self, st: &State, pos: f64) {
        let changed = self.last.as_ref() != Some(st);
        if changed {
            if let Some(sm) = &self.smtc {
                let _ = (|| -> windows::core::Result<()> {
                    sm.SetIsEnabled(st.loaded)?;
                    sm.SetIsPlayEnabled(true)?;
                    sm.SetIsPauseEnabled(true)?;
                    sm.SetIsStopEnabled(true)?;
                    sm.SetIsNextEnabled(st.has_next)?;
                    sm.SetIsPreviousEnabled(st.has_prev)?;
                    sm.SetPlaybackStatus(if !st.loaded {
                        MediaPlaybackStatus::Closed
                    } else if st.playing {
                        MediaPlaybackStatus::Playing
                    } else {
                        MediaPlaybackStatus::Paused
                    })?;
                    let title_changed = self.last.as_ref().map(|l| l.title != st.title || l.audio_only != st.audio_only || l.loaded != st.loaded).unwrap_or(true);
                    if title_changed && st.loaded {
                        let du = sm.DisplayUpdater()?;
                        du.ClearAll()?;
                        if st.audio_only {
                            du.SetType(MediaPlaybackType::Music)?;
                            let mp = du.MusicProperties()?;
                            mp.SetTitle(&HSTRING::from(st.title.as_str()))?;
                            mp.SetArtist(&HSTRING::from("Prism Player"))?;
                        } else {
                            du.SetType(MediaPlaybackType::Video)?;
                            let vp = du.VideoProperties()?;
                            vp.SetTitle(&HSTRING::from(st.title.as_str()))?;
                            vp.SetSubtitle(&HSTRING::from("Prism Player"))?;
                        }
                        du.Update()?;
                        self.cover = None;
                    }
                    Ok(())
                })();
            }
            self.thumb_buttons(st, false);
            self.last = Some(st.clone());
            self.last_tl = None;
        }
        if TB_NEW.swap(false, Ordering::Relaxed) {
            self.thumb_buttons(st, true);
        }
        // timeline: on change and every few seconds while playing (Windows extrapolates in between)
        let due = self.last_tl.map(|t| t.elapsed() > Duration::from_secs(if st.playing { 5 } else { 30 })).unwrap_or(true);
        if st.loaded && st.dur > 0.0 && due {
            if let Some(sm) = &self.smtc {
                let _ = (|| -> windows::core::Result<()> {
                    let tl = SystemMediaTransportControlsTimelineProperties::new()?;
                    let ts = |s: f64| TimeSpan { Duration: (s.max(0.0) * 1e7) as i64 };
                    tl.SetStartTime(ts(0.0))?;
                    tl.SetEndTime(ts(st.dur))?;
                    tl.SetMinSeekTime(ts(0.0))?;
                    tl.SetMaxSeekTime(ts(st.dur))?;
                    tl.SetPosition(ts(pos.min(st.dur)))?;
                    sm.UpdateTimelineProperties(&tl)?;
                    Ok(())
                })();
            }
            self.last_tl = Some(Instant::now());
        }
    }

    /// A seek / jump happened: refresh the panel's position soon.
    pub fn poke(&mut self) {
        self.last_tl = None;
    }

    /// Cover picture for the media panel (a JPEG frame of the clip made by the thumbnail worker).
    pub fn set_cover(&mut self, jpg: &std::path::Path) {
        if self.cover.as_deref() == Some(jpg) {
            return;
        }
        let Some(sm) = &self.smtc else { return };
        let ok = (|| -> windows::core::Result<()> {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(jpg.as_os_str()))?.join()?;
            let du = sm.DisplayUpdater()?;
            du.SetThumbnail(&RandomAccessStreamReference::CreateFromFile(&f)?)?;
            du.Update()
        })();
        crate::plog(format!("cover ok={}", ok.is_ok()));
        if ok.is_ok() {
            self.cover = Some(jpg.to_path_buf());
        }
    }

    fn thumb_buttons(&self, st: &State, add: bool) {
        let Some(tb) = &self.tb else { return };
        if self.icons.len() < 4 {
            return;
        }
        let tip = |s: &str| {
            let mut a = [0u16; 260];
            for (i, c) in s.encode_utf16().take(259).enumerate() {
                a[i] = c;
            }
            a
        };
        let flag = |on: bool| if on { THBF_ENABLED } else { THBF_DISABLED };
        let mk = |id: u32, icon: HICON, t: &str, on: bool| THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: id, iBitmap: 0, hIcon: icon, szTip: tip(t), dwFlags: flag(on) };
        let play = st.loaded && st.playing;
        let b = [
            mk(1, self.icons[0], prism_shell::t!("ไฟล์ก่อนหน้า"), st.has_prev),
            mk(2, if play { self.icons[2] } else { self.icons[1] }, if play { prism_shell::t!("หยุดชั่วคราว") } else { prism_shell::t!("เล่น") }, st.loaded || st.has_next),
            mk(3, self.icons[3], prism_shell::t!("ไฟล์ถัดไป"), st.has_next),
        ];
        unsafe {
            let r = if add { tb.ThumbBarAddButtons(self.hwnd, &b) } else { tb.ThumbBarUpdateButtons(self.hwnd, &b) };
            crate::plog(format!("thumbbar add={add} ok={}", r.is_ok()));
        }
    }
}

unsafe fn smtc(hwnd: HWND) -> windows::core::Result<SystemMediaTransportControls> {
    let interop = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let sm: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
    sm.ButtonPressed(&TypedEventHandler::<SystemMediaTransportControls, SystemMediaTransportControlsButtonPressedEventArgs>::new(|_, a| {
        if let Some(a) = a.as_ref() {
            let c = match a.Button()? {
                SystemMediaTransportControlsButton::Play => Some(Cmd::Play),
                SystemMediaTransportControlsButton::Pause => Some(Cmd::Pause),
                SystemMediaTransportControlsButton::Stop => Some(Cmd::Stop),
                SystemMediaTransportControlsButton::Next => Some(Cmd::Next),
                SystemMediaTransportControlsButton::Previous => Some(Cmd::Prev),
                _ => None,
            };
            if let Some(c) = c {
                send(c);
            }
        }
        Ok(())
    }))?;
    sm.PlaybackPositionChangeRequested(&TypedEventHandler::<SystemMediaTransportControls, PlaybackPositionChangeRequestedEventArgs>::new(|_, a| {
        if let Some(a) = a.as_ref() {
            send(Cmd::SeekTo(a.RequestedPlaybackPosition()?.Duration as f64 / 1e7));
        }
        Ok(())
    }))?;
    sm.SetIsEnabled(false)?;
    Ok(sm)
}

unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let tbm = TB_MSG.load(Ordering::Relaxed);
    if tbm != 0 && msg == tbm {
        TB_NEW.store(true, Ordering::Relaxed);
        if let Some(h) = HUB.get() {
            h.ctx.request_repaint();
        }
    } else if msg == WM_COMMAND && ((wp.0 >> 16) & 0xffff) as u32 == THBN_CLICKED {
        match wp.0 & 0xffff {
            1 => send(Cmd::Prev),
            2 => send(Cmd::Toggle),
            3 => send(Cmd::Next),
            _ => {}
        }
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// White icon from the shell's line icons (same drawings as the app's buttons).
unsafe fn make_icon(name: &str, px: u32) -> HICON {
    let a = prism_shell::icons::alpha(name, px);
    let mut bgra = vec![0u8; (px * px * 4) as usize];
    for (i, v) in a.iter().enumerate() {
        bgra[i * 4..i * 4 + 4].copy_from_slice(&[255, 255, 255, *v]);
    }
    let mask_row = px.div_ceil(16) as usize * 2;
    let mask = vec![0u8; mask_row * px as usize];
    unsafe {
        let color = CreateBitmap(px as i32, px as i32, 1, 32, Some(bgra.as_ptr() as *const _));
        let m = CreateBitmap(px as i32, px as i32, 1, 1, Some(mask.as_ptr() as *const _));
        let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: m, hbmColor: color };
        let h = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(m.into());
        h
    }
}

/// Local wall clock (hour, minute).
pub fn local_hm() -> (u32, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wHour as u32, t.wMinute as u32)
}

/// Work area (no taskbar) of the monitor that holds `hwnd`, physical pixels: [left, top, right, bottom].
pub fn work_area(hwnd: isize) -> Option<[i32; 4]> {
    unsafe {
        let mon = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let RECT { left, top, right, bottom } = mi.rcWork;
            return Some([left, top, right, bottom]);
        }
    }
    None
}
