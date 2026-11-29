//! Project model: media library, clips on the timeline, export settings.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub path: PathBuf,
    pub dur: f64,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub has_video: bool,
    pub vcodec: String,
    pub acodec: String,
    pub is_image: bool,
    pub is_gif: bool,
    pub frames: u64,
    pub size: u64,
}

impl Media {
    pub fn name(&self) -> String {
        self.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorFx {
    pub bright: f32,   // -1..1
    pub contrast: f32, // 0..3 (1)
    pub sat: f32,      // 0..3 (1)
    pub gamma: f32,    // 0.1..3 (1)
    pub hue: f32,      // -180..180
    pub temp: f32,     // -1..1 (warm/cool)
    pub sharpen: f32,  // 0..3
    pub blur: f32,     // 0..20
    pub denoise: f32,  // 0..10
    pub vignette: f32, // 0..1
    pub gray: bool,
    pub sepia: bool,
    pub invert: bool,
}
impl Default for ColorFx {
    fn default() -> Self {
        Self { bright: 0.0, contrast: 1.0, sat: 1.0, gamma: 1.0, hue: 0.0, temp: 0.0, sharpen: 0.0, blur: 0.0, denoise: 0.0, vignette: 0.0, gray: false, sepia: false, invert: false }
    }
}
impl ColorFx {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum KeyMode {
    #[default]
    None,
    Chroma,
    Ai,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Bg {
    #[default]
    Transparent,
    Color([u8; 3]),
    Blur,
    Image(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    pub mode: KeyMode,
    pub color: [u8; 3],
    /// 1.0.x chromakey settings — kept only so old projects still load (the colour-difference keyer uses tol/soft)
    pub similarity: f32,
    pub blend: f32,
    pub despill: bool,
    pub bg: Bg,
    pub matte: Option<PathBuf>,
    pub matte_in: f64,
    pub matte_out: f64,
    /// how far from the screen colour still counts as screen (0..1)
    pub tol: f32,
    /// width of the soft edge (0..1)
    pub soft: f32,
    /// how strongly green/blue spill on the subject is removed (0..1)
    pub spill: f32,
    /// the key colour was picked / detected (not the untouched default)
    pub picked: bool,
}
impl Default for Key {
    fn default() -> Self {
        Self {
            mode: KeyMode::None,
            color: [0, 255, 0],
            similarity: 0.18,
            blend: 0.08,
            despill: true,
            bg: Bg::Transparent,
            matte: None,
            matte_in: 0.0,
            matte_out: 0.0,
            tol: 0.35,
            soft: 0.25,
            spill: 0.6,
            picked: false,
        }
    }
}
impl Key {
    /// keyed output carries alpha
    pub fn active(&self) -> bool {
        match self.mode {
            KeyMode::None => false,
            KeyMode::Chroma => true,
            KeyMode::Ai => self.matte.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextOv {
    pub text: String,
    pub size: f32, // % of output height
    pub color: [u8; 4],
    pub outline: bool,
    pub boxed: bool,
    pub x: f32, // 0..1 (of free space)
    pub y: f32,
    pub start: f32,
    pub end: f32, // 0 = until clip end
}
impl Default for TextOv {
    fn default() -> Self {
        Self { text: "Prism".into(), size: 8.0, color: [255, 255, 255, 255], outline: true, boxed: false, x: 0.5, y: 0.88, start: 0.0, end: 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: u64,
    pub media: Media,
    pub inp: f64,
    pub out: f64,
    pub speed: f64,
    pub reverse: bool,
    pub volume: f32,
    pub mute: bool,
    pub fade_in: f32,
    pub fade_out: f32,
    pub crop: Option<[u32; 4]>, // x, y, w, h in source pixels
    pub rotate: u32,            // 0/90/180/270
    pub flip_h: bool,
    pub flip_v: bool,
    pub color: ColorFx,
    pub key: Key,
    pub texts: Vec<TextOv>,
    pub still: f64, // duration for still images
}
impl Default for Clip {
    fn default() -> Self {
        Self {
            id: 0,
            media: Media::default(),
            inp: 0.0,
            out: 0.0,
            speed: 1.0,
            reverse: false,
            volume: 1.0,
            mute: false,
            fade_in: 0.0,
            fade_out: 0.0,
            crop: None,
            rotate: 0,
            flip_h: false,
            flip_v: false,
            color: ColorFx::default(),
            key: Key::default(),
            texts: vec![],
            still: 5.0,
        }
    }
}

impl Clip {
    pub fn from_media(m: &Media, id: u64) -> Self {
        let mut c = Clip { id, media: m.clone(), ..Default::default() };
        c.out = if m.is_image { c.still } else { m.dur.max(0.04) };
        c
    }
    /// length on the timeline (seconds)
    pub fn len(&self) -> f64 {
        ((self.out - self.inp) / self.speed.max(0.01)).max(0.0)
    }
    /// output size after crop + rotation
    pub fn out_size(&self) -> (u32, u32) {
        let (w, h) = match self.crop {
            Some([_, _, w, h]) => (w, h),
            None => (self.media.w.max(2), self.media.h.max(2)),
        };
        if self.rotate == 90 || self.rotate == 270 { (h, w) } else { (w, h) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Fmt {
    #[default]
    Mp4,
    Mp4Hevc,
    Webm,
    WebmAlpha,
    MovAlpha,
    Gif,
    Webp,
    Apng,
    Mp3,
    M4a,
    Wav,
}
impl Fmt {
    pub const ALL: [Fmt; 11] = [Fmt::Mp4, Fmt::Mp4Hevc, Fmt::Webm, Fmt::WebmAlpha, Fmt::MovAlpha, Fmt::Gif, Fmt::Webp, Fmt::Apng, Fmt::Mp3, Fmt::M4a, Fmt::Wav];
    pub fn label(&self) -> &'static str {
        match self {
            Fmt::Mp4 => "MP4 · H.264",
            Fmt::Mp4Hevc => "MP4 · H.265 (HEVC)",
            Fmt::Webm => "WebM · VP9",
            Fmt::WebmAlpha => "WebM · VP9 + alpha",
            Fmt::MovAlpha => "MOV · ProRes 4444 + alpha",
            Fmt::Gif => "GIF",
            Fmt::Webp => "WebP (animated)",
            Fmt::Apng => "APNG (animated PNG)",
            Fmt::Mp3 => "MP3 (audio)",
            Fmt::M4a => "M4A · AAC (audio)",
            Fmt::Wav => "WAV (audio)",
        }
    }
    pub fn ext(&self) -> &'static str {
        match self {
            Fmt::Mp4 | Fmt::Mp4Hevc => "mp4",
            Fmt::Webm | Fmt::WebmAlpha => "webm",
            Fmt::MovAlpha => "mov",
            Fmt::Gif => "gif",
            Fmt::Webp => "webp",
            Fmt::Apng => "png",
            Fmt::Mp3 => "mp3",
            Fmt::M4a => "m4a",
            Fmt::Wav => "wav",
        }
    }
    pub fn audio_only(&self) -> bool {
        matches!(self, Fmt::Mp3 | Fmt::M4a | Fmt::Wav)
    }
    pub fn animated_image(&self) -> bool {
        matches!(self, Fmt::Gif | Fmt::Webp | Fmt::Apng)
    }
    pub fn alpha(&self) -> bool {
        matches!(self, Fmt::WebmAlpha | Fmt::MovAlpha | Fmt::Gif | Fmt::Webp | Fmt::Apng)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Dither {
    None,
    Bayer,
    #[default]
    Floyd,
    Sierra2,
    Sierra24a,
    Sierra3,
    Burkes,
    Atkinson,
    Heckbert,
}
impl Dither {
    pub const ALL: [Dither; 9] = [Dither::None, Dither::Bayer, Dither::Floyd, Dither::Sierra2, Dither::Sierra24a, Dither::Sierra3, Dither::Burkes, Dither::Atkinson, Dither::Heckbert];
    pub fn id(&self) -> &'static str {
        match self {
            Dither::None => "none",
            Dither::Bayer => "bayer",
            Dither::Floyd => "floyd_steinberg",
            Dither::Sierra2 => "sierra2",
            Dither::Sierra24a => "sierra2_4a",
            Dither::Sierra3 => "sierra3",
            Dither::Burkes => "burkes",
            Dither::Atkinson => "atkinson",
            Dither::Heckbert => "heckbert",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum PlayMode {
    #[default]
    Normal,
    Reverse,
    Boomerang,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Stats {
    #[default]
    Full,
    Diff,
    Single,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GifOpt {
    pub fps: f32,
    pub width: u32, // 0 = keep
    pub colors: u32,
    pub dither: Dither,
    pub bayer: u32,
    pub stats: Stats,
    pub loops: i32, // 0 = forever, -1 = play once, n = repeat n
    pub mode: PlayMode,
    pub speed: f32,
    pub transparent: bool,
    pub alpha_threshold: u32,
    pub lanczos: bool,
}
impl Default for GifOpt {
    fn default() -> Self {
        Self { fps: 15.0, width: 480, colors: 256, dither: Dither::Sierra24a, bayer: 3, stats: Stats::Diff, loops: 0, mode: PlayMode::Normal, speed: 1.0, transparent: true, alpha_threshold: 128, lanczos: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Canvas {
    #[default]
    Auto,
    R16x9,
    R9x16,
    R1x1,
    R4x5,
    R4x3,
}
impl Canvas {
    pub const ALL: [Canvas; 6] = [Canvas::Auto, Canvas::R16x9, Canvas::R9x16, Canvas::R1x1, Canvas::R4x5, Canvas::R4x3];
    pub fn label(&self) -> &'static str {
        match self {
            Canvas::Auto => "auto",
            Canvas::R16x9 => "16:9",
            Canvas::R9x16 => "9:16",
            Canvas::R1x1 => "1:1",
            Canvas::R4x5 => "4:5",
            Canvas::R4x3 => "4:3",
        }
    }
    pub fn ratio(&self) -> Option<f64> {
        match self {
            Canvas::Auto => None,
            Canvas::R16x9 => Some(16.0 / 9.0),
            Canvas::R9x16 => Some(9.0 / 16.0),
            Canvas::R1x1 => Some(1.0),
            Canvas::R4x5 => Some(0.8),
            Canvas::R4x3 => Some(4.0 / 3.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOpt {
    pub fmt: Fmt,
    pub height: u32, // 0 = source
    pub fps: f32,    // 0 = source
    pub quality: u32, // 0..100
    pub preset: usize,
    pub audio_kbps: u32,
    pub canvas: Canvas,
    pub fill: bool,
    pub pad_color: [u8; 3],
    pub hw: bool,
    pub gif: GifOpt,
    pub dir: String,
}
impl Default for ExportOpt {
    fn default() -> Self {
        Self { fmt: Fmt::Mp4, height: 0, fps: 0.0, quality: 72, preset: 2, audio_kbps: 192, canvas: Canvas::Auto, fill: false, pad_color: [0, 0, 0], hw: false, gif: GifOpt::default(), dir: String::new() }
    }
}
pub const PRESETS: [&str; 5] = ["ultrafast", "veryfast", "medium", "slow", "veryslow"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub media: Vec<Media>,
    pub clips: Vec<Clip>,
    pub export: ExportOpt,
    pub next_id: u64,
    /// the advanced editor's timeline (None = never used)
    pub adv: Option<crate::adv::model::AdvProject>,
}

impl Project {
    pub fn duration(&self) -> f64 {
        self.clips.iter().map(|c| c.len()).sum()
    }
    /// timeline start of clip i
    pub fn start_of(&self, i: usize) -> f64 {
        self.clips.iter().take(i).map(|c| c.len()).sum()
    }
    /// timeline time → (clip index, source time)
    pub fn locate(&self, t: f64) -> Option<(usize, f64)> {
        let mut s = 0.0;
        for (i, c) in self.clips.iter().enumerate() {
            let l = c.len();
            if t < s + l || i + 1 == self.clips.len() {
                let local = ((t - s).clamp(0.0, l)) * c.speed;
                return Some((i, (c.inp + local).min(c.out)));
            }
            s += l;
        }
        None
    }
    /// output canvas size (even numbers)
    pub fn canvas(&self) -> (u32, u32) {
        // size of the first clip that has a picture (an audio-only first clip used to give a 2×2 px video)
        let (mut w, mut h) = self.clips.iter().find(|c| c.media.has_video && c.media.w > 0).map(|c| c.out_size()).unwrap_or((1280, 720));
        if let Some(r) = self.export.canvas.ratio() {
            let cur = w as f64 / h as f64;
            if cur > r {
                h = (w as f64 / r) as u32;
            } else {
                w = (h as f64 * r) as u32;
            }
        }
        if self.export.height > 0 && !self.export.fmt.animated_image() {
            let s = self.export.height as f64 / h as f64;
            w = (w as f64 * s) as u32;
            h = self.export.height;
        }
        if self.export.fmt.animated_image() && self.export.gif.width > 0 {
            let s = self.export.gif.width as f64 / w as f64;
            h = (h as f64 * s) as u32;
            w = self.export.gif.width;
        }
        (w.max(2) & !1, h.max(2) & !1)
    }
    pub fn fps(&self) -> f64 {
        if self.export.fmt.animated_image() {
            return self.export.gif.fps.max(1.0) as f64;
        }
        if self.export.fps > 0.0 {
            return self.export.fps as f64;
        }
        let f = self.clips.iter().filter(|c| !c.media.is_image).map(|c| c.media.fps).fold(0.0, f64::max);
        if f > 0.0 && f < 241.0 { f } else { 30.0 }
    }
}
