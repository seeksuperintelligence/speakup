//! Clicks and keys on the real page, with a backend that only writes down what it was asked.

use crate::{
    app,
    state::{self, Backend, Command, Permission, Recorder, State},
    window::{MainWindow, Section},
};
use gpui::{AnyWindowHandle, Context, TestAppContext, VisualTestContext, WindowHandle, px, size};
use speakup_core::{Connection, Mic, MicChoice, ModelState, Settings, catalog::CATALOG};
use std::{cell::RefCell, rc::Rc};

type Asked = Rc<RefCell<Vec<Command>>>;

struct Notes(Asked);

impl Backend for Notes {
    fn started(&mut self, state: &mut State, _: &mut Context<State>) {
        state.allowed = state::Allowed { microphone: Permission::Granted, accessibility: Permission::Granted };
        state.mics = [("mac", Connection::BuiltIn, true), ("usb", Connection::Usb, false)]
            .map(|(uid, connection, is_default)| Mic { uid: uid.into(), name: uid.into(), connection, is_default })
            .to_vec();
        // The one that knows many languages.
        for model in &mut state.models {
            model.state = ModelState::Ready;
        }
    }
    fn act(&mut self, command: Command, state: &mut State, _: &mut Context<State>) {
        match command {
            Command::RecordShortcut => state.recorder = Recorder::Waiting { held: String::new() },
            Command::StopRecordingShortcut => state.recorder = Recorder::Off,
            // Like the real backend: a meter for every input while watching. An empty map means stopped.
            Command::WatchMics(on) => {
                state.mic_levels = if on { state.mics.iter().map(|mic| (mic.uid.clone(), Default::default())).collect() } else { Default::default() }
            }
            _ => {}
        }
        self.0.borrow_mut().push(command);
    }
    fn changed(&mut self, _: &Settings, _: &mut State, _: &mut Context<State>) {}
}

/// The window on the Settings page, in front.
fn page(cx: &mut TestAppContext) -> (WindowHandle<MainWindow>, Asked) {
    let asked = Asked::default();
    let many = CATALOG.iter().find(|model| model.languages.len() > 1).expect("a model with many languages");
    let settings = Settings { model: Some(many.id.into()), ..Settings::default() };
    cx.update(|cx| app::init(settings, Box::new(Notes(asked.clone())), cx));
    let window = cx.open_window(size(px(780.), px(1200.)), MainWindow::new);
    window
        .update(cx, |main, window, cx| {
            window.activate_window();
            main.go(Section::Settings, window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    (window, asked)
}

fn watched(asked: &Asked) -> Vec<bool> {
    asked.borrow().iter().filter_map(|c| if let Command::WatchMics(on) = c { Some(*on) } else { None }).collect()
}

#[gpui::test]
fn microphones_are_open_only_while_the_list_is_seen(cx: &mut TestAppContext) {
    let (window, asked) = page(cx);
    assert_eq!(watched(&asked), [true], "the list is on the page");

    window.update(cx, |main, window, cx| main.go(Section::Models, window, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(watched(&asked), [true, false], "another page");

    window.update(cx, |main, window, cx| main.go(Section::Settings, window, cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(watched(&asked), [true, false, true], "back again");

    // Another choice means other inputs to open.
    cx.update(|cx| state::change(cx, |s| s.mic = MicChoice::Device { uid: "usb".into(), name: "usb".into() }));
    cx.run_until_parked();
    assert_eq!(watched(&asked), [true, false, true, true]);

    VisualTestContext::from_window(AnyWindowHandle::from(window), cx).deactivate_window();
    cx.run_until_parked();
    assert_eq!(watched(&asked).last(), Some(&false), "another app is in front");

    window.update(cx, |_, window, _| window.activate_window()).unwrap();
    cx.run_until_parked();
    assert_eq!(watched(&asked).last(), Some(&true));
    window.update(cx, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    assert_eq!(watched(&asked).last(), Some(&false), "closed");
}

#[gpui::test]
fn leaving_the_page_gives_the_keys_back(cx: &mut TestAppContext) {
    let (window, asked) = page(cx);
    cx.update(|cx| state::act(Command::RecordShortcut, cx));
    cx.run_until_parked();
    window.update(cx, |main, window, cx| main.go(Section::Models, window, cx)).unwrap();
    cx.run_until_parked();
    assert!(asked.borrow().contains(&Command::StopRecordingShortcut));
    cx.update(|cx| assert_eq!(state::state(cx).read(cx).recorder, Recorder::Off));
}

#[gpui::test]
fn the_menu_of_inputs_stops_its_meters_when_the_window_goes(cx: &mut TestAppContext) {
    let (window, asked) = page(cx);
    window.update(cx, |main, window, cx| main.go(Section::Models, window, cx)).unwrap();
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(AnyWindowHandle::from(window), cx);
    let open = |visual: &mut VisualTestContext| {
        // The microphone line of the sidebar's box.
        visual.simulate_click(gpui::point(px(60.), px(1200. - 38.)), gpui::Modifiers::none());
        visual.run_until_parked();
    };
    open(&mut visual);
    assert_eq!(watched(&asked).last(), Some(&true), "the menu is open");

    visual.deactivate_window();
    visual.run_until_parked();
    assert_eq!(watched(&asked).last(), Some(&false), "another app is in front, so the menu closed");

    window.update(cx, |_, window, _| window.activate_window()).unwrap();
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(AnyWindowHandle::from(window), cx);
    open(&mut visual);
    assert_eq!(watched(&asked).last(), Some(&true), "open again");
    window.update(cx, |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    assert_eq!(watched(&asked).last(), Some(&false), "closed with the menu open");
}

#[gpui::test]
fn the_light_can_only_be_switched_while_typing_live(cx: &mut TestAppContext) {
    let (window, _) = page(cx);
    let mut visual = VisualTestContext::from_window(AnyWindowHandle::from(window), cx);
    let glow = |visual: &mut VisualTestContext| visual.update(|_, cx| state::state(cx).read(cx).settings.glow);
    let click = |visual: &mut VisualTestContext| {
        let bounds = visual.debug_bounds("Light up new words").expect("the switch is on the page");
        visual.simulate_click(bounds.center(), gpui::Modifiers::none());
        visual.run_until_parked();
    };
    click(&mut visual);
    assert!(!glow(&mut visual));
    click(&mut visual);
    assert!(glow(&mut visual));

    visual.update(|_, cx| state::change(cx, |s| s.live = false));
    visual.run_until_parked();
    click(&mut visual);
    assert!(glow(&mut visual), "greyed out, so the click does nothing");
}

#[test]
fn old_settings_follow_the_mac_and_a_chosen_look_stays() {
    let old: speakup_core::Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.look, speakup_core::Look::Auto);
    assert!(crate::theme::Theme::for_look(old.look).is_none());
    let light: speakup_core::Settings = serde_json::from_str(r#"{"look":"Light"}"#).unwrap();
    assert!(!crate::theme::Theme::for_look(light.look).unwrap().dark);
}
