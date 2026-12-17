//! Every input the Mac has, right on the page, with a live picture of what each one hears.

use super::LINE;
use crate::{
    state::{self, Command, Permission},
    theme::{ActiveTheme, Theme, u},
    widgets::{Button, focus_ring, tip},
};
use gpui::{
    App, Bounds, Context, Div, Entity, Hsla, IntoElement, Pixels, Render, Role, SharedString, Stateful, Subscription, Task,
    Window, canvas, div, fill, point, prelude::*, px, size,
};
use speakup_core::{Connection, Mic, MicChoice};
use std::{collections::HashMap, time::Duration};

/// How often the meters look. Twenty times a second reads as live and costs little.
const TICK: Duration = Duration::from_millis(50);
const BARS: usize = 18;

/// Whether the list shows how loud this input is, and so whether it may be opened just for looking.
/// Opening a Bluetooth headset lowers the sound of the music on it, and opening an iPhone takes that phone
/// over. So those two only count when they were picked by name, not when the Mac happens to use them.
pub fn shows_level(mic: &Mic, choice: &MicChoice) -> bool {
    !matches!(mic.connection, Connection::Bluetooth | Connection::Phone) || chosen(choice, mic)
}

pub struct MicList {
    /// The last few loudness values of each input, oldest first.
    heard: HashMap<String, [f32; BARS]>,
    on_screen: bool,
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
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            heard: HashMap::new(),
            on_screen: false,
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

    /// Opens the microphones while somebody looks at the list, and only then.
    fn follow(&mut self, active: bool, cx: &mut Context<Self>) {
        let state = state::state(cx);
        let state = state.read(cx);
        // Watching would make macOS ask for the microphone, and nobody pressed a button for that.
        let wanted = self.on_screen && active && state.allowed.microphone == Permission::Granted && !state.mics.is_empty();
        let changed = self.measured.0 != state.mics || self.measured.1 != state.settings.mic;
        if wanted == self.watching && !(wanted && changed) {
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

    /// Moves every meter on by one bar. Silence after silence draws nothing new.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let mut moved = false;
        for (uid, level) in &state::state(cx).read(cx).mic_levels {
            let bars = self.heard.entry(uid.clone()).or_insert([0.; BARS]);
            let before = *bars;
            bars.rotate_left(1);
            bars[BARS - 1] = step(level.get());
            moved |= before != *bars;
        }
        if moved {
            cx.notify();
        }
    }

    fn line(&self, id: impl Into<gpui::ElementId>, on: bool, name: SharedString, choice: MicChoice, cx: &App) -> Stateful<Div> {
        let theme = *cx.theme();
        div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(name)
            .aria_selected(on)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(u(10.))
            .min_h(u(34.))
            .px(u(10.))
            .rounded(u(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.fill_2))
            .active(move |style| style.bg(theme.fill))
            .focus_visible(focus_ring(&theme))
            .child(radio(on, &theme))
            .on_click(move |_, _, cx| state::change(cx, |s| s.mic = choice.clone()))
    }
}

/// Rounded to what can be seen, half a pixel of a bar. The hiss of an empty room then counts as silence,
/// and silence costs no drawing at all.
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
            false => el.border_1().border_color(theme.rest),
        })
}

/// The last second as a small waveform: dots in silence, bars when the input hears something.
fn meter(bars: [f32; BARS], loud: Hsla, quiet: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let unit = bounds.size.width / (BARS as f32 * 4. - 2.);
            for (ix, level) in bars.iter().enumerate() {
                let height = unit * (2. + 14. * level);
                let origin = point(bounds.left() + unit * (ix as f32 * 4.), bounds.center().y - height / 2.);
                let color = if *level > 0. { loud } else { quiet };
                window.paint_quad(fill(Bounds::new(origin, size(unit * 2., height)), color).corner_radii(unit));
            }
        },
    )
    .flex_none()
    .w(u(70.))
    .h(u(16.))
}

impl Render for MicList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        window.use_keyed_state("drawn", cx, {
            let list = this.downgrade();
            |_, cx| Drawn {
                _gone: cx.on_release(move |_, cx| {
                    list.update(cx, |list, cx| {
                        list.on_screen = false;
                        list.follow(false, cx);
                    })
                    .ok();
                }),
            }
        });
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let (mics, choice) = (&state.mics, &state.settings.mic);
        let in_use = choice.resolve(mics);
        let granted = state.allowed.microphone == Permission::Granted;
        let quiet = |text: SharedString| div().text_color(theme.text_3).child(text);

        let default = mics.iter().find(|mic| mic.is_default).map(|mic| mic.name.clone());
        let same = self
            .line("same", *choice == MicChoice::SameAsMac, "Same as the Mac".into(), MicChoice::SameAsMac, cx)
            .child(div().flex_none().child("Same as the Mac"))
            .children(default.map(|name| quiet(name.into()).min_w_0().truncate()));

        // The chosen one is away. It stays chosen, and comes back by itself.
        let away = match choice {
            MicChoice::Device { name, .. } if choice.is_away(mics) => Some(
                self.line("away", true, name.clone().into(), choice.clone(), cx).py(u(7.)).items_start().child(
                    // Two pixels up, so that the mark sits in the middle of the first line.
                    div().mt(u(-2.)).min_w_0().child(quiet(name.clone().into()).truncate()).child(quiet(
                        match in_use {
                            Some(mic) => format!("Not connected, using {}", mic.name),
                            None => "Not connected".into(),
                        }
                        .into(),
                    )),
                ),
            ),
            _ => None,
        };

        let lines = mics.iter().enumerate().map(|(ix, mic)| {
            let device = MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() };
            let used = in_use.is_some_and(|m| m.uid == mic.uid);
            let shown = shows_level(mic, choice);
            let bars = self.heard.get(&mic.uid).copied().unwrap_or([0.; BARS]);
            self.line(("mic", ix), chosen(choice, mic), mic.name.clone().into(), device, cx)
                .child(div().min_w_0().truncate().child(mic.name.clone()))
                .child(quiet(mic.connection.label().into()).flex_none())
                .child(div().flex_1())
                .when(granted && shown, |el| {
                    el.child(meter(bars, if used { theme.accent } else { theme.text_2 }, theme.rest))
                })
                .when(granted && !shown, |el| el.tooltip(tip("Choose it to see the level", None)))
        });

        let bluetooth = mics.iter().any(|mic| mic.connection == Connection::Bluetooth);
        div()
            .relative()
            .flex()
            .flex_col()
            .pt(u((LINE - 34.) / 2.))
            .child(watcher(this))
            .child(
                div()
                    .id("microphones")
                    .role(Role::RadioGroup)
                    .aria_label("Microphone")
                    // The radio marks stand on the axis, the background of a line reaches past it.
                    .mx(u(-10.))
                    .flex()
                    .flex_col()
                    .when(!mics.is_empty(), |el| el.child(same))
                    .children(away)
                    .children(lines),
            )
            .when(mics.is_empty(), |el| {
                el.child(div().pt(u(7.)).child("No microphone found")).child(
                    quiet("Plug one in, or connect your headphones. It shows up here by itself.".into()).pb(u(8.)),
                )
            })
            .when(!mics.is_empty() && !granted, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .min_h(u(LINE))
                        .child(quiet("Allow the microphone to see which one hears you".into()))
                        .child(
                            Button::new("allow-mic-here")
                                .label("Allow")
                                .on_click(|_, _, cx| state::act(Command::AllowMicrophone, cx)),
                        ),
                )
            })
            .when(bluetooth, |el| {
                el.child(quiet("A Bluetooth microphone makes music on it sound worse.".into()).py(u(6.)))
            })
    }
}

/// The same device, even when macOS gave it another name since it was chosen.
fn chosen(choice: &MicChoice, mic: &Mic) -> bool {
    matches!(choice, MicChoice::Device { uid, .. } if *uid == mic.uid)
}

/// Notices when the list is scrolled into view or out of it.
fn watcher(list: Entity<MicList>) -> impl IntoElement {
    canvas(
        move |bounds: Bounds<Pixels>, window, cx| {
            let seen = window.content_mask().bounds.intersect(&bounds).size.height > px(8.);
            if list.read(cx).on_screen != seen {
                window.defer(cx, move |window, cx| {
                    list.update(cx, |list, cx| {
                        list.on_screen = seen;
                        list.follow(window.is_window_active(), cx);
                    })
                });
            }
        },
        |_, _, _, _| (),
    )
    .absolute()
    .size_full()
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
