use tauri::Manager;

pub fn clean_directory(path: &std::path::Path) {
    if !path.exists() {
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(path) {
        log::warn!("[CLEANUP] Could not remove directory {:?}: {}, attempting entry removal", path, e);
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    } else {
        log::info!("[CLEANUP] Directory removed: {:?}", path);
    }
}

pub fn clear_browsing_artifacts(app: &tauri::AppHandle) {
    for (_label, wv) in app.webviews() {
        let _ = wv.clear_all_browsing_data();
    }

    // Note: Do NOT delete ShellCache on disk while the shared WebView2 environment is running,
    // as removing live user-data files breaks subsequent child webview creation/navigation.
    // On-disk cleanup happens before WebView2 init in lib::run() and on self-destruct/exit.
    log::info!("[TUNNEL] All browsing data cleared via WebView2 API before switching mode");
}
