//! Renders the main window offscreen to a PNG: `screenshot <out.png> <spatial.wav> <video> [head-locked.wav]`.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, AppContext as _};
use spatial360_app::SlotKind;

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(out), Some(spatial), Some(video)) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: screenshot <out.png> <spatial.wav> <video> [head-locked.wav]");
        std::process::exit(2);
    };
    let head_locked = args.next();
    gpui_platform::application().run(move |cx: &mut App| {
        spatial360_app::init(cx);
        let window = spatial360_app::open_window(cx, move |view, _, cx| {
            view.update(cx, |view, cx| {
                view.set_slot(SlotKind::Spatial, Some(spatial), cx);
                view.set_slot(SlotKind::Video, Some(video), cx);
                view.set_slot(SlotKind::HeadLocked, head_locked, cx);
            })
        });
        cx.spawn(async move |cx| {
            let window = window.await?;
            cx.background_executor().timer(Duration::from_secs(3)).await;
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
