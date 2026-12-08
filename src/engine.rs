// Фоновый движок: опрос процессов, применение лимитов, умная очистка.

use crate::config::Config;
use crate::sys::{self, MemInfo};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MB: u64 = 1024 * 1024;
pub const HISTORY_LEN: usize = 180;
const RULE_COOLDOWN: Duration = Duration::from_secs(10);
const AUTO_RULE_START: u32 = 70;
const AUTO_RULE_HARD: u32 = 85;
const AUTO_COOLDOWN: Duration = Duration::from_secs(30);
const AUTO_MAX_PER_TICK: usize = 5;

/// Системные процессы, которые не трогаем никогда.
const CRITICAL: &[&str] = &[
    "system",
    "registry",
    "memory compression",
    "secure system",
    "[system process]",
    "system idle process",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "winlogon.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "ramlimiter.exe",
];

/// Не трогаем при умной очистке (оболочка Windows, звук, ввод, антивирус).
const AUTO_SKIP: &[&str] = &[
    "svchost.exe",
    "explorer.exe",
    "audiodg.exe",
    "sihost.exe",
    "ctfmon.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "msmpeng.exe",
    "taskmgr.exe",
];

pub fn normalize(name: &str) -> String {
    let n = name.trim().to_lowercase();
    if n.is_empty() || n.contains('.') {
        n
    } else {
        format!("{n}.exe")
    }
}

pub fn is_critical(key: &str) -> bool {
    CRITICAL.contains(&key)
}

#[derive(Clone)]
pub struct Group {
    pub name: String,
    pub key: String,
    pub count: usize,
    pub ws: u64,
    pub private: u64,
}

pub struct Shared {
    pub cfg: Config,
    pub groups: Vec<Group>,
    pub mem: MemInfo,
    pub history: VecDeque<f32>,
    pub freed_total: u64,
    pub trims_total: u64,
    pub events: VecDeque<String>,
    pub fg_key: String,
    pub lowered: HashSet<u32>,
}

pub fn start(cfg: Config) -> Arc<Mutex<Shared>> {
    let shared = Arc::new(Mutex::new(Shared {
        cfg,
        groups: Vec::new(),
        mem: sys::memory_status(),
        history: VecDeque::with_capacity(HISTORY_LEN),
        freed_total: 0,
        trims_total: 0,
        events: VecDeque::new(),
        fg_key: String::new(),
        lowered: HashSet::new(),
    }));
    let s2 = shared.clone();
    std::thread::Builder::new()
        .name("ram-engine".into())
        .spawn(move || run(s2))
        .expect("engine thread");
    shared
}

/// Возвращает обычный приоритет памяти всем процессам, которым мы его понижали.
pub fn restore_all(shared: &Arc<Mutex<Shared>>) {
    let pids: Vec<u32> = match shared.lock() {
        Ok(mut s) => s.lowered.drain().collect(),
        Err(_) => return,
    };
    for pid in pids {
        sys::set_memory_priority(pid, sys::MEM_PRIORITY_NORMAL);
    }
}

fn fmt_mb(b: u64) -> String {
    if b >= 1024 * MB {
        format!("{:.1} ГБ", b as f64 / (1024 * MB) as f64)
    } else {
        format!("{} МБ", b / MB)
    }
}

fn run(shared: Arc<Mutex<Shared>>) {
    let self_pid = sys::current_pid();
    let mut last_trim: HashMap<u32, Instant> = HashMap::new();
    // Цели авто-лимитов: (байт, жёсткий режим)
    let mut auto_targets: HashMap<String, (u64, bool)> = HashMap::new();
    let mut tick: u64 = 0;

    loop {
        let t0 = Instant::now();
        tick += 1;
        let cfg = match shared.lock() {
            Ok(s) => s.cfg.clone(),
            Err(_) => return,
        };

        let mut procs = sys::list_processes();
        let mem = sys::memory_status();
        let fg_pid = sys::foreground_pid();
        let fg_key = procs
            .iter()
            .find(|p| p.pid == fg_pid)
            .map(|p| p.key.clone())
            .unwrap_or_default();

        let mut freed = 0u64;
        let mut trims = 0u64;
        let mut events: Vec<String> = Vec::new();
        let mut newly_lowered: Vec<u32> = Vec::new();
        let now = Instant::now();
        let cooled = |m: &HashMap<u32, Instant>, pid: u32, cd: Duration| {
            m.get(&pid).map(|t| now.duration_since(*t) >= cd).unwrap_or(true)
        };
        // Приложение в фокусе не трогаем целиком (все его процессы),
        // чтобы не было подвисаний в том, с чем сейчас работает пользователь.
        let protected = |key: &str| cfg.skip_foreground && !fg_key.is_empty() && key == fg_key;

        if cfg.enabled {
            // 1. Лимиты на приложения
            let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
            for (i, p) in procs.iter().enumerate() {
                by_key.entry(p.key.as_str()).or_default().push(i);
            }
            let by_key: HashMap<String, Vec<usize>> =
                by_key.into_iter().map(|(k, v)| (k.to_string(), v)).collect();

            for rule in cfg.rules.iter().filter(|r| r.enabled) {
                let key = normalize(&rule.name);
                if key.is_empty() || is_critical(&key) || protected(&key) {
                    continue;
                }
                let Some(idx) = by_key.get(&key) else { continue };
                let total: u64 = idx.iter().map(|&i| procs[i].ws).sum();
                if total == 0 {
                    continue;
                }
                // Авто-режим: лимит подстраивается под загрузку памяти.
                // Пока памяти хватает, приложение не трогаем вовсе.
                let (limit, cooldown) = if rule.auto {
                    if mem.load < AUTO_RULE_START {
                        auto_targets.remove(&key);
                        continue;
                    }
                    let hard = mem.load >= AUTO_RULE_HARD;
                    let factor = if hard { 0.5 } else { 0.75 };
                    let entry = auto_targets
                        .entry(key.clone())
                        .or_insert((((total as f64) * factor) as u64, hard));
                    if hard && !entry.1 {
                        *entry = ((entry.0 as f64 * 0.66) as u64, true);
                    }
                    let tgt = entry.0.max(64 * MB);
                    if total <= tgt + (tgt / 10).max(32 * MB) {
                        continue;
                    }
                    (tgt, AUTO_COOLDOWN)
                } else {
                    // Запас над лимитом, чтобы не ужимать приложение туда-обратно
                    // (каждое лишнее ужатие раздувает «Memory Compression»).
                    let limit = rule.limit_mb * MB;
                    let slack = (limit / 10).max(32 * MB);
                    if total <= limit + slack {
                        continue;
                    }
                    (limit - limit / 20, RULE_COOLDOWN)
                };
                let mut group_freed = 0u64;
                let mut order = idx.clone();
                order.sort_by(|a, b| procs[*b].ws.cmp(&procs[*a].ws));
                for i in order {
                    let (pid, ws) = (procs[i].pid, procs[i].ws);
                    if pid == self_pid || !cooled(&last_trim, pid, cooldown) {
                        continue;
                    }
                    let share = (limit as f64 * ws as f64 / total as f64) as u64;
                    let target = share.max(8 * MB);
                    if ws <= target + 4 * MB || (rule.auto && ws < 64 * MB) {
                        continue;
                    }
                    if cfg.low_priority {
                        newly_lowered.push(pid);
                    }
                    if let Some(after) = sys::trim_to(pid, target) {
                        group_freed += ws.saturating_sub(after);
                        procs[i].ws = after;
                    }
                    last_trim.insert(pid, now);
                }
                if group_freed >= MB {
                    trims += 1;
                    freed += group_freed;
                    events.push(format!(
                        "{}: {} — освобождено {}",
                        rule.name,
                        if rule.auto { format!("авто (загрузка {}%)", mem.load) } else { format!("лимит {}", fmt_mb(rule.limit_mb * MB)) },
                        fmt_mb(group_freed)
                    ));
                }
            }

            // 2. Умная очистка при высокой загрузке памяти
            if cfg.auto_trim && mem.load >= cfg.auto_threshold {
                let excl: Vec<String> = cfg
                    .exclusions
                    .split([',', ';', '\n', ' '])
                    .map(normalize)
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut cands: Vec<usize> = (0..procs.len())
                    .filter(|&i| {
                        let p = &procs[i];
                        p.pid > 4
                            && p.pid != self_pid
                            && p.ws >= cfg.auto_min_mb * MB
                            && !protected(&p.key)
                            && !is_critical(&p.key)
                            && !AUTO_SKIP.contains(&p.key.as_str())
                            && !excl.contains(&p.key)
                            && cooled(&last_trim, p.pid, AUTO_COOLDOWN)
                    })
                    .collect();
                cands.sort_by(|a, b| procs[*b].ws.cmp(&procs[*a].ws));
                cands.truncate(AUTO_MAX_PER_TICK);
                let mut auto_freed = 0u64;
                let mut names: Vec<String> = Vec::new();
                for i in cands {
                    let (pid, ws) = (procs[i].pid, procs[i].ws);
                    if let Some(after) = sys::trim_to(pid, ws / 2) {
                        let f = ws.saturating_sub(after);
                        if f >= MB {
                            auto_freed += f;
                            if !names.contains(&procs[i].name) {
                                names.push(procs[i].name.clone());
                            }
                        }
                        procs[i].ws = after;
                    }
                    last_trim.insert(pid, now);
                }
                if auto_freed >= MB {
                    trims += 1;
                    freed += auto_freed;
                    events.push(format!(
                        "Умная очистка (загрузка {}%): {} — освобождено {}",
                        mem.load,
                        names.join(", "),
                        fmt_mb(auto_freed)
                    ));
                }
            }
        }

        // Сам RamLimiter тоже не держит лишнего, пока его окно не в фокусе
        if fg_pid != self_pid && tick % 15 == 3 {
            sys::trim_to(self_pid, 0);
        }

        // Не держим записи об умерших процессах
        if tick % 30 == 0 {
            let alive: HashSet<u32> = procs.iter().map(|p| p.pid).collect();
            last_trim.retain(|pid, _| alive.contains(pid));
        }

        // Группировка по имени (как в диспетчере задач)
        let mut map: HashMap<String, Group> = HashMap::new();
        for p in &procs {
            if p.ws == 0 && p.private == 0 {
                continue;
            }
            let g = map.entry(p.key.clone()).or_insert_with(|| Group {
                name: p.name.clone(),
                key: p.key.clone(),
                count: 0,
                ws: 0,
                private: 0,
            });
            g.count += 1;
            g.ws += p.ws;
            g.private += p.private;
        }
        let mut groups: Vec<Group> = map.into_values().collect();
        groups.sort_by(|a, b| b.ws.cmp(&a.ws));

        // Понижение/восстановление приоритета памяти
        let to_restore: Vec<u32>;
        {
            let Ok(mut s) = shared.lock() else { return };
            let mut lower_now = Vec::new();
            for pid in newly_lowered {
                if s.lowered.insert(pid) {
                    lower_now.push(pid);
                }
            }
            to_restore = if !s.cfg.enabled || !s.cfg.low_priority {
                s.lowered.drain().collect()
            } else {
                Vec::new()
            };
            if !lower_now.is_empty() {
                drop(s);
                for pid in lower_now {
                    sys::set_memory_priority(pid, sys::MEM_PRIORITY_LOW);
                }
            }
        }
        for pid in to_restore {
            sys::set_memory_priority(pid, sys::MEM_PRIORITY_NORMAL);
        }

        let mem_after = if freed > 0 { sys::memory_status() } else { mem };
        {
            let Ok(mut s) = shared.lock() else { return };
            s.groups = groups;
            s.mem = mem_after;
            s.fg_key = fg_key;
            if s.history.len() >= HISTORY_LEN {
                s.history.pop_front();
            }
            s.history.push_back(mem_after.load as f32);
            s.freed_total += freed;
            s.trims_total += trims;
            let time = sys::local_time_hms();
            for e in events {
                s.events.push_front(format!("{time}  {e}"));
            }
            s.events.truncate(200);
        }

        let interval = Duration::from_millis(cfg.interval_ms.clamp(250, 10_000));
        let spent = t0.elapsed();
        if spent < interval {
            std::thread::sleep(interval - spent);
        }
    }
}
