# Wispr

[English](README.md) | **Русский**

Десктопный браузер для Windows с двумя режимами работы: маскировочной оболочкой под Google Chrome и изолированной сессией поверх собственного WebSocket-туннеля (WISP). Вход в защищённый режим выполняется по одноразовому коду (`id-секрет`) из Telegram-бота через zero-knowledge обмен ключами **SPAKE2**, без хранения постоянных паролей, общих зашитых ключей шифрования и истории посещений на диске.

---

## Архитектура

Проект состоит из трёх компонентов: **Desktop Client** (Windows, Rust/Tauri v2 + Vue 3 + WebView2), **Backend Gateway** (Node.js/Fastify + собственный WISP-шлюз, PostgreSQL, Redis) и **Telegram Bot** (Python/`aiogram` 3.x).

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
│  │ WispGateway (ws): мультиплексирование TCP-стримов, flow control   │  │
│  ├──────────────────────────────────────────────────────────────────┤  │
│  │ SPAKE2+HKDF Auth, IP/TG Whitelist, Traffic/Logs, SSE Control     │  │
│  └───────────────┬──────────────────────────────────┬───────────────┘  │
└──────────────────┼──────────────────────────────────┼──────────────────┘
                   │                                  │
┌──────────────────▼──────────────┐       ┌───────────▼──────────────────┐
│          PostgreSQL 15          │       │           Redis 7            │
│ Пользователи, whitelist, логи   │       │ OTP (120 с), сессии, ключи   │
└─────────────────────────────────┘       └──────────────────────────────┘
                   ▲
                   │ HTTP API (x-bot-token)
┌──────────────────┴──────────────┐
│     Telegram Bot (aiogram)      │
│ OTP-вход, логи, управление ПК   │
└─────────────────────────────────┘
```

### Сетевой контур и туннель

* **Локальный loopback-прокси (`127.0.0.1:<port>`):** на старте клиента ядро Rust поднимает локальный TCP-прокси и передаёт его в WebView2 через `--proxy-server`. До входа работает `ProxyMode::Transparent`, после входа включается `ProxyMode::Tunnel`. Исходящие подключения и в `ProxyMode::Transparent`, и в `WispClient` идут по 3-уровневой цепочке фолбэка в `upstream.rs` (с per-endpoint кэшем доступности и проверкой на старте): опциональный явный `WISPR_UPSTREAM_PROXY` / `VITE_UPSTREAM_PROXY` → системный прокси Windows через `WinHTTP` (PAC `AutoConfigURL`, ручной прокси с bypass list, WPAD) → прямое TCP-соединение. В режиме `ProxyMode::Tunnel` запросы к домену backend API (`VITE_API_DOMAIN` и его поддоменам, например `/api/events` SSE и `/api/auth/refresh`) обходят WISP-туннель в `loopback.rs` и идут через ту же upstream-цепочку, чтобы не заворачиваться обратно в WISP и не упираться в IP whitelist.
* **WISP over WebSocket (`wisp.rs` <-> `WispGateway.js`):** HTTP/HTTPS-трафик (`CONNECT` и обычные запросы) мультиплексируется в TCP-потоки (`WISP_STREAM_TCP`) внутри одного WebSocket-соединения. UDP не туннелируется; в WebView2 отключены QUIC (`--disable-quic`) и не-проксированный WebRTC UDP (`--force-webrtc-ip-handling-policy=disable_non_proxied_udp`).
* **Killswitch и авто-переподключение:** в режиме `Tunnel` при отсутствии живого WISP-сокета локальный прокси сразу отвечает `502`, не выпуская трафик напрямую. При обрыве связи `TunnelManager` переподключается с нарастающей задержкой (`300 мс` – `5 с`).
* **Потоки и защита от SSRF:** на сокетах включён `TCP_NODELAY`, отключён `perMessageDeflate`, работает управление окном (`WISP_TYPE_CONTINUE`) и fair-scheduling потоков. На бэкенде есть DNS-кэш с приоритетом IPv4 и фильтр `isBlockedIp` (блокирует loopback, приватные, CGNAT, link-local и multicast адреса).

---

## Режимы работы и изоляция в клиенте

* **Маскировочный режим (`FakeChromeView.vue`):** интерфейс имитирует Chrome со стартовой вкладкой `google.com`. Для входа в защищённый режим в адресную строку вводится `372://<id>-<8-значный_секрет>` из Telegram-бота.
* **Защищённый режим (`BrowserView.vue`):** отдельная сессия с поиском по умолчанию через DuckDuckGo, вкладками с перетаскиванием и `target="_blank"`, масштабированием (`50%–250%`), загрузками в `%USERPROFILE%\Downloads` (виджет `DownloadsWidget.vue`, круговой индикатор прогресса в панели, декодирование имён файлов), поиском по странице (`FindWidget.vue`) и полноэкранным режимом (`F11`/`Esc` через WebView2 и `keyboard_hook.rs`). Кнопка выхода закрывает вкладки, останавливает туннель, обнуляет ключи в Rust и отправляет `POST /api/auth/logout`.
* **Изоляция данных WebView2:** дочерние вкладки и окна запускаются с `.incognito(true)`, `--disk-cache-size=1`, `--media-cache-size=1`, `--disable-http-cache` и рабочей папкой `%TEMP%\ShellCache\s_<pid>`. При старте удаляются устаревшие папки мёртвых PID. При закрытии окна (`force_exit`) ключи и `TunnelCredentials` затираются через `zeroize`, WebView закрываются, и дочерний процесс `--wispr-clean-cache` удаляет `%TEMP%\ShellCache\s_<pid>`.
* **Среда браузера:** задаётся User-Agent Chrome, флаг `--disable-blink-features=AutomationControlled`, отключён `UserAgentClientHint`, в страницы инжектируется `navigator.userAgentData`. Всплывающие окна меню и загрузок привязаны к главному окну через `GWLP_HWNDPARENT`.

---

## Безопасность и управление через Telegram

* **Вход по SPAKE2 (`Ed25519`) и привязка к HWID:**
  * Бот запрашивает одноразовый код формата `<4-значный_id>-<8-значный_секрет>` (Redis `otp_id:<id>`, TTL `120` с, не более `5` попыток).
  * Клиент (внутри Rust `SessionCryptoManager`) и сервер (`spake2.js`) выполняют обмен точками `POST /api/auth/exchange` и взаимное HMAC-подтверждение `POST /api/auth/exchange/confirm` (`proof` и `server_proof`), не передавая сам секретный код по сети.
  * Аппаратный идентификатор `device_id` (Windows `MachineGuid` + бренд/вендор CPU; если `MachineGuid` недоступен — CPU/RAM) хэшируется на сервере через `HMAC-SHA256(deviceId, JWT_SECRET)` в `deviceHash` и проверяется при рефреше токенов и подключении WISP.
* **Разделение сессионных ключей (`HKDF-SHA256`):** из общего мастер-ключа SPAKE2 на сервере и в Rust выводятся независимые 256-битные ключи:
  * `wispKey` (`AES-256-GCM`) — шифрование бинарных фреймов WISP-туннеля;
  * `wispMacKey` (`HMAC-SHA256`) — подпись WebSocket handshake `X-Wisp-Signature` (с окном времени 1 час);
  * `apiKey` (`AES-256-GCM`) — шифрование/расшифровка авторизованных API-запросов и ответов (`X-Encrypted-Payload: 1`, `X-Session-Uid`). Pre-auth запросы до логина (`/api/device/event`, `/api/auth/exchange*`) идут обычным JSON поверх HTTPS.
* **Защита памяти и ограничения:** все криптоключи, токены туннеля и буферы SPAKE2 в Rust обёрнуты в `zeroize`/`ZeroizeOnDrop`. При снятии дампа живого процесса до логаута/закрытия или на уровне ОС (Prefetch, Amcache, `$MFT`, системные логи, локально сохранённые файлы в `%USERPROFILE%\Downloads`) следы самой ОС приложением не модифицируются.
* **Пулы поддоменов и фильтрация:** API и WISP распределяются между `stream.*`, `cdn.*`, `media.*`, `edge.*`, `assets.*`. Сервер фильтрует HTTP и WebSocket по IP/CIDR-whitelist из PostgreSQL; доступ к боту ограничен по `ADMIN_ID` и TG-whitelist. В БД фиксируются `device_events` (TTL 30 дней) и метаданные `wisp_logs` (`target_host`, `target_port`, TTL 3 дня).
* **Удалённые команды по SSE (`/api/events`):** `SseService.js` отправляет `X-Accel-Buffering: no` (отключает буферизацию Nginx) и отражает CORS `Origin`, а клиент подключается с `openWhenHidden: true`, чтобы команды доходили и при свёрнутом или скрытом окне:
  * `find` — показывает поверх экрана всплывающий баннер `find-widget` для поиска устройства;
  * `norm` — возвращает клиент в маскировочный режим, обнуляет сессионные ключи и закрывает WISP-сокеты;
  * `del` — обнуляет ключи/туннель в памяти (`zeroize`), закрывает WebView и через нативный headless-worker (без `powershell.exe` и без `CREATE_BREAKAWAY_FROM_JOB`, с `cmd.exe` fallback при запрете запуска копии из `%TEMP%`) перезаписывает случайными байтами и удаляет `.exe` и `%TEMP%\ShellCache\s_<pid>` с повторными попытками.
* **Команды Telegram-бота (`telegram_bot/app/routers/`):**
  * `/start`, `/help` — регистрация и инструкция;
  * `/login`, `/code`, `/otp` — генерация одноразового кода `372://<id>-<секрет>` (сообщения автоудаляются по TTL);
  * `/admin` — панель администратора: юзеры и HWID-имена, логи устройств/WISP, статистика трафика/доменов, управление IP/TG whitelist и отправка `find` / `norm` / `del`.

---

## Стек технологий

| Компонент | Технологии |
|---|---|
| **Desktop Core** | Rust, Tauri v2, Tokio, `tokio-tungstenite`, `spake2`, `hkdf`, `hmac`, `aes-gcm`, `zeroize`, `webview2-com`, Win32 / WinHTTP API |
| **Web Engine** | Microsoft Edge WebView2 (InPrivate / Incognito) |
| **Desktop UI** | Vue 3, Vite, Pinia, Tailwind CSS, Axios |
| **Backend Gateway** | Node.js 18+, Fastify, `ws`, `@noble/curves`, `pg`, `redis`, `jsonwebtoken`, SSE |
| **Базы данных** | PostgreSQL 15, Redis 7 |
| **Telegram Bot** | Python 3.10+, `aiogram` 3.x, `aiohttp` |
| **Инфраструктура** | Docker (`node:18-alpine`, `python:3.10-slim`), Docker Compose, GitHub Actions, Nginx |

---

## Структура репозитория

```text
.
├── backend/                  # Fastify API (api/v1, repositories, schemas, models, services, migrations) и тесты
├── desktop/                  # Десктопный клиент (Vue 3 фронтенд + Rust/Tauri src-tauri)
├── telegram_bot/             # Telegram-бот (routers, services, repositories, middlewares, filters, keyboards, schemas, states, pyproject.toml, tests)
├── .github/workflows/        # CI (bot: ruff/mypy/compile/pytest; backend: eslint/test; desktop: eslint/rustfmt) и автодеплой на VPS
├── docker-compose.yml        # Сервисы db, redis, backend (127.0.0.1:9000 -> 8080) и bot
├── Dockerfile                # Образ backend на node:18-alpine
├── README.md                 # Документация на английском (основная)
├── README.ru.md              # Документация на русском
├── .env.example              # Шаблон переменных окружения сервера
└── desktop/.env.example      # Шаблон переменных окружения сборки клиента
```

---

## Сборка и запуск

### 1. Серверная часть (VPS)

1. Создайте `.env` в корне репозитория на основе шаблона:
   ```bash
   cp .env.example .env
   ```

2. Заполните `.env`:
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

3. Запустите стек через Docker Compose:
   ```bash
   docker compose up -d --build
   ```
   При запуске `backend` применяет SQL-миграции из `backend/migrations/versions/` (таблица `schema_migrations`). Для ручного управления есть `npm --prefix backend run migrate`, `migrate:status` и `migrate:create <name>`. Внутренние пробы `/health` и `/ready` проверяют PostgreSQL и Redis (доступны только с loopback/Docker bridge без прокси-заголовков или по `x-bot-token`) и используются в healthcheck Docker Compose и при проверке деплоя в CI. Контейнер слушает `127.0.0.1:9000` -> `8080`; перед ним нужен Nginx с TLS (`HTTPS`/`WSS`) для основного домена и `stream.*`, `cdn.*`, `media.*`, `edge.*`, `assets.*`. Эндпоинт `GET /api/browser/download/:filename` раздаёт `.exe` из `./releases`.

### 2. Десктопный клиент (Windows 10/11 x64)

Требуются Rust Toolchain (`>= 1.77.2`), Node.js 18+ и WebView2 Runtime.

1. Создайте `desktop/.env` на базе `desktop/.env.example`:
   ```bash
   cp desktop/.env.example desktop/.env
   ```
   Укажите `VITE_API_BASE` и `VITE_API_DOMAIN` (захардкоженные ключи не используются). `VITE_UPSTREAM_PROXY=http://host:port` необязателен (и может переопределяться в рантайме через `WISPR_UPSTREAM_PROXY`): если он не задан или недоступен, клиент автоматически пробует системный прокси Windows (`WinHTTP`: PAC/ручной/WPAD) и затем выходит напрямую — как для pre-login/API-запросов, так и для WISP.

2. Установите зависимости:
   ```bash
   npm --prefix desktop install
   ```

3. Запуск в режиме разработки / релизная сборка портативного `.exe`:
   ```bash
   npm run tauri:dev
   npm --prefix desktop exec -- tauri build --no-bundle
   ```
   Готовый бинарник собирается в `desktop/src-tauri/target/release/secure-browser.exe`. Для автономного `.exe` нужно использовать именно `tauri build --no-bundle` (обычный `cargo build` собирает debug-сборку, которая смотрит на `devUrl` `http://127.0.0.1:1493`).

### 3. Тесты и проверки

```bash
cargo test --manifest-path desktop/src-tauri/Cargo.toml
cargo fmt --manifest-path desktop/src-tauri/Cargo.toml -- --check
npm --prefix desktop run lint
npm --prefix backend run lint && npm --prefix backend test
pip install -r telegram_bot/requirements.txt -r telegram_bot/requirements-dev.txt
(cd telegram_bot && ruff check . && ruff format --check . && mypy app && python -m compileall -q app tests && python -m pytest -v)
```

---

## Лицензия

Проект распространяется под лицензией **[MIT](LICENSE)**.
