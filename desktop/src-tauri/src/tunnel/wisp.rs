use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use bytes::{Buf, Bytes};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use parking_lot::{Mutex as SyncMutex, RwLock as SyncRwLock};
use rand::{rngs::StdRng, Rng, SeedableRng};
use sha2::Sha256;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Notify};
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::protocol::{Message, WebSocketConfig};
use url::Url;
use zeroize::Zeroizing;

pub const WISP_TYPE_CONNECT: u8 = 0x01;
pub const WISP_TYPE_DATA: u8 = 0x02;
pub const WISP_TYPE_CONTINUE: u8 = 0x03;
pub const WISP_TYPE_CLOSE: u8 = 0x04;
pub const WISP_STREAM_TCP: u8 = 0x01;

const RX_STREAM_WINDOW: u32 = 256;
const RX_CONTINUE_THRESHOLD: u32 = 64;
const RX_CHANNEL_CAPACITY: usize = 384;
const TX_STREAM_QUEUE_CAP: usize = 32;
const MAX_WISP_DATA_CHUNK: usize = 16384;
const DEFAULT_SEND_CREDITS: u32 = 128;
const MAX_BATCH_FRAMES: usize = 32;
const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
const WS_PING_INTERVAL: Duration = Duration::from_secs(15);
const WS_PONG_TIMEOUT: Duration = Duration::from_secs(35);

#[derive(Debug, Clone)]
pub enum WispConnectError {
    AuthRejected(String),
    Transient(String),
}

impl std::fmt::Display for WispConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WispConnectError::AuthRejected(msg) | WispConnectError::Transient(msg) => {
                write!(f, "{}", msg)
            }
        }
    }
}

impl WispConnectError {
    pub fn is_auth_rejected(&self) -> bool {
        matches!(self, WispConnectError::AuthRejected(_))
    }
}

enum CtrlFrame {
    Continue {
        stream_id: u32,
        credits: u32,
    },
    Connect {
        stream_id: u32,
        port: u16,
        host: String,
    },
    Close {
        stream_id: u32,
        reason: u8,
    },
}

struct TxStreamState {
    tx_queue: VecDeque<Bytes>,
    send_credits: u32,
    in_active_ring: bool,
    close_pending: Option<u8>,
    remote_closed: bool,
    write_waker: Option<Waker>,
}

struct SchedulerInner {
    alive: bool,
    max_send_credits: u32,
    ctrl_queue: VecDeque<CtrlFrame>,
    active_ring: VecDeque<u32>,
    streams: HashMap<u32, TxStreamState>,
}

struct SharedState {
    rx_streams: SyncRwLock<HashMap<u32, mpsc::Sender<Bytes>>>,
    scheduler: SyncMutex<SchedulerInner>,
    tx_notify: Notify,
    alive: AtomicBool,
    dead_notify: Notify,
}

impl SharedState {
    fn teardown(&self) {
        let was_alive = self.alive.swap(false, Ordering::SeqCst);
        {
            let mut rx = self.rx_streams.write();
            rx.clear();
        }
        {
            let mut inner = self.scheduler.lock();
            inner.alive = false;
            inner.ctrl_queue.clear();
            inner.active_ring.clear();
            for stream in inner.streams.values_mut() {
                stream.remote_closed = true;
                stream.tx_queue.clear();
                if let Some(waker) = stream.write_waker.take() {
                    waker.wake();
                }
            }
            inner.streams.clear();
        }
        self.tx_notify.notify_waiters();
        if was_alive {
            self.dead_notify.notify_waiters();
        }
    }
}

#[derive(Clone)]
pub struct WispClient {
    shared: Arc<SharedState>,
    next_stream_id: Arc<AtomicU32>,
}

fn encrypt_wisp_packet<R: Rng>(
    cipher: &Aes256Gcm,
    rng: &mut R,
    packet_type: u8,
    stream_id: u32,
    payload: &[u8],
) -> Result<Message, String> {
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);

    let mut out = Vec::with_capacity(12 + 5 + payload.len() + 16);
    out.extend_from_slice(&nonce_bytes);
    out.push(packet_type);
    out.extend_from_slice(&stream_id.to_le_bytes());
    out.extend_from_slice(payload);

    let tag = cipher
        .encrypt_in_place_detached(nonce, &[], &mut out[12..])
        .map_err(|e| format!("encrypt error: {:?}", e))?;
    out.extend_from_slice(tag.as_slice());

    Ok(Message::Binary(out.into()))
}

fn pop_next_outgoing_frame(shared: &SharedState) -> Option<(u8, u32, Bytes)> {
    let mut inner = shared.scheduler.lock();
    if !inner.alive {
        return None;
    }

    if let Some(ctrl) = inner.ctrl_queue.pop_front() {
        return match ctrl {
            CtrlFrame::Continue { stream_id, credits } => Some((
                WISP_TYPE_CONTINUE,
                stream_id,
                Bytes::copy_from_slice(&credits.to_le_bytes()),
            )),
            CtrlFrame::Connect {
                stream_id,
                port,
                host,
            } => {
                let mut payload = Vec::with_capacity(3 + host.len());
                payload.push(WISP_STREAM_TCP);
                payload.extend_from_slice(&port.to_le_bytes());
                payload.extend_from_slice(host.as_bytes());
                Some((WISP_TYPE_CONNECT, stream_id, Bytes::from(payload)))
            }
            CtrlFrame::Close { stream_id, reason } => Some((
                WISP_TYPE_CLOSE,
                stream_id,
                Bytes::copy_from_slice(&[reason]),
            )),
        };
    }

    while let Some(stream_id) = inner.active_ring.pop_front() {
        let mut waker_to_wake = None;
        let mut emit_data: Option<Bytes> = None;
        let mut emit_close: Option<u8> = None;
        let mut remove_stream = false;

        if let Some(stream) = inner.streams.get_mut(&stream_id) {
            stream.in_active_ring = false;

            if stream.remote_closed {
                waker_to_wake = stream.write_waker.take();
                remove_stream = true;
            } else if stream.send_credits == 0 {
                // Keep parked until CONTINUE replenishes send_credits
            } else if let Some(chunk) = stream.tx_queue.pop_front() {
                stream.send_credits -= 1;
                if stream.tx_queue.len() < TX_STREAM_QUEUE_CAP {
                    waker_to_wake = stream.write_waker.take();
                }
                if !stream.tx_queue.is_empty() && stream.send_credits > 0 {
                    stream.in_active_ring = true;
                    inner.active_ring.push_back(stream_id);
                } else if stream.tx_queue.is_empty() {
                    if let Some(reason) = stream.close_pending.take() {
                        inner
                            .ctrl_queue
                            .push_back(CtrlFrame::Close { stream_id, reason });
                        remove_stream = true;
                    }
                }
                emit_data = Some(chunk);
            } else if let Some(reason) = stream.close_pending.take() {
                emit_close = Some(reason);
                remove_stream = true;
            }
        }

        if remove_stream {
            inner.streams.remove(&stream_id);
        }

        if let Some(waker) = waker_to_wake {
            waker.wake();
        }

        if let Some(chunk) = emit_data {
            return Some((WISP_TYPE_DATA, stream_id, chunk));
        }
        if let Some(reason) = emit_close {
            return Some((
                WISP_TYPE_CLOSE,
                stream_id,
                Bytes::copy_from_slice(&[reason]),
            ));
        }
    }

    None
}

async fn read_http_proxy_response(stream: &mut TcpStream) -> Result<(), String> {
    let mut buf = [0u8; 8192];
    let mut read_len = 0;

    loop {
        if read_len >= buf.len() {
            return Err("Ответ прокси превышает 8KB".to_string());
        }
        let n = stream
            .read(&mut buf[read_len..])
            .await
            .map_err(|e| format!("Ошибка чтения ответа прокси: {}", e))?;
        if n == 0 {
            return Err(format!(
                "Прокси закрыл соединение до ответа (прочитано {} байт)",
                read_len
            ));
        }
        read_len += n;
        if buf[..read_len].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }

    let response = String::from_utf8_lossy(&buf[..read_len]);
    let status_line = response.lines().next().unwrap_or("");
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return Err(format!("Прокси вернул ошибку: {}", status_line));
    }

    Ok(())
}

impl WispClient {
    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::SeqCst)
    }

    pub async fn wait_dead(&self) {
        while self.is_alive() {
            self.shared.dead_notify.notified().await;
        }
    }

    pub fn close(&self) {
        self.shared.teardown();
    }

    pub async fn connect(
        wisp_url: &str,
        wisp_enc_key: &[u8; 32],
        wisp_mac_key: &[u8; 32],
    ) -> Result<Self, WispConnectError> {
        let parsed_url = Url::parse(wisp_url).map_err(|e| {
            log::error!("[WISP] Некорректный URL: {}", e);
            WispConnectError::Transient(format!("Некорректный WISP URL: {}", e))
        })?;
        let host = parsed_url
            .host_str()
            .ok_or_else(|| {
                log::error!("[WISP] Отсутствует хост в URL");
                WispConnectError::Transient("Отсутствует хост в WISP URL".to_string())
            })?
            .to_string();
        let port = parsed_url.port_or_known_default().unwrap_or(443);
        log::info!("[WISP] Целевой хост: {}:{}", host, port);

        let upstream_proxy = option_env!("VITE_UPSTREAM_PROXY").unwrap_or("").to_string();

        let tcp_stream = if !upstream_proxy.is_empty() {
            let proxy_url = Url::parse(&upstream_proxy).map_err(|e| {
                log::error!("[WISP] Некорректный VITE_UPSTREAM_PROXY: {}", e);
                WispConnectError::Transient(format!("Некорректный VITE_UPSTREAM_PROXY: {}", e))
            })?;
            let proxy_host = proxy_url.host_str().ok_or_else(|| {
                log::error!("[WISP] Отсутствует хост в прокси URL");
                WispConnectError::Transient("Отсутствует хост в прокси".to_string())
            })?;
            let proxy_port = proxy_url.port_or_known_default().unwrap_or(3128);

            log::info!(
                "[WISP] Подключаемся к прокси {}:{}...",
                proxy_host,
                proxy_port
            );
            let mut stream = tokio::time::timeout(TCP_CONNECT_TIMEOUT, async {
                match TcpStream::connect((proxy_host, proxy_port)).await {
                    Ok(s) => Ok(s),
                    Err(_) if proxy_host == "localhost" => {
                        TcpStream::connect(("127.0.0.1", proxy_port)).await
                    }
                    Err(e) => Err(e),
                }
            })
            .await
            .map_err(|_| {
                WispConnectError::Transient(format!(
                    "Таймаут подключения к прокси {}:{}",
                    proxy_host, proxy_port
                ))
            })?
            .map_err(|e| {
                log::error!(
                    "[WISP] TCP-соединение с прокси {}:{} failed: {}",
                    proxy_host,
                    proxy_port,
                    e
                );
                WispConnectError::Transient(format!(
                    "Не удалось подключиться к прокси {}:{}: {}",
                    proxy_host, proxy_port, e
                ))
            })?;

            let _ = stream.set_nodelay(true);

            let connect_req = format!(
                "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n\r\n",
                host, port, host, port
            );
            tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
                stream
                    .write_all(connect_req.as_bytes())
                    .await
                    .map_err(|e| format!("Ошибка отправки CONNECT: {}", e))?;
                read_http_proxy_response(&mut stream).await
            })
            .await
            .map_err(|_| WispConnectError::Transient("Таймаут CONNECT ответа прокси".to_string()))?
            .map_err(|e| {
                log::error!("[WISP] Ошибка прокси CONNECT: {}", e);
                WispConnectError::Transient(e)
            })?;

            stream
        } else {
            let stream = tokio::time::timeout(
                TCP_CONNECT_TIMEOUT,
                TcpStream::connect((host.as_str(), port)),
            )
            .await
            .map_err(|_| {
                WispConnectError::Transient(format!("Таймаут прямого TCP к {}:{}", host, port))
            })?
            .map_err(|e| {
                log::error!("[WISP] Прямое TCP к {}:{} failed: {}", host, port, e);
                WispConnectError::Transient(format!(
                    "Не удалось подключиться к WISP хосту напрямую {}:{}: {}",
                    host, port, e
                ))
            })?;

            let _ = stream.set_nodelay(true);
            stream
        };

        let token = parsed_url.path().trim_start_matches("/v1/live/");
        let timestamp = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs().to_string(),
            Err(_) => "0".to_string(),
        };

        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(wisp_mac_key)
            .map_err(|e| WispConnectError::Transient(format!("HMAC init error: {}", e)))?;
        mac.update(token.as_bytes());
        mac.update(b":");
        mac.update(timestamp.as_bytes());
        let sig_bytes = mac.finalize().into_bytes();
        let mut signature = String::with_capacity(sig_bytes.len() * 2);
        for b in sig_bytes.iter() {
            use std::fmt::Write;
            let _ = write!(signature, "{:02x}", b);
        }

        let request = Request::builder()
            .uri(wisp_url)
            .header("Host", host.as_str())
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header(
                "Sec-WebSocket-Key",
                tokio_tungstenite::tungstenite::handshake::client::generate_key(),
            )
            .header("X-Wisp-Timestamp", &timestamp)
            .header("X-Wisp-Signature", &signature)
            .body(())
            .map_err(|e| {
                WispConnectError::Transient(format!("Ошибка формирования WebSocket запроса: {}", e))
            })?;

        let mut builder = native_tls::TlsConnector::builder();
        builder.danger_accept_invalid_certs(true);
        builder.danger_accept_invalid_hostnames(true);
        let connector = builder.build().map_err(|e| {
            log::error!("[WISP] Ошибка создания TLS коннектора: {}", e);
            WispConnectError::Transient(format!("Ошибка создания TLS коннектора: {}", e))
        })?;

        let ws_config = WebSocketConfig::default()
            .write_buffer_size(64 * 1024)
            .max_write_buffer_size(2 * 1024 * 1024)
            .max_message_size(Some(16 * 1024 * 1024))
            .max_frame_size(Some(16 * 1024 * 1024));

        log::info!(
            "[WISP] Выполняем WebSocket handshake к {}:{}...",
            host,
            port
        );
        let (ws_stream, ws_response) = tokio::time::timeout(
            HANDSHAKE_TIMEOUT,
            tokio_tungstenite::client_async_tls_with_config(
                request,
                tcp_stream,
                Some(ws_config),
                Some(tokio_tungstenite::Connector::NativeTls(connector)),
            ),
        )
        .await
        .map_err(|_| {
            log::error!("[WISP] WebSocket handshake timeout");
            WispConnectError::Transient("Таймаут WebSocket handshake".to_string())
        })?
        .map_err(|e| {
            log::error!("[WISP] WebSocket handshake failed: {}", e);
            if let tokio_tungstenite::tungstenite::Error::Http(resp) = &e {
                let status = resp.status().as_u16();
                if status == 401 || status == 403 {
                    return WispConnectError::AuthRejected(format!(
                        "WISP отклонил авторизацию (HTTP {})",
                        status
                    ));
                }
            }
            WispConnectError::Transient(format!("Не удалось выполнить WebSocket handshake: {}", e))
        })?;
        log::info!(
            "[WISP] WebSocket handshake success, status: {}",
            ws_response.status()
        );

        let (mut ws_sink, mut ws_source) = ws_stream.split();

        let key_bytes = Zeroizing::new(*wisp_enc_key);
        let aes_key = Key::<Aes256Gcm>::from_slice(&*key_bytes);

        let mut initial_ctrl = VecDeque::new();
        // Announce per-stream receive window so server enforces per-stream RX flow control
        initial_ctrl.push_back(CtrlFrame::Continue {
            stream_id: 0,
            credits: RX_STREAM_WINDOW,
        });

        let shared = Arc::new(SharedState {
            rx_streams: SyncRwLock::new(HashMap::new()),
            scheduler: SyncMutex::new(SchedulerInner {
                alive: true,
                max_send_credits: DEFAULT_SEND_CREDITS,
                ctrl_queue: initial_ctrl,
                active_ring: VecDeque::new(),
                streams: HashMap::new(),
            }),
            tx_notify: Notify::new(),
            alive: AtomicBool::new(true),
            dead_notify: Notify::new(),
        });

        let shared_tx = shared.clone();
        let cipher_tx = Aes256Gcm::new(aes_key);
        tokio::spawn(async move {
            let mut rng = StdRng::from_entropy();
            let mut ping_interval = tokio::time::interval(WS_PING_INTERVAL);
            ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Skip immediate initial tick
            ping_interval.tick().await;

            loop {
                if !shared_tx.alive.load(Ordering::SeqCst) {
                    break;
                }

                let mut batch_count = 0;
                let mut send_err = false;
                while batch_count < MAX_BATCH_FRAMES {
                    let Some((pkt_type, stream_id, payload)) = pop_next_outgoing_frame(&shared_tx)
                    else {
                        break;
                    };
                    match encrypt_wisp_packet(&cipher_tx, &mut rng, pkt_type, stream_id, &payload) {
                        Ok(msg) => {
                            if ws_sink.feed(msg).await.is_err() {
                                send_err = true;
                                break;
                            }
                            batch_count += 1;
                        }
                        Err(e) => {
                            log::error!("[WISP] Ошибка шифрования: {}", e);
                        }
                    }
                }

                if send_err {
                    break;
                }

                if batch_count > 0 {
                    if ws_sink.flush().await.is_err() {
                        break;
                    }
                    // Immediately check if more frames queued while flushing
                    continue;
                }

                let notified = shared_tx.tx_notify.notified();
                tokio::pin!(notified);
                // Re-check queue after creating `notified` future to avoid lost wakeup
                {
                    let inner = shared_tx.scheduler.lock();
                    if !inner.alive {
                        break;
                    }
                    if !inner.ctrl_queue.is_empty() || !inner.active_ring.is_empty() {
                        continue;
                    }
                }

                tokio::select! {
                    _ = &mut notified => {}
                    _ = ping_interval.tick() => {
                        if ws_sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                            break;
                        }
                    }
                }
            }

            let _ = ws_sink.send(Message::Close(None)).await;
            shared_tx.teardown();
            log::warn!("[WISP] WebSocket sender task completed");
        });

        let shared_rx = shared.clone();
        let cipher_rx = Aes256Gcm::new(aes_key);
        tokio::spawn(async move {
            loop {
                let next_res = tokio::time::timeout(WS_PONG_TIMEOUT, ws_source.next()).await;
                let msg = match next_res {
                    Ok(Some(Ok(m))) => m,
                    Ok(Some(Err(e))) => {
                        log::warn!("[WISP] Ошибка чтения WebSocket: {}", e);
                        break;
                    }
                    Ok(None) => {
                        log::info!("[WISP] WebSocket закрыт сервером");
                        break;
                    }
                    Err(_) => {
                        log::warn!(
                            "[WISP] WebSocket таймаут неактивности ({}с)",
                            WS_PONG_TIMEOUT.as_secs()
                        );
                        break;
                    }
                };

                match msg {
                    Message::Binary(data) => {
                        if data.len() < 33 {
                            continue;
                        }
                        let nonce = Nonce::from_slice(&data[0..12]);
                        let mut plaintext_buf = data[12..].to_vec();
                        if let Err(e) = cipher_rx.decrypt_in_place(nonce, &[], &mut plaintext_buf) {
                            log::error!("[WISP] Ошибка расшифровки: {:?}", e);
                            continue;
                        }

                        if plaintext_buf.len() < 5 {
                            continue;
                        }

                        let packet_type = plaintext_buf[0];
                        let stream_id = u32::from_le_bytes([
                            plaintext_buf[1],
                            plaintext_buf[2],
                            plaintext_buf[3],
                            plaintext_buf[4],
                        ]);
                        let mut plaintext = Bytes::from(plaintext_buf);
                        let payload = plaintext.split_off(5);

                        match packet_type {
                            WISP_TYPE_DATA => {
                                let ch_opt = {
                                    let rx = shared_rx.rx_streams.read();
                                    rx.get(&stream_id).cloned()
                                };
                                if let Some(ch) = ch_opt {
                                    match ch.try_send(payload) {
                                        Ok(()) => {}
                                        Err(mpsc::error::TrySendError::Closed(_)) => {
                                            shared_rx.rx_streams.write().remove(&stream_id);
                                        }
                                        Err(mpsc::error::TrySendError::Full(_)) => {
                                            // Safety valve: close only this stalled stream rather than blocking the multiplexed tunnel
                                            log::warn!("[WISP] Переполнение RX буфера стрима {}, закрываем стрим", stream_id);
                                            shared_rx.rx_streams.write().remove(&stream_id);
                                            let mut inner = shared_rx.scheduler.lock();
                                            if let Some(mut s) = inner.streams.remove(&stream_id) {
                                                s.remote_closed = true;
                                                if let Some(w) = s.write_waker.take() {
                                                    w.wake();
                                                }
                                            }
                                            inner.ctrl_queue.push_back(CtrlFrame::Close {
                                                stream_id,
                                                reason: 0x03,
                                            });
                                            drop(inner);
                                            shared_rx.tx_notify.notify_one();
                                        }
                                    }
                                }
                            }
                            WISP_TYPE_CONTINUE => {
                                if payload.len() >= 4 {
                                    let credits = u32::from_le_bytes([
                                        payload[0], payload[1], payload[2], payload[3],
                                    ]);
                                    let mut need_notify = false;
                                    let mut waker_to_wake = None;

                                    {
                                        let mut inner = shared_rx.scheduler.lock();
                                        if stream_id == 0 {
                                            inner.max_send_credits = credits.max(1);
                                        } else if let Some(s) = inner.streams.get_mut(&stream_id) {
                                            s.send_credits = credits;
                                            if s.send_credits > 0 {
                                                waker_to_wake = s.write_waker.take();
                                                if !s.tx_queue.is_empty() && !s.in_active_ring {
                                                    s.in_active_ring = true;
                                                    inner.active_ring.push_back(stream_id);
                                                    need_notify = true;
                                                }
                                            }
                                        }
                                    }

                                    if let Some(waker) = waker_to_wake {
                                        waker.wake();
                                    }
                                    if need_notify {
                                        shared_rx.tx_notify.notify_one();
                                    }
                                }
                            }
                            WISP_TYPE_CLOSE => {
                                {
                                    let mut rx = shared_rx.rx_streams.write();
                                    rx.remove(&stream_id);
                                }
                                let waker_to_wake = {
                                    let mut inner = shared_rx.scheduler.lock();
                                    if let Some(mut s) = inner.streams.remove(&stream_id) {
                                        s.remote_closed = true;
                                        s.write_waker.take()
                                    } else {
                                        None
                                    }
                                };
                                if let Some(waker) = waker_to_wake {
                                    waker.wake();
                                }
                            }
                            _ => {}
                        }
                    }
                    Message::Close(_) => {
                        log::info!("[WISP] Получен Close frame");
                        break;
                    }
                    Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Frame(_) => {}
                }
            }

            shared_rx.teardown();
            log::warn!("[WISP] WebSocket receiver task completed");
        });

        Ok(Self {
            shared,
            next_stream_id: Arc::new(AtomicU32::new(1)),
        })
    }

    pub async fn create_stream(&self, host: &str, port: u16) -> Result<WispStream, String> {
        let mut stream_id = self.next_stream_id.fetch_add(1, Ordering::Relaxed);
        if stream_id == 0 {
            stream_id = self.next_stream_id.fetch_add(1, Ordering::Relaxed);
        }

        let (data_tx, data_rx) = mpsc::channel::<Bytes>(RX_CHANNEL_CAPACITY);
        {
            let mut rx = self.shared.rx_streams.write();
            rx.insert(stream_id, data_tx);
        }

        {
            let mut inner = self.shared.scheduler.lock();
            if !inner.alive {
                drop(inner);
                self.shared.rx_streams.write().remove(&stream_id);
                return Err("WISP-соединение разорвано".to_string());
            }
            let max_credits = inner.max_send_credits;
            inner.streams.insert(
                stream_id,
                TxStreamState {
                    tx_queue: VecDeque::new(),
                    send_credits: max_credits,
                    in_active_ring: false,
                    close_pending: None,
                    remote_closed: false,
                    write_waker: None,
                },
            );
            inner.ctrl_queue.push_back(CtrlFrame::Connect {
                stream_id,
                port,
                host: host.to_string(),
            });
        }
        self.shared.tx_notify.notify_one();

        Ok(WispStream {
            stream_id,
            shared: self.shared.clone(),
            data_rx,
            current_chunk: None,
            consumed_since_continue: 0,
            closed: false,
        })
    }
}

pub struct WispStream {
    stream_id: u32,
    shared: Arc<SharedState>,
    data_rx: mpsc::Receiver<Bytes>,
    current_chunk: Option<Bytes>,
    consumed_since_continue: u32,
    closed: bool,
}

impl WispStream {
    fn close_stream_tx(&mut self, discard_pending: bool, remove_rx: bool) {
        if remove_rx {
            let mut rx = self.shared.rx_streams.write();
            rx.remove(&self.stream_id);
        }

        if self.closed {
            return;
        }
        self.closed = true;

        let mut need_notify = false;
        {
            let mut inner = self.shared.scheduler.lock();
            if inner.alive {
                if discard_pending {
                    inner.streams.remove(&self.stream_id);
                    inner.ctrl_queue.push_back(CtrlFrame::Close {
                        stream_id: self.stream_id,
                        reason: 0x02,
                    });
                    need_notify = true;
                } else if let Some(s) = inner.streams.get_mut(&self.stream_id) {
                    if s.tx_queue.is_empty() {
                        inner.streams.remove(&self.stream_id);
                        inner.ctrl_queue.push_back(CtrlFrame::Close {
                            stream_id: self.stream_id,
                            reason: 0x02,
                        });
                        need_notify = true;
                    } else {
                        s.close_pending = Some(0x02);
                        if !s.in_active_ring && s.send_credits > 0 {
                            s.in_active_ring = true;
                            inner.active_ring.push_back(self.stream_id);
                            need_notify = true;
                        }
                    }
                }
            }
        }
        if need_notify {
            self.shared.tx_notify.notify_one();
        }
    }
}

impl Drop for WispStream {
    fn drop(&mut self) {
        self.close_stream_tx(true, true);
    }
}

impl tokio::io::AsyncRead for WispStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if buf.remaining() == 0 {
            return std::task::Poll::Ready(Ok(()));
        }

        loop {
            if let Some(ref mut chunk) = self.current_chunk {
                if !chunk.is_empty() {
                    let to_read = std::cmp::min(buf.remaining(), chunk.len());
                    buf.put_slice(&chunk[..to_read]);
                    chunk.advance(to_read);
                    if chunk.is_empty() {
                        self.current_chunk = None;
                    }
                    return std::task::Poll::Ready(Ok(()));
                }
                self.current_chunk = None;
            }

            match self.data_rx.poll_recv(cx) {
                std::task::Poll::Ready(Some(mut data)) => {
                    self.consumed_since_continue += 1;
                    if self.consumed_since_continue >= RX_CONTINUE_THRESHOLD {
                        let credits = self.consumed_since_continue;
                        self.consumed_since_continue = 0;
                        let mut notify = false;
                        {
                            let mut inner = self.shared.scheduler.lock();
                            if inner.alive {
                                inner.ctrl_queue.push_back(CtrlFrame::Continue {
                                    stream_id: self.stream_id,
                                    credits,
                                });
                                notify = true;
                            }
                        }
                        if notify {
                            self.shared.tx_notify.notify_one();
                        }
                    }

                    if data.is_empty() {
                        continue;
                    }

                    let to_read = std::cmp::min(buf.remaining(), data.len());
                    buf.put_slice(&data[..to_read]);
                    if to_read < data.len() {
                        data.advance(to_read);
                        self.current_chunk = Some(data);
                    }
                    return std::task::Poll::Ready(Ok(()));
                }
                std::task::Poll::Ready(None) => return std::task::Poll::Ready(Ok(())),
                std::task::Poll::Pending => return std::task::Poll::Pending,
            }
        }
    }
}

impl tokio::io::AsyncWrite for WispStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<Result<usize, std::io::Error>> {
        if buf.is_empty() {
            return std::task::Poll::Ready(Ok(0));
        }

        let chunk_len = buf.len().min(MAX_WISP_DATA_CHUNK);
        let mut need_notify = false;
        let result;

        {
            let mut inner = self.shared.scheduler.lock();
            if !inner.alive {
                return std::task::Poll::Ready(Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "WISP connection closed",
                )));
            }

            let stream_id = self.stream_id;
            let mut should_enqueue_ring = false;
            if let Some(stream) = inner.streams.get_mut(&stream_id) {
                if stream.remote_closed || stream.close_pending.is_some() {
                    return std::task::Poll::Ready(Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "WISP stream closed",
                    )));
                }

                if stream.tx_queue.len() < TX_STREAM_QUEUE_CAP {
                    stream
                        .tx_queue
                        .push_back(Bytes::copy_from_slice(&buf[..chunk_len]));
                    if !stream.in_active_ring && stream.send_credits > 0 {
                        stream.in_active_ring = true;
                        should_enqueue_ring = true;
                        need_notify = true;
                    }
                    result = std::task::Poll::Ready(Ok(chunk_len));
                } else {
                    stream.write_waker = Some(cx.waker().clone());
                    result = std::task::Poll::Pending;
                }
            } else {
                return std::task::Poll::Ready(Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "WISP stream not found",
                )));
            }

            if should_enqueue_ring {
                inner.active_ring.push_back(stream_id);
            }
        }

        if need_notify {
            self.shared.tx_notify.notify_one();
        }
        result
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        if !self.shared.alive.load(Ordering::SeqCst) {
            return std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "WISP connection closed",
            )));
        }
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        self.close_stream_tx(false, false);
        std::task::Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::Pin;
    use std::sync::atomic::AtomicBool;
    use std::task::{Context, Poll, Wake};
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    struct FlagWaker(Arc<AtomicBool>);
    impl Wake for FlagWaker {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    fn make_test_client() -> WispClient {
        let shared = Arc::new(SharedState {
            rx_streams: SyncRwLock::new(HashMap::new()),
            scheduler: SyncMutex::new(SchedulerInner {
                alive: true,
                max_send_credits: 4,
                ctrl_queue: VecDeque::new(),
                active_ring: VecDeque::new(),
                streams: HashMap::new(),
            }),
            tx_notify: Notify::new(),
            alive: AtomicBool::new(true),
            dead_notify: Notify::new(),
        });
        WispClient {
            shared,
            next_stream_id: Arc::new(AtomicU32::new(1)),
        }
    }

    #[test]
    fn encrypt_and_decrypt_roundtrip() {
        let key_bytes = [0x42u8; 32];
        let aes_key = *Key::<Aes256Gcm>::from_slice(&key_bytes);
        let cipher = Aes256Gcm::new(&aes_key);
        let mut rng = StdRng::from_entropy();

        let payload = b"hello-rust-wisp-packet";
        let msg = encrypt_wisp_packet(&cipher, &mut rng, WISP_TYPE_DATA, 99, payload).unwrap();
        let Message::Binary(raw) = msg else {
            panic!("expected binary")
        };
        assert_eq!(raw.len(), 12 + 5 + payload.len() + 16);

        let nonce = Nonce::from_slice(&raw[0..12]);
        let mut pt = raw[12..].to_vec();
        cipher.decrypt_in_place(nonce, &[], &mut pt).unwrap();
        assert_eq!(pt[0], WISP_TYPE_DATA);
        assert_eq!(u32::from_le_bytes([pt[1], pt[2], pt[3], pt[4]]), 99);
        assert_eq!(&pt[5..], payload);
    }

    #[tokio::test]
    async fn fair_scheduling_and_backpressure_waker() {
        let client = make_test_client();
        let mut s1 = client.create_stream("a.com", 443).await.unwrap();
        let mut s2 = client.create_stream("b.com", 443).await.unwrap();

        // Drain initial CONNECT frames
        let c1 = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(c1.0, WISP_TYPE_CONNECT);
        let c2 = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(c2.0, WISP_TYPE_CONNECT);

        let woken = Arc::new(AtomicBool::new(false));
        let waker = Waker::from(Arc::new(FlagWaker(woken.clone())));
        let mut cx = Context::from_waker(&waker);

        // Fill s1 tx_queue to TX_STREAM_QUEUE_CAP
        for i in 0..TX_STREAM_QUEUE_CAP {
            let data = format!("s1-{}", i);
            let res = Pin::new(&mut s1).poll_write(&mut cx, data.as_bytes());
            assert!(matches!(res, Poll::Ready(Ok(_))));
        }

        // Next write on s1 must return Pending and register waker
        let res = Pin::new(&mut s1).poll_write(&mut cx, b"s1-overflow");
        assert!(matches!(res, Poll::Pending));
        assert!(!woken.load(Ordering::SeqCst));

        // Write 1 packet on s2
        let res2 = Pin::new(&mut s2).poll_write(&mut cx, b"s2-0");
        assert!(matches!(res2, Poll::Ready(Ok(4))));

        // Pop 1st frame -> should be from s1, and should wake s1's waker!
        let f1 = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(f1.1, s1.stream_id);
        assert_eq!(&f1.2[..], b"s1-0");
        assert!(woken.load(Ordering::SeqCst));

        // Pop 2nd frame -> round-robin should pick s2!
        let f2 = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(f2.1, s2.stream_id);
        assert_eq!(&f2.2[..], b"s2-0");

        // Now s1 can enqueue again
        let res3 = Pin::new(&mut s1).poll_write(&mut cx, b"s1-overflow");
        assert!(matches!(res3, Poll::Ready(Ok(11))));
    }

    #[tokio::test]
    async fn read_handles_empty_chunk_sends_continue_and_drop_cleans_up() {
        let client = make_test_client();
        let mut stream = client.create_stream("c.com", 443).await.unwrap();
        let sid = stream.stream_id;
        // Drain CONNECT
        let _ = pop_next_outgoing_frame(&client.shared).unwrap();

        {
            let tx = client.shared.rx_streams.read().get(&sid).unwrap().clone();
            // Send an empty chunk followed by RX_CONTINUE_THRESHOLD real chunks
            tx.try_send(Bytes::new()).unwrap();
            for i in 0..RX_CONTINUE_THRESHOLD {
                tx.try_send(Bytes::from(vec![b'a' + (i as u8 % 26); 4]))
                    .unwrap();
            }
        }

        let woken = Arc::new(AtomicBool::new(false));
        let waker = Waker::from(Arc::new(FlagWaker(woken.clone())));
        let mut cx = Context::from_waker(&waker);

        let mut total_read = 0usize;
        let mut buf_arr = [0u8; 3]; // force partial reads across chunks
        while total_read < (RX_CONTINUE_THRESHOLD as usize) * 4 {
            let mut rbuf = ReadBuf::new(&mut buf_arr);
            match Pin::new(&mut stream).poll_read(&mut cx, &mut rbuf) {
                Poll::Ready(Ok(())) => {
                    let filled = rbuf.filled().len();
                    assert!(
                        filled > 0,
                        "poll_read must not return 0 bytes on empty chunk"
                    );
                    total_read += filled;
                }
                other => panic!("unexpected poll_read: {:?}", other),
            }
        }

        // Expect a CONTINUE frame replenishing RX_CONTINUE_THRESHOLD credits
        let cont = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(cont.0, WISP_TYPE_CONTINUE);
        assert_eq!(cont.1, sid);
        assert_eq!(
            u32::from_le_bytes([cont.2[0], cont.2[1], cont.2[2], cont.2[3]]),
            RX_CONTINUE_THRESHOLD
        );

        // Dropping stream must remove from rx_streams and enqueue CLOSE
        drop(stream);
        assert!(!client.shared.rx_streams.read().contains_key(&sid));
        let close_pkt = pop_next_outgoing_frame(&client.shared).unwrap();
        assert_eq!(close_pkt.0, WISP_TYPE_CLOSE);
        assert_eq!(close_pkt.1, sid);
    }

    #[tokio::test]
    async fn teardown_unblocks_readers_with_eof() {
        let client = make_test_client();
        let mut stream = client.create_stream("d.com", 443).await.unwrap();
        client.close();

        let woken = Arc::new(AtomicBool::new(false));
        let waker = Waker::from(Arc::new(FlagWaker(woken.clone())));
        let mut cx = Context::from_waker(&waker);
        let mut raw = [0u8; 16];
        let mut rbuf = ReadBuf::new(&mut raw);
        let poll = Pin::new(&mut stream).poll_read(&mut cx, &mut rbuf);
        assert!(matches!(poll, Poll::Ready(Ok(()))));
        assert_eq!(rbuf.filled().len(), 0);
    }
}
