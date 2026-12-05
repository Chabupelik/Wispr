from __future__ import annotations

from typing import Any

import pytest

from app.core.config import BotSettings


class FakeApiRepo:
    """In-memory fake of BackendApiRepository for isolated unit and router tests."""

    def __init__(self) -> None:
        self.whitelists_ips = ["1.2.3.4"]
        self.whitelists_tgs: dict[str, str | None] = {"1001": "Alice"}
        self.users = [
            {"id": "u-1", "username": "alice", "telegram_id": "1001"},
            {"id": "u-2", "username": "bob", "telegram_id": "1002"},
        ]
        self.traffic: dict[str, dict[str, Any]] = {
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
        self.otp_result: tuple[int, dict[str, Any]] = (
            200,
            {"code": "4821-93041827", "expiresIn": 120},
        )
        self.commands_sent: list[tuple[str, str]] = []
        self.opened = False
        self.closed = False

    async def open(self) -> None:
        self.opened = True

    async def close(self) -> None:
        self.closed = True

    async def get_whitelists(self) -> tuple[list[str], dict[str, str | None]]:
        return list(self.whitelists_ips), dict(self.whitelists_tgs)

    async def manage_whitelist(
        self, action: str, type_name: str, value: str, name: str | None = None
    ) -> bool:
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

    async def register_user(self, username: str, user_id: str) -> int:
        return self.register_status

    async def generate_otp(self, username: str, user_id: str) -> tuple[int, dict[str, Any]]:
        return self.otp_result

    async def list_users(self) -> list[dict[str, Any]]:
        return list(self.users)

    async def fetch_traffic(self) -> dict[str, dict[str, Any]]:
        return dict(self.traffic)

    async def fetch_device_events(self, username: str | None = None) -> tuple[int, dict[str, Any]]:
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

    async def fetch_wisp_logs(
        self, page: int = 0, limit: int = 10, username: str | None = None
    ) -> tuple[int, dict[str, Any]]:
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

    async def fetch_wisp_stats(
        self,
        page: int = 0,
        limit: int = 10,
        username: str | None = None,
        start_date: str | None = None,
        end_date: str | None = None,
    ) -> tuple[int, dict[str, Any]]:
        return 200, {
            "stats": [{"target_host": "example.com", "req_count": 7}],
            "total_hosts": 1,
            "total_requests": 7,
        }

    async def delete_user(self, user_id: str) -> bool:
        before = len(self.users)
        self.users = [u for u in self.users if str(u["id"]) != str(user_id)]
        return len(self.users) < before

    async def update_user(self, user_id: str, username: str) -> bool:
        for u in self.users:
            if str(u["id"]) == str(user_id):
                u["username"] = username
                return True
        return False

    async def send_command(self, user_id: str, command: str) -> bool:
        self.commands_sent.append((user_id, command))
        return True

    async def save_hwid_name(self, hwid: str, name: str) -> bool:
        for t in self.traffic.values():
            if t.get("hwid") == hwid:
                t["hwid_name"] = name
        return True


@pytest.fixture
def settings() -> BotSettings:
    return BotSettings(
        bot_token="123:test",
        api_base="http://backend:8080",
        api_secret="sec",
        admin_id="9999",
    )


@pytest.fixture
def fake_repo() -> FakeApiRepo:
    return FakeApiRepo()
