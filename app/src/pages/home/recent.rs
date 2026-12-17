//! The recent box on Home: the newest dictations as rows with lines, newest on top, time at the right.
//! Copy and delete show on hover in the time's place. It scrolls inside the box; after the newest 30 a
//! last row goes to History.

use crate::{
    assets::Icon,
    pages::{
        history::when::{Local, twelve_hour_clock},
        icon_button,
    },
    state::{self, Command},
    theme::{ActiveTheme, BOX_RADIUS, u},
    widgets::surface,
    window::{MainWindow, Section},
};
use gpui::{AnyElement, App, Context, IntoElement, Render, Role, Subscription, Window, div, prelude::*};

/// How many entries the box shows before "Show all".
const SHOWN: usize = 30;

pub struct RecentBox {
    hovered: Option<u64>,
    _subs: [Subscription; 1],
}

impl RecentBox {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self { hovered: None, _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }

    fn row(&self, id: u64, text: String, time: String, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let near = self.hovered == Some(id);
        div()
            .id(("recent", id))
            .flex()
            .items_start()
            .justify_between()
            .gap(u(20.))
            .px(u(16.))
            .py(u(13.))
            .when(!first, |el| el.border_t_1().border_color(theme.line))
            .hover(move |style| style.bg(theme.fill_2.opacity(0.6)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered = Some(id);
                } else if this.hovered == Some(id) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(div().flex_1().min_w_0().child(text))
            .child(
                // The time and the two buttons share one place, so the row never changes its height.
                div().flex().flex_none().items_center().h(u(20.)).map(|el| {
                    if near {
                        el.gap(u(2.)).mr(u(-6.))
                            .child(icon_button("copy", Icon::Copy, 16., "Copy", cx).on_click(move |_, _, cx| state::act(Command::Copy(id), cx)))
                            .child(icon_button("delete", Icon::Trash, 16., "Delete", cx).on_click(move |_, _, cx| state::act(Command::Delete(id), cx)))
                    } else {
                        el.text_size(u(13.)).text_color(theme.text_3).font_features(super::model::even_digits()).child(time)
                    }
                }),
            )
            .into_any_element()
    }
}

impl Render for RecentBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let twelve = twelve_hour_clock();
        let entries: Vec<(u64, String, String)> =
            state.history.iter().take(SHOWN).map(|entry| (entry.id, entry.text.clone(), Local::new(entry.at).clock(twelve))).collect();
        let more = state.history.len() > SHOWN;
        if entries.is_empty() {
            return surface(cx)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_3)
                .child("What you say shows up here.")
                .into_any_element();
        }
        let rows: Vec<AnyElement> =
            entries.into_iter().enumerate().map(|(ix, (id, text, time))| self.row(id, text, time, ix == 0, cx)).collect();
        let fade = |el: gpui::Div, angle| {
            el.absolute().left(u(BOX_RADIUS)).right(u(BOX_RADIUS)).h(u(12.)).bg(gpui::linear_gradient(
                angle,
                gpui::linear_color_stop(theme.surface.opacity(0.), 0.),
                gpui::linear_color_stop(theme.surface, 1.),
            ))
        };
        surface(cx)
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .id("recent")
                    .size_full()
                    .overflow_y_scroll()
                    .children(rows)
                    .when(more, |el| {
                        el.child(
                            div()
                                .id("show-all")
                                .role(Role::Link)
                                .px(u(16.))
                                .py(u(13.))
                                .border_t_1()
                                .border_color(theme.line)
                                .text_color(theme.accent_text)
                                .cursor_pointer()
                                .child("Show all")
                                .on_click(|_, window, cx| go(Section::History, window, cx)),
                        )
                    }),
            )
            .child(fade(div(), 180.).bottom_0())
            .into_any_element()
    }
}

/// Goes to a page of the main window.
fn go(section: Section, window: &mut Window, cx: &mut App) {
    if let Some(main) = window.root::<MainWindow>().flatten() {
        main.update(cx, |main, cx| main.go(section, window, cx));
    }
}
