//! Frame thumbnails made by the bundled ffmpeg on ONE low-priority worker thread: seek-bar preview,
//! "continue watching" cards, and the cover picture shown in the Windows media panel.
//! The UI thread only queues jobs and picks up finished pixels — it never waits for ffmpeg.
use prism_shell::eframe::egui;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Tag {
    /// seek-bar slot of the current file (dropped when the file changes)
    Seek(u32),
    /// home card, keyed by the file path
    Home(String),
    /// cover JPEG for the Windows media panel
    Cover,
}

pub struct Job {
    pub tag: Tag,
    pub path: PathBuf,
    pub t: f64,
    pub w: u32,
    /// write a JPEG here instead of returning pixels
    pub jpeg: Option<PathBuf>,
}

pub struct Done {
    pub tag: Tag,
    pub gen: u64,
    /// [w, h] and RGBA bytes; empty when ffmpeg gave no picture (audio file, damaged, past the end)
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub jpeg: Option<PathBuf>,
}

#[derive(Default)]
struct Q {
    prio: VecDeque<(u64, Job)>,
    bg: VecDeque<(u64, Job)>,
    done: Vec<Done>,
}

pub struct Thumbs {
    q: Arc<(Mutex<Q>, Condvar)>,
    gen: Arc<AtomicU64>,
}

impl Thumbs {
    pub fn new(ctx: egui::Context) -> Self {
        let q: Arc<(Mutex<Q>, Condvar)> = Default::default();
        let gen = Arc::new(AtomicU64::new(1));
        let (q2, g2) = (q.clone(), gen.clone());
        std::thread::Builder::new()
            .name("thumbs".into())
            .spawn(move || worker(q2, g2, ctx))
            .ok();
        Self { q, gen }
    }

    /// The current file changed: queued seek-bar jobs of the old file are dropped.
    pub fn new_file(&self) -> u64 {
        let g = self.gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (m, _) = &*self.q;
        if let Ok(mut q) = m.lock() {
            q.prio.retain(|(_, j)| !matches!(j.tag, Tag::Seek(_)));
            q.bg.retain(|(_, j)| !matches!(j.tag, Tag::Seek(_)));
            q.done.retain(|d| !matches!(d.tag, Tag::Seek(_)));
        }
        g
    }
    pub fn gen(&self) -> u64 {
        self.gen.load(Ordering::Relaxed)
    }

    /// `prio` jobs run before background ones; only the newest few are kept (the mouse moved on).
    pub fn push(&self, job: Job, prio: bool) {
        let g = self.gen();
        let (m, cv) = &*self.q;
        if let Ok(mut q) = m.lock() {
            if prio {
                q.prio.retain(|(_, j)| j.tag != job.tag);
                q.prio.push_front((g, job));
                q.prio.truncate(3);
            } else {
                q.bg.push_back((g, job));
            }
            cv.notify_one();
        }
    }

    pub fn take(&self) -> Vec<Done> {
        let (m, _) = &*self.q;
        m.lock().map(|mut q| std::mem::take(&mut q.done)).unwrap_or_default()
    }
}

fn worker(q: Arc<(Mutex<Q>, Condvar)>, gen: Arc<AtomicU64>, ctx: egui::Context) {
    let Some(ff) = prism_shell::settings::runtime("ffmpeg.exe") else { return };
    let (m, cv) = &*q;
    loop {
        let (g, job) = {
            let Ok(mut l) = m.lock() else { return };
            loop {
                if let Some(j) = l.prio.pop_front().or_else(|| l.bg.pop_front()) {
                    break j;
                }
                l = match cv.wait(l) {
                    Ok(l) => l,
                    Err(_) => return,
                };
            }
        };
        // a seek-bar job for a file that is no longer playing: skip it
        if matches!(job.tag, Tag::Seek(_)) && g != gen.load(Ordering::Relaxed) {
            continue;
        }
        let (size, rgba) = grab(&ff, &job.path, job.t, job.w, job.jpeg.as_deref()).unwrap_or(([0, 0], vec![]));
        if let Ok(mut l) = m.lock() {
            l.done.push(Done { tag: job.tag, gen: g, size, rgba, jpeg: job.jpeg });
        }
        ctx.request_repaint();
    }
}

/// One frame near `t` (nearest keyframe before it — fast), scaled to `w` px wide, square pixels.
fn grab(ff: &Path, path: &Path, t: f64, w: u32, jpeg: Option<&Path>) -> Option<([usize; 2], Vec<u8>)> {
    let mut c = Command::new(ff);
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-noaccurate_seek", "-ss", &format!("{:.2}", t.max(0.0)), "-i"]);
    c.arg(path);
    c.args(["-frames:v", "1", "-an", "-sn", "-dn", "-vf", &format!("scale=trunc(iw*sar/2)*2:ih,scale={w}:-2:flags=bilinear")]);
    match jpeg {
        Some(j) => {
            c.args(["-q:v", "4", "-y"]).arg(j);
        }
        None => {
            c.args(["-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"]);
        }
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000 | 0x0000_4000); // no console window · below-normal priority
    }
    let mut child = c.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(12) => {
                let _ = child.kill(); // slow network drive / stuck decoder: give up on this one
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(8)),
            Err(_) => break,
        }
    }
    let b = reader.join().unwrap_or_default();
    if let Some(j) = jpeg {
        return j.exists().then_some(([0, 0], vec![]));
    }
    let row = w as usize * 4;
    if row == 0 || b.len() < row {
        return None;
    }
    let h = b.len() / row;
    Some(([w as usize, h], b[..row * h].to_vec()))
}
