from __future__ import annotations

import os
from dataclasses import dataclass
from functools import lru_cache

@dataclass(frozen=True)
class BotSettings:
    bot_token: str
    api_base: str
    api_secret: str
    admin_id: str


@lru_cache
def get_settings() -> BotSettings:
    bot_token = os.getenv("BOT_TOKEN", "")
    api_base = (
        os.getenv("API_URL", "http://backend:8080")
        .replace("/api/auth/register", "")
        .rstrip("/")
    )
    api_secret = os.getenv("API_SECRET") or bot_token
    admin_id = str(os.getenv("ADMIN_ID") or "")
    return BotSettings(
        bot_token=bot_token,
        api_base=api_base,
        api_secret=api_secret,
        admin_id=admin_id,
    )
