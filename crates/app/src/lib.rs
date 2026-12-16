use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::progress::Progress as ProgressBar;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{ActiveTheme, Disableable, IndexPath, Root, Sizable, Theme, ThemeMode, h_flex, v_flex};
use spatial360_domain::{
    Check, Error, Field, InitialView, Job, LAYOUTS, Layout, Progress, Role, STEREO_MODES, Severity, StereoMode, TARGETS, Target,
    format_size,
};
#[cfg(target_os = "macos")]
use spatial360_avf_loader::AvFoundation;
use spatial360_engine::{check, describe, encode, sort_inputs};
use spatial360_domain::Prefer;
use spatial360_ffmpeg::{Ffmpeg, set_tool_dir, tool_dir};
use spatial360_wav::Wav;

/// WAV in process, then ffmpeg when it is installed, AVFoundation without it.
#[cfg(target_os = "macos")]
static BACKEND: Prefer<Wav, Prefer<Ffmpeg, AvFoundation>> = Prefer(Wav, Prefer(Ffmpeg, AvFoundation));
#[cfg(not(target_os = "macos"))]
static BACKEND: Prefer<Wav, Ffmpeg> = Prefer(Wav, Ffmpeg);

/// Whether video encodes work without ffmpeg.
fn native_video() -> bool {
    #[cfg(target_os = "macos")]
    return spatial360_domain::Source::supports(&AvFoundation, Path::new("video.mov"));
    #[cfg(not(target_os = "macos"))]
    false
}

actions!(spatial360, [Encode, Cancel, OpenFiles, LocateTools, CheckForUpdates, Quit]);

mod illustration;
mod player;
mod update;

const YOUTUBE_HELP: &str = "https://polem.github.io/spatial360/guide.html#upload-to-youtube";

#[cfg(any(target_os = "macos", windows))]
mod native_menu;

/// A list choice: GPUI's select on Linux, a native pop-up menu on macOS and Windows.
#[derive(Clone)]
struct Choice {
    state: Entity<SelectState<Vec<SharedString>>>,
    names: Vec<SharedString>,
}

/// Per-OS conventions: one layout everywhere, native metrics, accent and wording.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Mac,
    Windows,
    Gnome,
}

impl Global for Look {}

/// False once an offscreen render pins the appearance, so the window stops following the system.
struct FollowSystem(bool);

impl Global for FollowSystem {}

impl Look {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Look::Mac
        } else if cfg!(windows) {
            Look::Windows
        } else {
            Look::Gnome
        }
    }

    fn accent(self, dark: bool) -> Hsla {
        rgb(match (self, dark) {
            (Look::Mac, false) => 0x0068DA,
            (Look::Mac, true) => 0x0A84FF,
            (Look::Windows, _) => 0x005FB8,
            (Look::Gnome, _) => 0x3584E4,
        })
        .into()
    }

    fn radius(self) -> Pixels {
        px(match self {
            Look::Mac => 10.,
            Look::Windows => 6.,
            Look::Gnome => 12.,
        })
    }

    fn window_height(self) -> Pixels {
        px(match self {
            Look::Mac => 720.,
            Look::Windows | Look::Gnome => 800.,
        })
    }

    fn row_height(self) -> Pixels {
        px(match self {
            Look::Mac => 40.,
            Look::Windows | Look::Gnome => 56.,
        })
    }

    fn text_size(self) -> Pixels {
        px(match self {
            Look::Mac => 13.,
            Look::Windows => 14.,
            Look::Gnome => 15.,
        })
    }

    fn caption_size(self) -> Pixels {
        self.text_size() - px(2.)
    }

    fn choose(self) -> &'static str {
        match self {
            Look::Windows => "Browse…",
            Look::Mac | Look::Gnome => "Choose…",
        }
    }

    fn change(self) -> &'static str {
        match self {
            Look::Windows => "Browse…",
            Look::Mac | Look::Gnome => "Change…",
        }
    }

    fn reveal(self) -> &'static str {
        match self {
            Look::Mac => "Show in Finder",
            Look::Windows => "Show in File Explorer",
            Look::Gnome => "Show in Files",
        }
    }

    fn encode_hint(self) -> &'static str {
        match self {
            Look::Mac => "⌘E",
            Look::Windows | Look::Gnome => "Ctrl+E",
        }
    }

    fn cancel_hint(self) -> &'static str {
        match self {
            Look::Mac => "⌘.",
            Look::Windows | Look::Gnome => "Esc",
        }
    }
}

/// Window colours the theme does not carry: grouped-form ground, cards and hairlines.
struct Palette {
    window: Hsla,
    card: Hsla,
    border: Hsla,
    bar: Hsla,
    muted: Hsla,
    warning: Hsla,
    danger: Hsla,
    success_mark: Hsla,
}

impl Palette {
    fn new(look: Look, cx: &App) -> Self {
        let theme = cx.theme();
        let dark = theme.is_dark();
        let hex = |light: u32, night: u32| -> Hsla { rgb(if dark { night } else { light }).into() };
        let (window, card) = match look {
            Look::Mac => (hex(0xECECEC, 0x1E1E1E), hex(0xFFFFFF, 0x2A2A2C)),
            Look::Windows => (hex(0xF3F3F3, 0x202020), hex(0xFFFFFF, 0x2B2B2B)),
            Look::Gnome => (hex(0xFAFAFB, 0x222226), hex(0xFFFFFF, 0x2E2E32)),
        };
        Self {
            window,
            card,
            border: hex(0xE0E0E2, 0x3A3A3C),
            bar: hex(0xF6F6F7, 0x262628),
            muted: hex(0x6E6E73, 0x98989D),
            warning: hex(0x9A5B00, 0xF0B45A),
            danger: theme.danger,
            success_mark: hex(0x1F9D47, 0x32D15D),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SlotKind {
    Spatial,
    HeadLocked,
    Video,
}

impl From<Role> for SlotKind {
    fn from(role: Role) -> Self {
        match role {
            Role::Spatial => SlotKind::Spatial,
            Role::HeadLocked => SlotKind::HeadLocked,
            Role::Video => SlotKind::Video,
        }
    }
}

impl SlotKind {
    fn label(self) -> &'static str {
        match self {
            SlotKind::Spatial => "Spatial audio",
            SlotKind::HeadLocked => "Head-locked stereo",
            SlotKind::Video => "Video",
        }
    }

    fn empty(self) -> &'static str {
        match self {
            SlotKind::Spatial => "Drop an ambisonic WAV here",
            SlotKind::HeadLocked => "Optional · narration or music that stays put when the view turns",
            SlotKind::Video => "Drop an equirectangular MOV or MP4 here",
        }
    }

    fn field(self) -> Field {
        match self {
            SlotKind::Spatial => Field::Spatial,
            SlotKind::HeadLocked => Field::HeadLocked,
            SlotKind::Video => Field::Video,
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
    view_open: bool,
    check: Option<Result<Check, String>>,
    check_generation: u64,
    encoding: Option<Encoding>,
    outcome: Option<Result<(PathBuf, u64), String>>,
    /// What the last drop added and left out.
    notice: Option<String>,
    /// Looked up when the window opens and when the user picks a folder, not on every frame.
    tool_dir: Option<PathBuf>,
    update: Option<update::Release>,
    player: Option<player::Player>,
    /// Degrees to the right of straight ahead, for listening on headphones.
    direction: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

fn choice(names: impl IntoIterator<Item = impl Into<SharedString>>, window: &mut Window, cx: &mut App) -> Choice {
    let names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
    let state = cx.new(|cx| SelectState::new(names.clone(), Some(IndexPath::new(0)), window, cx));
    Choice { state, names }
}

fn selected(choice: &Choice, cx: &App) -> usize {
    choice.state.read(cx).selected_index(cx).map_or(0, |i| i.row)
}

fn angle_slider(cx: &mut App, limit: f32) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(-limit).max(limit).step(1.).default_value(0.))
}

impl EncoderWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let target = choice(TARGETS.map(Target::name), window, cx);
        let layout = choice(["Automatic"].into_iter().chain(LAYOUTS.map(|l| l.name())), window, cx);
        let stereo = choice(STEREO_MODES.map(StereoMode::label), window, cx);
        let (yaw, pitch, roll) = (angle_slider(cx, 180.), angle_slider(cx, 90.), angle_slider(cx, 180.));
        let direction = angle_slider(cx, 180.);
        let mut subscriptions: Vec<_> = [&target, &layout, &stereo]
            .into_iter()
            .map(|c| cx.subscribe_in(&c.state, window, |this, _, _: &SelectEvent<Vec<SharedString>>, _, cx| this.recheck(cx)))
            .collect();
        for slider in [&yaw, &pitch, &roll] {
            subscriptions.push(cx.subscribe(slider, |this, _, event: &SliderEvent, cx| {
                if matches!(event, SliderEvent::Release(_)) {
                    this.recheck(cx);
                }
                cx.notify();
            }));
        }
        subscriptions.push(cx.subscribe(&direction, |this, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            if let Some(player) = &this.player {
                player.turn(-value.end());
            }
            cx.notify();
        }));
        subscriptions.push(cx.observe_window_appearance(window, |_, window, cx| {
            if cx.global::<FollowSystem>().0 {
                Theme::sync_system_appearance(Some(window), cx);
                apply_accent(cx);
            }
        }));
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
            view_open: false,
            check: None,
            check_generation: 0,
            encoding: None,
            outcome: None,
            notice: None,
            tool_dir: tool_dir(),
            update: None,
            player: None,
            direction,
            _subscriptions: subscriptions,
        }
    }

    pub fn poll_updates(&self, cx: &mut Context<Self>) {
        if update::EXPLANATION.is_some() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let found = cx.background_spawn(async { update::newer_release() }).await;
                let shown = this.update(cx, |this, cx| {
                    if let Ok(Some(release)) = found
                        && load_setting("dismissed-update").as_deref() != Some(release.version.as_str())
                    {
                        this.update = Some(release);
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    break;
                }
                cx.background_executor().timer(update::CHECK_EVERY).await;
            }
        })
        .detach();
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if let Some(explanation) = update::EXPLANATION {
            self.notice = Some(explanation.into());
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { update::newer_release() }).await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(Some(release)) => this.update = Some(release),
                    Ok(None) => this.notice = Some(format!("Spatial360 {} is the latest version.", update::CURRENT)),
                    Err(e) => this.notice = Some(format!("Cannot check for updates: {e}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        if self.player.take().is_some() {
            cx.notify();
            return;
        }
        let Some(spatial) = &self.spatial else { return };
        let target = self.selected_target(cx);
        let layout = selected(&self.layout, cx).checked_sub(1).map(|i| LAYOUTS[i]);
        let head_locked = self.head_locked.as_ref().filter(|_| target.has_video()).map(|s| s.path.as_path());
        let yaw = -self.direction.read(cx).value().end();
        match player::Player::start(&spatial.path, layout, head_locked, yaw) {
            Ok(player) => self.player = Some(player),
            Err(e) => self.notice = Some(format!("Cannot play the spatial audio: {e}")),
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let playing = this.update(cx, |this, cx| {
                    if this.player.as_ref().is_some_and(player::Player::finished) {
                        this.player = None;
                        cx.notify();
                    }
                    this.player.is_some()
                });
                if !matches!(playing, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn render_listening(&self, look: Look, palette: &Palette, cx: &App) -> Option<impl IntoElement> {
        self.player.as_ref()?;
        let degrees = self.direction.read(cx).value().end();
        let shown = match degrees.round() as i32 {
            0 => "Ahead".to_string(),
            d if d < 0 => format!("{}° left", -d),
            d => format!("{d}° right"),
        };
        Some(
            v_flex()
                .child(
                    h_flex()
                        .min_h(px(36.))
                        .px_3()
                        .gap_3()
                        .child(div().flex_1().child("Facing"))
                        .child(div().w(px(220.)).child(Slider::new(&self.direction)))
                        .child(div().w(px(64.)).text_right().text_size(look.caption_size()).child(shown)),
                )
                .child(caption("Use headphones. Turning here only changes what you hear, not the file.".into(), palette.muted, look)),
        )
    }

    fn dismiss_update(&mut self, cx: &mut Context<Self>) {
        if let Some(release) = self.update.take() {
            save_setting("dismissed-update", &release.version).ok();
        }
        cx.notify();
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
        *self.slot_mut(kind) = path.map(|path| Slot { path, summary: None });
        self.describe(kind, cx);
        self.outcome = None;
        self.recheck(cx);
    }

    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let sorted = cx.background_spawn(async move { sort_inputs(&BACKEND, &paths) });
        cx.spawn(async move |this, cx| {
            let sorted = sorted.await;
            this.update(cx, |this, cx| {
                for (role, path) in &sorted.placed {
                    this.set_slot((*role).into(), Some(path.clone()), cx);
                }
                let unused = sorted.unused.iter().map(|(path, reason)| format!("{} not used: {reason}.", file_name(path)));
                let added = match sorted.placed.len() {
                    0 => None,
                    n => Some(format!("Added {}.", plural(n, "file"))),
                };
                let lines: Vec<String> = added.into_iter().chain(unused).collect();
                this.notice = (sorted.placed.len() > 1 || !sorted.unused.is_empty()).then(|| lines.join(" "));
                cx.notify();
            })
        })
        .detach();
    }

    fn describe(&mut self, kind: SlotKind, cx: &mut Context<Self>) {
        let Some(path) = self.slot(kind).map(|slot| slot.path.clone()) else { return };
        let probe = path.clone();
        let summary = cx.background_spawn(async move { describe(&BACKEND, &probe).map_err(|e| e.to_string()) });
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

    fn angle(&self, slider: &Entity<SliderState>, cx: &App) -> f64 {
        slider.read(cx).value().end() as f64
    }

    pub fn select_target(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let index = TARGETS.iter().position(|t| *t == target).expect("every target is listed");
        self.target.state.update(cx, |state, cx| state.set_selected_index(Some(IndexPath::new(index)), window, cx));
        self.recheck(cx);
    }

    fn selected_target(&self, cx: &App) -> Target {
        TARGETS[selected(&self.target, cx)]
    }

    fn output(&self, cx: &App) -> Option<PathBuf> {
        let target = self.selected_target(cx);
        if let Some(chosen) = &self.chosen_output {
            return Some(target.output_for(chosen));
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
        self.player = None;
        self.check_generation += 1;
        let generation = self.check_generation;
        let Some(job) = self.job(cx) else {
            self.check = None;
            cx.notify();
            return;
        };
        let result = cx.background_spawn(async move { check(&job, &BACKEND).map_err(|e| e.to_string()) });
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
            encode(&job, &BACKEND, &BACKEND, &flag, |p| {
                let _ = tx.send_blocking(p);
            })
            .map(|_| {
                let size = std::fs::metadata(&job.output).map_or(0, |m| m.len());
                (job.output, size)
            })
        });
        self.player = None;
        self.encoding = Some(Encoding { progress: Progress::Probe, cancel });
        self.outcome = None;
        self.notice = None;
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
                this.outcome = match result {
                    Ok(done) => Some(Ok(done)),
                    Err(Error::Cancelled) => None,
                    Err(e) => Some(Err(e.to_string())),
                };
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

    fn browse_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                this.update(cx, |this, cx| this.add_files(paths, cx)).ok();
            }
        })
        .detach();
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

    fn choose_tool_dir(&mut self, cx: &mut Context<Self>) {
        let prompt = PathPromptOptions { files: true, directories: true, multiple: false, prompt: Some("Use This Folder".into()) };
        let paths = cx.prompt_for_paths(prompt);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(picked) = paths.into_iter().next() else { return };
            let dir = if picked.is_file() { picked.parent().map(Path::to_path_buf).unwrap_or(picked) } else { picked };
            this.update(cx, |this, cx| {
                this.outcome = save_tool_dir(&dir).err().map(|e| Err(format!("Cannot save the ffmpeg folder: {e}")));
                set_tool_dir(Some(dir));
                this.tool_dir = tool_dir();
                for kind in [SlotKind::Spatial, SlotKind::HeadLocked, SlotKind::Video] {
                    this.describe(kind, cx);
                }
                this.recheck(cx);
            })
            .ok();
        })
        .detach();
    }

    fn render_tools_banner(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.tool_dir.is_some() || native_video() {
            return None;
        }
        Some(
            h_flex()
                .p_3()
                .gap_3()
                .rounded(look.radius())
                .border_1()
                .border_color(palette.warning)
                .bg(palette.card)
                .child(titled(
                    "ffmpeg not found".into(),
                    "Video and formats other than WAV need it: install ffmpeg, or locate the folder that holds ffmpeg and ffprobe.".into(),
                    palette.muted,
                    look,
                ))
                .child(
                    Button::new("tool-dir")
                        .label("Locate…")
                        .small()
                        .disabled(self.encoding.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.choose_tool_dir(cx))),
                ),
        )
    }

    fn render_update(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let release = self.update.clone()?;
        Some(
            h_flex()
                .p_3()
                .gap_3()
                .rounded(look.radius())
                .border_1()
                .border_color(cx.theme().button_primary)
                .bg(palette.card)
                .child(titled(
                    format!("Spatial360 {} is available", release.version),
                    format!("You have version {}.", update::CURRENT),
                    palette.muted,
                    look,
                ))
                .child(Button::new("download-update").label("Download").small().on_click(move |_, _, cx| cx.open_url(&release.url)))
                .child(Button::new("dismiss-update").label("✕").ghost().xsmall().tooltip("Dismiss").on_click(cx.listener(|this, _, _, cx| this.dismiss_update(cx)))),
        )
    }

    fn render_notice(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let notice = self.notice.clone()?;
        Some(
            h_flex()
                .px_3()
                .py_2()
                .gap_3()
                .rounded(look.radius())
                .border_1()
                .border_color(palette.border)
                .bg(palette.card)
                .child(div().flex_1().min_w_0().text_size(look.caption_size()).child(notice))
                .child(Button::new("dismiss").label("✕").ghost().xsmall().tooltip("Dismiss").on_click(cx.listener(|this, _, _, cx| {
                    this.notice = None;
                    cx.notify();
                }))),
        )
    }

    fn issues(&self, field: Field, look: Look, palette: &Palette) -> impl IntoElement {
        let issues = match &self.check {
            Some(Ok(check)) => check.issues.iter().filter(|i| i.field == field).collect(),
            _ => Vec::new(),
        };
        v_flex().children(issues.into_iter().map(|issue| {
            let (mark, color) = match issue.severity {
                Severity::Error => ("✕", palette.danger),
                Severity::Warning => ("⚠", palette.warning),
            };
            caption(format!("{mark}  {}", capitalize(&issue.message)), color, look)
        }))
    }

    fn render_file(&self, kind: SlotKind, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.encoding.is_some();
        let slot = self.slot(kind);
        let (title, subtitle, subtitle_color) = match slot {
            Some(slot) => match &slot.summary {
                None => (file_name(&slot.path), "Reading…".to_string(), palette.muted),
                Some(Ok(summary)) => (file_name(&slot.path), format!("{} · {summary}", kind.label()), palette.muted),
                Some(Err(e)) => (file_name(&slot.path), e.clone(), palette.danger),
            },
            None => (kind.label().to_string(), kind.empty().to_string(), palette.muted),
        };
        let id = kind.label();
        let row = h_flex()
            .min_h(look.row_height())
            .px_3()
            .py_1p5()
            .gap_3()
            .child(titled(title, subtitle, subtitle_color, look))
            .when(kind == SlotKind::Spatial && slot.is_some_and(|s| matches!(s.summary, Some(Ok(_)))), |row| {
                let playing = self.player.is_some();
                row.child(
                    Button::new("listen")
                        .label(if playing { "■" } else { "▶" })
                        .ghost()
                        .xsmall()
                        .tooltip(if playing { "Stop" } else { "Listen on headphones" })
                        .disabled(locked)
                        .on_click(cx.listener(|this, _, _, cx| this.listen(cx))),
                )
            })
            .when(slot.is_some(), |row| {
                row.child(
                    Button::new((id, 1usize))
                        .label("✕")
                        .ghost()
                        .xsmall()
                        .tooltip(format!("Remove {}", kind.label().to_lowercase()))
                        .disabled(locked)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_slot(kind, None, cx))),
                )
            })
            .child(
                Button::new((id, 0usize))
                    .label(look.choose())
                    .small()
                    .disabled(locked)
                    .on_click(cx.listener(move |this, _, _, cx| this.browse(kind, cx))),
            );
        v_flex()
            .child(row)
            .when(kind == SlotKind::Spatial, |file| file.children(self.render_listening(look, palette, cx)))
            .child(self.issues(kind.field(), look, palette))
    }

    #[cfg(any(target_os = "macos", windows))]
    fn pop_up(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        use raw_window_handle::HasWindowHandle as _;
        let Ok(handle) = window.window_handle() else { return };
        let (handle, at, current) = (handle.as_raw(), window.mouse_position(), selected(&choice, cx));
        cx.spawn_in(window, async move |this, cx| {
            let Some(index) = native_menu::pop_up(handle, &choice.names, current, at) else { return };
            cx.update(|window, cx| choice.state.update(cx, |state, cx| state.set_selected_index(Some(IndexPath::new(index)), window, cx))).ok();
            this.update(cx, |this, cx| this.recheck(cx)).ok();
        })
        .detach();
    }

    /// `shown` replaces the selected name on the button, so "Automatic" can say what it detected.
    fn render_choice(&self, label: &'static str, choice: &Choice, shown: SharedString, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let row = h_flex().min_h(look.row_height()).px_3().gap_3().child(div().flex_1().child(label));
        let locked = self.encoding.is_some();
        if !cfg!(any(target_os = "macos", windows)) || look == Look::Gnome {
            return row.child(div().w(px(260.)).child(Select::new(&choice.state).small().disabled(locked)));
        }
        let button = h_flex().id(label).px_2().gap_2().border_1().border_color(palette.border).bg(palette.card);
        let button = match look {
            Look::Mac => button.h(px(24.)).rounded(px(6.)).child(shown).child(div().text_size(look.caption_size()).text_color(palette.muted).child("⌃⌄")),
            _ => button
                .h(px(32.))
                .min_w(px(220.))
                .rounded(px(4.))
                .child(div().flex_1().child(shown))
                .child(div().text_size(look.caption_size()).text_color(palette.muted).child("⌄")),
        };
        #[cfg(any(target_os = "macos", windows))]
        let button = {
            let choice = choice.clone();
            button.when(!locked, |button| button.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| this.pop_up(choice.clone(), window, cx))))
        };
        row.child(button)
    }

    fn render_layout(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let automatic = selected(&self.layout, cx) == 0;
        let detected = match &self.check {
            Some(Ok(Check { layout: Some(layout), .. })) if automatic => Some(*layout),
            _ => None,
        };
        let shown = match detected {
            Some(layout) => format!("Automatic ({})", layout.short_name()).into(),
            None => self.layout.names[selected(&self.layout, cx)].clone(),
        };
        let guessed = matches!(detected, Some(Layout::AmbiX1 | Layout::AmbiX2));
        v_flex()
            .child(self.render_choice("Input layout", &self.layout, shown, look, palette, cx))
            .when(guessed, |row| row.child(caption("Assumed ambiX (ACN/SN3D). Choose FuMa if the file is W-X-Y-Z.".into(), palette.muted, look)))
    }

    fn render_angle(&self, label: &'static str, slider: &Entity<SliderState>, look: Look, cx: &App) -> impl IntoElement {
        h_flex()
            .min_h(px(36.))
            .px_3()
            .gap_3()
            .child(div().flex_1().child(label))
            .child(div().w(px(220.)).child(Slider::new(slider).disabled(self.encoding.is_some())))
            .child(div().w(px(44.)).text_right().text_size(look.caption_size()).child(format!("{:.0}°", self.angle(slider, cx))))
    }

    fn render_view(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let view = InitialView { yaw: self.angle(&self.yaw, cx), pitch: self.angle(&self.pitch, cx), roll: self.angle(&self.roll, cx) };
        let (open, closed) = match look {
            Look::Mac => ("▾", "▸"),
            _ => ("⌃", "⌄"),
        };
        let mark = div().text_color(palette.muted).child(if self.view_open { open } else { closed });
        let toggle = h_flex()
            .id("initial-view")
            .min_h(look.row_height())
            .px_3()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.view_open = !this.view_open;
                cx.notify();
            }));
        let summary = div().text_color(palette.muted).child(view.summary());
        let toggle = match look {
            Look::Mac => toggle.child(mark).child(div().flex_1().child("Initial view")).child(summary),
            _ => toggle.child(div().flex_1().child("Initial view")).child(summary).child(mark),
        };
        v_flex()
            .child(toggle)
            .when(self.view_open, |view| {
                view.pb_2()
                    .child(self.render_angle("Yaw", &self.yaw, look, cx))
                    .child(self.render_angle("Pitch", &self.pitch, look, cx))
                    .child(self.render_angle("Roll", &self.roll, look, cx))
            })
            .child(self.issues(Field::View, look, palette))
    }

    fn output_detail(&self, output: Option<&Path>, target: Target) -> String {
        let Some(path) = output else {
            return match target.has_video() {
                true => "Named after the video once it is added".into(),
                false => "Named after the spatial audio once it is added".into(),
            };
        };
        let folder = format!("In {}", path.parent().map(home_relative).unwrap_or_default());
        let Some(Ok(Check { layout: Some(_), resampled, .. })) = &self.check else { return folder };
        let channels = target.channel_summary(self.head_locked.is_some());
        let resampled = if *resampled { ", resampled to 48 kHz" } else { "" };
        format!("{folder} · {channels}{resampled}")
    }

    fn render_form(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.selected_target(cx);
        let card = || v_flex().bg(palette.card).border_1().border_color(palette.border).rounded(look.radius());
        let rule = || div().h(px(1.)).mx_3().bg(palette.border);
        let group = |title: &'static str, body: Div| v_flex().gap_1p5().child(div().pl_3().font_weight(FontWeight::SEMIBOLD).child(title)).child(body);
        let format = card().child(self.render_choice("Output format", &self.target, target.name().into(), look, palette, cx));
        let form = v_flex().gap_4().children(self.render_update(look, palette, cx)).children(self.render_tools_banner(look, palette, cx)).children(self.render_notice(look, palette, cx)).child(format);

        if [SlotKind::Spatial, SlotKind::HeadLocked, SlotKind::Video].iter().all(|kind| self.slot(*kind).is_none()) {
            let needs = match target.has_video() {
                true => "An ambisonic WAV and a 360° video, plus a stereo WAV for narration or music if you have one.",
                false => "An ambisonic WAV.",
            };
            return form.flex_1().child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_center()
                    .when(target.has_video(), |empty| empty.child(illustration::merge(palette.muted, cx.theme().button_primary, palette.card)))
                    .child(div().text_size(look.text_size() + px(4.)).font_weight(FontWeight::SEMIBOLD).child("Drop your files on this window"))
                    .child(div().max_w(px(360.)).text_color(palette.muted).child(needs))
                    .child(
                        Button::new("open-files")
                            .label("Choose Files…")
                            .on_click(cx.listener(|this, _, _, cx| this.browse_files(cx))),
                    ),
            );
        }

        let mut audio = card().child(self.render_file(SlotKind::Spatial, look, palette, cx)).child(rule()).child(self.render_layout(look, palette, cx));
        if target.has_video() {
            audio = audio.child(rule()).child(self.render_file(SlotKind::HeadLocked, look, palette, cx));
        }
        let output = self.output(cx);
        let output_name = output.as_deref().map_or("Not set yet".into(), file_name);
        let stereo_name = self.stereo.names[selected(&self.stereo, cx)].clone();
        form.child(group("Audio", audio))
            .child(match target.has_video() {
                true => group(
                    "Video",
                    card()
                        .child(self.render_file(SlotKind::Video, look, palette, cx))
                        .child(rule())
                        .child(self.render_choice("Layout", &self.stereo, stereo_name, look, palette, cx))
                        .child(rule())
                        .child(self.render_view(look, palette, cx)),
                ),
                false => v_flex()
                    .p_3()
                    .rounded(look.radius())
                    .border_1()
                    .border_color(palette.border)
                    .text_size(look.caption_size())
                    .text_color(palette.muted)
                    .child("Video and head-locked stereo are not part of a WAV file. Files you added stay loaded for when you switch back."),
            })
            .child(group(
                "Save as",
                card()
                    .child(
                        h_flex()
                            .min_h(look.row_height())
                            .px_3()
                            .py_1p5()
                            .gap_3()
                            .child(titled(output_name, self.output_detail(output.as_deref(), target), palette.muted, look))
                            .child(
                                Button::new("save-as")
                                    .label(look.change())
                                    .small()
                                    .disabled(self.encoding.is_some())
                                    .on_click(cx.listener(|this, _, _, cx| this.browse_output(cx))),
                            ),
                    )
                    .child(self.issues(Field::Output, look, palette)),
            ))
    }

    fn render_bar(&self, look: Look, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = h_flex().h(px(56.)).flex_shrink_0().px_5().gap_3().border_t_1().border_color(palette.border).bg(palette.bar);
        if let Some(encoding) = &self.encoding {
            let (stage, fraction) = match encoding.progress {
                Progress::Probe => ("Checking inputs", None),
                Progress::Mux(f) => ("Converting audio", Some(f)),
                Progress::Inject => ("Writing spatial metadata", None),
                Progress::Verify => ("Checking the result", None),
            };
            let progress = ProgressBar::new("progress");
            let progress = match fraction {
                Some(f) => progress.value((f * 100.) as f32),
                None => progress.loading(true),
            };
            let label = fraction.map_or(stage.to_string(), |f| format!("{stage} · {:.0} %", f * 100.));
            return bar
                .child(v_flex().flex_1().gap_1().child(div().text_size(look.caption_size()).child(label)).child(progress))
                .child(
                    Button::new("cancel")
                        .label("Cancel")
                        .tooltip(format!("Cancel ({})", look.cancel_hint()))
                        .on_click(cx.listener(|this, _, window, cx| this.cancel(&Cancel, window, cx))),
                );
        }
        let encode = Button::new("encode")
            .label("Encode")
            .primary()
            .tooltip(format!("Encode ({})", look.encode_hint()))
            .disabled(!self.can_encode())
            .on_click(cx.listener(|this, _, window, cx| this.encode(&Encode, window, cx)));
        match &self.outcome {
            Some(Ok((path, size))) => {
                let video = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mov"));
                let checked = if video { " · spatial metadata checked" } else { "" };
                let reveal = path.clone();
                let youtube = div()
                    .id("youtube-help")
                    .text_size(look.caption_size())
                    .text_color(cx.theme().button_primary)
                    .cursor_pointer()
                    .child("Upload to YouTube")
                    .on_click(|_, _, cx| cx.open_url(YOUTUBE_HELP));
                return bar
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(div().text_color(palette.success_mark).child("✓"))
                            .child(
                                v_flex().flex_1().min_w_0().child(div().truncate().child(format!("{} is ready", file_name(path)))).child(
                                    h_flex()
                                        .gap_1()
                                        .text_size(look.caption_size())
                                        .text_color(palette.muted)
                                        .child(format!("{}{checked}", format_size(*size)))
                                        .when(video, |line| line.child("·").child(youtube)),
                                ),
                            ),
                    )
                    .child(Button::new("reveal").label(look.reveal()).on_click(move |_, _, cx| cx.reveal_path(&reveal)))
                    .child(encode);
            }
            Some(Err(message)) => {
                let full = message.clone();
                return bar
                    .child(
                        div()
                            .id("failure")
                            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                            .flex_1()
                            .min_w_0()
                            .text_size(look.caption_size())
                            .text_color(palette.danger)
                            .line_clamp(2)
                            .child(format!("Encoding failed: {message}")),
                    )
                    .child(encode);
            }
            None => {}
        }
        let (status, color) = match &self.check {
            Some(Ok(check)) => {
                let errors = check.issues.iter().filter(|i| i.severity == Severity::Error).count();
                let warnings = check.issues.len() - errors;
                match (errors, warnings) {
                    (0, 0) => ("Ready to encode".into(), palette.muted),
                    (0, w) => (plural(w, "warning"), palette.warning),
                    (e, _) => (plural(e, "problem") + " to fix", palette.danger),
                }
            }
            Some(Err(e)) => (e.clone(), palette.danger),
            None if self.spatial.is_none() => ("Add spatial audio to start".into(), palette.muted),
            None => ("Add a video to start".into(), palette.muted),
        };
        bar.child(div().flex_1().min_w_0().text_size(look.caption_size()).text_color(color).line_clamp(2).child(status)).child(encode)
    }
}

impl Render for EncoderWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = *cx.global::<Look>();
        let palette = Palette::new(look, cx);
        let accent = cx.theme().button_primary;
        let root = v_flex()
            .key_context("Encoder")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::encode))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(|this, _: &OpenFiles, _, cx| this.browse_files(cx)))
            .on_action(cx.listener(|this, _: &LocateTools, _, cx| this.choose_tool_dir(cx)))
            .on_action(cx.listener(|this, _: &CheckForUpdates, _, cx| this.check_for_updates(cx)))
            .size_full()
            .border_2()
            .border_color(transparent_black())
            .bg(palette.window)
            .text_color(cx.theme().foreground)
            .text_size(look.text_size())
            .when(look == Look::Mac, |window| {
                window.child(
                    div()
                        .h(px(50.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Spatial360"),
                )
            })
            .child(
                v_flex()
                    .id("form")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_5()
                    .py_4()
                    .when(self.encoding.is_some(), |form| form.opacity(0.5))
                    .child(self.render_form(look, &palette, cx)),
            )
            .child(self.render_bar(look, &palette, cx));
        match self.encoding {
            Some(_) => root,
            None => root
                .group(illustration::DROP_GROUP)
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(accent))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx))),
        }
    }
}

fn caption(text: String, color: Hsla, look: Look) -> Div {
    div().px_3().pb_2().text_size(look.caption_size()).text_color(color).child(text)
}

fn home_relative(dir: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    match home.as_deref().and_then(|home| dir.strip_prefix(home).ok()) {
        Some(rest) if !cfg!(windows) => Path::new("~").join(rest).display().to_string(),
        _ => dir.display().to_string(),
    }
}

fn titled(title: String, subtitle: String, subtitle_color: Hsla, look: Look) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .child(div().truncate().child(title))
        .child(div().text_size(look.caption_size()).text_color(subtitle_color).child(subtitle))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn settings_dir() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    };
    Some(base?.join("Spatial360"))
}

fn load_setting(name: &str) -> Option<String> {
    std::fs::read_to_string(settings_dir()?.join(name)).ok().filter(|text| !text.is_empty())
}

fn save_setting(name: &str, text: &str) -> std::io::Result<()> {
    let settings = settings_dir().ok_or_else(|| std::io::Error::other("no settings folder for this user"))?;
    std::fs::create_dir_all(&settings)?;
    std::fs::write(settings.join(name), text)
}

fn load_tool_dir() -> Option<PathBuf> {
    load_setting("ffmpeg-dir").map(PathBuf::from)
}

fn save_tool_dir(dir: &Path) -> std::io::Result<()> {
    save_setting("ffmpeg-dir", dir.to_str().ok_or_else(|| std::io::Error::other("the folder name is not valid UTF-8"))?)
}

/// `Theme::change` reloads the theme, so the accent is applied again after every appearance change.
pub fn apply_accent(cx: &mut App) {
    let look = *cx.global::<Look>();
    let accent = look.accent(cx.theme().is_dark());
    Theme::update(cx, |theme| {
        (theme.button_primary, theme.button_primary_hover, theme.button_primary_active) = (accent, accent.opacity(0.85), accent.opacity(0.7));
        theme.button_primary_foreground = white();
        (theme.slider_bar, theme.slider_thumb, theme.progress_bar, theme.ring) = (accent, white(), accent, accent);
    });
}

/// For offscreen renders of another OS's look or appearance; the app itself follows the system.
pub fn set_look(look: Look, mode: ThemeMode, cx: &mut App) {
    cx.set_global(look);
    cx.set_global(FollowSystem(false));
    Theme::change(mode, None, cx);
    apply_accent(cx);
}

pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    cx.set_global(Look::current());
    cx.set_global(FollowSystem(true));
    set_tool_dir(load_tool_dir());
    Theme::sync_system_appearance(None, cx);
    apply_accent(cx);
    illustration::follow_reduce_motion(cx);
    let [encode, cancel, open, quit] = if cfg!(target_os = "macos") {
        ["cmd-e", "cmd-.", "cmd-o", "cmd-q"]
    } else {
        ["ctrl-e", "escape", "ctrl-o", "ctrl-q"]
    };
    cx.bind_keys([
        KeyBinding::new(encode, Encode, None),
        KeyBinding::new(cancel, Cancel, None),
        KeyBinding::new(open, OpenFiles, None),
        KeyBinding::new(quit, Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus([
        Menu::new("Spatial360").items([
            MenuItem::action("Check for Updates…", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("Quit Spatial360", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open Files…", OpenFiles),
            MenuItem::action("Locate ffmpeg…", LocateTools),
            MenuItem::separator(),
            MenuItem::action("Encode", Encode),
            MenuItem::action("Cancel Encoding", Cancel),
        ]),
    ]);
}

pub fn open_window(cx: &mut App, on_open: impl FnOnce(&Entity<EncoderWindow>, &mut Window, &mut App) + 'static) -> Task<Result<WindowHandle<Root>>> {
    let mac = cfg!(target_os = "macos");
    let bounds = Bounds::centered(None, size(px(600.), cx.global::<Look>().window_height()), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(520.), px(600.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Spatial360".into()),
                appears_transparent: mac,
                traffic_light_position: mac.then(|| point(px(18.), px(18.))),
            }),
            app_id: Some("spatial360".into()),
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| EncoderWindow::new(window, cx));
            on_open(&view, window, cx);
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
}
