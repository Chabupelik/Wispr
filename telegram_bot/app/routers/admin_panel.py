from __future__ import annotations

from aiogram import F, Router, types
from aiogram.filters import Command
from aiogram.fsm.context import FSMContext
from aiogram.types import CallbackQuery

from app.filters.admin import protect_admin_router
from app.schemas.response import BotReply
from app.services.admin_service import AdminService
from app.services.whitelist_service import WhitelistService

common_router = Router(name="common_cancel")
admin_router = Router(name="admin_panel")
protect_admin_router(admin_router)


@common_router.message(Command("cancel"))
async def cancel_handler(
    message: types.Message, state: FSMContext, admin_service: AdminService
) -> BotReply | None:
    return admin_service.cancel_action(await state.get_state())


@admin_router.message(Command("admin"))
async def admin_panel(message: types.Message, admin_service: AdminService) -> BotReply:
    return admin_service.open_panel()


@admin_router.callback_query(F.data == "admin_back")
async def admin_back(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.back_to_panel()


@admin_router.callback_query(F.data == "admin_refresh")
async def admin_refresh(call: CallbackQuery, whitelist_service: WhitelistService) -> BotReply:
    return await whitelist_service.refresh_action()
