//! The History page: everything that was said, newest first.

use crate::{pages::header, state, text_input::TextInput};
use gpui::{Context, Entity, IntoElement, Render, Subscription, Window, div, prelude::*};

pub struct HistoryPage {
    pub search: Entity<TextInput>,
    _subs: [Subscription; 1],
}

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            search: cx.new(|cx| TextInput::new("Search what you said", window, cx)),
            _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())],
        }
    }

    /// Row heights changed, for example with the zoom.
    pub fn remeasure(&self) {}
}

impl Render for HistoryPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(header("History", self.search.clone()))
    }
}
