# Prism Media (Prism Player + Prism Studio) — notes for Claude

Two native Rust programs (egui 0.37 on OpenGL/glow, no web view). The user chose native over Tauri for lightness and wants **no animations**.
- **Prism Player** — libmpv media player; "แก้ไขคลิป / Edit clip" opens the clip in Studio at the current time.
- **Prism Studio** — video editor + GIF studio, FFmpeg export, AI background removal (RVM ONNX, DirectML or CPU).

Read first: `../CLAUDE.md` (suite rules) and `../docs/LESSONS.md`.
More detail: `docs/features.md`, `docs/architecture.md`, `docs/pitfalls.md`, `docs/changelog.md`.

## What the user opens
Desktop `Prism Player.lnk` / `Prism Studio.lnk` → `prism-media\app\prism-player.exe` / `prism-studio.exe`, with `app\runtime\` (libmpv-2.dll, ffmpeg.exe, ffprobe.exe, onnxruntime.dll, models\rvm_mobilenetv3_fp32.onnx) beside them.

## Build
`bash tools/build.sh` — sets WinLibs + cargo PATH (falls back to `~/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin` when `~/.cargo/bin` proxies are missing), target `%USERPROFILE%\PrismMediaBuild\target`, then copies both exes into `app\`. Close both apps first or the copy fails. Check `ls -l app/*.exe` timestamps afterwards. Studio only (leaves the Player exe alone, e.g. while another session works on it): `bash tools/build-studio.sh`.

## Release
GitHub `Pangpond543/prism-media`. `bash tools/release.sh` builds `Prism-Media-<ver>-win-Portable.zip` + `Prism-Media-<ver>-Setup.exe` (`tools/installer.nsi`) in `%USERPROFILE%\PrismMediaBuild\dist`. The updater downloads the zip (installed copies too).

## Test hooks (env)
Shared: `PRISM_LANG`, `PRISM_THEME` (pin look, skip disk sync), `PRISM_INFO` (About), `PRISM_KEYS` (shortcut sheet), `PRISM_MPV_LOG=<file>`, `PRISM_RUNTIME=<dir>`.
Player: `PRISM_SIDE=<tab>`, `PRISM_FSLAYOUT=1` (full-screen layout inside the window — doesn't take over the monitor), `PRISM_SEEKHOVER=<0..1>` (fake seek-bar hover), `PRISM_SHOTDIR=<dir>` + F9 (app saves its own frame as BMP), `PRISM_ACTFILE=<file>` (one action per line: sleep, mini, crop, zoom:f:x:y, eq:N, night, intro:a:b, credits:s, auto, fsframe, quality:N, seek:t, pause, tab:N, stats), `PRISM_PLOG=<file>` (event log), `PRISM_NOWINMEDIA=1` (no SMTC / taskbar). Studio: `PRISM_TEST_EDIT`, `PRISM_BG_T`, `PRISM_TEST_AI`, `PRISM_TAB`, `PRISM_AUTOEXPORT=<file>`, `PRISM_GIF_EXPORT=<file>`, `PRISM_GIF_JOIN=<file>` (joins a 2nd file), `PRISM_GIF_STICKER=<file>`, `PRISM_GIF_CUT=<video>` (opens the cut dialog; + `PRISM_GIF_CUT_RANGE=<start>:<len>` confirms it, + `PRISM_GIF_CUT_LAYER=1` = as a layer), `PRISM_SHOT=<png>[;…]` + `PRISM_SHOT_AT=<s>[;…]` (app saves its OWN window — works with the screen asleep), `PRISM_ARGS=1` (print export ffmpeg args). Advanced: `--adv files…` + `PRISM_ADV_TEST=1` (demo timeline), `PRISM_ADV_VARIANT=2|3` (key+reverse+ramp+mask+Screen / keyed on transparent), `PRISM_ADV_T=<s>`, `PRISM_ADV_TAB=<n>`, `PRISM_ADV_GRAPH=1`, `PRISM_ADV_PLAY=1`, `PRISM_ADV_EXPORT=<file>` (logs `ADV EXPORT … Ok`), `PRISM_ADV_LOG=1` (frame / UI timing). Unit tests: `cargo test -p prism-studio`. Missing English: `bash tools/missing-en.sh`.
Screenshots: launch, `GetWindowRect`, `CopyFromScreen`. Real mouse/key tests: PowerShell `SetCursorPos` + `mouse_event`/`keybd_event` (don't name a function `R` — it's the `r` history alias).

## Rules specific to this app
- Every new `t!("…")` (Thai) needs an English entry in `shell/src/lang_en_app.rs` (shell strings: `shell/src/lang_en.rs`).
- New keyboard shortcuts go in `shell/src/keys.rs` (F1 / title-bar keyboard icon) + EN strings.
- Shared look/behaviour lives in the `shell` crate — change it there, not per app.
- Settings are in `%APPDATA%\Prism Media\` (`shared.json` = language + theme for both apps) → from my shell that is the virtual copy, not the user's.
- Updates: set `owner/name` in `app/prism.config.json` (empty now); a release needs a Windows zip with `prism.app.json`, both exes and `runtime\`.
