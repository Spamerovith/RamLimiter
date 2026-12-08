// Интерфейс на egui: тёмная тема, карточки, график, список процессов, лимиты.

use crate::config::{Config, Rule};
use crate::engine::{self, Group, Shared, HISTORY_LEN, MB};
use crate::sys::{self, MemInfo};
use crate::update::{self, UpdState, VERSION};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, Context, CornerRadius, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Layout, Margin, Mesh, Rect, RichText, ScrollArea, Sense, Shape, Slider,
    Stroke, StrokeKind, TextEdit, TextStyle, Ui, Vec2, ViewportCommand, Visuals,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(12, 14, 19);
const CARD: Color32 = Color32::from_rgb(21, 24, 32);
const CARD2: Color32 = Color32::from_rgb(29, 33, 44);
const HOVER: Color32 = Color32::from_rgb(34, 39, 52);
const BORDER: Color32 = Color32::from_rgb(37, 42, 56);
const TEXT: Color32 = Color32::from_rgb(234, 237, 244);
const MUTED: Color32 = Color32::from_rgb(138, 146, 165);
const ACCENT: Color32 = Color32::from_rgb(124, 92, 255);
const ACCENT2: Color32 = Color32::from_rgb(59, 130, 246);
const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const ORANGE: Color32 = Color32::from_rgb(245, 158, 11);
const RED: Color32 = Color32::from_rgb(239, 68, 68);
const OFF: Color32 = Color32::from_rgb(52, 58, 74);

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn load_color(load: f32) -> Color32 {
    if load < 70.0 {
        GREEN
    } else if load < 85.0 {
        ORANGE
    } else {
        RED
    }
}

pub fn fmt_bytes(b: u64) -> String {
    if b >= 1024 * MB {
        format!("{:.1} ГБ", b as f64 / (1024 * MB) as f64)
    } else {
        format!("{} МБ", b / MB)
    }
}

/// Предлагаемый лимит: 70% от текущего объёма, кратно 64 МБ.
fn suggest_mb(ws: u64) -> u64 {
    ((((ws / MB) as f64 * 0.7) / 64.0).round() as u64 * 64).max(64)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

/// Убирает markdown-ссылки "[текст](url)" и выделение из строки описания релиза.
fn strip_md(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match (after.find("]("), after.find(')')) {
            (Some(c), Some(e)) if c < e => {
                out.push_str(&after[..c]);
                rest = &after[e + 1..];
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Processes,
    Limits,
    Log,
    Settings,
}

struct AddDialog {
    name: String,
    ws: u64,
    mb: u64,
    auto: bool,
}

enum Action {
    AddRule(String, u64),
    GoLimits,
}

pub struct App {
    shared: Arc<Mutex<Shared>>,
    upd: Arc<Mutex<UpdState>>,
    tab: Tab,
    search: String,
    new_name: String,
    new_mb: u64,
    minimize_pending: bool,
    save_at: Option<Instant>,
    autostart: bool,
    admin: bool,
    upd_dismissed: bool,
    next_upd_check: Instant,
    toast: Option<(String, Instant)>,
    installing: bool,
    add_dialog: Option<AddDialog>,
    /// Состояние сжатия памяти Windows: None = ещё выясняем.
    compression: Arc<Mutex<Option<Option<bool>>>>,
    compression_changed: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Mutex<Shared>>, minimized: bool, updated: bool) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let toast = updated.then(|| (format!("Обновлено до версии {VERSION}"), Instant::now()));
        let admin = sys::is_admin();
        // Первый запуск: включаем автозапуск по умолчанию
        if !Config::exists() {
            if admin {
                let _ = sys::set_autostart(true);
            }
            if let Ok(s) = shared.lock() {
                s.cfg.save();
            }
        }
        std::thread::spawn(sys::refresh_autostart_path);
        let compression = Arc::new(Mutex::new(None));
        {
            let c = compression.clone();
            std::thread::spawn(move || {
                let v = sys::memory_compression_enabled();
                if let Ok(mut s) = c.lock() {
                    *s = Some(v);
                }
            });
        }
        Self {
            shared,
            upd: Arc::new(Mutex::new(UpdState::Idle)),
            tab: Tab::Processes,
            search: String::new(),
            new_name: String::new(),
            new_mb: 1024,
            minimize_pending: minimized,
            save_at: None,
            autostart: sys::autostart_enabled(),
            admin,
            upd_dismissed: false,
            next_upd_check: Instant::now() + Duration::from_secs(3),
            toast,
            installing: false,
            add_dialog: None,
            compression,
            compression_changed: false,
        }
    }

    fn save_now(&mut self) {
        if let Ok(s) = self.shared.lock() {
            s.cfg.save();
        }
        self.save_at = None;
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if self.save_at.is_some() {
            self.save_now();
        }
        engine::restore_all(&self.shared);
    }
}

fn setup_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut bold_list = Vec::new();
    if let Ok(b) = std::fs::read(dir.clone() + "segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(b)));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "segoe".into());
        }
    }
    for name in ["seguisb.ttf", "segoeuib.ttf"] {
        if let Ok(b) = std::fs::read(dir.clone() + name) {
            fonts.font_data.insert("segoe_b".into(), Arc::new(FontData::from_owned(b)));
            bold_list.push("segoe_b".to_string());
            break;
        }
    }
    if let Ok(b) = std::fs::read(dir + "seguisym.ttf") {
        fonts.font_data.insert("segoe_sym".into(), Arc::new(FontData::from_owned(b)));
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.push("segoe_sym".into());
        }
        bold_list.push("segoe_sym".into());
    }
    let mut prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or(fallbacks);
    bold_list.append(&mut prop);
    fonts.families.insert(bold(), bold_list);
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(15, 17, 23);
    v.faint_bg_color = CARD2;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    let r = CornerRadius::same(8);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.inactive.corner_radius = r;
    v.widgets.hovered.corner_radius = r;
    v.widgets.active.corner_radius = r;
    v.widgets.open.corner_radius = r;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.inactive.bg_fill = CARD2;
    v.widgets.inactive.weak_bg_fill = CARD2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, alpha(ACCENT, 160));
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.slider_width = 180.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(TextStyle::Heading, FontId::new(20.0, bold()));
    });
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(14)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(bold()).size(15.0).color(TEXT));
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(MUTED));
}

/// Большой переключатель ВКЛ/ВЫКЛ.
fn power_toggle(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let size = vec2(118.0, 40.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.18);
    let p = ui.painter();
    let mut bg = mix(OFF, GREEN, t);
    if resp.hovered() {
        bg = mix(bg, Color32::WHITE, 0.08);
    }
    p.rect_filled(rect, 20.0, bg);
    if t > 0.01 {
        p.rect_filled(rect.expand(3.0 * t), 23.0, alpha(GREEN, (40.0 * t) as u8));
        p.rect_filled(rect, 20.0, bg);
    }
    let knob_x = egui::lerp((rect.left() + 20.0)..=(rect.right() - 20.0), t);
    let c = pos2(knob_x, rect.center().y);
    p.circle_filled(c + vec2(0.0, 1.5), 15.0, alpha(Color32::BLACK, 60));
    p.circle_filled(c, 15.0, Color32::WHITE);
    // значок питания на кнопке
    let icon_col = mix(MUTED, GREEN, t);
    p.circle_stroke(c, 6.0, Stroke::new(2.0_f32, icon_col));
    p.line_segment([c + vec2(0.0, -8.5), c + vec2(0.0, -1.5)], Stroke::new(2.4_f32, Color32::WHITE));
    p.line_segment([c + vec2(0.0, -8.0), c + vec2(0.0, -2.0)], Stroke::new(2.0_f32, icon_col));
    let font = FontId::new(14.0, bold());
    if *on {
        p.text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, "ВКЛ", font, alpha(Color32::WHITE, (255.0 * t) as u8));
    } else {
        p.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, "ВЫКЛ", font, alpha(TEXT, (255.0 * (1.0 - t)) as u8));
    }
    resp.on_hover_text(if *on {
        "Ограничение памяти включено. Нажмите, чтобы выключить"
    } else {
        "Ограничение памяти выключено. Нажмите, чтобы включить"
    })
}

fn progress(ui: &mut Ui, frac: f32, color: Color32, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    paint_bar(ui, rect, frac, color);
}

fn paint_bar(ui: &Ui, rect: Rect, frac: f32, color: Color32) {
    let p = ui.painter();
    let r = rect.height() / 2.0;
    p.rect_filled(rect, r, CARD2);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * f).max(rect.height()));
        p.rect_filled(fill, r, color);
    }
}

fn logo(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
    let p = ui.painter();
    // градиент через меш
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), ACCENT);
    mesh.colored_vertex(rect.right_top(), mix(ACCENT, ACCENT2, 0.5));
    mesh.colored_vertex(rect.right_bottom(), ACCENT2);
    mesh.colored_vertex(rect.left_bottom(), mix(ACCENT, ACCENT2, 0.5));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
    // скругляем углы, закрашивая их цветом фона
    p.rect_stroke(rect.expand(4.0), 14.0, Stroke::new(8.0_f32, BG), StrokeKind::Inside);
    let w = rect.width();
    let bottom = rect.top() + w * 0.74;
    for (cx, top) in [(0.30, 0.50), (0.50, 0.28), (0.70, 0.40)] {
        let x = rect.left() + w * cx;
        let r = Rect::from_min_max(pos2(x - w * 0.065, rect.top() + w * top), pos2(x + w * 0.065, bottom));
        p.rect_filled(r, w * 0.065, Color32::WHITE);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if self.minimize_pending {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            self.minimize_pending = false;
        }

        let (mut cfg, groups, mem, history, freed, trims, events, fg_key) = {
            let s = self.shared.lock().unwrap();
            (
                s.cfg.clone(),
                s.groups.clone(),
                s.mem,
                s.history.clone(),
                s.freed_total,
                s.trims_total,
                s.events.clone(),
                s.fg_key.clone(),
            )
        };
        let orig = cfg.clone();

        // Автопроверка обновлений: при старте и раз в 6 часов
        let now = Instant::now();
        if now >= self.next_upd_check {
            self.next_upd_check = now + Duration::from_secs(6 * 3600);
            if cfg.check_updates && update::normalize_repo(&cfg.github_repo).is_some() {
                update::spawn_check(cfg.github_repo.clone(), self.upd.clone());
            }
        }
        let upd_state = self.upd.lock().unwrap().clone();
        if self.installing {
            if let UpdState::Error(e) = &upd_state {
                self.toast = Some((format!("Обновление не удалось: {e}"), Instant::now()));
                self.installing = false;
            }
        }

        egui::TopBottomPanel::top("header")
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 10 }))
            .show_separator_line(false)
            .show(ctx, |ui| self.header(ui, &mut cfg));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 22, right: 22, top: 6, bottom: 18 }))
            .show(ctx, |ui| {
                self.update_banner(ui, &upd_state, &cfg);
                self.stats(ui, &mem, freed, trims, &cfg, &groups);
                ui.add_space(12.0);
                self.chart(ui, &history, &mem);
                ui.add_space(12.0);
                self.tabs(ui, &cfg);
                ui.add_space(10.0);
                match self.tab {
                    Tab::Processes => self.processes_tab(ui, &groups, &mut cfg, &mem, &fg_key),
                    Tab::Limits => self.limits_tab(ui, &groups, &mut cfg),
                    Tab::Log => self.log_tab(ui, &events),
                    Tab::Settings => self.settings_tab(ui, &mut cfg, &upd_state),
                }
            });

        self.draw_add_dialog(ctx, &mut cfg);
        self.draw_toast(ctx);

        if cfg != orig {
            self.shared.lock().unwrap().cfg = cfg;
            self.save_at = Some(Instant::now() + Duration::from_millis(600));
        }
        if let Some(t) = self.save_at {
            let now = Instant::now();
            if now >= t {
                self.save_now();
            } else {
                ctx.request_repaint_after(t - now);
            }
        }
        if matches!(upd_state, UpdState::Checking | UpdState::Downloading { .. }) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        ctx.request_repaint_after(Duration::from_millis(1000));
    }
}

impl App {
    fn header(&mut self, ui: &mut Ui, cfg: &mut Config) {
        ui.horizontal(|ui| {
            logo(ui);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("RamLimiter").family(bold()).size(21.0).color(TEXT));
                ui.label(RichText::new(format!("v{VERSION} · контроль оперативной памяти")).size(12.5).color(MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                power_toggle(ui, &mut cfg.enabled);
                ui.add_space(6.0);
                let (txt, col) = if cfg.enabled {
                    ("Защита активна", GREEN)
                } else {
                    ("Ограничение выключено", MUTED)
                };
                ui.label(RichText::new(txt).color(col).size(13.5));
                ui.add_space(10.0);
                let gear = Button::new(RichText::new("⚙").size(18.0).color(if self.tab == Tab::Settings { Color32::WHITE } else { MUTED }))
                    .fill(if self.tab == Tab::Settings { ACCENT } else { CARD })
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(16)
                    .min_size(vec2(34.0, 32.0));
                if ui.add(gear).on_hover_text("Настройки и автозапуск").clicked() {
                    self.tab = Tab::Settings;
                }
                if self.admin {
                    ui.label(RichText::new("🛡 Администратор").size(12.5).color(MUTED))
                        .on_hover_text("Доступны все процессы, включая системные службы");
                } else {
                    let b = Button::new(RichText::new("🛡 Права администратора").size(12.5).color(MUTED))
                        .fill(CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER))
                        .corner_radius(16);
                    if ui
                        .add(b)
                        .on_hover_text("Перезапустить с правами администратора, чтобы ограничивать\nпроцессы, запущенные от имени системы и других пользователей")
                        .clicked()
                    {
                        self.save_now();
                        if sys::restart_as_admin("--wait") {
                            engine::restore_all(&self.shared);
                            std::process::exit(0);
                        }
                    }
                }
            });
        });
    }

    fn update_banner(&mut self, ui: &mut Ui, st: &UpdState, cfg: &Config) {
        let show = match st {
            UpdState::Available { .. } => !self.upd_dismissed,
            UpdState::Downloading { .. } => true,
            _ => false,
        };
        if !show {
            return;
        }
        let _ = cfg;
        Frame::new()
            .fill(mix(CARD, ACCENT, 0.18))
            .stroke(Stroke::new(1.0_f32, alpha(ACCENT, 140)))
            .corner_radius(14)
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match st {
                    UpdState::Available { version, asset_url, page, notes } => {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(RichText::new(format!("Доступна новая версия {version}")).family(bold()).size(15.0));
                                let first = notes
                                    .lines()
                                    .map(|l| strip_md(l.trim_start_matches(['#', ' ', '-', '*'])))
                                    .find(|l| !l.trim().is_empty())
                                    .unwrap_or_else(|| "Обновить сейчас?".to_string());
                                ui.label(RichText::new(truncate(&first, 90)).size(12.5).color(MUTED));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(Button::new(RichText::new("Позже").color(MUTED)).fill(Color32::TRANSPARENT)).clicked() {
                                    self.upd_dismissed = true;
                                }
                                let _ = page;
                                let b = Button::new(RichText::new("Обновить").family(bold()).color(Color32::WHITE))
                                    .fill(ACCENT)
                                    .min_size(vec2(120.0, 32.0));
                                if ui.add(b).clicked() {
                                    self.installing = true;
                                    match asset_url {
                                        Some(url) => {
                                            let shared = self.shared.clone();
                                            update::spawn_install(
                                                url.clone(),
                                                version.clone(),
                                                self.upd.clone(),
                                                Box::new(move || {
                                                    if let Ok(s) = shared.lock() {
                                                        s.cfg.save();
                                                    }
                                                    engine::restore_all(&shared);
                                                }),
                                            );
                                        }
                                        None => {
                                            *self.upd.lock().unwrap() =
                                                UpdState::Error("В релизе нет файла RamLimiter.exe".into());
                                        }
                                    }
                                }
                            });
                        });
                    }
                    UpdState::Downloading { version, progress: pr } => {
                        ui.label(RichText::new(format!("Загрузка версии {version}… {:.0}%", pr * 100.0)).family(bold()));
                        progress(ui, *pr, ACCENT, 6.0);
                    }
                    _ => {}
                }
            });
        ui.add_space(12.0);
    }

    fn stats(&mut self, ui: &mut Ui, mem: &MemInfo, freed: u64, trims: u64, cfg: &Config, groups: &[Group]) {
        let used = mem.total.saturating_sub(mem.avail);
        let load = mem.load as f32;
        let active_rules = cfg.rules.iter().filter(|r| r.enabled).count();
        let limited_now = cfg
            .rules
            .iter()
            .filter(|r| r.enabled && groups.iter().any(|g| g.key == engine::normalize(&r.name)))
            .count();
        ui.columns(4, |cols| {
            stat_card(
                &mut cols[0],
                "Используется",
                &fmt_bytes(used),
                &format!("из {} · {}%", fmt_bytes(mem.total), mem.load),
                Some((load / 100.0, load_color(load))),
            );
            stat_card(
                &mut cols[1],
                "Свободно",
                &fmt_bytes(mem.avail),
                "доступно приложениям",
                Some((mem.avail as f32 / mem.total.max(1) as f32, ACCENT2)),
            );
            stat_card(
                &mut cols[2],
                "Освобождено",
                &fmt_bytes(freed),
                &format!("{trims} очисток за сеанс"),
                None,
            );
            stat_card(
                &mut cols[3],
                "Лимиты",
                &format!("{active_rules}"),
                &if cfg.enabled {
                    format!("{limited_now} запущено сейчас")
                } else {
                    "ограничение выключено".to_string()
                },
                None,
            );
        });
    }

    fn chart(&mut self, ui: &mut Ui, history: &VecDeque<f32>, mem: &MemInfo) {
        card(ui, |ui| {
            let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            {
                let p = ui.painter();
                p.text(hr.left_center(), Align2::LEFT_CENTER, "Загрузка памяти", FontId::new(15.0, bold()), TEXT);
                let w = p
                    .text(hr.right_center(), Align2::RIGHT_CENTER, format!("{}%", mem.load), FontId::new(15.0, bold()), load_color(mem.load as f32))
                    .width();
                p.text(hr.right_center() - vec2(w + 10.0, 0.0), Align2::RIGHT_CENTER, "последние 3 минуты", FontId::proportional(12.0), MUTED);
            }
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let p = ui.painter();
            for lvl in [25.0, 50.0, 75.0] {
                let y = rect.bottom() - rect.height() * lvl / 100.0;
                p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0_f32, alpha(BORDER, 160)));
            }
            if history.len() < 2 {
                return;
            }
            let step = rect.width() / (HISTORY_LEN - 1) as f32;
            let n = history.len();
            let pts: Vec<egui::Pos2> = history
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let x = rect.right() - (n - 1 - i) as f32 * step;
                    let y = rect.bottom() - rect.height() * (v / 100.0).clamp(0.0, 1.0);
                    pos2(x, y)
                })
                .collect();
            let col = load_color(mem.load as f32);
            let mut mesh = Mesh::default();
            for (i, pt) in pts.iter().enumerate() {
                mesh.colored_vertex(*pt, alpha(col, 70));
                mesh.colored_vertex(pos2(pt.x, rect.bottom()), alpha(col, 0));
                if i > 0 {
                    let b = (i * 2) as u32;
                    mesh.add_triangle(b - 2, b - 1, b);
                    mesh.add_triangle(b - 1, b, b + 1);
                }
            }
            p.add(mesh);
            p.add(Shape::line(pts.clone(), Stroke::new(2.0_f32, col)));
            if let Some(last) = pts.last() {
                p.circle_filled(*last, 4.0, col);
                p.circle_stroke(*last, 7.0, Stroke::new(1.5_f32, alpha(col, 90)));
            }
        });
    }

    fn tabs(&mut self, ui: &mut Ui, cfg: &Config) {
        let items = [
            (Tab::Processes, "Процессы".to_string()),
            (Tab::Limits, if cfg.rules.is_empty() { "Лимиты".to_string() } else { format!("Лимиты · {}", cfg.rules.len()) }),
            (Tab::Log, "Журнал".to_string()),
            (Tab::Settings, "Настройки".to_string()),
        ];
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(12)
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (t, label) in items {
                        let sel = self.tab == t;
                        let b = Button::new(RichText::new(label).size(14.0).color(if sel { Color32::WHITE } else { MUTED }))
                            .fill(if sel { ACCENT } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .corner_radius(9)
                            .min_size(vec2(112.0, 32.0));
                        if ui.add(b).clicked() {
                            self.tab = t;
                        }
                    }
                });
            });
    }

    fn processes_tab(&mut self, ui: &mut Ui, groups: &[Group], cfg: &mut Config, mem: &MemInfo, fg_key: &str) {
        let q = self.search.trim().to_lowercase();
        let list: Vec<&Group> = groups.iter().filter(|g| q.is_empty() || g.key.contains(&q)).collect();
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("🔍  Поиск приложения")
                    .desired_width(280.0)
                    .margin(Margin::symmetric(10, 6)),
            );
            ui.label(RichText::new(format!("{} приложений", list.len())).size(12.5).color(MUTED));
        });
        ui.add_space(6.0);

        let mut action: Option<Action> = None;
        let max_ws = groups.first().map(|g| g.ws).unwrap_or(1).max(1);
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(14)
            .inner_margin(Margin::symmetric(8, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                // заголовок таблицы
                let w = ui.available_width();
                let (hr, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
                let p = ui.painter();
                let f = FontId::proportional(12.0);
                p.text(pos2(hr.left() + 12.0, hr.center().y), Align2::LEFT_CENTER, "ПРИЛОЖЕНИЕ", f.clone(), MUTED);
                p.text(pos2(hr.left() + w * 0.40, hr.center().y), Align2::LEFT_CENTER, "ПРОЦЕССОВ", f.clone(), MUTED);
                p.text(pos2(hr.left() + w * 0.52, hr.center().y), Align2::LEFT_CENTER, "ПАМЯТЬ", f.clone(), MUTED);
                p.text(pos2(hr.right() - 132.0, hr.center().y), Align2::RIGHT_CENTER, "ОБЪЁМ", f, MUTED);

                let row_h = 40.0;
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, list.len(), |ui, range| {
                        for g in &list[range] {
                            let w = ui.available_width();
                            let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                            let p = ui.painter();
                            if resp.hovered() {
                                p.rect_filled(rect.shrink2(vec2(0.0, 2.0)), 9.0, HOVER);
                            }
                            let cy = rect.center().y;
                            let rule = cfg.rules.iter().find(|r| engine::normalize(&r.name) == g.key);
                            let critical = engine::is_critical(&g.key);
                            let is_fg = g.key == fg_key;

                            // имя + метка активного окна
                            let name = truncate(&g.name, 34);
                            let galley_w = p
                                .text(pos2(rect.left() + 12.0, cy), Align2::LEFT_CENTER, &name, FontId::proportional(14.0), TEXT)
                                .width();
                            if is_fg {
                                let x = rect.left() + 12.0 + galley_w + 10.0;
                                p.circle_filled(pos2(x, cy), 3.5, GREEN);
                                p.text(pos2(x + 8.0, cy), Align2::LEFT_CENTER, "активно", FontId::proportional(11.5), GREEN);
                            }
                            p.text(pos2(rect.left() + w * 0.40, cy), Align2::LEFT_CENTER, format!("{}", g.count), FontId::proportional(13.5), MUTED);

                            // полоса памяти
                            let bar = Rect::from_min_size(pos2(rect.left() + w * 0.52, cy - 3.0), vec2((w * 0.25).max(40.0), 6.0));
                            let (frac, col) = match rule {
                                Some(r) if r.enabled && !r.auto => {
                                    let lim = r.limit_mb * MB;
                                    let c = if g.ws > lim + lim / 10 { ORANGE } else { GREEN };
                                    (g.ws as f32 / lim.max(1) as f32, c)
                                }
                                _ => (g.ws as f32 / max_ws as f32, mix(ACCENT, ACCENT2, 0.3)),
                            };
                            paint_bar(ui, bar, frac, col);

                            ui.painter().text(
                                pos2(rect.right() - 132.0, cy),
                                Align2::RIGHT_CENTER,
                                fmt_bytes(g.ws),
                                FontId::new(14.0, bold()),
                                TEXT,
                            );

                            let btn_rect = Rect::from_min_size(pos2(rect.right() - 118.0, cy - 14.0), vec2(108.0, 28.0));
                            if critical {
                                let tip = if g.key == "memory compression" {
                                    "Сжатая память Windows. Сюда попадают данные, выгруженные из приложений,\nв сжатом виде: они занимают в 2–3 раза меньше, чем в самом приложении.\nЕсли мешает, сжатие можно выключить в «Настройках»."
                                } else {
                                    "Системный процесс Windows: RamLimiter его не трогает"
                                };
                                let hr = ui.allocate_rect(btn_rect, Sense::hover());
                                ui.painter().text(btn_rect.center(), Align2::CENTER_CENTER, "системный", FontId::proportional(12.0), MUTED);
                                hr.on_hover_text(tip);
                            } else if let Some(r) = rule {
                                let txt = if r.auto { "Авто".to_string() } else { format!("≤ {}", fmt_bytes(r.limit_mb * MB)) };
                                let b = Button::new(RichText::new(txt).size(12.5).color(if r.enabled { GREEN } else { MUTED }))
                                    .fill(alpha(if r.enabled { GREEN } else { MUTED }, 28))
                                    .stroke(Stroke::new(1.0_f32, alpha(if r.enabled { GREEN } else { MUTED }, 90)))
                                    .corner_radius(14);
                                if ui.put(btn_rect, b).on_hover_text("Открыть настройки лимита").clicked() {
                                    action = Some(Action::GoLimits);
                                }
                            } else {
                                let b = Button::new(RichText::new("+ Лимит").size(12.5).color(TEXT))
                                    .fill(CARD2)
                                    .stroke(Stroke::new(1.0_f32, BORDER))
                                    .corner_radius(14);
                                let suggested = suggest_mb(g.ws);
                                if ui
                                    .put(btn_rect, b)
                                    .on_hover_text(format!("Ограничить память {}", g.name))
                                    .clicked()
                                {
                                    action = Some(Action::AddRule(g.name.clone(), suggested));
                                }
                            }
                        }
                    });
            });
        let _ = mem;
        match action {
            Some(Action::AddRule(name, mb)) => {
                let ws = groups.iter().find(|g| g.name == name).map(|g| g.ws).unwrap_or(0);
                self.add_dialog = Some(AddDialog { name, ws, mb, auto: false });
            }
            Some(Action::GoLimits) => self.tab = Tab::Limits,
            None => {}
        }
    }

    fn limits_tab(&mut self, ui: &mut Ui, groups: &[Group], cfg: &mut Config) {
        // добавление правила вручную
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.new_name)
                        .hint_text("Имя процесса, например chrome.exe")
                        .desired_width(260.0)
                        .margin(Margin::symmetric(10, 6)),
                );
                let can = !self.new_name.trim().is_empty();
                let b = Button::new(RichText::new("Добавить лимит…").color(Color32::WHITE)).fill(if can { ACCENT } else { OFF });
                if ui.add_enabled(can, b).clicked() {
                    let key = engine::normalize(&self.new_name);
                    if engine::is_critical(&key) {
                        self.toast = Some(("Системные процессы ограничивать нельзя".into(), Instant::now()));
                    } else {
                        let ws = groups.iter().find(|g| g.key == key).map(|g| g.ws).unwrap_or(0);
                        let mb = if ws > 0 { suggest_mb(ws) } else { self.new_mb };
                        self.add_dialog = Some(AddDialog { name: self.new_name.trim().to_string(), ws, mb, auto: false });
                        self.new_name.clear();
                    }
                }
            });
            hint(ui, "Когда приложение превышает лимит, RamLimiter мягко выгружает лишнее из его оперативной памяти. Данные не теряются и возвращаются мгновенно при обращении.");
        });
        ui.add_space(10.0);

        if cfg.rules.is_empty() {
            card(ui, |ui| {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Лимитов пока нет").family(bold()).size(16.0));
                    hint(ui, "Нажмите «+ Лимит» напротив приложения во вкладке «Процессы» или добавьте его вручную выше.");
                });
                ui.add_space(20.0);
            });
            return;
        }

        let mut remove: Option<usize> = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, r) in cfg.rules.iter_mut().enumerate() {
                let key = engine::normalize(&r.name);
                let g = groups.iter().find(|g| g.key == key);
                let cur = g.map(|g| g.ws).unwrap_or(0);
                let lim = r.limit_mb * MB;
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut r.enabled, "");
                        ui.label(RichText::new(&r.name).family(bold()).size(15.0).color(if r.enabled { TEXT } else { MUTED }));
                        match g {
                            Some(g) => {
                                ui.label(RichText::new(format!("· {} проц.", g.count)).size(12.5).color(MUTED));
                            }
                            None => {
                                ui.label(RichText::new("· не запущено").size(12.5).color(MUTED));
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let del = Button::new(RichText::new("✕").color(MUTED)).fill(Color32::TRANSPARENT).min_size(vec2(30.0, 30.0));
                            if ui.add(del).on_hover_text("Удалить лимит").clicked() {
                                remove = Some(i);
                            }
                            if !r.auto {
                                ui.add(egui::DragValue::new(&mut r.limit_mb).range(64..=262_144).speed(16).suffix(" МБ"));
                                ui.add(Slider::new(&mut r.limit_mb, 64..=32_768).logarithmic(true).show_value(false));
                            }
                            ui.add_space(6.0);
                            ui.checkbox(&mut r.auto, "Авто")
                                .on_hover_text("RamLimiter сам решает, сколько памяти оставить приложению,\nв зависимости от загрузки памяти компьютера");
                        });
                    });
                    if r.auto {
                        progress(ui, cur as f32 / groups.first().map(|g| g.ws).unwrap_or(1).max(1) as f32, if r.enabled { ACCENT } else { OFF }, 6.0);
                        let status = match g {
                            None => "Авто-режим · приложение не запущено".to_string(),
                            Some(_) if !r.enabled => format!("Сейчас {} · лимит выключен", fmt_bytes(cur)),
                            Some(_) => format!(
                                "Сейчас {} · авто: ужимается, когда память загружена больше чем на 70%",
                                fmt_bytes(cur)
                            ),
                        };
                        hint(ui, &status);
                        return;
                    }
                    let over = cur > lim;
                    let col = if !r.enabled { OFF } else if over { ORANGE } else { GREEN };
                    progress(ui, cur as f32 / lim.max(1) as f32, col, 6.0);
                    let status = if g.is_none() {
                        format!("Лимит {}", fmt_bytes(lim))
                    } else if !r.enabled {
                        format!("Сейчас {} · лимит выключен", fmt_bytes(cur))
                    } else if over {
                        format!("Сейчас {} из {} · ужимается", fmt_bytes(cur), fmt_bytes(lim))
                    } else {
                        format!("Сейчас {} из {} · в пределах лимита", fmt_bytes(cur), fmt_bytes(lim))
                    };
                    hint(ui, &status);
                });
                ui.add_space(8.0);
            }
        });
        if let Some(i) = remove {
            cfg.rules.remove(i);
        }
    }

    fn log_tab(&mut self, ui: &mut Ui, events: &VecDeque<String>) {
        card(ui, |ui| {
            if events.is_empty() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Событий пока нет").family(bold()).size(16.0));
                    hint(ui, "Здесь появятся записи, когда RamLimiter освободит память.");
                });
                ui.add_space(16.0);
                return;
            }
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for e in events {
                    let (time, text) = e.split_at(e.find("  ").unwrap_or(0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(time).monospace().size(12.5).color(MUTED));
                        ui.label(RichText::new(text.trim()).size(13.5));
                    });
                }
            });
        });
    }

    fn settings_tab(&mut self, ui: &mut Ui, cfg: &mut Config, upd: &UpdState) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.columns(2, |cols| {
                let ui = &mut cols[0];
                card(ui, |ui| {
                    section_title(ui, "Работа без подвисаний");
                    ui.checkbox(&mut cfg.skip_foreground, "Не трогать активное приложение");
                    hint(ui, "Приложение, с которым вы сейчас работаете, не ужимается, пока его окно в фокусе.");
                    ui.checkbox(&mut cfg.low_priority, "Понижать приоритет памяти у ограниченных");
                    hint(ui, "Windows будет в первую очередь освобождать память фоновых приложений с лимитом.");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("Частота проверки");
                        ui.add(Slider::new(&mut cfg.interval_ms, 500..=5000).step_by(250.0).suffix(" мс"));
                    });
                });
                ui.add_space(10.0);
                card(ui, |ui| {
                    section_title(ui, "Умная очистка");
                    ui.checkbox(&mut cfg.auto_trim, "Освобождать память при высокой загрузке");
                    hint(ui, "Когда памяти мало, RamLimiter ужимает самые тяжёлые фоновые приложения, даже без лимитов.");
                    ui.add_enabled_ui(cfg.auto_trim, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Порог загрузки");
                            ui.add(Slider::new(&mut cfg.auto_threshold, 50..=97).suffix("%"));
                        });
                        ui.horizontal(|ui| {
                            ui.label("Только приложения от");
                            ui.add(egui::DragValue::new(&mut cfg.auto_min_mb).range(50..=16_384).speed(10).suffix(" МБ"));
                        });
                        ui.label(RichText::new("Исключения (через запятую)").size(13.0));
                        ui.add(
                            TextEdit::singleline(&mut cfg.exclusions)
                                .hint_text("например obs64.exe, discord.exe")
                                .desired_width(f32::INFINITY)
                                .margin(Margin::symmetric(10, 6)),
                        );
                    });
                });
                ui.add_space(10.0);
                card(ui, |ui| {
                    section_title(ui, "Сжатие памяти Windows");
                    let state = self.compression.lock().ok().and_then(|s| *s);
                    match state {
                        None => hint(ui, "Проверяем состояние…"),
                        Some(None) => hint(ui, "Не удалось узнать состояние сжатия памяти."),
                        Some(Some(on)) => {
                            let mut v = on;
                            let resp = ui.add_enabled(self.admin, egui::Checkbox::new(&mut v, "Сжимать выгруженную память"));
                            if resp.changed() {
                                if sys::set_memory_compression(v) {
                                    *self.compression.lock().unwrap() = Some(Some(v));
                                    self.compression_changed = true;
                                } else {
                                    self.toast = Some(("Не удалось изменить сжатие памяти".into(), Instant::now()));
                                }
                            }
                        }
                    }
                    hint(ui, "Процесс «Memory Compression» растёт, потому что Windows сжимает данные, выгруженные из приложений. Сжатые данные занимают в 2–3 раза меньше места. Если выключить сжатие, они будут уходить в файл подкачки на диске: «Memory Compression» исчезнет, но возврат данных станет медленнее.");
                    if self.compression_changed {
                        ui.label(RichText::new("Изменение вступит в силу после перезагрузки компьютера").size(12.5).color(ORANGE));
                    }
                    if !self.admin {
                        hint(ui, "Для изменения нужны права администратора.");
                    }
                });

                let ui = &mut cols[1];
                card(ui, |ui| {
                    section_title(ui, "Запуск");
                    let mut a = self.autostart;
                    if ui.checkbox(&mut a, "Запускать вместе с Windows").changed() {
                        match sys::set_autostart(a) {
                            Ok(()) => {
                                self.autostart = a;
                                let msg = if a { "Автозапуск включён" } else { "Автозапуск выключен" };
                                self.toast = Some((msg.into(), Instant::now()));
                            }
                            Err(e) => self.toast = Some((format!("Автозапуск: {e}"), Instant::now())),
                        }
                    }
                    hint(ui, "Запускается свёрнутым при входе в Windows сразу с правами администратора, без окна подтверждения.");
                    ui.add_space(4.0);
                    if self.admin {
                        hint(ui, "Запущено с правами администратора: доступны все процессы.");
                    } else {
                        hint(ui, "Без прав администратора ограничиваются только ваши приложения.");
                        if ui.button("Перезапустить от администратора").clicked() {
                            self.save_now();
                            if sys::restart_as_admin("--wait") {
                                engine::restore_all(&self.shared);
                                std::process::exit(0);
                            }
                        }
                    }
                });
                ui.add_space(10.0);
                card(ui, |ui| {
                    section_title(ui, "Обновления");
                    ui.label(RichText::new(format!("Текущая версия: {VERSION}")).size(13.0).color(MUTED));
                    ui.checkbox(&mut cfg.check_updates, "Проверять новые релизы на GitHub");
                    ui.label(RichText::new("Репозиторий GitHub").size(13.0));
                    ui.add(
                        TextEdit::singleline(&mut cfg.github_repo)
                            .hint_text("owner/repo или ссылка на репозиторий")
                            .desired_width(f32::INFINITY)
                            .margin(Margin::symmetric(10, 6)),
                    );
                    ui.horizontal(|ui| {
                        let checking = matches!(upd, UpdState::Checking);
                        if ui.add_enabled(!checking, Button::new("Проверить сейчас")).clicked() {
                            self.upd_dismissed = false;
                            update::spawn_check(cfg.github_repo.clone(), self.upd.clone());
                        }
                        let (txt, col) = match upd {
                            UpdState::Idle => (String::new(), MUTED),
                            UpdState::Checking => ("Проверка…".into(), MUTED),
                            UpdState::UpToDate => ("✓ Установлена последняя версия".into(), GREEN),
                            UpdState::NoRepo => ("Укажите репозиторий".into(), ORANGE),
                            UpdState::Available { version, .. } => (format!("Доступна версия {version}"), ACCENT),
                            UpdState::Downloading { progress, .. } => (format!("Загрузка {:.0}%", progress * 100.0), ACCENT),
                            UpdState::Error(e) => (e.clone(), RED),
                        };
                        ui.label(RichText::new(txt).size(13.0).color(col));
                    });
                    if let UpdState::Available { .. } = upd {
                        if self.upd_dismissed && ui.button("Показать предложение обновления").clicked() {
                            self.upd_dismissed = false;
                        }
                    }
                });
            });
        });
    }

    /// Окно «Сколько памяти разрешить приложению?»
    fn draw_add_dialog(&mut self, ctx: &Context, cfg: &mut Config) {
        let Some(d) = self.add_dialog.as_mut() else { return };
        let mut close = false;
        let mut confirm = false;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("add_dim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                if ui.allocate_response(screen.size(), Sense::click()).clicked() {
                    close = true;
                }
                ui.painter().rect_filled(screen, 0.0, alpha(Color32::BLACK, 150));
            });
        egui::Area::new(egui::Id::new("add_dialog"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, alpha(ACCENT, 160)))
                    .corner_radius(16)
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.label(RichText::new(format!("Лимит для {}", d.name)).family(bold()).size(18.0));
                        if d.ws > 0 {
                            hint(ui, &format!("Сейчас использует {}", fmt_bytes(d.ws)));
                        } else {
                            hint(ui, "Сейчас не запущено");
                        }
                        ui.add_space(8.0);

                        // Переключатель режима
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (auto, label) in [(false, "Свой лимит"), (true, "Авто")] {
                                let sel = d.auto == auto;
                                let b = Button::new(RichText::new(label).color(if sel { Color32::WHITE } else { MUTED }))
                                    .fill(if sel { ACCENT } else { CARD2 })
                                    .stroke(Stroke::new(1.0_f32, if sel { ACCENT } else { BORDER }))
                                    .corner_radius(9)
                                    .min_size(vec2(130.0, 32.0));
                                if ui.add(b).clicked() {
                                    d.auto = auto;
                                }
                            }
                        });
                        ui.add_space(6.0);

                        if d.auto {
                            hint(ui, "RamLimiter сам подбирает лимит: пока памяти хватает, приложение не трогается. Когда память загружена больше чем на 70%, оно ужимается на четверть, больше 85% — вдвое.");
                        } else {
                            ui.horizontal(|ui| {
                                ui.add(Slider::new(&mut d.mb, 64..=32_768).logarithmic(true).show_value(false));
                                ui.add(egui::DragValue::new(&mut d.mb).range(64..=262_144).speed(16).suffix(" МБ"));
                            });
                            ui.horizontal(|ui| {
                                let mut presets: Vec<(String, u64)> = Vec::new();
                                if d.ws > 0 {
                                    let cur = d.ws / MB;
                                    presets.push(("−25%".into(), (cur * 3 / 4).max(64)));
                                    presets.push(("−50%".into(), (cur / 2).max(64)));
                                }
                                presets.push(("512 МБ".into(), 512));
                                presets.push(("1 ГБ".into(), 1024));
                                presets.push(("2 ГБ".into(), 2048));
                                for (label, mb) in presets {
                                    if ui.add(Button::new(RichText::new(label).size(12.5)).corner_radius(12)).clicked() {
                                        d.mb = mb;
                                    }
                                }
                            });
                            hint(ui, "Когда приложение превысит лимит, лишнее мягко выгрузится из оперативной памяти.");
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let ok = Button::new(RichText::new("Добавить").family(bold()).color(Color32::WHITE))
                                .fill(ACCENT)
                                .min_size(vec2(140.0, 34.0));
                            if ui.add(ok).clicked() {
                                confirm = true;
                            }
                            if ui.add(Button::new(RichText::new("Отмена").color(MUTED)).min_size(vec2(100.0, 34.0))).clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            confirm = true;
        }
        if confirm {
            let key = engine::normalize(&d.name);
            let (name, mb, auto) = (d.name.clone(), d.mb, d.auto);
            if let Some(r) = cfg.rules.iter_mut().find(|r| engine::normalize(&r.name) == key) {
                r.limit_mb = mb;
                r.auto = auto;
                r.enabled = true;
            } else {
                cfg.rules.push(Rule { name: name.clone(), limit_mb: mb, enabled: true, auto });
            }
            let what = if auto { "авто-лимит".to_string() } else { format!("лимит {}", fmt_bytes(mb * MB)) };
            self.toast = Some((format!("{name}: {what}"), Instant::now()));
            close = true;
        }
        if close {
            self.add_dialog = None;
        }
    }

    fn draw_toast(&mut self, ctx: &Context) {
        let Some((text, at)) = &self.toast else { return };
        let age = at.elapsed().as_secs_f32();
        if age > 3.0 {
            self.toast = None;
            return;
        }
        let a = (if age < 0.2 { age / 0.2 } else if age > 2.6 { (3.0 - age) / 0.4 } else { 1.0 }).clamp(0.0, 1.0);
        egui::Area::new(egui::Id::new("toast"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0 + (1.0 - a) * 10.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(alpha(CARD2, (245.0 * a) as u8))
                    .stroke(Stroke::new(1.0_f32, alpha(ACCENT, (180.0 * a) as u8)))
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text.as_str()).color(alpha(TEXT, (255.0 * a) as u8)));
                    });
            });
        ctx.request_repaint();
    }
}

fn stat_card(ui: &mut Ui, title: &str, value: &str, sub: &str, bar: Option<(f32, Color32)>) {
    card(ui, |ui| {
        ui.set_min_height(84.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(title).size(12.5).color(MUTED));
        ui.label(RichText::new(value).family(bold()).size(25.0).color(TEXT));
        ui.label(RichText::new(sub).size(12.0).color(MUTED));
        if let Some((f, c)) = bar {
            ui.add_space(2.0);
            progress(ui, f, c, 5.0);
        }
    });
}

#[allow(dead_code)]
fn _unused(_: Vec2) {}
