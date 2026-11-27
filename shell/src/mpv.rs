//! Minimal libmpv binding, loaded at runtime from `runtime\libmpv-2.dll` (no import library needed),
//! plus the OpenGL render API so video is drawn into a texture that egui composites — the UI can sit
//! on top of the video and nothing is copied through the CPU.
#![allow(non_camel_case_types)]
use libloading::Library;
use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

type H = *mut c_void;
type RC = *mut c_void;

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}
#[repr(C)]
struct GlInit {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
}
#[repr(C)]
struct GlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}
#[repr(C)]
pub struct RawEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}
#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

const FMT_FLAG: c_int = 3;
const FMT_INT64: c_int = 4;
const FMT_DOUBLE: c_int = 5;

struct Api {
    _lib: Library,
    create: unsafe extern "C" fn() -> H,
    initialize: unsafe extern "C" fn(H) -> c_int,
    terminate_destroy: unsafe extern "C" fn(H),
    set_option_string: unsafe extern "C" fn(H, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(H, *mut *const c_char) -> c_int,
    command_async: unsafe extern "C" fn(H, u64, *mut *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(H, *const c_char, *const c_char) -> c_int,
    set_property: unsafe extern "C" fn(H, *const c_char, c_int, *mut c_void) -> c_int,
    get_property: unsafe extern "C" fn(H, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(H, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(H, c_double) -> *mut RawEvent,
    set_wakeup_callback: unsafe extern "C" fn(H, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    rc_create: unsafe extern "C" fn(*mut RC, H, *mut RenderParam) -> c_int,
    rc_set_update_callback: unsafe extern "C" fn(RC, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    rc_update: unsafe extern "C" fn(RC) -> u64,
    rc_render: unsafe extern "C" fn(RC, *mut RenderParam) -> c_int,
    rc_report_swap: unsafe extern "C" fn(RC),
    rc_free: unsafe extern "C" fn(RC),
}
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api() -> Result<&'static Api, String> {
    API.get_or_init(|| unsafe {
        let path = crate::settings::runtime("libmpv-2.dll").ok_or("libmpv-2.dll not found")?;
        let lib = Library::new(&path).map_err(|e| e.to_string())?;
        macro_rules! s {
            ($n:literal) => {
                *lib.get(concat!($n, "\0").as_bytes()).map_err(|e| format!("{}: {e}", $n))?
            };
        }
        Ok(Api {
            create: s!("mpv_create"),
            initialize: s!("mpv_initialize"),
            terminate_destroy: s!("mpv_terminate_destroy"),
            set_option_string: s!("mpv_set_option_string"),
            command: s!("mpv_command"),
            command_async: s!("mpv_command_async"),
            set_property_string: s!("mpv_set_property_string"),
            set_property: s!("mpv_set_property"),
            get_property: s!("mpv_get_property"),
            get_property_string: s!("mpv_get_property_string"),
            free: s!("mpv_free"),
            wait_event: s!("mpv_wait_event"),
            set_wakeup_callback: s!("mpv_set_wakeup_callback"),
            rc_create: s!("mpv_render_context_create"),
            rc_set_update_callback: s!("mpv_render_context_set_update_callback"),
            rc_update: s!("mpv_render_context_update"),
            rc_render: s!("mpv_render_context_render"),
            rc_report_swap: s!("mpv_render_context_report_swap"),
            rc_free: s!("mpv_render_context_free"),
            _lib: lib,
        })
    })
    .as_ref()
    .map_err(|e| e.clone())
}

pub fn available() -> Result<(), String> {
    api().map(|_| ())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    StartFile,
    FileLoaded,
    EndFile { eof: bool, error: bool },
    VideoReconfig,
    Seek,
    PlaybackRestart,
    Shutdown,
}

pub struct Mpv {
    h: H,
    rc: RC,
    wake: *mut Box<dyn Fn() + Send + Sync>,
}
unsafe impl Send for Mpv {}

fn cs(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe extern "C" fn wake_cb(ud: *mut c_void) {
    let f = &*(ud as *const Box<dyn Fn() + Send + Sync>);
    f();
}

impl Mpv {
    /// `opts`: options applied before `mpv_initialize`. `wake` is called (from any thread) whenever
    /// mpv has events or a new video frame — use it to request a repaint.
    pub fn new(opts: &[(&str, &str)], wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let a = api()?;
        unsafe {
            let h = (a.create)();
            if h.is_null() {
                return Err("mpv_create failed".into());
            }
            // direct-rendering buffers need the render thread to answer synchronously; with the
            // texture-based render loop that can stall (seen with alpha formats) — keep it off
            (a.set_option_string)(h, cs("vd-lavc-dr").as_ptr(), cs("no").as_ptr());
            for (k, v) in opts {
                (a.set_option_string)(h, cs(k).as_ptr(), cs(v).as_ptr());
            }
            if let Ok(lf) = std::env::var("PRISM_MPV_LOG") {
                (a.set_option_string)(h, cs("log-file").as_ptr(), cs(&lf).as_ptr());
            }
            if (a.initialize)(h) < 0 {
                (a.terminate_destroy)(h);
                return Err("mpv_initialize failed".into());
            }
            let wake: *mut Box<dyn Fn() + Send + Sync> = Box::into_raw(Box::new(Box::new(wake)));
            (a.set_wakeup_callback)(h, Some(wake_cb), wake as *mut c_void);
            Ok(Self { h, rc: std::ptr::null_mut(), wake })
        }
    }

    /// Create the OpenGL render context. `get_proc` resolves GL function names (only used during this call).
    pub fn init_gl(&mut self, get_proc: &dyn Fn(&CStr) -> *const c_void) -> Result<(), String> {
        let a = api()?;
        unsafe extern "C" fn gpa(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
            let f = &*(ctx as *const &dyn Fn(&CStr) -> *const c_void);
            f(CStr::from_ptr(name)) as *mut c_void
        }
        let mut gp: &dyn Fn(&CStr) -> *const c_void = get_proc;
        let mut init = GlInit { get_proc_address: gpa, ctx: &mut gp as *mut _ as *mut c_void };
        let api_type = cs("opengl");
        let mut adv: c_int = 1;
        let mut params = [
            RenderParam { kind: 1, data: api_type.as_ptr() as *mut c_void },
            RenderParam { kind: 2, data: &mut init as *mut _ as *mut c_void },
            RenderParam { kind: 10, data: &mut adv as *mut _ as *mut c_void },
            RenderParam { kind: 0, data: std::ptr::null_mut() },
        ];
        unsafe {
            let mut rc: RC = std::ptr::null_mut();
            let r = (a.rc_create)(&mut rc, self.h, params.as_mut_ptr());
            if r < 0 {
                return Err(format!("mpv_render_context_create: {r}"));
            }
            self.rc = rc;
            (a.rc_set_update_callback)(rc, Some(wake_cb), self.wake as *mut c_void);
        }
        Ok(())
    }

    /// True when a new frame should be rendered.
    pub fn needs_frame(&self) -> bool {
        if self.rc.is_null() {
            return false;
        }
        unsafe { (api().unwrap().rc_update)(self.rc) & 1 != 0 }
    }

    /// Render the current frame into `fbo` (w×h).
    pub fn render(&self, fbo: u32, w: i32, h: i32) {
        if self.rc.is_null() {
            return;
        }
        let a = api().unwrap();
        let mut f = GlFbo { fbo: fbo as c_int, w, h, internal_format: 0 };
        let mut flip: c_int = 0;
        let mut block: c_int = 0;
        let mut params = [
            RenderParam { kind: 3, data: &mut f as *mut _ as *mut c_void },
            RenderParam { kind: 4, data: &mut flip as *mut _ as *mut c_void },
            RenderParam { kind: 12, data: &mut block as *mut _ as *mut c_void },
            RenderParam { kind: 0, data: std::ptr::null_mut() },
        ];
        unsafe {
            (a.rc_render)(self.rc, params.as_mut_ptr());
        }
    }
    pub fn report_swap(&self) {
        if !self.rc.is_null() {
            unsafe { (api().unwrap().rc_report_swap)(self.rc) }
        }
    }

    pub fn command(&self, args: &[&str]) -> bool {
        let a = api().unwrap();
        let c: Vec<CString> = args.iter().map(|s| cs(s)).collect();
        let mut p: Vec<*const c_char> = c.iter().map(|s| s.as_ptr()).collect();
        p.push(std::ptr::null());
        unsafe { (a.command)(self.h, p.as_mut_ptr()) >= 0 }
    }
    pub fn command_async(&self, args: &[&str]) {
        let a = api().unwrap();
        let c: Vec<CString> = args.iter().map(|s| cs(s)).collect();
        let mut p: Vec<*const c_char> = c.iter().map(|s| s.as_ptr()).collect();
        p.push(std::ptr::null());
        unsafe {
            (a.command_async)(self.h, 0, p.as_mut_ptr());
        }
    }
    pub fn set(&self, name: &str, v: &str) -> bool {
        unsafe { (api().unwrap().set_property_string)(self.h, cs(name).as_ptr(), cs(v).as_ptr()) >= 0 }
    }
    pub fn set_f64(&self, name: &str, mut v: f64) {
        unsafe {
            (api().unwrap().set_property)(self.h, cs(name).as_ptr(), FMT_DOUBLE, &mut v as *mut _ as *mut c_void);
        }
    }
    pub fn set_flag(&self, name: &str, v: bool) {
        let mut i: c_int = v as c_int;
        unsafe {
            (api().unwrap().set_property)(self.h, cs(name).as_ptr(), FMT_FLAG, &mut i as *mut _ as *mut c_void);
        }
    }
    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let mut v: f64 = 0.0;
        let r = unsafe { (api().unwrap().get_property)(self.h, cs(name).as_ptr(), FMT_DOUBLE, &mut v as *mut _ as *mut c_void) };
        (r >= 0).then_some(v)
    }
    pub fn get_i64(&self, name: &str) -> Option<i64> {
        let mut v: i64 = 0;
        let r = unsafe { (api().unwrap().get_property)(self.h, cs(name).as_ptr(), FMT_INT64, &mut v as *mut _ as *mut c_void) };
        (r >= 0).then_some(v)
    }
    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let mut v: c_int = 0;
        let r = unsafe { (api().unwrap().get_property)(self.h, cs(name).as_ptr(), FMT_FLAG, &mut v as *mut _ as *mut c_void) };
        (r >= 0).then_some(v != 0)
    }
    pub fn get_str(&self, name: &str) -> Option<String> {
        let a = api().unwrap();
        unsafe {
            let p = (a.get_property_string)(self.h, cs(name).as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (a.free)(p as *mut c_void);
            Some(s)
        }
    }
    /// Drain pending events without blocking.
    pub fn events(&self) -> Vec<Event> {
        let a = api().unwrap();
        let mut out = Vec::new();
        unsafe {
            loop {
                let e = &*(a.wait_event)(self.h, 0.0);
                match e.event_id {
                    0 => break,
                    1 => out.push(Event::Shutdown),
                    6 => out.push(Event::StartFile),
                    7 => {
                        let ef = &*(e.data as *const EndFile);
                        out.push(Event::EndFile { eof: ef.reason == 0, error: ef.reason == 4 });
                    }
                    8 => out.push(Event::FileLoaded),
                    17 => out.push(Event::VideoReconfig),
                    20 => out.push(Event::Seek),
                    21 => out.push(Event::PlaybackRestart),
                    _ => {}
                }
            }
        }
        out
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        if let Ok(a) = api() {
            unsafe {
                if !self.rc.is_null() {
                    (a.rc_free)(self.rc);
                }
                (a.set_wakeup_callback)(self.h, None, std::ptr::null_mut());
                (a.terminate_destroy)(self.h);
                drop(Box::from_raw(self.wake));
            }
        }
    }
}

/// Track list entry (audio / sub / video).
#[derive(Clone, Debug)]
pub struct Track {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub codec: String,
    pub selected: bool,
}

impl Mpv {
    pub fn tracks(&self) -> Vec<Track> {
        let n = self.get_i64("track-list/count").unwrap_or(0);
        (0..n)
            .map(|i| {
                let g = |k: &str| self.get_str(&format!("track-list/{i}/{k}")).unwrap_or_default();
                Track {
                    id: self.get_i64(&format!("track-list/{i}/id")).unwrap_or(0),
                    kind: g("type"),
                    title: g("title"),
                    lang: g("lang"),
                    codec: g("codec"),
                    selected: self.get_flag(&format!("track-list/{i}/selected")).unwrap_or(false),
                }
            })
            .collect()
    }
}
