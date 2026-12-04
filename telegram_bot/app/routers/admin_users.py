from __future__ import annotations

from aiogram import F, Router, types
from aiogram.fsm.context import FSMContext
from aiogram.types import CallbackQuery

from app.filters.admin import protect_admin_router
from app.schemas.response import BotReply
from app.services.admin_service import AdminService
from app.states.admin import AdminStates

router = Router(name="admin_users")
protect_admin_router(router)


@router.callback_query(F.data == "admin_dbusers")
async def dbusers_open(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.open_users()


@router.callback_query(F.data == "admin_name_pc")
async def name_pc_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.prompt_global_hwid()


@router.callback_query(F.data.startswith("u_page:"))
async def dbusers_page(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.paginate_users(call.data)


@router.callback_query(F.data.startswith("u_view:"))
async def dbuser_view(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.view_user(call.data)


@router.callback_query(F.data.startswith("u_delapp:"))
async def dbuser_delapp_confirm(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.confirm_delete_app(call.data)


@router.callback_query(F.data.startswith("u_delapp_go:"))
async def dbuser_delapp_execute(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.execute_delete_app(call.data)


@router.callback_query(F.data.startswith("u_del:"))
async def dbuser_delete(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.delete_user(call.data)


@router.callback_query(F.data.startswith("u_cmd:"))
async def dbuser_command(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.send_command(call.data)


@router.callback_query(F.data.startswith("u_edit:"))
async def dbuser_edit_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return admin_service.prompt_rename_user(call.data)


@router.callback_query(F.data.startswith("u_hwname:"))
async def dbuser_hwname_prompt(call: CallbackQuery, admin_service: AdminService) -> BotReply:
    return await admin_service.prompt_user_hwid_name(call.data)


@router.message(AdminStates.waiting_for_hwid_name)
async def process_hwid_name(
    message: types.Message, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.submit_user_hwid_name(message.text, await state.get_data())


@router.message(AdminStates.waiting_for_global_hwid)
async def process_global_hwid(message: types.Message, admin_service: AdminService) -> BotReply:
    return admin_service.submit_global_hwid(message.text)


@router.message(AdminStates.waiting_for_global_hwid_name)
async def process_global_hwid_name(
    message: types.Message, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.submit_global_hwid_name(message.text, await state.get_data())


@router.message(AdminStates.waiting_for_user_new_name)
async def process_edit_user_name(
    message: types.Message, state: FSMContext, admin_service: AdminService
) -> BotReply:
    return await admin_service.submit_rename_user(message.text, await state.get_data())
