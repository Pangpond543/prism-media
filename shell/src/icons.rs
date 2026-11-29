//! Prism line icons (24×24, stroke 1.8, round caps) rasterised once per size with resvg and cached
//! as white textures; tinted at draw time.
use eframe::egui::{self, Color32, Rect, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::sync::Mutex;

pub fn body(name: &str) -> &'static str {
    match name {
        "x" => r#"<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>"#,
        "min" => r#"<path d="M6 12.5h12"/>"#,
        "max" => r#"<rect x="6" y="6" width="12" height="12" rx="2.5"/>"#,
        "restore" => r#"<rect x="5" y="8.5" width="10.5" height="10.5" rx="2.2"/><path d="M8.5 8.5V6.5A1.5 1.5 0 0 1 10 5h7.5A1.5 1.5 0 0 1 19 6.5V14a1.5 1.5 0 0 1-1.5 1.5h-2"/>"#,
        "plus" => r#"<path d="M12 5.5v13M5.5 12h13"/>"#,
        "minus" => r#"<path d="M5.5 12h13"/>"#,
        "folder" => r#"<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"#,
        "file" => r#"<path d="M7 3.5h7l4.5 4.5V19a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5z"/><path d="M14 3.5V8h4.5"/>"#,
        "undo" => r#"<path d="M8 6.5L4 10.5l4 4"/><path d="M4 10.5h10a5 5 0 0 1 0 10h-3"/>"#,
        "redo" => r#"<path d="M16 6.5l4 4-4 4"/><path d="M20 10.5H10a5 5 0 0 0 0 10h3"/>"#,
        "refresh" => r#"<path d="M20 11a8 8 0 0 0-14.5-4.2L4 8.5M4 4v4.5h4.5M4 13a8 8 0 0 0 14.5 4.2L20 15.5M20 20v-4.5h-4.5"/>"#,
        "fit" => r#"<path d="M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15"/>"#,
        "unfit" => r#"<path d="M9 4v3.5A1.5 1.5 0 0 1 7.5 9H4M20 9h-3.5A1.5 1.5 0 0 1 15 7.5V4M15 20v-3.5a1.5 1.5 0 0 1 1.5-1.5H20M4 15h3.5A1.5 1.5 0 0 1 9 16.5V20"/>"#,
        "open" => r#"<path d="M14 4h6v6M20 4l-9 9M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10"/>"#,
        "trash" => r#"<path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l.8 12a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4l.8-12M10 11v5.5M14 11v5.5"/>"#,
        "edit" => r#"<path d="M4 20l1-4.5L16.5 4a2.1 2.1 0 0 1 3 3L8 18.5z"/><path d="M14.5 6l3 3"/>"#,
        "copy" => r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/><path d="M15.5 8.5V6a1.5 1.5 0 0 0-1.5-1.5H6A1.5 1.5 0 0 0 4.5 6v8A1.5 1.5 0 0 0 6 15.5h2.5"/>"#,
        "download" => r#"<path d="M12 4v11M7 10.5l5 5 5-5M5 19.5h14"/>"#,
        "upload" => r#"<path d="M12 15.5v-11M7 9l5-5 5 5M5 19.5h14"/>"#,
        "check" => r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#,
        "warn" => r#"<path d="M12 4l9 15.5H3z"/><path d="M12 10v4.5M12 17.3h.01"/>"#,
        "play" => r#"<path d="M8 5.5v13l10.5-6.5z"/>"#,
        "pause" => r#"<rect x="6.5" y="5.5" width="3.6" height="13" rx="1.4"/><rect x="13.9" y="5.5" width="3.6" height="13" rx="1.4"/>"#,
        "stop" => r#"<rect x="6.5" y="6.5" width="11" height="11" rx="2.5"/>"#,
        "prev" => r#"<path d="M6.5 5.5v13M18 5.5v13L9 12z"/>"#,
        "next" => r#"<path d="M17.5 5.5v13M6 5.5v13L15 12z"/>"#,
        "back" => r#"<path d="M11 7L6 12l5 5M18 7l-5 5 5 5"/>"#,
        "fwd" => r#"<path d="M13 7l5 5-5 5M6 7l5 5-5 5"/>"#,
        "frame" => r#"<rect x="4" y="5" width="11" height="14" rx="2"/><path d="M18.5 8.5v7M15 12h0"/>"#,
        "vol" => r#"<path d="M4.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>"#,
        "mute" => r#"<path d="M4.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M16 9.5l5 5M21 9.5l-5 5"/>"#,
        "list" => r#"<path d="M9 6.5h11M9 12h11M9 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01"/>"#,
        "sub" => r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M7 15h4M13 15h4M7 11.5h2.5M12 11.5h5"/>"#,
        "audio" => r#"<path d="M9 18V6.5l10-2V16"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="16" r="2.5"/>"#,
        "sliders" => r#"<path d="M5 6h9M18 6h1M5 12h3M12 12h7M5 18h11M20 18h-1"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>"#,
        "cut" => r#"<circle cx="6.5" cy="7" r="2.6"/><circle cx="6.5" cy="17" r="2.6"/><path d="M8.6 8.6L19.5 18M8.6 15.4L19.5 6"/>"#,
        "crop" => r#"<path d="M7 3.5V15a2 2 0 0 0 2 2h11.5M3.5 7H15a2 2 0 0 1 2 2v11.5"/>"#,
        "rotate" => r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9"/><path d="M4.5 4.5V9H9"/>"#,
        "fliph" => r#"<path d="M12 3.5v17M9 7L4 17h5zM15 7l5 10h-5z"/>"#,
        "flipv" => r#"<path d="M3.5 12h17M7 9L17 4v5zM7 15l10 5v-5z"/>"#,
        "drop" => r#"<path d="M12 3.5s6 6.4 6 10.5a6 6 0 0 1-12 0c0-4.1 6-10.5 6-10.5z"/>"#,
        "wand" => r#"<path d="M4.5 19.5l10-10M13 7.5l2 2"/><path d="M17 3l.7 1.8 1.8.7-1.8.7L17 8l-.7-1.8-1.8-.7 1.8-.7zM19.5 11l.5 1.2 1.2.5-1.2.5-.5 1.2-.5-1.2-1.2-.5 1.2-.5zM9.5 3.5l.5 1.2 1.2.5-1.2.5-.5 1.2-.5-1.2-1.2-.5 1.2-.5z"/>"#,
        "text" => r#"<path d="M5 6.5V5h14v1.5M12 5v14M9 19h6"/>"#,
        "gif" => r#"<rect x="3" y="5" width="18" height="14" rx="3"/><path d="M10 10H8.2a1.2 1.2 0 0 0-1.2 1.2v1.6A1.2 1.2 0 0 0 8.2 14H10v-2H9M13 10v4M16 14v-4h2.2M16 12h1.8"/>"#,
        "film" => r#"<rect x="3.5" y="4" width="17" height="16" rx="3"/><path d="M7.5 4v16M16.5 4v16M3.5 9h4M3.5 15h4M16.5 9h4M16.5 15h4"/>"#,
        "image" => r#"<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><circle cx="9" cy="10" r="1.7"/><path d="M4 17l4.5-4.5 3.5 3.5 3-3 5 5"/>"#,
        "split" => r#"<path d="M12 3.5v17M8 7.5L4.5 12 8 16.5M16 7.5l3.5 4.5-3.5 4.5"/>"#,
        "zin" => r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2M11 8.5v5M8.5 11h5"/>"#,
        "zout" => r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2M8.5 11h5"/>"#,
        "loop" => r#"<path d="M17 4.5l2.5 2.5L17 9.5"/><path d="M4.5 12V10a3 3 0 0 1 3-3h12M7 19.5L4.5 17 7 14.5"/><path d="M19.5 12v2a3 3 0 0 1-3 3h-12"/>"#,
        "repeat1" => r#"<path d="M17 4.5l2.5 2.5L17 9.5"/><path d="M4.5 12V10a3 3 0 0 1 3-3h12M7 19.5L4.5 17 7 14.5"/><path d="M19.5 12v2a3 3 0 0 1-3 3h-12"/><path d="M11 11l1.3-1v4.5"/>"#,
        "abloop" => r#"<path d="M4 12h16"/><path d="M7 7.5v9M17 7.5v9"/><path d="M10 9.5l-1.5 2.5 1.5 2.5M14 9.5l1.5 2.5-1.5 2.5"/>"#,
        "camera" => r#"<path d="M4 8.5A1.5 1.5 0 0 1 5.5 7h2l1.5-2.5h6L16.5 7h2A1.5 1.5 0 0 1 20 8.5v9a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5z"/><circle cx="12" cy="12.5" r="3.3"/>"#,
        "speed" => r#"<path d="M4.5 16.5a8 8 0 1 1 15 0"/><path d="M12 14l4-5"/><circle cx="12" cy="14.5" r="1.2"/>"#,
        "layers" => r#"<path d="M12 4l8.5 4.5L12 13 3.5 8.5z"/><path d="M3.5 12.5L12 17l8.5-4.5M3.5 16.5L12 21l8.5-4.5"/>"#,
        "eye" => r#"<path d="M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>"#,
        "pin" => r#"<path d="M9 4.5h6l-1 5 3.5 3.5h-11L10 9.5zM12 13v7"/>"#,
        "plain" => r#"<rect x="4" y="5" width="16" height="14" rx="3"/><path d="M4 9.5h16"/>"#,
        "moon" => r#"<path d="M19.5 14.2A8 8 0 0 1 9.8 4.5a8 8 0 1 0 9.7 9.7z"/>"#,
        "day" => r#"<circle cx="12" cy="12" r="3.8"/><path d="M12 3v2.2M12 18.8V21M3 12h2.2M18.8 12H21M5.6 5.6l1.6 1.6M16.8 16.8l1.6 1.6M5.6 18.4l1.6-1.6M16.8 7.2l1.6-1.6"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.7h.01"/>"#,
        "clock" => r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>"#,
        "sparkle" => r#"<path d="M11 3l1.7 4.8L17.5 9.5l-4.8 1.7L11 16l-1.7-4.8L4.5 9.5l4.8-1.7zM18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z"/>"#,
        "search" => r#"<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>"#,
        "magnet" => r#"<path d="M6 4.5v7a6 6 0 0 0 12 0v-7h-3.5v7a2.5 2.5 0 0 1-5 0v-7zM6 8h3.5M14.5 8H18"/>"#,
        "reverse" => r#"<path d="M18 5.5v13L9.5 12zM8 5.5v13"/>"#,
        "boom" => r#"<path d="M4 12h6M14 12h6M7 9l-3 3 3 3M17 9l3 3-3 3"/>"#,
        "grid" => r#"<rect x="3.5" y="3.5" width="17" height="17" rx="3"/><path d="M9.2 3.5v17M14.8 3.5v17M3.5 9.2h17M3.5 14.8h17"/>"#,
        "tag" => r#"<path d="M3.5 12.5V5A1.5 1.5 0 0 1 5 3.5h7.5l8 8-9 9z"/><circle cx="8" cy="8" r="1.3"/>"#,
        "keyboard" => r#"<rect x="2.5" y="6" width="19" height="12" rx="2.5"/><path d="M6 9.5h.01M9 9.5h.01M12 9.5h.01M15 9.5h.01M18 9.5h.01M6 12.5h.01M9 12.5h.01M12 12.5h.01M15 12.5h.01M18 12.5h.01M8 15h8"/>"#,
        "home" => r#"<path d="M4 11l8-6.5 8 6.5M6 9.5v9.5h12V9.5"/>"#,
        "fade" => r#"<path d="M3.5 18.5L10 6h4l6.5 12.5"/><path d="M7 12h10"/>"#,
        "pip" => r#"<rect x="3" y="5" width="18" height="14" rx="2.5"/><rect x="11.5" y="11.5" width="7" height="5" rx="1.2"/>"#,
        "skip" => r#"<path d="M5 6l7 6-7 6zM12 6l7 6-7 6zM20 5.5v13"/>"#,
        // Prism Studio advanced editor
        "key" => r#"<path d="M12 3.5l8.5 8.5-8.5 8.5L3.5 12z"/>"#,
        "graph" => r#"<path d="M3.5 19.5h17M3.5 19.5V4.5"/><path d="M6 16c4 0 4-9 8-9s3 5 6 5"/>"#,
        "lock" => r#"<rect x="5.5" y="10.5" width="13" height="9.5" rx="2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>"#,
        "unlock" => r#"<rect x="5.5" y="10.5" width="13" height="9.5" rx="2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 6.8-1.2"/>"#,
        "eyeoff" => r#"<path d="M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12z"/><path d="M4 4l16 16"/>"#,
        "mask" => r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="12" cy="12" r="4.5"/>"#,
        "trans" => r#"<rect x="3" y="6" width="9" height="12" rx="1.5"/><rect x="12" y="6" width="9" height="12" rx="1.5"/><path d="M9 12h6M13 10l2 2-2 2"/>"#,
        "music" => r#"<path d="M9 18V6l10-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="16" r="2.5"/>"#,
        "marker" => r#"<path d="M6 3.5v17M6 4.5h11l-3 4 3 4H6"/>"#,
        "solo" => r#"<path d="M15.5 8.5c-.6-1.6-2-2.5-3.7-2.5-2 0-3.6 1.2-3.6 3 0 4.2 7.8 2.4 7.8 6.4 0 1.9-1.7 3.1-3.9 3.1-1.9 0-3.4-.9-4.1-2.6"/>"#,
        "palette" => r#"<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.3 0 1.8-.9 1.4-1.9-.5-1.2.3-2.4 1.6-2.4h1.7a4.3 4.3 0 0 0 4.3-4.3C21 7.2 17 3.5 12 3.5z"/><circle cx="7.8" cy="11" r="1"/><circle cx="10.5" cy="7.5" r="1"/><circle cx="14.8" cy="7.8" r="1"/>"#,
        _ => r#"<circle cx="12" cy="12" r="7"/>"#,
    }
}

fn svg(name: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
        body(name)
    )
}

static CACHE: Mutex<Option<HashMap<(String, u32), TextureHandle>>> = Mutex::new(None);

pub fn texture(ctx: &egui::Context, name: &str, px: u32) -> TextureHandle {
    let mut g = CACHE.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(t) = m.get(&(name.to_string(), px)) {
        return t.clone();
    }
    let img = raster(name, px);
    let t = ctx.load_texture(format!("icon-{name}-{px}"), img, TextureOptions::LINEAR);
    m.insert((name.to_string(), px), t.clone());
    t
}

fn raster(name: &str, px: u32) -> egui::ColorImage {
    let opt = resvg::usvg::Options::default();
    let mut pm = resvg::tiny_skia::Pixmap::new(px, px).unwrap();
    if let Ok(tree) = resvg::usvg::Tree::from_str(&svg(name), &opt) {
        let s = px as f32 / 24.0;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    }
    egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pm.data())
}

/// Alpha coverage of icon `name` at `px`×`px` (row-major, top-down) — for Win32 icons (taskbar buttons).
pub fn alpha(name: &str, px: u32) -> Vec<u8> {
    raster(name, px).pixels.iter().map(|c| c.a()).collect()
}

/// Paint icon `name` centred in `rect` at `size` points, tinted.
pub fn paint(ui: &egui::Ui, rect: Rect, name: &str, size: f32, tint: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = (size * ppp).round().max(8.0) as u32;
    let t = texture(ui.ctx(), name, px);
    let r = Rect::from_center_size(rect.center(), egui::Vec2::splat(size));
    ui.painter().image(t.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
}
