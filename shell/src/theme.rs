//! Prism Glass, native & light: static pastel gradient background, translucent glass panes with a
//! white rim and soft blue shadow, one pastel gradient for emphasis. No animations at all.
use eframe::egui::{
    self, epaint::Vertex, text::LayoutJob, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Mesh, Painter,
    Pos2, Rect, Shadow, Shape, Stroke, TextFormat, Vec2,
};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;

static DARK: AtomicBool = AtomicBool::new(false);
pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}
/// Classic look: flat solid panes on a plain background, no glass rim light, no refraction.
static CLASSIC: AtomicBool = AtomicBool::new(false);
pub fn classic() -> bool {
    CLASSIC.load(Ordering::Relaxed)
}
pub fn set_classic(c: bool) {
    CLASSIC.store(c, Ordering::Relaxed);
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0) as u8)
}

pub const GRAD: [Color32; 4] = [rgb(0x8e, 0xa2, 0xff), rgb(0xc7, 0x9b, 0xff), rgb(0xff, 0x9e, 0xc7), rgb(0xff, 0xc7, 0x9a)];
pub const ACCENT: Color32 = rgb(0x7c, 0x8c, 0xff);
pub const DANGER: Color32 = rgb(0xff, 0x6b, 0x8b);
pub const OK: Color32 = rgb(0x3f, 0xcf, 0xa4);
/// pastel data palette
pub const DATA: [Color32; 10] = [
    rgb(255, 150, 182), rgb(255, 190, 140), rgb(196, 160, 255), rgb(128, 188, 255), rgb(255, 212, 118),
    rgb(118, 224, 190), rgb(150, 165, 255), rgb(255, 160, 226), rgb(146, 214, 236), rgb(198, 204, 224),
];

pub fn ink() -> Color32 {
    if dark() { rgb(0xee, 0xf1, 0xff) } else { rgb(0x23, 0x2a, 0x47) }
}
pub fn ink2() -> Color32 {
    if dark() { rgb(0xb6, 0xbf, 0xe6) } else { rgb(0x4a, 0x53, 0x76) }
}
pub fn ink3() -> Color32 {
    if dark() { rgb(0x86, 0x90, 0xbd) } else { rgb(0x7b, 0x84, 0xa6) }
}
pub fn glass_fill() -> Color32 {
    if classic() {
        return if dark() { rgb(0x2b, 0x2d, 0x31) } else { Color32::WHITE };
    }
    if dark() { rgba(120, 135, 220, 0.14) } else { rgba(255, 255, 255, 0.34) }
}
pub fn glass_strong() -> Color32 {
    if classic() {
        return if dark() { rgb(0x31, 0x33, 0x38) } else { Color32::WHITE };
    }
    if dark() { rgba(30, 36, 78, 0.96) } else { rgba(250, 251, 255, 0.96) }
}
pub fn rim() -> Color32 {
    if classic() {
        return if dark() { rgba(255, 255, 255, 0.07) } else { rgba(20, 24, 40, 0.10) };
    }
    if dark() { rgba(255, 255, 255, 0.16) } else { rgba(255, 255, 255, 0.78) }
}
pub fn hover_fill() -> Color32 {
    if classic() {
        return if dark() { rgba(255, 255, 255, 0.07) } else { rgba(20, 24, 40, 0.06) };
    }
    if dark() { rgba(255, 255, 255, 0.12) } else { rgba(255, 255, 255, 0.78) }
}
pub fn field_fill() -> Color32 {
    if classic() {
        return if dark() { rgb(0x1e, 0x1f, 0x22) } else { rgb(0xee, 0xf0, 0xf4) };
    }
    if dark() { rgba(10, 14, 40, 0.45) } else { rgba(255, 255, 255, 0.66) }
}
pub fn track() -> Color32 {
    if classic() {
        return if dark() { rgba(255, 255, 255, 0.12) } else { rgba(20, 24, 40, 0.12) };
    }
    if dark() { rgba(255, 255, 255, 0.14) } else { rgba(255, 255, 255, 0.70) }
}
pub fn video_bg() -> Color32 {
    if dark() { rgb(6, 8, 20) } else { rgb(16, 19, 38) }
}
pub fn shadow() -> Shadow {
    if classic() {
        return Shadow { offset: [0, 4], blur: 14, spread: 0, color: if dark() { rgba(0, 0, 0, 0.35) } else { rgba(20, 24, 40, 0.10) } };
    }
    Shadow {
        offset: [0, 12],
        blur: 34,
        spread: 0,
        color: if dark() { rgba(0, 0, 0, 0.45) } else { rgba(86, 104, 168, 0.26) },
    }
}

/// Sample the emphasis gradient at t ∈ [0,1].
pub fn grad_at(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0) * (GRAD.len() - 1) as f32;
    let i = (t.floor() as usize).min(GRAD.len() - 2);
    lerp(GRAD[i], GRAD[i + 1], t - i as f32)
}
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub const BOLD: &str = "bold";
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}
pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Fonts (loopless IBM Plex Sans Thai) + visuals. Call once at start and on theme change.
pub fn install(ctx: &egui::Context, is_dark: bool) {
    static FONTS: AtomicBool = AtomicBool::new(false);
    if !FONTS.swap(true, Ordering::Relaxed) {
        let mut f = FontDefinitions::default();
        f.font_data.insert("plex".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSansThai-Regular.ttf"))));
        f.font_data.insert("plex-b".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/IBMPlexSansThai-SemiBold.ttf"))));
        let fallback: Vec<String> = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        let mut prop = vec!["plex".to_string()];
        prop.extend(fallback.iter().cloned());
        let mut b = vec!["plex-b".to_string()];
        b.extend(fallback.iter().cloned());
        f.families.insert(FontFamily::Proportional, prop);
        f.families.insert(FontFamily::Name(BOLD.into()), b);
        if let Some(m) = f.families.get_mut(&FontFamily::Monospace) {
            m.push("plex".into());
        }
        ctx.set_fonts(f);
    }
    DARK.store(is_dark, Ordering::Relaxed);
    ctx.options_mut(|o| o.zoom_with_keyboard = false); // + / - belong to the apps
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.interact_size = Vec2::new(30.0, 26.0);
        s.spacing.slider_width = 150.0;
        s.spacing.combo_height = 320.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.window_margin = Margin::same(14);
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
        s.text_styles.insert(egui::TextStyle::Body, font(13.5));
        s.text_styles.insert(egui::TextStyle::Button, font(13.0));
        s.text_styles.insert(egui::TextStyle::Small, font(11.5));
        s.text_styles.insert(egui::TextStyle::Heading, bold(17.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
        s.interaction.tooltip_delay = 0.25;
        s.interaction.show_tooltips_only_when_still = false;
        let v = &mut s.visuals;
        *v = if is_dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.override_text_color = Some(ink());
        v.weak_text_color = Some(ink3());
        v.hyperlink_color = ACCENT;
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = glass_strong();
        v.window_stroke = Stroke::new(1.0, rim());
        v.window_shadow = shadow();
        v.popup_shadow = shadow();
        v.window_corner_radius = CornerRadius::same(22);
        v.menu_corner_radius = CornerRadius::same(16);
        v.extreme_bg_color = field_fill();
        v.text_edit_bg_color = Some(field_fill());
        v.faint_bg_color = hover_fill();
        v.selection.bg_fill = rgba(142, 140, 255, if is_dark { 0.55 } else { 0.40 });
        v.selection.stroke = Stroke::new(1.5, ACCENT);
        v.slider_trailing_fill = true;
        v.striped = false;
        v.handle_shape = egui::style::HandleShape::Circle;
        let r = CornerRadius::same(10);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = Color32::TRANSPARENT;
        w.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
        w.noninteractive.bg_stroke = Stroke::new(1.0, rim());
        w.noninteractive.fg_stroke = Stroke::new(1.0, ink());
        w.noninteractive.corner_radius = r;
        let base = if classic() { field_fill() } else if is_dark { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.58) };
        for (st, fill, wf) in [
            (&mut w.inactive, track(), base),
            (&mut w.hovered, hover_fill(), hover_fill()),
            (&mut w.active, rgba(200, 190, 255, 0.9), rgba(200, 190, 255, 0.55)),
            (&mut w.open, hover_fill(), hover_fill()),
        ] {
            st.bg_fill = fill;
            st.weak_bg_fill = wf;
            st.bg_stroke = Stroke::new(1.0, rim());
            st.fg_stroke = Stroke::new(1.4, ink());
            st.corner_radius = r;
            st.expansion = 0.0;
        }
        w.active.bg_fill = ACCENT;
        w.inactive.fg_stroke = Stroke::new(1.4, ink2());
    });
}

/// Static pastel gradient (no WebGL, no animation) — a 3×3 colour mesh, drawn once per frame.
pub fn paint_bg(p: &Painter, r: Rect) {
    if classic() {
        p.rect_filled(r, CornerRadius::ZERO, if dark() { rgb(0x1e, 0x1f, 0x22) } else { rgb(0xf2, 0xf3, 0xf5) });
        return;
    }
    let c: [[Color32; 3]; 3] = if dark() {
        [
            [rgb(0x10, 0x16, 0x3a), rgb(0x15, 0x12, 0x3c), rgb(0x1d, 0x14, 0x40)],
            [rgb(0x0c, 0x1a, 0x36), rgb(0x0b, 0x0f, 0x24), rgb(0x24, 0x12, 0x36)],
            [rgb(0x0b, 0x22, 0x30), rgb(0x14, 0x15, 0x33), rgb(0x2a, 0x12, 0x33)],
        ]
    } else {
        [
            [rgb(0xdb, 0xe6, 0xff), rgb(0xe6, 0xdd, 0xff), rgb(0xf1, 0xdc, 0xff)],
            [rgb(0xd7, 0xee, 0xfb), rgb(0xec, 0xe8, 0xfb), rgb(0xff, 0xe0, 0xee)],
            [rgb(0xe0, 0xfb, 0xf2), rgb(0xfb, 0xee, 0xe4), rgb(0xff, 0xe3, 0xec)],
        ]
    };
    let mut m = Mesh::default();
    for y in 0..3 {
        for x in 0..3 {
            let pos = Pos2::new(r.left() + r.width() * x as f32 / 2.0, r.top() + r.height() * y as f32 / 2.0);
            m.vertices.push(Vertex { pos, uv: egui::epaint::WHITE_UV, color: c[y][x] });
        }
    }
    for y in 0..2u32 {
        for x in 0..2u32 {
            let i = y * 3 + x;
            m.add_triangle(i, i + 1, i + 4);
            m.add_triangle(i, i + 4, i + 3);
        }
    }
    p.add(Shape::mesh(m));
}

/// A frosted pane: soft shadow, translucent fill, top highlight and light rim.
pub fn glass(p: &Painter, r: Rect, radius: u8) {
    let cr = CornerRadius::same(radius);
    p.add(shadow().as_shape(r, cr));
    p.rect_filled(r, cr, glass_fill());
    p.rect_stroke(r, cr, Stroke::new(1.0, rim()), egui::StrokeKind::Inside);
    if classic() {
        return; // flat: no glass light line
    }
    // inner top light line
    let hl = if dark() { rgba(255, 255, 255, 0.10) } else { rgba(255, 255, 255, 0.95) };
    let rr = radius as f32;
    p.line_segment([Pos2::new(r.left() + rr, r.top() + 1.0), Pos2::new(r.right() - rr, r.top() + 1.0)], Stroke::new(1.0, hl));
}
/// Popup / modal glass (more opaque).
pub fn glass_strong_paint(p: &Painter, r: Rect, radius: u8) {
    let cr = CornerRadius::same(radius);
    p.add(shadow().as_shape(r, cr));
    p.rect_filled(r, cr, glass_strong());
    p.rect_stroke(r, cr, Stroke::new(1.0, rim()), egui::StrokeKind::Inside);
}

pub fn glass_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(glass_fill())
        .stroke(Stroke::new(1.0, rim()))
        .corner_radius(CornerRadius::same(22))
        .shadow(shadow())
        .inner_margin(Margin::same(14))
}
pub fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(glass_strong())
        .stroke(Stroke::new(1.0, rim()))
        .corner_radius(CornerRadius::same(28))
        .shadow(shadow())
        .inner_margin(Margin::same(24))
}

/// Points of a rounded rectangle outline (clockwise, from top-left corner).
fn rounded_points(r: Rect, rad: f32) -> Vec<Pos2> {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0);
    let mut pts = Vec::with_capacity(40);
    let corners = [
        (Pos2::new(r.right() - rad, r.top() + rad), -90.0f32),
        (Pos2::new(r.right() - rad, r.bottom() - rad), 0.0),
        (Pos2::new(r.left() + rad, r.bottom() - rad), 90.0),
        (Pos2::new(r.left() + rad, r.top() + rad), 180.0),
    ];
    for (c, a0) in corners {
        for i in 0..=8 {
            let a = (a0 + 90.0 * i as f32 / 8.0).to_radians();
            pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
        }
    }
    pts
}

/// Rounded rect filled with the emphasis gradient (left→right), feathered 1px edge.
pub fn grad_fill(p: &Painter, r: Rect, rad: f32, alpha: f32) {
    if r.width() < 1.0 || r.height() < 1.0 {
        return;
    }
    let pts = rounded_points(r, rad);
    let col = |x: f32| grad_at((x - r.left()) / r.width().max(1.0)).gamma_multiply(alpha);
    let mut m = Mesh::default();
    let c = r.center();
    m.vertices.push(Vertex { pos: c, uv: egui::epaint::WHITE_UV, color: col(c.x) });
    let n = pts.len() as u32;
    for (i, pt) in pts.iter().enumerate() {
        let d = (*pt - c).normalized();
        m.vertices.push(Vertex { pos: *pt, uv: egui::epaint::WHITE_UV, color: col(pt.x) });
        m.vertices.push(Vertex { pos: *pt + d * 1.0, uv: egui::epaint::WHITE_UV, color: Color32::TRANSPARENT });
        let _ = i;
    }
    for i in 0..n {
        let a = 1 + 2 * i;
        let b = 1 + 2 * ((i + 1) % n);
        m.add_triangle(0, a, b);
        m.add_triangle(a, a + 1, b + 1);
        m.add_triangle(a, b + 1, b);
    }
    p.add(Shape::mesh(m));
}

/// Gradient wordmark: each character tinted along the emphasis gradient.
pub fn grad_text(text: &str, size: f32) -> LayoutJob {
    let mut j = LayoutJob::default();
    let n = text.chars().count().max(2) as f32;
    for (i, ch) in text.chars().enumerate() {
        let mut buf = [0u8; 4];
        let c = grad_at(i as f32 / (n - 1.0) * 0.85);
        let c = if dark() { c } else { lerp(c, rgb(0x5a, 0x55, 0xd8), 0.35) };
        j.append(ch.encode_utf8(&mut buf), 0.0, TextFormat { font_id: bold(size), color: c, ..Default::default() });
    }
    j
}

/// Which app's logo colours / glyph to paint (tools/brand/logos.js is the source): 0 = Player, 1 = Studio.
static BRAND: AtomicU8 = AtomicU8::new(0);
pub fn set_brand(app_name: &str) {
    BRAND.store(if app_name.contains("Studio") { 1 } else { 0 }, Ordering::Relaxed);
}
/// [deep, mid, light, accent] of the current app.
fn brand_cols() -> [Color32; 4] {
    match BRAND.load(Ordering::Relaxed) {
        1 => [rgb(0x93, 0x1f, 0x63), rgb(0xe0, 0x4e, 0x99), rgb(0xff, 0xa9, 0xd2), rgb(0xff, 0xc4, 0x8f)],
        _ => [rgb(0x4b, 0x25, 0xa8), rgb(0x85, 0x59, 0xff), rgb(0xc7, 0xab, 0xff), rgb(0xff, 0x9e, 0xd6)],
    }
}
fn with_a(c: Color32, a: f32) -> Color32 {
    rgba(c.r(), c.g(), c.b(), a)
}
/// The app glyph (white, with a soft deep-colour shadow) in the 100-unit box of logos.js; the 18..82 part fills `size`.
fn logo_glyph(p: &Painter, center: Pos2, size: f32) {
    let k = size / 64.0;
    let at = |x: f32, y: f32| Pos2::new(center.x + (x - 50.0) * k, center.y + (y - 50.0) * k);
    let [deep, ..] = brand_cols();
    let shadow = with_a(deep, 0.55);
    let off = Vec2::new(0.0, (size * 0.05).max(0.8));
    match BRAND.load(Ordering::Relaxed) {
        1 => {
            // clapperboard: body + tilted clapper bar with three stripes
            let body = Rect::from_min_max(at(27.0, 44.0), at(73.0, 72.0));
            let rad = CornerRadius::same((6.0 * k).round().clamp(1.0, 255.0) as u8);
            p.rect_filled(body.translate(off), rad, shadow);
            p.rect_filled(body, rad, Color32::WHITE);
            let (sn, cs) = (-14f32).to_radians().sin_cos();
            let rot = |x: f32, y: f32| {
                let (dx, dy) = (x - 28.0, y - 40.0);
                at(28.0 + dx * cs - dy * sn, 40.0 + dx * sn + dy * cs)
            };
            let bar = vec![rot(27.0, 31.0), rot(73.0, 31.0), rot(73.0, 41.0), rot(27.0, 41.0)];
            p.add(Shape::convex_polygon(bar.iter().map(|q| *q + off).collect(), shadow, Stroke::NONE));
            p.add(Shape::convex_polygon(bar, Color32::WHITE, Stroke::NONE));
            for x in [37.0, 49.0, 61.0] {
                p.line_segment([rot(x, 31.5), rot(x - 4.0, 40.5)], Stroke::new(4.0 * k, deep));
            }
        }
        _ => {
            // play triangle
            let tri = vec![at(37.0, 29.0), at(71.0, 50.0), at(37.0, 71.0)];
            p.add(Shape::convex_polygon(tri.iter().map(|q| *q + off).collect(), shadow, Stroke::NONE));
            p.add(Shape::convex_polygon(tri, Color32::WHITE, Stroke::new(3.0 * k, Color32::WHITE)));
        }
    }
}

/// The Prism logo (same as every Prism app): three concentric rounded squares at 0° / 30° / 60°,
/// scales 1 / .82 / .62, white rim, diagonal pastel gradients, each slowly swinging 0→90°→0 over 7 s.
/// Animation runs at ~20 fps only while the window has focus, so it costs next to nothing.
pub fn logo(p: &Painter, center: Pos2, size: f32) {
    let ctx = p.ctx();
    let (t, focused) = ctx.input(|i| (i.time, i.viewport().focused.unwrap_or(true)));
    if focused {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    let ease = |x: f32| 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(4);
    let swing = |delay: f32| {
        let ph = (((t as f32) + delay) / 7.0).rem_euclid(1.0);
        if ph < 0.5 { ease(ph * 2.0) * 90.0 } else { (1.0 - ease((ph - 0.5) * 2.0)) * 90.0 }
    };
    let [_, mid, light, acc] = brand_cols();
    let layers: [(f32, f32, Color32, Color32, f32); 3] = [
        (0.0, 1.0, with_a(mid, 0.8), with_a(acc, 0.6), 0.0),
        (30.0, 0.82, with_a(light, 0.78), with_a(mid, 0.6), 2.3),
        (60.0, 0.62, with_a(acc, 0.8), rgba(255, 255, 255, 0.75), 4.6),
    ];
    let k = size / 26.0;
    for (base, scale, c0, c1, delay) in layers {
        let half = size * scale / 2.0;
        let ang = (base + swing(delay)).to_radians();
        let (sn, cs) = ang.sin_cos();
        let pts = rounded_points(Rect::from_center_size(Pos2::ZERO, Vec2::splat(half * 2.0)), 9.0 * k * scale);
        let rot = |q: Pos2| Pos2::new(center.x + q.x * cs - q.y * sn, center.y + q.x * sn + q.y * cs);
        let col = |q: Pos2| lerp(c0, c1, ((q.x + q.y) / (4.0 * half) + 0.5).clamp(0.0, 1.0));
        let mut m = Mesh::default();
        m.vertices.push(Vertex { pos: center, uv: egui::epaint::WHITE_UV, color: lerp(c0, c1, 0.5) });
        for q in &pts {
            m.vertices.push(Vertex { pos: rot(*q), uv: egui::epaint::WHITE_UV, color: col(*q) });
        }
        let n = pts.len() as u32;
        for a in 0..n {
            m.add_triangle(0, 1 + a, 1 + (a + 1) % n);
        }
        p.add(Shape::mesh(m));
        let outline: Vec<Pos2> = pts.iter().map(|q| rot(*q)).collect();
        p.add(Shape::closed_line(outline, Stroke::new((1.5 * k).max(1.0), rgba(255, 255, 255, 0.95))));
    }
    logo_glyph(p, center, size * 0.66);
}

/// thin meter / progress bar
pub fn meter(p: &Painter, r: Rect, f: f32) {
    let rad = r.height() / 2.0;
    p.rect_filled(r, CornerRadius::same(rad as u8), track());
    if f > 0.0 {
        let mut fr = r;
        fr.set_width((r.width() * f.clamp(0.0, 1.0)).max(r.height()));
        grad_fill(p, fr, rad, 1.0);
    }
}

pub fn font_px(ctx: &egui::Context) -> f32 {
    ctx.pixels_per_point()
}
