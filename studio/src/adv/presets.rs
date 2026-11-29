//! One-click animation presets: they only write ordinary keyframes, so everything stays editable in the
//! curve editor afterwards.
use super::anim::{Interp, Kf, BACK, EASE_IN, EASE_IO, EASE_OUT, LINEAR};
use super::model::AClip;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    KenBurns,
    PopIn,
    SlideInLeft,
    SlideInRight,
    SlideInTop,
    SlideInBottom,
    SlideOutLeft,
    SlideOutRight,
    FadeIn,
    FadeOut,
    RotateIn,
    ZoomOut,
    BounceIn,
    Pulse,
    Spin,
    Typewriter,
    Shake,
    Clear,
}

impl Preset {
    pub const ALL: [Preset; 18] = [
        Preset::KenBurns,
        Preset::PopIn,
        Preset::FadeIn,
        Preset::FadeOut,
        Preset::SlideInLeft,
        Preset::SlideInRight,
        Preset::SlideInTop,
        Preset::SlideInBottom,
        Preset::SlideOutLeft,
        Preset::SlideOutRight,
        Preset::RotateIn,
        Preset::ZoomOut,
        Preset::BounceIn,
        Preset::Pulse,
        Preset::Spin,
        Preset::Typewriter,
        Preset::Shake,
        Preset::Clear,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            Preset::KenBurns => "Ken Burns (ซูมช้า)",
            Preset::PopIn => "เด้งเข้า",
            Preset::SlideInLeft => "สไลด์เข้าจากซ้าย",
            Preset::SlideInRight => "สไลด์เข้าจากขวา",
            Preset::SlideInTop => "สไลด์ลงจากบน",
            Preset::SlideInBottom => "สไลด์ขึ้นจากล่าง",
            Preset::SlideOutLeft => "สไลด์ออกไปซ้าย",
            Preset::SlideOutRight => "สไลด์ออกไปขวา",
            Preset::FadeIn => "ค่อย ๆ ปรากฏ",
            Preset::FadeOut => "ค่อย ๆ หายไป",
            Preset::RotateIn => "หมุนเข้า",
            Preset::ZoomOut => "ย่อหายตอนจบ",
            Preset::BounceIn => "ตกแล้วเด้ง",
            Preset::Pulse => "เต้นเป็นจังหวะ",
            Preset::Spin => "หมุนรอบตัว",
            Preset::Typewriter => "เผยทีละน้อย (พิมพ์ดีด)",
            Preset::Shake => "สั่นกล้อง",
            Preset::Clear => "ล้างแอนิเมชัน",
        }
    }
}

fn key(t: f64, v: f32, e: ([f32; 2], [f32; 2])) -> Kf {
    Kf { t, v, interp: Interp::Bezier, out: e.0, inn: e.1 }
}

/// put keys on a parameter, replacing keys inside [t0, t1]
fn put(c: &mut AClip, id: &str, ks: &[(f64, f32)], e: ([f32; 2], [f32; 2])) {
    let (t0, t1) = (ks.first().map(|k| k.0).unwrap_or(0.0), ks.last().map(|k| k.0).unwrap_or(0.0));
    let a = c.anim_mut(id);
    a.keys.retain(|k| k.t < t0 - 1e-6 || k.t > t1 + 1e-6);
    for &(t, v) in ks {
        a.keys.push(key(t, v, e));
    }
    a.sort();
    // the incoming handle of each key belongs to the preset's easing too
    for k in a.keys.iter_mut().filter(|k| k.t >= t0 - 1e-6 && k.t <= t1 + 1e-6) {
        k.inn = e.1;
    }
}

pub fn apply(c: &mut AClip, p: Preset) {
    let len = c.len();
    let d = (len * 0.3).clamp(0.15, 0.8);
    match p {
        Preset::KenBurns => {
            put(c, "scale", &[(0.0, 100.0), (len, 118.0)], EASE_IO);
            put(c, "x", &[(0.0, -2.0), (len, 2.0)], EASE_IO);
        }
        Preset::PopIn => {
            put(c, "scale", &[(0.0, 0.0), (d * 0.6, 100.0)], BACK);
            put(c, "opacity", &[(0.0, 0.0), (d * 0.25, 100.0)], LINEAR);
        }
        Preset::SlideInLeft => put(c, "x", &[(0.0, -100.0), (d, 0.0)], EASE_OUT),
        Preset::SlideInRight => put(c, "x", &[(0.0, 100.0), (d, 0.0)], EASE_OUT),
        Preset::SlideInTop => put(c, "y", &[(0.0, -100.0), (d, 0.0)], EASE_OUT),
        Preset::SlideInBottom => put(c, "y", &[(0.0, 100.0), (d, 0.0)], EASE_OUT),
        Preset::SlideOutLeft => put(c, "x", &[(len - d, 0.0), (len, -100.0)], EASE_IN),
        Preset::SlideOutRight => put(c, "x", &[(len - d, 0.0), (len, 100.0)], EASE_IN),
        Preset::FadeIn => put(c, "opacity", &[(0.0, 0.0), (d, 100.0)], EASE_IO),
        Preset::FadeOut => put(c, "opacity", &[(len - d, 100.0), (len, 0.0)], EASE_IO),
        Preset::RotateIn => {
            put(c, "rot", &[(0.0, -90.0), (d, 0.0)], EASE_OUT);
            put(c, "scale", &[(0.0, 40.0), (d, 100.0)], EASE_OUT);
            put(c, "opacity", &[(0.0, 0.0), (d * 0.5, 100.0)], LINEAR);
        }
        Preset::ZoomOut => {
            put(c, "scale", &[(len - d, 100.0), (len, 0.0)], EASE_IN);
            put(c, "opacity", &[(len - d * 0.5, 100.0), (len, 0.0)], LINEAR);
        }
        Preset::BounceIn => {
            put(c, "y", &[(0.0, -110.0), (d, 0.0)], BACK);
        }
        Preset::Pulse => {
            let mut ks = vec![];
            let mut t = 0.0;
            let mut up = false;
            while t <= len + 1e-6 {
                ks.push((t, if up { 108.0 } else { 100.0 }));
                up = !up;
                t += 0.5;
            }
            put(c, "scale", &ks, EASE_IO);
        }
        Preset::Spin => put(c, "rot", &[(0.0, 0.0), (len, 360.0)], LINEAR),
        Preset::Typewriter => put(c, "crop_r", &[(0.0, 100.0), (d * 2.0, 0.0)], LINEAR),
        Preset::Shake => {
            c.anim_mut("shake").v = 2.0;
        }
        Preset::Clear => {
            for id in ["x", "y", "scale", "sx", "sy", "rot", "opacity", "crop_l", "crop_r", "crop_t", "crop_b", "shake"] {
                if let Some(a) = c.p.get_mut(id) {
                    let def = super::model::def(id).map(|d| d.def).unwrap_or(0.0);
                    a.keys.clear();
                    a.v = def;
                }
            }
        }
    }
}
