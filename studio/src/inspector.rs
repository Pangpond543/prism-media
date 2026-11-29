//! Right-hand inspector: trim/speed, crop/rotate, colour/effects, background removal, text, export.
use crate::project::*;
use crate::{matte, App};
use prism_shell::eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Ui, Vec2};
use prism_shell::{icons, shell::*, t, theme::*, widgets::*};

const TABS: [(&str, &str); 6] = [("cut", "ตัด/ความเร็ว"), ("crop", "ครอป/หมุน"), ("drop", "สี/เอฟเฟกต์"), ("wand", "ลบพื้นหลัง"), ("text", "ข้อความ"), ("upload", "ส่งออก")];

fn tab_grid(ui: &mut Ui, sel: &mut usize) {
    let w = ui.available_width();
    let cw = (w - 8.0) / 3.0;
    for row in 0..2 {
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
        for col in 0..3 {
            let i = row * 3 + col;
            let br = Rect::from_min_size(Pos2::new(r.left() + col as f32 * (cw + 4.0), r.top()), Vec2::new(cw, 32.0));
            let resp = ui.interact(br, ui.scope_id().with(("itab", i)), Sense::click());
            let on = *sel == i;
            if on {
                grad_fill(ui.painter(), br, 12.0, 1.0);
            } else {
                ui.painter().rect_filled(br, CornerRadius::same(12), if resp.hovered() { hover_fill() } else { track() });
            }
            let fg = if on { Color32::WHITE } else { ink2() };
            let label = prism_shell::i18n::tr(TABS[i].1);
            let g = ui.painter().layout_no_wrap(label.to_string(), if on { bold(12.0) } else { font(12.0) }, fg);
            let total = 16.0 + 5.0 + g.size().x;
            if total + 10.0 > cw {
                // not enough room for the label → icon only, label as tooltip
                icons::paint(ui, br, TABS[i].0, 16.0, fg);
            } else {
                let x = br.center().x - total / 2.0;
                icons::paint(ui, Rect::from_center_size(Pos2::new(x + 8.0, br.center().y), Vec2::splat(16.0)), TABS[i].0, 15.0, fg);
                ui.painter().galley(Pos2::new(x + 21.0, br.center().y - g.size().y / 2.0), g, fg);
            }
            let resp = resp.on_hover_text(format!("{label} ({})", i + 1));
            if resp.clicked() {
                *sel = i;
            }
        }
    }
}

fn time_drag(ui: &mut Ui, v: &mut f64, max: f64) -> bool {
    ui.add(egui::DragValue::new(v).range(0.0..=max).speed(0.01).custom_formatter(|n, _| fmt_time(n, true)).custom_parser(parse_time)).changed()
}
fn parse_time(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    let mut t = 0.0;
    for p in parts {
        t = t * 60.0 + p.parse::<f64>().ok()?;
    }
    Some(t)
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

impl App {
    pub fn inspector(&mut self, ui: &mut Ui, r: Rect) {
        glass(ui.painter(), r, 22);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut c;
        let before = self.tab;
        tab_grid(ui, &mut self.tab);
        if before != self.tab {
            self.picking = false;
            self.live_key.clear();
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_salt("inspector-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0;
            if self.tab == 5 {
                self.tab_export(ui);
                return;
            }
            let Some(i) = self.sel.filter(|i| *i < self.proj.clips.len()) else {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    let (rr, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                    icons::paint(ui, rr, "film", 34.0, ink3());
                    ui.label(egui::RichText::new(t!("เลือกคลิปในไทม์ไลน์เพื่อแก้ไข")).color(ink2()));
                });
                return;
            };
            match self.tab {
                0 => self.tab_trim(ui, i),
                1 => self.tab_crop(ui, i),
                2 => self.tab_color(ui, i),
                3 => self.tab_key(ui, i),
                _ => self.tab_text(ui, i),
            }
        });
    }

    fn tab_trim(&mut self, ui: &mut Ui, i: usize) {
        let ph = self.proj.locate(self.playhead);
        let c = &mut self.proj.clips[i];
        heading(ui, "cut", t!("ช่วงของคลิป"));
        caption(ui, format!("{} · {}", ellipsize(&c.media.name(), 34), if c.media.has_video { format!("{}×{}", c.media.w, c.media.h) } else { t!("เสียง").to_string() }));
        let maxd = if c.media.is_image { 3600.0 } else { c.media.dur };
        if c.media.is_image {
            ui.horizontal(|ui| {
                row_label(ui, t!("แสดงนาน"));
                let mut d = c.out - c.inp;
                if ui.add(egui::DragValue::new(&mut d).range(0.1..=3600.0).speed(0.05).suffix(" s")).changed() {
                    c.inp = 0.0;
                    c.out = d;
                }
            });
        } else {
            ui.horizontal(|ui| {
                row_label(ui, t!("จุดเริ่ม"));
                let out = c.out;
                let mut v = c.inp;
                if time_drag(ui, &mut v, out - 0.05) {
                    c.inp = v;
                }
                if let Some((pi, st)) = ph {
                    if pi == i && small(ui, t!("ที่หัวเล่น")) {
                        c.inp = st.min(c.out - 0.05);
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, t!("จุดจบ"));
                let mut v = c.out;
                if time_drag(ui, &mut v, maxd) {
                    c.out = v.max(c.inp + 0.05);
                }
                if let Some((pi, st)) = ph {
                    if pi == i && small(ui, t!("ที่หัวเล่น")) {
                        c.out = st.max(c.inp + 0.05);
                    }
                }
            });
            // range bar
            let (rr, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::click_and_drag());
            ui.painter().rect_filled(rr, CornerRadius::same(9), track());
            let a = rr.left() + rr.width() * (c.inp / maxd) as f32;
            let b = rr.left() + rr.width() * (c.out / maxd) as f32;
            grad_fill(ui.painter(), Rect::from_min_max(Pos2::new(a, rr.top()), Pos2::new(b.max(a + 2.0), rr.bottom())), 9.0, 0.9);
            if resp.dragged() {
                if let Some(pp) = resp.interact_pointer_pos() {
                    let t = (((pp.x - rr.left()) / rr.width()) as f64 * maxd).clamp(0.0, maxd);
                    if (t - c.inp).abs() < (t - c.out).abs() {
                        c.inp = t.min(c.out - 0.05);
                    } else {
                        c.out = t.max(c.inp + 0.05);
                    }
                }
            }
            caption(ui, t!("ความยาวในไทม์ไลน์ {} (ต้นฉบับ {})", fmt_time(c.len(), true), fmt_time(maxd, true)));
            if small(ui, t!("ใช้ทั้งคลิป")) {
                c.inp = 0.0;
                c.out = maxd;
            }
        }
        ui.add_space(6.0);
        heading(ui, "speed", t!("ความเร็ว"));
        let mut sp = c.speed as f32;
        if slider_row(ui, t!("ความเร็ว"), &mut sp, 0.1..=8.0, "×", 2) {
            c.speed = sp as f64;
        }
        ui.horizontal_wrapped(|ui| {
            for v in [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0] {
                if chip(ui, &format!("{v}×"), (c.speed - v).abs() < 1e-3).clicked() {
                    c.speed = v;
                }
            }
        });
        check(ui, &mut c.reverse, t!("เล่นย้อนกลับ (มีผลตอนส่งออก)"));
        ui.add_space(6.0);
        heading(ui, "vol", t!("เสียง"));
        slider_row(ui, t!("ระดับเสียง"), &mut c.volume, 0.0..=3.0, "×", 2);
        check(ui, &mut c.mute, t!("ปิดเสียงคลิปนี้"));
        ui.add_space(6.0);
        heading(ui, "fade", t!("เฟดเข้า / ออก"));
        let maxf = (c.len() as f32 / 2.0).max(0.1);
        slider_row(ui, t!("เฟดเข้า"), &mut c.fade_in, 0.0..=maxf.min(10.0), " s", 1);
        slider_row(ui, t!("เฟดออก"), &mut c.fade_out, 0.0..=maxf.min(10.0), " s", 1);
    }

    fn tab_crop(&mut self, ui: &mut Ui, i: usize) {
        let c = &mut self.proj.clips[i];
        let (w, h) = (c.media.w, c.media.h);
        heading(ui, "crop", t!("ครอปภาพ"));
        caption(ui, t!("ลากกรอบบนพรีวิวเพื่อครอป ลากมุมเพื่อปรับขนาด"));
        let presets: [(&str, Option<f32>); 8] = [
            ("free", None),
            ("16:9", Some(16.0 / 9.0)),
            ("9:16", Some(9.0 / 16.0)),
            ("1:1", Some(1.0)),
            ("4:3", Some(4.0 / 3.0)),
            ("3:4", Some(0.75)),
            ("4:5", Some(0.8)),
            ("21:9", Some(21.0 / 9.0)),
        ];
        ui.horizontal_wrapped(|ui| {
            for (l, a) in presets {
                let label = if l == "free" { t!("อิสระ") } else { l };
                if chip(ui, label, self.crop_aspect == a).clicked() {
                    self.crop_aspect = a;
                    if let Some(a) = a {
                        // largest centred rect with this aspect
                        let (mut cw, mut ch) = (w as f32, w as f32 / a);
                        if ch > h as f32 {
                            ch = h as f32;
                            cw = ch * a;
                        }
                        let (cw, ch) = (cw as u32 & !1, ch as u32 & !1);
                        c.crop = Some([((w - cw) / 2) & !1, ((h - ch) / 2) & !1, cw, ch]);
                    }
                }
            }
        });
        let mut v = c.crop.unwrap_or([0, 0, w, h]);
        let mut ch = false;
        egui::Grid::new("cropnum").num_columns(4).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("X");
            ch |= ui.add(egui::DragValue::new(&mut v[0]).range(0..=w.saturating_sub(16))).changed();
            ui.label("Y");
            ch |= ui.add(egui::DragValue::new(&mut v[1]).range(0..=h.saturating_sub(16))).changed();
            ui.end_row();
            ui.label(t!("กว้าง"));
            ch |= ui.add(egui::DragValue::new(&mut v[2]).range(16..=w)).changed();
            ui.label(t!("สูง"));
            ch |= ui.add(egui::DragValue::new(&mut v[3]).range(16..=h)).changed();
            ui.end_row();
        });
        if ch {
            v[2] = v[2].min(w - v[0]) & !1;
            v[3] = v[3].min(h - v[1]) & !1;
            c.crop = Some(v);
        }
        if small(ui, t!("ล้างการครอป")) {
            c.crop = None;
            self.crop_aspect = None;
        }
        ui.add_space(8.0);
        heading(ui, "rotate", t!("หมุน / กลับด้าน"));
        ui.horizontal(|ui| {
            if pill(ui, Some("undo"), t!("หมุนซ้าย"), Kind::Secondary).clicked() {
                c.rotate = (c.rotate + 270) % 360;
            }
            if pill(ui, Some("redo"), t!("หมุนขวา"), Kind::Secondary).clicked() {
                c.rotate = (c.rotate + 90) % 360;
            }
        });
        ui.horizontal(|ui| {
            for r in [0, 90, 180, 270] {
                if chip(ui, &format!("{r}°"), c.rotate == r).clicked() {
                    c.rotate = r;
                }
            }
        });
        ui.horizontal(|ui| {
            check(ui, &mut c.flip_h, t!("กลับซ้าย-ขวา"));
            check(ui, &mut c.flip_v, t!("กลับบน-ล่าง"));
        });
        caption(ui, t!("ระหว่างอยู่แท็บนี้ พรีวิวจะแสดงภาพเต็มก่อนหมุน — สลับแท็บเพื่อดูผลจริง"));
        let (ow, oh) = c.out_size();
        caption(ui, t!("ขนาดผลลัพธ์ {} × {}", ow, oh));
    }

    fn tab_color(&mut self, ui: &mut Ui, i: usize) {
        let c = &mut self.proj.clips[i];
        heading(ui, "sparkle", t!("พรีเซ็ต"));
        ui.horizontal_wrapped(|ui| {
            let presets: [(&str, ColorFx); 6] = [
                ("ปกติ", ColorFx::default()),
                ("สดใส", ColorFx { sat: 1.35, contrast: 1.1, ..Default::default() }),
                ("อบอุ่น", ColorFx { temp: 0.6, sat: 1.1, ..Default::default() }),
                ("เย็น", ColorFx { temp: -0.6, ..Default::default() }),
                ("ขาวดำ", ColorFx { gray: true, contrast: 1.15, ..Default::default() }),
                ("วินเทจ", ColorFx { sepia: true, contrast: 0.95, vignette: 0.5, ..Default::default() }),
            ];
            for (n, p) in presets {
                if chip(ui, prism_shell::i18n::tr(n), c.color == p).clicked() {
                    c.color = p;
                }
            }
        });
        ui.add_space(4.0);
        heading(ui, "drop", t!("ปรับสี"));
        let k = &mut c.color;
        slider_row(ui, t!("ความสว่าง"), &mut k.bright, -0.6..=0.6, "", 2);
        slider_row(ui, t!("คอนทราสต์"), &mut k.contrast, 0.2..=2.5, "", 2);
        slider_row(ui, t!("ความอิ่มสี"), &mut k.sat, 0.0..=3.0, "", 2);
        slider_row(ui, t!("แกมมา"), &mut k.gamma, 0.3..=2.5, "", 2);
        slider_row(ui, t!("โทนสี"), &mut k.hue, -180.0..=180.0, "°", 0);
        slider_row(ui, t!("อุณหภูมิสี"), &mut k.temp, -1.0..=1.0, "", 2);
        ui.add_space(4.0);
        heading(ui, "sliders", t!("เอฟเฟกต์"));
        slider_row(ui, t!("ความคมชัด"), &mut k.sharpen, 0.0..=3.0, "", 2);
        slider_row(ui, t!("เบลอ"), &mut k.blur, 0.0..=20.0, "", 1);
        slider_row(ui, t!("ลดนอยส์"), &mut k.denoise, 0.0..=10.0, "", 1);
        slider_row(ui, t!("ขอบมืด"), &mut k.vignette, 0.0..=1.0, "", 2);
        ui.horizontal_wrapped(|ui| {
            check(ui, &mut k.gray, t!("ขาวดำ"));
            check(ui, &mut k.sepia, t!("ซีเปีย"));
            check(ui, &mut k.invert, t!("กลับสี"));
        });
        if small(ui, t!("รีเซ็ตสีทั้งหมด")) {
            *k = ColorFx::default();
        }
    }

    fn tab_key(&mut self, ui: &mut Ui, i: usize) {
        let running = self.matte_job.lock().unwrap().running;
        let frac = self.matte_job.lock().unwrap().frac;
        let gpu = *self.gpu.lock().unwrap();
        let c = &mut self.proj.clips[i];
        heading(ui, "wand", t!("วิธีลบพื้นหลัง"));
        let mut mode = c.key.mode;
        ui.horizontal(|ui| {
            if chip(ui, t!("ไม่ลบ"), mode == KeyMode::None).clicked() {
                mode = KeyMode::None;
            }
            if chip(ui, t!("ฉากเขียว/สีเดียว"), mode == KeyMode::Chroma).clicked() {
                mode = KeyMode::Chroma;
            }
            if chip(ui, t!("AI ตัดคน"), mode == KeyMode::Ai).clicked() {
                mode = KeyMode::Ai;
            }
        });
        let entered_chroma = mode == KeyMode::Chroma && c.key.mode != KeyMode::Chroma;
        c.key.mode = mode;
        let mut auto = entered_chroma && !c.key.picked;
        let mut picking = self.picking;
        let key_busy = self.key_busy;
        let mut matte = self.key_matte;
        match mode {
            KeyMode::None => {
                caption(ui, t!("เลือก \"ฉากเขียว\" สำหรับพื้นหลังสีเดียว (เร็ว ดูผลสด) หรือ \"AI ตัดคน\" สำหรับพื้นหลังทั่วไป"));
            }
            KeyMode::Chroma => {
                ui.horizontal(|ui| {
                    row_label(ui, t!("สีที่จะลบ"));
                    if color_btn(ui, &mut c.key.color) {
                        c.key.picked = true;
                    }
                    if pill(ui, Some("drop"), t!("ดูดสีจากภาพ"), if picking { Kind::Primary } else { Kind::Secondary }).on_hover_text(t!("คลิกที่พื้นหลังในพรีวิว (อ่านสีจากภาพต้นฉบับ)")).clicked() {
                        picking = !picking;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, Some("sparkle"), if key_busy { t!("กำลังหาสี…") } else { t!("หาสีฉากอัตโนมัติ") }, Kind::Ghost).clicked() && !key_busy {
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
                if running && self.matte_clip == Some(c.id) {
                    ui.label(t!("กำลังประมวลผล {}%", (frac * 100.0).round()));
                    let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
                    meter(ui.painter(), rr, frac);
                    if let Some(g) = gpu {
                        caption(ui, if g { t!("ใช้ GPU (DirectML)") } else { t!("ใช้ CPU (ไม่พบ GPU ที่รองรับ)") });
                    }
                    if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                        self.matte_job.lock().unwrap().cancel = true;
                    }
                } else {
                    let stale = c.key.matte.is_some() && (c.inp < c.key.matte_in - 0.01 || c.out > c.key.matte_out + 0.01);
                    if let Some(_m) = &c.key.matte {
                        ui.label(egui::RichText::new(if stale { t!("ช่วงคลิปเปลี่ยนไป — ประมวลผลใหม่อีกครั้ง") } else { t!("✓ ลบพื้นหลังแล้ว") }).color(if stale { DANGER } else { OK }));
                    }
                    ui.horizontal(|ui| {
                        let label = if c.key.matte.is_some() { t!("ประมวลผลใหม่") } else { t!("เริ่มลบพื้นหลังด้วย AI") };
                        let can = c.media.has_video && !c.media.is_image && !running;
                        ui.add_enabled_ui(can, |ui| {
                            if pill(ui, Some("wand"), label, Kind::Primary).clicked() {
                                self.matte_clip = Some(c.id);
                                matte::process(c, self.matte_job.clone(), self.gpu.clone(), ui.ctx().clone());
                            }
                        });
                        if c.key.matte.is_some() && pill(ui, Some("trash"), t!("ล้างผล"), Kind::Ghost).clicked() {
                            c.key.matte = None;
                        }
                    });
                    if stale {
                        c.key.matte = c.key.matte.take().filter(|_| false);
                    }
                    caption(ui, t!("ความยาวยิ่งมากยิ่งใช้เวลานาน — แนะนำให้ตัดช่วงก่อน"));
                }
            }
        }
        if mode != KeyMode::None {
            if mode == KeyMode::Chroma || c.key.matte.is_some() {
                check(ui, &mut matte, t!("ดูมาสก์ (ขาว = เก็บไว้ · ดำ = ลบออก)"));
            }
            ui.add_space(8.0);
            heading(ui, "layers", t!("พื้นหลังใหม่"));
            let mut kind = match &c.key.bg {
                Bg::Transparent => 0,
                Bg::Color(_) => 1,
                Bg::Blur => 2,
                Bg::Image(_) => 3,
            };
            ui.horizontal_wrapped(|ui| {
                for (k, l) in [(0, t!("โปร่งใส")), (1, t!("สีพื้น")), (2, t!("เบลอภาพเดิม")), (3, t!("รูปภาพ"))] {
                    if chip(ui, l, kind == k).clicked() {
                        kind = k;
                    }
                }
            });
            match kind {
                0 => c.key.bg = Bg::Transparent,
                1 => {
                    let mut col = if let Bg::Color(cc) = c.key.bg { cc } else { [255, 255, 255] };
                    ui.horizontal(|ui| {
                        row_label(ui, t!("สีพื้นหลัง"));
                        color_btn(ui, &mut col);
                    });
                    c.key.bg = Bg::Color(col);
                }
                2 => c.key.bg = Bg::Blur,
                _ => {
                    let cur = if let Bg::Image(p) = &c.key.bg { Some(p.clone()) } else { None };
                    ui.horizontal(|ui| {
                        if pill(ui, Some("image"), t!("เลือกรูป"), Kind::Secondary).clicked() {
                            if let Some(p) = rfd::FileDialog::new().add_filter(t!("รูปภาพ"), crate::media::IMAGE_EXT).pick_file() {
                                c.key.bg = Bg::Image(p);
                            }
                        }
                        if let Some(p) = &cur {
                            caption(ui, ellipsize(&p.file_name().unwrap_or_default().to_string_lossy(), 26));
                        }
                    });
                    if cur.is_none() && !matches!(c.key.bg, Bg::Image(_)) {
                        caption(ui, t!("ยังไม่ได้เลือกรูป"));
                    }
                }
            }
            caption(ui, t!("พรีวิวแสดงลายตาราง = ส่วนโปร่งใส · ส่งออกแบบโปร่งใสได้ด้วย WebM alpha, MOV ProRes, GIF, WebP, APNG"));
        }
        if picking != self.picking || matte != self.key_matte {
            self.live_key.clear();
        }
        self.picking = picking && mode == KeyMode::Chroma;
        self.key_matte = matte;
        if auto && mode == KeyMode::Chroma && !self.key_busy {
            self.sample_key(i, None);
        }
    }

    fn tab_text(&mut self, ui: &mut Ui, i: usize) {
        let c = &mut self.proj.clips[i];
        let len = c.len() as f32;
        ui.horizontal(|ui| {
            heading(ui, "text", t!("ข้อความบนวิดีโอ"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if pill(ui, Some("plus"), t!("เพิ่ม"), Kind::Primary).clicked() {
                    c.texts.push(TextOv { text: t!("ข้อความ").to_string(), ..Default::default() });
                }
            });
        });
        if c.texts.is_empty() {
            caption(ui, t!("ยังไม่มีข้อความ — กด \"เพิ่ม\" เพื่อใส่คำบรรยาย ชื่อเรื่อง หรือมีมแคปชัน"));
        }
        let mut remove = None;
        for (k, o) in c.texts.iter_mut().enumerate() {
            egui::Frame::new().fill(if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.55) }).corner_radius(CornerRadius::same(14)).inner_margin(10).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("#{}", k + 1)).font(bold(12.0)).color(ACCENT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn_sized(ui, "trash", t!("ลบข้อความ"), false, 24.0).clicked() {
                            remove = Some(k);
                        }
                    });
                });
                ui.add(egui::TextEdit::multiline(&mut o.text).desired_rows(2).desired_width(f32::INFINITY));
                slider_row(ui, t!("ขนาด"), &mut o.size, 2.0..=30.0, "%", 1);
                ui.horizontal(|ui| {
                    row_label(ui, t!("สี"));
                    let mut col = Color32::from_rgba_unmultiplied(o.color[0], o.color[1], o.color[2], o.color[3]);
                    if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::OnlyBlend).changed() {
                        o.color = col.to_srgba_unmultiplied();
                    }
                    check(ui, &mut o.outline, t!("ขอบ"));
                    check(ui, &mut o.boxed, t!("กล่อง"));
                });
                // 3×3 position grid
                ui.horizontal(|ui| {
                    row_label(ui, t!("ตำแหน่ง"));
                    let (gr, _) = ui.allocate_exact_size(Vec2::new(66.0, 44.0), Sense::hover());
                    for yy in 0..3 {
                        for xx in 0..3 {
                            let (fx, fy) = ([0.05, 0.5, 0.95][xx], [0.08, 0.5, 0.9][yy]);
                            let cell = Rect::from_min_size(Pos2::new(gr.left() + xx as f32 * 22.0, gr.top() + yy as f32 * 14.6), Vec2::new(20.0, 13.0));
                            let on = (o.x - fx).abs() < 0.02 && (o.y - fy).abs() < 0.02;
                            let resp = ui.interact(cell, ui.scope_id().with(("pos", k, xx, yy)), Sense::click());
                            ui.painter().rect_filled(cell, CornerRadius::same(4), if on { ACCENT } else if resp.hovered() { hover_fill() } else { track() });
                            if resp.clicked() {
                                o.x = fx;
                                o.y = fy;
                            }
                        }
                    }
                });
                slider_row(ui, t!("แนวนอน"), &mut o.x, 0.0..=1.0, "", 2);
                slider_row(ui, t!("แนวตั้ง"), &mut o.y, 0.0..=1.0, "", 2);
                slider_row(ui, t!("เริ่มแสดง"), &mut o.start, 0.0..=len.max(0.1), " s", 1);
                slider_row(ui, t!("จบ (0=ท้ายคลิป)"), &mut o.end, 0.0..=len.max(0.1), " s", 1);
            });
        }
        if let Some(k) = remove {
            c.texts.remove(k);
        }
    }

    pub fn tab_export(&mut self, ui: &mut Ui) {
        let job = self.job.lock().unwrap().clone();
        let hw = *self.hw.lock().unwrap();
        let (cw, chh) = self.proj.canvas();
        let fps = self.proj.fps();
        let e = &mut self.proj.export;
        heading(ui, "upload", t!("รูปแบบไฟล์"));
        egui::ComboBox::from_id_salt("fmt").width(ui.available_width() - 6.0).selected_text(e.fmt.label()).show_ui(ui, |ui| {
            for f in Fmt::ALL {
                ui.selectable_value(&mut e.fmt, f, f.label());
            }
        });
        let fmt = e.fmt;
        if !fmt.audio_only() {
            heading(ui, "fit", t!("ขนาดภาพ"));
            ui.horizontal_wrapped(|ui| {
                for c in Canvas::ALL {
                    let l = if c == Canvas::Auto { t!("ตามคลิปแรก") } else { c.label() };
                    if chip(ui, l, e.canvas == c).clicked() {
                        e.canvas = c;
                    }
                }
            });
            if e.canvas != Canvas::Auto {
                ui.horizontal(|ui| {
                    check(ui, &mut e.fill, t!("ขยายเต็ม (ตัดขอบ)"));
                    if !e.fill {
                        row_label(ui, t!("สีขอบ"));
                        color_btn(ui, &mut e.pad_color);
                    }
                });
            }
            if !fmt.animated_image() {
                ui.horizontal_wrapped(|ui| {
                    for (hgt, l) in [(0u32, t!("ต้นฉบับ")), (2160, "4K"), (1440, "1440p"), (1080, "1080p"), (720, "720p"), (480, "480p"), (360, "360p")] {
                        if chip(ui, l, e.height == hgt).clicked() {
                            e.height = hgt;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (f, l) in [(0.0f32, t!("FPS ต้นฉบับ")), (60.0, "60"), (30.0, "30"), (25.0, "25"), (24.0, "24"), (15.0, "15")] {
                        if chip(ui, l, (e.fps - f).abs() < 0.01).clicked() {
                            e.fps = f;
                        }
                    }
                });
            }
            caption(ui, t!("ผลลัพธ์ {} × {} · {} fps", cw, chh, format!("{fps:.2}").trim_end_matches('0').trim_end_matches('.')));
        }
        if fmt.animated_image() {
            self.gif_options(ui);
        } else if !fmt.audio_only() {
            heading(ui, "sliders", t!("คุณภาพ"));
            let e = &mut self.proj.export;
            let mut q = e.quality as f32;
            if slider_row(ui, t!("คุณภาพ"), &mut q, 10.0..=100.0, "", 0) {
                e.quality = q as u32;
            }
            if matches!(fmt, Fmt::Mp4 | Fmt::Mp4Hevc | Fmt::Webm | Fmt::WebmAlpha) {
                ui.horizontal(|ui| {
                    row_label(ui, t!("ความเร็วเข้ารหัส"));
                    let names = [t!("เร็วสุด"), t!("เร็ว"), t!("สมดุล"), t!("ช้า (เล็กกว่า)"), t!("ช้ามาก")];
                    egui::ComboBox::from_id_salt("preset").selected_text(names[e.preset.min(4)]).show_ui(ui, |ui| {
                        for (k, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut e.preset, k, *n);
                        }
                    });
                });
            }
            if fmt == Fmt::Mp4 {
                match hw {
                    Some(Some(enc)) => {
                        check(ui, &mut e.hw, &format!("{} ({enc})", t!("เข้ารหัสด้วย GPU")));
                    }
                    Some(None) => {
                        caption(ui, t!("ไม่พบตัวเข้ารหัส GPU — ใช้ CPU (x264)"));
                    }
                    None => {
                        caption(ui, t!("กำลังตรวจหาตัวเข้ารหัส GPU…"));
                    }
                }
            }
        }
        if !fmt.animated_image() && fmt != Fmt::Wav && fmt != Fmt::MovAlpha {
            let e = &mut self.proj.export;
            ui.horizontal_wrapped(|ui| {
                row_label(ui, t!("บิตเรตเสียง"));
                for k in [96u32, 128, 192, 256, 320] {
                    if chip(ui, &format!("{k}k"), e.audio_kbps == k).clicked() {
                        e.audio_kbps = k;
                    }
                }
            });
        }
        if fmt.alpha() && !self.proj.clips.iter().any(|c| c.key.active()) && !fmt.animated_image() {
            caption(ui, t!("หมายเหตุ: ยังไม่มีคลิปที่ลบพื้นหลัง ไฟล์จะไม่มีส่วนโปร่งใส"));
        }
        ui.add_space(10.0);
        if job.running && job.label == "export" {
            ui.label(egui::RichText::new(t!("กำลังส่งออก {}%", (job.frac * 100.0).round())).font(bold(13.0)));
            let (rr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
            meter(ui.painter(), rr, job.frac);
            if pill(ui, Some("x"), t!("ยกเลิก"), Kind::Warn).clicked() {
                self.job.lock().unwrap().cancel = true;
            }
        } else {
            if pill_sized(ui, Some("upload"), t!("ส่งออกเลย"), Kind::Primary, 38.0).clicked() {
                self.start_export();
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
        ui.add_space(6.0);
        caption(ui, t!("ตัด ครอป สี ข้อความ และพื้นหลังของทุกคลิปจะถูกรวมเป็นไฟล์เดียวตามลำดับในไทม์ไลน์"));
    }

    fn gif_options(&mut self, ui: &mut Ui) {
        let fmt = self.proj.export.fmt;
        let canvas = self.proj.canvas();
        let pdur = self.proj.duration();
        let g = &mut self.proj.export.gif;
        heading(ui, "gif", t!("ตั้งค่าภาพเคลื่อนไหว"));
        gif_controls(ui, g, fmt == Fmt::Gif);
        let est = estimate_gif(canvas, pdur / g.speed.max(0.05) as f64 * if g.mode == PlayMode::Boomerang { 2.0 } else { 1.0 }, g);
        caption(ui, t!("ประมาณ {} เฟรม · ขนาดคร่าว ๆ {}", est.0, fmt_bytes(est.1)));
    }
}

/// Shared GIF controls (also used by the GIF studio).
pub fn gif_controls(ui: &mut Ui, g: &mut GifOpt, is_gif: bool) {
    slider_row(ui, "FPS", &mut g.fps, 1.0..=50.0, "", 0);
    ui.horizontal_wrapped(|ui| {
        row_label(ui, t!("ความกว้าง"));
        for w in [0u32, 240, 320, 480, 640, 800, 1080] {
            let l = if w == 0 { t!("เดิม").to_string() } else { format!("{w}") };
            if chip(ui, &l, g.width == w).clicked() {
                g.width = w;
            }
        }
    });
    let mut w = g.width as f32;
    if slider_row(ui, t!("กำหนดเอง"), &mut w, 0.0..=1920.0, " px", 0) {
        g.width = (w as u32) & !1;
    }
    slider_row(ui, t!("ความเร็ว"), &mut g.speed, 0.1..=4.0, "×", 2);
    ui.horizontal(|ui| {
        row_label(ui, t!("การเล่น"));
        for (m, l) in [(PlayMode::Normal, t!("ปกติ")), (PlayMode::Reverse, t!("ย้อนกลับ")), (PlayMode::Boomerang, t!("บูมเมอแรง"))] {
            if chip(ui, l, g.mode == m).clicked() {
                g.mode = m;
            }
        }
    });
    ui.horizontal(|ui| {
        row_label(ui, t!("วนซ้ำ"));
        let mut kind = match g.loops {
            0 => 0,
            -1 => 1,
            _ => 2,
        };
        for (k, l) in [(0, t!("ไม่สิ้นสุด")), (1, t!("ครั้งเดียว")), (2, t!("กำหนดรอบ"))] {
            if chip(ui, l, kind == k).clicked() {
                kind = k;
            }
        }
        g.loops = match kind {
            0 => 0,
            1 => -1,
            _ => g.loops.max(1),
        };
        if kind == 2 {
            ui.add(egui::DragValue::new(&mut g.loops).range(1..=100));
        }
    });
    if is_gif {
        let mut colors = g.colors as f32;
        if slider_row(ui, t!("จำนวนสี"), &mut colors, 2.0..=256.0, "", 0) {
            g.colors = colors as u32;
        }
        ui.horizontal_wrapped(|ui| {
            for n in [16u32, 32, 64, 128, 256] {
                if chip(ui, &n.to_string(), g.colors == n).clicked() {
                    g.colors = n;
                }
            }
        });
        ui.horizontal(|ui| {
            row_label(ui, t!("ดิทเทอริง"));
            egui::ComboBox::from_id_salt("dither").selected_text(g.dither.id()).show_ui(ui, |ui| {
                for d in Dither::ALL {
                    ui.selectable_value(&mut g.dither, d, d.id());
                }
            });
        });
        if g.dither == Dither::Bayer {
            let mut b = g.bayer as f32;
            if slider_row(ui, t!("ระดับลาย"), &mut b, 0.0..=5.0, "", 0) {
                g.bayer = b as u32;
            }
        }
        ui.horizontal(|ui| {
            row_label(ui, t!("พาเลตสี"));
            for (s, l) in [(Stats::Full, t!("ทั้งภาพ")), (Stats::Diff, t!("เน้นส่วนที่ขยับ")), (Stats::Single, t!("แยกต่อเฟรม"))] {
                if chip(ui, l, g.stats == s).clicked() {
                    g.stats = s;
                }
            }
        });
        check(ui, &mut g.lanczos, t!("ย่อภาพคมชัด (Lanczos)"));
    }
    check(ui, &mut g.transparent, t!("รักษาความโปร่งใส"));
    if g.transparent && is_gif {
        let mut a = g.alpha_threshold as f32;
        if slider_row(ui, t!("เกณฑ์โปร่งใส"), &mut a, 0.0..=255.0, "", 0) {
            g.alpha_threshold = a as u32;
        }
    }
    ui.horizontal_wrapped(|ui| {
        row_label(ui, t!("พรีเซ็ต"));
        if chip(ui, t!("ไฟล์เล็ก"), false).clicked() {
            *g = GifOpt { fps: 10.0, width: 320, colors: 64, dither: Dither::Bayer, bayer: 2, stats: Stats::Diff, ..g.clone() };
        }
        if chip(ui, t!("สมดุล"), false).clicked() {
            *g = GifOpt { fps: 15.0, width: 480, colors: 128, dither: Dither::Sierra24a, stats: Stats::Diff, ..g.clone() };
        }
        if chip(ui, t!("คุณภาพสูง"), false).clicked() {
            *g = GifOpt { fps: 24.0, width: 720, colors: 256, dither: Dither::Floyd, stats: Stats::Full, ..g.clone() };
        }
    });
}

/// (frames, rough bytes) — crude LZW estimate used only as a hint.
pub fn estimate_gif((w, h): (u32, u32), dur: f64, g: &GifOpt) -> (u64, u64) {
    let frames = (dur * g.fps as f64).ceil().max(1.0) as u64;
    let bits = (g.colors.max(2) as f64).log2();
    let per = (w as f64 * h as f64) * bits / 8.0 * 0.32;
    (frames, (per * frames as f64) as u64)
}

fn small(ui: &mut Ui, s: &str) -> bool {
    let g = ui.painter().layout_no_wrap(s.to_string(), font(11.5), ACCENT);
    let (r, resp) = ui.allocate_exact_size(g.size() + Vec2::new(14.0, 8.0), Sense::click());
    ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() { hover_fill() } else { track() });
    ui.painter().galley(r.center() - g.size() / 2.0, g, ACCENT);
    let _ = Align2::CENTER_CENTER;
    resp.clicked()
}
