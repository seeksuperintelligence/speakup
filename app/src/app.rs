//! Starts the app and owns what is not a view: the windows, the menu bar item, the pill, the zoom.

use crate::{
    assets::Assets,
    demo, live, logging,
    pill::Pill,
    state::{self, Backend, Command, State},
    status_item::{StatusEvent, StatusItem},
    text_input,
    theme::{BASE_REM, Theme},
    window::{self, MainWindow},
    window_state,
};
use speakup_core::{MicChoice, Settings};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    ActivationPolicy, App, AppContext as _, Context, Entity, Global, KeyBinding, Menu, MenuItem, QuitMode, TaskExt as _,
    WindowHandle, WindowingRequest, actions, px,
};

actions!(
    speakup,
    [
        Quit, Hide, CloseWindow, Minimize, OpenWindow, GoModels, GoHistory, GoSettings, Find, FocusNext,
        FocusPrev, ZoomIn, ZoomOut, ZoomReset, ToggleRecording, ShowModelsInFinder, About,
    ]
);

pub struct Shell {
    pub main: Option<WindowHandle<MainWindow>>,
    opening: bool,
    pub pill: Option<Pill>,
    pub status: Option<StatusItem>,
}

/// How to reach the shell from anywhere: `app::shell(cx)`.
struct GlobalShell(Entity<Shell>);
impl Global for GlobalShell {}

pub fn shell(cx: &App) -> Entity<Shell> {
    cx.global::<GlobalShell>().0.clone()
}

/// The scale chosen for the display the window opened on, used until the user picks one.
#[derive(Clone, Copy)]
pub struct AutoScale(pub f32);
impl Global for AutoScale {}

/// How large everything is: what the user picked, else what suits the display. 1 is the design size.
pub fn scale(cx: &App) -> f32 {
    let auto = cx.try_global::<AutoScale>().map_or(1., |auto| auto.0);
    state::state(cx).read(cx).settings.zoom.unwrap_or(auto)
}

/// The rem size for the current scale. Every length made with `theme::u` follows it.
pub fn rem_size(cx: &App) -> f32 {
    BASE_REM * scale(cx)
}

/// Makes everything larger or smaller by one step. `None` goes back to the automatic size.
fn zoom(by: Option<i32>, cx: &mut App) {
    let now = scale(cx);
    state::change(cx, |settings| settings.zoom = by.map(|by| window_state::step(now, by)));
    let rem = rem_size(cx);
    if let Some(main) = shell(cx).read(cx).main {
        main.update(cx, |view, window, cx| {
            window.set_rem_size(px(rem));
            MainWindow::follow_scale(window, cx);
            // Row heights changed, and the list remembers the old ones.
            view.history.read(cx).remeasure();
            cx.notify();
        })
        .ok();
    }
}

pub fn run() {
    let dir = window_state::data_dir();
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("SpeakUp cannot use {}: {error}", dir.display());
        return;
    }
    logging::start(&dir);
    let demo = std::env::var_os("SPEAKUP_DEMO").is_some();
    // Held until the app ends. Two copies would both type.
    let Some(_only_copy) = live::only_copy(&dir) else {
        log::info!("another copy is running");
        return;
    };
    let app = gpui_platform::application()
        .with_assets(Assets)
        // The app lives in the menu bar, so closing the window does not end it.
        .with_quit_mode(QuitMode::Explicit)
        // Start as an accessory (no Dock icon). Without this GPUI shows one for a moment at start.
        .with_windowing(WindowingRequest::Headless);
    // Opening the app again from Finder or Spotlight while it runs.
    app.on_reopen(|cx| shell(cx).update(cx, |shell, cx| shell.open_main(true, cx)));
    app.run(move |cx| {
        let backend = if demo { Ok(demo::backend()) } else { live::backend(&dir) };
        match backend {
            Ok((settings, backend)) => start(settings, backend, cx),
            Err(error) => {
                log::error!("could not start: {error:#}");
                cx.quit();
            }
        }
    });
}

fn start(settings: Settings, backend: Box<dyn Backend>, cx: &mut App) {
    init(settings, backend, cx);
    let shell = cx.new(|_| Shell { main: None, opening: false, pill: None, status: None });
    cx.set_global(GlobalShell(shell.clone()));
    shell.update(cx, Shell::start);
}

/// Theme, fonts, state, keys and menus: everything the views need. The screenshot tool calls it too.
pub fn init(settings: Settings, backend: Box<dyn Backend>, cx: &mut App) {
    let theme = Theme::for_look(settings.look).unwrap_or_else(|| Theme::for_appearance(cx.window_appearance()));
    cx.set_global(theme);
    State::install(settings, backend, cx);
    text_input::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-1", GoModels, None),
        KeyBinding::new("cmd-2", GoHistory, None),
        KeyBinding::new("cmd-3", GoSettings, None),
        KeyBinding::new("cmd-,", GoSettings, None),
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrev, None),
        // "cmd-=" is the key with the plus on it; the second one is for layouts with a real plus key.
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &ZoomIn, cx| zoom(Some(1), cx));
    cx.on_action(|_: &ZoomOut, cx| zoom(Some(-1), cx));
    cx.on_action(|_: &ZoomReset, cx| zoom(None, cx));
    cx.on_action(|_: &ToggleRecording, cx| toggle(cx));
    cx.on_action(|_: &About, _| crate::mac::about());
    cx.on_action(|_: &ShowModelsInFinder, cx| state::act(Command::ShowModelsInFinder, cx));
    cx.on_action(|_: &OpenWindow, cx| shell(cx).update(cx, |shell, cx| shell.open_main(true, cx)));
    cx.set_menus([
        Menu::new("SpeakUp").items([
            MenuItem::action("About SpeakUp", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", GoSettings),
            MenuItem::separator(),
            MenuItem::action("Hide SpeakUp", Hide),
            MenuItem::action("Quit SpeakUp", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Show Models in Finder", ShowModelsInFinder),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            // Tied to the system's own actions, so they also work in open and save panels.
            MenuItem::os_action("Undo", text_input::Undo, gpui::OsAction::Undo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", text_input::Cut, gpui::OsAction::Cut),
            MenuItem::os_action("Copy", text_input::Copy, gpui::OsAction::Copy),
            MenuItem::os_action("Paste", text_input::Paste, gpui::OsAction::Paste),
            MenuItem::os_action("Select All", text_input::SelectAll, gpui::OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Find in History", Find),
            MenuItem::separator(),
            MenuItem::action("Actual Size", ZoomReset),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Close", CloseWindow),
        ]),
    ]);
}

/// A rehearsal that types into a test window in the background (`SPEAKUP_TARGET`): it shows nothing on
/// the user's screen and leaves their keys alone.
pub fn unseen() -> bool {
    cfg!(feature = "rehearsal") && std::env::var_os("SPEAKUP_TARGET").is_some()
}

/// Starts a dictation, or ends the one that is running.
pub fn toggle(cx: &mut App) {
    let busy = state::state(cx).read(cx).phase.is_busy();
    state::act(if busy { Command::Stop } else { Command::Start }, cx);
}

impl Shell {
    fn start(&mut self, cx: &mut Context<Self>) {
        // Clicks on the menu bar item arrive through a channel.
        let (sender, mut events) = mpsc::unbounded();
        self.status = StatusItem::new(sender);
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let done = this.update(cx, |this, cx| match event {
                    StatusEvent::Open => this.open_main(true, cx),
                    StatusEvent::ToggleRecording => toggle(cx),
                    StatusEvent::CopyLast => state::act(Command::CopyLast, cx),
                    StatusEvent::Microphone(place) => {
                        let mics = state::state(cx).read(cx).mics.clone();
                        let mic = match place.checked_sub(1).and_then(|ix| mics.get(ix)) {
                            Some(mic) => MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() },
                            None => MicChoice::SameAsMac,
                        };
                        state::change(cx, |settings| settings.mic = mic);
                    }
                    StatusEvent::Quit => cx.quit(),
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();

        // Light or dark. The colours change at once, the title bar a moment later, outside this borrow.
        let mut look = state::state(cx).read(cx).settings.look;
        crate::mac::set_look(look);
        cx.observe(&state::state(cx), move |_, state, cx| {
            let now = state.read(cx).settings.look;
            if std::mem::replace(&mut look, now) == now {
                return;
            }
            if let Some(theme) = Theme::for_look(now) {
                cx.set_global(theme);
                cx.refresh_windows();
            }
            cx.spawn(async move |_, _| crate::mac::set_look(now)).detach();
        })
        .detach();

        // The pill and the menu bar icon follow the state.
        cx.observe(&state::state(cx), |this, state, cx| {
            let state = state.read(cx);
            let phase = state.phase.clone();
            if let Some(status) = &this.status {
                status.set_recording(phase.is_busy());
                let chosen = match &state.settings.mic {
                    MicChoice::SameAsMac => 0,
                    MicChoice::Device { uid, .. } => state.mics.iter().position(|mic| &mic.uid == uid).map_or(0, |ix| ix + 1),
                };
                let names = state.mics.iter().map(|mic| mic.name.clone()).collect();
                status.set_menu(!state.history.is_empty(), names, chosen);
            }
            if let Some(pill) = &mut this.pill
                && let Err(error) = pill.follow(&phase, cx)
            {
                log::warn!("pill: {error:#}");
            }
        })
        .detach();

        // The Dock icon goes when the main window closes. The pill does not count.
        cx.on_window_closed({
            let this = cx.weak_entity();
            move |cx, closed| {
                this.update(cx, |this, cx| {
                    if this.main.is_some_and(|main| main.window_id() == closed) {
                        this.main = None;
                        cx.set_activation_policy(ActivationPolicy::Accessory);
                    }
                })
                .ok();
            }
        })
        .detach();

        if !unseen() {
            let pill = Pill::create(cx);
            cx.spawn(async move |this, cx| {
                let pill = pill.await?;
                this.update(cx, |this, _| this.pill = Some(pill))
            })
            .detach_and_log_err(cx);
        }

        // A dictation that is running when the app quits is kept.
        cx.on_app_quit(|_, cx| {
            state::act(Command::Cancel, cx);
            async {}
        })
        .detach();

        if !unseen() {
            self.open_main(true, cx);
        }
    }

    /// Shows the main window: the one that is open, or a new one.
    pub fn open_main(&mut self, focus: bool, cx: &mut Context<Self>) {
        cx.set_activation_policy(ActivationPolicy::Regular);
        if let Some(main) = self.main {
            if focus {
                main.update(cx, |_, window, _| window.activate_window()).ok();
                cx.activate(true);
            }
            return;
        }
        if std::mem::replace(&mut self.opening, true) {
            return; // Two quick clicks must not open two windows.
        }
        let opening = window::open(focus, cx);
        cx.spawn(async move |this, cx| {
            let main = opening.await;
            this.update(cx, |this, cx| {
                this.opening = false;
                this.main = Some(main?);
                if focus {
                    cx.activate(true);
                }
                anyhow::Ok(())
            })?
        })
        .detach_and_log_err(cx);
    }
}
