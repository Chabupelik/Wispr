use parking_lot::Mutex as SyncMutex;
use std::net::SocketAddr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{lookup_host, TcpStream};
use tokio::sync::Mutex as AsyncMutex;
use url::Url;

const PROXY_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const PROXY_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(6);
const DIRECT_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const PROXY_POSITIVE_TTL: Duration = Duration::from_secs(60);
const PROXY_NEGATIVE_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
struct ProxyEndpoint {
    host: String,
    port: u16,
}

#[derive(Clone, Debug)]
enum ProxyCacheEntry {
    Unknown,
    Reachable { checked_at: Instant },
    Unreachable { checked_at: Instant, reason: String },
}

#[derive(Clone, Debug)]
struct ProxyCacheState {
    key: String,
    entry: ProxyCacheEntry,
}

static PROXY_CACHE: OnceLock<SyncMutex<ProxyCacheState>> = OnceLock::new();
static PROBE_MUTEX: OnceLock<AsyncMutex<()>> = OnceLock::new();

fn proxy_cache() -> &'static SyncMutex<ProxyCacheState> {
    PROXY_CACHE.get_or_init(|| {
        SyncMutex::new(ProxyCacheState {
            key: String::new(),
            entry: ProxyCacheEntry::Unknown,
        })
    })
}

fn probe_lock() -> &'static AsyncMutex<()> {
    PROBE_MUTEX.get_or_init(|| AsyncMutex::new(()))
}

#[cfg(test)]
pub(crate) fn reset_proxy_cache_for_tests() {
    let mut guard = proxy_cache().lock();
    guard.key.clear();
    guard.entry = ProxyCacheEntry::Unknown;
}

fn configured_proxy_string() -> String {
    if let Ok(runtime_val) = std::env::var("WISPR_UPSTREAM_PROXY") {
        let trimmed = runtime_val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(runtime_val) = std::env::var("VITE_UPSTREAM_PROXY") {
        let trimmed = runtime_val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    option_env!("VITE_UPSTREAM_PROXY")
        .unwrap_or("")
        .trim()
        .to_string()
}

fn parse_proxy_endpoint(raw: &str) -> Result<Option<ProxyEndpoint>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{}", trimmed)
    };
    let parsed = Url::parse(&normalized)
        .map_err(|e| format!("Некорректный VITE_UPSTREAM_PROXY ({}): {}", trimmed, e))?;
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| format!("Отсутствует хост в VITE_UPSTREAM_PROXY ({})", trimmed))?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(3128);
    Ok(Some(ProxyEndpoint { host, port }))
}

pub async fn read_http_proxy_response(stream: &mut TcpStream) -> Result<(), String> {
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
    let status_line = response.lines().next().unwrap_or("").trim();
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return Err(format!("Прокси вернул ошибку: {}", status_line));
    }

    Ok(())
}

async fn connect_tcp_prefer_ipv4(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let mut addrs: Vec<SocketAddr> =
        match tokio::time::timeout(timeout, lookup_host((host, port))).await {
            Ok(Ok(iter)) => iter.collect(),
            Ok(Err(_e)) if host.eq_ignore_ascii_case("localhost") => {
                vec![SocketAddr::from(([127, 0, 0, 1], port))]
            }
            Ok(Err(e)) => {
                return Err(format!("DNS ошибка для {}:{}: {}", host, port, e));
            }
            Err(_) => {
                return Err(format!("DNS таймаут для {}:{}", host, port));
            }
        };

    if addrs.is_empty() && host.eq_ignore_ascii_case("localhost") {
        addrs.push(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    if addrs.is_empty() {
        return Err(format!("DNS не вернул адреса для {}:{}", host, port));
    }

    // Prefer IPv4 addresses first so broken IPv6 routes do not burn the whole timeout budget
    addrs.sort_by_key(|a| if a.is_ipv4() { 0u8 } else { 1u8 });

    let deadline = Instant::now() + timeout;
    let mut last_err = String::new();

    for (idx, addr) in addrs.iter().enumerate() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        let left_count = (addrs.len() - idx) as u32;
        let attempt_budget = if left_count > 1 {
            remaining.min(Duration::from_secs(4))
        } else {
            remaining
        };

        match tokio::time::timeout(attempt_budget, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Ok(Err(e)) => {
                last_err = format!("{}: {}", addr, e);
            }
            Err(_) => {
                last_err = format!("{}: таймаут ({}мс)", addr, attempt_budget.as_millis());
            }
        }
    }

    if last_err.is_empty() {
        last_err = "таймаут подключения".to_string();
    }
    Err(format!(
        "Не удалось подключиться к {}:{}: {}",
        host, port, last_err
    ))
}

async fn connect_via_proxy(
    endpoint: &ProxyEndpoint,
    target_host: &str,
    target_port: u16,
    connect_timeout: Duration,
) -> Result<TcpStream, (bool, String)> {
    let mut stream = connect_tcp_prefer_ipv4(&endpoint.host, endpoint.port, connect_timeout)
        .await
        .map_err(|e| (false, e))?;

    let connect_req = format!(
        "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\n\r\n",
        target_host, target_port, target_host, target_port
    );

    let handshake_res = tokio::time::timeout(PROXY_HANDSHAKE_TIMEOUT, async {
        stream
            .write_all(connect_req.as_bytes())
            .await
            .map_err(|e| format!("Ошибка отправки CONNECT в прокси: {}", e))?;
        read_http_proxy_response(&mut stream).await
    })
    .await;

    match handshake_res {
        Ok(Ok(())) => Ok(stream),
        Ok(Err(e)) => Err((true, e)),
        Err(_) => Err((
            true,
            format!(
                "Таймаут ответа прокси {}:{} на CONNECT {}:{}",
                endpoint.host, endpoint.port, target_host, target_port
            ),
        )),
    }
}

fn cache_snapshot(proxy_key: &str) -> ProxyCacheEntry {
    let mut guard = proxy_cache().lock();
    if guard.key != proxy_key {
        guard.key = proxy_key.to_string();
        guard.entry = ProxyCacheEntry::Unknown;
        return ProxyCacheEntry::Unknown;
    }
    let now = Instant::now();
    match &guard.entry {
        ProxyCacheEntry::Reachable { checked_at }
            if now.saturating_duration_since(*checked_at) <= PROXY_POSITIVE_TTL =>
        {
            guard.entry.clone()
        }
        ProxyCacheEntry::Unreachable { checked_at, .. }
            if now.saturating_duration_since(*checked_at) <= PROXY_NEGATIVE_TTL =>
        {
            guard.entry.clone()
        }
        _ => {
            guard.entry = ProxyCacheEntry::Unknown;
            ProxyCacheEntry::Unknown
        }
    }
}

fn set_proxy_cache(proxy_key: &str, entry: ProxyCacheEntry) {
    let mut guard = proxy_cache().lock();
    guard.key = proxy_key.to_string();
    guard.entry = entry;
}

/// Probes any configured upstream proxy once at startup so subsequent requests do not stall.
pub async fn warm_proxy_probe() {
    let raw = configured_proxy_string();
    let Ok(Some(endpoint)) = parse_proxy_endpoint(&raw) else {
        return;
    };
    let key = format!("{}:{}", endpoint.host, endpoint.port);
    if !matches!(cache_snapshot(&key), ProxyCacheEntry::Unknown) {
        return;
    }
    let _guard = probe_lock().lock().await;
    if !matches!(cache_snapshot(&key), ProxyCacheEntry::Unknown) {
        return;
    }
    match connect_tcp_prefer_ipv4(&endpoint.host, endpoint.port, PROXY_PROBE_TIMEOUT).await {
        Ok(stream) => {
            drop(stream);
            set_proxy_cache(
                &key,
                ProxyCacheEntry::Reachable {
                    checked_at: Instant::now(),
                },
            );
            log::info!(
                "[UPSTREAM] Прокси {}:{} доступен",
                endpoint.host,
                endpoint.port
            );
        }
        Err(reason) => {
            set_proxy_cache(
                &key,
                ProxyCacheEntry::Unreachable {
                    checked_at: Instant::now(),
                    reason: reason.clone(),
                },
            );
            log::warn!(
                "[UPSTREAM] Прокси {}:{} недоступен ({}) — используется прямое соединение",
                endpoint.host,
                endpoint.port,
                reason
            );
        }
    }
}

/// Connects to `target_host:target_port`, using a configured upstream HTTP proxy when reachable
/// and automatically falling back to a direct TCP connection if the LAN proxy is unreachable
/// or fails tunneling when direct connectivity is available.
pub async fn connect_target_with_optional_proxy(
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let raw = configured_proxy_string();
    connect_target_with_proxy_setting(&raw, target_host, target_port).await
}

pub(crate) async fn connect_target_with_proxy_setting(
    proxy_setting: &str,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let Some(endpoint) = parse_proxy_endpoint(proxy_setting)? else {
        return connect_tcp_prefer_ipv4(target_host, target_port, DIRECT_CONNECT_TIMEOUT).await;
    };

    let key = format!("{}:{}", endpoint.host, endpoint.port);
    let mut state = cache_snapshot(&key);

    if matches!(state, ProxyCacheEntry::Unknown) {
        // Single-flight initial check so parallel startup requests don't all wait on a dead LAN proxy
        let _guard = probe_lock().lock().await;
        state = cache_snapshot(&key);
        if matches!(state, ProxyCacheEntry::Unknown) {
            match connect_via_proxy(&endpoint, target_host, target_port, PROXY_PROBE_TIMEOUT).await
            {
                Ok(stream) => {
                    set_proxy_cache(
                        &key,
                        ProxyCacheEntry::Reachable {
                            checked_at: Instant::now(),
                        },
                    );
                    return Ok(stream);
                }
                Err((false, reason)) => {
                    set_proxy_cache(
                        &key,
                        ProxyCacheEntry::Unreachable {
                            checked_at: Instant::now(),
                            reason: reason.clone(),
                        },
                    );
                    log::warn!(
                        "[UPSTREAM] Прокси {}:{} недоступен ({}) — переключаемся на прямое соединение",
                        endpoint.host,
                        endpoint.port,
                        reason
                    );
                    state = ProxyCacheEntry::Unreachable {
                        checked_at: Instant::now(),
                        reason,
                    };
                }
                Err((true, proxy_err)) => {
                    set_proxy_cache(
                        &key,
                        ProxyCacheEntry::Reachable {
                            checked_at: Instant::now(),
                        },
                    );
                    log::warn!(
                        "[UPSTREAM] Прокси {}:{} отклонил CONNECT к {}:{} ({}), пробуем напрямую",
                        endpoint.host,
                        endpoint.port,
                        target_host,
                        target_port,
                        proxy_err
                    );
                    return match connect_tcp_prefer_ipv4(
                        target_host,
                        target_port,
                        DIRECT_CONNECT_TIMEOUT,
                    )
                    .await
                    {
                        Ok(direct_stream) => Ok(direct_stream),
                        Err(direct_err) => Err(format!("{} | напрямую: {}", proxy_err, direct_err)),
                    };
                }
            }
        }
    }

    match state {
        ProxyCacheEntry::Reachable { .. } => {
            match connect_via_proxy(&endpoint, target_host, target_port, PROXY_CONNECT_TIMEOUT)
                .await
            {
                Ok(stream) => Ok(stream),
                Err((tcp_ok, proxy_err)) => {
                    if !tcp_ok {
                        set_proxy_cache(
                            &key,
                            ProxyCacheEntry::Unreachable {
                                checked_at: Instant::now(),
                                reason: proxy_err.clone(),
                            },
                        );
                    }
                    log::warn!(
                        "[UPSTREAM] Подключение через прокси {}:{} к {}:{} не удалось ({}), пробуем напрямую",
                        endpoint.host,
                        endpoint.port,
                        target_host,
                        target_port,
                        proxy_err
                    );
                    match connect_tcp_prefer_ipv4(target_host, target_port, DIRECT_CONNECT_TIMEOUT)
                        .await
                    {
                        Ok(direct_stream) => Ok(direct_stream),
                        Err(direct_err) => Err(format!("{} | напрямую: {}", proxy_err, direct_err)),
                    }
                }
            }
        }
        ProxyCacheEntry::Unreachable { reason, .. } => {
            match connect_tcp_prefer_ipv4(target_host, target_port, DIRECT_CONNECT_TIMEOUT).await {
                Ok(direct_stream) => Ok(direct_stream),
                Err(direct_err) => {
                    if let Ok(stream) =
                        connect_via_proxy(&endpoint, target_host, target_port, PROXY_PROBE_TIMEOUT)
                            .await
                    {
                        set_proxy_cache(
                            &key,
                            ProxyCacheEntry::Reachable {
                                checked_at: Instant::now(),
                            },
                        );
                        return Ok(stream);
                    }
                    Err(format!("напрямую: {} | прокси: {}", direct_err, reason))
                }
            }
        }
        ProxyCacheEntry::Unknown => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    static TEST_MUTEX: OnceLock<AsyncMutex<()>> = OnceLock::new();

    fn test_mutex() -> &'static AsyncMutex<()> {
        TEST_MUTEX.get_or_init(|| AsyncMutex::new(()))
    }

    #[tokio::test]
    async fn falls_back_to_direct_quickly_when_proxy_is_unreachable() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();

        let closed_probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed_probe.local_addr().unwrap().port();
        drop(closed_probe);

        let proxy_url = format!("http://127.0.0.1:{}", closed_port);

        let accept_task = tokio::spawn(async move {
            let (mut s, _) = target.accept().await.unwrap();
            let _ = s.write_all(b"DIRECT_OK").await;
        });

        let t0 = Instant::now();
        let mut client = connect_target_with_proxy_setting(&proxy_url, "127.0.0.1", target_port)
            .await
            .expect("should fall back to direct target");
        let elapsed = t0.elapsed();

        let mut buf = [0u8; 16];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"DIRECT_OK");
        assert!(
            elapsed < Duration::from_secs(4),
            "fallback took too long: {:?}",
            elapsed
        );

        drop(client);
        accept_task.await.unwrap();
    }

    #[tokio::test]
    async fn connects_through_http_connect_proxy_when_reachable() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = proxy.local_addr().unwrap().port();

        let proxy_task = tokio::spawn(async move {
            let (mut sock, _) = proxy.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.starts_with(&format!("CONNECT 127.0.0.1:{} HTTP/1.1", target_port)));
            let mut up = TcpStream::connect(("127.0.0.1", target_port))
                .await
                .unwrap();
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            let _ = tokio::io::copy_bidirectional(&mut sock, &mut up).await;
        });

        let target_task = tokio::spawn(async move {
            let (mut s, _) = target.accept().await.unwrap();
            let _ = s.write_all(b"PROXIED_OK").await;
        });

        let proxy_url = format!("http://127.0.0.1:{}", proxy_port);
        let mut client = connect_target_with_proxy_setting(&proxy_url, "127.0.0.1", target_port)
            .await
            .expect("should connect via proxy");

        let mut buf = [0u8; 16];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"PROXIED_OK");

        drop(client);
        proxy_task.await.unwrap();
        target_task.await.unwrap();
    }

    #[tokio::test]
    async fn falls_back_to_direct_if_proxy_rejects_connect_and_direct_works() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = proxy.local_addr().unwrap().port();

        let proxy_task = tokio::spawn(async move {
            let (mut sock, _) = proxy.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });

        let target_task = tokio::spawn(async move {
            let (mut s, _) = target.accept().await.unwrap();
            let _ = s.write_all(b"FALLBACK_OK").await;
        });

        let proxy_url = format!("http://127.0.0.1:{}", proxy_port);
        let mut client = connect_target_with_proxy_setting(&proxy_url, "127.0.0.1", target_port)
            .await
            .expect("should fall back to direct after 403 from proxy");

        let mut buf = [0u8; 16];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"FALLBACK_OK");

        drop(client);
        proxy_task.await.unwrap();
        target_task.await.unwrap();
    }
}
