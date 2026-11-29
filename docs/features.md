# Prism Media — features (behaviour to keep)

## Prism Player (`player/src/main.rs`)
- Plays every common video/audio format via libmpv, GPU decoding.
- Folder playlist, resume position, A–B loop, speed, frame step, picture/sound adjust, audio & subtitle tracks, screenshots, full screen.
- End of clip: **stops** on the last frame by default (Play turns into "play again"). Loop this clip: button left of Stop / Ctrl+R / playlist-tab checkbox (not remembered between runs). "When a clip ends, play the next file" checkbox in the playlist tab (remembered).
- Full screen (F · Enter · double-click): the picture **fills the screen** edge to edge, black where its shape differs; the control bar is liquid glass bending the picture (shader `plain` mode). Top strip while the controls show: name, n/m, "ends at HH:MM", clock. Option *เต็มจอแบบ: มีกรอบแสง* = the old look (picture at its own aspect inside its refracted light, `refract.rs`). Classic: plain black bars, solid bar. Static, no animation.
- **Z** = fill the area cutting the edges (no black bars) ↔ whole picture (window and full screen).
- **Ctrl + wheel** on the picture = zoom where the mouse points; drag = pan; mini-map top-left + "NNN% ×" chip; Ctrl+0 = 100 %. Zoom resets when another file opens.
- **Ambient light** (normal window, Glass): the picture floats at its own shape with its colours spilling around it. Off: checkbox *แสงรอบวิดีโอ*.
- **Seek-bar preview**: hovering the seek bar shows a frame from that moment (nearest ready one meanwhile). Frames are made by ffmpeg in the background at below-normal priority; nothing is written to disk.
- **Start screen "ดูต่อ · เปิดล่าสุด"**: up to 8 recent files that still exist, picture + progress + "resume at / left"; click = open, right-click = forget.
- **Remembered per file**: audio + subtitle track, subtitle delay, speed. **Per folder (series)**: when you change tracks or speed, the next episodes in that folder follow (matched by language + title) and a toast says so. Audio delay stays global (it's usually the headphones).
- **Intro / credits** (playlist tab, per folder): set intro start/end and where credits start with "= ตอนนี้" buttons; a *ข้ามอินโทร* / *ตอนถัดไป* button appears bottom-right, or *ข้ามให้เองอัตโนมัติ*.
- **Sleep timer** (clock button on the control bar): click cycles off → end of this clip → 15 / 30 / 45 / 60 / 90 min, right-click = off; remaining time shows next to it; at the end playback pauses.
- **Mini player** (Ctrl+M / pip button): small always-on-top window in the corner of the current monitor (remembers where you left it); hover = play / ±10 s / seek bar + "back" button; drag = move; double-click / Esc = back to the window as it was.
- **Media keys + Windows media panel + taskbar buttons**: title, cover frame, play/pause, next/previous, seek from the Windows volume flyout; ⏮ ⏯ ⏭ under the taskbar preview.
- **Picture quality** (Picture/sound): ประหยัด (bilinear) / สมดุล (spline36 + linear/sigmoid scaling, default) / สูงสุด (ewa_lanczossharp + deband).
- **Sound**: EQ presets (ปกติ · เสียงพูดชัด · เบสหนัก · เพลง · ใส) + 5 sliders (±12 dB), night mode (compressor), even loudness — all remembered.
- Mouse side buttons = back / forward 10 s.
- Side panel (Tab) with tabs; "ข้อมูลไฟล์" tab has **register & set as default** (then the user picks Prism Player in Windows *Default apps*).
- "แก้ไขคลิป / Edit clip" (bottom right) → opens Prism Studio at the current time.
- **End-of-clip card** (clip stopped at its end, not looping, no A–B): เล่นอีกครั้ง · ไฟล์ถัดไป (only when there is one; name shown) · แก้ไขใน Prism Studio (opens at 0 s). × hides it until the next clip end. Window and full screen.
- **Can't-open panel**: a file mpv cannot open (damaged, 0 bytes, unsupported) shows its name + "ไฟล์ถัดไป" / "เปิดไฟล์อื่น" in the video area until another file plays.

## Prism Studio (`studio/src/`)
- Library + live preview (mpv with lavfi filter chain) + timeline: split, trim handles, reorder by drag, undo/redo, speed, reverse, volume, fades.
- Inspector tabs: ตัด/ความเร็ว · ครอป/หมุน · สี/เอฟเฟกต์ · ลบพื้นหลัง · ข้อความ · ส่งออก.
- Green-screen key = colour-difference keyer (`render::key_filters`: alpha from G − max(R,B); luma key for white/black/grey colours) on the ORIGINAL colours, before grading. Screen colour auto-detected when the mode is chosen ("หาสีฉากอัตโนมัติ" again any time); eyedropper reads the original frame under the cursor (not the keyed preview). Sliders: ความใกล้สี (tol), ขอบนุ่ม (soft), spill strength; "ดูมาสก์" shows the matte. Blur / picture backgrounds show live in the preview. AI background removal (Robust Video Matting, DirectML GPU or CPU) → FFV1+alpha MKV, audio kept.
- Mode switch in the title bar: ตัดต่อวิดีโอ · ขั้นสูง · สตูดิโอ GIF. Going to ขั้นสูง the first time brings the simple timeline along (clips, trims, speed, crop, colour, key).

## Prism Studio — ขั้นสูง / Advanced (`studio/src/adv/`)
- Own render engine (`engine.rs`): FFmpeg decoders per visible clip → Rust colour/effects/masks → CPU compositor (bilinear, premultiplied, blend modes). Preview (render thread, ½ or ¼ quality option) and export use the same code, so they match.
- Timeline: video tracks (top drawn on top) + audio tracks; click a track header = select it (new clips land there); "+ ภาพ / + เสียง" under the last track add layers (new video track on top); clips placed freely; drag to move (also to another track), trim edges (keys stay with the picture), snapping (N) to clips/playhead/markers, band select, Ctrl/Shift multi-select, split S (selected, or all under the playhead), Delete / Shift+Delete ripple, Ctrl+C/X/V/D, Alt+←→ nudge, markers M, ↑↓ edit points, track hide/mute/solo/lock/add/move/delete, fade grips at clip tops, waveforms + volume line on audio clips, Ctrl+wheel zoom, Shift+wheel tracks.
- **Auto keyframe** ("คีย์เฟรมรวม" on the timeline toolbar, Shift+K): while on, changing ANY value writes a key at the playhead (also values that were constant); viewer shows a red outline + "คีย์เฟรมอัตโนมัติ". The ◆ next to it keys position/size/rotation/opacity (Ctrl+K).
- Keyframes: every number has ◆ (grey = constant, outlined = animated, filled = key here; right-click = clear); changing an animated value adds a key at the playhead; ◀ ▶ jump; [ ] jump between keys; Ctrl+K keys position/size/rotation/opacity. Diamonds show on the selected clip and can be dragged in time.
- Curve editor (Tab / "กราฟคีย์เฟรม"): curves of the selected clip, drag keys (Shift = time only), bézier handles, easing chips (linear, ease in/out/in-out, overshoot, snap, hold), double-click adds a key, box select, Delete, Ctrl+wheel zoom.
- Inspector tabs: วิดีโอ (position/size/stretch/rotation/opacity, crop, flip, blend mode, fades, transition in, 18 animation presets) · สี (looks, Lift/Gamma/Gain wheels, exposure/contrast/highlights/shadows/sat/vibrance/temp/tint/hue, curves M/R/G/B, .cube LUT + strength) · เอฟเฟกต์ (keyframeable blur, glow, vignette, grain, pixelate, RGB split, posterize, camera shake; FFmpeg sharpen, denoise, stabilise, deflicker, gray/sepia/invert, edges, mirror) · มาสก์ (ellipse/rect, cut / blur / pixelate / grade inside / grade outside, invert, keyframeable centre/size/rotation/feather/amount; drag the centre in the preview) · ลบพื้นหลัง (same keyer + AI) · เสียง (volume/pan keys, fades, ducking, detach audio, track volume) · ความเร็ว (speed %, ramps — clip length follows, pitch follows during ramps; reverse via a background reversed copy; export waits for it) · ข้อความ (title clips: text, system fonts, size, colour, outline, shadow, box, alignment, line spacing) · ส่งออก (project size presets, FPS, background colour / transparent, format, size, quality, GPU encoder).
- Transitions (14): cross dissolve, dip to black/white, blur dissolve, wipes ×4, slides ×2, pushes ×2, zoom in, iris — centred on the cut of two touching clips; box on the timeline, drag to change length.
- Viewer fit button: at fit it shows real pixels 1:1, again = fit; the % next to it is the real-pixel size (click = fit).
- Viewer: drag the picture to move, corners to scale, top dot to rotate (snaps to centre / 15°; Shift = fine), click a picture to select its clip, Ctrl+wheel zoom, guides (safe areas + thirds), timecode.
- Audio playback through winmm waveOut (no extra dependency); its played-sample count is the playback clock.

## Prism Studio — สตูดิโอ GIF
- Join several files into one GIF: "ต่อท้าย" / "แทรกหลังเฟรมนี้" (pick several at once) or drop files (the first starts the GIF, the next join). Joined files fit inside the canvas (transparent bars) or fill it ("เต็มกรอบ"); pictures become one frame each ("ภาพนิ่ง" ms). Coloured tick under each frame = which file it came from; files listed on the left (remove a file's frames).
- **Cut a part of a video**: every video joined (ต่อท้าย / แทรก / drop) or layered opens a dialog with its first + last frame, a range bar (drag the ends or slide the part), exact start/length, 2 s · 3 s · 5 s · ทั้งหมด, and "ต่อเข้า GIF" vs "ซ้อนเป็นเลเยอร์". Several picked files are asked one after another (pictures/GIFs wait in line to keep the order). Joined files have "ตัดช่วงใหม่" (frames replaced in place); the main source has "ตัดช่วงแบบดูภาพ…".
- **Layers** (เลเยอร์ซ้อน): PNG, GIF, WebP or a video part on top of the frames, as many as you like — list shows the top layer first; hide, up/down, duplicate, delete; drag in the preview, size, opacity, start + end frame ("ใช้ช่วงเฟรมที่เลือก"), FPS, loop, fill frame. A layer's animation starts at its own first frame (same in preview and export); baked into the export (`gif::Baked`, `layer_frame`).
- Frames: drag a box over frames to select (Ctrl/Shift adds; live "เลือก N เฟรม · s" note), drag SELECTED frames to move them (floating picture + "ไปไว้หลังเฟรม N"), hover = bigger picture + time + source file; a press on the strip pauses playback. Drag to reorder (several at once), right-click menu, Ctrl+C / Ctrl+V / Ctrl+D, Ctrl+Z / Ctrl+Y, Home/End, reverse only the selected block.
- Ctrl + mouse wheel: over the frame strip = thumbnail size (strip grows up to half the window), over the preview = zoom at the cursor (drag to pan, double-click = fit); plain wheel scrolls the strip.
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
