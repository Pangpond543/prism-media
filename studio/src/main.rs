//! Prism Studio — video & GIF editor: trim, split, crop, rotate, colour, chroma key / AI background
//! removal, text, and export to MP4 / WebM / MOV / GIF / WebP / APNG / audio.
#![windows_subsystem = "windows"]
mod adv;
mod gif;
mod inspector;
mod matte;
mod media;
mod project;
mod render;
mod timeline;

use egui::{Align2, Color32, CornerRadius, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2, ViewportCommand};
use prism_shell::eframe::{self, egui};
use prism_shell::{mpv::Mpv, settings, shell::*, t, theme::*, video::Surface, widgets::*};
use project::*;
use render::Job;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Edit,
    Gif,
    Adv,
}

pub enum Msg {
    Probed(Result<Media, (PathBuf, String)>, bool, Option<f64>),
    Thumbs(PathBuf, Vec<(usize, usize, Vec<u8>)>),
    /// clip id, colour (None = no screen colour found), picked by the eyedropper (false = auto-detect)
    KeyColor(u64, Option<[u8; 3]>, bool),
}

pub struct App {
    pub shell: Shell,
    pub mpv: Option<Mpv>,
    pub err: Option<String>,
    pub surf: Surface,
    pub proj: Project,
    pub sel: Option<usize>,
    pub undo: Vec<Vec<Clip>>,
    pub redo: Vec<Vec<Clip>>,
    pub snap: Vec<Clip>,
    pub thumbs: HashMap<PathBuf, Vec<TextureHandle>>,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub probing: usize,
    pub playhead: f64,
    pub paused: bool,
    pub built_key: Vec<String>,
    pub live_key: String,
    pub cur: Option<usize>,
    pub pending_seek: Option<(usize, f64)>,
    pub tl_zoom: f32,
    pub tl_scroll: f32,
    pub tab: usize,
    pub mode: Mode,
    pub picking: bool,
    pub crop_drag: Option<(u8, Pos2, [u32; 4])>,
    pub crop_aspect: Option<f32>,
    pub job: Arc<Mutex<Job>>,
    pub matte_job: Arc<Mutex<Job>>,
    pub matte_clip: Option<u64>,
    pub gpu: Arc<Mutex<Option<bool>>>,
    pub hw: Arc<Mutex<Option<Option<&'static str>>>>,
    pub toast: Option<(String, Instant, bool)>,
    pub gif: gif::GifStudio,
    pub adv: adv::AdvState,
    pub video_rect: Rect,
    pub drag_clip: Option<(usize, f32)>,
    pub trim_drag: Option<(usize, bool, f64, f64)>,
    pub loop_play: bool,
    pub vol: f64,
    pub proj_path: Option<PathBuf>,
    pub focus_sync: bool,
    pub shell_ctx: Option<egui::Context>,
    pub auto_done: bool,
    /// preview the key as black/white
    pub key_matte: bool,
    /// a key-colour sample is running
    pub key_busy: bool,
    /// test hook PRISM_SHOT: app start time + screenshots requested so far
    pub started: Instant,
    pub shot_sent: u32,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut shell = Shell::new(&cc.egui_ctx, "Prism Studio", "Prism Studio edits video and GIF: trim, crop, colour, background removal, text and export to any format.");
        shell.extras = " · FFmpeg · libmpv · ONNX".into();
        let ctx = cc.egui_ctx.clone();
        let opts: Vec<(&str, &str)> = vec![
            ("vo", "libmpv"),
            ("hwdec", "auto-safe"),
            ("keep-open", "yes"),
            ("idle", "yes"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("terminal", "no"),
            ("config", "no"),
            ("ytdl", "no"),
            ("background", "tiles"),
            ("background-color", "#101326"),
            ("image-display-duration", "5"),
            ("hr-seek", "yes"),
            ("hr-seek-framedrop", "no"),
            ("gapless-audio", "no"),
            ("prefetch-playlist", "yes"),
        ];
        let (mpv, err) = match Mpv::new(&opts, move || ctx.request_repaint()) {
            Ok(mut m) => match &cc.get_proc_address {
                Some(gpa) => match m.init_gl(&|n| gpa(n)) {
                    Ok(()) => {
                        m.set_flag("pause", true);
                        (Some(m), None)
                    }
                    Err(e) => (None, Some(e)),
                },
                None => (None, Some("OpenGL not available".into())),
            },
            Err(e) => (None, Some(e)),
        };
        let (tx, rx) = channel();
        let mut proj = Project::default();
        let saved: ExportOpt = settings::load("studio-export.json");
        if saved != ExportOpt::default() && saved.gif.colors > 0 {
            proj.export = saved;
        }
        let hw: Arc<Mutex<Option<Option<&'static str>>>> = Default::default();
        {
            let hw = hw.clone();
            std::thread::spawn(move || {
                let r = render::detect_hw();
                *hw.lock().unwrap() = Some(r);
            });
        }
        let mut app = Self {
            shell,
            mpv,
            err,
            surf: Surface::default(),
            proj,
            sel: None,
            undo: vec![],
            redo: vec![],
            snap: vec![],
            thumbs: HashMap::new(),
            tx,
            rx,
            probing: 0,
            playhead: 0.0,
            paused: true,
            built_key: vec![],
            live_key: String::new(),
            cur: None,
            pending_seek: None,
            tl_zoom: 60.0,
            tl_scroll: 0.0,
            tab: 0,
            mode: Mode::Edit,
            picking: false,
            crop_drag: None,
            crop_aspect: None,
            job: Default::default(),
            matte_job: Default::default(),
            matte_clip: None,
            gpu: Default::default(),
            hw,
            toast: None,
            gif: gif::GifStudio::default(),
            adv: adv::AdvState::default(),
            video_rect: Rect::NOTHING,
            drag_clip: None,
            trim_drag: None,
            loop_play: false,
            vol: 100.0,
            proj_path: None,
            focus_sync: false,
            shell_ctx: Some(cc.egui_ctx.clone()),
            auto_done: false,
            key_matte: false,
            key_busy: false,
            started: Instant::now(),
            shot_sent: 0,
        };
        // command line: files [--at seconds] [--gif]
        let mut at = None;
        let mut files = vec![];
        let mut to_gif = false;
        let mut it = std::env::args_os().skip(1);
        while let Some(a) = it.next() {
            let s = a.to_string_lossy().to_string();
            if s == "--at" {
                at = it.next().and_then(|v| v.to_string_lossy().parse::<f64>().ok()).filter(|t| t.is_finite() && *t >= 0.0);
            } else if s == "--gif" {
                to_gif = true;
            } else if s == "--adv" {
                app.mode = Mode::Adv;
            } else if s.starts_with("--tab=") {
                app.tab = s[6..].parse().unwrap_or(0);
            } else {
                let p = PathBuf::from(&a); // keep the raw OS string: lossy text would break odd file names
                if p.exists() {
                    files.push(p);
                }
            }
        }
        if to_gif {
            app.mode = Mode::Gif;
        }
        for f in files {
            app.import(f, true, at);
        }
        app
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now(), true));
    }
    pub fn toast_err(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now(), false));
    }

    /// Probe in the background; `add` also appends a clip to the timeline.
    pub fn import(&mut self, p: PathBuf, add: bool, at: Option<f64>) {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("prismproj")) {
            self.load_project(&p);
            return;
        }
        if !media::importable(&p) {
            self.toast_err(t!("ไม่รองรับไฟล์ชนิดนี้"));
            return;
        }
        if let Some(m) = self.proj.media.iter().find(|m| m.path == p).cloned() {
            if add {
                self.add_clip(&m);
            }
            return;
        }
        self.probing += 1;
        let tx = self.tx.clone();
        // wake the UI when results arrive (it sleeps while nothing moves; a dropped file used to appear only after a mouse move)
        let ctx = self.shell_ctx.clone();
        std::thread::spawn(move || {
            let r = media::probe(&p).map_err(|e| (p.clone(), e));
            let thumbs_for = r.as_ref().ok().cloned();
            let _ = tx.send(Msg::Probed(r, add, at));
            if let Some(c) = &ctx {
                c.request_repaint();
            }
            if let Some(m) = thumbs_for {
                let th = media::thumbs(&m, 10, 72);
                let _ = tx.send(Msg::Thumbs(m.path.clone(), th));
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            }
        });
    }

    pub fn import_dialog(&mut self, add: bool) {
        let mut all: Vec<&str> = media::VIDEO_EXT.to_vec();
        all.extend(media::IMAGE_EXT);
        all.extend(media::AUDIO_EXT);
        if let Some(fs) = rfd::FileDialog::new().add_filter(t!("สื่อทั้งหมด"), &all).add_filter("GIF", &["gif"]).pick_files() {
            for f in fs {
                self.import(f, add, None);
            }
        }
    }

    pub fn add_clip(&mut self, m: &Media) {
        if self.mode == Mode::Adv {
            // advanced editor: drop it at the playhead on a free track
            self.adv.add_media(m);
            return;
        }
        if self.proj.clips.is_empty() {
            let d = if m.is_image { 5.0 } else { m.dur.max(1.0) } as f32;
            self.tl_zoom = ((self.video_rect.width().max(600.0) + 560.0) / d).clamp(2.0, 800.0) * 0.85;
            self.tl_scroll = 0.0;
        }
        self.proj.next_id += 1;
        let c = Clip::from_media(m, self.proj.next_id);
        self.proj.clips.push(c);
        self.sel = Some(self.proj.clips.len() - 1);
    }

    fn handle_msgs(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Probed(Ok(media), add, at) => {
                    self.probing = self.probing.saturating_sub(1);
                    if !self.proj.media.iter().any(|x| x.path == media.path) {
                        self.proj.media.push(media.clone());
                    }
                    if self.mode == Mode::Gif && self.gif.src.is_none() {
                        self.gif.set_source(media.clone(), 0.0, media.dur.min(6.0), None);
                    }
                    if add && self.mode == Mode::Adv {
                        self.add_clip(&media);
                    } else if add && self.mode == Mode::Edit {
                        self.add_clip(&media);
                        if let Some(t) = at {
                            let start = self.proj.start_of(self.proj.clips.len() - 1);
                            self.playhead = start + t;
                            self.pending_seek = Some((self.proj.clips.len() - 1, t));
                        }
                    }
                }
                Msg::Probed(Err((p, e)), _, _) => {
                    self.probing = self.probing.saturating_sub(1);
                    let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    self.toast_err(format!("{} {name} ({e})", t!("เปิดไฟล์ไม่ได้:")));
                }
                Msg::Thumbs(p, v) => {
                    let tex: Vec<TextureHandle> = v
                        .into_iter()
                        .enumerate()
                        .map(|(i, (w, h, px))| ctx.load_texture(format!("th-{}-{i}", p.display()), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR))
                        .collect();
                    self.thumbs.insert(p, tex);
                }
                Msg::KeyColor(id, col, picked) => {
                    self.key_busy = false;
                    // ids of the two editors overlap: the mode tells which one asked
                    if self.mode == Mode::Adv {
                        match (col, self.adv.p.clip_mut(id)) {
                            (Some(col), Some(c)) => {
                                c.key.color = col;
                                c.key.picked = true;
                                self.adv.picking = false;
                                self.toast(if picked { t!("เลือกสีแล้ว") } else { t!("พบสีฉากแล้ว") });
                            }
                            (None, _) => self.toast_err(t!("หาสีฉากไม่เจอ — ลองกด \"ดูดสีจากภาพ\" แล้วคลิกที่พื้นหลัง")),
                            _ => {}
                        }
                        continue;
                    }
                    match (col, self.proj.clips.iter_mut().find(|c| c.id == id)) {
                        (Some(col), Some(c)) => {
                            c.key.color = col;
                            c.key.picked = true;
                            self.picking = false;
                            self.toast(if picked { t!("เลือกสีแล้ว") } else { t!("พบสีฉากแล้ว") });
                        }
                        (None, _) => self.toast_err(t!("หาสีฉากไม่เจอ — ลองกด \"ดูดสีจากภาพ\" แล้วคลิกที่พื้นหลัง")),
                        _ => {}
                    }
                }
            }
        }
    }

    /// Only the crop / flip / rotation of a clip (what the preview shows, before key and colour).
    fn geometry_vf(c: &Clip) -> String {
        let mut f = vec![];
        if let Some([x, y, w, h]) = c.crop {
            f.push(format!("crop={w}:{h}:{x}:{y}"));
        }
        if c.flip_h {
            f.push("hflip".to_string());
        }
        if c.flip_v {
            f.push("vflip".to_string());
        }
        match c.rotate {
            90 => f.push("transpose=1".into()),
            180 => f.push("hflip,vflip".into()),
            270 => f.push("transpose=2".into()),
            _ => {}
        }
        f.join(",")
    }

    /// Read the key colour from the ORIGINAL frame (not the keyed, graded preview — 1.0.x picked the
    /// already-keyed pixel mixed with the checkerboard and the key got worse after each pick).
    /// `at` = point in the displayed frame (0..1); None = auto-detect the screen colour.
    pub fn sample_key(&mut self, i: usize, at: Option<(f32, f32)>) {
        let Some(c) = self.proj.clips.get(i).cloned() else { return };
        if !c.media.has_video {
            return;
        }
        // source time: the playhead when it is on this clip, else the clip's first frame
        let src_t = match self.proj.locate(self.playhead) {
            Some((pi, st)) if pi == i => st,
            _ => c.inp,
        };
        let (ow, oh) = c.out_size();
        let s = (480.0 / ow.max(oh) as f32).min(1.0);
        let (w, h) = (((ow as f32 * s) as u32).max(8), ((oh as f32 * s) as u32).max(8));
        let vf = Self::geometry_vf(&c);
        let tx = self.tx.clone();
        let ctx = self.shell_ctx.clone();
        self.key_busy = true;
        std::thread::spawn(move || {
            let col = media::grab_vf(&c.media.path, src_t, c.media.is_image, &vf, w, h).and_then(|px| match at {
                Some((u, v)) => Some(media::avg_rgb(&px, w, h, ((u * w as f32) as u32).min(w - 1), ((v * h as f32) as u32).min(h - 1), 3)),
                None => media::detect_screen(&px, w, h),
            });
            let _ = tx.send(Msg::KeyColor(c.id, col, at.is_some()));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    // ----------------------------------------------------------------- preview sync
    fn struct_key(&self) -> Vec<String> {
        self.proj
            .clips
            .iter()
            .map(|c| {
                let (src, i, o) = render::source_for(c);
                format!("{}|{}|{:.3}|{:.3}|{}", c.id, src.display(), i, o, c.media.is_image)
            })
            .collect()
    }

    fn rebuild_preview(&mut self) {
        let Some(m) = &self.mpv else { return };
        let key = self.struct_key();
        self.built_key = key;
        self.live_key.clear();
        if self.proj.clips.is_empty() {
            m.command(&["stop"]);
            self.cur = None;
            return;
        }
        let target = self.proj.locate(self.playhead);
        for (i, c) in self.proj.clips.iter().enumerate() {
            let (src, inp, out) = render::source_for(c);
            let mut opts = if c.media.is_image {
                format!("image-display-duration={:.3}", (c.out - c.inp).max(0.1))
            } else {
                format!("start={inp:.3},end={out:.3}")
            };
            opts.push_str(",pause=");
            opts.push_str(if self.paused { "yes" } else { "no" });
            m.command(&["loadfile", &src.to_string_lossy(), if i == 0 { "replace" } else { "append" }, "-1", &opts]);
        }
        if let Some((i, src_t)) = target {
            m.command(&["playlist-play-index", &i.to_string()]);
            let c = &self.proj.clips[i];
            let (_, inp_eff, _) = render::source_for(c);
            self.pending_seek = Some((i, src_t - c.inp + inp_eff));
        }
        m.set_flag("pause", self.paused);
    }

    /// apply per-clip live properties (vf / speed / volume / mute) for the clip mpv is playing
    fn apply_live(&mut self) {
        let Some(m) = &self.mpv else { return };
        let Some(i) = self.cur else { return };
        let Some(c) = self.proj.clips.get(i) else { return };
        let skip = self.mode == Mode::Edit && self.tab == 1 && self.sel == Some(i);
        let on_key_tab = self.mode == Mode::Edit && self.tab == 3 && self.sel == Some(i);
        let pv = render::Pv { skip_crop: skip, matte: on_key_tab && self.key_matte, no_key: on_key_tab && self.picking };
        let vf = render::preview_vf(c, pv);
        let bg = match (c.key.active() && !pv.matte && !pv.no_key, &c.key.bg) {
            (true, Bg::Color(col)) => format!("color#{:02x}{:02x}{:02x}", col[0], col[1], col[2]),
            _ => "tiles".to_string(),
        };
        let key = format!("{vf}|{:.4}|{:.3}|{}|{bg}", c.speed, c.volume, c.mute);
        if key == self.live_key {
            return;
        }
        self.live_key = key;
        m.set("vf", &vf);
        m.set_f64("speed", c.speed);
        m.set("af", &if (c.volume - 1.0).abs() > 0.01 { format!("lavfi=[volume={:.3}]", c.volume) } else { String::new() });
        m.set_flag("mute", c.mute);
        if let Some(col) = bg.strip_prefix("color") {
            m.set("background", "color");
            m.set("background-color", col);
        } else {
            m.set("background", "tiles");
        }
    }

    fn sync_preview(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.mpv else { return };
        for e in m.events() {
            if let prism_shell::mpv::Event::FileLoaded = e {
                self.live_key.clear();
                let pp = m.get_i64("playlist-pos").unwrap_or(-1);
                if let Some((i, t)) = self.pending_seek {
                    if pp == i as i64 {
                        m.command(&["seek", &format!("{t:.3}"), "absolute+exact"]);
                        self.pending_seek = None;
                    }
                }
            }
        }
        let pp = m.get_i64("playlist-pos").unwrap_or(-1);
        self.cur = (pp >= 0 && (pp as usize) < self.proj.clips.len()).then_some(pp as usize);
        self.paused = m.get_flag("pause").unwrap_or(true);
        if let Some(i) = self.cur {
            if self.pending_seek.is_none() {
                if let Some(tp) = m.get_f64("time-pos") {
                    let c = &self.proj.clips[i];
                    let (_, inp_eff, _) = render::source_for(c);
                    let local = if c.media.is_image { tp } else { tp - inp_eff };
                    let t = self.proj.start_of(i) + (local / c.speed.max(0.01)).clamp(0.0, c.len());
                    if !self.paused || (t - self.playhead).abs() < 30.0 {
                        self.playhead = t;
                    }
                }
            }
        }
        // loop whole timeline
        if !self.paused && m.get_flag("eof-reached").unwrap_or(false) && self.cur == Some(self.proj.clips.len().saturating_sub(1)) {
            if self.loop_play {
                self.seek(0.0);
            } else {
                m.set_flag("pause", true);
            }
        }
        if self.struct_key() != self.built_key && !ctx.input(|i| i.pointer.any_down()) {
            self.rebuild_preview();
        }
        self.apply_live();
    }

    pub fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, self.proj.duration());
        self.playhead = t;
        let Some((i, src_t)) = self.proj.locate(t) else { return };
        let Some(m) = &self.mpv else { return };
        let c = &self.proj.clips[i];
        let (_, inp_eff, _) = render::source_for(c);
        let local = if c.media.is_image { (t - self.proj.start_of(i)).max(0.0) } else { src_t - c.inp + inp_eff };
        if self.cur == Some(i) {
            m.command_async(&["seek", &format!("{local:.3}"), "absolute+exact"]);
        } else {
            m.command(&["playlist-play-index", &i.to_string()]);
            self.pending_seek = Some((i, local));
        }
    }

    pub fn toggle_play(&mut self) {
        if self.mpv.is_some() {
            if self.playhead >= self.proj.duration() - 0.05 {
                self.seek(0.0);
            }
            if let Some(m) = &self.mpv {
                m.set_flag("pause", !self.paused);
            }
        }
    }
    pub fn step(&mut self, frames: i32) {
        if let Some(m) = &self.mpv {
            m.set_flag("pause", true);
            m.command(&[if frames > 0 { "frame-step" } else { "frame-back-step" }]);
        }
    }

    // ----------------------------------------------------------------- editing ops
    pub fn split_at_playhead(&mut self) {
        let Some((i, src_t)) = self.proj.locate(self.playhead) else { return };
        let c = self.proj.clips[i].clone();
        if src_t <= c.inp + 0.05 || src_t >= c.out - 0.05 {
            self.toast_err(t!("หัวเล่นอยู่ที่ขอบคลิป — เลื่อนไปกลางคลิปก่อนแยก"));
            return;
        }
        let mut a = c.clone();
        let mut b = c;
        a.out = src_t;
        a.fade_out = 0.0;
        b.inp = src_t;
        b.fade_in = 0.0;
        self.proj.next_id += 1;
        b.id = self.proj.next_id;
        b.texts.iter_mut().for_each(|t| {
            let shift = ((src_t - a.inp) / a.speed) as f32;
            t.start = (t.start - shift).max(0.0);
            if t.end > 0.0 {
                t.end = (t.end - shift).max(0.01);
            }
        });
        self.proj.clips[i] = a;
        self.proj.clips.insert(i + 1, b);
        self.sel = Some(i + 1);
        self.toast(t!("แยกคลิปแล้ว"));
    }
    pub fn delete_sel(&mut self) {
        if let Some(i) = self.sel {
            if i < self.proj.clips.len() {
                self.proj.clips.remove(i);
                self.sel = if self.proj.clips.is_empty() { None } else { Some(i.min(self.proj.clips.len() - 1)) };
            }
        }
    }
    pub fn duplicate_sel(&mut self) {
        if let Some(i) = self.sel {
            let mut c = self.proj.clips[i].clone();
            self.proj.next_id += 1;
            c.id = self.proj.next_id;
            self.proj.clips.insert(i + 1, c);
            self.sel = Some(i + 1);
        }
    }
    pub fn move_sel(&mut self, d: i32) {
        if let Some(i) = self.sel {
            let j = i as i32 + d;
            if j >= 0 && (j as usize) < self.proj.clips.len() {
                self.proj.clips.swap(i, j as usize);
                self.sel = Some(j as usize);
            }
        }
    }
    pub fn set_in_out(&mut self, is_in: bool) {
        let Some((i, src_t)) = self.proj.locate(self.playhead) else { return };
        let c = &mut self.proj.clips[i];
        if is_in {
            if src_t < c.out - 0.05 {
                c.inp = src_t;
            }
        } else if src_t > c.inp + 0.05 {
            c.out = src_t;
        }
        self.sel = Some(i);
        // keep the playhead on the edited edge
        let t = if is_in { self.proj.start_of(i) } else { self.proj.start_of(i) + self.proj.clips[i].len() - 0.04 };
        self.playhead = t.max(0.0);
        self.toast(if is_in { t!("ตั้งจุดเริ่มคลิปแล้ว") } else { t!("ตั้งจุดจบคลิปแล้ว") });
    }
    fn do_undo(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(prev) = from.pop() {
            to.push(self.proj.clips.clone());
            self.proj.clips = prev.clone();
            self.snap = prev;
            if let Some(s) = self.sel {
                if s >= self.proj.clips.len() {
                    self.sel = self.proj.clips.len().checked_sub(1);
                }
            }
        }
    }
    fn track_undo(&mut self, ctx: &egui::Context) {
        if self.proj.clips != self.snap && !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input() {
            self.undo.push(std::mem::replace(&mut self.snap, self.proj.clips.clone()));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn save_project(&mut self) {
        let path = self.proj_path.clone().or_else(|| rfd::FileDialog::new().add_filter("Prism Studio", &["prismproj"]).set_file_name("project.prismproj").save_file());
        if let Some(p) = path {
            // write next to it, then swap in: a crash / full disk mid-save can't destroy the old project
            // the advanced timeline is saved in the same file
            self.proj.adv = self.adv.p.tracks.iter().any(|t| !t.clips.is_empty()).then(|| self.adv.p.clone());
            let tmp = p.with_extension("prismproj.tmp");
            let r = serde_json::to_vec_pretty(&self.proj).map_err(|e| e.to_string()).and_then(|b| std::fs::write(&tmp, b).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &p).map_err(|e| e.to_string()));
            if r.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            match r {
                Ok(()) => {
                    self.toast(t!("บันทึกโปรเจกต์แล้ว"));
                    self.proj_path = Some(p);
                }
                _ => self.toast_err(t!("บันทึกโปรเจกต์ไม่สำเร็จ")),
            }
        }
    }
    pub fn load_project(&mut self, p: &std::path::Path) {
        match std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Project>(&b).ok()) {
            Some(pr) => {
                self.proj = pr;
                if let Some(a) = self.proj.adv.take() {
                    self.adv.load(a);
                    if self.proj.clips.is_empty() {
                        self.mode = Mode::Adv;
                    }
                }
                self.proj.next_id = self.proj.next_id.max(self.proj.clips.iter().map(|c| c.id).max().unwrap_or(0));
                self.snap = self.proj.clips.clone();
                self.undo.clear();
                self.redo.clear();
                self.sel = None;
                self.pending_seek = None;
                self.playhead = 0.0;
                let missing: Vec<String> = self.proj.clips.iter().map(|c| &c.media.path).filter(|p| !p.exists()).map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();

                self.proj_path = Some(p.to_path_buf());
                for m in self.proj.media.clone() {
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        let th = media::thumbs(&m, 10, 72);
                        let _ = tx.send(Msg::Thumbs(m.path.clone(), th));
                    });
                }
                if missing.is_empty() {
                    self.toast(t!("เปิดโปรเจกต์แล้ว"));
                } else {
                    self.toast_err(format!("{} {}", t!("หาไฟล์ต้นฉบับไม่เจอ:"), missing.join(", ")));
                }
            }
            None => self.toast_err(t!("เปิดโปรเจกต์ไม่ได้")),
        }
    }

    pub fn start_export(&mut self) {
        self.start_export_to(None);
    }
    pub fn start_export_to(&mut self, forced: Option<PathBuf>) {
        if self.proj.clips.is_empty() {
            self.toast_err(t!("ยังไม่มีคลิปในไทม์ไลน์"));
            return;
        }
        if self.job.lock().unwrap().running {
            return;
        }
        let fmt = self.proj.export.fmt;
        let base = self.proj.clips[0].media.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "prism".into());
        let mut dlg = rfd::FileDialog::new().add_filter(fmt.label(), &[fmt.ext()]).set_file_name(format!("{base}-edit.{}", fmt.ext()));
        if !self.proj.export.dir.is_empty() {
            dlg = dlg.set_directory(&self.proj.export.dir);
        } else if let Some(d) = self.proj.clips[0].media.path.parent() {
            dlg = dlg.set_directory(d);
        }
        let Some(mut out) = forced.or_else(|| dlg.save_file()) else { return };
        if out.extension().is_none() {
            out.set_extension(fmt.ext());
        }
        // never write over a file the export reads (Windows paths are case-insensitive; AI mattes and
        // background pictures are inputs too)
        let reads_out = self.proj.clips.iter().any(|c| {
            media::same_file(&c.media.path, &out)
                || c.key.matte.as_ref().is_some_and(|m| media::same_file(m, &out))
                || matches!(&c.key.bg, Bg::Image(p) if media::same_file(p, &out))
        });
        if reads_out {
            self.toast_err(t!("ห้ามบันทึกทับไฟล์ต้นฉบับ"));
            return;
        }
        self.proj.export.dir = out.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        settings::save("studio-export.json", &self.proj.export);
        let hw = self.hw.lock().unwrap().flatten();
        let args = render::export_args(&self.proj, &out, hw);
        if std::env::var("PRISM_ARGS").is_ok() {
            eprintln!("ARGS {}", args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" "));
        }
        let mut total = self.proj.duration();
        if fmt.animated_image() {
            total /= self.proj.export.gif.speed.max(0.05) as f64;
            if self.proj.export.gif.mode == PlayMode::Boomerang {
                total *= 2.0;
            }
        }
        if let Some(m) = &self.mpv {
            m.set_flag("pause", true);
        }
        self.job.lock().unwrap().label = "export".into();
        render::run(args, out, total, self.job.clone(), self.shell_ctx.clone().unwrap());
    }

    // ----------------------------------------------------------------- UI
    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if self.mode == Mode::Adv {
            match self.adv.keys(ctx) {
                Some(adv::KeyAct::Save) => self.save_project(),
                Some(adv::KeyAct::Export) => self.adv_export(None),
                Some(adv::KeyAct::Import) => self.import_dialog(true),
                Some(adv::KeyAct::Toast(s, ok)) => self.toast = Some((s, Instant::now(), ok)),
                None => {}
            }
            return;
        }
        let (mods, keys): (egui::Modifiers, Vec<Key>) =
            ctx.input(|i| (i.modifiers, i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect()));
        for k in keys {
            if k == Key::G && !mods.ctrl {
                self.mode = if self.mode == Mode::Edit { Mode::Gif } else { Mode::Edit };
                continue;
            }
            if self.mode == Mode::Gif {
                if k == Key::E && mods.ctrl {
                    self.gif.request_export = true;
                }
                self.gif.key(k, mods);
                continue;
            }
            match k {
                Key::ArrowLeft if mods.alt => self.move_sel(-1),
                Key::ArrowRight if mods.alt => self.move_sel(1),
                Key::J => self.seek(self.playhead - 5.0),
                Key::L => self.seek(self.playhead + 5.0),
                Key::OpenBracket => {
                    if let Some(i) = self.sel.or(self.cur) {
                        self.sel = Some(i.saturating_sub(1));
                        let t = self.proj.start_of(self.sel.unwrap());
                        self.seek(t);
                    }
                }
                Key::CloseBracket => {
                    let n = self.proj.clips.len();
                    if n > 0 {
                        let i = self.sel.or(self.cur).map(|i| (i + 1).min(n - 1)).unwrap_or(0);
                        self.sel = Some(i);
                        let t = self.proj.start_of(i);
                        self.seek(t);
                    }
                }
                Key::M if !mods.ctrl => {
                    if let Some(c) = self.sel.and_then(|i| self.proj.clips.get_mut(i)) {
                        c.mute = !c.mute;
                    }
                }
                Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 => {
                    self.tab = format!("{k:?}").trim_start_matches("Num").parse::<usize>().unwrap_or(1) - 1;
                    self.live_key.clear();
                }
                Key::Space | Key::K => self.toggle_play(),
                Key::ArrowLeft if mods.shift => self.seek(self.playhead - 1.0),
                Key::ArrowRight if mods.shift => self.seek(self.playhead + 1.0),
                Key::ArrowLeft | Key::Comma => self.step(-1),
                Key::ArrowRight | Key::Period => self.step(1),
                Key::Home => self.seek(0.0),
                Key::End => self.seek(self.proj.duration()),
                Key::I => self.set_in_out(true),
                Key::O if !mods.ctrl => self.set_in_out(false),
                Key::S if !mods.ctrl => self.split_at_playhead(),
                Key::S if mods.ctrl => self.save_project(),
                Key::O if mods.ctrl => self.import_dialog(true),
                Key::Delete => self.delete_sel(),
                Key::D if mods.ctrl => self.duplicate_sel(),
                Key::Z if mods.ctrl && mods.shift => self.do_undo(true),
                Key::Z if mods.ctrl => self.do_undo(false),
                Key::Y if mods.ctrl => self.do_undo(true),
                Key::E if mods.ctrl => self.start_export(),
                Key::Plus | Key::Equals => self.tl_zoom = (self.tl_zoom * 1.25).min(800.0),
                Key::Minus => self.tl_zoom = (self.tl_zoom / 1.25).max(2.0),
                Key::Escape => {
                    self.picking = false;
                    self.live_key.clear();
                }
                _ => {}
            }
        }
    }

    fn bin(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        ui.horizontal(|ui| {
            heading(ui, "folder", t!("คลังสื่อ"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_btn(ui, "plus", t!("นำเข้าไฟล์ (Ctrl+O)"), false).clicked() {
                    self.import_dialog(false);
                }
            });
        });
        if self.probing > 0 {
            caption(ui, t!("กำลังอ่านไฟล์ {} ไฟล์…", self.probing));
        }
        ui.add_space(4.0);
        let mut add = None;
        let mut to_gif = None;
        let mut remove = None;
        egui::ScrollArea::vertical().id_salt("bin-scroll").auto_shrink([false, false]).show(ui, |ui| {
            if self.proj.media.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    let (rr, _) = ui.allocate_exact_size(Vec2::splat(60.0), Sense::hover());
                    logo(ui.painter(), rr.center(), 54.0);
                    ui.label(egui::RichText::new(t!("ลากไฟล์วิดีโอ, GIF, รูปภาพ หรือเสียงมาวางที่นี่")).color(ink2()).size(12.5));
                    ui.add_space(6.0);
                    if pill(ui, Some("upload"), t!("นำเข้าไฟล์"), Kind::Primary).clicked() {
                        add = Some(usize::MAX);
                    }
                });
            }
            for (i, m) in self.proj.media.iter().enumerate() {
                let (rr, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rr, CornerRadius::same(14), hover_fill());
                }
                let th = Rect::from_min_size(rr.min + Vec2::new(6.0, 6.0), Vec2::new(82.0, 46.0));
                ui.painter().rect_filled(th, CornerRadius::same(8), video_bg());
                if let Some(t) = self.thumbs.get(&m.path).and_then(|v| v.first()) {
                    let sz = t.size_vec2();
                    let s = (th.width() / sz.x).min(th.height() / sz.y);
                    ui.painter().image(t.id(), Rect::from_center_size(th.center(), sz * s), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else {
                    prism_shell::icons::paint(ui, th, if m.has_video { "film" } else { "audio" }, 20.0, rgba(255, 255, 255, 0.6));
                }
                if m.is_gif {
                    ui.painter().text(th.right_bottom() - Vec2::new(4.0, 3.0), Align2::RIGHT_BOTTOM, "GIF", bold(10.0), Color32::WHITE);
                }
                let tx = th.right() + 10.0;
                ui.painter().text(Pos2::new(tx, rr.top() + 18.0), Align2::LEFT_CENTER, ellipsize(&m.name(), 22), bold(12.5), ink());
                let info = if m.has_video { format!("{}×{} · {}", m.w, m.h, fmt_time(m.dur, false)) } else { format!("{} · {}", t!("เสียง"), fmt_time(m.dur, false)) };
                ui.painter().text(Pos2::new(tx, rr.top() + 38.0), Align2::LEFT_CENTER, info, font(11.5), ink3());
                if resp.double_clicked() {
                    add = Some(i);
                }
                let resp = resp.on_hover_text(t!("ดับเบิลคลิก = เพิ่มลงไทม์ไลน์ · คลิกขวา = ตัวเลือก"));
                resp.context_menu(|ui| {
                    if ui.button(t!("เพิ่มลงไทม์ไลน์")).clicked() {
                        add = Some(i);
                        ui.close();
                    }
                    if ui.button(t!("ส่งไปสตูดิโอ GIF")).clicked() {
                        to_gif = Some(i);
                        ui.close();
                    }
                    if ui.button(t!("เปิดตำแหน่งไฟล์")).clicked() {
                        reveal(&m.path);
                        ui.close();
                    }
                    if ui.button(t!("เอาออกจากคลัง")).clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
                // quick add button
                let br = Rect::from_center_size(Pos2::new(rr.right() - 18.0, rr.center().y), Vec2::splat(26.0));
                if resp.hovered() || ui.rect_contains_pointer(br) {
                    let b = ui.interact(br, ui.scope_id().with(("add", i)), Sense::click());
                    grad_fill(ui.painter(), br, 9.0, 1.0);
                    prism_shell::icons::paint(ui, br, "plus", 15.0, Color32::WHITE);
                    if b.clicked() {
                        add = Some(i);
                    }
                }
            }
        });
        if let Some(i) = add {
            if i == usize::MAX {
                self.import_dialog(true);
            } else {
                let m = self.proj.media[i].clone();
                self.add_clip(&m);
            }
        }
        if let Some(i) = to_gif {
            let m = self.proj.media[i].clone();
            self.gif.set_source(m.clone(), 0.0, m.dur.min(6.0), None);
            self.mode = Mode::Gif;
        }
        if let Some(i) = remove {
            let p = self.proj.media[i].path.clone();
            if self.proj.clips.iter().any(|c| c.media.path == p) {
                self.toast_err(t!("ไฟล์นี้ยังถูกใช้ในไทม์ไลน์"));
            } else {
                self.proj.media.remove(i);
            }
        }
    }

    /// displayed video rect inside `area` for the clip at the playhead
    fn display_rect(&self, area: Rect) -> Option<(Rect, (u32, u32))> {
        let i = self.cur.or(self.sel)?;
        let c = self.proj.clips.get(i)?;
        if !c.media.has_video {
            return None;
        }
        let skip = self.tab == 1 && self.sel == Some(i);
        let (w, h) = if skip { (c.media.w, c.media.h) } else { c.out_size() };
        let s = (area.width() / w as f32).min(area.height() / h as f32);
        Some((Rect::from_center_size(area.center(), Vec2::new(w as f32 * s, h as f32 * s)), (w, h)))
    }

    fn preview(&mut self, ui: &mut Ui, r: Rect, frame: &mut eframe::Frame) {
        glass(ui.painter(), r, 22);
        let area = Rect::from_min_max(r.min + Vec2::new(10.0, 10.0), Pos2::new(r.right() - 10.0, r.bottom() - 58.0));
        ui.painter().rect_filled(area, CornerRadius::same(14), video_bg());
        self.video_rect = area;
        let ctx = ui.ctx().clone();
        if let Some(m) = &self.mpv {
            if !self.proj.clips.is_empty() {
                let ppp = ctx.pixels_per_point();
                let sz = [(area.width() * ppp) as i32, (area.height() * ppp) as i32];
                if let Some(id) = self.surf.update(frame, m, sz) {
                    ui.painter().add(egui::epaint::RectShape::filled(area, CornerRadius::same(14), Color32::WHITE).with_texture(id, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
                }
                m.report_swap();
            }
        }
        if self.proj.clips.is_empty() {
            let c = area.center();
            logo(ui.painter(), c - Vec2::new(0.0, 40.0), 72.0);
            ui.painter().text(c + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, t!("เพิ่มคลิปลงไทม์ไลน์เพื่อเริ่มตัดต่อ"), bold(16.0), Color32::from_rgb(0xee, 0xf1, 0xff));
            ui.painter().text(c + Vec2::new(0.0, 46.0), Align2::CENTER_CENTER, t!("ลากไฟล์มาวาง หรือดับเบิลคลิกไฟล์ในคลังสื่อ"), font(12.5), rgba(220, 225, 255, 0.7));
            if let Some(e) = &self.err {
                ui.painter().text(c + Vec2::new(0.0, 74.0), Align2::CENTER_CENTER, e, font(12.0), DANGER);
            }
        }
        // crop overlay / eyedropper
        let vresp = ui.interact(area, ui.scope_id().with("pv"), Sense::click_and_drag());
        if let Some((dr, (w, h))) = self.display_rect(area) {
            if self.tab == 1 && self.mode == Mode::Edit {
                if let Some(si) = self.sel {
                    self.crop_overlay(ui, &vresp, dr, (w, h), si);
                }
            } else if self.picking {
                ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                if vresp.clicked() {
                    if let (Some(p), Some(si)) = (vresp.interact_pointer_pos(), self.sel) {
                        if dr.contains(p) && !self.key_busy {
                            let u = (p.x - dr.left()) / dr.width();
                            let v = (p.y - dr.top()) / dr.height();
                            self.sample_key(si, Some((u, v)));
                        }
                    }
                }
            } else if vresp.clicked() {
                self.toggle_play();
            }
        }
        // transport
        let tr = Rect::from_min_max(Pos2::new(r.left() + 10.0, r.bottom() - 50.0), Pos2::new(r.right() - 10.0, r.bottom() - 8.0));
        let compact = tr.width() < 760.0;
        let mut rc = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut rc;
            ui.spacing_mut().item_spacing.x = 2.0;
            if !compact {
                let mut v = self.vol as f32;
                ui.spacing_mut().slider_width = 80.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=150.0).show_value(false)).changed() {
                    self.vol = v as f64;
                    if let Some(m) = &self.mpv {
                        m.set_f64("volume", self.vol);
                    }
                }
                let vr = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover()).0;
                prism_shell::icons::paint(ui, vr, "vol", 16.0, ink2());
                ui.add_space(6.0);
            }
            if tr.width() >= 560.0 {
                if icon_btn(ui, "loop", t!("เล่นวนทั้งไทม์ไลน์"), self.loop_play).clicked() {
                    self.loop_play = !self.loop_play;
                }
                if icon_btn(ui, "camera", t!("บันทึกเฟรมนี้เป็น PNG"), false).clicked() {
                    self.snapshot();
                }
                ui.add_space(6.0);
            }
            if compact {
                if icon_btn(ui, "split", t!("แยก (S)"), false).clicked() {
                    self.split_at_playhead();
                }
                if icon_btn(ui, "fwd", t!("ตั้งจุดจบของคลิปที่หัวเล่น"), false).on_hover_text("O").clicked() {
                    self.set_in_out(false);
                }
                if icon_btn(ui, "back", t!("ตั้งจุดเริ่มของคลิปที่หัวเล่น"), false).on_hover_text("I").clicked() {
                    self.set_in_out(true);
                }
            } else {
                if pill(ui, Some("split"), t!("แยก (S)"), Kind::Secondary).clicked() {
                    self.split_at_playhead();
                }
                if pill(ui, None, t!("จุดจบ ] (O)"), Kind::Secondary).on_hover_text(t!("ตั้งจุดจบของคลิปที่หัวเล่น")).clicked() {
                    self.set_in_out(false);
                }
                if pill(ui, None, t!("[ จุดเริ่ม (I)"), Kind::Secondary).on_hover_text(t!("ตั้งจุดเริ่มของคลิปที่หัวเล่น")).clicked() {
                    self.set_in_out(true);
                }
            }
        }
        let left_w = (rc.min_rect().left() - tr.left() - 8.0).max(40.0);
        let lr = Rect::from_min_size(tr.min, Vec2::new(left_w, tr.height()));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(lr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut c;
        ui.set_clip_rect(lr);
        ui.spacing_mut().item_spacing.x = 2.0;
        let tiny = tr.width() < 480.0;
        if !tiny && icon_btn(ui, "prev", t!("ไปต้น (Home)"), false).clicked() {
            self.seek(0.0);
        }
        if icon_btn(ui, "back", t!("ย้อน 1 เฟรม (←)"), false).clicked() {
            self.step(-1);
        }
        if icon_btn_sized(ui, if self.paused { "play" } else { "pause" }, t!("เล่น / หยุด (Space)"), true, 36.0).clicked() {
            self.toggle_play();
        }
        if icon_btn(ui, "fwd", t!("เดินหน้า 1 เฟรม (→)"), false).clicked() {
            self.step(1);
        }
        if !tiny && icon_btn(ui, "next", t!("ไปท้าย (End)"), false).clicked() {
            self.seek(self.proj.duration());
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(fmt_time(self.playhead, true)).font(bold(13.0)).color(ink()));
        ui.label(egui::RichText::new(format!("/ {}", fmt_time(self.proj.duration(), true))).size(12.5).color(ink3()));
    }

    fn snapshot(&mut self) {
        let Some(m) = &self.mpv else { return };
        let base = self.proj.clips.first().and_then(|c| c.media.path.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "frame".into());
        if let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(format!("{base}-{:.2}s.png", self.playhead)).save_file() {
            m.command(&["screenshot-to-file", &p.to_string_lossy(), "video"]);
            self.toast(t!("บันทึกเฟรมแล้ว"));
        }
    }

    fn crop_overlay(&mut self, ui: &mut Ui, resp: &egui::Response, dr: Rect, (w, h): (u32, u32), si: usize) {
        let c = &mut self.proj.clips[si];
        let cr = c.crop.unwrap_or([0, 0, w, h]);
        let sx = dr.width() / w as f32;
        let sy = dr.height() / h as f32;
        let to_scr = |x: u32, y: u32| Pos2::new(dr.left() + x as f32 * sx, dr.top() + y as f32 * sy);
        let rr = Rect::from_min_max(to_scr(cr[0], cr[1]), to_scr(cr[0] + cr[2], cr[1] + cr[3]));
        let p = ui.painter();
        let shade = rgba(5, 8, 25, 0.62);
        p.rect_filled(Rect::from_min_max(dr.min, Pos2::new(dr.right(), rr.top())), CornerRadius::ZERO, shade);
        p.rect_filled(Rect::from_min_max(Pos2::new(dr.left(), rr.bottom()), dr.max), CornerRadius::ZERO, shade);
        p.rect_filled(Rect::from_min_max(Pos2::new(dr.left(), rr.top()), Pos2::new(rr.left(), rr.bottom())), CornerRadius::ZERO, shade);
        p.rect_filled(Rect::from_min_max(Pos2::new(rr.right(), rr.top()), Pos2::new(dr.right(), rr.bottom())), CornerRadius::ZERO, shade);
        p.rect_stroke(rr, CornerRadius::ZERO, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Middle);
        for k in 1..3 {
            let fx = rr.left() + rr.width() * k as f32 / 3.0;
            let fy = rr.top() + rr.height() * k as f32 / 3.0;
            p.line_segment([Pos2::new(fx, rr.top()), Pos2::new(fx, rr.bottom())], Stroke::new(1.0, rgba(255, 255, 255, 0.35)));
            p.line_segment([Pos2::new(rr.left(), fy), Pos2::new(rr.right(), fy)], Stroke::new(1.0, rgba(255, 255, 255, 0.35)));
        }
        let handles = [rr.left_top(), rr.right_top(), rr.left_bottom(), rr.right_bottom()];
        for hp in handles {
            p.circle(hp, 6.0, Color32::WHITE, Stroke::new(2.0, GRAD[1]));
        }
        p.text(rr.center_top() + Vec2::new(0.0, -10.0), Align2::CENTER_BOTTOM, format!("{} × {}", cr[2], cr[3]), bold(12.0), Color32::WHITE);
        // interaction: 0 = move, 1..4 corners
        if resp.drag_started() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let mut kind = 0u8;
                for (k, hp) in handles.iter().enumerate() {
                    if hp.distance(pp) < 14.0 {
                        kind = k as u8 + 1;
                    }
                }
                if kind == 0 && !rr.contains(pp) {
                    kind = 4; // drag a new rect from the corner nearest
                }
                self.crop_drag = Some((kind, pp, cr));
            }
        }
        if let (Some((kind, start, orig)), Some(pp)) = (self.crop_drag, resp.interact_pointer_pos()) {
            if resp.dragged() {
                let dx = ((pp.x - start.x) / sx) as i64;
                let dy = ((pp.y - start.y) / sy) as i64;
                let (mut x0, mut y0, mut x1, mut y1) = (orig[0] as i64, orig[1] as i64, (orig[0] + orig[2]) as i64, (orig[1] + orig[3]) as i64);
                match kind {
                    0 => {
                        let (cw, ch) = (x1 - x0, y1 - y0);
                        x0 = (x0 + dx).clamp(0, w as i64 - cw);
                        y0 = (y0 + dy).clamp(0, h as i64 - ch);
                        x1 = x0 + cw;
                        y1 = y0 + ch;
                    }
                    1 => {
                        x0 += dx;
                        y0 += dy;
                    }
                    2 => {
                        x1 += dx;
                        y0 += dy;
                    }
                    3 => {
                        x0 += dx;
                        y1 += dy;
                    }
                    _ => {
                        x1 += dx;
                        y1 += dy;
                    }
                }
                x0 = x0.clamp(0, w as i64 - 16);
                y0 = y0.clamp(0, h as i64 - 16);
                x1 = x1.clamp(x0 + 16, w as i64);
                y1 = y1.clamp(y0 + 16, h as i64);
                if let Some(a) = self.crop_aspect {
                    let cw = (x1 - x0) as f32;
                    let nh = (cw / a) as i64;
                    if kind == 1 || kind == 2 {
                        y0 = (y1 - nh).max(0);
                    } else if kind != 0 {
                        y1 = (y0 + nh).min(h as i64);
                    }
                    if y1 - y0 < nh {
                        let nw = ((y1 - y0) as f32 * a) as i64;
                        if kind == 1 || kind == 3 {
                            x0 = x1 - nw;
                        } else {
                            x1 = x0 + nw;
                        }
                    }
                }
                let v = [x0 as u32 & !1, y0 as u32 & !1, ((x1 - x0) as u32).max(16) & !1, ((y1 - y0) as u32).max(16) & !1];
                c.crop = if v == [0, 0, w & !1, h & !1] { None } else { Some(v) };
            }
        }
        if resp.drag_stopped() {
            self.crop_drag = None;
        }
    }
}

impl App {
    fn shell_ctx_set(&mut self, ctx: &egui::Context) {
        if self.shell_ctx.is_none() {
            self.shell_ctx = Some(ctx.clone());
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let ui_t0 = Instant::now();
        let _ui_timer = UiTimer(ui_t0);
        if std::env::var("PRISM_SPIN").is_ok() {
            ctx.request_repaint();
        }
        self.shell_ctx_set(&ctx);
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.focus_sync {
            self.shell.sync_from_disk(&ctx);
        }
        self.focus_sync = focused;
        self.handle_msgs(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        for d in dropped {
            if self.mode == Mode::Gif {
                match media::probe(&d) {
                    Ok(m) => {
                        if !self.proj.media.iter().any(|x| x.path == m.path) {
                            self.proj.media.push(m.clone());
                        }
                        // first file starts the GIF, the next ones are joined at the end
                        if let Some(s) = self.gif.drop_media(m) {
                            self.toast(s);
                        }
                    }
                    Err(e) => self.toast_err(e),
                }
            } else {
                self.import(d, true, None);
            }
        }
        self.keys(&ctx);
        if self.mode == Mode::Edit {
            self.sync_preview(&ctx);
        } else if let Some(m) = &self.mpv {
            if !self.paused {
                m.set_flag("pause", true);
            }
        }
        let full = ctx.content_rect();
        paint_bg(ui.painter(), full);
        let m = 12.0;
        let tb = Rect::from_min_size(full.min + Vec2::splat(m), Vec2::new(full.width() - 2.0 * m, 52.0));
        let body = Rect::from_min_max(Pos2::new(full.left() + m, tb.bottom() + 10.0), Pos2::new(full.right() - m, full.bottom() - m));
        match self.mode {
            Mode::Edit => {
                let tl_h = (body.height() * 0.30).clamp(190.0, 300.0);
                let top = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - tl_h - 10.0));
                let bin_w = 270.0;
                let insp_w = (body.width() * 0.25).clamp(330.0, 420.0);
                let bin = Rect::from_min_max(top.min, Pos2::new(top.left() + bin_w, top.bottom()));
                let insp = Rect::from_min_max(Pos2::new(top.right() - insp_w, top.top()), top.max);
                let pv = Rect::from_min_max(Pos2::new(bin.right() + 10.0, top.top()), Pos2::new(insp.left() - 10.0, top.bottom()));
                let tl = Rect::from_min_max(Pos2::new(body.left(), top.bottom() + 10.0), body.max);
                self.bin(ui, bin);
                self.preview(ui, pv, frame);
                self.inspector(ui, insp);
                self.timeline(ui, tl);
            }
            Mode::Adv => {
                let tl_h = (body.height() * 0.40).clamp(230.0, 460.0);
                let top = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - tl_h - 10.0));
                let bin_w = 250.0;
                let insp_w = (body.width() * 0.26).clamp(340.0, 440.0);
                let bin = Rect::from_min_max(top.min, Pos2::new(top.left() + bin_w, top.bottom()));
                let insp = Rect::from_min_max(Pos2::new(top.right() - insp_w, top.top()), top.max);
                let pv = Rect::from_min_max(Pos2::new(bin.right() + 10.0, top.top()), Pos2::new(insp.left() - 10.0, top.bottom()));
                let tl = Rect::from_min_max(Pos2::new(body.left(), top.bottom() + 10.0), body.max);
                let t0 = Instant::now();
                self.adv.poll();
                if self.adv.pending_export.is_some() && !self.adv.rev_pending() {
                    let f = self.adv.pending_export.take().flatten();
                    self.adv_export(f);
                }
                self.bin(ui, bin);
                let t1 = Instant::now();
                self.adv_viewer(ui, pv);
                let t2 = Instant::now();
                self.adv_inspector(ui, insp);
                let t3 = Instant::now();
                self.adv_bottom(ui, tl);
                let t4 = Instant::now();
                if crate::log_on() {
                    eprintln!("PANELS bin {:.1} viewer {:.1} insp {:.1} bottom {:.1} ms", (t1 - t0).as_secs_f32() * 1e3, (t2 - t1).as_secs_f32() * 1e3, (t3 - t2).as_secs_f32() * 1e3, (t4 - t3).as_secs_f32() * 1e3);
                }
                let (down, typing) = (ctx.input(|i| i.pointer.any_down()), ctx.egui_wants_keyboard_input());
                self.adv.track_changes(down, typing);
                if let Some((s, ok)) = self.adv.toast.take() {
                    self.toast = Some((s, Instant::now(), ok));
                }
            }
            Mode::Gif => {
                let mut g = std::mem::take(&mut self.gif);
                let msg = g.ui(ui, body, &self.proj.media, &self.proj.clips, self.sel);
                self.gif = g;
                if let Some(msg) = msg {
                    match msg {
                        gif::Out::Toast(s, ok) => self.toast = Some((s, Instant::now(), ok)),
                        gif::Out::Import => {
                            if let Some(f) = rfd::FileDialog::new().add_filter(t!("สื่อทั้งหมด"), media::VIDEO_EXT).pick_file() {
                                match media::probe(&f) {
                                    Ok(mm) => {
                                        if !self.proj.media.iter().any(|x| x.path == mm.path) {
                                            self.proj.media.push(mm.clone());
                                        }
                                        self.gif.set_source(mm.clone(), 0.0, mm.dur.min(6.0), None);
                                    }
                                    Err(e) => self.toast_err(e),
                                }
                            }
                        }
                    }
                }
            }
        }
        // title bar (drawn after content so its drag area is on top)
        let crumb = match self.mode {
            Mode::Edit => {
                let n = self.proj.clips.len();
                let name = self.proj_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| t!("โปรเจกต์ใหม่").to_string());
                format!("{name}  ·  {} {} · {}", n, prism_shell::i18n::clips(n), fmt_time(self.proj.duration(), false))
            }
            Mode::Gif => t!("สตูดิโอ GIF").to_string(),
            Mode::Adv => {
                let name = self.proj_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| t!("โปรเจกต์ใหม่").to_string());
                format!("{name}  ·  {}", t!("ขั้นสูง"))
            }
        };
        let mut mode = self.mode;
        let mut act = 0;
        self.shell.center_reserve = 290.0;
        self.shell.titlebar(ui, tb, &crumb, |ui| {
            if mode == Mode::Edit || mode == Mode::Adv {
                if pill(ui, Some("upload"), t!("ส่งออก"), Kind::Primary).on_hover_text("Ctrl+E").clicked() {
                    act = 1;
                }
                if icon_btn(ui, "download", t!("บันทึกโปรเจกต์ (Ctrl+S)"), false).clicked() {
                    act = 3;
                }
                if icon_btn(ui, "folder", t!("เปิดโปรเจกต์"), false).clicked() {
                    act = 4;
                }
                if pill(ui, Some("plus"), t!("นำเข้า"), Kind::Secondary).clicked() {
                    act = 2;
                }
            }
        });
        // mode switch: fixed in the middle of the title bar, never moves when the mode changes
        {
            let labels = [t!("ตัดต่อวิดีโอ"), t!("ขั้นสูง"), t!("สตูดิโอ GIF")];
            let r = self.shell.slot.unwrap_or_else(|| Rect::from_center_size(tb.center(), Vec2::new(self.shell.center_reserve, 34.0)));
            let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let mut idx = match mode {
                Mode::Edit => 0,
                Mode::Adv => 1,
                Mode::Gif => 2,
            };
            if tabs(&mut cu, &mut idx, &labels) {
                mode = [Mode::Edit, Mode::Adv, Mode::Gif][idx.min(2)];
            }
        }
        if mode != self.mode {
            self.mode = mode;
            if mode != Mode::Adv {
                self.adv.stop();
            }
            // first visit of the advanced editor: bring the simple timeline along
            if mode == Mode::Adv && !self.proj.clips.is_empty() && self.adv.p.tracks.iter().all(|t| t.clips.is_empty()) {
                let p = adv::AdvState::from_simple(&self.proj);
                self.adv.load(p);
                self.toast(t!("นำคลิปจากโหมดตัดต่อวิดีโอมาให้แล้ว"));
            }
            if mode == Mode::Gif && self.gif.src.is_none() {
                if let Some(c) = self.sel.and_then(|i| self.proj.clips.get(i)) {
                    if c.media.has_video {
                        self.gif.set_source(c.media.clone(), c.inp, (c.out - c.inp).min(15.0), c.crop);
                    }
                }
            }
        }
        match act {
            1 if self.mode == Mode::Adv => self.adv_export(None),
            1 => {
                self.tab = 5;
                self.start_export();
            }
            2 => self.import_dialog(false),
            3 => self.save_project(),
            4 => {
                if let Some(p) = rfd::FileDialog::new().add_filter("Prism Studio", &["prismproj"]).pick_file() {
                    self.load_project(&p);
                }
            }
            _ => {}
        }
        // toast
        if let Some((s, at, ok)) = &self.toast {
            if at.elapsed() < Duration::from_millis(2600) {
                let g = ui.painter().layout(s.clone(), bold(13.0), ink(), 520.0);
                let center = Pos2::new(full.center().x, full.bottom() - 60.0);
                let r = Rect::from_center_size(center, g.size() + Vec2::new(34.0, 16.0));
                glass_strong_paint(ui.painter(), r, 18);
                ui.painter().circle_filled(Pos2::new(r.left() + 14.0, r.center().y), 4.5, if *ok { OK } else { DANGER });
                ui.painter().galley(Pos2::new(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, ink());
                ctx.request_repaint_after(Duration::from_millis(300));
            } else {
                self.toast = None;
            }
        }
        // finished background jobs
        let adone = self.adv.matte_job.lock().unwrap().done.take();
        if let Some(r) = adone {
            match r {
                Ok(p) => {
                    if let Some(c) = self.adv.matte_clip.and_then(|id| self.adv.p.clip_mut(id)) {
                        c.key.matte = Some(p);
                        c.key.matte_in = c.inp;
                        c.key.matte_out = c.out;
                    }
                    self.toast(t!("ลบพื้นหลังด้วย AI เสร็จแล้ว"));
                }
                Err(e) if e == "cancel" => self.toast_err(t!("ยกเลิกแล้ว")),
                Err(e) => self.toast_err(format!("{} {e}", t!("ลบพื้นหลังไม่สำเร็จ:"))),
            }
        }
        if self.adv.job.lock().unwrap().running || self.adv.matte_job.lock().unwrap().running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let done = self.matte_job.lock().unwrap().done.take();
        if let Some(r) = done {
            match r {
                Ok(p) => {
                    if let Some(c) = self.proj.clips.iter_mut().find(|c| Some(c.id) == self.matte_clip) {
                        c.key.matte = Some(p);
                        c.key.matte_in = c.inp;
                        c.key.matte_out = c.out;
                    }
                    self.toast(t!("ลบพื้นหลังด้วย AI เสร็จแล้ว"));
                }
                Err(e) if e == "cancel" => self.toast_err(t!("ยกเลิกแล้ว")),
                Err(e) => self.toast_err(format!("{} {e}", t!("ลบพื้นหลังไม่สำเร็จ:"))),
            }
        }
        if self.job.lock().unwrap().running || self.matte_job.lock().unwrap().running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.track_undo(&ctx);
        // test hooks: PRISM_TEST_EDIT=1 applies a set of edits, PRISM_AUTOEXPORT=<file> exports once
        if self.probing == 0 && !self.proj.clips.is_empty() && !self.auto_done {
            self.auto_done = true;
            if std::env::var("PRISM_TEST_EDIT").is_ok() {
                let c = &mut self.proj.clips[0];
                c.crop = Some([100, 40, 960, 600]);
                c.color.sat = 1.4;
                c.color.vignette = 0.4;
                c.texts.push(TextOv { text: "สวัสดี Prism".into(), ..Default::default() });
                c.fade_in = 0.5;
                c.key.mode = KeyMode::Chroma;
                // auto-detect like the UI does (synchronous: test hook only)
                let (w, h) = (320u32, 180u32);
                c.key.color = media::grab_vf(&c.media.path, c.inp + 1.0, false, "", w, h).and_then(|px| media::detect_screen(&px, w, h)).unwrap_or([0, 255, 0]);
                eprintln!("TEST key colour {:?}", c.key.color);
                c.key.bg = if std::env::var("PRISM_BG_T").is_ok() { Bg::Transparent } else { Bg::Color([255, 220, 240]) };
                self.playhead = 4.0;
                self.split_at_playhead();
                self.proj.clips[1].speed = 2.0;
                self.proj.clips[1].rotate = 90;
            }
            if let Ok(o) = std::env::var("PRISM_AUTOEXPORT") {
                let p = PathBuf::from(o);
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
                self.proj.export.fmt = match ext.as_str() { "gif" => Fmt::Gif, "webm" => Fmt::WebmAlpha, "mov" => Fmt::MovAlpha, "webp" => Fmt::Webp, "mp3" => Fmt::Mp3, _ => Fmt::Mp4 };
                self.tab = 5;
                self.start_export_to(Some(p));
            }
            if std::env::var("PRISM_TEST_AI").is_ok() {
                self.sel = Some(0);
                self.tab = 3;
                let c = &mut self.proj.clips[0];
                c.out = c.inp + 2.0;
                c.key.mode = KeyMode::Ai;
                self.matte_clip = Some(c.id);
                matte::process(c, self.matte_job.clone(), self.gpu.clone(), ctx.clone());
            }
            if let Ok(t) = std::env::var("PRISM_TAB") {
                self.tab = t.parse().unwrap_or(0);
                self.sel = Some(0);
            }
        }
        self.adv_test(&ctx);
        self.test_shot(&ctx);
        let mut flush = || {};
        self.shell.keys_sheet(&ctx);
        self.shell.about(&ctx, &mut flush);
        self.shell.edges(&ctx);
        self.shell.lang_changed = false;
        if ctx.input(|i| i.viewport().close_requested()) {
            settings::save("studio-export.json", &self.proj.export);
            self.job.lock().unwrap().cancel = true;
            self.matte_job.lock().unwrap().cancel = true;
            self.adv.job.lock().unwrap().cancel = true;
            self.adv.stop();
        }
        let _ = ViewportCommand::Focus;
    }
}

fn main() -> eframe::Result {
    settings::install_crash_log("Prism Studio");
    let opts = native_options("Prism Studio", Some(egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 }));
    eframe::run_native("Prism Studio", opts, Box::new(|cc| {
        Ok(Box::new(App::new(cc)))
    }))
}

impl App {
    /// Test hook: PRISM_SHOT=<file.png>[;<file2.png>…] with PRISM_SHOT_AT=<seconds>[;<seconds>…] — the app saves its
    /// OWN window pixels (egui screenshot → ffmpeg PNG). Works even when the desktop is locked / asleep, where
    /// PrintWindow returns a white picture, and never captures anything but this window (LESSONS #4).
    fn test_shot(&mut self, ctx: &egui::Context) {
        let Ok(files) = std::env::var("PRISM_SHOT") else { return };
        let files: Vec<&str> = files.split(';').collect();
        let ats: Vec<f32> = std::env::var("PRISM_SHOT_AT").unwrap_or_else(|_| "6".into()).split(';').filter_map(|s| s.parse().ok()).collect();
        let k = self.shot_sent as usize;
        if k < files.len() {
            let at = ats.get(k).copied().unwrap_or(6.0 + k as f32 * 3.0);
            if self.started.elapsed().as_secs_f32() >= at {
                self.shot_sent += 1;
                let f = files[k].to_string();
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                    std::thread::spawn(move || save_png(&img, &f));
                })));
            }
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

/// RGBA image → PNG via ffmpeg (test screenshots)
fn save_png(img: &egui::ColorImage, f: &str) {
    let [w, h] = img.size;
    let mut c = media::cmd(media::ffmpeg());
    c.args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-i", "pipe:0", "-frames:v", "1", f]);
    if let Ok(mut ch) = media::spawn(c.stdin(std::process::Stdio::piped())) {
        if let Some(mut si) = ch.stdin.take() {
            use std::io::Write;
            let px: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            let _ = si.write_all(&px);
        }
        let _ = ch.wait();
    }
    eprintln!("SHOT {f}");
}

impl App {
    /// Test hook for the advanced editor: `--adv files… ` + PRISM_ADV_TEST=1 builds a demo timeline
    /// (2 clips with a dissolve, keyframes, a title with a preset, colour, a mask), PRISM_ADV_T=<s> moves the
    /// playhead, PRISM_ADV_TAB=<n> / PRISM_ADV_GRAPH=1 pick panels, PRISM_ADV_EXPORT=<file> exports once.
    fn adv_test(&mut self, ctx: &egui::Context) {
        if self.adv.auto_done || self.probing > 0 || std::env::var("PRISM_ADV_TEST").is_err() || self.proj.media.is_empty() {
            return;
        }
        // wait until every file named on the command line is probed
        let want = std::env::args().skip(1).filter(|a| !a.starts_with("--")).count();
        if self.proj.media.len() < want {
            return;
        }
        eprintln!("ADV TEST building demo from {} files", self.proj.media.len());
        self.adv.auto_done = true;
        use adv::model::*;
        let mut p = AdvProject::default();
        let media: Vec<Media> = self.proj.media.clone();
        let m0 = media[0].clone();
        p.w = m0.w.max(16) & !1;
        p.h = m0.h.max(16) & !1;
        p.fps = if m0.fps > 1.0 && m0.fps < 121.0 { m0.fps } else { 30.0 };
        let v1 = p.video_tracks().last().unwrap();
        let v2 = p.video_tracks().next().unwrap();
        let len0 = m0.dur.min(5.0);
        let id = p.new_id();
        let mut c0 = AClip { id, src: Src::Media(m0.clone()), start: 0.0, inp: 0.0, out: len0, ..Default::default() };
        adv::presets::apply(&mut c0, adv::presets::Preset::KenBurns);
        c0.anim_mut("rot").add_key(0.0, 0.0);
        c0.anim_mut("rot").add_key(len0, 6.0);
        p.tracks[v1].clips.push(c0);
        if let Some(m1) = media.get(1).cloned() {
            let id = p.new_id();
            let mut c1 = AClip { id, src: Src::Media(m1.clone()), start: len0, inp: 0.0, out: m1.dur.min(4.0), trans_in: Some(Trans::default()), ..Default::default() };
            c1.anim_mut("temp").v = 0.6;
            c1.anim_mut("sat").v = 1.3;
            c1.masks.push(Mask { shape: MaskShape::Ellipse, mode: MaskMode::Blur, on: true, ..Default::default() });
            p.tracks[v1].clips.push(c1);
        }
        let id = p.new_id();
        let mut tt = AClip { id, src: Src::Title(Title { text: "Prism Studio\nขั้นสูง".into(), size: 9.0, outline: 3.0, ..Default::default() }), start: 0.5, inp: 0.0, out: 3.0, ..Default::default() };
        tt.anim_mut("y").v = 30.0;
        adv::presets::apply(&mut tt, adv::presets::Preset::PopIn);
        p.tracks[v2].clips.push(tt);
        let variant = std::env::var("PRISM_ADV_VARIANT").unwrap_or_default();
        if variant == "2" || variant == "3" {
            // green screen keyed in the advanced editor, reversed + speed ramp, circle cut, Screen blend
            let green = media.iter().find(|m| m.name().contains("green")).cloned().unwrap_or(m0.clone());
            let other = media.iter().find(|m| m.path != green.path).cloned();
            p.tracks[v1].clips.clear();
            p.tracks[v2].clips.clear();
            if variant == "3" {
                p.bg = [0, 0, 0, 0];
            } else if let Some(o) = other {
                let id = p.new_id();
                p.tracks[v1].clips.push(AClip { id, src: Src::Media(o.clone()), start: 0.0, inp: 0.0, out: o.dur.min(4.0), ..Default::default() });
            }
            let id = p.new_id();
            let mut g = AClip { id, src: Src::Media(green.clone()), start: 0.0, inp: 0.5, out: green.dur.min(5.0), reverse: variant == "2", ..Default::default() };
            g.key.mode = KeyMode::Chroma;
            let (w, h) = (320u32, 180u32);
            g.key.color = media::grab_vf(&green.path, 1.0, false, "", w, h).and_then(|px| media::detect_screen(&px, w, h)).unwrap_or([0, 255, 0]);
            g.key.picked = true;
            if variant == "2" {
                let sp = g.anim_mut("speed");
                sp.add_key(0.0, 100.0);
                sp.add_key(1.5, 250.0);
                g.masks.push(Mask { shape: MaskShape::Ellipse, mode: MaskMode::Cut, on: true, ..Default::default() });
                g.anim_mut("m0.w").v = 70.0;
                g.anim_mut("m0.h").v = 90.0;
                g.anim_mut("m0.feather").v = 10.0;
                g.blend = Blend::Screen;
            } else {
                adv::presets::apply(&mut g, adv::presets::Preset::SlideInLeft);
            }
            p.tracks[v2].clips.push(g);
        }
        self.adv.load(p);
        let first = self.adv.p.tracks.iter().flat_map(|t| t.clips.iter()).next().map(|c| c.id);
        self.adv.sel = first.into_iter().collect();
        if let Ok(t) = std::env::var("PRISM_ADV_T") {
            self.adv.playhead = t.parse().unwrap_or(0.0);
        }
        if let Ok(t) = std::env::var("PRISM_ADV_TAB") {
            self.adv.tab = t.parse().unwrap_or(0);
        }
        if std::env::var("PRISM_ADV_GRAPH").is_ok() {
            self.adv.bottom = 1;
            self.adv.graph.fit_once = true;
        }
        if std::env::var("PRISM_ADV_PLAY").is_ok() {
            self.adv.play();
        }
        if let Ok(f) = std::env::var("PRISM_ADV_EXPORT") {
            let p = PathBuf::from(f);
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
            self.adv.p.export.fmt = match ext.as_str() { "gif" => Fmt::Gif, "webm" => Fmt::WebmAlpha, "mov" => Fmt::MovAlpha, "webp" => Fmt::Webp, "mp3" => Fmt::Mp3, _ => Fmt::Mp4 };
            self.adv_export(Some(p));
        }
        let _ = ctx;
    }
}

/// PRISM_ADV_LOG: how long each UI frame takes and the gap since the previous one
struct UiTimer(Instant);
impl Drop for UiTimer {
    fn drop(&mut self) {
        if crate::log_on() {
            static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
            let mut l = LAST.lock().unwrap();
            let gap = l.map(|p| self.0.duration_since(p).as_secs_f32() * 1e3).unwrap_or(0.0);
            *l = Some(self.0);
            eprintln!("UIFRAME work {:.1} ms gap {:.1} ms", self.0.elapsed().as_secs_f32() * 1e3, gap);
        }
    }
}

/// PRISM_ADV_LOG set? (read once)
pub fn log_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PRISM_ADV_LOG").is_ok())
}
