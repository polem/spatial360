#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::*;

fn main() {
    let app = gpui_platform::application();
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open(cx);
        }
    });
    app.run(|cx: &mut App| {
        spatial360_app::init(cx);
        open(cx);
    });
}

fn open(cx: &mut App) {
    spatial360_app::open_window(cx, |view, _, cx| view.update(cx, |view, cx| view.poll_updates(cx))).detach_and_log_err(cx);
    cx.activate(true);
}
