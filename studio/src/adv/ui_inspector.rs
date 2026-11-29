//! Inspector of the advanced editor. Every numeric row has a ◆ keyframe button: grey = constant,
//! outlined = animated (changing the value adds a key at the playhead), filled = a key is here.
use super::model::*;
use super::presets::{self, Preset};
use crate::project::{Fmt, KeyMode, PlayMode};
use crate::{matte, App};
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use prism_shell::{i18n::tr, icons, shell::*, t, theme::*, widgets::*};

const TABS: [(&str, &str); 9] = [
    ("crop", "วิดีโอ"),
    ("palette", "สี"),
    ("sparkle", "เอฟเฟกต์"),
    ("mask", "มาสก์"),
    ("wand", "ลบพื้นหลัง"),
    ("vol", "เสียง"),
    ("speed", "ความเร็ว"),
    ("text", "ข้อความ"),
    ("upload", "ส่งออก"),
];

/// What a keyframe row asks the editor to do.
pub enum RowAct {
    Seek(f64),
}

/// diamond button state
fn diamond(ui: &mut Ui, state: u8, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
    let c = r.center();
    let d = if resp.hovered() { 6.5 } else { 5.5 };
    let pts = vec![Pos2::new(c.x, c.y - d), Pos2::new(c.x + d, c.y), Pos2::new(c.x, c.y + d), Pos2::new(c.x - d, c.y)];
    match state {
        2 => ui.painter().add(egui::Shape::convex_polygon(pts, GRAD[3], Stroke::new(1.2, GRAD[2]))),
        1 => ui.painter().add(egui::Shape::closed_line(pts, Stroke::new(1.5, GRAD[2]))),
        _ => ui.painter().add(egui::Shape::closed_line(pts, Stroke::new(1.2, ink3().gamma_multiply(0.7)))),
    };
    resp.on_hover_text(tip)
}

fn arrow(ui: &mut Ui, left: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(12.0, 18.0), Sense::click());
    let c = r.center();
    let s = if left { -1.0 } else { 1.0 };
    ui.painter().add(egui::Shape::convex_polygon(vec![Pos2::new(c.x + 3.5 * s, c.y), Pos2::new(c.x - 2.5 * s, c.y - 4.5), Pos2::new(c.x - 2.5 * s, c.y + 4.5)], if resp.hovered() { ACCENT } else { ink3() }, Stroke::NONE));
    resp.clicked()
}

/// One animatable value: label · slider · number · ◀ ◆ ▶
pub fn kf_row(ui: &mut Ui, c: &mut AClip, id: &str, lt: f64, tol: f64) -> Option<RowAct> {
    let d = def(id)?;
    let mut act = None;
    let animated = c.anim(id).is_some_and(|a| a.animated());
    let on_key = c.anim(id).is_some_and(|a| a.key_at(lt, tol).is_some());
    let mut v = c.val(id, lt);
    ui.horizontal(|ui| {
        ui.add_sized([88.0, 20.0], egui::Label::new(egui::RichText::new(tr(d.label)).color(if animated { ACCENT } else { ink2() }).size(12.0)).truncate());
        ui.spacing_mut().slider_width = (ui.available_width() - 118.0).max(40.0);
        let mut changed = ui.add(egui::Slider::new(&mut v, d.min..=d.max).show_value(false)).changed();
        changed |= ui.add(egui::DragValue::new(&mut v).speed(((d.max - d.min) / 400.0).max(0.001)).max_decimals(d.dec).suffix(d.suffix)).changed();
        if changed {
            c.anim_mut(id).set(lt, v, tol);
        }
        if animated {
            if arrow(ui, true) {
                if let Some(k) = c.anim(id).and_then(|a| a.prev_key(lt)) {
                    act = Some(RowAct::Seek(k));
                }
            }
        }
        let st = if on_key { 2 } else if animated { 1 } else { 0 };
        let r = diamond(ui, st, t!("คีย์เฟรม: คลิก = เพิ่ม/ลบที่หัวเล่น · คลิกขวา = ล้างทั้งหมด"));
        if r.clicked() {
            c.anim_mut(id).toggle_key(lt, tol);
        }
        if r.secondary_clicked() {
            c.anim_mut(id).clear_keys(lt);
        }
        if animated && arrow(ui, false) {
            if let Some(k) = c.anim(id).and_then(|a| a.next_key(lt)) {
                act = Some(RowAct::Seek(k));
            }
        }
        // reset to default (double-click the label area would be hidden; small ⟲)
        if (v - d.def).abs() > 1e-4 && !animated {
            if icon_btn_sized(ui, "refresh", t!("ค่าเริ่มต้น"), false, 18.0).clicked() {
                c.anim_mut(id).v = d.def;
            }
        }
    });
    act
}

fn color_btn(ui: &mut Ui, c: &mut [u8; 3]) -> bool {
    let mut col = Color32::from_rgb(c[0], c[1], c[2]);
    let r = egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::Opaque);
    if r.changed() {
        *c = [col.r(), col.g(), col.b()];
        true
    } else {
        false
    }
}
fn color4_btn(ui: &mut Ui, c: &mut [u8; 4]) -> bool {
    let mut col = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
    let r = egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend);
    if r.changed() {
        *c = col.to_srgba_unmultiplied();
        true
    } else {
        false
    }
}

/// Lift / Gamma / Gain colour wheel: drag the dot to tint; the slider below is the master.
fn wheel(ui: &mut Ui, c: &mut AClip, name: &'static str, pre: &str, range: f32, lt: f64, tol: f64) -> Option<RowAct> {
    let mut act = None;
    let ids = [format!("{pre}_r"), format!("{pre}_g"), format!("{pre}_b")];
    let rgb = [c.val(&ids[0], lt), c.val(&ids[1], lt), c.val(&ids[2], lt)];
    // rgb offset → point on the disc (hue angle + amount)
    let mean = (rgb[0] + rgb[1] + rgb[2]) / 3.0;
    let (r, g, b) = (rgb[0] - mean, rgb[1] - mean, rgb[2] - mean);
    let px = r - 0.5 * g - 0.5 * b;
    let py = 0.866 * (g - b);
    let size = 96.0;
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(tr(name)).font(bold(11.5)).color(ink2()));
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
        let p = ui.painter();
        let cen = rect.center();
        let rad = size / 2.0 - 3.0;
        // hue ring
        let n = 48;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let hue = egui::ecolor::Hsva::new(a0 / std::f32::consts::TAU, 0.7, 0.95, 1.0);
            p.line_segment([cen + Vec2::angled(a0) * rad, cen + Vec2::angled(a1) * rad], Stroke::new(4.0, Color32::from(hue)));
        }
        p.circle_filled(cen, rad - 3.0, if dark() { rgba(20, 22, 40, 0.9) } else { rgba(245, 246, 255, 0.95) });
        p.line_segment([cen - Vec2::new(rad - 6.0, 0.0), cen + Vec2::new(rad - 6.0, 0.0)], Stroke::new(1.0, ink3().gamma_multiply(0.3)));
        p.line_segment([cen - Vec2::new(0.0, rad - 6.0), cen + Vec2::new(0.0, rad - 6.0)], Stroke::new(1.0, ink3().gamma_multiply(0.3)));
        let dot = cen + Vec2::new(px, -py) / range * (rad - 6.0);
        p.circle(dot, 5.0, Color32::WHITE, Stroke::new(1.5, ACCENT));
        if resp.dragged() || resp.clicked() {
            if let Some(pp) = resp.interact_pointer_pos() {
                let mut d = (pp - cen) / (rad - 6.0) * range;
                if d.length() > range {
                    d = d.normalized() * range;
                }
                let fine = ui.ctx().input(|i| i.modifiers.shift);
                let d = if fine { d * 0.25 } else { d };
                let (x, y) = (d.x, -d.y);
                // inverse of the projection: offsets around the current mean
                let nr = mean + x * 2.0 / 3.0;
                let ng = mean - x / 3.0 + y / 1.732;
                let nb = mean - x / 3.0 - y / 1.732;
                for (id, v) in ids.iter().zip([nr, ng, nb]) {
                    c.anim_mut(id).set(lt, v, tol);
                }
            }
        }
        if resp.double_clicked() {
            for id in &ids {
                c.anim_mut(id).set(lt, 0.0, tol);
            }
        }
        let resp = resp.on_hover_text(t!("ลากจุดเพื่ออมสี · Shift = ละเอียด · ดับเบิลคลิก = รีเซ็ต"));
        let _ = resp;
        ui.horizontal(|ui| {
            let mid = format!("{pre}_m");
            let mut m = c.val(&mid, lt);
            ui.spacing_mut().slider_width = size - 24.0;
            if ui.add(egui::Slider::new(&mut m, -range..=range).show_value(false)).changed() {
                c.anim_mut(&mid).set(lt, m, tol);
            }
            let animated = ids.iter().chain(std::iter::once(&mid)).any(|i| c.anim(i).is_some_and(|a| a.animated()));
            let on = ids.iter().chain(std::iter::once(&mid)).any(|i| c.anim(i).is_some_and(|a| a.key_at(lt, tol).is_some()));
            let r = diamond(ui, if on { 2 } else if animated { 1 } else { 0 }, t!("คีย์เฟรมของวงล้อนี้"));
            if r.clicked() {
                for i in ids.iter().chain(std::iter::once(&mid)) {
                    let a = c.anim_mut(i);
                    if on {
                        if let Some(k) = a.key_at(lt, tol) {
                            let v = a.eval(lt);
                            a.keys.remove(k);
                            if a.keys.is_empty() {
                                a.v = v;
                            }
                        }
                    } else {
                        let v = a.eval(lt);
                        a.add_key(lt, v);
                    }
                }
            }
            if animated {
                let times: Vec<f64> = ids.iter().filter_map(|i| c.anim(i)).flat_map(|a| a.keys.iter().map(|k| k.t)).collect();
                if let Some(k) = times.iter().copied().filter(|k| *k > lt + 1e-4).min_by(|a, b| a.total_cmp(b)) {
                    if arrow(ui, false) {
                        act = Some(RowAct::Seek(k));
                    }
                }
            }
        });
    });
    act
}

/// Curves editor (one channel at a time).
fn curves_ui(ui: &mut Ui, cv: &mut Curves, ch: &mut usize) {
    ui.horizontal(|ui| {
        for (i, l) in ["Master", "R", "G", "B"].iter().enumerate() {
            if chip(ui, l, *ch == i).clicked() {
                *ch = i;
            }
        }
        if small(ui, t!("รีเซ็ตเส้นนี้")) {
            let pts = match *ch {
                0 => &mut cv.m,
                1 => &mut cv.r,
                2 => &mut cv.g,
                _ => &mut cv.b,
            };
            *pts = vec![[0.0, 0.0], [1.0, 1.0]];
        }
    });
    let col = [ink(), Color32::from_rgb(255, 90, 90), Color32::from_rgb(80, 220, 120), Color32::from_rgb(90, 140, 255)][*ch];
    let pts = match *ch {
        0 => &mut cv.m,
        1 => &mut cv.r,
        2 => &mut cv.g,
        _ => &mut cv.b,
    };
    let w = ui.available_width().min(240.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, w * 0.75), Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), if dark() { rgba(0, 0, 0, 0.25) } else { rgba(255, 255, 255, 0.6) });
    for i in 1..4 {
        let x = rect.left() + rect.width() * i as f32 / 4.0;
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.0, ink3().gamma_multiply(0.2)));
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, ink3().gamma_multiply(0.2)));
    }
    p.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0, ink3().gamma_multiply(0.3)));
    let to = |q: [f32; 2]| Pos2::new(rect.left() + q[0] * rect.width(), rect.bottom() - q[1] * rect.height());
    let from = |p: Pos2| [((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((rect.bottom() - p.y) / rect.height()).clamp(0.0, 1.0)];
    let table = super::grade::curve_table(pts);
    let line: Vec<Pos2> = (0..64).map(|i| {
        let x = i as f32 / 63.0;
        to([x, table[(x * 255.0) as usize]])
    }).collect();
    p.add(egui::Shape::line(line, Stroke::new(2.0, col)));
    for q in pts.iter() {
        p.circle(to(*q), 4.5, Color32::WHITE, Stroke::new(1.5, col));
    }
    let id = ui.scope_id().with("curve-drag");
    let mut drag: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();
    if resp.drag_started() {
        if let Some(pp) = resp.interact_pointer_pos() {
            drag = pts.iter().position(|q| to(*q).distance(pp) < 9.0);
            if drag.is_none() {
                pts.push(from(pp));
                drag = Some(pts.len() - 1);
            }
        }
    }
    if let (Some(i), Some(pp), true) = (drag, resp.interact_pointer_pos(), resp.dragged()) {
        let mut q = from(pp);
        // the end points only move up / down
        let xs: Vec<f32> = pts.iter().map(|q| q[0]).collect();
        let is_end = xs[i] <= 1e-4 || xs[i] >= 1.0 - 1e-4;
        if is_end {
            q[0] = xs[i];
        }
        pts[i] = q;
    }
    if resp.drag_stopped() {
        drag = None;
        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
    if resp.secondary_clicked() {
        if let Some(pp) = resp.interact_pointer_pos() {
            if let Some(i) = pts.iter().position(|q| to(*q).distance(pp) < 9.0) {
                if pts[i][0] > 1e-4 && pts[i][0] < 1.0 - 1e-4 {
                    pts.remove(i);
                }
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, drag));
    caption(ui, t!("ลาก = เพิ่ม/ย้ายจุด · คลิกขวาที่จุด = ลบ"));
}

fn small(ui: &mut Ui, s: &str) -> bool {
    let g = ui.painter().layout_no_wrap(s.to_string(), font(11.5), ACCENT);
    let (r, resp) = ui.allocate_exact_size(g.size() + Vec2::new(14.0, 8.0), Sense::click());
    ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() { hover_fill() } else { track() });
    ui.painter().galley(r.center() - g.size() / 2.0, g, ACCENT);
    let _ = Align2::CENTER_CENTER;
    resp.clicked()
}

/// installed fonts (file stem, path) — read once
fn fonts() -> &'static Vec<(String, String)> {
    static F: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let mut v = vec![];
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        for dir in [format!("{windir}\\Fonts"), std::env::var("LOCALAPPDATA").map(|l| format!("{l}\\Microsoft\\Windows\\Fonts")).unwrap_or_default()] {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
                    if ext == "ttf" || ext == "otf" {
                        v.push((p.file_stem().unwrap_or_default().to_string_lossy().to_string(), p.to_string_lossy().to_string()));
                    }
                }
            }
        }
        v.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        v
    })
}

impl App {
    pub fn adv_inspector(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        // tab grid 3 × 3
        let w = ui.available_width();
        let cw = (w - 8.0) / 3.0;
        for row in 0..3 {
            let (rr, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
            for col in 0..3 {
                let i = row * 3 + col;
                let br = Rect::from_min_size(Pos2::new(rr.left() + col as f32 * (cw + 4.0), rr.top()), Vec2::new(cw, 29.0));
                let resp = ui.interact(br, ui.scope_id().with(("atab", i)), Sense::click());
                let on = self.adv.tab == i;
                if on {
                    grad_fill(ui.painter(), br, 11.0, 1.0);
                } else {
                    ui.painter().rect_filled(br, CornerRadius::same(11), if resp.hovered() { hover_fill() } else { track() });
                }
                let fg = if on { Color32::WHITE } else { ink2() };
                let label = tr(TABS[i].1);
                let g = ui.painter().layout_no_wrap(label.to_string(), if on { bold(11.5) } else { font(11.5) }, fg);
                let total = 14.0 + 4.0 + g.size().x;
                if total + 8.0 > cw {
                    icons::paint(ui, br, TABS[i].0, 15.0, fg);
                } else {
                    let x = br.center().x - total / 2.0;
                    icons::paint(ui, Rect::from_center_size(Pos2::new(x + 7.0, br.center().y), Vec2::splat(14.0)), TABS[i].0, 14.0, fg);
                    ui.painter().galley(Pos2::new(x + 18.0, br.center().y - g.size().y / 2.0), g, fg);
                }
                if resp.on_hover_text(format!("{label} ({})", i + 1)).clicked() {
                    self.adv.tab = i;
                    self.adv.picking = false;
                }
            }
        }
        ui.add_space(4.0);
        let mut seek: Option<f64> = None;
        egui::ScrollArea::vertical().id_salt("adv-insp").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if self.adv.tab == 8 {
                self.adv_export_tab(ui);
                return;
            }
            let Some(id) = self.adv.sel.first().copied() else {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let (rr, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                    icons::paint(ui, rr, "film", 30.0, ink3());
                    ui.label(egui::RichText::new(t!("เลือกคลิปในไทม์ไลน์ หรือคลิกภาพในพรีวิว")).color(ink2()));
                    caption(ui, t!("แท็บ \"ส่งออก\" ใช้ได้ตลอด (ขนาดโปรเจกต์ · FPS · ไฟล์ผลลัพธ์)"));
                });
                return;
            };
            let Some(start) = self.adv.p.clip(id).map(|c| c.start) else { return };
            let lt = self.adv.local_t();
            let tol = self.adv.tol();
            let tab = self.adv.tab;
            let mut acts = vec![];
            match tab {
                0 => self.adv_tab_video(ui, id, lt, tol, &mut acts),
                1 => self.adv_tab_color(ui, id, lt, tol, &mut acts),
                2 => self.adv_tab_fx(ui, id, lt, tol, &mut acts),
                3 => self.adv_tab_mask(ui, id, lt, tol, &mut acts),
                4 => self.adv_tab_key(ui, id),
                5 => self.adv_tab_audio(ui, id, lt, tol, &mut acts),
                6 => self.adv_tab_speed(ui, id, lt, tol, &mut acts),
                _ => self.adv_tab_text(ui, id),
            }
            for a in acts {
                match a {
                    RowAct::Seek(k) => seek = Some(start + k),
                }
            }
        });
        if let Some(t) = seek {
            self.adv.seek(t);
        }
    }

    fn adv_tab_video(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let mut preset = None;
        let (pw, ph) = (self.adv.p.w as f32, self.adv.p.h as f32);
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        caption(ui, format!("{} · {} · {}", ellipsize(&c.display_name(), 30), fmt_time(c.start, true), fmt_time(c.len(), true)));
        heading(ui, "crop", t!("ตำแหน่ง / ขนาด / หมุน"));
        for p in ["x", "y", "scale", "sx", "sy", "rot", "opacity"] {
            acts.extend(kf_row(ui, c, p, lt, tol));
        }
        ui.horizontal(|ui| {
            check(ui, &mut c.flip_h, t!("กลับซ้าย-ขวา"));
            check(ui, &mut c.flip_v, t!("กลับบน-ล่าง"));
        });
        ui.horizontal_wrapped(|ui| {
            if small(ui, t!("พอดีจอ")) {
                c.anim_mut("scale").set(lt, 100.0, tol);
                c.anim_mut("x").set(lt, 0.0, tol);
                c.anim_mut("y").set(lt, 0.0, tol);
            }
            if small(ui, t!("เต็มจอ (ตัดขอบ)")) {
                // scale so the shorter side fills the canvas
                let (cw, ch) = (pw, ph);
                if let Src::Media(m) = &c.src {
                    let (w, h) = (m.w.max(1) as f32, m.h.max(1) as f32);
                    let fit = (cw / w).min(ch / h);
                    let fill = (cw / w).max(ch / h);
                    c.anim_mut("scale").set(lt, fill / fit * 100.0, tol);
                }
            }
            if small(ui, t!("ภาพซ้อนมุมขวาล่าง")) {
                c.anim_mut("scale").set(lt, 32.0, tol);
                c.anim_mut("x").set(lt, 30.0, tol);
                c.anim_mut("y").set(lt, 28.0, tol);
            }
        });
        let c = self.adv.p.clip_mut(id).unwrap();
        heading(ui, "crop", t!("ครอป"));
        for p in ["crop_l", "crop_r", "crop_t", "crop_b"] {
            acts.extend(kf_row(ui, c, p, lt, tol));
        }
        heading(ui, "layers", t!("การซ้อนภาพ"));
        ui.horizontal(|ui| {
            row_label(ui, t!("โหมดผสม"));
            egui::ComboBox::from_id_salt("blend").selected_text(tr(c.blend.label())).show_ui(ui, |ui| {
                for b in Blend::ALL {
                    ui.selectable_value(&mut c.blend, b, tr(b.label()));
                }
            });
        });
        let maxf = (c.len() as f32 / 2.0).max(0.05);
        slider_row(ui, t!("เฟดเข้า"), &mut c.fade_in, 0.0..=maxf.min(10.0), " s", 2);
        slider_row(ui, t!("เฟดออก"), &mut c.fade_out, 0.0..=maxf.min(10.0), " s", 2);
        heading(ui, "trans", t!("ทรานสิชันเข้าคลิปนี้"));
        let mut on = c.trans_in.is_some();
        if check(ui, &mut on, t!("ใช้ทรานสิชันจากคลิปก่อนหน้า")).changed() {
            c.trans_in = if on { Some(Trans::default()) } else { None };
        }
        if let Some(tn) = &mut c.trans_in {
            egui::ComboBox::from_id_salt("trk").width(ui.available_width() - 8.0).selected_text(tr(tn.kind.label())).show_ui(ui, |ui| {
                for k in TransKind::ALL {
                    ui.selectable_value(&mut tn.kind, k, tr(k.label()));
                }
            });
            slider_row(ui, t!("ความยาว"), &mut tn.dur, 0.1..=5.0, " s", 2);
            slider_row(ui, t!("ขอบนุ่ม"), &mut tn.soft, 0.0..=0.5, "", 2);
            caption(ui, t!("ทำงานเมื่อคลิปนี้ต่อชิดกับคลิปก่อนหน้าในแทร็กเดียวกัน"));
        }
        heading(ui, "sparkle", t!("แอนิเมชันสำเร็จรูป"));
        ui.horizontal_wrapped(|ui| {
            for p in Preset::ALL {
                if chip(ui, tr(p.label()), false).clicked() {
                    preset = Some(p);
                }
            }
        });
        caption(ui, t!("สร้างคีย์เฟรมให้อัตโนมัติ — ปรับต่อได้ในกราฟคีย์เฟรม (Tab)"));
        if let Some(p) = preset {
            if let Some(c) = self.adv.p.clip_mut(id) {
                presets::apply(c, p);
            }
            self.adv.graph.fit_once = true;
        }
    }

    fn adv_tab_color(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let curve_id = ui.scope_id().with("curve-ch");
        let mut ch: usize = ui.data(|d| d.get_temp(curve_id)).unwrap_or(0);
        let mut pick_lut = false;
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        heading(ui, "sparkle", t!("พรีเซ็ตสี"));
        ui.horizontal_wrapped(|ui| {
            let looks: [(&str, &[(&str, f32)]); 8] = [
                ("ปกติ", &[]),
                ("สดใส", &[("sat", 1.3), ("contrast", 1.1), ("vibrance", 0.3)]),
                ("ภาพยนตร์", &[("contrast", 1.15), ("sat", 0.85), ("lift_b", 0.04), ("gain_r", 0.05), ("gain_g", 0.02)]),
                ("อบอุ่น", &[("temp", 0.5), ("sat", 1.1)]),
                ("เย็น", &[("temp", -0.5), ("tint", 0.1)]),
                ("ขาวดำ", &[("sat", 0.0), ("contrast", 1.2)]),
                ("ซีดวินเทจ", &[("lift_m", 0.08), ("contrast", 0.85), ("sat", 0.7), ("temp", 0.25), ("grain", 0.3)]),
                ("กลางคืน", &[("exposure", -0.8), ("temp", -0.7), ("sat", 0.6), ("contrast", 1.2)]),
            ];
            for (n, vals) in looks {
                if chip(ui, tr(n), false).clicked() {
                    for d in PARAMS.iter().filter(|d| d.group == G_COLOR || d.id == "grain") {
                        if d.id != "lut_mix" {
                            c.anim_mut(d.id).set(lt, d.def, tol);
                        }
                    }
                    for (k, v) in vals {
                        c.anim_mut(k).set(lt, *v, tol);
                    }
                }
            }
        });
        heading(ui, "palette", t!("วงล้อสี (Lift · Gamma · Gain)"));
        ui.horizontal(|ui| {
            acts.extend(wheel(ui, c, "เงามืด (Lift)", "lift", 0.5, lt, tol));
            acts.extend(wheel(ui, c, "ระดับกลาง", "gamma", 1.0, lt, tol));
            acts.extend(wheel(ui, c, "ส่วนสว่าง", "gain", 1.0, lt, tol));
        });
        heading(ui, "drop", t!("ปรับแสงและสี"));
        for p in ["exposure", "contrast", "highlights", "shadows", "sat", "vibrance", "temp", "tint", "hue"] {
            acts.extend(kf_row(ui, c, p, lt, tol));
        }
        heading(ui, "graph", t!("เส้นโค้งสี (Curves)"));
        curves_ui(ui, &mut c.curves, &mut ch);
        ui.data_mut(|d| d.insert_temp(curve_id, ch));
        heading(ui, "layers", "LUT (.cube)");
        ui.horizontal(|ui| {
            if pill(ui, Some("folder"), t!("เลือก LUT"), Kind::Secondary).clicked() {
                pick_lut = true;
            }
            if let Some(l) = &c.lut {
                caption(ui, ellipsize(&l.file_name().unwrap_or_default().to_string_lossy(), 22));
                if icon_btn_sized(ui, "x", t!("เอา LUT ออก"), false, 22.0).clicked() {
                    c.lut = None;
                }
            }
        });
        if c.lut.is_some() {
            acts.extend(kf_row(ui, c, "lut_mix", lt, tol));
        }
        if small(ui, t!("รีเซ็ตสีทั้งหมด")) {
            for d in PARAMS.iter().filter(|d| d.group == G_COLOR) {
                c.p.remove(d.id);
            }
            c.curves = Curves::default();
            c.lut = None;
        }
        if pick_lut {
            if let Some(f) = rfd::FileDialog::new().add_filter("LUT", &["cube"]).pick_file() {
                match super::grade::Lut3::load(&f) {
                    Ok(_) => {
                        if let Some(c) = self.adv.p.clip_mut(id) {
                            c.lut = Some(f);
                        }
                    }
                    Err(e) => self.toast_err(e),
                }
            }
        }
    }

    fn adv_tab_fx(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        heading(ui, "sparkle", t!("เอฟเฟกต์ (ทำคีย์เฟรมได้)"));
        for p in ["blur", "glow", "vignette", "grain", "pixelate", "rgbsplit", "posterize", "shake"] {
            acts.extend(kf_row(ui, c, p, lt, tol));
        }
        heading(ui, "sliders", t!("ฟิลเตอร์ภาพ"));
        slider_row(ui, t!("ความคมชัด"), &mut c.fx.sharpen, 0.0..=3.0, "", 2);
        slider_row(ui, t!("ลดนอยส์"), &mut c.fx.denoise, 0.0..=10.0, "", 1);
        ui.horizontal_wrapped(|ui| {
            check(ui, &mut c.fx.stabilize, t!("กันภาพสั่น"));
            check(ui, &mut c.fx.deflicker, t!("ลดภาพกะพริบ"));
            check(ui, &mut c.fx.gray, t!("ขาวดำ"));
            check(ui, &mut c.fx.sepia, t!("ซีเปีย"));
            check(ui, &mut c.fx.invert, t!("กลับสี"));
            check(ui, &mut c.fx.edges, t!("เส้นขอบ"));
        });
        ui.horizontal(|ui| {
            row_label(ui, t!("กระจก"));
            for (k, l) in [(0u8, t!("ไม่ใช้")), (1, t!("ซ้าย→ขวา")), (2, t!("บน→ล่าง"))] {
                if chip(ui, l, c.fx.mirror == k).clicked() {
                    c.fx.mirror = k;
                }
            }
        });
        caption(ui, t!("กันภาพสั่นใช้ deshake ของ FFmpeg (ทำงานสด) — ภาพจะถูกครอปขอบเล็กน้อย"));
    }

    fn adv_tab_mask(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let ms = self.adv.mask_sel;
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        heading(ui, "mask", t!("มาสก์รูปทรง"));
        let mut new_sel = None;
        ui.horizontal(|ui| {
            if pill(ui, Some("plus"), t!("วงรี"), Kind::Secondary).clicked() {
                c.masks.push(Mask { shape: MaskShape::Ellipse, on: true, ..Default::default() });
                new_sel = Some(c.masks.len() - 1);
            }
            if pill(ui, Some("plus"), t!("สี่เหลี่ยม"), Kind::Secondary).clicked() {
                c.masks.push(Mask { shape: MaskShape::Rect, on: true, ..Default::default() });
                new_sel = Some(c.masks.len() - 1);
            }
        });
        if c.masks.is_empty() {
            caption(ui, t!("ใช้ตัดภาพเป็นวงกลม/สี่เหลี่ยม เบลอหน้า เซ็นเซอร์ป้ายทะเบียน หรือปรับสีเฉพาะจุด — ลากจุดกลางในพรีวิวเพื่อย้าย"));
        }
        let mut remove = None;
        for i in 0..c.masks.len() {
            let sel = i == ms;
            ui.horizontal(|ui| {
                if chip(ui, &format!("{} {}", tr("มาสก์"), i + 1), sel).clicked() {
                    new_sel = Some(i);
                }
                let m = &mut c.masks[i];
                check(ui, &mut m.on, t!("ใช้"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn_sized(ui, "trash", t!("ลบมาสก์"), false, 22.0).clicked() {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            c.masks.remove(i);
            // shift the keyed values of later masks down
            let keys: Vec<String> = c.p.keys().filter(|k| k.starts_with('m') && k.contains('.')).cloned().collect();
            let mut moved = vec![];
            for k in keys {
                let (mi, rest) = k.split_once('.').unwrap();
                let Ok(n) = mi[1..].parse::<usize>() else { continue };
                let an = c.p.remove(&k).unwrap();
                if n > i {
                    moved.push((format!("m{}.{rest}", n - 1), an));
                } else if n < i {
                    moved.push((k.clone(), an));
                }
            }
            c.p.extend(moved);
            new_sel = Some(i.saturating_sub(1));
        }
        if let Some(m) = c.masks.get_mut(ms) {
            ui.horizontal(|ui| {
                row_label(ui, t!("ใช้ทำ"));
                egui::ComboBox::from_id_salt("mmode").selected_text(tr(m.mode.label())).show_ui(ui, |ui| {
                    for k in MaskMode::ALL {
                        ui.selectable_value(&mut m.mode, k, tr(k.label()));
                    }
                });
            });
            ui.horizontal(|ui| {
                for (s, l) in [(MaskShape::Ellipse, t!("วงรี")), (MaskShape::Rect, t!("สี่เหลี่ยม"))] {
                    if chip(ui, l, m.shape == s).clicked() {
                        m.shape = s;
                    }
                }
                check(ui, &mut m.invert, t!("กลับด้าน"));
            });
            for d in MASK_PARAMS {
                acts.extend(kf_row(ui, c, &format!("m{ms}.{}", d.id), lt, tol));
            }
            caption(ui, t!("ทำคีย์เฟรมตำแหน่งมาสก์เพื่อให้ตามวัตถุที่เคลื่อนที่"));
        }
        if let Some(s) = new_sel {
            self.adv.mask_sel = s;
        }
    }

    fn adv_tab_key(&mut self, ui: &mut Ui, id: u64) {
        let running = self.adv.matte_job.lock().unwrap().running;
        let frac = self.adv.matte_job.lock().unwrap().frac;
        let mut auto = false;
        let mut start_ai = false;
        let picking = self.adv.picking;
        let busy = self.key_busy;
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        if c.media().is_none_or(|m| !m.has_video) {
            caption(ui, t!("ลบพื้นหลังได้เฉพาะคลิปวิดีโอหรือรูปภาพ"));
            return;
        }
        heading(ui, "wand", t!("วิธีลบพื้นหลัง"));
        let before = c.key.mode;
        ui.horizontal(|ui| {
            for (m, l) in [(KeyMode::None, t!("ไม่ลบ")), (KeyMode::Chroma, t!("ฉากเขียว/สีเดียว")), (KeyMode::Ai, t!("AI ตัดคน"))] {
                if chip(ui, l, c.key.mode == m).clicked() {
                    c.key.mode = m;
                }
            }
        });
        if c.key.mode == KeyMode::Chroma && before != KeyMode::Chroma && !c.key.picked {
            auto = true;
        }
        let mut new_pick = picking;
        match c.key.mode {
            KeyMode::None => {
                caption(ui, t!("วางพื้นหลังใหม่ (ภาพ/วิดีโอ/สี) ไว้ในแทร็กด้านล่างของคลิปนี้"));
            }
            KeyMode::Chroma => {
                ui.horizontal(|ui| {
                    row_label(ui, t!("สีที่จะลบ"));
                    if color_btn(ui, &mut c.key.color) {
                        c.key.picked = true;
                    }
                    if pill(ui, Some("drop"), t!("ดูดสีจากภาพ"), if picking { Kind::Primary } else { Kind::Secondary }).clicked() {
                        new_pick = !picking;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, Some("sparkle"), if busy { t!("กำลังหาสี…") } else { t!("หาสีฉากอัตโนมัติ") }, Kind::Ghost).clicked() && !busy {
                        auto = true;
                    }
                    for (l, col) in [(t!("เขียว"), [52u8, 177, 77]), (t!("ฟ้า"), [0, 71, 187]), (t!("ขาว"), [255, 255, 255]), (t!("ดำ"), [0, 0, 0])] {
                        if chip(ui, l, c.key.color == col).clicked() {
                            c.key.color = col;
                            c.key.picked = true;
                        }
                    }
                });
                slider_row(ui, t!("ความใกล้สี"), &mut c.key.tol, 0.0..=1.0, "", 2);
                slider_row(ui, t!("ขอบนุ่ม"), &mut c.key.soft, 0.0..=1.0, "", 2);
                check(ui, &mut c.key.despill, t!("ลบสีเขียว/ฟ้าที่สะท้อนบนตัวแบบ"));
                if c.key.despill {
                    slider_row(ui, t!("ความแรง"), &mut c.key.spill, 0.0..=1.0, "", 2);
                }
                if picking {
                    caption(ui, t!("คลิกบนพรีวิวเพื่อเลือกสีพื้นหลัง (Esc = ยกเลิก)"));
                }
                caption(ui, t!("ตัวแบบมีรูโหว่ → ลด \"ความใกล้สี\" · พื้นหลังเหลือเป็นจุด → เพิ่ม · ขอบแข็ง → เพิ่ม \"ขอบนุ่ม\""));
            }
            KeyMode::Ai => {
                caption(ui, t!("ใช้โมเดล Robust Video Matting ตัดคนออกจากพื้นหลังทีละเฟรม ประมวลผลครั้งเดียวแล้วพรีวิวได้ทันที"));
                if running && self.adv.matte_clip == Some(id) {
                    ui.label(t!("กำลังประมวลผล {}%", (frac * 100.0).round()));
                    let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
                    meter(ui.painter(), rr, frac);
                    if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                        self.adv.matte_job.lock().unwrap().cancel = true;
                    }
                } else {
                    let stale = c.key.matte.is_some() && (c.inp < c.key.matte_in - 0.01 || c.out > c.key.matte_out + 0.01);
                    if c.key.matte.is_some() {
                        ui.label(egui::RichText::new(if stale { t!("ช่วงคลิปเปลี่ยนไป — ประมวลผลใหม่อีกครั้ง") } else { t!("✓ ลบพื้นหลังแล้ว") }).color(if stale { DANGER } else { OK }));
                    }
                    ui.horizontal(|ui| {
                        let can = c.media().is_some_and(|m| !m.is_image) && !running;
                        ui.add_enabled_ui(can, |ui| {
                            if pill(ui, Some("wand"), if c.key.matte.is_some() { t!("ประมวลผลใหม่") } else { t!("เริ่มลบพื้นหลังด้วย AI") }, Kind::Primary).clicked() {
                                start_ai = true;
                            }
                        });
                        if c.key.matte.is_some() && pill(ui, Some("trash"), t!("ล้างผล"), Kind::Ghost).clicked() {
                            c.key.matte = None;
                        }
                    });
                    caption(ui, t!("ความยาวยิ่งมากยิ่งใช้เวลานาน — แนะนำให้ตัดช่วงก่อน"));
                }
            }
        };
        if new_pick != picking {
            self.adv.picking = new_pick;
        }
        let c = self.adv.p.clip(id).cloned().unwrap();
        if auto {
            if let Some(m) = c.media().cloned() {
                self.key_busy = true;
                let tx = self.tx.clone();
                let src_t = c.src_time(self.adv.local_t());
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let (w, h) = (320u32, ((320.0 * m.h.max(1) as f32 / m.w.max(1) as f32) as u32).max(8));
                    let col = crate::media::grab_vf(&m.path, src_t, m.is_image, "", w, h).and_then(|px| crate::media::detect_screen(&px, w, h));
                    let _ = tx.send(crate::Msg::KeyColor(c.id, col, false));
                    ctx.request_repaint();
                });
            }
        }
        if start_ai {
            if let Some(m) = c.media() {
                let tmp = crate::project::Clip { id: c.id, media: m.clone(), inp: c.inp, out: c.out, ..Default::default() };
                self.adv.matte_clip = Some(id);
                matte::process(&tmp, self.adv.matte_job.clone(), self.gpu.clone(), ui.ctx().clone());
            }
        }
    }

    fn adv_tab_audio(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let mut detach = false;
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        if !c.has_audio() {
            caption(ui, t!("คลิปนี้ไม่มีเสียง"));
            return;
        }
        heading(ui, "vol", t!("เสียงของคลิป"));
        for p in ["vol", "pan"] {
            acts.extend(kf_row(ui, c, p, lt, tol));
        }
        check(ui, &mut c.mute, t!("ปิดเสียงคลิปนี้"));
        let maxf = (c.len() as f32 / 2.0).max(0.05);
        slider_row(ui, t!("เฟดเข้า"), &mut c.fade_in, 0.0..=maxf.min(10.0), " s", 2);
        slider_row(ui, t!("เฟดออก"), &mut c.fade_out, 0.0..=maxf.min(10.0), " s", 2);
        ui.horizontal_wrapped(|ui| {
            if small(ui, t!("ค่อย ๆ เบาลงช่วงนี้ (ducking)")) {
                // dip the volume around the playhead: 100 → 30 → 100 over 2 s
                let a = c.anim_mut("vol");
                let base = a.eval(lt);
                for (dt, f) in [(-0.6, 1.0), (-0.2, 0.3), (1.4, 0.3), (1.8, 1.0)] {
                    let t = (lt + dt).max(0.0);
                    a.add_key(t, base * f);
                }
            }
            if c.has_video() && small(ui, t!("แยกเสียงไปแทร็กเสียง")) {
                detach = true;
            }
        });
        caption(ui, t!("เส้นสีส้มบนคลิปในแทร็กเสียง = ระดับเสียงตามเวลา"));
        if detach {
            self.adv.detach_audio();
        }
        if let Some((ti, _)) = self.adv.p.find(id) {
            let tr = &mut self.adv.p.tracks[ti];
            heading(ui, "music", &format!("{} {}", t!("แทร็ก"), tr.name));
            slider_row(ui, t!("ระดับเสียงแทร็ก"), &mut tr.vol, 0.0..=200.0, "%", 0);
        }
    }

    fn adv_tab_speed(&mut self, ui: &mut Ui, id: u64, lt: f64, tol: f64, acts: &mut Vec<RowAct>) {
        let busy = self.adv.rev_busy.contains_key(&id);
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        if c.is_still() {
            caption(ui, t!("ภาพนิ่งปรับความยาวได้โดยลากขอบคลิปในไทม์ไลน์"));
            return;
        }
        heading(ui, "speed", t!("ความเร็ว"));
        acts.extend(kf_row(ui, c, "speed", lt, tol));
        ui.horizontal_wrapped(|ui| {
            for v in [25.0f32, 50.0, 75.0, 100.0, 150.0, 200.0, 400.0] {
                if chip(ui, &format!("{v}%"), !c.speed_animated() && (c.val("speed", 0.0) - v).abs() < 0.5).clicked() {
                    let a = c.anim_mut("speed");
                    a.keys.clear();
                    a.v = v;
                }
            }
        });
        heading(ui, "graph", t!("Speed ramp (เร่ง-ชะลอ)"));
        ui.horizontal_wrapped(|ui| {
            let src_len = c.out - c.inp;
            let ramps: [(&str, &[(f64, f32)]); 4] = [
                ("สโลว์ตรงกลาง", &[(0.0, 100.0), (0.35, 100.0), (0.45, 25.0), (0.65, 25.0), (0.75, 100.0)]),
                ("เร่งขึ้นเรื่อย ๆ", &[(0.0, 100.0), (1.0, 300.0)]),
                ("ชะลอตอนจบ", &[(0.0, 100.0), (0.7, 100.0), (1.0, 20.0)]),
                ("เร็ว-สโลว์-เร็ว", &[(0.0, 250.0), (0.4, 250.0), (0.5, 30.0), (0.6, 30.0), (0.7, 250.0)]),
            ];
            for (n, ks) in ramps {
                if chip(ui, tr(n), false).clicked() {
                    // key times are fractions of the ORIGINAL length; the clip length follows the ramp
                    let a = c.anim_mut("speed");
                    a.keys.clear();
                    for (f, v) in ks {
                        let t = src_len * f;
                        a.add_key(t, *v);
                    }
                    for k in &mut a.keys {
                        k.out = super::anim::EASE_IO.0;
                        k.inn = super::anim::EASE_IO.1;
                    }
                }
            }
        });
        caption(ui, t!("ความยาวคลิปในไทม์ไลน์เปลี่ยนตามความเร็ว · ระหว่างเร่ง-ชะลอ เสียงจะสูง-ต่ำตามความเร็ว"));
        heading(ui, "reverse", t!("เล่นย้อนกลับ"));
        check(ui, &mut c.reverse, t!("เล่นย้อนกลับ (ภาพและเสียง)"));
        if c.reverse && busy {
            caption(ui, t!("กำลังเตรียมคลิปย้อนกลับ…"));
        }
    }

    fn adv_tab_text(&mut self, ui: &mut Ui, id: u64) {
        let Some(c) = self.adv.p.clip_mut(id) else { return };
        let Src::Title(tl) = &mut c.src else {
            caption(ui, t!("แท็บนี้ใช้กับคลิปตัวหนังสือ — กด T หรือปุ่ม T บนไทม์ไลน์เพื่อเพิ่ม"));
            return;
        };
        heading(ui, "text", t!("ตัวหนังสือ"));
        ui.add(egui::TextEdit::multiline(&mut tl.text).desired_rows(3).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            row_label(ui, t!("ฟอนต์"));
            let cur = if tl.font.is_empty() { "IBM Plex Sans Thai".to_string() } else { std::path::Path::new(&tl.font).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() };
            egui::ComboBox::from_id_salt("font").width(ui.available_width() - 8.0).selected_text(cur).height(320.0).show_ui(ui, |ui| {
                if ui.selectable_label(tl.font.is_empty(), "IBM Plex Sans Thai").clicked() {
                    tl.font.clear();
                }
                for (n, p) in fonts() {
                    if ui.selectable_label(&tl.font == p, n).clicked() {
                        tl.font = p.clone();
                    }
                }
            });
        });
        slider_row(ui, t!("ขนาด"), &mut tl.size, 2.0..=40.0, "%", 1);
        ui.horizontal(|ui| {
            row_label(ui, t!("สี"));
            color4_btn(ui, &mut tl.color);
            for (k, l) in [(0u8, t!("ชิดซ้าย")), (1, t!("กลาง")), (2, t!("ชิดขวา"))] {
                if chip(ui, l, tl.align == k).clicked() {
                    tl.align = k;
                }
            }
        });
        slider_row(ui, t!("ขอบตัวอักษร"), &mut tl.outline, 0.0..=10.0, "", 1);
        if tl.outline > 0.0 {
            ui.horizontal(|ui| {
                row_label(ui, t!("สีขอบ"));
                color4_btn(ui, &mut tl.outline_color);
            });
        }
        slider_row(ui, t!("ระยะบรรทัด"), &mut tl.line_gap, -20.0..=100.0, "%", 0);
        ui.horizontal(|ui| {
            check(ui, &mut tl.shadow, t!("เงา"));
            check(ui, &mut tl.boxed, t!("กล่องพื้นหลัง"));
            if tl.boxed {
                color4_btn(ui, &mut tl.box_color);
            }
        });
        caption(ui, t!("ตำแหน่ง ขนาด การเคลื่อนไหว — ใช้แท็บ \"วิดีโอ\" (ลากในพรีวิวได้) · แอนิเมชันสำเร็จรูปอยู่ท้ายแท็บวิดีโอ"));
    }

    fn adv_export_tab(&mut self, ui: &mut Ui) {
        let job = self.adv.job.lock().unwrap().clone();
        let hw = *self.hw.lock().unwrap();
        let mut start = false;
        let a = &mut self.adv;
        heading(ui, "film", t!("โปรเจกต์"));
        ui.horizontal_wrapped(|ui| {
            for (w, h, l) in [(1920u32, 1080u32, "1080p 16:9"), (1080, 1920, "9:16 (Reels/TikTok)"), (1080, 1080, "1:1"), (1080, 1350, "4:5"), (3840, 2160, "4K"), (1280, 720, "720p")] {
                if chip(ui, l, a.p.w == w && a.p.h == h).clicked() {
                    a.p.w = w;
                    a.p.h = h;
                }
            }
        });
        ui.horizontal(|ui| {
            row_label(ui, t!("ขนาดเอง"));
            ui.add(egui::DragValue::new(&mut a.p.w).range(16..=7680).suffix(" px"));
            ui.label("×");
            ui.add(egui::DragValue::new(&mut a.p.h).range(16..=4320).suffix(" px"));
        });
        ui.horizontal_wrapped(|ui| {
            row_label(ui, "FPS");
            for f in [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 60.0] {
                if chip(ui, &format!("{f}"), (a.p.fps - f).abs() < 0.01).clicked() {
                    a.p.fps = f;
                }
            }
        });
        ui.horizontal(|ui| {
            row_label(ui, t!("พื้นหลัง"));
            let mut col = [a.p.bg[0], a.p.bg[1], a.p.bg[2]];
            if color_btn(ui, &mut col) {
                a.p.bg = [col[0], col[1], col[2], a.p.bg[3]];
            }
            let mut tp = a.p.bg[3] == 0;
            if check(ui, &mut tp, t!("โปร่งใส")).changed() {
                a.p.bg[3] = if tp { 0 } else { 255 };
            }
        });
        ui.add_space(4.0);
        heading(ui, "upload", t!("รูปแบบไฟล์"));
        let e = &mut a.p.export;
        egui::ComboBox::from_id_salt("afmt").width(ui.available_width() - 6.0).selected_text(e.fmt.label()).show_ui(ui, |ui| {
            for f in Fmt::ALL {
                ui.selectable_value(&mut e.fmt, f, f.label());
            }
        });
        let fmt = e.fmt;
        if fmt.animated_image() {
            crate::inspector::gif_controls(ui, &mut e.gif, fmt == Fmt::Gif);
            if e.gif.mode != PlayMode::Normal {
                caption(ui, t!("ย้อนกลับ/บูมเมอแรงใช้ได้ในสตูดิโอ GIF — ที่นี่ส่งออกตามไทม์ไลน์"));
            }
        } else if !fmt.audio_only() {
            ui.horizontal_wrapped(|ui| {
                for (hgt, l) in [(0u32, t!("ตามโปรเจกต์")), (2160, "4K"), (1440, "1440p"), (1080, "1080p"), (720, "720p"), (480, "480p")] {
                    if chip(ui, l, e.height == hgt).clicked() {
                        e.height = hgt;
                    }
                }
            });
            let mut q = e.quality as f32;
            if slider_row(ui, t!("คุณภาพ"), &mut q, 10.0..=100.0, "", 0) {
                e.quality = q as u32;
            }
            if matches!(fmt, Fmt::Mp4 | Fmt::Mp4Hevc | Fmt::Webm | Fmt::WebmAlpha) {
                ui.horizontal(|ui| {
                    row_label(ui, t!("ความเร็วเข้ารหัส"));
                    let names = [t!("เร็วสุด"), t!("เร็ว"), t!("สมดุล"), t!("ช้า (เล็กกว่า)"), t!("ช้ามาก")];
                    egui::ComboBox::from_id_salt("apreset").selected_text(names[e.preset.min(4)]).show_ui(ui, |ui| {
                        for (k, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut e.preset, k, *n);
                        }
                    });
                });
            }
            if fmt == Fmt::Mp4 {
                if let Some(Some(enc)) = hw {
                    check(ui, &mut e.hw, &format!("{} ({enc})", t!("เข้ารหัสด้วย GPU")));
                }
            }
        }
        let (ow, oh) = super::export::out_size(&a.p);
        caption(ui, t!("ผลลัพธ์ {} × {} · {} fps", ow, oh, format!("{:.3}", super::export::out_fps(&a.p)).trim_end_matches('0').trim_end_matches('.')));
        if fmt.alpha() && a.p.bg[3] == 255 {
            caption(ui, t!("ต้องการพื้นโปร่งใส? ติ๊ก \"โปร่งใส\" ที่พื้นหลังด้านบน"));
        }
        ui.add_space(8.0);
        if job.running {
            ui.label(egui::RichText::new(t!("กำลังส่งออก {}%", (job.frac * 100.0).round())).font(bold(13.0)));
            let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
            meter(ui.painter(), rr, job.frac);
            if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                a.job.lock().unwrap().cancel = true;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        } else {
            if pill_sized(ui, Some("upload"), t!("ส่งออกเลย"), Kind::Primary, 38.0).on_hover_text("Ctrl+E").clicked() {
                start = true;
            }
            match &job.done {
                Some(Ok(p)) => {
                    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    ui.label(egui::RichText::new(t!("✓ ส่งออกเสร็จ ({})", fmt_bytes(size))).color(OK));
                    caption(ui, ellipsize(&p.to_string_lossy(), 60));
                    ui.horizontal(|ui| {
                        if pill(ui, Some("play"), t!("เปิดดู"), Kind::Secondary).clicked() {
                            let exe = prism_shell::settings::exe_dir().join("prism-player.exe");
                            if exe.exists() && !matches!(fmt, Fmt::Webp | Fmt::Apng) {
                                let _ = std::process::Command::new(exe).arg(p).spawn();
                            } else {
                                let _ = std::process::Command::new("explorer").arg(p).spawn();
                            }
                        }
                        if pill(ui, Some("folder"), t!("เปิดโฟลเดอร์"), Kind::Ghost).clicked() {
                            reveal(p);
                        }
                    });
                }
                Some(Err(e)) if e != "cancel" => {
                    ui.label(egui::RichText::new(t!("ส่งออกไม่สำเร็จ")).color(DANGER));
                    caption(ui, e.clone());
                }
                _ => {}
            }
        }
        if start {
            self.adv_export(None);
        }
    }

    /// pick a file and render the advanced project to it
    pub fn adv_export(&mut self, forced: Option<std::path::PathBuf>) {
        if self.adv.job.lock().unwrap().running {
            return;
        }
        if self.adv.p.duration() <= 0.0 {
            self.toast_err(t!("ยังไม่มีคลิปในไทม์ไลน์"));
            return;
        }
        if self.adv.rev_pending() {
            // the reversed copy is still being made: export by itself when it is ready
            self.adv.pending_export = Some(forced);
            self.toast(t!("กำลังเตรียมคลิปย้อนกลับ — จะส่งออกให้อัตโนมัติเมื่อพร้อม"));
            return;
        }
        self.adv.stop();
        let fmt = self.adv.p.export.fmt;
        let first = self.adv.p.tracks.iter().flat_map(|t| t.clips.iter()).find_map(|c| c.media().map(|m| m.path.clone()));
        let base = first.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "prism".into());
        let mut dlg = rfd::FileDialog::new().add_filter(fmt.label(), &[fmt.ext()]).set_file_name(format!("{base}-adv.{}", fmt.ext()));
        if !self.adv.p.export.dir.is_empty() {
            dlg = dlg.set_directory(&self.adv.p.export.dir);
        } else if let Some(d) = first.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(d);
        }
        let Some(mut out) = forced.or_else(|| dlg.save_file()) else { return };
        if out.extension().is_none() {
            out.set_extension(fmt.ext());
        }
        let reads = self.adv.p.tracks.iter().flat_map(|t| t.clips.iter()).any(|c| {
            c.media().is_some_and(|m| crate::media::same_file(&m.path, &out)) || c.key.matte.as_ref().is_some_and(|m| crate::media::same_file(m, &out)) || c.lut.as_ref().is_some_and(|l| crate::media::same_file(l, &out))
        });
        if reads {
            self.toast_err(t!("ห้ามบันทึกทับไฟล์ต้นฉบับ"));
            return;
        }
        self.adv.p.export.dir = out.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let hw = self.hw.lock().unwrap().flatten();
        let ctx = self.shell_ctx.clone().unwrap();
        self.adv.tab = 8;
        super::export::run(self.adv.p.clone(), out, hw, self.adv.job.clone(), ctx);
    }
}
