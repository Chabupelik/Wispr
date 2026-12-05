from __future__ import annotations

from aiogram.types import InlineKeyboardButton, InlineKeyboardMarkup


def back_to_admin_keyboard(label: str = "🔙 Назад") -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[[InlineKeyboardButton(text=label, callback_data="admin_back")]]
    )


def admin_main_keyboard() -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[
            [
                InlineKeyboardButton(
                    text="🧑‍💻 Зарегистрированные юзеры", callback_data="admin_dbusers"
                )
            ],
            [InlineKeyboardButton(text="📜 Логи устройств", callback_data="admin_devlogs")],
            [InlineKeyboardButton(text="🌐 Логи Wisp", callback_data="admin_wisplogs")],
            [InlineKeyboardButton(text="📊 Статистика Wisp", callback_data="admin_wispstats")],
            [InlineKeyboardButton(text="🌐 Управление IP", callback_data="admin_ip")],
            [InlineKeyboardButton(text="👥 Управление TG ID", callback_data="admin_tg")],
            [InlineKeyboardButton(text="💻 Назвать ПК", callback_data="admin_name_pc")],
            [InlineKeyboardButton(text="🔄 Обновить кэш с сервера", callback_data="admin_refresh")],
        ]
    )


def whitelist_keyboard(type_name: str) -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[
            [InlineKeyboardButton(text="➕ Добавить", callback_data=f"add_{type_name}")],
            [InlineKeyboardButton(text="➖ Удалить", callback_data=f"del_{type_name}")],
            [
                InlineKeyboardButton(
                    text="Включить/Выключить ALL", callback_data=f"toggle_{type_name}_all"
                )
            ],
            [InlineKeyboardButton(text="🔙 Назад", callback_data="admin_back")],
        ]
    )


def users_list_keyboard(users: list[dict], page: int, total_pages: int) -> InlineKeyboardMarkup:
    kb = [
        [
            InlineKeyboardButton(
                text=f"👤 {u['username']} (ID: {u['id']})", callback_data=f"u_view:{u['id']}"
            )
        ]
        for u in users
    ]
    nav_row = []
    if page > 0:
        nav_row.append(InlineKeyboardButton(text="⬅️ Назад", callback_data=f"u_page:{page - 1}"))
    if page < total_pages - 1:
        nav_row.append(InlineKeyboardButton(text="Вперед ➡️", callback_data=f"u_page:{page + 1}"))
    if nav_row:
        kb.append(nav_row)
    kb.append([InlineKeyboardButton(text="🔙 Назад в меню", callback_data="admin_back")])
    return InlineKeyboardMarkup(inline_keyboard=kb)


def user_profile_keyboard(user_id: str) -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[
            [
                InlineKeyboardButton(
                    text="🔍 Найти устройство", callback_data=f"u_cmd:find:{user_id}"
                )
            ],
            [InlineKeyboardButton(text="🚪 Обычный режим", callback_data=f"u_cmd:norm:{user_id}")],
            [InlineKeyboardButton(text="✒️ Изменить Имя", callback_data=f"u_edit:{user_id}")],
            [InlineKeyboardButton(text="💻 Назвать ПК", callback_data=f"u_hwname:{user_id}")],
            [InlineKeyboardButton(text="🗑 Удалить браузер", callback_data=f"u_delapp:{user_id}")],
            [InlineKeyboardButton(text="❌ Удалить", callback_data=f"u_del:{user_id}")],
            [InlineKeyboardButton(text="🔙 К списку", callback_data="admin_dbusers")],
        ]
    )


def delete_app_confirm_keyboard(user_id: str) -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[
            [InlineKeyboardButton(text="✅ Да, удалить", callback_data=f"u_delapp_go:{user_id}")],
            [InlineKeyboardButton(text="❌ Отмена", callback_data=f"u_view:{user_id}")],
        ]
    )


def logs_empty_keyboard(section: str, has_filter: bool) -> InlineKeyboardMarkup:
    kb = [
        [
            InlineKeyboardButton(
                text="🔍 Фильтр по юзеру" if section == "devlogs" else "🔍 Фильтр",
                callback_data=f"admin_{section}_filter",
            )
        ]
    ]
    if has_filter:
        kb.append(
            [
                InlineKeyboardButton(
                    text="❌ Сбросить фильтр", callback_data=f"admin_{section}_clearfilter"
                )
            ]
        )
    kb.append([InlineKeyboardButton(text="🔙 Назад в меню", callback_data="admin_back")])
    return InlineKeyboardMarkup(inline_keyboard=kb)


def logs_page_keyboard(
    section: str, page: int, total_pages: int, has_filter: bool
) -> InlineKeyboardMarkup:
    kb = []
    nav_row = []
    if page > 0:
        nav_row.append(
            InlineKeyboardButton(text="⬅️ Назад", callback_data=f"admin_{section}Page:{page - 1}")
        )
    if page < total_pages - 1:
        nav_row.append(
            InlineKeyboardButton(text="Вперед ➡️", callback_data=f"admin_{section}Page:{page + 1}")
        )
    if nav_row:
        kb.append(nav_row)

    ctrl_row = [InlineKeyboardButton(text="🔍 Фильтр", callback_data=f"admin_{section}_filter")]
    if has_filter:
        ctrl_row.append(
            InlineKeyboardButton(text="❌ Сбросить", callback_data=f"admin_{section}_clearfilter")
        )
    kb.append(ctrl_row)

    kb.append(
        [InlineKeyboardButton(text="🗑 Очистить логи", callback_data=f"admin_{section}_clear")]
    )
    kb.append([InlineKeyboardButton(text="🔙 Назад в меню", callback_data="admin_back")])
    return InlineKeyboardMarkup(inline_keyboard=kb)


def wisp_stats_period_keyboard() -> InlineKeyboardMarkup:
    return InlineKeyboardMarkup(
        inline_keyboard=[
            [InlineKeyboardButton(text="Сегодня", callback_data="admin_wispstats_period:today")],
            [InlineKeyboardButton(text="Вчера", callback_data="admin_wispstats_period:yesterday")],
            [
                InlineKeyboardButton(
                    text="За 3 дня (Всё время)", callback_data="admin_wispstats_period:all"
                )
            ],
            [
                InlineKeyboardButton(
                    text="Свой промежуток", callback_data="admin_wispstats_period:custom"
                )
            ],
            [InlineKeyboardButton(text="🔙 Отмена", callback_data="admin_back")],
        ]
    )


def wisp_stats_keyboard(page: int, total_pages: int) -> InlineKeyboardMarkup:
    kb = []
    nav_row = []
    if page > 0:
        nav_row.append(
            InlineKeyboardButton(text="⬅️ Назад", callback_data=f"admin_wispstatsPage:{page - 1}")
        )
    if page < total_pages - 1:
        nav_row.append(
            InlineKeyboardButton(text="Вперед ➡️", callback_data=f"admin_wispstatsPage:{page + 1}")
        )
    if nav_row:
        kb.append(nav_row)
    kb.append(
        [InlineKeyboardButton(text="🔙 К выбору пользователя", callback_data="admin_wispstats")]
    )
    kb.append([InlineKeyboardButton(text="🔙 Назад в меню", callback_data="admin_back")])
    return InlineKeyboardMarkup(inline_keyboard=kb)
