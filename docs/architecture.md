# Prism Media — code map

```
prism-media/                 Cargo workspace: shell, player, studio
  tools/build.sh             build + copy exes into app/
  app/                       ← what the user runs: prism-player.exe, prism-studio.exe, runtime/, prism.app.json, prism.config.json
  shell/src/
    shell.rs                 title bar, window chrome, About/info, shell.slot (mode switch spot)
    theme.rs, widgets.rs, icons.rs   glass look + controls
    i18n.rs, lang_en.rs, lang_en_app.rs   t!() macro, Thai → English
    keys.rs                  shortcut sheet
    mpv.rs                   minimal libmpv binding, loaded at runtime from runtime\libmpv-2.dll
    video.rs                 mpv render-API surface in egui
    settings.rs              %APPDATA%\Prism Media\*.json, runtime() file lookup (<exe>\runtime, <exe>, PRISM_RUNTIME, dev tree)
    updater.rs               GitHub release updater
    assets/                  IBM Plex Sans Thai fonts, icon.ico
  player/src/main.rs         Player app
  studio/src/
    main.rs                  App, layout, test hooks
    project.rs               Media, Clip, export settings (serde)
    timeline.rs              ruler, thumbnail strips, trim handles, reorder
    inspector.rs             right-hand tabs
    render.rs                one filter graph for both mpv preview and FFmpeg export
    media.rs                 ffmpeg/ffprobe helpers, work_dir = %TEMP%\prism-studio
    matte.rs                 RVM ONNX background removal
    gif.rs                   GIF studio (join files, stickers baked by `Baked`, frame drag, undo, zoom)
    adv/                     advanced editor: model.rs (tracks, clips, params table), anim.rs (keyframes, bézier easing),
                             decode.rs (ffmpeg video/audio decoders, titles, reversed copies, waveform peaks),
                             grade.rs (colour, LUT, effects, masks), engine.rs (layers, transitions, compositor, preview thread),
                             audio.rs (mixer + waveOut), export.rs, presets.rs, ui_timeline / ui_graph / ui_viewer / ui_inspector
```
