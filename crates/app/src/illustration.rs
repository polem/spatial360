//! The empty window's drawing: a WAV and a 360° video slide together into one MOV, then part again.

use std::time::Duration;

use gpui::*;

/// The group on the window root that files are dropped on.
pub const DROP_GROUP: &str = "drop";
const LOOP: Duration = Duration::from_millis(7000);
const TRAVEL: f32 = 52.;
const SPREAD: f32 = 17.;

#[derive(Debug, PartialEq)]
struct Pose {
    travel: f32,
    sources: f32,
    merged: f32,
    merged_rise: f32,
    plus: f32,
}

fn pose(ms: f32) -> Pose {
    let span = |from: f32, to: f32| ((ms - from) / (to - from)).clamp(0., 1.);
    let quint = ease_out_quint();
    let travel = if ms < 4950. { TRAVEL * ease_in_out(span(1500., 2800.)) } else { 0. };
    let sources = if ms < 5000. { 1. - span(2450., 2850.) } else { quint(span(5000., 5500.)) };
    let merged_in = quint(span(2500., 2950.));
    Pose {
        travel,
        sources,
        merged: merged_in * (1. - span(4500., 4900.)),
        merged_rise: 4. * (1. - merged_in),
        plus: if ms < 5100. { 1. - span(1500., 1800.) } else { quint(span(5100., 5500.)) },
    }
}

struct Colors {
    ink: Hsla,
    accent: Hsla,
    paper: Hsla,
}

pub fn merge(ink: Hsla, accent: Hsla, paper: Hsla) -> impl IntoElement {
    let colors = Colors { ink, accent, paper };
    let wav = tile(32., 38., 52., 64., "WAV", wave(26., 24., ink), &colors).group_drag_over::<ExternalPaths>(DROP_GROUP, |s| s.left(px(32. - SPREAD)));
    let video = tile(136., 38., 52., 64., "360°", globe(26., 24., 12., ink), &colors).group_drag_over::<ExternalPaths>(DROP_GROUP, |s| s.left(px(136. + SPREAD)));
    div()
        .relative()
        .w(px(220.))
        .h(px(140.))
        .child(
            div()
                .absolute()
                .left(px(80.))
                .top(px(33.))
                .w(px(60.))
                .h(px(74.))
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(accent)
                .opacity(0.)
                .group_drag_over::<ExternalPaths>(DROP_GROUP, |s| s.opacity(1.)),
        )
        .child(div().absolute().inset_0().child(plus(ink)).with_animation("merge-plus", Animation::new(LOOP).repeat(), |el, t| el.opacity(pose(ms(t)).plus)))
        .child(div().absolute().inset_0().child(wav).with_animation("merge-wav", Animation::new(LOOP).repeat(), |el, t| {
            let pose = pose(ms(t));
            el.left(px(pose.travel)).opacity(pose.sources)
        }))
        .child(div().absolute().inset_0().child(video).with_animation("merge-video", Animation::new(LOOP).repeat(), |el, t| {
            let pose = pose(ms(t));
            el.left(px(-pose.travel)).opacity(pose.sources)
        }))
        .child(div().absolute().inset_0().child(merged(&colors)).with_animation("merge-mov", Animation::new(LOOP).repeat(), |el, t| {
            let pose = pose(ms(t));
            el.opacity(pose.merged).top(px(pose.merged_rise))
        }))
}

fn ms(t: f32) -> f32 {
    t * LOOP.as_millis() as f32
}

fn merged(colors: &Colors) -> impl IntoElement {
    tile(80., 33., 60., 74., "MOV", globe(30., 27., 14., colors.accent), colors).border_color(colors.accent).text_color(colors.accent)
}

fn tile(left: f32, top: f32, w: f32, h: f32, label: &'static str, glyph: Div, colors: &Colors) -> Div {
    let accent = colors.accent;
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(w))
        .h(px(h))
        .rounded(px(7.))
        .border_1()
        .border_color(colors.ink)
        .bg(colors.paper)
        .text_color(colors.ink)
        .group_drag_over::<ExternalPaths>(DROP_GROUP, move |s| s.border_color(accent).text_color(accent))
        .child(glyph)
        .child(div().absolute().bottom(px(5.)).w_full().text_center().text_size(px(9.)).font_weight(FontWeight::SEMIBOLD).child(label))
}

fn wave(cx: f32, cy: f32, color: Hsla) -> Div {
    let bar = |dx: f32, h: f32| div().absolute().left(px(cx + dx - 1.)).top(px(cy - h / 2.)).w(px(2.)).h(px(h)).rounded(px(1.)).bg(color);
    div().child(bar(-12., 2.)).child(bar(-6., 12.)).child(bar(0., 22.)).child(bar(6., 12.)).child(bar(12., 6.))
}

fn globe(cx: f32, cy: f32, r: f32, color: Hsla) -> Div {
    let ring = |rx: f32| div().absolute().left(px(cx - rx)).top(px(cy - r)).w(px(2. * rx)).h(px(2. * r)).rounded_full().border_1().border_color(color);
    div().child(ring(r)).child(ring(r * 0.42)).child(div().absolute().left(px(cx - r)).top(px(cy - 0.5)).w(px(2. * r)).h(px(1.)).bg(color))
}

fn plus(color: Hsla) -> Div {
    div()
        .child(div().absolute().left(px(104.)).top(px(69.)).w(px(12.)).h(px(2.)).rounded(px(1.)).bg(color))
        .child(div().absolute().left(px(109.)).top(px(64.)).w(px(2.)).h(px(12.)).rounded(px(1.)).bg(color))
}

/// On macOS the system's Reduce motion setting freezes the drawing on its first frame.
pub fn follow_reduce_motion(cx: &mut App) {
    #[cfg(target_os = "macos")]
    cx.set_reduce_motion(objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion());
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

#[cfg(test)]
mod tests {
    use super::{Pose, TRAVEL, pose};

    #[test]
    fn the_loop_starts_and_ends_with_two_files_apart() {
        let apart = Pose { travel: 0., sources: 1., merged: 0., merged_rise: 4., plus: 1. };
        assert_eq!(pose(0.), apart);
        assert_eq!(pose(7000.), Pose { merged_rise: 0., ..apart });
    }

    #[test]
    fn midway_the_two_files_are_one_mov() {
        let p = pose(3500.);
        assert_eq!((p.travel, p.sources, p.merged, p.plus), (TRAVEL, 0., 1., 0.));
    }
}
