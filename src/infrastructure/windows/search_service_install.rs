//! Обновление службы поиска из папки приложения: остановка, замена exe, запуск.

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
    StartServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CONTROL_STOP,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STATUS_PROCESS,
    SERVICE_STOP, SERVICE_STOPPED,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub const HELPER_FLAG: &str = "--update-search-service";
const SERVICE_NAME: &str = "MTTFileManagerSearch";
const SERVICE_KEY: &str = "SYSTEM\\CurrentControlSet\\Services\\MTTFileManagerSearch";
const SERVICE_EXE: &str = "mtt-search-service.exe";

/// Что известно о службе поиска прямо сейчас.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Running,
    Stopped,
    Missing,
    Unknown,
}

/// Состояние службы по данным SCM.
pub fn state() -> ServiceState {
    let Some(service) = open_service(SERVICE_QUERY_STATUS) else {
        return ServiceState::Missing;
    };
    let _guard = ServiceHandle(service);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    let ok = unsafe {
        QueryServiceStatusEx(service, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed)
    };
    if ok.is_err() {
        return ServiceState::Unknown;
    }
    if status.dwCurrentState == SERVICE_RUNNING {
        ServiceState::Running
    } else {
        ServiceState::Stopped
    }
}

/// Путь к файлу службы из реестра.
pub fn installed_path() -> Option<PathBuf> {
    let key = wide(SERVICE_KEY);
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_err()
    {
        return None;
    }
    let name = wide("ImagePath");
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    let _ = unsafe { RegCloseKey(hkey) };
    if result.is_err() {
        return None;
    }
    let end = buffer.iter().position(|&ch| ch == 0).unwrap_or(buffer.len());
    let raw = String::from_utf16_lossy(&buffer[..end]);
    Some(PathBuf::from(raw.trim_matches('"')))
}

/// Нужно ли обновлять установленную службу рядом с приложением.
pub fn update_needed() -> bool {
    let Some(target) = installed_path() else {
        return false;
    };
    let Some(source) = app_sibling() else {
        return false;
    };
    // Равный размер не значит «та же сборка»: сравниваем ещё и время правки.
    let metadata = |path: &Path| std::fs::metadata(path).ok();
    match (metadata(&source), metadata(&target)) {
        (Some(new), Some(old)) => {
            if new.len() != old.len() {
                return true;
            }
            match (new.modified(), old.modified()) {
                (Ok(new_at), Ok(old_at)) => new_at > old_at,
                _ => false,
            }
        }
        _ => false,
    }
}

/// Запускает копию приложения с повышением прав и обновляет службу.
pub fn request_update() -> Result<(), String> {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_FLAG_NO_UI};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let exe_wide = wide(&exe.to_string_lossy());
    let verb = wide("runas");
    let params = wide(HELPER_FLAG);
    let mut info = windows::Win32::UI::Shell::SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<windows::Win32::UI::Shell::SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe_wide.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut info) }.is_err() {
        let code = unsafe { windows::Win32::Foundation::GetLastError() };
        if code == windows::Win32::Foundation::ERROR_CANCELLED {
            return Err("cancelled".to_string());
        }
        return Err(format!("ShellExecuteExW failed: {}", code.0));
    }
    let process = info.hProcess;
    if process.is_invalid() {
        return Err("elevated helper handle is missing".to_string());
    }
    let _guard = ProcessHandle(process);
    let wait = unsafe {
        windows::Win32::System::Threading::WaitForSingleObject(process, 60_000)
    };
    if wait != windows::Win32::Foundation::WAIT_OBJECT_0 {
        return Err("elevated helper timed out".to_string());
    }
    let mut code = 1u32;
    if unsafe { windows::Win32::System::Threading::GetExitCodeProcess(process, &mut code) }
        .is_err()
    {
        return Err("exit code unavailable".to_string());
    }
    if code == 0 {
        Ok(())
    } else {
        Err(format!("helper exit code {}", code))
    }
}

/// Тело elevated-хелпера: остановить службу, заменить exe, запустить снова.
pub fn run_helper(args: impl IntoIterator<Item = OsString>) -> i32 {
    // Аргументов у режима нет — они поглощены для симметрии с другими хелперами.
    let _ = args.into_iter().count();
    if !is_elevated() {
        eprintln!("[SEARCH-SERVICE] elevation required");
        return 1;
    }
    // Если служба не установлена, устанавливать её здесь не будем: нужен установщик.
    let Some(target) = installed_path() else {
        eprintln!("[SEARCH-SERVICE] service is not registered");
        return 3;
    };
    let source = app_sibling().filter(|source| !same_file(source, &target));
    let Some(manager) = open_manager() else {
        eprintln!("[SEARCH-SERVICE] service manager unavailable");
        return 4;
    };
    let _manager_guard = ServiceHandle(manager);

    if let Some(source) = source.as_ref() {
        let stop = if let Some(service) =
            open_service_with(manager, SERVICE_STOP | SERVICE_QUERY_STATUS)
        {
            let _guard = ServiceHandle(service);
            let mut status = SERVICE_STATUS::default();
            let _ = unsafe { ControlService(service, SERVICE_CONTROL_STOP, &mut status) };
            true
        } else {
            false
        };
        if !stop {
            eprintln!("[SEARCH-SERVICE] cannot open the service for stopping");
            return 5;
        }
        // Служба останавливается асинхронно — ждём именно STOPPED, иначе файл ещё занят.
        if !wait_until_stopped(std::time::Duration::from_secs(30)) {
            eprintln!("[SEARCH-SERVICE] service did not stop in time");
            return 9;
        }
        if let Err(error) = copy_with_retry(source, &target) {
            eprintln!("[SEARCH-SERVICE] copy failed: {error}");
            return 6;
        }
    }

    if let Some(service) = open_service_with(manager, SERVICE_START) {
        let _guard = ServiceHandle(service);
        if unsafe { StartServiceW(service, None) }.is_err() {
            // Остановленная служба отвечает ERROR_SERVICE_ALREADY_RUNNING — это не ошибка.
            let code = unsafe { windows::Win32::Foundation::GetLastError() };
            if code != windows::Win32::Foundation::ERROR_SERVICE_ALREADY_RUNNING {
                eprintln!("[SEARCH-SERVICE] start failed: {}", code.0);
                return 7;
            }
        }
    } else {
        eprintln!("[SEARCH-SERVICE] cannot open the service for starting");
        return 8;
    }
    0
}

/// Точный STOPPED: STOP_PENDING ещё держит exe, копировать нельзя.
fn wait_until_stopped(limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while std::time::Instant::now() < deadline {
        match raw_state() {
            Some(status) if status.dwCurrentState == SERVICE_STOPPED => return true,
            None => return false,
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    false
}

/// Копия с повторами: антивирус может держать файл ещё мгновение после остановки.
fn copy_with_retry(source: &Path, target: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..20 {
        match std::fs::copy(source, target) {
            Ok(_) => return Ok(()),
            Err(error) => {
                last = Some(error);
                std::thread::sleep(std::time::Duration::from_millis(150 * (attempt + 1) as u64));
            }
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("copy failed")))
}

/// Сырое состояние службы: `None` — служба недоступна.
fn raw_state() -> Option<SERVICE_STATUS_PROCESS> {
    let service = open_service(SERVICE_QUERY_STATUS)?;
    let _guard = ServiceHandle(service);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    unsafe { QueryServiceStatusEx(service, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed) }
        .ok()
        .map(|_| status)
}

/// Один и тот же файл с точностью до регистра и канонического пути.
fn same_file(left: &Path, right: &Path) -> bool {
    let canonical = |path: &Path| {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    };
    canonical(left)
        .to_string_lossy()
        .eq_ignore_ascii_case(&canonical(right).to_string_lossy())
}

/// `mtt-search-service.exe` рядом с текущим приложением.
fn app_sibling() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join(SERVICE_EXE);
    path.is_file().then_some(path)
}

fn open_manager() -> Option<SC_HANDLE> {
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }.ok()
}

fn open_service_with(manager: SC_HANDLE, access: u32) -> Option<SC_HANDLE> {
    let name = wide(SERVICE_NAME);
    unsafe { OpenServiceW(manager, PCWSTR(name.as_ptr()), access) }.ok()
}

fn open_service(access: u32) -> Option<SC_HANDLE> {
    let manager = open_manager()?;
    let _guard = ServiceHandle(manager);
    open_service_with(manager, access)
}

fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let _guard = TokenHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

struct ProcessHandle(HANDLE);
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct TokenHandle(HANDLE);
impl Drop for TokenHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_flag_is_namespaced() {
        assert!(HELPER_FLAG.starts_with("--"));
        assert!(HELPER_FLAG.contains("search-service"));
    }

    #[test]
    fn service_exe_name_matches_the_client_checks() {
        assert_eq!(SERVICE_EXE, "mtt-search-service.exe");
    }

    #[test]
    fn wait_until_stopped_gives_up_without_a_service() {
        // В тестовой среде службы нет: ожидание обязано вернуться, а не зависнуть.
        let started = std::time::Instant::now();
        assert!(!wait_until_stopped(std::time::Duration::from_millis(250)));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn copy_with_retry_reports_a_missing_source_instead_of_panicking() {
        let dir = std::env::temp_dir().join("mtt-copy-retry-test");
        let absent = dir.join("absent.bin");
        let target = dir.join("target.bin");
        let result = copy_with_retry(&absent, &target);
        assert!(result.is_err());
    }

    #[test]
    fn copy_with_retry_overwrites_an_existing_target() {
        let dir = std::env::temp_dir().join("mtt-copy-retry-ok");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.join("source.bin");
        let target = dir.join("target.bin");
        std::fs::write(&source, b"new-build").expect("write source");
        std::fs::write(&target, b"old").expect("write target");
        copy_with_retry(&source, &target).expect("copy");
        assert_eq!(std::fs::read(&target).expect("read"), b"new-build");
    }
}
