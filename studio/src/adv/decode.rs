//! FFmpeg decoders for the advanced engine: one ffmpeg process per visible clip streams RGBA frames
//! (or f32 stereo samples) through a pipe. Seeking = restart at the new time. Every child is in the
//! kill-on-close job object (`media::spawn`) and is killed when its decoder is dropped.
use super::model::{AClip, Src, Title};
use crate::media::{self, cmd, ffmpeg};
use crate::project::KeyMode;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SR: u32 = 48000;

/// The file a clip's pictures come from + source time offset (AI matte / reversed copy swap in here).
pub fn video_source(c: &AClip) -> Option<(PathBuf, f64, String)> {
    let Src::Media(m) = &c.src else { return None };
    if c.reverse {
        if let Some(r) = &c.rev_file {
            if r.exists() && (c.rev_range.0 - c.inp).abs() < 1e-3 && (c.rev_range.1 - c.out).abs() < 1e-3 {
                return Some((r.clone(), 0.0, "ffv1".into()));
            }
        }
    }
    if c.key.mode == KeyMode::Ai {
        if let Some(mt) = &c.key.matte {
            if mt.exists() {
                return Some((mt.clone(), -c.key.matte_in, "ffv1".into()));
            }
        }
    }
    Some((m.path.clone(), 0.0, m.vcodec.clone()))
}

/// Per-clip FFmpeg chain (static effects + key). Output: RGBA at w×h.
pub fn video_chain(c: &AClip, w: u32, h: u32) -> String {
    let mut f: Vec<String> = vec![];
    if c.flip_h {
        f.push("hflip".into());
    }
    if c.flip_v {
        f.push("vflip".into());
    }
    let fx = &c.fx;
    // filters that drop alpha go before the key
    if fx.stabilize {
        f.push("deshake".into());
    }
    if fx.deflicker {
        f.push("deflicker".into());
    }
    if fx.denoise > 0.05 {
        f.push(format!("hqdn3d={:.2}", fx.denoise));
    }
    if fx.edges {
        f.push("edgedetect=mode=colormix:high=0.2:low=0.05".into());
    }
    match fx.mirror {
        1 => f.push("split[mla][mlb];[mlb]hflip[mlc];[mla][mlc]blend=all_expr='if(lt(X,W/2),A,B)'".into()),
        2 => f.push("split[mta][mtb];[mtb]vflip[mtc];[mta][mtc]blend=all_expr='if(lt(Y,H/2),A,B)'".into()),
        _ => {}
    }
    if c.key.mode == KeyMode::Chroma {
        f.extend(crate::render::key_filters(&c.key, &format!("a{}", c.id)));
    }
    if fx.sharpen > 0.05 {
        f.push(format!("unsharp=5:5:{:.2}:5:5:0", fx.sharpen));
    }
    if fx.gray {
        f.push("hue=s=0".into());
    }
    if fx.sepia {
        f.push("colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131".into());
    }
    if fx.invert {
        f.push("negate".into());
    }
    f.push(format!("scale={w}:{h}:flags=bicubic"));
    f.push("format=rgba".into());
    f.join(",")
}

fn decoder_for(codec: &str) -> Option<&'static str> {
    // the native VP8/VP9 decoders drop the alpha channel of WebM-with-alpha
    match codec {
        "vp9" => Some("libvpx-vp9"),
        "vp8" => Some("libvpx"),
        _ => None,
    }
}

/// Streaming RGBA video decoder.
pub struct VDec {
    child: Child,
    rx: Receiver<Vec<u8>>,
    #[allow(dead_code)]
    pub w: u32,
    #[allow(dead_code)]
    pub h: u32,
    start: f64,
    rate: f64,
    idx: u64,
    cur: Option<Arc<Vec<u8>>>,
    cur_t: f64,
    pub eof: bool,
    pub last_use: Instant,
}

impl VDec {
    /// `s0` = source time to start at, `rate` = frames per source second
    pub fn spawn(path: &Path, codec: &str, chain: &str, s0: f64, rate: f64, w: u32, h: u32) -> Option<VDec> {
        let mut c = cmd(ffmpeg());
        c.args(["-v", "error", "-nostdin"]);
        if let Some(d) = decoder_for(codec) {
            c.args(["-c:v", d]);
        }
        c.args(["-ss", &format!("{:.4}", s0.max(0.0))]).arg("-i").arg(path);
        c.args(["-an", "-sn", "-vf", &format!("fps={rate:.4},{chain}"), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
        let mut child = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
        let mut so = child.stdout.take()?;
        let (tx, rx) = sync_channel::<Vec<u8>>(3);
        let fsz = (w * h * 4) as usize;
        std::thread::spawn(move || loop {
            let mut b = vec![0u8; fsz];
            if so.read_exact(&mut b).is_err() || tx.send(b).is_err() {
                break;
            }
        });
        Some(VDec { child, rx, w, h, start: s0.max(0.0), rate, idx: 0, cur: None, cur_t: -1.0, eof: false, last_use: Instant::now() })
    }
    /// would reading forward to `s` be slower than restarting?
    pub fn needs_restart(&self, s: f64) -> bool {
        let fr = 1.0 / self.rate;
        s < self.start - fr || (self.cur.is_some() && s < self.cur_t - 0.6 * fr) || s > self.cur_t.max(self.start) + 2.5
    }
    /// newest frame at or before source time `s` (waits up to `wait` for the decoder)
    pub fn get(&mut self, s: f64, wait: Duration) -> Option<Arc<Vec<u8>>> {
        self.last_use = Instant::now();
        let fr = 1.0 / self.rate;
        let deadline = Instant::now() + wait;
        loop {
            let next_t = self.start + self.idx as f64 * fr;
            if self.cur.is_some() && next_t > s + 0.5 * fr {
                return self.cur.clone();
            }
            if self.eof {
                return self.cur.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let r = if left.is_zero() { self.rx.try_recv().map_err(|e| matches!(e, TryRecvError::Disconnected)) } else { self.rx.recv_timeout(left).map_err(|e| matches!(e, RecvTimeoutError::Disconnected)) };
            match r {
                Ok(f) => {
                    self.cur = Some(Arc::new(f));
                    self.cur_t = next_t;
                    self.idx += 1;
                }
                Err(true) => {
                    self.eof = true;
                    return self.cur.clone();
                }
                Err(false) => return self.cur.clone(),
            }
        }
    }
}
impl Drop for VDec {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One still frame (picture, title PNG) through the clip chain.
pub fn still(path: &Path, chain: &str, w: u32, h: u32) -> Option<Vec<u8>> {
    let mut c = cmd(ffmpeg());
    c.args(["-v", "error", "-nostdin"]).arg("-i").arg(path).args(["-frames:v", "1", "-vf", chain, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    let mut ch = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    ch.stdout.take()?.read_to_end(&mut buf).ok()?;
    let _ = ch.wait();
    (buf.len() == (w * h * 4) as usize).then_some(buf)
}

/// Render a title to a transparent PNG the size of the canvas (cached by content).
pub fn title_png(t: &Title, cw: u32, ch: u32) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hs = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}{cw}{ch}", t).hash(&mut hs);
    let out = media::work_dir().join(format!("title-{:016x}.png", hs.finish()));
    if out.exists() {
        return Some(out);
    }
    let tf = media::work_dir().join(format!("title-{:016x}.txt", hs.finish()));
    std::fs::write(&tf, &t.text).ok()?;
    let font = if t.font.is_empty() || !Path::new(&t.font).exists() { media::font_file() } else { PathBuf::from(&t.font) };
    let esc = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\\', "/").replace(':', "\\:").replace('\'', "\\'"));
    let col = |c: [u8; 4]| format!("0x{:02X}{:02X}{:02X}@{:.3}", c[0], c[1], c[2], c[3] as f32 / 255.0);
    let fs = (ch as f32 * t.size / 100.0).max(6.0);
    let align = match t.align {
        0 => "L",
        2 => "R",
        _ => "C",
    };
    let mut d = format!(
        "drawtext=expansion=none:fontfile={}:textfile={}:fontsize={:.0}:fontcolor={}:text_align={align}+M:x=(w-text_w)/2:y=(h-text_h)/2:line_spacing={:.0}",
        esc(&font),
        esc(&tf),
        fs,
        col(t.color),
        t.line_gap * fs / 100.0
    );
    if t.outline > 0.0 {
        d.push_str(&format!(":borderw={:.1}:bordercolor={}", (t.outline * fs / 40.0).max(1.0), col(t.outline_color)));
    }
    if t.shadow {
        d.push_str(&format!(":shadowx={0:.0}:shadowy={0:.0}:shadowcolor=black@0.55", (fs * 0.05).max(1.0)));
    }
    if t.boxed {
        d.push_str(&format!(":box=1:boxcolor={}:boxborderw={:.0}", col(t.box_color), fs * 0.35));
    }
    let st = cmd(ffmpeg())
        .args(["-v", "error", "-y", "-nostdin", "-f", "lavfi", "-i", &format!("color=c=black@0:s={cw}x{ch}:d=0.1,format=rgba")])
        .args(["-frames:v", "1", "-vf", &d])
        .arg(&out)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    (st.success() && out.exists()).then_some(out)
}

// ------------------------------------------------------------------ audio
/// Streaming f32 stereo 48 kHz decoder.
pub struct ADec {
    child: Child,
    rx: Receiver<Vec<f32>>,
    q: VecDeque<f32>,
    /// samples (per channel) still owed: when the decoder was late we played silence instead
    skip: u64,
    pub eof: bool,
}
impl ADec {
    pub fn spawn(path: &Path, s0: f64, af: &str) -> Option<ADec> {
        let mut c = cmd(ffmpeg());
        c.args(["-v", "error", "-nostdin", "-ss", &format!("{:.4}", s0.max(0.0))]).arg("-i").arg(path);
        c.args(["-vn", "-sn"]);
        let chain = if af.is_empty() { format!("aresample={SR}") } else { format!("{af},aresample={SR}") };
        c.args(["-af", &chain, "-ac", "2", "-ar", &SR.to_string(), "-f", "f32le", "pipe:1"]);
        let mut child = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
        let mut so = child.stdout.take()?;
        let (tx, rx) = sync_channel::<Vec<f32>>(16);
        std::thread::spawn(move || {
            let mut b = vec![0u8; 4096 * 8];
            loop {
                let n = match so.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                // keep whole f32 samples
                let mut n = n;
                while n % 8 != 0 {
                    match so.read(&mut b[n..n + 1]) {
                        Ok(1) => n += 1,
                        _ => break,
                    }
                }
                let v: Vec<f32> = b[..n - n % 4].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        Some(ADec { child, rx, q: VecDeque::new(), skip: 0, eof: false })
    }
    fn pull(&mut self, want: usize, block: bool) {
        while self.q.len() < want * 2 && !self.eof {
            let r = if block { self.rx.recv_timeout(Duration::from_secs(20)).map_err(|e| matches!(e, RecvTimeoutError::Disconnected)) } else { self.rx.try_recv().map_err(|e| matches!(e, TryRecvError::Disconnected)) };
            match r {
                Ok(v) => self.q.extend(v),
                Err(true) => self.eof = true,
                Err(false) => {
                    if block {
                        self.eof = true;
                    }
                    break;
                }
            }
            // drop samples we already "played" as silence
            while self.skip > 0 && self.q.len() >= 2 {
                self.q.pop_front();
                self.q.pop_front();
                self.skip -= 1;
            }
        }
    }
    /// next `n` stereo frames (zeros where the decoder has nothing yet)
    pub fn read(&mut self, n: usize, block: bool) -> Vec<[f32; 2]> {
        self.pull(n + self.skip as usize, block);
        while self.skip > 0 && self.q.len() >= 2 {
            self.q.pop_front();
            self.q.pop_front();
            self.skip -= 1;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match (self.q.pop_front(), self.q.pop_front()) {
                (Some(l), Some(r)) => out.push([l, r]),
                _ => {
                    out.push([0.0, 0.0]);
                    if !self.eof {
                        self.skip += 1;
                    }
                }
            }
        }
        out
    }
}
impl Drop for ADec {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// atempo chain for a constant speed (pitch kept)
pub fn atempo(speed: f64) -> String {
    let mut v = vec![];
    let mut s = speed;
    while s > 2.0 {
        v.push("atempo=2.0".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        v.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    if (s - 1.0).abs() > 1e-3 {
        v.push(format!("atempo={s:.4}"));
    }
    v.join(",")
}

/// Peaks for the timeline waveform: max |sample| per 10 ms (mono), from the whole file.
pub fn peaks(path: &Path) -> Vec<f32> {
    let mut c = cmd(ffmpeg());
    c.args(["-v", "error", "-nostdin"]).arg("-i").arg(path).args(["-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "pipe:1"]);
    let Ok(mut ch) = media::spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())) else { return vec![] };
    let mut out = vec![];
    if let Some(mut so) = ch.stdout.take() {
        let mut b = vec![0u8; 80]; // 40 samples = 10 ms
        while so.read_exact(&mut b).is_ok() {
            let m = b.chunks_exact(2).map(|c| (i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).abs()).fold(0.0, f32::max);
            out.push(m);
        }
    }
    let _ = ch.wait();
    out
}

/// Make the reversed copy of [inp, out] (video FFV1 + audio PCM) for reverse playback.
pub fn make_reverse(src: &Path, inp: f64, out: f64, dst: &Path, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let len = (out - inp).max(0.04);
    let mut ch = media::spawn(
        cmd(ffmpeg())
            .args(["-v", "error", "-y", "-nostdin", "-ss", &format!("{inp:.4}"), "-t", &format!("{len:.4}")])
            .arg("-i")
            .arg(src)
            .args(["-vf", "reverse", "-af", "areverse", "-c:v", "ffv1", "-level", "3", "-pix_fmt", "yuva420p", "-c:a", "pcm_s16le"])
            .arg(dst)
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )
    .map_err(|e| e.to_string())?;
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = ch.kill();
            let _ = ch.wait();
            let _ = std::fs::remove_file(dst);
            return Err("cancel".into());
        }
        match ch.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(_)) => {
                let _ = std::fs::remove_file(dst);
                return Err("reverse failed".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}
