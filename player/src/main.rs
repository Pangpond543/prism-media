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
}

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
    norm: bool,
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
            norm: false,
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
        };
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
        if !args.is_empty() {
            app.open_many(args);
        }
        app
    }

    fn save(&mut self) {
        if self.loaded {
            if let Some(path) = self.list.get(self.idx) {
                let k = path.to_string_lossy().to_string();
                if self.dur > 60.0 && self.pos > 10.0 && self.pos < self.dur - 15.0 {
                    self.p.resume.insert(k, self.pos);
                } else {
                    self.p.resume.remove(&k);
                }
            }
        }
        if self.p.resume.len() > 300 {
            let keys: Vec<String> = self.p.resume.keys().take(self.p.resume.len() - 300).cloned().collect();
            for k in keys {
                self.p.resume.remove(&k);
            }
        }
        self.p.volume = self.vol;
        settings::save("player.json", &self.p);
    }

    fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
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
        if let Some(m) = &self.mpv {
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
        self.speed = (s * 100.0).round() / 100.0;
        self.speed = self.speed.clamp(0.1, 8.0);
        if let Some(m) = &self.mpv {
            m.set_f64("speed", self.speed);
        }
        self.toast(format!("{} {:.2}×", t!("ความเร็ว"), self.speed));
    }
    fn cycle(&mut self, kind: &str) {
        let Some(m) = &self.mpv else { return };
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
        self.shell.fullscreen = on;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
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
            if let Some(t) = self.pending_resume.take() {
                m.command(&["seek", &format!("{t}"), "absolute"]);
                self.toast = Some((t!("เล่นต่อจาก {}", fmt_time(t, false)), Instant::now()));
            }
            let mt = m.get_str("media-title").unwrap_or_default();
            if !mt.is_empty() {
                self.title = mt;
            }
            ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} — Prism Player", self.title)));
            self.apply_adjust();
            self.refresh_info();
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
                Key::Escape if self.shell.fullscreen => self.fullscreen(ctx, false),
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
        if let Some(hp) = resp.hover_pos() {
            if self.dur > 0.0 {
                let t = x_to_t(hp.x);
                let s = fmt_time(t, false);
                let g = ui.painter().layout_no_wrap(s, bold(12.0), ink());
                let br = Rect::from_center_size(Pos2::new(hp.x.clamp(rect.left() + 30.0, rect.right() - 30.0), rect.top() - 16.0), g.size() + Vec2::new(16.0, 8.0));
                glass_strong_paint(ui.painter(), br, 10);
                ui.painter().galley(br.center() - g.size() / 2.0, g, ink());
            }
        }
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
        if icon_btn(ui, if fs { "unfit" } else { "fit" }, t!("เต็มจอ (F)"), false).clicked() {
            self.fullscreen(ctx, !fs);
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
        if slider_row(ui, t!("ซูม"), &mut z, -1.0..=2.0, "", 2) {
            self.zoom = z;
            if let Some(m) = &self.mpv {
                m.set_f64("video-zoom", z as f64);
            }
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
        let mut n = self.norm;
        if check(ui, &mut n, t!("ปรับระดับเสียงให้สม่ำเสมอ")).changed() {
            self.norm = n;
            if let Some(m) = &self.mpv {
                m.set("af", if n { "lavfi=[dynaudnorm=f=200:g=11]" } else { "" });
            }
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
                }
                for tr in &list {
                    if ui.selectable_label(tr.selected, track_name(tr)).clicked() {
                        if let Some(m) = &self.mpv {
                            m.set(prop, &tr.id.to_string());
                        }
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
        let c = r.center() - Vec2::new(0.0, 60.0);
        logo(ui.painter(), c, 84.0);
        ui.painter().text(c + Vec2::new(0.0, 70.0), Align2::CENTER_CENTER, t!("ลากวิดีโอหรือไฟล์เสียงมาวางที่นี่"), bold(18.0), Color32::from_rgb(0xee, 0xf1, 0xff));
        ui.painter().text(c + Vec2::new(0.0, 96.0), Align2::CENTER_CENTER, t!("รองรับ MP4 · MKV · WebM · AVI · MOV · GIF · MP3 · FLAC และอีกมาก"), font(12.5), rgba(220, 225, 255, 0.7));
        let br = Rect::from_center_size(c + Vec2::new(0.0, 140.0), Vec2::new(300.0, 36.0));
        let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
        cu.add_space(18.0);
        if pill_sized(&mut cu, Some("folder"), t!("เปิดไฟล์"), Kind::Primary, 36.0).clicked() {
            self.open_dialog();
        }
        if pill_sized(&mut cu, Some("cut"), t!("เปิด Prism Studio"), Kind::Secondary, 36.0).clicked() {
            spawn_studio(&[]);
        }
        if let Some(e) = &self.err {
            ui.painter().text(c + Vec2::new(0.0, 190.0), Align2::CENTER_CENTER, format!("{} {e}", t!("โหลดตัวเล่นวิดีโอไม่สำเร็จ:")), font(12.5), DANGER);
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
        self.keys(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.open_many(dropped);
        }
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) {
            self.last_move = Instant::now();
        }
        let full = ctx.content_rect();
        let fs = self.shell.fullscreen;
        if !fs {
            paint_bg(ui.painter(), full);
        } else {
            ui.painter().rect_filled(full, CornerRadius::ZERO, Color32::BLACK);
        }
        let m = 12.0;
        let tb = Rect::from_min_size(full.min + Vec2::splat(m), Vec2::new(full.width() - 2.0 * m, 52.0));
        let ctrl_h = 92.0;
        let show_ctrl = !fs || self.last_move.elapsed() < Duration::from_millis(2200) || self.paused;
        let side_w = 340.0;
        let side_on = self.p.side && !fs;
        let video = if fs {
            full
        } else {
            Rect::from_min_max(Pos2::new(full.left() + m, tb.bottom() + 10.0), Pos2::new(full.right() - m - if side_on { side_w + 10.0 } else { 0.0 }, full.bottom() - m - ctrl_h - 10.0))
        };
        // video
        let vr = CornerRadius::same(18);
        // in full screen the clip sits at its own aspect; the rest is its light, refracted
        let mut pic = video;
        if fs {
            if let Some(m) = &self.mpv {
                let dw = m.get_i64("video-out-params/dw").or_else(|| m.get_i64("dwidth")).unwrap_or(0) as f32;
                let dh = m.get_i64("video-out-params/dh").or_else(|| m.get_i64("dheight")).unwrap_or(0) as f32;
                // rotation (file metadata + R key, mpv sums them) turns the picture sideways: swap its shape
                let rot = m.get_i64("video-params/rotate").unwrap_or(self.rotate); // already includes the R-key rotation
                let (dw, dh) = if rot.rem_euclid(180) == 90 { (dh, dw) } else { (dw, dh) };
                if dw > 0.0 && dh > 0.0 {
                    let area = full.shrink(full.height() * 0.045);
                    let s = (area.width() / dw).min(area.height() / dh);
                    pic = Rect::from_center_size(area.center(), Vec2::new(dw * s, dh * s));
                }
            }
        } else {
            ui.painter().rect_filled(video, vr, video_bg());
        }
        // full-screen control bar (needed here: the glass bar refracts the same light as the backdrop)
        let fs_bar = Rect::from_min_max(Pos2::new(full.left() + 40.0, full.bottom() - ctrl_h - 24.0), Pos2::new(full.right() - 40.0, full.bottom() - 24.0));
        let mut glass_fx: Option<(prism_shell::eframe::glow::Texture, prism_shell::refract::Params)> = None;
        if let Some(mpv) = &self.mpv {
            if self.loaded {
                let ppp = ctx.pixels_per_point();
                let sz = [(pic.width() * ppp) as i32, (pic.height() * ppp) as i32];
                if let Some(id) = self.surf.update(frame, mpv, sz) {
                    if fs && classic() {
                        ui.painter().rect_filled(full, CornerRadius::ZERO, video_bg()); // classic: plain dark surround, no refracted light
                    } else if fs {
                        if let Some(aid) = self.surf.ambient(frame) {
                            let px = |r: Rect| [r.left() * ppp, r.top() * ppp, r.right() * ppp, r.bottom() * ppp];
                            let prm = prism_shell::refract::Params {
                                screen_px: [full.width() * ppp, full.height() * ppp],
                                pic: px(pic),
                                bar: px(fs_bar),
                                bar_r: 22.0 * ppp,
                                dark: dark(),
                            };
                            let shader = match (frame.gl(), self.surf.ambient_mip()) {
                                (Some(gl), Some(t)) if self.refract.ensure(gl) => self.refract.shape(full, t, 0.0, prm).map(|sh| (sh, t)),
                                _ => None,
                            };
                            if let Some((sh, t)) = shader {
                                ui.painter().add(sh);
                                glass_fx = Some((t, prm));
                            } else {
                                refract_backdrop(ui.painter(), full, aid);
                            }
                        }
                        ui.painter().add(egui::Shadow { offset: [0, 18], blur: 60, spread: 6, color: rgba(0, 0, 0, 0.55) }.as_shape(pic, vr));
                    }
                    let shape = egui::epaint::RectShape::filled(pic, vr, Color32::WHITE).with_texture(id, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
                    ui.painter().add(shape);
                }
                mpv.report_swap();
            }
        }
        // click on video: toggle pause; double-click: fullscreen; wheel: volume
        // (registered before the empty-state buttons so those buttons stay clickable)
        let vresp = ui.interact(video, ui.scope_id().with("video"), Sense::click());
        if (!self.loaded && self.list.is_empty()) || self.mpv.is_none() {
            self.empty_state(ui, video);
        } else {
            if vresp.double_clicked() {
                self.toggle_pause(); // undo the single click
                self.fullscreen(&ctx, !fs);
            } else if vresp.clicked() && self.loaded {
                self.toggle_pause();
            }
            if vresp.hovered() {
                let dy = ctx.input(|i| i.smooth_scroll_delta.y);
                if dy.abs() > 0.5 {
                    self.set_volume(self.vol + if dy > 0.0 { 5.0 } else { -5.0 });
                }
            }
        }
        if self.bad.is_some() && !self.loaded {
            self.bad_file_card(ui, video);
        } else if self.loaded && self.eof && self.paused && !self.loop_one && !self.card_hidden && self.ab.0.is_none() {
            self.end_card(ui, if fs { pic } else { video });
        }
        if fs && !show_ctrl {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        // toast
        if let Some((s, at)) = &self.toast {
            if at.elapsed() < Duration::from_millis(1600) {
                let g = ui.painter().layout_no_wrap(s.clone(), bold(13.0), ink());
                let r = Rect::from_center_size(Pos2::new(video.center().x, video.top() + 34.0), g.size() + Vec2::new(30.0, 14.0));
                glass_strong_paint(ui.painter(), r, 18);
                ui.painter().circle_filled(Pos2::new(r.left() + 13.0, r.center().y), 4.0, OK);
                ui.painter().galley(Pos2::new(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, ink());
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }
        if !fs {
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
        if show_ctrl {
            let cr = if fs {
                fs_bar
            } else {
                Rect::from_min_max(Pos2::new(full.left() + m, full.bottom() - m - ctrl_h), Pos2::new(full.right() - m, full.bottom() - m))
            };
            if fs {
                let p = ui.painter();
                p.add(shadow().as_shape(cr, CornerRadius::same(22)));
                // liquid glass like Prism Rec's floating bar: the video's light bent through the pill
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
        let mut save = || {};
        self.shell.keys_sheet(&ctx);
        self.shell.about(&ctx, &mut save);
        self.shell.edges(&ctx);
        if self.shell.lang_changed {
            self.shell.lang_changed = false;
            self.refresh_info();
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save();
        }
    }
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
