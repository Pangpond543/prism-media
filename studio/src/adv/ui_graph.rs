//! Curve editor ("กราฟคีย์เฟรม"): every animated value of the selected clip as a curve; drag keys in
//! time and value, drag bézier handles, apply easing presets, add keys by double-click, box-select.
use super::anim::{Interp, BACK, EASE_IN, EASE_IO, EASE_OUT, LINEAR, SHARP};
use super::model::*;
use crate::App;
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use prism_shell::{i18n::tr, t, theme::*, widgets::*};

const LIST_W: f32 = 190.0;

pub fn param_label(id: &str) -> String {
    match id.split_once('.') {
        Some((m, rest)) => format!("{} {} · {}", tr("มาสก์"), m.trim_start_matches('m').parse::<usize>().map(|i| i + 1).unwrap_or(1), def(id).map(|d| tr(d.label)).unwrap_or(rest)),
        None => def(id).map(|d| tr(d.label).to_string()).unwrap_or_else(|| id.to_string()),
    }
}

fn ease_of(k: u8) -> Option<([f32; 2], [f32; 2])> {
    Some(match k {
        0 => LINEAR,
        1 => EASE_IO,
        2 => EASE_IN,
        3 => EASE_OUT,
        4 => BACK,
        5 => SHARP,
        _ => return None,
    })
}

impl App {
    pub fn adv_graph(&mut self, ui: &mut Ui, body: Rect) {
        let ctx = ui.ctx().clone();
        let a = &mut self.adv;
        let Some(pid) = a.sel.first().copied() else {
            ui.painter().text(body.center(), Align2::CENTER_CENTER, t!("เลือกคลิปที่มีคีย์เฟรมเพื่อดูกราฟ — กด ◆ ข้างค่าต่าง ๆ ในแผงด้านขวาเพื่อเริ่มทำคีย์เฟรม"), font(12.5), ink3());
            return;
        };
        let Some(clip) = a.p.clip(pid).cloned() else { return };
        let ids: Vec<String> = clip.animated_ids();
        let list = Rect::from_min_max(body.min, Pos2::new(body.left() + LIST_W, body.bottom()));
        let area = Rect::from_min_max(Pos2::new(list.right() + 8.0, body.top()), body.max);
        // ---- left: params + easing buttons
        let mut lc = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(egui::Layout::top_down(egui::Align::Min)));
        let mut ease_click: Option<u8> = None;
        let mut del = false;
        let mut fit = false;
        egui::ScrollArea::vertical().id_salt("graph-list").auto_shrink([false, false]).show(&mut lc, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(egui::RichText::new(clip.display_name()).font(bold(12.0)).color(ink2()));
            if ids.is_empty() {
                caption(ui, t!("คลิปนี้ยังไม่มีคีย์เฟรม"));
            }
            for (k, id) in ids.iter().enumerate() {
                let mut on = a.graph.show.is_empty() || a.graph.show.contains(id);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, DATA[k % DATA.len()]);
                    if check(ui, &mut on, &param_label(id)).changed() {
                        if a.graph.show.is_empty() {
                            a.graph.show = ids.iter().cloned().collect();
                        }
                        if on {
                            a.graph.show.insert(id.clone());
                        } else {
                            a.graph.show.remove(id);
                        }
                    }
                });
            }
            ui.add_space(6.0);
            caption(ui, t!("ความนุ่มของคีย์ที่เลือก"));
            ui.horizontal_wrapped(|ui| {
                for (k, l) in [(0u8, t!("เส้นตรง")), (1, t!("นุ่มเข้า-ออก")), (2, t!("เร่งขึ้น")), (3, t!("ชะลอลง")), (4, t!("เด้งเกิน")), (5, t!("กระชาก")), (6, t!("ค้าง (Hold)"))] {
                    if chip(ui, l, false).clicked() {
                        ease_click = Some(k);
                    }
                }
            });
            ui.horizontal(|ui| {
                if pill(ui, Some("fit"), t!("พอดี"), Kind::Ghost).clicked() {
                    fit = true;
                }
                if pill(ui, Some("trash"), t!("ลบคีย์"), Kind::Ghost).on_hover_text("Delete").clicked() {
                    del = true;
                }
            });
            caption(ui, t!("ดับเบิลคลิกบนเส้น = เพิ่มคีย์ · ลากคีย์ = เลื่อนเวลา/ค่า · Ctrl + ล้อเมาส์ = ซูม"));
        });
        // ---- graph area
        let p = ui.painter_at(area);
        p.rect_filled(area, CornerRadius::same(10), if dark() { rgba(0, 0, 0, 0.18) } else { rgba(255, 255, 255, 0.5) });
        let len = clip.len();
        let g = &mut a.graph;
        if fit || g.fit_once || g.t_zoom <= 0.0 {
            g.t_zoom = ((area.width() - 40.0) / len.max(0.1) as f32).clamp(5.0, 5000.0);
            g.t_scroll = -20.0;
            g.fit_once = false;
        }
        if ui.rect_contains_pointer(area) {
            let (d, zd, ctrl, pos) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.ctrl, i.pointer.hover_pos()));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && d.y.abs() > 0.1 { 1.0 + d.y * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                let px = pos.map(|p| p.x).unwrap_or(area.left());
                let t_at = (px - area.left() + g.t_scroll) / g.t_zoom;
                g.t_zoom = (g.t_zoom * zf).clamp(5.0, 5000.0);
                g.t_scroll = t_at * g.t_zoom - (px - area.left());
            } else if (d.x + d.y).abs() > 0.1 {
                g.t_scroll -= d.x + d.y;
            }
        }
        let (tz, ts) = (g.t_zoom, g.t_scroll);
        let x_of = |t: f64| area.left() + t as f32 * tz - ts;
        let t_of = |x: f32| ((x - area.left() + ts) / tz) as f64;
        // time grid
        let step = [0.04, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0].into_iter().find(|st| st * tz as f64 >= 60.0).unwrap_or(120.0);
        let mut tt = (t_of(area.left()) / step).floor() * step;
        while x_of(tt) < area.right() {
            let x = x_of(tt);
            p.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.0, ink3().gamma_multiply(0.18)));
            p.text(Pos2::new(x + 3.0, area.bottom() - 10.0), Align2::LEFT_CENTER, fmt_time(tt, true), font(10.0), ink3());
            tt += step;
        }
        // clip range
        for t in [0.0, len] {
            let x = x_of(t);
            p.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.0, ink3().gamma_multiply(0.6)));
        }
        let plot = area.shrink2(Vec2::new(0.0, 18.0));
        let shown: Vec<(usize, String)> = ids.iter().enumerate().filter(|(_, id)| g.show.is_empty() || g.show.contains(*id)).map(|(k, id)| (k, id.clone())).collect();
        // each curve has its own value scale (like DaVinci's normalised view)
        let scale_of = |id: &str| -> (f32, f32) {
            let an = clip.anim(id).unwrap();
            let (mut lo, mut hi) = an.range();
            // include overshoot of the curve itself
            let n = 60;
            for i in 0..=n {
                let v = an.eval(len * i as f64 / n as f64);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if (hi - lo).abs() < 1e-4 {
                let d = def(id).map(|d| (d.max - d.min) * 0.05).unwrap_or(1.0).max(0.01);
                lo -= d;
                hi += d;
            }
            let pad = (hi - lo) * 0.08;
            (lo - pad, hi + pad)
        };
        let y_of = |v: f32, sc: (f32, f32)| plot.bottom() - (v - sc.0) / (sc.1 - sc.0) * plot.height();
        let v_of = |y: f32, sc: (f32, f32)| sc.0 + (plot.bottom() - y) / plot.height() * (sc.1 - sc.0);
        let ptr = ctx.input(|i| i.pointer.interact_pos());
        let mods = ctx.input(|i| i.modifiers);
        let resp = ui.interact(area, ui.scope_id().with("graph"), Sense::click_and_drag());
        // hit test: (param, key, part)
        let mut hit: Option<(String, usize, u8)> = None;
        let mut best = 9.0f32;
        let scales: Vec<(String, (f32, f32))> = shown.iter().map(|(_, id)| (id.clone(), scale_of(id))).collect();
        for (k, id) in &shown {
            let an = clip.anim(id).unwrap();
            let sc = scales.iter().find(|s| &s.0 == id).unwrap().1;
            let col = DATA[*k % DATA.len()];
            // curve
            let mut pts = vec![];
            let (xa, xb) = (area.left().max(x_of(-0.5)), area.right());
            let mut x = xa;
            while x <= xb {
                pts.push(Pos2::new(x, y_of(an.eval(t_of(x)), sc)));
                x += 2.0;
            }
            p.add(egui::Shape::line(pts, Stroke::new(2.0, col)));
            for (i, kf) in an.keys.iter().enumerate() {
                let kp = Pos2::new(x_of(kf.t), y_of(kf.v, sc));
                let selk = g.sel.contains(&(id.clone(), i));
                // handles of selected keys
                if selk {
                    let n = an.keys.len();
                    if i + 1 < n && kf.interp == Interp::Bezier {
                        let b = an.keys[i + 1];
                        let hp = Pos2::new(x_of(kf.t + kf.out[0] as f64 * (b.t - kf.t)), y_of(kf.v + kf.out[1] * (b.v - kf.v), sc));
                        p.line_segment([kp, hp], Stroke::new(1.0, col));
                        p.circle(hp, 4.0, Color32::WHITE, Stroke::new(1.5, col));
                        if let Some(pp) = ptr {
                            if hp.distance(pp) < best {
                                best = hp.distance(pp);
                                hit = Some((id.clone(), i, 1));
                            }
                        }
                    }
                    if i > 0 && an.keys[i - 1].interp == Interp::Bezier {
                        let pa = an.keys[i - 1];
                        let hp = Pos2::new(x_of(pa.t + kf.inn[0] as f64 * (kf.t - pa.t)), y_of(pa.v + kf.inn[1] * (kf.v - pa.v), sc));
                        p.line_segment([kp, hp], Stroke::new(1.0, col));
                        p.circle(hp, 4.0, Color32::WHITE, Stroke::new(1.5, col));
                        if let Some(pp) = ptr {
                            if hp.distance(pp) < best {
                                best = hp.distance(pp);
                                hit = Some((id.clone(), i, 2));
                            }
                        }
                    }
                }
                let d = 5.5;
                let shape = vec![Pos2::new(kp.x, kp.y - d), Pos2::new(kp.x + d, kp.y), Pos2::new(kp.x, kp.y + d), Pos2::new(kp.x - d, kp.y)];
                p.add(egui::Shape::convex_polygon(shape, if selk { Color32::WHITE } else { col }, Stroke::new(1.5, if selk { col } else { Color32::BLACK.gamma_multiply(0.4) })));
                if selk {
                    let dd = def(id);
                    p.text(kp + Vec2::new(8.0, -10.0), Align2::LEFT_BOTTOM, format!("{:.*}{}", dd.map(|d| d.dec).unwrap_or(2), kf.v, dd.map(|d| d.suffix).unwrap_or("")), font(10.5), ink());
                }
                if let Some(pp) = ptr {
                    let dist = kp.distance(pp);
                    if dist < best {
                        best = dist;
                        hit = Some((id.clone(), i, 0));
                    }
                }
            }
        }
        // playhead (clip-local)
        let ph = a.playhead - clip.start;
        let x = x_of(ph);
        if x >= area.left() && x <= area.right() {
            p.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(2.0, DANGER));
        }
        // ---- interaction
        if resp.drag_started() {
            if let Some((id, i, part)) = hit.clone() {
                if part == 0 && !g.sel.contains(&(id.clone(), i)) {
                    if !mods.ctrl && !mods.shift {
                        g.sel.clear();
                    }
                    g.sel.insert((id.clone(), i));
                }
                let kf = clip.anim(&id).unwrap().keys[i];
                g.drag = Some((id, i, part, kf.t, kf.v));
            } else if let Some(pp) = ptr {
                g.band = Some(pp);
            }
        }
        if resp.clicked() {
            match hit.clone() {
                Some((id, i, 0)) => {
                    if mods.ctrl || mods.shift {
                        if !g.sel.remove(&(id.clone(), i)) {
                            g.sel.insert((id, i));
                        }
                    } else {
                        g.sel = [(id.clone(), i)].into();
                    }
                    // jump the playhead to the key
                    let kt = clip.anim(&g.sel.iter().next().unwrap().0).map(|an| an.keys[i].t).unwrap_or(0.0);
                    let st = clip.start;
                    a.seek(st + kt);
                }
                Some(_) => {}
                None => {
                    a.graph.sel.clear();
                    if let Some(pp) = ptr {
                        let st = clip.start;
                        a.seek((st + t_of(pp.x).clamp(0.0, len)).max(0.0));
                    }
                }
            }
        }
        if resp.double_clicked() && hit.is_none() {
            // add a key on the nearest curve at this time
            if let Some(pp) = ptr {
                let t = t_of(pp.x).clamp(0.0, len);
                let near = shown.iter().map(|(_, id)| (id.clone(), (y_of(clip.anim(id).unwrap().eval(t), scales.iter().find(|s| &s.0 == id).unwrap().1) - pp.y).abs())).min_by(|a2, b2| a2.1.total_cmp(&b2.1));
                if let Some((id, _)) = near {
                    if let Some(c) = a.p.clip_mut(pid) {
                        let an = c.anim_mut(&id);
                        let v = an.eval(t);
                        let i = an.add_key(t, v);
                        a.graph.sel = [(id, i)].into();
                    }
                }
            }
        }
        let g = &mut a.graph;
        if let (Some((id, i, part, t0, v0)), Some(pp), Some(o)) = (g.drag.clone(), ptr, ctx.input(|i| i.pointer.press_origin())) {
            let down = ctx.input(|i| i.pointer.any_down());
            if down {
                let sc = scales.iter().find(|s| s.0 == id).map(|s| s.1).unwrap_or((0.0, 1.0));
                let sel: Vec<(String, usize)> = g.sel.iter().cloned().collect();
                if let Some(c) = a.p.clip_mut(pid) {
                    let fr = 1.0 / 240.0;
                    match part {
                        0 => {
                            let dt = ((pp.x - o.x) / tz) as f64;
                            let dv = v_of(pp.y, sc) - v_of(o.y, sc);
                            // Shift = move in time only
                            let shift_only_time = mods.shift;
                            let _ = &sel;
                            if let Some(an) = c.p.get_mut(&id) {
                                if let Some(k) = an.keys.get_mut(i) {
                                    k.t = ((t0 + dt) / fr).round() * fr;
                                    k.t = k.t.max(0.0);
                                    if !shift_only_time {
                                        let d = def(&id);
                                        k.v = (v0 + dv).clamp(d.map(|d| d.min).unwrap_or(f32::MIN), d.map(|d| d.max).unwrap_or(f32::MAX));
                                    }
                                }
                            }
                        }
                        _ => {
                            if let Some(an) = c.p.get_mut(&id) {
                                let n = an.keys.len();
                                let (ka, kb) = if part == 1 { (i, i + 1) } else { (i - 1, i) };
                                if kb < n {
                                    let (a0, b0) = (an.keys[ka], an.keys[kb]);
                                    let span = (b0.t - a0.t).max(1e-6);
                                    let hx = ((t_of(pp.x) - a0.t) / span).clamp(0.0, 1.0) as f32;
                                    let dvv = b0.v - a0.v;
                                    let hy = if dvv.abs() > 1e-6 { (v_of(pp.y, sc) - a0.v) / dvv } else { if part == 1 { a0.out[1] } else { b0.inn[1] } };
                                    if part == 1 {
                                        an.keys[ka].out = [hx, hy.clamp(-3.0, 4.0)];
                                    } else {
                                        an.keys[kb].inn = [hx, hy.clamp(-3.0, 4.0)];
                                    }
                                }
                            }
                        }
                    }
                }
                ctx.request_repaint();
            } else {
                // keep keys sorted after a time drag (selection follows)
                if let Some(c) = a.p.clip_mut(pid) {
                    if let Some(an) = c.p.get_mut(&id) {
                        let moved = an.keys.get(i).copied();
                        an.sort();
                        if let Some(m) = moved {
                            if let Some(ni) = an.keys.iter().position(|k| *k == m) {
                                a.graph.sel.remove(&(id.clone(), i));
                                a.graph.sel.insert((id.clone(), ni));
                            }
                        }
                    }
                }
                a.graph.drag = None;
            }
        }
        let g = &mut a.graph;
        if let Some(b0) = g.band {
            let down = ctx.input(|i| i.pointer.any_down());
            if let Some(pp) = ptr {
                let rect = Rect::from_two_pos(b0, pp);
                p.rect_filled(rect, CornerRadius::same(3), rgba(124, 140, 255, 0.15));
                p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
                if !down {
                    if !mods.ctrl && !mods.shift {
                        g.sel.clear();
                    }
                    for (_, id) in &shown {
                        let sc = scales.iter().find(|s| &s.0 == id).unwrap().1;
                        for (i, kf) in clip.anim(id).unwrap().keys.iter().enumerate() {
                            if rect.contains(Pos2::new(x_of(kf.t), y_of(kf.v, sc))) {
                                g.sel.insert((id.clone(), i));
                            }
                        }
                    }
                    g.band = None;
                }
            } else if !down {
                g.band = None;
            }
        }
        // right-click on a key: easing menu
        let mut menu_ease = None;
        resp.context_menu(|ui| {
            for (k, l) in [(0u8, t!("เส้นตรง")), (1, t!("นุ่มเข้า-ออก")), (2, t!("เร่งขึ้น")), (3, t!("ชะลอลง")), (4, t!("เด้งเกิน")), (5, t!("กระชาก")), (6, t!("ค้าง (Hold)")), (9, t!("ลบคีย์"))] {
                if ui.button(l).clicked() {
                    menu_ease = Some(k);
                    ui.close();
                }
            }
        });
        if resp.secondary_clicked() {
            if let Some((id, i, 0)) = hit.clone() {
                if !a.graph.sel.contains(&(id.clone(), i)) {
                    a.graph.sel = [(id, i)].into();
                }
            }
        }
        if let Some(k) = menu_ease {
            if k == 9 {
                del = true;
            } else {
                ease_click = Some(k);
            }
        }
        let del_key = ctx.input(|i| i.key_pressed(egui::Key::Delete)) && !ctx.egui_wants_keyboard_input() && !a.graph.sel.is_empty();
        if let Some(k) = ease_click {
            let sel: Vec<(String, usize)> = a.graph.sel.iter().cloned().collect();
            if let Some(c) = a.p.clip_mut(pid) {
                for (id, i) in sel {
                    if let Some(an) = c.p.get_mut(&id) {
                        let n = an.keys.len();
                        match ease_of(k) {
                            Some(e) => {
                                if i < n {
                                    an.keys[i].interp = if k == 0 { Interp::Linear } else { Interp::Bezier };
                                    an.keys[i].out = e.0;
                                    if i + 1 < n {
                                        an.keys[i + 1].inn = e.1;
                                    }
                                    // the segment into this key gets the same feel
                                    if i > 0 {
                                        an.keys[i].inn = e.1;
                                    }
                                }
                            }
                            None => {
                                if i < n {
                                    an.keys[i].interp = Interp::Hold;
                                }
                            }
                        }
                    }
                }
            }
        }
        if del || del_key {
            let mut sel: Vec<(String, usize)> = a.graph.sel.iter().cloned().collect();
            sel.sort_by(|x, y| y.1.cmp(&x.1));
            let lt = a.local_t();
            if let Some(c) = a.p.clip_mut(pid) {
                for (id, i) in sel {
                    if let Some(an) = c.p.get_mut(&id) {
                        if i < an.keys.len() {
                            let v = an.eval(lt);
                            an.keys.remove(i);
                            if an.keys.is_empty() {
                                an.v = v;
                            }
                        }
                    }
                }
            }
            a.graph.sel.clear();
        }
    }
}
