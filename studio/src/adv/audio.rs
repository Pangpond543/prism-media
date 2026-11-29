//! Audio for the advanced editor: a mixer that sums every audible clip (volume / pan keyframes, fades,
//! track volume, mute / solo, speed) and a tiny waveOut player (winmm, no extra dependency) whose
//! played-sample count is the playback clock.
use super::decode::{self, ADec, SR};
use super::model::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

struct Voice {
    dec: ADec,
    /// timeline time of the next sample this voice will produce
    next_t: f64,
    ramp: bool,
    /// ramp mode: source samples kept for interpolation + source time of src[0]
    src: Vec<[f32; 2]>,
    src_t: f64,
}

pub struct Mixer {
    pub proj: Arc<Mutex<Arc<AdvProject>>>,
    /// timeline time of the next output sample
    pub t: f64,
    voices: HashMap<u64, Voice>,
    pub strict: bool,
}

fn audio_file(c: &AClip) -> Option<(std::path::PathBuf, f64)> {
    let Src::Media(m) = &c.src else { return None };
    if c.reverse {
        if let Some(r) = &c.rev_file {
            if r.exists() && (c.rev_range.0 - c.inp).abs() < 1e-3 && (c.rev_range.1 - c.out).abs() < 1e-3 {
                return Some((r.clone(), 0.0));
            }
        }
    }
    Some((m.path.clone(), 0.0))
}

impl Mixer {
    pub fn new(proj: Arc<Mutex<Arc<AdvProject>>>, t: f64, strict: bool) -> Self {
        Self { proj, t, voices: HashMap::new(), strict }
    }

    /// Fill `out` (interleaved stereo f32) with the next samples of the timeline.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.iter_mut().for_each(|v| *v = 0.0);
        let n = out.len() / 2;
        let p = self.proj.lock().unwrap().clone();
        let t0 = self.t;
        let t1 = t0 + n as f64 / SR as f64;
        let solo = p.tracks.iter().any(|t| t.solo);
        let mut alive = vec![];
        for tr in &p.tracks {
            if tr.mute || (solo && !tr.solo) {
                continue;
            }
            let tv = tr.vol / 100.0;
            for c in &tr.clips {
                if !c.enabled || c.mute || !c.has_audio() {
                    continue;
                }
                let (cs, ce) = (c.start, c.end());
                // start decoders a little early so the first samples are ready
                let pre = if self.strict { 0.0 } else { 0.6 };
                if ce <= t0 || cs >= t1 + pre {
                    continue;
                }
                alive.push(c.id);
                if !self.voices.contains_key(&c.id) {
                    let local = (t0 - cs).max(0.0);
                    let Some((path, off)) = audio_file(c) else { continue };
                    let ramp = c.speed_animated();
                    let s0 = c.src_time(local) + off;
                    let af = if ramp { String::new() } else { decode::atempo(c.const_speed()) };
                    let Some(dec) = ADec::spawn(&path, s0, &af) else { continue };
                    self.voices.insert(c.id, Voice { dec, next_t: cs.max(t0), ramp, src: vec![], src_t: s0 });
                }
                if cs >= t1 {
                    continue; // pre-started, not playing yet
                }
                let v = self.voices.get_mut(&c.id).unwrap();
                // sample range of this buffer that the clip covers
                let i0 = (((cs - t0) * SR as f64).round().max(0.0) as usize).min(n);
                let i1 = (((ce - t0) * SR as f64).round().max(0.0) as usize).min(n);
                if i1 <= i0 {
                    continue;
                }
                let cnt = i1 - i0;
                let lt0 = t0 + i0 as f64 / SR as f64 - cs;
                let lt1 = lt0 + cnt as f64 / SR as f64;
                let samples = if !v.ramp {
                    v.dec.read(cnt, self.strict)
                } else {
                    // variable speed: resample by the time map (pitch follows speed, like tape)
                    let s_a = c.src_time(lt0);
                    let s_b = c.src_time(lt1);
                    let need_end = ((s_b - v.src_t) * SR as f64).ceil() as i64 + 2;
                    if need_end > v.src.len() as i64 {
                        let more = v.dec.read((need_end as usize).saturating_sub(v.src.len()), self.strict);
                        v.src.extend(more);
                    }
                    let mut o = Vec::with_capacity(cnt);
                    for k in 0..cnt {
                        let s = s_a + (s_b - s_a) * k as f64 / cnt as f64;
                        let x = ((s - v.src_t) * SR as f64).max(0.0);
                        let i = x.floor() as usize;
                        let f = (x - i as f64) as f32;
                        let a = v.src.get(i).copied().unwrap_or([0.0; 2]);
                        let b = v.src.get(i + 1).copied().unwrap_or(a);
                        o.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
                    }
                    // forget consumed source samples
                    let used = (((s_b - v.src_t) * SR as f64).floor().max(0.0) as usize).min(v.src.len());
                    v.src.drain(..used);
                    v.src_t += used as f64 / SR as f64;
                    o
                };
                v.next_t = t0 + i1 as f64 / SR as f64;
                // gain ramps linearly across the buffer (keyframes evaluated at both ends)
                let len = c.len();
                let gain_at = |lt: f64| {
                    let mut g = c.val("vol", lt.clamp(0.0, len)) / 100.0 * tv;
                    if c.fade_in > 0.0 && lt < c.fade_in as f64 {
                        g *= (lt / c.fade_in as f64).clamp(0.0, 1.0) as f32;
                    }
                    if c.fade_out > 0.0 && lt > len - c.fade_out as f64 {
                        g *= ((len - lt) / c.fade_out as f64).clamp(0.0, 1.0) as f32;
                    }
                    g
                };
                let (ga, gb) = (gain_at(lt0), gain_at(lt1));
                // balance: turning right fades the left side, and vice versa
                let pan = (c.val("pan", lt0) / 100.0).clamp(-1.0, 1.0);
                let (gl, gr) = if pan > 0.0 { (1.0 - pan, 1.0) } else { (1.0, 1.0 + pan) };
                for (k, s) in samples.iter().enumerate() {
                    let g = ga + (gb - ga) * k as f32 / cnt as f32;
                    let o = (i0 + k) * 2;
                    out[o] += s[0] * g * gl;
                    out[o + 1] += s[1] * g * gr;
                }
            }
        }
        self.voices.retain(|id, _| alive.contains(id));
        // soft clip instead of hard wrap-around distortion
        for v in out.iter_mut() {
            if v.abs() > 0.95 {
                *v = v.signum() * (0.95 + (v.abs() - 0.95).tanh() * 0.05);
            }
        }
        self.t = t1;
    }
}

// ------------------------------------------------------------------ waveOut
#[repr(C, packed)]
struct WaveFormatEx {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_sec: u32,
    align: u16,
    bits: u16,
    cb: u16,
}
#[repr(C)]
struct WaveHdr {
    data: *mut u8,
    len: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: *mut WaveHdr,
    reserved: usize,
}
#[repr(C, packed)]
struct MmTime {
    kind: u32,
    val: u32,
    pad: u32,
}
#[link(name = "winmm")]
extern "system" {
    fn waveOutOpen(h: *mut usize, dev: u32, fmt: *const WaveFormatEx, cb: usize, inst: usize, flags: u32) -> u32;
    fn waveOutPrepareHeader(h: usize, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutUnprepareHeader(h: usize, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutWrite(h: usize, hdr: *mut WaveHdr, size: u32) -> u32;
    fn waveOutReset(h: usize) -> u32;
    fn waveOutClose(h: usize) -> u32;
    fn waveOutGetPosition(h: usize, t: *mut MmTime, size: u32) -> u32;
}

/// Plays the mixer on the default device. `played()` = samples the speaker has played.
pub struct AudioOut {
    stop: Arc<AtomicBool>,
    played: Arc<AtomicU64>,
    ok: Arc<AtomicBool>,
    th: Option<std::thread::JoinHandle<()>>,
}

impl AudioOut {
    pub fn start(mut mixer: Mixer) -> AudioOut {
        let stop = Arc::new(AtomicBool::new(false));
        let played = Arc::new(AtomicU64::new(0));
        let ok = Arc::new(AtomicBool::new(true));
        let (s2, p2, o2) = (stop.clone(), played.clone(), ok.clone());
        let th = std::thread::Builder::new()
            .name("adv-audio".into())
            .spawn(move || unsafe {
                const FR: usize = 1024;
                const NB: usize = 6;
                let fmt = WaveFormatEx { tag: 3, channels: 2, rate: SR, bytes_per_sec: SR * 8, align: 8, bits: 32, cb: 0 };
                let mut h: usize = 0;
                if waveOutOpen(&mut h, 0xFFFF_FFFF, &fmt, 0, 0, 0) != 0 {
                    o2.store(false, Ordering::Relaxed);
                    return;
                }
                let mut bufs: Vec<Vec<f32>> = (0..NB).map(|_| vec![0f32; FR * 2]).collect();
                let mut hdrs: Vec<WaveHdr> = (0..NB)
                    .map(|i| WaveHdr { data: bufs[i].as_mut_ptr() as *mut u8, len: (FR * 8) as u32, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 })
                    .collect();
                let hs = std::mem::size_of::<WaveHdr>() as u32;
                let mut queued = [false; NB];
                while !s2.load(Ordering::Relaxed) {
                    for i in 0..NB {
                        let done = hdrs[i].flags & 1 != 0; // WHDR_DONE
                        if !queued[i] || done {
                            if queued[i] {
                                waveOutUnprepareHeader(h, &mut hdrs[i], hs);
                            }
                            mixer.fill(&mut bufs[i]);
                            hdrs[i].flags = 0;
                            waveOutPrepareHeader(h, &mut hdrs[i], hs);
                            waveOutWrite(h, &mut hdrs[i], hs);
                            queued[i] = true;
                        }
                    }
                    let mut mt = MmTime { kind: 2, val: 0, pad: 0 }; // TIME_SAMPLES
                    if waveOutGetPosition(h, &mut mt, 12) == 0 && mt.kind == 2 {
                        p2.store(mt.val as u64, Ordering::Relaxed);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(3));
                }
                waveOutReset(h);
                for (i, hd) in hdrs.iter_mut().enumerate() {
                    if queued[i] {
                        waveOutUnprepareHeader(h, hd, hs);
                    }
                }
                waveOutClose(h);
                drop(bufs);
            })
            .ok();
        AudioOut { stop, played, ok, th }
    }
    pub fn played(&self) -> u64 {
        self.played.load(Ordering::Relaxed)
    }
    /// no device (or it failed to open) → the caller uses the wall clock
    pub fn ok(&self) -> bool {
        self.ok.load(Ordering::Relaxed)
    }
}
impl Drop for AudioOut {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
    }
}

/// Mix the whole timeline [0, dur] into a 16-bit WAV file (export).
pub fn render_wav(p: Arc<AdvProject>, dur: f64, path: &std::path::Path, cancel: &AtomicBool, prog: &dyn Fn(f32)) -> Result<(), String> {
    use std::io::Write;
    let total = (dur * SR as f64).ceil() as u64;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?);
    let data_len = (total * 4) as u32;
    let mut hdr = vec![];
    hdr.extend(b"RIFF");
    hdr.extend((36 + data_len).to_le_bytes());
    hdr.extend(b"WAVEfmt ");
    hdr.extend(16u32.to_le_bytes());
    hdr.extend(1u16.to_le_bytes());
    hdr.extend(2u16.to_le_bytes());
    hdr.extend(SR.to_le_bytes());
    hdr.extend((SR * 4).to_le_bytes());
    hdr.extend(4u16.to_le_bytes());
    hdr.extend(16u16.to_le_bytes());
    hdr.extend(b"data");
    hdr.extend(data_len.to_le_bytes());
    f.write_all(&hdr).map_err(|e| e.to_string())?;
    let mut m = Mixer::new(Arc::new(Mutex::new(p)), 0.0, true);
    let mut done = 0u64;
    let mut buf = vec![0f32; 4096 * 2];
    while done < total {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancel".into());
        }
        let n = ((total - done) as usize).min(4096);
        m.fill(&mut buf[..n * 2]);
        let bytes: Vec<u8> = buf[..n * 2].iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        done += n as u64;
        prog(done as f32 / total.max(1) as f32);
    }
    f.flush().map_err(|e| e.to_string())
}
