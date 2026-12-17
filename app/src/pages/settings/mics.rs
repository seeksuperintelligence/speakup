//! The Microphone row. A click opens every input in place below it, each with a small live level.

use super::{reveal, value};
use crate::{
    assets::Icon,
    pages::setting,
    state::{self, Command, Permission},
    theme::{ActiveTheme, Theme, u},
    widgets::{focus_ring, tip},
};
use gpui::{
    App, Context, Div, ElementId, IntoElement, Render, Role, ScrollHandle, SharedString, Stateful, Subscription, Task, Window, div,
    prelude::*,
};
use speakup_core::{Connection, Mic, MicChoice};
use std::{collections::HashMap, time::Duration};

/// How often the meters look. Twenty times a second reads as live and costs little.
const TICK: Duration = Duration::from_millis(50);

/// Whether the list shows how loud this input is, and so whether it may be opened just for looking.
/// Opening a Bluetooth headset lowers the sound of the music on it, and opening an iPhone takes that phone
/// over. So those two only count when they were picked by name, not when the Mac happens to use them.
pub fn shows_level(mic: &Mic, choice: &MicChoice) -> bool {
    !matches!(mic.connection, Connection::Bluetooth | Connection::Phone) || chosen(choice, mic)
}

/// Whether a list of inputs may open this one to show its level: the one in use is open anyway.
pub fn watched(mic: &Mic, choice: &MicChoice, mics: &[Mic]) -> bool {
    shows_level(mic, choice) || choice.resolve(mics).is_some_and(|used| used.uid == mic.uid)
}

pub struct MicList {
    open: bool,
    /// Just opened: the page scrolls to show it.
    reveal: bool,
    scroll: ScrollHandle,
    /// The page is drawn, so the list can be seen when it is open.
    on_screen: bool,
    /// The level of each input as last drawn.
    heard: HashMap<String, f32>,
    /// What the backend was told last.
    watching: bool,
    /// What the meters belong to. When it changes, the backend has to open other inputs.
    measured: (Vec<Mic>, MicChoice),
    ticking: Option<Task<()>>,
    _subs: [Subscription; 3],
}

/// Lives as long as the list is drawn, so its end says that the page changed.
struct Drawn {
    _gone: Subscription,
}

impl MicList {
    pub fn new(scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            open: false,
            reveal: false,
            scroll,
            on_screen: false,
            heard: HashMap::new(),
            watching: false,
            measured: Default::default(),
            ticking: None,
            _subs: [
                cx.observe_in(&state::state(cx), window, |this, _, window, cx| {
                    this.follow(window.is_window_active(), cx);
                    cx.notify();
                }),
                cx.observe_window_activation(window, |this, window, cx| this.follow(window.is_window_active(), cx)),
                // The window was closed.
                cx.on_release(|this, cx| {
                    if this.watching {
                        state::act(Command::WatchMics(false), cx);
                    }
                }),
            ],
        }
    }

    pub(super) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = !self.open;
        self.reveal = self.open;
        self.follow(window.is_window_active(), cx);
        cx.notify();
    }

    /// Opens the microphones while somebody looks at the list, and only then.
    fn follow(&mut self, active: bool, cx: &mut Context<Self>) {
        let state = state::state(cx);
        let state = state.read(cx);
        // Watching would make macOS ask for the microphone, and nobody pressed a button for that.
        let wanted = self.open
            && self.on_screen
            && active
            && state.allowed.microphone == Permission::Granted
            && !state.mics.is_empty();
        let changed = self.measured.0 != state.mics || self.measured.1 != state.settings.mic;
        // The footer's list of inputs shares the meters, and closing it stopped them.
        let stopped = self.watching && state.mic_levels.is_empty();
        if wanted == self.watching && !(wanted && (changed || stopped)) {
            return;
        }
        self.measured = (state.mics.clone(), state.settings.mic.clone());
        self.watching = wanted;
        self.ticking = wanted.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this.update(cx, |this, cx| this.listen(cx)).is_err() {
                        break;
                    }
                }
            })
        });
        if !wanted {
            self.heard.clear();
        }
        // Later, because this may run while `State` is telling everybody that it changed.
        cx.defer(move |cx| state::act(Command::WatchMics(wanted), cx));
    }

    /// Redraws only when a meter moved by a step that can be seen.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let mut moved = false;
        for (uid, level) in &state::state(cx).read(cx).mic_levels {
            let level = step(level.get());
            moved |= self.heard.insert(uid.clone(), level) != Some(level);
        }
        if moved {
            cx.notify();
        }
    }

    fn line(&self, id: impl Into<ElementId>, on: bool, name: SharedString, choice: MicChoice, cx: &App) -> Stateful<Div> {
        let theme = *cx.theme();
        div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(on)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(u(10.))
            .h(u(34.))
            // The radio stands 2 in from the column's edge, the background of a line reaches past it.
            .mx(u(-8.))
            .pl(u(10.))
            .pr(u(8.))
            .rounded(u(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.fill_2))
            .active(move |style| style.bg(theme.fill))
            .focus_visible(focus_ring(&theme))
            .child(radio(on, &theme))
            .child(div().min_w_0().truncate().text_color(theme.text).child(name))
            .on_click(move |_, _, cx| state::change(cx, |s| s.mic = choice.clone()))
    }
}

/// Rounded to what can be seen. The hiss of an empty room then counts as silence, and silence costs no
/// drawing at all.
fn step(level: f32) -> f32 {
    const STEPS: f32 = 28.;
    let level = (level.clamp(0., 1.) * STEPS).round() / STEPS;
    // Turned around so that "not a number" is silence too.
    if level > 0.05 { level } else { 0. }
}

fn radio(on: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(16.))
        .rounded_full()
        .map(|el| match on {
            true => el.bg(theme.accent_fill).child(div().size(u(6.)).rounded_full().bg(theme.on_accent)),
            false => el.border_1().border_color(theme.text_3),
        })
}

/// A short bar that fills with the sound: blue for the input in use, grey for the others.
fn meter(level: f32, used: bool, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w(u(28.))
        .h(u(4.))
        .rounded_full()
        .bg(theme.fill_hover)
        .when(level > 0., |el| {
            el.child(div().h_full().rounded_full().bg(if used { theme.accent } else { theme.text_3 }).w(u(28. * level)))
        })
}

/// The same device, even when macOS gave it another name since it was chosen.
fn chosen(choice: &MicChoice, mic: &Mic) -> bool {
    matches!(choice, MicChoice::Device { uid, .. } if *uid == mic.uid)
}

impl Render for MicList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let reveal = std::mem::take(&mut self.reveal).then(|| reveal(self.scroll.clone()));
        window.use_keyed_state("drawn", cx, {
            let list = this.downgrade();
            move |window, cx| {
                let (active, now) = (window.is_window_active(), list.clone());
                cx.defer(move |cx| {
                    now.update(cx, |list, cx| {
                        list.on_screen = true;
                        list.follow(active, cx);
                    })
                    .ok();
                });
                Drawn {
                    _gone: cx.on_release(move |_, cx| {
                        list.update(cx, |list, cx| {
                            list.on_screen = false;
                            list.follow(false, cx);
                        })
                        .ok();
                    }),
                }
            }
        });
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let (mics, choice) = (&state.mics, &state.settings.mic);
        let in_use = choice.resolve(mics);
        let granted = state.allowed.microphone == Permission::Granted;
        let quiet = |text: SharedString| div().flex_none().text_color(theme.text_3).child(text);
        let default = mics.iter().find(|mic| mic.is_default);
        let name: SharedString = match choice {
            MicChoice::SameAsMac => default.map_or("Same as the Mac".into(), |mic| mic.name.clone().into()),
            MicChoice::Device { name, .. } => name.clone().into(),
        };
        let name = if mics.is_empty() { "None".into() } else { name };
        let row = setting(
            "Microphone",
            div()
                .id("microphone")
                .role(Role::Button)
                .aria_label(SharedString::from(format!("Microphone, {name}")))
                .aria_expanded(self.open)
                .tab_index(0)
                .flex()
                .min_w_0()
                .rounded(u(6.))
                .cursor_pointer()
                .focus_visible(focus_ring(&theme))
                .child(value(name, Icon::ChevronDown, cx))
                .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx))),
        );
        if !self.open {
            return div().child(row);
        }

        let level = |mic: &Mic| {
            let used = in_use.is_some_and(|m| m.uid == mic.uid);
            // The one in use is open anyway, whatever kind it is.
            let shown = granted && (used || shows_level(mic, choice));
            shown.then(|| meter(self.heard.get(&mic.uid).copied().unwrap_or(0.), used, &theme))
        };
        let same = self
            .line("same", *choice == MicChoice::SameAsMac, "Same as the Mac".into(), MicChoice::SameAsMac, cx)
            .children(default.map(|mic| quiet(mic.name.clone().into()).flex_shrink_1().min_w_0().truncate()))
            .child(div().flex_1())
            .children(default.and_then(level));

        // The chosen one is away. It stays chosen, and comes back by itself.
        let away = match choice {
            MicChoice::Device { name, .. } if choice.is_away(mics) => {
                Some(self.line("away", true, name.clone().into(), choice.clone(), cx).child(quiet("Not connected".into())))
            }
            _ => None,
        };

        let lines = mics.iter().enumerate().map(|(ix, mic)| {
            let device = MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() };
            self.line(("mic", ix), chosen(choice, mic), mic.name.clone().into(), device, cx)
                .child(quiet(mic.connection.label().into()))
                .child(div().flex_1())
                .children(level(mic))
                .when(granted && !shows_level(mic, choice) && !in_use.is_some_and(|m| m.uid == mic.uid), |el| el.tooltip(tip("Choose it to see the level", None)))
        });

        div().child(row).child(
            div()
                .id("microphones")
                .relative()
                .children(reveal)
                .role(Role::RadioGroup)
                .aria_label("Microphone")
                .flex()
                .flex_col()
                .pb(u(7.))
                .text_size(u(14.))
                .when(mics.is_empty(), |el| el.child(quiet("No microphone found".into()).h(u(34.)).flex().items_center()))
                .when(!mics.is_empty(), |el| el.child(same))
                .children(away)
                .children(lines),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_headset_is_only_opened_when_it_is_chosen() {
        let mic = |uid: &str, connection| Mic { uid: uid.into(), name: uid.into(), connection, is_default: false };
        let (pods, mac) = (mic("pods", Connection::Bluetooth), mic("mac", Connection::BuiltIn));
        let picked = |mic: &Mic| MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() };
        assert!(!shows_level(&pods, &picked(&mac)));
        assert!(!shows_level(&pods, &MicChoice::SameAsMac));
        assert!(shows_level(&pods, &picked(&pods)));
        assert!(shows_level(&mac, &picked(&pods)));
        assert!(!shows_level(&mic("phone", Connection::Phone), &MicChoice::SameAsMac));
    }

    #[test]
    fn the_hiss_of_a_room_is_silence() {
        assert_eq!(step(0.02), 0.);
        assert_eq!(step(f32::NAN), 0.);
        assert_eq!(step(0.5), 0.5);
        assert_eq!(step(7.), 1.);
    }
}
