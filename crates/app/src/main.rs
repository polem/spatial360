#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::*;

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        spatial360_app::init(cx);
        spatial360_app::open_window(cx, |_, _, _| {}).detach_and_log_err(cx);
        cx.activate(true);
    });
}
