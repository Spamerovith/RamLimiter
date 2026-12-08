#![windows_subsystem = "windows"]

mod config;
mod engine;
mod icon;
mod sys;
mod ui;
mod update;

use eframe::egui;
use std::sync::Arc;

pub const APP_TITLE: &str = "RamLimiter";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let minimized = has("--minimized");
    let wait = has("--wait") || has("--updated");

    update::cleanup_old();

    // Один экземпляр. При перезапуске (обновление, права администратора)
    // ждём, пока старый процесс завершится.
    let mut tries = 0;
    // --no-elevate: служебный режим для проверки (без UAC и без проверки экземпляра)
    while !has("--no-elevate") && !sys::acquire_single_instance("Local\\RamLimiter.SingleInstance") {
        if wait && tries < 60 {
            tries += 1;
            std::thread::sleep(std::time::Duration::from_millis(200));
            continue;
        }
        sys::activate_window(APP_TITLE);
        return Ok(());
    }

    // Сразу при запуске просим права администратора (окно UAC Windows).
    // Если пользователь откажется, продолжаем работу без них.
    if !sys::is_admin() && !has("--no-elevate") {
        let mut params: Vec<&str> = args.iter().map(|s| s.as_str()).filter(|a| *a != "--wait").collect();
        params.push("--wait");
        if sys::restart_as_admin(&params.join(" ")) {
            return Ok(());
        }
    }

    sys::enable_privileges();
    let cfg = config::Config::load();
    let shared = engine::start(cfg);

    let icon = egui::IconData {
        rgba: icon::icon_rgba(64),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_inner_size([1040.0, 800.0])
            .with_min_inner_size([780.0, 560.0])
            .with_icon(Arc::new(icon)),
        vsync: true,
        ..Default::default()
    };
    let updated = has("--updated");
    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, shared, minimized, updated)))),
    )
}
