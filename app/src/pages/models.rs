//! The Models page, the first screen: the model in use in a large card on top, the other four in a
//! 2 x 2 grid below it, filling the panel.
//!
//! Every state of a model is drawn inside its card, which never changes size: the bottom of a card swaps
//! between the accuracy and the button, a download with its bar, a reason with Try again, and the
//! question before a delete.

mod card;
mod words;

use crate::{
    pages::page,
    state::{self, Engine, State},
    theme::{BASE_REM, PANEL_INSET, PANEL_SIDE, PANEL_TOP, SIDEBAR, TITLE, TITLE_BELOW, u},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, FocusHandle, FontFeatures, IntoElement, Render, Subscription, Window,
    div, prelude::*,
};
use speakup_core::{ModelInfo, ModelState};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// The large card's height, the room between cards, and the smallest a card of the grid may get.
const HERO: f32 = 159.;
const GAP: f32 = 12.;
const CARD_MIN: f32 = 148.;

pub struct ModelsPage {
    /// The card under the pointer.
    hovered: Option<&'static str>,
    /// The card that asks "Delete it?" right now.
    asking: Option<&'static str>,
    /// One per card, so Esc reaches the card that asks.
    focus: HashMap<&'static str, FocusHandle>,
    _subs: [Subscription; 1],
}

/// What a card offers, from the file, the engine and the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Get,
    /// Absent, and the disk has too little room for it.
    NoRoom,
    Loading,
    Paused,
    Checking,
    Retry,
    Here,
    /// In use, and the engine is still reading the file.
    Starting,
    InUse,
    /// In use, but the engine cannot run it.
    Broken,
    /// "Delete it?"
    Asking,
}

impl Doing {
    pub fn of(info: &ModelInfo, model: &ModelState, state: &State, asking: bool) -> Self {
        let in_use = state.settings.model.as_deref() == Some(info.id);
        match model {
            // 0 means that nobody has looked at the disk yet.
            ModelState::Absent if state.free_bytes > 0 && state.free_bytes < info.bytes => Doing::NoRoom,
            ModelState::Absent => Doing::Get,
            ModelState::Downloading { .. } | ModelState::Waiting { .. } => Doing::Loading,
            ModelState::Paused { .. } => Doing::Paused,
            ModelState::Checking => Doing::Checking,
            ModelState::Failed { .. } => Doing::Retry,
            ModelState::Ready if asking => Doing::Asking,
            ModelState::Ready if in_use => match state.engine {
                Engine::Failed(_) => Doing::Broken,
                Engine::Loading => Doing::Starting,
                Engine::Ready | Engine::Empty => Doing::InUse,
            },
            ModelState::Ready => Doing::Here,
        }
    }

    /// The model is on this Mac, so it can be deleted.
    fn deletable(self) -> bool {
        matches!(self, Doing::Here | Doing::InUse | Doing::Broken | Doing::Starting)
    }
}

/// Everything one card shows, taken from the state before drawing.
pub struct Shown {
    pub info: &'static ModelInfo,
    pub model: ModelState,
    pub doing: Doing,
    /// The model in use: the large card gets its blue edge and its tag.
    pub in_use: bool,
    /// The second line of the large card, or what the bottom of a small card says instead of the accuracy.
    pub note: Option<String>,
    pub hovered: bool,
    pub focus: FocusHandle,
}

impl ModelsPage {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { hovered: None, asking: None, focus: HashMap::new(), _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }

    fn ask(&mut self, id: Option<&'static str>, cx: &mut Context<Self>) {
        if self.asking != id {
            self.asking = id;
            cx.notify();
        }
    }

    fn hover(&mut self, id: &'static str, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.hovered = Some(id);
        } else if self.hovered == Some(id) {
            self.hovered = None;
            // Leaving the card is an answer too.
            if self.asking == Some(id) {
                self.asking = None;
            }
        }
        cx.notify();
    }

    fn shown(&mut self, info: &'static ModelInfo, model: &ModelState, state: &State, window: &Window, cx: &App) -> Shown {
        let focus = self.focus.entry(info.id).or_insert_with(|| cx.focus_handle()).clone();
        let doing = Doing::of(info, model, state, self.asking == Some(info.id));
        // The bin shows for the pointer, and for the keyboard while the focus is in the card.
        let hovered = self.hovered == Some(info.id) || (window.last_input_was_keyboard() && focus.contains_focused(window, cx));
        let in_use = state.settings.model.as_deref() == Some(info.id) && *model == ModelState::Ready;
        Shown { info, model: model.clone(), doing, in_use, note: words::note(info, model, doing, state), hovered, focus }
    }
}

impl Render for ModelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = state::state(cx).read(cx);
        // A model that went away while its card asked has nothing left to delete.
        if self.asking.is_some_and(|id| state.model(id).is_none_or(|m| m.state != ModelState::Ready)) {
            self.asking = None;
        }
        // The large card holds the model in use; before there is one, the first of the catalog.
        let top = state.settings.model.as_deref().and_then(|id| state.models.iter().position(|m| m.info.id == id)).unwrap_or(0);
        let mut shown: Vec<Shown> = state.models.iter().map(|m| self.shown(m.info, &m.state, state, window, cx)).collect();
        let hero = shown.remove(top);

        let (width, height) = card_size(window);
        // Too narrow for the icon of Download next to the accuracy.
        let narrow = width < 266.;
        let mut rest = shown.into_iter().map(|shown| fade("grid", shown.info.id, card::card(shown, height, narrow, cx))).collect::<Vec<_>>().into_iter();
        let mut rows = Vec::new();
        while let Some(first) = rest.next() {
            rows.push(div().flex().gap(u(GAP)).child(first).children(rest.next()));
        }
        let content = div()
            .flex()
            .flex_col()
            .gap(u(GAP))
            .child(fade("hero", hero.info.id, card::hero(hero, cx)))
            .children(rows);
        page("models", "Models", content, cx)
    }
}

/// A card that shows a model it did not show a moment ago comes in with a short fade. The animation is
/// kept by its id, so the id says where the card is too: a model that moves between the grid and the
/// large card is new there and fades in.
fn fade(place: &'static str, id: &'static str, card: AnyElement) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .child(card)
        .with_animation(gpui::ElementId::Name(format!("{place}-{id}").into()), Animation::new(Duration::from_millis(180)), |el, t| el.opacity(t))
        .into_any_element()
}

/// The size of a card of the grid. The grid fills the panel down to 24 from its bottom; in a smaller
/// window its cards keep their least height and the page scrolls. It depends on the window alone, so
/// no state can change it.
fn card_size(window: &Window) -> (f32, f32) {
    let viewport = window.viewport_size();
    let design = |length: gpui::Pixels| f32::from(length) / f32::from(window.rem_size()) * BASE_REM;
    // The sidebar, the panel's inset and its 1 px edges, and the room inside it.
    let width = (design(viewport.width) - SIDEBAR - PANEL_INSET - 2. - 2. * PANEL_SIDE - GAP) / 2.;
    // The panel's inset and its 1 px edges, the title line, the large card and the gaps.
    let above = 2. * PANEL_INSET + 2. + PANEL_TOP + TITLE + TITLE_BELOW + HERO + 2. * GAP;
    (width, ((design(viewport.height) - above - PANEL_SIDE) / 2.).max(CARD_MIN))
}

/// A click handler that ignores the second click of a double click. The buttons swap in place, so that
/// click would land on whatever came instead, for example Pause where Download was.
pub fn once(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        cx.stop_propagation();
        if event.click_count() < 2 {
            f(event, window, cx);
        }
    }
}

/// Digits of equal width, so that numbers do not shake while they change.
pub fn even_digits() -> FontFeatures {
    static TNUM: std::sync::LazyLock<Arc<Vec<(String, u32)>>> = std::sync::LazyLock::new(|| Arc::new(vec![("tnum".into(), 1)]));
    FontFeatures(TNUM.clone())
}
