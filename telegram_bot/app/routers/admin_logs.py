from __future__ import annotations

from aiogram import F, Router, types
from aiogram.fsm.context import FSMContext
from aiogram.types import CallbackQuery

from app.filters.admin import protect_admin_router
from app.schemas.response import BotReply
from app.services.admin_service import AdminService
from app.states.admin import AdminStates

router = Router(name="admin_logs")
protect_admin_router(router)


@router.callback_query(F.data == "admin_devlogs")
async def devlogs_open(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.open_device_logs()


@router.callback_query(F.data.startswith("admin_devlogsPage:"))
async def devlogs_page(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.paginate_device_logs(call.data, await state.get_data())


@router.callback_query(F.data == "admin_devlogs_clear")
async def devlogs_clear(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.clear_device_logs(await state.get_data())


@router.callback_query(F.data == "admin_devlogs_filter")
async def devlogs_filter_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.prompt_device_logs_filter()


@router.callback_query(F.data == "admin_devlogs_clearfilter")
async def devlogs_clear_filter(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.clear_device_logs_filter()


@router.message(AdminStates.waiting_for_devlogs_user)
async def process_devlogs_user(message: types.Message, admin_service: AdminService) -> BotReply:
    return await admin_service.apply_device_logs_filter(message.text)


@router.callback_query(F.data == "admin_wisplogs")
async def wisplogs_open(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.open_wisp_logs()


@router.callback_query(F.data.startswith("admin_wisplogsPage:"))
async def wisplogs_page(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.paginate_wisp_logs(call.data, await state.get_data())


@router.callback_query(F.data == "admin_wisplogs_clear")
async def wisplogs_clear(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.clear_wisp_logs(await state.get_data())


@router.callback_query(F.data == "admin_wisplogs_filter")
async def wisplogs_filter_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.prompt_wisp_logs_filter()


@router.callback_query(F.data == "admin_wisplogs_clearfilter")
async def wisplogs_clear_filter(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.clear_wisp_logs_filter()


@router.message(AdminStates.waiting_for_wisplogs_user)
async def process_wisplogs_user(message: types.Message, admin_service: AdminService) -> BotReply:
    return await admin_service.apply_wisp_logs_filter(message.text)


@router.callback_query(F.data == "admin_wispstats")
async def wispstats_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.prompt_wisp_stats_user()


@router.callback_query(F.data.startswith("admin_wispstats_period:"))
async def wispstats_period(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.select_wisp_stats_period(call.data, await state.get_data())


@router.callback_query(F.data.startswith("admin_wispstatsPage:"))
async def wispstats_page(
    call: CallbackQuery, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.paginate_wisp_stats(call.data, await state.get_data())


@router.message(AdminStates.waiting_for_wispstats_user)
async def process_wispstats_user(message: types.Message, admin_service: AdminService) -> BotReply:
    return admin_service.apply_wisp_stats_user(message.text)


@router.message(AdminStates.waiting_for_wispstats_period_custom)
async def process_wispstats_custom(
    message: types.Message, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.apply_wisp_stats_custom_period(message.text, await state.get_data())
