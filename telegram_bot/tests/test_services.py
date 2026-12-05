from __future__ import annotations

from app.schemas.response import BotReply
from app.services.admin_service import AdminService
from app.services.auth_service import AuthService
from app.states.admin import AdminStates
from tests.conftest import FakeApiRepo


async def test_auth_service_replies(fake_repo: FakeApiRepo) -> None:
    auth = AuthService(fake_repo)  # type: ignore[arg-type]

    reg_reply = await auth.register("alice", "1001")
    assert isinstance(reg_reply, BotReply)
    assert reg_reply.answer is not None and "Регистрация успешна" in reg_reply.answer
    assert reg_reply.auto_delete_trigger is True
    assert reg_reply.auto_delete_sent is True

    fake_repo.register_status = 409
    dup_reply = await auth.register("alice", "1001")
    assert dup_reply.answer is not None and "уже зарегистрированы" in dup_reply.answer
    assert dup_reply.auto_delete_sent is False

    otp_reply = await auth.generate_otp("alice", "1001")
    assert otp_reply.answer is not None and "372://4821-93041827" in otp_reply.answer
    assert otp_reply.auto_delete_delay == 120
    assert otp_reply.auto_delete_trigger is True
    assert otp_reply.auto_delete_sent is True

    unknown_reply = auth.delete_unknown()
    assert unknown_reply.answer is None
    assert unknown_reply.auto_delete_trigger is True


async def test_admin_service_users_logs_and_stats(fake_repo: FakeApiRepo) -> None:
    admin = AdminService(fake_repo)  # type: ignore[arg-type]

    assert admin.cancel_action(None) is None
    cancel_reply = admin.cancel_action(AdminStates.waiting_for_ip.state)
    assert cancel_reply is not None and cancel_reply.clear_state is True

    users_text, _ = await admin.build_users_page(0)
    assert "Всего в базе: 2" in users_text

    profile = await admin.build_user_profile("u-1")
    assert profile is not None
    prof_text, _ = profile
    assert "MainPC" in prof_text
    assert "Онлайн" in prof_text
    assert "1.0 MB" in prof_text

    cmd_reply = await admin.send_command("u_cmd:restart:u-1")
    assert cmd_reply.alert == "Команда отправлена!"
    assert cmd_reply.show_alert is True
    assert fake_repo.commands_sent == [("u-1", "restart")]

    rename_reply = await admin.submit_rename_user("alice_new", {"edit_user_id": "u-1"})
    assert rename_reply.answer is not None and "alice_new" in rename_reply.answer
    assert rename_reply.clear_state is True

    dev_text, _ = await admin.build_device_logs_page(0)
    assert "MainPC" in dev_text

    wisp_text, _ = await admin.build_wisp_logs_page(0)
    assert "example.com:443" in wisp_text

    stats_text, _ = await admin.build_wisp_stats_page(0, period_name="today")
    assert "Всего запросов: `7`" in stats_text

    bad_period = await admin.apply_wisp_stats_custom_period("bad", {"wispstats_user": "alice"})
    assert bad_period.answer is not None and "Неверный формат даты" in bad_period.answer
    assert bad_period.exit_state is False

    ok_period = await admin.apply_wisp_stats_custom_period(
        "25.08.2026 18:00 - 25.08.2026 19:00",
        {"wispstats_user": "alice"},
    )
    assert ok_period.exit_state is True
    assert ok_period.state_data["wispstats_start"] == "2026-08-25T15:00:00Z"
    assert ok_period.answer is not None and "Всего запросов: `7`" in ok_period.answer
