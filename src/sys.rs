// Обёртки над WinAPI: процессы, память, привилегии, реестр, запуск.
#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms, dead_code)]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};

pub type HANDLE = *mut c_void;
type BOOL = i32;
type HKEY = *mut c_void;

const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;
const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_SET_QUOTA: u32 = 0x0100;
const PROCESS_SET_INFORMATION: u32 = 0x0200;
const QUOTA_LIMITS_HARDWS_MIN_DISABLE: u32 = 0x2;
const QUOTA_LIMITS_HARDWS_MAX_DISABLE: u32 = 0x8;
const PROCESS_MEMORY_PRIORITY_CLASS: i32 = 0; // ProcessMemoryPriority
const TOKEN_ADJUST_PRIVILEGES: u32 = 0x20;
const TOKEN_QUERY: u32 = 0x8;
const SE_PRIVILEGE_ENABLED: u32 = 0x2;
const ERROR_ALREADY_EXISTS: u32 = 183;
const HKEY_CURRENT_USER: HKEY = (0x8000_0001u32 as i32) as isize as HKEY;
const KEY_QUERY_VALUE: u32 = 0x1;
const KEY_SET_VALUE: u32 = 0x2;
const REG_SZ: u32 = 1;
const SW_SHOWNORMAL: i32 = 1;
const SW_RESTORE: i32 = 9;

pub const MEM_PRIORITY_LOW: u32 = 2;
pub const MEM_PRIORITY_NORMAL: u32 = 5;

#[repr(C)]
struct PROCESSENTRY32W {
    dwSize: u32,
    cntUsage: u32,
    th32ProcessID: u32,
    th32DefaultHeapID: usize,
    th32ModuleID: u32,
    cntThreads: u32,
    th32ParentProcessID: u32,
    pcPriClassBase: i32,
    dwFlags: u32,
    szExeFile: [u16; 260],
}

#[repr(C)]
struct PROCESS_MEMORY_COUNTERS_EX {
    cb: u32,
    PageFaultCount: u32,
    PeakWorkingSetSize: usize,
    WorkingSetSize: usize,
    QuotaPeakPagedPoolUsage: usize,
    QuotaPagedPoolUsage: usize,
    QuotaPeakNonPagedPoolUsage: usize,
    QuotaNonPagedPoolUsage: usize,
    PagefileUsage: usize,
    PeakPagefileUsage: usize,
    PrivateUsage: usize,
}

#[repr(C)]
struct MEMORYSTATUSEX {
    dwLength: u32,
    dwMemoryLoad: u32,
    ullTotalPhys: u64,
    ullAvailPhys: u64,
    ullTotalPageFile: u64,
    ullAvailPageFile: u64,
    ullTotalVirtual: u64,
    ullAvailVirtual: u64,
    ullAvailExtendedVirtual: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LUID {
    LowPart: u32,
    HighPart: i32,
}

#[repr(C)]
struct TOKEN_PRIVILEGES {
    PrivilegeCount: u32,
    Luid: LUID,
    Attributes: u32,
}

#[repr(C)]
struct SYSTEMTIME {
    wYear: u16,
    wMonth: u16,
    wDayOfWeek: u16,
    wDay: u16,
    wHour: u16,
    wMinute: u16,
    wSecond: u16,
    wMilliseconds: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
    fn Process32FirstW(h: HANDLE, pe: *mut PROCESSENTRY32W) -> BOOL;
    fn Process32NextW(h: HANDLE, pe: *mut PROCESSENTRY32W) -> BOOL;
    fn OpenProcess(access: u32, inherit: BOOL, pid: u32) -> HANDLE;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn K32GetProcessMemoryInfo(h: HANDLE, pmc: *mut PROCESS_MEMORY_COUNTERS_EX, cb: u32) -> BOOL;
    fn K32EmptyWorkingSet(h: HANDLE) -> BOOL;
    fn SetProcessWorkingSetSizeEx(h: HANDLE, min: usize, max: usize, flags: u32) -> BOOL;
    fn SetProcessInformation(h: HANDLE, class: i32, info: *const c_void, size: u32) -> BOOL;
    fn GlobalMemoryStatusEx(m: *mut MEMORYSTATUSEX) -> BOOL;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> HANDLE;
    fn CreateMutexW(attr: *const c_void, owner: BOOL, name: *const u16) -> HANDLE;
    fn GetLastError() -> u32;
    fn GetLocalTime(st: *mut SYSTEMTIME);
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> HANDLE;
    fn GetWindowThreadProcessId(hwnd: HANDLE, pid: *mut u32) -> u32;
    fn FindWindowW(class: *const u16, title: *const u16) -> HANDLE;
    fn ShowWindow(hwnd: HANDLE, cmd: i32) -> BOOL;
    fn SetForegroundWindow(hwnd: HANDLE) -> BOOL;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(h: HANDLE, access: u32, tok: *mut HANDLE) -> BOOL;
    fn LookupPrivilegeValueW(sys: *const u16, name: *const u16, luid: *mut LUID) -> BOOL;
    fn AdjustTokenPrivileges(
        tok: HANDLE,
        disable_all: BOOL,
        new: *const TOKEN_PRIVILEGES,
        len: u32,
        prev: *mut c_void,
        ret_len: *mut u32,
    ) -> BOOL;
    fn RegOpenKeyExW(key: HKEY, sub: *const u16, opts: u32, sam: u32, out: *mut HKEY) -> i32;
    fn RegSetValueExW(key: HKEY, name: *const u16, res: u32, ty: u32, data: *const u8, len: u32) -> i32;
    fn RegDeleteValueW(key: HKEY, name: *const u16) -> i32;
    fn RegQueryValueExW(
        key: HKEY,
        name: *const u16,
        res: *mut u32,
        ty: *mut u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: HKEY) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: HANDLE,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
    fn IsUserAnAdmin() -> BOOL;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub key: String,
    pub ws: u64,
    pub private: u64,
}

#[derive(Clone, Copy, Default)]
pub struct MemInfo {
    pub total: u64,
    pub avail: u64,
    pub load: u32,
}

/// Список всех процессов с потреблением памяти.
pub fn list_processes() -> Vec<Proc> {
    let mut out = Vec::with_capacity(400);
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return out;
        }
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let pid = pe.th32ProcessID;
                let name = from_wide(&pe.szExeFile);
                let (ws, private) = if pid == 0 { (0, 0) } else { mem_of(pid).unwrap_or((0, 0)) };
                out.push(Proc {
                    pid,
                    key: name.to_lowercase(),
                    name,
                    ws,
                    private,
                });
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

unsafe fn counters(h: HANDLE) -> Option<(u64, u64)> {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = zeroed();
    pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
        Some((pmc.WorkingSetSize as u64, pmc.PrivateUsage as u64))
    } else {
        None
    }
}

fn mem_of(pid: u32) -> Option<(u64, u64)> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let r = counters(h);
        CloseHandle(h);
        r
    }
}

/// Мягко ужимает рабочий набор процесса до `target` байт.
/// Выгруженные страницы уходят в резервный список (standby), а не на диск,
/// поэтому при обращении возвращаются почти мгновенно: без подвисаний.
/// Возвращает новый размер рабочего набора.
pub fn trim_to(pid: u32, target: u64) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
        if h.is_null() {
            return None;
        }
        let min = (target / 4).max(1 << 20) as usize;
        let max = target.max(4 << 20) as usize;
        let ok = SetProcessWorkingSetSizeEx(
            h,
            min,
            max,
            QUOTA_LIMITS_HARDWS_MIN_DISABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
        );
        let mut after = counters(h).map(|c| c.0);
        // Полностью опустошаем рабочий набор только если мягкое ужатие не сработало
        let too_big = after.map(|a| a > target + target / 2).unwrap_or(true);
        if ok == 0 || too_big {
            K32EmptyWorkingSet(h);
            after = counters(h).map(|c| c.0);
        }
        CloseHandle(h);
        after
    }
}

/// Приоритет страниц памяти процесса (1..5). Низкий приоритет = система
/// в первую очередь вытесняет страницы этого процесса, а не активных программ.
pub fn set_memory_priority(pid: u32, prio: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = SetProcessInformation(
            h,
            PROCESS_MEMORY_PRIORITY_CLASS,
            &prio as *const u32 as *const c_void,
            4,
        );
        CloseHandle(h);
        ok != 0
    }
}

pub fn memory_status() -> MemInfo {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return MemInfo::default();
        }
        MemInfo {
            total: m.ullTotalPhys,
            avail: m.ullAvailPhys,
            load: m.dwMemoryLoad,
        }
    }
}

pub fn foreground_pid() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

pub fn current_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Включает привилегии, нужные для работы с памятью чужих процессов.
pub fn enable_privileges() {
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok) == 0 {
            return;
        }
        for name in ["SeDebugPrivilege", "SeIncreaseQuotaPrivilege", "SeIncreaseWorkingSetPrivilege"] {
            let mut luid = LUID { LowPart: 0, HighPart: 0 };
            let n = wide(name);
            if LookupPrivilegeValueW(std::ptr::null(), n.as_ptr(), &mut luid) != 0 {
                let tp = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                };
                AdjustTokenPrivileges(tok, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut());
            }
        }
        CloseHandle(tok);
    }
}

/// Мьютекс единственного экземпляра. Возвращает true, если мы первые.
pub fn acquire_single_instance(name: &str) -> bool {
    unsafe {
        let n = wide(name);
        let h = CreateMutexW(std::ptr::null(), 0, n.as_ptr());
        if h.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return false;
        }
        // Хэндл намеренно не закрываем до выхода из процесса.
        true
    }
}

pub fn activate_window(title: &str) {
    unsafe {
        let t = wide(title);
        let h = FindWindowW(std::ptr::null(), t.as_ptr());
        if !h.is_null() {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

pub fn local_time_hms() -> String {
    unsafe {
        let mut st: SYSTEMTIME = zeroed();
        GetLocalTime(&mut st);
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
}

fn shell_execute(op: &str, file: &str, params: &str) -> bool {
    unsafe {
        let o = wide(op);
        let f = wide(file);
        let p = wide(params);
        let r = ShellExecuteW(
            std::ptr::null_mut(),
            o.as_ptr(),
            f.as_ptr(),
            if params.is_empty() { std::ptr::null() } else { p.as_ptr() },
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        r > 32
    }
}

pub fn open_url(url: &str) {
    shell_execute("open", url, "");
}

/// Перезапуск с правами администратора (покажет запрос UAC).
pub fn restart_as_admin(params: &str) -> bool {
    match std::env::current_exe() {
        Ok(exe) => shell_execute("runas", &exe.display().to_string(), params),
        Err(_) => false,
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "RamLimiter";

fn run_key_exists() -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != 0 {
            return false;
        }
        let name = wide(RUN_VALUE);
        let mut len = 0u32;
        let r = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut len,
        );
        RegCloseKey(key);
        r == 0
    }
}

fn set_run_key(on: bool) -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return false;
        }
        let name = wide(RUN_VALUE);
        let r = if on {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            let cmd = wide(&format!("\"{}\" --minimized", exe));
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                cmd.as_ptr() as *const u8,
                (cmd.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(key, name.as_ptr())
        };
        RegCloseKey(key);
        r == 0
    }
}

// ---------- Автозапуск через Планировщик заданий ----------
// Задание запускается при входе в Windows сразу с правами администратора,
// поэтому окна UAC при каждом входе нет.

const TASK_NAME: &str = "RamLimiter";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hidden(cmd: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(cmd);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn task_exists() -> bool {
    hidden("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn autostart_enabled() -> bool {
    task_exists() || run_key_exists()
}

/// Включает/выключает автозапуск. Для задания с правами администратора
/// сама программа должна быть запущена от администратора.
pub fn set_autostart(on: bool) -> Result<(), String> {
    if !on {
        let _ = set_run_key(false);
        if task_exists() {
            let ok = hidden("schtasks.exe")
                .args(["/Delete", "/TN", TASK_NAME, "/F"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                return Err("Не удалось удалить задание автозапуска".into());
            }
        }
        return Ok(());
    }
    if !is_admin() {
        return Err("Нужны права администратора".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>RamLimiter: контроль оперативной памяти</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT5S</Delay></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <Enabled>true</Enabled>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec><Command>{cmd}</Command><Arguments>--minimized</Arguments></Exec>
  </Actions>
</Task>"#,
        user = xml_escape(&user),
        cmd = xml_escape(&exe.display().to_string())
    );
    let path = std::env::temp_dir().join("ramlimiter-task.xml");
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE];
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let out = hidden("schtasks.exe")
        .args(["/Create", "/TN", TASK_NAME, "/XML"])
        .arg(&path)
        .arg("/F")
        .output();
    let _ = std::fs::remove_file(&path);
    match out {
        Ok(o) if o.status.success() => {
            // старый вариант автозапуска через реестр больше не нужен
            let _ = set_run_key(false);
            Ok(())
        }
        Ok(_) => Err("Планировщик заданий отказал в создании задания".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Если задание автозапуска указывает на другой путь (программу перенесли),
/// пересоздаёт его на текущий exe.
pub fn refresh_autostart_path() {
    if !is_admin() || !task_exists() {
        return;
    }
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let xml = hidden("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    if !xml.contains(&xml_escape(&exe)) {
        let _ = set_autostart(true);
    }
}

// ---------- Сжатие памяти Windows ----------

fn powershell(script: &str) -> Option<String> {
    hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Включено ли сжатие памяти (None, если узнать не удалось).
pub fn memory_compression_enabled() -> Option<bool> {
    match powershell("(Get-MMAgent).MemoryCompression")?.as_str() {
        "True" => Some(true),
        "False" => Some(false),
        _ => None,
    }
}

/// Включает/выключает сжатие памяти. Действует после перезагрузки.
pub fn set_memory_compression(on: bool) -> bool {
    let cmd = if on {
        "Enable-MMAgent -MemoryCompression -ErrorAction Stop; 'ok'"
    } else {
        "Disable-MMAgent -MemoryCompression -ErrorAction Stop; 'ok'"
    };
    powershell(cmd).map(|s| s.ends_with("ok")).unwrap_or(false)
}