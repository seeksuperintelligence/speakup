//! The first run: pick a model, allow two things, talk.

use crate::state;
use gpui::{Context, IntoElement, Render, Subscription, Window, div, prelude::*};

pub struct WelcomePage {
    _subs: [Subscription; 1],
}

impl WelcomePage {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }
}

impl Render for WelcomePage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}
