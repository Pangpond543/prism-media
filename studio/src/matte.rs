//! AI background removal: Robust Video Matting (ONNX, DirectML GPU when available, CPU otherwise).
//! Frames stream ffmpeg → RVM → ffmpeg (FFV1 + alpha in MKV, original audio kept).
use crate::media::{cmd, ffmpeg, spawn, work_dir};
use crate::project::Clip;
use crate::render::Job;
use ort::session::Session;
use ort::value::Tensor;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};

static INIT: OnceLock<Result<bool, String>> = OnceLock::new();

fn init() -> Result<(), String> {
    INIT.get_or_init(|| {
        let dll = prism_shell::settings::runtime("onnxruntime.dll").ok_or("onnxruntime.dll not found")?;
        ort::init_from(dll.to_string_lossy().to_string()).with_name("prism-studio").commit().map_err(|e| e.to_string())
    })
    .clone()
    .map(|_| ())
}

fn session(cpu_only: bool) -> Result<(Session, bool), String> {
    init()?;
    let model = prism_shell::settings::runtime("models/rvm_mobilenetv3_fp32.onnx").ok_or("RVM model not found")?;
    // try GPU (DirectML) first, fall back to CPU
    if !cpu_only {
        let gpu = Session::builder()
            .and_then(|b| b.with_execution_providers([ort::execution_providers::DirectMLExecutionProvider::default().build().error_on_failure()]))
            .and_then(|b| b.commit_from_file(&model));
        if let Ok(s) = gpu {
            return Ok((s, true));
        }
    }
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let s = Session::builder()
        .and_then(|b| b.with_intra_threads(threads))
        .and_then(|b| b.commit_from_file(&model))
        .map_err(|e| e.to_string())?;
    Ok((s, false))
}

/// Process clip range [inp, out] → matte file. Returns path via job.done.
pub fn process(c: &Clip, job: Arc<Mutex<Job>>, gpu_flag: Arc<Mutex<Option<bool>>>, ctx: prism_shell::eframe::egui::Context) {
    let c = c.clone();
    std::thread::spawn(move || {
        {
            let mut j = job.lock().unwrap();
            *j = Job { running: true, label: "matte".into(), ..Default::default() };
        }
        let mut r = run(&c, &job, &gpu_flag, &ctx, false);
        // DirectML can load fine and still fail mid-run (driver / video memory) → redo it on the CPU
        if matches!(&r, Err(e) if e != "cancel") && *gpu_flag.lock().unwrap() == Some(true) {
            job.lock().unwrap().frac = 0.0;
            r = run(&c, &job, &gpu_flag, &ctx, true);
        }
        let mut j = job.lock().unwrap();
        j.running = false;
        j.done = Some(r);
        ctx.request_repaint();
    });
}

fn run(c: &Clip, job: &Arc<Mutex<Job>>, gpu_flag: &Arc<Mutex<Option<bool>>>, ctx: &prism_shell::eframe::egui::Context, cpu_only: bool) -> Result<PathBuf, String> {
    let (mut sess, gpu) = session(cpu_only)?;
    *gpu_flag.lock().unwrap() = Some(gpu);
    let m = &c.media;
    let long = m.w.max(m.h).max(2) as f32;
    let s = (1280.0 / long).min(1.0);
    let w = ((m.w as f32 * s) as u32).max(2) & !1;
    let h = ((m.h as f32 * s) as u32).max(2) & !1;
    let fps = if m.fps > 0.0 && m.fps < 121.0 { m.fps } else { 30.0 };
    let len = (c.out - c.inp).max(0.04);
    let total = (len * fps).ceil().max(1.0);
    let out = work_dir().join(format!("matte-{}-{}.mkv", c.id, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)));
    let src = m.path.to_string_lossy().to_string();
    let mut dec = spawn(
        cmd(ffmpeg())
            .args(["-v", "error", "-nostdin", "-ss", &format!("{:.3}", c.inp), "-t", &format!("{len:.3}"), "-i", &src])
            .args(["-vf", &format!("fps={fps:.3},scale={w}:{h}:flags=bicubic"), "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .map_err(|e| e.to_string())?;
    let mut enc = match spawn(
        cmd(ffmpeg())
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &format!("{fps:.3}"), "-i", "pipe:0"])
            .args(["-ss", &format!("{:.3}", c.inp), "-t", &format!("{len:.3}"), "-i", &src])
            .args(["-map", "0:v", "-map", "1:a?", "-c:v", "ffv1", "-level", "3", "-pix_fmt", "yuva420p", "-c:a", "aac", "-b:a", "192k", "-shortest"])
            .arg(&out)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    ) {
        Ok(e) => e,
        Err(e) => {
            let _ = dec.kill();
            let _ = dec.wait();
            return Err(e.to_string());
        }
    };
    let r = pump(&mut sess, &mut dec, &mut enc, (w, h), ratio_total(w, h, total), job, ctx);
    // never leave a helper running or a half-written matte behind
    let _ = dec.kill();
    let _ = dec.wait();
    match r {
        Ok(()) => {
            let st = enc.wait().map_err(|e| e.to_string())?;
            if st.success() {
                Ok(out)
            } else {
                let _ = std::fs::remove_file(&out);
                Err("encode failed".into())
            }
        }
        Err(e) => {
            let _ = enc.kill();
            let _ = enc.wait();
            let _ = std::fs::remove_file(&out);
            Err(e)
        }
    }
}

fn ratio_total(w: u32, h: u32, total: f64) -> (f32, f64) {
    ((512.0 / w.max(h) as f32).clamp(0.125, 1.0), total)
}

/// Stream frames decoder → RVM → encoder. Ok(()) = all frames written and the encoder's input closed.
fn pump(
    sess: &mut Session,
    dec: &mut std::process::Child,
    enc: &mut std::process::Child,
    (w, h): (u32, u32),
    (ratio, total): (f32, f64),
    job: &Arc<Mutex<Job>>,
    ctx: &prism_shell::eframe::egui::Context,
) -> Result<(), String> {
    let mut rd = dec.stdout.take().ok_or("decoder")?;
    let mut wr = enc.stdin.take().ok_or("encoder")?;
    let (wu, hu) = (w as usize, h as usize);
    let n = wu * hu;
    let mut rgb = vec![0u8; n * 3];
    let mut planar = vec![0f32; n * 3];
    let mut rgba = vec![0u8; n * 4];
    let mut rec: Vec<(Vec<i64>, Vec<f32>)> = (0..4).map(|_| (vec![1, 1, 1, 1], vec![0f32])).collect();
    let mut done = 0f64;
    while rd.read_exact(&mut rgb).is_ok() {
        if job.lock().unwrap().cancel {
            return Err("cancel".into());
        }
        for i in 0..n {
            planar[i] = rgb[i * 3] as f32 / 255.0;
            planar[n + i] = rgb[i * 3 + 1] as f32 / 255.0;
            planar[2 * n + i] = rgb[i * 3 + 2] as f32 / 255.0;
        }
        let src_t = Tensor::from_array((vec![1i64, 3, h as i64, w as i64], planar.clone())).map_err(|e| e.to_string())?;
        let mk = |r: &(Vec<i64>, Vec<f32>)| Tensor::from_array((r.0.clone(), r.1.clone()));
        let inputs = ort::inputs![
            "src" => src_t,
            "r1i" => mk(&rec[0]).map_err(|e| e.to_string())?,
            "r2i" => mk(&rec[1]).map_err(|e| e.to_string())?,
            "r3i" => mk(&rec[2]).map_err(|e| e.to_string())?,
            "r4i" => mk(&rec[3]).map_err(|e| e.to_string())?,
            "downsample_ratio" => Tensor::from_array((vec![1i64], vec![ratio])).map_err(|e| e.to_string())?,
        ];
        let outs = sess.run(inputs).map_err(|e| e.to_string())?;
        let (_, pha) = outs["pha"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        for i in 0..n {
            rgba[i * 4] = rgb[i * 3];
            rgba[i * 4 + 1] = rgb[i * 3 + 1];
            rgba[i * 4 + 2] = rgb[i * 3 + 2];
            rgba[i * 4 + 3] = (pha.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0) as u8;
        }
        for (k, name) in ["r1o", "r2o", "r3o", "r4o"].iter().enumerate() {
            let (shape, data) = outs[*name].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
            rec[k] = (shape.iter().copied().collect(), data.to_vec());
        }
        drop(outs);
        if wr.write_all(&rgba).is_err() {
            // encoder gone (disk full, bad output…) — stop instead of waiting on the decoder forever
            return Err("encode failed".into());
        }
        done += 1.0;
        job.lock().unwrap().frac = (done / total).min(0.99) as f32;
        if (done as u64) % 4 == 0 {
            ctx.request_repaint();
        }
    }
    drop(wr);
    if done < 1.0 {
        return Err("encode failed".into());
    }
    Ok(())
}
