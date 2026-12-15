//! Renders the main window offscreen to a PNG:
//! `screenshot <out.png> <mac|windows|gnome> <light|dark> <output-format> <spatial.wav> <video> [head-locked.wav]`.
//! `-` as the spatial audio renders the empty window. With `SCREENSHOT_ENCODE=1` it encodes first and captures the finished state.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, AppContext as _};
use gpui_component::ThemeMode;
use spatial360_app::{Encode, Look, SlotKind};
use spatial360_domain::Target;

fn main() {
    let usage = "usage: screenshot <out.png> <mac|windows|gnome> <light|dark> <output-format> <spatial.wav> <video> [head-locked.wav]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, look, mode, target, spatial, video, rest @ ..] = args.as_slice() else {
        eprintln!("{usage}");
        std::process::exit(2);
    };
    let look = match look.as_str() {
        "mac" => Look::Mac,
        "windows" => Look::Windows,
        "gnome" => Look::Gnome,
        _ => panic!("{usage}"),
    };
    let mode = if mode == "dark" { ThemeMode::Dark } else { ThemeMode::Light };
    let target: Target = target.parse().expect(usage);
    let (out, spatial, video) = (PathBuf::from(out), PathBuf::from(spatial), PathBuf::from(video));
    let head_locked = rest.first().map(PathBuf::from);
    let encode_first = std::env::var_os("SCREENSHOT_ENCODE").is_some();

    gpui_platform::application().run(move |cx: &mut App| {
        spatial360_app::init(cx);
        spatial360_app::set_look(look, mode, cx);
        let window = spatial360_app::open_window(cx, move |view, window, cx| {
            view.update(cx, |view, cx| {
                view.select_target(target, window, cx);
                if spatial.as_os_str() != "-" {
                    view.set_slot(SlotKind::Spatial, Some(spatial), cx);
                    view.set_slot(SlotKind::Video, Some(video), cx);
                }
                view.set_slot(SlotKind::HeadLocked, head_locked, cx);
            })
        });
        cx.spawn(async move |cx| {
            let window = window.await?;
            cx.background_executor().timer(Duration::from_secs(3)).await;
            if encode_first {
                cx.update_window(window.into(), |_, window, cx| window.dispatch_action(Box::new(Encode), cx))?;
                cx.background_executor().timer(Duration::from_secs(10)).await;
            }
            let image = cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.render_to_image()
            })??;
            image.save(&out)?;
            cx.update(|cx| cx.quit());
            anyhow::Ok(())
        })
        .detach();
    });
}
