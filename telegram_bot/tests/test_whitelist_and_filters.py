from __future__ import annotations

from types import SimpleNamespace
from unittest.mock import AsyncMock, MagicMock

from aiogram import types

from app.core.config import BotSettings
from app.filters.admin import AdminCallbackMiddleware, IsAdminFilter
from app.middlewares.whitelist import WhitelistMiddleware
from app.services.whitelist_service import WhitelistService
from app.states.admin import AdminStates
from tests.conftest import FakeApiRepo


async def test_whitelist_service_and_middleware(fake_repo: FakeApiRepo) -> None:
    svc = WhitelistService(fake_repo, admin_id="9999")  # type: ignore[arg-type]
    await svc.refresh()
    assert svc.is_user_allowed("1001") is True
    assert svc.is_user_allowed("9999") is True
    assert svc.is_user_allowed("4040") is False

    msg = await svc.apply_ip("add", "not-an-ip")
    assert "Некорректный формат IP" in msg

    ok_cidr = await svc.apply_ip("add", "10.0.0.0/24")
    assert "добавлен" in ok_cidr
    assert "10.0.0.0/24" in svc.cached_ips

    ok, alert = await svc.toggle_all("tg")
    assert ok is True
    assert alert is not None and "ОТКЛЮЧЕН" in alert
    assert svc.is_user_allowed("4040") is True

    # Non-whitelisted users are blocked when "all" is turned back off
    await svc.toggle_all("tg")
    mw = WhitelistMiddleware()
    blocked_event = MagicMock(spec=types.Message)
    blocked_event.from_user = SimpleNamespace(id=4040)
    blocked_event.answer = AsyncMock()
    called = False

    async def handler(ev, data):
        nonlocal called
        called = True

    await mw(handler, blocked_event, {"whitelist_service": svc})
    assert called is False
    blocked_event.answer.assert_awaited_once()


async def test_whitelist_bot_replies(fake_repo: FakeApiRepo) -> None:
    svc = WhitelistService(fake_repo, admin_id="9999")  # type: ignore[arg-type]
    await svc.refresh()

    ip_reply = await svc.submit_ip("192.168.10.1", {})
    assert ip_reply.answer is not None and "добавлен" in ip_reply.answer
    assert ip_reply.clear_state is True
    assert "192.168.10.1" in svc.cached_ips

    tg_next = await svc.submit_tg_id("2002", {})
    assert tg_next.next_state == AdminStates.waiting_for_name
    assert tg_next.state_data == {"tg_id": "2002"}

    tg_done = await svc.submit_tg_name("Bob", {"tg_id": "2002"})
    assert tg_done.answer is not None and "Bob" in tg_done.answer
    assert tg_done.clear_state is True
    assert svc.cached_tg_ids.get("2002") == "Bob"


async def test_admin_filter_and_callback_middleware(settings: BotSettings) -> None:
    is_admin = IsAdminFilter()
    assert await is_admin(SimpleNamespace(from_user=SimpleNamespace(id=9999)), settings) is True
    assert await is_admin(SimpleNamespace(from_user=SimpleNamespace(id=1234)), settings) is False

    cb_mw = AdminCallbackMiddleware()
    unauth_call = MagicMock(spec=types.CallbackQuery)
    unauth_call.from_user = SimpleNamespace(id=1234)
    unauth_call.answer = AsyncMock()
    called = False

    async def next_handler(ev, data):
        nonlocal called
        called = True

    await cb_mw(next_handler, unauth_call, {"settings": settings})
    assert called is False
    unauth_call.answer.assert_awaited_once_with("Доступ запрещен", show_alert=True)
