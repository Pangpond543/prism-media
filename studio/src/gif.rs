//! GIF studio: video/GIF → frames, frame-level editing (delete, reorder, per-frame delay, reverse,
//! boomerang, captions), and palette-tuned export to GIF / WebP / APNG / MP4.
use crate::inspector::gif_controls;
use crate::media::{self, cmd, ffmpeg};
use crate::project::*;
use crate::render::{self, Job};
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2};
use prism_shell::{icons, shell::*, t, theme::*, widgets::*};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Out {
    Toast(String, bool),
    Import,
}

struct Frame {
    tex: TextureHandle,
    file: PathBuf,
    delay: u32, // ms
    on: bool,
}

enum Load {
    Frame(usize, usize, Vec<u8>),
    Done(PathBuf),
}

pub struct GifStudio {
    pub src: Option<Media>,
    start: f64,
    len: f64,
    crop: Option<[u32; 4]>,
    frames: Vec<Frame>,
    order: Vec<usize>,
    dir: Option<PathBuf>,
    loaded_key: String,
    sel: BTreeSet<usize>,
    anchor: usize,
    cur: usize,
    playing: bool,
    last: Instant,
    opt: GifOpt,
    fmt: Fmt,
    top: String,
    bottom: String,
    cap_size: f32,
    cap_color: [u8; 4],
    loading: Option<Receiver<Load>>,
    load_dir: Option<PathBuf>,
    job: Arc<Mutex<Job>>,
    delay_edit: u32,
    pending: Vec<(usize, usize, Vec<u8>)>,
    want_load: bool,
    auto_done: bool,
    pub request_export: bool,
}

impl Default for GifStudio {
    fn default() -> Self {
        Self {
            src: None,
            start: 0.0,
            len: 5.0,
            crop: None,
            frames: vec![],
            order: vec![],
            dir: None,
            loaded_key: String::new(),
            sel: BTreeSet::new(),
            anchor: 0,
            cur: 0,
            playing: true,
            last: Instant::now(),
            opt: GifOpt { width: 480, ..Default::default() },
            fmt: Fmt::Gif,
            top: String::new(),
            bottom: String::new(),
            cap_size: 10.0,
            cap_color: [255, 255, 255, 255],
            loading: None,
            load_dir: None,
            job: Default::default(),
            delay_edit: 100,
            pending: vec![],
            want_load: false,
            auto_done: false,
            request_export: false,
        }
    }
}

impl GifStudio {
    pub fn set_source(&mut self, m: Media, start: f64, len: f64, crop: Option<[u32; 4]>) {
        self.start = start;
        self.len = len.max(0.1);
        self.crop = crop;
        if m.is_gif && m.fps > 0.0 && m.fps <= 50.0 {
            self.opt.fps = m.fps.round() as f32;
        }
        self.src = Some(m);
        self.want_load = true;
    }

    fn src_key(&self) -> String {
        format!("{:?}|{:.3}|{:.3}|{:?}|{}|{}", self.src.as_ref().map(|m| m.path.clone()), self.start, self.len, self.crop, self.opt.fps, self.opt.width)
    }

    fn frame_size(&self) -> (u32, u32) {
        let m = self.src.as_ref().unwrap();
        let (sw, sh) = match self.crop {
            Some([_, _, w, h]) => (w, h),
            None => (m.w.max(2), m.h.max(2)),
        };
        let w = if self.opt.width == 0 { sw.min(1280) } else { self.opt.width.min(1920) };
        let h = (sh as f64 * w as f64 / sw as f64).round() as u32;
        (w.max(2) & !1, h.max(2) & !1)
    }

    fn start_load(&mut self, ctx: &egui::Context) {
        let Some(m) = self.src.clone() else { return };
        self.frames.clear();
        self.order.clear();
        self.sel.clear();
        self.cur = 0;
        self.pending.clear();
        let (w, h) = self.frame_size();
        let dir = media::work_dir().join(format!("gif-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
        let _ = std::fs::create_dir_all(&dir);
        if let Some(old) = self.dir.take() {
            let _ = std::fs::remove_dir_all(old);
        }
        self.load_dir = Some(dir.clone());
        self.loaded_key = self.src_key();
        let (tx, rx) = channel();
        self.loading = Some(rx);
        let (start, len, fps, crop) = (self.start, self.len, self.opt.fps.max(1.0), self.crop);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut vf = String::new();
            if let Some([x, y, cw, ch]) = crop {
                vf.push_str(&format!("crop={cw}:{ch}:{x}:{y},"));
            }
            vf.push_str(&format!("fps={fps},scale={w}:{h}:flags=lanczos,format=rgba,split[a][b]"));
            let mut c = cmd(ffmpeg());
            c.args(["-v", "error", "-nostdin"]);
            if m.is_image {
                c.args(["-loop", "1", "-t", &format!("{len:.3}")]);
            } else {
                c.args(["-ss", &format!("{start:.3}"), "-t", &format!("{len:.3}")]);
            }
            c.arg("-i").arg(&m.path).args(["-filter_complex", &format!("[0:v]{vf}"), "-map", "[a]", "-frames:v", "900", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
            c.args(["-map", "[b]", "-frames:v", "900", "-start_number", "0"]).arg(dir.join("f%05d.png"));
            if let Ok(mut ch) = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())) {
                if let Some(mut so) = ch.stdout.take() {
                    let fsz = (w * h * 4) as usize;
                    loop {
                        let mut b = vec![0u8; fsz];
                        if so.read_exact(&mut b).is_err() {
                            break;
                        }
                        if tx.send(Load::Frame(w as usize, h as usize, b)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                }
                let _ = ch.wait();
            }
            let _ = tx.send(Load::Done(dir));
            ctx.request_repaint();
        });
    }

    fn poll_load(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.loading else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                Load::Frame(w, h, px) => self.pending.push((w, h, px)),
                Load::Done(d) => done = Some(d),
            }
        }
        let delay = (1000.0 / self.opt.fps.max(1.0)).round() as u32;
        let dir = self.load_dir.clone().unwrap_or_default();
        for (w, h, px) in self.pending.drain(..) {
            let i = self.frames.len();
            let tex = ctx.load_texture(format!("gf-{}-{i}", dir.display()), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
            self.frames.push(Frame { tex, file: dir.join(format!("f{i:05}.png")), delay, on: true });
            self.order.push(i);
        }
        if let Some(d) = done {
            self.loading = None;
            self.dir = Some(d);
            // keep only frames whose PNG exists
            self.frames.retain(|f| f.file.exists());
            self.order.retain(|i| *i < self.frames.len());
        }
    }

    /// visible sequence (indices into frames), honouring order + on/off
    fn seq(&self) -> Vec<usize> {
        self.order.iter().copied().filter(|i| self.frames.get(*i).is_some_and(|f| f.on)).collect()
    }
    fn play_seq(&self) -> Vec<usize> {
        let mut s = self.seq();
        match self.opt.mode {
            PlayMode::Normal => {}
            PlayMode::Reverse => s.reverse(),
            PlayMode::Boomerang => {
                let mut r: Vec<usize> = s.iter().rev().copied().collect();
                if r.len() > 2 {
                    r.remove(0);
                    r.pop();
                }
                s.extend(r);
            }
        }
        s
    }

    pub fn key(&mut self, k: Key, mods: egui::Modifiers) {
        let n = self.order.len();
        match k {
            Key::Space => self.playing = !self.playing,
            Key::ArrowRight if n > 0 => {
                self.playing = false;
                self.cur = (self.cur + 1) % n;
                self.sel = [self.cur].into();
            }
            Key::ArrowLeft if n > 0 => {
                self.playing = false;
                self.cur = (self.cur + n - 1) % n;
                self.sel = [self.cur].into();
            }
            Key::Delete => self.toggle_sel(false),
            Key::A if mods.ctrl => self.sel = (0..n).collect(),
            _ => {}
        }
    }

    fn toggle_sel(&mut self, on: bool) {
        for &p in &self.sel {
            if let Some(&fi) = self.order.get(p) {
                if let Some(f) = self.frames.get_mut(fi) {
                    f.on = on;
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, body: Rect, library: &[Media], clips: &[Clip], sel_clip: Option<usize>) -> Option<Out> {
        let ctx = ui.ctx().clone();
        let mut out = None;
        if self.want_load && self.loading.is_none() {
            self.want_load = false;
            self.start_load(&ctx);
        }
        self.poll_load(&ctx);
        if std::mem::take(&mut self.request_export) && self.loading.is_none() && !self.seq().is_empty() && !self.job.lock().unwrap().running {
            if let Some(e) = self.export(&ctx, None) {
                out = Some(Out::Toast(e, false));
            }
        }
        if self.loading.is_none() && !self.frames.is_empty() && !self.auto_done {
            self.auto_done = true;
            if let Ok(p) = std::env::var("PRISM_GIF_EXPORT") {
                self.top = "PRISM".into();
                self.bottom = "สวัสดี GIF".into();
                if let Some(f) = self.frames.get_mut(3) {
                    f.on = false;
                }
                self.opt.mode = PlayMode::Boomerang;
                self.export(&ctx, Some(PathBuf::from(p)));
            }
        }
        let strip_h = (body.height() * 0.24).clamp(150.0, 210.0);
        let top = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - strip_h - 10.0));
        let lw = 300.0;
        let rw = (body.width() * 0.25).clamp(330.0, 400.0);
        let left = Rect::from_min_max(top.min, Pos2::new(top.left() + lw, top.bottom()));
        let right = Rect::from_min_max(Pos2::new(top.right() - rw, top.top()), top.max);
        let mid = Rect::from_min_max(Pos2::new(left.right() + 10.0, top.top()), Pos2::new(right.left() - 10.0, top.bottom()));
        let strip = Rect::from_min_max(Pos2::new(body.left(), top.bottom() + 10.0), body.max);
        // ---------------- left: source + frame tools
        glass(ui.painter(), left, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(left.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt("gif-left").auto_shrink([false, false]).show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            heading(ui, "film", t!("ต้นฉบับ"));
            match &self.src {
                Some(m) => {
                    ui.label(egui::RichText::new(ellipsize(&m.name(), 34)).font(bold(12.5)));
                    caption(ui, format!("{}×{} · {} · {:.0} fps", m.w, m.h, fmt_time(m.dur, true), m.fps));
                }
                None => {
                    caption(ui, t!("เลือกวิดีโอหรือ GIF เพื่อเริ่ม"));
                }
            }
            ui.horizontal_wrapped(|ui| {
                if pill(ui, Some("folder"), t!("เลือกไฟล์"), Kind::Secondary).clicked() {
                    out = Some(Out::Import);
                }
                if let Some(c) = sel_clip.and_then(|i| clips.get(i)) {
                    if pill(ui, Some("film"), t!("ใช้คลิปที่เลือก"), Kind::Ghost).on_hover_text(c.media.name()).clicked() {
                        let m = c.media.clone();
                        self.set_source(m, c.inp, (c.out - c.inp).min(30.0), c.crop);
                    }
                }
            });
            if !library.is_empty() {
                let cur = self.src.as_ref().map(|m| m.path.clone());
                egui::ComboBox::from_id_salt("gif-lib").width(ui.available_width() - 6.0).selected_text(t!("จากคลังสื่อ…")).show_ui(ui, |ui| {
                    for m in library.iter().filter(|m| m.has_video) {
                        if ui.selectable_label(Some(&m.path) == cur.as_ref(), m.name()).clicked() {
                            self.set_source(m.clone(), 0.0, m.dur.min(6.0), None);
                        }
                    }
                });
            }
            if let Some(m) = self.src.clone() {
                let maxd = m.dur.max(0.1);
                let mut st = self.start as f32;
                if slider_row(ui, t!("เริ่มที่"), &mut st, 0.0..=(maxd as f32 - 0.1).max(0.0), " s", 2) {
                    self.start = st as f64;
                }
                let mut ln = self.len as f32;
                if slider_row(ui, t!("ความยาว"), &mut ln, 0.1..=((maxd - self.start).max(0.1) as f32).min(60.0), " s", 2) {
                    self.len = ln as f64;
                }
                slider_row(ui, t!("FPS โหลด"), &mut self.opt.fps, 1.0..=50.0, "", 0);
                ui.horizontal_wrapped(|ui| {
                    row_label(ui, t!("ความกว้าง"));
                    for w in [0u32, 240, 320, 480, 640, 800] {
                        let l = if w == 0 { t!("เดิม").to_string() } else { w.to_string() };
                        if chip(ui, &l, self.opt.width == w).clicked() {
                            self.opt.width = w;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    row_label(ui, t!("ครอป"));
                    for (l, a) in [("—", 0.0f32), ("1:1", 1.0), ("16:9", 16.0 / 9.0), ("9:16", 9.0 / 16.0), ("4:5", 0.8)] {
                        let on = match (self.crop, a) {
                            (None, a) => a == 0.0,
                            (Some([_, _, w, h]), a) => a > 0.0 && ((w as f32 / h as f32) - a).abs() < 0.02,
                        };
                        if chip(ui, l, on).clicked() {
                            self.crop = if a == 0.0 {
                                None
                            } else {
                                let (w, h) = (m.w as f32, m.h as f32);
                                let (mut cw, mut ch) = (w, w / a);
                                if ch > h {
                                    ch = h;
                                    cw = h * a;
                                }
                                let (cw, ch) = (cw as u32 & !1, ch as u32 & !1);
                                Some([((m.w - cw) / 2) & !1, ((m.h - ch) / 2) & !1, cw, ch])
                            };
                        }
                    }
                });
                let stale = self.src_key() != self.loaded_key;
                let busy = self.loading.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    if pill(ui, Some("refresh"), if busy { t!("กำลังโหลดเฟรม…") } else { t!("โหลดเฟรมใหม่") }, if stale { Kind::Primary } else { Kind::Secondary }).clicked() {
                        self.start_load(&ctx);
                    }
                });
                if stale && !busy {
                    caption(ui, t!("ตั้งค่าต้นฉบับเปลี่ยน — กดโหลดเฟรมใหม่"));
                }
            }
            ui.add_space(8.0);
            heading(ui, "layers", t!("จัดการเฟรม"));
            let n_on = self.seq().len();
            caption(ui, t!("{} เฟรม (ใช้งาน {}) · เลือก {}", self.order.len(), n_on, self.sel.len()));
            ui.horizontal_wrapped(|ui| {
                if pill(ui, Some("trash"), t!("ลบที่เลือก"), Kind::Secondary).on_hover_text("Delete").clicked() {
                    self.toggle_sel(false);
                }
                if pill(ui, Some("undo"), t!("คืนที่เลือก"), Kind::Ghost).clicked() {
                    self.toggle_sel(true);
                }
                if pill(ui, Some("check"), t!("เก็บเฉพาะที่เลือก"), Kind::Ghost).clicked() && !self.sel.is_empty() {
                    for (p, &fi) in self.order.iter().enumerate() {
                        self.frames[fi].on = self.sel.contains(&p);
                    }
                }
                if pill(ui, Some("copy"), t!("ทำซ้ำเฟรม"), Kind::Ghost).clicked() {
                    let mut add = 0;
                    for &p in self.sel.clone().iter() {
                        let fi = self.order[p + add];
                        self.order.insert(p + add + 1, fi);
                        add += 1;
                    }
                }
                if pill(ui, Some("reverse"), t!("กลับลำดับ"), Kind::Ghost).clicked() {
                    self.order.reverse();
                }
                if pill(ui, Some("minus"), t!("ลบทุกเฟรมที่ 2"), Kind::Ghost).on_hover_text(t!("ลดจำนวนเฟรมครึ่งหนึ่ง ช่วยให้ไฟล์เล็กลง")).clicked() {
                    let seq = self.seq();
                    for (k, fi) in seq.iter().enumerate() {
                        if k % 2 == 1 {
                            self.frames[*fi].on = false;
                            self.frames[seq[k - 1]].delay += self.frames[*fi].delay;
                        }
                    }
                }
                if pill(ui, Some("refresh"), t!("คืนทั้งหมด"), Kind::Ghost).clicked() {
                    let d = (1000.0 / self.opt.fps.max(1.0)).round() as u32;
                    self.order = (0..self.frames.len()).collect();
                    for f in &mut self.frames {
                        f.on = true;
                        f.delay = d;
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, t!("หน่วงเฟรม"));
                ui.add(egui::DragValue::new(&mut self.delay_edit).range(10..=10000).suffix(" ms"));
                if small_btn(ui, t!("ใส่ที่เลือก")) {
                    for &p in &self.sel {
                        if let Some(&fi) = self.order.get(p) {
                            self.frames[fi].delay = self.delay_edit;
                        }
                    }
                }
                if small_btn(ui, t!("ทุกเฟรม")) {
                    for f in &mut self.frames {
                        f.delay = self.delay_edit;
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, t!("ปรับเวลา"));
                for (l, k) in [("×0.5", 0.5f32), ("×0.75", 0.75), ("×1.5", 1.5), ("×2", 2.0)] {
                    if chip(ui, l, false).on_hover_text(t!("คูณเวลาหน่วงของทุกเฟรม (มากขึ้น = ช้าลง)")).clicked() {
                        for f in &mut self.frames {
                            f.delay = ((f.delay as f32 * k).round() as u32).clamp(10, 10000);
                        }
                    }
                }
            });
            caption(ui, t!("คลิก = เลือก · Ctrl/Shift = เลือกหลายเฟรม · ดับเบิลคลิก = เปิด/ปิดเฟรม"));
        });
        // ---------------- middle: preview
        glass(ui.painter(), mid, 22);
        let area = Rect::from_min_max(mid.min + Vec2::splat(10.0), Pos2::new(mid.right() - 10.0, mid.bottom() - 52.0));
        // checkerboard
        let p = ui.painter_at(area);
        p.rect_filled(area, CornerRadius::same(14), video_bg());
        let seq = self.play_seq();
        if self.playing && !seq.is_empty() && self.loading.is_none() {
            let pos = seq.iter().position(|&fi| self.order.get(self.cur) == Some(&fi)).unwrap_or(0);
            let fi = seq[pos];
            let d = (self.frames[fi].delay as f32 / self.opt.speed.max(0.05)) as u64;
            let el = self.last.elapsed().as_millis() as u64;
            if el >= d {
                let nxt = seq[(pos + 1) % seq.len()];
                self.cur = self.order.iter().position(|&x| x == nxt).unwrap_or(0);
                self.last = Instant::now();
                ctx.request_repaint_after(Duration::from_millis(d.max(10)));
            } else {
                ctx.request_repaint_after(Duration::from_millis(d - el));
            }
        }
        if let Some(&fi) = self.order.get(self.cur) {
            let f = &self.frames[fi];
            let sz = f.tex.size_vec2();
            let s = (area.width() / sz.x).min(area.height() / sz.y);
            let r = Rect::from_center_size(area.center(), sz * s);
            // tiles for transparency
            let tile = 12.0;
            let mut y = r.top();
            let mut row = 0;
            while y < r.bottom() {
                let mut x = r.left() + if row % 2 == 1 { tile } else { 0.0 };
                while x < r.right() {
                    p.rect_filled(Rect::from_min_max(Pos2::new(x, y), Pos2::new((x + tile).min(r.right()), (y + tile).min(r.bottom()))), CornerRadius::ZERO, rgba(255, 255, 255, 0.10));
                    x += tile * 2.0;
                }
                y += tile;
                row += 1;
            }
            p.image(f.tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if f.on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.35) });
            // caption preview
            let col = Color32::from_rgba_unmultiplied(self.cap_color[0], self.cap_color[1], self.cap_color[2], self.cap_color[3]);
            for (txt, top) in [(&self.top, true), (&self.bottom, false)] {
                if txt.trim().is_empty() {
                    continue;
                }
                let fs = (r.height() * self.cap_size / 100.0).max(8.0);
                let g = p.layout(txt.to_string(), bold(fs), col, r.width() * 0.96);
                let pos = Pos2::new(r.center().x - g.size().x / 2.0, if top { r.top() + r.height() * 0.04 } else { r.bottom() - r.height() * 0.04 - g.size().y });
                let og = p.layout(txt.to_string(), bold(fs), Color32::BLACK, r.width() * 0.96);
                for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
                    p.galley(pos + Vec2::new(dx, dy), og.clone(), Color32::BLACK);
                }
                p.galley(pos, g, col);
            }
        } else if self.loading.is_some() {
            p.text(area.center(), Align2::CENTER_CENTER, t!("กำลังโหลดเฟรม {}…", self.frames.len() + self.pending.len()), bold(15.0), Color32::WHITE);
        } else {
            logo(&p, area.center() - Vec2::new(0.0, 40.0), 72.0);
            p.text(area.center() + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, t!("สตูดิโอ GIF"), bold(18.0), Color32::WHITE);
            p.text(area.center() + Vec2::new(0.0, 46.0), Align2::CENTER_CENTER, t!("ลากวิดีโอหรือ GIF มาวาง หรือกดเลือกไฟล์ทางซ้าย"), font(12.5), rgba(220, 225, 255, 0.7));
        }
        let tr = Rect::from_min_max(Pos2::new(mid.left() + 10.0, mid.bottom() - 46.0), Pos2::new(mid.right() - 10.0, mid.bottom() - 8.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        {
            let ui = &mut c;
            let n = self.order.len().max(1);
            if icon_btn(ui, "back", t!("เฟรมก่อนหน้า (←)"), false).clicked() {
                self.playing = false;
                self.cur = (self.cur + n - 1) % n;
                self.sel = [self.cur].into();
            }
            if icon_btn_sized(ui, if self.playing { "pause" } else { "play" }, t!("เล่น / หยุด (Space)"), true, 36.0).clicked() {
                self.playing = !self.playing;
                self.last = Instant::now();
            }
            if icon_btn(ui, "fwd", t!("เฟรมถัดไป (→)"), false).clicked() {
                self.playing = false;
                self.cur = (self.cur + 1) % n;
                self.sel = [self.cur].into();
            }
            ui.add_space(8.0);
            let total: u32 = seq.iter().map(|&fi| self.frames[fi].delay).sum();
            ui.label(egui::RichText::new(format!("{} {}/{}", t!("เฟรม"), self.cur + 1, self.order.len())).font(bold(12.5)));
            caption(ui, format!("· {} · {:.1} fps", fmt_time(total as f64 / 1000.0 / self.opt.speed.max(0.05) as f64, true), if total > 0 { seq.len() as f64 * 1000.0 / total as f64 } else { 0.0 }));
            if let Some(&fi) = self.order.get(self.cur) {
                let f = &mut self.frames[fi];
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(egui::DragValue::new(&mut f.delay).range(10..=10000).suffix(" ms"));
                    caption(ui, t!("หน่วงเฟรมนี้"));
                    let mut on = f.on;
                    if check(ui, &mut on, t!("ใช้เฟรมนี้")).changed() {
                        f.on = on;
                    }
                });
            }
        }
        // ---------------- right: caption + output
        glass(ui.painter(), right, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(right.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt("gif-right").auto_shrink([false, false]).show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            heading(ui, "text", t!("แคปชัน"));
            ui.add(egui::TextEdit::singleline(&mut self.top).hint_text(t!("ข้อความด้านบน")).desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut self.bottom).hint_text(t!("ข้อความด้านล่าง")).desired_width(f32::INFINITY));
            slider_row(ui, t!("ขนาด"), &mut self.cap_size, 3.0..=25.0, "%", 1);
            ui.horizontal(|ui| {
                row_label(ui, t!("สี"));
                let mut col = Color32::from_rgba_unmultiplied(self.cap_color[0], self.cap_color[1], self.cap_color[2], self.cap_color[3]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend).changed() {
                    self.cap_color = col.to_srgba_unmultiplied();
                }
            });
            ui.add_space(8.0);
            heading(ui, "upload", t!("ส่งออก"));
            ui.horizontal_wrapped(|ui| {
                for f in [Fmt::Gif, Fmt::Webp, Fmt::Apng, Fmt::Mp4] {
                    let l = match f {
                        Fmt::Gif => "GIF",
                        Fmt::Webp => "WebP",
                        Fmt::Apng => "APNG",
                        _ => "MP4",
                    };
                    if chip(ui, l, self.fmt == f).clicked() {
                        self.fmt = f;
                    }
                }
            });
            let fps_before = (self.opt.fps, self.opt.width);
            gif_controls(ui, &mut self.opt, self.fmt == Fmt::Gif);
            if fps_before != (self.opt.fps, self.opt.width) && !self.frames.is_empty() {
                caption(ui, t!("FPS/ความกว้างเปลี่ยน — กดโหลดเฟรมใหม่ทางซ้ายเพื่อใช้ค่าใหม่"));
            }
            ui.add_space(10.0);
            let job = self.job.lock().unwrap().clone();
            if job.running {
                ui.label(egui::RichText::new(t!("กำลังส่งออก {}%", (job.frac * 100.0).round())).font(bold(13.0)));
                let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
                meter(ui.painter(), rr, job.frac);
                if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                    self.job.lock().unwrap().cancel = true;
                }
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                ui.add_enabled_ui(!self.seq().is_empty() && self.loading.is_none(), |ui| {
                    if pill_sized(ui, Some("upload"), t!("ส่งออกภาพเคลื่อนไหว"), Kind::Primary, 38.0).clicked() {
                        if let Some(e) = self.export(&ctx, None) {
                            out = Some(Out::Toast(e, false));
                        }
                    }
                });
                match &job.done {
                    Some(Ok(p)) => {
                        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                        ui.label(egui::RichText::new(t!("✓ ส่งออกเสร็จ ({})", fmt_bytes(size))).color(OK));
                        caption(ui, ellipsize(&p.to_string_lossy(), 60));
                        ui.horizontal(|ui| {
                            if pill(ui, Some("play"), t!("เปิดดู"), Kind::Secondary).clicked() {
                                let _ = std::process::Command::new("explorer").arg(p).spawn();
                            }
                            if pill(ui, Some("folder"), t!("เปิดโฟลเดอร์"), Kind::Ghost).clicked() {
                                reveal(p);
                            }
                        });
                    }
                    Some(Err(e)) if e != "cancel" => {
                        ui.label(egui::RichText::new(t!("ส่งออกไม่สำเร็จ")).color(DANGER));
                        caption(ui, e.clone());
                    }
                    _ => {}
                }
            }
        });
        // ---------------- bottom: frame strip
        self.strip(ui, strip);
        out
    }

    fn strip(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let inner = r.shrink2(Vec2::new(12.0, 10.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        heading(&mut c, "layers", t!("เฟรม"));
        let th_h = (inner.height() - 46.0).max(40.0);
        let mods = ui.ctx().input(|i| i.modifiers);
        let mut click: Option<(usize, bool)> = None;
        egui::ScrollArea::horizontal().id_salt("gif-strip").auto_shrink([false, false]).show(&mut c, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (pos, &fi) in self.order.iter().enumerate() {
                    let f = &self.frames[fi];
                    let sz = f.tex.size_vec2();
                    let w = (sz.x / sz.y * (th_h - 18.0)).clamp(30.0, 200.0);
                    let (rr, resp) = ui.allocate_exact_size(Vec2::new(w, th_h), Sense::click());
                    if !ui.is_rect_visible(rr) {
                        continue;
                    }
                    let img = Rect::from_min_size(rr.min, Vec2::new(w, th_h - 18.0));
                    ui.painter().rect_filled(img, CornerRadius::same(8), video_bg());
                    ui.painter().image(f.tex.id(), img.shrink(1.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if f.on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.22) });
                    if !f.on {
                        icons::paint(ui, img, "x", 22.0, DANGER);
                    }
                    let selected = self.sel.contains(&pos);
                    if pos == self.cur {
                        ui.painter().rect_stroke(img.expand(1.0), CornerRadius::same(9), Stroke::new(2.5, GRAD[2]), egui::StrokeKind::Outside);
                    } else if selected {
                        ui.painter().rect_stroke(img.expand(1.0), CornerRadius::same(9), Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
                    }
                    if selected {
                        ui.painter().rect_filled(img, CornerRadius::same(8), rgba(124, 140, 255, 0.22));
                    }
                    ui.painter().text(Pos2::new(rr.left() + 2.0, rr.bottom() - 8.0), Align2::LEFT_CENTER, format!("{}", pos + 1), bold(10.5), ink2());
                    ui.painter().text(Pos2::new(rr.right() - 2.0, rr.bottom() - 8.0), Align2::RIGHT_CENTER, format!("{}ms", f.delay), font(10.0), ink3());
                    if resp.double_clicked() {
                        click = Some((pos, true));
                    } else if resp.clicked() {
                        click = Some((pos, false));
                    }
                }
                if self.order.is_empty() {
                    ui.label(egui::RichText::new(t!("ยังไม่มีเฟรม")).color(ink3()));
                }
            });
        });
        if let Some((pos, dbl)) = click {
            self.playing = false;
            self.cur = pos;
            if dbl {
                let fi = self.order[pos];
                self.frames[fi].on = !self.frames[fi].on;
            } else if mods.shift {
                let (a, b) = (self.anchor.min(pos), self.anchor.max(pos));
                self.sel = (a..=b).collect();
            } else if mods.ctrl {
                if !self.sel.remove(&pos) {
                    self.sel.insert(pos);
                }
                self.anchor = pos;
            } else {
                self.sel = [pos].into();
                self.anchor = pos;
            }
        }
    }

    fn export(&mut self, ctx: &egui::Context, forced: Option<PathBuf>) -> Option<String> {
        let m = self.src.clone()?;
        let seq = self.play_seq();
        if seq.is_empty() {
            return Some(t!("ไม่มีเฟรมให้ส่งออก").to_string());
        }
        let ext = match self.fmt {
            Fmt::Gif => "gif",
            Fmt::Webp => "webp",
            Fmt::Apng => "png",
            _ => "mp4",
        };
        let stem = m.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "prism".into());
        let mut dlg = rfd::FileDialog::new().add_filter(ext.to_uppercase(), &[ext]).set_file_name(format!("{stem}.{ext}"));
        if let Some(d) = m.path.parent() {
            dlg = dlg.set_directory(d);
        }
        let mut outp = forced.or_else(|| dlg.save_file())?;
        if outp.extension().is_none() {
            outp.set_extension(ext);
        }
        if media::same_file(&outp, &m.path) {
            return Some(t!("ห้ามบันทึกทับไฟล์ต้นฉบับ").to_string());
        }
        // concat list with per-frame durations
        let dir = self.dir.clone()?;
        let list = dir.join("list.ffconcat");
        let mut s = String::from("ffconcat version 1.0\n");
        let sp = self.opt.speed.max(0.05);
        let mut total = 0.0;
        for &fi in &seq {
            let f = &self.frames[fi];
            let d = (f.delay as f32 / sp / 1000.0).max(0.02);
            total += d as f64;
            s.push_str(&format!("file '{}'\nduration {:.3}\n", f.file.file_name().unwrap().to_string_lossy(), d));
        }
        s.push_str(&format!("file '{}'\n", self.frames[*seq.last().unwrap()].file.file_name().unwrap().to_string_lossy()));
        if std::fs::write(&list, s).is_err() {
            return Some("write failed".into());
        }
        let (_w, h) = self.frames.first().map(|f| (f.tex.size()[0] as u32, f.tex.size()[1] as u32)).unwrap_or((2, 2));
        let mut vf: Vec<String> = vec![];
        let fontp = media::font_file();
        let esc = |p: &std::path::Path| format!("'{}'", p.to_string_lossy().replace('\\', "/").replace(':', "\\:"));
        for (k, (txt, top)) in [(&self.top, true), (&self.bottom, false)].iter().enumerate() {
            if txt.trim().is_empty() {
                continue;
            }
            let tf = media::work_dir().join(format!("gifcap-{k}.txt"));
            let _ = std::fs::write(&tf, txt.as_str());
            let fs = (h as f32 * self.cap_size / 100.0).max(8.0);
            let y = if *top { format!("h*0.04") } else { format!("h-text_h-h*0.04") };
            vf.push(format!(
                "drawtext=expansion=none:fontfile={}:textfile={}:fontsize={:.0}:fontcolor=0x{:02X}{:02X}{:02X}@{:.2}:borderw={:.0}:bordercolor=black:x=(w-text_w)/2:y={y}",
                esc(&fontp),
                esc(&tf),
                fs,
                self.cap_color[0],
                self.cap_color[1],
                self.cap_color[2],
                self.cap_color[3] as f32 / 255.0,
                (fs * 0.07).max(1.0)
            ));
        }
        let g = &self.opt;
        let mut a: Vec<String> = vec!["-hide_banner".into(), "-y".into(), "-nostdin".into(), "-progress".into(), "pipe:1".into(), "-nostats".into()];
        a.extend(["-f".into(), "concat".into(), "-safe".into(), "0".into(), "-i".into(), list.to_string_lossy().to_string()]);
        let pre = if vf.is_empty() { String::new() } else { vf.join(",") + "," };
        match self.fmt {
            Fmt::Gif => {
                let stats = match g.stats {
                    Stats::Full => "full",
                    Stats::Diff => "diff",
                    Stats::Single => "single",
                };
                let mut pu = format!("paletteuse=dither={}:diff_mode=rectangle", g.dither.id());
                if g.dither == Dither::Bayer {
                    pu.push_str(&format!(":bayer_scale={}", g.bayer.min(5)));
                }
                if g.stats == Stats::Single {
                    pu.push_str(":new=1");
                }
                if g.transparent {
                    pu.push_str(&format!(":alpha_threshold={}", g.alpha_threshold.min(255)));
                }
                a.extend([
                    "-filter_complex".into(),
                    format!("[0:v]{pre}split[a][b];[a]palettegen=max_colors={}:stats_mode={stats}:reserve_transparent={}[p];[b][p]{pu}[o]", g.colors.clamp(2, 256), g.transparent as u8),
                    "-map".into(),
                    "[o]".into(),
                    "-fps_mode".into(),
                    "vfr".into(),
                    "-loop".into(),
                    g.loops.to_string(),
                ]);
            }
            Fmt::Webp => {
                a.extend(["-vf".into(), format!("{pre}format={}", if g.transparent { "yuva420p" } else { "yuv420p" }), "-fps_mode".into(), "vfr".into()]);
                a.extend(["-c:v".into(), "libwebp_anim".into(), "-quality".into(), "80".into(), "-loop".into(), g.loops.max(0).to_string()]);
            }
            Fmt::Apng => {
                a.extend(["-vf".into(), format!("{pre}format=rgba"), "-fps_mode".into(), "vfr".into(), "-plays".into(), g.loops.max(0).to_string(), "-f".into(), "apng".into()]);
            }
            _ => {
                a.extend([
                    "-vf".into(),
                    format!("{pre}fps={},scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p", g.fps.max(1.0)),
                    "-c:v".into(),
                    "libx264".into(),
                    "-crf".into(),
                    "18".into(),
                    "-movflags".into(),
                    "+faststart".into(),
                ]);
            }
        }
        a.push(outp.to_string_lossy().to_string());
        render::run(a, outp, total, self.job.clone(), ctx.clone());
        None
    }
}

fn small_btn(ui: &mut Ui, s: &str) -> bool {
    let g = ui.painter().layout_no_wrap(s.to_string(), font(11.5), ACCENT);
    let (r, resp) = ui.allocate_exact_size(g.size() + Vec2::new(14.0, 8.0), Sense::click());
    ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() { hover_fill() } else { track() });
    ui.painter().galley(r.center() - g.size() / 2.0, g, ACCENT);
    resp.clicked()
}
