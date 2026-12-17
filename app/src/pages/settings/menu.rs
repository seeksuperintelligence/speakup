//! A button that opens a list of choices, the way popup menus work on the Mac: arrows, Enter, Esc,
//! typing the first letters, and a click anywhere else closes it.

use crate::{
    assets::{Icon, icon},
    theme::{ActiveTheme, RADIUS, u},
    widgets::focus_ring,
};
use gpui::{
    App, BoxShadow, Context, ElementId, Entity, FocusHandle, IntoElement, KeyDownEvent, MouseButton, RenderOnce, Role,
    ScrollHandle, SharedString, Subscription, Window, anchored, deferred, div, point, prelude::*, px,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

type OnChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct Choice {
    name: SharedString,
    /// A few quiet words on the right.
    detail: SharedString,
}

impl Choice {
    pub fn new(name: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        Self { name: name.into(), detail: detail.into() }
    }

    /// The choice starts with what was typed, in either of its two names.
    fn starts_with(&self, typed: &str) -> bool {
        [&self.name, &self.detail].iter().any(|text| text.to_lowercase().starts_with(typed))
    }
}

#[derive(IntoElement)]
pub struct Popup {
    id: ElementId,
    label: SharedString,
    choices: Vec<Choice>,
    selected: usize,
    on_change: Option<OnChange>,
}

impl Popup {
    /// `label` is for VoiceOver: what is being chosen.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, choices: Vec<Choice>, selected: usize) -> Self {
        Self { id: id.into(), label: label.into(), choices, selected, on_change: None }
    }
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

struct Open {
    /// The line under the pointer or the arrows, while the menu is open.
    at: Option<usize>,
    button: FocusHandle,
    list: FocusHandle,
    scroll: ScrollHandle,
    typed: (String, Instant),
    _blur: Subscription,
}

impl Open {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.focus_handle();
        // The keyboard went somewhere else, for example with Tab.
        let _blur = cx.on_blur(&list, window, |this: &mut Self, _, cx| {
            this.at = None;
            cx.notify();
        });
        Self {
            at: None,
            button: cx.focus_handle().tab_index(0).tab_stop(true),
            list,
            scroll: ScrollHandle::new(),
            typed: (String::new(), Instant::now()),
            _blur,
        }
    }

    fn open(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = Some(at);
        self.typed.0.clear();
        self.scroll.scroll_to_item(at);
        window.focus(&self.list, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.at = None;
        window.focus(&self.button, cx);
        cx.notify();
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        self.at = Some(at);
        self.scroll.scroll_to_item(at);
        cx.notify();
    }

    /// Returns the choice that was made with this key, if it was one.
    fn key(&mut self, event: &KeyDownEvent, choices: &[Choice], window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let (at, last) = (self.at?, choices.len().saturating_sub(1));
        let stroke = &event.keystroke;
        if stroke.modifiers.platform || stroke.modifiers.control {
            return None;
        }
        match stroke.key.as_str() {
            "up" => self.go(at.saturating_sub(1), cx),
            "down" => self.go((at + 1).min(last), cx),
            "home" | "pageup" => self.go(0, cx),
            "end" | "pagedown" => self.go(last, cx),
            "escape" => self.close(window, cx),
            "enter" => {
                self.close(window, cx);
                return Some(at);
            }
            "space" if self.typed.0.is_empty() => {
                self.close(window, cx);
                return Some(at);
            }
            _ => {
                let letters = stroke.key_char.as_deref()?.to_lowercase();
                if self.typed.1.elapsed() > Duration::from_secs(1) {
                    self.typed.0.clear();
                }
                self.typed = (format!("{}{letters}", self.typed.0), Instant::now());
                if let Some(found) = choices.iter().position(|choice| choice.starts_with(&self.typed.0)) {
                    self.go(found, cx);
                }
            }
        }
        None
    }
}

impl RenderOnce for Popup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let open = window.use_keyed_state((self.id.clone(), "open"), cx, Open::new);
        let at = open.read(cx).at;
        let button = open.read(cx).button.clone();
        let selected = self.selected.min(self.choices.len().saturating_sub(1));
        let name = self.choices.get(selected).map(|choice| choice.name.clone()).unwrap_or_default();
        div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id(self.id.clone())
                    .role(Role::Button)
                    .aria_label(SharedString::from(format!("{}, {name}", self.label)))
                    .aria_expanded(at.is_some())
                    .track_focus(&button)
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .h(u(30.))
                    .pl(u(11.))
                    .pr(u(8.))
                    .rounded(u(RADIUS))
                    .bg(if at.is_some() { theme.fill_hover } else { theme.fill })
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.fill_hover))
                    .focus_visible(focus_ring(&theme))
                    .child(name)
                    .child(icon(Icon::UpDown, 16.).text_color(theme.text_3))
                    .on_click({
                        let open = open.clone();
                        move |_, window, cx| open.update(cx, |open, cx| open.open(selected, window, cx))
                    })
                    .on_key_down({
                        let open = open.clone();
                        move |event, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "up" | "down") {
                                open.update(cx, |open, cx| open.open(selected, window, cx));
                                cx.stop_propagation();
                            }
                        }
                    }),
            )
            .children(at.map(|at| self.list(at, selected, open, window, cx)))
    }
}

impl Popup {
    fn list(self, at: usize, selected: usize, open: Entity<Open>, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let theme = *cx.theme();
        let (focus, scroll) = (open.read(cx).list.clone(), open.read(cx).scroll.clone());
        let choices = Rc::new(self.choices);
        let choose = {
            let on_change = self.on_change;
            move |ix: usize, window: &mut Window, cx: &mut App| {
                if let Some(f) = on_change.as_ref().filter(|_| ix != selected) {
                    f(ix, window, cx);
                }
            }
        };
        let lines = choices.iter().enumerate().map(|(ix, choice)| {
            let (open, choose) = (open.clone(), choose.clone());
            let here = ix == at;
            div()
                .id(("choice", ix))
                .role(Role::ListBoxOption)
                .aria_label(choice.name.clone())
                .aria_selected(ix == selected)
                .flex()
                .flex_none()
                .items_center()
                .gap(u(6.))
                .h(u(28.))
                .pl(u(6.))
                .pr(u(10.))
                .rounded(u(6.))
                .when(here, |el| el.bg(theme.accent_fill).text_color(theme.on_accent))
                .child(
                    div()
                        .flex_none()
                        .w(u(16.))
                        .when(ix == selected, |el| {
                            el.child(icon(Icon::Check, 16.).text_color(if here { theme.on_accent } else { theme.accent_text }))
                        }),
                )
                .child(div().flex_none().child(choice.name.clone()))
                .child(
                    div()
                        .flex_1()
                        .pl(u(14.))
                        .text_right()
                        .text_color(if here { theme.on_accent } else { theme.text_3 })
                        .child(choice.detail.clone()),
                )
                .on_mouse_move({
                    let open = open.clone();
                    move |_, _, cx| {
                        open.update(cx, |open, cx| {
                            if open.at.is_some_and(|at| at != ix) {
                                open.at = Some(ix);
                                cx.notify();
                            }
                        })
                    }
                })
                .on_click(move |_, window, cx| {
                    open.update(cx, |open, cx| open.close(window, cx));
                    choose(ix, window, cx);
                })
        });
        let menu = div()
            .occlude()
            .rounded(u(RADIUS))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.line)
            .shadow(vec![BoxShadow {
                color: theme.shadow,
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                div()
                    .id("choices")
                    .role(Role::ListBox)
                    .aria_label(self.label)
                    .track_focus(&focus)
                    .flex()
                    .flex_col()
                    .min_w(u(190.))
                    .max_h(u(290.))
                    .p(u(4.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_key_down({
                        let (open, choices, choose) = (open.clone(), choices.clone(), choose.clone());
                        move |event, window, cx| {
                            let chosen = open.update(cx, |open, cx| open.key(event, &choices, window, cx));
                            if let Some(ix) = chosen {
                                choose(ix, window, cx);
                            }
                            cx.stop_propagation();
                        }
                    })
                    .children(lines),
            );
        // Over the whole window, so that a click outside only closes the menu and does nothing else.
        let outside = div().occlude().w(window.viewport_size().width).h(window.viewport_size().height).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| open.update(cx, |open, cx| open.close(window, cx)),
        );
        div()
            .absolute()
            .top(u(34.))
            .left_0()
            .child(deferred(anchored().position(point(px(0.), px(0.))).child(outside)).with_priority(1))
            .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2))
    }
}
