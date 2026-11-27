//! Timeline: ruler, video track with thumbnail strips, audio lane, trim handles, reorder by drag.
use crate::App;
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use prism_shell::{icons, t, theme::*, widgets::*};

impl App {
    pub fn timeline(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let inner = r.shrink2(Vec2::new(14.0, 10.0));
        // tool row
        let tools = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 32.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(tools).layout(egui::Layout::left_to_right(egui::Align::Center)));
        {
            let ui = &mut c;
            ui.spacing_mut().item_spacing.x = 2.0;
            heading(ui, "film", t!("ไทม์ไลน์"));
            ui.add_space(10.0);
            ui.add_enabled_ui(!self.undo.is_empty(), |ui| {
                if icon_btn(ui, "undo", t!("เลิกทำ (Ctrl+Z)"), false).clicked() {
                    self.do_undo_pub(false);
                }
            });
            ui.add_enabled_ui(!self.redo.is_empty(), |ui| {
                if icon_btn(ui, "redo", t!("ทำซ้ำ (Ctrl+Y)"), false).clicked() {
                    self.do_undo_pub(true);
                }
            });
            ui.add_space(8.0);
            if icon_btn(ui, "split", t!("แยกคลิปที่หัวเล่น (S)"), false).clicked() {
                self.split_at_playhead();
            }
            let has = self.sel.is_some();
            ui.add_enabled_ui(has, |ui| {
                if icon_btn(ui, "copy", t!("ทำสำเนาคลิป (Ctrl+D)"), false).clicked() {
                    self.duplicate_sel();
                }
                if icon_btn(ui, "back", t!("เลื่อนคลิปไปซ้าย"), false).clicked() {
                    self.move_sel(-1);
                }
                if icon_btn(ui, "fwd", t!("เลื่อนคลิปไปขวา"), false).clicked() {
                    self.move_sel(1);
                }
                if icon_btn(ui, "trash", t!("ลบคลิป (Delete)"), false).clicked() {
                    self.delete_sel();
                }
            });
            ui.add_space(8.0);
            if icon_btn(ui, "zout", t!("ย่อไทม์ไลน์ (-)"), false).clicked() {
                self.tl_zoom = (self.tl_zoom / 1.3).max(2.0);
            }
            if icon_btn(ui, "zin", t!("ขยายไทม์ไลน์ (+)"), false).clicked() {
                self.tl_zoom = (self.tl_zoom * 1.3).min(800.0);
            }
            if icon_btn(ui, "fit", t!("พอดีหน้าจอ"), false).clicked() {
                self.fit_timeline(inner.width());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(format!("{} {}  ·  {}", self.proj.clips.len(), prism_shell::i18n::clips(self.proj.clips.len()), fmt_time(self.proj.duration(), true))).color(ink2()).size(12.5));
                if let Some(c) = self.sel.and_then(|i| self.proj.clips.get(i)) {
                    let w = ui.available_width() - 8.0;
                    if w > 60.0 {
                        let txt = format!("{}: {} · {}", t!("เลือก"), c.media.name(), fmt_time(c.len(), true));
                        let g = prism_shell::shell::one_line(ui, &txt, font(11.5), ink3(), w);
                        let (r, _) = ui.allocate_exact_size(g.size() + Vec2::new(8.0, 0.0), Sense::hover());
                        ui.painter().galley(r.left_center() - Vec2::new(0.0, g.size().y / 2.0), g, ink3());
                    }
                }
            });
        }
        let ruler = Rect::from_min_size(Pos2::new(inner.left(), tools.bottom() + 6.0), Vec2::new(inner.width(), 22.0));
        let track_h = ((inner.bottom() - ruler.bottom() - 14.0) * 0.68).clamp(46.0, 110.0);
        let vtrack = Rect::from_min_size(Pos2::new(inner.left(), ruler.bottom() + 4.0), Vec2::new(inner.width(), track_h));
        let atrack = Rect::from_min_max(Pos2::new(inner.left(), vtrack.bottom() + 6.0), Pos2::new(inner.right(), inner.bottom()));
        let p = ui.painter_at(Rect::from_min_max(ruler.min, inner.max));
        let z = self.tl_zoom;
        let dur = self.proj.duration();
        let max_scroll = ((dur as f32 * z) - inner.width() + 80.0).max(0.0);
        self.tl_scroll = self.tl_scroll.clamp(0.0, max_scroll);
        let x_of = |t: f64, s: f32| inner.left() + t as f32 * z - s;
        // scroll / zoom
        let area = Rect::from_min_max(ruler.min, inner.max);
        let hover = ui.rect_contains_pointer(area);
        if hover {
            let (d, zd, ctrl, pos) = ui.ctx().input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.ctrl, i.pointer.hover_pos()));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && d.y.abs() > 0.1 { 1.0 + d.y * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                let px = pos.map(|p| p.x).unwrap_or(inner.left());
                let t_at = (px - inner.left() + self.tl_scroll) / z;
                let nz = (z * zf).clamp(2.0, 800.0);
                self.tl_zoom = nz;
                self.tl_scroll = (t_at * nz - (px - inner.left())).max(0.0);
            } else if (d.x + d.y).abs() > 0.1 {
                self.tl_scroll = (self.tl_scroll - d.x - d.y).clamp(0.0, max_scroll);
            }
        }
        let s = self.tl_scroll;
        // ruler ticks
        p.rect_filled(ruler, CornerRadius::same(8), if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.45) });
        let step = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0].into_iter().find(|st| st * z as f64 >= 70.0).unwrap_or(1200.0);
        let t0 = (s / z) as f64;
        let t1 = t0 + (inner.width() / z) as f64;
        let mut tt = (t0 / step).floor() * step;
        while tt <= t1 + step {
            let x = x_of(tt, s);
            if x >= inner.left() - 1.0 {
                p.line_segment([Pos2::new(x, ruler.bottom() - 7.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, ink3()));
                p.text(Pos2::new(x + 3.0, ruler.center().y - 2.0), Align2::LEFT_CENTER, fmt_time(tt, step < 1.0), font(10.5), ink3());
                for k in 1..5 {
                    let xx = x_of(tt + step * k as f64 / 5.0, s);
                    p.line_segment([Pos2::new(xx, ruler.bottom() - 3.0), Pos2::new(xx, ruler.bottom())], Stroke::new(1.0, ink3().gamma_multiply(0.5)));
                }
            }
            tt += step;
        }
        let rresp = ui.interact(ruler, ui.scope_id().with("ruler"), Sense::click_and_drag());
        if rresp.clicked() || rresp.dragged() {
            if let Some(pp) = rresp.interact_pointer_pos() {
                let t = ((pp.x - inner.left() + s) / z) as f64;
                self.seek(t);
            }
        }
        // track backgrounds
        let lane = if dark() { rgba(255, 255, 255, 0.04) } else { rgba(255, 255, 255, 0.35) };
        p.rect_filled(vtrack, CornerRadius::same(12), lane);
        p.rect_filled(atrack, CornerRadius::same(10), lane);
        if self.proj.clips.is_empty() {
            p.text(vtrack.center(), Align2::CENTER_CENTER, t!("ยังไม่มีคลิป — ดับเบิลคลิกไฟล์ในคลังสื่อ หรือลากไฟล์มาวาง"), font(12.5), ink3());
        }
        // clips
        let mut starts = vec![];
        let mut acc = 0.0;
        for c in &self.proj.clips {
            starts.push(acc);
            acc += c.len();
        }
        let mut select = None;
        let mut seek_to = None;
        let ptr = ui.ctx().input(|i| i.pointer.interact_pos());
        for i in 0..self.proj.clips.len() {
            let c = &self.proj.clips[i];
            let x0 = x_of(starts[i], s);
            let x1 = x_of(starts[i] + c.len(), s);
            if x1 < inner.left() - 20.0 || x0 > inner.right() + 20.0 {
                continue;
            }
            let mut cr = Rect::from_min_max(Pos2::new(x0 + 1.0, vtrack.top() + 3.0), Pos2::new(x1 - 1.0, vtrack.bottom() - 3.0));
            if let Some((di, dx)) = self.drag_clip {
                if di == i {
                    cr = cr.translate(Vec2::new(dx, -4.0));
                }
            }
            let selected = self.sel == Some(i);
            let col = DATA[(c.id as usize) % DATA.len()];
            p.rect_filled(cr, CornerRadius::same(10), col.gamma_multiply(if dark() { 0.55 } else { 0.75 }));
            // thumbnails
            if let Some(th) = self.thumbs.get(&c.media.path) {
                if let Some(t0) = th.first() {
                    let tsz = t0.size_vec2();
                    let tw = (tsz.x / tsz.y * (cr.height() - 18.0)).max(8.0);
                    let clipr = cr.shrink2(Vec2::new(2.0, 2.0));
                    let pc = ui.painter_at(clipr.intersect(area));
                    let mut x = clipr.left();
                    while x < clipr.right() {
                        let tsrc = c.inp + ((x - x0) / z) as f64 * c.speed;
                        let k = ((tsrc / c.media.dur.max(0.01)) * th.len() as f64).floor().clamp(0.0, (th.len() - 1) as f64) as usize;
                        let tr = Rect::from_min_size(Pos2::new(x, clipr.top()), Vec2::new(tw, clipr.height() - 16.0));
                        pc.image(th[k].id(), tr, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(0.92));
                        x += tw;
                    }
                }
            } else if !c.media.has_video {
                icons::paint(ui, cr, "audio", 18.0, Color32::WHITE);
            }
            // label strip
            let lab = Rect::from_min_max(Pos2::new(cr.left(), cr.bottom() - 16.0), cr.max);
            p.rect_filled(lab, CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 }, rgba(20, 24, 50, 0.55));
            let mut label = c.media.name();
            if (c.speed - 1.0).abs() > 0.01 {
                label = format!("{:.2}× · {label}", c.speed);
            }
            let fx = [(c.crop.is_some() || c.rotate != 0, "crop"), (!c.color.is_default(), "drop"), (c.key.mode != crate::project::KeyMode::None, "wand"), (!c.texts.is_empty(), "text"), (c.reverse, "reverse")];
            let pc = ui.painter_at(lab.intersect(area));
            let mut lx = lab.left() + 6.0;
            for (on, ic) in fx {
                if on && lx < lab.right() - 14.0 {
                    let t = icons::texture(ui.ctx(), ic, (12.0 * ui.ctx().pixels_per_point()) as u32);
                    pc.image(t.id(), Rect::from_center_size(Pos2::new(lx + 6.0, lab.center().y), Vec2::splat(12.0)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    lx += 15.0;
                }
            }
            pc.text(Pos2::new(lx + 2.0, lab.center().y), Align2::LEFT_CENTER, format!("{label}  {}", fmt_time(c.len(), true)), font(10.5), Color32::WHITE);
            if selected {
                p.rect_stroke(cr.expand(1.5), CornerRadius::same(11), Stroke::new(2.5, GRAD[2]), egui::StrokeKind::Outside);
            }
            // interactions: handles + body
            let hl = Rect::from_min_max(cr.left_top(), Pos2::new(cr.left() + 8.0, cr.bottom()));
            let hr = Rect::from_min_max(Pos2::new(cr.right() - 8.0, cr.top()), cr.right_bottom());
            let body = ui.interact(cr, ui.scope_id().with(("clip", c.id)), Sense::click_and_drag());
            let lh = ui.interact(hl, ui.scope_id().with(("hl", c.id)), Sense::drag());
            let rh = ui.interact(hr, ui.scope_id().with(("hr", c.id)), Sense::drag());
            for (h, left) in [(&lh, true), (&rh, false)] {
                if h.hovered() || h.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    let hr = if left { hl } else { hr };
                    p.rect_filled(hr, CornerRadius::same(4), Color32::WHITE.gamma_multiply(0.85));
                }
                if h.drag_started() {
                    self.trim_drag = Some((i, left, c.inp, c.out));
                    select = Some(i);
                }
            }
            if body.clicked() {
                select = Some(i);
                if let Some(pp) = body.interact_pointer_pos() {
                    seek_to = Some(((pp.x - inner.left() + s) / z) as f64);
                }
            }
            if body.drag_started() && self.trim_drag.is_none() {
                self.drag_clip = Some((i, 0.0));
                select = Some(i);
            }
            let _ = ptr;
        }
        // trim drag
        if let Some((i, left, inp0, out0)) = self.trim_drag {
            let held = ui.ctx().input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()).filter(|_| i.pointer.any_down()).map(|(a, b)| b.x - a.x));
            if let (Some(d), Some(c)) = (held, self.proj.clips.get_mut(i)) {
                let dsrc = (d / z) as f64 * c.speed;
                let maxd = if c.media.is_image { 3600.0 } else { c.media.dur };
                if left {
                    c.inp = (inp0 + dsrc).clamp(0.0, c.out - 0.05);
                    if c.media.is_image {
                        c.inp = 0.0;
                        c.out = (out0 - dsrc).clamp(0.1, maxd);
                    }
                } else {
                    c.out = (out0 + dsrc).clamp(c.inp + 0.05, maxd);
                }
            }
            if !ui.ctx().input(|i| i.pointer.any_down()) {
                self.trim_drag = None;
            }
        }
        // reorder drag
        if let Some((i, _)) = self.drag_clip {
            let (dnow, pos, down) = ui.ctx().input(|inp| (inp.pointer.press_origin().zip(inp.pointer.interact_pos()).filter(|_| inp.pointer.any_down()).map(|(a, b)| b.x - a.x), inp.pointer.latest_pos(), inp.pointer.any_down()));
            let d = dnow.unwrap_or(self.drag_clip.map(|x| x.1).unwrap_or(0.0));
            self.drag_clip = Some((i, d));
            if let Some(pp) = pos {
                let t = ((pp.x - inner.left() + s) / z) as f64;
                let mut target = starts.iter().enumerate().filter(|(k, st)| t > **st + self.proj.clips[*k].len() / 2.0).count();
                if target > i {
                    target -= 1;
                }
                if d.abs() > 6.0 {
                    let x = x_of(if target >= starts.len() { dur } else { starts[target.min(starts.len() - 1)] + if target > i { self.proj.clips[target].len() } else { 0.0 } }, s);
                    p.line_segment([Pos2::new(x, vtrack.top()), Pos2::new(x, vtrack.bottom())], Stroke::new(3.0, GRAD[3]));
                }
                if !down {
                    if d.abs() > 6.0 && target != i && target < self.proj.clips.len() {
                        let c = self.proj.clips.remove(i);
                        self.proj.clips.insert(target, c);
                        self.sel = Some(target);
                    }
                    self.drag_clip = None;
                }
            } else if !down {
                self.drag_clip = None;
            }
        }
        if let Some(i) = select {
            self.sel = Some(i);
        }
        if let Some(t) = seek_to {
            if self.drag_clip.map(|d| d.1.abs() < 3.0).unwrap_or(true) {
                self.seek(t);
            }
        }
        // audio lane: volume level, fades, mute
        for (i, c) in self.proj.clips.iter().enumerate() {
            let x0 = x_of(starts[i], s);
            let x1 = x_of(starts[i] + c.len(), s);
            if x1 < inner.left() || x0 > inner.right() {
                continue;
            }
            let ar = Rect::from_min_max(Pos2::new(x0 + 1.0, atrack.top() + 3.0), Pos2::new(x1 - 1.0, atrack.bottom() - 3.0));
            if !c.media.has_audio || c.media.is_image {
                p.text(ar.left_center() + Vec2::new(6.0, 0.0), Align2::LEFT_CENTER, t!("ไม่มีเสียง"), font(10.5), ink3());
                continue;
            }
            let col = if c.mute { ink3().gamma_multiply(0.4) } else { GRAD[0].gamma_multiply(0.75) };
            let lvl = (c.volume / 2.0).clamp(0.05, 1.0);
            let top = ar.bottom() - ar.height() * lvl;
            let fi = (c.fade_in * z).min(ar.width() / 2.0);
            let fo = (c.fade_out * z).min(ar.width() / 2.0);
            let pts = vec![
                Pos2::new(ar.left(), ar.bottom()),
                Pos2::new(ar.left() + fi, top),
                Pos2::new(ar.right() - fo, top),
                Pos2::new(ar.right(), ar.bottom()),
            ];
            p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            if c.mute {
                icons::paint(ui, Rect::from_center_size(ar.left_center() + Vec2::new(14.0, 0.0), Vec2::splat(14.0)), "mute", 13.0, ink2());
            }
        }
        // playhead
        let px = x_of(self.playhead, s);
        if px >= inner.left() - 2.0 && px <= inner.right() + 2.0 {
            p.line_segment([Pos2::new(px, ruler.top()), Pos2::new(px, inner.bottom())], Stroke::new(2.0, DANGER));
            p.add(egui::Shape::convex_polygon(
                vec![Pos2::new(px - 6.0, ruler.top()), Pos2::new(px + 6.0, ruler.top()), Pos2::new(px, ruler.top() + 8.0)],
                DANGER,
                Stroke::NONE,
            ));
        }
        // keep playhead visible while playing
        if !self.paused && (px > inner.right() - 30.0 || px < inner.left()) {
            self.tl_scroll = ((self.playhead as f32 * z) - inner.width() * 0.2).clamp(0.0, max_scroll.max(0.0));
        }
    }

    pub fn fit_timeline(&mut self, width: f32) {
        let d = self.proj.duration().max(1.0) as f32;
        self.tl_zoom = ((width - 40.0) / d).clamp(2.0, 800.0);
        self.tl_scroll = 0.0;
    }

    pub fn do_undo_pub(&mut self, redo: bool) {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(prev) = from.pop() {
            to.push(self.proj.clips.clone());
            self.proj.clips = prev.clone();
            self.snap = prev;
            if self.sel.is_some_and(|s| s >= self.proj.clips.len()) {
                self.sel = self.proj.clips.len().checked_sub(1);
            }
        }
    }
}
