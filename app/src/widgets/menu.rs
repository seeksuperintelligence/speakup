//! A button that opens a list of choices, the way popup menus work on the Mac: arrows, Enter, Esc,
//! typing the first letters, and a click anywhere else closes it. It opens below its button, or above
//! it where there is no room below (the footer).

use crate::{
    assets::{Icon, icon},
    state::Level,
    theme::{ActiveTheme, RADIUS, Theme, u},
    widgets::focus_ring,
};
use gpui::{
    Anchor, AnyElement, App, BoxShadow, Context, ElementId, Entity, FocusHandle, IntoElement, KeyDownEvent, MouseButton,
    RenderOnce, Role, ScrollHandle, SharedString, Subscription, Task, Window, anchored, deferred, div, point, prelude::*, px,
};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

type OnChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnOpen = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct Choice {
    name: SharedString,
    /// A few quiet words on the right.
    detail: SharedString,
    /// A small live meter on the right, for inputs.
    level: Option<Arc<Level>>,
    /// A gap above it sets it apart from the ones before, like "Delete everything".
    apart: bool,
}

impl Choice {
    pub fn new(name: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        Self { name: name.into(), detail: detail.into(), level: None, apart: false }
    }
    pub fn level(mut self, level: Arc<Level>) -> Self {
        self.level = Some(level);
        self
    }
    pub fn apart(mut self) -> Self {
        self.apart = true;
        self
    }

    /// The choice starts with what was typed, in either of its two names.
    fn starts_with(&self, typed: &str) -> bool {
        [&self.name, &self.detail].iter().any(|text| text.to_lowercase().starts_with(typed))
    }
}

/// Where the list appears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Opens {
    #[default]
    Down,
    Up,
}

/// How the button looks.
enum Look {
    /// A filled button with the name and up and down arrows.
    Button,
    /// Only the name and a chevron, for the right side of a setting row.
    Quiet,
    /// Whatever the caller drew, such as the microphone in the footer.
    Custom(AnyElement),
}

#[derive(IntoElement)]
pub struct Popup {
    id: ElementId,
    label: SharedString,
    choices: Vec<Choice>,
    selected: usize,
    opens: Opens,
    right: bool,
    look: Look,
    on_change: Option<OnChange>,
    on_open: Option<OnOpen>,
}

impl Popup {
    /// `label` is for VoiceOver: what is being chosen.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, choices: Vec<Choice>, selected: usize) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            choices,
            selected,
            opens: Opens::Down,
            right: false,
            look: Look::Button,
            on_change: None,
            on_open: None,
        }
    }
    pub fn opens(mut self, opens: Opens) -> Self {
        self.opens = opens;
        self
    }
    /// The list lines up with the right edge of the button, for controls on the right of a row.
    pub fn align_right(mut self) -> Self {
        self.right = true;
        self
    }
    /// The chosen name and a chevron, without a button around them.
    pub fn quiet(mut self) -> Self {
        self.look = Look::Quiet;
        self
    }
    /// Draws the button with this content instead of the chosen name.
    pub fn trigger(mut self, content: impl IntoElement) -> Self {
        self.look = Look::Custom(content.into_any_element());
        self
    }
    /// Only called when the choice is another one than the selected.
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
    /// The list opened (`true`) or closed, for example to start and stop live meters.
    pub fn on_open(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(f));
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
    on_open: Option<OnOpen>,
    /// The live meters of the choices, if they have any, and the widths they were last drawn at.
    levels: Vec<Arc<Level>>,
    drawn: Vec<u32>,
    /// Looks at the meters while the list is open.
    ticking: Option<Task<()>>,
    _subs: [Subscription; 2],
}

/// How often open meters look. Twenty times a second reads as live and costs little.
const TICK: Duration = Duration::from_millis(50);

impl Open {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.focus_handle();
        // The keyboard went somewhere else, for example with Tab.
        let blur = cx.on_blur(&list, window, |this: &mut Self, window, cx| this.shut(window, cx));
        // Another app came to the front, or the window went behind another one: the menu closes, as on the
        // Mac, so that no meter keeps a microphone open for a window nobody looks at.
        let away = cx.observe_window_activation(window, |this: &mut Self, window, cx| {
            if !window.is_window_active() {
                this.shut(window, cx);
            }
        });
        Self {
            at: None,
            button: cx.focus_handle().tab_index(0).tab_stop(true),
            list,
            scroll: ScrollHandle::new(),
            typed: (String::new(), Instant::now()),
            on_open: None,
            levels: Vec::new(),
            drawn: Vec::new(),
            ticking: None,
            _subs: [blur, away],
        }
    }

    /// Closes without moving the focus, because it already went somewhere else.
    fn shut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.at.take().is_some() {
            self.ticking = None;
            self.tell(false, window, cx);
        }
        cx.notify();
    }

    /// Redraws the open list only when a meter moved by a width that can be seen.
    fn listen(&mut self, cx: &mut Context<Self>) {
        let now: Vec<u32> = self.levels.iter().map(|level| (level.get().clamp(0., 1.) * 28.).round() as u32).collect();
        if now != self.drawn {
            self.drawn = now;
            cx.notify();
        }
    }

    /// Tells the owner after this frame: it may change the state that is being drawn.
    fn tell(&self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.on_open.clone() {
            window.defer(cx, move |window, cx| f(open, window, cx));
        }
    }

    fn open(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.at.is_none() {
            self.tell(true, window, cx);
            self.ticking = (!self.levels.is_empty()).then(|| {
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(TICK).await;
                        if this.update(cx, |this, cx| this.listen(cx)).is_err() {
                            break;
                        }
                    }
                })
            });
        }
        self.at = Some(at);
        self.typed.0.clear();
        self.scroll.scroll_to_item(at);
        window.focus(&self.list, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.at.take().is_some() {
            self.ticking = None;
            self.tell(false, window, cx);
        }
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
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let open = window.use_keyed_state((self.id.clone(), "open"), cx, Open::new);
        let on_open = self.on_open.take();
        let levels: Vec<Arc<Level>> = self.choices.iter().filter_map(|choice| choice.level.clone()).collect();
        open.update(cx, |open, _| {
            open.on_open = on_open;
            open.levels = levels;
        });
        let at = open.read(cx).at;
        let button = open.read(cx).button.clone();
        let selected = self.selected.min(self.choices.len().saturating_sub(1));
        let name = self.choices.get(selected).map(|choice| choice.name.clone()).unwrap_or_default();
        let look = std::mem::replace(&mut self.look, Look::Quiet);
        let trigger = div()
            .id(self.id.clone())
            .role(Role::Button)
            .aria_label(SharedString::from(format!("{}, {name}", self.label)))
            .aria_expanded(at.is_some())
            .track_focus(&button)
            .flex()
            .items_center()
            .cursor_pointer()
            .focus_visible(focus_ring(&theme))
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
            });
        let trigger = match look {
            Look::Button => trigger
                .gap(u(10.))
                .h(u(30.))
                .pl(u(11.))
                .pr(u(8.))
                .rounded(u(RADIUS))
                .bg(if at.is_some() { theme.fill_hover } else { theme.fill })
                .hover(move |style| style.bg(theme.fill_hover))
                .child(name)
                .child(icon(Icon::UpDown, 16.).text_color(theme.text_3)),
            Look::Quiet => trigger
                .gap(u(6.))
                .h(u(30.))
                .rounded(u(RADIUS))
                .text_color(if at.is_some() { theme.text } else { theme.text_2 })
                .hover(move |style| style.text_color(theme.text))
                .child(name)
                .child(icon(Icon::ChevronDown, 16.).text_color(theme.text_3)),
            Look::Custom(content) => trigger.rounded(u(6.)).child(content),
        };
        div().relative().flex_none().child(trigger).children(at.map(|at| self.list(at, selected, open, window, cx)))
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
            let line = div()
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
                .children(choice.level.as_ref().map(|level| meter(level.get(), here, &theme)))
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
                });
            if choice.apart { div().flex_none().pt(u(9.)).child(line).into_any_element() } else { line.into_any_element() }
        });
        let menu = div()
            .relative()
            .occlude()
            // Its own colours, whatever the button sits in.
            .text_color(theme.text)
            .rounded(u(RADIUS))
            .bg(theme.raised)
            .border_1()
            .border_color(theme.surface_border)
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
                    .max_h(u(LIST))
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
            )
            .children(fades(&choices, &scroll, &theme, window));
        // Over the whole window, so that a click outside only closes the menu and does nothing else.
        let outside = div().occlude().w(window.viewport_size().width).h(window.viewport_size().height).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| open.update(cx, |open, cx| open.close(window, cx)),
        );
        // A point at the corner of the button the list hangs from.
        let anchor = match (self.opens, self.right) {
            (Opens::Down, false) => Anchor::TopLeft,
            (Opens::Down, true) => Anchor::TopRight,
            (Opens::Up, false) => Anchor::BottomLeft,
            (Opens::Up, true) => Anchor::BottomRight,
        };
        let gap = u(4.).to_pixels(window.rem_size());
        div()
            .absolute()
            .size_0()
            .map(|el| match self.opens {
                Opens::Down => el.top(gpui::relative(1.)),
                Opens::Up => el.top_0(),
            })
            .map(|el| if self.right { el.right_0() } else { el.left_0() })
            .child(deferred(anchored().position(point(px(0.), px(0.))).child(outside)).with_priority(1))
            .child(
                deferred(
                    anchored()
                        .anchor(anchor)
                        .offset(point(px(0.), if self.opens == Opens::Up { -gap } else { gap }))
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(2),
            )
    }
}

/// The most a list of choices grows before it scrolls: nine and a half lines, so that the half line
/// under the fade says that more follow.
const LIST: f32 = 4. + 9.5 * 28.;

/// A long list fades out at an edge where it can still scroll, so the choices past it are not missed.
/// Its height is counted rather than measured, so the fade is there from the first frame on.
fn fades(choices: &[Choice], scroll: &ScrollHandle, theme: &Theme, window: &Window) -> impl Iterator<Item = gpui::Div> + use<> {
    let tall: f32 = 8. + choices.iter().map(|choice| if choice.apart { 37. } else { 28. }).sum::<f32>();
    let (offset, max) = (-scroll.offset().y, u((tall - LIST).max(0.)).to_pixels(window.rem_size()));
    let edge = |top: bool| {
        let (clear, raised) = (theme.raised.opacity(0.), theme.raised);
        let (from, to) = if top { (raised, clear) } else { (clear, raised) };
        div()
            .absolute()
            .left(px(1.))
            .right(px(1.))
            .h(u(16.))
            .map(|el| if top { el.top(px(1.)).rounded_t(u(RADIUS - 1.)) } else { el.bottom(px(1.)).rounded_b(u(RADIUS - 1.)) })
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(from, 0.), gpui::linear_color_stop(to, 1.)))
    };
    [(offset > px(0.5)).then(|| edge(true)), (max - offset > px(0.5)).then(|| edge(false))].into_iter().flatten()
}

/// A small level meter: a short bar that fills with the sound.
pub fn meter(level: f32, on_accent: bool, theme: &Theme) -> impl IntoElement + use<> {
    let (track, fill) = if on_accent { (theme.on_accent.opacity(0.3), theme.on_accent) } else { (theme.fill_hover, theme.accent) };
    div()
        .flex_none()
        .ml(u(10.))
        .w(u(28.))
        .h(u(4.))
        .rounded_full()
        .bg(track)
        .when(level > 0.02, |el| el.child(div().h_full().rounded_full().bg(fill).w(u(28. * level.min(1.)))))
}
