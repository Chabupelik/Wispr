use parking_lot::Mutex as SyncMutex;
use std::collections::{HashMap, HashSet};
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
const MAX_PROXY_CACHE_ENTRIES: usize = 64;

#[cfg(any(windows, test))]
const IE_PROXY_TTL: Duration = Duration::from_secs(15);
#[cfg(windows)]
const PAC_POSITIVE_TTL: Duration = Duration::from_secs(30);
#[cfg(windows)]
const PAC_NEGATIVE_TTL: Duration = Duration::from_secs(60);
#[cfg(windows)]
const PAC_LOOKUP_TIMEOUT: Duration = Duration::from_millis(1500);
#[cfg(windows)]
const MAX_PAC_CACHE_ENTRIES: usize = 128;
#[cfg(windows)]
const WPAD_UNAVAILABLE_KEY: &str = "wpad:unavailable";

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProxyEndpoint {
    host: String,
    port: u16,
}

impl ProxyEndpoint {
    fn key(&self) -> String {
        format!("{}:{}", self.host.to_ascii_lowercase(), self.port)
    }
}

#[derive(Clone, Debug)]
enum ProxyCacheEntry {
    Unknown,
    Reachable { checked_at: Instant },
    Unreachable { checked_at: Instant, reason: String },
}

#[cfg(windows)]
#[derive(Clone, Debug)]
struct IeProxySnapshot {
    auto_detect: bool,
    auto_config_url: Option<String>,
    manual_proxy: Option<String>,
    manual_bypass: Option<String>,
    checked_at: Instant,
}

#[cfg(windows)]
#[derive(Clone, Debug)]
struct PacCacheEntry {
    endpoints: Vec<ProxyEndpoint>,
    checked_at: Instant,
}

static PROXY_CACHE: OnceLock<SyncMutex<HashMap<String, ProxyCacheEntry>>> = OnceLock::new();
static PROBE_MUTEX: OnceLock<AsyncMutex<()>> = OnceLock::new();

#[cfg(windows)]
static IE_PROXY_CACHE: OnceLock<SyncMutex<Option<IeProxySnapshot>>> = OnceLock::new();
#[cfg(windows)]
static PAC_CACHE: OnceLock<SyncMutex<HashMap<String, PacCacheEntry>>> = OnceLock::new();
#[cfg(windows)]
static PAC_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();

fn proxy_cache() -> &'static SyncMutex<HashMap<String, ProxyCacheEntry>> {
    PROXY_CACHE.get_or_init(|| SyncMutex::new(HashMap::new()))
}

fn probe_lock() -> &'static AsyncMutex<()> {
    PROBE_MUTEX.get_or_init(|| AsyncMutex::new(()))
}

#[cfg(windows)]
fn ie_proxy_cache() -> &'static SyncMutex<Option<IeProxySnapshot>> {
    IE_PROXY_CACHE.get_or_init(|| SyncMutex::new(None))
}

#[cfg(windows)]
fn pac_cache() -> &'static SyncMutex<HashMap<String, PacCacheEntry>> {
    PAC_CACHE.get_or_init(|| SyncMutex::new(HashMap::new()))
}

#[cfg(windows)]
fn pac_lock() -> &'static AsyncMutex<()> {
    PAC_LOCK.get_or_init(|| AsyncMutex::new(()))
}

#[cfg(test)]
pub(crate) fn reset_proxy_cache_for_tests() {
    proxy_cache().lock().clear();
    #[cfg(windows)]
    {
        *ie_proxy_cache().lock() = None;
        pac_cache().lock().clear();
    }
}

#[cfg(all(not(windows), test))]
#[allow(dead_code)]
const _IE_TTL_REF: Duration = IE_PROXY_TTL;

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

#[cfg(any(windows, test))]
fn parse_windows_proxy_list(raw: &str, prefer_https: bool) -> Vec<ProxyEndpoint> {
    let mut https_entries = Vec::new();
    let mut http_entries = Vec::new();
    let mut untagged_entries = Vec::new();

    for part in raw.split(';') {
        let mut item = part.trim();
        if item.is_empty() || item.eq_ignore_ascii_case("DIRECT") {
            continue;
        }
        if item.len() > 6 && item[..6].eq_ignore_ascii_case("PROXY ") {
            item = item[6..].trim();
        }
        if item.is_empty() || item.eq_ignore_ascii_case("DIRECT") {
            continue;
        }

        if let Some((scheme, addr)) = item.split_once('=') {
            let scheme = scheme.trim().to_ascii_lowercase();
            let addr = addr.trim();
            if addr.is_empty() || addr.eq_ignore_ascii_case("DIRECT") {
                continue;
            }
            if scheme == "https" {
                if let Ok(Some(ep)) = parse_proxy_endpoint(addr) {
                    https_entries.push(ep);
                }
            } else if scheme == "http" {
                if let Ok(Some(ep)) = parse_proxy_endpoint(addr) {
                    http_entries.push(ep);
                }
            }
            // Skip ftp=, socks=, socks4=, socks5= because tunnel requires HTTP CONNECT.
        } else if item.contains("://") {
            let lower = item.to_ascii_lowercase();
            if lower.starts_with("https://") {
                if let Ok(Some(ep)) = parse_proxy_endpoint(item) {
                    https_entries.push(ep);
                }
            } else if lower.starts_with("http://") {
                if let Ok(Some(ep)) = parse_proxy_endpoint(item) {
                    http_entries.push(ep);
                }
            }
        } else if let Ok(Some(ep)) = parse_proxy_endpoint(item) {
            untagged_entries.push(ep);
        }
    }

    let ordered = if prefer_https {
        https_entries
            .into_iter()
            .chain(http_entries)
            .chain(untagged_entries)
    } else {
        http_entries
            .into_iter()
            .chain(https_entries)
            .chain(untagged_entries)
    };

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for ep in ordered {
        if seen.insert(ep.key()) {
            out.push(ep);
        }
    }
    out
}

#[cfg(any(windows, test))]
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(any(windows, test))]
fn strip_host_from_bypass_rule(raw_rule: &str) -> String {
    let mut rule = raw_rule.trim().to_ascii_lowercase();
    if let Some((_, rest)) = rule.split_once("://") {
        rule = rest.to_string();
    }
    if let Some(pos) = rule.find(&['/', '?', '#'][..]) {
        rule.truncate(pos);
    }
    if let Some(stripped) = rule.strip_prefix('[') {
        if let Some((host, _)) = stripped.split_once(']') {
            rule = host.to_string();
        } else {
            rule = stripped.to_string();
        }
    } else if let Some((host, port)) = rule.rsplit_once(':') {
        if !host.contains(':') && port.chars().all(|c| c.is_ascii_digit() || c == '*') {
            rule = host.to_string();
        }
    }
    rule.trim_matches('.').to_string()
}

#[cfg(any(windows, test))]
fn matches_windows_proxy_bypass(target_host: &str, bypass_list: &str) -> bool {
    let host = target_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }

    for token in bypass_list.split(|c: char| c == ';' || c.is_ascii_whitespace()) {
        let rule = token.trim().to_ascii_lowercase();
        if rule.is_empty() {
            continue;
        }
        if rule == "<local>" {
            if !host.contains('.') || host == "localhost" {
                return true;
            }
            continue;
        }
        let cleaned = strip_host_from_bypass_rule(&rule);
        if !cleaned.is_empty() && wildcard_match(&cleaned, &host) {
            return true;
        }
    }
    false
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
    let Some(entry) = guard.get(proxy_key) else {
        return ProxyCacheEntry::Unknown;
    };
    let now = Instant::now();
    match entry {
        ProxyCacheEntry::Reachable { checked_at }
            if now.saturating_duration_since(*checked_at) <= PROXY_POSITIVE_TTL =>
        {
            entry.clone()
        }
        ProxyCacheEntry::Unreachable { checked_at, .. }
            if now.saturating_duration_since(*checked_at) <= PROXY_NEGATIVE_TTL =>
        {
            entry.clone()
        }
        _ => {
            guard.remove(proxy_key);
            ProxyCacheEntry::Unknown
        }
    }
}

fn set_proxy_cache(proxy_key: &str, entry: ProxyCacheEntry) {
    let mut guard = proxy_cache().lock();
    if !guard.contains_key(proxy_key) && guard.len() >= MAX_PROXY_CACHE_ENTRIES {
        if let Some(old_key) = guard.keys().next().cloned() {
            guard.remove(&old_key);
        }
    }
    guard.insert(proxy_key.to_string(), entry);
}

#[cfg(windows)]
unsafe fn take_winhttp_pwstr(ptr: windows::core::PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let value = ptr.to_string().ok().map(|s| s.trim().to_string());
    let _ = windows::Win32::Foundation::GlobalFree(Some(windows::Win32::Foundation::HGLOBAL(
        ptr.0 as *mut core::ffi::c_void,
    )));
    value.filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn read_windows_ie_proxy_snapshot() -> IeProxySnapshot {
    use windows::Win32::Networking::WinHttp::{
        WinHttpGetDefaultProxyConfiguration, WinHttpGetIEProxyConfigForCurrentUser,
        WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_CURRENT_USER_IE_PROXY_CONFIG, WINHTTP_PROXY_INFO,
    };

    let mut auto_detect = false;
    let mut auto_config_url = None;
    let mut manual_proxy = None;
    let mut manual_bypass = None;

    unsafe {
        let mut ie_cfg = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut ie_cfg).is_ok() {
            auto_detect = ie_cfg.fAutoDetect.as_bool();
            auto_config_url = take_winhttp_pwstr(ie_cfg.lpszAutoConfigUrl);
            manual_proxy = take_winhttp_pwstr(ie_cfg.lpszProxy);
            manual_bypass = take_winhttp_pwstr(ie_cfg.lpszProxyBypass);
        }

        if manual_proxy.is_none() && auto_config_url.is_none() && !auto_detect {
            let mut def_cfg = WINHTTP_PROXY_INFO::default();
            if WinHttpGetDefaultProxyConfiguration(&mut def_cfg).is_ok() {
                let def_proxy = take_winhttp_pwstr(def_cfg.lpszProxy);
                let def_bypass = take_winhttp_pwstr(def_cfg.lpszProxyBypass);
                if def_cfg.dwAccessType == WINHTTP_ACCESS_TYPE_NAMED_PROXY {
                    manual_proxy = def_proxy;
                    manual_bypass = def_bypass;
                }
            }
        }
    }

    IeProxySnapshot {
        auto_detect,
        auto_config_url,
        manual_proxy,
        manual_bypass,
        checked_at: Instant::now(),
    }
}

#[cfg(windows)]
fn get_windows_ie_proxy_snapshot() -> IeProxySnapshot {
    {
        let guard = ie_proxy_cache().lock();
        if let Some(snapshot) = guard.as_ref() {
            if snapshot.checked_at.elapsed() <= IE_PROXY_TTL {
                return snapshot.clone();
            }
        }
    }

    let fresh = read_windows_ie_proxy_snapshot();
    *ie_proxy_cache().lock() = Some(fresh.clone());
    fresh
}

#[cfg(windows)]
fn get_pac_cache(key: &str) -> Option<Vec<ProxyEndpoint>> {
    let mut guard = pac_cache().lock();
    let entry = guard.get(key)?;
    let ttl = if entry.endpoints.is_empty() {
        PAC_NEGATIVE_TTL
    } else {
        PAC_POSITIVE_TTL
    };
    if entry.checked_at.elapsed() <= ttl {
        return Some(entry.endpoints.clone());
    }
    guard.remove(key);
    None
}

#[cfg(windows)]
fn set_pac_cache(key: String, endpoints: Vec<ProxyEndpoint>) {
    let mut guard = pac_cache().lock();
    if !guard.contains_key(&key) && guard.len() >= MAX_PAC_CACHE_ENTRIES {
        if let Some(old_key) = guard.keys().next().cloned() {
            guard.remove(&old_key);
        }
    }
    guard.insert(
        key,
        PacCacheEntry {
            endpoints,
            checked_at: Instant::now(),
        },
    );
}

#[cfg(windows)]
async fn resolve_pac_or_wpad(
    target_host: &str,
    target_port: u16,
    auto_config_url: Option<String>,
    auto_detect: bool,
) -> Vec<ProxyEndpoint> {
    let host_owned = target_host.to_string();
    let lookup = tokio::task::spawn_blocking(move || {
        use windows::core::{w, PCWSTR};
        use windows::Win32::Networking::WinHttp::{
            WinHttpCloseHandle, WinHttpGetProxyForUrl, WinHttpOpen,
            WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
            WINHTTP_AUTOPROXY_AUTO_DETECT, WINHTTP_AUTOPROXY_CONFIG_URL, WINHTTP_AUTOPROXY_OPTIONS,
            WINHTTP_AUTO_DETECT_TYPE_DHCP, WINHTTP_AUTO_DETECT_TYPE_DNS_A, WINHTTP_PROXY_INFO,
        };

        let scheme = if target_port == 80 { "http" } else { "https" };
        let url_str = format!("{}://{}:{}/", scheme, host_owned, target_port);
        let url_wide: Vec<u16> = url_str.encode_utf16().chain(std::iter::once(0)).collect();
        let pac_wide: Option<Vec<u16>> = auto_config_url
            .as_ref()
            .map(|u| u.encode_utf16().chain(std::iter::once(0)).collect());

        let mut opts = WINHTTP_AUTOPROXY_OPTIONS::default();
        if let Some(ref pw) = pac_wide {
            opts.dwFlags = WINHTTP_AUTOPROXY_CONFIG_URL;
            opts.lpszAutoConfigUrl = PCWSTR(pw.as_ptr());
            opts.fAutoLogonIfChallenged = true.into();
        } else if auto_detect {
            opts.dwFlags = WINHTTP_AUTOPROXY_AUTO_DETECT;
            opts.dwAutoDetectFlags = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A;
            opts.fAutoLogonIfChallenged = true.into();
        } else {
            return Vec::new();
        }

        unsafe {
            let session = WinHttpOpen(
                w!("Wispr/1.0"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session.is_null() {
                return Vec::new();
            }

            let mut proxy_info = WINHTTP_PROXY_INFO::default();
            let res = WinHttpGetProxyForUrl(
                session,
                PCWSTR(url_wide.as_ptr()),
                &mut opts,
                &mut proxy_info,
            );
            let proxy_str = take_winhttp_pwstr(proxy_info.lpszProxy);
            let bypass_str = take_winhttp_pwstr(proxy_info.lpszProxyBypass);
            let _ = WinHttpCloseHandle(session);

            if res.is_err() || proxy_info.dwAccessType != WINHTTP_ACCESS_TYPE_NAMED_PROXY {
                return Vec::new();
            }
            if let Some(ref bypass) = bypass_str {
                if matches_windows_proxy_bypass(&host_owned, bypass) {
                    return Vec::new();
                }
            }
            match proxy_str {
                Some(raw) => parse_windows_proxy_list(&raw, target_port != 80),
                None => Vec::new(),
            }
        }
    });

    match tokio::time::timeout(PAC_LOOKUP_TIMEOUT, lookup).await {
        Ok(Ok(endpoints)) => endpoints,
        Ok(Err(e)) => {
            log::debug!("[SYSTEM PROXY] Ошибка задачи PAC/WPAD: {}", e);
            Vec::new()
        }
        Err(_) => {
            log::debug!(
                "[SYSTEM PROXY] Таймаут PAC/WPAD ({}мс)",
                PAC_LOOKUP_TIMEOUT.as_millis()
            );
            Vec::new()
        }
    }
}

#[cfg(windows)]
async fn resolve_system_proxies_for_target(
    target_host: &str,
    target_port: u16,
) -> Vec<ProxyEndpoint> {
    let snapshot = get_windows_ie_proxy_snapshot();
    let scheme = if target_port == 80 { "http" } else { "https" };

    // 1. Explicit PAC AutoConfigURL takes precedence over manual proxy (matches Windows).
    if let Some(ref pac_url) = snapshot.auto_config_url {
        let cache_key = format!(
            "pac:{}|{}://{}:{}",
            pac_url, scheme, target_host, target_port
        );
        if let Some(cached) = get_pac_cache(&cache_key) {
            if !cached.is_empty() {
                return cached;
            }
        } else {
            let _guard = pac_lock().lock().await;
            if let Some(cached) = get_pac_cache(&cache_key) {
                if !cached.is_empty() {
                    return cached;
                }
            } else {
                let resolved =
                    resolve_pac_or_wpad(target_host, target_port, Some(pac_url.clone()), false)
                        .await;
                set_pac_cache(cache_key, resolved.clone());
                if !resolved.is_empty() {
                    return resolved;
                }
            }
        }
    }

    // 2. Manual Windows proxy settings (avoiding slow WPAD probes when manual proxy is set).
    if let Some(ref manual_raw) = snapshot.manual_proxy {
        let bypassed = snapshot
            .manual_bypass
            .as_deref()
            .map(|b| matches_windows_proxy_bypass(target_host, b))
            .unwrap_or(false);
        if !bypassed {
            let parsed = parse_windows_proxy_list(manual_raw, target_port != 80);
            if !parsed.is_empty() {
                return parsed;
            }
        }
        return Vec::new();
    }

    // 3. WPAD auto-detect only when neither PAC URL nor manual proxy is configured.
    if snapshot.auto_detect {
        if get_pac_cache(WPAD_UNAVAILABLE_KEY).is_some() {
            return Vec::new();
        }
        let cache_key = format!("wpad:{}://{}:{}", scheme, target_host, target_port);
        if let Some(cached) = get_pac_cache(&cache_key) {
            return cached;
        }
        let _guard = pac_lock().lock().await;
        if get_pac_cache(WPAD_UNAVAILABLE_KEY).is_some() {
            return Vec::new();
        }
        if let Some(cached) = get_pac_cache(&cache_key) {
            return cached;
        }
        let resolved = resolve_pac_or_wpad(target_host, target_port, None, true).await;
        if resolved.is_empty() {
            set_pac_cache(WPAD_UNAVAILABLE_KEY.to_string(), Vec::new());
        } else {
            set_pac_cache(cache_key, resolved.clone());
        }
        return resolved;
    }

    Vec::new()
}

#[cfg(not(windows))]
async fn resolve_system_proxies_for_target(
    _target_host: &str,
    _target_port: u16,
) -> Vec<ProxyEndpoint> {
    Vec::new()
}

async fn warm_probe_endpoint(endpoint: &ProxyEndpoint, source_label: &str) -> bool {
    let key = endpoint.key();
    match cache_snapshot(&key) {
        ProxyCacheEntry::Reachable { .. } => return true,
        ProxyCacheEntry::Unreachable { .. } => return false,
        ProxyCacheEntry::Unknown => {}
    }

    let _guard = probe_lock().lock().await;
    match cache_snapshot(&key) {
        ProxyCacheEntry::Reachable { .. } => return true,
        ProxyCacheEntry::Unreachable { .. } => return false,
        ProxyCacheEntry::Unknown => {}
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
                "[UPSTREAM] {} прокси {}:{} доступен",
                source_label,
                endpoint.host,
                endpoint.port
            );
            true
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
                "[UPSTREAM] {} прокси {}:{} недоступен ({})",
                source_label,
                endpoint.host,
                endpoint.port,
                reason
            );
            false
        }
    }
}

/// Probes explicit upstream proxy (and system proxy fallback if needed) once at startup
/// so subsequent requests do not stall on an unreachable proxy.
pub async fn warm_proxy_probe() {
    let raw = configured_proxy_string();
    let explicit_ok = match parse_proxy_endpoint(&raw) {
        Ok(Some(endpoint)) => warm_probe_endpoint(&endpoint, "upstream").await,
        Ok(None) => false,
        Err(e) => {
            log::warn!("[UPSTREAM] {}", e);
            false
        }
    };

    if !explicit_ok {
        let probe_host = option_env!("VITE_API_DOMAIN")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("example.com");
        let system_proxies = resolve_system_proxies_for_target(probe_host, 443).await;
        if let Some(first_sys) = system_proxies.first() {
            warm_probe_endpoint(first_sys, "system").await;
        }
    }
}

enum ProxyAttemptResult {
    Connected(TcpStream),
    Failed {
        err: String,
        was_unreachable_cached: bool,
    },
}

async fn try_proxy_endpoint(
    endpoint: &ProxyEndpoint,
    source_label: &str,
    target_host: &str,
    target_port: u16,
) -> ProxyAttemptResult {
    let key = endpoint.key();
    let mut state = cache_snapshot(&key);

    if matches!(state, ProxyCacheEntry::Unknown) {
        let _guard = probe_lock().lock().await;
        state = cache_snapshot(&key);
        if matches!(state, ProxyCacheEntry::Unknown) {
            match connect_via_proxy(endpoint, target_host, target_port, PROXY_PROBE_TIMEOUT).await {
                Ok(stream) => {
                    set_proxy_cache(
                        &key,
                        ProxyCacheEntry::Reachable {
                            checked_at: Instant::now(),
                        },
                    );
                    return ProxyAttemptResult::Connected(stream);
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
                        "[UPSTREAM] {} прокси {}:{} недоступен ({}), идём дальше по цепочке",
                        source_label,
                        endpoint.host,
                        endpoint.port,
                        reason
                    );
                    return ProxyAttemptResult::Failed {
                        err: format!("{}:{}: {}", source_label, key, reason),
                        was_unreachable_cached: true,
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
                        "[UPSTREAM] {} прокси {}:{} отклонил CONNECT к {}:{} ({}), идём дальше по цепочке",
                        source_label,
                        endpoint.host,
                        endpoint.port,
                        target_host,
                        target_port,
                        proxy_err
                    );
                    return ProxyAttemptResult::Failed {
                        err: format!("{}:{}: {}", source_label, key, proxy_err),
                        was_unreachable_cached: false,
                    };
                }
            }
        }
    }

    match state {
        ProxyCacheEntry::Reachable { .. } => {
            match connect_via_proxy(endpoint, target_host, target_port, PROXY_CONNECT_TIMEOUT).await
            {
                Ok(stream) => ProxyAttemptResult::Connected(stream),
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
                        "[UPSTREAM] Подключение через {} прокси {}:{} к {}:{} не удалось ({}), идём дальше по цепочке",
                        source_label,
                        endpoint.host,
                        endpoint.port,
                        target_host,
                        target_port,
                        proxy_err
                    );
                    ProxyAttemptResult::Failed {
                        err: format!("{}:{}: {}", source_label, key, proxy_err),
                        was_unreachable_cached: !tcp_ok,
                    }
                }
            }
        }
        ProxyCacheEntry::Unreachable { reason, .. } => ProxyAttemptResult::Failed {
            err: format!("{}:{}: {}", source_label, key, reason),
            was_unreachable_cached: true,
        },
        ProxyCacheEntry::Unknown => unreachable!(),
    }
}

async fn connect_via_chain_inner<F, Fut>(
    explicit_proxy_setting: &str,
    load_system_proxies: F,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Vec<ProxyEndpoint>>,
{
    let mut errors = Vec::new();
    let mut tried_keys = HashSet::new();
    let mut unreachable_candidates: Vec<ProxyEndpoint> = Vec::new();

    // 1. Explicit upstream proxy (WISPR_UPSTREAM_PROXY / VITE_UPSTREAM_PROXY).
    match parse_proxy_endpoint(explicit_proxy_setting) {
        Ok(Some(explicit_ep)) => {
            tried_keys.insert(explicit_ep.key());
            match try_proxy_endpoint(&explicit_ep, "upstream", target_host, target_port).await {
                ProxyAttemptResult::Connected(stream) => return Ok(stream),
                ProxyAttemptResult::Failed {
                    err,
                    was_unreachable_cached,
                } => {
                    errors.push(err);
                    if was_unreachable_cached {
                        unreachable_candidates.push(explicit_ep);
                    }
                }
            }
        }
        Ok(None) => {}
        Err(parse_err) => {
            log::warn!("[UPSTREAM] {}", parse_err);
            errors.push(parse_err);
        }
    }

    // 2. Windows system proxy (PAC / manual / WPAD).
    let system_proxies = load_system_proxies().await;
    for sys_ep in system_proxies {
        if !tried_keys.insert(sys_ep.key()) {
            continue;
        }
        match try_proxy_endpoint(&sys_ep, "system", target_host, target_port).await {
            ProxyAttemptResult::Connected(stream) => return Ok(stream),
            ProxyAttemptResult::Failed {
                err,
                was_unreachable_cached,
            } => {
                errors.push(err);
                if was_unreachable_cached {
                    unreachable_candidates.push(sys_ep);
                }
            }
        }
    }

    // 3. Direct TCP connection fallback.
    match connect_tcp_prefer_ipv4(target_host, target_port, DIRECT_CONNECT_TIMEOUT).await {
        Ok(direct_stream) => return Ok(direct_stream),
        Err(direct_err) => {
            errors.push(format!("напрямую: {}", direct_err));
        }
    }

    // 4. If direct also failed, re-probe any proxy endpoints previously cached unreachable.
    for ep in unreachable_candidates {
        if let Ok(stream) =
            connect_via_proxy(&ep, target_host, target_port, PROXY_PROBE_TIMEOUT).await
        {
            set_proxy_cache(
                &ep.key(),
                ProxyCacheEntry::Reachable {
                    checked_at: Instant::now(),
                },
            );
            return Ok(stream);
        }
    }

    Err(errors.join(" | "))
}

/// Connects to `target_host:target_port` using the 3-tier fallback chain:
/// 1. Explicit upstream proxy (`WISPR_UPSTREAM_PROXY` / `VITE_UPSTREAM_PROXY`)
/// 2. Windows system proxy (PAC / manual / WPAD)
/// 3. Direct TCP connection
pub async fn connect_target_with_optional_proxy(
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let raw = configured_proxy_string();
    let host_owned = target_host.to_string();
    connect_via_chain_inner(
        &raw,
        || async move { resolve_system_proxies_for_target(&host_owned, target_port).await },
        target_host,
        target_port,
    )
    .await
}

#[cfg(test)]
async fn connect_target_with_proxy_chain(
    explicit_proxy_setting: &str,
    system_proxies: &[ProxyEndpoint],
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    let owned = system_proxies.to_vec();
    connect_via_chain_inner(
        explicit_proxy_setting,
        || async move { owned },
        target_host,
        target_port,
    )
    .await
}

#[cfg(test)]
pub(crate) async fn connect_target_with_proxy_setting(
    proxy_setting: &str,
    target_host: &str,
    target_port: u16,
) -> Result<TcpStream, String> {
    connect_target_with_proxy_chain(proxy_setting, &[], target_host, target_port).await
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

    #[test]
    fn parse_windows_proxy_list_handles_simple_scheme_map_and_pac_formats() {
        assert_eq!(
            parse_windows_proxy_list("10.0.26.52:3128", true),
            vec![ProxyEndpoint {
                host: "10.0.26.52".to_string(),
                port: 3128
            }]
        );

        let scheme_map = "http=10.0.0.1:8080;https=10.0.0.2:8443;ftp=10.0.0.3:21";
        assert_eq!(
            parse_windows_proxy_list(scheme_map, true),
            vec![
                ProxyEndpoint {
                    host: "10.0.0.2".to_string(),
                    port: 8443
                },
                ProxyEndpoint {
                    host: "10.0.0.1".to_string(),
                    port: 8080
                },
            ]
        );
        assert_eq!(
            parse_windows_proxy_list(scheme_map, false),
            vec![
                ProxyEndpoint {
                    host: "10.0.0.1".to_string(),
                    port: 8080
                },
                ProxyEndpoint {
                    host: "10.0.0.2".to_string(),
                    port: 8443
                },
            ]
        );

        assert_eq!(
            parse_windows_proxy_list(
                "PROXY 10.0.0.1:3128; PROXY 10.0.0.2:3128; DIRECT; PROXY 10.0.0.1:3128",
                true
            ),
            vec![
                ProxyEndpoint {
                    host: "10.0.0.1".to_string(),
                    port: 3128
                },
                ProxyEndpoint {
                    host: "10.0.0.2".to_string(),
                    port: 3128
                },
            ]
        );

        assert!(parse_windows_proxy_list("socks=127.0.0.1:1080", true).is_empty());
        assert!(parse_windows_proxy_list("DIRECT", true).is_empty());
    }

    #[test]
    fn matches_windows_proxy_bypass_handles_local_wildcards_and_exact_hosts() {
        assert!(matches_windows_proxy_bypass("intranet", "<local>"));
        assert!(matches_windows_proxy_bypass("localhost", "<local>"));
        assert!(!matches_windows_proxy_bypass("example.com", "<local>"));

        assert!(matches_windows_proxy_bypass(
            "api.corp.local",
            "*.corp.local"
        ));
        assert!(!matches_windows_proxy_bypass(
            "corp.local.evil.com",
            "*.corp.local"
        ));

        assert!(matches_windows_proxy_bypass("10.0.26.52", "10.*"));
        assert!(!matches_windows_proxy_bypass("192.168.1.1", "10.*"));

        assert!(matches_windows_proxy_bypass("127.0.0.1", "127.0.0.1:8080"));
        assert!(matches_windows_proxy_bypass(
            "sub.internal.test",
            "https://*.internal.test:443/"
        ));
    }

    #[tokio::test]
    async fn falls_back_from_unreachable_upstream_to_system_proxy() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();

        let closed_probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_port = closed_probe.local_addr().unwrap().port();
        drop(closed_probe);

        let sys_proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sys_port = sys_proxy.local_addr().unwrap().port();

        let sys_task = tokio::spawn(async move {
            let (mut sock, _) = sys_proxy.accept().await.unwrap();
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
            let _ = s.write_all(b"SYSTEM_PROXY_OK").await;
        });

        let explicit = format!("http://127.0.0.1:{}", closed_port);
        let sys_eps = vec![ProxyEndpoint {
            host: "127.0.0.1".to_string(),
            port: sys_port,
        }];
        let mut client =
            connect_target_with_proxy_chain(&explicit, &sys_eps, "127.0.0.1", target_port)
                .await
                .expect("should fall back from unreachable upstream to system proxy");

        let mut buf = [0u8; 32];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"SYSTEM_PROXY_OK");

        drop(client);
        sys_task.await.unwrap();
        target_task.await.unwrap();
    }

    #[tokio::test]
    async fn prefers_upstream_proxy_over_system_proxy_when_both_reachable() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();
        let upstream_proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_proxy.local_addr().unwrap().port();
        let sys_proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sys_port = sys_proxy.local_addr().unwrap().port();

        let up_task = tokio::spawn(async move {
            let (mut sock, _) = upstream_proxy.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            // Wait for client payload after tunnel handshake so read_http_proxy_response
            // does not coalesce the tunnel payload with the 200 response headers.
            let _ = sock.read(&mut buf).await.unwrap();
            let _ = sock.write_all(b"FROM_UPSTREAM").await;
        });

        let explicit = format!("http://127.0.0.1:{}", upstream_port);
        let sys_eps = vec![ProxyEndpoint {
            host: "127.0.0.1".to_string(),
            port: sys_port,
        }];
        let mut client =
            connect_target_with_proxy_chain(&explicit, &sys_eps, "127.0.0.1", target_port)
                .await
                .expect("should prefer explicit upstream proxy");

        client.write_all(b"PING").await.unwrap();
        let mut buf = [0u8; 32];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"FROM_UPSTREAM");

        drop(client);
        drop(sys_proxy);
        drop(target);
        up_task.await.unwrap();
    }

    #[tokio::test]
    async fn falls_back_through_upstream_and_system_proxy_to_direct() {
        let _lock = test_mutex().lock().await;
        reset_proxy_cache_for_tests();

        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_port = target.local_addr().unwrap().port();
        let upstream_proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_port = upstream_proxy.local_addr().unwrap().port();
        let sys_proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sys_port = sys_proxy.local_addr().unwrap().port();

        let up_task = tokio::spawn(async move {
            let (mut sock, _) = upstream_proxy.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });

        let sys_task = tokio::spawn(async move {
            let (mut sock, _) = sys_proxy.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await.unwrap();
            sock.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });

        let target_task = tokio::spawn(async move {
            let (mut s, _) = target.accept().await.unwrap();
            let _ = s.write_all(b"DIRECT_AFTER_BOTH").await;
        });

        let explicit = format!("http://127.0.0.1:{}", upstream_port);
        let sys_eps = vec![ProxyEndpoint {
            host: "127.0.0.1".to_string(),
            port: sys_port,
        }];
        let mut client =
            connect_target_with_proxy_chain(&explicit, &sys_eps, "127.0.0.1", target_port)
                .await
                .expect("should fall back to direct after both proxies fail");

        let mut buf = [0u8; 32];
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"DIRECT_AFTER_BOTH");

        drop(client);
        up_task.await.unwrap();
        sys_task.await.unwrap();
        target_task.await.unwrap();
    }
}
