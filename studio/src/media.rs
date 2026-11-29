//! FFmpeg / FFprobe helpers: probing, thumbnail strips, frame grabs.
use crate::project::Media;
use prism_shell::settings;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const VIDEO_EXT: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "3gp", "ogv", "vob", "gif", "webp", "apng",
];
pub const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "bmp", "tif", "tiff"];
pub const AUDIO_EXT: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "wma"];

pub fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}
pub fn importable(p: &Path) -> bool {
    let e = ext_of(p);
    VIDEO_EXT.contains(&e.as_str()) || IMAGE_EXT.contains(&e.as_str()) || AUDIO_EXT.contains(&e.as_str())
}

pub fn ffmpeg() -> PathBuf {
    settings::runtime("ffmpeg.exe").unwrap_or_else(|| "ffmpeg".into())
}
pub fn ffprobe() -> PathBuf {
    settings::runtime("ffprobe.exe").unwrap_or_else(|| "ffprobe".into())
}

pub fn cmd(p: PathBuf) -> Command {
    let mut c = Command::new(p);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Spawn a helper process (ffmpeg) that must not outlive Prism Studio: it is put in a Windows job
/// object that kills its members when our last handle closes — i.e. when Studio exits or crashes.
/// Without this an export / AI job kept running (and writing) invisibly after the window was closed.
pub fn spawn(c: &mut Command) -> std::io::Result<std::process::Child> {
    let ch = c.spawn()?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        if let Some(job) = kill_job() {
            unsafe { AssignProcessToJobObject(job as _, ch.as_raw_handle() as _) };
        }
    }
    Ok(ch)
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attr: *mut std::ffi::c_void, name: *const u16) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(job: *mut std::ffi::c_void, class: i32, info: *mut std::ffi::c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn kill_job() -> Option<usize> {
    use std::sync::OnceLock;
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    *JOB.get_or_init(|| unsafe {
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION (x64 layout), only LimitFlags is set
        #[repr(C)]
        #[derive(Default)]
        struct Ext {
            per_process_time: i64,
            per_job_time: i64,
            limit_flags: u32,
            min_ws: usize,
            max_ws: usize,
            active: u32,
            affinity: usize,
            priority: u32,
            sched: u32,
            io: [u64; 6],
            proc_mem: usize,
            job_mem: usize,
            peak_proc: usize,
            peak_job: usize,
        }
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info = Ext { limit_flags: 0x2000, ..Default::default() }; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        let ok = SetInformationJobObject(job, 9, &mut info as *mut _ as *mut _, std::mem::size_of::<Ext>() as u32);
        (ok != 0).then_some(job as usize)
    })
}

fn fnum(v: &serde_json::Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0)
}

pub fn probe(path: &Path) -> Result<Media, String> {
    let out = cmd(ffprobe())
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { prism_shell::t!("ไม่พบ ffprobe.exe ในโฟลเดอร์ runtime — ลองติดตั้งโปรแกรมใหม่").to_string() } else { e.to_string() })?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| prism_shell::t!("ไฟล์เสียหายหรือไม่รองรับ").to_string())?;
    let mut m = Media { path: path.to_path_buf(), ..Default::default() };
    let e = ext_of(path);
    m.is_image = IMAGE_EXT.contains(&e.as_str());
    m.is_gif = e == "gif";
    m.dur = fnum(&v["format"]["duration"]);
    m.size = fnum(&v["format"]["size"]) as u64;
    for s in v["streams"].as_array().cloned().unwrap_or_default() {
        match s["codec_type"].as_str() {
            Some("video") if !m.has_video => {
                if s["disposition"]["attached_pic"].as_i64() == Some(1) {
                    continue;
                }
                m.has_video = true;
                m.w = s["width"].as_u64().unwrap_or(0) as u32;
                m.h = s["height"].as_u64().unwrap_or(0) as u32;
                m.vcodec = s["codec_name"].as_str().unwrap_or("").to_string();
                let r = s["avg_frame_rate"].as_str().filter(|r| *r != "0/0").or(s["r_frame_rate"].as_str()).unwrap_or("0/1");
                let mut it = r.split('/');
                let (a, b): (f64, f64) = (it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0), it.next().and_then(|x| x.parse().ok()).unwrap_or(1.0));
                m.fps = if b > 0.0 { a / b } else { 0.0 };
                m.frames = fnum(&s["nb_frames"]) as u64;
                // rotation side data → swap dims
                if let Some(sd) = s["side_data_list"].as_array() {
                    for d in sd {
                        let rot = fnum(&d["rotation"]).abs() as i64;
                        if rot == 90 || rot == 270 {
                            std::mem::swap(&mut m.w, &mut m.h);
                        }
                    }
                }
                if m.dur <= 0.0 {
                    m.dur = fnum(&s["duration"]);
                }
            }
            Some("audio") if !m.has_audio => {
                m.has_audio = true;
                m.acodec = s["codec_name"].as_str().unwrap_or("").to_string();
            }
            _ => {}
        }
    }
    if m.is_image {
        m.dur = 5.0;
        m.has_audio = false;
    }
    if !m.has_video && !m.has_audio {
        return Err(prism_shell::t!("ไฟล์เสียหายหรือไม่รองรับ").into());
    }
    if m.dur <= 0.0 {
        m.dur = 1.0;
    }
    Ok(m)
}

/// `n` evenly spaced RGBA thumbnails of height `th` for a media file.
pub fn thumbs(m: &Media, n: usize, th: u32) -> Vec<(usize, usize, Vec<u8>)> {
    if !m.has_video || m.w == 0 {
        return vec![];
    }
    let tw = ((m.w as f64 / m.h.max(1) as f64 * th as f64).round() as u32).max(2) & !1;
    let n = if m.is_image { 1 } else { n.max(1) };
    let mut out = vec![];
    // one fast seek per thumbnail (keyframe seek) — much quicker than decoding the whole file
    for i in 0..n {
        let t = if n == 1 { m.dur.min(1.0) * 0.1 } else { m.dur * (i as f64 + 0.5) / n as f64 };
        if let Some(px) = grab(&m.path, t, tw, th, m.is_image) {
            out.push((tw as usize, th as usize, px));
        }
    }
    out
}

/// Grab one RGBA frame at time `t` scaled to w×h.
pub fn grab(path: &Path, t: f64, w: u32, h: u32, still: bool) -> Option<Vec<u8>> {
    let mut c = cmd(ffmpeg());
    c.args(["-v", "error", "-nostdin"]);
    if !still {
        c.args(["-ss", &format!("{t:.3}")]);
    }
    c.arg("-i").arg(path).args(["-frames:v", "1", "-vf", &format!("scale={w}:{h}:flags=bilinear"), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    let mut ch = spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    ch.stdout.take()?.read_to_end(&mut buf).ok()?;
    let _ = ch.wait();
    (buf.len() == (w * h * 4) as usize).then_some(buf)
}

/// Grab one RGBA frame at `t` through a filter chain (geometry only, for colour picking) at w×h.
pub fn grab_vf(path: &Path, t: f64, still: bool, vf: &str, w: u32, h: u32) -> Option<Vec<u8>> {
    let mut c = cmd(ffmpeg());
    c.args(["-v", "error", "-nostdin"]);
    if !still {
        c.args(["-ss", &format!("{:.3}", t.max(0.0))]);
    }
    let chain = if vf.is_empty() { format!("scale={w}:{h}:flags=area") } else { format!("{vf},scale={w}:{h}:flags=area") };
    c.arg("-i").arg(path).args(["-frames:v", "1", "-vf", &chain, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    let mut ch = spawn(c.stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    ch.stdout.take()?.read_to_end(&mut buf).ok()?;
    let _ = ch.wait();
    (buf.len() == (w * h * 4) as usize).then_some(buf)
}

/// Average colour of a (2r+1)² block around (x, y) of an RGBA image.
pub fn avg_rgb(px: &[u8], w: u32, h: u32, x: u32, y: u32, r: u32) -> [u8; 3] {
    let (mut s, mut n) = ([0u64; 3], 0u64);
    for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
        for xx in x.saturating_sub(r)..(x + r + 1).min(w) {
            let i = ((yy * w + xx) * 4) as usize;
            for k in 0..3 {
                s[k] += px[i + k] as u64;
            }
            n += 1;
        }
    }
    let n = n.max(1);
    [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8]
}

/// Find the screen colour of a green/blue-screen frame: the most common strongly coloured hue, weighted
/// towards the frame edges (the screen fills the edges, the subject the middle). None = no clear screen.
pub fn detect_screen(px: &[u8], w: u32, h: u32) -> Option<[u8; 3]> {
    // buckets by dominant channel: R, G, B
    let mut sum = [[0u64; 3]; 3];
    let mut cnt = [0u64; 3];
    let mut total = 0u64;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let c = [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32];
            total += 1;
            let mx = c[0].max(c[1]).max(c[2]);
            let d = if c[1] == mx { 1 } else if c[2] == mx { 2 } else { 0 };
            let others = (0..3).filter(|k| *k != d).map(|k| c[k]).max().unwrap_or(0);
            if mx - others < 35 || mx < 50 {
                continue;
            }
            let edge = x < w / 5 || x >= w - w / 5 || y < h / 6 || y >= h - h / 6;
            let wgt = if edge { 3 } else { 1 };
            for k in 0..3 {
                sum[d][k] += c[k] as u64 * wgt;
            }
            cnt[d] += wgt;
        }
    }
    // a screen is green or blue; red only if it clearly dominates
    let best = (0..3).max_by_key(|d| cnt[*d] * if *d == 0 { 1 } else { 2 })?;
    if cnt[best] < total / 6 {
        return None;
    }
    let n = cnt[best];
    Some([(sum[best][0] / n) as u8, (sum[best][1] / n) as u8, (sum[best][2] / n) as u8])
}

/// Write the bundled UI font to temp so ffmpeg drawtext can use it.
pub fn font_file() -> PathBuf {
    let p = std::env::temp_dir().join("prism-studio-font.ttf");
    if !p.exists() {
        let _ = std::fs::write(&p, include_bytes!("../../shell/assets/fonts/IBMPlexSansThai-SemiBold.ttf"));
    }
    p
}

pub fn work_dir() -> PathBuf {
    let d = std::env::temp_dir().join("prism-studio");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Same file on disk? (case-insensitive, resolves `..` / relative parts when the file exists)
pub fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let full = std::fs::canonicalize(p)
            .or_else(|_| std::fs::canonicalize(p.parent().unwrap_or(Path::new("."))).map(|d| d.join(p.file_name().unwrap_or_default())))
            .unwrap_or_else(|_| p.to_path_buf());
        let s = full.to_string_lossy().to_lowercase();
        s.strip_prefix("\\\\?\\").map(str::to_string).unwrap_or(s)
    };
    norm(a) == norm(b)
}
