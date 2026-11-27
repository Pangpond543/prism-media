# Prism Media — features (behaviour to keep)

## Prism Player (`player/src/main.rs`)
- Plays every common video/audio format via libmpv, GPU decoding.
- Folder playlist, resume position, A–B loop, speed, frame step, picture/sound adjust, audio & subtitle tracks, screenshots, full screen.
- End of clip: **stops** on the last frame by default (Play turns into "play again"). Loop this clip: button left of Stop / Ctrl+R / playlist-tab checkbox (not remembered between runs). "When a clip ends, play the next file" checkbox in the playlist tab (remembered).
- Full screen: the picture sits at its own aspect over its own light — blurred, bent outward with prism dispersion and a soft edge halo (GPU shader `shell/src/refract.rs`); the control bar is liquid glass refracting the video, same look as Prism Rec's floating bar. Static, no animation.
- Side panel (Tab) with tabs; "ข้อมูลไฟล์" tab has **register & set as default** (then the user picks Prism Player in Windows *Default apps*).
- "แก้ไขคลิป / Edit clip" (bottom right) → opens Prism Studio at the current time.
- **End-of-clip card** (clip stopped at its end, not looping, no A–B): เล่นอีกครั้ง · ไฟล์ถัดไป (only when there is one; name shown) · แก้ไขใน Prism Studio (opens at 0 s). × hides it until the next clip end. Window and full screen.
- **Can't-open panel**: a file mpv cannot open (damaged, 0 bytes, unsupported) shows its name + "ไฟล์ถัดไป" / "เปิดไฟล์อื่น" in the video area until another file plays.

## Prism Studio (`studio/src/`)
- Library + live preview (mpv with lavfi filter chain) + timeline: split, trim handles, reorder by drag, undo/redo, speed, reverse, volume, fades.
- Inspector tabs: ตัด/ความเร็ว · ครอป/หมุน · สี/เอฟเฟกต์ · ลบพื้นหลัง · ข้อความ · ส่งออก.
- Green-screen key with eyedropper; AI background removal (Robust Video Matting, DirectML GPU or CPU) → FFV1+alpha MKV, audio kept.
- Text overlays.
- Export: MP4 (H.264/H.265), WebM, WebM alpha, MOV ProRes alpha, GIF, WebP, APNG, MP3, M4A, WAV.
- **GIF studio** mode (switch sits right after the brand in the title bar): frame-by-frame delete/keep/duplicate/reverse, per-frame delay, boomerang, captions, palette/dither/colour count/loop.

## Shell (`shell/`)
Prism glass theme, TH/EN, appearance menu on the moon/sun button (Light/Dark + Glass/Classic; Classic = flat, still, no refraction), title bar, About + GitHub updater, shortcut sheet (F1), shared settings for both apps. No animations.

## Safety behaviour (added 2026-11-20 — keep)
- Studio: every ffmpeg child runs in a kill-on-close job object (`media::spawn`) — closing/crashing Studio stops exports.
- Export never overwrites an input file; failed/cancelled export removes its partial file; project save is atomic; opening a project warns about missing source files.
- AI background removal falls back to CPU if the GPU run fails mid-way.
- Both apps log panics to `%APPDATA%\Prism Media\crash.log`.
- Studio errors are plain language (`render::friendly_error`: disk full, no write permission; probe: damaged/unsupported, missing ffmpeg/ffprobe). About: GitHub rate limit (403/429) and not-found/private repo have their own messages.
