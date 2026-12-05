pub mod window;

use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager, WebviewBuilder, WebviewUrl};
use url::Url;

fn decode_percent_if_utf8(input: &str) -> String {
    if !input
        .as_bytes()
        .windows(3)
        .any(|w| w[0] == b'%' && w[1].is_ascii_hexdigit() && w[2].is_ascii_hexdigit())
    {
        return input.to_string();
    }
    match urlencoding::decode(input) {
        Ok(decoded) => decoded.into_owned(),
        Err(_) => input.to_string(),
    }
}

fn sanitize_windows_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn resolve_download_filename(suggested_dest: &std::path::Path, url: &Url) -> String {
    let from_dest = suggested_dest
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let from_url = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .map(|s| s.split(&['?', '#'][..]).next().unwrap_or(s).trim())
        .filter(|s| !s.is_empty());

    let raw = from_dest.or(from_url).unwrap_or("download");
    let decoded = decode_percent_if_utf8(raw);
    sanitize_windows_filename(&decoded)
}

#[cfg(windows)]
fn any_modifier_key_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    unsafe {
        (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0
    }
}

#[cfg(windows)]
fn normalize_download_key(path: &str) -> String {
    path.trim().to_ascii_lowercase()
}

#[cfg(not(windows))]
fn normalize_download_key(path: &str) -> String {
    path.trim().to_string()
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
unsafe fn emit_webview_url(
    app: &tauri::AppHandle,
    tab_id: &str,
    wv: &Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2>,
) {
    use webview2_com::take_pwstr;
    use windows::core::PWSTR;

    #[allow(non_snake_case)]
    #[derive(serde::Serialize, Clone)]
    struct UrlChangedPayload {
        tabId: String,
        url: String,
    }

    if let Some(wv) = wv {
        let mut uri = PWSTR::null();
        if wv.Source(&mut uri).is_ok() {
            let url = take_pwstr(uri);
            if !url.is_empty() && url != "about:blank" {
                let _ = app.emit(
                    "webview-url-changed",
                    UrlChangedPayload {
                        tabId: tab_id.to_string(),
                        url,
                    },
                );
            }
        }
    }
}

#[cfg(windows)]
unsafe fn emit_native_download_finished(
    app: &tauri::AppHandle,
    tab_id: &str,
    webview_label: &str,
    dl_url: &str,
    dl_path: &str,
    op: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
    state: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_STATE,
    finished_once: &AtomicBool,
) {
    use webview2_com::take_pwstr;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
    use windows::core::PWSTR;

    #[allow(non_snake_case)]
    #[derive(serde::Serialize, Clone)]
    struct DlFinishedNativePayload {
        tabId: String,
        url: String,
        success: bool,
        path: String,
        sizeBytes: i64,
        receivedBytes: i64,
        totalBytes: i64,
    }

    if finished_once.swap(true, Ordering::SeqCst) {
        return;
    }

    let success = state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;

    let mut p_ptr = PWSTR::null();
    let op_path = if op.ResultFilePath(&mut p_ptr).is_ok() {
        take_pwstr(p_ptr)
    } else {
        String::new()
    };
    let final_path = if !dl_path.is_empty() {
        dl_path.to_string()
    } else {
        op_path.clone()
    };

    let mut tot_raw = 0i64;
    let _ = op.TotalBytesToReceive(&mut tot_raw);
    let tot = tot_raw.max(0);

    let mut rec_raw = 0i64;
    let _ = op.BytesReceived(&mut rec_raw);
    let rec = rec_raw.max(0);

    let disk_size = if success && !final_path.is_empty() {
        std::fs::metadata(&final_path).map(|m| m.len() as i64).ok()
    } else {
        None
    };
    let size_bytes = disk_size.unwrap_or_else(|| rec.max(tot)).max(0);

    if let Some(tm) = app.try_state::<TabManager>() {
        if !dl_path.is_empty() {
            tm.mark_download_finished(app, webview_label, dl_path);
        }
        if !op_path.is_empty() && op_path != dl_path {
            tm.mark_download_finished(app, webview_label, &op_path);
        }
    }

    let _ = app.emit(
        "webview-download-finished",
        DlFinishedNativePayload {
            tabId: tab_id.to_string(),
            url: dl_url.to_string(),
            success,
            path: final_path,
            sizeBytes: size_bytes,
            receivedBytes: if success { size_bytes } else { rec },
            totalBytes: tot.max(size_bytes),
        },
    );
}

pub fn attach_webview2_native_handlers(webview: &tauri::Webview, tab_id: Option<String>) {
    #[cfg(windows)]
    {
        let app = webview.app_handle().clone();
        let webview_label = webview.label().to_string();
        let _ = webview.with_webview(move |platform_wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{
                ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_STATE,
                COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_KEY_EVENT_KIND,
                COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
                COREWEBVIEW2_PHYSICAL_KEY_STATUS,
            };
            use webview2_com::{
                take_pwstr, AcceleratorKeyPressedEventHandler, BytesReceivedChangedEventHandler,
                ContainsFullScreenElementChangedEventHandler, DocumentTitleChangedEventHandler,
                DownloadStartingEventHandler, HistoryChangedEventHandler,
                NavigationCompletedEventHandler, SourceChangedEventHandler,
                StateChangedEventHandler,
            };
            use windows::core::{Interface, BOOL, PWSTR};

            let controller = platform_wv.controller();
            let Ok(core_wv) = controller.CoreWebView2() else {
                return;
            };

            let mut acc_token = 0i64;
            let app_acc = app.clone();
            let core_acc = core_wv.clone();
            let _ = controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_ctrl, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                    if args.KeyEventKind(&mut kind).is_err() {
                        return Ok(());
                    }
                    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                    {
                        return Ok(());
                    }
                    let mut vk = 0u32;
                    if args.VirtualKey(&mut vk).is_err() {
                        return Ok(());
                    }
                    let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                    let _ = args.PhysicalKeyStatus(&mut status);

                    if vk == 0x7A && !any_modifier_key_down() {
                        let _ = args.SetHandled(true);
                        if !status.WasKeyDown.as_bool() {
                            let app_clone = app_acc.clone();
                            let _ = app_acc.run_on_main_thread(move || {
                                let _ =
                                    crate::browser::window::toggle_fullscreen_hotkey(&app_clone);
                            });
                        }
                    } else if vk == 0x1B && !any_modifier_key_down() {
                        let is_fs = crate::browser::window::IS_FULLSCREEN.load(Ordering::SeqCst);
                        if is_fs {
                            let mut elem_fs = BOOL::default();
                            let html5_fs =
                                (core_acc.ContainsFullScreenElement(&mut elem_fs).is_ok()
                                    && elem_fs.as_bool())
                                    || crate::browser::window::CONTAINS_HTML5_FULLSCREEN
                                        .load(Ordering::SeqCst);
                            if !html5_fs {
                                let _ = args.SetHandled(true);
                                if !status.WasKeyDown.as_bool() {
                                    let app_clone = app_acc.clone();
                                    let _ = app_acc.run_on_main_thread(move || {
                                        let _ = crate::browser::window::exit_fullscreen_if_active(
                                            &app_clone,
                                        );
                                    });
                                }
                            }
                        }
                    }
                    Ok(())
                })),
                &mut acc_token,
            );

            if let Some(tid) = tab_id {
                #[derive(serde::Serialize, Clone)]
                struct TitleChangedPayload {
                    tab_id: String,
                    title: String,
                }

                #[allow(non_snake_case)]
                #[derive(serde::Serialize, Clone)]
                struct NavCompletedPayload {
                    tabId: String,
                    url: String,
                    success: bool,
                }

                #[allow(non_snake_case)]
                #[derive(serde::Serialize, Clone)]
                struct DlProgressPayload {
                    tabId: String,
                    url: String,
                    path: String,
                    receivedBytes: i64,
                    totalBytes: i64,
                }

                let mut src_token = 0i64;
                let app_src = app.clone();
                let tid_src = tid.clone();
                let _ = core_wv.add_SourceChanged(
                    &SourceChangedEventHandler::create(Box::new(move |wv, _args| {
                        emit_webview_url(&app_src, &tid_src, &wv);
                        Ok(())
                    })),
                    &mut src_token,
                );

                let mut hist_token = 0i64;
                let app_hist = app.clone();
                let tid_hist = tid.clone();
                let _ = core_wv.add_HistoryChanged(
                    &HistoryChangedEventHandler::create(Box::new(move |wv, _args| {
                        emit_webview_url(&app_hist, &tid_hist, &wv);
                        Ok(())
                    })),
                    &mut hist_token,
                );

                let mut title_token = 0i64;
                let app_title = app.clone();
                let tid_title = tid.clone();
                let _ = core_wv.add_DocumentTitleChanged(
                    &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _args| {
                        if let Some(wv) = wv {
                            let mut title_ptr = PWSTR::null();
                            if wv.DocumentTitle(&mut title_ptr).is_ok() {
                                let title = take_pwstr(title_ptr);
                                if !title.trim().is_empty() {
                                    let _ = app_title.emit(
                                        "webview-title-changed",
                                        TitleChangedPayload {
                                            tab_id: tid_title.clone(),
                                            title,
                                        },
                                    );
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut title_token,
                );

                let mut nav_token = 0i64;
                let app_nav = app.clone();
                let tid_nav = tid.clone();
                let _ = core_wv.add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(move |wv, args| {
                        let success = args
                            .as_ref()
                            .and_then(|a| {
                                let mut ok = BOOL::default();
                                a.IsSuccess(&mut ok).ok().map(|_| ok.as_bool())
                            })
                            .unwrap_or(false);
                        let url = wv
                            .as_ref()
                            .and_then(|w| {
                                let mut uri = PWSTR::null();
                                w.Source(&mut uri).ok().map(|_| take_pwstr(uri))
                            })
                            .unwrap_or_default();
                        let _ = app_nav.emit(
                            "webview-navigation-completed",
                            NavCompletedPayload {
                                tabId: tid_nav.clone(),
                                url,
                                success,
                            },
                        );
                        Ok(())
                    })),
                    &mut nav_token,
                );

                let mut fs_token = 0i64;
                let app_fs = app.clone();
                let _ = core_wv.add_ContainsFullScreenElementChanged(
                    &ContainsFullScreenElementChangedEventHandler::create(Box::new(
                        move |wv, _args| {
                            if let Some(wv) = wv {
                                let mut is_fs = BOOL::default();
                                if wv.ContainsFullScreenElement(&mut is_fs).is_ok() {
                                    let active = is_fs.as_bool();
                                    let app_clone = app_fs.clone();
                                    let _ = app_fs.run_on_main_thread(move || {
                                        crate::browser::window::handle_html5_fullscreen_change(
                                            &app_clone, active,
                                        );
                                    });
                                }
                            }
                            Ok(())
                        },
                    )),
                    &mut fs_token,
                );

                if let Ok(wv4) = core_wv.cast::<ICoreWebView2_4>() {
                    let mut dl_start_token = 0i64;
                    let app_dl = app.clone();
                    let tid_dl = tid.clone();
                    let label_dl = webview_label.clone();
                    let _ = wv4.add_DownloadStarting(
                        &DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
                            let Some(args) = args else {
                                return Ok(());
                            };
                            let Ok(op) = args.DownloadOperation() else {
                                return Ok(());
                            };

                            let mut cancel_flag = BOOL::default();
                            if args.Cancel(&mut cancel_flag).is_ok() && cancel_flag.as_bool() {
                                return Ok(());
                            }

                            let mut uri_ptr = PWSTR::null();
                            let dl_url = if op.Uri(&mut uri_ptr).is_ok() {
                                take_pwstr(uri_ptr)
                            } else {
                                String::new()
                            };

                            let mut path_ptr = PWSTR::null();
                            let mut dl_path = if args.ResultFilePath(&mut path_ptr).is_ok() {
                                take_pwstr(path_ptr)
                            } else {
                                String::new()
                            };
                            if dl_path.is_empty() {
                                let mut op_path_ptr = PWSTR::null();
                                if op.ResultFilePath(&mut op_path_ptr).is_ok() {
                                    dl_path = take_pwstr(op_path_ptr);
                                }
                            }

                            let mut total_raw = 0i64;
                            let _ = op.TotalBytesToReceive(&mut total_raw);
                            let total_bytes = total_raw.max(0);

                            let mut received_raw = 0i64;
                            let _ = op.BytesReceived(&mut received_raw);
                            let received_bytes = received_raw.max(0);

                            if !dl_path.is_empty() {
                                if let Some(tm) = app_dl.try_state::<TabManager>() {
                                    tm.mark_download_active(&label_dl, &dl_path);
                                }
                            }

                            let _ = app_dl.emit(
                                "webview-download-progress",
                                DlProgressPayload {
                                    tabId: tid_dl.clone(),
                                    url: dl_url.clone(),
                                    path: dl_path.clone(),
                                    receivedBytes: received_bytes,
                                    totalBytes: total_bytes,
                                },
                            );

                            let finished_once = Arc::new(AtomicBool::new(false));
                            let last_emit_ms = Arc::new(AtomicU64::new(0));

                            let mut bytes_token = 0i64;
                            let app_prog = app_dl.clone();
                            let tid_prog = tid_dl.clone();
                            let url_prog = dl_url.clone();
                            let path_prog = dl_path.clone();
                            let finished_prog = Arc::clone(&finished_once);
                            let last_emit_prog = Arc::clone(&last_emit_ms);
                            let _ = op.add_BytesReceivedChanged(
                                &BytesReceivedChangedEventHandler::create(Box::new(
                                    move |op_cb, _| {
                                        if finished_prog.load(Ordering::SeqCst) {
                                            return Ok(());
                                        }
                                        if let Some(op_cb) = op_cb {
                                            let mut rec_raw = 0i64;
                                            let _ = op_cb.BytesReceived(&mut rec_raw);
                                            let rec = rec_raw.max(0);

                                            let mut tot_raw = 0i64;
                                            let _ = op_cb.TotalBytesToReceive(&mut tot_raw);
                                            let tot = tot_raw.max(0);

                                            let now = now_epoch_ms();
                                            let prev = last_emit_prog.load(Ordering::Relaxed);
                                            if now.saturating_sub(prev) >= 100
                                                || (tot > 0 && rec >= tot)
                                            {
                                                last_emit_prog.store(now, Ordering::Relaxed);
                                                let _ = app_prog.emit(
                                                    "webview-download-progress",
                                                    DlProgressPayload {
                                                        tabId: tid_prog.clone(),
                                                        url: url_prog.clone(),
                                                        path: path_prog.clone(),
                                                        receivedBytes: rec,
                                                        totalBytes: tot,
                                                    },
                                                );
                                            }
                                        }
                                        Ok(())
                                    },
                                )),
                                &mut bytes_token,
                            );

                            let mut state_token = 0i64;
                            let finish_app = app_dl.clone();
                            let finish_tid = tid_dl.clone();
                            let finish_label = label_dl.clone();
                            let finish_url = dl_url.clone();
                            let finish_path = dl_path.clone();
                            let finish_flag = Arc::clone(&finished_once);
                            let _ = op.add_StateChanged(
                                &StateChangedEventHandler::create(Box::new(move |op_cb, _| {
                                    if let Some(op_cb) = op_cb {
                                        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                                        if op_cb.State(&mut state).is_ok()
                                            && state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
                                        {
                                            emit_native_download_finished(
                                                &finish_app,
                                                &finish_tid,
                                                &finish_label,
                                                &finish_url,
                                                &finish_path,
                                                &op_cb,
                                                state,
                                                &finish_flag,
                                            );
                                        }
                                    }
                                    Ok(())
                                })),
                                &mut state_token,
                            );

                            let mut cur_state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                            if op.State(&mut cur_state).is_ok()
                                && cur_state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
                            {
                                emit_native_download_finished(
                                    &app_dl,
                                    &tid_dl,
                                    &label_dl,
                                    &dl_url,
                                    &dl_path,
                                    &op,
                                    cur_state,
                                    &finished_once,
                                );
                            }

                            Ok(())
                        })),
                        &mut dl_start_token,
                    );
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (webview, tab_id);
    }
}

pub fn attach_main_webview_handlers(app: &tauri::AppHandle) {
    if let Some(wv) = app.get_webview("main").or_else(|| {
        app.webview_windows()
            .get("main")
            .map(|w| w.as_ref().clone())
    }) {
        attach_webview2_native_handlers(&wv, None);
    }
}

fn unique_download_path(dir: &std::path::Path, filename: &str) -> (std::path::PathBuf, String) {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return (candidate, filename.to_string());
    }
    let path = std::path::Path::new(filename);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let ext = path.extension().and_then(|s| s.to_str());
    for i in 1..1000 {
        let next_name = match ext {
            Some(e) if !e.is_empty() => format!("{} ({}).{}", stem, i, e),
            _ => format!("{} ({})", stem, i),
        };
        let next_path = dir.join(&next_name);
        if !next_path.exists() {
            return (next_path, next_name);
        }
    }
    (candidate, filename.to_string())
}

#[derive(Clone, Default)]
pub struct TabManager {
    tabs: Arc<Mutex<HashMap<String, String>>>,
    active_tab_id: Arc<Mutex<Option<String>>>,
    top_bar_height: Arc<Mutex<f64>>,
    last_non_fs_top_bar_height: Arc<Mutex<f64>>,
    active_downloads: Arc<Mutex<HashMap<String, HashSet<String>>>>,
    deferred_close_labels: Arc<Mutex<HashSet<String>>>,
}

impl TabManager {
    pub fn new() -> Self {
        Self {
            tabs: Arc::new(Mutex::new(HashMap::new())),
            active_tab_id: Arc::new(Mutex::new(None)),
            top_bar_height: Arc::new(Mutex::new(84.0)),
            last_non_fs_top_bar_height: Arc::new(Mutex::new(84.0)),
            active_downloads: Arc::new(Mutex::new(HashMap::new())),
            deferred_close_labels: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub fn mark_download_active(&self, webview_label: &str, path: &str) {
        let key = normalize_download_key(path);
        if key.is_empty() {
            return;
        }
        let mut map = self.active_downloads.lock();
        map.entry(webview_label.to_string())
            .or_default()
            .insert(key);
    }

    pub fn has_active_downloads(&self, webview_label: &str) -> bool {
        let map = self.active_downloads.lock();
        map.get(webview_label)
            .map(|s| !s.is_empty())
            .unwrap_or(false)
    }

    pub fn mark_download_finished(
        &self,
        app_handle: &tauri::AppHandle,
        webview_label: &str,
        path: &str,
    ) {
        let still_active = {
            let mut map = self.active_downloads.lock();
            if let Some(set) = map.get_mut(webview_label) {
                let key = normalize_download_key(path);
                if !key.is_empty() {
                    set.remove(&key);
                }
                if set.is_empty() {
                    map.remove(webview_label);
                    false
                } else {
                    true
                }
            } else {
                false
            }
        };

        if !still_active {
            let should_close = self.deferred_close_labels.lock().remove(webview_label);
            if should_close {
                if let Some(wv) = app_handle.get_webview(webview_label) {
                    let _ = app_handle.run_on_main_thread(move || {
                        let _ = wv.close();
                    });
                }
            }
        }
    }

    pub fn set_top_bar_height(&self, height: f64) {
        if height > 0.0 {
            *self.last_non_fs_top_bar_height.lock() = height;
        }
        *self.top_bar_height.lock() = height;
    }

    pub fn restore_non_fs_top_bar_height(&self) {
        let last = *self.last_non_fs_top_bar_height.lock();
        *self.top_bar_height.lock() = if last > 0.0 { last } else { 84.0 };
    }

    pub fn get_target_geometry(&self, window: &tauri::Window) -> (f64, f64, f64) {
        let is_fs = window.is_fullscreen().unwrap_or(false);
        let scale_factor = window.scale_factor().unwrap_or(1.0);

        let (win_w, win_h) = if is_fs {
            if let Ok(Some(monitor)) = window.current_monitor() {
                let mon_logical = monitor.size().to_logical::<f64>(scale_factor);
                (mon_logical.width, mon_logical.height)
            } else if let Ok(window_size) = window.inner_size() {
                let logical = window_size.to_logical::<f64>(scale_factor);
                (logical.width, logical.height)
            } else {
                (800.0, 600.0)
            }
        } else if let Ok(window_size) = window.inner_size() {
            let logical = window_size.to_logical::<f64>(scale_factor);
            (logical.width, logical.height)
        } else {
            (800.0, 600.0)
        };

        let top_bar_height = *self.top_bar_height.lock();
        let content_height = (win_h - top_bar_height).max(100.0);
        (win_w, top_bar_height, content_height)
    }

    pub fn update_top_bar_height(&self, window: &tauri::Window, height: f64) {
        self.set_top_bar_height(height);
        self.sync_main_window_geometry(window);
    }

    pub fn create_or_navigate_tab(
        &self,
        window: &tauri::Window,
        tab_id: &str,
        target_url: &str,
    ) -> Result<(), String> {
        let label = format!("tab-wv-{}", tab_id);
        log::debug!(
            "[TAB_MANAGER] create_or_navigate_tab: tab_id={}, target_url={}, label={}",
            tab_id,
            target_url,
            label
        );

        let is_blank = target_url.is_empty() || target_url == "about:blank";
        if is_blank {
            log::debug!("[TAB_MANAGER] Blank URL -> hiding all webviews");
            self.hide_all_webviews(window);
            let mut active = self.active_tab_id.lock();
            *active = Some(tab_id.to_string());
            return Ok(());
        }

        let parsed_url = if let Ok(u) = Url::parse(target_url) {
            WebviewUrl::External(u)
        } else {
            let search_url = format!(
                "https://duckduckgo.com/?q={}",
                urlencoding::encode(target_url)
            );
            WebviewUrl::External(Url::parse(&search_url).map_err(|e| e.to_string())?)
        };

        let app_handle = window.app_handle();

        if let Some(existing_wv) = app_handle.get_webview(&label) {
            log::debug!(
                "[TAB_MANAGER] Found existing webview for {}. Navigating to {:?}",
                label,
                parsed_url
            );
            if let WebviewUrl::External(u) = &parsed_url {
                if let Err(e) = existing_wv.navigate(u.clone()) {
                    log::error!("[TAB_MANAGER] ERROR navigating webview: {:?}", e);
                }
            }
            self.switch_to_tab(window, tab_id)?;
            return Ok(());
        }

        let window_size = window
            .inner_size()
            .map_err(|e| format!("Failed to get window size: {}", e))?;
        let scale_factor = window
            .scale_factor()
            .map_err(|e| format!("Failed to get scale factor: {}", e))?;
        let logical_size = window_size.to_logical::<f64>(scale_factor);
        let top_bar_height = *self.top_bar_height.lock();
        let content_height = (logical_size.height - top_bar_height).max(100.0);
        let t_id = tab_id.to_string();
        let t_id_ipc = serde_json::to_string(&t_id).unwrap_or_else(|_| "\"\"".to_string());

        let base_script = r#"
            (function() {
                if (window !== window.top) return;

                if (navigator.userAgentData) {
                  Object.defineProperty(navigator, 'userAgentData', {
                    get: () => ({
                      brands: [
                        { brand: 'Google Chrome', version: '131' },
                        { brand: 'Chromium', version: '131' },
                        { brand: 'Not_A Brand', version: '24' }
                      ],
                      mobile: false,
                      platform: 'Windows',
                      getHighEntropyValues: async () => ({
                        architecture: 'x86',
                        bitness: '64',
                        model: '',
                        platform: 'Windows',
                        platformVersion: '10.0.0',
                        uaFullVersion: '131.0.0.0'
                      })
                    })
                  });
                }

                const __TAB_ID__ = {{TAB_ID_JSON}};

                const _invokeTauri = (cmd, args) => {
                    try {
                        if (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) {
                            return window.__TAURI__.core.invoke(cmd, args).catch(() => {});
                        }
                        if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke) {
                            return window.__TAURI_INTERNALS__.invoke(cmd, args).catch(() => {});
                        }
                    } catch (_) {}
                    return null;
                };

                let lastTitle = '';
                const notifyTitle = () => {
                    if (!document.title || document.title === lastTitle) return;
                    lastTitle = document.title;
                    _invokeTauri('native_title_changed', {
                        tabId: __TAB_ID__,
                        title: lastTitle
                    });
                };

                let lastFavicon = '';
                const checkFavicon = () => {
                    const links = document.querySelectorAll('link[rel="icon"], link[rel="shortcut icon"], link[rel="apple-touch-icon"]');
                    let icon = '';
                    if (links.length > 0) {
                        for (let i = links.length - 1; i >= 0; i--) {
                            if (links[i].href) {
                                icon = links[i].href;
                                break;
                            }
                        }
                    }
                    if (!icon && window.location && window.location.origin && window.location.origin !== 'null') {
                        icon = window.location.origin + '/favicon.ico';
                    }
                    if (icon && icon !== lastFavicon) {
                        lastFavicon = icon;
                        _invokeTauri('native_favicon_changed', {
                            tabId: __TAB_ID__,
                            favicon: icon
                        });
                    }
                };

                const setupHeadObserver = () => {
                    notifyTitle();
                    checkFavicon();
                    const target = document.head || document.documentElement;
                    if (!target || typeof MutationObserver === 'undefined') return;
                    let pending = false;
                    const obs = new MutationObserver(() => {
                        if (pending) return;
                        pending = true;
                        queueMicrotask(() => {
                            pending = false;
                            notifyTitle();
                            checkFavicon();
                        });
                    });
                    obs.observe(target, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['href'] });
                };

                if (document.readyState === 'loading') {
                    window.addEventListener('DOMContentLoaded', setupHeadObserver, { once: true });
                } else {
                    setupHeadObserver();
                }
                window.addEventListener('load', () => {
                    notifyTitle();
                    checkFavicon();
                });

                const notifyUrl = (url) => {
                    if (url && url !== 'about:blank') {
                        _invokeTauri('native_url_changed', {
                            tabId: __TAB_ID__,
                            url: url
                        });
                    }
                    setTimeout(notifyTitle, 150);
                };
                window.addEventListener('popstate', () => notifyUrl(window.location.href));
                window.addEventListener('hashchange', () => notifyUrl(window.location.href));
                const originalPushState = history.pushState;
                history.pushState = function() {
                    originalPushState.apply(this, arguments);
                    notifyUrl(window.location.href);
                };
                const originalReplaceState = history.replaceState;
                history.replaceState = function() {
                    originalReplaceState.apply(this, arguments);
                    notifyUrl(window.location.href);
                };

                window.addEventListener('keydown', (e) => {
                    if (e.key === 'F11' && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
                        e.preventDefault();
                        e.stopImmediatePropagation();
                        _invokeTauri('native_toggle_fullscreen', {});
                    } else if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
                        if (!document.fullscreenElement) {
                            _invokeTauri('native_exit_fullscreen_if_active', {});
                        }
                    }
                }, true);

                let _lastTopEdgeCheck = 0;
                window.addEventListener('mousemove', (e) => {
                    if (e.clientY <= 3) {
                        const now = Date.now();
                        if (now - _lastTopEdgeCheck > 200) {
                            _lastTopEdgeCheck = now;
                            _invokeTauri('native_show_fullscreen_header', { show: true });
                        }
                    }
                }, { passive: true });

                document.addEventListener('fullscreenchange', () => {
                    const isElemFs = !!document.fullscreenElement;
                    _invokeTauri('native_set_fullscreen', { fullscreen: isElemFs });
                });
            })();
        "#;
        let init_script = base_script.replace("{{TAB_ID_JSON}}", &t_id_ipc);

        let t_id_load = t_id.clone();
        let t_id_dl = t_id.clone();
        let t_id_native = t_id.clone();
        let app_handle_new_win = app_handle.clone();
        let app_handle_nav = app_handle.clone();
        let builder = WebviewBuilder::new(&label, parsed_url)
            .incognito(true)
            .disable_drag_drop_handler()
            .initialization_script(&init_script)
            .on_new_window(move |url, _features| {
                log::debug!("[NEW_WINDOW] Requested URL: {}", url);
                if url.scheme() == "tauri-action" {
                    let mut action = url.host_str().unwrap_or("");
                    if action.is_empty() {
                        action = url.path().trim_matches('/');
                    }
                    match action {
                        "toggle-fullscreen" => {
                            let _ = crate::commands::native_toggle_fullscreen(app_handle_new_win.clone());
                        }
                        "exit-fullscreen" => {
                            let _ = crate::commands::native_exit_fullscreen_if_active(app_handle_new_win.clone());
                        }
                        "enter-fullscreen" => {
                            let _ = crate::commands::native_set_fullscreen(app_handle_new_win.clone(), true);
                        }
                        "show-fullscreen-header" => {
                            let _ = crate::commands::native_show_fullscreen_header(app_handle_new_win.clone(), true);
                        }
                        _ => {}
                    }
                    return tauri::webview::NewWindowResponse::Deny;
                }

                let url_str = url.to_string();
                if !url_str.is_empty() && url_str != "about:blank" {
                    #[derive(serde::Serialize, Clone)]
                    struct NewTabPayload {
                        url: String,
                    }
                    use tauri::Emitter;
                    let _ = app_handle_new_win.emit("open-new-tab", NewTabPayload { url: url_str });
                }
                tauri::webview::NewWindowResponse::Deny
            })
            .on_navigation(move |url| {
                if url.scheme() == "tauri-action" {
                    let mut action = url.host_str().unwrap_or("");
                    if action.is_empty() {
                        action = url.path().trim_matches('/');
                    }
                    match action {
                        "toggle-fullscreen" => {
                            let _ = crate::commands::native_toggle_fullscreen(app_handle_nav.clone());
                        }
                        "exit-fullscreen" => {
                            let _ = crate::commands::native_exit_fullscreen_if_active(app_handle_nav.clone());
                        }
                        "enter-fullscreen" => {
                            let _ = crate::commands::native_set_fullscreen(app_handle_nav.clone(), true);
                        }
                        "show-fullscreen-header" => {
                            let _ = crate::commands::native_show_fullscreen_header(app_handle_nav.clone(), true);
                        }
                        _ => {}
                    }
                    return false;
                }
                true
            })
            .on_page_load(move |webview, payload| {
                #[allow(non_snake_case)]
                #[derive(serde::Serialize, Clone)]
                struct LoadPayload {
                    tabId: String,
                    url: String,
                }

                match payload.event() {
                    tauri::webview::PageLoadEvent::Started => {
                        let _ = webview.emit(
                            "webview-loading",
                            LoadPayload {
                                tabId: t_id.clone(),
                                url: payload.url().to_string(),
                            },
                        );
                    }
                    tauri::webview::PageLoadEvent::Finished => {
                        let url_str = webview
                            .url()
                            .map(|u| u.to_string())
                            .unwrap_or_else(|_| payload.url().to_string());
                        let _ = webview.emit(
                            "webview-loaded",
                            LoadPayload {
                                tabId: t_id.clone(),
                                url: url_str,
                            },
                        );

                        let tab_id_json = serde_json::to_string(&t_id_load).unwrap_or_else(|_| "\"\"".to_string());
                        let script = format!(
                            r#"
                            (function() {{
                                const t = document.title;
                                if (t) {{
                                    if (window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke) {{
                                        window.__TAURI__.core.invoke('native_title_changed', {{ tabId: {0}, title: t }}).catch(() => {{}});
                                    }} else if (window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke) {{
                                        window.__TAURI_INTERNALS__.invoke('native_title_changed', {{ tabId: {0}, title: t }}).catch(() => {{}});
                                    }}
                                }}
                            }})();
                            "#,
                            tab_id_json
                        );
                        let _ = webview.eval(&script);
                    }
                }
            })
            .on_download(move |webview, event| match event {
                tauri::webview::DownloadEvent::Requested { url, destination } => {
                    log::debug!("[DOWNLOAD] Requested: url={:?}, suggested_dest={:?}", url, destination);

                    let raw_name = resolve_download_filename(destination, &url);
                    let dl_dir = if let Ok(profile) = std::env::var("USERPROFILE") {
                        std::path::PathBuf::from(profile).join("Downloads")
                    } else {
                        std::env::temp_dir()
                    };
                    let _ = std::fs::create_dir_all(&dl_dir);
                    let (final_path, file_name) = unique_download_path(&dl_dir, &raw_name);
                    *destination = final_path.clone();
                    let final_path_str = final_path.to_string_lossy().to_string();

                    if let Some(tm) = webview.app_handle().try_state::<TabManager>() {
                        tm.mark_download_active(webview.label(), &final_path_str);
                    }

                    log::debug!("[DOWNLOAD] Saving to: {:?}", destination);

                    #[derive(serde::Serialize, Clone)]
                    #[allow(non_snake_case)]
                    struct DlPayload {
                        tabId: String,
                        url: String,
                        filename: String,
                        path: String,
                    }
                    use tauri::Emitter;
                    let _ = webview.emit(
                        "webview-download-started",
                        DlPayload {
                            tabId: t_id_dl.clone(),
                            url: url.to_string(),
                            filename: file_name,
                            path: final_path_str,
                        },
                    );
                    true
                }
                tauri::webview::DownloadEvent::Finished { url, path, success } => {
                    log::debug!("[DOWNLOAD] Finished: success={}, path={:?}", success, path);
                    let path_str = path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let size_bytes = if success {
                        path.as_ref()
                            .and_then(|p| std::fs::metadata(p).ok())
                            .map(|m| m.len() as i64)
                            .unwrap_or(0)
                    } else {
                        0
                    };

                    if let Some(tm) = webview.app_handle().try_state::<TabManager>() {
                        tm.mark_download_finished(webview.app_handle(), webview.label(), &path_str);
                    }

                    #[derive(serde::Serialize, Clone)]
                    #[allow(non_snake_case)]
                    struct DlFinishedPayload {
                        tabId: String,
                        url: String,
                        success: bool,
                        path: String,
                        sizeBytes: i64,
                        receivedBytes: i64,
                        totalBytes: i64,
                    }
                    use tauri::Emitter;
                    let _ = webview.emit(
                        "webview-download-finished",
                        DlFinishedPayload {
                            tabId: t_id_dl.clone(),
                            url: url.to_string(),
                            success,
                            path: path_str,
                            sizeBytes: size_bytes,
                            receivedBytes: size_bytes,
                            totalBytes: size_bytes,
                        },
                    );
                    true
                }
                _ => true,
            });

        let wv = window
            .add_child(
                builder,
                tauri::LogicalPosition::new(-10000.0, -10000.0),
                tauri::LogicalSize::new(logical_size.width, content_height),
            )
            .map_err(|e| {
                log::error!("[TAB_MANAGER] ERROR adding child Webview: {:?}", e);
                format!("Failed to add child Webview: {}", e)
            })?;

        attach_webview2_native_handlers(&wv, Some(t_id_native));

        {
            let mut tabs_map = self.tabs.lock();
            tabs_map.insert(tab_id.to_string(), label.clone());
        }

        self.switch_to_tab(window, tab_id)?;

        Ok(())
    }

    pub fn hide_all_webviews(&self, window: &tauri::Window) {
        let app_handle = window.app_handle();
        let labels: Vec<String> = {
            let tabs_map = self.tabs.lock();
            tabs_map.values().cloned().collect()
        };
        for label in labels {
            if let Some(wv) = app_handle.get_webview(&label) {
                let _ = wv.set_position(tauri::LogicalPosition::new(-10000.0, -10000.0));
            }
        }
    }

    pub fn switch_to_tab(&self, window: &tauri::Window, tab_id: &str) -> Result<(), String> {
        log::debug!("[TAB_MANAGER] switch_to_tab: {}", tab_id);
        let app_handle = window.app_handle();

        let (win_w, top_bar_height, content_height) = self.get_target_geometry(window);
        let entries: Vec<(String, String)> = {
            let tabs_map = self.tabs.lock();
            tabs_map
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };

        let mut active_label: Option<String> = None;
        for (id, label) in &entries {
            if id == tab_id {
                active_label = Some(label.clone());
            } else if let Some(wv) = app_handle.get_webview(label) {
                let _ = wv.set_position(tauri::LogicalPosition::new(-10000.0, -10000.0));
            }
        }

        let prev_active = {
            let mut active = self.active_tab_id.lock();
            let prev = active.clone();
            *active = Some(tab_id.to_string());
            prev
        };

        if let Some(label) = active_label {
            if let Some(wv) = app_handle.get_webview(&label) {
                log::debug!("[TAB_MANAGER] Showing webview: {}", label);
                let _ = wv.set_position(tauri::LogicalPosition::new(0.0, top_bar_height));
                let _ = wv.set_size(tauri::LogicalSize::new(win_w, content_height));
                let _ = wv.show();
                if prev_active.as_deref() != Some(tab_id) {
                    let _ = wv.set_focus();
                }
                return Ok(());
            }
        }

        log::debug!(
            "[TAB_MANAGER] No webview found for tab_id: {}. Moving all offscreen.",
            tab_id
        );
        Err("NOT_FOUND".to_string())
    }

    pub fn close_tab(&self, window: &tauri::Window, tab_id: &str) -> Result<(), String> {
        let app_handle = window.app_handle().clone();
        let label = {
            let mut tabs_map = self.tabs.lock();
            tabs_map.remove(tab_id)
        };

        let mut active = self.active_tab_id.lock();
        if active.as_deref() == Some(tab_id) {
            *active = None;
        }
        drop(active);

        log::debug!(
            "[TAB_MANAGER] Closing tab_id: {} -> label: {:?}",
            tab_id,
            label
        );

        if let Some(lbl) = label {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.set_position(tauri::LogicalPosition::new(-10000.0, -10000.0));
                let _ = wv.hide();
                if self.has_active_downloads(&lbl) {
                    log::debug!(
                        "[TAB_MANAGER] Deferring close of {} until active download completes",
                        lbl
                    );
                    self.deferred_close_labels.lock().insert(lbl);
                } else {
                    let _ = wv.eval("try{window.stop();}catch(_){}");
                    let _ = app_handle.run_on_main_thread(move || {
                        if let Err(e) = wv.close() {
                            log::error!("[TAB_MANAGER] Error closing webview: {}", e);
                        }
                    });
                }
            }
        }

        Ok(())
    }

    pub fn set_zoom(
        &self,
        window: &tauri::Window,
        tab_id: &str,
        zoom_factor: f64,
    ) -> Result<(), String> {
        let app_handle = window.app_handle();
        let label = {
            let tabs_map = self.tabs.lock();
            tabs_map.get(tab_id).cloned()
        };
        if let Some(lbl) = label {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.set_zoom(zoom_factor);
            }
        }
        Ok(())
    }

    pub fn close_all_tabs(&self, window: &tauri::Window) -> Result<(), String> {
        let app_handle = window.app_handle().clone();
        let mut labels: Vec<String> = {
            let mut tabs_map = self.tabs.lock();
            let list = tabs_map.values().cloned().collect();
            tabs_map.clear();
            list
        };
        {
            let mut deferred = self.deferred_close_labels.lock();
            for lbl in deferred.drain() {
                if !labels.contains(&lbl) {
                    labels.push(lbl);
                }
            }
        }
        self.active_downloads.lock().clear();

        {
            let mut active = self.active_tab_id.lock();
            *active = None;
        }

        let mut webviews_to_close = Vec::with_capacity(labels.len());
        for lbl in labels {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.set_position(tauri::LogicalPosition::new(-10000.0, -10000.0));
                let _ = wv.hide();
                let _ = wv.eval("try{window.stop();}catch(_){}");
                webviews_to_close.push(wv);
            }
        }

        if !webviews_to_close.is_empty() {
            let _ = app_handle.run_on_main_thread(move || {
                for wv in webviews_to_close {
                    let _ = wv.close();
                }
            });
        }

        Ok(())
    }

    pub fn sync_main_window_geometry(&self, window: &tauri::Window) {
        let active_id = self.active_tab_id.lock().clone();
        if let Some(id) = active_id {
            let label = {
                let tabs_map = self.tabs.lock();
                tabs_map.get(&id).cloned()
            };

            if let Some(lbl) = label {
                if let Some(wv) = window.app_handle().get_webview(&lbl) {
                    let (win_w, top_bar_height, content_height) = self.get_target_geometry(window);
                    let _ = wv.set_position(tauri::LogicalPosition::new(0.0, top_bar_height));
                    let _ = wv.set_size(tauri::LogicalSize::new(win_w, content_height));
                }
            }
        }
    }

    pub fn sync_main_window_focus(&self, window: &tauri::Window, focused: bool) {
        let app_handle = window.app_handle();
        let active_id = self.active_tab_id.lock().clone();

        if let Some(id) = active_id {
            let label = {
                let tabs_map = self.tabs.lock();
                tabs_map.get(&id).cloned()
            };
            if let Some(lbl) = label {
                if let Some(win) = app_handle.get_webview_window(&lbl) {
                    if focused {
                        let _ = win.show();
                    } else {
                        let _ = win.hide();
                    }
                }
            }
        }
    }

    pub fn go_back(&self, window: &tauri::Window, tab_id: &str) -> Result<(), String> {
        let app_handle = window.app_handle();
        let label = {
            let tabs_map = self.tabs.lock();
            tabs_map.get(tab_id).cloned()
        };
        if let Some(lbl) = label {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.eval("window.history.back();");
            }
        }
        Ok(())
    }

    pub fn go_forward(&self, window: &tauri::Window, tab_id: &str) -> Result<(), String> {
        let app_handle = window.app_handle();
        let label = {
            let tabs_map = self.tabs.lock();
            tabs_map.get(tab_id).cloned()
        };
        if let Some(lbl) = label {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.eval("window.history.forward();");
            }
        }
        Ok(())
    }

    pub fn reload(&self, window: &tauri::Window, tab_id: &str) -> Result<(), String> {
        let app_handle = window.app_handle();
        let label = {
            let tabs_map = self.tabs.lock();
            tabs_map.get(tab_id).cloned()
        };
        if let Some(lbl) = label {
            if let Some(wv) = app_handle.get_webview(&lbl) {
                let _ = wv.eval("window.location.reload();");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_download_key, resolve_download_filename, TabManager};
    use std::path::Path;
    use url::Url;

    #[test]
    fn resolves_percent_encoded_cyrillic_filename() {
        let url =
            Url::parse("https://files.chabupelik.su/api/raw/test/%D0%9F%D0%A011.pdf?inline=true")
                .unwrap();
        let dest = Path::new("C:\\Users\\Admin\\Downloads\\%D0%9F%D0%A011.pdf");
        assert_eq!(resolve_download_filename(dest, &url), "ПР11.pdf");
    }

    #[test]
    fn prefers_decoded_destination_over_api_url() {
        let url = Url::parse("https://files.chabupelik.su/api/public/dl/abc123").unwrap();
        let dest = Path::new("C:\\Users\\Admin\\Downloads\\Отчет за год.pdf");
        assert_eq!(resolve_download_filename(dest, &url), "Отчет за год.pdf");
    }

    #[test]
    fn preserves_plus_and_strips_invalid_windows_chars() {
        let url = Url::parse("https://example.com/files/c%2B%2B%20notes%3Av1.txt").unwrap();
        let dest = Path::new("");
        assert_eq!(resolve_download_filename(dest, &url), "c++ notes_v1.txt");
    }

    #[test]
    fn tracks_active_downloads_case_insensitively_on_windows() {
        let mgr = TabManager::new();
        assert!(!mgr.has_active_downloads("tab-wv-1"));

        mgr.mark_download_active("tab-wv-1", "C:\\Users\\Admin\\Downloads\\Report.PPTX");
        assert!(mgr.has_active_downloads("tab-wv-1"));

        let key = normalize_download_key("  c:\\users\\admin\\downloads\\report.pptx ");
        assert_eq!(key, "c:\\users\\admin\\downloads\\report.pptx");
        assert!(mgr
            .active_downloads
            .lock()
            .get("tab-wv-1")
            .unwrap()
            .contains(&key));
    }
}
