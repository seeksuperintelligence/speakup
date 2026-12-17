//! The Microphone group: every input as a row, with a live level at its right while the page is seen.

use crate::{
    pages::{group, setting},
    state::{self, Command, Permission},
    theme::{ActiveTheme, BOX_RADIUS, ROW, Theme, u},
    widgets::{focus_ring, tip},
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, IntoElement, Render, Role, SharedString, Stateful, Subscription, Task, Window, div,
    prelude::*, relative,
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
    /// The page is drawn, so the list can be seen.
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
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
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

    /// Opens the microphones while somebody looks at the list, and only then.
    fn follow(&mut self, active: bool, cx: &mut Context<Self>) {
        let state = state::state(cx);
        let state = state.read(cx);
        // Watching would make macOS ask for the microphone, and nobody pressed a button for that.
        let wanted = self.on_screen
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

    /// One input: radio, name and kind, 48 high like every row of a box. The first and last row round
    /// their hover to the box's corners.
    fn line(&self, id: impl Into<ElementId>, on: bool, name: SharedString, choice: MicChoice, (first, last): (bool, bool), cx: &App) -> Stateful<Div> {
        let theme = *cx.theme();
        let corner = u(BOX_RADIUS - 1.);
        div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(on)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(u(12.))
            .h(u(ROW))
            .pl(u(16.))
            .pr(u(14.))
            .when(first, |el| el.rounded_t(corner))
            .when(last, |el| el.rounded_b(corner))
            .cursor_pointer()
            .hover(move |style| style.bg(theme.fill_2.opacity(0.6)))
            .active(move |style| style.bg(theme.fill_2))
            .focus_visible(focus_ring(&theme))
            .child(radio(on, &theme))
            .child(div().flex_shrink_0().max_w(relative(0.6)).truncate().text_color(theme.text).child(name))
            .on_click(move |_, _, cx| state::change(cx, |s| s.mic = choice.clone()))
    }
}

/// Rounded to what can be seen. The hiss of an empty room then counts as silence, and silence costs no
/// drawing at all.
fn step(level: f32) -> f32 {
    const STEPS: f32 = DOTS as f32;
    let level = (level.clamp(0., 1.) * STEPS).round() / STEPS;
    // Turned around so that "not a number" is silence too.
    if level > 0.05 { level } else { 0. }
}

/// 18 round: a 1.5 ring at rest, blue with a white middle when chosen.
fn radio(on: bool, theme: &Theme) -> Div {
    let mut el = div().flex().flex_none().items_center().justify_center().size(u(18.)).rounded_full();
    if on {
        return el.bg(theme.accent_fill).child(div().size(u(7.)).rounded_full().bg(theme.on_accent));
    }
    // In rems, so that the ring grows with the zoom like everything else.
    let ring = Some(gpui::AbsoluteLength::from(u(1.5)));
    el.style().border_widths = gpui::EdgesRefinement { top: ring, right: ring, bottom: ring, left: ring };
    el.border_color(theme.track.opacity(1.6))
}

/// How many dots a level has.
const DOTS: usize = 14;

/// A row of small dots that light up blue from the left with the sound, and grow a little, unevenly,
/// like a waveform.
fn meter(level: f32, theme: &Theme) -> Div {
    let lit = (level * DOTS as f32).round() as usize;
    div().flex().flex_none().items_center().gap(u(3.)).h(u(16.)).children((0..DOTS).map(|ix| {
        let on = ix < lit;
        div()
            .w(u(3.))
            .h(u(if on { 6. + (ix * 5 % 9) as f32 } else { 3. }))
            .rounded(u(2.))
            .bg(if on { theme.accent } else { theme.track })
    }))
}

/// The same device, even when macOS gave it another name since it was chosen.
fn chosen(choice: &MicChoice, mic: &Mic) -> bool {
    matches!(choice, MicChoice::Device { uid, .. } if *uid == mic.uid)
}

impl Render for MicList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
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
        let quiet = |text: SharedString| {
            div().flex_shrink_1().min_w_0().truncate().text_size(u(13.)).text_color(theme.text_quiet).child(text)
        };
        let default = mics.iter().find(|mic| mic.is_default);
        let level = |mic: &Mic| {
            let used = in_use.is_some_and(|m| m.uid == mic.uid);
            // The one in use is open anyway, whatever kind it is.
            let shown = granted && (used || shows_level(mic, choice));
            shown.then(|| meter(self.heard.get(&mic.uid).copied().unwrap_or(0.), &theme))
        };

        // The chosen one is away. It stays chosen, and comes back by itself.
        let away = match choice {
            MicChoice::Device { name, .. } if choice.is_away(mics) => Some((name.clone(), choice.clone())),
            _ => None,
        };
        let count = if mics.is_empty() { 1 } else { 1 + away.is_some() as usize + mics.len() };
        let ends = |ix: usize| (ix == 0, ix + 1 == count);

        let mut rows: Vec<AnyElement> = Vec::with_capacity(count);
        if mics.is_empty() {
            rows.push(setting("No microphone found", div()).text_color(theme.text_quiet).into_any_element());
        } else {
            rows.push(
                self.line("same", *choice == MicChoice::SameAsMac, "Same as the Mac".into(), MicChoice::SameAsMac, ends(0), cx)
                    .children(default.map(|mic| quiet(mic.name.clone().into())))
                    .child(div().flex_1())
                    .children(default.and_then(level))
                    .into_any_element(),
            );
            if let Some((name, away)) = away {
                rows.push(self.line("away", true, name.into(), away, ends(1), cx).child(quiet("Not connected".into())).into_any_element());
            }
            let first = rows.len();
            rows.extend(mics.iter().enumerate().map(|(ix, mic)| {
                let device = MicChoice::Device { uid: mic.uid.clone(), name: mic.name.clone() };
                let hidden = granted && !shows_level(mic, choice) && !in_use.is_some_and(|m| m.uid == mic.uid);
                self.line(("mic", ix), chosen(choice, mic), mic.name.clone().into(), device, ends(first + ix), cx)
                    .child(quiet(mic.connection.label().into()))
                    .child(div().flex_1())
                    .children(level(mic))
                    .when(hidden, |el| el.tooltip(tip("Choose it to see the level", None)))
                    .into_any_element()
            }));
        }
        div().id("microphones").role(Role::RadioGroup).aria_label("Microphone").child(group("Microphone", rows, cx))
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
