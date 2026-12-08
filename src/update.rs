// Проверка релизов на GitHub и самообновление exe.

use serde::Deserialize;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub enum UpdState {
    Idle,
    Checking,
    UpToDate,
    NoRepo,
    Available {
        version: String,
        asset_url: Option<String>,
        page: String,
        notes: String,
    },
    Downloading {
        version: String,
        progress: f32,
    },
    Error(String),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Принимает "owner/repo" или ссылку https://github.com/owner/repo
pub fn normalize_repo(input: &str) -> Option<String> {
    let mut s = input.trim().trim_end_matches('/').trim_end_matches(".git").to_string();
    for prefix in ["https://", "http://", "www.", "github.com/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
        }
    }
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

fn parse_ver(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (parse_ver(remote), parse_ver(local));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(timeout)
        .user_agent(&format!("RamLimiter/{VERSION}"))
        .build()
}

fn check(repo: &str) -> UpdState {
    let Some(repo) = normalize_repo(repo) else {
        return UpdState::NoRepo;
    };
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = agent(Duration::from_secs(20))
        .get(&url)
        .set("Accept", "application/vnd.github+json")
        .call();
    let rel: Release = match resp {
        Ok(r) => match r.into_json() {
            Ok(j) => j,
            Err(e) => return UpdState::Error(format!("Неверный ответ GitHub: {e}")),
        },
        Err(ureq::Error::Status(404, _)) => {
            return UpdState::Error("В репозитории нет релизов".into())
        }
        Err(ureq::Error::Status(403, _)) => {
            return UpdState::Error("GitHub временно ограничил запросы, попробуйте позже".into())
        }
        Err(ureq::Error::Status(code, _)) => return UpdState::Error(format!("GitHub ответил {code}")),
        Err(e) => return UpdState::Error(format!("Нет соединения: {e}")),
    };
    if !is_newer(&rel.tag_name, VERSION) {
        return UpdState::UpToDate;
    }
    let exe_assets: Vec<&Asset> = rel
        .assets
        .iter()
        .filter(|a| a.name.to_lowercase().ends_with(".exe"))
        .collect();
    let asset = exe_assets
        .iter()
        .find(|a| a.name.to_lowercase().contains("ramlimiter"))
        .or(exe_assets.first())
        .map(|a| a.browser_download_url.clone());
    UpdState::Available {
        version: rel.tag_name.trim_start_matches(['v', 'V']).to_string(),
        asset_url: asset,
        page: rel.html_url,
        notes: rel.body.unwrap_or_default(),
    }
}

pub fn spawn_check(repo: String, state: Arc<Mutex<UpdState>>) {
    if let Ok(mut s) = state.lock() {
        if matches!(*s, UpdState::Checking | UpdState::Downloading { .. }) {
            return;
        }
        *s = UpdState::Checking;
    }
    std::thread::spawn(move || {
        let r = check(&repo);
        if let Ok(mut s) = state.lock() {
            *s = r;
        }
    });
}

fn old_path(exe: &PathBuf) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Удаляет файл, оставшийся от прошлого обновления.
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let old = old_path(&exe);
        for _ in 0..10 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

fn download_and_install(url: &str, version: &str, state: &Arc<Mutex<UpdState>>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let tmp = exe.with_extension("exe.download");
    let resp = agent(Duration::from_secs(600))
        .get(url)
        .call()
        .map_err(|e| format!("Ошибка загрузки: {e}"))?;
    let total: u64 = resp
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("Не удалось создать файл: {e}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Обрыв загрузки: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if total > 0 {
            if let Ok(mut s) = state.lock() {
                *s = UpdState::Downloading {
                    version: version.to_string(),
                    progress: done as f32 / total as f32,
                };
            }
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if done < 100 * 1024 || (total > 0 && done != total) {
        let _ = std::fs::remove_file(&tmp);
        return Err("Файл обновления повреждён".into());
    }
    // Проверяем, что это PE-файл
    let mut head = [0u8; 2];
    std::fs::File::open(&tmp)
        .and_then(|mut f| f.read_exact(&mut head))
        .map_err(|e| e.to_string())?;
    if &head != b"MZ" {
        let _ = std::fs::remove_file(&tmp);
        return Err("Скачанный файл не является программой".into());
    }

    // Работающий exe можно переименовать, но не перезаписать.
    let old = old_path(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("Нет доступа к папке программы: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("Не удалось заменить файл: {e}"));
    }
    std::process::Command::new(&exe)
        .arg("--updated")
        .spawn()
        .map_err(|e| format!("Не удалось запустить новую версию: {e}"))?;
    Ok(())
}

/// Скачивает новую версию, заменяет exe и перезапускает приложение.
/// `before_exit` вызывается перед выходом (сохранение настроек и т.п.).
pub fn spawn_install(
    url: String,
    version: String,
    state: Arc<Mutex<UpdState>>,
    before_exit: Box<dyn FnOnce() + Send>,
) {
    if let Ok(mut s) = state.lock() {
        *s = UpdState::Downloading {
            version: version.clone(),
            progress: 0.0,
        };
    }
    std::thread::spawn(move || match download_and_install(&url, &version, &state) {
        Ok(()) => {
            before_exit();
            std::process::exit(0);
        }
        Err(e) => {
            if let Ok(mut s) = state.lock() {
                *s = UpdState::Error(e);
            }
        }
    });
}
