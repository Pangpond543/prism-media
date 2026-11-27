//! Shared Prism shell: frameless window chrome (title bar, edge resize), TH/EN switch, dark toggle,
//! Info (About) modal with GitHub update — identical in Prism Player and Prism Studio.
use crate::{i18n, icons, settings, t, theme::*, updater, widgets::*};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, ResizeDirection, Sense, Stroke, Ui, Vec2, ViewportCommand};
use std::sync::{Arc, Mutex};

pub const AUTHOR: &str = "Thanakorn Damrikitjaroen";
pub const MODEL: &str = "Claude Opus 5.5";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default)]
enum Upd {
    #[default]
    Idle,
    Checking,
    Result(Result<updater::Check, String>),
    Applying,
    Done(Result<String, String>),
}

pub struct Shell {
    pub name: &'static str,    // "Prism Player"
    pub purpose: &'static str, // English sentence
    pub extras: String,        // shown in Version row
    pub dark: bool,
    /// classic look (flat, no glass / refraction) — shared by both apps like the theme
    pub classic: bool,
    show_look: bool,
    pub show_info: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    upd: Arc<Mutex<Upd>>,
    step: Arc<Mutex<updater::Step>>,
    pub lang_changed: bool,
    pub show_keys: bool,
    /// width kept free in the middle of the title bar (app draws its own control there)
    pub center_reserve: f32,
    /// where the reserved slot ended up this frame (right after the brand — fixed position)
    pub slot: Option<Rect>,
    /// newer version found by the quiet start-up check (dot on Info + one-time chip)
    hint: Arc<Mutex<Option<String>>>,
    hint_seen: bool,
    hint_since: Option<f64>,
}

impl Shell {
    pub fn new(ctx: &egui::Context, name: &'static str, purpose: &'static str) -> Self {
        let s: settings::Shared = settings::load("shared.json");
        let mut en = s.lang == "en";
        let mut dark = s.theme == "dark";
        let mut classic = s.look == "classic";
        // test hooks
        if let Ok(l) = std::env::var("PRISM_LANG") {
            en = l == "en";
        }
        if let Ok(t) = std::env::var("PRISM_THEME") {
            dark = t == "dark";
        }
        if let Ok(l) = std::env::var("PRISM_LOOK") {
            classic = l == "classic";
        }
        set_classic(classic);
        i18n::set_lang(en);
        install(ctx, dark);
        set_brand(name);
        updater::cleanup_old();
        let upd: Arc<Mutex<Upd>> = Default::default();
        let hint: Arc<Mutex<Option<String>>> = Default::default();
        // quiet update check a few seconds after start (PRISM_UPDFAKE = pretend v9.9.9 exists, for testing)
        {
            let (upd, hint, ctx) = (upd.clone(), hint.clone(), ctx.clone());
            let repo = updater::repo_name();
            let fake = std::env::var("PRISM_UPDFAKE").is_ok();
            if fake || !repo.is_empty() {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    let r = if fake {
                        Ok(updater::Check { latest: "9.9.9".into(), current: VERSION.into(), has_update: true, asset: None })
                    } else {
                        updater::check(&repo, VERSION)
                    };
                    if let Ok(c) = r {
                        if c.has_update {
                            *hint.lock().unwrap() = Some(c.latest.clone());
                            let mut u = upd.lock().unwrap();
                            if matches!(*u, Upd::Idle) {
                                *u = Upd::Result(Ok(c)); // Info opens straight on "Update now"
                            }
                            ctx.request_repaint();
                        }
                    }
                });
            }
        }
        Self {
            name,
            purpose,
            extras: String::new(),
            dark,
            classic,
            show_look: std::env::var("PRISM_LOOKMENU").is_ok(),
            show_info: std::env::var("PRISM_INFO").is_ok(),
            maximized: false,
            fullscreen: false,
            upd,
            step: Default::default(),
            lang_changed: false,
            show_keys: std::env::var("PRISM_KEYS").is_ok(),
            center_reserve: 0.0,
            slot: None,
            hint,
            hint_seen: false,
            hint_since: None,
        }
    }

    fn persist(&self) {
        settings::save("shared.json", &settings::Shared {
            lang: i18n::code().into(),
            theme: if self.dark { "dark" } else { "light" }.into(),
            look: if self.classic { "classic" } else { "glass" }.into(),
        });
    }

    pub fn set_dark(&mut self, ctx: &egui::Context, d: bool) {
        self.dark = d;
        install(ctx, d);
        self.persist();
    }

    pub fn set_look(&mut self, ctx: &egui::Context, classic: bool) {
        self.classic = classic;
        set_classic(classic);
        install(ctx, self.dark);
        self.persist();
    }

    /// Re-read language/theme written by the sibling app (cheap; call on focus).
    pub fn sync_from_disk(&mut self, ctx: &egui::Context) {
        if std::env::var("PRISM_LANG").is_ok() || std::env::var("PRISM_THEME").is_ok() || std::env::var("PRISM_LOOK").is_ok() {
            return; // test hooks pin the look
        }
        let s: settings::Shared = settings::load("shared.json");
        let en = s.lang == "en";
        if en != i18n::is_en() && !s.lang.is_empty() {
            i18n::set_lang(en);
        }
        let d = s.theme == "dark";
        let c = s.look == "classic";
        if (d != self.dark && !s.theme.is_empty()) || c != self.classic {
            if !s.theme.is_empty() {
                self.dark = d;
            }
            self.classic = c;
            set_classic(c);
            install(ctx, self.dark);
        }
    }

    /// Edge resize for the frameless window.
    pub fn edges(&self, ctx: &egui::Context) {
        if self.maximized || self.fullscreen {
            return;
        }
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let r = ctx.content_rect();
        let m = 6.0;
        let (l, rr, t, b) = (pos.x - r.left() < m, r.right() - pos.x < m, pos.y - r.top() < m, r.bottom() - pos.y < m);
        let dir = match (l, rr, t, b) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast)),
            (true, ..) => Some((ResizeDirection::West, CursorIcon::ResizeWest)),
            (_, true, ..) => Some((ResizeDirection::East, CursorIcon::ResizeEast)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeNorth)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeSouth)),
            _ => None,
        };
        if let Some((d, c)) = dir {
            ctx.set_cursor_icon(c);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    /// Title bar inside `rect`. `actions` draws app-specific buttons (right-to-left layout, placed
    /// just before the language switch). `crumb` = text shown after the brand.
    pub fn titlebar(&mut self, ui: &mut Ui, rect: Rect, crumb: &str, actions: impl FnOnce(&mut Ui)) {
        let ctx = ui.ctx().clone();
        self.maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        glass(ui.painter(), rect, 18);
        // drag/double-click on the empty stretch (widgets added later win the hit test)
        let bg = ui.interact(rect, ui.scope_id().with("tb-drag"), Sense::click_and_drag());
        if bg.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if bg.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!self.maximized));
        }
        let inner = rect.shrink2(Vec2::new(12.0, 0.0));
        // right side first (right-to-left) so the crumb knows how much room is left
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut child;
            ui.spacing_mut().item_spacing.x = 4.0;
            if win_btn(ui, "x", true).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if win_btn(ui, if self.maximized { "restore" } else { "max" }, false).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!self.maximized));
            }
            if win_btn(ui, "min", false).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            ui.add_space(6.0);
            let latest = self.hint.lock().unwrap().clone();
            let tip = match &latest {
                Some(v) => t!("มีเวอร์ชันใหม่ v{} — กดเพื่ออัปเดต", v),
                None => format!("{} {}", t!("เกี่ยวกับ"), self.name),
            };
            let info = icon_btn(ui, "info", &tip, false);
            if info.clicked() {
                self.show_info = true;
                self.hint_seen = true;
            }
            if let Some(v) = &latest {
                // dot badge (static — Prism Media has no animations)
                let c = info.rect.right_top() + Vec2::new(-6.0, 6.0);
                ui.painter().circle_filled(c, 5.5, if dark() { rgba(28, 32, 56, 1.0) } else { Color32::WHITE });
                ui.painter().circle_filled(c, 3.8, rgba(240, 110, 180, 1.0));
                // one-time chip under the button for 10 s
                let now = ctx.input(|i| i.time);
                let since = *self.hint_since.get_or_insert(now);
                if !self.hint_seen && now - since < 10.0 {
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    let anchor = info.rect.right_bottom() + Vec2::new(6.0, 10.0);
                    let text = format!("{}  {}", t!("มีเวอร์ชันใหม่ v{}", v), t!("(ตอนนี้ v{})", VERSION));
                    let r = egui::Area::new(ui.id().with("upd-chip"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(anchor)
                        .pivot(Align2::RIGHT_TOP)
                        .show(&ctx, |ui| {
                            egui::Frame::new()
                                .fill(if dark() { rgba(30, 34, 62, 0.97) } else { rgba(255, 255, 255, 0.97) })
                                .stroke(Stroke::new(1.0, if dark() { rgba(255, 255, 255, 0.1) } else { rgba(255, 255, 255, 1.0) }))
                                .corner_radius(CornerRadius::same(18))
                                .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: rgba(60, 70, 140, 0.28) })
                                .inner_margin(egui::Margin { left: 14, right: 5, top: 5, bottom: 5 })
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (d, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                        ui.painter().circle_filled(d.center(), 4.0, rgba(240, 110, 180, 1.0));
                                        ui.label(egui::RichText::new(text).size(12.5).color(ink()));
                                        pill(ui, None, t!("อัปเดต"), Kind::Primary).clicked()
                                    })
                                    .inner
                                })
                                .inner
                        });
                    if r.inner {
                        self.show_info = true;
                        self.hint_seen = true;
                    }
                }
            }
            // appearance menu: theme (light / dark) + style (glass / classic) — same as the web apps' shell
            let tb = icon_btn(ui, if self.dark { "day" } else { "moon" }, t!("หน้าตาโปรแกรม: สว่าง / มืด · แก้ว / คลาสสิก (F11)"), self.show_look);
            if tb.clicked() {
                self.show_look = !self.show_look;
            }
            if self.show_look {
                self.look_menu(&ctx, tb.rect);
            }
            if icon_btn(ui, "keyboard", t!("คีย์ลัดทั้งหมด (F1)"), self.show_keys).clicked() {
                self.show_keys = !self.show_keys;
            }
            ui.add_space(2.0);
            self.lang_switch(ui);
            ui.add_space(8.0);
            actions(ui);
        }
        let limit = child.min_rect().left() - 10.0;
        // brand
        logo(ui.painter(), Pos2::new(inner.left() + 22.0, rect.center().y), 44.0);
        let g = ui.painter().layout_job(grad_text(self.name, 16.0));
        let bx = inner.left() + 52.0;
        let mut x = bx + g.size().x + 14.0;
        if bx + g.size().x < limit + 10.0 {
            ui.painter().galley(Pos2::new(bx, rect.center().y - g.size().y / 2.0), g.clone(), Color32::WHITE);
            // "by 543" — the author's mark, faint next to the name
            let sig = ui.painter().layout_no_wrap("by 543".into(), bold(10.5), ink3().gamma_multiply(0.6));
            let sx = bx + g.size().x + 5.0;
            if sx + sig.size().x < limit {
                ui.painter().galley(Pos2::new(sx, rect.center().y - sig.size().y / 2.0 + 3.0), sig.clone(), Color32::WHITE);
                x += sig.size().x + 5.0;
            }
        }
        self.slot = None;
        if self.center_reserve > 0.0 {
            self.slot = Some(Rect::from_min_size(Pos2::new(x - 4.0, rect.center().y - 17.0), Vec2::new(self.center_reserve, 34.0)));
            x += self.center_reserve + 8.0;
        }
        let room = limit - (x + 14.0);
        if !crumb.is_empty() && room > 40.0 {
            ui.painter().text(Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, "›", font(15.0), ink3());
            let cg = one_line(ui, crumb, font(12.5), ink2(), room);
            ui.painter().galley(Pos2::new(x + 14.0, rect.center().y - cg.size().y / 2.0), cg, ink2());
        }
    }

    /// F1 / F11 + the shortcut sheet. Call every frame.
    pub fn keys_sheet(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            self.show_keys = !self.show_keys;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            let d = !self.dark;
            self.set_dark(ctx, d);
        }
        if !self.show_keys {
            return;
        }
        let mut close = false;
        let resp = egui::Modal::new(egui::Id::unique("prism-keys"))
            .frame(modal_frame())
            .backdrop_color(if dark() { rgba(4, 6, 20, 0.55) } else { rgba(210, 220, 245, 0.55) })
            .show(ctx, |ui| {
                let avail = ctx.content_rect();
                ui.set_width((avail.width() - 120.0).clamp(420.0, 1100.0));
                ui.horizontal(|ui| {
                    heading(ui, "keyboard", t!("คีย์ลัดทั้งหมด"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_btn(ui, "x", t!("ปิด"), false).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(6.0);
                let cols = if ui.available_width() > 900.0 { 3 } else { 2 };
                let h = (avail.height() - 190.0).max(200.0);
                egui::ScrollArea::vertical().id_salt("keys-scroll").max_height(h).min_scrolled_height(h).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.columns(cols, |c| {
                        for (gi, g) in crate::keys::GROUPS.iter().enumerate() {
                            let ui = &mut c[if gi == 0 { 0 } else { (gi).min(cols - 1) }];
                            ui.label(egui::RichText::new(crate::i18n::tr(g.title)).font(bold(14.0)).color(ACCENT));
                            ui.add_space(2.0);
                            for (k, d) in g.keys {
                                ui.horizontal(|ui| {
                                    let w = (ui.available_width() * 0.42).min(170.0);
                                    ui.add_sized([w, 18.0], egui::Label::new(egui::RichText::new(crate::i18n::tr(k)).monospace().size(11.5).color(ink())).truncate());
                                    ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tr(d)).size(12.5).color(ink2())).truncate());
                                });
                            }
                            ui.add_space(12.0);
                        }
                    });
                });
            });
        if close || resp.should_close() {
            self.show_keys = false;
        }
    }

    /// The small menu under the moon / sun button. Picks apply at once; Esc or a press outside closes it.
    fn look_menu(&mut self, ctx: &egui::Context, anchor: Rect) {
        let area = egui::Area::new(egui::Id::new("prism-look-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor.right_bottom() + Vec2::new(8.0, 12.0))
            .pivot(Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(glass_strong())
                    .stroke(Stroke::new(1.0, rim()))
                    .corner_radius(CornerRadius::same(18))
                    .shadow(shadow())
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(236.0);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(egui::RichText::new(t!("ธีม")).font(bold(11.5)).color(ink3()));
                        if let Some(i) = seg(ui, &[("day", t!("สว่าง")), ("moon", t!("มืด"))], self.dark as usize) {
                            self.set_dark(ctx, i == 1);
                        }
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(t!("สไตล์")).font(bold(11.5)).color(ink3()));
                        if let Some(i) = seg(ui, &[("sparkle", t!("แก้ว")), ("plain", t!("คลาสสิก"))], self.classic as usize) {
                            self.set_look(ctx, i == 1);
                        }
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(t!("คลาสสิก: พื้นเรียบ ไม่มีแสงหักเหหรือแอนิเมชัน ใช้เครื่องน้อยกว่า")).size(11.5).color(ink3()));
                    });
            });
        let (pressed, pos, esc) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos(), i.key_pressed(egui::Key::Escape)));
        let outside = pressed && pos.is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p));
        if esc || outside {
            self.show_look = false;
        }
    }

    fn lang_switch(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(78.0, 28.0), Sense::click());
        let resp = resp.on_hover_text(t!("ภาษา / Language"));
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(14), if classic() { field_fill() } else if dark() { rgba(255, 255, 255, 0.08) } else { rgba(255, 255, 255, 0.5) });
        let half = rect.width() / 2.0;
        let en = i18n::is_en();
        let th_r = Rect::from_min_size(rect.min, Vec2::new(half, rect.height())).shrink(2.0);
        let en_r = Rect::from_min_size(rect.min + Vec2::new(half, 0.0), Vec2::new(half, rect.height())).shrink(2.0);
        grad_fill(p, if en { en_r } else { th_r }, 12.0, 1.0);
        p.text(th_r.center(), Align2::CENTER_CENTER, "TH", bold(11.5), if en { ink2() } else { Color32::WHITE });
        p.text(en_r.center(), Align2::CENTER_CENTER, "EN", bold(11.5), if en { Color32::WHITE } else { ink2() });
        if resp.clicked() {
            let want_en = resp.interact_pointer_pos().map(|p| p.x > rect.center().x).unwrap_or(!en);
            if want_en != en {
                i18n::set_lang(want_en);
                self.persist();
                self.lang_changed = true;
            }
        }
    }

    /// Info modal (About + update). Call every frame.
    pub fn about(&mut self, ctx: &egui::Context, before_update: &mut dyn FnMut()) {
        if !self.show_info {
            return;
        }
        let repo = updater::repo_name();
        let link = if repo.is_empty() { String::new() } else { format!("https://github.com/{repo}") };
        let mut close = false;
        let resp = egui::Modal::new(egui::Id::unique("prism-about"))
            .frame(modal_frame())
            .backdrop_color(if dark() { rgba(4, 6, 20, 0.55) } else { rgba(210, 220, 245, 0.55) })
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(70.0), Sense::hover());
                    logo(ui.painter(), r.center(), 64.0);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let g = ui.painter().layout_job(grad_text(self.name, 21.0));
                        let w = g.size().x + 60.0;
                        ui.add_space((ui.available_width() - w).max(0.0) / 2.0);
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        ui.painter().galley(r.min, g, Color32::WHITE);
                        ui.label(egui::RichText::new(format!("v{VERSION}")).size(12.0).color(ink3()));
                    });
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(self.purpose).color(ink2()).size(12.5));
                });
                ui.add_space(12.0);
                egui::Frame::new().fill(if dark() { rgba(255, 255, 255, 0.05) } else { rgba(255, 255, 255, 0.6) }).corner_radius(CornerRadius::same(16)).inner_margin(14).show(ui, |ui| {
                    egui::Grid::new("kv").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                        let k = |ui: &mut Ui, s: &str| {
                            ui.label(egui::RichText::new(s).color(ink3()).size(12.5));
                        };
                        k(ui, t!("เวอร์ชัน"));
                        ui.label(format!("{VERSION} · Rust · egui{}", self.extras));
                        ui.end_row();
                        k(ui, t!("ผู้พัฒนา"));
                        ui.label(AUTHOR);
                        ui.end_row();
                        k(ui, t!("โมเดล AI ที่สร้าง"));
                        ui.label(MODEL);
                        ui.end_row();
                        k(ui, "GitHub");
                        if link.is_empty() {
                            ui.label(egui::RichText::new(t!("ยังไม่ได้ตั้งค่าลิงก์")).color(ink3()));
                        } else if ui.link(&link).clicked() {
                            open_url(&link);
                        }
                        ui.end_row();
                    });
                });
                ui.add_space(10.0);
                // update status zone
                let state = self.upd.lock().unwrap().clone();
                let why = |r: &str| -> &'static str {
                    match r {
                        "norepo" => t!("ยังไม่ได้ตั้งค่าลิงก์ GitHub — ใส่ชื่อ repository ในไฟล์ prism.config.json"),
                        "notfound" => t!("ไม่พบ repository นี้บน GitHub — ลิงก์อาจผิด หรือ repository ยังเป็นแบบส่วนตัว (private) จึงตรวจอัปเดตไม่ได้"),
                        "noversion" => t!("repository นี้ยังไม่มีเลขเวอร์ชัน"),
                        "network" => t!("เชื่อมต่อ GitHub ไม่ได้ — ตรวจอินเทอร์เน็ตแล้วลองใหม่"),
                        "ratelimit" => t!("GitHub จำกัดจำนวนครั้งที่ตรวจได้ต่อชั่วโมง — ลองใหม่ภายหลัง"),
                        "uptodate" => t!("เป็นเวอร์ชันล่าสุดอยู่แล้ว"),
                        "extract" => t!("แตกไฟล์อัปเดตไม่สำเร็จ"),
                        "layout" => t!("ไฟล์อัปเดตมีโครงสร้างไม่ถูกต้อง"),
                        "notprism" => t!("ไฟล์ที่ดาวน์โหลดมาไม่ใช่โปรแกรม Prism"),
                        "noasset" => t!("เวอร์ชันใหม่ยังไม่มีไฟล์ติดตั้งสำหรับ Windows"),
                        _ => t!("เกิดข้อผิดพลาดระหว่างอัปเดต"),
                    }
                };
                let good = |ui: &mut Ui, s: &str| {
                    ui.label(egui::RichText::new(s).color(OK));
                };
                let bad = |ui: &mut Ui, s: &str| {
                    ui.label(egui::RichText::new(s).color(DANGER));
                };
                let busy = |ui: &mut Ui, s: &str| {
                    ui.label(s);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
                    meter(ui.painter(), r, 0.35);
                };
                let mut primary: Option<(&str, &'static str, u8)> = Some(("refresh", t!("ตรวจหาอัปเดต"), 0));
                match &state {
                    Upd::Idle => {
                        caption(
                            ui,
                            if link.is_empty() {
                                t!("ใส่ชื่อ repository ในไฟล์ prism.config.json (เช่น \"owner/prism\") เพื่อเปิดใช้การอัปเดต")
                            } else {
                                t!("กดเพื่อตรวจว่ามีเวอร์ชันใหม่บน GitHub หรือไม่")
                            },
                        );
                    }
                    Upd::Checking => {
                        busy(ui, t!("กำลังตรวจสอบ…"));
                        primary = None;
                    }
                    Upd::Result(Err(e)) => bad(ui, why(e)),
                    Upd::Result(Ok(c)) if !c.has_update => good(ui, &t!("เป็นเวอร์ชันล่าสุดอยู่แล้ว (v{})", c.current)),
                    Upd::Result(Ok(c)) => {
                        good(ui, &t!("มีเวอร์ชันใหม่ v{} (ตอนนี้ใช้ v{})", c.latest, c.current));
                        primary = Some(("download", t!("อัปเดตเลย"), 1));
                    }
                    Upd::Applying => {
                        let st = self.step.lock().unwrap().clone();
                        let s = match st {
                            updater::Step::Download(f) if f > 0.0 => format!("{} {}%", t!("กำลังดาวน์โหลด"), (f * 100.0).round()),
                            updater::Step::Extract => format!("{}…", t!("กำลังแตกไฟล์")),
                            updater::Step::Copy => format!("{}…", t!("กำลังติดตั้ง")),
                            _ => t!("กำลังดาวน์โหลด…").to_string(),
                        };
                        busy(ui, &s);
                        primary = None;
                        ctx.request_repaint_after(std::time::Duration::from_millis(200));
                    }
                    Upd::Done(Ok(v)) => {
                        good(ui, &t!("ติดตั้งเวอร์ชัน {} แล้ว — เริ่มโปรแกรมใหม่เพื่อใช้งาน", v));
                        primary = Some(("refresh", t!("เริ่มโปรแกรมใหม่"), 2));
                    }
                    Upd::Done(Err(e)) => bad(ui, why(e)),
                }
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((ic, label, act)) = primary {
                        if pill(ui, Some(ic), label, Kind::Primary).clicked() {
                            match act {
                                0 => self.start_check(ctx, repo.clone()),
                                1 => {
                                    before_update();
                                    self.start_apply(ctx);
                                }
                                _ => updater::relaunch(),
                            }
                        }
                    }
                    if pill(ui, None, t!("ปิด"), Kind::Secondary).clicked() {
                        close = true;
                    }
                });
            });
        if close || resp.should_close() {
            self.show_info = false;
        }
    }

    fn start_check(&self, ctx: &egui::Context, repo: String) {
        let upd = self.upd.clone();
        *upd.lock().unwrap() = Upd::Checking;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = updater::check(&repo, VERSION);
            *upd.lock().unwrap() = Upd::Result(r);
            ctx.request_repaint();
        });
    }
    fn start_apply(&self, ctx: &egui::Context) {
        let c = match &*self.upd.lock().unwrap() {
            Upd::Result(Ok(c)) => c.clone(),
            _ => return,
        };
        let upd = self.upd.clone();
        let step = self.step.clone();
        *upd.lock().unwrap() = Upd::Applying;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = updater::apply(&c, step);
            *upd.lock().unwrap() = Upd::Done(r);
            ctx.request_repaint();
        });
    }
}

pub fn ellipsize(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(n.saturating_sub(1)).collect();
        o.push('…');
        o
    }
}

pub fn open_url(u: &str) {
    if u.starts_with("https://") {
        let _ = std::process::Command::new("explorer").arg(u).spawn();
    }
}
/// Show a file in Explorer.
pub fn reveal(p: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
}

/// Standard frameless window options for Prism apps.
pub fn native_options(title: &str, icon: Option<egui::IconData>) -> eframe::NativeOptions {
    let (sw, sh) = work_area();
    let (w, h) = (1480.0f32.min(sw * 0.92), 920.0f32.min(sh * 0.92));
    let mut vp = egui::ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_inner_size([w, h])
        .with_min_inner_size([1040.0f32.min(w), 680.0f32.min(h)])
        .with_drag_and_drop(true);
    if let Some(i) = icon {
        vp = vp.with_icon(Arc::new(i));
    }
    eframe::NativeOptions { viewport: vp, centered: true, multisampling: 0, depth_buffer: 0, stencil_buffer: 0, ..Default::default() }
}

/// Window icon: the Prism logo (three concentric rounded squares) rasterised in software.
pub fn logo_icon() -> egui::IconData {
    let n = 64usize;
    let mut px = vec![0u8; n * n * 4];
    let layers: [(f32, f32, [f32; 4], [f32; 4]); 3] = [
        (0.0, 1.0, [142.0, 162.0, 255.0, 0.85], [255.0, 158.0, 199.0, 0.7]),
        (30.0, 0.82, [255.0, 199.0, 154.0, 0.8], [199.0, 155.0, 255.0, 0.7]),
        (60.0, 0.62, [127.0, 227.0, 208.0, 0.85], [255.0, 255.0, 255.0, 0.8]),
    ];
    let c = n as f32 / 2.0;
    for y in 0..n {
        for x in 0..n {
            let mut acc = [0f32; 4];
            for (ang, sc, c0, c1) in layers {
                let (s, co) = (-ang).to_radians().sin_cos();
                let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let (rx, ry) = (dx * co - dy * s, dx * s + dy * co);
                let half = (n as f32 - 4.0) * sc / 2.0;
                let rad = half * 0.69;
                let qx = (rx.abs() - (half - rad)).max(0.0);
                let qy = (ry.abs() - (half - rad)).max(0.0);
                let d = (qx * qx + qy * qy).sqrt() - rad;
                let t = ((rx + ry) / (4.0 * half) + 0.5).clamp(0.0, 1.0);
                let mut col = [0f32; 4];
                for k in 0..4 {
                    col[k] = c0[k] + (c1[k] - c0[k]) * t;
                }
                // white rim
                let rim = (1.0 - (d + 1.0).abs()).clamp(0.0, 1.0);
                let fill = (0.5 - d).clamp(0.0, 1.0) * col[3];
                for k in 0..3 {
                    let v = col[k] * (1.0 - rim) + 255.0 * rim;
                    let a = fill.max(rim);
                    acc[k] = acc[k] * (1.0 - a) + v * a;
                }
                let a = fill.max(rim);
                acc[3] = acc[3] * (1.0 - a) + a;
            }
            let i = (y * n + x) * 4;
            let al = acc[3].max(1e-4);
            px[i] = (acc[0] / al).min(255.0) as u8;
            px[i + 1] = (acc[1] / al).min(255.0) as u8;
            px[i + 2] = (acc[2] / al).min(255.0) as u8;
            px[i + 3] = (acc[3] * 255.0) as u8;
        }
    }
    egui::IconData { rgba: px, width: n as u32, height: n as u32 }
}

pub fn _unused(_: Stroke) {}
pub fn icon_rect(ui: &Ui, r: Rect, name: &str, c: Color32) {
    icons::paint(ui, r, name, 16.0, c)
}

/// Desktop work area (excluding the taskbar) in logical pixels.
#[cfg(windows)]
pub fn work_area() -> (f32, f32) {
    #[repr(C)]
    struct R {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }
    extern "system" {
        fn SystemParametersInfoW(a: u32, b: u32, c: *mut R, d: u32) -> i32;
    }
    let mut r = R { l: 0, t: 0, r: 1920, b: 1040 };
    unsafe {
        SystemParametersInfoW(0x30, 0, &mut r, 0);
    }
    (((r.r - r.l).max(800)) as f32, ((r.b - r.t).max(600)) as f32)
}
#[cfg(not(windows))]
pub fn work_area() -> (f32, f32) {
    (1920.0, 1040.0)
}

/// Lay `text` out on one line, ending in "…" when it does not fit `width`.
pub fn one_line(ui: &Ui, text: &str, f: egui::FontId, c: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), f, c);
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}
