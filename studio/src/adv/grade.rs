//! Per-frame picture processing in Rust (so every value can be keyframed and preview == export):
//! colour grade (white balance, exposure, lift/gamma/gain, contrast, curves, saturation, hue, 3D LUT),
//! effects (blur, glow, pixelate, vignette, grain, RGB split, posterize) and shape masks.
//! Buffers are RGBA8 with straight alpha.
use super::model::{AClip, Curves, MaskMode, MaskShape};
use std::path::Path;

/// Run `f(row_index, row)` over the rows of an RGBA buffer on all cores.
pub fn par_rows(buf: &mut [u8], w: usize, f: &(dyn Fn(usize, &mut [u8]) + Sync)) {
    let stride = w * 4;
    if stride == 0 {
        return;
    }
    let rows = buf.len() / stride;
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    if rows < 64 || n == 1 {
        for (y, r) in buf.chunks_mut(stride).enumerate() {
            f(y, r);
        }
        return;
    }
    let per = rows.div_ceil(n);
    std::thread::scope(|s| {
        for (k, chunk) in buf.chunks_mut(per * stride).enumerate() {
            s.spawn(move || {
                for (j, r) in chunk.chunks_mut(stride).enumerate() {
                    f(k * per + j, r);
                }
            });
        }
    });
}

// ------------------------------------------------------------------ colour
#[derive(Clone, Debug, Default)]
pub struct Grade {
    pub exposure: f32,
    pub contrast: f32,
    pub sat: f32,
    pub vibrance: f32,
    pub temp: f32,
    pub tint: f32,
    pub hue: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
    pub lut_mix: f32,
}

impl Grade {
    pub fn at(c: &AClip, t: f64) -> Self {
        let v = |id: &str| c.val(id, t);
        let lm = v("lift_m");
        let gm = v("gamma_m");
        let nm = v("gain_m");
        Self {
            exposure: v("exposure"),
            contrast: v("contrast"),
            sat: v("sat"),
            vibrance: v("vibrance"),
            temp: v("temp"),
            tint: v("tint"),
            hue: v("hue"),
            highlights: v("highlights"),
            shadows: v("shadows"),
            lift: [v("lift_r") + lm, v("lift_g") + lm, v("lift_b") + lm],
            gamma: [v("gamma_r") + gm, v("gamma_g") + gm, v("gamma_b") + gm],
            gain: [v("gain_r") + nm, v("gain_g") + nm, v("gain_b") + nm],
            lut_mix: v("lut_mix") / 100.0,
        }
    }
    pub fn tone_identity(&self) -> bool {
        self.exposure.abs() < 1e-4
            && (self.contrast - 1.0).abs() < 1e-4
            && self.temp.abs() < 1e-4
            && self.tint.abs() < 1e-4
            && self.highlights.abs() < 1e-4
            && self.shadows.abs() < 1e-4
            && self.lift.iter().chain(&self.gamma).chain(&self.gain).all(|x| x.abs() < 1e-4)
    }
    pub fn matrix_identity(&self) -> bool {
        (self.sat - 1.0).abs() < 1e-4 && self.vibrance.abs() < 1e-4 && self.hue.abs() < 0.01
    }
}

/// Monotone cubic (Fritsch–Carlson) through curve points → 256-entry table.
pub fn curve_table(pts: &[[f32; 2]]) -> [f32; 256] {
    let mut p: Vec<[f32; 2]> = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4);
    let mut out = [0f32; 256];
    if p.len() < 2 {
        for (i, o) in out.iter_mut().enumerate() {
            *o = i as f32 / 255.0;
        }
        return out;
    }
    let n = p.len();
    let mut d = vec![0f32; n - 1];
    for i in 0..n - 1 {
        d[i] = (p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]).max(1e-6);
    }
    let mut m = vec![0f32; n];
    m[0] = d[0];
    m[n - 1] = d[n - 2];
    for i in 1..n - 1 {
        m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 };
    }
    for i in 0..n - 1 {
        if d[i].abs() < 1e-9 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / d[i];
            let b = m[i + 1] / d[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[i] = t * a * d[i];
                m[i + 1] = t * b * d[i];
            }
        }
    }
    for (k, o) in out.iter_mut().enumerate() {
        let x = k as f32 / 255.0;
        let y = if x <= p[0][0] {
            p[0][1]
        } else if x >= p[n - 1][0] {
            p[n - 1][1]
        } else {
            let i = p.iter().position(|q| q[0] > x).unwrap_or(n - 1) - 1;
            let h = p[i + 1][0] - p[i][0];
            let t = (x - p[i][0]) / h;
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * p[i][1] + (t3 - 2.0 * t2 + t) * h * m[i] + (-2.0 * t3 + 3.0 * t2) * p[i + 1][1] + (t3 - t2) * h * m[i + 1]
        };
        *o = y.clamp(0.0, 1.0);
    }
    out
}

/// Per-channel 8-bit tables: white balance → exposure → lift/gamma/gain → contrast → highlights/shadows → curves.
pub fn tone_luts(g: &Grade, cv: &Curves) -> [[u8; 256]; 3] {
    let master = curve_table(&cv.m);
    let chans = [curve_table(&cv.r), curve_table(&cv.g), curve_table(&cv.b)];
    let wb = [1.0 + 0.22 * g.temp - 0.05 * g.tint, 1.0 + 0.10 * g.tint, 1.0 - 0.22 * g.temp - 0.05 * g.tint];
    let expo = 2f32.powf(g.exposure);
    let mut out = [[0u8; 256]; 3];
    for c in 0..3 {
        for i in 0..256 {
            let mut v = i as f32 / 255.0 * wb[c] * expo;
            // lift raises blacks, gain scales, gamma bends the mids
            v = (1.0 + g.gain[c]) * (v + g.lift[c] * (1.0 - v));
            let ge = 2f32.powf(-g.gamma[c]);
            v = v.max(0.0).powf(ge);
            v = (v - 0.435) * g.contrast + 0.435;
            // highlights / shadows: soft lift/drop of each end
            let hw = (v - 0.5).max(0.0) * 2.0;
            let sw = (0.5 - v).max(0.0) * 2.0;
            v += g.highlights * 0.25 * hw * (1.0 - hw * 0.5) + g.shadows * 0.25 * sw * (1.0 - sw * 0.5);
            let v = v.clamp(0.0, 1.0);
            let v = master[(v * 255.0).round() as usize];
            let v = chans[c][(v * 255.0).round() as usize];
            out[c][i] = (v * 255.0).round() as u8;
        }
    }
    out
}

/// 3D LUT (.cube)
pub struct Lut3 {
    pub n: usize,
    pub data: Vec<[f32; 3]>,
}
impl Lut3 {
    pub fn load(p: &Path) -> Result<Lut3, String> {
        let s = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
        let mut n = 0;
        let mut data = vec![];
        let (mut lo, mut hi) = ([0f32; 3], [1f32; 3]);
        for line in s.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let mut it = l.split_whitespace();
            match it.next() {
                Some("LUT_3D_SIZE") => n = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
                Some("DOMAIN_MIN") => {
                    for v in lo.iter_mut() {
                        *v = it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
                    }
                }
                Some("DOMAIN_MAX") => {
                    for v in hi.iter_mut() {
                        *v = it.next().and_then(|x| x.parse().ok()).unwrap_or(1.0);
                    }
                }
                Some(a) => {
                    if let (Ok(r), Some(Ok(g)), Some(Ok(b))) = (a.parse::<f32>(), it.next().map(|x| x.parse::<f32>()), it.next().map(|x| x.parse::<f32>())) {
                        data.push([(r - lo[0]) / (hi[0] - lo[0]).max(1e-6), (g - lo[1]) / (hi[1] - lo[1]).max(1e-6), (b - lo[2]) / (hi[2] - lo[2]).max(1e-6)]);
                    }
                }
                None => {}
            }
        }
        if n < 2 || data.len() != n * n * n {
            return Err(prism_shell::t!("ไฟล์ LUT ไม่ถูกต้อง (รองรับ .cube แบบ 3D)").to_string());
        }
        Ok(Lut3 { n, data })
    }
    /// trilinear lookup; rgb in 0..1. .cube order: red changes fastest.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.n;
        let f = |v: f32| {
            let x = v.clamp(0.0, 1.0) * (n - 1) as f32;
            let i = (x.floor() as usize).min(n - 2);
            (i, x - i as f32)
        };
        let (ri, rf) = f(rgb[0]);
        let (gi, gf) = f(rgb[1]);
        let (bi, bf) = f(rgb[2]);
        let at = |r: usize, g: usize, b: usize| self.data[r + g * n + b * n * n];
        let mut o = [0f32; 3];
        for c in 0..3 {
            let c00 = at(ri, gi, bi)[c] * (1.0 - rf) + at(ri + 1, gi, bi)[c] * rf;
            let c10 = at(ri, gi + 1, bi)[c] * (1.0 - rf) + at(ri + 1, gi + 1, bi)[c] * rf;
            let c01 = at(ri, gi, bi + 1)[c] * (1.0 - rf) + at(ri + 1, gi, bi + 1)[c] * rf;
            let c11 = at(ri, gi + 1, bi + 1)[c] * (1.0 - rf) + at(ri + 1, gi + 1, bi + 1)[c] * rf;
            let c0 = c00 * (1.0 - gf) + c10 * gf;
            let c1 = c01 * (1.0 - gf) + c11 * gf;
            o[c] = c0 * (1.0 - bf) + c1 * bf;
        }
        o
    }
}

/// Grade an RGBA buffer in place.
pub fn grade(buf: &mut [u8], w: usize, g: &Grade, cv: &Curves, lut: Option<&Lut3>) {
    let tone = (!g.tone_identity() || !cv.is_identity()).then(|| tone_luts(g, cv));
    let mat = (!g.matrix_identity()).then(|| {
        // saturation (Rec.709 luma kept) then hue rotation about the grey axis
        let s = g.sat;
        let (lr, lg, lb) = (0.2126f32, 0.7152f32, 0.0722f32);
        let sm = [
            [lr * (1.0 - s) + s, lg * (1.0 - s), lb * (1.0 - s)],
            [lr * (1.0 - s), lg * (1.0 - s) + s, lb * (1.0 - s)],
            [lr * (1.0 - s), lg * (1.0 - s), lb * (1.0 - s) + s],
        ];
        let a = g.hue.to_radians();
        let (c, sn) = (a.cos(), a.sin());
        let k = 1.0 / 3.0;
        let sq = (1.0f32 / 3.0).sqrt();
        let hm = [
            [c + (1.0 - c) * k, k * (1.0 - c) - sq * sn, k * (1.0 - c) + sq * sn],
            [k * (1.0 - c) + sq * sn, c + k * (1.0 - c), k * (1.0 - c) - sq * sn],
            [k * (1.0 - c) - sq * sn, k * (1.0 - c) + sq * sn, c + k * (1.0 - c)],
        ];
        let mut m = [[0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = (0..3).map(|k| hm[i][k] * sm[k][j]).sum();
            }
        }
        m
    });
    let vib = g.vibrance;
    let mix = g.lut_mix.clamp(0.0, 1.0);
    let lut = lut.filter(|_| mix > 0.001);
    if tone.is_none() && mat.is_none() && lut.is_none() && vib.abs() < 1e-4 {
        return;
    }
    par_rows(buf, w, &|_, row| {
        for px in row.chunks_exact_mut(4) {
            if px[3] == 0 {
                continue;
            }
            let (mut r, mut gg, mut b) = (px[0], px[1], px[2]);
            if let Some(t) = &tone {
                r = t[0][r as usize];
                gg = t[1][gg as usize];
                b = t[2][b as usize];
            }
            let mut c = [r as f32 / 255.0, gg as f32 / 255.0, b as f32 / 255.0];
            if let Some(m) = &mat {
                c = [m[0][0] * c[0] + m[0][1] * c[1] + m[0][2] * c[2], m[1][0] * c[0] + m[1][1] * c[1] + m[1][2] * c[2], m[2][0] * c[0] + m[2][1] * c[1] + m[2][2] * c[2]];
            }
            if vib.abs() > 1e-4 {
                // boost dull colours more than already-saturated ones
                let mx = c[0].max(c[1]).max(c[2]);
                let mn = c[0].min(c[1]).min(c[2]);
                let sat = mx - mn;
                let k = 1.0 + vib * (1.0 - sat).max(0.0);
                let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                for v in c.iter_mut() {
                    *v = l + (*v - l) * k;
                }
            }
            if let Some(l) = lut {
                let o = l.apply(c);
                for k in 0..3 {
                    c[k] = c[k] * (1.0 - mix) + o[k] * mix;
                }
            }
            px[0] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            px[1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            px[2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
}

// ------------------------------------------------------------------ effects
/// Box blur ×3 ≈ gaussian (premultiplied so transparent edges don't go dark). `r` in pixels.
pub fn blur(buf: &mut [u8], w: usize, h: usize, r: f32) {
    let r = r.round() as usize;
    if r == 0 || w < 2 || h < 2 {
        return;
    }
    let mut f: Vec<f32> = buf.chunks_exact(4).flat_map(|p| {
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
    }).collect();
    for _ in 0..3 {
        box_pass(&mut f, w, h, r, true);
        box_pass(&mut f, w, h, r, false);
    }
    for (p, q) in buf.chunks_exact_mut(4).zip(f.chunks_exact(4)) {
        let a = q[3].clamp(0.0, 255.0);
        let k = if a > 0.01 { 255.0 / a } else { 0.0 };
        p[0] = (q[0] * k).round().clamp(0.0, 255.0) as u8;
        p[1] = (q[1] * k).round().clamp(0.0, 255.0) as u8;
        p[2] = (q[2] * k).round().clamp(0.0, 255.0) as u8;
        p[3] = a.round() as u8;
    }
}

fn box_pass(f: &mut [f32], w: usize, h: usize, r: usize, horiz: bool) {
    let (n, lines) = if horiz { (w, h) } else { (h, w) };
    let r = r.min(n.saturating_sub(1)).max(1);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let per = lines.div_ceil(threads);
    let src: &[f32] = &*f;
    let results: Vec<(usize, Vec<f32>)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|k| {
                s.spawn(move || {
                    let mut out = Vec::with_capacity(per * n * 4);
                    let mut line = vec![0f32; n * 4];
                    for l in k * per..((k + 1) * per).min(lines) {
                        let idx = |i: usize| if horiz { (l * w + i) * 4 } else { (i * w + l) * 4 };
                        let mut acc = [0f32; 4];
                        let cnt = (2 * r + 1) as f32;
                        for j in 0..=2 * r {
                            let i = (j as isize - r as isize).clamp(0, n as isize - 1) as usize;
                            let p = idx(i);
                            for c in 0..4 {
                                acc[c] += src[p + c];
                            }
                        }
                        for i in 0..n {
                            for c in 0..4 {
                                line[i * 4 + c] = acc[c] / cnt;
                            }
                            let add = (i + r + 1).min(n - 1);
                            let sub = (i as isize - r as isize).max(0) as usize;
                            let (pa, ps) = (idx(add), idx(sub));
                            for c in 0..4 {
                                acc[c] += src[pa + c] - src[ps + c];
                            }
                        }
                        out.extend_from_slice(&line);
                    }
                    (k, out)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (k, out) in results {
        for (j, chunk) in out.chunks_exact(n * 4).enumerate() {
            let l = k * per + j;
            for i in 0..n {
                let d = if horiz { (l * w + i) * 4 } else { (i * w + l) * 4 };
                f[d..d + 4].copy_from_slice(&chunk[i * 4..i * 4 + 4]);
            }
        }
    }
}

pub fn pixelate(buf: &mut [u8], w: usize, h: usize, cell: usize) {
    if cell < 2 {
        return;
    }
    for by in (0..h).step_by(cell) {
        for bx in (0..w).step_by(cell) {
            let (mut s, mut n) = ([0u32; 4], 0u32);
            for y in by..(by + cell).min(h) {
                for x in bx..(bx + cell).min(w) {
                    let i = (y * w + x) * 4;
                    for c in 0..4 {
                        s[c] += buf[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let avg = s.map(|v| (v / n.max(1)) as u8);
            for y in by..(by + cell).min(h) {
                for x in bx..(bx + cell).min(w) {
                    let i = (y * w + x) * 4;
                    buf[i..i + 4].copy_from_slice(&avg);
                }
            }
        }
    }
}

pub fn vignette(buf: &mut [u8], w: usize, h: usize, amount: f32) {
    if amount <= 0.001 {
        return;
    }
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let rr = (cx * cx + cy * cy).sqrt();
    par_rows(buf, w, &|y, row| {
        let dy = (y as f32 - cy) / rr;
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let dx = (x as f32 - cx) / rr;
            let d = (dx * dx + dy * dy).sqrt();
            let k = 1.0 - amount * smooth(0.35, 1.0, d);
            for c in px.iter_mut().take(3) {
                *c = (*c as f32 * k) as u8;
            }
        }
    });
}

pub fn grain(buf: &mut [u8], w: usize, amount: f32, seed: u64) {
    if amount <= 0.001 {
        return;
    }
    par_rows(buf, w, &|y, row| {
        let mut s = seed ^ ((y as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for px in row.chunks_exact_mut(4) {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let n = ((s & 0xFFFF) as f32 / 65535.0 - 0.5) * 2.0 * amount * 48.0;
            for c in px.iter_mut().take(3) {
                *c = (*c as f32 + n).clamp(0.0, 255.0) as u8;
            }
        }
    });
}

pub fn posterize(buf: &mut [u8], amount: f32) {
    if amount <= 0.001 {
        return;
    }
    let levels = (32.0 - amount * 29.0).max(2.0);
    let step = 255.0 / (levels - 1.0);
    for px in buf.chunks_exact_mut(4) {
        for c in px.iter_mut().take(3) {
            *c = ((*c as f32 / step).round() * step).clamp(0.0, 255.0) as u8;
        }
    }
}

pub fn rgb_split(buf: &mut [u8], w: usize, h: usize, px_off: f32) {
    let o = px_off.round() as isize;
    if o == 0 {
        return;
    }
    let src = buf.to_vec();
    par_rows(buf, w, &|y, row| {
        for x in 0..w {
            let xr = (x as isize - o).clamp(0, w as isize - 1) as usize;
            let xb = (x as isize + o).clamp(0, w as isize - 1) as usize;
            row[x * 4] = src[(y * w + xr) * 4];
            row[x * 4 + 2] = src[(y * w + xb) * 4 + 2];
        }
    });
    let _ = h;
}

/// Glow: a blurred copy of the bright parts added on top (screen).
pub fn glow(buf: &mut [u8], w: usize, h: usize, amount: f32) {
    if amount <= 0.001 {
        return;
    }
    let mut hi: Vec<u8> = buf
        .chunks_exact(4)
        .flat_map(|p| {
            let l = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
            let k = smooth(0.55, 1.0, l);
            [(p[0] as f32 * k) as u8, (p[1] as f32 * k) as u8, (p[2] as f32 * k) as u8, p[3]]
        })
        .collect();
    blur(&mut hi, w, h, (w.max(h) as f32 * 0.02).max(2.0));
    for (p, q) in buf.chunks_exact_mut(4).zip(hi.chunks_exact(4)) {
        for c in 0..3 {
            let a = p[c] as f32 / 255.0;
            let b = q[c] as f32 / 255.0 * amount * 1.5;
            p[c] = ((1.0 - (1.0 - a) * (1.0 - b.min(1.0))) * 255.0) as u8;
        }
    }
}

pub fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ------------------------------------------------------------------ masks
#[derive(Clone, Copy, Debug)]
pub struct MaskGeo {
    pub shape: MaskShape,
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub rot: f32,
    pub feather: f32,
    pub invert: bool,
    pub amount: f32,
    pub mode: MaskMode,
}

impl MaskGeo {
    pub fn at(c: &AClip, i: usize, t: f64) -> Option<Self> {
        let m = c.masks.get(i)?;
        if !m.on {
            return None;
        }
        let v = |id: &str| c.val(&format!("m{i}.{id}"), t);
        Some(MaskGeo {
            shape: m.shape,
            cx: v("cx") / 100.0,
            cy: v("cy") / 100.0,
            w: v("w") / 100.0,
            h: v("h") / 100.0,
            rot: v("rot"),
            feather: v("feather") / 100.0,
            invert: m.invert,
            amount: v("amount") / 100.0,
            mode: m.mode,
        })
    }
    /// coverage 0..1 at normalised frame position (u, v); `aspect` = frame width / height
    pub fn cov(&self, u: f32, v: f32, aspect: f32) -> f32 {
        let (s, c) = self.rot.to_radians().sin_cos();
        // work in a square space (x scaled by aspect) so rotation isn't skewed
        let dx = (u - self.cx) * aspect;
        let dy = v - self.cy;
        let x = dx * c + dy * s;
        let y = -dx * s + dy * c;
        let hw = (self.w * aspect / 2.0).max(1e-4);
        let hh = (self.h / 2.0).max(1e-4);
        let f = self.feather.max(1e-4);
        let d = match self.shape {
            // signed distance-ish: <0 inside
            MaskShape::Ellipse => {
                let k = ((x / hw).powi(2) + (y / hh).powi(2)).sqrt();
                (k - 1.0) * hw.min(hh)
            }
            MaskShape::Rect => (x.abs() - hw).max(y.abs() - hh),
        };
        let inside = 1.0 - smooth(-f / 2.0, f / 2.0, d);
        let v = if self.invert { 1.0 - inside } else { inside };
        v * self.amount
    }
}

/// Fill a coverage map (w×h) for mask geometry.
pub fn mask_map(g: &MaskGeo, w: usize, h: usize) -> Vec<f32> {
    let aspect = w as f32 / h.max(1) as f32;
    let mut m = vec![0f32; w * h];
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16);
    let per = h.div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (k, chunk) in m.chunks_mut(per * w).enumerate() {
            s.spawn(move || {
                for (j, row) in chunk.chunks_mut(w).enumerate() {
                    let y = k * per + j;
                    let v = (y as f32 + 0.5) / h as f32;
                    for (x, o) in row.iter_mut().enumerate() {
                        *o = g.cov((x as f32 + 0.5) / w as f32, v, aspect);
                    }
                }
            });
        }
    });
    m
}

/// out = a·(1−k) + b·k per pixel
pub fn mix_by(a: &mut [u8], b: &[u8], k: &[f32]) {
    for ((pa, pb), kk) in a.chunks_exact_mut(4).zip(b.chunks_exact(4)).zip(k) {
        if *kk <= 0.0 {
            continue;
        }
        for c in 0..4 {
            pa[c] = (pa[c] as f32 * (1.0 - kk) + pb[c] as f32 * kk).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_grade_is_noop() {
        let mut b: Vec<u8> = (0..64u32).flat_map(|i| [(i * 4) as u8, (255 - i * 3) as u8, (i * 2) as u8, 255]).collect();
        let orig = b.clone();
        let g = Grade { contrast: 1.0, sat: 1.0, lut_mix: 1.0, ..Default::default() };
        grade(&mut b, 8, &g, &Curves::default(), None);
        assert_eq!(b, orig);
    }
    #[test]
    fn curve_identity() {
        let t = curve_table(&[[0.0, 0.0], [1.0, 1.0]]);
        assert!((t[128] - 128.0 / 255.0).abs() < 1e-3);
    }
    #[test]
    fn blur_keeps_flat() {
        let mut b = vec![100u8; 32 * 16 * 4];
        blur(&mut b, 32, 16, 3.0);
        assert!(b.iter().all(|v| (*v as i32 - 100).abs() <= 1));
    }
    #[test]
    fn mask_inside_outside() {
        let g = MaskGeo { shape: MaskShape::Ellipse, cx: 0.5, cy: 0.5, w: 0.5, h: 0.5, rot: 0.0, feather: 0.01, invert: false, amount: 1.0, mode: MaskMode::Cut };
        assert!(g.cov(0.5, 0.5, 1.0) > 0.99);
        assert!(g.cov(0.95, 0.5, 1.0) < 0.01);
    }
}
