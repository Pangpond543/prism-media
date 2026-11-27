# Prism Media (Prism Player + Prism Studio) — notes for Claude

Two native Rust programs (egui 0.37 on OpenGL/glow, no web view). The user chose native over Tauri for lightness and wants **no animations**.
- **Prism Player** — libmpv media player; "แก้ไขคลิป / Edit clip" opens the clip in Studio at the current time.
- **Prism Studio** — video editor + GIF studio, FFmpeg export, AI background removal (RVM ONNX, DirectML or CPU).

Read first: `../CLAUDE.md` (suite rules) and `../docs/LESSONS.md`.
More detail: `docs/features.md`, `docs/architecture.md`, `docs/pitfalls.md`, `docs/changelog.md`.

## What the user opens
Desktop `Prism Player.lnk` / `Prism Studio.lnk` → `prism-media\app\prism-player.exe` / `prism-studio.exe`, with `app\runtime\` (libmpv-2.dll, ffmpeg.exe, ffprobe.exe, onnxruntime.dll, models\rvm_mobilenetv3_fp32.onnx) beside them.

## Build
`bash tools/build.sh` — sets WinLibs + cargo PATH (falls back to `~/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin` when `~/.cargo/bin` proxies are missing), target `%USERPROFILE%\PrismMediaBuild\target`, then copies both exes into `app\`. Close both apps first or the copy fails. Check `ls -l app/*.exe` timestamps afterwards.

## Test hooks (env)
Shared: `PRISM_LANG`, `PRISM_THEME` (pin look, skip disk sync), `PRISM_INFO` (About), `PRISM_KEYS` (shortcut sheet), `PRISM_MPV_LOG=<file>`, `PRISM_RUNTIME=<dir>`.
Player: `PRISM_SIDE=<tab>`. Studio: `PRISM_TEST_EDIT`, `PRISM_BG_T`, `PRISM_TEST_AI`, `PRISM_TAB`, `PRISM_AUTOEXPORT=<file>`, `PRISM_GIF_EXPORT=<file>`.
Screenshots: launch, `GetWindowRect`, `CopyFromScreen`. Real mouse/key tests: PowerShell `SetCursorPos` + `mouse_event`/`keybd_event` (don't name a function `R` — it's the `r` history alias).

## Rules specific to this app
- Every new `t!("…")` (Thai) needs an English entry in `shell/src/lang_en_app.rs` (shell strings: `shell/src/lang_en.rs`).
- New keyboard shortcuts go in `shell/src/keys.rs` (F1 / title-bar keyboard icon) + EN strings.
- Shared look/behaviour lives in the `shell` crate — change it there, not per app.
- Settings are in `%APPDATA%\Prism Media\` (`shared.json` = language + theme for both apps) → from my shell that is the virtual copy, not the user's.
- Updates: set `owner/name` in `app/prism.config.json` (empty now); a release needs a Windows zip with `prism.app.json`, both exes and `runtime\`.
