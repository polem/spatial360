use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::progress::Progress as ProgressBar;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::{ActiveTheme, Disableable, IndexPath, Root, Sizable, Theme, ThemeMode, h_flex, v_flex};
use spatial360_core::{Check, Error, InitialView, Job, LAYOUTS, Progress, STEREO_MODES, Severity, StereoMode, TARGETS, Target, check, describe, encode};

actions!(spatial360, [Encode, Cancel, OpenSpatial, Quit]);

const WARNING: u32 = 0xF0B45A;
const ACCENT: u32 = 0x2D9CDB;

type Choice = Entity<SelectState<Vec<SharedString>>>;

#[derive(Clone, Copy, PartialEq)]
pub enum SlotKind {
    Spatial,
    HeadLocked,
    Video,
}

impl SlotKind {
    fn label(self) -> &'static str {
        match self {
            SlotKind::Spatial => "Spatial audio file",
            SlotKind::HeadLocked => "Stereo file",
            SlotKind::Video => "Video file",
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            SlotKind::Spatial | SlotKind::HeadLocked => "Drop or load wav file",
            SlotKind::Video => "Drop or load video file",
        }
    }
}

struct Slot {
    path: PathBuf,
    summary: Option<Result<String, String>>,
}

struct Encoding {
    progress: Progress,
    cancel: Arc<AtomicBool>,
}

pub struct EncoderWindow {
    focus: FocusHandle,
    spatial: Option<Slot>,
    head_locked: Option<Slot>,
    video: Option<Slot>,
    /// Chosen in the save panel; otherwise the output is named after the inputs.
    chosen_output: Option<PathBuf>,
    target: Choice,
    layout: Choice,
    stereo: Choice,
    yaw: Entity<SliderState>,
    pitch: Entity<SliderState>,
    roll: Entity<SliderState>,
    check: Option<Result<Check, String>>,
    check_generation: u64,
    encoding: Option<Encoding>,
    outcome: Option<Result<String, String>>,
    _subscriptions: Vec<Subscription>,
}

fn choice(names: impl IntoIterator<Item = impl Into<SharedString>>, window: &mut Window, cx: &mut App) -> Choice {
    let names = names.into_iter().map(Into::into).collect();
    cx.new(|cx| SelectState::new(names, Some(IndexPath::new(0)), window, cx))
}

fn selected(choice: &Choice, cx: &App) -> usize {
    choice.read(cx).selected_index(cx).map_or(0, |i| i.row)
}

fn stereo_label(mode: StereoMode) -> &'static str {
    match mode {
        StereoMode::Mono => "Monoscopic",
        StereoMode::TopBottom => "Top-Bottom Stereoscopic",
        StereoMode::LeftRight => "Left-Right Stereoscopic",
    }
}

fn angle_slider(cx: &mut App, limit: f32) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(-limit).max(limit).step(1.).default_value(0.))
}

impl EncoderWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let target = choice(TARGETS.map(Target::name), window, cx);
        let layout = choice(["Detect from channel count"].into_iter().chain(LAYOUTS.map(|l| l.name())), window, cx);
        let stereo = choice(STEREO_MODES.map(stereo_label), window, cx);
        let (yaw, pitch, roll) = (angle_slider(cx, 180.), angle_slider(cx, 90.), angle_slider(cx, 180.));
        let mut subscriptions: Vec<_> = [&target, &layout, &stereo]
            .into_iter()
            .map(|c| cx.subscribe_in(c, window, |this, _, _: &SelectEvent<Vec<SharedString>>, _, cx| this.recheck(cx)))
            .collect();
        for slider in [&yaw, &pitch, &roll] {
            subscriptions.push(cx.subscribe(slider, |this, _, event: &SliderEvent, cx| {
                if matches!(event, SliderEvent::Release(_)) {
                    this.recheck(cx);
                }
                cx.notify();
            }));
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            spatial: None,
            head_locked: None,
            video: None,
            chosen_output: None,
            target,
            layout,
            stereo,
            yaw,
            pitch,
            roll,
            check: None,
            check_generation: 0,
            encoding: None,
            outcome: None,
            _subscriptions: subscriptions,
        }
    }

    fn slot(&self, kind: SlotKind) -> Option<&Slot> {
        match kind {
            SlotKind::Spatial => self.spatial.as_ref(),
            SlotKind::HeadLocked => self.head_locked.as_ref(),
            SlotKind::Video => self.video.as_ref(),
        }
    }

    fn slot_mut(&mut self, kind: SlotKind) -> &mut Option<Slot> {
        match kind {
            SlotKind::Spatial => &mut self.spatial,
            SlotKind::HeadLocked => &mut self.head_locked,
            SlotKind::Video => &mut self.video,
        }
    }

    pub fn set_slot(&mut self, kind: SlotKind, path: Option<PathBuf>, cx: &mut Context<Self>) {
        *self.slot_mut(kind) = path.clone().map(|path| Slot { path, summary: None });
        if let Some(path) = path {
            let probe = path.clone();
            let summary = cx.background_spawn(async move { describe(&probe).map_err(|e| e.to_string()) });
            cx.spawn(async move |this, cx| {
                let summary = summary.await;
                this.update(cx, |this, cx| {
                    if let Some(slot) = this.slot_mut(kind).as_mut().filter(|s| s.path == path) {
                        slot.summary = Some(summary);
                        cx.notify();
                    }
                })
            })
            .detach();
        }
        self.outcome = None;
        self.recheck(cx);
    }

    fn angle(&self, slider: &Entity<SliderState>, cx: &App) -> f64 {
        slider.read(cx).value().end() as f64
    }

    pub fn select_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let index = TARGETS.iter().position(|t| *t == target).expect("every target is listed");
        self.target.update(cx, |state, cx| state.set_selected_index(Some(IndexPath::new(index)), window, cx));
        self.recheck(cx);
    }

    fn selected_target(&self, cx: &App) -> Target {
        TARGETS[selected(&self.target, cx)]
    }

    fn output(&self, cx: &App) -> Option<PathBuf> {
        let target = self.selected_target(cx);
        if let Some(chosen) = &self.chosen_output {
            let has_target_extension = chosen.extension().is_some_and(|e| TARGETS.iter().any(|t| e.eq_ignore_ascii_case(t.extension())));
            if has_target_extension {
                return Some(chosen.with_extension(target.extension()));
            }
            let mut path = chosen.clone().into_os_string();
            path.push(format!(".{}", target.extension()));
            return Some(path.into());
        }
        target.default_output(&self.spatial.as_ref()?.path, self.video.as_ref().map(|s| s.path.as_path()))
    }

    fn job(&self, cx: &App) -> Option<Job> {
        let target = self.selected_target(cx);
        let video = match target.has_video() {
            true => Some(self.video.as_ref()?.path.clone()),
            false => None,
        };
        Some(Job {
            target,
            spatial: self.spatial.as_ref()?.path.clone(),
            layout: selected(&self.layout, cx).checked_sub(1).map(|i| LAYOUTS[i]),
            head_locked: self.head_locked.as_ref().filter(|_| target.has_video()).map(|s| s.path.clone()),
            video,
            stereo: STEREO_MODES[selected(&self.stereo, cx)],
            initial_view: InitialView {
                yaw: self.angle(&self.yaw, cx),
                pitch: self.angle(&self.pitch, cx),
                roll: self.angle(&self.roll, cx),
            },
            output: self.output(cx)?,
        })
    }

    fn recheck(&mut self, cx: &mut Context<Self>) {
        self.check_generation += 1;
        let generation = self.check_generation;
        let Some(job) = self.job(cx) else {
            self.check = None;
            cx.notify();
            return;
        };
        let result = cx.background_spawn(async move { check(&job).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = result.await;
            this.update(cx, |this, cx| {
                if this.check_generation == generation {
                    this.check = Some(result);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    fn can_encode(&self) -> bool {
        self.encoding.is_none() && matches!(&self.check, Some(Ok(c)) if c.is_valid())
    }

    fn encode(&mut self, _: &Encode, _: &mut Window, cx: &mut Context<Self>) {
        let (true, Some(job)) = (self.can_encode(), self.job(cx)) else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = smol::channel::unbounded();
        let flag = cancel.clone();
        let work = cx.background_spawn(async move {
            encode(&job, &flag, |p| {
                let _ = tx.send_blocking(p);
            })
            .map(|report| (job.output, report.warnings.len()))
        });
        self.encoding = Some(Encoding { progress: Progress::Probe, cancel });
        self.outcome = None;
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                this.update(cx, |this, cx| {
                    if let Some(e) = &mut this.encoding {
                        e.progress = progress;
                        cx.notify();
                    }
                })?;
            }
            let result = work.await;
            this.update(cx, |this, cx| {
                this.encoding = None;
                this.outcome = Some(match result {
                    Ok((path, 0)) => Ok(format!("Wrote {}", path.display())),
                    Ok((path, n)) => Ok(format!("Wrote {} with {n} warning(s)", path.display())),
                    Err(Error::Cancelled) => Err("Cancelled".into()),
                    Err(e) => Err(e.to_string()),
                });
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, _: &mut Context<Self>) {
        if let Some(e) = &self.encoding {
            e.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn browse(&mut self, kind: SlotKind, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                this.update(cx, |this, cx| this.set_slot(kind, paths.into_iter().next(), cx)).ok();
            }
        })
        .detach();
    }

    fn browse_output(&mut self, cx: &mut Context<Self>) {
        let current = self.output(cx).unwrap_or_else(|| PathBuf::from("spatial360").with_extension(self.selected_target(cx).extension()));
        let directory = current.parent().map(Path::to_path_buf).unwrap_or_default();
        let name = current.file_name().map(|n| n.to_string_lossy().into_owned());
        let path = cx.prompt_for_new_path(&directory, name.as_deref());
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                this.update(cx, |this, cx| {
                    this.chosen_output = Some(path);
                    this.recheck(cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn render_file(&self, kind: SlotKind, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let slot = self.slot(kind);
        let (name, name_color) = match slot {
            Some(slot) => (file_name(&slot.path), theme.foreground),
            None => (kind.placeholder().to_string(), theme.muted_foreground),
        };
        let summary = slot.map(|s| match &s.summary {
            None => ("Reading…".to_string(), theme.muted_foreground),
            Some(Ok(text)) => (text.clone(), theme.muted_foreground),
            Some(Err(e)) => (e.clone(), theme.danger),
        });
        let id = kind.label();
        let field = h_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .h(px(28.))
            .px_2()
            .rounded_sm()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_sm()
            .text_color(name_color)
            .child(div().truncate().child(name));
        let field = match enabled {
            true => field
                .drag_over::<ExternalPaths>(|style, _, _, _| style.border_color(rgb(ACCENT)))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| this.set_slot(kind, paths.paths().first().cloned(), cx))),
            false => field,
        };
        let control = v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(field)
                    .when(slot.is_some(), |row| {
                        row.child(
                            Button::new((id, 1usize))
                                .label("✕")
                                .ghost()
                                .small()
                                .disabled(!enabled)
                                .on_click(cx.listener(move |this, _, _, cx| this.set_slot(kind, None, cx))),
                        )
                    })
                    .child(
                        Button::new((id, 0usize))
                            .label("Load")
                            .small()
                            .disabled(!enabled)
                            .on_click(cx.listener(move |this, _, _, cx| this.browse(kind, cx))),
                    ),
            )
            .children(summary.map(|(text, color)| div().text_xs().text_color(color).child(text)));
        row(kind.label(), control)
    }

    fn render_angle(&self, label: &'static str, slider: &Entity<SliderState>, enabled: bool, cx: &App) -> impl IntoElement {
        row(
            label,
            h_flex()
                .gap_3()
                .child(div().flex_1().child(Slider::new(slider).disabled(!enabled)))
                .child(div().w(px(44.)).text_right().text_sm().text_color(rgb(ACCENT)).child(format!("{:.0}°", self.angle(slider, cx)))),
        )
    }

    fn render_form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.selected_target(cx);
        let has_video = target.has_video();
        let conversion = match &self.check {
            Some(Ok(Check { layout: Some(layout), resampled, .. })) => {
                let head_locked = if has_video && self.head_locked.is_some() { " + head-locked stereo on ch 5–6" } else { "" };
                let resampled = if *resampled { ", resampled to 48 kHz" } else { "" };
                format!("{} → {}{head_locked}, 24-bit PCM{resampled}", layout.name(), target.name())
            }
            _ => "Add the inputs to see the conversion".into(),
        };
        let output = self.output(cx).map_or("Not set".into(), |p| p.display().to_string());
        v_flex()
            .child(section("Output format", true, cx).child(row("Select format", Select::new(&self.target).small())))
            .child(
                section("Spatial audio", true, cx)
                    .child(row("Select format", Select::new(&self.layout).small()))
                    .child(self.render_file(SlotKind::Spatial, true, cx)),
            )
            .child(section("Head-locked stereo (optional)", has_video, cx).child(self.render_file(SlotKind::HeadLocked, has_video, cx)))
            .child(
                section("Video", has_video, cx)
                    .child(row("Video layout", Select::new(&self.stereo).small().disabled(!has_video)))
                    .child(self.render_file(SlotKind::Video, has_video, cx))
                    .child(self.render_angle("Initial yaw", &self.yaw, has_video, cx))
                    .child(self.render_angle("Initial pitch", &self.pitch, has_video, cx))
                    .child(self.render_angle("Initial roll", &self.roll, has_video, cx)),
            )
            .child(
                section("Output", true, cx)
                    .child(row(
                        "Save as",
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().min_w_0().text_sm().truncate().child(output))
                            .child(Button::new("save-as").label("Choose…").small().on_click(cx.listener(|this, _, _, cx| this.browse_output(cx)))),
                    ))
                    .child(row("Conversion", div().text_sm().text_color(cx.theme().muted_foreground).child(conversion))),
            )
    }

    fn render_encoding(&self, encoding: &Encoding, cx: &mut Context<Self>) -> impl IntoElement {
        let (stage, percent) = match encoding.progress {
            Progress::Probe => ("Checking inputs", None),
            Progress::Mux(f) => ("Converting audio and muxing", Some(f * 100.)),
            Progress::Inject => ("Writing spatial metadata", None),
            Progress::Verify => ("Verifying output", None),
        };
        let bar = ProgressBar::new("progress");
        let bar = match percent {
            Some(p) => bar.value(p as f32),
            None => bar.loading(true),
        };
        v_flex()
            .flex_1()
            .justify_center()
            .items_center()
            .gap_4()
            .p_8()
            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(stage))
            .child(div().w_full().child(bar))
            .child(div().text_color(cx.theme().muted_foreground).child(percent.map_or(String::new(), |p| format!("{p:.0} %"))))
            .child(Button::new("cancel").label("Cancel  ⌘.").danger().on_click(cx.listener(|this, _, window, cx| this.cancel(&Cancel, window, cx))))
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut lines: Vec<(Hsla, String)> = Vec::new();
        match &self.outcome {
            Some(Ok(msg)) => lines.push((theme.success, msg.clone())),
            Some(Err(msg)) => lines.push((theme.danger, msg.clone())),
            None => {}
        }
        match &self.check {
            Some(Ok(check)) if check.issues.is_empty() => lines.push((theme.success, "Ready to encode.".into())),
            Some(Ok(check)) => lines.extend(check.issues.iter().map(|i| {
                let color = if i.severity == Severity::Error { theme.danger } else { rgb(WARNING).into() };
                (color, i.to_string())
            })),
            Some(Err(e)) => lines.push((theme.danger, e.clone())),
            None if self.spatial.is_none() => lines.push((theme.muted_foreground, "Add spatial audio to start.".into())),
            None if self.video.is_none() => lines.push((theme.muted_foreground, "Add a 360 video to start.".into())),
            None => {}
        }
        v_flex()
            .gap_3()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(v_flex().gap_1().min_h(px(20.)).text_sm().children(lines.into_iter().map(|(color, text)| div().text_color(color).child(text))))
            .when(self.encoding.is_none(), |footer| {
                footer.child(
                    Button::new("encode")
                        .label("Encode  ⌘E")
                        .primary()
                        .disabled(!self.can_encode())
                        .on_click(cx.listener(|this, _, window, cx| this.encode(&Encode, window, cx))),
                )
            })
    }
}

impl Render for EncoderWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.encoding {
            Some(encoding) => self.render_encoding(encoding, cx).into_any_element(),
            None => div().id("form").flex_1().overflow_y_scroll().child(self.render_form(cx)).into_any_element(),
        };
        v_flex()
            .key_context("Encoder")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::encode))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(|this, _: &OpenSpatial, _, cx| this.browse(SlotKind::Spatial, cx)))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(body)
            .child(self.render_footer(cx))
    }
}

fn section(title: &'static str, enabled: bool, cx: &App) -> Div {
    let header = div()
        .px_4()
        .py_2()
        .border_t_2()
        .border_color(rgb(ACCENT))
        .bg(cx.theme().secondary)
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .child(title.to_uppercase());
    let section = v_flex().gap_3().pb_4().child(header);
    if enabled { section } else { section.opacity(0.4) }
}

fn row(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    h_flex()
        .px_4()
        .gap_4()
        .items_start()
        .child(div().w(px(150.)).flex_shrink_0().pt_1().text_sm().child(label))
        .child(div().flex_1().min_w_0().child(control))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let accent: Hsla = rgb(ACCENT).into();
        (theme.button_primary, theme.button_primary_hover, theme.button_primary_active) = (accent, accent.opacity(0.85), accent.opacity(0.7));
        theme.button_primary_foreground = white();
        (theme.slider_bar, theme.slider_thumb, theme.progress_bar, theme.ring) = (accent, white(), accent, accent);
    });
    cx.bind_keys([
        KeyBinding::new("cmd-e", Encode, None),
        KeyBinding::new("cmd-.", Cancel, None),
        KeyBinding::new("cmd-o", OpenSpatial, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
}

pub fn open_window(cx: &mut App, on_open: impl FnOnce(&Entity<EncoderWindow>, &mut Window, &mut App) + 'static) -> Task<Result<WindowHandle<Root>>> {
    let bounds = Bounds::centered(None, size(px(640.), px(900.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(560.), px(600.))),
            titlebar: Some(TitlebarOptions { title: Some("Spatial360".into()), ..Default::default() }),
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| EncoderWindow::new(window, cx));
            on_open(&view, window, cx);
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
}
