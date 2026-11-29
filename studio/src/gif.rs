//! GIF studio: video/GIF/pictures → frames, frame-level editing (delete, reorder by drag, per-frame
//! delay, reverse, boomerang, captions, undo), joining several files into one GIF, stickers / GIFs
//! layered on top, and palette-tuned export to GIF / WebP / APNG / MP4.
use crate::inspector::gif_controls;
use crate::media::{self, cmd, ffmpeg};
use crate::project::*;
use crate::render::{self, Job};
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Key, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2};
use prism_shell::{icons, shell::*, t, theme::*, widgets::*};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// queue marker: insert right after the previous inserted file
const AFTER_LAST: usize = usize::MAX;

pub enum Out {
    Toast(String, bool),
    Import,
}

struct Frame {
    tex: TextureHandle,
    file: PathBuf,
    delay: u32, // ms
    on: bool,
    seg: usize,
}

/// One file joined into the GIF (the first one sets the canvas size).
#[derive(Clone)]
struct Seg {
    m: Media,
    start: f64,
    len: f64,
    crop: Option<[u32; 4]>,
    /// pictures: one frame shown this long (ms)
    still_ms: u32,
}

enum Load {
    Frame(usize, usize, usize, Vec<u8>),
    Done(PathBuf),
}

/// A picture / GIF / video layered over the frames.
#[derive(Clone)]
struct Sticker {
    name: String,
    tex: Vec<TextureHandle>,
    px: Arc<Vec<Vec<u8>>>,
    w: u32,
    h: u32,
    fps: f32,
    x: f32,     // centre, 0..1 of the canvas
    y: f32,
    scale: f32, // width as a fraction of the canvas width
    opacity: f32,
    start: usize, // first frame (position in the sequence) it shows on
    /// last frame it shows on (usize::MAX = to the end)
    end: usize,
    looped: bool,
    hidden: bool,
}

/// What a picked video range is for.
#[derive(Clone, Copy, PartialEq)]
enum RangeFor {
    /// join into the GIF (None = at the end, AFTER_LAST = after the previous inserted file)
    Join(Option<usize>),
    /// layer it over the frames
    Layer,
    /// re-cut joined file k (its frames are replaced in place)
    Replace(usize),
    /// the main source (start / length, then reload)
    Main,
}

/// "Cut a part of a video" dialog: one per picked video, shown one after another.
struct RangePick {
    m: Media,
    for_: RangeFor,
    start: f64,
    len: f64,
    gen: u64,
    /// start / end thumbnails: (time, texture)
    tex: [Option<(f64, Option<TextureHandle>)>; 2],
    /// where a join goes (kept when switching between join / layer)
    at: Option<usize>,
    busy: [bool; 2],
    /// which part of the range bar is being dragged: 0 start, 1 end, 2 whole range (+ start, len at press)
    drag: Option<(u8, f64, f64)>,
}

#[derive(Clone)]
struct Snap {
    order: Vec<usize>,
    state: Vec<(bool, u32)>,
}

pub struct GifStudio {
    pub src: Option<Media>,
    start: f64,
    len: f64,
    crop: Option<[u32; 4]>,
    segs: Vec<Seg>,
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
    /// where arriving frames go in `order` (None = the end)
    load_insert: Option<usize>,
    /// where the last inserted file ended (for AFTER_LAST)
    last_ins_end: Option<usize>,
    queue: Vec<(Seg, Option<usize>)>,
    job: Arc<Mutex<Job>>,
    delay_edit: u32,
    pending: Vec<(usize, usize, usize, Vec<u8>)>,
    want_load: bool,
    auto_done: bool,
    pub request_export: bool,
    fill: bool,
    still_ms: u32,
    stickers: Vec<Sticker>,
    st_sel: Option<usize>,
    st_loading: Option<Receiver<Result<(String, u32, u32, f32, Vec<Vec<u8>>), String>>>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    clip: Vec<usize>,
    strip_zoom: f32,
    strip_scroll: f32,
    pv_zoom: f32,
    pv_pan: Vec2,
    drag_frames: Option<Vec<usize>>,
    drag_sticker: Option<(usize, Vec2)>,
    /// band select in the strip: (content x where it started, selection kept from before)
    band: Option<(f32, BTreeSet<usize>)>,
    range_q: Vec<RangePick>,
    range_gen: u64,
    range_tx: std::sync::mpsc::Sender<(u64, usize, f64, u32, u32, Vec<u8>)>,
    range_rx: Receiver<(u64, usize, f64, u32, u32, Vec<u8>)>,
}

impl Default for GifStudio {
    fn default() -> Self {
        let (range_tx, range_rx) = channel();
        Self {
            src: None,
            start: 0.0,
            len: 5.0,
            crop: None,
            segs: vec![],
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
            load_insert: None,
            last_ins_end: None,
            queue: vec![],
            job: Default::default(),
            delay_edit: 100,
            pending: vec![],
            want_load: false,
            auto_done: false,
            request_export: false,
            fill: false,
            still_ms: 500,
            stickers: vec![],
            st_sel: None,
            st_loading: None,
            undo: vec![],
            redo: vec![],
            clip: vec![],
            strip_zoom: 1.0,
            strip_scroll: 0.0,
            pv_zoom: 1.0,
            pv_pan: Vec2::ZERO,
            drag_frames: None,
            drag_sticker: None,
            band: None,
            range_q: vec![],
            range_gen: 0,
            range_tx,
            range_rx,
        }
    }
}

fn ext_all() -> Vec<&'static str> {
    let mut v: Vec<&str> = media::VIDEO_EXT.to_vec();
    v.extend(media::IMAGE_EXT);
    v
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
        self.segs.clear();
        self.stickers.clear();
        self.st_sel = None;
        self.undo.clear();
        self.redo.clear();
        self.want_load = true;
    }

    /// A file dropped on the GIF studio: the first one starts a GIF, later ones are joined at the end.
    pub fn drop_media(&mut self, m: Media) -> Option<String> {
        if self.src.is_none() || self.frames.is_empty() && self.loading.is_none() {
            let len = m.dur.min(6.0);
            self.set_source(m, 0.0, len, None);
            None
        } else if Self::wants_cut(&m) || !self.range_q.is_empty() {
            self.ask_range(m, RangeFor::Join(None));
            None
        } else {
            self.append(m, None);
            Some(t!("ต่อท้ายแล้ว").to_string())
        }
    }

    /// videos get the "cut a part" dialog; pictures and GIFs are joined whole
    fn wants_cut(m: &Media) -> bool {
        !m.is_image && !m.is_gif && m.dur > 0.3
    }

    fn ask_range(&mut self, m: Media, for_: RangeFor) {
        let (start, len) = match for_ {
            RangeFor::Replace(k) => self.segs.get(k).map(|s| (s.start, s.len)).unwrap_or((0.0, m.dur.min(10.0))),
            RangeFor::Main => (self.start, self.len),
            _ => (0.0, m.dur.min(if for_ == RangeFor::Layer { 6.0 } else { 10.0 })),
        };
        self.range_gen += 1;
        let at = if let RangeFor::Join(a) = for_ { a } else { None };
        self.range_q.push(RangePick { m, for_, start, len: len.max(0.05), gen: self.range_gen, tex: [None, None], busy: [false; 2], drag: None, at });
    }

    /// apply the dialog's choice for the first queued range
    fn confirm_range(&mut self, ctx: &egui::Context) {
        if self.range_q.is_empty() {
            return;
        }
        let r = self.range_q.remove(0);
        let seg = Seg { m: r.m.clone(), start: r.start, len: r.len, crop: None, still_ms: self.still_ms };
        match r.for_ {
            RangeFor::Join(at) => {
                self.snap();
                self.queue.push((seg, at));
            }
            RangeFor::Layer => {
                self.add_sticker_media(r.m, Some((r.start, r.len)), ctx);
            }
            RangeFor::Replace(k) => {
                self.snap();
                let frames = &self.frames;
                let p = self.order.iter().position(|i| frames.get(*i).is_some_and(|f| f.seg == k)).unwrap_or(self.order.len());
                self.order.retain(|i| frames.get(*i).is_some_and(|f| f.seg != k));
                self.sel.clear();
                self.queue.push((seg, Some(p)));
            }
            RangeFor::Main => {
                self.start = r.start;
                self.len = r.len;
                self.start_load(ctx);
            }
        }
    }

    /// skip the first queued range; a following "after the previous file" item takes its place
    fn skip_range(&mut self) {
        if self.range_q.is_empty() {
            return;
        }
        let r = self.range_q.remove(0);
        if let (RangeFor::Join(Some(p)), Some(next)) = (r.for_, self.range_q.first_mut()) {
            if p != AFTER_LAST && next.for_ == RangeFor::Join(Some(AFTER_LAST)) {
                next.for_ = RangeFor::Join(Some(p));
            }
        }
    }

    fn append(&mut self, m: Media, at: Option<usize>) {
        let len = if m.is_image { 0.0 } else { m.dur.min(10.0) };
        let seg = Seg { m, start: 0.0, len, crop: None, still_ms: self.still_ms };
        self.snap();
        self.queue.push((seg, at));
    }

    fn main_seg(&self) -> Option<Seg> {
        self.src.clone().map(|m| Seg { m, start: self.start, len: self.len, crop: self.crop, still_ms: self.still_ms })
    }

    fn src_key(&self) -> String {
        format!("{:?}|{:.3}|{:.3}|{:?}|{}|{}|{}", self.src.as_ref().map(|m| m.path.clone()), self.start, self.len, self.crop, self.opt.fps, self.opt.width, self.fill)
    }

    fn frame_size(&self) -> (u32, u32) {
        let Some(m) = self.src.as_ref() else { return (480, 270) };
        let (sw, sh) = match self.crop {
            Some([_, _, w, h]) => (w, h),
            None => (m.w.max(2), m.h.max(2)),
        };
        let w = if self.opt.width == 0 { sw.min(1280) } else { self.opt.width.min(1920) };
        let h = (sh as f64 * w as f64 / sw as f64).round() as u32;
        (w.max(2) & !1, h.max(2) & !1)
    }

    // ------------------------------------------------------------------ undo
    fn snapshot(&self) -> Snap {
        Snap { order: self.order.clone(), state: self.frames.iter().map(|f| (f.on, f.delay)).collect() }
    }
    fn snap(&mut self) {
        let s = self.snapshot();
        self.undo.push(s);
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    fn restore(&mut self, s: Snap) {
        self.order = s.order.into_iter().filter(|i| *i < self.frames.len()).collect();
        for (f, (on, d)) in self.frames.iter_mut().zip(s.state) {
            f.on = on;
            f.delay = d;
        }
        self.sel.retain(|p| *p < self.order.len());
        self.cur = self.cur.min(self.order.len().saturating_sub(1));
    }
    fn undo_redo(&mut self, redo: bool) {
        let from = if redo { self.redo.pop() } else { self.undo.pop() };
        if let Some(s) = from {
            let now = self.snapshot();
            if redo {
                self.undo.push(now);
            } else {
                self.redo.push(now);
            }
            self.restore(s);
        }
    }

    // ------------------------------------------------------------------ loading
    fn start_load(&mut self, ctx: &egui::Context) {
        let Some(main) = self.main_seg() else { return };
        // a full reload rebuilds every joined file in order
        let extra: Vec<Seg> = self.segs.iter().skip(1).cloned().collect();
        self.frames.clear();
        self.order.clear();
        self.sel.clear();
        self.cur = 0;
        self.pending.clear();
        self.undo.clear();
        self.redo.clear();
        self.segs = vec![main];
        self.queue = extra.into_iter().map(|s| (s, None)).collect();
        let dir = media::work_dir().join(format!("gif-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
        let _ = std::fs::create_dir_all(&dir);
        if let Some(old) = self.dir.take() {
            let _ = std::fs::remove_dir_all(old);
        }
        self.load_dir = Some(dir.clone());
        self.loaded_key = self.src_key();
        self.load_insert = None;
        self.spawn_load(0, ctx);
    }

    /// decode segment `si` (already in self.segs) into frames appended after the existing ones
    fn spawn_load(&mut self, si: usize, ctx: &egui::Context) {
        let Some(seg) = self.segs.get(si).cloned() else { return };
        let dir = self.load_dir.clone().or_else(|| self.dir.clone()).unwrap_or_else(media::work_dir);
        self.load_dir = Some(dir.clone());
        let (w, h) = self.frame_size();
        let base = self.frames.len();
        let fps = self.opt.fps.max(1.0);
        let fit_main = si == 0;
        let fill = self.fill;
        let (tx, rx) = channel();
        self.loading = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let m = &seg.m;
            let mut vf = String::new();
            if let Some([x, y, cw, ch]) = seg.crop {
                vf.push_str(&format!("crop={cw}:{ch}:{x}:{y},"));
            }
            if !m.is_image {
                vf.push_str(&format!("fps={fps},"));
            }
            if fit_main {
                vf.push_str(&format!("scale={w}:{h}:flags=lanczos,"));
            } else if fill {
                vf.push_str(&format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=lanczos,crop={w}:{h},"));
            } else {
                vf.push_str(&format!("scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,format=rgba,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black@0,"));
            }
            vf.push_str("format=rgba,setsar=1,split[a][b]");
            let max = if m.is_image { 1 } else { 900 };
            let mut c = cmd(ffmpeg());
            c.args(["-v", "error", "-nostdin"]);
            if !m.is_image {
                c.args(["-ss", &format!("{:.3}", seg.start), "-t", &format!("{:.3}", seg.len.max(0.05))]);
            }
            c.arg("-i").arg(&m.path).args(["-filter_complex", &format!("[0:v]{vf}"), "-map", "[a]", "-frames:v", &max.to_string(), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
            c.args(["-map", "[b]", "-frames:v", &max.to_string(), "-start_number", &base.to_string()]).arg(dir.join("f%05d.png"));
            if let Ok(mut ch) = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())) {
                if let Some(mut so) = ch.stdout.take() {
                    let fsz = (w * h * 4) as usize;
                    loop {
                        let mut b = vec![0u8; fsz];
                        if so.read_exact(&mut b).is_err() {
                            break;
                        }
                        if tx.send(Load::Frame(si, w as usize, h as usize, b)).is_err() {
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
        if let Some(rx) = &self.loading {
            let mut done = None;
            while let Ok(m) = rx.try_recv() {
                match m {
                    Load::Frame(s, w, h, px) => self.pending.push((s, w, h, px)),
                    Load::Done(d) => done = Some(d),
                }
            }
            let dir = self.load_dir.clone().unwrap_or_default();
            for (si, w, h, px) in self.pending.drain(..) {
                let i = self.frames.len();
                let delay = match self.segs.get(si) {
                    Some(s) if s.m.is_image => s.still_ms.max(20),
                    _ => (1000.0 / self.opt.fps.max(1.0)).round() as u32,
                };
                let tex = ctx.load_texture(format!("gf-{}-{i}", dir.display()), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR);
                self.frames.push(Frame { tex, file: dir.join(format!("f{i:05}.png")), delay, on: true, seg: si });
                match &mut self.load_insert {
                    Some(p) => {
                        let at = (*p).min(self.order.len());
                        self.order.insert(at, i);
                        *p = at + 1;
                    }
                    None => self.order.push(i),
                }
            }
            if let Some(d) = done {
                self.loading = None;
                self.dir = Some(d);
                // a frame whose picture was not written (decoder stopped early) can't be exported
                let frames = &self.frames;
                self.order.retain(|i| frames.get(*i).is_some_and(|f| f.file.exists()));
                self.last_ins_end = self.load_insert.take();
            }
        }
        // next file waiting to be joined
        if self.loading.is_none() && !self.queue.is_empty() && self.src.is_some() {
            let (seg, at) = self.queue.remove(0);
            self.segs.push(seg);
            self.load_insert = if at == Some(AFTER_LAST) { self.last_ins_end } else { at };
            let si = self.segs.len() - 1;
            self.spawn_load(si, ctx);
        }
        // stickers
        if let Some(rx) = &self.st_loading {
            if let Ok(r) = rx.try_recv() {
                self.st_loading = None;
                match r {
                    Ok((name, w, h, fps, px)) => {
                        let tex = px
                            .iter()
                            .enumerate()
                            .map(|(k, p)| ctx.load_texture(format!("st-{name}-{k}-{}", self.stickers.len()), egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], p), egui::TextureOptions::LINEAR))
                            .collect();
                        let start = self.cur.min(self.order.len().saturating_sub(1));
                        self.stickers.push(Sticker { name, tex, px: Arc::new(px), w, h, fps, x: 0.5, y: 0.5, scale: 0.35, opacity: 1.0, start: if start > 0 { start } else { 0 }, end: usize::MAX, looped: true, hidden: false });
                        self.st_sel = Some(self.stickers.len() - 1);
                    }
                    Err(_) => {}
                }
            }
        }
    }

    fn add_sticker(&mut self, ctx: &egui::Context) -> Option<String> {
        let f = rfd::FileDialog::new().add_filter(t!("ภาพ / GIF / วิดีโอ"), &ext_all()).pick_file()?;
        match media::probe(&f) {
            Ok(m) if m.has_video && Self::wants_cut(&m) => {
                self.ask_range(m, RangeFor::Layer);
                None
            }
            Ok(m) if m.has_video => self.add_sticker_media(m, None, ctx),
            Ok(_) => Some(t!("ไฟล์นี้ไม่มีภาพ").to_string()),
            Err(e) => Some(e),
        }
    }

    fn add_sticker_path(&mut self, f: PathBuf, ctx: &egui::Context) -> Option<String> {
        match media::probe(&f) {
            Ok(m) if m.has_video => self.add_sticker_media(m, None, ctx),
            Ok(_) => Some(t!("ไฟล์นี้ไม่มีภาพ").to_string()),
            Err(e) => Some(e),
        }
    }

    /// decode a picture / GIF / video (optionally only `range` = (start, length) seconds) into a layer
    fn add_sticker_media(&mut self, m: Media, range: Option<(f64, f64)>, ctx: &egui::Context) -> Option<String> {
        let (cw, chh) = self.frame_size();
        let long = cw.max(chh).max(64) as f32;
        let s = (long / m.w.max(m.h).max(1) as f32).min(1.0);
        let (w, h) = (((m.w as f32 * s) as u32).max(2) & !1, ((m.h as f32 * s) as u32).max(2) & !1);
        let fps = if m.is_image { 1.0 } else { (m.fps as f32).clamp(1.0, 30.0) };
        let (tx, rx) = channel();
        self.st_loading = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut c = cmd(ffmpeg());
            c.args(["-v", "error", "-nostdin"]);
            if !m.is_image {
                match range {
                    Some((st, ln)) => c.args(["-ss", &format!("{st:.3}"), "-t", &format!("{:.3}", ln.max(0.05))]),
                    None => c.args(["-t", "20"]),
                };
            }
            let vf = if m.is_image { format!("scale={w}:{h}:flags=lanczos,format=rgba") } else { format!("fps={fps},scale={w}:{h}:flags=lanczos,format=rgba") };
            c.arg("-i").arg(&m.path).args(["-vf", &vf, "-frames:v", if m.is_image { "1" } else { "900" }, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
            let mut frames = vec![];
            if let Ok(mut ch) = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())) {
                if let Some(mut so) = ch.stdout.take() {
                    loop {
                        let mut b = vec![0u8; (w * h * 4) as usize];
                        if so.read_exact(&mut b).is_err() {
                            break;
                        }
                        frames.push(b);
                    }
                }
                let _ = ch.wait();
            }
            let _ = tx.send(if frames.is_empty() { Err("decode".into()) } else { Ok((m.name(), w, h, fps, frames)) });
            ctx.request_repaint();
        });
        None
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

    /// sticker frame shown on sequence position `pos` (None = not visible there).
    /// `ms_at[p]` = time of position p in the GIF; the layer's own clock starts at its first frame.
    fn sticker_frame(st: &Sticker, pos: usize, ms_at: &[f64]) -> Option<usize> {
        layer_frame(st.tex.len(), st.fps, st.start, st.end, st.looped, st.hidden, pos, ms_at)
    }
    /// time (ms) of every sequence position, counting only frames in use
    fn ms_at(&self) -> Vec<f64> {
        let mut v = Vec::with_capacity(self.order.len() + 1);
        let mut ms = 0.0;
        for &fi in &self.order {
            v.push(ms);
            if self.frames.get(fi).is_some_and(|f| f.on) {
                ms += self.frames[fi].delay as f64;
            }
        }
        v.push(ms);
        v
    }

    pub fn key(&mut self, k: Key, mods: egui::Modifiers) {
        if !self.range_q.is_empty() {
            return; // the cut dialog has the keyboard
        }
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
            Key::Home if n > 0 => {
                self.playing = false;
                self.cur = 0;
                self.sel = [0].into();
            }
            Key::End if n > 0 => {
                self.playing = false;
                self.cur = n - 1;
                self.sel = [n - 1].into();
            }
            Key::Delete if self.st_sel.is_some() && self.sel.is_empty() => {
                if let Some(i) = self.st_sel.take() {
                    self.stickers.remove(i);
                }
            }
            Key::Delete => {
                self.snap();
                self.toggle_sel(false);
            }
            Key::A if mods.ctrl => self.sel = (0..n).collect(),
            Key::Z if mods.ctrl && mods.shift => self.undo_redo(true),
            Key::Z if mods.ctrl => self.undo_redo(false),
            Key::Y if mods.ctrl => self.undo_redo(true),
            Key::C if mods.ctrl => self.copy(),
            Key::V if mods.ctrl => self.paste(),
            Key::D if mods.ctrl => self.duplicate(),
            Key::Escape => {
                self.sel.clear();
                self.st_sel = None;
            }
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
    fn copy(&mut self) {
        self.clip = self.sel.iter().filter_map(|p| self.order.get(*p).copied()).collect();
    }
    fn paste(&mut self) {
        if self.clip.is_empty() {
            return;
        }
        self.snap();
        let at = (self.cur + 1).min(self.order.len());
        for (k, fi) in self.clip.clone().into_iter().enumerate() {
            self.order.insert(at + k, fi);
        }
        self.sel = (at..at + self.clip.len()).collect();
        self.cur = at;
    }
    fn duplicate(&mut self) {
        if self.sel.is_empty() {
            return;
        }
        self.snap();
        let mut add = 0;
        for &p in self.sel.clone().iter() {
            let fi = self.order[p + add];
            self.order.insert(p + add + 1, fi);
            add += 1;
        }
    }
    /// move the frames at sequence positions `ps` so they start at gap `to` (0..=len)
    fn move_frames(&mut self, ps: &[usize], to: usize) {
        let mut ps: Vec<usize> = ps.iter().copied().filter(|p| *p < self.order.len()).collect();
        ps.sort();
        if ps.is_empty() {
            return;
        }
        self.snap();
        let moving: Vec<usize> = ps.iter().map(|p| self.order[*p]).collect();
        let before = ps.iter().filter(|p| **p < to).count();
        for p in ps.iter().rev() {
            self.order.remove(*p);
        }
        let at = (to - before).min(self.order.len());
        for (k, fi) in moving.iter().enumerate() {
            self.order.insert(at + k, *fi);
        }
        self.sel = (at..at + moving.len()).collect();
        self.cur = at;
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
        if self.loading.is_none() && self.queue.is_empty() && !self.frames.is_empty() && !self.auto_done {
            if let (Ok(p), true, true) = (std::env::var("PRISM_GIF_STICKER"), self.stickers.is_empty(), self.st_loading.is_none()) {
                // test hook: layer a sticker once
                self.add_sticker_path(PathBuf::from(p), &ctx);
                ctx.request_repaint();
                return out;
            }
            if self.st_loading.is_some() {
                ctx.request_repaint();
                return out;
            }
            if let Ok(p) = std::env::var("PRISM_GIF_JOIN") {
                // test hook: join a second file once, then (optionally) export
                if self.segs.len() < 2 {
                    if let Ok(m) = media::probe(std::path::Path::new(&p)) {
                        self.append(m, None);
                    }
                    ctx.request_repaint();
                    return out;
                }
            }
            if let Ok(p) = std::env::var("PRISM_GIF_CUT") {
                // test hook: open the "cut a part" dialog for this file once
                let pb = PathBuf::from(&p);
                let done = self.segs.iter().any(|s| s.m.path == pb) || self.stickers.iter().any(|st| pb.file_name().is_some_and(|n| n.to_string_lossy() == st.name));
                if let (false, Ok(m)) = (done, media::probe(&pb)) {
                    self.ask_range(m, if std::env::var("PRISM_GIF_CUT_LAYER").is_ok() { RangeFor::Layer } else { RangeFor::Join(None) });
                    // PRISM_GIF_CUT_RANGE=<start>:<len> confirms the dialog at once
                    if let Some((a, b)) = std::env::var("PRISM_GIF_CUT_RANGE").ok().and_then(|v| v.split_once(':').map(|(a, b)| (a.parse::<f64>().ok(), b.parse::<f64>().ok()))) {
                        if let (Some(a), Some(b), Some(r)) = (a, b, self.range_q.last_mut()) {
                            r.start = a;
                            r.len = b;
                            self.confirm_range(&ctx);
                            ctx.request_repaint();
                            return out;
                        }
                    }
                }
            }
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
        let base_strip = (body.height() * 0.24).clamp(150.0, 210.0);
        let strip_h = (base_strip * self.strip_zoom.max(1.0)).min(body.height() * 0.5);
        let top = Rect::from_min_max(body.min, Pos2::new(body.right(), body.bottom() - strip_h - 10.0));
        let lw = 300.0;
        let rw = (body.width() * 0.25).clamp(330.0, 400.0);
        let left = Rect::from_min_max(top.min, Pos2::new(top.left() + lw, top.bottom()));
        let right = Rect::from_min_max(Pos2::new(top.right() - rw, top.top()), top.max);
        let mid = Rect::from_min_max(Pos2::new(left.right() + 10.0, top.top()), Pos2::new(right.left() - 10.0, top.bottom()));
        let strip = Rect::from_min_max(Pos2::new(body.left(), top.bottom() + 10.0), body.max);
        self.left_panel(ui, left, library, clips, sel_clip, &ctx, &mut out);
        self.preview(ui, mid, &ctx);
        self.right_panel(ui, right, &ctx, &mut out);
        // ---------------- bottom: frame strip
        if let Some(e) = self.strip(ui, strip, &ctx) {
            out = Some(Out::Toast(e, true));
        }
        self.range_dialog(&ctx);
        out
    }

    /// "Cut a part of a video" dialog for the first queued range
    fn range_dialog(&mut self, ctx: &egui::Context) {
        while let Ok((gen, i, t, w, h, px)) = self.range_rx.try_recv() {
            if let Some(r) = self.range_q.first_mut().filter(|r| r.gen == gen) {
                r.busy[i] = false;
                let tex = (w > 0 && px.len() == (w * h * 4) as usize).then(|| ctx.load_texture(format!("rng-{gen}-{i}"), egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px), egui::TextureOptions::LINEAR));
                r.tex[i] = Some((t, tex));
            }
        }
        // pictures / GIFs queued behind videos are joined as their turn comes
        while self.range_q.first().is_some_and(|r| !Self::wants_cut(&r.m) && matches!(r.for_, RangeFor::Join(_))) {
            self.confirm_range(ctx);
        }
        if self.range_q.is_empty() {
            return;
        }
        let n_q = self.range_q.len();
        let gif_fps = self.opt.fps.max(1.0) as f64;
        let down = ctx.input(|i| i.pointer.any_down());
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let tx = self.range_tx.clone();
        let mut act = 0u8; // 1 use, 2 skip this file, 3 cancel every waiting file
        let r = &mut self.range_q[0];
        let dur = r.m.dur.max(0.05);
        let fps = r.m.fps.clamp(1.0, 120.0);
        // thumbnails of the first and last frame, asked for when the range settles
        for i in 0..2 {
            let want = if i == 0 { r.start } else { (r.start + r.len - 1.0 / fps).max(r.start) };
            let have = r.tex[i].as_ref().map(|t| t.0);
            if !r.busy[i] && !(down && r.drag.is_some()) && have.is_none_or(|h| (h - want).abs() > 1e-3) {
                r.busy[i] = true;
                let (path, gen, tx, ctx2) = (r.m.path.clone(), r.gen, tx.clone(), ctx.clone());
                let sc = (360.0 / r.m.w.max(r.m.h).max(1) as f32).min(1.0);
                let (w, h) = (((r.m.w as f32 * sc) as u32).max(2) & !1, ((r.m.h as f32 * sc) as u32).max(2) & !1);
                std::thread::spawn(move || {
                    // seeking right at the end of a file often gives no frame: step back a little
                    let px = [0.0, 0.2, 0.5, 1.0].iter().find_map(|back| media::grab_vf(&path, (want - back).max(0.0), false, "", w, h));
                    let _ = match px {
                        Some(px) => tx.send((gen, i, want, w, h, px)),
                        None => tx.send((gen, i, want, 0, 0, vec![])),
                    };
                    ctx2.request_repaint();
                });
            }
        }
        let title = match r.for_ {
            RangeFor::Layer => t!("ตัดช่วงวิดีโอ → ซ้อนเป็นเลเยอร์"),
            RangeFor::Replace(_) => t!("ตัดช่วงใหม่ของไฟล์ที่ต่อ"),
            RangeFor::Main => t!("ตัดช่วงต้นฉบับ"),
            RangeFor::Join(_) => t!("ตัดช่วงวิดีโอ → ต่อเข้า GIF"),
        };
        let resp = egui::Modal::new(egui::Id::unique("gif-range"))
            .frame(modal_frame())
            .backdrop_color(if dark() { rgba(4, 6, 20, 0.55) } else { rgba(210, 220, 245, 0.55) })
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    heading(ui, "cut", title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, "x", t!("ปิด (Esc)"), false).clicked() {
                            act = 2;
                        }
                        if n_q > 1 {
                            caption(ui, t!("รออีก {} ไฟล์", n_q - 1));
                        }
                    });
                });
                caption(ui, format!("{} · {} · {}×{} · {:.0} fps", ellipsize(&r.m.name(), 48), fmt_time(dur, true), r.m.w, r.m.h, r.m.fps));
                // first / last frame
                let tw = (ui.available_width() - 12.0) / 2.0;
                let th = (tw * r.m.h.max(1) as f32 / r.m.w.max(1) as f32).clamp(80.0, 240.0);
                ui.horizontal(|ui| {
                    for i in 0..2 {
                        let (rr, _) = ui.allocate_exact_size(Vec2::new(tw, th + 20.0), Sense::hover());
                        let img = Rect::from_min_size(rr.min, Vec2::new(tw, th));
                        let pp = ui.painter();
                        pp.rect_filled(img, CornerRadius::same(12), video_bg());
                        match r.tex[i].as_ref() {
                            Some((_, Some(tex))) => {
                                let sz = tex.size_vec2();
                                let k = (img.width() / sz.x).min(img.height() / sz.y);
                                pp.image(tex.id(), Rect::from_center_size(img.center(), sz * k), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                            }
                            _ if r.busy[i] => {
                                pp.text(img.center(), Align2::CENTER_CENTER, t!("กำลังโหลดภาพ…"), font(12.0), rgba(220, 225, 255, 0.7));
                            }
                            _ => {}
                        }
                        let t = if i == 0 { r.start } else { r.start + r.len };
                        pp.text(Pos2::new(img.left() + 4.0, img.bottom() + 10.0), Align2::LEFT_CENTER, format!("{}  {}", if i == 0 { t!("เริ่ม") } else { t!("จบ") }, fmt_time(t, true)), bold(12.0), ink2());
                    }
                });
                // range bar: drag the ends, or the middle to slide the whole part
                let (bar, bresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click_and_drag());
                let track_r = bar.shrink2(Vec2::new(8.0, 9.0));
                let x_of = |t: f64| track_r.left() + (t / dur) as f32 * track_r.width();
                let t_of = |x: f32| (((x - track_r.left()) / track_r.width()) as f64 * dur).clamp(0.0, dur);
                let pp = ui.painter();
                pp.rect_filled(track_r, CornerRadius::same(8), track());
                let (xa, xb) = (x_of(r.start), x_of(r.start + r.len));
                let sel_r = Rect::from_min_max(Pos2::new(xa, track_r.top()), Pos2::new(xb.max(xa + 2.0), track_r.bottom()));
                grad_fill(pp, sel_r, 8.0, 0.85);
                for x in [xa, xb] {
                    let hr = Rect::from_center_size(Pos2::new(x, track_r.center().y), Vec2::new(8.0, bar.height() - 4.0));
                    pp.rect_filled(hr, CornerRadius::same(4), Color32::WHITE);
                    pp.rect_stroke(hr, CornerRadius::same(4), Stroke::new(1.5, GRAD[2]), egui::StrokeKind::Outside);
                }
                if let Some(hp) = bresp.hover_pos() {
                    if (hp.x - xa).abs() < 10.0 || (hp.x - xb).abs() < 10.0 {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    } else if hp.x > xa && hp.x < xb {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }
                }
                if bresp.drag_started() || bresp.clicked() {
                    // decide from where the button went DOWN (a drag only starts after the mouse moved)
                    let press = if bresp.drag_started() { ctx.input(|i| i.pointer.press_origin()) } else { None };
                    if let Some(pp) = press.or(bresp.interact_pointer_pos()) {
                        let t = t_of(pp.x);
                        let which = if (pp.x - xa).abs() < 10.0 {
                            0
                        } else if (pp.x - xb).abs() < 10.0 {
                            1
                        } else if pp.x > xa && pp.x < xb {
                            2
                        } else if pp.x < xa {
                            0
                        } else {
                            1
                        };
                        // a click outside the part moves the nearer end there
                        if which != 2 {
                            let end = r.start + r.len;
                            if which == 0 {
                                r.start = t.min(end - 0.05).max(0.0);
                                r.len = end - r.start;
                            } else {
                                r.len = (t - r.start).max(0.05);
                            }
                        }
                        r.drag = Some((which, r.start, r.len));
                    }
                }
                if bresp.dragged() {
                    if let (Some((which, s0, l0)), Some(pp), Some(o)) = (r.drag, bresp.interact_pointer_pos(), ctx.input(|i| i.pointer.press_origin())) {
                        let t = t_of(pp.x);
                        match which {
                            0 => {
                                let end = s0 + l0;
                                r.start = t.min(end - 0.05).max(0.0);
                                r.len = end - r.start;
                            }
                            1 => r.len = (t - r.start).clamp(0.05, dur - r.start),
                            _ => {
                                let dt = t - t_of(o.x);
                                r.start = (s0 + dt).clamp(0.0, (dur - l0).max(0.0));
                                r.len = l0;
                            }
                        }
                    }
                }
                if bresp.drag_stopped() || !down {
                    r.drag = None;
                }
                // exact numbers
                ui.horizontal(|ui| {
                    row_label(ui, t!("เริ่มที่"));
                    let end = r.start + r.len;
                    let mut st = r.start;
                    if ui.add(egui::DragValue::new(&mut st).range(0.0..=(dur - 0.05).max(0.0)).speed(0.02).max_decimals(2).suffix(" s")).changed() {
                        r.start = st;
                        r.len = (end - st).clamp(0.05, dur - st);
                    }
                    ui.add_space(10.0);
                    row_label(ui, t!("ความยาว"));
                    let mut ln = r.len;
                    if ui.add(egui::DragValue::new(&mut ln).range(0.05..=(dur - r.start).max(0.05)).speed(0.02).max_decimals(2).suffix(" s")).changed() {
                        r.len = ln;
                    }
                    ui.add_space(10.0);
                    for (l, d) in [("2 s", 2.0), ("3 s", 3.0), ("5 s", 5.0), (t!("ทั้งหมด"), dur)] {
                        if chip(ui, l, false).clicked() {
                            if d >= dur {
                                r.start = 0.0;
                            }
                            r.len = d.min(dur - r.start).max(0.05);
                        }
                    }
                });
                let layer = r.for_ == RangeFor::Layer;
                let n_fr = (r.len * if layer { fps.min(30.0) } else { gif_fps }).round() as usize;
                caption(ui, t!("≈ {} เฟรม", n_fr));
                if n_fr > 900 {
                    ui.label(egui::RichText::new(t!("ยาวเกินไป — ใช้แค่ 900 เฟรมแรก (ลองลดความยาวหรือ FPS)")).size(12.0).color(DANGER));
                }
                if matches!(r.for_, RangeFor::Join(_) | RangeFor::Layer) {
                    ui.horizontal(|ui| {
                        row_label(ui, t!("ใส่แบบ"));
                        if chip(ui, t!("ต่อเข้า GIF (เป็นเฟรมต่อกัน)"), !layer).clicked() {
                            r.for_ = RangeFor::Join(r.at);
                        }
                        if chip(ui, t!("ซ้อนเป็นเลเยอร์ (อยู่บนภาพ)"), layer).clicked() {
                            r.for_ = RangeFor::Layer;
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok = match r.for_ {
                            RangeFor::Layer => t!("ซ้อนช่วงนี้"),
                            RangeFor::Join(_) => t!("ต่อช่วงนี้"),
                            _ => t!("ใช้ช่วงนี้"),
                        };
                        if pill(ui, Some("check"), ok, Kind::Primary).on_hover_text("Enter").clicked() {
                            act = 1;
                        }
                        if pill(ui, None, if n_q > 1 { t!("ข้ามไฟล์นี้") } else { t!("ยกเลิก") }, Kind::Ghost).clicked() {
                            act = 2;
                        }
                        if n_q > 1 && pill(ui, None, t!("ยกเลิกทั้งหมด"), Kind::Ghost).clicked() {
                            act = 3;
                        }
                    });
                });
            });
        if enter && act == 0 {
            act = 1;
        }
        if resp.should_close() && act == 0 {
            act = 2;
        }
        match act {
            1 => self.confirm_range(ctx),
            2 => self.skip_range(),
            3 => self.range_q.clear(),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn left_panel(&mut self, ui: &mut Ui, left: Rect, library: &[Media], clips: &[Clip], sel_clip: Option<usize>, ctx: &egui::Context, out: &mut Option<Out>) {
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
                    *out = Some(Out::Import);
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
                if !m.is_image {
                    let mut st = self.start as f32;
                    if slider_row(ui, t!("เริ่มที่"), &mut st, 0.0..=(maxd as f32 - 0.1).max(0.0), " s", 2) {
                        self.start = st as f64;
                    }
                    let mut ln = self.len as f32;
                    if slider_row(ui, t!("ความยาว"), &mut ln, 0.1..=((maxd - self.start).max(0.1) as f32).min(60.0), " s", 2) {
                        self.len = ln as f64;
                    }
                    if Self::wants_cut(&m) && pill(ui, Some("cut"), t!("ตัดช่วงแบบดูภาพ…"), Kind::Ghost).on_hover_text(t!("เลือกช่วงที่จะใช้ โดยดูภาพเฟรมแรกและเฟรมสุดท้าย")).clicked() {
                        self.ask_range(m.clone(), RangeFor::Main);
                    }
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
                        self.start_load(ctx);
                    }
                });
                if stale && !busy {
                    caption(ui, t!("ตั้งค่าต้นฉบับเปลี่ยน — กดโหลดเฟรมใหม่"));
                }
            }
            // ---------------- joined files
            if self.segs.len() > 1 || !self.queue.is_empty() {
                ui.add_space(6.0);
                heading(ui, "layers", t!("ไฟล์ที่ต่อกัน"));
                let mut remove = None;
                let mut recut = None;
                for (k, s) in self.segs.iter().enumerate() {
                    let n = self.order.iter().filter(|i| self.frames.get(**i).is_some_and(|f| f.seg == k)).count();
                    if k > 0 && n == 0 {
                        continue; // removed or re-cut
                    }
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("{}.", k + 1)).font(bold(12.0)).color(ACCENT));
                        ui.label(egui::RichText::new(ellipsize(&s.m.name(), 22)).size(12.0));
                        caption(ui, t!("{} เฟรม", n));
                        if k > 0 {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_btn_sized(ui, "trash", t!("เอาไฟล์นี้ออก"), false, 22.0).clicked() {
                                    remove = Some(k);
                                }
                                if Self::wants_cut(&s.m) && icon_btn_sized(ui, "cut", t!("ตัดช่วงใหม่ (เฟรมของไฟล์นี้ถูกแทนที่ตรงตำแหน่งเดิม)"), false, 22.0).clicked() {
                                    recut = Some(k);
                                }
                            });
                        }
                    });
                }
                for (s, _) in &self.queue {
                    caption(ui, format!("… {}", ellipsize(&s.m.name(), 30)));
                }
                if let Some(k) = recut {
                    let m = self.segs[k].m.clone();
                    self.ask_range(m, RangeFor::Replace(k));
                }
                if let Some(k) = remove {
                    self.snap();
                    let frames = &self.frames;
                    self.order.retain(|i| frames.get(*i).is_some_and(|f| f.seg != k));
                    self.sel.clear();
                    self.cur = self.cur.min(self.order.len().saturating_sub(1));
                }
            }
            ui.add_space(8.0);
            heading(ui, "layers", t!("จัดการเฟรม"));
            let n_on = self.seq().len();
            caption(ui, t!("{} เฟรม (ใช้งาน {}) · เลือก {}", self.order.len(), n_on, self.sel.len()));
            ui.horizontal_wrapped(|ui| {
                if pill(ui, Some("trash"), t!("ลบที่เลือก"), Kind::Secondary).on_hover_text("Delete").clicked() {
                    self.snap();
                    self.toggle_sel(false);
                }
                if pill(ui, Some("undo"), t!("คืนที่เลือก"), Kind::Ghost).clicked() {
                    self.snap();
                    self.toggle_sel(true);
                }
                if pill(ui, Some("check"), t!("เก็บเฉพาะที่เลือก"), Kind::Ghost).clicked() && !self.sel.is_empty() {
                    self.snap();
                    for (p, &fi) in self.order.iter().enumerate() {
                        self.frames[fi].on = self.sel.contains(&p);
                    }
                }
                if pill(ui, Some("copy"), t!("ทำซ้ำเฟรม"), Kind::Ghost).on_hover_text("Ctrl+D").clicked() {
                    self.duplicate();
                }
                if pill(ui, Some("reverse"), t!("กลับลำดับ"), Kind::Ghost).clicked() {
                    self.snap();
                    if self.sel.len() > 1 {
                        // only the selected block
                        let ps: Vec<usize> = self.sel.iter().copied().collect();
                        let vals: Vec<usize> = ps.iter().rev().map(|p| self.order[*p]).collect();
                        for (p, v) in ps.iter().zip(vals) {
                            self.order[*p] = v;
                        }
                    } else {
                        self.order.reverse();
                    }
                }
                if pill(ui, Some("minus"), t!("ลบทุกเฟรมที่ 2"), Kind::Ghost).on_hover_text(t!("ลดจำนวนเฟรมครึ่งหนึ่ง ช่วยให้ไฟล์เล็กลง")).clicked() {
                    self.snap();
                    let seq = self.seq();
                    for (k, fi) in seq.iter().enumerate() {
                        if k % 2 == 1 {
                            self.frames[*fi].on = false;
                            self.frames[seq[k - 1]].delay += self.frames[*fi].delay;
                        }
                    }
                }
                if pill(ui, Some("refresh"), t!("คืนทั้งหมด"), Kind::Ghost).clicked() {
                    self.snap();
                    let d = (1000.0 / self.opt.fps.max(1.0)).round() as u32;
                    self.order = (0..self.frames.len()).collect();
                    for f in &mut self.frames {
                        f.on = true;
                        let still = self.segs.get(f.seg).is_some_and(|s| s.m.is_image);
                        if !still {
                            f.delay = d;
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, t!("หน่วงเฟรม"));
                ui.add(egui::DragValue::new(&mut self.delay_edit).range(10..=10000).suffix(" ms"));
                if small_btn(ui, t!("ใส่ที่เลือก")) {
                    self.snap();
                    for &p in &self.sel {
                        if let Some(&fi) = self.order.get(p) {
                            self.frames[fi].delay = self.delay_edit;
                        }
                    }
                }
                if small_btn(ui, t!("ทุกเฟรม")) {
                    self.snap();
                    for f in &mut self.frames {
                        f.delay = self.delay_edit;
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, t!("ปรับเวลา"));
                for (l, k) in [("×0.5", 0.5f32), ("×0.75", 0.75), ("×1.5", 1.5), ("×2", 2.0)] {
                    if chip(ui, l, false).on_hover_text(t!("คูณเวลาหน่วงของทุกเฟรม (มากขึ้น = ช้าลง)")).clicked() {
                        self.snap();
                        for f in &mut self.frames {
                            f.delay = ((f.delay as f32 * k).round() as u32).clamp(10, 10000);
                        }
                    }
                }
            });
            caption(ui, t!("คลิก = เลือก · ลากคลุม = เลือกหลายเฟรม · ลากเฟรมที่เลือกไว้ = ย้าย · ดับเบิลคลิก = เปิด/ปิดเฟรม"));
        });
    }

    fn preview(&mut self, ui: &mut Ui, mid: Rect, ctx: &egui::Context) {
        glass(ui.painter(), mid, 22);
        let area = Rect::from_min_max(mid.min + Vec2::splat(10.0), Pos2::new(mid.right() - 10.0, mid.bottom() - 52.0));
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
        // zoom (Ctrl + wheel) and pan (drag when zoomed)
        let resp = ui.interact(area, ui.scope_id().with("gif-pv"), Sense::click_and_drag());
        if ui.rect_contains_pointer(area) {
            let (zd, ctrl, wheel, hp) = ctx.input(|i| (i.zoom_delta(), i.modifiers.ctrl, i.smooth_scroll_delta.y, i.pointer.hover_pos()));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && wheel.abs() > 0.1 { 1.0 + wheel * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                let nz = (self.pv_zoom * zf).clamp(0.25, 8.0);
                // keep the point under the cursor still
                if let Some(hp) = hp {
                    let c = area.center() + self.pv_pan;
                    let rel = hp - c;
                    self.pv_pan += rel - rel * (nz / self.pv_zoom);
                }
                self.pv_zoom = nz;
            }
        }
        if resp.double_clicked() {
            self.pv_zoom = 1.0;
            self.pv_pan = Vec2::ZERO;
        }
        if let Some(&fi) = self.order.get(self.cur) {
            let f = &self.frames[fi];
            let sz = f.tex.size_vec2();
            let s = (area.width() / sz.x).min(area.height() / sz.y) * self.pv_zoom;
            let r = Rect::from_center_size(area.center() + self.pv_pan, sz * s);
            // tiles for transparency
            let tile = 12.0;
            let tr = r.intersect(area);
            let mut y = tr.top();
            let mut row = 0;
            while y < tr.bottom() {
                let mut x = tr.left() + if row % 2 == 1 { tile } else { 0.0 };
                while x < tr.right() {
                    p.rect_filled(Rect::from_min_max(Pos2::new(x, y), Pos2::new((x + tile).min(tr.right()), (y + tile).min(tr.bottom()))), CornerRadius::ZERO, rgba(255, 255, 255, 0.10));
                    x += tile * 2.0;
                }
                y += tile;
                row += 1;
            }
            p.image(f.tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if f.on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.35) });
            // stickers
            let pos = self.cur;
            let ms_at = self.ms_at();
            let mut grabbed = None;
            for (k, st) in self.stickers.iter().enumerate() {
                if let Some(sf) = Self::sticker_frame(st, pos, &ms_at) {
                    let sr = sticker_rect(st, r);
                    p.image(st.tex[sf].id(), sr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(st.opacity));
                    if self.st_sel == Some(k) {
                        p.rect_stroke(sr, CornerRadius::same(4), Stroke::new(1.5, GRAD[2]), egui::StrokeKind::Outside);
                    }
                    if let Some(pp) = resp.interact_pointer_pos() {
                        if resp.drag_started() && sr.contains(pp) {
                            grabbed = Some((k, pp - sr.center()));
                        }
                    }
                }
            }
            if let Some(g) = grabbed {
                self.drag_sticker = Some(g);
                self.st_sel = Some(g.0);
            }
            if let (Some((k, off)), true) = (self.drag_sticker, resp.dragged()) {
                if let (Some(pp), Some(st)) = (resp.interact_pointer_pos(), self.stickers.get_mut(k)) {
                    let c = pp - off;
                    st.x = ((c.x - r.left()) / r.width()).clamp(-0.5, 1.5);
                    st.y = ((c.y - r.top()) / r.height()).clamp(-0.5, 1.5);
                }
            } else if resp.dragged() && self.pv_zoom > 1.0 {
                self.pv_pan += resp.drag_delta();
            }
            if resp.drag_stopped() {
                self.drag_sticker = None;
            }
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
            if (self.pv_zoom - 1.0).abs() > 0.01 {
                let zr = Rect::from_min_size(area.min + Vec2::new(8.0, 8.0), Vec2::new(56.0, 22.0));
                p.rect_filled(zr, CornerRadius::same(11), rgba(10, 12, 30, 0.6));
                p.text(zr.center(), Align2::CENTER_CENTER, format!("{:.0}%", self.pv_zoom * 100.0), bold(11.5), Color32::WHITE);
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
        // fit ↔ 1:1 pixels (at "fit" already the button shows real pixels instead of doing nothing)
        let at_fit = (self.pv_zoom - 1.0).abs() < 1e-3 && self.pv_pan.length() < 0.5;
        let one = self.order.get(self.cur).map(|&fi| {
            let sz = self.frames[fi].tex.size_vec2();
            (1.0 / (ctx.pixels_per_point() * (area.width() / sz.x).min(area.height() / sz.y))).clamp(0.25, 8.0)
        });
        if icon_btn(ui, "fit", if at_fit { t!("ดูขนาดจริง 1:1 (กดอีกครั้ง = พอดีหน้าจอ)") } else { t!("พอดีหน้าจอ (ดับเบิลคลิกที่ภาพ)") }, !at_fit).clicked() {
            self.pv_zoom = if at_fit { one.unwrap_or(1.0) } else { 1.0 };
            self.pv_pan = Vec2::ZERO;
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

    fn right_panel(&mut self, ui: &mut Ui, right: Rect, ctx: &egui::Context, out: &mut Option<Out>) {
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
            // ---------------- layers (stickers / GIFs / video parts over the frames)
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                heading(ui, "layers", t!("เลเยอร์ซ้อน"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!self.frames.is_empty() && self.st_loading.is_none(), |ui| {
                        if pill(ui, Some("plus"), t!("เพิ่มเลเยอร์"), Kind::Primary).on_hover_text(t!("รูป PNG โปร่งใส / GIF / วิดีโอ (เลือกช่วงได้) ซ้อนบนภาพ")).clicked() {
                            if let Some(e) = self.add_sticker(ctx) {
                                *out = Some(Out::Toast(e, false));
                            }
                        }
                    });
                });
            });
            if self.st_loading.is_some() {
                caption(ui, t!("กำลังโหลดเลเยอร์…"));
            }
            if self.stickers.is_empty() {
                caption(ui, t!("วาง GIF / PNG โปร่งใส / ช่วงของวิดีโอ ซ้อนบนภาพได้หลายชั้น — ลากบนพรีวิวเพื่อย้าย"));
            } else {
                caption(ui, t!("ชั้นบนสุดอยู่ด้านบนของรายการ"));
            }
            let mut act: Option<(usize, u8)> = None;
            let nseq = self.order.len().max(1);
            let sel_range = (!self.sel.is_empty()).then(|| (*self.sel.first().unwrap(), *self.sel.last().unwrap()));
            let n_st = self.stickers.len();
            for k in (0..n_st).rev() {
                let on = self.st_sel == Some(k);
                let st = &mut self.stickers[k];
                egui::Frame::new().fill(if on { rgba(124, 140, 255, 0.14) } else if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.55) }).corner_radius(CornerRadius::same(14)).inner_margin(8).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if icon_btn_sized(ui, if st.hidden { "eyeoff" } else { "eye" }, t!("ซ่อน / แสดงเลเยอร์"), st.hidden, 22.0).clicked() {
                            st.hidden = !st.hidden;
                        }
                        let name = egui::RichText::new(format!("{}. {}", k + 1, ellipsize(&st.name, 16))).font(bold(12.0)).color(if st.hidden { ink3() } else { ink() });
                        if ui.add(egui::Label::new(name).sense(Sense::click())).on_hover_text(t!("คลิกเพื่อเลือก / ตั้งค่า")).clicked() {
                            act = Some((k, 0));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_btn_sized(ui, "trash", t!("ลบเลเยอร์ (Delete)"), false, 22.0).clicked() {
                                act = Some((k, 1));
                            }
                            if icon_btn_sized(ui, "copy", t!("ทำสำเนาเลเยอร์"), false, 22.0).clicked() {
                                act = Some((k, 2));
                            }
                            if k > 0 && small_btn(ui, t!("ลง")) {
                                act = Some((k, 3));
                            }
                            if k + 1 < n_st && small_btn(ui, t!("ขึ้น")) {
                                act = Some((k, 4));
                            }
                        });
                    });
                    caption(ui, if st.tex.len() > 1 { t!("{} เฟรม", st.tex.len()) } else { t!("ภาพนิ่ง").to_string() });
                    if on {
                        let mut sc = st.scale * 100.0;
                        if slider_row(ui, t!("ขนาด"), &mut sc, 5.0..=200.0, "%", 0) {
                            st.scale = sc / 100.0;
                        }
                        slider_row(ui, t!("ความทึบ"), &mut st.opacity, 0.0..=1.0, "", 2);
                        let mut sx = st.start as f32 + 1.0;
                        if slider_row(ui, t!("เริ่มที่เฟรม"), &mut sx, 1.0..=nseq as f32, "", 0) {
                            st.start = (sx as usize).saturating_sub(1);
                            if st.end != usize::MAX && st.end < st.start {
                                st.end = st.start;
                            }
                        }
                        let mut ex = if st.end == usize::MAX { nseq as f32 } else { st.end as f32 + 1.0 };
                        if slider_row(ui, t!("จบที่เฟรม"), &mut ex, 1.0..=nseq as f32, "", 0) {
                            let e = (ex as usize).saturating_sub(1).max(st.start);
                            st.end = if e + 1 >= nseq { usize::MAX } else { e };
                        }
                        ui.horizontal_wrapped(|ui| {
                            if let Some((a, b)) = sel_range {
                                if chip(ui, &t!("ใช้ช่วงเฟรมที่เลือก ({}–{})", a + 1, b + 1), false).on_hover_text(t!("ให้เลเยอร์นี้แสดงเฉพาะเฟรมที่เลือกในแถบด้านล่าง")).clicked() {
                                    st.start = a;
                                    st.end = if b + 1 >= nseq { usize::MAX } else { b };
                                }
                            }
                            if chip(ui, t!("ทุกเฟรม"), st.start == 0 && st.end == usize::MAX).clicked() {
                                st.start = 0;
                                st.end = usize::MAX;
                            }
                        });
                        if st.tex.len() > 1 {
                            slider_row(ui, "FPS", &mut st.fps, 1.0..=50.0, "", 0);
                            check(ui, &mut st.looped, t!("เล่นวน"));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (l, x, y) in [(t!("กลาง"), 0.5, 0.5), (t!("มุมซ้ายบน"), 0.18, 0.18), (t!("มุมขวาบน"), 0.82, 0.18), (t!("มุมซ้ายล่าง"), 0.18, 0.82), (t!("มุมขวาล่าง"), 0.82, 0.82)] {
                                if chip(ui, l, false).clicked() {
                                    st.x = x;
                                    st.y = y;
                                }
                            }
                            if chip(ui, t!("เต็มกรอบ"), false).clicked() {
                                st.x = 0.5;
                                st.y = 0.5;
                                st.scale = 1.0;
                            }
                        });
                    }
                });
            }
            if let Some((k, a)) = act {
                match a {
                    0 => self.st_sel = if self.st_sel == Some(k) { None } else { Some(k) },
                    1 => {
                        self.stickers.remove(k);
                        self.st_sel = None;
                    }
                    2 => {
                        let mut c = self.stickers[k].clone();
                        c.x = (c.x + 0.05).min(1.0);
                        c.y = (c.y + 0.05).min(1.0);
                        self.stickers.insert(k + 1, c);
                        self.st_sel = Some(k + 1);
                    }
                    3 => {
                        self.stickers.swap(k, k - 1);
                        self.st_sel = Some(k - 1);
                    }
                    _ => {
                        self.stickers.swap(k, k + 1);
                        self.st_sel = Some(k + 1);
                    }
                }
            }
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
                let label = if job.label == "bake" { t!("กำลังรวมสติกเกอร์ {}%", (job.frac * 100.0).round()) } else { t!("กำลังส่งออก {}%", (job.frac * 100.0).round()) };
                ui.label(egui::RichText::new(label).font(bold(13.0)));
                let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
                meter(ui.painter(), rr, job.frac);
                if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                    self.job.lock().unwrap().cancel = true;
                }
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                ui.add_enabled_ui(!self.seq().is_empty() && self.loading.is_none() && self.queue.is_empty(), |ui| {
                    if pill_sized(ui, Some("upload"), t!("ส่งออกภาพเคลื่อนไหว"), Kind::Primary, 38.0).clicked() {
                        if let Some(e) = self.export(ctx, None) {
                            *out = Some(Out::Toast(e, false));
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
    }

    fn strip(&mut self, ui: &mut Ui, r: Rect, ctx: &egui::Context) -> Option<String> {
        let mut msg = None;
        glass(ui.painter(), r, 22);
        let inner = r.shrink2(Vec2::new(12.0, 10.0));
        // header: title + add files + zoom
        let hdr = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 30.0));
        let mut hc = ui.new_child(egui::UiBuilder::new().max_rect(hdr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        {
            let ui = &mut hc;
            ui.spacing_mut().item_spacing.x = 4.0;
            heading(ui, "layers", t!("เฟรม"));
            ui.add_space(8.0);
            let can = self.src.is_some();
            ui.add_enabled_ui(can, |ui| {
                if pill(ui, Some("plus"), t!("ต่อท้าย"), Kind::Secondary).on_hover_text(t!("ต่อวิดีโอ / GIF / รูปภาพ (เลือกได้หลายไฟล์) ท้าย GIF นี้")).clicked() {
                    msg = self.pick_append(None);
                }
                if pill(ui, Some("plus"), t!("แทรกหลังเฟรมนี้"), Kind::Ghost).on_hover_text(t!("แทรกไฟล์หลังเฟรมที่เลือกอยู่")).clicked() {
                    let at = Some((self.cur + 1).min(self.order.len()));
                    msg = self.pick_append(at);
                }
            });
            ui.add_space(6.0);
            ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                if icon_btn(ui, "undo", t!("เลิกทำ (Ctrl+Z)"), false).clicked() {
                    self.undo_redo(false);
                }
            });
            ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                if icon_btn(ui, "redo", t!("ทำซ้ำ (Ctrl+Y)"), false).clicked() {
                    self.undo_redo(true);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_btn(ui, "zin", t!("ขยายเฟรม (Ctrl + ล้อเมาส์)"), false).clicked() {
                    self.strip_zoom = (self.strip_zoom * 1.25).min(2.5);
                }
                ui.label(egui::RichText::new(format!("{:.0}%", self.strip_zoom * 100.0)).size(11.5).color(ink3()));
                if icon_btn(ui, "zout", t!("ย่อเฟรม (Ctrl + ล้อเมาส์)"), false).clicked() {
                    self.strip_zoom = (self.strip_zoom / 1.25).max(0.3);
                }
                ui.add_space(6.0);
                ui.add(egui::DragValue::new(&mut self.still_ms).range(20..=10000).suffix(" ms")).on_hover_text(t!("รูปภาพที่ต่อเข้ามาแสดงนานเท่านี้ต่อรูป"));
                ui.label(egui::RichText::new(t!("ภาพนิ่ง")).size(11.5).color(ink3()));
                check(ui, &mut self.fill, t!("เต็มกรอบ")).on_hover_text(t!("ไฟล์ที่ต่อเข้ามาขยายเต็มกรอบ (ตัดขอบ) แทนการย่อให้พอดี"));
            });
        }
        let area = Rect::from_min_max(Pos2::new(inner.left(), hdr.bottom() + 6.0), inner.max);
        let max_th = (area.height() - 16.0).max(30.0);
        let th_h = (max_th * self.strip_zoom.min(1.0)).max(26.0);
        let img_h = (th_h - 18.0).max(14.0);
        // a press on the strip pauses playback first, so the strip doesn't scroll away under the mouse
        if ui.rect_contains_pointer(area) && ctx.input(|i| i.pointer.any_pressed()) {
            self.playing = false;
        }
        // wheel: Ctrl = zoom, plain = scroll sideways
        if ui.rect_contains_pointer(area) {
            let (zd, ctrl, d) = ctx.input(|i| (i.zoom_delta(), i.modifiers.ctrl, i.smooth_scroll_delta));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && d.y.abs() > 0.1 { 1.0 + d.y * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                self.strip_zoom = (self.strip_zoom * zf).clamp(0.3, 2.5);
            } else if (d.x + d.y).abs() > 0.1 {
                self.strip_scroll -= d.x + d.y;
            }
        }
        // layout positions
        let gap = 6.0;
        let mut xs = Vec::with_capacity(self.order.len());
        let mut x = 0.0f32;
        for &fi in &self.order {
            let sz = self.frames[fi].tex.size_vec2();
            let w = (sz.x / sz.y * img_h).clamp(20.0, 260.0);
            xs.push((x, w));
            x += w + gap;
        }
        let content_w = x;
        self.strip_scroll = self.strip_scroll.clamp(0.0, (content_w - area.width() + 20.0).max(0.0));
        // keep the current frame visible while playing
        if self.playing {
            if let Some(&(fx, fw)) = xs.get(self.cur) {
                if fx < self.strip_scroll || fx + fw > self.strip_scroll + area.width() {
                    self.strip_scroll = (fx - area.width() * 0.3).max(0.0);
                }
            }
        }
        let s = self.strip_scroll;
        let p = ui.painter_at(area);
        let mods = ctx.input(|i| i.modifiers);
        let mut click: Option<(usize, bool)> = None;
        let mut ctx_act: Option<(usize, u8)> = None;
        let mut hover_gap = None;
        let mut hovered: Option<(usize, Rect)> = None;
        let mut band_start: Option<f32> = None;
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let ms_at = self.ms_at();
        // empty strip space: registered BEFORE the frames so the frames stay clickable on top of it
        let bg = ui.interact(area, ui.scope_id().with("gstrip-bg"), Sense::click_and_drag());
        if bg.drag_started() {
            if let Some(pp) = bg.interact_pointer_pos() {
                band_start = Some(pp.x);
            }
        }
        if bg.clicked() && !mods.ctrl && !mods.shift {
            self.sel.clear();
        }
        for (pos, &fi) in self.order.iter().enumerate() {
            let (fx, w) = xs[pos];
            let rr = Rect::from_min_size(Pos2::new(area.left() + fx - s, area.top()), Vec2::new(w, th_h));
            if rr.right() < area.left() - 2.0 || rr.left() > area.right() + 2.0 {
                continue;
            }
            let f = &self.frames[fi];
            let img = Rect::from_min_size(rr.min, Vec2::new(w, img_h));
            let resp = ui.interact(rr, ui.scope_id().with(("gf", pos)), Sense::click_and_drag());
            p.rect_filled(img, CornerRadius::same(8), video_bg());
            p.image(f.tex.id(), img.shrink(1.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), if f.on { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.22) });
            if !f.on {
                icons::paint(ui, img, "x", 22.0_f32.min(img_h * 0.6), DANGER);
            }
            // a coloured tick per joined file
            if self.segs.len() > 1 {
                p.rect_filled(Rect::from_min_size(img.left_bottom() - Vec2::new(0.0, 3.0), Vec2::new(w, 3.0)), CornerRadius::ZERO, DATA[f.seg % DATA.len()]);
            }
            let selected = self.sel.contains(&pos);
            if pos == self.cur {
                p.rect_stroke(img.expand(1.0), CornerRadius::same(9), Stroke::new(2.5, GRAD[2]), egui::StrokeKind::Outside);
            } else if selected {
                p.rect_stroke(img.expand(1.0), CornerRadius::same(9), Stroke::new(2.0, ACCENT), egui::StrokeKind::Outside);
            }
            if selected {
                p.rect_filled(img, CornerRadius::same(8), rgba(124, 140, 255, 0.22));
            }
            if w > 34.0 {
                p.text(Pos2::new(rr.left() + 2.0, rr.bottom() - 8.0), Align2::LEFT_CENTER, format!("{}", pos + 1), bold(10.5), ink2());
            }
            if w > 64.0 {
                p.text(Pos2::new(rr.right() - 2.0, rr.bottom() - 8.0), Align2::RIGHT_CENTER, format!("{}ms", f.delay), font(10.0), ink3());
            }
            if resp.double_clicked() {
                click = Some((pos, true));
            } else if resp.clicked() {
                click = Some((pos, false));
            }
            if resp.drag_started() {
                if self.sel.contains(&pos) {
                    // dragging selected frames moves them
                    self.drag_frames = Some(self.sel.iter().copied().collect());
                } else if let Some(pp) = resp.interact_pointer_pos() {
                    // dragging from an unselected frame draws a selection box
                    band_start = Some(pp.x);
                }
            }
            if resp.hovered() && self.drag_frames.is_none() && self.band.is_none() {
                hovered = Some((pos, img));
            }
            resp.context_menu(|ui| {
                for (k, l) in [(0u8, t!("ทำซ้ำเฟรม").to_string()), (1, t!("ปิด / เปิดเฟรม").to_string()), (2, t!("คัดลอก (Ctrl+C)").to_string()), (3, t!("วางหลังเฟรมนี้ (Ctrl+V)").to_string()), (4, t!("แทรกไฟล์หลังเฟรมนี้…").to_string()), (5, t!("ใส่หน่วงเฟรม {} ms", self.delay_edit))] {
                    if ui.button(l).clicked() {
                        ctx_act = Some((pos, k));
                        ui.close();
                    }
                }
            });
            if let Some(pp) = ptr {
                if self.drag_frames.is_some() && rr.x_range().contains(pp.x) {
                    hover_gap = Some(if pp.x < rr.center().x { pos } else { pos + 1 });
                }
            }
        }
        if self.order.is_empty() {
            p.text(area.center(), Align2::CENTER_CENTER, t!("ยังไม่มีเฟรม — ลากไฟล์มาวาง หรือกด \"ต่อท้าย\""), font(12.5), ink3());
        }
        let fg = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("gif-strip-fg")));
        // ---- band (box) select
        if let Some(x) = band_start {
            let keep = if mods.ctrl || mods.shift { self.sel.clone() } else { BTreeSet::new() };
            self.band = Some((x - area.left() + s, keep));
            self.playing = false;
        }
        if let Some((x0c, keep)) = self.band.clone() {
            let down = ctx.input(|i| i.pointer.any_down());
            if let Some(pp) = ctx.input(|i| i.pointer.latest_pos()) {
                // auto-scroll near the edges
                if pp.x < area.left() + 30.0 {
                    self.strip_scroll = (self.strip_scroll - 10.0).max(0.0);
                } else if pp.x > area.right() - 30.0 {
                    self.strip_scroll += 10.0;
                }
                let x1c = pp.x - area.left() + self.strip_scroll;
                let (a, b) = (x0c.min(x1c), x0c.max(x1c));
                let mut sel = keep.clone();
                for (pos, (fx, w)) in xs.iter().enumerate() {
                    if fx + w >= a && *fx <= b {
                        sel.insert(pos);
                    }
                }
                self.sel = sel;
                let rr = Rect::from_min_max(Pos2::new(area.left() + a - self.strip_scroll, area.top()), Pos2::new(area.left() + b - self.strip_scroll, area.top() + th_h));
                p.rect_filled(rr, CornerRadius::same(6), rgba(124, 140, 255, 0.16));
                p.rect_stroke(rr, CornerRadius::same(6), Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
                // live info next to the cursor
                if let (Some(&first), Some(&last)) = (self.sel.first(), self.sel.last()) {
                    let n = self.sel.len();
                    let dur_ms = ms_at.get(last + 1).copied().unwrap_or(0.0) - ms_at.get(first).copied().unwrap_or(0.0);
                    bubble(&fg, pp + Vec2::new(14.0, -34.0), &t!("เลือก {} เฟรม ({}–{}) · {:.2} s", n, first + 1, last + 1, dur_ms / 1000.0), None);
                }
                ctx.request_repaint();
            }
            if !down {
                if let Some(&f) = self.sel.first() {
                    self.anchor = f;
                    self.cur = f;
                }
                self.band = None;
            }
        }
        // drag-to-move
        if let Some(set) = self.drag_frames.clone() {
            let down = ctx.input(|i| i.pointer.any_down());
            if let Some(g) = hover_gap {
                let gx = if g < xs.len() { xs[g].0 } else { content_w } - gap / 2.0;
                let x = area.left() + gx - s;
                p.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.top() + img_h)], Stroke::new(3.0, GRAD[3]));
            }
            // ghost of what is being dragged + where it lands
            if let (Some(pp), Some(&p0)) = (ctx.input(|i| i.pointer.latest_pos()), set.first()) {
                if let Some(f) = self.order.get(p0).and_then(|fi| self.frames.get(*fi)) {
                    let where_ = match hover_gap {
                        Some(0) => t!("ไปไว้หน้าสุด").to_string(),
                        Some(g) => t!("ไปไว้หลังเฟรม {}", g),
                        None => t!("ลากไปวางระหว่างเฟรม").to_string(),
                    };
                    let label = if set.len() > 1 { t!("ย้าย {} เฟรม · {}", set.len(), where_) } else { t!("ย้ายเฟรม {} · {}", p0 + 1, where_) };
                    bubble(&fg, pp + Vec2::new(16.0, -96.0), &label, Some(&f.tex));
                }
            }
            // auto-scroll near the edges
            if let Some(pp) = ptr {
                if pp.x < area.left() + 30.0 {
                    self.strip_scroll -= 8.0;
                } else if pp.x > area.right() - 30.0 {
                    self.strip_scroll += 8.0;
                }
                ctx.request_repaint();
            }
            if !down {
                if let Some(g) = hover_gap {
                    if !(set.len() == 1 && (g == set[0] || g == set[0] + 1)) {
                        self.move_frames(&set, g);
                    }
                }
                self.drag_frames = None;
            }
        }
        if let (Some((pos, img)), None) = (hovered, ctx.input(|i| i.pointer.any_down()).then_some(())) {
            if let Some(f) = self.order.get(pos).and_then(|fi| self.frames.get(*fi)) {
                let t0 = ms_at.get(pos).copied().unwrap_or(0.0) / 1000.0;
                let mut label = format!("{} {} · {} · {} ms", t!("เฟรม"), pos + 1, fmt_time(t0, true), f.delay);
                if self.segs.len() > 1 {
                    if let Some(sg) = self.segs.get(f.seg) {
                        label.push_str(&format!(" · {}", ellipsize(&sg.m.name(), 18)));
                    }
                }
                if !f.on {
                    label.push_str(&format!(" · {}", t!("ปิดอยู่")));
                }
                // above the strip, centred on the frame
                let at = Pos2::new(img.center().x - 90.0, area.top() - 150.0);
                bubble(&fg, at, &label, Some(&f.tex));
            }
        }
        if let Some((pos, k)) = ctx_act {
            self.cur = pos;
            match k {
                0 => {
                    if !self.sel.contains(&pos) {
                        self.sel = [pos].into();
                    }
                    self.duplicate();
                }
                1 => {
                    self.snap();
                    let fi = self.order[pos];
                    self.frames[fi].on = !self.frames[fi].on;
                }
                2 => {
                    if !self.sel.contains(&pos) {
                        self.sel = [pos].into();
                    }
                    self.copy();
                }
                3 => self.paste(),
                4 => msg = self.pick_append(Some(pos + 1)),
                _ => {
                    self.snap();
                    let targets: Vec<usize> = if self.sel.contains(&pos) { self.sel.iter().copied().collect() } else { vec![pos] };
                    for p in targets {
                        let fi = self.order[p];
                        self.frames[fi].delay = self.delay_edit;
                    }
                }
            }
        }
        if let Some((pos, dbl)) = click {
            self.playing = false;
            self.cur = pos;
            if dbl {
                self.snap();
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
        // scrollbar
        if content_w > area.width() {
            let bar = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - 3.0), Pos2::new(area.right(), area.bottom()));
            let frac = area.width() / content_w;
            let x0 = bar.left() + bar.width() * (s / content_w);
            p.rect_filled(Rect::from_min_size(Pos2::new(x0, bar.top()), Vec2::new(bar.width() * frac, 3.0)), CornerRadius::same(2), ink3().gamma_multiply(0.6));
        }
        msg
    }

    fn pick_append(&mut self, at: Option<usize>) -> Option<String> {
        let fs = rfd::FileDialog::new().add_filter(t!("ภาพ / GIF / วิดีโอ"), &ext_all()).pick_files()?;
        let mut n = 0;
        let mut first = true;
        for f in fs {
            match media::probe(&f) {
                Ok(m) if m.has_video => {
                    // several files inserted together keep the picked order: the 2nd goes right after the 1st…
                    let ins = match at {
                        None => None,
                        Some(p) if first => Some(p),
                        Some(_) => Some(AFTER_LAST),
                    };
                    // videos: pick the part to use first (later pictures wait behind them to keep the order)
                    if Self::wants_cut(&m) || !self.range_q.is_empty() {
                        self.ask_range(m, RangeFor::Join(ins));
                    } else {
                        self.append(m, ins);
                        n += 1;
                    }
                    first = false;
                }
                Ok(_) => {}
                Err(e) => return Some(e),
            }
        }
        (n > 0 && self.range_q.is_empty()).then(|| t!("กำลังต่อ {} ไฟล์…", n).to_string())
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
        if self.segs.iter().any(|s| media::same_file(&outp, &s.m.path)) || media::same_file(&outp, &m.path) {
            return Some(t!("ห้ามบันทึกทับไฟล์ต้นฉบับ").to_string());
        }
        let dir = self.dir.clone()?;
        let sp = self.opt.speed.max(0.05);
        let delays: Vec<f32> = seq.iter().map(|fi| (self.frames[*fi].delay as f32 / sp / 1000.0).max(0.02)).collect();
        let files: Vec<PathBuf> = seq.iter().map(|fi| self.frames[*fi].file.clone()).collect();
        let (_w, h) = self.frames.first().map(|f| (f.tex.size()[0] as u32, f.tex.size()[1] as u32)).unwrap_or((2, 2));
        let args_for = |files: &[PathBuf]| -> Option<(Vec<String>, f64)> {
            // concat list with per-frame durations
            let list = dir.join("list.ffconcat");
            let mut s = String::from("ffconcat version 1.0\n");
            let mut total = 0.0;
            for (f, d) in files.iter().zip(&delays) {
                total += *d as f64;
                s.push_str(&format!("file '{}'\nduration {:.3}\n", f.to_string_lossy().replace('\\', "/"), d));
            }
            s.push_str(&format!("file '{}'\n", files.last()?.to_string_lossy().replace('\\', "/")));
            std::fs::write(&list, s).ok()?;
            Some((self.export_args(&list, &outp, h), total))
        };
        if self.stickers.iter().all(|st| st.hidden) {
            let Some((a, total)) = args_for(&files) else { return Some("write failed".into()) };
            render::run(a, outp, total, self.job.clone(), ctx.clone());
            return None;
        }
        // stickers: composite every output frame first (in the background), then encode
        let job = self.job.clone();
        {
            let mut j = job.lock().unwrap();
            *j = Job { running: true, label: "bake".into(), ..Default::default() };
        }
        let baked = {
            // bake needs &self data: copy what the thread needs
            let me = BakeIn { seq: seq.clone(), studio: self };
            me.prepare()
        };
        let ctx2 = ctx.clone();
        let this_dir = dir.clone();
        let g = (self.opt.clone(), self.fmt, self.top.clone(), self.bottom.clone(), self.cap_size, self.cap_color);
        std::thread::spawn(move || {
            let r = baked.run(job.clone());
            match r {
                Ok(files) => {
                    let list = this_dir.join("list.ffconcat");
                    let mut s = String::from("ffconcat version 1.0\n");
                    let mut total = 0.0;
                    for (f, d) in files.iter().zip(&delays) {
                        total += *d as f64;
                        s.push_str(&format!("file '{}'\nduration {:.3}\n", f.to_string_lossy().replace('\\', "/"), d));
                    }
                    if let Some(l) = files.last() {
                        s.push_str(&format!("file '{}'\n", l.to_string_lossy().replace('\\', "/")));
                    }
                    if std::fs::write(&list, s).is_err() {
                        let mut j = job.lock().unwrap();
                        j.running = false;
                        j.done = Some(Err("write failed".into()));
                        return;
                    }
                    let tmp = GifStudio { opt: g.0, fmt: g.1, top: g.2, bottom: g.3, cap_size: g.4, cap_color: g.5, ..Default::default() };
                    let a = tmp.export_args(&list, &outp, h);
                    render::run(a, outp, total, job, ctx2);
                }
                Err(e) => {
                    let mut j = job.lock().unwrap();
                    j.running = false;
                    j.done = Some(Err(e));
                    ctx2.request_repaint();
                }
            }
        });
        None
    }

    fn export_args(&self, list: &std::path::Path, outp: &std::path::Path, h: u32) -> Vec<String> {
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
            let y = if *top { "h*0.04".to_string() } else { "h-text_h-h*0.04".to_string() };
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
        a
    }
}

/// Everything the background bake needs (no egui handles cross the thread).
struct BakeIn<'a> {
    seq: Vec<usize>,
    studio: &'a GifStudio,
}
struct Baked {
    plan: Vec<(usize, f64)>,
    files: Vec<PathBuf>,
    dir: PathBuf,
    w: u32,
    h: u32,
    stickers: Vec<(Arc<Vec<Vec<u8>>>, u32, u32, f32, f32, f32, f32, f32, usize, usize, bool)>,
    ms_at: Vec<f64>,
}
impl BakeIn<'_> {
    fn prepare(&self) -> Baked {
        let s = self.studio;
        let pos_of: std::collections::HashMap<usize, usize> = s.order.iter().enumerate().map(|(p, fi)| (*fi, p)).collect();
        let mut plan = vec![];
        let mut ms = 0.0;
        for &fi in &self.seq {
            plan.push((pos_of.get(&fi).copied().unwrap_or(0), ms));
            ms += s.frames[fi].delay as f64;
        }
        let (w, h) = s.frames.first().map(|f| (f.tex.size()[0] as u32, f.tex.size()[1] as u32)).unwrap_or((2, 2));
        Baked {
            plan,
            files: self.seq.iter().map(|fi| s.frames[*fi].file.clone()).collect(),
            dir: s.dir.clone().unwrap_or_else(media::work_dir),
            w,
            h,
            stickers: s.stickers.iter().filter(|st| !st.hidden).map(|st| (st.px.clone(), st.w, st.h, st.fps, st.x, st.y, st.scale, st.opacity, st.start, st.end, st.looped)).collect(),
            ms_at: s.ms_at(),
        }
    }
}
impl Baked {
    fn run(self, job: Arc<Mutex<Job>>) -> Result<Vec<PathBuf>, String> {
        let (w, h) = (self.w, self.h);
        let list = self.dir.join("bake-in.ffconcat");
        let mut s = String::from("ffconcat version 1.0\n");
        for f in &self.files {
            s.push_str(&format!("file '{}'\n", f.to_string_lossy().replace('\\', "/")));
        }
        std::fs::write(&list, s).map_err(|e| e.to_string())?;
        let out_dir = self.dir.join(format!("bake-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let mut dec = media::spawn(
            cmd(ffmpeg())
                .args(["-v", "error", "-nostdin", "-f", "concat", "-safe", "0", "-i"])
                .arg(&list)
                .args(["-vf", &format!("scale={w}:{h},format=rgba"), "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )
        .map_err(|e| e.to_string())?;
        let mut enc = match media::spawn(
            cmd(ffmpeg())
                .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", "25", "-i", "pipe:0", "-start_number", "0"])
                .arg(out_dir.join("b%05d.png"))
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        ) {
            Ok(e) => e,
            Err(e) => {
                let _ = dec.kill();
                return Err(e.to_string());
            }
        };
        let mut rd = dec.stdout.take().ok_or("dec")?;
        let mut wr = enc.stdin.take().ok_or("enc")?;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let total = self.plan.len().max(1);
        let mut k = 0;
        let mut res = Ok(());
        while k < self.plan.len() && rd.read_exact(&mut buf).is_ok() {
            if job.lock().unwrap().cancel {
                res = Err("cancel".to_string());
                break;
            }
            let (pos, _ms) = self.plan[k];
            for (px, sw, sh, fps, x, y, scale, op, start, end, looped) in &self.stickers {
                let Some(f) = layer_frame(px.len(), *fps, *start, *end, *looped, false, pos, &self.ms_at) else { continue };
                let dw = (w as f32 * scale).max(2.0);
                let dh = dw * *sh as f32 / *sw as f32;
                blit(&mut buf, w, h, &px[f], *sw, *sh, x * w as f32 - dw / 2.0, y * h as f32 - dh / 2.0, dw, dh, *op);
            }
            if wr.write_all(&buf).is_err() {
                res = Err("encode".into());
                break;
            }
            k += 1;
            job.lock().unwrap().frac = (k as f32 / total as f32).min(0.99);
        }
        drop(wr);
        let _ = dec.kill();
        let _ = dec.wait();
        let ok = enc.wait().map(|s| s.success()).unwrap_or(false);
        if res.is_err() {
            let _ = std::fs::remove_dir_all(&out_dir);
        }
        res?;
        if !ok || k == 0 {
            return Err("encode".into());
        }
        Ok((0..k).map(|i| out_dir.join(format!("b{i:05}.png"))).collect())
    }
}

/// Frame of a layer with `n` frames shown on sequence position `pos` (same rule in preview and export).
#[allow(clippy::too_many_arguments)]
fn layer_frame(n: usize, fps: f32, start: usize, end: usize, looped: bool, hidden: bool, pos: usize, ms_at: &[f64]) -> Option<usize> {
    if hidden || n == 0 || pos < start || pos > end {
        return None;
    }
    let t0 = ms_at.get(start).copied().unwrap_or(0.0);
    let t = ms_at.get(pos).copied().unwrap_or(t0);
    let k = ((t - t0).max(0.0) / 1000.0 * fps as f64).floor() as usize;
    Some(if looped { k % n } else { k.min(n - 1) })
}

/// sticker rect on screen for a frame drawn at `r`
fn sticker_rect(st: &Sticker, r: Rect) -> Rect {
    let w = r.width() * st.scale;
    let h = w * st.h as f32 / st.w.max(1) as f32;
    Rect::from_center_size(Pos2::new(r.left() + st.x * r.width(), r.top() + st.y * r.height()), Vec2::new(w, h))
}

/// Draw RGBA `src` (straight alpha) scaled into the rect (x0, y0, dw, dh) of `dst` (bilinear, alpha-over).
#[allow(clippy::too_many_arguments)]
pub fn blit(dst: &mut [u8], w: u32, h: u32, src: &[u8], sw: u32, sh: u32, x0: f32, y0: f32, dw: f32, dh: f32, opacity: f32) {
    let xa = x0.floor().max(0.0) as i64;
    let ya = y0.floor().max(0.0) as i64;
    let xb = (x0 + dw).ceil().min(w as f32) as i64;
    let yb = (y0 + dh).ceil().min(h as f32) as i64;
    let (swf, shf) = (sw as f32, sh as f32);
    for y in ya..yb {
        let v = ((y as f32 + 0.5 - y0) / dh * shf - 0.5).clamp(0.0, shf - 1.0);
        let vy = v.floor() as u32;
        let fy = v - vy as f32;
        let vy1 = (vy + 1).min(sh - 1);
        for x in xa..xb {
            let u = ((x as f32 + 0.5 - x0) / dw * swf - 0.5).clamp(0.0, swf - 1.0);
            let ux = u.floor() as u32;
            let fx = u - ux as f32;
            let ux1 = (ux + 1).min(sw - 1);
            let mut c = [0f32; 4];
            // premultiplied bilinear
            for (k, (sx, sy, wgt)) in [(ux, vy, (1.0 - fx) * (1.0 - fy)), (ux1, vy, fx * (1.0 - fy)), (ux, vy1, (1.0 - fx) * fy), (ux1, vy1, fx * fy)].into_iter().enumerate() {
                let _ = k;
                let i = ((sy * sw + sx) * 4) as usize;
                let a = src[i + 3] as f32 / 255.0;
                c[0] += src[i] as f32 * a * wgt;
                c[1] += src[i + 1] as f32 * a * wgt;
                c[2] += src[i + 2] as f32 * a * wgt;
                c[3] += a * wgt;
            }
            let a = c[3] * opacity;
            if a <= 0.0 {
                continue;
            }
            let i = ((y as u32 * w + x as u32) * 4) as usize;
            let da = dst[i + 3] as f32 / 255.0;
            let oa = a + da * (1.0 - a);
            for k in 0..3 {
                let s = c[k] * opacity; // premultiplied source
                let d = dst[i + k] as f32 * da;
                dst[i + k] = if oa > 0.0 { ((s + d * (1.0 - a)) / oa).round().clamp(0.0, 255.0) as u8 } else { 0 };
            }
            dst[i + 3] = (oa * 255.0).round() as u8;
        }
    }
}

/// A small floating card: optional picture (about 180 px wide) above one line of text, top-left at `at`.
fn bubble(p: &egui::Painter, at: Pos2, text: &str, tex: Option<&TextureHandle>) {
    let g = p.layout_no_wrap(text.to_string(), font(11.5), Color32::WHITE);
    let img_sz = tex.map(|t| {
        let sz = t.size_vec2();
        let w = 180.0f32;
        Vec2::new(w, (w * sz.y / sz.x.max(1.0)).clamp(40.0, 140.0))
    });
    let w = g.size().x.max(img_sz.map(|s| s.x).unwrap_or(0.0)) + 16.0;
    let h = g.size().y + 12.0 + img_sz.map(|s| s.y + 6.0).unwrap_or(0.0);
    // keep it on screen
    let clip = p.clip_rect();
    let x = at.x.clamp(clip.left() + 4.0, (clip.right() - w - 4.0).max(clip.left() + 4.0));
    let y = at.y.clamp(clip.top() + 4.0, (clip.bottom() - h - 4.0).max(clip.top() + 4.0));
    let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    p.rect_filled(r, CornerRadius::same(12), rgba(16, 18, 40, 0.92));
    p.rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, rgba(255, 255, 255, 0.18)), egui::StrokeKind::Inside);
    let mut ty = r.top() + 6.0;
    if let (Some(t), Some(sz)) = (tex, img_sz) {
        let ir = Rect::from_min_size(Pos2::new(r.center().x - sz.x / 2.0, ty), sz);
        p.rect_filled(ir, CornerRadius::same(6), Color32::BLACK);
        p.image(t.id(), ir, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        ty += sz.y + 6.0;
    }
    p.galley(Pos2::new(r.left() + 8.0, ty), g, Color32::WHITE);
}

fn small_btn(ui: &mut Ui, s: &str) -> bool {
    let g = ui.painter().layout_no_wrap(s.to_string(), font(11.5), ACCENT);
    let (r, resp) = ui.allocate_exact_size(g.size() + Vec2::new(14.0, 8.0), Sense::click());
    ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() { hover_fill() } else { track() });
    ui.painter().galley(r.center() - g.size() / 2.0, g, ACCENT);
    resp.clicked()
}
