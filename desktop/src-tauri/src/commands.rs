use crate::browser::TabManager;
use crate::security::session::{
    EncryptedPayloadResult, SessionCryptoManager, Spake2BeginResponse, Spake2ProofResponse,
};
use crate::tunnel::{ProxyConnectionInfo, TunnelManager};
use tauri::{Manager, State};

pub use crate::browser::window::IS_FULLSCREEN;

#[tauri::command]
pub fn get_device_id() -> String {
    crate::security::device::get_hardware_fingerprint()
}

#[tauri::command]
pub fn spake2_begin(
    code: String,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<Spake2BeginResponse, String> {
    crypto_mgr.begin_spake2(code)
}

#[tauri::command]
pub fn spake2_complete(
    point_b: String,
    exchange_id: String,
    device_id: String,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<Spake2ProofResponse, String> {
    crypto_mgr.complete_spake2(&point_b, exchange_id, device_id)
}

#[tauri::command]
pub fn spake2_activate_session(
    encrypted_session: String,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<serde_json::Value, String> {
    crypto_mgr.activate_session(&encrypted_session)
}

#[tauri::command]
pub fn crypto_encrypt_json(
    payload_json: String,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<Option<EncryptedPayloadResult>, String> {
    match crypto_mgr.encrypt_api_json(&payload_json) {
        Some(Ok(res)) => Ok(Some(res)),
        Some(Err(e)) => Err(e),
        None => Ok(None),
    }
}

#[tauri::command]
pub fn crypto_decrypt_b64(
    data_b64: String,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<String, String> {
    crypto_mgr.decrypt_api_b64(&data_b64)
}

#[tauri::command]
pub fn crypto_clear_session(crypto_mgr: State<'_, SessionCryptoManager>) {
    crypto_mgr.clear();
}

#[tauri::command]
pub async fn start_tunnel(
    app: tauri::AppHandle,
    wisp_url: String,
    token: String,
    manager: State<'_, TunnelManager>,
    crypto_mgr: State<'_, SessionCryptoManager>,
) -> Result<ProxyConnectionInfo, String> {
    let (wisp_enc_key, wisp_mac_key) = crypto_mgr
        .get_wisp_keys()
        .ok_or_else(|| "Отсутствуют сессионные ключи SPAKE2 для туннеля".to_string())?;
    let info = manager
        .start_with_keys(
            Some(app.clone()),
            &wisp_url,
            &token,
            *wisp_enc_key,
            *wisp_mac_key,
        )
        .await?;
    crate::security::wipe::clear_browsing_artifacts(&app);
    Ok(info)
}

#[tauri::command]
pub fn update_tunnel_token(token: String, manager: State<'_, TunnelManager>) {
    manager.update_token(&token);
}

#[tauri::command]
pub fn stop_tunnel(manager: State<'_, TunnelManager>) -> Result<(), String> {
    manager.stop();
    Ok(())
}

async fn run_tab_action<F>(
    app: tauri::AppHandle,
    tab_manager: State<'_, TabManager>,
    action: F,
) -> Result<(), String>
where
    F: FnOnce(&TabManager, &tauri::Window) -> Result<(), String> + Send + 'static,
{
    let tm = tab_manager.inner().clone();
    let app_clone = app.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let win = app_clone.get_window("main").or_else(|| {
            app_clone
                .webview_windows()
                .into_values()
                .next()
                .map(|w| w.as_ref().window().clone())
        });
        let res = match win {
            Some(w) => action(&tm, &w),
            None => Err("Main window not found".to_string()),
        };
        let _ = tx.send(res);
    })
    .map_err(|e| e.to_string())?;

    rx.await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn native_navigate_tab(
    app: tauri::AppHandle,
    tab_id: String,
    url: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| {
        tm.create_or_navigate_tab(win, &tab_id, &url)
    })
    .await
}

#[tauri::command]
pub async fn native_switch_tab(
    app: tauri::AppHandle,
    tab_id: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| {
        tm.switch_to_tab(win, &tab_id)
    })
    .await
}

#[tauri::command]
pub async fn native_close_tab(
    app: tauri::AppHandle,
    tab_id: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| tm.close_tab(win, &tab_id)).await
}

#[tauri::command]
pub async fn native_go_back(
    app: tauri::AppHandle,
    tab_id: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| tm.go_back(win, &tab_id)).await
}

#[tauri::command]
pub async fn native_go_forward(
    app: tauri::AppHandle,
    tab_id: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| tm.go_forward(win, &tab_id)).await
}

#[tauri::command]
pub async fn native_reload(
    app: tauri::AppHandle,
    tab_id: String,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    run_tab_action(app, tab_manager, move |tm, win| tm.reload(win, &tab_id)).await
}

#[tauri::command]
pub async fn native_close_all_tabs(
    app: tauri::AppHandle,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    crate::browser::window::hide_all_popups(&app);
    run_tab_action(app, tab_manager, move |tm, win| tm.close_all_tabs(win)).await
}

#[tauri::command]
pub fn native_update_top_bar_height(
    app: tauri::AppHandle,
    height: f64,
    tab_manager: State<'_, TabManager>,
) {
    if let Some(win) = app
        .get_window("main")
        .or_else(|| app.windows().into_values().next())
    {
        tab_manager.update_top_bar_height(&win, height);
    }
}

#[tauri::command]
pub fn native_minimize_window(app: tauri::AppHandle) {
    crate::browser::window::minimize(&app);
}

#[tauri::command]
pub fn native_maximize_window(app: tauri::AppHandle) {
    crate::browser::window::maximize(&app);
}

#[tauri::command]
pub fn native_toggle_fullscreen(app: tauri::AppHandle) -> Result<bool, String> {
    crate::browser::window::toggle_fullscreen(&app)
}

#[tauri::command]
pub fn native_set_fullscreen(app: tauri::AppHandle, fullscreen: bool) -> Result<bool, String> {
    crate::browser::window::set_fullscreen(&app, fullscreen)
}

#[tauri::command]
pub fn native_is_fullscreen(app: tauri::AppHandle) -> Result<bool, String> {
    crate::browser::window::is_fullscreen(&app)
}

#[tauri::command]
pub fn native_show_fullscreen_header(app: tauri::AppHandle, show: bool) -> Result<(), String> {
    crate::browser::window::show_fullscreen_header(&app, show)
}

#[tauri::command]
pub fn native_exit_fullscreen_if_active(app: tauri::AppHandle) -> Result<bool, String> {
    crate::browser::window::exit_fullscreen_if_active(&app)
}

#[tauri::command]
pub fn native_close_window(app: tauri::AppHandle) {
    crate::browser::window::close(&app);
}

#[tauri::command]
pub fn native_prepare_exit(app: tauri::AppHandle) {
    for lbl in ["downloads-widget", "menu-widget", "find-widget", "main"] {
        if let Some(win) = app.get_webview_window(lbl) {
            let _ = win.hide();
        } else if let Some(win) = app.get_window(lbl) {
            let _ = win.hide();
        }
    }
}

#[tauri::command]
pub fn native_toggle_widget(
    app: tauri::AppHandle,
    label: String,
    width: i32,
    force_open: Option<bool>,
) -> Result<bool, String> {
    crate::browser::window::toggle_widget(&app, &label, width, force_open.unwrap_or(false))
}

#[tauri::command]
pub fn native_hide_widget(app: tauri::AppHandle, label: String) {
    crate::browser::window::hide_widget(&app, &label);
}

#[tauri::command]
pub fn native_set_window_title(app: tauri::AppHandle, title: String) {
    crate::browser::window::set_title(&app, &title);
}

#[tauri::command]
pub fn native_start_dragging(app: tauri::AppHandle) {
    crate::browser::window::start_dragging(&app);
}

#[tauri::command]
pub fn native_title_changed(app: tauri::AppHandle, tab_id: String, title: String) {
    #[derive(serde::Serialize, Clone)]
    struct TitlePayload {
        tab_id: String,
        title: String,
    }
    use tauri::Emitter;
    let _ = app.emit("webview-title-changed", TitlePayload { tab_id, title });
}

#[tauri::command]
pub fn native_favicon_changed(app: tauri::AppHandle, tab_id: String, favicon: String) {
    #[derive(serde::Serialize, Clone)]
    struct FaviconPayload {
        tab_id: String,
        favicon: String,
    }
    use tauri::Emitter;
    let _ = app.emit(
        "webview-favicon-changed",
        FaviconPayload { tab_id, favicon },
    );
}

#[tauri::command]
pub fn native_context_menu(
    _app: tauri::AppHandle,
    window: String,
    href: String,
    src: String,
    selection: String,
) {
    log::debug!(
        "Context menu: window={}, href={}, src={}, selection={}",
        window,
        href,
        src,
        selection
    );
}

#[tauri::command]
pub fn native_url_changed(app: tauri::AppHandle, tab_id: String, url: String) {
    #[derive(serde::Serialize, Clone)]
    #[allow(non_snake_case)]
    struct UrlPayload {
        tabId: String,
        url: String,
    }
    use tauri::Emitter;
    let _ = app.emit("webview-url-changed", UrlPayload { tabId: tab_id, url });
}

#[tauri::command]
pub fn native_set_zoom(
    app: tauri::AppHandle,
    tab_id: String,
    zoom_factor: f64,
    tab_manager: State<'_, TabManager>,
) -> Result<(), String> {
    if let Some(win) = app
        .get_window("main")
        .or_else(|| app.windows().into_values().next())
    {
        tab_manager.set_zoom(&win, &tab_id, zoom_factor)?;
    }
    Ok(())
}

#[tauri::command]
pub fn native_open_new_tab(app: tauri::AppHandle, url: String) {
    #[derive(serde::Serialize, Clone)]
    struct NewTabPayload {
        url: String,
    }
    use tauri::Emitter;
    let _ = app.emit("open-new-tab", NewTabPayload { url });
}

#[tauri::command]
pub fn native_open_path(path: String) -> Result<(), String> {
    crate::browser::window::open_path(&path)
}

#[tauri::command]
pub fn native_show_in_folder(path: String) -> Result<(), String> {
    crate::browser::window::show_in_folder(&path)
}

#[tauri::command]
pub fn native_get_downloads_dir() -> String {
    crate::browser::window::get_downloads_dir()
}

#[tauri::command]
pub fn self_destruct(app: tauri::AppHandle) {
    crate::security::self_destruct::execute(&app);
}
