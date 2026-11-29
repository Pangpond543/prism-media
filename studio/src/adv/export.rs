//! Export of an advanced project: mix the audio into a WAV, then render every frame with the same
//! renderer as the preview and pipe it (RGBA) into an FFmpeg encoder.
use super::audio;
use super::engine::{to_rgba8, Renderer};
use super::model::AdvProject;
use crate::media::{self, cmd, ffmpeg};
use crate::project::*;
use crate::render::{friendly_error, Job};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Output size for the export settings (project canvas, or a chosen height / GIF width).
pub fn out_size(p: &AdvProject) -> (u32, u32) {
    let (mut w, mut h) = p.canvas();
    let e = &p.export;
    if e.fmt.animated_image() {
        if e.gif.width > 0 {
            let s = e.gif.width as f64 / w as f64;
            h = (h as f64 * s) as u32;
            w = e.gif.width;
        }
    } else if e.height > 0 {
        let s = e.height as f64 / h as f64;
        w = (w as f64 * s) as u32;
        h = e.height;
    }
    (w.max(2) & !1, h.max(2) & !1)
}

pub fn out_fps(p: &AdvProject) -> f64 {
    if p.export.fmt.animated_image() {
        return p.export.gif.fps.max(1.0) as f64;
    }
    if p.export.fps > 0.0 {
        p.export.fps as f64
    } else {
        p.fps
    }
}

fn encoder_args(p: &AdvProject, w: u32, h: u32, fps: f64, wav: Option<&Path>, out: &Path, hw: Option<&str>) -> Vec<String> {
    let e = &p.export;
    let fmt = e.fmt;
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-y".into(), "-v".into(), "error".into()];
    a.extend(["-f".into(), "rawvideo".into(), "-pix_fmt".into(), "rgba".into(), "-s".into(), format!("{w}x{h}"), "-r".into(), format!("{fps:.4}"), "-i".into(), "pipe:0".into()]);
    if let Some(wv) = wav {
        a.extend(["-i".into(), wv.to_string_lossy().to_string()]);
    }
    let q = e.quality.min(100) as f64;
    let preset = PRESETS[e.preset.min(PRESETS.len() - 1)];
    let ab = format!("{}k", e.audio_kbps.clamp(64, 320));
    if fmt.audio_only() {
        a.extend(["-map".into(), "1:a".into()]);
    } else {
        a.extend(["-map".into(), "0:v".into()]);
        if wav.is_some() && !fmt.animated_image() {
            a.extend(["-map".into(), "1:a".into()]);
        }
    }
    match fmt {
        Fmt::Mp4 => {
            match hw {
                Some(enc) if e.hw => a.extend(["-c:v".into(), enc.into(), "-b:v".into(), format!("{}k", ((w * h) as f64 / 1e6 * (2500.0 + q * 90.0)) as u32)]),
                _ => a.extend(["-c:v".into(), "libx264".into(), "-crf".into(), format!("{:.0}", 51.0 - q * 0.42), "-preset".into(), preset.into()]),
            }
            a.extend(["-pix_fmt".into(), "yuv420p".into(), "-c:a".into(), "aac".into(), "-b:a".into(), ab, "-movflags".into(), "+faststart".into()]);
        }
        Fmt::Mp4Hevc => a.extend([
            "-c:v".into(), "libx265".into(), "-crf".into(), format!("{:.0}", 51.0 - q * 0.38), "-preset".into(), preset.into(), "-tag:v".into(), "hvc1".into(),
            "-pix_fmt".into(), "yuv420p".into(), "-c:a".into(), "aac".into(), "-b:a".into(), ab, "-movflags".into(), "+faststart".into(),
        ]),
        Fmt::Webm | Fmt::WebmAlpha => a.extend([
            "-c:v".into(), "libvpx-vp9".into(), "-crf".into(), format!("{:.0}", 63.0 - q * 0.5), "-b:v".into(), "0".into(), "-row-mt".into(), "1".into(),
            "-deadline".into(), if e.preset <= 1 { "realtime".into() } else { "good".into() }, "-cpu-used".into(), format!("{}", 4usize.saturating_sub(e.preset)),
            "-pix_fmt".into(), if fmt == Fmt::WebmAlpha { "yuva420p".into() } else { "yuv420p".into() }, "-c:a".into(), "libopus".into(), "-b:a".into(), ab,
        ]),
        Fmt::MovAlpha => a.extend(["-c:v".into(), "prores_ks".into(), "-profile:v".into(), "4".into(), "-pix_fmt".into(), "yuva444p10le".into(), "-c:a".into(), "pcm_s16le".into()]),
        Fmt::Gif => {
            let g = &e.gif;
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
            pu.push_str(&format!(":alpha_threshold={}", g.alpha_threshold.min(255)));
            // replace the plain -map 0:v with the palette graph
            a.truncate(a.len() - 2);
            a.extend([
                "-filter_complex".into(),
                format!("[0:v]split[g1][g2];[g1]palettegen=max_colors={}:stats_mode={stats}:reserve_transparent={}[pal];[g2][pal]{pu}[vo]", g.colors.clamp(2, 256), g.transparent as u8),
                "-map".into(),
                "[vo]".into(),
                "-loop".into(),
                g.loops.to_string(),
            ]);
        }
        Fmt::Webp => a.extend([
            "-c:v".into(), "libwebp_anim".into(), "-quality".into(), format!("{q:.0}"), "-loop".into(), e.gif.loops.max(0).to_string(),
            "-pix_fmt".into(), if e.gif.transparent { "yuva420p".into() } else { "yuv420p".into() },
        ]),
        Fmt::Apng => a.extend(["-plays".into(), e.gif.loops.max(0).to_string(), "-f".into(), "apng".into()]),
        Fmt::Mp3 => a.extend(["-c:a".into(), "libmp3lame".into(), "-b:a".into(), ab]),
        Fmt::M4a => a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), ab]),
        Fmt::Wav => a.extend(["-c:a".into(), "pcm_s16le".into()]),
    }
    if wav.is_some() && !fmt.animated_image() && !fmt.audio_only() {
        a.push("-shortest".into());
    }
    a.push(out.to_string_lossy().to_string());
    a
}

/// Render the project to `out` in the background. Progress / result go to `job`.
pub fn run(p: AdvProject, out: PathBuf, hw: Option<&'static str>, job: Arc<Mutex<Job>>, ctx: prism_shell::eframe::egui::Context) {
    std::thread::spawn(move || {
        {
            let mut j = job.lock().unwrap();
            *j = Job { running: true, label: "adv".into(), ..Default::default() };
        }
        let t0 = std::time::Instant::now();
        let r = export(p, &out, hw, &job, &ctx);
        // one line in the log (stderr) per export: result + time
        eprintln!("ADV EXPORT {} in {:.1}s: {:?}", out.display(), t0.elapsed().as_secs_f32(), r);
        let mut j = job.lock().unwrap();
        j.running = false;
        j.frac = 1.0;
        let cancelled = j.cancel;
        j.done = Some(match r {
            Ok(()) => Ok(out),
            Err(e) => {
                let _ = std::fs::remove_file(&out);
                Err(if cancelled { "cancel".into() } else { e })
            }
        });
        ctx.request_repaint();
    });
}

fn export(p: AdvProject, out: &Path, hw: Option<&'static str>, job: &Arc<Mutex<Job>>, ctx: &prism_shell::eframe::egui::Context) -> Result<(), String> {
    let dur = p.duration();
    if dur <= 0.0 {
        return Err(prism_shell::t!("ยังไม่มีคลิปในไทม์ไลน์").into());
    }
    let fmt = p.export.fmt;
    let (w, h) = out_size(&p);
    let fps = out_fps(&p);
    let cancel = AtomicBool::new(false);
    let set = |f: f32| {
        let mut j = job.lock().unwrap();
        j.frac = f.clamp(0.0, 0.999);
        if j.cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ctx.request_repaint();
    };
    let proj = Arc::new(p);
    // 1. audio mixdown (fast) — skipped for silent formats / silent projects
    let has_audio = proj.tracks.iter().any(|t| !t.mute && t.clips.iter().any(|c| c.has_audio() && !c.mute));
    let wav = if !fmt.animated_image() && has_audio {
        let wp = media::work_dir().join(format!("adv-mix-{}.wav", std::process::id()));
        let share = if fmt.audio_only() { 1.0 } else { 0.1 };
        audio::render_wav(proj.clone(), dur, &wp, &cancel, &|f| set(f * share))?;
        Some(wp)
    } else {
        None
    };
    if fmt.audio_only() {
        let wv = wav.ok_or(prism_shell::t!("โปรเจกต์นี้ไม่มีเสียง"))?;
        let st = cmd(ffmpeg()).args(["-hide_banner", "-y", "-v", "error", "-i"]).arg(&wv).args(audio_codec(&proj)).arg(out).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = std::fs::remove_file(&wv);
        return match st {
            Ok(s) if s.success() => Ok(()),
            _ => Err("encode failed".into()),
        };
    }
    // 2. video frames → encoder
    let args = encoder_args(&proj, w, h, fps, wav.as_deref(), out, hw);
    let mut enc = media::spawn(cmd(ffmpeg()).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped())).map_err(|e| e.to_string())?;
    let err_buf = Arc::new(Mutex::new(String::new()));
    let reader = enc.stderr.take().map(|mut se| {
        let eb = err_buf.clone();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            *eb.lock().unwrap() = s;
        })
    });
    let mut stdin = enc.stdin.take().ok_or("encoder")?;
    let mut r = Renderer::new(true);
    let n = (dur * fps).round().max(1.0) as u64;
    let base = if wav.is_some() { 0.1 } else { 0.0 };
    let mut res = Ok(());
    for i in 0..n {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) || job.lock().unwrap().cancel {
            res = Err("cancel".to_string());
            break;
        }
        let t = i as f64 / fps;
        let c = r.frame(&proj, t, w, h);
        let px = to_rgba8(&c, true);
        if stdin.write_all(&px).is_err() {
            res = Err("encode".to_string());
            break;
        }
        set(base + (1.0 - base) * (i + 1) as f32 / n as f32);
    }
    drop(stdin);
    drop(r);
    let st = enc.wait();
    if let Some(h) = reader {
        let _ = h.join();
    }
    if let Some(wv) = &wav {
        let _ = std::fs::remove_file(wv);
    }
    res?;
    match st {
        Ok(s) if s.success() => Ok(()),
        _ => {
            let e = err_buf.lock().unwrap().clone();
            let tail: Vec<&str> = e.lines().filter(|l| !l.trim().is_empty()).collect();
            let tail = tail.iter().rev().take(4).rev().cloned().collect::<Vec<_>>().join("\n");
            Err(match friendly_error(&e) {
                Some(f) => format!("{f}\n{tail}"),
                None => tail,
            })
        }
    }
}

fn audio_codec(p: &AdvProject) -> Vec<String> {
    let ab = format!("{}k", p.export.audio_kbps.clamp(64, 320));
    match p.export.fmt {
        Fmt::Mp3 => vec!["-c:a".into(), "libmp3lame".into(), "-b:a".into(), ab],
        Fmt::M4a => vec!["-c:a".into(), "aac".into(), "-b:a".into(), ab],
        _ => vec!["-c:a".into(), "pcm_s16le".into()],
    }
}
