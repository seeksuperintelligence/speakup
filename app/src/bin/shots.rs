//! Draws every screen into PNG files with the real Metal renderer and real text, but without any
//! window. It needs no Xcode, does not touch the screen or the focus, and gives the same picture each time.
//!
//!   cargo run --target-dir target/shots --features shots --bin shots -- <folder> [name filter] [scale]
//!
//! The scale is the display's: 2 (the default) draws like a Retina screen, 1 like a plain one.

use gpui::{
    AnyWindowHandle, AppContext, Context, Entity, HeadlessAppContext, IntoElement, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, Render, Size, Window, WindowHandle, div, prelude::*, px, rgb, size,
};
use speakup::{
    app,
    assets::Assets,
    demo,
    pill::{self, PillView},
    state::{self, Outcome, Phase, Problem, State},
    theme::Theme,
    window::{MainWindow, Section},
    window_state::DEFAULT_SIZE,
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "shots/frame.rs"]
mod frame;
#[path = "shots/models.rs"]
mod models;

struct Studio {
    cx: HeadlessAppContext,
    folder: PathBuf,
    filter: String,
    scale: f32,
}

#[allow(dead_code)]
impl Studio {
    fn new(folder: PathBuf, filter: String, scale: f32) -> Self {
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(gpui_platform_apple::AppleTextSystem::new()),
            Arc::new(Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            let (settings, backend) = demo::backend();
            app::init(settings, backend, cx);
        });
        Self { cx, folder, filter, scale }
    }

    /// Believable content again, then whatever the picture needs on top.
    fn set(&mut self, f: impl FnOnce(&mut State)) {
        self.cx.update(|cx| {
            state::state(cx).update(cx, |state, cx| {
                state.settings = demo::backend().0;
                state.phase = Phase::Idle;
                state.seed();
                f(state);
                cx.notify();
            })
        });
        self.settle();
    }

    fn window(&mut self, theme: Theme, (width, height): (f32, f32)) -> WindowHandle<MainWindow> {
        let bounds: Size<Pixels> = size(px(width), px(height));
        let window = self
            .cx
            .open_window(bounds, |window, cx| cx.new(|cx| MainWindow::new(window, cx)))
            .expect("could not open a headless window");
        self.cx.simulate_window_scale_factor_change(window.into(), self.scale);
        self.settle();
        // After opening: GPUI reports the appearance once for every new window, and that sets the theme.
        self.cx.update(|cx| {
            cx.set_global(theme);
            cx.refresh_windows();
        });
        self.settle();
        window
    }

    fn go(&mut self, window: WindowHandle<MainWindow>, section: Section) {
        window.update(&mut self.cx, |view, window, cx| view.go(section, window, cx)).expect("window is gone");
        self.settle();
    }

    /// Lets animations finish: the clock is a fake one that we move by hand.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.cx.advance_clock(Duration::from_millis(16));
            self.cx.run_until_parked();
        }
    }

    fn event(&mut self, window: AnyWindowHandle, event: PlatformInput) {
        self.cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx)).expect("window is gone");
        self.cx.run_until_parked();
    }

    fn pointer(&mut self, window: AnyWindowHandle, position: Point<Pixels>) {
        let event = MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() };
        self.event(window, PlatformInput::MouseMove(event));
    }

    fn click(&mut self, window: AnyWindowHandle, position: Point<Pixels>) {
        self.pointer(window, position);
        let (button, modifiers, click_count) = (MouseButton::Left, Modifiers::default(), 1);
        self.event(window, PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }));
        self.event(window, PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }));
        self.settle();
    }

    fn keys(&mut self, window: AnyWindowHandle, keys: &[&'static str]) {
        for key in keys {
            let keystroke = Keystroke::parse(key).expect("not a key");
            self.cx.update_window(window, |_, window, cx| window.dispatch_keystroke(keystroke, cx)).ok();
            self.cx.run_until_parked();
        }
        self.settle();
    }

    fn shot(&mut self, window: AnyWindowHandle, name: &str) {
        if !name.contains(&self.filter) {
            return;
        }
        // Draw once more, so that state changed since the last frame is in the picture.
        self.cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx)).ok();
        let image = self.cx.capture_screenshot(window).expect("no picture");
        let path = self.folder.join(format!("{name}.png"));
        image.save(&path).expect("could not write the picture");
        println!("{} {}x{}", path.display(), image.width(), image.height());
    }

    /// Every pill is drawn twice: over a white page and over a dark window.
    fn pill(&mut self, phase: Phase, settled: &str, guess: &str, name: &str) {
        self.pill_on(0xffffff, phase.clone(), settled, guess, &format!("{name}-on-white"));
        self.pill_on(0x1f1f1f, phase, settled, guess, &format!("{name}-on-dark"));
    }

    fn pill_on(&mut self, page: u32, phase: Phase, settled: &str, guess: &str, name: &str) {
        if !name.contains(&self.filter) {
            return;
        }
        let window = self
            .cx
            .open_window(size(px(pill::WINDOW.0), px(pill::WINDOW.1)), |_, cx| {
                let pill = cx.new(PillView::new);
                cx.new(|_| OnPage { pill, page })
            })
            .expect("could not open a headless window");
        self.cx.simulate_window_scale_factor_change(window.into(), self.scale);
        let (settled, guess) = (settled.to_string(), guess.to_string());
        self.set(|state| {
            state.phase = phase;
            state.settled = settled.into();
            state.guess = guess.into();
        });
        for frame in 0..60 {
            // The waveform follows the real clock.
            self.cx.update(|cx| state::state(cx).read(cx).level.set(demo::speech_like(frame as f32 * 0.016)));
            std::thread::sleep(Duration::from_millis(8));
            self.cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).ok();
        }
        self.shot(window.into(), name);
    }
}

/// The pill's own window is clear, so something has to be behind it.
struct OnPage {
    pill: Entity<PillView>,
    page: u32,
}

impl Render for OnPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(self.page)).child(self.pill.clone())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().unwrap_or_else(|| "shots".into()));
    let filter = args.next().unwrap_or_default();
    let scale = args.next().and_then(|scale| scale.parse().ok()).unwrap_or(2.);
    std::fs::create_dir_all(&folder).expect("could not make the folder");
    let mut studio = Studio::new(folder, filter, scale);
    frame::draw(&mut studio);
    frame::gallery(&mut studio);
    models::draw(&mut studio);

    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let window = studio.window(theme, DEFAULT_SIZE);
        studio.set(|_| {});
        for (section, name) in [(Section::Models, "models"), (Section::History, "history"), (Section::Settings, "settings")] {
            studio.go(window, section);
            studio.shot(window.into(), &format!("{look}-{name}"));
        }
    }

    history(&mut studio);
    settings(&mut studio);
    pills(&mut studio);
}

/// The pill in every phase.
fn pills(studio: &mut Studio) {
    let since = Instant::now();
    let long = "So the first thing I want to say is that the new release is ready, and everybody on the team can try it ";
    studio.pill(Phase::Opening, "", "", "pill-opening");
    // The words land at the cursor: the pill shows only the sound and the time.
    studio.set(|state| state.typing_live = true);
    studio.pill(Phase::Listening { since }, "Hello, what are you doing? Are you ", "fine", "pill-listening");
    studio.pill(Phase::Finishing, "Hello, what are you doing? Are you fine?", "", "pill-finishing");
    // They cannot be typed live, so the pill shows them.
    studio.set(|state| state.typing_live = false);
    studio.pill(Phase::Listening { since }, "Hello, what are you doing? Are you ", "fine", "pill-words");
    studio.pill(Phase::Listening { since }, long, "today", "pill-words-long");
    // Typed and cancelled leave without a word, so these two are empty.
    for (outcome, name) in [
        (Outcome::Typed { words: 8, app: Some("Messages".into()) }, "pill-typed"),
        (Outcome::Cancelled, "pill-cancelled"),
        (Outcome::Copied { words: 8 }, "pill-copied"),
        (Outcome::Nothing, "pill-nothing"),
    ] {
        studio.pill(Phase::Done(outcome), "", "", name);
    }
    for (problem, name) in [
        (Problem::NoModel, "pill-no-model"),
        (Problem::NoMicrophone, "pill-no-microphone"),
        (Problem::MicrophoneNotAllowed, "pill-microphone-denied"),
        (Problem::AccessibilityNotAllowed, "pill-typing-denied"),
        (Problem::Password, "pill-password"),
        (Problem::Other("The speech model could not be loaded. Choose another one under Models, or download it again.".into()), "pill-other"),
    ] {
        studio.pill(Phase::Problem(problem), "", "", name);
    }
}

/// The Settings page in every state.
fn settings(studio: &mut Studio) {
    use speakup_core::{Cleanup, MicChoice, Replacement, catalog::CATALOG};
    if !studio.filter.is_empty() && !studio.filter.contains("settings") {
        return;
    }
    let device = |uid: &str, name: &str| MicChoice::Device { uid: uid.into(), name: name.into() };
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        // High enough to see the whole page at once.
        let window = studio.window(theme, (DEFAULT_SIZE.0, 1150.));
        let any: AnyWindowHandle = window.into();
        studio.go(window, Section::Settings);
        // The meters only run in the window that is in front.
        studio.cx.update_window(any, |_, window, _| window.activate_window()).ok();
        studio.set(|state| {
            state.settings.words = ["Ghostty", "GPUI", "Siddharth"].map(String::from).to_vec();
            state.settings.replacements = vec![Replacement { said: "my email".into(), write: "me@example.com".into() }];
            state.settings.mic = device("EarPods", "EarPods Microphone");
            state.settings.cleanup = Cleanup::Full;
        });
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            studio.cx.advance_clock(Duration::from_millis(50));
            studio.cx.run_until_parked();
        }
        studio.shot(any, &format!("{look}-settings-full"));
        studio.set(|state| {
            state.settings.model = Some(CATALOG[1].id.into());
            state.models[1].state = speakup_core::ModelState::Ready;
            state.settings.language = Some("de".into());
            state.settings.mic = device("gone", "Blue Yeti");
            state.allowed.accessibility = state::Permission::Denied;
            state.allowed.microphone = state::Permission::Unasked;
        });
        studio.shot(any, &format!("{look}-settings-missing"));
        studio.click(any, gpui::point(px(410.), px(407.)));
        studio.keys(any, &["f", "down"]);
        studio.shot(any, &format!("{look}-settings-language"));
        studio.keys(any, &["escape"]);
        studio.set(|state| {
            state.recorder = state::Recorder::Waiting { held: String::new() };
            state.mics.clear();
        });
        studio.shot(any, &format!("{look}-settings-recording"));
        studio.set(|state| state.recorder = state::Recorder::Refused { tried: "⌘Space".into(), why: "macOS uses this one. Pick another" });
        studio.shot(any, &format!("{look}-settings-refused"));
        studio.set(|state| state.recorder = state::Recorder::Off);
    }
}

/// Every state of the History page. Positions are for the default window size.
fn history(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("history") {
        return;
    }
    let at = |x: f32, y: f32| gpui::point(px(x), px(y));
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        studio.set(|_| {});
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        let name = |state: &str| format!("history-{look}-{state}");
        studio.go(window, Section::History);

        studio.pointer(any, at(500., 110.));
        studio.settle();
        studio.shot(any, &name("pointer"));
        studio.click(any, at(380., 138.));
        studio.shot(any, &name("copied"));
        studio.click(any, at(490., 138.));
        studio.shot(any, &name("heard"));
        studio.click(any, at(490., 138.));
        studio.pointer(any, at(60., 400.));

        studio.keys(any, &["down", "down", "down"]);
        studio.shot(any, &name("keys"));
        studio.keys(any, &["backspace"]);
        studio.shot(any, &name("deleted"));
        studio.keys(any, &["cmd-z"]);
        studio.shot(any, &name("undone"));

        studio.keys(any, &["cmd-f", "t", "h", "e", "space", "n", "o"]);
        studio.shot(any, &name("search"));
        studio.keys(any, &["x", "y"]);
        studio.shot(any, &name("nothing-found"));
        studio.keys(any, &["escape", "escape"]);

        studio.set(|state| {
            let entries = state.history.clone();
            state.history = (0..38).map(|ix| speakup_core::Entry { id: 100 - ix as u64, at: entries[0].at - ix * 9000, ..entries[ix as usize % entries.len()].clone() }).collect();
        });
        studio.click(any, at(390., 552.));
        studio.shot(any, &name("fewer"));
        studio.click(any, at(390., 552.));
        studio.shot(any, &name("fewer-done"));
        studio.click(any, at(740., 552.));
        studio.shot(any, &name("delete-all"));
        studio.click(any, at(390., 552.));
        studio.shot(any, &name("empty"));
    }
    many(studio);
    for (size, zoom, name) in [((640., 480.), 1., "history-small"), ((720., 560.), 1.6, "history-zoomed"), ((1300., 800.), 1., "history-wide")] {
        studio.set(|state| state.settings.zoom = Some(zoom));
        let window = studio.window(Theme::dark(), size);
        studio.go(window, Section::History);
        studio.shot(window.into(), name);
    }
}

/// Five thousand entries: how long one frame takes while moving, searching and scrolling.
fn many(studio: &mut Studio) {
    studio.set(|state| {
        let some = state.history.clone();
        state.history = (0..5000)
            .map(|ix| {
                let entry = &some[ix % some.len()];
                speakup_core::Entry { id: 9000 - ix as u64, at: entry.at - ix as i64 * 2500, text: format!("{} Number {ix}.", entry.text), ..entry.clone() }
            })
            .collect();
    });
    let started = Instant::now();
    let window = studio.window(Theme::dark(), DEFAULT_SIZE);
    let any: AnyWindowHandle = window.into();
    studio.go(window, Section::History);
    println!("5000 entries: opened in {:?}", started.elapsed());
    let time = |studio: &mut Studio, what: &str, key: &'static str| {
        let mut times: Vec<Duration> = (0..20)
            .map(|_| {
                let started = Instant::now();
                let key = Keystroke::parse(key).expect("not a key");
                studio.cx.update_window(any, |_, window, cx| {
                    window.dispatch_keystroke(key, cx);
                    window.draw(cx).clear(cx);
                }).ok();
                studio.cx.run_until_parked();
                started.elapsed()
            })
            .collect();
        times.sort();
        println!("5000 entries: {what} {:?}, slowest {:?}", times[10], times[19]);
    };
    time(studio, "arrow", "down");
    time(studio, "page", "pagedown");
    time(studio, "delete", "backspace");
    studio.shot(any, "history-many-scrolled");
    time(studio, "end and back", "end");
    studio.shot(any, "history-many-end");
    studio.keys(any, &["cmd-f"]);
    time(studio, "search", "e");
    studio.keys(any, &["cmd-a", "m", "u", "t", "e", "x", "space", "4", "9", "9", "4"]);
    studio.shot(any, "history-many-search");
}
