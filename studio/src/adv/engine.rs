//! The renderer: gathers the layers visible at a time, decodes their frames, applies colour / effects /
//! masks, then composites them with transform, opacity, blend mode and transitions. The SAME code makes
//! the preview and the exported frames (only the canvas size and the waiting differ).
use super::decode::{self, VDec};
use super::grade::{self, Grade, Lut3, MaskGeo};
use super::model::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How a layer takes part in a transition.
#[derive(Clone, Copy, Debug)]
pub enum Role {
    Normal,
    Out(Trans, f32), // outgoing clip, progress 0..1
    In(Trans, f32),  // incoming clip
}

pub struct Layer<'a> {
    pub clip: &'a AClip,
    /// clip-local time (may run past the ends inside a transition)
    pub local: f64,
    pub role: Role,
    #[allow(dead_code)]
    pub track: usize,
}

/// Visible picture layers at time t, bottom first.
pub fn layers_at(p: &AdvProject, t: f64) -> Vec<Layer<'_>> {
    let mut out = vec![];
    let fr = p.frame();
    let vt: Vec<usize> = p.video_tracks().collect();
    for &ti in vt.iter().rev() {
        let tr = &p.tracks[ti];
        if tr.hide {
            continue;
        }
        let clips: Vec<&AClip> = tr.clips.iter().filter(|c| c.enabled && c.has_video()).collect();
        let mut done = false;
        for (k, c) in clips.iter().enumerate() {
            // transition into c from the clip that ends where c starts
            if let (Some(tn), true) = (c.trans_in, k > 0) {
                let a = clips[k - 1];
                if (a.end() - c.start).abs() <= fr * 1.01 {
                    let d = (tn.dur as f64).max(fr).min(a.len().min(c.len()) * 2.0);
                    let w0 = c.start - d / 2.0;
                    if t >= w0 && t < w0 + d {
                        let pr = ((t - w0) / d) as f32;
                        out.push(Layer { clip: a, local: t - a.start, role: Role::Out(tn, pr), track: ti });
                        out.push(Layer { clip: c, local: t - c.start, role: Role::In(tn, pr), track: ti });
                        done = true;
                        break;
                    }
                }
            }
        }
        if done {
            continue;
        }
        if let Some(c) = clips.iter().find(|c| t >= c.start && t < c.end()) {
            out.push(Layer { clip: c, local: t - c.start, role: Role::Normal, track: ti });
        }
    }
    out
}

/// 2D affine: (a b c / d e f): x' = a x + b y + c
#[derive(Clone, Copy, Debug)]
pub struct Aff(pub [f32; 6]);
impl Aff {
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let m = self.0;
        (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5])
    }
    pub fn inverse(&self) -> Aff {
        let [a, b, c, d, e, f] = self.0;
        let det = a * e - b * d;
        let id = if det.abs() < 1e-12 { 0.0 } else { 1.0 / det };
        Aff([e * id, -b * id, (b * f - c * e) * id, -d * id, a * id, (c * d - a * f) * id])
    }
}

/// Where a clip's picture lands on the canvas: the matrix maps SOURCE pixels (of a `nw`×`nh` frame)
/// to canvas pixels. Base = fit inside the canvas, then scale / stretch / rotate / move.
pub fn clip_matrix(c: &AClip, local: f64, (nw, nh): (u32, u32), (cw, ch): (u32, u32), extra: (f32, f32, f32)) -> Aff {
    let t = local.clamp(0.0, c.len());
    let fit = (cw as f32 / nw as f32).min(ch as f32 / nh as f32);
    let s = c.val("scale", t) / 100.0 * extra.2;
    let sx = fit * s * c.val("sx", t) / 100.0;
    let sy = fit * s * c.val("sy", t) / 100.0;
    let r = c.val("rot", t).to_radians();
    let (sn, cs) = r.sin_cos();
    let mut x = cw as f32 / 2.0 + c.val("x", t) / 100.0 * cw as f32 + extra.0;
    let mut y = ch as f32 / 2.0 + c.val("y", t) / 100.0 * ch as f32 + extra.1;
    let shake = c.val("shake", t);
    if shake > 0.001 {
        // smooth pseudo-random hand-held motion
        let tt = local as f32;
        let n = |k: f32| (tt * 7.3 + k).sin() * 0.6 + (tt * 13.1 + k * 2.0).sin() * 0.4;
        x += n(1.0) * shake / 100.0 * cw as f32;
        y += n(4.0) * shake / 100.0 * ch as f32;
    }
    // source centre → origin, scale, rotate, translate
    let (hx, hy) = (nw as f32 / 2.0, nh as f32 / 2.0);
    Aff([cs * sx, -sn * sy, x - (cs * sx * hx - sn * sy * hy), sn * sx, cs * sy, y - (sn * sx * hx + cs * sy * hy)])
}

/// Composite a straight-alpha RGBA source onto a premultiplied f32 canvas.
#[allow(clippy::too_many_arguments)]
pub fn draw(canvas: &mut [f32], cw: usize, ch: usize, src: &[u8], sw: usize, sh: usize, m: Aff, crop: [f32; 4], opacity: f32, blend: Blend, cmask: Option<&(dyn Fn(f32, f32) -> f32 + Sync)>) {
    if opacity <= 0.0005 || sw < 1 || sh < 1 {
        return;
    }
    let inv = m.inverse();
    // crop window in source pixels
    let (u0, u1) = (crop[0] * sw as f32, sw as f32 * (1.0 - crop[1]));
    let (v0, v1) = (crop[2] * sh as f32, sh as f32 * (1.0 - crop[3]));
    if u1 <= u0 || v1 <= v0 {
        return;
    }
    let corners = [m.apply(u0, v0), m.apply(u1, v0), m.apply(u0, v1), m.apply(u1, v1)];
    let x_lo = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let x_hi = (corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(cw);
    let y_lo = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let y_hi = (corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(ch);
    if x_lo >= x_hi || y_lo >= y_hi {
        return;
    }
    let stride = cw * 4;
    let rows = &mut canvas[y_lo * stride..y_hi * stride];
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let per = (y_hi - y_lo).div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (k, chunk) in rows.chunks_mut(per * stride).enumerate() {
            s.spawn(move || {
                for (j, row) in chunk.chunks_mut(stride).enumerate() {
                    let y = y_lo + k * per + j;
                    let py = y as f32 + 0.5;
                    for x in x_lo..x_hi {
                        let px = x as f32 + 0.5;
                        let (u, v) = inv.apply(px, py);
                        // anti-aliased edge of the (cropped) frame
                        let edge = (u - u0 + 0.5).min(u1 - u + 0.5).min(v - v0 + 0.5).min(v1 - v + 0.5);
                        if edge <= 0.0 {
                            continue;
                        }
                        let aa = edge.min(1.0);
                        // bilinear, premultiplied
                        let fx = (u - 0.5).clamp(0.0, sw as f32 - 1.0);
                        let fy = (v - 0.5).clamp(0.0, sh as f32 - 1.0);
                        let (ix, iy) = (fx as usize, fy as usize);
                        let (ix1, iy1) = ((ix + 1).min(sw - 1), (iy + 1).min(sh - 1));
                        let (ax, ay) = (fx - ix as f32, fy - iy as f32);
                        let mut c = [0f32; 4];
                        for (sx, sy, w8) in [(ix, iy, (1.0 - ax) * (1.0 - ay)), (ix1, iy, ax * (1.0 - ay)), (ix, iy1, (1.0 - ax) * ay), (ix1, iy1, ax * ay)] {
                            let i = (sy * sw + sx) * 4;
                            let a = src[i + 3] as f32 * (1.0 / 255.0);
                            let k = a * w8 * (1.0 / 255.0);
                            c[0] += src[i] as f32 * k;
                            c[1] += src[i + 1] as f32 * k;
                            c[2] += src[i + 2] as f32 * k;
                            c[3] += a * w8;
                        }
                        let mut o = opacity * aa;
                        if let Some(f) = cmask {
                            o *= f(px, py);
                            if o <= 0.0 {
                                continue;
                            }
                        }
                        let sa = c[3] * o;
                        if sa <= 0.0 {
                            continue;
                        }
                        let s = [c[0] * o, c[1] * o, c[2] * o];
                        let d = &mut row[x * 4..x * 4 + 4];
                        blend_px(d, s, sa, blend);
                    }
                }
            });
        }
    });
}

#[inline]
fn blend_px(d: &mut [f32], s: [f32; 3], sa: f32, mode: Blend) {
    let da = d[3];
    if mode == Blend::Normal || da <= 0.0 {
        for k in 0..3 {
            d[k] = s[k] + d[k] * (1.0 - sa);
        }
        d[3] = sa + da * (1.0 - sa);
        return;
    }
    for k in 0..3 {
        let cs = s[k] / sa;
        let cb = d[k] / da;
        let b = match mode {
            Blend::Add => (cs + cb).min(1.0),
            Blend::Screen => cs + cb - cs * cb,
            Blend::Multiply => cs * cb,
            Blend::Overlay => {
                if cb <= 0.5 {
                    2.0 * cs * cb
                } else {
                    1.0 - 2.0 * (1.0 - cs) * (1.0 - cb)
                }
            }
            Blend::Lighten => cs.max(cb),
            Blend::Darken => cs.min(cb),
            Blend::Difference => (cs - cb).abs(),
            Blend::Normal => cs,
        };
        d[k] = (1.0 - da) * s[k] + (1.0 - sa) * d[k] + sa * da * b;
    }
    d[3] = sa + da * (1.0 - sa);
}

fn fill(canvas: &mut [f32], rgba: [f32; 4]) {
    for p in canvas.chunks_exact_mut(4) {
        p.copy_from_slice(&rgba);
    }
}

/// Decoders, still pictures and LUTs kept between frames.
pub struct Renderer {
    decs: HashMap<String, VDec>,
    stills: HashMap<String, Arc<Vec<u8>>>,
    luts: HashMap<PathBuf, Option<Arc<Lut3>>>,
    /// export: wait as long as it takes; preview: show the newest frame available
    pub strict: bool,
    pub playing: bool,
}

impl Renderer {
    pub fn new(strict: bool) -> Self {
        Self { decs: HashMap::new(), stills: HashMap::new(), luts: HashMap::new(), strict, playing: false }
    }

    /// decode size for a clip: its native size scaled to what the canvas can show (never above native)
    fn dec_size(c: &AClip, native: (u32, u32), canvas: (u32, u32)) -> (u32, u32) {
        let fit = (canvas.0 as f32 / native.0 as f32).min(canvas.1 as f32 / native.1 as f32);
        let maxs = c.p.get("scale").map(|a| a.range().1.max(a.v)).unwrap_or(100.0).max(100.0) / 100.0;
        let k = (fit * maxs.min(3.0)).min(1.0);
        (((native.0 as f32 * k).round() as u32).max(2) & !1, ((native.1 as f32 * k).round() as u32).max(2) & !1)
    }

    /// source frame for a layer: (pixels, width, height, native size)
    fn source(&mut self, l: &Layer, canvas: (u32, u32), p: &AdvProject) -> Option<(Arc<Vec<u8>>, u32, u32, (u32, u32))> {
        let c = l.clip;
        match &c.src {
            Src::Solid(col) => {
                let key = format!("solid{:?}", col);
                let px = self.stills.entry(key).or_insert_with(|| Arc::new([col[0], col[1], col[2], 255].repeat(16 * 16))).clone();
                Some((px, 16, 16, canvas))
            }
            Src::Title(t) => {
                let (w, h) = (canvas.0.min(3840), canvas.1.min(2160));
                let png = decode::title_png(t, p.w.max(16), p.h.max(16))?;
                let chain = decode::video_chain(&AClip { src: Src::Solid([0, 0, 0]), flip_h: c.flip_h, flip_v: c.flip_v, fx: c.fx.clone(), ..Default::default() }, w, h);
                let key = format!("{}|{chain}", png.display());
                if !self.stills.contains_key(&key) {
                    let px = decode::still(&png, &chain, w, h)?;
                    self.stills.insert(key.clone(), Arc::new(px));
                }
                Some((self.stills[&key].clone(), w, h, (p.w.max(16), p.h.max(16))))
            }
            Src::Media(m) => {
                if !m.has_video {
                    return None;
                }
                let native = (m.w.max(2), m.h.max(2));
                let (w, h) = Self::dec_size(c, native, canvas);
                let (path, off, codec) = decode::video_source(c)?;
                let chain = decode::video_chain(c, w, h);
                if m.is_image {
                    let key = format!("{}|{chain}", path.display());
                    if !self.stills.contains_key(&key) {
                        let px = decode::still(&path, &chain, w, h)?;
                        if self.stills.len() > 64 {
                            self.stills.clear();
                        }
                        self.stills.insert(key.clone(), Arc::new(px));
                    }
                    return Some((self.stills[&key].clone(), w, h, native));
                }
                let s = (c.src_time(l.local) + off).clamp(0.0, (m.dur - 0.01).max(0.0));
                let rate = if m.fps > 1.0 && m.fps < 241.0 { m.fps } else { p.fps };
                let key = format!("{}|{}|{chain}", c.id, path.display());
                let restart = self.decs.get(&key).is_none_or(|d| d.needs_restart(s));
                if restart {
                    self.decs.remove(&key);
                    // start on the source frame grid so frame k = s0 + k/rate exactly
                    let s0 = (s * rate).floor() / rate;
                    if let Some(d) = VDec::spawn(&path, &codec, &chain, s0, rate, w, h) {
                        self.decs.insert(key.clone(), d);
                    }
                }
                let wait = if self.strict {
                    Duration::from_secs(30)
                } else if self.playing && !restart {
                    Duration::from_millis(25)
                } else {
                    Duration::from_millis(1500)
                };
                let d = self.decs.get_mut(&key)?;
                let f = d.get(s, wait)?;
                Some((f, w, h, native))
            }
        }
    }

    fn lut(&mut self, p: &Option<PathBuf>) -> Option<Arc<Lut3>> {
        let p = p.as_ref()?;
        self.luts.entry(p.clone()).or_insert_with(|| Lut3::load(p).ok().map(Arc::new)).clone()
    }

    /// drop decoders nobody asked for lately (clips scrolled away)
    pub fn gc(&mut self) {
        let keep = if self.strict { Duration::from_secs(5) } else { Duration::from_secs(3) };
        self.decs.retain(|_, d| d.last_use.elapsed() < keep);
    }

    /// Render the frame at `t` into a premultiplied f32 canvas of cw×ch.
    pub fn frame(&mut self, p: &AdvProject, t: f64, cw: u32, ch: u32) -> Vec<f32> {
        let (cwu, chu) = (cw as usize, ch as usize);
        let mut canvas = vec![0f32; cwu * chu * 4];
        let bga = p.bg[3] as f32 / 255.0;
        fill(&mut canvas, [p.bg[0] as f32 / 255.0 * bga, p.bg[1] as f32 / 255.0 * bga, p.bg[2] as f32 / 255.0 * bga, bga]);
        let ls = layers_at(p, t);
        // canvas-space scale vs. the project canvas (preview renders smaller)
        let ks = cw as f32 / p.w.max(16) as f32;
        for l in &ls {
            let c = l.clip;
            let Some((px, sw, sh, native)) = self.source(l, (cw, ch), p) else { continue };
            let lt = l.local.clamp(0.0, c.len());
            let mut buf: Vec<u8> = (*px).clone();
            self.process(c, lt, &mut buf, sw as usize, sh as usize, ks, (t * 1000.0) as u64);
            // opacity: param × fades × transition
            let len = c.len();
            let mut op = c.val("opacity", lt) / 100.0;
            if c.fade_in > 0.0 && l.local < c.fade_in as f64 {
                op *= (l.local / c.fade_in as f64).clamp(0.0, 1.0) as f32;
            }
            if c.fade_out > 0.0 && l.local > len - c.fade_out as f64 {
                op *= ((len - l.local) / c.fade_out as f64).clamp(0.0, 1.0) as f32;
            }
            let (mut ex, mut ey, mut es) = (0.0f32, 0.0f32, 1.0f32);
            let mut dip: Option<([f32; 3], f32)> = None;
            let fw = cw as f32;
            let fh = ch as f32;
            let mut cmask: Option<Box<dyn Fn(f32, f32) -> f32 + Sync>> = None;
            match l.role {
                Role::Normal => {}
                Role::Out(tr, pr) => match tr.kind {
                    TransKind::DipBlack | TransKind::DipWhite => {
                        if pr >= 0.5 {
                            continue;
                        }
                        let col = if tr.kind == TransKind::DipBlack { [0.0; 3] } else { [1.0; 3] };
                        dip = Some((col, pr * 2.0));
                    }
                    TransKind::PushLeft => ex = -pr * fw,
                    TransKind::PushRight => ex = pr * fw,
                    TransKind::BlurDissolve => grade::blur(&mut buf, sw as usize, sh as usize, (std::f32::consts::PI * pr).sin() * sw as f32 * 0.02),
                    _ => {}
                },
                Role::In(tr, pr) => {
                    let soft = tr.soft.max(0.001);
                    match tr.kind {
                        TransKind::Dissolve => op *= pr,
                        TransKind::BlurDissolve => {
                            op *= pr;
                            grade::blur(&mut buf, sw as usize, sh as usize, (std::f32::consts::PI * pr).sin() * sw as f32 * 0.02);
                        }
                        TransKind::DipBlack | TransKind::DipWhite => {
                            if pr < 0.5 {
                                continue;
                            }
                            let col = if tr.kind == TransKind::DipBlack { [0.0; 3] } else { [1.0; 3] };
                            dip = Some((col, (1.0 - pr) * 2.0));
                        }
                        TransKind::WipeLeft => {
                            let e = 1.0 - pr * (1.0 + soft);
                            cmask = Some(Box::new(move |x, _| grade::smooth(e, e + soft, x / fw)));
                        }
                        TransKind::WipeRight => {
                            let e = pr * (1.0 + soft) - soft;
                            cmask = Some(Box::new(move |x, _| 1.0 - grade::smooth(e, e + soft, x / fw)));
                        }
                        TransKind::WipeUp => {
                            let e = 1.0 - pr * (1.0 + soft);
                            cmask = Some(Box::new(move |_, y| grade::smooth(e, e + soft, y / fh)));
                        }
                        TransKind::WipeDown => {
                            let e = pr * (1.0 + soft) - soft;
                            cmask = Some(Box::new(move |_, y| 1.0 - grade::smooth(e, e + soft, y / fh)));
                        }
                        TransKind::SlideLeft | TransKind::PushLeft => ex = (1.0 - pr) * fw,
                        TransKind::SlideRight | TransKind::PushRight => ex = -(1.0 - pr) * fw,
                        TransKind::ZoomIn => {
                            es = pr.max(0.001);
                            op *= pr.min(1.0);
                        }
                        TransKind::Iris => {
                            let r = pr * (fw * fw + fh * fh).sqrt() / 2.0 * (1.0 + soft);
                            let sp = soft * fw.max(fh);
                            cmask = Some(Box::new(move |x, y| {
                                let d = ((x - fw / 2.0).powi(2) + (y - fh / 2.0).powi(2)).sqrt();
                                1.0 - grade::smooth(r - sp, r, d)
                            }));
                        }
                    }
                }
            }
            let _ = ey;
            ey = 0.0;
            let mut m = clip_matrix(c, l.local, native, (cw, ch), (ex, ey, es));
            // the decoded frame may be smaller than native: scale source pixels up to native first
            let k = native.0 as f32 / sw as f32;
            let kk = native.1 as f32 / sh as f32;
            m.0[0] *= k;
            m.0[3] *= k;
            m.0[1] *= kk;
            m.0[4] *= kk;
            let crop = [c.val("crop_l", lt) / 100.0, c.val("crop_r", lt) / 100.0, c.val("crop_t", lt) / 100.0, c.val("crop_b", lt) / 100.0];
            draw(&mut canvas, cwu, chu, &buf, sw as usize, sh as usize, m, crop, op.clamp(0.0, 1.0), c.blend, cmask.as_deref());
            if let Some((col, a)) = dip {
                let a = a.clamp(0.0, 1.0);
                for p in canvas.chunks_exact_mut(4) {
                    for k in 0..3 {
                        p[k] = p[k] * (1.0 - a) + col[k] * a;
                    }
                    p[3] = p[3] * (1.0 - a) + a;
                }
            }
        }
        self.gc();
        canvas
    }

    /// colour, effects and masks on the clip's own frame (before it is placed on the canvas)
    #[allow(clippy::too_many_arguments)]
    fn process(&mut self, c: &AClip, t: f64, buf: &mut Vec<u8>, w: usize, h: usize, ks: f32, seed: u64) {
        let g = Grade::at(c, t);
        let lut = self.lut(&c.lut);
        let masks: Vec<MaskGeo> = (0..c.masks.len()).filter_map(|i| MaskGeo::at(c, i, t)).collect();
        let grade_masks: Vec<&MaskGeo> = masks.iter().filter(|m| matches!(m.mode, MaskMode::GradeIn | MaskMode::GradeOut)).collect();
        let ungraded = (!grade_masks.is_empty()).then(|| buf.clone());
        grade::grade(buf, w, &g, &c.curves, lut.as_deref());
        if let Some(u) = ungraded {
            // graded only inside (or outside) the shape
            let mut k = vec![0f32; w * h];
            for m in &grade_masks {
                let mm = grade::mask_map(m, w, h);
                for (a, b) in k.iter_mut().zip(mm) {
                    let b = if m.mode == MaskMode::GradeOut { 1.0 - b } else { b };
                    *a = a.max(b);
                }
            }
            let inv: Vec<f32> = k.iter().map(|v| 1.0 - v).collect();
            grade::mix_by(buf, &u, &inv);
        }
        // sizes of pixel effects follow the picture, so preview and export look alike
        let unit = w.max(h) as f32 / 1920.0 * ks.max(0.05) / ks.max(0.05);
        let blur = c.val("blur", t);
        if blur > 0.05 {
            grade::blur(buf, w, h, blur * unit * 2.0);
        }
        let glow = c.val("glow", t);
        grade::glow(buf, w, h, glow);
        let pix = c.val("pixelate", t);
        if pix > 0.5 {
            grade::pixelate(buf, w, h, ((pix / 100.0) * w.max(h) as f32 / 10.0).max(2.0) as usize);
        }
        grade::rgb_split(buf, w, h, c.val("rgbsplit", t) * unit);
        grade::posterize(buf, c.val("posterize", t));
        grade::vignette(buf, w, h, c.val("vignette", t));
        grade::grain(buf, w, c.val("grain", t), seed.wrapping_mul(2654435761).wrapping_add(c.id));
        for m in &masks {
            match m.mode {
                MaskMode::Cut => {
                    let mm = grade::mask_map(m, w, h);
                    for (px, k) in buf.chunks_exact_mut(4).zip(mm) {
                        px[3] = (px[3] as f32 * k).round() as u8;
                    }
                }
                MaskMode::Blur | MaskMode::Pixelate => {
                    let mm = grade::mask_map(m, w, h);
                    let mut e = buf.clone();
                    if m.mode == MaskMode::Blur {
                        grade::blur(&mut e, w, h, (w.max(h) as f32 * 0.025).max(2.0));
                    } else {
                        grade::pixelate(&mut e, w, h, (w.max(h) / 40).max(4));
                    }
                    grade::mix_by(buf, &e, &mm);
                }
                _ => {}
            }
        }
    }
}

/// premultiplied f32 canvas → RGBA8 (straight alpha when `straight`, else premultiplied for egui)
pub fn to_rgba8(canvas: &[f32], straight: bool) -> Vec<u8> {
    let mut out = vec![0u8; canvas.len()];
    for (o, p) in out.chunks_exact_mut(4).zip(canvas.chunks_exact(4)) {
        let a = p[3].clamp(0.0, 1.0);
        let k = if straight && a > 1e-4 { 1.0 / a } else { 1.0 };
        o[0] = (p[0] * k * 255.0).round().clamp(0.0, 255.0) as u8;
        o[1] = (p[1] * k * 255.0).round().clamp(0.0, 255.0) as u8;
        o[2] = (p[2] * k * 255.0).round().clamp(0.0, 255.0) as u8;
        o[3] = (a * 255.0).round() as u8;
    }
    out
}

// ------------------------------------------------------------------ preview thread
pub struct Req {
    pub t: f64,
    pub proj: Arc<AdvProject>,
    pub w: u32,
    pub h: u32,
    pub playing: bool,
    pub gen: u64,
}
pub struct Frame {
    pub t: f64,
    pub gen: u64,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    pub ms: f32,
}

pub struct Preview {
    tx: Sender<Req>,
    pub rx: Receiver<Frame>,
    pub busy: bool,
}
impl Preview {
    pub fn new(ctx: prism_shell::eframe::egui::Context) -> Self {
        let (tx, rrx) = channel::<Req>();
        let (ftx, rx) = channel::<Frame>();
        std::thread::Builder::new()
            .name("adv-render".into())
            .spawn(move || {
                let mut r = Renderer::new(false);
                while let Ok(mut q) = rrx.recv() {
                    while let Ok(n) = rrx.try_recv() {
                        q = n;
                    }
                    r.playing = q.playing;
                    let t0 = Instant::now();
                    let c = r.frame(&q.proj, q.t, q.w, q.h);
                    let px = to_rgba8(&c, false);
                    if ftx.send(Frame { t: q.t, gen: q.gen, w: q.w, h: q.h, px, ms: t0.elapsed().as_secs_f32() * 1000.0 }).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .ok();
        Self { tx, rx, busy: false }
    }
    pub fn send(&mut self, q: Req) {
        if self.tx.send(q).is_ok() {
            self.busy = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn affine_inverse() {
        let c = AClip { src: Src::Solid([1, 2, 3]), ..Default::default() };
        let m = clip_matrix(&c, 0.0, (100, 50), (200, 100), (0.0, 0.0, 1.0));
        // a 100x50 source fits a 200x100 canvas at 2x: its centre maps to the canvas centre
        let (x, y) = m.apply(50.0, 25.0);
        assert!((x - 100.0).abs() < 1e-3 && (y - 50.0).abs() < 1e-3);
        let (u, v) = m.inverse().apply(x, y);
        assert!((u - 50.0).abs() < 1e-3 && (v - 25.0).abs() < 1e-3);
    }
    #[test]
    fn opaque_layer_covers_bg() {
        let mut canvas = vec![0f32; 8 * 8 * 4];
        fill(&mut canvas, [0.0, 0.0, 1.0, 1.0]);
        let src = [255u8, 0, 0, 255].repeat(4 * 4);
        let m = Aff([2.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
        draw(&mut canvas, 8, 8, &src, 4, 4, m, [0.0; 4], 1.0, Blend::Normal, None);
        let p = &canvas[(4 * 8 + 4) * 4..(4 * 8 + 4) * 4 + 4];
        assert!(p[0] > 0.99 && p[2] < 0.01 && (p[3] - 1.0).abs() < 1e-4, "{p:?}");
    }
}
