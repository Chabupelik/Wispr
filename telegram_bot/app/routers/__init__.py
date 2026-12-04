from __future__ import annotations

from aiogram import Dispatcher

from app.routers import admin_logs, admin_panel, admin_users, admin_whitelist, users


def setup_routers(dp: Dispatcher) -> None:
    dp.include_router(users.commands_router)
    dp.include_router(admin_panel.common_router)
    dp.include_router(admin_panel.admin_router)
    dp.include_router(admin_whitelist.router)
    dp.include_router(admin_logs.router)
    dp.include_router(admin_users.router)
    # Catch-all message auto-delete handler must be mounted last.
    dp.include_router(users.fallback_router)
