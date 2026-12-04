from aiogram.fsm.state import State, StatesGroup


class AdminStates(StatesGroup):
    waiting_for_ip = State()
    waiting_for_tg_id = State()
    waiting_for_name = State()
    waiting_for_user_new_name = State()
    waiting_for_devlogs_user = State()
    waiting_for_wisplogs_user = State()
    waiting_for_wispstats_user = State()
    waiting_for_wispstats_period_custom = State()
    waiting_for_hwid_name = State()
    waiting_for_global_hwid = State()
    waiting_for_global_hwid_name = State()
