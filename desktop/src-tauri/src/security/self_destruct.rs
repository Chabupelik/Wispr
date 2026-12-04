use std::path::{Path, PathBuf};
use tauri::Manager;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const WORKER_CREATE_FLAGS: u32 = 0x0800_0000 | 0x0000_0200; // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP

const ARG_CLEAN_CACHE: &str = "--wispr-clean-cache";
const ARG_WIPE_SELF: &str = "--wispr-wipe-self";

#[cfg(windows)]
extern "system" {
    fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
    fn WaitForSingleObject(h_handle: isize, dw_milliseconds: u32) -> u32;
    fn CloseHandle(h_object: isize) -> i32;
}

#[cfg(windows)]
fn wait_for_parent_exit(pid: u32, timeout_ms: u32) {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    if pid == 0 {
        return;
    }
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if handle != 0 {
            let _ = WaitForSingleObject(handle, timeout_ms);
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn wait_for_parent_exit(_pid: u32, _timeout_ms: u32) {}

fn remove_parent_if_empty(cache_dir: &Path) {
    if let Some(parent) = cache_dir.parent() {
        if parent
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n == "ShellCache")
            .unwrap_or(false)
        {
            if let Ok(mut entries) = std::fs::read_dir(parent) {
                if entries.next().is_none() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
        }
    }
}

fn retry_clean_dir(dir: &Path, attempts: usize, delay_ms: u64) {
    for _ in 0..attempts {
        if crate::security::wipe::clean_directory(dir) {
            remove_parent_if_empty(dir);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
    }
    remove_parent_if_empty(dir);
}

fn retry_shred_and_delete_file(path: &Path, attempts: usize, delay_ms: u64) {
    for _ in 0..attempts {
        if !path.exists() {
            return;
        }
        if crate::security::wipe::shred_file(path).is_ok() && !path.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
    }
}

#[cfg(windows)]
fn delete_temp_worker_after_exit(worker_exe: &Path) {
    let path_str = worker_exe.to_string_lossy();
    let escaped = path_str.replace('"', "");
    let cmd_script = format!(
        "ping -n 2 127.0.0.1 >nul & del /f /q \"{}\"",
        escaped
    );
    let sysroot = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let cmd_exe = Path::new(&sysroot).join(r"System32\cmd.exe");
    let _ = std::process::Command::new(&cmd_exe)
        .args(["/d", "/c", &cmd_script])
        .creation_flags(WORKER_CREATE_FLAGS)
        .spawn();
}

#[cfg(not(windows))]
fn delete_temp_worker_after_exit(worker_exe: &Path) {
    let _ = std::fs::remove_file(worker_exe);
}

/// Intercepts headless worker invocations at startup before Tauri/WebView2 initializes.
/// Returns `true` if handled as a cleanup worker and the process should exit immediately.
pub fn maybe_run_worker() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 4 && args[1] == ARG_CLEAN_CACHE {
        let pid = args[2].parse::<u32>().unwrap_or(0);
        let cache_dir = PathBuf::from(&args[3]);
        wait_for_parent_exit(pid, 15_000);
        retry_clean_dir(&cache_dir, 40, 150);
        return true;
    }

    if args.len() >= 5 && args[1] == ARG_WIPE_SELF {
        let pid = args[2].parse::<u32>().unwrap_or(0);
        let target_exe = PathBuf::from(&args[3]);
        let cache_dir = PathBuf::from(&args[4]);
        wait_for_parent_exit(pid, 30_000);
        retry_shred_and_delete_file(&target_exe, 40, 250);
        retry_clean_dir(&cache_dir, 40, 250);
        if let Ok(self_exe) = std::env::current_exe() {
            if self_exe != target_exe {
                delete_temp_worker_after_exit(&self_exe);
            }
        }
        return true;
    }

    false
}

/// Spawns `current_exe()` in `--wispr-clean-cache` mode (zero extra `.exe`, zero PowerShell,
/// zero `CREATE_BREAKAWAY_FROM_JOB`) so `%TEMP%\ShellCache` is removed once WebView2 exits.
pub fn spawn_cache_cleanup_for_exit(cache_dir: &Path) {
    #[cfg(windows)]
    {
        if let Ok(exe) = std::env::current_exe() {
            let pid = std::process::id().to_string();
            let cache_str = cache_dir.to_string_lossy().to_string();
            let _ = std::process::Command::new(&exe)
                .args([ARG_CLEAN_CACHE, &pid, &cache_str])
                .creation_flags(WORKER_CREATE_FLAGS)
                .spawn();
        }
    }
    #[cfg(not(windows))]
    {
        let _ = crate::security::wipe::clean_directory(cache_dir);
    }
}

#[cfg(windows)]
fn spawn_cmd_fallback_wipe(pid: u32, target_exe: &Path, cache_dir: &Path) {
    let exe_esc = target_exe.to_string_lossy().replace('"', "");
    let cache_esc = cache_dir.to_string_lossy().replace('"', "");
    let cmd_script = format!(
        "for /l %i in (1,1,40) do @(del /f /q \"{0}\" >nul 2>&1 & if not exist \"{0}\" (rmdir /s /q \"{1}\" >nul 2>&1 & exit) & ping -n 1 -w 250 127.0.0.1 >nul)",
        exe_esc, cache_esc
    );
    let _ = pid;
    let sysroot = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let cmd_exe = Path::new(&sysroot).join(r"System32\cmd.exe");
    let _ = std::process::Command::new(&cmd_exe)
        .args(["/d", "/c", &cmd_script])
        .creation_flags(WORKER_CREATE_FLAGS)
        .spawn();
}

pub fn execute(app: &tauri::AppHandle) {
    let cache_dir = app
        .try_state::<crate::security::wipe::AppCacheDir>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| std::env::temp_dir().join("ShellCache"));

    // First zeroize all in-memory secrets, close tunnel, clear & tear down WebViews
    crate::security::wipe::zeroize_runtime_state(app);
    crate::security::wipe::destroy_all_windows_and_webviews(app);

    #[cfg(windows)]
    {
        let pid = std::process::id();
        if let Ok(exe) = std::env::current_exe() {
            let pid_str = pid.to_string();
            let exe_str = exe.to_string_lossy().to_string();
            let cache_str = cache_dir.to_string_lossy().to_string();

            let mut candidate_workers = vec![
                std::env::temp_dir().join(format!("~w{}.tmp.exe", pid)),
            ];
            if let Some(parent) = exe.parent() {
                candidate_workers.push(parent.join(format!(".~w{}.tmp.exe", pid)));
            }

            let mut spawned = false;
            for worker_path in candidate_workers {
                if std::fs::copy(&exe, &worker_path).is_ok() {
                    if std::process::Command::new(&worker_path)
                        .args([ARG_WIPE_SELF, &pid_str, &exe_str, &cache_str])
                        .creation_flags(WORKER_CREATE_FLAGS)
                        .spawn()
                        .is_ok()
                    {
                        spawned = true;
                        break;
                    }
                    let _ = std::fs::remove_file(&worker_path);
                }
            }

            if !spawned {
                spawn_cmd_fallback_wipe(pid, &exe, &cache_dir);
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::remove_file(&exe);
        }
        let _ = crate::security::wipe::clean_directory(&cache_dir);
    }

    std::process::exit(0);
}
