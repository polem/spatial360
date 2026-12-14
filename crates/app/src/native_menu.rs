//! Native pop-up menus (AppKit, Win32) for choices; GPUI draws no native controls.

use gpui::{Pixels, Point, SharedString};
use muda::dpi::{LogicalPosition, Position};
use muda::{CheckMenuItem, ContextMenu, Menu, MenuEvent};
use raw_window_handle::RawWindowHandle;

/// Shows `items` with `selected` checked at `at` (window coordinates) and returns the picked index.
/// It blocks until the menu closes, so call it while no GPUI entity is borrowed.
pub fn pop_up(window: RawWindowHandle, items: &[SharedString], selected: usize, at: Point<Pixels>) -> Option<usize> {
    let menu = Menu::new();
    let entries: Vec<CheckMenuItem> =
        items.iter().enumerate().map(|(i, item)| CheckMenuItem::with_id(i.to_string(), item, true, i == selected, None)).collect();
    for entry in &entries {
        menu.append(entry).ok()?;
    }
    while MenuEvent::receiver().try_recv().is_ok() {}
    let position = Some(Position::Logical(LogicalPosition::new(f64::from(at.x), f64::from(at.y))));
    // SAFETY: the handle comes from the live window that triggered the menu, on the main thread.
    let picked = unsafe {
        match window {
            #[cfg(target_os = "macos")]
            RawWindowHandle::AppKit(handle) => menu.show_context_menu_for_nsview(handle.ns_view.as_ptr(), position),
            #[cfg(windows)]
            RawWindowHandle::Win32(handle) => menu.show_context_menu_for_hwnd(handle.hwnd.get(), position),
            _ => false,
        }
    };
    if !picked {
        return None;
    }
    MenuEvent::receiver().try_recv().ok()?.id.0.parse().ok()
}
