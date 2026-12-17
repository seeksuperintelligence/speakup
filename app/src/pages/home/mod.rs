//! Home, the first page: the talk box over the full width, then the model box at the left and the
//! recent dictations filling the rest. A higher window gives its height to the two lower boxes.

pub mod model;
pub mod recent;
pub mod talk;

use crate::theme::{GAP, u};
use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*};
use model::ModelBox;
use recent::RecentBox;
use talk::TalkBox;

pub struct HomePage {
    talk: Entity<TalkBox>,
    model: Entity<ModelBox>,
    recent: Entity<RecentBox>,
}

impl HomePage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            talk: cx.new(|cx| TalkBox::new(window, cx)),
            model: cx.new(|cx| ModelBox::new(window, cx)),
            recent: cx.new(|cx| RecentBox::new(window, cx)),
        }
    }
}

impl Render for HomePage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(u(GAP))
            .child(self.talk.clone())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(u(GAP))
                    .child(div().flex_none().w(u(model::WIDTH)).h_full().child(self.model.clone()))
                    .child(div().flex_1().min_w_0().h_full().child(self.recent.clone())),
            )
    }
}
