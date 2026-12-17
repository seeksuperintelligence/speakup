//! The Settings page.

use crate::{pages::header, state};
use gpui::{Context, IntoElement, Render, Subscription, Window, div, prelude::*};

pub struct SettingsPage {
    _subs: [Subscription; 1],
}

impl SettingsPage {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }
}

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(header("Settings", div()))
    }
}
