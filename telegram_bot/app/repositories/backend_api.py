from __future__ import annotations

from typing import Any

import aiohttp


class BackendApiRepository:
    """Async HTTP repository communicating with the Wispr Fastify backend."""

    def __init__(self, api_base: str, api_secret: str) -> None:
        self.api_base = api_base.rstrip("/")
        self.api_secret = api_secret
        self._session: aiohttp.ClientSession | None = None

    async def open(self) -> None:
        if self._session is None or self._session.closed:
            self._session = aiohttp.ClientSession(timeout=aiohttp.ClientTimeout(total=10))

    async def close(self) -> None:
        if self._session is not None and not self._session.closed:
            await self._session.close()
            self._session = None

    def _headers(self, *, json_body: bool = False) -> dict[str, str]:
        headers = {"x-bot-token": self.api_secret}
        if json_body:
            headers["Content-Type"] = "application/json"
        return headers

    async def _request(
        self,
        method: str,
        path: str,
        *,
        json: dict[str, Any] | None = None,
        params: dict[str, Any] | None = None,
        timeout: int = 10,
    ) -> tuple[int, Any]:
        url = f"{self.api_base}{path}"
        headers = self._headers(json_body=json is not None)
        req_timeout = aiohttp.ClientTimeout(total=timeout)

        if self._session is not None and not self._session.closed:
            async with self._session.request(
                method, url, json=json, params=params, headers=headers, timeout=req_timeout
            ) as resp:
                return await self._parse_response(resp)

        async with aiohttp.ClientSession(timeout=req_timeout) as temp_session:
            async with temp_session.request(
                method, url, json=json, params=params, headers=headers
            ) as resp:
                return await self._parse_response(resp)

    @staticmethod
    async def _parse_response(resp: aiohttp.ClientResponse) -> tuple[int, Any]:
        try:
            data = await resp.json(content_type=None)
        except Exception:
            data = await resp.text()
        return resp.status, data

    async def get_whitelists(self) -> tuple[list[str], dict[str, str | None]] | None:
        try:
            status, data = await self._request("GET", "/api/admin/whitelists")
            if status == 200 and isinstance(data, dict):
                ips = list(data.get("ips", []))
                tg_ids = {str(item["id"]): item.get("name") for item in data.get("tg_ids", [])}
                return ips, tg_ids
        except Exception as e:
            print("[BOT] Failed to load whitelists on startup:", e)
        return None

    async def manage_whitelist(
        self, action: str, type_name: str, value: str, name: str | None = None
    ) -> bool:
        payload: dict[str, Any] = {"type": type_name, "value": value}
        if name:
            payload["name"] = name
        try:
            method = "POST" if action == "add" else "DELETE" if action == "del" else None
            if not method:
                return False
            status, _ = await self._request(method, "/api/admin/whitelists", json=payload)
            return status == 200
        except Exception as e:
            print("API error:", e)
            return False

    async def register_user(self, username: str, user_id: str) -> int:
        status, _ = await self._request(
            "POST",
            "/api/auth/register",
            json={"username": username, "user_id": str(user_id)},
        )
        return status

    async def generate_otp(self, username: str, user_id: str) -> tuple[int, dict[str, Any]]:
        status, data = await self._request(
            "POST",
            "/api/auth/otp/generate",
            json={"username": username, "user_id": str(user_id)},
        )
        return status, data if isinstance(data, dict) else {}

    async def save_hwid_name(self, hwid: str, name: str) -> bool:
        try:
            status, _ = await self._request(
                "POST", "/api/admin/hwid_name", json={"hwid": hwid, "name": name}
            )
            return status == 200
        except Exception as e:
            print("API error hwid_name:", e)
            return False

    async def list_users(self) -> list[dict[str, Any]]:
        try:
            status, data = await self._request("GET", "/api/admin/users")
            if status == 200 and isinstance(data, dict):
                return data.get("users", [])
        except Exception as e:
            print("API error users:", e)
        return []

    async def update_user(self, user_id: str, username: str) -> bool:
        try:
            status, _ = await self._request(
                "PUT", f"/api/admin/users/{user_id}", json={"username": username}
            )
            return status == 200
        except Exception as e:
            print("API error users:", e)
            return False

    async def delete_user(self, user_id: str) -> bool:
        try:
            status, data = await self._request("DELETE", f"/api/admin/users/{user_id}")
            print(f"DEBUG DELETE user {user_id}: status={status} text={data}")
            return status == 200
        except Exception as e:
            print("API error users:", e)
            return False

    async def fetch_traffic(self) -> dict[str, dict[str, Any]]:
        try:
            status, data = await self._request("GET", "/api/admin/traffic")
            if status == 200 and isinstance(data, dict):
                return {str(u["id"]): u for u in data.get("users", [])}
        except Exception as e:
            print("API error traffic:", e)
        return {}

    async def send_command(self, user_id: str, command: str) -> bool:
        try:
            status, _ = await self._request(
                "POST",
                "/api/admin/command",
                json={"user_id": user_id, "command": command},
            )
            return status == 200
        except Exception as e:
            print("API error command:", e)
            return False

    async def fetch_device_events(self, username: str | None = None) -> tuple[int, Any]:
        params = {"username": username} if username else None
        return await self._request("GET", "/api/admin/device_events", params=params)

    async def clear_device_events(self) -> tuple[int, Any]:
        return await self._request("DELETE", "/api/admin/device_events")

    async def fetch_wisp_logs(
        self, page: int = 0, limit: int = 10, username: str | None = None
    ) -> tuple[int, Any]:
        params: dict[str, Any] = {"page": page, "limit": limit}
        if username:
            params["username"] = username
        return await self._request("GET", "/api/admin/wisp_logs", params=params)

    async def clear_wisp_logs(self) -> tuple[int, Any]:
        return await self._request("DELETE", "/api/admin/wisp_logs")

    async def fetch_wisp_stats(
        self,
        page: int = 0,
        limit: int = 10,
        username: str | None = None,
        start_date: str | None = None,
        end_date: str | None = None,
    ) -> tuple[int, Any]:
        params: dict[str, Any] = {"page": page, "limit": limit}
        if username and username.lower() != "все":
            params["username"] = username
        if start_date:
            params["start_date"] = start_date
        if end_date:
            params["end_date"] = end_date
        return await self._request("GET", "/api/admin/wisp_stats", params=params)
