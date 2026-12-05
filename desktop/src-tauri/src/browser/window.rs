use crate::browser::TabManager;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

#[cfg(windows)]
extern "system" {
    fn SetWindowPos(
        hWnd: isize,
        hWndInsertAfter: isize,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> i32;
    fn GetCursorPos(lpPoint: *mut Point) -> i32;
    fn SetWindowLongPtrW(hWnd: isize, nIndex: i32, dwNewLong: isize) -> isize;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[cfg(windows)]
const GWLP_HWNDPARENT: i32 = -8;

const POPUP_LABELS: &[&str] = &["downloads-widget", "menu-widget"];

#[derive(Clone)]
struct LastPopupBlur {
    label: String,
    at: Instant,
    cursor: (i32, i32),
}

#[derive(serde::Serialize, Clone)]
struct PopupVisibilityPayload {
    label: String,
    visible: bool,
}

static WAS_MAXIMIZED: AtomicBool = AtomicBool::new(false);
pub static IS_FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub static CONTAINS_HTML5_FULLSCREEN: AtomicBool = AtomicBool::new(false);
static ENTERED_BY_HTML5_FS: AtomicBool = AtomicBool::new(false);
static LAST_HOTKEY_FS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_POPUP_BLUR: Mutex<Option<LastPopupBlur>> = Mutex::new(None);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn current_cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        let mut pt = Point::default();
        if unsafe { GetCursorPos(&mut pt) } != 0 {
            return Some((pt.x, pt.y));
        }
    }
    None
}

fn get_main_window(app: &tauri::AppHandle) -> Option<tauri::Window> {
    app.get_window("main")
        .or_else(|| app.windows().into_values().next())
}

pub fn ensure_popup_owned(app: &tauri::AppHandle, popup: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        if let Some(main_win) = get_main_window(app) {
            if let (Ok(popup_hwnd), Ok(main_hwnd)) = (popup.hwnd(), main_win.hwnd()) {
                unsafe {
                    SetWindowLongPtrW(popup_hwnd.0 as isize, GWLP_HWNDPARENT, main_hwnd.0 as isize);
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (app, popup);
    }
}

fn emit_popup_visibility(app: &tauri::AppHandle, label: &str, visible: bool) {
    let _ = app.emit(
        "widget-visibility-changed",
        PopupVisibilityPayload {
            label: label.to_string(),
            visible,
        },
    );
}

pub fn hide_widget(app: &tauri::AppHandle, label: &str) {
    if let Some(win) = app.get_webview_window(label) {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        }
    }
    emit_popup_visibility(app, label, false);
}

pub fn hide_all_popups(app: &tauri::AppHandle) {
    *LAST_POPUP_BLUR.lock() = None;
    for label in POPUP_LABELS {
        if let Some(win) = app.get_webview_window(label) {
            if win.is_visible().unwrap_or(false) {
                let _ = win.hide();
                emit_popup_visibility(app, label, false);
            }
        }
    }
}

pub fn record_popup_blur_and_hide(app: &tauri::AppHandle, label: &str) {
    if !POPUP_LABELS.contains(&label) {
        return;
    }
    if let Some(win) = app.get_webview_window(label) {
        if win.is_visible().unwrap_or(false) {
            if let Some(cursor) = current_cursor_pos() {
                *LAST_POPUP_BLUR.lock() = Some(LastPopupBlur {
                    label: label.to_string(),
                    at: Instant::now(),
                    cursor,
                });
            }
            let _ = win.hide();
            emit_popup_visibility(app, label, false);
        }
    }
}

pub fn is_popup_blur_same_click(
    blur_at: Instant,
    blur_cursor: (i32, i32),
    current_cursor: (i32, i32),
    now: Instant,
) -> bool {
    if now.saturating_duration_since(blur_at) > Duration::from_millis(260) {
        return false;
    }
    let dx = (current_cursor.0 - blur_cursor.0).abs();
    let dy = (current_cursor.1 - blur_cursor.1).abs();
    dx <= 10 && dy <= 10
}

pub fn toggle_widget(
    app: &tauri::AppHandle,
    label: &str,
    logical_width: i32,
    force_open: bool,
) -> Result<bool, String> {
    let widget = app
        .get_webview_window(label)
        .ok_or_else(|| format!("Widget {} not found", label))?;

    let blur_snapshot = LAST_POPUP_BLUR.lock().take();
    if !force_open {
        if let Some(blur) = blur_snapshot {
            if blur.label == label {
                if let Some(cur) = current_cursor_pos() {
                    if is_popup_blur_same_click(blur.at, blur.cursor, cur, Instant::now()) {
                        let _ = widget.hide();
                        emit_popup_visibility(app, label, false);
                        return Ok(false);
                    }
                }
            }
        }
    }

    if !force_open && widget.is_visible().unwrap_or(false) {
        let _ = widget.hide();
        emit_popup_visibility(app, label, false);
        return Ok(false);
    }

    for other in POPUP_LABELS {
        if *other != label {
            hide_widget(app, other);
        }
    }

    ensure_popup_owned(app, &widget);

    if let Some(main_win) = get_main_window(app) {
        if let (Ok(pos), Ok(size), Ok(scale)) = (
            main_win.outer_position(),
            main_win.outer_size(),
            main_win.scale_factor(),
        ) {
            let widget_w = widget
                .outer_size()
                .map(|s| s.width as i32)
                .unwrap_or_else(|_| ((logical_width as f64) * scale).round() as i32);
            let widget_h = widget.outer_size().map(|s| s.height as i32).unwrap_or(400);
            let margin_x = (10.0 * scale).round() as i32;
            let offset_y = (85.0 * scale).round() as i32;

            let mut x = pos.x + (size.width as i32) - widget_w - margin_x;
            let mut y = pos.y + offset_y;

            if let Ok(Some(mon)) = main_win.current_monitor() {
                let mp = mon.position();
                let ms = mon.size();
                let max_x = mp.x + (ms.width as i32) - widget_w;
                let max_y = mp.y + (ms.height as i32) - widget_h;
                x = x.clamp(mp.x, max_x.max(mp.x));
                y = y.clamp(mp.y, max_y.max(mp.y));
            }

            let _ = widget.set_position(tauri::PhysicalPosition::new(x, y));
        }
    }

    let _ = widget.show();
    let _ = widget.set_focus();
    emit_popup_visibility(app, label, true);
    Ok(true)
}

fn apply_fullscreen_state(
    app: &tauri::AppHandle,
    win: &tauri::Window,
    fullscreen: bool,
) -> Result<(), String> {
    hide_all_popups(app);
    IS_FULLSCREEN.store(fullscreen, Ordering::SeqCst);

    if fullscreen {
        let is_max = win.is_maximized().unwrap_or(false);
        WAS_MAXIMIZED.store(is_max, Ordering::SeqCst);
        if is_max {
            let _ = win.unmaximize();
        }
        win.set_fullscreen(true).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            if let Ok(hwnd) = win.hwnd() {
                if let Ok(Some(mon)) = win.current_monitor() {
                    let pos = mon.position();
                    let size = mon.size();
                    unsafe {
                        SetWindowPos(
                            hwnd.0 as isize,
                            0,
                            pos.x,
                            pos.y,
                            size.width as i32,
                            size.height as i32,
                            0x0004 | 0x0020 | 0x0040,
                        );
                    }
                }
            }
        }
    } else {
        ENTERED_BY_HTML5_FS.store(false, Ordering::SeqCst);
        win.set_fullscreen(false).map_err(|e| e.to_string())?;
        if WAS_MAXIMIZED.load(Ordering::SeqCst) {
            let _ = win.maximize();
        }
    }

    let _ = win.emit("fullscreen-changed", fullscreen);

    let tab_mgr = app.state::<TabManager>();
    if fullscreen {
        tab_mgr.set_top_bar_height(0.0);
    } else {
        tab_mgr.restore_non_fs_top_bar_height();
    }
    tab_mgr.sync_main_window_geometry(win);

    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if let Some(w) = get_main_window(&app_clone) {
            let tm = app_clone.state::<TabManager>();
            tm.sync_main_window_geometry(&w);
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        if let Some(w) = get_main_window(&app_clone) {
            let tm = app_clone.state::<TabManager>();
            tm.sync_main_window_geometry(&w);
        }
    });

    Ok(())
}

pub fn minimize(app: &tauri::AppHandle) {
    hide_all_popups(app);
    if let Some(win) = get_main_window(app) {
        let _ = win.minimize();
    }
}

pub fn maximize(app: &tauri::AppHandle) {
    hide_all_popups(app);
    if let Some(win) = get_main_window(app) {
        if let Ok(is_maximized) = win.is_maximized() {
            if is_maximized {
                let _ = win.unmaximize();
            } else {
                let _ = win.maximize();
            }
        }
    }
}

pub fn close(app: &tauri::AppHandle) {
    hide_all_popups(app);
    if let Some(win) = get_main_window(app) {
        let _ = win.close();
    }
}

pub fn set_title(app: &tauri::AppHandle, title: &str) {
    if let Some(win) = get_main_window(app) {
        let _ = win.set_title(title);
    }
}

pub fn start_dragging(app: &tauri::AppHandle) {
    hide_all_popups(app);
    if let Some(win) = get_main_window(app) {
        let _ = win.start_dragging();
    }
}

pub fn toggle_fullscreen(app: &tauri::AppHandle) -> Result<bool, String> {
    if let Some(win) = get_main_window(app) {
        let is_fs = win
            .is_fullscreen()
            .unwrap_or_else(|_| IS_FULLSCREEN.load(Ordering::SeqCst));
        let next_state = !is_fs;
        ENTERED_BY_HTML5_FS.store(false, Ordering::SeqCst);
        apply_fullscreen_state(app, &win, next_state)?;
        Ok(next_state)
    } else {
        Err("Main window not found".to_string())
    }
}

pub fn toggle_fullscreen_hotkey(app: &tauri::AppHandle) -> Result<bool, String> {
    let now = now_epoch_ms();
    let prev = LAST_HOTKEY_FS_MS.load(Ordering::SeqCst);
    if now.saturating_sub(prev) < 120 {
        return Ok(IS_FULLSCREEN.load(Ordering::SeqCst));
    }
    LAST_HOTKEY_FS_MS.store(now, Ordering::SeqCst);
    toggle_fullscreen(app)
}

pub fn set_fullscreen(app: &tauri::AppHandle, fullscreen: bool) -> Result<bool, String> {
    if let Some(win) = get_main_window(app) {
        let is_fs = win
            .is_fullscreen()
            .unwrap_or_else(|_| IS_FULLSCREEN.load(Ordering::SeqCst));
        IS_FULLSCREEN.store(fullscreen, Ordering::SeqCst);
        if is_fs != fullscreen {
            apply_fullscreen_state(app, &win, fullscreen)?;
        }
        Ok(fullscreen)
    } else {
        Err("Main window not found".to_string())
    }
}

pub fn handle_html5_fullscreen_change(app: &tauri::AppHandle, is_elem_fs: bool) {
    CONTAINS_HTML5_FULLSCREEN.store(is_elem_fs, Ordering::SeqCst);
    if is_elem_fs {
        let already_fs = IS_FULLSCREEN.load(Ordering::SeqCst);
        if !already_fs {
            ENTERED_BY_HTML5_FS.store(true, Ordering::SeqCst);
            let _ = set_fullscreen(app, true);
        }
    } else if ENTERED_BY_HTML5_FS.swap(false, Ordering::SeqCst) {
        let _ = set_fullscreen(app, false);
    }
}

pub fn is_fullscreen(app: &tauri::AppHandle) -> Result<bool, String> {
    if let Some(win) = get_main_window(app) {
        win.is_fullscreen().map_err(|e| e.to_string())
    } else {
        Err("Main window not found".to_string())
    }
}

pub fn show_fullscreen_header(app: &tauri::AppHandle, show: bool) -> Result<(), String> {
    if let Some(win) = get_main_window(app) {
        let is_fs = win
            .is_fullscreen()
            .unwrap_or_else(|_| IS_FULLSCREEN.load(Ordering::SeqCst));
        if is_fs {
            let _ = win.emit("show-fullscreen-header", show);
        }
        Ok(())
    } else {
        Err("Main window not found".to_string())
    }
}

pub fn exit_fullscreen_if_active(app: &tauri::AppHandle) -> Result<bool, String> {
    if let Some(win) = get_main_window(app) {
        let is_fs = win
            .is_fullscreen()
            .unwrap_or_else(|_| IS_FULLSCREEN.load(Ordering::SeqCst));
        if is_fs {
            apply_fullscreen_state(app, &win, false)?;
            return Ok(true);
        }
        Ok(false)
    } else {
        Err("Main window not found".to_string())
    }
}

pub fn open_path(path: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn show_in_folder(path: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg("/select,")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Ok(())
    }
}

pub fn get_downloads_dir() -> String {
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        let downloads = std::path::Path::new(&user_profile).join("Downloads");
        if downloads.exists() {
            return downloads.to_string_lossy().to_string();
        }
    }
    ".".to_string()
}

#[cfg(test)]
mod tests {
    use super::is_popup_blur_same_click;
    use std::time::{Duration, Instant};

    #[test]
    fn detects_same_click_when_blur_and_toggle_match_within_threshold() {
        let now = Instant::now();
        let blur_at = now - Duration::from_millis(12);
        assert!(is_popup_blur_same_click(
            blur_at,
            (1240, 58),
            (1243, 60),
            now
        ));
    }

    #[test]
    fn rejects_same_click_when_cursor_moved_away_or_too_old() {
        let now = Instant::now();
        let recent = now - Duration::from_millis(15);
        assert!(!is_popup_blur_same_click(
            recent,
            (400, 200),
            (1240, 58),
            now
        ));

        let stale = now - Duration::from_millis(400);
        assert!(!is_popup_blur_same_click(
            stale,
            (1240, 58),
            (1240, 58),
            now
        ));
    }
}
