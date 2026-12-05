from __future__ import annotations

import asyncio

from aiogram import types

_background_tasks: set[asyncio.Task[None]] = set()


def get_username(message: types.Message) -> str:
    if not message.from_user:
        return "tg_unknown"
    return message.from_user.username or f"tg_{message.from_user.id}"


def get_user_id(message: types.Message) -> str:
    return str(message.from_user.id) if message.from_user else "0"


async def delete_messages_later(
    msg1: types.Message | None,
    msg2: types.Message | None = None,
    delay: int = 120,
) -> None:
    await asyncio.sleep(delay)
    for msg in (msg1, msg2):
        if msg:
            try:
                await msg.delete()
            except Exception:
                pass


def schedule_delete(
    msg1: types.Message | None,
    msg2: types.Message | None = None,
    delay: int = 120,
) -> asyncio.Task[None]:
    task = asyncio.create_task(delete_messages_later(msg1, msg2, delay))
    _background_tasks.add(task)
    task.add_done_callback(_background_tasks.discard)
    return task
