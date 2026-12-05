from __future__ import annotations

import ast
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock, MagicMock, patch

from aiogram import types

from app.core.config import BotSettings
from app.main import create_container, create_dispatcher
from app.middlewares.response import ResponseMiddleware
from app.routers.admin_users import dbuser_delete
from app.routers.users import send_welcome
from app.services.admin_service import AdminService
from app.services.auth_service import AuthService
from tests.conftest import FakeApiRepo


async def test_response_middleware_with_thin_router_handlers(fake_repo: FakeApiRepo) -> None:
    mw = ResponseMiddleware()
    auth = AuthService(fake_repo)  # type: ignore[arg-type]
    admin = AdminService(fake_repo)  # type: ignore[arg-type]

    sent_msg = SimpleNamespace(message_id=50)
    message = MagicMock(spec=types.Message)
    message.from_user = SimpleNamespace(id=1001, username="alice", first_name="Alice")
    message.answer = AsyncMock(return_value=sent_msg)

    state = AsyncMock()

    async def msg_handler(ev, data):
        return await send_welcome(ev, data["auth_service"])

    with patch("app.middlewares.response.schedule_delete") as mock_sched:
        result = await mw(msg_handler, message, {"auth_service": auth, "state": state})

    assert result is None
    message.answer.assert_awaited_once()
    assert "Регистрация успешна" in message.answer.await_args.args[0]
    mock_sched.assert_called_once_with(message, sent_msg, delay=120)

    # exit_state=True calls set_state(None) while preserving state_data
    period_msg = MagicMock(spec=types.Message)
    period_msg.answer = AsyncMock(return_value=sent_msg)
    state.reset_mock()

    async def exit_state_handler(ev, data):
        return admin.apply_wisp_stats_user("alice")

    with patch("app.middlewares.response.schedule_delete") as mock_sched:
        await mw(exit_state_handler, period_msg, {"state": state})

    state.update_data.assert_awaited_once_with(wispstats_user="alice")
    state.set_state.assert_awaited_once_with(None)
    state.clear.assert_not_awaited()
    mock_sched.assert_called_once_with(period_msg, None, delay=300)

    # CallbackQuery handler returning BotReply executes alert + edit_text
    call_msg = MagicMock(spec=types.Message)
    call_msg.edit_text = AsyncMock()
    call_msg.answer = AsyncMock()
    call_msg.delete = AsyncMock()

    call = MagicMock(spec=types.CallbackQuery)
    call.data = "u_del:u-2"
    call.answer = AsyncMock()
    call.message = call_msg

    async def cb_handler(ev, data):
        return await dbuser_delete(ev, data["admin_service"])

    res_cb = await mw(cb_handler, call, {"admin_service": admin, "state": state})
    assert res_cb is None
    call.answer.assert_awaited_once_with("Пользователь удален!", show_alert=True)
    call_msg.edit_text.assert_awaited_once()
    assert "Всего в базе: 1" in call_msg.edit_text.await_args.args[0]


def test_dispatcher_router_mount_order(settings: BotSettings, fake_repo: FakeApiRepo) -> None:
    container = create_container(settings, fake_repo)  # type: ignore[arg-type]
    dp = create_dispatcher(container)
    router_names = [r.name for r in dp.sub_routers]
    assert router_names[0] == "user_commands"
    assert router_names[1] == "common_cancel"
    assert router_names[-1] == "user_fallback"


def test_all_router_handlers_are_single_return_statements() -> None:
    routers_dir = Path(__file__).resolve().parents[1] / "app" / "routers"
    for path in sorted(routers_dir.glob("*.py")):
        if path.name == "__init__.py":
            continue
        tree = ast.parse(path.read_text(encoding="utf-8"))
        for node in tree.body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                assert len(node.body) == 1, f"{path.name}:{node.name} must stay a 1-line handler"
                assert isinstance(node.body[0], ast.Return), (
                    f"{path.name}:{node.name} must only return the service call"
                )
