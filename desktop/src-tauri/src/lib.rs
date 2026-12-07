pub mod browser;
pub mod commands;
pub mod error;
pub mod keyboard_hook;
pub mod security;
pub mod tunnel;

use browser::TabManager;
use commands::*;
use security::session::SessionCryptoManager;
use security::wipe::AppCacheDir;
use tauri::Manager;
use tunnel::TunnelManager;

#[tauri::command]
fn force_exit(app: tauri::AppHandle) {
    let cache_dir = app
        .try_state::<AppCacheDir>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| std::env::temp_dir().join("ShellCache"));

    crate::security::wipe::zeroize_runtime_state(&app);
    crate::security::wipe::destroy_all_windows_and_webviews(&app);
    crate::security::self_destruct::spawn_cache_cleanup_for_exit(&cache_dir);
    std::process::exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let cache_base = std::env::temp_dir().join("ShellCache");
    crate::security::wipe::clean_stale_cache_dirs(&cache_base);
    let webview_data_dir = cache_base.join(format!("s_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&webview_data_dir);
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &webview_data_dir);

    let (listener, proxy_port) = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(l) => {
            let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
            (Some(l), port)
        }
        Err(e) => {
            log::error!("Failed to bind local loopback proxy port: {}", e);
            (None, 0)
        }
    };
    let proxy_args = format!(
        "--proxy-server=127.0.0.1:{} --proxy-bypass-list=127.0.0.1,localhost,tauri.localhost,ipc.localhost --ignore-certificate-errors --disk-cache-size=1 --media-cache-size=1 --disable-http-cache --disable-features=AutofillServerCommunication,PasswordManager,UserAgentClientHint --disable-save-password-bubble --disable-single-click-autofill --enforce-webrtc-ip-permission-check --force-webrtc-ip-handling-policy=disable_non_proxied_udp --disable-quic --disable-accelerated-video-decode --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --disable-ipc-flooding-protection --user-agent=\"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\" --disable-blink-features=AutomationControlled",
        proxy_port
    );

    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", proxy_args);

    let tunnel_manager = TunnelManager::new();
    let tab_manager = TabManager::new();
    let crypto_manager = SessionCryptoManager::new();
    let cache_dir_state = AppCacheDir(webview_data_dir);

    if let Some(listener) = listener {
        let _ = listener.set_nonblocking(true);
        let tm_clone = tunnel_manager.clone();
        tauri::async_runtime::spawn(async move {
            tokio::spawn(crate::tunnel::upstream::warm_proxy_probe());
            match tokio::net::TcpListener::from_std(listener) {
                Ok(tokio_listener) => {
                    if let Err(e) = tm_clone.init_global_proxy_listener(tokio_listener).await {
                        log::error!("Не удалось запустить локальный прокси: {}", e);
                    }
                }
                Err(e) => {
                    log::error!("Ошибка инициализации tokio listener: {}", e);
                }
            }
        });
    }

    if let Err(e) = tauri::Builder::default()
        .manage(tunnel_manager)
        .manage(tab_manager)
        .manage(crypto_manager)
        .manage(cache_dir_state)
        .setup(move |app| {
            #[cfg(debug_assertions)]
            {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Debug)
                        .clear_targets()
                        .target(tauri_plugin_log::Target::new(
                            tauri_plugin_log::TargetKind::Stdout,
                        ))
                        .build(),
                )?;

                log::info!("=== WISP DIAGNOSTIC START ===");
                log::info!(
                    "[CONFIG] VITE_API_BASE = {}",
                    option_env!("VITE_API_BASE").unwrap_or("<не задан>")
                );
                log::info!(
                    "[CONFIG] VITE_API_DOMAIN = {}",
                    option_env!("VITE_API_DOMAIN").unwrap_or("<не задан>")
                );
                log::info!("[CONFIG] LOCAL_PROXY_PORT = {}", proxy_port);
                log::info!(
                    "[CONFIG] VITE_UPSTREAM_PROXY = {}",
                    option_env!("VITE_UPSTREAM_PROXY").unwrap_or("<не задан — прямое соединение>")
                );
                log::info!("[CONFIG] AUTH_KEY_EXCHANGE = SPAKE2 (Ed25519 + HKDF-SHA256)");
                log::info!("=== WISP DIAGNOSTIC END ===");
            }

            keyboard_hook::start(app.handle().clone());
            crate::browser::attach_main_webview_handlers(app.handle());
            for lbl in ["downloads-widget", "menu-widget"] {
                if let Some(popup) = app.get_webview_window(lbl) {
                    crate::browser::window::ensure_popup_owned(app.handle(), &popup);
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_device_id,
            spake2_begin,
            spake2_complete,
            spake2_activate_session,
            crypto_encrypt_json,
            crypto_decrypt_b64,
            crypto_clear_session,
            start_tunnel,
            update_tunnel_token,
            stop_tunnel,
            native_navigate_tab,
            native_switch_tab,
            native_close_tab,
            native_go_back,
            native_go_forward,
            native_reload,
            native_close_all_tabs,
            native_update_top_bar_height,
            native_minimize_window,
            native_maximize_window,
            native_toggle_fullscreen,
            native_set_fullscreen,
            native_is_fullscreen,
            native_show_fullscreen_header,
            native_exit_fullscreen_if_active,
            native_close_window,
            native_prepare_exit,
            native_toggle_widget,
            native_hide_widget,
            native_start_dragging,
            native_title_changed,
            native_favicon_changed,
            native_set_window_title,
            native_context_menu,
            native_url_changed,
            native_set_zoom,
            native_open_path,
            native_show_in_folder,
            native_get_downloads_dir,
            native_open_new_tab,
            self_destruct,
            force_exit,
        ])
        .on_window_event(|window, event| {
            let label = window.label();
            if label == "downloads-widget" || label == "menu-widget" {
                if let tauri::WindowEvent::Focused(false) = event {
                    crate::browser::window::record_popup_blur_and_hide(window.app_handle(), label);
                }
                return;
            }

            if label != "main" {
                return;
            }

            match event {
                tauri::WindowEvent::Destroyed => {
                    keyboard_hook::stop();
                    if let Some(tm) = window.app_handle().try_state::<TunnelManager>() {
                        tm.shutdown();
                    }
                }
                tauri::WindowEvent::CloseRequested { .. } => {
                    crate::browser::window::hide_all_popups(window.app_handle());
                }
                tauri::WindowEvent::Moved(_) => {
                    crate::browser::window::hide_all_popups(window.app_handle());
                }
                tauri::WindowEvent::Resized(_) => {
                    let app = window.app_handle();
                    crate::browser::window::hide_all_popups(app);
                    let win = app
                        .get_window("main")
                        .or_else(|| app.windows().into_values().next());
                    if let Some(main_win) = win {
                        let tab_mgr = app.state::<TabManager>();
                        tab_mgr.sync_main_window_geometry(&main_win);
                    }
                }
                _ => {}
            }
        })
        .run(tauri::generate_context!())
    {
        log::error!("Error while running tauri application: {}", e);
    }
}
