use rand::rngs::OsRng;
use rand::RngCore;
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tauri::Manager;

pub struct AppCacheDir(pub PathBuf);

#[cfg(windows)]
extern "system" {
    fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
    fn GetExitCodeProcess(h_process: isize, lp_exit_code: *mut u32) -> i32;
    fn CloseHandle(h_object: isize) -> i32;
}

#[cfg(windows)]
pub fn is_pid_alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;

    if pid == 0 {
        return false;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return false;
        }
        let mut exit_code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
pub fn is_pid_alive(_pid: u32) -> bool {
    false
}

pub fn shred_file(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }

    if let Ok(mut file) = OpenOptions::new().read(true).write(true).open(path) {
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len > 0 {
            const CHUNK: usize = 1024 * 1024;
            let mut buf = vec![0u8; CHUNK.min(len as usize)];
            OsRng.fill_bytes(&mut buf);

            // Single cryptographic-random overwrite pass + sync before unlink
            let _ = file.seek(SeekFrom::Start(0));
            let mut remaining = len;
            while remaining > 0 {
                let to_write = remaining.min(buf.len() as u64) as usize;
                if file.write_all(&buf[..to_write]).is_err() {
                    break;
                }
                remaining -= to_write as u64;
            }
            let _ = file.sync_all();
        }
    }

    std::fs::remove_file(path)
}

pub fn clean_directory(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }

    // Overwrite high-signal WebView2 artifacts before recursive delete
    shred_sensitive_children(path);

    if std::fs::remove_dir_all(path).is_err() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    clean_directory(&p);
                } else {
                    let _ = shred_file(&p);
                }
            }
        }
        let _ = std::fs::remove_dir_all(path);
    }

    !path.exists()
}

fn shred_sensitive_children(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            shred_sensitive_children(&p);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower.contains("cookie")
                || lower.contains("history")
                || lower.contains("login")
                || lower.contains("web data")
                || lower.contains("local storage")
                || lower.ends_with(".sqlite")
                || lower.ends_with(".ldb")
                || lower.ends_with(".log")
            {
                let _ = shred_file(&p);
            }
        }
    }
}

/// Cleans stale `ShellCache` folders left over from crashes/killed runs while skipping
/// subdirectories owned by another currently running instance (`s_<alive_pid>`).
pub fn clean_stale_cache_dirs(cache_base: &Path) {
    clean_stale_cache_dirs_for_pid(cache_base, std::process::id());
}

fn clean_stale_cache_dirs_for_pid(cache_base: &Path, current_pid: u32) {
    if !cache_base.exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(cache_base) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if let Some(pid_str) = name_str.strip_prefix("s_") {
            if let Ok(pid) = pid_str.parse::<u32>() {
                if pid != current_pid && is_pid_alive(pid) {
                    continue;
                }
            }
        }
        if p.is_dir() {
            let _ = clean_directory(&p);
        } else {
            let _ = shred_file(&p);
        }
    }
}

pub fn clear_browsing_artifacts(app: &tauri::AppHandle) {
    for (_label, wv) in app.webviews() {
        let _ = wv.clear_all_browsing_data();
    }
    log::info!("[TUNNEL] All browsing data cleared via WebView2 API");
}

pub fn zeroize_runtime_state(app: &tauri::AppHandle) {
    if let Some(crypto_mgr) = app.try_state::<crate::security::session::SessionCryptoManager>() {
        crypto_mgr.clear();
    }
    if let Some(tm) = app.try_state::<crate::tunnel::TunnelManager>() {
        tm.shutdown();
    }
    clear_browsing_artifacts(app);
    crate::keyboard_hook::stop();
}

pub fn destroy_all_windows_and_webviews(app: &tauri::AppHandle) {
    for (_lbl, wv) in app.webviews() {
        let _ = wv.clear_all_browsing_data();
        let _ = wv.close();
    }
    for (_lbl, win) in app.webview_windows() {
        let _ = win.hide();
    }
    for (_lbl, win) in app.windows() {
        let _ = win.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shred_file_overwrites_and_deletes_and_clean_stale_skips_alive_pid() {
        let root = std::env::temp_dir().join(format!("wispr_wipe_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let stale_dir = root.join("s_999999999");
        let alive_dir = root.join(format!("s_{}", std::process::id()));
        std::fs::create_dir_all(&stale_dir).unwrap();
        std::fs::create_dir_all(&alive_dir).unwrap();

        let secret_file = stale_dir.join("Cookies.sqlite");
        std::fs::write(&secret_file, b"secret-session-cookie-data").unwrap();
        let alive_file = alive_dir.join("lockfile");
        std::fs::write(&alive_file, b"live").unwrap();

        clean_stale_cache_dirs_for_pid(&root, 0);

        assert!(
            !stale_dir.exists(),
            "stale session directory should be removed"
        );
        assert!(
            !secret_file.exists(),
            "shredded cookie file should be removed"
        );
        #[cfg(windows)]
        assert!(
            alive_file.exists(),
            "active session directory for live PID should remain"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
