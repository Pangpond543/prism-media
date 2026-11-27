//! Prism components drawn with the egui painter: pill buttons, icon buttons, chips, tabs, cards.
use crate::{icons, theme::*};
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, WidgetText};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    Warn,
    Ghost,
}

/// Pill button with optional icon.
pub fn pill(ui: &mut Ui, icon: Option<&str>, text: &str, kind: Kind) -> Response {
    pill_sized(ui, icon, text, kind, 30.0)
}

pub fn pill_sized(ui: &mut Ui, icon: Option<&str>, text: &str, kind: Kind, h: f32) -> Response {
    let fid = bold(12.5);
    let fg0 = match kind {
        Kind::Primary | Kind::Warn => Color32::WHITE,
        _ => ink(),
    };
    let fg0 = if ui.is_enabled() { fg0 } else { fg0.gamma_multiply(0.45) };
    let galley = ui.painter().layout_no_wrap(text.to_string(), fid, fg0);
    let iw = if icon.is_some() { 16.0 + if text.is_empty() { 0.0 } else { 6.0 } } else { 0.0 };
    let w = galley.size().x + iw + if text.is_empty() { 14.0 } else { 26.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w.max(h), h), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hov = resp.hovered() && ui.is_enabled();
    // spring-ish hover lift (animates only while the state changes)
    let an = ui.ctx().animate_bool_with_time(resp.id, hov, 0.16);
    let press = if resp.is_pointer_button_down_on() { 0.97 } else { 1.0 };
    let rect = Rect::from_center_size(rect.center() - Vec2::new(0.0, 1.5 * an), rect.size() * (1.0 + 0.03 * an) * press);
    let p = ui.painter();
    let rad = rect.height() / 2.0;
    let cr = CornerRadius::same(rad as u8);
    let fg = match kind {
        Kind::Primary | Kind::Warn => Color32::WHITE,
        _ => ink(),
    };
    match kind {
        Kind::Primary => {
            grad_fill(p, rect, rad, if hov { 1.0 } else { 0.94 });
        }
        Kind::Warn => {
            p.rect_filled(rect, cr, if hov { rgba(255, 120, 150, 1.0) } else { DANGER });
        }
        Kind::Secondary => {
            p.rect_filled(rect, cr, if hov { hover_fill() } else if dark() { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.62) });
            p.rect_stroke(rect, cr, Stroke::new(1.0, rim()), egui::StrokeKind::Inside);
        }
        Kind::Ghost => {
            if hov {
                p.rect_filled(rect, cr, hover_fill());
            }
        }
    }
    let fg = if ui.is_enabled() { fg } else { fg.gamma_multiply(0.45) };
    let mut x = rect.center().x - (galley.size().x + iw) / 2.0;
    if let Some(ic) = icon {
        icons::paint(ui, Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), Vec2::splat(16.0)), ic, 16.0, fg);
        x += iw;
    }
    ui.painter().galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

/// Square icon button (30px r10). `on` = active (gradient).
pub fn icon_btn(ui: &mut Ui, icon: &str, tip: &str, on: bool) -> Response {
    icon_btn_sized(ui, icon, tip, on, 30.0)
}
pub fn icon_btn_sized(ui: &mut Ui, icon: &str, tip: &str, on: bool, s: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(s), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered() && ui.is_enabled();
        let an = ui.ctx().animate_bool_with_time(resp.id, hov, 0.16);
        let p = ui.painter();
        if on {
            grad_fill(p, rect.expand(an), 10.0, 1.0);
        } else if an > 0.0 {
            p.rect_filled(rect, CornerRadius::same(10), hover_fill().gamma_multiply(an));
        }
        let c = if on { Color32::WHITE } else if ui.is_enabled() { ink() } else { ink3().gamma_multiply(0.6) };
        icons::paint(ui, rect, icon, (s * 0.6).min(20.0) * (1.0 + 0.14 * an), c);
    }
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

/// Window button (title bar), danger tint on close.
pub fn win_btn(ui: &mut Ui, icon: &str, danger: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 30.0), Sense::click());
    let hov = resp.hovered();
    let an = ui.ctx().animate_bool_with_time(resp.id, hov, 0.14);
    if an > 0.0 {
        ui.painter().rect_filled(rect.expand(an), CornerRadius::same(10), if danger { DANGER } else { hover_fill() }.gamma_multiply(an));
    }
    icons::paint(ui, rect, icon, 15.0, if hov && danger { Color32::WHITE } else { ink2() });
    resp
}

/// Chip (small pill toggle).
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), font(12.0), if on { Color32::WHITE } else { ink2() });
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 20.0, 24.0), Sense::click());
    let p = ui.painter();
    if on {
        grad_fill(p, rect, 12.0, 1.0);
    } else {
        let an = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.14);
        p.rect_filled(rect.expand(an), CornerRadius::same(12), lerp(track(), hover_fill(), an));
    }
    let c = if on { Color32::WHITE } else { ink2() };
    p.galley(rect.center() - g.size() / 2.0, g, c);
    resp
}

/// Segmented tabs; returns true when changed.
pub fn tabs(ui: &mut Ui, sel: &mut usize, labels: &[&str]) -> bool {
    let mut changed = false;
    let h = 28.0;
    let fid = font(12.5);
    let ws: Vec<f32> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), fid.clone(), Color32::WHITE).size().x + 22.0).collect();
    let total: f32 = ws.iter().sum::<f32>() + 6.0;
    let avail = ui.available_width();
    let scale = if total > avail { avail / total } else { 1.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new((total * scale).max(10.0), h + 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(17), if dark() { rgba(255, 255, 255, 0.07) } else { rgba(255, 255, 255, 0.45) });
    let mut x = rect.left() + 3.0;
    for (i, l) in labels.iter().enumerate() {
        let w = ws[i] * scale;
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 3.0), Vec2::new(w, h));
        let resp = ui.interact(r, ui.scope_id().with(("tab", i, l)), Sense::click());
        if *sel == i {
            ui.painter().rect_filled(r, CornerRadius::same(14), if dark() { rgba(255, 255, 255, 0.18) } else { Color32::WHITE });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(14), hover_fill().gamma_multiply(0.6));
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, *l, if *sel == i { bold(12.5) } else { fid.clone() }, if *sel == i { ink() } else { ink2() });
        if resp.clicked() && *sel != i {
            *sel = i;
            changed = true;
        }
        x += w;
    }
    changed
}

/// Card heading: icon + bold caption.
pub fn heading(ui: &mut Ui, icon: &str, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        icons::paint(ui, r, icon, 16.0, ACCENT);
        ui.label(egui::RichText::new(text).font(bold(13.0)).color(ink2()));
    });
}

pub fn caption(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(egui::RichText::new(text.into()).font(font(11.5)).color(ink3()))
}

/// A labelled slider row: "label ······ [slider] value".
pub fn slider_row(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str, decimals: usize) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized([96.0, 22.0], egui::Label::new(egui::RichText::new(label).color(ink2()).size(12.5)).truncate());
        let s = egui::Slider::new(v, range).show_value(false);
        ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
        changed |= ui.add(s).changed();
        let txt = format!("{:.*}{}", decimals, *v, suffix);
        ui.label(egui::RichText::new(txt).monospace().size(12.0).color(ink()));
    });
    changed
}

/// A plain label + combo box row.
pub fn row_label(ui: &mut Ui, label: &str) {
    ui.add_sized([96.0, 22.0], egui::Label::new(egui::RichText::new(label).color(ink2()).size(12.5)).truncate());
}

/// Checkbox styled as Prism (gradient when checked).
pub fn check(ui: &mut Ui, v: &mut bool, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), font(12.5), ink());
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(18.0 + 8.0 + g.size().x, 22.0), Sense::click());
    if resp.clicked() {
        *v = !*v;
        resp.mark_changed();
    }
    let b = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 9.0), Vec2::splat(18.0));
    if *v {
        grad_fill(ui.painter(), b, 6.0, 1.0);
        icons::paint(ui, b, "check", 13.0, Color32::WHITE);
    } else {
        ui.painter().rect_filled(b, CornerRadius::same(6), field_fill());
        ui.painter().rect_stroke(b, CornerRadius::same(6), Stroke::new(1.2, if resp.hovered() { ACCENT } else { ink3().gamma_multiply(0.6) }), egui::StrokeKind::Inside);
    }
    ui.painter().galley(Pos2::new(b.right() + 8.0, rect.center().y - g.size().y / 2.0), g, ink());
    resp
}

/// Simple text helper.
pub fn text(s: impl Into<WidgetText>) -> WidgetText {
    s.into()
}

/// Format seconds as h:mm:ss / m:ss (with optional tenths).
pub fn fmt_time(t: f64, tenths: bool) -> String {
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
    let total = t as u64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    let base = if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") };
    if tenths {
        format!("{base}.{}", ((t.fract()) * 10.0) as u32)
    } else {
        base
    }
}

pub fn fmt_bytes(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{b:.0} B")
    }
}

/// Segmented switch (icon + label per option, gradient on the chosen one). Returns the index clicked, if it changed.
pub fn seg(ui: &mut Ui, items: &[(&str, &str)], sel: usize) -> Option<usize> {
    let h = 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h + 6.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(14), field_fill());
    let cw = (rect.width() - 6.0) / items.len() as f32;
    let mut out = None;
    for (i, (ic, label)) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + Vec2::new(3.0 + cw * i as f32, 3.0), Vec2::new(cw, h)).shrink2(Vec2::new(1.5, 0.0));
        let resp = ui.interact(r, ui.id().with(("seg", *label)), Sense::click());
        let on = i == sel;
        if on {
            grad_fill(&p, r, 11.0, 1.0);
        } else if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(11), hover_fill());
        }
        let c = if on { Color32::WHITE } else { ink2() };
        let g = p.layout_no_wrap(label.to_string(), bold(12.5), c);
        let x0 = r.center().x - (23.0 + g.size().x) / 2.0;
        icons::paint(ui, Rect::from_center_size(Pos2::new(x0 + 8.0, r.center().y), Vec2::splat(16.0)), ic, 16.0, c);
        p.galley(Pos2::new(x0 + 23.0, r.center().y - g.size().y / 2.0), g, c);
        if resp.clicked() && !on {
            out = Some(i);
        }
    }
    out
}
