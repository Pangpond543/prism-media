//! Advanced timeline model: tracks of freely placed clips, every look/motion value animatable.
use super::anim::Anim;
use crate::project::{ExportOpt, Key, Media};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One animatable value of a clip (id, Thai label, group, min, max, default, slider step, suffix, decimals).
pub struct ParamDef {
    pub id: &'static str,
    pub label: &'static str,
    pub group: u8,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub suffix: &'static str,
    pub dec: usize,
}
const fn pd(id: &'static str, label: &'static str, group: u8, min: f32, max: f32, def: f32, suffix: &'static str, dec: usize) -> ParamDef {
    ParamDef { id, label, group, min, max, def, suffix, dec }
}
pub const G_XFORM: u8 = 0;
pub const G_COLOR: u8 = 1;
pub const G_FX: u8 = 2;
pub const G_AUDIO: u8 = 3;
pub const G_SPEED: u8 = 4;
pub const G_MASK: u8 = 5;

pub static PARAMS: &[ParamDef] = &[
    // transform (position in % of the canvas from the centre, scale on top of "fit to canvas")
    pd("x", "ตำแหน่ง X", G_XFORM, -150.0, 150.0, 0.0, "%", 1),
    pd("y", "ตำแหน่ง Y", G_XFORM, -150.0, 150.0, 0.0, "%", 1),
    pd("scale", "ขนาด", G_XFORM, 0.0, 400.0, 100.0, "%", 1),
    pd("sx", "ยืดแนวนอน", G_XFORM, 0.0, 400.0, 100.0, "%", 1),
    pd("sy", "ยืดแนวตั้ง", G_XFORM, 0.0, 400.0, 100.0, "%", 1),
    pd("rot", "หมุน", G_XFORM, -720.0, 720.0, 0.0, "°", 1),
    pd("opacity", "ความทึบ", G_XFORM, 0.0, 100.0, 100.0, "%", 0),
    pd("crop_l", "ครอปซ้าย", G_XFORM, 0.0, 100.0, 0.0, "%", 1),
    pd("crop_r", "ครอปขวา", G_XFORM, 0.0, 100.0, 0.0, "%", 1),
    pd("crop_t", "ครอปบน", G_XFORM, 0.0, 100.0, 0.0, "%", 1),
    pd("crop_b", "ครอปล่าง", G_XFORM, 0.0, 100.0, 0.0, "%", 1),
    // colour
    pd("exposure", "แสง (Exposure)", G_COLOR, -3.0, 3.0, 0.0, "", 2),
    pd("contrast", "คอนทราสต์", G_COLOR, 0.0, 2.0, 1.0, "", 2),
    pd("sat", "ความอิ่มสี", G_COLOR, 0.0, 2.5, 1.0, "", 2),
    pd("vibrance", "ไวเบรนซ์", G_COLOR, -1.0, 1.0, 0.0, "", 2),
    pd("temp", "อุณหภูมิสี", G_COLOR, -1.0, 1.0, 0.0, "", 2),
    pd("tint", "ทินต์", G_COLOR, -1.0, 1.0, 0.0, "", 2),
    pd("hue", "หมุนโทนสี", G_COLOR, -180.0, 180.0, 0.0, "°", 0),
    pd("highlights", "ไฮไลต์", G_COLOR, -1.0, 1.0, 0.0, "", 2),
    pd("shadows", "เงา", G_COLOR, -1.0, 1.0, 0.0, "", 2),
    pd("lift_r", "Lift R", G_COLOR, -0.5, 0.5, 0.0, "", 3),
    pd("lift_g", "Lift G", G_COLOR, -0.5, 0.5, 0.0, "", 3),
    pd("lift_b", "Lift B", G_COLOR, -0.5, 0.5, 0.0, "", 3),
    pd("lift_m", "Lift", G_COLOR, -0.5, 0.5, 0.0, "", 3),
    pd("gamma_r", "Gamma R", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gamma_g", "Gamma G", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gamma_b", "Gamma B", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gamma_m", "Gamma", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gain_r", "Gain R", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gain_g", "Gain G", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gain_b", "Gain B", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("gain_m", "Gain", G_COLOR, -1.0, 1.0, 0.0, "", 3),
    pd("lut_mix", "ความแรง LUT", G_COLOR, 0.0, 100.0, 100.0, "%", 0),
    // effects done per frame (animatable)
    pd("blur", "เบลอ", G_FX, 0.0, 60.0, 0.0, "", 1),
    pd("vignette", "ขอบมืด", G_FX, 0.0, 1.0, 0.0, "", 2),
    pd("grain", "เกรนฟิล์ม", G_FX, 0.0, 1.0, 0.0, "", 2),
    pd("pixelate", "พิกเซล", G_FX, 0.0, 100.0, 0.0, "", 0),
    pd("glow", "เรืองแสง", G_FX, 0.0, 1.0, 0.0, "", 2),
    pd("rgbsplit", "สีเหลื่อม RGB", G_FX, 0.0, 40.0, 0.0, "px", 1),
    pd("posterize", "ลดระดับสี", G_FX, 0.0, 1.0, 0.0, "", 2),
    pd("shake", "สั่นกล้อง", G_FX, 0.0, 10.0, 0.0, "%", 1),
    // audio
    pd("vol", "ระดับเสียง", G_AUDIO, 0.0, 300.0, 100.0, "%", 0),
    pd("pan", "ซ้าย-ขวา", G_AUDIO, -100.0, 100.0, 0.0, "", 0),
    // speed
    pd("speed", "ความเร็ว", G_SPEED, 5.0, 1000.0, 100.0, "%", 0),
];

/// mask params (stored in the clip map as "m{index}.{id}")
pub static MASK_PARAMS: &[ParamDef] = &[
    pd("cx", "กลาง X", G_MASK, -50.0, 150.0, 50.0, "%", 1),
    pd("cy", "กลาง Y", G_MASK, -50.0, 150.0, 50.0, "%", 1),
    pd("w", "กว้าง", G_MASK, 0.0, 200.0, 40.0, "%", 1),
    pd("h", "สูง", G_MASK, 0.0, 200.0, 40.0, "%", 1),
    pd("rot", "หมุน", G_MASK, -360.0, 360.0, 0.0, "°", 0),
    pd("feather", "ขอบนุ่ม", G_MASK, 0.0, 50.0, 4.0, "%", 1),
    pd("amount", "ความแรง", G_MASK, 0.0, 100.0, 100.0, "%", 0),
];

pub fn def(id: &str) -> Option<&'static ParamDef> {
    if let Some((_, rest)) = id.split_once('.') {
        return MASK_PARAMS.iter().find(|p| p.id == rest);
    }
    PARAMS.iter().find(|p| p.id == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackKind {
    #[default]
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Screen,
    Multiply,
    Overlay,
    Lighten,
    Darken,
    Difference,
}
impl Blend {
    pub const ALL: [Blend; 8] = [Blend::Normal, Blend::Add, Blend::Screen, Blend::Multiply, Blend::Overlay, Blend::Lighten, Blend::Darken, Blend::Difference];
    pub fn label(&self) -> &'static str {
        match self {
            Blend::Normal => "ปกติ",
            Blend::Add => "บวกแสง (Add)",
            Blend::Screen => "สกรีน (Screen)",
            Blend::Multiply => "คูณ (Multiply)",
            Blend::Overlay => "โอเวอร์เลย์",
            Blend::Lighten => "สว่างกว่า",
            Blend::Darken => "มืดกว่า",
            Blend::Difference => "ผลต่าง",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TransKind {
    #[default]
    Dissolve,
    DipBlack,
    DipWhite,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    SlideLeft,
    SlideRight,
    PushLeft,
    PushRight,
    ZoomIn,
    Iris,
    BlurDissolve,
}
impl TransKind {
    pub const ALL: [TransKind; 14] = [
        TransKind::Dissolve,
        TransKind::DipBlack,
        TransKind::DipWhite,
        TransKind::BlurDissolve,
        TransKind::WipeLeft,
        TransKind::WipeRight,
        TransKind::WipeUp,
        TransKind::WipeDown,
        TransKind::SlideLeft,
        TransKind::SlideRight,
        TransKind::PushLeft,
        TransKind::PushRight,
        TransKind::ZoomIn,
        TransKind::Iris,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            TransKind::Dissolve => "จางซ้อน (Cross dissolve)",
            TransKind::DipBlack => "จางผ่านสีดำ",
            TransKind::DipWhite => "จางผ่านสีขาว",
            TransKind::WipeLeft => "ปาดไปซ้าย",
            TransKind::WipeRight => "ปาดไปขวา",
            TransKind::WipeUp => "ปาดขึ้น",
            TransKind::WipeDown => "ปาดลง",
            TransKind::SlideLeft => "สไลด์เข้าจากขวา",
            TransKind::SlideRight => "สไลด์เข้าจากซ้าย",
            TransKind::PushLeft => "ดันไปซ้าย",
            TransKind::PushRight => "ดันไปขวา",
            TransKind::ZoomIn => "ซูมเข้า",
            TransKind::Iris => "วงกลมขยาย",
            TransKind::BlurDissolve => "เบลอซ้อน",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trans {
    pub kind: TransKind,
    /// seconds, centred on the cut
    pub dur: f32,
    pub soft: f32,
}
impl Default for Trans {
    fn default() -> Self {
        Self { kind: TransKind::Dissolve, dur: 1.0, soft: 0.1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MaskShape {
    #[default]
    Ellipse,
    Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MaskMode {
    /// keep only inside (cut-out, picture-in-picture shapes)
    #[default]
    Cut,
    /// blur inside (hide faces / plates)
    Blur,
    /// pixelate inside
    Pixelate,
    /// colour grade applies only inside
    GradeIn,
    /// colour grade applies only outside
    GradeOut,
}
impl MaskMode {
    pub const ALL: [MaskMode; 5] = [MaskMode::Cut, MaskMode::Blur, MaskMode::Pixelate, MaskMode::GradeIn, MaskMode::GradeOut];
    pub fn label(&self) -> &'static str {
        match self {
            MaskMode::Cut => "ตัดเหลือแค่ในรูป",
            MaskMode::Blur => "เบลอข้างใน",
            MaskMode::Pixelate => "พิกเซลข้างใน",
            MaskMode::GradeIn => "ปรับสีเฉพาะข้างใน",
            MaskMode::GradeOut => "ปรับสีเฉพาะข้างนอก",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mask {
    pub shape: MaskShape,
    pub mode: MaskMode,
    pub invert: bool,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Title {
    pub text: String,
    /// font file (empty = the bundled IBM Plex Sans Thai)
    pub font: String,
    /// % of the canvas height
    pub size: f32,
    pub color: [u8; 4],
    pub outline: f32,
    pub outline_color: [u8; 4],
    pub shadow: bool,
    pub boxed: bool,
    pub box_color: [u8; 4],
    /// 0 left, 1 centre, 2 right
    pub align: u8,
    pub line_gap: f32,
}
impl Default for Title {
    fn default() -> Self {
        Self {
            text: "Prism".into(),
            font: String::new(),
            size: 10.0,
            color: [255, 255, 255, 255],
            outline: 0.0,
            outline_color: [0, 0, 0, 255],
            shadow: true,
            boxed: false,
            box_color: [0, 0, 0, 140],
            align: 1,
            line_gap: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Src {
    Media(Media),
    Title(Title),
    Solid([u8; 3]),
}
impl Default for Src {
    fn default() -> Self {
        Src::Solid([0, 0, 0])
    }
}

/// Effects done by FFmpeg while decoding (not animatable).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Fx {
    pub denoise: f32,
    pub sharpen: f32,
    pub stabilize: bool,
    pub mirror: u8, // 0 off, 1 left→right, 2 top→bottom
    pub edges: bool,
    pub gray: bool,
    pub sepia: bool,
    pub invert: bool,
    pub deflicker: bool,
}

/// Curves: points (x, y) in 0..1 for master, red, green, blue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub m: Vec<[f32; 2]>,
    pub r: Vec<[f32; 2]>,
    pub g: Vec<[f32; 2]>,
    pub b: Vec<[f32; 2]>,
}
impl Default for Curves {
    fn default() -> Self {
        let id = vec![[0.0, 0.0], [1.0, 1.0]];
        Self { m: id.clone(), r: id.clone(), g: id.clone(), b: id }
    }
}
impl Curves {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AClip {
    pub id: u64,
    pub src: Src,
    /// timeline start (seconds)
    pub start: f64,
    /// source in / out (seconds). Pictures, titles and solids: 0..duration
    pub inp: f64,
    pub out: f64,
    pub p: BTreeMap<String, Anim>,
    pub flip_h: bool,
    pub flip_v: bool,
    pub reverse: bool,
    /// reversed copy of [inp, out] (made in the background)
    pub rev_file: Option<std::path::PathBuf>,
    pub rev_range: (f64, f64),
    pub key: Key,
    pub fx: Fx,
    pub curves: Curves,
    pub lut: Option<std::path::PathBuf>,
    pub masks: Vec<Mask>,
    pub trans_in: Option<Trans>,
    pub fade_in: f32,
    pub fade_out: f32,
    pub mute: bool,
    pub blend: Blend,
    pub label: u8,
    pub name: String,
    pub enabled: bool,
}
impl Default for AClip {
    fn default() -> Self {
        Self {
            id: 0,
            src: Src::default(),
            start: 0.0,
            inp: 0.0,
            out: 5.0,
            p: BTreeMap::new(),
            flip_h: false,
            flip_v: false,
            reverse: false,
            rev_file: None,
            rev_range: (0.0, 0.0),
            key: Key::default(),
            fx: Fx::default(),
            curves: Curves::default(),
            lut: None,
            masks: vec![],
            trans_in: None,
            fade_in: 0.0,
            fade_out: 0.0,
            mute: false,
            blend: Blend::Normal,
            label: 0,
            name: String::new(),
            enabled: true,
        }
    }
}

impl AClip {
    pub fn media(&self) -> Option<&Media> {
        match &self.src {
            Src::Media(m) => Some(m),
            _ => None,
        }
    }
    pub fn has_video(&self) -> bool {
        match &self.src {
            Src::Media(m) => m.has_video,
            _ => true,
        }
    }
    pub fn has_audio(&self) -> bool {
        matches!(&self.src, Src::Media(m) if m.has_audio && !m.is_image)
    }
    /// still picture (one frame for the whole clip)
    pub fn is_still(&self) -> bool {
        match &self.src {
            Src::Media(m) => m.is_image,
            _ => true,
        }
    }
    pub fn display_name(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        match &self.src {
            Src::Media(m) => m.name(),
            Src::Title(t) => t.text.lines().next().unwrap_or("").to_string(),
            Src::Solid(_) => prism_shell::t!("สีพื้น").to_string(),
        }
    }
    pub fn anim(&self, id: &str) -> Option<&Anim> {
        self.p.get(id)
    }
    /// value of a parameter at clip-local time t (default when never set)
    pub fn val(&self, id: &str, t: f64) -> f32 {
        match self.p.get(id) {
            Some(a) => a.eval(t),
            None => def(id).map(|d| d.def).unwrap_or(0.0),
        }
    }
    pub fn anim_mut(&mut self, id: &str) -> &mut Anim {
        let d = def(id).map(|d| d.def).unwrap_or(0.0);
        self.p.entry(id.to_string()).or_insert_with(|| Anim::new(d))
    }
    pub fn speed_animated(&self) -> bool {
        self.p.get("speed").is_some_and(|a| a.animated())
    }
    pub fn const_speed(&self) -> f64 {
        (self.val("speed", 0.0) as f64 / 100.0).clamp(0.05, 10.0)
    }
    /// length on the timeline (seconds)
    pub fn len(&self) -> f64 {
        let src = (self.out - self.inp).max(0.0);
        if self.is_still() {
            return src.max(0.04);
        }
        if !self.speed_animated() {
            return (src / self.const_speed()).max(0.04);
        }
        // integrate the speed curve until the source runs out
        let dt = 1.0 / 240.0;
        let (mut t, mut s) = (0.0f64, 0.0f64);
        while s < src && t < 36000.0 {
            s += self.val("speed", t).max(1.0) as f64 / 100.0 * dt;
            t += dt;
        }
        t.max(0.04)
    }
    pub fn end(&self) -> f64 {
        self.start + self.len()
    }
    /// clip-local timeline time → source time (seconds into the media file)
    pub fn src_time(&self, local: f64) -> f64 {
        if self.is_still() {
            return 0.0;
        }
        let off = if !self.speed_animated() {
            local * self.const_speed()
        } else {
            let dt = 1.0 / 240.0;
            let n = (local / dt).floor() as i64;
            let mut s = 0.0;
            let mut t = 0.0;
            for _ in 0..n.max(0) {
                s += self.val("speed", t).max(1.0) as f64 / 100.0 * dt;
                t += dt;
            }
            s + self.val("speed", t).max(1.0) as f64 / 100.0 * (local - t).max(0.0)
        };
        if self.reverse {
            // played from the reversed copy: 0 = original out
            off
        } else {
            self.inp + off
        }
    }
    /// every animated parameter id
    pub fn animated_ids(&self) -> Vec<String> {
        self.p.iter().filter(|(_, a)| a.animated()).map(|(k, _)| k.clone()).collect()
    }
    /// all key times of this clip (for the timeline diamonds)
    pub fn key_times(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self.p.values().flat_map(|a| a.keys.iter().map(|k| k.t)).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        v
    }
    /// source width/height before transform (after flips/key, which keep size)
    pub fn src_size(&self, canvas: (u32, u32)) -> (u32, u32) {
        match &self.src {
            Src::Media(m) if m.has_video => (m.w.max(2), m.h.max(2)),
            _ => canvas,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u64,
    pub kind: TrackKind,
    pub name: String,
    pub clips: Vec<AClip>,
    pub hide: bool,
    pub mute: bool,
    pub solo: bool,
    pub lock: bool,
    /// track volume (%)
    pub vol: f32,
    pub height: f32,
}
impl Default for Track {
    fn default() -> Self {
        Self { id: 0, kind: TrackKind::Video, name: String::new(), clips: vec![], hide: false, mute: false, solo: false, lock: false, vol: 100.0, height: 58.0 }
    }
}
impl Track {
    pub fn sort(&mut self) {
        self.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    pub fn end(&self) -> f64 {
        self.clips.iter().map(|c| c.end()).fold(0.0, f64::max)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    pub t: f64,
    pub name: String,
    pub color: u8,
}
impl Default for Marker {
    fn default() -> Self {
        Self { t: 0.0, name: String::new(), color: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvProject {
    /// tracks: video tracks first (top of the list = drawn on top), then audio
    pub tracks: Vec<Track>,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    /// canvas background; alpha 0 = transparent (exports alpha in WebM/MOV/GIF…)
    pub bg: [u8; 4],
    pub markers: Vec<Marker>,
    pub next_id: u64,
    pub export: ExportOpt,
}
impl Default for AdvProject {
    fn default() -> Self {
        let mut p = Self { tracks: vec![], w: 1920, h: 1080, fps: 30.0, bg: [0, 0, 0, 255], markers: vec![], next_id: 1, export: ExportOpt::default() };
        p.add_track(TrackKind::Video);
        p.add_track(TrackKind::Video);
        p.add_track(TrackKind::Audio);
        p
    }
}

impl AdvProject {
    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    pub fn add_track(&mut self, kind: TrackKind) -> usize {
        let id = self.new_id();
        let n = self.tracks.iter().filter(|t| t.kind == kind).count() + 1;
        let name = format!("{}{n}", if kind == TrackKind::Video { "V" } else { "A" });
        let t = Track { id, kind, name, height: if kind == TrackKind::Video { 58.0 } else { 46.0 }, ..Default::default() };
        // new video tracks go on top of the other video tracks; audio at the end
        let at = if kind == TrackKind::Video { 0 } else { self.tracks.len() };
        self.tracks.insert(at, t);
        at
    }
    pub fn duration(&self) -> f64 {
        self.tracks.iter().map(|t| t.end()).fold(0.0, f64::max)
    }
    pub fn frame(&self) -> f64 {
        1.0 / self.fps.clamp(1.0, 240.0)
    }
    /// round a time to the frame grid
    pub fn snap_frame(&self, t: f64) -> f64 {
        (t * self.fps).round() / self.fps
    }
    pub fn find(&self, id: u64) -> Option<(usize, usize)> {
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
                return Some((ti, ci));
            }
        }
        None
    }
    pub fn clip(&self, id: u64) -> Option<&AClip> {
        self.find(id).map(|(t, c)| &self.tracks[t].clips[c])
    }
    pub fn clip_mut(&mut self, id: u64) -> Option<&mut AClip> {
        let (t, c) = self.find(id)?;
        Some(&mut self.tracks[t].clips[c])
    }
    /// first video track index (topmost picture = index 0)
    pub fn video_tracks(&self) -> impl Iterator<Item = usize> + '_ {
        self.tracks.iter().enumerate().filter(|(_, t)| t.kind == TrackKind::Video).map(|(i, _)| i)
    }
    /// canvas of the first project export settings with the project's size
    pub fn canvas(&self) -> (u32, u32) {
        (self.w.max(16) & !1, self.h.max(16) & !1)
    }
    /// a free spot on track `ti` at time `at` for a clip of length `len` (moves later past overlaps)
    pub fn free_at(&self, ti: usize, at: f64, len: f64, ignore: u64) -> f64 {
        let mut t = at.max(0.0);
        let Some(tr) = self.tracks.get(ti) else { return t };
        loop {
            let hit = tr.clips.iter().filter(|c| c.id != ignore).find(|c| t < c.end() - 1e-6 && t + len > c.start + 1e-6);
            match hit {
                Some(c) => t = c.end(),
                None => return t,
            }
        }
    }
    /// does placing [s, s+len) on track ti overlap another clip?
    pub fn overlaps(&self, ti: usize, s: f64, len: f64, ignore: &[u64]) -> bool {
        self.tracks.get(ti).is_some_and(|tr| tr.clips.iter().filter(|c| !ignore.contains(&c.id)).any(|c| s < c.end() - 1e-4 && s + len > c.start + 1e-4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clip_len_and_time_map() {
        let mut c = AClip { src: Src::Media(Media { has_video: true, dur: 20.0, w: 100, h: 100, ..Default::default() }), inp: 2.0, out: 12.0, ..Default::default() };
        assert!((c.len() - 10.0).abs() < 1e-6);
        assert!((c.src_time(5.0) - 7.0).abs() < 1e-6);
        c.anim_mut("speed").v = 200.0;
        assert!((c.len() - 5.0).abs() < 1e-6);
        assert!((c.src_time(1.0) - 4.0).abs() < 1e-6);
        // ramp: 100% → 300% over 2 s
        let a = c.anim_mut("speed");
        a.add_key(0.0, 100.0);
        a.add_key(2.0, 300.0);
        a.keys[0].interp = super::super::anim::Interp::Linear;
        // after 2 s: ∫ = 2 * (1+3)/2 = 4 s of source
        assert!((c.src_time(2.0) - 6.0).abs() < 0.02, "{}", c.src_time(2.0));
        // remaining 6 s of source at 3× = 2 s → length ≈ 4 s
        assert!((c.len() - 4.0).abs() < 0.02, "{}", c.len());
    }
    #[test]
    fn free_spot() {
        let mut p = AdvProject::default();
        let ti = p.video_tracks().next().unwrap();
        p.tracks[ti].clips.push(AClip { id: 5, start: 1.0, inp: 0.0, out: 2.0, ..Default::default() });
        assert!((p.free_at(ti, 0.0, 0.5, 0) - 0.0).abs() < 1e-9);
        assert!((p.free_at(ti, 0.5, 1.0, 0) - 3.0).abs() < 1e-9);
        assert!(p.overlaps(ti, 2.5, 1.0, &[]));
        assert!(!p.overlaps(ti, 2.5, 1.0, &[5]));
    }
}
