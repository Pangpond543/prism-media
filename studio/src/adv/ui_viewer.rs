//! Viewer of the advanced editor: the rendered canvas, on-screen handles to move / scale / rotate the
//! selected clip (writes keyframes when the value is animated), mask handles, and the transport bar.
use super::engine::{clip_matrix, Aff};
use super::model::*;
use crate::{media, App, Msg};
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use prism_shell::{t, theme::*, widgets::*};

impl App {
    pub fn adv_viewer(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        glass(ui.painter(), r, 22);
        let area = Rect::from_min_max(r.min + Vec2::new(10.0, 10.0), Pos2::new(r.right() - 10.0, r.bottom() - 58.0));
        ui.painter().rect_filled(area, CornerRadius::same(14), video_bg());
        let a = &mut self.adv;
        a.tick();
        let (cw, ch) = a.p.canvas();
        // zoom (Ctrl + wheel) / pan (middle drag or drag empty space when zoomed)
        let resp = ui.interact(area, ui.scope_id().with("adv-view"), Sense::click_and_drag());
        if ui.rect_contains_pointer(area) {
            let (zd, ctrl, wheel, hp) = ctx.input(|i| (i.zoom_delta(), i.modifiers.ctrl, i.smooth_scroll_delta.y, i.pointer.hover_pos()));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && wheel.abs() > 0.1 { 1.0 + wheel * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                let nz = (a.viewer.zoom * zf).clamp(0.1, 8.0);
                if let Some(hp) = hp {
                    let c = area.center() + a.viewer.pan;
                    let rel = hp - c;
                    a.viewer.pan += rel - rel * (nz / a.viewer.zoom);
                }
                a.viewer.zoom = nz;
            }
        }
        let fit = (area.width() / cw as f32).min(area.height() / ch as f32);
        let k = fit * a.viewer.zoom; // screen points per canvas pixel
        let dr = Rect::from_center_size(area.center() + a.viewer.pan, Vec2::new(cw as f32 * k, ch as f32 * k));
        // ask for a frame the size of what's on screen (physical pixels), quality-reduced, ≤ canvas
        let ppp = ctx.pixels_per_point();
        let q = [1.0, 0.5, 0.25][a.viewer.quality.min(2) as usize];
        let shown = dr.intersect(area);
        let _ = shown;
        let s_req = ((dr.width() * ppp / cw as f32).min(1.0) * q).max(0.05);
        let (rw, rh) = (((cw as f32 * s_req) as u32).max(16) & !1, ((ch as f32 * s_req) as u32).max(16) & !1);
        a.request_frame(&ctx, rw, rh);
        let pa = ui.painter_at(area);
        if a.p.bg[3] < 255 {
            let tile = 10.0;
            let vis = dr.intersect(area);
            let mut y = vis.top();
            let mut row = 0;
            while y < vis.bottom() {
                let mut x = vis.left() + if row % 2 == 1 { tile } else { 0.0 };
                while x < vis.right() {
                    pa.rect_filled(Rect::from_min_max(Pos2::new(x, y), Pos2::new((x + tile).min(vis.right()), (y + tile).min(vis.bottom()))), CornerRadius::ZERO, rgba(255, 255, 255, 0.10));
                    x += tile * 2.0;
                }
                y += tile;
                row += 1;
            }
        }
        if let Some(tex) = &a.tex {
            pa.image(tex.id(), dr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        if a.p.tracks.iter().all(|t| t.clips.is_empty()) {
            let c = area.center();
            logo(&pa, c - Vec2::new(0.0, 40.0), 72.0);
            pa.text(c + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, t!("โหมดตัดต่อขั้นสูง"), bold(16.0), Color32::from_rgb(0xee, 0xf1, 0xff));
            pa.text(c + Vec2::new(0.0, 46.0), Align2::CENTER_CENTER, t!("หลายแทร็ก · คีย์เฟรม · กราฟ · ทรานสิชัน · ปรับสี · มาสก์ — เริ่มจากลากไฟล์มาวาง"), font(12.5), rgba(220, 225, 255, 0.7));
        }
        if a.viewer.guides {
            // title-safe / action-safe + thirds
            for (f, al) in [(0.9, 0.35), (0.8, 0.25)] {
                pa.rect_stroke(Rect::from_center_size(dr.center(), dr.size() * f), CornerRadius::ZERO, Stroke::new(1.0, rgba(255, 255, 255, al)), egui::StrokeKind::Middle);
            }
            for i in 1..3 {
                let x = dr.left() + dr.width() * i as f32 / 3.0;
                let y = dr.top() + dr.height() * i as f32 / 3.0;
                pa.line_segment([Pos2::new(x, dr.top()), Pos2::new(x, dr.bottom())], Stroke::new(1.0, rgba(255, 255, 255, 0.15)));
                pa.line_segment([Pos2::new(dr.left(), y), Pos2::new(dr.right(), y)], Stroke::new(1.0, rgba(255, 255, 255, 0.15)));
            }
        }
        if super::anim::auto_key() {
            // recording look: every change writes a keyframe
            pa.rect_stroke(area.shrink(1.0), CornerRadius::same(14), Stroke::new(2.5, rgba(255, 92, 122, 0.95)), egui::StrokeKind::Inside);
            let lr = Rect::from_min_size(area.min + Vec2::new(10.0, 10.0), Vec2::new(150.0, 24.0));
            pa.rect_filled(lr, CornerRadius::same(12), rgba(255, 92, 122, 0.9));
            pa.circle_filled(Pos2::new(lr.left() + 13.0, lr.center().y), 4.0, Color32::WHITE);
            pa.text(Pos2::new(lr.left() + 23.0, lr.center().y), Align2::LEFT_CENTER, t!("คีย์เฟรมอัตโนมัติ"), bold(11.5), Color32::WHITE);
        }
        // ---- handles for the selected clip under the playhead
        let ph = a.playhead;
        let to_scr = |x: f32, y: f32| Pos2::new(dr.left() + x * k, dr.top() + y * k);
        let mut handled = false;
        if let Some(c) = a.primary().cloned() {
            if c.has_video() && ph >= c.start && ph <= c.end() {
                let lt = (ph - c.start).clamp(0.0, c.len());
                let native = match &c.src {
                    Src::Media(m) => (m.w.max(2), m.h.max(2)),
                    _ => (cw, ch),
                };
                let m: Aff = clip_matrix(&c, ph - c.start, native, (cw, ch), (0.0, 0.0, 1.0));
                let (nw, nh) = (native.0 as f32, native.1 as f32);
                let crop = [c.val("crop_l", lt) / 100.0, c.val("crop_r", lt) / 100.0, c.val("crop_t", lt) / 100.0, c.val("crop_b", lt) / 100.0];
                let (u0, u1, v0, v1) = (crop[0] * nw, nw * (1.0 - crop[1]), crop[2] * nh, nh * (1.0 - crop[3]));
                let cor: Vec<Pos2> = [(u0, v0), (u1, v0), (u1, v1), (u0, v1)].iter().map(|(u, v)| {
                    let (x, y) = m.apply(*u, *v);
                    to_scr(x, y)
                }).collect();
                let center = {
                    let (x, y) = m.apply((u0 + u1) / 2.0, (v0 + v1) / 2.0);
                    to_scr(x, y)
                };
                let mask_tab = a.tab == 3 && !c.masks.is_empty();
                if !mask_tab {
                    let pts = cor.clone();
                    pa.add(egui::Shape::closed_line(pts, Stroke::new(1.5, GRAD[2])));
                    for p in &cor {
                        pa.circle(*p, 5.0, Color32::WHITE, Stroke::new(1.5, GRAD[2]));
                    }
                    let top_mid = Pos2::new((cor[0].x + cor[1].x) / 2.0, (cor[0].y + cor[1].y) / 2.0);
                    let up = (top_mid - center).normalized();
                    let rot_h = top_mid + up * 22.0;
                    pa.line_segment([top_mid, rot_h], Stroke::new(1.0, GRAD[2]));
                    pa.circle(rot_h, 5.5, GRAD[2], Stroke::new(1.5, Color32::WHITE));
                    pa.circle(center, 3.0, Color32::WHITE, Stroke::NONE);
                    // start a handle drag
                    if resp.drag_started() && !a.picking {
                        if let Some(pp) = resp.interact_pointer_pos() {
                            let poly_hit = point_in_quad(pp, &cor);
                            let h = if pp.distance(rot_h) < 10.0 {
                                Some(2u8)
                            } else if cor.iter().any(|q| q.distance(pp) < 10.0) {
                                Some(1u8)
                            } else if poly_hit {
                                Some(0u8)
                            } else {
                                None
                            };
                            if let Some(h) = h {
                                a.viewer.drag = Some((h, pp, c.val("x", lt), c.val("y", lt), c.val("scale", lt), c.val("rot", lt)));
                            }
                        }
                    }
                    if let (Some((h, start, x0, y0, s0, r0)), Some(pp)) = (a.viewer.drag, resp.interact_pointer_pos()) {
                        if resp.dragged() {
                            let tol = a.tol();
                            let fine = ctx.input(|i| i.modifiers.shift);
                            if let Some(cm) = a.primary_mut() {
                                match h {
                                    0 => {
                                        let dx = (pp.x - start.x) / k / cw as f32 * 100.0;
                                        let dy = (pp.y - start.y) / k / ch as f32 * 100.0;
                                        let (mut nx, mut ny) = (x0 + dx, y0 + dy);
                                        // snap to the centre lines
                                        if !fine {
                                            if nx.abs() < 1.2 {
                                                nx = 0.0;
                                            }
                                            if ny.abs() < 1.2 {
                                                ny = 0.0;
                                            }
                                        }
                                        cm.anim_mut("x").set(lt, nx, tol);
                                        cm.anim_mut("y").set(lt, ny, tol);
                                    }
                                    1 => {
                                        let d0 = start.distance(center).max(1.0);
                                        let d1 = pp.distance(center);
                                        let ns = (s0 * d1 / d0).clamp(1.0, 2000.0);
                                        cm.anim_mut("scale").set(lt, if fine { ns } else { ns.round() }, tol);
                                    }
                                    _ => {
                                        let a0 = (start - center).angle();
                                        let a1 = (pp - center).angle();
                                        let mut nr = r0 + (a1 - a0).to_degrees();
                                        if !fine {
                                            // snap to 15° steps when close
                                            let st = (nr / 15.0).round() * 15.0;
                                            if (nr - st).abs() < 3.0 {
                                                nr = st;
                                            }
                                        }
                                        cm.anim_mut("rot").set(lt, nr, tol);
                                    }
                                }
                            }
                            handled = true;
                        }
                    }
                } else {
                    // masks of the clip, in its own frame space
                    for (i, mk) in c.masks.iter().enumerate() {
                        let v = |id: &str| c.val(&format!("m{i}.{id}"), lt);
                        let (mcx, mcy, mw, mh, mr) = (v("cx") / 100.0 * nw, v("cy") / 100.0 * nh, v("w") / 100.0 * nw, v("h") / 100.0 * nh, v("rot").to_radians());
                        let (sn, cs) = mr.sin_cos();
                        let mut pts = vec![];
                        let n = if mk.shape == MaskShape::Ellipse { 48 } else { 4 };
                        for j in 0..n {
                            let (lx, ly) = if mk.shape == MaskShape::Ellipse {
                                let an = j as f32 / n as f32 * std::f32::consts::TAU;
                                (an.cos() * mw / 2.0, an.sin() * mh / 2.0)
                            } else {
                                [(-mw / 2.0, -mh / 2.0), (mw / 2.0, -mh / 2.0), (mw / 2.0, mh / 2.0), (-mw / 2.0, mh / 2.0)][j]
                            };
                            // rotate in a square space (aspect-correct)
                            let ax = nw / nh;
                            let (qx, qy) = (lx / ax, ly);
                            let (rx, ry) = (qx * cs - qy * sn, qx * sn + qy * cs);
                            let (x, y) = m.apply(mcx + rx * ax, mcy + ry);
                            pts.push(to_scr(x, y));
                        }
                        let sel = i == a.mask_sel;
                        pa.add(egui::Shape::closed_line(pts, Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { GRAD[3] } else { rgba(255, 255, 255, 0.6) })));
                        let (cx, cy) = m.apply(mcx, mcy);
                        let cp = to_scr(cx, cy);
                        pa.circle(cp, 5.0, if sel { GRAD[3] } else { Color32::WHITE }, Stroke::new(1.0, Color32::BLACK));
                        if resp.drag_started() && sel {
                            if let Some(pp) = resp.interact_pointer_pos() {
                                a.viewer.drag = Some((10, pp, v("cx"), v("cy"), v("w"), v("h")));
                            }
                        }
                    }
                    if let (Some((10, start, x0, y0, _, _)), Some(pp)) = (a.viewer.drag, resp.interact_pointer_pos()) {
                        if resp.dragged() {
                            // screen delta → frame delta (undo the clip transform)
                            let inv = m.inverse();
                            let (sa, sb) = (inv.apply((start.x - dr.left()) / k, (start.y - dr.top()) / k), inv.apply((pp.x - dr.left()) / k, (pp.y - dr.top()) / k));
                            let (du, dv) = ((sb.0 - sa.0) / nw * 100.0, (sb.1 - sa.1) / nh * 100.0);
                            let (mi, tol) = (a.mask_sel, a.tol());
                            if let Some(cm) = a.primary_mut() {
                                cm.anim_mut(&format!("m{mi}.cx")).set(lt, x0 + du, tol);
                                cm.anim_mut(&format!("m{mi}.cy")).set(lt, y0 + dv, tol);
                            }
                            handled = true;
                        }
                    }
                }
                // eyedropper: read the ORIGINAL frame under the cursor (not the keyed preview)
                if a.picking && resp.clicked() {
                    if let (Some(pp), Src::Media(med)) = (resp.interact_pointer_pos(), &c.src) {
                        let (u, v) = m.inverse().apply((pp.x - dr.left()) / k, (pp.y - dr.top()) / k);
                        let (u, v) = (u / nw, v / nh);
                        if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                            let src_t = c.src_time(lt);
                            let path = med.path.clone();
                            let still = med.is_image;
                            let mut vf = vec![];
                            if c.flip_h {
                                vf.push("hflip");
                            }
                            if c.flip_v {
                                vf.push("vflip");
                            }
                            let vf = vf.join(",");
                            let s = (480.0 / nw.max(nh)).min(1.0);
                            let (w, h) = (((nw * s) as u32).max(8), ((nh * s) as u32).max(8));
                            let tx = self.tx.clone();
                            let id = c.id;
                            let ctx2 = ctx.clone();
                            std::thread::spawn(move || {
                                let col = media::grab_vf(&path, src_t, still, &vf, w, h).map(|px| media::avg_rgb(&px, w, h, ((u * w as f32) as u32).min(w - 1), ((v * h as f32) as u32).min(h - 1), 3));
                                let _ = tx.send(Msg::KeyColor(id, col, true));
                                ctx2.request_repaint();
                            });
                            handled = true;
                        }
                    }
                }
            }
        }
        if a.picking {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.drag_stopped() {
            a.viewer.drag = None;
        }
        if !handled {
            if resp.dragged() && a.viewer.drag.is_none() && (a.viewer.zoom > 1.0 || ctx.input(|i| i.pointer.middle_down())) {
                a.viewer.pan += resp.drag_delta();
            }
            if resp.double_clicked() {
                a.viewer.zoom = 1.0;
                a.viewer.pan = Vec2::ZERO;
            } else if resp.clicked() && !a.picking {
                // click on a picture selects its clip (topmost first)
                if let Some(pp) = resp.interact_pointer_pos() {
                    let hit = super::engine::layers_at(&a.p, ph).iter().rev().find_map(|l| {
                        let native = match &l.clip.src {
                            Src::Media(m) => (m.w.max(2), m.h.max(2)),
                            _ => (cw, ch),
                        };
                        let m = clip_matrix(l.clip, l.local, native, (cw, ch), (0.0, 0.0, 1.0));
                        let (u, v) = m.inverse().apply((pp.x - dr.left()) / k, (pp.y - dr.top()) / k);
                        ((0.0..=native.0 as f32).contains(&u) && (0.0..=native.1 as f32).contains(&v)).then_some(l.clip.id)
                    });
                    match hit {
                        Some(id) => a.sel = vec![id],
                        None => a.sel.clear(),
                    }
                }
            }
        }
        if a.playing || a.preview.as_ref().is_some_and(|p| p.busy) {
            ctx.request_repaint();
        }
        // ---- transport
        let tr = Rect::from_min_max(Pos2::new(r.left() + 10.0, r.bottom() - 50.0), Pos2::new(r.right() - 10.0, r.bottom() - 8.0));
        let mut rc = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut rc;
        ui.spacing_mut().item_spacing.x = 2.0;
        let a = &mut self.adv;
        if icon_btn(ui, "prev", t!("ไปต้น (Home)"), false).clicked() {
            a.seek(0.0);
        }
        if icon_btn(ui, "back", t!("ย้อน 1 เฟรม (←)"), false).clicked() {
            a.step(-1);
        }
        if icon_btn_sized(ui, if a.playing { "pause" } else { "play" }, t!("เล่น / หยุด (Space)"), true, 36.0).clicked() {
            a.toggle_play();
        }
        if icon_btn(ui, "fwd", t!("เดินหน้า 1 เฟรม (→)"), false).clicked() {
            a.step(1);
        }
        if icon_btn(ui, "next", t!("ไปท้าย (End)"), false).clicked() {
            a.seek(a.p.duration());
        }
        ui.add_space(8.0);
        let fps = a.p.fps.max(1.0);
        let frames = (a.playhead * fps).round() as u64;
        let tc = format!("{}:{:02}:{:02}:{:02}", frames / (fps.round() as u64 * 3600).max(1), (frames / (fps.round() as u64 * 60).max(1)) % 60, (frames / fps.round().max(1.0) as u64) % 60, frames % fps.round().max(1.0) as u64);
        ui.label(egui::RichText::new(tc).font(bold(13.0)).monospace().color(ink()));
        ui.label(egui::RichText::new(format!("/ {}", fmt_time(a.p.duration(), true))).size(12.0).color(ink3()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // fit ↔ 1:1 pixels (at "fit" already, the button shows real pixels instead of doing nothing)
            let at_fit = (a.viewer.zoom - 1.0).abs() < 1e-3 && a.viewer.pan.length() < 0.5;
            let one = (1.0 / (ppp * fit)).clamp(0.1, 8.0);
            if icon_btn(ui, "fit", if at_fit { t!("ดูขนาดจริง 1:1 (กดอีกครั้ง = พอดีหน้าจอ)") } else { t!("พอดีหน้าจอ (ดับเบิลคลิกที่ภาพ)") }, !at_fit).clicked() {
                a.viewer.zoom = if at_fit { one } else { 1.0 };
                a.viewer.pan = Vec2::ZERO;
            }
            // zoom as a percentage of the canvas' real pixels
            let pct = a.viewer.zoom * fit * ppp * 100.0;
            if ui.add(egui::Label::new(egui::RichText::new(format!("{:.0}%", pct)).size(11.5).color(ink3())).sense(Sense::click())).on_hover_text(t!("ขนาดเทียบพิกเซลจริง · คลิก = พอดีหน้าจอ")).clicked() {
                a.viewer.zoom = 1.0;
                a.viewer.pan = Vec2::ZERO;
            }
            if icon_btn(ui, "grid", t!("เส้นช่วยจัดวาง"), a.viewer.guides).clicked() {
                a.viewer.guides = !a.viewer.guides;
            }
            let ql = [t!("พรีวิวเต็ม"), t!("พรีวิว ½"), t!("พรีวิว ¼")];
            egui::ComboBox::from_id_salt("adv-q").width(84.0).selected_text(ql[a.viewer.quality.min(2) as usize]).show_ui(ui, |ui| {
                for (i, l) in ql.iter().enumerate() {
                    ui.selectable_value(&mut a.viewer.quality, i as u8, *l);
                }
            });
            if a.frame_ms > 0.0 && tr.width() > 620.0 {
                ui.label(egui::RichText::new(format!("{:.0} ms", a.frame_ms)).size(10.5).color(if a.frame_ms > 40.0 { DANGER } else { ink3() })).on_hover_text(t!("เวลาที่ใช้สร้างภาพพรีวิวหนึ่งเฟรม — ถ้าสูง ลองลดคุณภาพพรีวิว"));
            }
        });
    }
}

fn point_in_quad(p: Pos2, q: &[Pos2]) -> bool {
    let mut inside = false;
    let n = q.len();
    for i in 0..n {
        let (a, b) = (q[i], q[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}
