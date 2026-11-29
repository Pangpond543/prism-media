//! Prism Player — light, fast media player (libmpv), with a one-click jump into Prism Studio.
#![windows_subsystem = "windows"]
use prism_shell::eframe::{self, egui};
use prism_shell::{icons, mpv::Mpv, settings, shell::*, t, theme::*, video::Surface, widgets::*};
#[allow(unused_imports)]
use prism_shell::shell::one_line;
use egui::{Align2, Color32, CornerRadius, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2, ViewportCommand};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const MEDIA_EXT: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "3gp", "ogv", "vob", "rm", "rmvb", "asf",
    "divx", "f4v", "gif", "mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "wma", "alac", "ape", "mka",
];
const SUB_EXT: &[&str] = &["srt", "ass", "ssa", "vtt", "sub"];

mod thumbs;
mod winmedia;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Prefs {
    recent: Vec<String>,
    resume: HashMap<String, f64>,
    volume: f64,
    side: bool,
    tab: usize,
    folder: bool,
    hwdec: bool,
    init: bool,
    /// at the end of a clip: false = stop there (default), true = play the next file in the list
    autonext: bool,
    /// full screen keeps the old "picture inside its own refracted light" frame (false = picture fills the screen)
    fs_frame: bool,
    /// picture quality: 0 balanced (default) · 1 power saver · 2 best
    quality: u8,
    /// no light spilling around the picture in the normal window
    no_ambient: bool,
    /// equaliser gains (dB): bass · low-mid · mid · presence · treble
    eq: [f32; 5],
    /// night mode: loud bangs down, quiet voices up
    night: bool,
    /// even out loudness (dynaudnorm)
    norm: bool,
    /// clip lengths (for the progress bars of "continue watching")
    lens: HashMap<String, f64>,
    /// per file: tracks, subtitle delay, speed
    files: HashMap<String, FileMem>,
    /// per folder (a series): track choice, speed, intro / credits
    folders: HashMap<String, FolderMem>,
    /// where the mini player was last left: x, y, w, h (points)
    mini_rect: Option<[f32; 4]>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct FileMem {
    aid: String,
    sid: String,
    sub_delay: f32,
    speed: f64,
}

/// A track chosen in one episode, matched again in the next one by language + title.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
struct TrackPick {
    off: bool,
    lang: String,
    title: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct FolderMem {
    audio: Option<TrackPick>,
    sub: Option<TrackPick>,
    /// 0 = not set
    speed: f64,
    /// intro start / end (seconds)
    intro: Option<(f64, f64)>,
    /// credits: this many seconds before the end
    credits: Option<f64>,
    /// skip intro / credits by itself (otherwise a "skip" button shows)
    auto_skip: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Sleep {
    Off,
    /// stop when this clip ends
    End,
    /// stop at this moment
    At(Instant, u32),
}

/// Window geometry kept while the mini player is on.
#[derive(Clone, Copy)]
struct MiniRestore {
    rect: Option<Rect>,
    maximized: bool,
    on_top: bool,
}

/// One card on the start screen.
struct HomeItem {
    path: PathBuf,
    key: String,
    name: String,
    pos: Option<f64>,
    len: Option<f64>,
}

const EQ_BANDS: [&str; 5] = ["เบส", "กลางต่ำ", "กลาง", "เสียงพูด", "แหลม"];
const EQ_PRESETS: [(&str, [f32; 5]); 5] = [
    ("ปกติ", [0.0; 5]),
    ("เสียงพูดชัด", [-4.0, -2.0, 1.0, 5.0, 1.5]),
    ("เบสหนัก", [7.0, 3.0, 0.0, 0.0, 1.0]),
    ("เพลง", [3.0, 1.0, -1.0, 1.5, 3.0]),
    ("ใส", [-1.0, 0.0, 0.0, 2.5, 5.0]),
];
const SLEEP_STEPS: [u32; 6] = [0, 15, 30, 45, 60, 90];

#[derive(Default, Clone, Copy, PartialEq)]
struct Adjust {
    bright: f32,
    contrast: f32,
    sat: f32,
    gamma: f32,
    hue: f32,
}

struct App {
    shell: Shell,
    mpv: Option<Mpv>,
    err: Option<String>,
    surf: Surface,
    p: Prefs,
    list: Vec<PathBuf>,
    idx: usize,
    pos: f64,
    dur: f64,
    paused: bool,
    vol: f64,
    muted: bool,
    speed: f64,
    loaded: bool,
    title: String,
    drag_seek: Option<f64>,
    adj: Adjust,
    aspect: usize,
    rotate: i64,
    zoom: f32,
    deint: bool,
    audio_delay: f32,
    sub_delay: f32,
    sub_scale: f32,
    ab: (Option<f64>, Option<f64>),
    last_move: Instant,
    toast: Option<(String, Instant)>,
    info: Vec<(&'static str, String)>,
    tracks: Vec<prism_shell::mpv::Track>,
    chapters: Vec<f64>,
    on_top: bool,
    pending_resume: Option<f64>,
    focus_sync: bool,
    /// repeat the current clip (mpv loop-file)
    loop_one: bool,
    /// the clip has reached its end (keep-open holds the last frame)
    eof: bool,
    /// end-of-clip card closed with × (comes back at the next clip end)
    card_hidden: bool,
    /// the last file could not be opened (name shown in the video area until another file plays)
    bad: Option<String>,
    refract: prism_shell::refract::Refract,
    thumbs: thumbs::Thumbs,
    /// seek-bar preview frames of the current file, by slot
    seek_tex: HashMap<u32, egui::TextureHandle>,
    seek_asked: std::collections::HashSet<u32>,
    seek_filled: bool,
    /// start-screen cards (built when the start screen shows) + their pictures (None = no picture: audio / failed)
    home: Option<Vec<HomeItem>>,
    home_tex: HashMap<String, Option<egui::TextureHandle>>,
    home_asked: std::collections::HashSet<String>,
    win: Option<winmedia::WinMedia>,
    hwnd: isize,
    /// fill the area, cutting the edges off (no black bars) — Z
    crop: bool,
    /// mouse zoom: video-pan-x / y
    pan: (f32, f32),
    mini: Option<MiniRestore>,
    sleep: Sleep,
    intro_done: bool,
    credits_done: bool,
    /// the user changed tracks / speed in this file → remember it for the folder too
    user_tracks: bool,
    user_speed: bool,
    /// audio filter chain waiting to be applied (debounced while a slider moves)
    af_due: Option<Instant>,
    af_now: String,
    cover_asked: bool,
    cover_file: Option<PathBuf>,
    /// where the picture was drawn last frame (test hooks)
    last_pic: Rect,
}

const ASPECTS: [(&str, &str); 7] = [("auto", "-1"), ("16:9", "16:9"), ("4:3", "4:3"), ("21:9", "2.33"), ("1:1", "1:1"), ("9:16", "9:16"), ("2.35:1", "2.35")];

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut shell = Shell::new(&cc.egui_ctx, "Prism Player", "Prism Player is a light, fast media player for every video and audio format, with one-click editing in Prism Studio.");
        shell.extras = " · libmpv".into();
        let mut p: Prefs = settings::load("player.json");
        if !p.init {
            p = Prefs { volume: 100.0, folder: true, hwdec: true, side: false, init: true, ..Default::default() };
        }
        if let Ok(t) = std::env::var("PRISM_SIDE") {
            p.side = true;
            p.tab = t.parse().unwrap_or(0);
        }
        let ctx = cc.egui_ctx.clone();
        let shots = dirs_pictures().join("Prism Player");
        let vol = format!("{}", p.volume.clamp(0.0, 200.0));
        let shot_dir = shots.to_string_lossy().to_string();
        let opts: Vec<(&str, &str)> = vec![
            ("vo", "libmpv"),
            ("hwdec", if p.hwdec { "auto-safe" } else { "no" }),
            ("keep-open", "yes"),
            ("idle", "yes"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("terminal", "no"),
            ("config", "no"),
            ("ytdl", "no"),
            ("volume-max", "200"),
            ("volume", &vol),
            ("sub-auto", "fuzzy"),
            ("screenshot-directory", &shot_dir),
            ("screenshot-format", "png"),
            ("background-color", "#101326"),
            ("demuxer-max-bytes", "64MiB"),
            ("cache", "auto"),
        ];
        let (mpv, err) = match Mpv::new(&opts, move || ctx.request_repaint()) {
            Ok(mut m) => {
                let r = match &cc.get_proc_address {
                    Some(gpa) => m.init_gl(&|n| gpa(n)),
                    None => Err("OpenGL not available".into()),
                };
                match r {
                    Ok(()) => (Some(m), None),
                    Err(e) => (None, Some(e)),
                }
            }
            Err(e) => (None, Some(e)),
        };
        let mut app = Self {
            shell,
            mpv,
            err,
            surf: Surface::default(),
            vol: p.volume,
            p,
            list: vec![],
            idx: 0,
            pos: 0.0,
            dur: 0.0,
            paused: true,
            muted: false,
            speed: 1.0,
            loaded: false,
            title: String::new(),
            drag_seek: None,
            adj: Adjust::default(),
            aspect: 0,
            rotate: 0,
            zoom: 0.0,
            deint: false,
            audio_delay: 0.0,
            sub_delay: 0.0,
            sub_scale: 1.0,
            ab: (None, None),
            last_move: Instant::now(),
            toast: None,
            info: vec![],
            tracks: vec![],
            chapters: vec![],
            on_top: false,
            pending_resume: None,
            focus_sync: false,
            loop_one: false,
            eof: false,
            card_hidden: false,
            bad: None,
            refract: Default::default(),
            thumbs: thumbs::Thumbs::new(cc.egui_ctx.clone()),
            seek_tex: HashMap::new(),
            seek_asked: Default::default(),
            seek_filled: false,
            home: None,
            home_tex: HashMap::new(),
            home_asked: Default::default(),
            win: None,
            hwnd: 0,
            crop: false,
            pan: (0.0, 0.0),
            mini: None,
            sleep: Sleep::Off,
            intro_done: false,
            credits_done: false,
            user_tracks: false,
            user_speed: false,
            af_due: None,
            af_now: String::new(),
            cover_asked: false,
            cover_file: None,
            last_pic: Rect::NOTHING,
        };
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    app.hwnd = w.hwnd.get();
                }
            }
        }
        if app.hwnd != 0 && std::env::var("PRISM_NOWINMEDIA").is_err() {
            app.win = Some(winmedia::WinMedia::new(app.hwnd, cc.egui_ctx.clone()));
        }
        // test hook: draw the full-screen layout inside the window (does not take over the monitor)
        if std::env::var("PRISM_FSLAYOUT").is_ok() {
            app.shell.fullscreen = true;
        }
        app.apply_quality();
        app.apply_af();
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
        if !args.is_empty() {
            app.open_many(args);
        }
        app
    }

    fn save(&mut self) {
        if self.loaded {
            if let Some(path) = self.list.get(self.idx).cloned() {
                let k = path.to_string_lossy().to_string();
                if self.dur > 60.0 && self.pos > 10.0 && self.pos < self.dur - 15.0 {
                    self.p.resume.insert(k.clone(), self.pos);
                } else {
                    self.p.resume.remove(&k);
                }
                if self.dur > 0.0 {
                    self.p.lens.insert(k.clone(), self.dur);
                }
                self.remember(&path, &k);
            }
        }
        cap(&mut self.p.resume, 300);
        cap(&mut self.p.lens, 300);
        cap(&mut self.p.files, 400);
        cap(&mut self.p.folders, 200);
        self.p.volume = self.vol;
        settings::save("player.json", &self.p);
    }

    /// Keep this file's tracks / subtitle delay / speed; when the user picked them here, keep them for the folder too.
    fn remember(&mut self, path: &Path, key: &str) {
        let Some(m) = &self.mpv else { return };
        let fm = FileMem {
            aid: m.get_str("aid").unwrap_or_default(),
            sid: m.get_str("sid").unwrap_or_default(),
            sub_delay: self.sub_delay,
            speed: self.speed,
        };
        self.p.files.insert(key.to_string(), fm);
        if !self.user_tracks && !self.user_speed {
            return;
        }
        let tracks = m.tracks();
        let folder = folder_key(path);
        let f = self.p.folders.entry(folder).or_default();
        if self.user_tracks {
            let pick = |kind: &str| {
                tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| TrackPick { off: false, lang: t.lang.clone(), title: t.title.clone() }).unwrap_or(TrackPick { off: true, ..Default::default() })
            };
            if tracks.iter().filter(|t| t.kind == "audio").count() > 1 {
                f.audio = Some(pick("audio"));
            }
            if tracks.iter().any(|t| t.kind == "sub") {
                f.sub = Some(pick("sub"));
            }
        }
        if self.user_speed {
            f.speed = self.speed;
        }
    }

    /// A file just loaded: put back what was remembered for it, or for its folder (the same series).
    fn recall(&mut self) {
        let Some(path) = self.list.get(self.idx).cloned() else { return };
        let Some(m) = &self.mpv else { return };
        let key = path.to_string_lossy().to_string();
        self.user_tracks = false;
        self.user_speed = false;
        let mut said: Vec<String> = vec![];
        if let Some(fm) = self.p.files.get(&key).cloned() {
            if !fm.aid.is_empty() {
                m.set("aid", &fm.aid);
            }
            if !fm.sid.is_empty() {
                m.set("sid", &fm.sid);
            }
            self.sub_delay = fm.sub_delay;
            self.speed = if fm.speed > 0.0 { fm.speed } else { 1.0 };
        } else {
            self.sub_delay = 0.0;
            self.speed = 1.0;
            if let Some(f) = self.p.folders.get(&folder_key(&path)).cloned() {
                let tracks = m.tracks();
                for (kind, prop, want) in [("audio", "aid", &f.audio), ("sub", "sid", &f.sub)] {
                    let Some(w) = want else { continue };
                    if w.off {
                        if kind == "sub" {
                            m.set(prop, "no");
                        }
                        continue;
                    }
                    let of: Vec<_> = tracks.iter().filter(|t| t.kind == kind).collect();
                    let hit = of
                        .iter()
                        .find(|t| t.lang == w.lang && t.title == w.title)
                        .or_else(|| of.iter().find(|t| !w.lang.is_empty() && t.lang == w.lang))
                        .or_else(|| of.iter().find(|t| !w.title.is_empty() && t.title == w.title));
                    if let Some(t) = hit {
                        if !t.selected {
                            m.set(prop, &t.id.to_string());
                            said.push(format!("{} {}", if kind == "audio" { t!("เสียง") } else { t!("คำบรรยาย") }, track_name(t)));
                        }
                    }
                }
                if f.speed > 0.0 {
                    self.speed = f.speed;
                    if (f.speed - 1.0).abs() > 0.001 {
                        said.push(format!("{} {:.2}×", t!("ความเร็ว"), f.speed));
                    }
                }
            }
        }
        m.set_f64("sub-delay", self.sub_delay as f64);
        m.set_f64("speed", self.speed);
        self.tracks = m.tracks();
        if !said.is_empty() {
            self.toast(format!("{} · {}", t!("ใช้ค่าเดิมของเรื่องนี้"), said.join(" · ")));
        }
    }

    fn toast(&mut self, s: impl Into<String>) {
        let s = s.into();
        plog(format!("toast {s}"));
        self.toast = Some((s, Instant::now()));
    }

    fn open_many(&mut self, files: Vec<PathBuf>) {
        let mut files: Vec<PathBuf> = files.into_iter().filter(|f| f.is_file()).collect();
        if files.is_empty() {
            return;
        }
        // a lone subtitle dropped while playing → load it as a subtitle track
        if files.len() == 1 && is_ext(&files[0], SUB_EXT) && self.loaded {
            if let Some(m) = &self.mpv {
                m.command(&["sub-add", &files[0].to_string_lossy(), "select"]);
                self.toast(t!("เพิ่มคำบรรยายแล้ว"));
            }
            return;
        }
        files.retain(|f| is_ext(f, MEDIA_EXT));
        if files.is_empty() {
            return;
        }
        let first = files[0].clone();
        if files.len() == 1 && self.p.folder {
            if let Some(dir) = first.parent() {
                let mut sib: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_ext(p, MEDIA_EXT)).collect()).unwrap_or_default();
                sib.sort_by_key(|p| natural_key(&p.file_name().unwrap_or_default().to_string_lossy()));
                if sib.len() > 1 {
                    files = sib;
                }
            }
        }
        self.idx = files.iter().position(|f| *f == first).unwrap_or(0);
        self.list = files;
        self.play_index(self.idx);
    }

    fn play_index(&mut self, i: usize) {
        self.save();
        let Some(path) = self.list.get(i).cloned() else { return };
        self.idx = i;
        let s = path.to_string_lossy().to_string();
        self.p.recent.retain(|r| *r != s);
        self.p.recent.insert(0, s.clone());
        self.p.recent.truncate(14);
        self.pending_resume = self.p.resume.get(&s).copied();
        self.ab = (None, None);
        self.loaded = false;
        self.bad = None;
        self.card_hidden = false;
        self.thumbs.new_file();
        self.seek_tex.clear();
        self.seek_asked.clear();
        self.seek_filled = false;
        self.intro_done = false;
        self.credits_done = false;
        self.cover_asked = false;
        self.home = None;
        if self.zoom != 0.0 || self.pan != (0.0, 0.0) {
            self.set_zoom(0.0, (0.0, 0.0));
        }
        if let Some(m) = &self.mpv {
            // each file starts from its own default tracks; `recall` then puts back what was remembered
            m.set("aid", "auto");
            m.set("sid", "auto");
            m.command(&["loadfile", &s, "replace"]);
            m.set_flag("pause", false);
            m.set("ab-loop-a", "no");
            m.set("ab-loop-b", "no");
        }
        self.title = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        settings::save("player.json", &self.p);
    }

    fn next(&mut self, d: i64) {
        if self.list.is_empty() {
            return;
        }
        let n = self.idx as i64 + d;
        if n >= 0 && (n as usize) < self.list.len() {
            self.play_index(n as usize);
        }
    }

    fn open_dialog(&mut self) {
        let exts: Vec<&str> = MEDIA_EXT.iter().chain(SUB_EXT.iter()).copied().collect();
        if let Some(f) = rfd::FileDialog::new().add_filter(t!("ไฟล์สื่อ"), &exts).add_filter(t!("ทุกไฟล์"), &["*"]).pick_files() {
            self.open_many(f);
        }
    }

    fn seek_abs(&self, t: f64, exact: bool) {
        if let Some(m) = &self.mpv {
            m.command_async(&["seek", &format!("{t:.3}"), if exact { "absolute+exact" } else { "absolute+keyframes" }]);
        }
    }
    fn seek_rel(&mut self, d: f64) {
        if let Some(m) = &self.mpv {
            m.command_async(&["seek", &format!("{d}"), "relative+exact"]);
        }
        self.toast(format!("{} {}", if d < 0.0 { "⟲" } else { "⟳" }, fmt_time(((self.pos + d).max(0.0)).min(self.dur), false)));
    }
    fn toggle_pause(&mut self) {
        if let Some(m) = &self.mpv {
            if !self.loaded && !self.list.is_empty() {
                self.play_index(self.idx);
                return;
            }
            if m.get_flag("eof-reached").unwrap_or(false) {
                m.command(&["seek", "0", "absolute"]);
            }
            m.set_flag("pause", !self.paused);
        }
    }
    fn set_volume(&mut self, v: f64) {
        self.vol = v.clamp(0.0, 200.0);
        if let Some(m) = &self.mpv {
            m.set_f64("volume", self.vol);
            if self.muted {
                m.set_flag("mute", false);
            }
        }
        self.toast(format!("{} {:.0}%", t!("เสียง"), self.vol));
    }
    fn set_speed(&mut self, s: f64) {
        self.user_speed = true;
        self.speed = (s * 100.0).round() / 100.0;
        self.speed = self.speed.clamp(0.1, 8.0);
        if let Some(m) = &self.mpv {
            m.set_f64("speed", self.speed);
        }
        self.toast(format!("{} {:.2}×", t!("ความเร็ว"), self.speed));
    }
    fn cycle(&mut self, kind: &str) {
        let Some(m) = &self.mpv else { return };
        self.user_tracks = true;
        let prop = if kind == "audio" { "aid" } else { "sid" };
        m.command(&["cycle", prop]);
        let cur = m.get_str(prop).unwrap_or_default();
        self.tracks = m.tracks();
        let name = self
            .tracks
            .iter()
            .find(|t| t.kind == kind && t.selected)
            .map(|t| track_name(t))
            .unwrap_or_else(|| if cur == "no" { t!("ปิด").to_string() } else { cur });
        self.toast(format!("{}: {}", if kind == "audio" { t!("แทร็กเสียง") } else { t!("คำบรรยาย") }, name));
    }
    fn screenshot(&mut self) {
        if let Some(m) = &self.mpv {
            let _ = std::fs::create_dir_all(dirs_pictures().join("Prism Player"));
            m.command(&["screenshot", "video"]);
            self.toast(t!("บันทึกภาพหน้าจอไว้ใน Pictures\\Prism Player แล้ว"));
        }
    }
    fn ab_loop(&mut self) {
        let Some(m) = &self.mpv else { return };
        match self.ab {
            (None, _) => {
                self.ab = (Some(self.pos), None);
                m.set_f64("ab-loop-a", self.pos);
                self.toast(t!("ตั้งจุด A แล้ว"));
            }
            (Some(a), None) => {
                let b = self.pos.max(a + 0.1);
                self.ab = (Some(a), Some(b));
                m.set_f64("ab-loop-b", b);
                self.toast(t!("วนซ้ำ A–B"));
            }
            _ => {
                self.ab = (None, None);
                m.set("ab-loop-a", "no");
                m.set("ab-loop-b", "no");
                self.toast(t!("ยกเลิกการวนซ้ำ A–B"));
            }
        }
    }
    fn toggle_loop(&mut self) {
        self.loop_one = !self.loop_one;
        if let Some(m) = &self.mpv {
            m.set("loop-file", if self.loop_one { "inf" } else { "no" });
            // already sitting on the last frame → start again right away
            if self.loop_one && self.eof {
                m.command(&["seek", "0", "absolute"]);
                m.set_flag("pause", false);
            }
        }
        self.toast(if self.loop_one { t!("เล่นวนคลิปนี้: เปิด") } else { t!("เล่นวนคลิปนี้: ปิด") });
    }
    fn open_in_studio(&mut self) {
        let Some(path) = self.list.get(self.idx).cloned() else {
            spawn_studio(&[]);
            return;
        };
        if let Some(m) = &self.mpv {
            m.set_flag("pause", true);
        }
        // from the end-of-clip card: start Studio at the beginning, not on the last frame
        let at = format!("{:.3}", if self.eof { 0.0 } else { self.pos });
        spawn_studio(&[path.as_os_str().to_owned(), "--at".into(), at.into()]);
        self.toast(t!("กำลังเปิด Prism Studio…"));
    }
    fn fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        if on && self.mini.is_some() {
            self.exit_mini(ctx);
        }
        self.shell.fullscreen = on;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    /// Picture shape as shown (display aspect, rotation applied), if there is a picture.
    fn video_dims(&self) -> Option<(f32, f32)> {
        let m = self.mpv.as_ref()?;
        if !self.loaded {
            return None;
        }
        let dw = m.get_i64("video-out-params/dw").or_else(|| m.get_i64("dwidth")).unwrap_or(0) as f32;
        let dh = m.get_i64("video-out-params/dh").or_else(|| m.get_i64("dheight")).unwrap_or(0) as f32;
        // rotation (file metadata + R key, mpv sums them) turns the picture sideways: swap its shape
        let rot = m.get_i64("video-params/rotate").unwrap_or(self.rotate); // already includes the R-key rotation
        let (dw, dh) = if rot.rem_euclid(180) == 90 { (dh, dw) } else { (dw, dh) };
        (dw > 0.0 && dh > 0.0).then_some((dw, dh))
    }

    /// Z: whole picture (bars where the shape differs) ↔ fill the area, cutting the edges off.
    fn toggle_crop(&mut self) {
        self.crop = !self.crop;
        if let Some(m) = &self.mpv {
            m.set_f64("panscan", if self.crop { 1.0 } else { 0.0 });
        }
        self.toast(if self.crop { t!("เต็มพื้นที่ (ตัดขอบ)") } else { t!("เห็นภาพครบ") });
    }

    /// Zoom (log2 scale, mpv video-zoom) + pan (fractions of the scaled picture), kept inside the picture.
    fn set_zoom(&mut self, z: f32, pan: (f32, f32)) {
        self.zoom = z.clamp(-1.0, 3.0);
        let s = 2f32.powf(self.zoom.max(0.0));
        let lim = (0.5 - 0.5 / s).max(0.0);
        self.pan = (pan.0.clamp(-lim, lim), pan.1.clamp(-lim, lim));
        if let Some(m) = &self.mpv {
            m.set_f64("video-zoom", self.zoom as f64);
            m.set_f64("video-pan-x", self.pan.0 as f64);
            m.set_f64("video-pan-y", self.pan.1 as f64);
        }
    }

    /// Ctrl + wheel: zoom by `factor` keeping the point under the mouse where it is.
    fn zoom_at(&mut self, pic: Rect, at: Pos2, factor: f32) {
        let Some(d) = self.video_dims() else { return };
        let base = if self.crop { cover(pic, d) } else { fit(pic, d) };
        let z0 = self.zoom.max(0.0);
        let z1 = (z0 + factor.log2()).clamp(0.0, 3.0);
        let (s0, s1) = (2f32.powf(z0), 2f32.powf(z1));
        let c = ((at.x - pic.center().x) / base.width(), (at.y - pic.center().y) / base.height());
        let pan = (c.0 / s1 - c.0 / s0 + self.pan.0, c.1 / s1 - c.1 / s0 + self.pan.1);
        self.set_zoom(z1, if z1 <= 0.001 { (0.0, 0.0) } else { pan });
        self.toast(format!("{} {:.0}%", t!("ซูม"), s1 * 100.0));
    }

    fn apply_quality(&self) {
        let Some(m) = &self.mpv else { return };
        let (scale, cscale, dscale, hq, deband) = match self.p.quality {
            1 => ("bilinear", "bilinear", "bilinear", false, false),
            2 => ("ewa_lanczossharp", "ewa_lanczossharp", "mitchell", true, true),
            _ => ("spline36", "spline36", "mitchell", true, false),
        };
        m.set("scale", scale);
        m.set("cscale", cscale);
        m.set("dscale", dscale);
        m.set("correct-downscaling", if hq { "yes" } else { "no" });
        m.set("linear-downscaling", if hq { "yes" } else { "no" });
        m.set("sigmoid-upscaling", if hq { "yes" } else { "no" });
        m.set("deband", if deband { "yes" } else { "no" });
        // display-synced "smooth motion" (video-sync=display-resample + interpolation) was tried 2026-11-28 and dropped:
        // with libmpv's render API driven by egui repaints it dropped ~14 frames/s — see docs/pitfalls.md
        m.set("video-sync", "audio");
        m.set("interpolation", "no");
    }

    /// Audio filters: equaliser bands that are not flat, night-mode compressor, loudness levelling.
    fn af_chain(&self) -> String {
        let mut v: Vec<String> = vec![];
        let g = self.p.eq;
        let fmt = |x: f32| format!("{x:.1}");
        if g[0].abs() > 0.05 {
            v.push(format!("bass=g={}:f=90:w=0.7", fmt(g[0])));
        }
        for (i, f) in [(1usize, 250), (2, 1000), (3, 3200)] {
            if g[i].abs() > 0.05 {
                v.push(format!("equalizer=f={f}:t=o:w=1.4:g={}", fmt(g[i])));
            }
        }
        if g[4].abs() > 0.05 {
            v.push(format!("treble=g={}:f=9000:w=0.7", fmt(g[4])));
        }
        if self.p.night {
            v.push("acompressor=threshold=0.08:ratio=6:attack=8:release=300:makeup=3".into());
        }
        if self.p.norm {
            v.push("dynaudnorm=f=200:g=11".into());
        }
        if g.iter().any(|x| *x > 0.05) || self.p.night {
            v.push("alimiter=limit=0.95".into()); // boosted bands must not clip
        }
        v.join(",")
    }
    fn apply_af(&mut self) {
        let c = self.af_chain();
        if c != self.af_now {
            if let Some(m) = &self.mpv {
                let ok = m.set("af", &c);
                plog(format!("af ok={ok} [{c}]"));
                if !ok {
                    m.set("af", ""); // a filter this libmpv lacks: keep the sound rather than lose it
                }
            }
            self.af_now = c;
        }
        self.af_due = None;
    }

    // ---------------------------------------------------------------- mini player
    fn toggle_mini(&mut self, ctx: &egui::Context) {
        if self.mini.is_some() {
            self.exit_mini(ctx);
        } else {
            self.enter_mini(ctx);
        }
    }
    fn enter_mini(&mut self, ctx: &egui::Context) {
        let (rect, maximized) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().maximized.unwrap_or(false)));
        if self.shell.fullscreen {
            self.shell.fullscreen = false;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        self.mini = Some(MiniRestore { rect: if maximized { None } else { rect }, maximized, on_top: self.on_top });
        let ppp = ctx.pixels_per_point();
        let wa = winmedia::work_area(self.hwnd).map(|a| Rect::from_min_max(Pos2::new(a[0] as f32 / ppp, a[1] as f32 / ppp), Pos2::new(a[2] as f32 / ppp, a[3] as f32 / ppp)));
        let d = self.video_dims().unwrap_or((16.0, 9.0));
        let w = 420.0f32;
        let h = (w * d.1 / d.0).clamp(150.0, 440.0);
        let mut r = match wa {
            Some(a) => Rect::from_min_size(Pos2::new(a.right() - w - 20.0, a.bottom() - h - 20.0), Vec2::new(w, h)),
            None => Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(w, h)),
        };
        // where the user last left it, if that is still on this screen
        if let (Some([x, y, mw, mh]), Some(a)) = (self.p.mini_rect, wa) {
            let s = Rect::from_min_size(Pos2::new(x, y), Vec2::new(mw, mh));
            if a.contains_rect(s) {
                r = s;
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(200.0, 112.0)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(r.size()));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(r.min));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        self.last_move = Instant::now();
    }
    fn exit_mini(&mut self, ctx: &egui::Context) {
        let Some(m) = self.mini.take() else { return };
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            self.p.mini_rect = Some([r.left(), r.top(), r.width(), r.height()]);
        }
        let (sw, sh) = work_area();
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(1040.0f32.min(sw * 0.92), 680.0f32.min(sh * 0.92))));
        if let Some(r) = m.rect {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(r.size()));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(r.min));
        }
        if m.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if m.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
        settings::save("player.json", &self.p);
    }

    // ---------------------------------------------------------------- sleep timer
    fn cycle_sleep(&mut self, dir: i32) {
        let cur = match self.sleep {
            Sleep::Off => 0usize,
            Sleep::End => 1,
            Sleep::At(_, m) => SLEEP_STEPS.iter().position(|x| *x == m).map(|i| i + 1).unwrap_or(0),
        };
        let n = SLEEP_STEPS.len() + 1;
        let next = if dir < 0 { 0 } else { (cur + 1) % n };
        self.sleep = match next {
            0 => Sleep::Off,
            1 => Sleep::End,
            i => {
                let m = SLEEP_STEPS[i - 1];
                Sleep::At(Instant::now() + Duration::from_secs(m as u64 * 60), m)
            }
        };
        self.toast(match self.sleep {
            Sleep::Off => t!("ตั้งเวลาปิด: ปิด").to_string(),
            Sleep::End => t!("ตั้งเวลาปิด: หยุดเมื่อจบคลิปนี้").to_string(),
            Sleep::At(_, m) => t!("ตั้งเวลาปิด: หยุดใน {} นาที", m),
        });
    }
    fn sleep_label(&self) -> Option<String> {
        match self.sleep {
            Sleep::Off => None,
            Sleep::End => Some(t!("จบคลิป").to_string()),
            Sleep::At(at, _) => {
                let left = at.saturating_duration_since(Instant::now()).as_secs();
                Some(format!("{}:{:02}", left / 60, left % 60))
            }
        }
    }
    fn sleep_now(&mut self) {
        self.sleep = Sleep::Off;
        if let Some(m) = &self.mpv {
            m.set_flag("pause", true);
        }
        self.save();
        self.toast(t!("ตั้งเวลาปิด: หยุดเล่นแล้ว"));
    }

    // ---------------------------------------------------------------- intro / credits
    fn folder_mem(&self) -> Option<&FolderMem> {
        self.list.get(self.idx).and_then(|p| self.p.folders.get(&folder_key(p)))
    }
    fn folder_mem_mut(&mut self) -> Option<&mut FolderMem> {
        let k = folder_key(self.list.get(self.idx)?);
        Some(self.p.folders.entry(k).or_default())
    }
    /// "skip intro" / "next episode" offered right now: (label, target; None = next file)
    fn skip_offer(&self) -> Option<(&'static str, Option<f64>)> {
        if !self.loaded || self.dur <= 0.0 {
            return None;
        }
        let f = self.folder_mem()?;
        if let Some((a, b)) = f.intro {
            if self.pos >= a && self.pos < b - 1.0 {
                return Some((t!("ข้ามอินโทร"), Some(b)));
            }
        }
        if let Some(c) = f.credits {
            if self.pos >= self.dur - c && self.pos < self.dur - 0.5 && self.idx + 1 < self.list.len() && self.sleep != Sleep::End {
                return Some((t!("ตอนถัดไป"), None));
            }
        }
        None
    }
    fn do_skip(&mut self, target: Option<f64>) {
        match target {
            Some(b) => {
                self.intro_done = true;
                self.seek_abs(b, false);
                self.toast(t!("ข้ามอินโทรแล้ว (← ย้อนกลับ)"));
            }
            None => {
                self.credits_done = true;
                self.next(1);
            }
        }
    }

    fn apply_adjust(&self) {
        if let Some(m) = &self.mpv {
            m.set_f64("brightness", self.adj.bright as f64);
            m.set_f64("contrast", self.adj.contrast as f64);
            m.set_f64("saturation", self.adj.sat as f64);
            m.set_f64("gamma", self.adj.gamma as f64);
            m.set_f64("hue", self.adj.hue as f64);
        }
    }

    fn refresh_info(&mut self) {
        let Some(m) = &self.mpv else { return };
        let g = |k: &str| m.get_str(k).unwrap_or_default();
        let mut v: Vec<(&'static str, String)> = vec![];
        let path = self.list.get(self.idx).cloned().unwrap_or_default();
        v.push((t!("ไฟล์"), path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
        v.push((t!("โฟลเดอร์"), path.parent().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
        if let Some(sz) = m.get_i64("file-size") {
            v.push((t!("ขนาดไฟล์"), fmt_bytes(sz as u64)));
        }
        v.push((t!("รูปแบบไฟล์"), g("file-format")));
        v.push((t!("ความยาว"), fmt_time(self.dur, false)));
        let w = m.get_i64("width").unwrap_or(0);
        if w > 0 {
            v.push((t!("วิดีโอ"), g("video-codec")));
            v.push((t!("ความละเอียด"), format!("{} × {}", w, m.get_i64("height").unwrap_or(0))));
            v.push(("FPS", format!("{:.3}", m.get_f64("container-fps").unwrap_or(0.0))));
            v.push((t!("พิกเซล"), g("video-params/pixelformat")));
            let hw = g("hwdec-current");
            v.push((t!("ถอดรหัสด้วยฮาร์ดแวร์"), if hw.is_empty() || hw == "no" { t!("ไม่ใช้").to_string() } else { hw }));
        }
        let a = g("audio-codec-name");
        if !a.is_empty() {
            v.push((t!("เสียง"), a));
            v.push((t!("อัตราสุ่มเสียง"), format!("{} Hz · {} ch", g("audio-params/samplerate"), g("audio-params/channel-count"))));
        }
        self.info = v;
        self.tracks = m.tracks();
        let n = m.get_i64("chapter-list/count").unwrap_or(0);
        self.chapters = (0..n).filter_map(|i| m.get_f64(&format!("chapter-list/{i}/time"))).collect();
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.mpv else { return };
        let mut file_loaded = false;
        let mut ended = false;
        for e in m.events() {
            match e {
                prism_shell::mpv::Event::FileLoaded => file_loaded = true,
                prism_shell::mpv::Event::EndFile { error: true, .. } => {
                    self.toast = Some((t!("เปิดไฟล์นี้ไม่ได้").to_string(), Instant::now()));
                    self.bad = Some(self.list.get(self.idx).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| self.title.clone()));
                    self.loaded = false;
                    m.set_flag("pause", true); // Play shows "play", not "pause", while nothing can play
                }
                _ => {}
            }
        }
        self.pos = m.get_f64("time-pos").unwrap_or(0.0);
        self.dur = m.get_f64("duration").unwrap_or(0.0);
        self.paused = m.get_flag("pause").unwrap_or(true);
        self.vol = m.get_f64("volume").unwrap_or(self.vol);
        self.muted = m.get_flag("mute").unwrap_or(false);
        self.speed = m.get_f64("speed").unwrap_or(1.0);
        let eof = self.loaded && m.get_flag("eof-reached").unwrap_or(false);
        if eof && !self.eof {
            ended = true; // rising edge: the clip just finished
            self.card_hidden = false;
        }
        self.eof = eof;
        if file_loaded {
            self.loaded = true;
            self.bad = None;
            let mut resumed = None;
            if let Some(t) = self.pending_resume.take() {
                m.command(&["seek", &format!("{t}"), "absolute"]);
                resumed = Some(t);
            }
            let mt = m.get_str("media-title").unwrap_or_default();
            if !mt.is_empty() {
                self.title = mt;
            }
            ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} — Prism Player", self.title)));
            self.apply_adjust();
            self.refresh_info();
            self.toast = None;
            self.recall();
            if let Some(t) = resumed {
                let s = t!("เล่นต่อจาก {}", fmt_time(t, false));
                self.toast = Some(match self.toast.take() {
                    Some((o, _)) => (format!("{s} · {o}"), Instant::now()),
                    None => (s, Instant::now()),
                });
                // passed the intro already
                self.intro_done = self.folder_mem().and_then(|f| f.intro).map(|(_, b)| t >= b - 1.0).unwrap_or(false);
            }
            if let Some(w) = &mut self.win {
                w.poke();
            }
        }
        // intro: skip by itself once per file (only when playing through it, not after a seek back into it)
        if self.loaded && !self.paused && !self.intro_done {
            if let Some(f) = self.folder_mem() {
                if let (Some((a, b)), true) = (f.intro, f.auto_skip) {
                    if self.pos >= a && self.pos < (a + 3.0).min(b - 1.0) {
                        self.do_skip(Some(b));
                    } else if self.pos >= b {
                        self.intro_done = true;
                    }
                }
            }
        }
        // credits: straight to the next episode
        if self.loaded && !self.paused && !self.credits_done && self.sleep != Sleep::End {
            if let Some((_, None)) = self.skip_offer() {
                if self.folder_mem().map(|f| f.auto_skip).unwrap_or(false) {
                    self.toast(t!("ข้ามเครดิต → ตอนถัดไป"));
                    self.do_skip(None);
                    return;
                }
            }
        }
        // sleep timer
        if let Sleep::At(at, _) = self.sleep {
            if Instant::now() >= at {
                self.sleep_now();
            } else {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        if self.af_due.map(|t| t.elapsed() > Duration::from_millis(250)).unwrap_or(false) {
            self.apply_af();
            settings::save("player.json", &self.p);
        } else if self.af_due.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if ended && self.sleep == Sleep::End {
            self.sleep_now();
            if let Some(path) = self.list.get(self.idx) {
                self.p.resume.remove(&path.to_string_lossy().to_string());
            }
            return;
        }
        if ended {
            if let Some(path) = self.list.get(self.idx) {
                self.p.resume.remove(&path.to_string_lossy().to_string());
            }
            if self.p.autonext && !self.loop_one && self.idx + 1 < self.list.len() {
                if let Some(path) = self.list.get(self.idx) {
                    self.p.resume.remove(&path.to_string_lossy().to_string());
                }
                let n = self.idx + 1;
                self.loaded = false;
                self.play_index(n);
            } else if let Some(m) = &self.mpv {
                m.set_flag("pause", true);
            }
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (mods, pressed): (egui::Modifiers, Vec<Key>) = ctx.input(|i| {
            (i.modifiers, i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect())
        });
        for k in pressed {
            match k {
                Key::Space | Key::K => self.toggle_pause(),
                Key::ArrowLeft => self.seek_rel(if mods.ctrl { -60.0 } else if mods.shift { -1.0 } else { -5.0 }),
                Key::ArrowRight => self.seek_rel(if mods.ctrl { 60.0 } else if mods.shift { 1.0 } else { 5.0 }),
                Key::J => self.seek_rel(-10.0),
                Key::L if !mods.ctrl => self.seek_rel(10.0),
                Key::ArrowUp => self.set_volume(self.vol + 5.0),
                Key::ArrowDown => self.set_volume(self.vol - 5.0),
                Key::F | Key::Enter => {
                    let f = !self.shell.fullscreen;
                    self.fullscreen(ctx, f);
                }
                Key::Escape if self.mini.is_some() => self.exit_mini(ctx),
                Key::Escape if self.shell.fullscreen => self.fullscreen(ctx, false),
                Key::M if mods.ctrl => self.toggle_mini(ctx),
                Key::Z if !mods.ctrl => self.toggle_crop(),
                Key::Num0 if mods.ctrl => {
                    self.set_zoom(0.0, (0.0, 0.0));
                    self.toast(format!("{} 100%", t!("ซูม")));
                }
                Key::M => {
                    if let Some(m) = &self.mpv {
                        m.set_flag("mute", !self.muted);
                    }
                    self.toast(if self.muted { t!("เปิดเสียง") } else { t!("ปิดเสียง") });
                }
                Key::N | Key::PageDown => self.next(1),
                Key::P | Key::PageUp => self.next(-1),
                Key::Period | Key::E if !mods.ctrl => {
                    if let Some(m) = &self.mpv {
                        m.command(&["frame-step"]);
                    }
                }
                Key::Comma => {
                    if let Some(m) = &self.mpv {
                        m.command(&["frame-back-step"]);
                    }
                }
                Key::OpenBracket => self.set_speed(self.speed - 0.1),
                Key::CloseBracket => self.set_speed(self.speed + 0.1),
                Key::Equals | Key::Backspace => self.set_speed(1.0),
                Key::S if !mods.ctrl => self.screenshot(),
                Key::B => self.cycle("audio"),
                Key::V => self.cycle("sub"),
                Key::O if mods.ctrl => self.open_dialog(),
                Key::L if mods.ctrl => self.ab_loop(),
                Key::Home => self.seek_abs(0.0, true),
                Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 => {
                    let n = format!("{k:?}").trim_start_matches("Num").parse::<f64>().unwrap_or(0.0);
                    if self.dur > 0.0 {
                        self.seek_abs(self.dur * n / 10.0, false);
                    }
                }
                Key::Tab => self.p.side = !self.p.side,
                Key::T if !mods.ctrl => {
                    self.on_top = !self.on_top;
                    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
                    self.toast(if self.on_top { t!("อยู่บนสุดเสมอ: เปิด") } else { t!("อยู่บนสุดเสมอ: ปิด") });
                }
                Key::R if mods.ctrl => self.toggle_loop(),
                Key::R if !mods.ctrl => {
                    self.rotate = (self.rotate + 90) % 360;
                    if let Some(m) = &self.mpv {
                        m.set("video-rotate", &self.rotate.to_string());
                    }
                    self.toast(format!("{} {}°", t!("หมุนภาพ"), self.rotate));
                }
                Key::E if mods.ctrl => self.open_in_studio(),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------ drawing
    fn seekbar(&mut self, ui: &mut Ui, rect: Rect) {
        let resp = ui.interact(rect, ui.scope_id().with("seek"), Sense::click_and_drag());
        let dur = self.dur.max(0.0001);
        let x_to_t = |x: f32| (((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64) * dur;
        if resp.dragged() || resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                let t = x_to_t(p.x);
                self.drag_seek = Some(t);
                self.seek_abs(t, false);
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.seek_abs(x_to_t(p.x), true);
            }
            self.drag_seek = None;
        }
        let shown = self.drag_seek.unwrap_or(self.pos);
        let f = (shown / dur) as f32;
        let hov = resp.hovered() || resp.dragged();
        let h = if hov { 8.0 } else { 6.0 };
        let bar = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), h));
        meter(ui.painter(), bar, if self.dur > 0.0 { f } else { 0.0 });
        // A-B markers and chapters
        let xt = |t: f64| rect.left() + rect.width() * (t / dur) as f32;
        for c in &self.chapters {
            ui.painter().line_segment([Pos2::new(xt(*c), bar.top() - 2.0), Pos2::new(xt(*c), bar.bottom() + 2.0)], Stroke::new(1.5, rgba(255, 255, 255, 0.85)));
        }
        if let (Some(a), b) = self.ab {
            let x1 = xt(a);
            let x2 = b.map(xt).unwrap_or(x1 + 2.0);
            ui.painter().rect_filled(Rect::from_min_max(Pos2::new(x1, bar.top() - 3.0), Pos2::new(x2, bar.bottom() + 3.0)), CornerRadius::same(3), rgba(127, 227, 208, 0.55));
        }
        if self.dur > 0.0 {
            let kx = xt(shown);
            let r = if hov { 8.0 } else { 6.0 };
            ui.painter().circle(Pos2::new(kx, bar.center().y), r, Color32::WHITE, Stroke::new(2.0, GRAD[1]));
        }
        // test hook PRISM_SEEKHOVER=<0..1>: behave as if the mouse were over the seek bar there
        let fake = std::env::var("PRISM_SEEKHOVER").ok().and_then(|v| v.parse::<f32>().ok()).map(|f| Pos2::new(rect.left() + rect.width() * f, rect.center().y));
        if let Some(hp) = resp.hover_pos().or_else(|| resp.dragged().then(|| resp.interact_pointer_pos()).flatten()).or(fake) {
            if self.dur > 0.0 {
                let t = x_to_t(hp.x);
                let s = fmt_time(t, false);
                let g = ui.painter().layout_no_wrap(s, bold(12.0), ink());
                let br = Rect::from_center_size(Pos2::new(hp.x.clamp(rect.left() + 30.0, rect.right() - 30.0), rect.top() - 16.0), g.size() + Vec2::new(16.0, 8.0));
                // preview frame above the time (made in the background; the nearest ready one shows meanwhile)
                if let Some(tex) = self.seek_thumb(t) {
                    let sz = tex.size_vec2();
                    let w = 184.0f32;
                    let h = (w * sz.y / sz.x.max(1.0)).min(240.0);
                    let w = h * sz.x / sz.y.max(1.0);
                    let tr = Rect::from_center_size(Pos2::new(hp.x.clamp(rect.left() + w / 2.0 + 6.0, rect.right() - w / 2.0 - 6.0), br.top() - 8.0 - h / 2.0), Vec2::new(w, h));
                    let p = ui.painter();
                    p.add(shadow().as_shape(tr.expand(4.0), CornerRadius::same(14)));
                    glass_strong_paint(p, tr.expand(4.0), 14);
                    p.add(egui::epaint::RectShape::filled(tr, CornerRadius::same(10), Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
                }
                glass_strong_paint(ui.painter(), br, 10);
                ui.painter().galley(br.center() - g.size() / 2.0, g, ink());
            }
        }
    }

    /// Seek-bar preview for time `t`: asks the worker for that slot (first), and on the first hover queues the
    /// whole clip in coarse-to-fine order so the bar fills in while the mouse is elsewhere.
    fn seek_thumb(&mut self, t: f64) -> Option<egui::TextureHandle> {
        if self.dur < 2.0 || self.video_dims().is_none() {
            return None;
        }
        let path = self.list.get(self.idx)?.clone();
        let step = (self.dur / 200.0).max(1.0);
        let n = ((self.dur / step).ceil() as u32).max(1);
        let slot = ((t / step).round() as u32).min(n - 1);
        let w = 240u32;
        let at = |s: u32| ((s as f64) * step).min((self.dur - 0.5).max(0.0));
        if !self.seek_tex.contains_key(&slot) && self.seek_asked.insert(slot) {
            self.thumbs.push(thumbs::Job { tag: thumbs::Tag::Seek(slot), path: path.clone(), t: at(slot), w, jpeg: None }, true);
        }
        if !self.seek_filled {
            self.seek_filled = true;
            let mut stride = n.next_power_of_two();
            let mut seen = std::collections::HashSet::new();
            while stride >= 1 {
                let mut i = 0;
                while i < n {
                    if seen.insert(i) && i != slot {
                        self.thumbs.push(thumbs::Job { tag: thumbs::Tag::Seek(i), path: path.clone(), t: at(i), w, jpeg: None }, false);
                    }
                    i += stride;
                }
                stride /= 2;
            }
        }
        (0..=12u32).find_map(|d| self.seek_tex.get(&slot.saturating_sub(d)).or_else(|| self.seek_tex.get(&(slot + d))).cloned())
    }

    /// Finished pictures from the worker → textures / media-panel cover.
    fn take_thumbs(&mut self, ctx: &egui::Context) {
        for d in self.thumbs.take() {
            plog(format!("thumb {:?} {}x{}", d.tag, d.size[0], d.size[1]));
            match d.tag {
                thumbs::Tag::Seek(slot) => {
                    if d.gen == self.thumbs.gen() && !d.rgba.is_empty() && !self.seek_tex.contains_key(&slot) {
                        let img = egui::ColorImage::from_rgba_unmultiplied(d.size, &d.rgba);
                        self.seek_tex.insert(slot, ctx.load_texture(format!("seek-{slot}"), img, egui::TextureOptions::LINEAR));
                    }
                }
                thumbs::Tag::Home(key) => {
                    let t = (!d.rgba.is_empty()).then(|| ctx.load_texture(format!("home-{key}"), egui::ColorImage::from_rgba_unmultiplied(d.size, &d.rgba), egui::TextureOptions::LINEAR));
                    self.home_tex.insert(key, t);
                }
                thumbs::Tag::Cover => {
                    if let (Some(j), Some(w)) = (&d.jpeg, &mut self.win) {
                        w.set_cover(j);
                    }
                }
            }
        }
    }

    /// Start-screen cards: the recent files that still exist, with where they were left.
    fn build_home(&mut self) {
        let mut v = vec![];
        for r in &self.p.recent {
            if v.len() >= 8 {
                break;
            }
            let p = PathBuf::from(r);
            if !p.is_file() {
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            v.push(HomeItem { key: r.clone(), name, pos: self.p.resume.get(r).copied(), len: self.p.lens.get(r).copied(), path: p });
        }
        for it in &v {
            if !self.home_tex.contains_key(&it.key) && self.home_asked.insert(it.key.clone()) {
                let t = it.pos.or_else(|| it.len.map(|l| (l * 0.1).min(60.0))).unwrap_or(3.0);
                self.thumbs.push(thumbs::Job { tag: thumbs::Tag::Home(it.key.clone()), path: it.path.clone(), t, w: 360, jpeg: None }, false);
            }
        }
        self.home = Some(v);
    }

    fn controls(&mut self, ui: &mut Ui, rect: Rect, ctx: &egui::Context) {
        let seek = Rect::from_min_max(Pos2::new(rect.left() + 78.0, rect.top() + 10.0), Pos2::new(rect.right() - 78.0, rect.top() + 30.0));
        ui.painter().text(Pos2::new(rect.left() + 18.0, seek.center().y), Align2::LEFT_CENTER, fmt_time(self.drag_seek.unwrap_or(self.pos), false), bold(12.5), ink());
        ui.painter().text(Pos2::new(rect.right() - 18.0, seek.center().y), Align2::RIGHT_CENTER, fmt_time(self.dur, false), font(12.5), ink3());
        self.seekbar(ui, seek);
        let row = Rect::from_min_max(Pos2::new(rect.left() + 12.0, rect.top() + 36.0), Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0));
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
        let ui = &mut right;
        ui.spacing_mut().item_spacing.x = 2.0;
        if pill_sized(ui, Some("cut"), t!("แก้ไขคลิป"), Kind::Primary, 34.0).on_hover_text(t!("เปิดคลิปนี้ใน Prism Studio เพื่อตัดต่อ")).clicked() {
            self.open_in_studio();
        }
        ui.add_space(8.0);
        let fs = self.shell.fullscreen;
        if icon_btn(ui, if fs { "unfit" } else { "fit" }, if fs { t!("ออกจากเต็มจอ (F · Esc)") } else { t!("เต็มจอ (F)") }, false).clicked() {
            self.fullscreen(ctx, !fs);
        }
        if icon_btn(ui, "pip", t!("มินิเพลเยอร์ลอยมุมจอ (Ctrl+M)"), false).clicked() {
            self.toggle_mini(ctx);
        }
        if icon_btn(ui, "list", t!("แผงเครื่องมือ (Tab)"), self.p.side).clicked() {
            self.p.side = !self.p.side;
        }
        if icon_btn(ui, "camera", t!("ถ่ายภาพหน้าจอ (S)"), false).clicked() {
            self.screenshot();
        }
        if icon_btn(ui, "abloop", t!("วนซ้ำ A–B (Ctrl+L)"), self.ab.0.is_some()).clicked() {
            self.ab_loop();
        }
        if icon_btn(ui, "sub", t!("สลับคำบรรยาย (V)"), false).clicked() {
            self.cycle("sub");
        }
        if icon_btn(ui, "audio", t!("สลับแทร็กเสียง (B)"), false).clicked() {
            self.cycle("audio");
        }
        // sleep timer: click = next choice, right-click = off
        let sl = self.sleep_label();
        if let Some(l) = &sl {
            ui.label(egui::RichText::new(l).monospace().size(11.5).color(ACCENT));
        }
        let r = icon_btn(ui, "clock", t!("ตั้งเวลาปิด — คลิกเพื่อเปลี่ยน · คลิกขวาเพื่อปิด"), sl.is_some());
        if r.clicked() {
            self.cycle_sleep(1);
        } else if r.secondary_clicked() {
            self.cycle_sleep(-1);
        }
        ui.add_space(4.0);
        // speed chip
        let sp = format!("{:.2}×", self.speed);
        let r = chip(ui, &sp, (self.speed - 1.0).abs() > 0.001).on_hover_text(t!("ความเร็ว — คลิกเพิ่ม / คลิกขวาลด / ดับเบิลคลิกรีเซ็ต"));
        if r.double_clicked() {
            self.set_speed(1.0);
        } else if r.clicked() {
            let s = next_speed(self.speed, 1);
            self.set_speed(s);
        } else if r.secondary_clicked() {
            let s = next_speed(self.speed, -1);
            self.set_speed(s);
        }
        ui.add_space(6.0);
        // volume
        let mut v = self.vol as f32;
        ui.spacing_mut().slider_width = if rect.width() < 980.0 { 56.0 } else { 96.0 };
        let s = ui.add(egui::Slider::new(&mut v, 0.0..=200.0).show_value(false));
        if s.changed() {
            self.vol = v as f64;
            if let Some(m) = &self.mpv {
                m.set_f64("volume", self.vol);
            }
        }
        if icon_btn(ui, if self.muted || self.vol < 0.5 { "mute" } else { "vol" }, t!("ปิด/เปิดเสียง (M)"), false).clicked() {
            if let Some(m) = &self.mpv {
                m.set_flag("mute", !self.muted);
            }
        }
        ui.label(egui::RichText::new(format!("{:.0}%", self.vol)).monospace().size(11.5).color(ink3()));
        }
        let lrow = Rect::from_min_max(row.min, Pos2::new((right.min_rect().left() - 10.0).max(row.left() + 40.0), row.bottom()));
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(lrow).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.set_clip_rect(lrow.intersect(ui.clip_rect()));
        {
            let ui = &mut left;
            ui.spacing_mut().item_spacing.x = 2.0;
            let (pi, pt) = if self.eof && self.paused { ("refresh", t!("เล่นอีกครั้ง (Space)")) } else if self.paused || !self.loaded { ("play", t!("เล่น / หยุดชั่วคราว (Space)")) } else { ("pause", t!("เล่น / หยุดชั่วคราว (Space)")) };
            if icon_btn_sized(ui, pi, pt, true, 38.0).clicked() {
                self.toggle_pause();
            }
            ui.add_space(4.0);
            let lt = if self.loop_one { t!("เล่นวนคลิปนี้: เปิด — คลิกเพื่อปิด (Ctrl+R)") } else { t!("เล่นวนคลิปนี้ (Ctrl+R)") };
            if icon_btn(ui, "repeat1", lt, self.loop_one).clicked() {
                self.toggle_loop();
            }
            if icon_btn(ui, "stop", t!("หยุด"), false).clicked() {
                if let Some(m) = &self.mpv {
                    m.set_flag("pause", true);
                    m.command(&["seek", "0", "absolute"]);
                }
            }
            if icon_btn(ui, "prev", t!("ไฟล์ก่อนหน้า (P)"), false).clicked() {
                self.next(-1);
            }
            if icon_btn(ui, "next", t!("ไฟล์ถัดไป (N)"), false).clicked() {
                self.next(1);
            }
            if icon_btn(ui, "back", t!("ย้อน 10 วินาที (J)"), false).clicked() {
                self.seek_rel(-10.0);
            }
            if icon_btn(ui, "fwd", t!("ข้าม 10 วินาที (L)"), false).clicked() {
                self.seek_rel(10.0);
            }
            if icon_btn(ui, "frame", t!("ทีละเฟรม (. / ,)"), false).clicked() {
                if let Some(m) = &self.mpv {
                    m.command(&["frame-step"]);
                }
            }
            ui.add_space(8.0);
            let w = ui.available_width();
            if w > 40.0 {
                let g = one_line(ui, &self.title, bold(13.0), ink2(), w);
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, ink2());
            }
        }
    }

    fn side_panel(&mut self, ui: &mut Ui, rect: Rect) {
        glass(ui.painter(), rect, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(14.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        let mut tab = self.p.tab.min(2);
        tabs(ui, &mut tab, &[t!("รายการเล่น"), t!("ปรับภาพ/เสียง"), t!("ข้อมูลไฟล์")]);
        self.p.tab = tab;
        ui.add_space(8.0);
        egui::ScrollArea::vertical().id_salt("side-scroll").auto_shrink([false, false]).show(ui, |ui| match tab {
            0 => self.tab_playlist(ui),
            1 => self.tab_adjust(ui),
            _ => self.tab_info(ui),
        });
    }

    fn tab_playlist(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if pill(ui, Some("plus"), t!("เพิ่มไฟล์"), Kind::Secondary).clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter(t!("ไฟล์สื่อ"), MEDIA_EXT).pick_files() {
                    let was_empty = self.list.is_empty();
                    self.list.extend(f);
                    if was_empty {
                        self.play_index(0);
                    }
                }
            }
            if pill(ui, Some("trash"), t!("ล้าง"), Kind::Ghost).clicked() && !self.list.is_empty() {
                let cur = self.list.get(self.idx).cloned();
                self.list = cur.into_iter().collect();
                self.idx = 0;
            }
        });
        let mut f = self.p.folder;
        if check(ui, &mut f, t!("ใส่ไฟล์อื่นในโฟลเดอร์เดียวกันลงรายการ")).changed() {
            self.p.folder = f;
        }
        let mut an = self.p.autonext;
        if check(ui, &mut an, t!("เล่นจบแล้วเล่นไฟล์ถัดไปต่อ")).changed() {
            self.p.autonext = an;
            settings::save("player.json", &self.p);
        }
        let mut lo = self.loop_one;
        if check(ui, &mut lo, t!("เล่นวนคลิปนี้ (Ctrl+R)")).changed() {
            self.toggle_loop();
        }
        if self.loaded {
            self.intro_box(ui);
        }
        ui.add_space(6.0);
        let mut play = None;
        let mut remove = None;
        for (i, p) in self.list.iter().enumerate() {
            let on = i == self.idx;
            let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
            if on {
                ui.painter().rect_filled(r, CornerRadius::same(12), rgba(142, 162, 255, 0.28));
            } else if resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(12), hover_fill());
            }
            icons::paint(ui, Rect::from_center_size(Pos2::new(r.left() + 16.0, r.center().y), Vec2::splat(16.0)), if on { "play" } else { "film" }, 14.0, if on { ACCENT } else { ink3() });
            let g = ui.painter().layout_no_wrap(ellipsize(&name, 40), if on { bold(12.5) } else { font(12.5) }, ink());
            ui.painter().galley(Pos2::new(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, ink());
            if resp.double_clicked() || (resp.clicked() && !on) {
                play = Some(i);
            }
            if resp.secondary_clicked() {
                remove = Some(i);
            }
            resp.on_hover_text(p.to_string_lossy().to_string());
        }
        if let Some(i) = play {
            self.play_index(i);
        }
        if let Some(i) = remove {
            if i != self.idx {
                self.list.remove(i);
                if i < self.idx {
                    self.idx -= 1;
                }
            }
        }
        if self.list.is_empty() {
            caption(ui, t!("ยังไม่มีไฟล์ในรายการ — ลากไฟล์มาวางหรือกดเพิ่มไฟล์"));
        } else {
            caption(ui, t!("คลิกขวาที่รายการเพื่อเอาออก"));
        }
        if !self.p.recent.is_empty() {
            ui.add_space(12.0);
            heading(ui, "clock", t!("เปิดล่าสุด"));
            let mut open = None;
            for r in self.p.recent.iter().take(10) {
                let name = Path::new(r).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                if ui.add(egui::Button::new(egui::RichText::new(ellipsize(&name, 44)).size(12.5)).frame(false)).on_hover_text(r).clicked() {
                    open = Some(PathBuf::from(r));
                }
            }
            if let Some(p) = open {
                self.open_many(vec![p]);
            }
        }
    }

    /// Intro / credits of this folder (a series): set once while watching, every episode follows.
    fn intro_box(&mut self, ui: &mut Ui) {
        ui.add_space(10.0);
        heading(ui, "skip", t!("ข้ามอินโทร / เครดิต (ทุกไฟล์ในโฟลเดอร์นี้)"));
        let pos = self.pos;
        let dur = self.dur;
        let f = self.folder_mem().cloned().unwrap_or_default();
        let intro_txt = match f.intro {
            Some((a, b)) => format!("{} {} – {}", t!("อินโทร"), fmt_time(a, false), fmt_time(b, false)),
            None => t!("ยังไม่ได้ตั้งอินโทร").to_string(),
        };
        caption(ui, intro_txt);
        let mut set_a = false;
        let mut set_b = false;
        let mut clr = false;
        ui.horizontal_wrapped(|ui| {
            set_a = pill(ui, None, t!("เริ่มอินโทร = ตอนนี้"), Kind::Secondary).clicked();
            set_b = pill(ui, None, t!("จบอินโทร = ตอนนี้"), Kind::Secondary).clicked();
            if f.intro.is_some() {
                clr = pill(ui, Some("x"), "", Kind::Ghost).on_hover_text(t!("ลบ")).clicked();
            }
        });
        let credits_txt = match f.credits {
            Some(c) => t!("เครดิตท้าย: {} สุดท้าย → ไปตอนถัดไป", fmt_time(c, false)),
            None => t!("ยังไม่ได้ตั้งเครดิตท้าย").to_string(),
        };
        caption(ui, credits_txt);
        let mut set_c = false;
        let mut clr_c = false;
        ui.horizontal(|ui| {
            set_c = pill(ui, None, t!("เครดิตเริ่ม = ตอนนี้"), Kind::Secondary).clicked();
            if f.credits.is_some() {
                clr_c = pill(ui, Some("x"), "", Kind::Ghost).on_hover_text(t!("ลบ")).clicked();
            }
        });
        let mut auto = f.auto_skip;
        let auto_changed = check(ui, &mut auto, t!("ข้ามให้เองอัตโนมัติ")).changed();
        if !(set_a || set_b || clr || set_c || clr_c || auto_changed) {
            return;
        }
        let Some(fm) = self.folder_mem_mut() else { return };
        if set_a {
            let b = fm.intro.map(|(_, b)| b).filter(|b| *b > pos + 1.0).unwrap_or((pos + 90.0).min(dur));
            fm.intro = Some((pos, b));
        }
        if set_b {
            let a = fm.intro.map(|(a, _)| a).filter(|a| *a < pos - 1.0).unwrap_or(0.0);
            fm.intro = Some((a, pos));
        }
        if clr {
            fm.intro = None;
        }
        if set_c && dur > 0.0 {
            fm.credits = Some((dur - pos).max(1.0));
        }
        if clr_c {
            fm.credits = None;
        }
        if auto_changed {
            fm.auto_skip = auto;
        }
        self.intro_done = true; // don't jump right now while setting it up
        settings::save("player.json", &self.p);
    }

    fn tab_adjust(&mut self, ui: &mut Ui) {
        heading(ui, "drop", t!("ปรับภาพ"));
        let mut a = self.adj;
        slider_row(ui, t!("ความสว่าง"), &mut a.bright, -100.0..=100.0, "", 0);
        slider_row(ui, t!("คอนทราสต์"), &mut a.contrast, -100.0..=100.0, "", 0);
        slider_row(ui, t!("ความอิ่มสี"), &mut a.sat, -100.0..=100.0, "", 0);
        slider_row(ui, t!("แกมมา"), &mut a.gamma, -100.0..=100.0, "", 0);
        slider_row(ui, t!("โทนสี"), &mut a.hue, -100.0..=100.0, "", 0);
        if a != self.adj {
            self.adj = a;
            self.apply_adjust();
        }
        ui.horizontal(|ui| {
            if pill(ui, Some("refresh"), t!("รีเซ็ตภาพ"), Kind::Ghost).clicked() {
                self.adj = Adjust::default();
                self.apply_adjust();
            }
        });
        ui.add_space(8.0);
        heading(ui, "fit", t!("สัดส่วน / หมุน / ซูม"));
        ui.horizontal_wrapped(|ui| {
            for (i, (label, v)) in ASPECTS.iter().enumerate() {
                let l = if i == 0 { t!("อัตโนมัติ") } else { label };
                if chip(ui, l, self.aspect == i).clicked() {
                    self.aspect = i;
                    if let Some(m) = &self.mpv {
                        m.set("video-aspect-override", v);
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            for r in [0i64, 90, 180, 270] {
                if chip(ui, &format!("{r}°"), self.rotate == r).clicked() {
                    self.rotate = r;
                    if let Some(m) = &self.mpv {
                        m.set("video-rotate", &r.to_string());
                    }
                }
            }
        });
        let mut z = self.zoom;
        if slider_row(ui, t!("ซูม"), &mut z, -1.0..=3.0, "", 2) {
            let pan = self.pan;
            self.set_zoom(z, pan);
        }
        caption(ui, t!("Ctrl + ล้อเมาส์บนภาพ = ซูมตรงจุดที่ชี้ · ลากเพื่อเลื่อนดู · Ctrl+0 = 100%"));
        let mut cr = self.crop;
        if check(ui, &mut cr, t!("เต็มพื้นที่แบบตัดขอบ ไม่มีแถบดำ (Z)")).changed() {
            self.toggle_crop();
        }
        ui.add_space(8.0);
        heading(ui, "sparkle", t!("คุณภาพภาพ"));
        ui.horizontal(|ui| {
            for (q, l) in [(1u8, t!("ประหยัด")), (0, t!("สมดุล")), (2, t!("สูงสุด"))] {
                if chip(ui, l, self.p.quality == q).clicked() && self.p.quality != q {
                    self.p.quality = q;
                    self.apply_quality();
                    settings::save("player.json", &self.p);
                }
            }
        });
        caption(ui, match self.p.quality {
            1 => t!("ใช้การ์ดจอน้อยที่สุด — เหมาะกับโน้ตบุ๊กตอนใช้แบต"),
            2 => t!("ขยายภาพคมที่สุด + ลบแถบสีเป็นขั้น — ใช้การ์ดจอมากขึ้น เหมาะกับจอใหญ่"),
            _ => t!("คมและลื่น ใช้การ์ดจอพอดี ๆ (ค่าเริ่มต้น)"),
        });
        ui.add_space(8.0);
        heading(ui, "fit", t!("หน้าตา"));
        ui.horizontal(|ui| {
            row_label(ui, t!("เต็มจอแบบ"));
            if chip(ui, t!("ภาพเต็มจอ"), !self.p.fs_frame).clicked() {
                self.p.fs_frame = false;
                settings::save("player.json", &self.p);
            }
            if chip(ui, t!("มีกรอบแสง"), self.p.fs_frame).clicked() {
                self.p.fs_frame = true;
                settings::save("player.json", &self.p);
            }
        });
        let mut amb = !self.p.no_ambient;
        if check(ui, &mut amb, t!("แสงรอบวิดีโอ (หน้าต่างปกติ)")).changed() {
            self.p.no_ambient = !amb;
            settings::save("player.json", &self.p);
        }
        if classic() {
            caption(ui, t!("กรอบแสงและแสงรอบวิดีโอใช้ได้ในสไตล์ Glass"));
        }
        let mut d = self.deint;
        if check(ui, &mut d, t!("ลบเส้นสาน (deinterlace)")).changed() {
            self.deint = d;
            if let Some(m) = &self.mpv {
                m.set("deinterlace", if d { "yes" } else { "no" });
            }
        }
        let mut hw = self.p.hwdec;
        if check(ui, &mut hw, t!("ถอดรหัสด้วย GPU (เร็วและประหยัดไฟ)")).changed() {
            self.p.hwdec = hw;
            if let Some(m) = &self.mpv {
                m.set("hwdec", if hw { "auto-safe" } else { "no" });
            }
        }
        let mut top = self.on_top;
        if check(ui, &mut top, t!("อยู่บนสุดเสมอ")).changed() {
            self.on_top = top;
            ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(if top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
        }
        ui.add_space(8.0);
        heading(ui, "audio", t!("เสียง"));
        ui.horizontal_wrapped(|ui| {
            for (name, g) in EQ_PRESETS {
                if chip(ui, prism_shell::i18n::tr(name), self.p.eq == g).clicked() {
                    self.p.eq = g;
                    self.apply_af();
                    settings::save("player.json", &self.p);
                }
            }
        });
        let mut eq = self.p.eq;
        for (i, b) in EQ_BANDS.iter().enumerate() {
            slider_row(ui, prism_shell::i18n::tr(b), &mut eq[i], -12.0..=12.0, " dB", 0);
        }
        if eq != self.p.eq {
            self.p.eq = eq;
            self.af_due = Some(Instant::now()); // applied once the slider rests (a filter change re-opens the sound)
        }
        let mut ni = self.p.night;
        if check(ui, &mut ni, t!("โหมดกลางคืน — เบาเสียงดัง ยกเสียงพูด")).changed() {
            self.p.night = ni;
            self.apply_af();
            settings::save("player.json", &self.p);
        }
        let mut n = self.p.norm;
        if check(ui, &mut n, t!("ปรับระดับเสียงให้สม่ำเสมอ")).changed() {
            self.p.norm = n;
            self.apply_af();
            settings::save("player.json", &self.p);
        }
        let mut ad = self.audio_delay;
        if slider_row(ui, t!("หน่วงเสียง"), &mut ad, -5.0..=5.0, " s", 2) {
            self.audio_delay = ad;
            if let Some(m) = &self.mpv {
                m.set_f64("audio-delay", ad as f64);
            }
        }
        self.track_picker(ui, "audio", t!("แทร็กเสียง"));
        ui.add_space(8.0);
        heading(ui, "sub", t!("คำบรรยาย"));
        self.track_picker(ui, "sub", t!("แทร็กคำบรรยาย"));
        if pill(ui, Some("plus"), t!("โหลดไฟล์คำบรรยาย"), Kind::Secondary).clicked() {
            if let Some(f) = rfd::FileDialog::new().add_filter(t!("คำบรรยาย"), SUB_EXT).pick_file() {
                if let Some(m) = &self.mpv {
                    m.command(&["sub-add", &f.to_string_lossy(), "select"]);
                    self.tracks = m.tracks();
                }
                self.user_tracks = true;
            }
        }
        let mut sd = self.sub_delay;
        if slider_row(ui, t!("หน่วงคำบรรยาย"), &mut sd, -10.0..=10.0, " s", 1) {
            self.sub_delay = sd;
            if let Some(m) = &self.mpv {
                m.set_f64("sub-delay", sd as f64);
            }
        }
        let mut ss = self.sub_scale;
        if slider_row(ui, t!("ขนาดคำบรรยาย"), &mut ss, 0.4..=3.0, "×", 2) {
            self.sub_scale = ss;
            if let Some(m) = &self.mpv {
                m.set_f64("sub-scale", ss as f64);
            }
        }
    }

    fn track_picker(&mut self, ui: &mut Ui, kind: &str, label: &str) {
        let list: Vec<_> = self.tracks.iter().filter(|t| t.kind == kind).cloned().collect();
        let cur = list.iter().find(|t| t.selected).map(track_name).unwrap_or_else(|| t!("ปิด").to_string());
        ui.horizontal(|ui| {
            row_label(ui, label);
            egui::ComboBox::from_id_salt(("trk", kind)).width(ui.available_width() - 8.0).selected_text(ellipsize(&cur, 30)).show_ui(ui, |ui| {
                let prop = if kind == "audio" { "aid" } else { "sid" };
                if ui.selectable_label(!list.iter().any(|t| t.selected), t!("ปิด")).clicked() {
                    if let Some(m) = &self.mpv {
                        m.set(prop, "no");
                    }
                    self.user_tracks = true;
                }
                for tr in &list {
                    if ui.selectable_label(tr.selected, track_name(tr)).clicked() {
                        if let Some(m) = &self.mpv {
                            m.set(prop, &tr.id.to_string());
                        }
                        self.user_tracks = true;
                    }
                }
            });
        });
        if let Some(m) = &self.mpv {
            if ui.ctx().input(|i| i.pointer.any_released()) {
                self.tracks = m.tracks();
            }
        }
    }

    fn tab_info(&mut self, ui: &mut Ui) {
        if self.info.is_empty() {
            caption(ui, t!("ยังไม่ได้เปิดไฟล์"));
        } else {
            egui::Grid::new("info").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                for (k, v) in &self.info {
                    ui.label(egui::RichText::new(*k).color(ink3()).size(12.0));
                    ui.add(egui::Label::new(egui::RichText::new(v).size(12.5)).wrap());
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if pill(ui, Some("folder"), t!("เปิดโฟลเดอร์"), Kind::Secondary).clicked() {
                    if let Some(p) = self.list.get(self.idx) {
                        reveal(p);
                    }
                }
                if pill(ui, Some("copy"), t!("คัดลอกที่อยู่"), Kind::Ghost).clicked() {
                    if let Some(p) = self.list.get(self.idx) {
                        ui.ctx().copy_text(p.to_string_lossy().to_string());
                    }
                }
            });
        }
        ui.add_space(14.0);
        heading(ui, "pin", t!("ตั้งเป็นโปรแกรมเปิดวิดีโอ"));
        caption(ui, t!("ลงทะเบียน Prism Player ในเมนู \"เปิดด้วย\" ของ Windows แล้วเปิดหน้าตั้งค่าแอปเริ่มต้นให้เลือก Prism Player"));
        if pill(ui, Some("check"), t!("ลงทะเบียนและเลือกเป็นค่าเริ่มต้น"), Kind::Secondary).clicked() {
            match register_file_types() {
                Ok(()) => {
                    let _ = std::process::Command::new("explorer").arg("ms-settings:defaultapps?registeredAppUser=Prism%20Player").spawn();
                    self.toast(t!("ลงทะเบียนแล้ว — เลือก Prism Player ในหน้าตั้งค่าที่เปิดขึ้นมา"));
                }
                Err(e) => self.toast(e),
            }
        }
        ui.add_space(14.0);
        heading(ui, "info", t!("คีย์ลัด"));
        for (k, v) in [
            ("Space", t!("เล่น / หยุดชั่วคราว")),
            ("← →", t!("ย้อน / ข้าม 5 วินาที (Ctrl = 1 นาที)")),
            ("↑ ↓", t!("เสียง")),
            ("F · Esc", t!("เต็มจอ / ออก")),
            ("Z", t!("เห็นภาพครบ / เต็มพื้นที่แบบตัดขอบ")),
            ("Ctrl+M", t!("มินิเพลเยอร์ลอยมุมจอ")),
            (". ,", t!("ทีละเฟรม")),
            ("[ ] =", t!("ความเร็ว")),
            ("N P", t!("ไฟล์ถัดไป / ก่อนหน้า")),
            ("0–9", t!("ไปยัง 0–90%")),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([70.0, 18.0], egui::Label::new(egui::RichText::new(k).monospace().size(11.5).color(ACCENT)));
                ui.label(egui::RichText::new(v).size(12.0).color(ink2()));
            });
        }
    }

    /// End of clip (stopped on the last frame): play again · next file · edit in Studio.
    fn end_card(&mut self, ui: &mut Ui, area: Rect) {
        let next = self.list.get(self.idx + 1).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
        let w: f32 = if next.is_some() { 520.0 } else { 400.0 };
        let h = if next.is_some() { 112.0 } else { 92.0 };
        let r = Rect::from_center_size(area.center(), Vec2::new(w.min(area.width() - 24.0).max(200.0), h));
        glass_strong_paint(ui.painter(), r, 20);
        ui.painter().text(Pos2::new(r.left() + 20.0, r.top() + 22.0), Align2::LEFT_CENTER, t!("จบคลิปแล้ว"), bold(14.0), ink());
        let xr = Rect::from_center_size(Pos2::new(r.right() - 22.0, r.top() + 22.0), Vec2::splat(26.0));
        let mut xu = ui.new_child(egui::UiBuilder::new().max_rect(xr));
        if icon_btn_sized(&mut xu, "x", t!("ซ่อน (ดูภาพสุดท้าย)"), false, 26.0).clicked() {
            self.card_hidden = true;
        }
        let br = Rect::from_min_max(Pos2::new(r.left() + 16.0, r.top() + 40.0), Pos2::new(r.right() - 16.0, r.top() + 76.0));
        let mut bu = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bu.spacing_mut().item_spacing.x = 8.0;
        if pill_sized(&mut bu, Some("refresh"), t!("เล่นอีกครั้ง"), Kind::Primary, 34.0).on_hover_text("Space").clicked() {
            self.toggle_pause();
        }
        if let Some(n) = &next {
            if pill_sized(&mut bu, Some("next"), t!("ไฟล์ถัดไป"), Kind::Secondary, 34.0).on_hover_text(format!("{n}  (N)")).clicked() {
                self.next(1);
            }
        }
        if pill_sized(&mut bu, Some("cut"), t!("แก้ไขใน Prism Studio"), Kind::Secondary, 34.0).on_hover_text("Ctrl+E").clicked() {
            self.open_in_studio();
        }
        if let Some(n) = next {
            let g = one_line(ui, &format!("{} {n}", t!("ถัดไป:")), font(12.0), ink3(), r.width() - 40.0);
            ui.painter().galley(Pos2::new(r.left() + 20.0, r.top() + 84.0), g, ink3());
        }
    }

    /// The file could not be opened: say so where the picture would be, and offer a way on.
    fn bad_file_card(&mut self, ui: &mut Ui, area: Rect) {
        let name = self.bad.clone().unwrap_or_default();
        let r = Rect::from_center_size(area.center(), Vec2::new(540.0_f32.min(area.width() - 24.0).max(200.0), 128.0));
        glass_strong_paint(ui.painter(), r, 20);
        ui.painter().circle_filled(Pos2::new(r.left() + 24.0, r.top() + 24.0), 5.0, DANGER);
        ui.painter().text(Pos2::new(r.left() + 38.0, r.top() + 24.0), Align2::LEFT_CENTER, t!("เปิดไฟล์นี้ไม่ได้"), bold(14.0), ink());
        let g = one_line(ui, &name, font(12.5), ink2(), r.width() - 40.0);
        ui.painter().galley(Pos2::new(r.left() + 20.0, r.top() + 40.0), g, ink2());
        ui.painter().text(Pos2::new(r.left() + 20.0, r.top() + 68.0), Align2::LEFT_CENTER, t!("ไฟล์อาจเสียหาย ดาวน์โหลดไม่ครบ หรือเป็นชนิดที่ไม่รองรับ"), font(12.0), ink3());
        let br = Rect::from_min_max(Pos2::new(r.left() + 16.0, r.top() + 82.0), Pos2::new(r.right() - 16.0, r.bottom() - 10.0));
        let mut bu = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        bu.spacing_mut().item_spacing.x = 8.0;
        if self.idx + 1 < self.list.len() && pill_sized(&mut bu, Some("next"), t!("ไฟล์ถัดไป"), Kind::Primary, 32.0).clicked() {
            self.next(1);
        }
        if pill_sized(&mut bu, Some("folder"), t!("เปิดไฟล์อื่น"), Kind::Secondary, 32.0).clicked() {
            self.open_dialog();
        }
    }

    fn empty_state(&mut self, ui: &mut Ui, r: Rect) {
        if self.home.is_none() && self.mpv.is_some() {
            self.build_home();
        }
        let n = self.home.as_ref().map(|h| h.len()).unwrap_or(0);
        // with cards the welcome sits higher; without, in the middle as before
        let card = Vec2::new(232.0, 178.0);
        let gap = 14.0;
        let cols = (((r.width() - 48.0 + gap) / (card.x + gap)).floor() as usize).clamp(1, 4);
        let rows = if n == 0 { 0 } else { n.div_ceil(cols).min(if r.height() > 660.0 { 2 } else { 1 }) };
        let cards_h = if rows == 0 { 0.0 } else { 40.0 + rows as f32 * (card.y + gap) };
        let block_h = 250.0 + cards_h;
        let top = (r.center().y - block_h / 2.0).max(r.top() + 16.0);
        let c = Pos2::new(r.center().x, top + 50.0);
        logo(ui.painter(), c, if rows > 0 { 64.0 } else { 84.0 });
        let ty = if rows > 0 { 56.0 } else { 70.0 };
        ui.painter().text(c + Vec2::new(0.0, ty), Align2::CENTER_CENTER, t!("ลากวิดีโอหรือไฟล์เสียงมาวางที่นี่"), bold(18.0), Color32::from_rgb(0xee, 0xf1, 0xff));
        ui.painter().text(c + Vec2::new(0.0, ty + 26.0), Align2::CENTER_CENTER, t!("รองรับ MP4 · MKV · WebM · AVI · MOV · GIF · MP3 · FLAC และอีกมาก"), font(12.5), rgba(220, 225, 255, 0.7));
        let br = Rect::from_center_size(c + Vec2::new(0.0, ty + 70.0), Vec2::new(300.0, 36.0));
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        cu.add_space(18.0);
        if pill_sized(&mut cu, Some("folder"), t!("เปิดไฟล์"), Kind::Primary, 36.0).clicked() {
            self.open_dialog();
        }
        if pill_sized(&mut cu, Some("cut"), t!("เปิด Prism Studio"), Kind::Secondary, 36.0).clicked() {
            spawn_studio(&[]);
        }
        if let Some(e) = &self.err {
            ui.painter().text(c + Vec2::new(0.0, ty + 116.0), Align2::CENTER_CENTER, format!("{} {e}", t!("โหลดตัวเล่นวิดีโอไม่สำเร็จ:")), font(12.5), DANGER);
        }
        if rows == 0 {
            return;
        }
        // "continue watching" cards
        let gy = br.bottom() + 34.0;
        let shown = (rows * cols).min(n);
        let row_w = |k: usize| k as f32 * card.x + (k.saturating_sub(1)) as f32 * gap;
        let x0 = r.center().x - row_w(cols.min(n)) / 2.0;
        ui.painter().text(Pos2::new(x0, gy), Align2::LEFT_CENTER, t!("ดูต่อ · เปิดล่าสุด"), bold(13.5), rgba(230, 234, 255, 0.92));
        let mut open = None;
        let mut forget = None;
        let items = self.home.take().unwrap_or_default();
        for (i, it) in items.iter().take(shown).enumerate() {
            let (row, col) = (i / cols, i % cols);
            let cr = Rect::from_min_size(Pos2::new(x0 + col as f32 * (card.x + gap), gy + 18.0 + row as f32 * (card.y + gap)), card);
            let resp = ui.interact(cr, ui.scope_id().with(("home", i)), Sense::click());
            let p = ui.painter();
            p.rect_filled(cr, CornerRadius::same(14), if resp.hovered() { rgba(255, 255, 255, 0.13) } else { rgba(255, 255, 255, 0.06) });
            let ir = Rect::from_min_size(cr.min + Vec2::splat(6.0), Vec2::new(card.x - 12.0, (card.x - 12.0) * 9.0 / 16.0));
            p.rect_filled(ir, CornerRadius::same(10), rgba(0, 0, 0, 0.35));
            match self.home_tex.get(&it.key) {
                Some(Some(tex)) => {
                    // fill the 16:9 slot, cutting the longer side
                    let sz = tex.size_vec2();
                    let (ia, ra) = (sz.x / sz.y.max(1.0), ir.width() / ir.height());
                    let uv = if ia > ra {
                        let k = ra / ia;
                        Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0))
                    } else {
                        let k = ia / ra;
                        Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0))
                    };
                    p.add(egui::epaint::RectShape::filled(ir, CornerRadius::same(10), Color32::WHITE).with_texture(tex.id(), uv));
                }
                Some(None) => icons::paint(ui, ir, if is_ext(&it.path, &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "wma", "alac", "ape", "mka"]) { "audio" } else { "film" }, 30.0, rgba(230, 234, 255, 0.55)),
                None => {}
            }
            if let (Some(pos), Some(len)) = (it.pos, it.len) {
                let f = (pos / len.max(1.0)).clamp(0.0, 1.0) as f32;
                let bar = Rect::from_min_max(Pos2::new(ir.left() + 8.0, ir.bottom() - 9.0), Pos2::new(ir.right() - 8.0, ir.bottom() - 5.0));
                p.rect_filled(bar, CornerRadius::same(2), rgba(255, 255, 255, 0.30));
                p.rect_filled(Rect::from_min_max(bar.min, Pos2::new(bar.left() + bar.width() * f, bar.bottom())), CornerRadius::same(2), GRAD[1]);
            }
            if resp.hovered() {
                icons::paint(ui, Rect::from_center_size(ir.center(), Vec2::splat(40.0)), "play", 34.0, Color32::WHITE);
            }
            let g = one_line(ui, &it.name, bold(12.5), Color32::from_rgb(0xee, 0xf1, 0xff), card.x - 20.0);
            ui.painter().galley(Pos2::new(cr.left() + 10.0, ir.bottom() + 8.0), g, Color32::WHITE);
            let sub = match (it.pos, it.len) {
                (Some(pos), Some(len)) => t!("ดูต่อจาก {} · เหลือ {}", fmt_time(pos, false), fmt_time((len - pos).max(0.0), false)),
                (Some(pos), None) => t!("ดูต่อจาก {}", fmt_time(pos, false)),
                (None, Some(len)) => fmt_time(len, false),
                _ => String::new(),
            };
            ui.painter().text(Pos2::new(cr.left() + 10.0, ir.bottom() + 36.0), Align2::LEFT_CENTER, sub, font(11.5), rgba(220, 225, 255, 0.7));
            let resp = resp.on_hover_text(format!("{}
{}", it.path.display(), t!("คลิกขวา = เอาออกจากรายการ")));
            if resp.clicked() {
                open = Some(it.path.clone());
            }
            if resp.secondary_clicked() {
                forget = Some(it.key.clone());
            }
        }
        self.home = Some(items);
        if let Some(k) = forget {
            self.p.recent.retain(|r| *r != k);
            self.p.resume.remove(&k);
            settings::save("player.json", &self.p);
            self.home = None;
        }
        if let Some(p) = open {
            self.open_many(vec![p]);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.focus_sync {
            self.shell.sync_from_disk(&ctx);
        }
        self.focus_sync = focused;
        self.poll(&ctx);
        self.media_commands();
        self.take_thumbs(&ctx);
        self.keys(&ctx);
        self.test_shots(&ctx);
        self.test_acts(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.open_many(dropped);
        }
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            self.last_move = Instant::now();
        }
        // mouse side buttons: back / forward 10 s
        let (xb, xf) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
        if self.loaded && xb {
            self.seek_rel(-10.0);
        }
        if self.loaded && xf {
            self.seek_rel(10.0);
        }
        let full = ctx.content_rect();
        let fs = self.shell.fullscreen;
        let mini = self.mini.is_some();
        let glassy = !classic();
        if fs {
            ui.painter().rect_filled(full, CornerRadius::ZERO, Color32::BLACK);
        } else if mini {
            ui.painter().rect_filled(full, CornerRadius::ZERO, video_bg());
        } else {
            paint_bg(ui.painter(), full);
        }
        let m = 12.0;
        let tb = Rect::from_min_size(full.min + Vec2::splat(m), Vec2::new(full.width() - 2.0 * m, 52.0));
        let ctrl_h = 92.0;
        let recent_move = self.last_move.elapsed() < Duration::from_millis(2200);
        let show_ctrl = (!fs && !mini) || recent_move || self.paused;
        let side_w = 340.0;
        let side_on = self.p.side && !fs && !mini;
        let video = if fs || mini {
            full
        } else {
            Rect::from_min_max(Pos2::new(full.left() + m, tb.bottom() + 10.0), Pos2::new(full.right() - m - if side_on { side_w + 10.0 } else { 0.0 }, full.bottom() - m - ctrl_h - 10.0))
        };
        // --- where the picture goes
        // full screen "fill" (default): the picture as large as the screen allows, black where the shape differs
        // full screen "frame" (old look): the picture inside its own refracted light
        // window: with ambient light the picture floats at its own shape, its light spilling around it
        let dims = self.video_dims();
        let fs_frame = fs && self.p.fs_frame && glassy;
        let ambient = !fs && !mini && glassy && !self.p.no_ambient && dims.is_some();
        let area = if fs_frame { full.shrink(full.height() * 0.045) } else { video };
        let pic = match dims {
            Some(d) if !self.crop && (fs || mini || ambient) => fit(area, d),
            _ => area,
        };
        self.last_pic = pic;
        let vr = if (fs && !fs_frame) || mini { CornerRadius::ZERO } else { CornerRadius::same(18) };
        if !fs && !mini && !ambient {
            ui.painter().rect_filled(video, CornerRadius::same(18), video_bg());
        }
        // full-screen control bar (needed here: the glass bar refracts the same light as the picture)
        let fs_bar = Rect::from_min_max(Pos2::new(full.left() + 40.0, full.bottom() - ctrl_h - 24.0), Pos2::new(full.right() - 40.0, full.bottom() - 24.0));
        let mut glass_fx: Option<(prism_shell::eframe::glow::Texture, prism_shell::refract::Params)> = None;
        if let Some(mpv) = &self.mpv {
            if self.loaded {
                let ppp = ctx.pixels_per_point();
                let sz = [(pic.width() * ppp) as i32, (pic.height() * ppp) as i32];
                if let Some(id) = self.surf.update(frame, mpv, sz) {
                    if fs && !glassy {
                        ui.painter().rect_filled(full, CornerRadius::ZERO, if self.p.fs_frame { video_bg() } else { Color32::BLACK }); // classic: plain surround
                    } else if fs || ambient {
                        if let Some(aid) = self.surf.ambient(frame) {
                            if ambient {
                                ambient_glow(ui.painter(), pic, aid, if dark() { 0.85 } else { 0.7 });
                            } else {
                                let px = |r: Rect| [r.left() * ppp, r.top() * ppp, r.right() * ppp, r.bottom() * ppp];
                                let prm = prism_shell::refract::Params {
                                    screen_px: [full.width() * ppp, full.height() * ppp],
                                    pic: px(pic),
                                    bar: px(fs_bar),
                                    bar_r: 22.0 * ppp,
                                    dark: dark(),
                                    plain: !fs_frame,
                                };
                                let ready = match (frame.gl(), self.surf.ambient_mip()) {
                                    (Some(gl), Some(t)) if self.refract.ensure(gl) => Some(t),
                                    _ => None,
                                };
                                if fs_frame {
                                    if let Some(sh) = ready.and_then(|t| self.refract.shape(full, t, 0.0, prm)) {
                                        ui.painter().add(sh);
                                    } else {
                                        refract_backdrop(ui.painter(), full, aid);
                                    }
                                    ui.painter().add(egui::Shadow { offset: [0, 18], blur: 60, spread: 6, color: rgba(0, 0, 0, 0.55) }.as_shape(pic, vr));
                                }
                                glass_fx = ready.map(|t| (t, prm));
                            }
                        }
                    }
                    let shape = egui::epaint::RectShape::filled(pic, vr, Color32::WHITE).with_texture(id, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
                    ui.painter().add(shape);
                }
                mpv.report_swap();
            }
        }
        // click on video: toggle pause; double-click: full screen (mini player: back to the window);
        // wheel: volume; Ctrl + wheel: zoom at the mouse; drag: pan the zoomed picture (mini player: move the window)
        // (registered before the start-screen buttons so those buttons stay clickable)
        let vresp = ui.interact(video, ui.scope_id().with("video"), Sense::click_and_drag());
        if (!self.loaded && self.list.is_empty()) || self.mpv.is_none() {
            self.empty_state(ui, video);
        } else {
            if vresp.double_clicked() {
                self.toggle_pause(); // undo the single click
                if mini {
                    self.exit_mini(&ctx);
                } else {
                    self.fullscreen(&ctx, !fs);
                }
            } else if vresp.clicked() && self.loaded {
                self.toggle_pause();
            }
            if mini && vresp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            } else if self.zoom > 0.001 && vresp.dragged() {
                if let Some(d) = dims {
                    let base = if self.crop { cover(pic, d) } else { fit(pic, d) };
                    let s = 2f32.powf(self.zoom);
                    let dd = vresp.drag_delta();
                    let pan = (self.pan.0 + dd.x / (base.width() * s), self.pan.1 + dd.y / (base.height() * s));
                    self.set_zoom(self.zoom, pan);
                }
            }
            if vresp.hovered() {
                let (dy, zd, hp) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta(), i.pointer.hover_pos()));
                if (zd - 1.0).abs() > 0.001 && self.loaded && dims.is_some() {
                    if let Some(hp) = hp {
                        self.zoom_at(pic, hp, zd);
                    }
                } else if dy.abs() > 0.5 {
                    self.set_volume(self.vol + if dy > 0.0 { 5.0 } else { -5.0 });
                }
                if self.zoom > 0.001 {
                    ctx.set_cursor_icon(if vresp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                }
            }
        }
        if self.zoom > 0.001 && self.loaded {
            self.zoom_map(ui, pic.intersect(video), dims);
        }
        if self.bad.is_some() && !self.loaded {
            self.bad_file_card(ui, video);
        } else if self.loaded && self.eof && self.paused && !self.loop_one && !self.card_hidden && self.ab.0.is_none() && !mini {
            self.end_card(ui, if fs { pic.intersect(full) } else { video });
        }
        // "skip intro" / "next episode" (bottom right, above the controls)
        if let Some((label, target)) = self.skip_offer() {
            let skipped_once = target.is_some() && self.intro_done && self.folder_mem().map(|f| f.auto_skip).unwrap_or(false);
            if !skipped_once && !mini {
                let bottom = if fs { fs_bar.top() - 16.0 } else { video.bottom() - 16.0 };
                let r = Rect::from_min_max(Pos2::new(video.right() - 260.0, bottom - 40.0), Pos2::new(video.right() - if fs { 40.0 } else { 16.0 }, bottom));
                let mut su = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)));
                if pill_sized(&mut su, Some("skip"), label, Kind::Primary, 38.0).clicked() {
                    self.do_skip(target);
                }
            }
        }
        if (fs || mini) && !show_ctrl {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        // toast
        if let Some((s, at)) = &self.toast {
            if at.elapsed() < Duration::from_millis(1600) {
                let g = one_line(ui, s, bold(13.0), ink(), (video.width() - 70.0).max(80.0));
                let y = if fs && show_ctrl { full.top() + 96.0 } else { video.top() + 34.0 };
                let r = Rect::from_center_size(Pos2::new(video.center().x, y), g.size() + Vec2::new(30.0, 14.0));
                glass_strong_paint(ui.painter(), r, 18);
                ui.painter().circle_filled(Pos2::new(r.left() + 13.0, r.center().y), 4.0, OK);
                ui.painter().galley(Pos2::new(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, ink());
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }
        if !fs && !mini {
            let crumb = if self.list.len() > 1 { format!("{}  ·  {}/{}", self.title, self.idx + 1, self.list.len()) } else { self.title.clone() };
            let mut open = false;
            self.shell.titlebar(ui, tb, &crumb, |ui| {
                if pill(ui, Some("folder"), t!("เปิดไฟล์"), Kind::Secondary).on_hover_text("Ctrl+O").clicked() {
                    open = true;
                }
            });
            if open {
                self.open_dialog();
            }
            if side_on {
                let sr = Rect::from_min_max(Pos2::new(video.right() + 10.0, video.top()), Pos2::new(full.right() - m, full.bottom() - m - ctrl_h - 10.0));
                self.side_panel(ui, sr);
            }
        }
        if mini {
            if show_ctrl && ctx.input(|i| i.pointer.has_pointer()) {
                self.mini_overlay(ui, full, &ctx);
            }
            if show_ctrl && !self.paused {
                ctx.request_repaint_after(Duration::from_millis(2300));
            }
        } else if show_ctrl {
            let cr = if fs {
                fs_bar
            } else {
                Rect::from_min_max(Pos2::new(full.left() + m, full.bottom() - m - ctrl_h), Pos2::new(full.right() - m, full.bottom() - m))
            };
            if fs {
                self.fs_top(ui, full);
                let p = ui.painter();
                p.add(shadow().as_shape(cr, CornerRadius::same(22)));
                // liquid glass like Prism Rec's floating bar: the picture's light bent through the pill
                let glass = glass_fx.and_then(|(t, prm)| self.refract.shape(cr.expand(2.0), t, 1.0, prm));
                if let Some(sh) = glass {
                    p.add(sh);
                } else {
                    p.rect_filled(cr, CornerRadius::same(22), if classic() { glass_strong() } else if dark() { rgba(16, 20, 48, 0.62) } else { rgba(250, 251, 255, 0.70) });
                    p.rect_stroke(cr, CornerRadius::same(22), Stroke::new(1.0, rim()), egui::StrokeKind::Inside);
                }
            } else {
                glass(ui.painter(), cr, 22);
            }
            self.controls(ui, cr, &ctx);
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if fs && show_ctrl && !self.paused {
            ctx.request_repaint_after(Duration::from_millis(2300));
        }
        self.media_state();
        let mut save = || {};
        self.shell.keys_sheet(&ctx);
        self.shell.about(&ctx, &mut save);
        self.shell.edges(&ctx);
        if self.shell.lang_changed {
            self.shell.lang_changed = false;
            self.refresh_info();
            self.home = None;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.mini.is_some() {
                if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                    self.p.mini_rect = Some([r.left(), r.top(), r.width(), r.height()]);
                }
            }
            self.save();
            if let Some(f) = self.cover_file.take() {
                let _ = std::fs::remove_file(f);
            }
        }
    }
}

impl App {
    /// Test hook: with PRISM_SHOTDIR set, F9 saves what the window shows (egui's own screenshot → BMP).
    /// Test hook: PRISM_ACTFILE=<file> — each line is an action run once (the file is deleted after reading).
    fn test_acts(&mut self, ctx: &egui::Context) {
        let Some(f) = std::env::var_os("PRISM_ACTFILE") else { return };
        ctx.request_repaint_after(Duration::from_millis(250));
        let Ok(txt) = std::fs::read_to_string(&f) else { return };
        let _ = std::fs::remove_file(&f);
        for line in txt.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut it = line.split(':');
            let a = it.next().unwrap_or("");
            let n = |x: Option<&str>| x.and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            match a {
                "sleep" => self.cycle_sleep(1),
                "sleepoff" => self.cycle_sleep(-1),
                "mini" => self.toggle_mini(ctx),
                "crop" => self.toggle_crop(),
                "seek" => self.seek_abs(n(it.next()) as f64, true),
                "pause" => {
                    if !self.paused {
                        self.toggle_pause()
                    }
                }
                "zoom" => {
                    // zoom:<factor>:<x frac>:<y frac> of the picture
                    let (fct, x, y) = (n(it.next()), n(it.next()), n(it.next()));
                    let r = self.last_pic;
                    self.zoom_at(r, Pos2::new(r.left() + r.width() * x, r.top() + r.height() * y), fct);
                }
                "eq" => {
                    let i = n(it.next()) as usize;
                    if let Some((_, g)) = EQ_PRESETS.get(i) {
                        self.p.eq = *g;
                        self.apply_af();
                    }
                }
                "night" => {
                    self.p.night = !self.p.night;
                    self.apply_af();
                }
                "intro" => {
                    let (a, b) = (n(it.next()) as f64, n(it.next()) as f64);
                    if let Some(fm) = self.folder_mem_mut() {
                        fm.intro = Some((a, b));
                    }
                }
                "credits" => {
                    let c = n(it.next()) as f64;
                    if let Some(fm) = self.folder_mem_mut() {
                        fm.credits = Some(c);
                    }
                }
                "auto" => {
                    if let Some(fm) = self.folder_mem_mut() {
                        fm.auto_skip = !fm.auto_skip;
                    }
                }
                "fsframe" => self.p.fs_frame = !self.p.fs_frame,
                "quality" => {
                    self.p.quality = n(it.next()) as u8;
                    self.apply_quality();
                }
                "stats" => {
                    if let Some(m) = &self.mpv {
                        let g = |k: &str| m.get_str(k).unwrap_or_default();
                        plog(format!(
                            "stats drop={} delayed={} mistimed={} vsync={} fps={} sync_active={} scale={} af=[{}] zoom={} pan={:?} speed={}",
                            g("frame-drop-count"),
                            g("vo-delayed-frame-count"),
                            g("mistimed-frame-count"),
                            g("video-sync"),
                            g("display-fps"),
                            g("display-sync-active"),
                            g("scale"),
                            g("af"),
                            self.zoom,
                            self.pan,
                            self.speed
                        ));
                    }
                }
                "side" => self.p.side = !self.p.side,
                "tab" => self.p.tab = n(it.next()) as usize,
                "close" => ctx.send_viewport_cmd(ViewportCommand::Close),
                _ => plog(format!("unknown act {line}")),
            }
            plog(format!("act {line}"));
        }
    }

    fn test_shots(&mut self, ctx: &egui::Context) {
        let Some(dir) = std::env::var_os("PRISM_SHOTDIR") else { return };
        if !ctx.input(|i| i.key_pressed(Key::F9)) {
            return;
        }
        ctx.request_screenshot(move |img| {
            let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0);
            let f = PathBuf::from(&dir).join(format!("shot-{n:03}.bmp"));
            let (w, h) = (img.size[0] as u32, img.size[1] as u32);
            let mut b: Vec<u8> = Vec::with_capacity((w * h * 4 + 54) as usize);
            b.extend_from_slice(b"BM");
            b.extend_from_slice(&(54 + w * h * 4).to_le_bytes());
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&54u32.to_le_bytes());
            b.extend_from_slice(&40u32.to_le_bytes());
            b.extend_from_slice(&(w as i32).to_le_bytes());
            b.extend_from_slice(&(-(h as i32)).to_le_bytes());
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&32u16.to_le_bytes());
            b.extend_from_slice(&[0; 24]);
            for c in &img.pixels {
                b.extend_from_slice(&[c.b(), c.g(), c.r(), 255]);
            }
            let _ = std::fs::write(&f, b);
            plog(format!("shot {}", f.display()));
        });
    }

    /// Media keys, the Windows media panel and the taskbar buttons → player actions.
    fn media_commands(&mut self) {
        let cmds = self.win.as_ref().map(|w| w.commands()).unwrap_or_default();
        for c in cmds {
            plog(format!("media cmd {c:?}"));
            match c {
                winmedia::Cmd::Play if self.paused || !self.loaded => self.toggle_pause(),
                winmedia::Cmd::Pause if !self.paused => self.toggle_pause(),
                winmedia::Cmd::Toggle => self.toggle_pause(),
                winmedia::Cmd::Stop => {
                    if let Some(m) = &self.mpv {
                        m.set_flag("pause", true);
                        m.command(&["seek", "0", "absolute"]);
                    }
                }
                winmedia::Cmd::Next => self.next(1),
                winmedia::Cmd::Prev => {
                    if self.pos > 5.0 || self.idx == 0 {
                        self.seek_abs(0.0, true);
                    } else {
                        self.next(-1);
                    }
                }
                winmedia::Cmd::SeekTo(t) => self.seek_abs(t, true),
                _ => {}
            }
            if let Some(w) = &mut self.win {
                w.poke();
            }
        }
    }

    /// Tell Windows what is playing; ask for a cover frame once per file.
    fn media_state(&mut self) {
        if self.win.is_none() {
            return;
        }
        let st = winmedia::State {
            loaded: self.loaded,
            playing: self.loaded && !self.paused,
            title: self.title.clone(),
            audio_only: self.loaded && self.video_dims().is_none(),
            has_prev: self.idx > 0,
            has_next: self.idx + 1 < self.list.len(),
            dur: self.dur,
        };
        if self.loaded && !self.cover_asked && self.dur > 0.0 {
            self.cover_asked = true;
            if let Some(path) = self.list.get(self.idx).cloned() {
                if let Some(f) = self.cover_file.take() {
                    let _ = std::fs::remove_file(f);
                }
                let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                let j = std::env::temp_dir().join(format!("prism-player-cover-{n}.jpg"));
                self.cover_file = Some(j.clone());
                self.thumbs.push(thumbs::Job { tag: thumbs::Tag::Cover, path, t: (self.dur * 0.1).min(30.0), w: 320, jpeg: Some(j) }, false);
            }
        }
        let pos = self.pos;
        if let Some(w) = &mut self.win {
            w.update(&st, pos);
        }
    }

    /// Full screen, top: what is playing, which one of the list, the clock and when it will end.
    fn fs_top(&mut self, ui: &mut Ui, full: Rect) {
        let p = ui.painter();
        let h = 84.0;
        let mut mesh = egui::Mesh::default();
        let top = Color32::from_black_alpha(150);
        let bot = Color32::from_black_alpha(0);
        for (pos, c) in [(full.left_top(), top), (full.right_top(), top), (Pos2::new(full.right(), full.top() + h), bot), (Pos2::new(full.left(), full.top() + h), bot)] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color: c });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(egui::Shape::mesh(mesh));
        let (hh, mm) = winmedia::local_hm();
        let mut right = format!("{hh:02}:{mm:02}");
        if self.loaded && self.dur > 0.0 && self.speed > 0.0 {
            let left = ((self.dur - self.pos).max(0.0) / self.speed) as u32;
            let end = hh * 60 + mm + (left + 59) / 60;
            right = format!("{} · {right}", t!("จบเวลา {}", format!("{:02}:{:02}", (end / 60) % 24, end % 60)));
        }
        let rg = p.layout_no_wrap(right, bold(14.0), Color32::from_rgb(0xee, 0xf1, 0xff));
        let rx = full.right() - 40.0 - rg.size().x;
        p.galley(Pos2::new(rx, full.top() + 26.0), rg, Color32::WHITE);
        let mut title = self.title.clone();
        if self.list.len() > 1 {
            title = format!("{title}   {}/{}", self.idx + 1, self.list.len());
        }
        let g = one_line(ui, &title, bold(17.0), Color32::WHITE, (rx - full.left() - 80.0).max(60.0));
        ui.painter().galley(Pos2::new(full.left() + 40.0, full.top() + 24.0), g, Color32::WHITE);
    }

    /// Mini player: compact controls over the picture (seek bar, play, ±10 s, back to the window).
    fn mini_overlay(&mut self, ui: &mut Ui, full: Rect, ctx: &egui::Context) {
        let p = ui.painter();
        let h = 64.0;
        let mut mesh = egui::Mesh::default();
        let top = Color32::from_black_alpha(0);
        let bot = Color32::from_black_alpha(170);
        for (pos, c) in [(Pos2::new(full.left(), full.bottom() - h), top), (Pos2::new(full.right(), full.bottom() - h), top), (full.right_bottom(), bot), (full.left_bottom(), bot)] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color: c });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(egui::Shape::mesh(mesh));
        let seek = Rect::from_min_max(Pos2::new(full.left() + 12.0, full.bottom() - 46.0), Pos2::new(full.right() - 12.0, full.bottom() - 34.0));
        self.seekbar(ui, seek);
        let row = Rect::from_min_max(Pos2::new(full.left() + 6.0, full.bottom() - 32.0), Pos2::new(full.right() - 6.0, full.bottom() - 2.0));
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
        cu.spacing_mut().item_spacing.x = 2.0;
        if mini_btn(&mut cu, if self.paused { "play" } else { "pause" }, t!("เล่น / หยุดชั่วคราว (Space)")).clicked() {
            self.toggle_pause();
        }
        if mini_btn(&mut cu, "back", t!("ย้อน 10 วินาที (J)")).clicked() {
            self.seek_rel(-10.0);
        }
        if mini_btn(&mut cu, "fwd", t!("ข้าม 10 วินาที (L)")).clicked() {
            self.seek_rel(10.0);
        }
        cu.add_space(6.0);
        cu.label(egui::RichText::new(format!("{} / {}", fmt_time(self.pos, false), fmt_time(self.dur, false))).size(11.5).color(Color32::from_rgb(0xee, 0xf1, 0xff)));
        // top right: back to the normal window
        let br = Rect::from_center_size(Pos2::new(full.right() - 22.0, full.top() + 22.0), Vec2::splat(30.0));
        ui.painter().circle_filled(br.center(), 16.0, Color32::from_black_alpha(130));
        let mut bu = ui.new_child(egui::UiBuilder::new().max_rect(br));
        if mini_btn(&mut bu, "unfit", t!("กลับหน้าต่างปกติ (Esc · ดับเบิลคลิก)")).clicked() {
            self.exit_mini(ctx);
        }
    }

    /// While zoomed: where in the picture you are, and a button back to 100 %.
    fn zoom_map(&mut self, ui: &mut Ui, pic: Rect, dims: Option<(f32, f32)>) {
        let Some(d) = dims else { return };
        let w = 120.0f32;
        let h = (w * d.1 / d.0).min(120.0);
        let r = Rect::from_min_size(Pos2::new(pic.left() + 16.0, pic.top() + 16.0), Vec2::new(w, h));
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(6), Color32::from_black_alpha(140));
        p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, rgba(255, 255, 255, 0.5)), egui::StrokeKind::Inside);
        let s = 2f32.powf(self.zoom);
        let c = Pos2::new(r.center().x - self.pan.0 * r.width(), r.center().y - self.pan.1 * r.height());
        let v = Rect::from_center_size(c, r.size() / s).intersect(r);
        p.rect_filled(v, CornerRadius::same(3), rgba(255, 255, 255, 0.18));
        p.rect_stroke(v, CornerRadius::same(3), Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
        let br = Rect::from_min_size(Pos2::new(r.left(), r.bottom() + 6.0), Vec2::new(w + 40.0, 26.0));
        let mut bu = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if chip(&mut bu, &format!("{:.0}%  ×", s * 100.0), true).on_hover_text(t!("กลับ 100% (Ctrl+0)")).clicked() {
            self.set_zoom(0.0, (0.0, 0.0));
        }
    }
}

/// White icon button for controls drawn straight over the picture (mini player): readable on any frame.
fn mini_btn(ui: &mut Ui, icon: &str, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(10), rgba(255, 255, 255, 0.18));
    }
    icons::paint(ui, rect, icon, 18.0, Color32::WHITE);
    resp.on_hover_text(tip)
}

/// Light spilling out of the picture (YouTube-style "ambient" in the normal window): a tiny blurred copy of the
/// frame stretched past the picture's edges, fading to nothing. Textured mesh only — no shader, no animation.
fn ambient_glow(p: &egui::Painter, pic: Rect, tex: egui::TextureId, strength: f32) {
    let g = (pic.width().min(pic.height()) * 0.22).clamp(24.0, 90.0);
    // 4×4 grid: outer ring fades to nothing, the inner ring hugs the picture's edge
    let xs = [pic.left() - g, pic.left() - g * 0.35, pic.right() + g * 0.35, pic.right() + g];
    let ys = [pic.top() - g, pic.top() - g * 0.35, pic.bottom() + g * 0.35, pic.bottom() + g];
    let ux = |x: f32| (x - pic.left()) / pic.width();
    let uy = |y: f32| (y - pic.top()) / pic.height();
    let mut m = egui::Mesh::with_texture(tex);
    for (j, y) in ys.iter().enumerate() {
        for (i, x) in xs.iter().enumerate() {
            let inner = (1..=2).contains(&i) && (1..=2).contains(&j);
            let k = if inner { (strength * 0.6 * 255.0) as u8 } else { 0 };
            m.vertices.push(egui::epaint::Vertex { pos: Pos2::new(*x, *y), uv: Pos2::new(ux(*x), uy(*y)), color: Color32::from_rgba_premultiplied(k, k, k, k) });
        }
    }
    for j in 0..3u32 {
        for i in 0..3u32 {
            let q = j * 4 + i;
            m.add_triangle(q, q + 1, q + 5);
            m.add_triangle(q, q + 5, q + 4);
        }
    }
    p.add(egui::Shape::mesh(m));
}

fn track_name(t: &prism_shell::mpv::Track) -> String {
    let mut s = format!("#{}", t.id);
    if !t.title.is_empty() {
        s.push_str(&format!(" {}", t.title));
    }
    if !t.lang.is_empty() {
        s.push_str(&format!(" [{}]", t.lang));
    }
    if !t.codec.is_empty() {
        s.push_str(&format!(" · {}", t.codec));
    }
    s
}

fn next_speed(s: f64, dir: i32) -> f64 {
    const STEPS: [f64; 11] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
    if dir > 0 {
        STEPS.iter().copied().find(|x| *x > s + 0.001).unwrap_or(4.0)
    } else {
        STEPS.iter().rev().copied().find(|x| *x < s - 0.001).unwrap_or(0.25)
    }
}

/// Drop entries from a remembered map once it grows past `n` (any order — it only bounds the file size).
fn cap<V>(m: &mut HashMap<String, V>, n: usize) {
    if m.len() > n {
        let keys: Vec<String> = m.keys().take(m.len() - n).cloned().collect();
        for k in keys {
            m.remove(&k);
        }
    }
}

/// Test log (`PRISM_PLOG=<file>`): one line per notable event.
pub fn plog(s: impl AsRef<str>) {
    if let Some(f) = std::env::var_os("PRISM_PLOG") {
        use std::io::Write;
        if let Ok(mut h) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(h, "{}", s.as_ref());
        }
    }
}

fn folder_key(p: &Path) -> String {
    p.parent().map(|d| d.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The largest rect of shape `d` (w, h) inside `area`, centred.
fn fit(area: Rect, d: (f32, f32)) -> Rect {
    let s = (area.width() / d.0).min(area.height() / d.1);
    Rect::from_center_size(area.center(), Vec2::new(d.0 * s, d.1 * s))
}
/// The smallest rect of shape `d` that covers `area`, centred.
fn cover(area: Rect, d: (f32, f32)) -> Rect {
    let s = (area.width() / d.0).max(area.height() / d.1);
    Rect::from_center_size(area.center(), Vec2::new(d.0 * s, d.1 * s))
}

fn is_ext(p: &Path, list: &[&str]) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| list.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = vec![];
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push((1, 0, std::mem::take(&mut txt)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((0, num.parse().unwrap_or(0), String::new()));
                num.clear();
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push((0, num.parse().unwrap_or(0), String::new()));
    }
    if !txt.is_empty() {
        out.push((1, 0, txt));
    }
    out
}

fn dirs_pictures() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Pictures")).unwrap_or_else(std::env::temp_dir)
}

fn spawn_studio(args: &[std::ffi::OsString]) {
    let exe = settings::exe_dir().join("prism-studio.exe");
    let _ = std::process::Command::new(exe).args(args).spawn();
}

/// Register Prism Player under HKCU (no admin): ProgID, "Open with" entries and Default Apps capabilities.
fn register_file_types() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_s = exe.to_string_lossy().to_string();
    let reg = |args: &[&str]| -> Result<(), String> {
        let mut c = std::process::Command::new("reg");
        c.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000);
        }
        let o = c.output().map_err(|e| e.to_string())?;
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    };
    let cls = r"HKCU\Software\Classes\PrismPlayer.Media";
    reg(&["add", cls, "/ve", "/d", "Prism Player media", "/f"])?;
    reg(&["add", &format!(r"{cls}\DefaultIcon"), "/ve", "/d", &format!("\"{exe_s}\",0"), "/f"])?;
    reg(&["add", &format!(r"{cls}\shell\open\command"), "/ve", "/d", &format!("\"{exe_s}\" \"%1\""), "/f"])?;
    let app = r"HKCU\Software\Classes\Applications\prism-player.exe";
    reg(&["add", &format!(r"{app}\shell\open\command"), "/ve", "/d", &format!("\"{exe_s}\" \"%1\""), "/f"])?;
    reg(&["add", app, "/v", "FriendlyAppName", "/d", "Prism Player", "/f"])?;
    let cap = r"HKCU\Software\Prism Media\Player\Capabilities";
    reg(&["add", cap, "/v", "ApplicationName", "/d", "Prism Player", "/f"])?;
    reg(&["add", cap, "/v", "ApplicationDescription", "/d", "Light, fast media player", "/f"])?;
    for e in MEDIA_EXT {
        let dot = format!(".{e}");
        reg(&["add", &format!(r"HKCU\Software\Classes\{dot}\OpenWithProgids"), "/v", "PrismPlayer.Media", "/t", "REG_NONE", "/f"])?;
        reg(&["add", &format!(r"{app}\SupportedTypes"), "/v", &dot, "/d", "", "/f"])?;
        reg(&["add", &format!(r"{cap}\FileAssociations"), "/v", &dot, "/d", "PrismPlayer.Media", "/f"])?;
    }
    reg(&["add", r"HKCU\Software\RegisteredApplications", "/v", "Prism Player", "/d", r"Software\Prism Media\Player\Capabilities", "/f"])?;
    Ok(())
}

fn main() -> eframe::Result {
    settings::install_crash_log("Prism Player");
    let opts = native_options("Prism Player", Some(egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 }));
    eframe::run_native("Prism Player", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// Full-screen backdrop: a tiny blurred copy of the frame stretched across the screen, plus two
/// colour-shifted copies (prism dispersion) and a soft darkening — a few textured quads, no shaders.
fn refract_backdrop(p: &egui::Painter, full: Rect, tex: egui::TextureId) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let big = full.expand(full.width() * 0.06);
    p.image(tex, big, uv, Color32::from_gray(150));
    let off = full.width() * 0.018;
    p.image(tex, big.translate(Vec2::new(off, -off * 0.4)), uv, Color32::from_rgba_unmultiplied(255, 120, 170, 60));
    p.image(tex, big.translate(Vec2::new(-off, off * 0.4)), uv, Color32::from_rgba_unmultiplied(110, 170, 255, 60));
    let mut m = egui::Mesh::default();
    let top = rgba(8, 10, 30, if dark() { 0.35 } else { 0.18 });
    let bot = rgba(8, 10, 30, if dark() { 0.65 } else { 0.45 });
    for (pos, c) in [(full.left_top(), top), (full.right_top(), top), (full.right_bottom(), bot), (full.left_bottom(), bot)] {
        m.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color: c });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}
