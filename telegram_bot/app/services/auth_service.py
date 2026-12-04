from __future__ import annotations

from app.repositories.backend_api import BackendApiRepository
from app.schemas.response import BotReply


class AuthService:
    """User registration, one-time OTP generation, and chat hygiene."""

    def __init__(self, api_repo: BackendApiRepository) -> None:
        self.api_repo = api_repo

    async def register(self, username: str, user_id: str) -> BotReply:
        try:
            status = await self.api_repo.register_user(username, user_id)
            if status == 200:
                return BotReply(
                    answer=(
                        "🎉 *Регистрация успешна!*\n\n"
                        "⚡ *Быстрый вход:* напиши команду /login чтобы получить одноразовый 6-значный код для входа в браузер."
                    ),
                    auto_delete_trigger=True,
                    auto_delete_sent=True,
                )
            if status in (409, 500):
                return BotReply(
                    answer=(
                        "ℹ️ *Вы уже зарегистрированы в системе!*\n\n"
                        "🔑 *Получить код для входа:* отправьте команду /login для получения одноразового кода авторизации в браузере."
                    ),
                )
            return BotReply(
                answer="❌ Произошла ошибка при регистрации. Попробуйте позже.",
                auto_delete_trigger=True,
                auto_delete_sent=True,
            )
        except Exception as e:
            print("Error during register:", e)
            return BotReply(
                answer="❌ Не удалось связаться с сервером авторизации.",
                auto_delete_trigger=True,
                auto_delete_sent=True,
            )

    async def generate_otp(self, username: str, user_id: str) -> BotReply:
        try:
            status, data = await self.api_repo.generate_otp(username, user_id)
            if status == 200:
                code = data.get("code")
                expires = int(data.get("expiresIn", 120))
                return BotReply(
                    answer=(
                        "🔑 *Твой одноразовый код для входа:*\n\n"
                        f"#️⃣ `{code}`\n\n"
                        f"⏳ Код действителен *{expires} секунд*.\n"
                        "Введи этот 6-значный код в окне браузера для входа."
                    ),
                    auto_delete_trigger=True,
                    auto_delete_sent=True,
                    auto_delete_delay=expires,
                )
            if status == 404:
                return BotReply(
                    answer="❌ Ваш аккаунт не найден. Отправьте /start для автоматической регистрации.",
                    auto_delete_trigger=True,
                    auto_delete_sent=True,
                )
            return BotReply(
                answer="❌ Ошибка сервера при генерации кода. Попробуйте позже.",
                auto_delete_trigger=True,
                auto_delete_sent=True,
            )
        except Exception as e:
            print("Error during OTP generate:", e)
            return BotReply(
                answer="❌ Не удалось связаться с сервером авторизации.",
                auto_delete_trigger=True,
                auto_delete_sent=True,
            )

    @staticmethod
    def delete_unknown() -> BotReply:
        return BotReply(auto_delete_trigger=True, auto_delete_delay=120)
