from __future__ import annotations

from collections.abc import Awaitable, Callable
from typing import Any

from aiogram import BaseMiddleware, types

from app.services.whitelist_service import WhitelistService


class WhitelistMiddleware(BaseMiddleware):
    """Blocks messages from users outside the backend TG whitelist (except ADMIN_ID)."""

    async def __call__(
        self,
        handler: Callable[[types.TelegramObject, dict[str, Any]], Awaitable[Any]],
        event: types.TelegramObject,
        data: dict[str, Any],
    ) -> Any:
        user = getattr(event, "from_user", None)
        if not user:
            return await handler(event, data)

        whitelist_service: WhitelistService | None = data.get("whitelist_service")
        user_id = str(user.id)

        if whitelist_service and not whitelist_service.is_user_allowed(user_id):
            print(f"[FIREWALL BOT] Blocked message from unapproved ID: {user_id}")
            if isinstance(event, types.Message):
                try:
                    await event.answer("❌ У вас нет доступа к этому боту.")
                except Exception:
                    pass
            return None

        return await handler(event, data)
