from __future__ import annotations

import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock, MagicMock, patch

BOT_ROOT = Path(__file__).resolve().parents[1]
if str(BOT_ROOT) not in sys.path:
    sys.path.insert(0, str(BOT_ROOT))

from aiogram import types
from app.core.config import BotSettings
from app.filters.admin import AdminCallbackMiddleware, IsAdminFilter
from app.main import create_container, create_dispatcher
from app.middlewares.response import ResponseMiddleware
from app.middlewares.whitelist import WhitelistMiddleware
from app.routers.admin_users import dbuser_delete
from app.routers.users import send_welcome
from app.schemas.response import BotReply
from app.services.admin_service import AdminService
from app.services.auth_service import AuthService
from app.services.whitelist_service import WhitelistService
from app.states.admin import AdminStates
from app.utils.formatting import (
    compute_period_bounds,
    format_bytes,
    format_msk_datetime,
    parse_msk_period_to_utc_iso,
)


class FakeApiRepo:
    def __init__(self) -> None:
        self.whitelists_ips = ["1.2.3.4"]
        self.whitelists_tgs = {"1001": "Alice"}
        self.users = [
            {"id": "u-1", "username": "alice", "telegram_id": "1001"},
            {"id": "u-2", "username": "bob", "telegram_id": "1002"},
        ]
        self.traffic = {
            "u-1": {
                "connected": True,
                "domain": "stream.example.com",
                "sessionBytes": 2048,
                "totalBytes": 1048576,
                "hwid": "hw-1",
                "hwid_name": "MainPC",
            }
        }
        self.register_status = 200
        self.otp_result = (200, {"code": "123456", "expiresIn": 120})
        self.commands_sent = []
        self.opened = False
        self.closed = False

    async def open(self) -> None:
        self.opened = True

    async def close(self) -> None:
        self.closed = True

    async def get_whitelists(self):
        return list(self.whitelists_ips), dict(self.whitelists_tgs)

    async def manage_whitelist(self, action, type_name, value, name=None):
        if type_name == "ip":
            if action == "add" and value not in self.whitelists_ips:
                self.whitelists_ips.append(value)
            elif action == "del" and value in self.whitelists_ips:
                self.whitelists_ips.remove(value)
            return True
        if type_name == "tg_id":
            if action == "add":
                self.whitelists_tgs[value] = name
            elif action == "del":
                self.whitelists_tgs.pop(value, None)
            return True
        return False

    async def register_user(self, username, user_id):
        return self.register_status

    async def generate_otp(self, username, user_id):
        return self.otp_result

    async def list_users(self):
        return list(self.users)

    async def fetch_traffic(self):
        return dict(self.traffic)

    async def fetch_device_events(self, username=None):
        return 200, {
            "events": [
                {
                    "device_id": "hw-1",
                    "device_name": "MainPC",
                    "event_type": "open",
                    "browser_type": "normal",
                    "username": "alice",
                    "created_at": "2026-12-05T00:00:00Z",
                }
            ]
        }

    async def fetch_wisp_logs(self, page=0, limit=10, username=None):
        return 200, {
            "events": [
                {
                    "target_host": "example.com",
                    "target_port": 443,
                    "username": "alice",
                    "telegram_id": "1001",
                    "created_at": "2026-12-05T00:00:00Z",
                }
            ],
            "total": 1,
        }

    async def fetch_wisp_stats(self, page=0, limit=10, username=None, start_date=None, end_date=None):
        return 200, {
            "stats": [{"target_host": "example.com", "req_count": 7}],
            "total_hosts": 1,
            "total_requests": 7,
        }

    async def delete_user(self, user_id):
        before = len(self.users)
        self.users = [u for u in self.users if str(u["id"]) != str(user_id)]
        return len(self.users) < before

    async def update_user(self, user_id, username):
        for u in self.users:
            if str(u["id"]) == str(user_id):
                u["username"] = username
                return True
        return False

    async def send_command(self, user_id, command):
        self.commands_sent.append((user_id, command))
        return True

    async def save_hwid_name(self, hwid, name):
        for t in self.traffic.values():
            if t.get("hwid") == hwid:
                t["hwid_name"] = name
        return True


class FormattingTests(unittest.TestCase):
    def test_format_bytes(self) -> None:
        self.assertEqual(format_bytes(512), "512 B")
        self.assertEqual(format_bytes(2048), "2.0 KB")
        self.assertEqual(format_bytes(3 * 1024 * 1024), "3.0 MB")

    def test_format_msk_datetime_and_custom_period(self) -> None:
        self.assertEqual(format_msk_datetime("2026-12-05T00:00:00Z"), "05.12.2026 03:00:00")
        start_iso, end_iso = parse_msk_period_to_utc_iso("25.08.2026 18:00 - 25.08.2026 19:00")
        self.assertEqual(start_iso, "2026-08-25T15:00:00Z")
        self.assertEqual(end_iso, "2026-08-25T16:00:00Z")
        with self.assertRaises(ValueError):
            parse_msk_period_to_utc_iso("bad-input")

    def test_compute_period_bounds(self) -> None:
        self.assertEqual(compute_period_bounds("all"), (None, None))
        start, end = compute_period_bounds("today")
        self.assertTrue(start and start.endswith("Z"))
        self.assertTrue(end and end.endswith("Z"))


class BotServicesAndRoutersTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self) -> None:
        self.settings = BotSettings(
            bot_token="123:test",
            api_base="http://backend:8080",
            api_secret="sec",
            admin_id="9999",
        )
        self.repo = FakeApiRepo()

    async def test_whitelist_service_and_middleware(self) -> None:
        svc = WhitelistService(self.repo, admin_id="9999")
        await svc.refresh()
        self.assertTrue(svc.is_user_allowed("1001"))
        self.assertTrue(svc.is_user_allowed("9999"))
        self.assertFalse(svc.is_user_allowed("4040"))

        msg = await svc.apply_ip("add", "not-an-ip")
        self.assertIn("Некорректный формат IP", msg)

        ok_cidr = await svc.apply_ip("add", "10.0.0.0/24")
        self.assertIn("добавлен", ok_cidr)
        self.assertIn("10.0.0.0/24", svc.cached_ips)

        ok, alert = await svc.toggle_all("tg")
        self.assertTrue(ok)
        self.assertIn("ОТКЛЮЧЕН", alert)
        self.assertTrue(svc.is_user_allowed("4040"))

        # Non-whitelisted blocked by middleware when 'all' disabled
        await svc.toggle_all("tg")
        mw = WhitelistMiddleware()
        blocked_event = SimpleNamespace(from_user=SimpleNamespace(id=4040), answer=AsyncMock())
        called = False

        async def handler(ev, data):
            nonlocal called
            called = True

        await mw(handler, blocked_event, {"whitelist_service": svc})
        self.assertFalse(called)
        blocked_event.answer.assert_awaited_once()

    async def test_auth_and_admin_services(self) -> None:
        auth = AuthService(self.repo)
        reg_reply = await auth.register("alice", "1001")
        self.assertIsInstance(reg_reply, BotReply)
        self.assertIn("Регистрация успешна", reg_reply.answer)
        self.assertTrue(reg_reply.auto_delete_trigger)
        self.assertTrue(reg_reply.auto_delete_sent)

        self.repo.register_status = 409
        dup_reply = await auth.register("alice", "1001")
        self.assertIn("уже зарегистрированы", dup_reply.answer)
        self.assertFalse(dup_reply.auto_delete_sent)

        otp_reply = await auth.generate_otp("alice", "1001")
        self.assertIn("123456", otp_reply.answer)
        self.assertEqual(otp_reply.auto_delete_delay, 120)
        self.assertTrue(otp_reply.auto_delete_trigger)
        self.assertTrue(otp_reply.auto_delete_sent)

        unknown_reply = auth.delete_unknown()
        self.assertIsNone(unknown_reply.answer)
        self.assertTrue(unknown_reply.auto_delete_trigger)

        admin = AdminService(self.repo)
        self.assertIsNone(admin.cancel_action(None))
        cancel_reply = admin.cancel_action(AdminStates.waiting_for_ip.state)
        self.assertIsNotNone(cancel_reply)
        self.assertTrue(cancel_reply.clear_state)

        users_text, _ = await admin.build_users_page(0)
        self.assertIn("Всего в базе: 2", users_text)

        profile = await admin.build_user_profile("u-1")
        self.assertIsNotNone(profile)
        prof_text, _ = profile
        self.assertIn("MainPC", prof_text)
        self.assertIn("Онлайн", prof_text)
        self.assertIn("1.0 MB", prof_text)

        cmd_reply = await admin.send_command("u_cmd:restart:u-1")
        self.assertEqual(cmd_reply.alert, "Команда отправлена!")
        self.assertTrue(cmd_reply.show_alert)
        self.assertEqual(self.repo.commands_sent, [("u-1", "restart")])

        rename_reply = await admin.submit_rename_user("alice_new", {"edit_user_id": "u-1"})
        self.assertIn("alice_new", rename_reply.answer)
        self.assertTrue(rename_reply.clear_state)

        dev_text, _ = await admin.build_device_logs_page(0)
        self.assertIn("MainPC", dev_text)

        wisp_text, _ = await admin.build_wisp_logs_page(0)
        self.assertIn("example.com:443", wisp_text)

        stats_text, _ = await admin.build_wisp_stats_page(0, period_name="today")
        self.assertIn("Всего запросов: `7`", stats_text)

        bad_period = await admin.apply_wisp_stats_custom_period("bad", {"wispstats_user": "alice"})
        self.assertIn("Неверный формат даты", bad_period.answer)
        self.assertFalse(bad_period.exit_state)

        ok_period = await admin.apply_wisp_stats_custom_period(
            "25.08.2026 18:00 - 25.08.2026 19:00",
            {"wispstats_user": "alice"},
        )
        self.assertTrue(ok_period.exit_state)
        self.assertEqual(ok_period.state_data["wispstats_start"], "2026-08-25T15:00:00Z")
        self.assertIn("Всего запросов: `7`", ok_period.answer)

    async def test_whitelist_bot_replies(self) -> None:
        svc = WhitelistService(self.repo, admin_id="9999")
        await svc.refresh()

        ip_reply = await svc.submit_ip("192.168.10.1", {})
        self.assertIn("добавлен", ip_reply.answer)
        self.assertTrue(ip_reply.clear_state)
        self.assertIn("192.168.10.1", svc.cached_ips)

        tg_next = await svc.submit_tg_id("2002", {})
        self.assertEqual(tg_next.next_state, AdminStates.waiting_for_name)
        self.assertEqual(tg_next.state_data, {"tg_id": "2002"})

        tg_done = await svc.submit_tg_name("Bob", {"tg_id": "2002"})
        self.assertIn("Bob", tg_done.answer)
        self.assertTrue(tg_done.clear_state)
        self.assertEqual(svc.cached_tg_ids.get("2002"), "Bob")

    async def test_response_middleware_with_thin_router_handlers(self) -> None:
        mw = ResponseMiddleware()
        auth = AuthService(self.repo)
        admin = AdminService(self.repo)

        sent_msg = SimpleNamespace(message_id=50)
        message = MagicMock(spec=types.Message)
        message.from_user = SimpleNamespace(id=1001, username="alice", first_name="Alice")
        message.answer = AsyncMock(return_value=sent_msg)

        state = AsyncMock()

        async def msg_handler(ev, data):
            return await send_welcome(ev, data["auth_service"])

        with patch("app.middlewares.response.schedule_delete") as mock_sched:
            result = await mw(msg_handler, message, {"auth_service": auth, "state": state})

        self.assertIsNone(result)
        message.answer.assert_awaited_once()
        self.assertIn("Регистрация успешна", message.answer.await_args.args[0])
        mock_sched.assert_called_once_with(message, sent_msg, delay=120)

        # exit_state=True sets state(None) while preserving updated state_data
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
        self.assertIsNone(res_cb)
        call.answer.assert_awaited_once_with("Пользователь удален!", show_alert=True)
        call_msg.edit_text.assert_awaited_once()
        self.assertIn("Всего в базе: 1", call_msg.edit_text.await_args.args[0])

    async def test_admin_filters_and_dispatcher_router_order(self) -> None:
        f = IsAdminFilter()
        self.assertTrue(await f(SimpleNamespace(from_user=SimpleNamespace(id=9999)), self.settings))
        self.assertFalse(await f(SimpleNamespace(from_user=SimpleNamespace(id=1234)), self.settings))

        cb_mw = AdminCallbackMiddleware()
        unauth_call = SimpleNamespace(from_user=SimpleNamespace(id=1234), answer=AsyncMock())
        called = False

        async def next_handler(ev, data):
            nonlocal called
            called = True

        await cb_mw(next_handler, unauth_call, {"settings": self.settings})
        self.assertFalse(called)
        unauth_call.answer.assert_awaited_once_with("Доступ запрещен", show_alert=True)

        container = create_container(self.settings, self.repo)
        dp = create_dispatcher(container)
        router_names = [r.name for r in dp.sub_routers]
        self.assertEqual(router_names[0], "user_commands")
        self.assertEqual(router_names[1], "common_cancel")
        self.assertEqual(router_names[-1], "user_fallback")


if __name__ == "__main__":
    unittest.main()
