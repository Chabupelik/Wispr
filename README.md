# Wispr

Десктопный браузер для Windows с двумя режимами работы: маскировочной оболочкой под обычный браузер и изолированной сессией поверх собственного WebSocket-туннеля (WISP). Для входа в защищённый режим используется одноразовый код (`id-секрет`) из Telegram-бота с zero-knowledge обменом ключами SPAKE2, без хранения постоянных паролей, общих ключей или истории посещений на устройстве клиента.

---

## Архитектура

Проект состоит из трёх основных частей: **Desktop Client** (Windows, Rust/Tauri v2 + Vue 3 + WebView2), **Backend Gateway** (Node.js/Fastify + собственный WISP-шлюз, PostgreSQL, Redis) и **Telegram Bot** (Python/aiogram).

```text
┌────────────────────────────────────────────────────────────────────────┐
│                       Desktop Client (Windows)                         │
│     Vue 3 UI  │  WebView2 (InPrivate)  │  Loopback Proxy (Rust/Tokio)  │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ HTTPS /api/* , SSE /api/events
                                    │ WSS /v1/live/<jwt> (WISP + AES-GCM)
┌───────────────────────────────────▼────────────────────────────────────┐
│                    Backend Gateway (Fastify, Node.js)                  │
│  ┌──────────────────────────────────────────────────────────────────┐  │
│  │ WispGateway (ws): мультиплексирование TCP-стримов, flow control   │  │
│  ├──────────────────────────────────────────────────────────────────┤  │
│  │ Auth, IP/TG Whitelist, Traffic/LogService, SSE Remote Control    │  │
│  └───────────────┬──────────────────────────────────┬───────────────┘  │
└──────────────────┼──────────────────────────────────┼──────────────────┘
                   │                                  │
┌──────────────────▼──────────────┐       ┌───────────▼──────────────────┐
│          PostgreSQL 15          │       │           Redis 7            │
│ Пользователи, whitelist, события│       │ OTP (120 с), сессии, трафик  │
└─────────────────────────────────┘       └──────────────────────────────┘
                   ▲
                   │ HTTP API (x-bot-token)
┌──────────────────┴──────────────┐
│     Telegram Bot (aiogram)      │
│ OTP-вход, логи, управление ПК   │
└─────────────────────────────────┘
```

### Как устроен сетевой контур

* **Локальный loopback-прокси (`127.0.0.1:<port>`):** на старте клиента ядро Rust поднимает локальный TCP-прокси и передаёт его в WebView2 через `--proxy-server`. В обычном режиме прокси работает в `ProxyMode::Transparent` (прямой выход в сеть либо через `VITE_UPSTREAM_PROXY`, если он задан при сборке). После входа в скрытый режим прокси переключается в `ProxyMode::Tunnel`.
* **WISP over WebSocket (`wisp.rs` <-> `WispGateway.js`):** весь HTTP/HTTPS-трафик (`CONNECT` и обычные HTTP-запросы) мультиплексируется в виде TCP-стримов (`WISP_STREAM_TCP`) внутри одного WebSocket-соединения. Поддержка UDP-туннелирования не используется; в WebView2 отключены QUIC (`--disable-quic`) и не-проксированный WebRTC UDP (`--force-webrtc-ip-handling-policy=disable_non_proxied_udp`).
* **Killswitch и переподключение:** в режиме `Tunnel` при отсутствии живого WISP-соединения локальный прокси сразу отвечает `502` и не выпускает запросы в прямой канал. При обрыве связи `TunnelManager` автоматически переподключает WebSocket с нарастающей паузой.
* **Обратное давление и задержки:** на сокетах включён `TCP_NODELAY`, отключено сжатие WebSocket (`perMessageDeflate: false`), работает управление окном передачи (`WISP_TYPE_CONTINUE`) и fair-scheduling между активными потоками. На стороне бэкенда встроен DNS-кэш с приоритетом IPv4 и SSRF-фильтр `isBlockedIp`, отклоняющий loopback, приватные, CGNAT и link-local адреса.

---

## Режимы работы и изоляция в клиенте

* **Маскировочный режим (Decoy):** интерфейс стилизован под Google Chrome (`FakeChromeView.vue`) со стартовой вкладкой `google.com`. Чтобы перейти в защищённый режим, пользователь вводит в адресную строку `372://<id>-<8-значный_код>` из Telegram-бота.
* **Защищённый режим:** отдельное окно интерфейса (`BrowserView.vue`) со своей стартовой страницей (по умолчанию поиск идёт через DuckDuckGo), поддержкой нескольких вкладок и `target="_blank"`, масштабированием (`50%–250%`), загрузками в `%USERPROFILE%\Downloads` (с декодированием имён файлов и автозакрытием пустых download-вкладок), а также полноэкранным режимом с перехватом `F11`/`Esc` на уровне WebView2 и низкоуровневого Windows hook. По кнопке «Выйти» вкладки закрываются, туннель останавливается, ключи затираются (`zeroize`) и клиент возвращается в обычный режим.
* **Хранение данных и очистка:** дочерние вкладки WebView2 запускаются с `.incognito(true)`, минимальным дисковым/медиа-кэшем и изолированной по PID рабочей папкой `%TEMP%\ShellCache\s_<pid>`. Устаревшие папки очищаются при старте, а при выходе или самоуничтожении ключи/учётные данные в RAM затираются через `zeroize`, WebView закрываются, и нативный worker очищает `%TEMP%\ShellCache\s_<pid>` без PowerShell.
* **Переопределение среды:** используется кастомный User-Agent и флаг `--disable-blink-features=AutomationControlled` с отключением `UserAgentClientHint`; в документ дополнительно инжектируется `navigator.userAgentData`. Всплывающие окна меню и загрузок привязаны к главному окну и скрываются синхронно в Rust при перетаскивании, изменении размера или потере фокуса.

---

## Безопасность и управление через Telegram

* **Вход по SPAKE2 и привязка к HWID:** `POST /api/auth/exchange` и `POST /api/auth/exchange/confirm` реализуют zero-knowledge обмен ключами SPAKE2 (Ed25519) по одноразовому коду (`id-секрет`, TTL 120 с, лимит 5 попыток), не передавая сам код по сети. Клиент передаёт аппаратный идентификатор устройства (`MachineGuid` + данные CPU/памяти), из которого на сервере считается `HMAC-SHA256(deviceId, JWT_SECRET)` и зашивается в access/refresh JWT. В Redis хранятся активный `deviceHash` и сессионные ключи: при входе с нового устройства старая сессия отклоняется на `/api/auth/refresh` и при подключении туннеля, а прежние WISP-сокеты сбрасываются.
* **Разделение сессионных ключей (HKDF-SHA256):** из общего мастер-ключа SPAKE2 на сервере и внутри Rust-ядра клиента выводятся отдельные 256-битные ключи:
  * `wispKey` (`AES-256-GCM`) — шифрование бинарных фреймов WISP-туннеля;
  * `wispMacKey` (`HMAC-SHA256`) — подпись WebSocket handshake `/v1/live/<token>` (`X-Wisp-Signature` + проверка метки времени);
  * `apiKey` (`AES-256-GCM`) — шифрование/расшифровка защищённых API-запросов и ответов с заголовками `X-Encrypted-Payload: 1` и `X-Session-Uid`.
* **Пулы поддоменов:** клиент и эндпоинт `/api/tunnel/assign` распределяют API/WISP-подключения между поддоменами `stream.*`, `cdn.*`, `media.*`, `edge.*` и `assets.*` основного домена.
* **Whitelist и аудит:** HTTP-запросы и WebSocket upgrade фильтруются на сервере по IP/CIDR-whitelist из PostgreSQL (за исключением запросов бота с `x-bot-token`); доступ к боту ограничен по `ADMIN_ID` и списку разрешённых Telegram ID. В БД сохраняются события устройств (`open`, `login`, `close` с автоочисткой через 30 дней) и метаданные WISP-подключений (`target_host` и `target_port` без полных URL и содержимого, с автоочисткой через 3 дня).
* **Удалённые команды по SSE (`/api/events`):**
  * `find` — показывает на экране клиента всплывающий баннер идентификации устройства;
  * `norm` — принудительно возвращает клиент в обычный режим, обнуляет ключи сессии и закрывает активные WISP-сокеты;
  * `del` — обнуляет ключи/секреты в RAM (`zeroize`), закрывает WebView и через нативный helper (без PowerShell и `CREATE_BREAKAWAY_FROM_JOB`) шредит случайными байтами и удаляет текущий `.exe` и `%TEMP%\ShellCache\s_<pid>`.
* **Команды и функции Telegram-бота (`telegram_bot/app/routers/`):**
  * `/start`, `/help` — регистрация пользователя и подсказка по входу;
  * `/login`, `/code`, `/otp` — генерация одноразового кода входа `id-секрет` (сообщения автоматически удаляются через 2 минуты);
  * `/admin` — панель администратора с управлением пользователями и HWID-именами, просмотром логов устройств и WISP-хостов, статистикой трафика из Redis, редактированием IP/TG whitelist и отправкой команд `find` / `norm` / `del`.

---

## Стек технологий

| Компонент | Технологии |
|---|---|
| **Desktop Core** | Rust, Tauri v2, Tokio, `tokio-tungstenite`, `aes-gcm`, `webview2-com`, Win32 API |
| **Web Engine** | Microsoft Edge WebView2 (InPrivate / Incognito) |
| **Desktop UI** | Vue 3, Vite, Pinia, Tailwind CSS, Axios |
| **Backend Gateway** | Node.js 18+, Fastify, `ws` (`WispSession`), `jsonwebtoken`, SSE |
| **Базы данных** | PostgreSQL 15, Redis 7 |
| **Telegram Bot** | Python 3.10+, `aiogram` 3.x, `aiohttp` |
| **Инфраструктура** | Docker, Docker Compose, GitHub Actions, reverse proxy (Nginx) |

---

## Структура репозитория

```text
.
├── backend/                  # Fastify API (api/v1, repositories, schemas, models, services, migrations) и тесты
├── desktop/                  # Десктопный клиент (Vue 3 фронтенд + Rust/Tauri src-tauri)
├── telegram_bot/             # Telegram-бот (aiogram: routers, services, repositories, keyboards, states)
├── .github/workflows/        # Автоматическая проверка и деплой backend/bot на VPS
├── docker-compose.yml        # Сервисы db, redis, backend (127.0.0.1:9000 -> 8080) и bot
├── Dockerfile                # Контейнер Node.js 18 для backend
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
   При запуске `backend` автоматически применяет версионированные SQL-миграции из `backend/migrations/versions/` (состояние фиксируется в таблице `schema_migrations`). Для ручного запуска или создания новой миграции доступны команды `npm --prefix backend run migrate`, `npm --prefix backend run migrate:status` и `npm --prefix backend run migrate:create <name>`. Контейнер `backend` слушает `127.0.0.1:9000` (проброс на `8080`), перед ним должен стоять Nginx с TLS (`HTTPS` / `WSS`) для основного домена и поддоменов `stream.*`, `cdn.*`, `media.*`, `edge.*`, `assets.*`. Эндпоинт `GET /api/browser/download/:filename` раздаёт сборки из папки `./releases`, примонтированной в контейнер.

### 2. Десктопный клиент (Windows 10/11 x64)

Для сборки требуются Rust Toolchain, Node.js 18+ и WebView2 Runtime.

1. Создайте `desktop/.env` на базе `desktop/.env.example`:
   ```bash
   cp desktop/.env.example desktop/.env
   ```
   Укажите реальные значения `VITE_API_BASE` и `VITE_API_DOMAIN` (захардкоженные ключи/соли больше не используются — сессионные ключи выводятся динамически через SPAKE2). При необходимости выхода через промежуточный HTTP-прокси можно задать `VITE_UPSTREAM_PROXY=http://host:port`.

2. Установите зависимости:
   ```bash
   npm --prefix desktop install
   ```

3. Запуск в режиме разработки:
   ```bash
   npm run tauri:dev
   ```

4. Релизная сборка портативного `.exe`:
   ```bash
   npm --prefix desktop exec -- tauri build --no-bundle
   ```
   Готовый бинарник собирается в `desktop/src-tauri/target/release/secure-browser.exe`.

### 3. Тесты

```bash
cargo test --manifest-path desktop/src-tauri/Cargo.toml
npm --prefix backend test
python -m unittest discover -s telegram_bot/tests -t telegram_bot -p "test_*.py" -v
```

---

## Лицензия

Проект распространяется под лицензией **[MIT](LICENSE)**.
