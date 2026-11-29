//! Keyframes: every animatable value is an `Anim` — a constant, or keys with an easing curve per segment.
//! Easing = a CSS-style cubic bézier per segment in normalised space (x = fraction of the segment's time,
//! y = fraction of its value change), so handles can overshoot (bounce / back) and presets are simple numbers.
use serde::{Deserialize, Serialize};

static AUTO_KEY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Auto keyframe mode: while on, changing ANY value (slider, wheel, viewer handle…) writes a key at the
/// playhead, even for values that weren't animated yet.
pub fn auto_key() -> bool {
    AUTO_KEY.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_auto_key(on: bool) {
    AUTO_KEY.store(on, std::sync::atomic::Ordering::Relaxed);
}
pub fn toggle_auto_key() {
    set_auto_key(!auto_key());
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Interp {
    /// cubic bézier with this key's `out` and the next key's `inn` handles
    #[default]
    Bezier,
    Linear,
    /// keep this value until the next key
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kf {
    /// clip-local time (seconds from the clip's start on the timeline)
    pub t: f64,
    pub v: f32,
    /// how the segment AFTER this key moves
    pub interp: Interp,
    /// outgoing handle (x1, y1) of the segment after this key
    pub out: [f32; 2],
    /// incoming handle (x2, y2) of the segment before this key
    pub inn: [f32; 2],
}
impl Default for Kf {
    fn default() -> Self {
        Self { t: 0.0, v: 0.0, interp: Interp::Bezier, out: EASE_IO.0, inn: EASE_IO.1 }
    }
}

/// easing presets as (out handle of the first key, in handle of the second)
pub const LINEAR: ([f32; 2], [f32; 2]) = ([1.0 / 3.0, 1.0 / 3.0], [2.0 / 3.0, 2.0 / 3.0]);
pub const EASE_IO: ([f32; 2], [f32; 2]) = ([0.42, 0.0], [0.58, 1.0]);
pub const EASE_IN: ([f32; 2], [f32; 2]) = ([0.42, 0.0], [1.0, 1.0]);
pub const EASE_OUT: ([f32; 2], [f32; 2]) = ([0.0, 0.0], [0.58, 1.0]);
/// overshoots the target then settles (y > 1)
pub const BACK: ([f32; 2], [f32; 2]) = ([0.34, 1.56], [0.64, 1.0]);
pub const SHARP: ([f32; 2], [f32; 2]) = ([0.85, 0.0], [0.15, 1.0]);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Anim {
    /// value used when there are no keys
    pub v: f32,
    /// sorted by time
    pub keys: Vec<Kf>,
}

impl Anim {
    pub fn new(v: f32) -> Self {
        Self { v, keys: vec![] }
    }
    pub fn animated(&self) -> bool {
        !self.keys.is_empty()
    }
    pub fn eval(&self, t: f64) -> f32 {
        let k = &self.keys;
        match k.len() {
            0 => self.v,
            1 => k[0].v,
            _ => {
                if t <= k[0].t {
                    return k[0].v;
                }
                if t >= k[k.len() - 1].t {
                    return k[k.len() - 1].v;
                }
                // binary search the segment
                let i = k.partition_point(|x| x.t <= t).saturating_sub(1).min(k.len() - 2);
                seg_eval(&k[i], &k[i + 1], t)
            }
        }
    }
    /// index of a key within `tol` seconds of t
    pub fn key_at(&self, t: f64, tol: f64) -> Option<usize> {
        self.keys.iter().position(|k| (k.t - t).abs() <= tol)
    }
    /// set the value at t: edits the key there, adds one when animated, or sets the constant
    pub fn set(&mut self, t: f64, v: f32, tol: f64) {
        if self.keys.is_empty() {
            // auto keyframe (toolbar ◆ / Shift+K): the first change of a constant value keys it here
            if auto_key() && (v - self.v).abs() > 1e-6 {
                self.add_key(t, v);
            }
            self.v = v;
        } else if let Some(i) = self.key_at(t, tol) {
            self.keys[i].v = v;
        } else {
            self.add_key(t, v);
        }
    }
    pub fn add_key(&mut self, t: f64, v: f32) -> usize {
        let t = t.max(0.0);
        // a new key takes the easing of its neighbour so the curve keeps its feel
        let tmpl = self.keys.iter().min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs())).copied().unwrap_or_default();
        let kf = Kf { t, v, interp: tmpl.interp, out: tmpl.out, inn: tmpl.inn };
        let i = self.keys.partition_point(|x| x.t < t);
        self.keys.insert(i, kf);
        i
    }
    /// keyframe toggle used by the ◆ buttons: add at t (current value) or remove the key there.
    /// Removing the last key turns the value back into a constant (the value at t).
    pub fn toggle_key(&mut self, t: f64, tol: f64) {
        let cur = self.eval(t);
        if let Some(i) = self.key_at(t, tol) {
            self.keys.remove(i);
            if self.keys.is_empty() {
                self.v = cur;
            }
        } else {
            self.add_key(t, cur);
        }
    }
    pub fn clear_keys(&mut self, t: f64) {
        self.v = self.eval(t);
        self.keys.clear();
    }
    pub fn sort(&mut self) {
        self.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
    pub fn next_key(&self, t: f64) -> Option<f64> {
        self.keys.iter().map(|k| k.t).find(|kt| *kt > t + 1e-6)
    }
    pub fn prev_key(&self, t: f64) -> Option<f64> {
        self.keys.iter().rev().map(|k| k.t).find(|kt| *kt < t - 1e-6)
    }
    pub fn range(&self) -> (f32, f32) {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for k in &self.keys {
            lo = lo.min(k.v);
            hi = hi.max(k.v);
        }
        if self.keys.is_empty() {
            (self.v, self.v)
        } else {
            (lo, hi)
        }
    }
    /// shift every key by dt (used when a clip's start is trimmed)
    pub fn shift(&mut self, dt: f64) {
        for k in &mut self.keys {
            k.t += dt;
        }
    }
}

/// value between keys a and b at time t (a.t <= t <= b.t)
pub fn seg_eval(a: &Kf, b: &Kf, t: f64) -> f32 {
    let span = (b.t - a.t).max(1e-9);
    let x = ((t - a.t) / span).clamp(0.0, 1.0) as f32;
    let y = match a.interp {
        Interp::Hold => return a.v,
        Interp::Linear => x,
        Interp::Bezier => bezier_y(a.out, b.inn, x),
    };
    a.v + (b.v - a.v) * y
}

/// CSS cubic-bezier(x1, y1, x2, y2) evaluated at x (solve x(u) = x with Newton + bisection fallback).
pub fn bezier_y(p1: [f32; 2], p2: [f32; 2], x: f32) -> f32 {
    let (x1, y1) = (p1[0].clamp(0.0, 1.0), p1[1]);
    let (x2, y2) = (p2[0].clamp(0.0, 1.0), p2[1]);
    let bx = |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * x1 + 3.0 * (1.0 - u) * u * u * x2 + u * u * u;
    let dbx = |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * x1 + 6.0 * (1.0 - u) * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2);
    let by = |u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * y1 + 3.0 * (1.0 - u) * u * u * y2 + u * u * u;
    let mut u = x;
    for _ in 0..8 {
        let e = bx(u) - x;
        if e.abs() < 1e-5 {
            return by(u);
        }
        let d = dbx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - e / d).clamp(0.0, 1.0);
    }
    // bisection (always converges: x(u) is monotone for x1, x2 in 0..1)
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        u = (lo + hi) * 0.5;
        if bx(u) < x {
            lo = u;
        } else {
            hi = u;
        }
    }
    by(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kf(t: f64, v: f32, e: ([f32; 2], [f32; 2])) -> Kf {
        Kf { t, v, interp: Interp::Bezier, out: e.0, inn: e.1 }
    }
    #[test]
    fn linear_bezier_is_linear() {
        for i in 0..=10 {
            let x = i as f32 / 10.0;
            assert!((bezier_y(LINEAR.0, LINEAR.1, x) - x).abs() < 1e-3, "{x}");
        }
    }
    #[test]
    fn ease_endpoints_and_symmetry() {
        assert!(bezier_y(EASE_IO.0, EASE_IO.1, 0.0).abs() < 1e-4);
        assert!((bezier_y(EASE_IO.0, EASE_IO.1, 1.0) - 1.0).abs() < 1e-4);
        assert!((bezier_y(EASE_IO.0, EASE_IO.1, 0.5) - 0.5).abs() < 1e-3);
        assert!(bezier_y(EASE_IN.0, EASE_IN.1, 0.25) < 0.25);
        assert!(bezier_y(EASE_OUT.0, EASE_OUT.1, 0.25) > 0.25);
        // back overshoots
        let m = (0..100).map(|i| bezier_y(BACK.0, BACK.1, i as f32 / 100.0)).fold(0.0f32, f32::max);
        assert!(m > 1.0);
    }
    #[test]
    fn anim_eval_and_edit() {
        let mut a = Anim::new(5.0);
        assert_eq!(a.eval(3.0), 5.0);
        a.keys = vec![kf(0.0, 0.0, LINEAR), kf(2.0, 10.0, LINEAR), Kf { t: 4.0, v: 20.0, interp: Interp::Hold, ..Default::default() }];
        a.keys[1].interp = Interp::Hold;
        assert!((a.eval(1.0) - 5.0).abs() < 1e-3);
        assert_eq!(a.eval(3.0), 10.0); // hold
        assert_eq!(a.eval(9.0), 20.0);
        assert_eq!(a.eval(-1.0), 0.0);
        a.set(1.0, 7.0, 0.01); // adds a key
        assert_eq!(a.keys.len(), 4);
        assert!((a.eval(1.0) - 7.0).abs() < 1e-4);
        a.toggle_key(1.0, 0.01); // removes it
        assert_eq!(a.keys.len(), 3);
        let mut b = Anim::new(1.0);
        b.toggle_key(0.5, 0.01);
        assert_eq!(b.keys.len(), 1);
        b.toggle_key(0.5, 0.01);
        assert!(b.keys.is_empty() && b.v == 1.0);
    }
}
