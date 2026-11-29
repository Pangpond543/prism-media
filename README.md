# Prism Media — Prism Player + Prism Studio

Two native Rust programs in the Prism suite (egui on OpenGL, no web view).

| Program | What it does |
|---|---|
| **Prism Player** (`app/prism-player.exe`) | Media player on libmpv: plays every common video/audio format, GPU decoding, playlist of the folder, resume position, A–B loop, speed, frame step, picture/sound adjust, audio/subtitle tracks, screenshots, full screen. The **แก้ไขคลิป / Edit clip** button (bottom right) opens the clip in Prism Studio at the current time. |
| **Prism Studio** (`app/prism-studio.exe`) | Editor: library + live preview + timeline (split, trim handles, reorder, undo/redo, speed, reverse, volume, fades), crop/rotate/flip, colour & effects, green-screen key with eyedropper, AI background removal (Robust Video Matting, DirectML GPU or CPU), text overlays, export to MP4/H.265/WebM/WebM alpha/MOV ProRes alpha/GIF/WebP/APNG/MP3/M4A/WAV. **GIF studio** mode: frame-by-frame editing (delete, keep, duplicate, reverse, per-frame delay, boomerang), captions, palette/dither/colour-count/loop options. |

## ดาวน์โหลด / Download

จากหน้า [Releases](https://github.com/Pangpond543/prism-media/releases) เลือกอย่างใดอย่างหนึ่ง / pick one:

| ไฟล์ / File | ใช้เมื่อ / When |
|---|---|
| `Prism-Media-<ver>-Setup.exe` | ติดตั้งลงเครื่อง มีไอคอนบนเดสก์ท็อปและ Start menu (แนะนำ) / installs both apps with shortcuts (recommended) |
| `Prism-Media-<ver>-win-Portable.zip` | แตกไฟล์แล้วเปิดใช้ได้เลย ไม่ต้องติดตั้ง / unzip and run, no install |

Windows อาจเตือน "ไม่ทราบผู้เผยแพร่" (โปรแกรมยังไม่ได้เซ็นชื่อ) → **ข้อมูลเพิ่มเติม → เรียกใช้อยู่ดี** · SmartScreen: **More info → Run anyway**.

## Run

- Double-click the **Prism Player** / **Prism Studio** shortcuts on the desktop, or `app\prism-player.exe` / `app\prism-studio.exe`. No console window.
- To open videos with Prism Player by double-click: Player → side panel (Tab) → **ข้อมูลไฟล์** → **ลงทะเบียนและเลือกเป็นค่าเริ่มต้น**, then pick Prism Player in Windows *Default apps*.

## Runtime (`app\runtime\`, shipped next to the exes)

`libmpv-2.dll` (shinchiro mpv build), `ffmpeg.exe` + `ffprobe.exe` (BtbN GPL build), `onnxruntime.dll` (Microsoft.ML.OnnxRuntime.DirectML 1.24.4), `models\rvm_mobilenetv3_fp32.onnx` (PeterL1n/RobustVideoMatting).

## Build

```bash
bash tools/build.sh
```

GNU Rust toolchain + WinLibs MinGW; output goes to `%USERPROFILE%\PrismMediaBuild\target` and the exes are copied into `app\`.

## Updates

Put `owner/name` in `app\prism.config.json`. A GitHub release needs a Windows zip asset containing `prism.app.json`, both exes and `runtime\`.
