from __future__ import annotations

from aiogram import Router, types
from aiogram.filters import Command

from app.schemas.response import BotReply
from app.services.auth_service import AuthService
from app.utils.telegram import get_user_id, get_username

commands_router = Router(name="user_commands")
fallback_router = Router(name="user_fallback")


@commands_router.message(Command("start", "help"))
async def send_welcome(message: types.Message, auth_service: AuthService) -> BotReply:
    return await auth_service.register(get_username(message), get_user_id(message))


@commands_router.message(Command("login", "code", "otp"))
async def send_otp(message: types.Message, auth_service: AuthService) -> BotReply:
    return await auth_service.generate_otp(get_username(message), get_user_id(message))


@fallback_router.message()
async def delete_unknown(message: types.Message, auth_service: AuthService) -> BotReply:
    return auth_service.delete_unknown()
