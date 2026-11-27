# Prism Media — pitfalls (symptom → cause → do this)

- **Playback of alpha video (FFV1 yuva) stalls in the preview** → mpv direct-rendering buffers → keep `vd-lavc-dr=no` (set in `shell/src/mpv.rs`).
- **Text colour doesn't change** → `painter.galley(pos, g, color)` doesn't recolour an already laid-out galley → lay the text out with the final colour.
- **Timeline jumps after the mouse is released** → drag applied after release → apply drags only while the button is held (`press_origin` is gone after release).
- **Two scroll areas share scroll position / ID clash warnings** → give every `ScrollArea` its own `id_salt`.
- **`cargo` not found although Rust is installed** → `~/.cargo/bin` rustup proxies were emptied (seen 2026-11-15) → `tools/build.sh` falls back to the toolchain bin; keep that fallback.
- **egui 0.37 API differs from older examples** → `App::ui(&mut self, ui, frame)`, `Panel`, `Id::unique`, `ui.scope_id()`, dropped file `.path()`. Thai shaping works via harfrust.
- **English mode shows Thai** → missing entry in `lang_en_app.rs`.
- **Settings/theme I changed in tests don't show for the user (or vice versa)** → `%APPDATA%\Prism Media` from my shell is the MSIX virtual copy → use `PRISM_LANG`/`PRISM_THEME` for tests (they skip disk sync).
- **Rotated video sized wrong in full screen** → `video-params/rotate` already includes the `video-rotate` (R key) value; adding `self.rotate` again cancels it → read only `video-params/rotate`.
- **Auto-advance / end detection** → with `keep-open=yes` mpv pauses itself at the end, so "eof && !paused" may never be true → detect the rising edge of `eof-reached` (`App::eof`).
- **Custom GL drawing (refract.rs)** → use `egui_glow::CallbackFn` in a `PaintCallback`; own VAO, `gl_VertexID` triangle, `#version 140`/`300 es` from `ShaderVersion`; output premultiplied alpha. The mpv texture has no mipmaps — blur from the mipmapped 512×288 `Surface::ambient_mip()` (call `ambient()` first).
- **Testing Ctrl+key with `keybd_event`** → egui didn't see Ctrl in my test (Ctrl+R rotated instead) → test such actions by clicking the button; check the shortcut by hand.
- **Copying exes in build.sh fails** → Player/Studio still open → close them first.
- **ffmpeg keeps running after Studio is closed** → child outlived parent → spawn via `media::spawn` (kill-on-close job object).
- **drawtext fails on text containing `%`** → drawtext expands `%{}` → keep `expansion=none`.
- **clippy missing** → `rustup component add clippy`.
- **Test hook PRISM_TEST_EDIT panics on clips shorter than 4 s** (it splits at 4.0 s) → test-only; use a clip ≥ 5 s.
- **Classic look: a hard-coded `rgba(255,255,255,…)` fill disappears on the white classic panes** → use `field_fill()` / `hover_fill()` / `glass_strong()` from theme.rs (they switch with `classic()`), not literal colours. `PRISM_LOOK` pins the look like `PRISM_THEME` (no disk sync).
