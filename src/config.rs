use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Репозиторий GitHub по умолчанию для проверки обновлений (формат owner/repo).
/// Можно поменять в настройках приложения.
pub const DEFAULT_REPO: &str = "Spamerovith/RamLimiter";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub limit_mb: u64,
    pub enabled: bool,
    /// Авто-режим: лимит подбирается сам по загрузке памяти.
    pub auto: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            limit_mb: 1024,
            enabled: true,
            auto: false,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Главный переключатель ВКЛ/ВЫКЛ.
    pub enabled: bool,
    pub rules: Vec<Rule>,
    /// Не трогать приложение, окно которого сейчас активно.
    pub skip_foreground: bool,
    /// Понижать приоритет памяти у ограниченных приложений.
    pub low_priority: bool,
    /// Интервал опроса, мс.
    pub interval_ms: u64,
    /// Умная очистка при высокой загрузке памяти.
    pub auto_trim: bool,
    pub auto_threshold: u32,
    pub auto_min_mb: u64,
    /// Исключения умной очистки через запятую.
    pub exclusions: String,
    pub github_repo: String,
    pub check_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            rules: Vec::new(),
            skip_foreground: true,
            low_priority: true,
            interval_ms: 1000,
            auto_trim: true,
            auto_threshold: 85,
            auto_min_mb: 300,
            exclusions: String::new(),
            github_repo: DEFAULT_REPO.to_string(),
            check_updates: true,
        }
    }
}

fn path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("RamLimiter").join("config.json")
}

impl Config {
    pub fn exists() -> bool {
        path().exists()
    }

    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .map(|mut c| {
                if c.github_repo.trim().is_empty() {
                    c.github_repo = DEFAULT_REPO.to_string();
                }
                c
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }
}
