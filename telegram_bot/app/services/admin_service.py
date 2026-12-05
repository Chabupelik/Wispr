from __future__ import annotations

from datetime import datetime
from typing import Any

from aiogram.types import InlineKeyboardMarkup

from app.keyboards.admin import (
    admin_main_keyboard,
    back_to_admin_keyboard,
    delete_app_confirm_keyboard,
    logs_empty_keyboard,
    logs_page_keyboard,
    user_profile_keyboard,
    users_list_keyboard,
    wisp_stats_keyboard,
    wisp_stats_period_keyboard,
)
from app.repositories.backend_api import BackendApiRepository
from app.schemas.response import BotReply
from app.states.admin import AdminStates
from app.utils.formatting import (
    compute_period_bounds,
    format_bytes,
    format_msk_datetime,
    parse_msk_period_to_utc_iso,
)


class AdminService:
    """Admin panel workflows, user management, log views, and remote PC commands."""

    def __init__(self, api_repo: BackendApiRepository) -> None:
        self.api_repo = api_repo

    # ---- General Panel & Cancel ----

    @staticmethod
    def cancel_action(current_state: str | None) -> BotReply | None:
        if current_state is None:
            return None
        return BotReply(
            answer="✅ Действие отменено.",
            clear_state=True,
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=30,
        )

    @staticmethod
    def open_panel() -> BotReply:
        return BotReply(
            clear_state=True,
            answer="🛠 *Панель администратора*\n\nВыберите раздел для управления белыми списками:",
            reply_markup=admin_main_keyboard(),
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def back_to_panel() -> BotReply:
        return BotReply(
            edit="🛠 *Панель администратора*\n\nВыберите раздел для управления белыми списками:",
            reply_markup=admin_main_keyboard(),
        )

    # ---- Users & Remote Control ----

    async def build_users_page(self, page: int) -> tuple[str, InlineKeyboardMarkup]:
        users = await self.api_repo.list_users()
        per_page = 8
        total_pages = max(1, (len(users) + per_page - 1) // per_page)
        page = max(0, min(page, total_pages - 1))

        page_users = users[page * per_page : (page + 1) * per_page]
        text = (
            "🧑‍💻 *Зарегистрированные юзеры*\n\n"
            f"Всего в базе: {len(users)}\nСтраница: {page + 1}/{total_pages}"
        )
        return text, users_list_keyboard(page_users, page, total_pages)

    async def open_users(self, page: int = 0) -> BotReply:
        text, kb = await self.build_users_page(page)
        return BotReply(edit=text, reply_markup=kb)

    async def paginate_users(self, callback_data: str | None) -> BotReply:
        page = int((callback_data or "u_page:0").split(":", 1)[1])
        return await self.open_users(page)

    async def build_user_profile(self, user_id: str) -> tuple[str, InlineKeyboardMarkup] | None:
        users = await self.api_repo.list_users()
        user = next((x for x in users if str(x["id"]) == user_id), None)
        if not user:
            return None

        traffic_data = await self.api_repo.fetch_traffic()
        t = traffic_data.get(user_id, {})

        connected = t.get("connected", False)
        domain = t.get("domain")
        session_bytes = t.get("sessionBytes", 0)
        total_bytes = t.get("totalBytes", 0)

        status_emoji = "🟢" if connected else "🔴"
        status_text = "Онлайн" if connected else "Офлайн"

        hwid = t.get("hwid")
        hwid_name = t.get("hwid_name")
        hw_str = hwid_name if hwid_name else f"`{hwid}`" if hwid else "Нет данных"

        text = (
            "👤 *Профиль пользователя*\n\n"
            f"*ID в базе:* `{user['id']}`\n"
            f"*TG ID:* `{user.get('telegram_id', 'Не привязан')}`\n"
            f"*Имя/Логин:* {user['username']}\n"
            f"*ПК:* {hw_str}\n\n"
            f"{status_emoji} *Статус:* {status_text}\n"
        )
        if connected and domain:
            text += f"🌐 *Поддомен:* `{domain}`\n"
        text += (
            f"📥 *Трафик (сессия):* {format_bytes(session_bytes)}\n"
            f"📊 *Трафик (всего):* {format_bytes(total_bytes)}"
        )
        return text, user_profile_keyboard(str(user["id"]))

    async def view_user(self, callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        profile = await self.build_user_profile(uid)
        if not profile:
            return BotReply(alert="Пользователь не найден", show_alert=True)
        text, kb = profile
        return BotReply(edit=text, reply_markup=kb)

    @staticmethod
    def confirm_delete_app(callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        return BotReply(
            edit=(
                "⚠️ *Удалить браузер на устройстве безвозвратно?*\n\n"
                "После подтверждения браузер закроется, его .exe будет затёрт нулями и удалён."
            ),
            reply_markup=delete_app_confirm_keyboard(uid),
        )

    async def execute_delete_app(self, callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        if await self.api_repo.send_command(uid, "del"):
            return BotReply(
                alert="Команда отправлена! Браузер будет удалён.",
                show_alert=True,
                delete_source=True,
            )
        return BotReply(alert="Ошибка отправки команды", show_alert=True)

    async def delete_user(self, callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        if await self.api_repo.delete_user(uid):
            text, kb = await self.build_users_page(0)
            return BotReply(
                alert="Пользователь удален!", show_alert=True, edit=text, reply_markup=kb
            )
        return BotReply(alert="Ошибка сервера", show_alert=True)

    async def send_command(self, callback_data: str | None) -> BotReply:
        _, cmd, uid = (callback_data or "").split(":", 2)
        ok = await self.api_repo.send_command(uid, cmd)
        return BotReply(
            alert="Команда отправлена!" if ok else "Ошибка отправки команды",
            show_alert=True,
        )

    @staticmethod
    def prompt_rename_user(callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        return BotReply(
            state_data={"edit_user_id": uid},
            next_state=AdminStates.waiting_for_user_new_name,
            answer="✏️ Введите новое имя для этого пользователя:",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def submit_rename_user(
        self, raw_name: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        uid = state_data.get("edit_user_id", "")
        new_name = (raw_name or "").strip()
        ok = await self.api_repo.update_user(uid, new_name)
        return BotReply(
            answer=(
                f"✅ Имя пользователя обновлено на '{new_name}'."
                if ok
                else "❌ Ошибка сервера при обновлении имени."
            ),
            clear_state=True,
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def get_user_hwid(self, user_id: str) -> str | None:
        traffic_data = await self.api_repo.fetch_traffic()
        return traffic_data.get(user_id, {}).get("hwid")

    async def prompt_user_hwid_name(self, callback_data: str | None) -> BotReply:
        uid = (callback_data or "").split(":", 1)[1]
        hwid = await self.get_user_hwid(uid)
        if not hwid:
            return BotReply(alert="Нет известного HWID для этого пользователя", show_alert=True)
        return BotReply(
            state_data={"hwid_to_name": hwid},
            next_state=AdminStates.waiting_for_hwid_name,
            answer=f"💻 Введите новое название для ПК с HWID:\n`{hwid}`",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def prompt_global_hwid() -> BotReply:
        return BotReply(
            next_state=AdminStates.waiting_for_global_hwid,
            answer="💻 Введите HWID компьютера, которому хотите назначить имя:\n\n(Для отмены введите /cancel)",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def submit_global_hwid(raw_hwid: str | None) -> BotReply:
        hwid = (raw_hwid or "").strip()
        return BotReply(
            state_data={"global_hwid_to_name": hwid},
            next_state=AdminStates.waiting_for_global_hwid_name,
            answer=f"💻 Введите название для ПК с HWID:\n`{hwid}`\n\n(Для отмены введите /cancel)",
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def _save_hwid_name_reply(self, hwid: str, raw_name: str | None) -> BotReply:
        new_name = (raw_name or "").strip()
        ok = await self.api_repo.save_hwid_name(hwid, new_name)
        return BotReply(
            answer=(
                f"✅ Название ПК успешно сохранено: '{new_name}' для HWID: `{hwid}`"
                if ok
                else "❌ Ошибка сервера при сохранении названия ПК."
            ),
            clear_state=True,
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def submit_user_hwid_name(
        self, raw_name: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        return await self._save_hwid_name_reply(state_data.get("hwid_to_name", ""), raw_name)

    async def submit_global_hwid_name(
        self, raw_name: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        return await self._save_hwid_name_reply(state_data.get("global_hwid_to_name", ""), raw_name)

    # ---- Device Events ----

    async def build_device_logs_page(
        self, page: int, filter_user: str | None = None
    ) -> tuple[str, InlineKeyboardMarkup]:
        try:
            status, data = await self.api_repo.fetch_device_events(filter_user)
            if status != 200:
                print(f"DEBUG: /api/admin/device_events returned {status} - {data}")
                return (
                    f"❌ Ошибка сервера при получении логов.\nСтатус: {status}\nТекст: {str(data)[:100]}",
                    back_to_admin_keyboard(),
                )

            events = data.get("events", []) if isinstance(data, dict) else []
            filter_str = f" (Поиск: `{filter_user}`)" if filter_user else ""
            if not events:
                return (
                    f"📜 *Логи устройств*{filter_str}\n\nПусто.",
                    logs_empty_keyboard("devlogs", bool(filter_user)),
                )

            per_page = 10
            total_pages = max(1, (len(events) + per_page - 1) // per_page)
            page = max(0, min(page, total_pages - 1))
            page_events = events[page * per_page : (page + 1) * per_page]

            text = f"📜 *Логи устройств*{filter_str}\nСтраница: {page + 1}/{total_pages}\n\n"
            for ev in page_events:
                device_name = ev.get("device_name")
                device_label = (
                    f"💻 {device_name}" if device_name else f"`{ev.get('device_id', 'Unknown')}`"
                )
                event_type = str(ev.get("event_type", "Unknown")).upper()
                browser_type = ev.get("browser_type", "Unknown")
                username = ev.get("username")
                created_at = format_msk_datetime(ev.get("created_at"))

                type_emoji = (
                    "🟢" if event_type == "OPEN" else "🔴" if event_type == "CLOSE" else "🔑"
                )
                browser_str = "🕵️ Скрытый" if browser_type == "hidden" else "🌐 Обычный"
                user_str = f"👤 {username}" if username else "👤 Без логина"

                text += f"{type_emoji} {device_label}\n"
                text += f"   {browser_str} | {user_str} | {event_type} | 🕒 {created_at}\n\n"

            text += f"\n\n🕒 Последнее обновление: {datetime.now().strftime('%H:%M:%S')}"
            return text, logs_page_keyboard("devlogs", page, total_pages, bool(filter_user))
        except Exception as e:
            print("API error device events:", e)
            return "❌ Ошибка сети при получении логов.", back_to_admin_keyboard()

    async def open_device_logs(self) -> BotReply:
        text, kb = await self.build_device_logs_page(0, None)
        return BotReply(state_data={"devlogs_filter_user": None}, edit=text, reply_markup=kb)

    async def paginate_device_logs(
        self, callback_data: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        page = int((callback_data or "admin_devlogsPage:0").split(":", 1)[1])
        text, kb = await self.build_device_logs_page(page, state_data.get("devlogs_filter_user"))
        return BotReply(edit=text, reply_markup=kb)

    async def clear_device_logs(self, state_data: dict[str, Any]) -> BotReply:
        status, resp_text = await self.api_repo.clear_device_events()
        print(f"DEBUG: DELETE /api/admin/device_events returned {status} - {resp_text}")
        text, kb = await self.build_device_logs_page(0, state_data.get("devlogs_filter_user"))
        return BotReply(alert="Логи очищены!", show_alert=True, edit=text, reply_markup=kb)

    @staticmethod
    def prompt_device_logs_filter() -> BotReply:
        return BotReply(
            next_state=AdminStates.waiting_for_devlogs_user,
            answer="🔍 Введите логин пользователя для фильтрации логов:\n\n(Для отмены введите /cancel)",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def clear_device_logs_filter(self) -> BotReply:
        text, kb = await self.build_device_logs_page(0, None)
        return BotReply(
            state_data={"devlogs_filter_user": None},
            alert="Фильтр сброшен!",
            show_alert=True,
            edit=text,
            reply_markup=kb,
        )

    async def apply_device_logs_filter(self, raw_user: str | None) -> BotReply:
        username = (raw_user or "").strip()
        text, kb = await self.build_device_logs_page(0, username)
        return BotReply(
            state_data={"devlogs_filter_user": username},
            exit_state=True,
            answer=text,
            reply_markup=kb,
            auto_delete_trigger=True,
            auto_delete_delay=300,
        )

    # ---- WISP Access Logs ----

    async def build_wisp_logs_page(
        self, page: int, filter_user: str | None = None
    ) -> tuple[str, InlineKeyboardMarkup]:
        per_page = 10
        try:
            status, data = await self.api_repo.fetch_wisp_logs(
                page=page, limit=per_page, username=filter_user
            )
            if status != 200:
                print(f"DEBUG: /api/admin/wisp_logs returned {status} - {data}")
                return (
                    f"❌ Ошибка сервера при получении логов.\nСтатус: {status}\nТекст: {str(data)[:100]}",
                    back_to_admin_keyboard(),
                )

            events = data.get("events", []) if isinstance(data, dict) else []
            total = int(data.get("total", 0)) if isinstance(data, dict) else 0
            filter_str = f" (Поиск: `{filter_user}`)" if filter_user else ""

            if not events:
                return (
                    f"🌐 *Логи Wisp*{filter_str}\n\nПусто.",
                    logs_empty_keyboard("wisplogs", bool(filter_user)),
                )

            total_pages = max(1, (total + per_page - 1) // per_page)
            text = f"🌐 *Логи Wisp*{filter_str}\nСтраница: {page + 1}/{total_pages} (Всего: {total})\n\n"
            for ev in events:
                host = ev.get("target_host", "Unknown")
                port = ev.get("target_port", "Unknown")
                username = ev.get("username")
                telegram_id = ev.get("telegram_id", "Unknown")
                created_at = format_msk_datetime(ev.get("created_at"))
                user_str = f"{username} / {telegram_id}" if username else f"{telegram_id}"

                text += f"🌐 `{host}:{port}`\n"
                text += f"   👤 {user_str}\n"
                text += f"   🕒 {created_at}\n\n"

            text += f"\n\n🕒 Последнее обновление: {datetime.now().strftime('%H:%M:%S')}"
            return text, logs_page_keyboard("wisplogs", page, total_pages, bool(filter_user))
        except Exception as e:
            print("API error wisp logs:", e)
            return "❌ Ошибка сети при получении логов.", back_to_admin_keyboard()

    async def open_wisp_logs(self) -> BotReply:
        text, kb = await self.build_wisp_logs_page(0, None)
        return BotReply(state_data={"wisplogs_filter_user": None}, edit=text, reply_markup=kb)

    async def paginate_wisp_logs(
        self, callback_data: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        page = int((callback_data or "admin_wisplogsPage:0").split(":", 1)[1])
        text, kb = await self.build_wisp_logs_page(page, state_data.get("wisplogs_filter_user"))
        return BotReply(edit=text, reply_markup=kb)

    async def clear_wisp_logs(self, state_data: dict[str, Any]) -> BotReply:
        status, resp_text = await self.api_repo.clear_wisp_logs()
        print(f"DEBUG: DELETE /api/admin/wisp_logs returned {status} - {resp_text}")
        text, kb = await self.build_wisp_logs_page(0, state_data.get("wisplogs_filter_user"))
        return BotReply(alert="Логи очищены!", show_alert=True, edit=text, reply_markup=kb)

    @staticmethod
    def prompt_wisp_logs_filter() -> BotReply:
        return BotReply(
            next_state=AdminStates.waiting_for_wisplogs_user,
            answer="🔍 Введите логин, TG ID или домен для фильтрации логов:\n\n(Для отмены введите /cancel)",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def clear_wisp_logs_filter(self) -> BotReply:
        text, kb = await self.build_wisp_logs_page(0, None)
        return BotReply(
            state_data={"wisplogs_filter_user": None},
            alert="Фильтр сброшен!",
            show_alert=True,
            edit=text,
            reply_markup=kb,
        )

    async def apply_wisp_logs_filter(self, raw_user: str | None) -> BotReply:
        username = (raw_user or "").strip()
        text, kb = await self.build_wisp_logs_page(0, username)
        return BotReply(
            state_data={"wisplogs_filter_user": username},
            exit_state=True,
            answer=text,
            reply_markup=kb,
            auto_delete_trigger=True,
            auto_delete_delay=300,
        )

    # ---- WISP Stats ----

    async def build_wisp_stats_page(
        self,
        page: int,
        *,
        filter_user: str | None = None,
        start_date: str | None = None,
        end_date: str | None = None,
        period_name: str = "all",
    ) -> tuple[str, InlineKeyboardMarkup]:
        per_page = 10
        try:
            status, data = await self.api_repo.fetch_wisp_stats(
                page=page,
                limit=per_page,
                username=filter_user,
                start_date=start_date,
                end_date=end_date,
            )
            if status != 200:
                return f"❌ Ошибка сервера.\nСтатус: {status}", back_to_admin_keyboard()

            stats = data.get("stats", []) if isinstance(data, dict) else []
            total_hosts = int(data.get("total_hosts", 0)) if isinstance(data, dict) else 0
            total_requests = int(data.get("total_requests", 0)) if isinstance(data, dict) else 0

            period_labels = {
                "today": "Сегодня",
                "yesterday": "Вчера",
                "custom": "Свой промежуток",
            }
            period_str = period_labels.get(period_name, "За всё время")
            user_str = (
                filter_user
                if (filter_user and filter_user.lower() != "все")
                else "Все пользователи"
            )

            text = (
                f"📊 *Статистика Wisp*\n👤 Пользователь: `{user_str}`\n📅 Период: `{period_str}`\n\n"
                f"Всего запросов: `{total_requests}`\nУникальных сайтов: `{total_hosts}`\n\n"
            )
            total_pages = max(1, (total_hosts + per_page - 1) // per_page)
            if not stats:
                text += "Нет данных за выбранный период."
            else:
                for row in stats:
                    text += f"🌐 `{row.get('target_host', 'Unknown')}` — {row.get('req_count', 0)} запроса(ов)\n"
                text += f"\nСтраница {page + 1}/{total_pages}"

            return text, wisp_stats_keyboard(page, total_pages)
        except Exception as e:
            print("API error wisp stats:", e)
            return "❌ Ошибка сети при получении статистики.", back_to_admin_keyboard()

    @staticmethod
    def prompt_wisp_stats_user() -> BotReply:
        return BotReply(
            next_state=AdminStates.waiting_for_wispstats_user,
            answer=(
                "📊 Введите логин или TG ID пользователя для сбора статистики "
                "(или отправьте `все` для общей статистики):\n\n(Для отмены введите /cancel)"
            ),
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def apply_wisp_stats_user(raw_user: str | None) -> BotReply:
        username = (raw_user or "").strip()
        return BotReply(
            state_data={"wispstats_user": username},
            exit_state=True,
            answer=f"Пользователь: `{username}`\nВыберите период для статистики:",
            reply_markup=wisp_stats_period_keyboard(),
            auto_delete_trigger=True,
            auto_delete_delay=300,
        )

    async def select_wisp_stats_period(
        self, callback_data: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        period = (callback_data or "admin_wispstats_period:all").split(":", 1)[1]
        if period == "custom":
            return BotReply(
                next_state=AdminStates.waiting_for_wispstats_period_custom,
                answer=(
                    "📅 Введите период в формате:\n`ДД.ММ.ГГГГ ЧЧ:ММ - ДД.ММ.ГГГГ ЧЧ:ММ`\n\n"
                    "Пример:\n`25.08.2026 18:00 - 25.08.2026 19:00`\n\n(Для отмены введите /cancel)"
                ),
                parse_mode="Markdown",
                auto_delete_sent=True,
                auto_delete_delay=300,
            )

        start_date, end_date = compute_period_bounds(period)
        text, kb = await self.build_wisp_stats_page(
            0,
            filter_user=state_data.get("wispstats_user"),
            start_date=start_date,
            end_date=end_date,
            period_name=period,
        )
        return BotReply(
            state_data={
                "wispstats_start": start_date,
                "wispstats_end": end_date,
                "wispstats_period_name": period,
            },
            edit=text,
            reply_markup=kb,
        )

    async def paginate_wisp_stats(
        self, callback_data: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        page = int((callback_data or "admin_wispstatsPage:0").split(":", 1)[1])
        text, kb = await self.build_wisp_stats_page(
            page,
            filter_user=state_data.get("wispstats_user"),
            start_date=state_data.get("wispstats_start"),
            end_date=state_data.get("wispstats_end"),
            period_name=state_data.get("wispstats_period_name", "all"),
        )
        return BotReply(edit=text, reply_markup=kb)

    async def apply_wisp_stats_custom_period(
        self, raw_text: str | None, state_data: dict[str, Any]
    ) -> BotReply:
        try:
            start_iso, end_iso = parse_msk_period_to_utc_iso(raw_text or "")
        except Exception:
            return BotReply(
                answer=(
                    "❌ Неверный формат даты.\n"
                    "Ожидаемый формат: `ДД.ММ.ГГГГ ЧЧ:ММ - ДД.ММ.ГГГГ ЧЧ:ММ`\n\nПопробуйте ввести еще раз:"
                ),
                parse_mode="Markdown",
            )

        text, kb = await self.build_wisp_stats_page(
            0,
            filter_user=state_data.get("wispstats_user"),
            start_date=start_iso,
            end_date=end_iso,
            period_name="custom",
        )
        return BotReply(
            state_data={
                "wispstats_start": start_iso,
                "wispstats_end": end_iso,
                "wispstats_period_name": "custom",
            },
            exit_state=True,
            answer=text,
            reply_markup=kb,
            auto_delete_trigger=True,
            auto_delete_delay=300,
        )
