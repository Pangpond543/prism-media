//! Advanced editor ("ขั้นสูง"): multi-track timeline, keyframes + curve editor, transitions, titles,
//! colour page, effects, masks, speed ramps, audio tracks — rendered by our own engine so the preview
//! and the export are the same pixels.
pub mod anim;
pub mod audio;
pub mod decode;
pub mod engine;
pub mod export;
pub mod grade;
pub mod model;
pub mod presets;
pub mod ui_graph;
pub mod ui_inspector;
pub mod ui_timeline;
pub mod ui_viewer;

use crate::project::{Media, Project};
use crate::render::Job;
use anim::Anim;
use model::*;
use prism_shell::eframe::egui::{self, Key, TextureHandle};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// what the mouse is doing on the timeline
#[derive(Clone, Debug)]
pub enum Drag {
    /// moving clips: (ids, grab offset of the primary clip, origin track of the primary, original starts & tracks)
    Move { ids: Vec<u64>, primary: u64, grab: f64, track0: usize, orig: Vec<(u64, usize, f64)> },
    /// trimming one edge: (id, left edge?, original start/inp/out)
    Trim { id: u64, left: bool, start: f64, inp: f64, out: f64, keys_shift: bool },
    /// dragging keyframes of a clip on the timeline row: (clip, time, original keyframe times)
    Keys { id: u64, t0: f64, orig: Vec<(String, usize, f64)> },
    /// rubber band selection from this timeline point
    Band { t: f64, y: f32 },
    Fade { id: u64, inn: bool },
    Trans { id: u64, d0: f32 },
}

#[derive(Default)]
pub struct GraphState {
    /// parameter ids drawn in the curve editor (empty = all animated)
    pub show: BTreeSet<String>,
    /// selected keys: (param id, key index)
    pub sel: BTreeSet<(String, usize)>,
    pub t_zoom: f32,
    pub t_scroll: f32,
    pub drag: Option<(String, usize, u8, f64, f32)>, // (param, key, part 0=key 1=out 2=in, t0, v0)
    pub band: Option<egui::Pos2>,
    pub fit_once: bool,
}

pub struct ViewerState {
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub guides: bool,
    /// preview resolution: 0 = full, 1 = half, 2 = quarter
    pub quality: u8,
    pub drag: Option<(u8, egui::Pos2, f32, f32, f32, f32)>, // (handle, start, x, y, scale, rot)
    pub show_mask: bool,
}
impl Default for ViewerState {
    fn default() -> Self {
        Self { zoom: 1.0, pan: egui::Vec2::ZERO, guides: false, quality: 1, drag: None, show_mask: true }
    }
}

pub enum AdvMsg {
    Peaks(PathBuf, Vec<f32>),
    Reverse(u64, Result<(PathBuf, f64, f64), String>),
}

pub struct AdvState {
    pub p: AdvProject,
    pub gen: u64,
    pub shared: Arc<Mutex<Arc<AdvProject>>>,
    last_seen: AdvProject,
    pub sel: Vec<u64>,
    pub sel_track: usize,
    pub playhead: f64,
    pub playing: bool,
    play_t0: f64,
    play_start: Instant,
    audio: Option<audio::AudioOut>,
    pub preview: Option<engine::Preview>,
    pub tex: Option<TextureHandle>,
    pub tex_t: f64,
    last_req: (f64, u64, u32, u32),
    pub frame_ms: f32,
    pub zoom: f32,
    pub scroll: f32,
    pub vscroll: f32,
    pub undo: Vec<AdvProject>,
    pub redo: Vec<AdvProject>,
    snap: AdvProject,
    pub clipboard: Vec<(usize, AClip)>,
    pub tab: usize,
    pub bottom: u8,
    pub graph: GraphState,
    pub drag: Option<Drag>,
    pub snap_on: bool,
    pub loop_play: bool,
    pub viewer: ViewerState,
    pub peaks: HashMap<PathBuf, Arc<Vec<f32>>>,
    peaks_asked: HashSet<PathBuf>,
    pub tx: Sender<AdvMsg>,
    rx: Receiver<AdvMsg>,
    pub job: Arc<Mutex<Job>>,
    pub matte_job: Arc<Mutex<Job>>,
    pub matte_clip: Option<u64>,
    pub rev_busy: HashMap<u64, Arc<AtomicBool>>,
    pub picking: bool,
    pub mask_sel: usize,
    pub toast: Option<(String, bool)>,
    pub proj_path: Option<PathBuf>,
    pub auto_done: bool,
    pub band_sel: Vec<u64>,
    /// export asked for while reversed copies were still being made (Some(None) = ask for a file then)
    pub pending_export: Option<Option<PathBuf>>,
}

impl Default for AdvState {
    fn default() -> Self {
        let p = AdvProject::default();
        let (tx, rx) = channel();
        Self {
            sel_track: p.video_tracks().last().unwrap_or(0),
            shared: Arc::new(Mutex::new(Arc::new(p.clone()))),
            last_seen: p.clone(),
            snap: p.clone(),
            p,
            gen: 1,
            sel: vec![],
            playhead: 0.0,
            playing: false,
            play_t0: 0.0,
            play_start: Instant::now(),
            audio: None,
            preview: None,
            tex: None,
            tex_t: -1.0,
            last_req: (-1.0, 0, 0, 0),
            frame_ms: 0.0,
            zoom: 60.0,
            scroll: 0.0,
            vscroll: 0.0,
            undo: vec![],
            redo: vec![],
            clipboard: vec![],
            tab: 0,
            bottom: 0,
            graph: GraphState { t_zoom: 120.0, ..Default::default() },
            drag: None,
            snap_on: true,
            loop_play: false,
            viewer: ViewerState::default(),
            peaks: HashMap::new(),
            peaks_asked: HashSet::new(),
            tx,
            rx,
            job: Default::default(),
            matte_job: Default::default(),
            matte_clip: None,
            rev_busy: HashMap::new(),
            picking: false,
            mask_sel: 0,
            toast: None,
            proj_path: None,
            auto_done: false,
            band_sel: vec![],
            pending_export: None,
        }
    }
}

impl AdvState {
    /// a reversed clip whose reversed copy is missing or still being made
    pub fn rev_pending(&self) -> bool {
        self.p.tracks.iter().flat_map(|t| t.clips.iter()).any(|c| {
            c.reverse && !c.is_still() && (self.rev_busy.contains_key(&c.id) || c.rev_file.as_ref().is_none_or(|f| !f.exists()) || (c.rev_range.0 - c.inp).abs() > 1e-3 || (c.rev_range.1 - c.out).abs() > 1e-3)
        })
    }
    pub fn fr(&self) -> f64 {
        self.p.frame()
    }
    /// keyframe tolerance: half a frame
    pub fn tol(&self) -> f64 {
        self.p.frame() * 0.5
    }
    pub fn primary(&self) -> Option<&AClip> {
        self.sel.first().and_then(|id| self.p.clip(*id))
    }
    pub fn primary_mut(&mut self) -> Option<&mut AClip> {
        let id = *self.sel.first()?;
        self.p.clip_mut(id)
    }
    /// playhead in the primary clip's local time
    pub fn local_t(&self) -> f64 {
        self.primary().map(|c| (self.playhead - c.start).clamp(0.0, c.len())).unwrap_or(0.0)
    }

    // ------------------------------------------------------------------ change tracking / undo
    /// call once per frame: publishes edits to the preview / audio and records undo steps
    pub fn track_changes(&mut self, pointer_down: bool, typing: bool) {
        if self.p != self.last_seen {
            self.last_seen = self.p.clone();
            self.gen += 1;
            *self.shared.lock().unwrap() = Arc::new(self.p.clone());
        }
        if self.p != self.snap && !pointer_down && !typing {
            self.undo.push(std::mem::replace(&mut self.snap, self.p.clone()));
            if self.undo.len() > 150 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }
    pub fn undo_redo(&mut self, redo: bool) {
        let from = if redo { self.redo.pop() } else { self.undo.pop() };
        if let Some(prev) = from {
            let cur = std::mem::replace(&mut self.p, prev.clone());
            if redo {
                self.undo.push(cur);
            } else {
                self.redo.push(cur);
            }
            self.snap = prev;
            self.sel.retain(|id| self.p.find(*id).is_some());
        }
    }
    pub fn load(&mut self, p: AdvProject) {
        self.stop();
        self.p = p;
        self.snap = self.p.clone();
        self.undo.clear();
        self.redo.clear();
        self.sel.clear();
        self.playhead = 0.0;
        self.graph.sel.clear();
        self.sel_track = self.p.video_tracks().last().unwrap_or(0);
    }

    // ------------------------------------------------------------------ transport
    pub fn clock(&self) -> f64 {
        if !self.playing {
            return self.playhead;
        }
        match &self.audio {
            Some(a) if a.ok() => self.play_t0 + a.played() as f64 / decode::SR as f64,
            _ => self.play_t0 + self.play_start.elapsed().as_secs_f64(),
        }
    }
    pub fn play(&mut self) {
        if self.playing {
            return;
        }
        let dur = self.p.duration();
        if self.playhead >= dur - self.fr() {
            self.playhead = 0.0;
        }
        self.playing = true;
        self.play_t0 = self.playhead;
        self.play_start = Instant::now();
        let m = audio::Mixer::new(self.shared.clone(), self.playhead, false);
        self.audio = Some(audio::AudioOut::start(m));
    }
    pub fn stop(&mut self) {
        if self.playing {
            self.playhead = self.p.snap_frame(self.clock());
        }
        self.playing = false;
        self.audio = None;
    }
    pub fn toggle_play(&mut self) {
        if self.playing {
            self.stop()
        } else {
            self.play()
        }
    }
    pub fn seek(&mut self, t: f64) {
        let was = self.playing;
        if was {
            self.playing = false;
            self.audio = None;
        }
        self.playhead = t.clamp(0.0, self.p.duration().max(0.0));
        if was {
            self.play();
        }
    }
    pub fn step(&mut self, frames: i32) {
        self.stop();
        let t = self.p.snap_frame(self.playhead) + frames as f64 * self.fr();
        self.seek(t);
    }
    /// per-frame: advance the playhead from the clock, stop / loop at the end
    pub fn tick(&mut self) {
        if !self.playing {
            return;
        }
        let t = self.clock();
        let dur = self.p.duration();
        if t >= dur {
            if self.loop_play && dur > 0.0 {
                self.playing = false;
                self.audio = None;
                self.playhead = 0.0;
                self.play();
            } else {
                self.stop();
                self.playhead = dur;
            }
        } else {
            self.playhead = t;
        }
    }
    /// ask the render thread for the frame at the playhead when something changed
    pub fn request_frame(&mut self, ctx: &egui::Context, w: u32, h: u32) {
        if crate::log_on() {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let t0 = T0.get_or_init(Instant::now);
            if n % 60 == 0 {
                eprintln!("UI frames {n} in {:.2}s", t0.elapsed().as_secs_f32());
            }
        }
        let pv = self.preview.get_or_insert_with(|| engine::Preview::new(ctx.clone()));
        while let Ok(f) = pv.rx.try_recv() {
            pv.busy = false;
            self.frame_ms = f.ms;
            let img = egui::ColorImage::from_rgba_premultiplied([f.w as usize, f.h as usize], &f.px);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("adv-preview", img, egui::TextureOptions::LINEAR)),
            }
            self.tex_t = f.t;
            if crate::log_on() {
                eprintln!("FRAME t={:.3} ms={:.1} {}x{} playing={}", f.t, f.ms, f.w, f.h, self.playing);
            }
        }
        let key = (self.playhead, self.gen, w, h);
        if !pv.busy && key != self.last_req && w > 8 && h > 8 {
            self.last_req = key;
            pv.send(engine::Req { t: self.playhead, proj: self.shared.lock().unwrap().clone(), w, h, playing: self.playing, gen: self.gen });
        }
    }

    pub fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                AdvMsg::Peaks(p, v) => {
                    self.peaks.insert(p, Arc::new(v));
                }
                AdvMsg::Reverse(id, r) => {
                    self.rev_busy.remove(&id);
                    match r {
                        Ok((f, a, b)) => {
                            if let Some(c) = self.p.clip_mut(id) {
                                c.rev_file = Some(f);
                                c.rev_range = (a, b);
                            }
                            self.toast = Some((prism_shell::t!("เตรียมคลิปย้อนกลับเสร็จแล้ว").into(), true));
                        }
                        Err(e) if e == "cancel" => {}
                        Err(e) => self.toast = Some((format!("{} {e}", prism_shell::t!("เตรียมคลิปย้อนกลับไม่สำเร็จ:")), false)),
                    }
                }
            }
        }
        // reversed copies that are missing or stale
        let todo: Vec<(u64, PathBuf, f64, f64)> = self
            .p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.reverse && !self.rev_busy.contains_key(&c.id))
            .filter(|c| c.rev_file.as_ref().is_none_or(|f| !f.exists()) || (c.rev_range.0 - c.inp).abs() > 1e-3 || (c.rev_range.1 - c.out).abs() > 1e-3)
            .filter_map(|c| c.media().map(|m| (c.id, m.path.clone(), c.inp, c.out)))
            .collect();
        for (id, src, a, b) in todo {
            let cancel = Arc::new(AtomicBool::new(false));
            self.rev_busy.insert(id, cancel.clone());
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let dst = crate::media::work_dir().join(format!("rev-{id}-{}.mkv", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
                let r = decode::make_reverse(&src, a, b, &dst, &cancel).map(|_| (dst, a, b));
                let _ = tx.send(AdvMsg::Reverse(id, r));
            });
        }
    }

    /// waveform for an audio file (computed once in the background)
    pub fn peaks_for(&mut self, p: &PathBuf) -> Option<Arc<Vec<f32>>> {
        if let Some(v) = self.peaks.get(p) {
            return Some(v.clone());
        }
        if self.peaks_asked.insert(p.clone()) {
            let tx = self.tx.clone();
            let p = p.clone();
            std::thread::spawn(move || {
                let v = decode::peaks(&p);
                let _ = tx.send(AdvMsg::Peaks(p, v));
            });
        }
        None
    }

    // ------------------------------------------------------------------ editing
    fn track_for(&self, audio: bool, at: f64, len: f64) -> Option<usize> {
        let kind = if audio { TrackKind::Audio } else { TrackKind::Video };
        // the selected track if it fits, else the first free one of the right kind (bottom video first)
        if self.p.tracks.get(self.sel_track).is_some_and(|t| t.kind == kind && !t.lock) && !self.p.overlaps(self.sel_track, at, len, &[]) {
            return Some(self.sel_track);
        }
        let mut cands: Vec<usize> = self.p.tracks.iter().enumerate().filter(|(_, t)| t.kind == kind && !t.lock).map(|(i, _)| i).collect();
        if !audio {
            cands.reverse();
        }
        cands.iter().copied().find(|&ti| !self.p.overlaps(ti, at, len, &[])).or(cands.first().copied())
    }

    /// add media at the playhead (on a free track of the right kind; a new track when none is free)
    pub fn add_media(&mut self, m: &Media) {
        let audio_only = !m.has_video;
        let len = if m.is_image { 5.0 } else { m.dur.max(0.04) };
        let at = self.p.snap_frame(self.playhead);
        let ti = match self.track_for(audio_only, at, len) {
            Some(ti) if !self.p.overlaps(ti, at, len, &[]) => ti,
            _ => self.p.add_track(if audio_only { TrackKind::Audio } else { TrackKind::Video }),
        };
        let id = self.p.new_id();
        let c = AClip { id, src: crate::adv::model::Src::Media(m.clone()), start: at, inp: 0.0, out: len, ..Default::default() };
        let end = c.end();
        self.p.tracks[ti].clips.push(c);
        self.p.tracks[ti].sort();
        self.sel = vec![id];
        self.sel_track = ti;
        if m.has_audio && !m.is_image {
            self.peaks_for(&m.path);
        }
        // first clip: frame the project on it
        if self.p.tracks.iter().map(|t| t.clips.len()).sum::<usize>() == 1 && m.has_video && m.w > 0 {
            self.p.w = m.w.max(16) & !1;
            self.p.h = m.h.max(16) & !1;
            if m.fps > 1.0 && m.fps < 121.0 && !m.is_image {
                self.p.fps = (m.fps * 1000.0).round() / 1000.0;
            }
        }
        let _ = end;
    }
    pub fn add_title(&mut self) {
        let at = self.p.snap_frame(self.playhead);
        let first = self.p.video_tracks().next();
        let ti = match first {
            Some(t) => t,
            None => self.p.add_track(TrackKind::Video),
        };
        // titles go on the top video track; make a new top track when it's busy there
        let ti = if self.p.overlaps(ti, at, 4.0, &[]) { self.p.add_track(TrackKind::Video) } else { ti };
        let id = self.p.new_id();
        let c = AClip { id, src: Src::Title(Title { text: prism_shell::t!("ข้อความ").into(), ..Default::default() }), start: at, inp: 0.0, out: 4.0, ..Default::default() };
        self.p.tracks[ti].clips.push(c);
        self.p.tracks[ti].sort();
        self.sel = vec![id];
        self.tab = 7;
    }
    pub fn add_solid(&mut self, col: [u8; 3]) {
        let at = self.p.snap_frame(self.playhead);
        let ti = match self.track_for(false, at, 5.0) {
            Some(t) if !self.p.overlaps(t, at, 5.0, &[]) => t,
            _ => self.p.add_track(TrackKind::Video),
        };
        let id = self.p.new_id();
        self.p.tracks[ti].clips.push(AClip { id, src: Src::Solid(col), start: at, inp: 0.0, out: 5.0, ..Default::default() });
        self.p.tracks[ti].sort();
        self.sel = vec![id];
    }

    /// split the selected clips (or every clip under the playhead when nothing is selected)
    pub fn split(&mut self) -> usize {
        let t = self.p.snap_frame(self.playhead);
        let fr = self.fr();
        let targets: Vec<u64> = self
            .p
            .tracks
            .iter()
            .filter(|tr| !tr.lock)
            .flat_map(|tr| tr.clips.iter())
            .filter(|c| t > c.start + fr * 0.5 && t < c.end() - fr * 0.5)
            .filter(|c| self.sel.is_empty() || self.sel.contains(&c.id))
            .map(|c| c.id)
            .collect();
        let mut n = 0;
        let mut new_sel = vec![];
        for id in targets {
            let Some((ti, ci)) = self.p.find(id) else { continue };
            let c = self.p.tracks[ti].clips[ci].clone();
            let local = t - c.start;
            let src_cut = if c.is_still() { c.inp + local } else { c.src_time(local) };
            let mut a = c.clone();
            let mut b = c;
            let nid = self.p.new_id();
            b.id = nid;
            if a.is_still() {
                a.out = a.inp + local;
                b.inp = 0.0;
                b.out = (b.out - b.inp) - local;
            } else if a.reverse {
                // reversed: the first part on the timeline is the END of the source
                // (src_time of a reversed clip = offset back from `out`)
                let cut = (a.out - src_cut).clamp(a.inp, a.out);
                a.inp = cut;
                b.out = cut;
                a.rev_file = None;
                b.rev_file = None;
            } else {
                a.out = src_cut;
                b.inp = src_cut;
            }
            a.fade_out = 0.0;
            b.fade_in = 0.0;
            b.trans_in = None;
            b.start = t;
            // keys: the second half keeps its keys shifted to its own start
            for an in b.p.values_mut() {
                let at = an.eval(local);
                an.shift(-local);
                an.keys.retain(|k| k.t >= -1e-6);
                if !an.keys.is_empty() && an.keys[0].t > 1e-6 {
                    an.add_key(0.0, at);
                }
            }
            for an in a.p.values_mut() {
                let at = an.eval(local);
                let had = an.keys.iter().any(|k| k.t > local);
                an.keys.retain(|k| k.t <= local + 1e-6);
                if had {
                    an.add_key(local, at);
                }
            }
            self.p.tracks[ti].clips[ci] = a;
            self.p.tracks[ti].clips.push(b);
            self.p.tracks[ti].sort();
            new_sel.push(nid);
            n += 1;
        }
        if n > 0 {
            self.sel = new_sel;
        }
        n
    }
    pub fn delete_sel(&mut self, ripple: bool) {
        let ids = self.sel.clone();
        for id in ids {
            if let Some((ti, ci)) = self.p.find(id) {
                if self.p.tracks[ti].lock {
                    continue;
                }
                let c = self.p.tracks[ti].clips.remove(ci);
                if ripple {
                    let len = c.len();
                    for o in self.p.tracks[ti].clips.iter_mut().filter(|o| o.start >= c.start) {
                        o.start = (o.start - len).max(0.0);
                    }
                }
            }
        }
        self.sel.clear();
    }
    pub fn copy(&mut self, cut: bool) {
        let mut v = vec![];
        let t0 = self.sel.iter().filter_map(|id| self.p.clip(*id)).map(|c| c.start).fold(f64::MAX, f64::min);
        for id in &self.sel {
            if let Some((ti, ci)) = self.p.find(*id) {
                let mut c = self.p.tracks[ti].clips[ci].clone();
                c.start -= t0;
                v.push((ti, c));
            }
        }
        if !v.is_empty() {
            self.clipboard = v;
            if cut {
                self.delete_sel(false);
            }
        }
    }
    pub fn paste(&mut self) {
        let at = self.p.snap_frame(self.playhead);
        let mut sel = vec![];
        for (ti, c) in self.clipboard.clone() {
            let ti = if self.p.tracks.get(ti).is_some_and(|t| t.kind == if c.has_video() { TrackKind::Video } else { TrackKind::Audio }) { ti } else { self.track_for(!c.has_video(), at, c.len()).unwrap_or(0) };
            let mut c = c;
            c.id = self.p.new_id();
            let len = c.len();
            c.start = self.p.free_at(ti, at + c.start, len, 0);
            sel.push(c.id);
            self.p.tracks[ti].clips.push(c);
            self.p.tracks[ti].sort();
        }
        self.sel = sel;
    }
    pub fn duplicate(&mut self) {
        let mut sel = vec![];
        for id in self.sel.clone() {
            let Some((ti, ci)) = self.p.find(id) else { continue };
            let mut c = self.p.tracks[ti].clips[ci].clone();
            c.id = self.p.new_id();
            let len = c.len();
            c.start = self.p.free_at(ti, c.end(), len, 0);
            sel.push(c.id);
            self.p.tracks[ti].clips.push(c);
            self.p.tracks[ti].sort();
        }
        if !sel.is_empty() {
            self.sel = sel;
        }
    }
    /// move selected clips by whole frames (Alt + ← →)
    pub fn nudge(&mut self, frames: i32) {
        let d = frames as f64 * self.fr();
        let ids = self.sel.clone();
        for id in &ids {
            if let Some((ti, _)) = self.p.find(*id) {
                let c = self.p.clip(*id).unwrap();
                let ns = (c.start + d).max(0.0);
                if !self.p.overlaps(ti, ns, c.len(), &ids) {
                    self.p.clip_mut(*id).unwrap().start = ns;
                }
            }
        }
    }
    /// edit points (clip starts / ends) for ↑ ↓
    pub fn edit_points(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self.p.tracks.iter().flat_map(|t| t.clips.iter().flat_map(|c| [c.start, c.end()])).collect();
        v.extend(self.p.markers.iter().map(|m| m.t));
        v.push(0.0);
        v.sort_by(|a, b| a.total_cmp(b));
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        v
    }
    pub fn jump_edit(&mut self, next: bool) {
        let t = self.playhead;
        let pts = self.edit_points();
        let to = if next { pts.iter().copied().find(|p| *p > t + 1e-4) } else { pts.iter().rev().copied().find(|p| *p < t - 1e-4) };
        if let Some(to) = to {
            self.seek(to);
        }
    }
    /// keyframe navigation on the primary clip
    pub fn jump_key(&mut self, next: bool) {
        let Some(c) = self.primary() else { return };
        let lt = self.playhead - c.start;
        let times = c.key_times();
        let to = if next { times.iter().copied().find(|k| *k > lt + 1e-4) } else { times.iter().rev().copied().find(|k| *k < lt - 1e-4) };
        if let Some(k) = to {
            let s = c.start;
            self.seek(s + k);
        }
    }
    /// add (or remove) a key on each of `ids` at the playhead
    pub fn key_params(&mut self, ids: &[&str]) {
        let lt = self.local_t();
        let tol = self.tol();
        let Some(c) = self.primary_mut() else { return };
        let any_here = ids.iter().any(|id| c.anim(id).is_some_and(|a| a.key_at(lt, tol).is_some()));
        for id in ids {
            let a = c.anim_mut(id);
            match a.key_at(lt, tol) {
                Some(i) if any_here => {
                    let cur = a.eval(lt);
                    a.keys.remove(i);
                    if a.keys.is_empty() {
                        a.v = cur;
                    }
                }
                None if !any_here => {
                    let v = a.eval(lt);
                    a.add_key(lt, v);
                }
                _ => {}
            }
        }
    }
    pub fn add_marker(&mut self) {
        let t = self.p.snap_frame(self.playhead);
        if let Some(i) = self.p.markers.iter().position(|m| (m.t - t).abs() < self.fr() * 0.5) {
            self.p.markers.remove(i);
        } else {
            let n = self.p.markers.len();
            self.p.markers.push(Marker { t, name: format!("M{}", n + 1), color: (n % 6) as u8 });
            self.p.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
    }
    /// detach the sound of a video clip onto an audio track (the video clip is muted)
    pub fn detach_audio(&mut self) {
        let Some(c) = self.primary().cloned() else { return };
        if !c.has_audio() || !c.has_video() {
            return;
        }
        let ti = match self.track_for(true, c.start, c.len()) {
            Some(t) if !self.p.overlaps(t, c.start, c.len(), &[]) => t,
            _ => self.p.add_track(TrackKind::Audio),
        };
        let mut a = c.clone();
        a.id = self.p.new_id();
        if let Src::Media(m) = &mut a.src {
            m.has_video = false;
        }
        a.p.retain(|k, _| k == "vol" || k == "pan" || k == "speed");
        a.masks.clear();
        a.trans_in = None;
        self.p.tracks[ti].clips.push(a);
        self.p.tracks[ti].sort();
        if let Some(v) = self.p.clip_mut(c.id) {
            v.mute = true;
        }
    }

    pub fn keys(&mut self, ctx: &egui::Context) -> Option<KeyAct> {
        if ctx.egui_wants_keyboard_input() {
            return None;
        }
        let (mods, keys): (egui::Modifiers, Vec<Key>) = ctx.input(|i| (i.modifiers, i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect()));
        let mut act = None;
        for k in keys {
            match k {
                Key::K if mods.shift && !mods.ctrl => crate::adv::anim::toggle_auto_key(),
                Key::Space | Key::K if !mods.ctrl => self.toggle_play(),
                Key::K if mods.ctrl => {
                    self.key_params(&["x", "y", "scale", "rot", "opacity"]);
                }
                Key::J => self.seek(self.playhead - 5.0),
                Key::L => self.seek(self.playhead + 5.0),
                Key::ArrowLeft if mods.alt => self.nudge(-1),
                Key::ArrowRight if mods.alt => self.nudge(1),
                Key::ArrowLeft if mods.shift => self.seek(self.playhead - 1.0),
                Key::ArrowRight if mods.shift => self.seek(self.playhead + 1.0),
                Key::ArrowLeft | Key::Comma => self.step(-1),
                Key::ArrowRight | Key::Period => self.step(1),
                Key::ArrowUp => self.jump_edit(false),
                Key::ArrowDown => self.jump_edit(true),
                Key::OpenBracket => self.jump_key(false),
                Key::CloseBracket => self.jump_key(true),
                Key::Home => self.seek(0.0),
                Key::End => self.seek(self.p.duration()),
                Key::S if !mods.ctrl => {
                    if self.split() == 0 {
                        act = Some(KeyAct::Toast(prism_shell::t!("หัวเล่นไม่ได้อยู่บนคลิปที่เลือก").into(), false));
                    }
                }
                Key::S if mods.ctrl => act = Some(KeyAct::Save),
                Key::Delete | Key::Backspace => self.delete_sel(mods.shift),
                Key::C if mods.ctrl => self.copy(false),
                Key::X if mods.ctrl => self.copy(true),
                Key::V if mods.ctrl => self.paste(),
                Key::D if mods.ctrl => self.duplicate(),
                Key::A if mods.ctrl => self.sel = self.p.tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.id)).collect(),
                Key::Z if mods.ctrl && mods.shift => self.undo_redo(true),
                Key::Z if mods.ctrl => self.undo_redo(false),
                Key::Y if mods.ctrl => self.undo_redo(true),
                Key::E if mods.ctrl => act = Some(KeyAct::Export),
                Key::O if mods.ctrl => act = Some(KeyAct::Import),
                Key::M => self.add_marker(),
                Key::N => self.snap_on = !self.snap_on,
                Key::T if !mods.ctrl => self.add_title(),
                Key::Tab => self.bottom = 1 - self.bottom.min(1),
                Key::Plus | Key::Equals => self.zoom = (self.zoom * 1.25).min(1500.0),
                Key::Minus => self.zoom = (self.zoom / 1.25).max(0.05),
                Key::Escape => {
                    self.picking = false;
                    self.sel.clear();
                    self.graph.sel.clear();
                }
                Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 if !mods.ctrl => {
                    self.tab = format!("{k:?}").trim_start_matches("Num").parse::<usize>().unwrap_or(1) - 1;
                }
                _ => {}
            }
        }
        act
    }

    /// AdvProject from the simple editor's timeline (clips one after another on V1)
    pub fn from_simple(p: &Project) -> AdvProject {
        let mut a = AdvProject::default();
        let (w, h) = p.canvas();
        a.w = w;
        a.h = h;
        a.fps = p.fps();
        a.export = p.export.clone();
        let vt = a.video_tracks().last().unwrap_or(0);
        let mut t = 0.0;
        for c in &p.clips {
            let id = a.new_id();
            let mut ac = AClip { id, src: Src::Media(c.media.clone()), start: t, inp: c.inp, out: c.out, flip_h: c.flip_h, flip_v: c.flip_v, reverse: c.reverse, key: c.key.clone(), fade_in: c.fade_in, fade_out: c.fade_out, mute: c.mute, ..Default::default() };
            if (c.speed - 1.0).abs() > 1e-3 {
                ac.p.insert("speed".into(), Anim::new((c.speed * 100.0) as f32));
            }
            if (c.volume - 1.0).abs() > 0.01 {
                ac.p.insert("vol".into(), Anim::new(c.volume * 100.0));
            }
            let k = &c.color;
            for (id, v, d) in [("exposure", k.bright * 2.0, 0.0), ("contrast", k.contrast, 1.0), ("sat", k.sat, 1.0), ("hue", k.hue, 0.0), ("temp", k.temp, 0.0), ("vignette", k.vignette, 0.0), ("blur", k.blur, 0.0)] {
                if (v - d).abs() > 1e-3 {
                    ac.p.insert(id.into(), Anim::new(v));
                }
            }
            ac.fx = Fx { denoise: k.denoise, sharpen: k.sharpen, gray: k.gray, sepia: k.sepia, invert: k.invert, ..Default::default() };
            if let Some([x, y, cw, ch]) = c.crop {
                let (mw, mh) = (c.media.w.max(1) as f32, c.media.h.max(1) as f32);
                ac.p.insert("crop_l".into(), Anim::new(x as f32 / mw * 100.0));
                ac.p.insert("crop_t".into(), Anim::new(y as f32 / mh * 100.0));
                ac.p.insert("crop_r".into(), Anim::new((mw - (x + cw) as f32) / mw * 100.0));
                ac.p.insert("crop_b".into(), Anim::new((mh - (y + ch) as f32) / mh * 100.0));
            }
            if c.rotate != 0 {
                ac.p.insert("rot".into(), Anim::new(c.rotate as f32));
            }
            t = ac.end();
            a.tracks[vt].clips.push(ac);
        }
        a
    }
}

pub enum KeyAct {
    Save,
    Export,
    Import,
    Toast(String, bool),
}

#[cfg(test)]
mod tests {
    use super::*;
    fn media(dur: f64) -> Media {
        Media { path: "x.mp4".into(), dur, w: 640, h: 360, fps: 30.0, has_video: true, has_audio: true, ..Default::default() }
    }
    fn state_with(n: usize) -> AdvState {
        let mut a = AdvState::default();
        for _ in 0..n {
            let end = a.p.duration();
            a.playhead = end;
            a.add_media(&media(4.0));
            a.sel_track = a.p.find(a.sel[0]).unwrap().0;
        }
        a
    }
    #[test]
    fn add_places_on_free_track_and_split_keeps_source_continuous() {
        let mut a = state_with(2);
        let ti = a.p.video_tracks().last().unwrap();
        assert_eq!(a.p.tracks[ti].clips.len(), 2, "both clips on the bottom video track");
        assert!((a.p.duration() - 8.0).abs() < 1e-6);
        let id = a.p.tracks[ti].clips[0].id;
        a.p.clip_mut(id).unwrap().anim_mut("x").add_key(0.0, 0.0);
        a.p.clip_mut(id).unwrap().anim_mut("x").add_key(4.0, 40.0);
        a.sel = vec![id];
        a.playhead = 1.5;
        assert_eq!(a.split(), 1);
        let cl = &a.p.tracks[ti].clips;
        assert_eq!(cl.len(), 3);
        assert!((cl[0].out - 1.5).abs() < 1e-6 && (cl[1].inp - 1.5).abs() < 1e-6 && (cl[1].start - 1.5).abs() < 1e-6);
        // the curve continues across the cut
        let v_a = cl[0].val("x", 1.5);
        let v_b = cl[1].val("x", 0.0);
        assert!((v_a - v_b).abs() < 0.01, "{v_a} {v_b}");
        assert!((cl[1].val("x", 2.5) - 40.0).abs() < 0.01);
    }
    #[test]
    fn ripple_delete_and_paste() {
        let mut a = state_with(3);
        let ti = a.p.video_tracks().last().unwrap();
        let mid = a.p.tracks[ti].clips[1].id;
        a.sel = vec![mid];
        a.delete_sel(true);
        let cl = &a.p.tracks[ti].clips;
        assert_eq!(cl.len(), 2);
        assert!((cl[1].start - 4.0).abs() < 1e-6, "later clip moved into the gap");
        a.sel = vec![cl[0].id];
        a.copy(false);
        a.playhead = 0.0;
        a.paste();
        // pasted where it fits without overlapping
        let ti2 = a.p.find(a.sel[0]).unwrap().0;
        let pc = a.p.clip(a.sel[0]).unwrap().clone();
        assert!(!a.p.overlaps(ti2, pc.start, pc.len(), &[pc.id]));
    }
    #[test]
    fn undo_restores() {
        let mut a = state_with(1);
        a.track_changes(false, false);
        let before = a.p.clone();
        let id = a.sel[0];
        a.p.clip_mut(id).unwrap().anim_mut("scale").v = 150.0;
        a.track_changes(false, false);
        a.undo_redo(false);
        assert_eq!(a.p, before);
        a.undo_redo(true);
        assert_eq!(a.p.clip(id).unwrap().val("scale", 0.0), 150.0);
    }
    #[test]
    fn transition_gives_two_layers() {
        let mut a = state_with(2);
        let ti = a.p.video_tracks().last().unwrap();
        let b = a.p.tracks[ti].clips[1].id;
        a.p.clip_mut(b).unwrap().trans_in = Some(Trans { dur: 1.0, ..Default::default() });
        assert_eq!(engine::layers_at(&a.p, 3.7).len(), 2);
        assert_eq!(engine::layers_at(&a.p, 4.4).len(), 2);
        assert_eq!(engine::layers_at(&a.p, 2.0).len(), 1);
        assert_eq!(engine::layers_at(&a.p, 5.0).len(), 1);
    }
    #[test]
    fn simple_to_advanced() {
        let mut p = Project::default();
        let mut c = crate::project::Clip::from_media(&media(10.0), 1);
        c.inp = 2.0;
        c.out = 6.0;
        c.speed = 2.0;
        p.clips.push(c.clone());
        p.clips.push(crate::project::Clip::from_media(&media(3.0), 2));
        let a = AdvState::from_simple(&p);
        let ti = a.video_tracks().last().unwrap();
        let cl = &a.tracks[ti].clips;
        assert_eq!(cl.len(), 2);
        assert!((cl[0].len() - 2.0).abs() < 1e-6);
        assert!((cl[1].start - 2.0).abs() < 1e-6);
    }
}
