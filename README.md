# Wispr

**English** | [Русский](README.ru.md)

A Windows desktop browser with two operating modes: a Google Chrome disguise shell and an isolated session routed through a custom WebSocket tunnel (WISP). Entering protected mode uses a one-time code (`id-secret`) issued by a Telegram bot via zero-knowledge **SPAKE2** key exchange, with no permanent passwords, shared hardcoded encryption keys, or browsing history stored on disk.

---

## Architecture

The project consists of three components: **Desktop Client** (Windows, Rust/Tauri v2 + Vue 3 + WebView2), **Backend Gateway** (Node.js/Fastify + custom WISP gateway, PostgreSQL, Redis), and **Telegram Bot** (Python/`aiogram` 3.x).

```text
┌────────────────────────────────────────────────────────────────────────┐
│                       Desktop Client (Windows)                         │
│   Vue 3 UI │ WebView2 (InPrivate) │ SessionCrypto + Loopback (Rust)    │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ HTTPS /api/* , SSE /api/events
                                    │ WSS /v1/live/<jwt> (WISP + AES-256-GCM)
┌───────────────────────────────────▼────────────────────────────────────┐
│                    Backend Gateway (Fastify, Node.js)                  │
│  ┌──────────────────────────────────────────────────────────────────┐  │
│  │ WispGateway (ws): TCP stream multiplexing, flow control          │  │
│  ├──────────────────────────────────────────────────────────────────┤  │
│  │ SPAKE2+HKDF Auth, IP/TG Whitelist, Traffic/Logs, SSE Control     │  │
│  └───────────────┬──────────────────────────────────┬───────────────┘  │
└──────────────────┼──────────────────────────────────┼──────────────────┘
                   │                                  │
┌──────────────────▼──────────────┐       ┌───────────▼──────────────────┐
│          PostgreSQL 15          │       │           Redis 7            │
│ Users, whitelist, logs          │       │ OTP (120s), sessions, keys   │
└─────────────────────────────────┘       └──────────────────────────────┘
                   ▲
                   │ HTTP API (x-bot-token)
┌──────────────────┴──────────────┐
│     Telegram Bot (aiogram)      │
│ OTP login, logs, PC control     │
└─────────────────────────────────┘
```

### Network Boundary and Tunnel

* **Local Loopback Proxy (`127.0.0.1:<port>`):** On startup, the Rust core starts a local TCP proxy and passes it to WebView2 via `--proxy-server`. Before login it operates in `ProxyMode::Transparent`, and after login it switches to `ProxyMode::Tunnel`. Outbound connections in both `ProxyMode::Transparent` and `WispClient` use a 3-tier fallback chain in `upstream.rs` (with per-endpoint reachability caching and a startup warm probe): optional explicit `WISPR_UPSTREAM_PROXY` / `VITE_UPSTREAM_PROXY` → Windows system proxy via `WinHTTP` (PAC `AutoConfigURL`, manual proxy with bypass list, WPAD auto-detect) → direct TCP. In `ProxyMode::Tunnel`, requests to the configured backend API domain (`VITE_API_DOMAIN` and its subdomains, e.g., `/api/events` SSE and `/api/auth/refresh`) bypass the WISP tunnel in `loopback.rs` and use the upstream chain instead, avoiding WISP hairpinning and IP whitelist rejections.
* **WISP over WebSocket (`wisp.rs` <-> `WispGateway.js`):** HTTP/HTTPS traffic (`CONNECT` and plain requests) is multiplexed into TCP streams (`WISP_STREAM_TCP`) inside a single WebSocket connection. UDP is not tunneled; QUIC (`--disable-quic`) and non-proxied WebRTC UDP (`--force-webrtc-ip-handling-policy=disable_non_proxied_udp`) are disabled in WebView2.
* **Killswitch & Auto-Reconnect:** In `Tunnel` mode, if no live WISP socket is active, the local proxy immediately returns `502` without leaking direct traffic. On disconnects, `TunnelManager` reconnects with exponential backoff (`300 ms` – `5 s`).
* **Streams & SSRF Protection:** Sockets enable `TCP_NODELAY`, disable `perMessageDeflate`, and enforce flow-control windows (`WISP_TYPE_CONTINUE`) with fair stream scheduling. The backend includes an IPv4-prioritized DNS cache and `isBlockedIp` filtering (blocking loopback, private, CGNAT, link-local, and multicast ranges).

---

## Operating Modes and Client Isolation

* **Disguise Mode (`FakeChromeView.vue`):** Mimics Chrome with `google.com` as the initial tab. Entering `372://<id>-<8-char_secret>` from the Telegram bot into the address bar initiates protected mode login.
* **Protected Mode (`BrowserView.vue`):** Isolated session with DuckDuckGo default search, draggable tabs with `target="_blank"` support, zoom (`50%–250%`), downloads to `%USERPROFILE%\Downloads` (`DownloadsWidget.vue`, toolbar circular progress indicator, filename decoding), in-page search (`FindWidget.vue`), and fullscreen (`F11`/`Esc` via WebView2 and `keyboard_hook.rs`). Clicking Exit closes all tabs, stops the tunnel, zeroes out keys in Rust, and calls `POST /api/auth/logout`.
* **WebView2 Data Isolation:** Child tabs and windows launch with `.incognito(true)`, `--disk-cache-size=1`, `--media-cache-size=1`, `--disable-http-cache`, and working directory `%TEMP%\ShellCache\s_<pid>`. Stale directories from dead PIDs are cleaned on startup. On window close (`force_exit`), keys and `TunnelCredentials` are wiped via `zeroize`, WebViews are closed, and a child `--wispr-clean-cache` process removes `%TEMP%\ShellCache\s_<pid>`.
* **Browser Environment:** Sets a Chrome User-Agent, passes `--disable-blink-features=AutomationControlled`, disables `UserAgentClientHint`, and injects `navigator.userAgentData` into pages. Menu and download popups attach to the main window via `GWLP_HWNDPARENT`.

---

## Security and Telegram Control

* **SPAKE2 (`Ed25519`) Login & HWID Binding:**
  * The bot issues a one-time code formatted as `<4-char_id>-<8-char_secret>` (Redis `otp_id:<id>`, TTL `120s`, up to `5` attempts).
  * The client (inside Rust `SessionCryptoManager`) and server (`spake2.js`) perform point exchange via `POST /api/auth/exchange` and mutual HMAC verification via `POST /api/auth/exchange/confirm` (`proof` and `server_proof`) without ever transmitting the raw secret over the network.
  * Hardware identifier `device_id` (Windows `MachineGuid` + CPU brand/vendor, falling back to CPU/RAM if `MachineGuid` is unavailable) is hashed server-side via `HMAC-SHA256(deviceId, JWT_SECRET)` into `deviceHash` and verified on token refresh and WISP connections.
* **Session Key Separation (`HKDF-SHA256`):** Separate 256-bit keys are derived on both server and Rust from the shared SPAKE2 master key:
  * `wispKey` (`AES-256-GCM`) — encrypts binary WISP tunnel frames;
  * `wispMacKey` (`HMAC-SHA256`) — signs the WebSocket handshake `X-Wisp-Signature` (1-hour time window);
  * `apiKey` (`AES-256-GCM`) — encrypts/decrypts authenticated API requests and responses (`X-Encrypted-Payload: 1`, `X-Session-Uid`). Pre-auth requests prior to login (`/api/device/event`, `/api/auth/exchange*`) use plain JSON over HTTPS.
* **Memory Protection & Scope Limits:** All crypto keys, tunnel tokens, and SPAKE2 buffers in Rust are wrapped in `zeroize`/`ZeroizeOnDrop`. Note that dumping a live process prior to logout/exit or inspecting OS-level artifacts (Prefetch, Amcache, `$MFT`, system logs, or files downloaded to `%USERPROFILE%\Downloads`) is outside scope, as the application does not alter OS forensic state.
* **Subdomain Pools & Filtering:** API and WISP traffic are distributed across `stream.*`, `cdn.*`, `media.*`, `edge.*`, `assets.*`. The server filters HTTP and WebSocket connections by PostgreSQL IP/CIDR whitelists; bot access is restricted by `ADMIN_ID` and the TG whitelist. The database records `device_events` (30-day TTL) and `wisp_logs` metadata (`target_host`, `target_port`, 3-day TTL).
* **Remote SSE Commands (`/api/events`):** `SseService.js` sends `X-Accel-Buffering: no` (disabling Nginx proxy buffering) and reflects CORS `Origin`, while the client connects with `openWhenHidden: true` so commands keep arriving when the window is minimized or hidden:
  * `find` — overlays a `find-widget` banner on screen to help locate the device;
  * `norm` — returns the client to disguise mode, wipes session keys, and closes WISP sockets;
  * `del` — wipes keys/tunnel state in memory (`zeroize`), closes WebViews, and uses a native headless worker (without `powershell.exe` or `CREATE_BREAKAWAY_FROM_JOB`, with a `cmd.exe` fallback if launching copies from `%TEMP%` is blocked) to overwrite with random bytes and delete the `.exe` and `%TEMP%\ShellCache\s_<pid>` with retries.
* **Telegram Bot Commands (`telegram_bot/app/routers/`):**
  * `/start`, `/help` — registration and usage guide;
  * `/login`, `/code`, `/otp` — generate a one-time `372://<id>-<secret>` code (messages auto-delete after TTL);
  * `/admin` — admin panel: users and HWID names, device/WISP logs, traffic/domain statistics, IP/TG whitelist management, and sending `find` / `norm` / `del`.

---

## Technology Stack

| Component | Technologies |
|---|---|
| **Desktop Core** | Rust, Tauri v2, Tokio, `tokio-tungstenite`, `spake2`, `hkdf`, `hmac`, `aes-gcm`, `zeroize`, `webview2-com`, Win32 / WinHTTP API |
| **Web Engine** | Microsoft Edge WebView2 (InPrivate / Incognito) |
| **Desktop UI** | Vue 3, Vite, Pinia, Tailwind CSS, Axios |
| **Backend Gateway** | Node.js 18+, Fastify, `ws`, `@noble/curves`, `pg`, `redis`, `jsonwebtoken`, SSE |
| **Databases** | PostgreSQL 15, Redis 7 |
| **Telegram Bot** | Python 3.10+, `aiogram` 3.x, `aiohttp` |
| **Infrastructure** | Docker (`node:18-alpine`, `python:3.10-slim`), Docker Compose, GitHub Actions, Nginx |

---

## Repository Structure

```text
.
├── backend/                  # Fastify API (api/v1, repositories, schemas, models, services, migrations) and tests
├── desktop/                  # Desktop client (Vue 3 frontend + Rust/Tauri src-tauri)
├── telegram_bot/             # Telegram bot (routers, services, repositories, middlewares, filters, keyboards, schemas, states, pyproject.toml, tests)
├── .github/workflows/        # CI (bot: ruff/mypy/compile/pytest; backend: eslint/test; desktop: eslint/rustfmt) and VPS auto-deploy
├── docker-compose.yml        # Services: db, redis, backend (127.0.0.1:9000 -> 8080), and bot
├── Dockerfile                # Backend image based on node:18-alpine
├── README.md                 # English documentation (primary)
├── README.ru.md              # Russian documentation
├── .env.example              # Server environment variables template
└── desktop/.env.example      # Client build environment variables template
```

---

## Build & Run

### 1. Server Setup (VPS)

1. Create `.env` at the repository root from the template:
   ```bash
   cp .env.example .env
   ```

2. Fill in `.env`:
   ```env
   PORT=8080
   ROOT_DOMAIN=example.com
   JWT_SECRET=your_jwt_secret_base64_here

   POSTGRES_USER=scramjet_user
   POSTGRES_PASSWORD=your_secure_password_here
   POSTGRES_DB=scramjet_db
   DATABASE_URL=postgresql://scramjet_user:your_secure_password_here@db:5432/scramjet_db
   REDIS_URL=redis://redis:6379

   API_URL=http://backend:8080
   API_SECRET=your_api_secret_here

   BOT_TOKEN=1234567890:ABCDEFGHIJKLMNOPQRSTUVWXYZ
   ADMIN_ID=123456789
   ```

3. Start the stack with Docker Compose:
   ```bash
   docker compose up -d --build
   ```
   On startup, `backend` applies SQL migrations from `backend/migrations/versions/` (`schema_migrations` table). For manual control, use `npm --prefix backend run migrate`, `migrate:status`, and `migrate:create <name>`. Internal `/health` and `/ready` probes verify PostgreSQL and Redis (restricted to loopback/Docker bridge requests without proxy headers or `x-bot-token`) and power Docker Compose healthchecks and CI deploy verification. The container binds `127.0.0.1:9000` -> `8080`; place Nginx with TLS (`HTTPS`/`WSS`) in front for the root domain and `stream.*`, `cdn.*`, `media.*`, `edge.*`, `assets.*`. The `GET /api/browser/download/:filename` endpoint serves `.exe` builds from `./releases`.

### 2. Desktop Client (Windows 10/11 x64)

Requires Rust Toolchain (`>= 1.77.2`), Node.js 18+, and WebView2 Runtime.

1. Create `desktop/.env` from `desktop/.env.example`:
   ```bash
   cp desktop/.env.example desktop/.env
   ```
   Configure `VITE_API_BASE` and `VITE_API_DOMAIN` (no hardcoded domains/keys are used). `VITE_UPSTREAM_PROXY=http://host:port` is optional (and can be overridden at runtime via `WISPR_UPSTREAM_PROXY`): if unset or unreachable, the client automatically falls back to the Windows system proxy (`WinHTTP`: PAC/manual/WPAD) and then direct TCP for both pre-login/API requests and WISP.

2. Install dependencies:
   ```bash
   npm --prefix desktop install
   ```

3. Run in development mode or build a portable `.exe`:
   ```bash
   npm run tauri:dev
   npm --prefix desktop exec -- tauri build --no-bundle
   ```
   The compiled binary is written to `desktop/src-tauri/target/release/secure-browser.exe`. Standalone `.exe` builds must use `tauri build --no-bundle` (plain `cargo build` compiles debug mode targeting `devUrl` `http://127.0.0.1:1493`).

### 3. Tests and Checks

```bash
cargo test --manifest-path desktop/src-tauri/Cargo.toml
cargo fmt --manifest-path desktop/src-tauri/Cargo.toml -- --check
npm --prefix desktop run lint
npm --prefix backend run lint && npm --prefix backend test
pip install -r telegram_bot/requirements.txt -r telegram_bot/requirements-dev.txt
(cd telegram_bot && ruff check . && ruff format --check . && mypy app && python -m compileall -q app tests && python -m pytest -v)
```

---

## License

This project is licensed under the **[MIT](LICENSE)** License.
