#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if app_lib::security::self_destruct::maybe_run_worker() {
        return;
    }
    app_lib::run();
}
