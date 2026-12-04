from __future__ import annotations

from aiogram import Bot, Dispatcher
from aiogram.client.default import DefaultBotProperties
from aiogram.fsm.storage.memory import MemoryStorage

from app.core.config import BotSettings, get_settings
from app.middlewares.response import ResponseMiddleware
from app.middlewares.whitelist import WhitelistMiddleware
from app.repositories.backend_api import BackendApiRepository
from app.routers import setup_routers
from app.services.admin_service import AdminService
from app.services.auth_service import AuthService
from app.services.whitelist_service import WhitelistService


def create_container(
    settings: BotSettings | None = None,
    api_repo: BackendApiRepository | None = None,
) -> dict:
    cfg = settings or get_settings()
    repo = api_repo or BackendApiRepository(cfg.api_base, cfg.api_secret)
    return {
        "settings": cfg,
        "api_repo": repo,
        "whitelist_service": WhitelistService(repo, cfg.admin_id),
        "auth_service": AuthService(repo),
        "admin_service": AdminService(repo),
    }


def create_dispatcher(container: dict) -> Dispatcher:
    dp = Dispatcher(storage=MemoryStorage())
    for key, value in container.items():
        dp[key] = value
    response_mw = ResponseMiddleware()
    dp.message.outer_middleware(WhitelistMiddleware())
    dp.message.outer_middleware(response_mw)
    dp.callback_query.outer_middleware(response_mw)
    setup_routers(dp)
    return dp


async def main() -> None:
    container = create_container()
    settings: BotSettings = container["settings"]
    api_repo: BackendApiRepository = container["api_repo"]
    whitelist_service: WhitelistService = container["whitelist_service"]

    bot = Bot(
        token=settings.bot_token,
        default=DefaultBotProperties(parse_mode="Markdown"),
    )
    dp = create_dispatcher(container)

    await api_repo.open()
    try:
        await whitelist_service.refresh()
        print("Telegram bot (aiogram) is running with OTP support...")
        await dp.start_polling(bot)
    finally:
        await api_repo.close()
        await bot.session.close()
