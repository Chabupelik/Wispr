from __future__ import annotations

import ipaddress
from typing import Any

from app.keyboards.admin import whitelist_keyboard
from app.repositories.backend_api import BackendApiRepository
from app.schemas.response import BotReply
from app.states.admin import AdminStates


class WhitelistService:
    """Manages local cached IP/CIDR and Telegram ID whitelists synced with the backend."""

    def __init__(self, api_repo: BackendApiRepository, admin_id: str) -> None:
        self.api_repo = api_repo
        self.admin_id = str(admin_id)
        self.cached_ips: list[str] = []
        self.cached_tg_ids: dict[str, str | None] = {}

    async def refresh(self) -> None:
        result = await self.api_repo.get_whitelists()
        if result is not None:
            ips, tg_ids = result
            self.cached_ips = ips
            self.cached_tg_ids = tg_ids
            print("[BOT] Whitelists loaded from backend:", len(ips), "IPs,", len(tg_ids), "TGs")

    async def refresh_action(self) -> BotReply:
        await self.refresh()
        return BotReply(alert="Кэш обновлен!", show_alert=True)

    def is_user_allowed(self, user_id: str) -> bool:
        if "all" in self.cached_tg_ids:
            return True
        return user_id in self.cached_tg_ids or user_id == self.admin_id

    def render_list_text(self, type_name: str) -> str:
        if type_name == "ip":
            status = "🟢 Фильтр ОТКЛЮЧЕН (ALL)" if "all" in self.cached_ips else "🔴 Фильтр ВКЛЮЧЕН"
            text = f"🌐 *Управление IP*\n\n{status}\n\n*Текущий список:*\n"
            text += "`" + "`\n`".join(self.cached_ips) + "`" if self.cached_ips else "Пусто"
            return text

        status = "🟢 Фильтр ОТКЛЮЧЕН (ALL)" if "all" in self.cached_tg_ids else "🔴 Фильтр ВКЛЮЧЕН"
        text = f"👥 *Управление TG ID*\n\n{status}\n\n*Текущий список:*\n"
        if not self.cached_tg_ids:
            return text + "Пусто"
        lines = [f"`{tid}` - {tname or 'Без имени'}" for tid, tname in self.cached_tg_ids.items()]
        return text + "\n".join(lines)

    def open_list(self, callback_data: str | None) -> BotReply:
        type_name = (callback_data or "").removeprefix("admin_")
        return BotReply(
            edit=self.render_list_text(type_name), reply_markup=whitelist_keyboard(type_name)
        )

    async def toggle_all(self, type_name: str) -> tuple[bool, str | None]:
        if type_name == "ip":
            if "all" in self.cached_ips:
                if await self.api_repo.manage_whitelist("del", "ip", "all"):
                    self.cached_ips.remove("all")
                    return True, "Значение ALL удалено (фильтр ВКЛЮЧЕН)"
            elif await self.api_repo.manage_whitelist("add", "ip", "all"):
                self.cached_ips.append("all")
                return True, "Значение ALL добавлено (фильтр ОТКЛЮЧЕН)"
            return False, None

        if "all" in self.cached_tg_ids:
            if await self.api_repo.manage_whitelist("del", "tg_id", "all"):
                self.cached_tg_ids.pop("all", None)
                return True, "Значение ALL удалено (фильтр ВКЛЮЧЕН)"
        elif await self.api_repo.manage_whitelist("add", "tg_id", "all", "ALL"):
            self.cached_tg_ids["all"] = "ALL"
            return True, "Значение ALL добавлено (фильтр ОТКЛЮЧЕН)"
        return False, None

    async def toggle_all_action(self, callback_data: str | None) -> BotReply:
        type_name = (callback_data or "").split("_")[1]
        ok, alert_msg = await self.toggle_all(type_name)
        return BotReply(
            edit=self.render_list_text(type_name),
            reply_markup=whitelist_keyboard(type_name),
            alert=alert_msg if ok else None,
            show_alert=bool(ok and alert_msg),
        )

    @staticmethod
    def start_add(callback_data: str | None) -> BotReply:
        type_name = (callback_data or "").split("_")[1]
        if type_name == "ip":
            return BotReply(
                state_data={"del_type": ""},
                next_state=AdminStates.waiting_for_ip,
                answer="Введите IP или CIDR для ДОБАВЛЕНИЯ (например, 192.168.1.1 или 10.0.0.0/24):",
                auto_delete_sent=True,
                auto_delete_delay=300,
            )
        return BotReply(
            state_data={"del_type": ""},
            next_state=AdminStates.waiting_for_tg_id,
            answer="Введите Telegram ID для ДОБАВЛЕНИЯ:",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def start_delete(callback_data: str | None) -> BotReply:
        type_name = (callback_data or "").split("_")[1]
        if type_name == "ip":
            return BotReply(
                state_data={"del_type": "ip"},
                next_state=AdminStates.waiting_for_ip,
                answer="Введите IP для УДАЛЕНИЯ:",
                auto_delete_sent=True,
                auto_delete_delay=300,
            )
        return BotReply(
            state_data={"del_type": "tg"},
            next_state=AdminStates.waiting_for_tg_id,
            answer="Введите TG ID для УДАЛЕНИЯ:",
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    @staticmethod
    def validate_ip_or_cidr(ip_str: str) -> None:
        if ip_str == "all":
            return
        if "/" in ip_str:
            ipaddress.ip_network(ip_str, strict=False)
        else:
            ipaddress.ip_address(ip_str)

    async def apply_ip(self, action: str, ip_str: str) -> str:
        try:
            if action == "add" and ip_str != "all":
                self.validate_ip_or_cidr(ip_str)
            success = await self.api_repo.manage_whitelist(action, "ip", ip_str)
            if not success:
                return "❌ Ошибка сервера."
            if action == "add" and ip_str not in self.cached_ips:
                self.cached_ips.append(ip_str)
            elif action == "del" and ip_str in self.cached_ips:
                self.cached_ips.remove(ip_str)
            return f"✅ IP {ip_str} {'добавлен' if action == 'add' else 'удален'}."
        except ValueError:
            return "❌ Некорректный формат IP."

    async def submit_ip(self, raw_text: str | None, state_data: dict[str, Any]) -> BotReply:
        action = "del" if state_data.get("del_type") else "add"
        reply_text = await self.apply_ip(action, (raw_text or "").strip())
        return BotReply(
            answer=reply_text,
            clear_state=True,
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def remove_tg_id(self, tg_str: str) -> str:
        if await self.api_repo.manage_whitelist("del", "tg_id", tg_str):
            self.cached_tg_ids.pop(tg_str, None)
            return f"✅ TG ID {tg_str} удален."
        return "❌ Ошибка сервера."

    async def add_tg_id(self, tg_str: str, tg_name: str) -> str:
        if await self.api_repo.manage_whitelist("add", "tg_id", tg_str, tg_name):
            self.cached_tg_ids[tg_str] = tg_name
            if tg_str == "all":
                return "✅ ALL добавлены."
            return f"✅ TG ID {tg_str} сохранен под именем '{tg_name}'."
        return "❌ Ошибка сервера."

    async def submit_tg_id(self, raw_text: str | None, state_data: dict[str, Any]) -> BotReply:
        action = "del" if state_data.get("del_type") else "add"
        tg_str = (raw_text or "").strip()

        if tg_str != "all" and not tg_str.isdigit():
            return BotReply(
                answer="❌ TG ID должен быть числом.",
                clear_state=True,
                auto_delete_trigger=True,
                auto_delete_sent=True,
                auto_delete_delay=300,
            )

        if action == "del":
            return BotReply(
                answer=await self.remove_tg_id(tg_str),
                clear_state=True,
                auto_delete_trigger=True,
                auto_delete_sent=True,
                auto_delete_delay=300,
            )

        if tg_str == "all":
            return BotReply(
                answer=await self.add_tg_id("all", "ALL"),
                clear_state=True,
                auto_delete_trigger=True,
                auto_delete_sent=True,
                auto_delete_delay=300,
            )

        return BotReply(
            state_data={"tg_id": tg_str},
            next_state=AdminStates.waiting_for_name,
            answer="Укажите имя для этого TG ID (например, Иван Иванов):",
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )

    async def submit_tg_name(self, raw_text: str | None, state_data: dict[str, Any]) -> BotReply:
        reply_text = await self.add_tg_id(state_data.get("tg_id", ""), (raw_text or "").strip())
        return BotReply(
            answer=reply_text,
            clear_state=True,
            auto_delete_trigger=True,
            auto_delete_sent=True,
            auto_delete_delay=300,
        )
