//! Filter graphs: the same per-clip chain drives the live mpv preview (lavfi vf) and the FFmpeg export.
use crate::media::{self, cmd, ffmpeg};
use crate::project::*;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

/// escape a value for an ffmpeg filter option
fn esc_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/").replace(':', "\\:").replace('\'', "\\'");
    format!("'{s}'")
}
fn hex(c: [u8; 3]) -> String {
    format!("0x{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub struct Target {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub alpha: bool,
    pub pad: [u8; 3],
    pub fill: bool,
}

/// Colour-difference keyer — the method pro keyers use: a pixel is "screen" when its dominant channel
/// (green for a green screen) is higher than BOTH other channels, i.e. alpha follows G − max(R, B).
/// Neutral colours (black, grey, white), skin and yellow have G − max(R, B) ≤ 0 and stay solid; the
/// old `chromakey` measured UV distance only and keyed all of them out with a real (not pure) green.
/// max() is built from two colorchannelmixer passes joined by blend=lighten (all native, fast).
/// A grey/white/black key colour uses a luma key instead. Input/output pads are unlabeled; `salt` keeps
/// the inner labels unique inside a bigger graph.
pub fn key_filters(k: &Key, salt: &str) -> Vec<String> {
    let ch = k.color.map(|v| v as f32 / 255.0);
    let (r, g, b) = (ch[0], ch[1], ch[2]);
    let (dom, o1, o2) = if g >= r && g >= b {
        (1, 0, 2)
    } else if b >= r {
        (2, 0, 1)
    } else {
        (0, 1, 2)
    };
    let s_k = ch[dom] - ch[o1].max(ch[o2]);
    let tol = k.tol.clamp(0.0, 1.0);
    let soft = k.soft.clamp(0.0, 1.0);
    if s_k < 0.08 {
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        return vec!["format=yuva444p".into(), format!("lumakey=threshold={y:.3}:tolerance={:.3}:softness={:.3}", 0.02 + tol * 0.4, 0.01 + soft * 0.3)];
    }
    let full = s_k * (1.0 - tol * 0.9); // spill at/above this → fully transparent
    let sw = (s_k * soft).max(0.015); // width of the soft edge below it
    let kk = 1.0 / sw;
    // a = 0.5 + 0.5·other − 0.5·dominant  (never leaves 0..1, colorchannelmixer limits coefficients to ±2)
    let coef = |other: usize| {
        let mut c = [0.0f32; 3];
        c[other] = 0.5;
        c[dom] = -0.5;
        format!("colorchannelmixer=ar={}:ag={}:ab={}:aa=0.5", c[0], c[1], c[2])
    };
    // after blend: val = 255·(0.5 − 0.5·spill) → alpha = clip(k·(full − spill))
    let lut = format!("clip({kk:.4}*({:.4}+2*val),0,255)", 255.0 * (full - 1.0));
    let mut v = vec![
        format!("format=gbrap,split[ka{salt}][kb{salt}];[ka{salt}]{}[kp{salt}];[kb{salt}]{}[kq{salt}];[kp{salt}][kq{salt}]blend=all_mode=lighten", coef(o1), coef(o2)),
        "format=rgba".into(),
        format!("lutrgb=a='{lut}'"),
    ];
    if k.despill && dom != 0 && k.spill > 0.01 {
        v.push(format!("despill=type={}:mix={:.2}", if dom == 1 { "green" } else { "blue" }, k.spill.clamp(0.0, 1.0)));
    }
    // pin an alpha format: later filters (eq, hue…) would otherwise be free to negotiate one without alpha
    v.push("format=yuva444p".into());
    v
}

/// Preview-only switches for `clip_chain`.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Pv {
    /// crop tab: show the whole uncropped, unrotated frame
    pub skip_crop: bool,
    /// show the key as black (removed) / white (kept)
    pub matte: bool,
    /// eyedropper: show the original screen colour
    pub no_key: bool,
}

/// Geometry + colour + key + text chain for one clip. `t = None` → preview (no scaling / speed).
pub fn clip_chain(c: &Clip, t: Option<&Target>, skip_crop: bool) -> Vec<String> {
    clip_chain_pv(c, t, Pv { skip_crop, ..Default::default() })
}

pub fn clip_chain_pv(c: &Clip, t: Option<&Target>, pv: Pv) -> Vec<String> {
    let skip_crop = pv.skip_crop;
    let mut f: Vec<String> = vec![];
    let export = t.is_some();
    if export && c.reverse && !c.media.is_image {
        f.push("reverse".into());
    }
    if let (Some([x, y, w, h]), false) = (c.crop, skip_crop) {
        f.push(format!("crop={w}:{h}:{x}:{y}"));
    }
    if c.flip_h {
        f.push("hflip".into());
    }
    if c.flip_v {
        f.push("vflip".into());
    }
    if !skip_crop {
        match c.rotate {
            90 => f.push("transpose=1".into()),
            180 => f.push("hflip,vflip".into()),
            270 => f.push("transpose=2".into()),
            _ => {}
        }
    }
    let k = &c.color;
    // denoise drops the alpha channel, and a cleaner picture keys better → before the key
    let ai = c.key.mode == KeyMode::Ai && c.key.matte.is_some();
    if k.denoise > 0.05 {
        if ai {
            // the AI matte file carries alpha, which hqdn3d would drop
            let s = c.id;
            f.push(format!("split[dna{s}][dnb{s}];[dnb{s}]alphaextract[dnm{s}];[dna{s}]format=yuv444p,hqdn3d={:.2}[dnc{s}];[dnc{s}][dnm{s}]alphamerge", k.denoise));
        } else {
            f.push(format!("hqdn3d={:.2}", k.denoise));
        }
    }
    if ai && pv.matte {
        f.push("alphaextract".into());
        return f;
    }
    // key the ORIGINAL colours: grading first changed the screen colour and broke the key
    let keyed = c.key.mode == KeyMode::Chroma && !pv.no_key;
    if keyed {
        f.extend(key_filters(&c.key, &c.id.to_string()));
        if pv.matte {
            f.push("alphaextract".into());
            return f;
        }
    }
    if (k.bright, k.contrast, k.sat, k.gamma) != (0.0, 1.0, 1.0, 1.0) {
        f.push(format!("eq=brightness={:.3}:contrast={:.3}:saturation={:.3}:gamma={:.3}", k.bright, k.contrast, k.sat, k.gamma));
    }
    if k.hue.abs() > 0.01 {
        f.push(format!("hue=h={:.1}", k.hue));
    }
    if k.temp.abs() > 0.01 {
        let v = k.temp * 0.25;
        f.push(format!("colorbalance=rm={:.3}:bm={:.3}:rh={:.3}:bh={:.3}", v, -v, v * 0.6, -v * 0.6));
    }
    if k.gray {
        f.push("hue=s=0".into());
    }
    if k.sepia {
        f.push("colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131".into());
    }
    if k.invert {
        f.push("negate".into());
    }
    if k.blur > 0.05 {
        f.push(format!("gblur=sigma={:.2}", k.blur));
    }
    if k.sharpen > 0.05 {
        f.push(format!("unsharp=5:5:{:.2}:5:5:0", k.sharpen));
    }
    if k.vignette > 0.01 {
        let vg = format!("vignette=angle={:.3}", 0.15 + k.vignette * 1.1);
        if c.key.active() {
            // vignette drops alpha: darken the colour planes, then put the key's alpha back
            let s = c.id;
            f.push(format!("split[vga{s}][vgb{s}];[vgb{s}]alphaextract[vgm{s}];[vga{s}]format=yuv444p,{vg}[vgc{s}];[vgc{s}][vgm{s}]alphamerge"));
        } else {
            f.push(vg);
        }
    }
    if let Some(t) = t {
        if (c.speed - 1.0).abs() > 1e-3 {
            f.push(format!("setpts=(PTS-STARTPTS)/{:.4}", c.speed));
        } else {
            f.push("setpts=PTS-STARTPTS".into());
        }
        f.push(format!("fps={:.3}", t.fps));
        let keyed = c.key.active() || t.alpha;
        if keyed {
            f.push("format=yuva420p".into());
        }
        if t.fill {
            f.push(format!("scale={}:{}:force_original_aspect_ratio=increase:flags=bicubic,crop={}:{}", t.w, t.h, t.w, t.h));
        } else {
            let pc = if keyed { "black@0".to_string() } else { hex(t.pad) };
            f.push(format!("scale={}:{}:force_original_aspect_ratio=decrease:flags=bicubic,pad={}:{}:(ow-iw)/2:(oh-ih)/2:color={}", t.w, t.h, t.w, t.h, pc));
        }
        f.push("setsar=1".into());
    }
    // text overlays (sizes in pixels of the frame they are drawn on)
    let hh = t.map(|t| t.h).unwrap_or(c.out_size().1).max(2) as f32;
    for (i, o) in c.texts.iter().enumerate() {
        if o.text.trim().is_empty() {
            continue;
        }
        let tf = media::work_dir().join(format!("text-{}-{i}.txt", c.id));
        let _ = std::fs::write(&tf, &o.text);
        let mut s = format!(
            "drawtext=expansion=none:fontfile={}:textfile={}:fontsize={:.0}:fontcolor=0x{:02X}{:02X}{:02X}@{:.2}:x=(w-text_w)*{:.3}:y=(h-text_h)*{:.3}",
            esc_path(&media::font_file()),
            esc_path(&tf),
            (hh * o.size / 100.0).max(6.0),
            o.color[0],
            o.color[1],
            o.color[2],
            o.color[3] as f32 / 255.0,
            o.x,
            o.y
        );
        if o.outline {
            s.push_str(&format!(":borderw={:.0}:bordercolor=black@0.85", hh * 0.004 + 1.0));
        }
        if o.boxed {
            s.push_str(&format!(":box=1:boxcolor=black@0.45:boxborderw={:.0}", hh * 0.012 + 2.0));
        }
        let end = if o.end > 0.0 { o.end } else { 1e9 };
        if o.start > 0.0 || o.end > 0.0 {
            s.push_str(&format!(":enable='between(t,{:.3},{:.3})'", o.start, end));
        }
        f.push(s);
    }
    if export {
        let len = c.len();
        let alpha = t.map(|t| t.alpha).unwrap_or(false) || c.key.active();
        if c.fade_in > 0.0 {
            f.push(format!("fade=t=in:st=0:d={:.3}{}", c.fade_in, if alpha { ":alpha=1" } else { "" }));
        }
        if c.fade_out > 0.0 {
            f.push(format!("fade=t=out:st={:.3}:d={:.3}{}", (len - c.fade_out as f64).max(0.0), c.fade_out, if alpha { ":alpha=1" } else { "" }));
        }
    }
    f
}

/// mpv `vf` value for live preview of one clip.
/// The new background (blurred original / picture) is composited here too, so the preview shows what
/// the export will look like (1.0.x showed only a checkerboard for those).
pub fn preview_vf(c: &Clip, pv: Pv) -> String {
    let g = preview_graph(c, pv);
    // %len% quoting: the graph has [labels] and quotes that would end mpv's [ … ] quoting early
    if g.is_empty() { String::new() } else { format!("lavfi=%{}%{}", g.len(), g) }
}

pub fn preview_graph(c: &Clip, pv: Pv) -> String {
    let f = clip_chain_pv(c, None, pv).join(",");
    if pv.matte || pv.no_key || !c.key.active() {
        return f;
    }
    let s = c.id;
    match &c.key.bg {
        Bg::Blur => {
            let mut plain = c.clone();
            plain.key.mode = KeyMode::None;
            plain.texts.clear();
            let pf = clip_chain_pv(&plain, None, pv).join(",");
            let pf = if pf.is_empty() { "null".to_string() } else { pf };
            let ff = if f.is_empty() { "null".to_string() } else { f };
            format!("split[pk{s}][po{s}];[po{s}]{pf},boxblur=20:2[pb{s}];[pk{s}]{ff}[pf{s}];[pb{s}][pf{s}]overlay=format=auto")
        }
        Bg::Image(img) if img.exists() => {
            let (w, h) = if pv.skip_crop { (c.media.w.max(2), c.media.h.max(2)) } else { c.out_size() };
            // the picture is a single frame at pts 0; overlay repeats it (eof_action=repeat) for every video frame.
            // f → picture on top of it → f again on top = f over the picture
            let ff = if f.is_empty() { "null".to_string() } else { f };
            format!(
                "{ff},split[pf1{s}][pf2{s}];movie={},scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1[pbg{s}];[pf1{s}][pbg{s}]overlay=format=auto[px{s}];[px{s}][pf2{s}]overlay=format=auto",
                esc_path(img)
            )
        }
        _ => f,
    }
}

/// (file to read video from, in, out) — swaps in the AI matte when present.
pub fn source_for(c: &Clip) -> (PathBuf, f64, f64) {
    if c.key.mode == KeyMode::Ai {
        if let Some(m) = &c.key.matte {
            return (m.clone(), (c.inp - c.key.matte_in).max(0.0), (c.out - c.key.matte_in).max(0.0));
        }
    }
    (c.media.path.clone(), c.inp, c.out)
}

fn atempo(speed: f64) -> Vec<String> {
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
    v
}

/// Full ffmpeg argument list for exporting the project to `out`.
pub fn export_args(p: &Project, out: &Path, hw_enc: Option<&str>) -> Vec<String> {
    let e = &p.export;
    let fmt = e.fmt;
    let (w, h) = p.canvas();
    let fps = p.fps();
    let alpha_out = fmt.alpha() && (fmt != Fmt::Gif || e.gif.transparent);
    let tgt = Target { w, h, fps, alpha: alpha_out && p.clips.iter().any(|c| c.key.active()), pad: e.pad_color, fill: e.fill };
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-y".into(), "-nostdin".into(), "-progress".into(), "pipe:1".into(), "-nostats".into()];
    let mut g: Vec<String> = vec![];
    let mut idx = 0usize;
    let want_audio = !fmt.animated_image();
    let want_video = !fmt.audio_only();
    for (i, c) in p.clips.iter().enumerate() {
        let (src, inp, outp) = source_for(c);
        let srclen = (outp - inp).max(0.04);
        let len = c.len();
        if c.media.is_image {
            a.extend(["-loop".into(), "1".into(), "-framerate".into(), format!("{fps:.3}"), "-t".into(), format!("{srclen:.3}"), "-i".into(), src.to_string_lossy().to_string()]);
        } else {
            a.extend(["-ss".into(), format!("{inp:.3}"), "-t".into(), format!("{srclen:.3}"), "-i".into(), src.to_string_lossy().to_string()]);
        }
        let ii = idx;
        idx += 1;
        let mut bg_img = None;
        if let (true, Bg::Image(img)) = (c.key.active(), &c.key.bg) {
            a.extend(["-loop".into(), "1".into(), "-framerate".into(), format!("{fps:.3}"), "-t".into(), format!("{len:.3}"), "-i".into(), img.to_string_lossy().to_string()]);
            bg_img = Some(idx);
            idx += 1;
        }
        if want_video {
            if c.media.has_video {
                let chain = clip_chain(c, Some(&tgt), false).join(",");
                let needs_bg = c.key.active() && c.key.bg != Bg::Transparent;
                if needs_bg {
                    match &c.key.bg {
                        Bg::Color(col) => {
                            g.push(format!("[{ii}:v]{chain}[fg{i}]"));
                            g.push(format!("color=c={}:s={w}x{h}:r={fps:.3}:d={len:.3}[bg{i}]", hex(*col)));
                        }
                        Bg::Blur => {
                            let mut plain = c.clone();
                            plain.key.mode = KeyMode::None;
                            plain.texts.clear();
                            let mut t2 = Target { w, h, fps, alpha: false, pad: e.pad_color, fill: true };
                            t2.fill = true;
                            let pchain = clip_chain(&plain, Some(&t2), false).join(",");
                            let orig = if c.key.mode == KeyMode::Ai {
                                // blur the original footage, not the matte
                                a.extend(["-ss".into(), format!("{:.3}", c.inp), "-t".into(), format!("{:.3}", c.out - c.inp), "-i".into(), c.media.path.to_string_lossy().to_string()]);
                                idx += 1;
                                format!("[{}:v]", idx - 1)
                            } else {
                                g.push(format!("[{ii}:v]split[k{i}][o{i}]"));
                                format!("[o{i}]")
                            };
                            let src_fg = if c.key.mode == KeyMode::Ai { format!("[{ii}:v]") } else { format!("[k{i}]") };
                            g.push(format!("{src_fg}{chain}[fg{i}]"));
                            g.push(format!("{orig}{pchain},boxblur=20:2[bg{i}]"));
                        }
                        Bg::Image(_) => {
                            g.push(format!("[{ii}:v]{chain}[fg{i}]"));
                            g.push(format!("[{}:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1,fps={fps:.3}[bg{i}]", bg_img.unwrap_or(ii)));
                        }
                        Bg::Transparent => {}
                    }
                    g.push(format!("[bg{i}][fg{i}]overlay=0:0:shortest=1:format=auto,format={}[v{i}]", if tgt.alpha { "yuva420p" } else { "yuv420p" }));
                } else {
                    g.push(format!("[{ii}:v]{chain},format={}[v{i}]", if tgt.alpha { "yuva420p" } else { "yuv420p" }));
                }
            } else {
                g.push(format!("color=c={}:s={w}x{h}:r={fps:.3}:d={len:.3},format={}[v{i}]", hex(e.pad_color), if tgt.alpha { "yuva420p" } else { "yuv420p" }));
            }
        }
        if want_audio {
            if c.media.has_audio && !c.mute && !c.media.is_image {
                let mut af = vec!["asetpts=PTS-STARTPTS".to_string()];
                if c.reverse {
                    af.push("areverse".into());
                }
                if (c.volume - 1.0).abs() > 0.01 {
                    af.push(format!("volume={:.3}", c.volume));
                }
                af.extend(atempo(c.speed));
                if c.fade_in > 0.0 {
                    af.push(format!("afade=t=in:st=0:d={:.3}", c.fade_in));
                }
                if c.fade_out > 0.0 {
                    af.push(format!("afade=t=out:st={:.3}:d={:.3}", (len - c.fade_out as f64).max(0.0), c.fade_out));
                }
                af.push("aresample=48000".into());
                af.push("aformat=sample_fmts=fltp:channel_layouts=stereo".into());
                af.push(format!("apad=whole_dur={len:.3},atrim=0:{len:.3}"));
                // AI matte files carry the original audio; plain sources read it directly
                g.push(format!("[{ii}:a]{}[a{i}]", af.join(",")));
            } else {
                g.push(format!("anullsrc=r=48000:cl=stereo,atrim=0:{len:.3},aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}]"));
            }
        }
    }
    let n = p.clips.len();
    let mut ins = String::new();
    for i in 0..n {
        if want_video {
            ins.push_str(&format!("[v{i}]"));
        }
        if want_audio {
            ins.push_str(&format!("[a{i}]"));
        }
    }
    g.push(format!("{ins}concat=n={n}:v={}:a={}{}{}", want_video as u8, want_audio as u8, if want_video { "[vc]" } else { "" }, if want_audio { "[ac]" } else { "" }));
    let mut vlabel = "[vc]".to_string();
    if fmt.animated_image() {
        let go = &e.gif;
        let mut post = vec![];
        if (go.speed - 1.0).abs() > 1e-3 {
            post.push(format!("setpts=PTS/{:.4}", go.speed));
        }
        match go.mode {
            PlayMode::Normal => {}
            PlayMode::Reverse => post.push("reverse".into()),
            PlayMode::Boomerang => {}
        }
        let pre = if post.is_empty() { String::new() } else { post.join(",") + "," };
        if go.mode == PlayMode::Boomerang {
            g.push(format!("[vc]{pre}split[bo1][bo2];[bo2]reverse[bo3];[bo1][bo3]concat=n=2:v=1:a=0[vb]"));
        } else {
            g.push(format!("[vc]{pre}null[vb]"));
        }
        vlabel = "[vb]".into();
        if fmt == Fmt::Gif {
            let stats = match go.stats {
                Stats::Full => "full",
                Stats::Diff => "diff",
                Stats::Single => "single",
            };
            let mut pu = format!("paletteuse=dither={}:diff_mode=rectangle", go.dither.id());
            if go.dither == Dither::Bayer {
                pu.push_str(&format!(":bayer_scale={}", go.bayer.min(5)));
            }
            if go.stats == Stats::Single {
                pu.push_str(":new=1");
            }
            pu.push_str(&format!(":alpha_threshold={}", go.alpha_threshold.min(255)));
            g.push(format!(
                "[vb]fps={fps:.3},scale={w}:{h}:flags={},split[g1][g2];[g1]palettegen=max_colors={}:stats_mode={stats}:reserve_transparent={}[pal];[g2][pal]{pu}[vo]",
                if go.lanczos { "lanczos" } else { "bicubic" },
                go.colors.clamp(2, 256),
                go.transparent as u8
            ));
            vlabel = "[vo]".into();
        }
    }
    a.push("-filter_complex".into());
    a.push(g.join(";"));
    if want_video {
        a.extend(["-map".into(), vlabel]);
    }
    if want_audio {
        a.extend(["-map".into(), "[ac]".into()]);
    }
    let q = e.quality.min(100) as f64;
    let preset = PRESETS[e.preset.min(PRESETS.len() - 1)];
    let ab = format!("{}k", e.audio_kbps.clamp(64, 320));
    match fmt {
        Fmt::Mp4 => {
            match hw_enc {
                Some(enc) if e.hw => {
                    a.extend(["-c:v".into(), enc.into(), "-b:v".into(), format!("{}k", bitrate_for(w, h, q))]);
                }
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
            let l = match e.gif.loops {
                0 => 0,
                -1 => -1,
                n => n,
            };
            a.extend(["-loop".into(), l.to_string()]);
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
    a.push(out.to_string_lossy().to_string());
    a
}

fn bitrate_for(w: u32, h: u32, q: f64) -> u32 {
    let px = (w * h) as f64;
    ((px / 1e6) * (2500.0 + q * 90.0)) as u32
}

#[derive(Clone, Default)]
pub struct Job {
    pub running: bool,
    pub frac: f32,
    pub done: Option<Result<PathBuf, String>>,
    pub cancel: bool,
    pub label: String,
}

/// Run ffmpeg with `-progress pipe:1`; `total` = expected output seconds.
pub fn run(args: Vec<String>, out: PathBuf, total: f64, job: Arc<Mutex<Job>>, ctx: prism_shell::eframe::egui::Context) {
    std::thread::spawn(move || {
        {
            let mut j = job.lock().unwrap();
            j.running = true;
            j.frac = 0.0;
            j.done = None;
            j.cancel = false;
        }
        let child = media::spawn(cmd(ffmpeg()).args(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null()));
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let mut j = job.lock().unwrap();
                j.running = false;
                j.done = Some(Err(if e.kind() == std::io::ErrorKind::NotFound {
                    prism_shell::t!("ไม่พบ ffmpeg.exe ในโฟลเดอร์ runtime — ลองติดตั้งโปรแกรมใหม่").to_string()
                } else {
                    e.to_string()
                }));
                ctx.request_repaint();
                return;
            }
        };
        let err_buf = Arc::new(Mutex::new(String::new()));
        let mut err_reader = None;
        if let Some(mut se) = child.stderr.take() {
            let eb = err_buf.clone();
            err_reader = Some(std::thread::spawn(move || {
                let mut s = String::new();
                let _ = se.read_to_string(&mut s);
                *eb.lock().unwrap() = s;
            }));
        }
        if let Some(so) = child.stdout.take() {
            for line in BufReader::new(so).lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")) {
                    if let Ok(us) = v.trim().parse::<f64>() {
                        let mut j = job.lock().unwrap();
                        j.frac = ((us / 1e6) / total.max(0.01)).clamp(0.0, 1.0) as f32;
                        if j.cancel {
                            let _ = child.kill();
                        }
                    }
                    ctx.request_repaint();
                }
                if job.lock().unwrap().cancel {
                    let _ = child.kill();
                }
            }
        }
        let st = child.wait();
        let cancelled = job.lock().unwrap().cancel;
        let ok = st.map(|s| s.success()).unwrap_or(false);
        // the error text comes from the stderr reader: wait for it, or a failed export shows an empty reason
        if let Some(h) = err_reader {
            let _ = h.join();
        }
        let mut j = job.lock().unwrap();
        j.running = false;
        j.frac = 1.0;
        j.done = Some(if ok {
            Ok(out)
        } else if cancelled {
            let _ = std::fs::remove_file(&out);
            Err("cancel".into())
        } else {
            // a failed export leaves a broken, half-written file — don't leave it for the user to find
            let _ = std::fs::remove_file(&out);
            let e = err_buf.lock().unwrap().clone();
            let tail: Vec<&str> = e.lines().filter(|l| !l.trim().is_empty()).collect();
            let tail = tail.iter().rev().take(4).rev().cloned().collect::<Vec<_>>().join("\n");
            Err(match friendly_error(&e) {
                Some(f) => format!("{f}\n{tail}"),
                None => tail,
            })
        });
        ctx.request_repaint();
    });
}

/// A plain-language first line for the ffmpeg failures people actually hit.
pub fn friendly_error(stderr: &str) -> Option<&'static str> {
    let e = stderr.to_ascii_lowercase();
    if e.contains("no space left") || e.contains("disk full") {
        Some(prism_shell::t!("พื้นที่ดิสก์เต็ม — ลบไฟล์ที่ไม่ใช้ หรือเลือกบันทึกไปไดรฟ์อื่น"))
    } else if e.contains("permission denied") || e.contains("access is denied") {
        Some(prism_shell::t!("บันทึกที่โฟลเดอร์นี้ไม่ได้ (ไม่มีสิทธิ์เขียน หรือไฟล์เปิดค้างอยู่ในโปรแกรมอื่น) — ลองเลือกโฟลเดอร์อื่น"))
    } else {
        None
    }
}

/// Detect a working hardware H.264 encoder (NVENC / AMF / QSV).
pub fn detect_hw() -> Option<&'static str> {
    for enc in ["h264_nvenc", "h264_amf", "h264_qsv"] {
        let ok = cmd(ffmpeg())
            .args(["-hide_banner", "-v", "error", "-f", "lavfi", "-i", "color=s=256x256:d=0.2", "-c:v", enc, "-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(enc);
        }
    }
    None
}
