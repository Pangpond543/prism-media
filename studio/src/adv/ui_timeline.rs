//! Advanced timeline: track headers, ruler + markers, freely placed clips (move between tracks, trim,
//! snap), transitions, fades, keyframe diamonds, waveforms and volume lines.
use super::model::*;
use super::Drag;
use crate::App;
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use prism_shell::{icons, t, theme::*, widgets::*};

pub const HEAD_W: f32 = 132.0;

impl App {
    pub fn adv_bottom(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let inner = r.shrink2(Vec2::new(12.0, 10.0));
        let tools = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 32.0));
        self.adv_tools(ui, tools);
        let body = Rect::from_min_max(Pos2::new(inner.left(), tools.bottom() + 6.0), inner.max);
        if self.adv.bottom == 1 {
            self.adv_graph(ui, body);
        } else {
            self.adv_timeline(ui, body);
        }
    }

    fn adv_tools(&mut self, ui: &mut Ui, tools: Rect) {
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(tools).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut c;
        ui.spacing_mut().item_spacing.x = 2.0;
        let a = &mut self.adv;
        let mut b = a.bottom as usize;
        if tabs(ui, &mut b, &[t!("ไทม์ไลน์"), t!("กราฟคีย์เฟรม")]) {
            a.bottom = b as u8;
        }
        ui.add_space(8.0);
        ui.add_enabled_ui(!a.undo.is_empty(), |ui| {
            if icon_btn(ui, "undo", t!("เลิกทำ (Ctrl+Z)"), false).clicked() {
                a.undo_redo(false);
            }
        });
        ui.add_enabled_ui(!a.redo.is_empty(), |ui| {
            if icon_btn(ui, "redo", t!("ทำซ้ำ (Ctrl+Y)"), false).clicked() {
                a.undo_redo(true);
            }
        });
        ui.add_space(6.0);
        // auto keyframe: one switch for every value
        let ak = super::anim::auto_key();
        let (kr, kresp) = ui.allocate_exact_size(Vec2::new(if ak { 118.0 } else { 98.0 }, 28.0), Sense::click());
        {
            let pk = ui.painter();
            let fill = if ak { rgba(255, 92, 122, 0.9) } else if kresp.hovered() { hover_fill() } else if dark() { rgba(255, 255, 255, 0.06) } else { rgba(255, 255, 255, 0.5) };
            pk.rect_filled(kr, CornerRadius::same(14), fill);
            if !ak {
                pk.rect_stroke(kr, CornerRadius::same(14), Stroke::new(1.0, ink3().gamma_multiply(0.5)), egui::StrokeKind::Inside);
            }
            let c = Pos2::new(kr.left() + 15.0, kr.center().y);
            let d = 5.5;
            let pts = vec![Pos2::new(c.x, c.y - d), Pos2::new(c.x + d, c.y), Pos2::new(c.x, c.y + d), Pos2::new(c.x - d, c.y)];
            if ak {
                pk.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE));
            } else {
                pk.add(egui::Shape::closed_line(pts, Stroke::new(1.5, GRAD[2])));
            }
            pk.text(Pos2::new(kr.left() + 27.0, kr.center().y), Align2::LEFT_CENTER, if ak { t!("คีย์เฟรมอัตโนมัติ") } else { t!("คีย์เฟรมรวม") }, bold(11.5), if ak { Color32::WHITE } else { ink() });
        }
        if kresp.on_hover_text(t!("เปิด = ปรับค่าอะไรก็ได้ (ตำแหน่ง ขนาด สี เอฟเฟกต์ มาสก์ เสียง…) แล้วใส่คีย์เฟรมที่หัวเล่นให้เอง · Shift+K")).clicked() {
            super::anim::toggle_auto_key();
        }
        if icon_btn(ui, "key", t!("ใส่คีย์เฟรม ตำแหน่ง/ขนาด/หมุน/ความทึบ ที่หัวเล่น (Ctrl+K)"), false).clicked() {
            a.key_params(&["x", "y", "scale", "rot", "opacity"]);
        }
        ui.add_space(6.0);
        if icon_btn(ui, "split", t!("แยกคลิปที่หัวเล่น (S)"), false).clicked() {
            a.split();
        }
        ui.add_enabled_ui(!a.sel.is_empty(), |ui| {
            if icon_btn(ui, "copy", t!("ทำสำเนา (Ctrl+D)"), false).clicked() {
                a.duplicate();
            }
            if icon_btn(ui, "trash", t!("ลบ (Delete) · Shift+Delete = ลบแล้วเลื่อนปิดช่อง"), false).clicked() {
                a.delete_sel(false);
            }
        });
        ui.add_space(6.0);
        if icon_btn(ui, "text", t!("เพิ่มตัวหนังสือ (T)"), false).clicked() {
            a.add_title();
        }
        if icon_btn(ui, "palette", t!("เพิ่มสีพื้น"), false).clicked() {
            a.add_solid([20, 22, 40]);
        }
        if icon_btn(ui, "marker", t!("ปักหมุด (M)"), false).clicked() {
            a.add_marker();
        }
        if icon_btn(ui, "film", t!("เพิ่มแทร็กภาพ"), false).clicked() {
            a.p.add_track(TrackKind::Video);
        }
        if icon_btn(ui, "music", t!("เพิ่มแทร็กเสียง"), false).clicked() {
            a.p.add_track(TrackKind::Audio);
        }
        ui.add_space(6.0);
        if icon_btn(ui, "magnet", t!("ดูดติดขอบ (N)"), a.snap_on).clicked() {
            a.snap_on = !a.snap_on;
        }
        if icon_btn(ui, "loop", t!("เล่นวน"), a.loop_play).clicked() {
            a.loop_play = !a.loop_play;
        }
        ui.add_space(6.0);
        if icon_btn(ui, "zout", t!("ย่อไทม์ไลน์ (Ctrl + ล้อเมาส์ · −)"), false).clicked() {
            a.zoom = (a.zoom / 1.3).max(0.05);
        }
        if icon_btn(ui, "zin", t!("ขยายไทม์ไลน์ (Ctrl + ล้อเมาส์ · +)"), false).clicked() {
            a.zoom = (a.zoom * 1.3).min(1500.0);
        }
        if icon_btn(ui, "fit", t!("พอดีหน้าจอ"), false).clicked() {
            let d = a.p.duration().max(1.0) as f32;
            a.zoom = ((tools.width() - HEAD_W - 40.0) / d).clamp(0.05, 1500.0);
            a.scroll = 0.0;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let n: usize = a.p.tracks.iter().map(|t| t.clips.len()).sum();
            ui.label(egui::RichText::new(format!("{} {}  ·  {}  ·  {}×{} · {:.3} fps", n, prism_shell::i18n::clips(n), fmt_time(a.p.duration(), true), a.p.w, a.p.h, a.p.fps).trim_end_matches('0').to_string()).color(ink2()).size(12.0));
        });
    }

    fn adv_timeline(&mut self, ui: &mut Ui, body: Rect) {
        let ctx = ui.ctx().clone();
        let ruler = Rect::from_min_max(Pos2::new(body.left() + HEAD_W, body.top()), Pos2::new(body.right(), body.top() + 22.0));
        let tracks_r = Rect::from_min_max(Pos2::new(body.left(), ruler.bottom() + 4.0), body.max);
        let lane_x0 = body.left() + HEAD_W;
        let lane_w = body.right() - lane_x0;
        let thumbs = &self.thumbs;
        let a = &mut self.adv;
        let z = a.zoom;
        let dur = a.p.duration();
        let max_scroll = ((dur as f32 + 10.0) * z - lane_w).max(0.0);
        // ---- wheel: Ctrl = zoom at the cursor, Shift = tracks up/down, plain = sideways
        let total_h: f32 = a.p.tracks.iter().map(|t| t.height + 4.0).sum::<f32>() + 32.0;
        let max_v = (total_h - tracks_r.height()).max(0.0);
        if ui.rect_contains_pointer(Rect::from_min_max(ruler.min, body.max)) {
            let (d, zd, ctrl, shift, pos) = ctx.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.ctrl, i.modifiers.shift, i.pointer.hover_pos()));
            let zf = if (zd - 1.0).abs() > 1e-4 { zd } else if ctrl && d.y.abs() > 0.1 { 1.0 + d.y * 0.004 } else { 1.0 };
            if (zf - 1.0).abs() > 1e-4 {
                let px = pos.map(|p| p.x).unwrap_or(lane_x0).max(lane_x0);
                let t_at = (px - lane_x0 + a.scroll) / z;
                let nz = (z * zf).clamp(0.05, 1500.0);
                a.zoom = nz;
                a.scroll = (t_at * nz - (px - lane_x0)).max(0.0);
            } else if shift {
                a.vscroll = (a.vscroll - d.y - d.x).clamp(0.0, max_v);
            } else if (d.x + d.y).abs() > 0.1 {
                a.scroll = (a.scroll - d.x - d.y).clamp(0.0, max_scroll);
            }
        }
        a.scroll = a.scroll.clamp(0.0, max_scroll.max(0.0));
        a.vscroll = a.vscroll.clamp(0.0, max_v);
        let z = a.zoom;
        let s = a.scroll;
        let x_of = |t: f64| lane_x0 + t as f32 * z - s;
        let t_of = |x: f32| ((x - lane_x0 + s) / z) as f64;
        let p = ui.painter_at(Rect::from_min_max(body.min, body.max));
        // ---- ruler
        p.rect_filled(ruler, CornerRadius::same(8), if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.45) });
        let step = [1.0 / 30.0, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0].into_iter().find(|st| st * z as f64 >= 70.0).unwrap_or(1200.0);
        let t0 = (s / z) as f64;
        let t1 = t0 + (lane_w / z) as f64;
        let mut tt = (t0 / step).floor() * step;
        let pr = ui.painter_at(ruler);
        while tt <= t1 + step {
            let x = x_of(tt);
            pr.line_segment([Pos2::new(x, ruler.bottom() - 7.0), Pos2::new(x, ruler.bottom())], Stroke::new(1.0, ink3()));
            pr.text(Pos2::new(x + 3.0, ruler.center().y - 2.0), Align2::LEFT_CENTER, fmt_time(tt, step < 1.0), font(10.5), ink3());
            tt += step;
        }
        // markers on the ruler
        let mut rm_marker = None;
        for (k, m) in a.p.markers.iter().enumerate() {
            let x = x_of(m.t);
            if x < ruler.left() || x > ruler.right() {
                continue;
            }
            let col = DATA[m.color as usize % DATA.len()];
            pr.add(egui::Shape::convex_polygon(vec![Pos2::new(x - 5.0, ruler.top()), Pos2::new(x + 5.0, ruler.top()), Pos2::new(x + 5.0, ruler.top() + 8.0), Pos2::new(x, ruler.top() + 13.0), Pos2::new(x - 5.0, ruler.top() + 8.0)], col, Stroke::NONE));
            let mr = Rect::from_center_size(Pos2::new(x, ruler.top() + 6.0), Vec2::new(12.0, 14.0));
            let resp = ui.interact(mr, ui.scope_id().with(("mk", k)), Sense::click()).on_hover_text(format!("{} · {}", m.name, fmt_time(m.t, true)));
            if resp.secondary_clicked() {
                rm_marker = Some(k);
            }
        }
        if let Some(k) = rm_marker {
            a.p.markers.remove(k);
        }
        let rresp = ui.interact(ruler, ui.scope_id().with("aruler"), Sense::click_and_drag());
        if rresp.clicked() || rresp.dragged() {
            if let Some(pp) = rresp.interact_pointer_pos() {
                let t = a.p.snap_frame(t_of(pp.x).max(0.0));
                a.seek(t);
            }
        }
        // ---- tracks
        let pt = ui.painter_at(tracks_r);
        let mut y = tracks_r.top() - a.vscroll;
        let mut rows: Vec<(usize, Rect)> = vec![];
        for (ti, tr) in a.p.tracks.iter().enumerate() {
            let rr = Rect::from_min_size(Pos2::new(body.left(), y), Vec2::new(body.width(), tr.height));
            rows.push((ti, rr));
            y += tr.height + 4.0;
        }
        let row_of = |py: f32| rows.iter().find(|(_, r)| py >= r.top() - 2.0 && py < r.bottom() + 2.0).map(|(i, _)| *i);
        let ptr = ctx.input(|i| i.pointer.interact_pos());
        let mods = ctx.input(|i| i.modifiers);
        let down = ctx.input(|i| i.pointer.any_down());
        let mut header_act: Option<(usize, u8)> = None;
        // lanes + headers
        for &(ti, rr) in &rows {
            if rr.bottom() < tracks_r.top() || rr.top() > tracks_r.bottom() {
                continue;
            }
            let tr = &a.p.tracks[ti];
            let lane = Rect::from_min_max(Pos2::new(lane_x0, rr.top()), rr.max);
            let base = if tr.kind == TrackKind::Video { rgba(124, 140, 255, if dark() { 0.06 } else { 0.10 }) } else { rgba(63, 207, 164, if dark() { 0.06 } else { 0.10 }) };
            pt.rect_filled(lane, CornerRadius::same(8), if a.sel_track == ti { base.gamma_multiply(1.8) } else { base });
            let head = Rect::from_min_max(rr.min, Pos2::new(lane_x0 - 6.0, rr.bottom()));
            pt.rect_filled(head, CornerRadius::same(10), if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.55) });
            // the whole header selects the track (buttons are registered after it, so they stay on top)
            let hresp = ui.interact(head, ui.scope_id().with(("thn", ti)), Sense::click()).on_hover_text(t!("คลิก = เลือกแทร็ก (คลิปใหม่จะวางที่นี่) · คลิกขวา = เพิ่ม / ย้าย / ลบแทร็ก"));
            if a.sel_track == ti {
                pt.rect_stroke(head, CornerRadius::same(10), Stroke::new(1.5, if tr.kind == TrackKind::Video { ACCENT } else { OK }), egui::StrokeKind::Inside);
            } else if hresp.hovered() {
                pt.rect_filled(head, CornerRadius::same(10), hover_fill());
            }
            pt.text(Pos2::new(head.left() + 8.0, head.top() + 12.0), Align2::LEFT_CENTER, &tr.name, bold(12.0), if tr.kind == TrackKind::Video { ACCENT } else { OK });
            let n_clips = tr.clips.len();
            if n_clips > 0 {
                pt.text(Pos2::new(head.right() - 8.0, head.top() + 12.0), Align2::RIGHT_CENTER, format!("{n_clips}"), font(10.5), ink3());
            }
            // header buttons
            let btns: [(&str, bool, &str, u8); 4] = if tr.kind == TrackKind::Video {
                [(if tr.hide { "eyeoff" } else { "eye" }, tr.hide, t!("ซ่อน / แสดงแทร็ก"), 0), (if tr.mute { "mute" } else { "vol" }, tr.mute, t!("ปิด / เปิดเสียงแทร็ก"), 1), ("solo", tr.solo, t!("ฟังเฉพาะแทร็กนี้"), 2), (if tr.lock { "lock" } else { "unlock" }, tr.lock, t!("ล็อกแทร็ก"), 3)]
            } else {
                [(if tr.mute { "mute" } else { "vol" }, tr.mute, t!("ปิด / เปิดเสียงแทร็ก"), 1), ("solo", tr.solo, t!("ฟังเฉพาะแทร็กนี้"), 2), (if tr.lock { "lock" } else { "unlock" }, tr.lock, t!("ล็อกแทร็ก"), 3), ("", false, "", 9)]
            };
            let by = (head.bottom() - 13.0).max(head.top() + 26.0);
            for (k, (ic, on, tip, code)) in btns.iter().enumerate() {
                if ic.is_empty() {
                    continue;
                }
                let br = Rect::from_center_size(Pos2::new(head.left() + 16.0 + k as f32 * 25.0, by), Vec2::splat(22.0));
                if br.bottom() > head.bottom() + 1.0 {
                    continue;
                }
                let resp = ui.interact(br, ui.scope_id().with(("th", ti, k)), Sense::click()).on_hover_text(*tip);
                if *on {
                    pt.rect_filled(br, CornerRadius::same(7), if *code == 2 { rgba(255, 199, 154, 0.6) } else { rgba(255, 107, 139, 0.35) });
                } else if resp.hovered() {
                    pt.rect_filled(br, CornerRadius::same(7), hover_fill());
                }
                icons::paint(ui, br, ic, 14.0, ink2());
                if resp.clicked() {
                    header_act = Some((ti, *code));
                }
            }
            if hresp.clicked() {
                header_act = Some((ti, 10));
            }
            hresp.context_menu(|ui| {
                if ui.button(t!("เพิ่มแทร็กภาพ")).clicked() {
                    header_act = Some((ti, 20));
                    ui.close();
                }
                if ui.button(t!("เพิ่มแทร็กเสียง")).clicked() {
                    header_act = Some((ti, 21));
                    ui.close();
                }
                if ui.button(t!("ย้ายแทร็กขึ้น")).clicked() {
                    header_act = Some((ti, 22));
                    ui.close();
                }
                if ui.button(t!("ย้ายแทร็กลง")).clicked() {
                    header_act = Some((ti, 23));
                    ui.close();
                }
                if ui.button(t!("ลบแทร็ก")).clicked() {
                    header_act = Some((ti, 24));
                    ui.close();
                }
            });
        }
        // "+ layer" buttons under the last track
        if let Some(&(_, last)) = rows.last() {
            let ar = Rect::from_min_size(Pos2::new(body.left(), last.bottom() + 4.0), Vec2::new(HEAD_W - 6.0, 24.0));
            if ar.top() < tracks_r.bottom() - 4.0 {
                let half = Rect::from_min_size(ar.min, Vec2::new(ar.width() / 2.0 - 2.0, ar.height()));
                for (k, (rr, ic, lab, tip)) in [(half, "film", t!("+ ภาพ"), t!("เพิ่มแทร็กภาพ (เลเยอร์ใหม่อยู่บนสุด)")), (half.translate(Vec2::new(ar.width() / 2.0 + 2.0, 0.0)), "music", t!("+ เสียง"), t!("เพิ่มแทร็กเสียง"))].into_iter().enumerate() {
                    let resp = ui.interact(rr, ui.scope_id().with(("addtr", k)), Sense::click()).on_hover_text(tip);
                    pt.rect_filled(rr, CornerRadius::same(8), if resp.hovered() { hover_fill() } else if dark() { rgba(255, 255, 255, 0.04) } else { rgba(255, 255, 255, 0.4) });
                    pt.rect_stroke(rr, CornerRadius::same(8), Stroke::new(1.0, ink3().gamma_multiply(0.4)), egui::StrokeKind::Inside);
                    icons::paint(ui, Rect::from_center_size(Pos2::new(rr.left() + 13.0, rr.center().y), Vec2::splat(16.0)), ic, 12.0, ink2());
                    pt.text(Pos2::new(rr.left() + 24.0, rr.center().y), Align2::LEFT_CENTER, lab, font(11.0), ink2());
                    if resp.clicked() {
                        header_act = Some((0, 20 + k as u8));
                    }
                }
            }
        }
        if let Some((ti, code)) = header_act {
            let tr = &mut a.p.tracks[ti];
            match code {
                0 => tr.hide = !tr.hide,
                1 => tr.mute = !tr.mute,
                2 => tr.solo = !tr.solo,
                3 => tr.lock = !tr.lock,
                10 => a.sel_track = ti,
                20 | 21 => {
                    let at = a.p.add_track(if code == 20 { TrackKind::Video } else { TrackKind::Audio });
                    a.sel_track = at;
                    if code == 20 {
                        a.vscroll = 0.0;
                    }
                }
                22 | 23 => {
                    let j = if code == 22 { ti.checked_sub(1) } else { Some(ti + 1) };
                    if let Some(j) = j.filter(|j| *j < a.p.tracks.len() && a.p.tracks[*j].kind == a.p.tracks[ti].kind) {
                        a.p.tracks.swap(ti, j);
                    }
                }
                _ => {
                    let same = a.p.tracks.iter().filter(|t| t.kind == a.p.tracks[ti].kind).count();
                    if same > 1 {
                        a.p.tracks.remove(ti);
                        a.sel.retain(|id| a.p.find(*id).is_some());
                        a.sel_track = a.sel_track.min(a.p.tracks.len().saturating_sub(1));
                    } else {
                        a.toast = Some((t!("ต้องมีแทร็กภาพและแทร็กเสียงอย่างน้อยอย่างละหนึ่ง").into(), false));
                    }
                }
            }
        }
        // ---- clips
        let lane_clip = Rect::from_min_max(Pos2::new(lane_x0, tracks_r.top()), tracks_r.max);
        let pc = ui.painter_at(lane_clip);
        let fr = a.fr();
        let tol_px = 8.0;
        let mut clicked_clip: Option<(u64, bool)> = None; // (id, double)
        let mut new_drag: Option<Drag> = None;
        let mut ctx_act: Option<(u64, u8)> = None;
        let mut hovered_any = false;
        let sel_ids = a.sel.clone();
        let primary = a.sel.first().copied();
        // the empty-lane area must be registered BEFORE the clips: egui gives a click to the widget added
        // last, so registering it afterwards swallowed every click on a clip
        let lane_resp = ui.interact(lane_clip, ui.scope_id().with("lanebg"), Sense::click_and_drag());
        let mut trans_boxes: Vec<(u64, Rect, Trans)> = vec![];
        for &(ti, rr) in &rows {
            if rr.bottom() < tracks_r.top() || rr.top() > tracks_r.bottom() {
                continue;
            }
            let tr = &a.p.tracks[ti];
            for (ci, c) in tr.clips.iter().enumerate() {
                let (x0, x1) = (x_of(c.start), x_of(c.end()));
                if x1 < lane_x0 - 10.0 || x0 > body.right() + 10.0 {
                    continue;
                }
                let mut cr = Rect::from_min_max(Pos2::new(x0 + 1.0, rr.top() + 2.0), Pos2::new(x1 - 1.0, rr.bottom() - 2.0));
                if cr.width() < 3.0 {
                    cr = Rect::from_min_max(cr.min, Pos2::new(cr.left() + 3.0, cr.bottom()));
                }
                let selected = sel_ids.contains(&c.id);
                let col = match &c.src {
                    Src::Title(_) => rgb_c(0xc7, 0x9b, 0xff),
                    Src::Solid(k) => Color32::from_rgb(k[0], k[1], k[2]),
                    Src::Media(m) if !m.has_video => rgb_c(0x3f, 0xcf, 0xa4),
                    _ => DATA[(c.label as usize + c.id as usize) % DATA.len()],
                };
                let dim = if c.enabled { 1.0 } else { 0.35 };
                pc.rect_filled(cr, CornerRadius::same(8), col.gamma_multiply((if dark() { 0.5 } else { 0.72 }) * dim));
                // thumbnails / waveform
                let inner = cr.shrink(2.0);
                let pin = ui.painter_at(inner.intersect(lane_clip));
                match &c.src {
                    Src::Media(m) if m.has_video && tr.kind == TrackKind::Video => {
                        if let Some(th) = thumbs.get(&m.path).filter(|v| !v.is_empty()) {
                            let tsz = th[0].size_vec2();
                            let th_h = (inner.height() - 14.0).max(8.0);
                            let tw = (tsz.x / tsz.y * th_h).max(8.0);
                            let mut x = inner.left().max(lane_x0 - tw);
                            while x < inner.right() {
                                let k = if m.is_image { 0 } else { ((c.src_time(t_of(x) - c.start) / m.dur.max(0.01)) * th.len() as f64).floor().clamp(0.0, (th.len() - 1) as f64) as usize };
                                pin.image(th[k].id(), Rect::from_min_size(Pos2::new(x, inner.top()), Vec2::new(tw, th_h)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(0.9 * dim));
                                x += tw;
                            }
                        }
                    }
                    Src::Title(tl) => {
                        pin.text(inner.left_top() + Vec2::new(6.0, 4.0), Align2::LEFT_TOP, format!("T  {}", tl.text.lines().next().unwrap_or("")), bold(12.0), Color32::WHITE);
                    }
                    _ => {}
                }
                if tr.kind == TrackKind::Audio || (c.has_audio() && tr.kind == TrackKind::Video && tr.height > 70.0) {
                    if let Src::Media(m) = &c.src {
                        let path = if c.reverse { c.rev_file.clone().unwrap_or(m.path.clone()) } else { m.path.clone() };
                        let _ = path;
                        if let Some(pk) = a.peaks.get(&m.path).cloned() {
                            let wave = Rect::from_min_max(Pos2::new(inner.left(), inner.top() + inner.height() * if tr.kind == TrackKind::Audio { 0.15 } else { 0.55 }), Pos2::new(inner.right(), inner.bottom() - 12.0));
                            let mid = wave.center().y;
                            let x_a = inner.left().max(lane_x0);
                            let x_b = inner.right().min(body.right());
                            let mut x = x_a;
                            while x < x_b {
                                let lt = t_of(x) - c.start;
                                let st = if c.reverse { c.out - c.src_time(lt) } else { c.src_time(lt) };
                                let i = (st * 100.0) as usize;
                                let v = pk.get(i).copied().unwrap_or(0.0) * (c.val("vol", lt) / 100.0).min(2.0);
                                let hh = (v * wave.height() * 0.5).min(wave.height() * 0.5);
                                pin.line_segment([Pos2::new(x, mid - hh), Pos2::new(x, mid + hh)], Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.75 * dim)));
                                x += 2.0;
                            }
                        } else {
                            let pth = m.path.clone();
                            let _ = &pth;
                        }
                    }
                }
                // volume line on audio clips
                if tr.kind == TrackKind::Audio {
                    let mut pts = vec![];
                    let mut x = inner.left().max(lane_x0);
                    while x <= inner.right().min(body.right()) {
                        let v = c.val("vol", t_of(x) - c.start) / 200.0;
                        pts.push(Pos2::new(x, inner.bottom() - 12.0 - (inner.height() - 14.0) * v.clamp(0.0, 1.0)));
                        x += 4.0;
                    }
                    if pts.len() > 1 {
                        pin.add(egui::Shape::line(pts, Stroke::new(1.5, GRAD[3])));
                    }
                }
                // fades
                let fi = (c.fade_in * z).min(cr.width() / 2.0);
                let fo = (c.fade_out * z).min(cr.width() / 2.0);
                if fi > 1.0 {
                    pin.add(egui::Shape::convex_polygon(vec![cr.left_top(), Pos2::new(cr.left() + fi, cr.top()), cr.left_bottom()], rgba(0, 0, 0, 0.28), Stroke::NONE));
                }
                if fo > 1.0 {
                    pin.add(egui::Shape::convex_polygon(vec![Pos2::new(cr.right() - fo, cr.top()), cr.right_top(), cr.right_bottom()], rgba(0, 0, 0, 0.28), Stroke::NONE));
                }
                // label strip
                let lab = Rect::from_min_max(Pos2::new(cr.left(), cr.bottom() - 13.0), cr.max);
                pin.rect_filled(lab, CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, rgba(20, 24, 50, 0.55));
                let mut tag = String::new();
                let sp = c.val("speed", 0.0);
                if c.speed_animated() {
                    tag.push_str(t!("เร่ง-ชะลอ · "));
                } else if (sp - 100.0).abs() > 0.5 {
                    tag.push_str(&format!("{:.0}% ", sp));
                }
                if c.reverse {
                    tag.push_str(if a.rev_busy.contains_key(&c.id) { t!("ย้อน… · ") } else { t!("ย้อน · ") });
                }
                if c.mute {
                    tag.push_str(t!("ปิดเสียง · "));
                }
                pin.text(Pos2::new(lab.left() + 5.0, lab.center().y), Align2::LEFT_CENTER, format!("{tag}{}  {}", c.display_name(), fmt_time(c.len(), true)), font(10.0), Color32::WHITE);
                // keyframe diamonds (selected clip)
                if selected {
                    let ky = lab.top() - 6.0;
                    for kt in c.key_times() {
                        let kx = x_of(c.start + kt);
                        if kx >= cr.left() - 1.0 && kx <= cr.right() + 1.0 {
                            let d = 4.5;
                            pin.add(egui::Shape::convex_polygon(vec![Pos2::new(kx, ky - d), Pos2::new(kx + d, ky), Pos2::new(kx, ky + d), Pos2::new(kx - d, ky)], GRAD[3], Stroke::new(1.0, Color32::BLACK.gamma_multiply(0.5))));
                        }
                    }
                }
                // transition box
                if let Some(tn) = c.trans_in {
                    if ci > 0 && (tr.clips[ci - 1].end() - c.start).abs() <= fr * 1.01 {
                        let w = (tn.dur * z).max(6.0);
                        let tb = Rect::from_center_size(Pos2::new(x0, rr.center().y - 4.0), Vec2::new(w, (rr.height() * 0.45).max(14.0)));
                        pc.rect_filled(tb, CornerRadius::same(6), rgba(255, 255, 255, 0.82));
                        pc.rect_stroke(tb, CornerRadius::same(6), Stroke::new(1.5, GRAD[1]), egui::StrokeKind::Inside);
                        icons::paint(ui, tb, "trans", 13.0_f32.min(tb.height() - 2.0), GRAD[1]);
                        trans_boxes.push((c.id, tb, tn));
                    }
                }
                if selected {
                    pc.rect_stroke(cr.expand(1.0), CornerRadius::same(9), Stroke::new(if primary == Some(c.id) { 2.5 } else { 1.8 }, GRAD[2]), egui::StrokeKind::Outside);
                }
                if tr.lock {
                    continue;
                }
                // interactions: fade grips, trim edges, body
                let edge_w = 7.0f32.min(cr.width() / 3.0);
                let hl = Rect::from_min_max(cr.left_top(), Pos2::new(cr.left() + edge_w, cr.bottom()));
                let hr = Rect::from_min_max(Pos2::new(cr.right() - edge_w, cr.top()), cr.right_bottom());
                let gin = Rect::from_center_size(Pos2::new(cr.left() + fi.max(6.0), cr.top() + 5.0), Vec2::splat(9.0));
                let gout = Rect::from_center_size(Pos2::new(cr.right() - fo.max(6.0), cr.top() + 5.0), Vec2::splat(9.0));
                let bresp = ui.interact(cr, ui.scope_id().with(("ac", c.id)), Sense::click_and_drag());
                let lresp = ui.interact(hl, ui.scope_id().with(("al", c.id)), Sense::drag());
                let rresp = ui.interact(hr, ui.scope_id().with(("ar", c.id)), Sense::drag());
                let fin = ui.interact(gin, ui.scope_id().with(("fi", c.id)), Sense::drag());
                let fout = ui.interact(gout, ui.scope_id().with(("fo", c.id)), Sense::drag());
                if bresp.hovered() {
                    hovered_any = true;
                    for (g, rr2) in [(&fin, gin), (&fout, gout)] {
                        pc.circle(rr2.center(), 4.0, Color32::WHITE, Stroke::new(1.0, Color32::BLACK.gamma_multiply(0.4)));
                        if g.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Grab);
                        }
                    }
                }
                for (h, left) in [(&lresp, true), (&rresp, false)] {
                    if h.hovered() || h.dragged() {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        pc.rect_filled(if left { hl } else { hr }, CornerRadius::same(4), Color32::WHITE.gamma_multiply(0.8));
                    }
                    if h.drag_started() {
                        new_drag = Some(Drag::Trim { id: c.id, left, start: c.start, inp: c.inp, out: c.out, keys_shift: true });
                        clicked_clip = Some((c.id, false));
                    }
                }
                if fin.drag_started() {
                    new_drag = Some(Drag::Fade { id: c.id, inn: true });
                } else if fout.drag_started() {
                    new_drag = Some(Drag::Fade { id: c.id, inn: false });
                }
                // keyframe diamonds can be dragged in time
                let on_keys = selected && ptr.is_some_and(|pp| (pp.y - (cr.bottom() - 19.0)).abs() < 6.0 && c.key_times().iter().any(|kt| (x_of(c.start + kt) - pp.x).abs() < 6.0));
                if bresp.drag_started() && new_drag.is_none() {
                    if on_keys {
                        let pp = ptr.unwrap();
                        let kt = c.key_times().into_iter().min_by(|a2, b2| (x_of(c.start + a2) - pp.x).abs().total_cmp(&(x_of(c.start + b2) - pp.x).abs())).unwrap_or(0.0);
                        let orig: Vec<(String, usize, f64)> = c.p.iter().flat_map(|(id, an)| an.keys.iter().enumerate().filter(|(_, k)| (k.t - kt).abs() < 1e-4).map(move |(i, k)| (id.clone(), i, k.t))).collect();
                        new_drag = Some(Drag::Keys { id: c.id, t0: kt, orig });
                    } else {
                        let ids = if selected { sel_ids.clone() } else { vec![c.id] };
                        let grab = ptr.map(|pp| t_of(pp.x) - c.start).unwrap_or(0.0);
                        let orig = ids.iter().filter_map(|id| a.p.find(*id).map(|(t2, _)| (*id, t2, a.p.clip(*id).unwrap().start))).collect();
                        new_drag = Some(Drag::Move { ids, primary: c.id, grab, track0: ti, orig });
                        if !selected {
                            clicked_clip = Some((c.id, false));
                        }
                    }
                }
                if bresp.double_clicked() {
                    clicked_clip = Some((c.id, true));
                } else if bresp.clicked() {
                    clicked_clip = Some((c.id, false));
                }
                bresp.context_menu(|ui| {
                    let items: [(u8, &str); 12] = [
                        (1, t!("แยกที่หัวเล่น (S)")),
                        (2, t!("ทำสำเนา (Ctrl+D)")),
                        (3, t!("คัดลอก (Ctrl+C)")),
                        (4, t!("ลบ (Delete)")),
                        (5, t!("ลบแล้วเลื่อนปิดช่อง (Shift+Delete)")),
                        (6, t!("ใส่ทรานสิชันจางซ้อน")),
                        (7, t!("แยกเสียงไปแทร็กเสียง")),
                        (8, t!("เล่นย้อนกลับ เปิด/ปิด")),
                        (9, t!("ปิด / เปิดคลิป")),
                        (10, t!("ปิด / เปิดเสียงคลิป")),
                        (11, t!("ไปที่ต้นคลิป")),
                        (12, t!("ไปที่ท้ายคลิป")),
                    ];
                    for (k, l) in items {
                        if ui.button(l).clicked() {
                            ctx_act = Some((c.id, k));
                            ui.close();
                        }
                    }
                });
            }
        }
        // empty lane click / band select (lane_resp was registered before the clips so they sit on top of it)
        if lane_resp.clicked() && !hovered_any {
            if let Some(pp) = lane_resp.interact_pointer_pos() {
                a.sel.clear();
                if let Some(ti) = row_of(pp.y) {
                    a.sel_track = ti;
                }
                let t = a.p.snap_frame(t_of(pp.x).max(0.0));
                a.seek(t);
            }
        }
        if lane_resp.drag_started() && new_drag.is_none() && !hovered_any {
            if let Some(pp) = lane_resp.interact_pointer_pos() {
                new_drag = Some(Drag::Band { t: t_of(pp.x), y: pp.y });
            }
        }
        // transition boxes on top of both clips they join
        for (id, tb, tn) in trans_boxes {
            let resp = ui.interact(tb, ui.scope_id().with(("trn", id)), Sense::click_and_drag()).on_hover_text(format!("{} · {:.2} s", prism_shell::i18n::tr(tn.kind.label()), tn.dur));
            if resp.clicked() {
                clicked_clip = Some((id, false));
                a.tab = 0;
            }
            if resp.drag_started() {
                new_drag = Some(Drag::Trans { id, d0: tn.dur });
            }
            if resp.secondary_clicked() {
                ctx_act = Some((id, 30));
            }
        }
        if let Some((id, dbl)) = clicked_clip {
            if mods.ctrl {
                if let Some(i) = a.sel.iter().position(|x| *x == id) {
                    a.sel.remove(i);
                } else {
                    a.sel.push(id);
                }
            } else if mods.shift {
                if !a.sel.contains(&id) {
                    a.sel.push(id);
                }
            } else if !a.sel.contains(&id) || dbl || new_drag.is_none() {
                // keep a multi-selection when the press starts a drag
                if !(new_drag.is_some() && a.sel.contains(&id)) {
                    a.sel = vec![id];
                }
            }
            // the clicked clip becomes the primary (inspector shows it)
            if let Some(i) = a.sel.iter().position(|x| *x == id) {
                let v = a.sel.remove(i);
                a.sel.insert(0, v);
            }
            if let Some((ti, _)) = a.p.find(id) {
                a.sel_track = ti;
            }
            if dbl {
                a.tab = 0;
            }
        }
        if let Some(d) = new_drag {
            a.drag = Some(d);
        }
        // ---- apply drags while the button is held
        if let Some(d) = a.drag.clone() {
            let pp = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
            let origin = ctx.input(|i| i.pointer.press_origin());
            if let Some(pp) = pp {
                let tnow = t_of(pp.x);
                // snap targets
                let snap_pts: Vec<f64> = if a.snap_on {
                    let mut v: Vec<f64> = a.p.tracks.iter().flat_map(|t| t.clips.iter().filter(|c| !matches!(&d, Drag::Move { ids, .. } if ids.contains(&c.id))).flat_map(|c| [c.start, c.end()])).collect();
                    v.push(a.playhead);
                    v.push(0.0);
                    v.extend(a.p.markers.iter().map(|m| m.t));
                    v
                } else {
                    vec![]
                };
                let snap = |t: f64| -> (f64, Option<f64>) {
                    let best = snap_pts.iter().copied().min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()));
                    match best {
                        Some(b) if ((b - t).abs() as f32) * z < tol_px => (b, Some(b)),
                        _ => (t, None),
                    }
                };
                let mut guide = None;
                match &d {
                    Drag::Move { ids, primary, grab, track0, orig } => {
                        let moved = origin.is_some_and(|o| o.distance(pp) > 4.0);
                        if moved && down {
                            let pc0 = orig.iter().find(|o| o.0 == *primary).map(|o| o.2).unwrap_or(0.0);
                            let mut ns = (tnow - grab).max(0.0);
                            let len = a.p.clip(*primary).map(|c| c.len()).unwrap_or(0.0);
                            // snap the start or the end, whichever is closer
                            let (s1, g1) = snap(ns);
                            let (e1, g2) = snap(ns + len);
                            if g1.is_some() && (g2.is_none() || (s1 - ns).abs() <= (e1 - ns - len).abs()) {
                                ns = s1;
                                guide = g1;
                            } else if g2.is_some() {
                                ns = e1 - len;
                                guide = g2;
                            }
                            ns = a.p.snap_frame(ns);
                            let dt = ns - pc0;
                            let dtrack = row_of(pp.y).map(|r| r as i64 - *track0 as i64).unwrap_or(0);
                            // all clips move together; each stays on a track of its own kind
                            let mut ok = true;
                            let mut plan = vec![];
                            for (id, t_orig, st) in orig {
                                let kind = a.p.tracks[*t_orig].kind;
                                let nt = (*t_orig as i64 + dtrack).clamp(0, a.p.tracks.len() as i64 - 1) as usize;
                                let nt = if a.p.tracks[nt].kind == kind && !a.p.tracks[nt].lock { nt } else { *t_orig };
                                let c = a.p.clip(*id).unwrap();
                                let s2 = (st + dt).max(0.0);
                                if a.p.overlaps(nt, s2, c.len(), ids) {
                                    ok = false;
                                }
                                plan.push((*id, nt, s2));
                            }
                            if ok {
                                for (id, nt, s2) in plan {
                                    let (cur_t, ci) = a.p.find(id).unwrap();
                                    if cur_t != nt {
                                        let mut c = a.p.tracks[cur_t].clips.remove(ci);
                                        c.start = s2;
                                        a.p.tracks[nt].clips.push(c);
                                        a.p.tracks[nt].sort();
                                    } else {
                                        a.p.tracks[cur_t].clips[ci].start = s2;
                                        a.p.tracks[cur_t].sort();
                                    }
                                }
                            }
                        }
                    }
                    Drag::Trim { id, left, start, inp, out, .. } => {
                        if down {
                            if let Some((ti, _)) = a.p.find(*id) {
                                let (prev_end, next_start) = {
                                    let tr = &a.p.tracks[ti];
                                    let pe = tr.clips.iter().filter(|o| o.id != *id && o.end() <= start + 1e-6).map(|o| o.end()).fold(0.0, f64::max);
                                    let c = a.p.clip(*id).unwrap();
                                    let ns = tr.clips.iter().filter(|o| o.id != *id && o.start >= c.start + 1e-6).map(|o| o.start).fold(f64::MAX, f64::min);
                                    (pe, ns)
                                };
                                let c = a.p.clip_mut(*id).unwrap();
                                let sp = if c.is_still() { 1.0 } else { c.const_speed() };
                                let maxd = match &c.src {
                                    Src::Media(m) if !m.is_image => m.dur,
                                    _ => 36000.0,
                                };
                                let (tt, g) = snap(tnow);
                                guide = g;
                                let tt = (tt * 1000.0).round() / 1000.0;
                                if *left {
                                    // move the start; the end stays put
                                    let lo = prev_end.max(*start - inp / sp);
                                    let hi = *start + (out - inp) / sp - fr;
                                    let ns = tt.clamp(lo, hi.max(lo));
                                    let d = ns - c.start;
                                    c.start = ns;
                                    c.inp = (inp + (ns - start) * sp).clamp(0.0, c.out - 0.01);
                                    // keyframes stay with the picture
                                    for an in c.p.values_mut() {
                                        an.shift(-d);
                                    }
                                } else {
                                    let ne = tt.clamp(*start + fr, next_start.min(start + (maxd - inp) / sp));
                                    c.out = (inp + (ne - start) * sp).clamp(c.inp + 0.01, maxd);
                                }
                            }
                        }
                    }
                    Drag::Keys { id, t0, orig } => {
                        if down {
                            if let Some(c) = a.p.clip_mut(*id) {
                                let len = c.len();
                                let nt = (tnow - c.start).clamp(0.0, len);
                                let nt = (nt / fr).round() * fr;
                                let dt = nt - t0;
                                for (pid, i, kt) in orig {
                                    if let Some(an) = c.p.get_mut(pid) {
                                        if let Some(k) = an.keys.get_mut(*i) {
                                            k.t = (kt + dt).max(0.0);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Drag::Fade { id, inn } => {
                        if down {
                            if let Some(c) = a.p.clip_mut(*id) {
                                let len = c.len();
                                if *inn {
                                    c.fade_in = ((tnow - c.start).clamp(0.0, len / 2.0)) as f32;
                                } else {
                                    c.fade_out = ((c.end() - tnow).clamp(0.0, len / 2.0)) as f32;
                                }
                            }
                        }
                    }
                    Drag::Trans { id, d0 } => {
                        if down {
                            if let (Some(o), Some(c)) = (origin, a.p.clip_mut(*id)) {
                                if let Some(tn) = &mut c.trans_in {
                                    tn.dur = (d0 + (pp.x - o.x).abs() * 2.0 / z * (pp.x - o.x).signum()).clamp(0.05, 10.0);
                                }
                            }
                        }
                    }
                    Drag::Band { t: bt, y: by } => {
                        let rect = Rect::from_two_pos(Pos2::new(x_of(*bt), *by), pp);
                        pc.rect_filled(rect, CornerRadius::same(4), rgba(124, 140, 255, 0.15));
                        pc.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, ACCENT), egui::StrokeKind::Inside);
                        if !down {
                            let (ta, tb) = (t_of(rect.left()), t_of(rect.right()));
                            let mut sel = vec![];
                            for &(ti, rr) in &rows {
                                if rr.bottom() < rect.top() || rr.top() > rect.bottom() {
                                    continue;
                                }
                                for c in &a.p.tracks[ti].clips {
                                    if c.end() > ta && c.start < tb {
                                        sel.push(c.id);
                                    }
                                }
                            }
                            if mods.ctrl || mods.shift {
                                for id in sel {
                                    if !a.sel.contains(&id) {
                                        a.sel.push(id);
                                    }
                                }
                            } else {
                                a.sel = sel;
                            }
                        }
                    }
                }
                if let Some(g) = guide {
                    let x = x_of(g);
                    pc.line_segment([Pos2::new(x, tracks_r.top()), Pos2::new(x, tracks_r.bottom())], Stroke::new(1.5, GRAD[3]));
                }
                ctx.request_repaint();
            }
            if !down {
                a.drag = None;
            }
        }
        // ---- context menu actions
        if let Some((id, k)) = ctx_act {
            if !a.sel.contains(&id) {
                a.sel = vec![id];
            }
            match k {
                1 => {
                    a.split();
                }
                2 => a.duplicate(),
                3 => a.copy(false),
                4 => a.delete_sel(false),
                5 => a.delete_sel(true),
                6 => {
                    if let Some(c) = a.p.clip_mut(id) {
                        c.trans_in = Some(Trans::default());
                    }
                }
                7 => a.detach_audio(),
                8 => {
                    if let Some(c) = a.p.clip_mut(id) {
                        c.reverse = !c.reverse;
                    }
                }
                9 => {
                    if let Some(c) = a.p.clip_mut(id) {
                        c.enabled = !c.enabled;
                    }
                }
                10 => {
                    if let Some(c) = a.p.clip_mut(id) {
                        c.mute = !c.mute;
                    }
                }
                11 | 12 => {
                    if let Some(c) = a.p.clip(id) {
                        let t = if k == 11 { c.start } else { c.end() - fr };
                        a.seek(t);
                    }
                }
                30 => {
                    if let Some(c) = a.p.clip_mut(id) {
                        c.trans_in = None;
                    }
                }
                _ => {}
            }
        }
        // ---- markers + playhead over the tracks
        for m in &a.p.markers {
            let x = x_of(m.t);
            if x >= lane_x0 && x <= body.right() {
                pc.line_segment([Pos2::new(x, tracks_r.top()), Pos2::new(x, tracks_r.bottom())], Stroke::new(1.0, DATA[m.color as usize % DATA.len()].gamma_multiply(0.5)));
            }
        }
        let px = x_of(a.playhead);
        if px >= lane_x0 - 2.0 && px <= body.right() + 2.0 {
            p.line_segment([Pos2::new(px, ruler.top()), Pos2::new(px, body.bottom())], Stroke::new(2.0, DANGER));
            p.add(egui::Shape::convex_polygon(vec![Pos2::new(px - 6.0, ruler.top()), Pos2::new(px + 6.0, ruler.top()), Pos2::new(px, ruler.top() + 8.0)], DANGER, Stroke::NONE));
        }
        if a.playing && (px > body.right() - 30.0 || px < lane_x0) {
            a.scroll = ((a.playhead as f32 * z) - lane_w * 0.2).clamp(0.0, max_scroll.max(0.0));
        }
        if a.p.tracks.iter().all(|t| t.clips.is_empty()) {
            pt.text(Pos2::new(lane_x0 + lane_w / 2.0, tracks_r.top() + 40.0), Align2::CENTER_CENTER, t!("ดับเบิลคลิกไฟล์ในคลังสื่อ หรือลากไฟล์มาวาง — คลิปจะวางที่หัวเล่น"), font(12.5), ink3());
        }
    }
}

const fn rgb_c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
