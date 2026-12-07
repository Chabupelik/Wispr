pub mod loopback;
pub mod upstream;
pub mod wisp;

use loopback::{LoopbackProxyServer, ProxyMode};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::Emitter;
use wisp::WispClient;
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
struct TunnelCredentials {
    wisp_base_url: String,
    jwt_token: String,
    wisp_enc_key: [u8; 32],
    wisp_mac_key: [u8; 32],
}

#[derive(Clone)]
pub struct TunnelManager {
    pub proxy_server: Arc<Mutex<Option<LoopbackProxyServer>>>,
    credentials: Arc<Mutex<Option<TunnelCredentials>>>,
    generation: Arc<AtomicU64>,
    supervisor: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ProxyConnectionInfo {
    pub local_port: u16,
    pub session_secret: String,
    pub is_active: bool,
}

impl Default for TunnelManager {
    fn default() -> Self {
        Self::new()
    }
}

fn format_wisp_url(wisp_base_url: &str, jwt_token: &str) -> String {
    if wisp_base_url.ends_with('/') {
        format!("{}{}", wisp_base_url, urlencoding::encode(jwt_token))
    } else {
        format!("{}/{}", wisp_base_url, urlencoding::encode(jwt_token))
    }
}

impl TunnelManager {
    pub fn new() -> Self {
        Self {
            proxy_server: Arc::new(Mutex::new(None)),
            credentials: Arc::new(Mutex::new(None)),
            generation: Arc::new(AtomicU64::new(0)),
            supervisor: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn init_global_proxy_listener(
        &self,
        listener: tokio::net::TcpListener,
    ) -> Result<(), String> {
        let server = LoopbackProxyServer::from_listener(listener)?;
        let mut guard = self.proxy_server.lock();
        if let Some(old) = guard.take() {
            old.shutdown();
        }
        *guard = Some(server);
        Ok(())
    }

    pub async fn init_global_proxy(&self, proxy_port: u16) -> Result<(), String> {
        let server = LoopbackProxyServer::start(proxy_port).await?;
        let mut guard = self.proxy_server.lock();
        if let Some(old) = guard.take() {
            old.shutdown();
        }
        *guard = Some(server);
        Ok(())
    }

    pub fn update_token(&self, new_token: &str) {
        let mut creds = self.credentials.lock();
        if let Some(c) = creds.as_mut() {
            c.jwt_token.zeroize();
            c.jwt_token = new_token.to_string();
        }
    }

    pub async fn start_with_keys(
        &self,
        app: Option<tauri::AppHandle>,
        wisp_base_url: &str,
        jwt_token: &str,
        wisp_enc_key: [u8; 32],
        wisp_mac_key: [u8; 32],
    ) -> Result<ProxyConnectionInfo, String> {
        let my_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut sup = self.supervisor.lock();
            if let Some(handle) = sup.take() {
                handle.abort();
            }
        }

        {
            let mut creds = self.credentials.lock();
            *creds = Some(TunnelCredentials {
                wisp_base_url: wisp_base_url.to_string(),
                jwt_token: jwt_token.to_string(),
                wisp_enc_key,
                wisp_mac_key,
            });
        }

        let formatted_url = format_wisp_url(wisp_base_url, jwt_token);
        log::info!("[TUNNEL] Connecting to WISP: {}", wisp_base_url);

        let wisp_client = WispClient::connect(&formatted_url, &wisp_enc_key, &wisp_mac_key)
            .await
            .map_err(|e| {
                log::error!("[TUNNEL] WispClient::connect() failed: {}", e);
                e.to_string()
            })?;

        if self.generation.load(Ordering::SeqCst) != my_gen {
            wisp_client.close();
            return Err("Запуск туннеля отменён".to_string());
        }

        log::info!("[TUNNEL] WispClient::connect() success");

        let port = {
            let guard = self.proxy_server.lock();
            if let Some(server) = guard.as_ref() {
                {
                    let mut wisp_guard = server.wisp_client.lock();
                    if let Some(old) = wisp_guard.take() {
                        old.close();
                    }
                    *wisp_guard = Some(wisp_client.clone());
                }
                server.set_mode(ProxyMode::Tunnel);
                server.port
            } else {
                wisp_client.close();
                return Err("Глобальный прокси не инициализирован!".to_string());
            }
        };

        let supervisor_handle = self.spawn_reconnect_supervisor(my_gen, wisp_client, app);
        {
            let mut sup = self.supervisor.lock();
            *sup = Some(supervisor_handle);
        }

        Ok(ProxyConnectionInfo {
            local_port: port,
            session_secret: "unused".to_string(),
            is_active: true,
        })
    }

    fn spawn_reconnect_supervisor(
        &self,
        my_gen: u64,
        initial_client: WispClient,
        app: Option<tauri::AppHandle>,
    ) -> tokio::task::JoinHandle<()> {
        let proxy_server = self.proxy_server.clone();
        let credentials = self.credentials.clone();
        let generation = self.generation.clone();

        tokio::spawn(async move {
            let mut current_client = initial_client;
            const BACKOFF_MS: &[u64] = &[300, 800, 1500, 3000, 5000];

            loop {
                current_client.wait_dead().await;

                if generation.load(Ordering::SeqCst) != my_gen {
                    break;
                }

                // Ensure old dead client is cleared while keeping ProxyMode::Tunnel (killswitch!)
                {
                    let guard = proxy_server.lock();
                    if let Some(server) = guard.as_ref() {
                        if *server.mode.lock() != ProxyMode::Tunnel {
                            break;
                        }
                        let mut wisp_guard = server.wisp_client.lock();
                        if let Some(c) = wisp_guard.as_ref() {
                            if !c.is_alive() {
                                *wisp_guard = None;
                            }
                        }
                    } else {
                        break;
                    }
                }

                log::warn!("[TUNNEL] Соединение WISP потеряно, запускаем авто-переподключение...");
                if let Some(ref handle) = app {
                    let _ = handle.emit("tunnel-status", "reconnecting");
                }

                let mut attempt = 0usize;
                let next_client = loop {
                    if generation.load(Ordering::SeqCst) != my_gen {
                        return;
                    }

                    let creds_opt = credentials.lock().clone();
                    let Some(creds) = creds_opt else {
                        return;
                    };
                    let url = format_wisp_url(&creds.wisp_base_url, &creds.jwt_token);

                    match WispClient::connect(&url, &creds.wisp_enc_key, &creds.wisp_mac_key).await
                    {
                        Ok(client) => break client,
                        Err(e) if e.is_auth_rejected() => {
                            log::error!("[TUNNEL] Авторизация WISP отклонена: {}", e);
                            if let Some(ref handle) = app {
                                let _ = handle.emit("tunnel-auth-error", e.to_string());
                            }
                            return;
                        }
                        Err(e) => {
                            let delay_ms = BACKOFF_MS[attempt.min(BACKOFF_MS.len() - 1)];
                            attempt = attempt.saturating_add(1);
                            log::warn!(
                                "[TUNNEL] Повторное подключение WISP не удалось (попытка {}, ждём {}мс): {}",
                                attempt,
                                delay_ms,
                                e
                            );
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        }
                    }
                };

                if generation.load(Ordering::SeqCst) != my_gen {
                    next_client.close();
                    break;
                }

                {
                    let guard = proxy_server.lock();
                    if let Some(server) = guard.as_ref() {
                        if *server.mode.lock() != ProxyMode::Tunnel {
                            next_client.close();
                            break;
                        }
                        let mut wisp_guard = server.wisp_client.lock();
                        *wisp_guard = Some(next_client.clone());
                    } else {
                        next_client.close();
                        break;
                    }
                }

                log::info!("[TUNNEL] WISP туннель автоматически восстановлен");
                if let Some(ref handle) = app {
                    let _ = handle.emit("tunnel-status", "connected");
                }
                current_client = next_client;
            }
        })
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        {
            let mut sup = self.supervisor.lock();
            if let Some(handle) = sup.take() {
                handle.abort();
            }
        }
        {
            let mut creds = self.credentials.lock();
            *creds = None;
        }
        let guard = self.proxy_server.lock();
        if let Some(server) = guard.as_ref() {
            server.set_mode(ProxyMode::Transparent);
            let mut wisp_guard = server.wisp_client.lock();
            if let Some(client) = wisp_guard.take() {
                client.close();
            }
        }
    }

    pub fn shutdown(&self) {
        self.stop();
        let mut guard = self.proxy_server.lock();
        if let Some(server) = guard.take() {
            server.shutdown();
        }
    }

    pub fn get_info(&self) -> Option<ProxyConnectionInfo> {
        let guard = self.proxy_server.lock();
        if let Some(server) = guard.as_ref() {
            let mode = {
                let mode_guard = server.mode.lock();
                *mode_guard
            };
            if mode == ProxyMode::Tunnel {
                return Some(ProxyConnectionInfo {
                    local_port: server.port,
                    session_secret: "unused".to_string(),
                    is_active: true,
                });
            }
        }
        None
    }
}
