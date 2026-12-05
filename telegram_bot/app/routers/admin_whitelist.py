from __future__ import annotations

from aiogram import F, Router, types
from aiogram.fsm.context import FSMContext
from aiogram.types import CallbackQuery

from app.filters.admin import protect_admin_router
from app.schemas.response import BotReply
from app.services.whitelist_service import WhitelistService
from app.states.admin import AdminStates

router = Router(name="admin_whitelist")
protect_admin_router(router)


@router.callback_query(F.data.in_({"admin_ip", "admin_tg"}))
async def show_whitelist_section(
    call: CallbackQuery, whitelist_service: WhitelistService
) -> BotReply:
    return whitelist_service.open_list(call.data)


@router.callback_query(F.data.startswith("toggle_"))
async def toggle_all_callback(call: CallbackQuery, whitelist_service: WhitelistService) -> BotReply:
    return await whitelist_service.toggle_all_action(call.data)


@router.callback_query(F.data.startswith("add_"))
async def add_callback(call: CallbackQuery, whitelist_service: WhitelistService) -> BotReply:
    return whitelist_service.start_add(call.data)


@router.callback_query(F.data.startswith("del_"))
async def del_callback(call: CallbackQuery, whitelist_service: WhitelistService) -> BotReply:
    return whitelist_service.start_delete(call.data)


@router.message(AdminStates.waiting_for_ip)
async def process_ip_input(
    message: types.Message, state: FSMContext, whitelist_service: WhitelistService
) -> BotReply:
    return await whitelist_service.submit_ip(message.text, await state.get_data())


@router.message(AdminStates.waiting_for_tg_id)
async def process_tg_input(
    message: types.Message, state: FSMContext, whitelist_service: WhitelistService
) -> BotReply:
    return await whitelist_service.submit_tg_id(message.text, await state.get_data())


@router.message(AdminStates.waiting_for_name)
async def process_tg_name(
    message: types.Message, state: FSMContext, whitelist_service: WhitelistService
) -> BotReply:
    return await whitelist_service.submit_tg_name(message.text, await state.get_data())
