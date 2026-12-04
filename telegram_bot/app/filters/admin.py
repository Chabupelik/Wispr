from __future__ import annotations

from typing import Any, Awaitable, Callable

from aiogram import BaseMiddleware, types
from aiogram.filters import BaseFilter

from app.core.config import BotSettings


class IsAdminFilter(BaseFilter):
    """Allows messages/callbacks only from configured ADMIN_ID."""

    async def __call__(self, event: types.TelegramObject, settings: BotSettings) -> bool:
        user = getattr(event, "from_user", None)
        return bool(user and str(user.id) == settings.admin_id)


class AdminCallbackMiddleware(BaseMiddleware):
    """Rejects unauthorized admin callback presses with a popup alert."""

    async def __call__(
        self,
        handler: Callable[[types.CallbackQuery, dict[str, Any]], Awaitable[Any]],
        event: types.CallbackQuery,
        data: dict[str, Any],
    ) -> Any:
        settings: BotSettings | None = data.get("settings")
        user = getattr(event, "from_user", None)
        if settings and (not user or str(user.id) != settings.admin_id):
            await event.answer("Доступ запрещен", show_alert=True)
            return None
        return await handler(event, data)


def protect_admin_router(router) -> None:
    router.message.filter(IsAdminFilter())
    router.callback_query.middleware(AdminCallbackMiddleware())
