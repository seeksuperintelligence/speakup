//! Small stateless building blocks in our own design. Each one is a `RenderOnce` component:
//! build it with a builder, hand it to `.child(..)`, and GPUI renders it once per frame.

use crate::{
    assets::{Icon, icon},
    theme::{ActiveTheme, BOX_RADIUS, BUTTON, MEDIUM, RADIUS, Theme, u},
};
use gpui::{
    AnyView, App, BoxShadow, ClickEvent, Context, ElementId, Hsla, Interpolate, IntoElement,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, RenderOnce,
    Role, ScrollHandle, SharedString, SpringAnimation, SpringConfig, StyleRefinement, Toggled, Window,
    canvas, div, point, prelude::*, px, relative,
};
use gpui::AnimationExt as _;

mod menu;
mod ring;
pub use menu::{Choice, Opens, Popup, meter};
pub use ring::progress_ring;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A box: the one container of the design. `#1b1b1e`, a 1 px edge, corner 14, a highlight along the
/// top and a small soft shadow. Give it padding, or rows made with `pages::setting`.
pub fn surface(cx: &App) -> gpui::Div {
    let theme = *cx.theme();
    div()
        .relative()
        .bg(theme.surface)
        .border_1()
        .border_color(theme.surface_border)
        .rounded(u(BOX_RADIUS))
        .shadow(raised(&theme))
}

/// One row of a box that is drawn in parts, such as a row of a virtual list: the first part has the
/// top corners, the top edge and the highlight, the last one the bottom corners, edge and shadow, and
/// every other part a 1 px `line` over its top, inside the edges. Give those parts 1 more at the top.
pub fn surface_part(first: bool, last: bool, cx: &App) -> gpui::Div {
    let theme = *cx.theme();
    let corner = u(BOX_RADIUS);
    let shadow = match (first, last) {
        (true, true) => raised(&theme),
        (true, false) => vec![highlight(&theme)],
        (false, true) => vec![under(&theme)],
        (false, false) => Vec::new(),
    };
    div()
        .relative()
        .bg(theme.surface)
        .border_l_1()
        .border_r_1()
        .border_color(theme.surface_border)
        .shadow(shadow)
        // GPUI has one colour per border, so the line between rows is a child rather than the top edge.
        .when(first, |el| el.border_t_1().rounded_t(corner))
        .when(!first, |el| el.child(div().absolute().top_0().left_0().right_0().h(px(1.)).bg(theme.line)))
        .when(last, |el| el.border_b_1().rounded_b(corner))
}

/// The light along the top edge of a raised thing.
fn highlight(theme: &Theme) -> BoxShadow {
    BoxShadow { color: theme.highlight, offset: point(px(0.), px(1.)), blur_radius: px(0.), spread_radius: px(0.), inset: true }
}

/// The highlight and a small soft shadow under boxes and buttons.
pub fn raised(theme: &Theme) -> Vec<BoxShadow> {
    vec![highlight(theme), under(theme)]
}

/// The small soft shadow under a raised thing.
fn under(theme: &Theme) -> BoxShadow {
    let color = if theme.dark { gpui::black().opacity(0.31) } else { gpui::black().opacity(0.05) };
    BoxShadow { color, offset: point(px(0.), px(1.)), blur_radius: px(2.), spread_radius: px(0.), inset: false }
}

/// Quick and without wobble: damping ratio just under 1.
pub const SNAPPY: SpringConfig = SpringConfig::new(900., 56., 1.);
/// Slower, for progress that arrives in jumps.
pub const SMOOTH: SpringConfig = SpringConfig::new(90., 19., 1.);

/// The keyboard focus ring. Only `focus_visible` uses it, so mouse clicks never show it.
pub fn focus_ring(theme: &Theme) -> impl Fn(StyleRefinement) -> StyleRefinement + use<> {
    let (gap, ring) = (theme.bg, theme.accent);
    move |style| {
        style.shadow(vec![
            BoxShadow { color: ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(4.), inset: false },
            BoxShadow { color: gap, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false },
        ])
    }
}

// ------------------------------------------------------------------------------------- tooltip

pub struct Tip {
    text: SharedString,
    keys: Option<SharedString>,
}

/// Use as `.tooltip(tip("Copy", None))` on any element that has an `.id(..)`.
pub fn tip(text: impl Into<SharedString>, keys: Option<&'static str>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip { text: text.clone(), keys: keys.map(Into::into) }).into()
}

/// A tooltip with a quiet note after its words, such as "Copy  Messages, 3 s". An empty note is left out.
pub fn tip_note(text: impl Into<SharedString>, note: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let (text, note) = (text.into(), Some(note.into()).filter(|note| !note.is_empty()));
    move |_, cx| cx.new(|_| Tip { text: text.clone(), keys: note.clone() }).into()
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        // The outer padding keeps the bubble away from the pointer and leaves room for the shadow.
        div().pt(u(6.)).pl(u(4.)).pr(u(10.)).pb(u(14.)).child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(8.))
                .py(u(4.))
                .rounded(u(6.))
                .bg(theme.raised)
                .border_1()
                .border_color(theme.line)
                .shadow(vec![BoxShadow {
                    color: theme.shadow,
                    offset: point(px(0.), px(4.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .text_size(u(12.))
                .line_height(u(16.))
                .text_color(theme.text)
                .child(self.text.clone())
                .children(self.keys.clone().map(|keys| div().text_color(theme.text_3).child(keys))),
        )
    }
}

// -------------------------------------------------------------------------------------- button

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Filled with the accent colour. At most one per page.
    Primary,
    Plain,
    /// No background until hovered: for icon buttons in rows.
    Quiet,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    kind: ButtonKind,
    label: Option<SharedString>,
    icon: Option<Icon>,
    tip: Option<(SharedString, Option<&'static str>)>,
    /// What a screen reader says, when the word on it alone does not tell what it does.
    name: Option<SharedString>,
    width: Option<f32>,
    on_click: Option<OnClick>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), kind: ButtonKind::Plain, label: None, icon: None, tip: None, name: None, width: None, on_click: None }
    }
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn tip(mut self, text: impl Into<SharedString>, keys: Option<&'static str>) -> Self {
        self.tip = Some((text.into(), keys));
        self
    }
    /// A fixed width in design pixels, so that a button keeps its place when its label changes.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let icon_only = self.label.is_none();
        let (bg, hover, active, text) = match self.kind {
            ButtonKind::Primary => (theme.accent_fill, theme.accent_fill.opacity(0.9), theme.accent_fill.opacity(0.78), theme.on_accent),
            ButtonKind::Plain => (theme.fill, theme.fill_hover, theme.fill_active, theme.text),
            ButtonKind::Quiet => (theme.fill.opacity(0.), theme.fill, theme.fill_active, theme.text_2),
        };
        let name = self.name.clone().or_else(|| self.label.clone()).or_else(|| self.tip.as_ref().map(|(text, _)| text.clone()));
        div()
            .id(self.id)
            .role(Role::Button)
            .when_some(name, |el, name| el.aria_label(name))
            .tab_index(0) // reachable with Tab; Enter and Space then count as a click
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(u(7.))
            .h(u(BUTTON))
            .map(|el| match self.width {
                Some(width) => el.w(u(width)),
                None if icon_only => el.w(u(BUTTON)),
                None => el.px(u(14.)),
            })
            .rounded(u(RADIUS))
            .bg(bg)
            .when(self.kind != ButtonKind::Quiet, |el| {
                let edge = if self.kind == ButtonKind::Primary { gpui::white().opacity(0.14) } else { theme.surface_border };
                el.border_1().border_color(edge).shadow(raised(&theme))
            })
            .text_size(u(14.))
            .line_height(u(20.))
            .font_weight(MEDIUM)
            .text_color(text)
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(if icon_only { theme.text } else { text }))
            .active(move |style| style.bg(active))
            .focus_visible(focus_ring(&theme))
            .children(self.icon.map(|name| icon(name, 16.).text_color(text)))
            .children(self.label)
            .when_some(self.tip, |el, (text, keys)| el.tooltip(tip(text, keys)))
            .when_some(self.on_click, |el, f| el.on_click(f))
    }
}

// -------------------------------------------------------------------------------------- toggle

#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    name: SharedString,
    on_change: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
    enabled: bool,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Self {
        Self { id: id.into(), on, name: name.into(), on_change: None, enabled: true }
    }
    pub fn on_change(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }
    /// A switch that only matters when another one is on: greyed and deaf to clicks while it is off.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let (on, enabled) = (self.on, self.enabled);
        let (off_color, on_color) = (theme.track.to_rgb(), theme.accent_fill.to_rgb());
        div()
            .id(self.id.clone())
            .role(Role::Switch)
            .debug_selector(|| self.name.to_string())
            .aria_label(self.name)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex_none()
            .w(u(40.))
            .h(u(24.))
            .rounded_full()
            .when(!enabled, |el| el.opacity(0.4))
            .when(enabled, |el| el.tab_index(0).cursor_pointer().focus_visible(focus_ring(&theme)))
            .when_some(self.on_change.filter(|_| enabled), |el, f| el.on_click(move |_, window, cx| f(&!on, window, cx)))
            // The spring keeps its speed when the target flips half way, so fast clicks look right.
            // Its id must be unique among its siblings: it wraps the div, so it does not inherit the div's id.
            // With a plain "slide" here, all switches on the page would share one spring.
            .with_spring((self.id, "slide"), SpringAnimation::new(SNAPPY).to(on), move |el, phase| {
                let t = phase.0;
                el.bg(gpui::Rgba::interpolate(off_color, on_color, t.clamp(0., 1.))).child(
                    div()
                        .absolute()
                        .top(u(2.))
                        .left(u(2. + 16. * t))
                        .size(u(20.))
                        .rounded_full()
                        .bg(gpui::white())
                        .shadow(vec![BoxShadow {
                            color: gpui::black().opacity(0.25),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(2.),
                            spread_radius: px(0.),
                            inset: false,
                        }]),
                )
            })
    }
}

// ------------------------------------------------------------------------------------ progress

/// `fraction` may jump; the fill glides after it.
#[derive(IntoElement)]
pub struct Progress {
    id: ElementId,
    fraction: f32,
    color: Option<Hsla>,
}

impl Progress {
    pub fn new(id: impl Into<ElementId>, fraction: f32) -> Self {
        Self { id: id.into(), fraction: fraction.clamp(0., 1.), color: None }
    }
    /// The fill, when it is not the accent: grey for a download that waits.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .aria_label("Download")
            // With its range given, VoiceOver says "43 percent" rather than a bare number.
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value((self.fraction as f64 * 100.).floor())
            .w_full()
            .h(u(4.))
            .rounded_full()
            .bg(theme.track)
            .overflow_hidden()
            .child(div().h_full().rounded_full().bg(self.color.unwrap_or(theme.accent)).with_spring(
                "fill",
                SpringAnimation::new(SMOOTH).to(self.fraction).with_epsilon(0.0005),
                |el, fraction| el.w(relative(fraction.clamp(0., 1.))),
            ))
    }
}

// ----------------------------------------------------------------------------------- scrollbar

/// What the scrollbar needs from a scrolling element: both kinds GPUI has fit in here.
pub trait Scrolls: Clone + 'static {
    fn offset(&self) -> Pixels;
    fn max_offset(&self) -> Pixels;
    fn viewport(&self) -> gpui::Bounds<Pixels>;
    fn set_offset(&self, offset: Pixels);
    fn drag(&self, _started: bool) {}
}

impl Scrolls for ListState {
    fn offset(&self) -> Pixels {
        -self.scroll_px_offset_for_scrollbar().y
    }
    fn max_offset(&self) -> Pixels {
        self.max_offset_for_scrollbar().y
    }
    fn viewport(&self) -> gpui::Bounds<Pixels> {
        self.viewport_bounds()
    }
    fn set_offset(&self, offset: Pixels) {
        self.set_offset_from_scrollbar(point(px(0.), -offset));
    }
    fn drag(&self, started: bool) {
        if started { self.scrollbar_drag_started() } else { self.scrollbar_drag_ended() }
    }
}

impl Scrolls for ScrollHandle {
    fn offset(&self) -> Pixels {
        -ScrollHandle::offset(self).y
    }
    fn max_offset(&self) -> Pixels {
        ScrollHandle::max_offset(self).y
    }
    fn viewport(&self) -> gpui::Bounds<Pixels> {
        self.bounds()
    }
    fn set_offset(&self, offset: Pixels) {
        let x = ScrollHandle::offset(self).x;
        ScrollHandle::set_offset(self, point(x, -offset));
    }
}

/// An overlay scrollbar. Put it next to the scrolling element inside a `.relative().group("scroll")` box.
#[derive(IntoElement)]
pub struct Scrollbar<S: Scrolls> {
    id: ElementId,
    target: S,
}

impl<S: Scrolls> Scrollbar<S> {
    pub fn new(id: impl Into<ElementId>, target: &S) -> Self {
        Self { id: id.into(), target: target.clone() }
    }
}

impl<S: Scrolls> RenderOnce for Scrollbar<S> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let view = window.current_view();
        // Pointer position and scroll offset when the thumb was grabbed.
        let grab = window.use_keyed_state((self.id.clone(), "grab"), cx, |_, _| None::<(Pixels, Pixels)>);
        let (height, max) = (self.target.viewport().size.height, self.target.max_offset());
        if height <= px(0.) || max <= px(1.) {
            return div().into_any_element();
        }
        let track = height - px(8.);
        let thumb = (track * (height / (height + max))).max(px(28.));
        let free = track - thumb;
        let top = px(4.) + free * (self.target.offset() / max).clamp(0., 1.);
        let grabbed = grab.read(cx).is_some();
        let target = self.target.clone();
        div()
            .id(self.id)
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(12.))
            .group("scrollbar")
            .child(
                div()
                    .absolute()
                    .top(top)
                    .right(px(3.))
                    .w(px(6.))
                    .h(thumb)
                    .rounded_full()
                    .bg(theme.text_3.opacity(if grabbed { 0.8 } else { 0. }))
                    .group_hover("scroll", move |style| style.bg(theme.text_3.opacity(0.45)))
                    .group_hover("scrollbar", move |style| style.bg(theme.text_3.opacity(0.8))),
            )
            .child(
                // Mouse listeners for the whole window, so a drag keeps working outside the thumb.
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        window.on_mouse_event({
                            let (grab, target) = (grab.clone(), target.clone());
                            move |event: &MouseDownEvent, phase, _, cx| {
                                if !phase.bubble() || event.button != MouseButton::Left || !bounds.contains(&event.position) {
                                    return;
                                }
                                let y = event.position.y - bounds.top();
                                if y < top || y > top + thumb {
                                    target.set_offset((max * ((y - px(4.) - thumb / 2.) / free)).clamp(px(0.), max));
                                }
                                target.drag(true);
                                let start = (event.position.y, target.offset());
                                grab.update(cx, |grab, _| *grab = Some(start));
                                cx.stop_propagation();
                                cx.notify(view);
                            }
                        });
                        window.on_mouse_event({
                            let (grab, target) = (grab.clone(), target.clone());
                            move |event: &MouseMoveEvent, _, _, cx| {
                                let Some((start_y, start_offset)) = *grab.read(cx) else { return };
                                if event.pressed_button != Some(MouseButton::Left) {
                                    return;
                                }
                                let moved = max * ((event.position.y - start_y) / free);
                                target.set_offset((start_offset + moved).clamp(px(0.), max));
                                cx.notify(view);
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            if grab.read(cx).is_some() {
                                target.drag(false);
                                grab.update(cx, |grab, _| *grab = None);
                                cx.notify(view);
                            }
                        });
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

// ------------------------------------------------------------------------------------ segments

/// A row of choices with a highlight that slides to the chosen one.
/// Every choice has its own width in design pixels, so the highlight knows where to go.
#[derive(IntoElement)]
pub struct Segments {
    id: ElementId,
    choices: Vec<(SharedString, f32)>,
    selected: usize,
    /// The name of the whole row, as the setting it belongs to says it.
    label: Option<SharedString>,
    on_change: Option<std::rc::Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>>,
}

impl Segments {
    pub fn new(id: impl Into<ElementId>, choices: &[(&'static str, f32)], selected: usize) -> Self {
        Self {
            id: id.into(),
            choices: choices.iter().map(|(label, width)| ((*label).into(), *width)).collect(),
            selected,
            label: None,
            on_change: None,
        }
    }
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Takes `cx.listener(|this, ix: &usize, window, cx| ..)`.
    pub fn on_change(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(f));
        self
    }
}

impl RenderOnce for Segments {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = *cx.theme();
        let selected = self.selected.min(self.choices.len().saturating_sub(1));
        let widths: Vec<f32> = self.choices.iter().map(|(_, width)| *width).collect();
        div()
            .id(self.id)
            .role(Role::RadioGroup)
            .when_some(self.label, |el, label| el.aria_label(label))
            .relative()
            .flex()
            .flex_none()
            // A well as dark as the window, 32 high with its edge, like a button.
            .h(u(BUTTON))
            .p(u(2.))
            .rounded(u(RADIUS))
            .bg(theme.window_bg)
            .border_1()
            .border_color(theme.surface_border)
            .child(
                div()
                    .absolute()
                    .top(u(2.))
                    .bottom(u(2.))
                    .rounded(u(RADIUS - 2.))
                    .bg(theme.thumb)
                    .shadow(vec![
                        BoxShadow {
                            color: gpui::black().opacity(if theme.dark { 0.4 } else { 0.12 }),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(2.),
                            spread_radius: px(0.),
                            inset: false,
                        },
                        highlight(&theme),
                    ])
                    .with_spring("highlight", SpringAnimation::new(SNAPPY).to(selected as f32), move |el, at| {
                        let (left, width) = between(&widths, at);
                        el.left(u(2. + left)).w(u(width))
                    }),
            )
            .children(self.choices.into_iter().enumerate().map(|(ix, (label, width))| {
                let on_change = self.on_change.clone();
                let on = ix == selected;
                div()
                    .id(("segment", ix))
                    .role(Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_selected(on)
                    .tab_index(0)
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(u(width))
                    .rounded(u(RADIUS - 2.))
                    .text_size(u(14.))
                    .line_height(u(20.))
                    .text_color(if on { theme.text } else { theme.text_quiet })
                    .cursor_pointer()
                    .hover(move |style| style.text_color(theme.text))
                    .focus_visible(focus_ring(&theme))
                    .child(label)
                    .when_some(on_change, |el, f| el.on_click(move |_, window, cx| f(&ix, window, cx)))
            }))
    }
}

/// The same for choices that stand `gap` apart, such as the tabs.
pub fn between_gaps(widths: &[f32], gap: f32, at: f32) -> (f32, f32) {
    let (left, width) = between(widths, at);
    (left + gap * at.clamp(-0.2, widths.len().saturating_sub(1) as f32), width)
}

/// Left edge and width at a position between two choices: 1.5 is half way from the second to the third.
fn between(widths: &[f32], at: f32) -> (f32, f32) {
    let last = widths.len().saturating_sub(1);
    let low = (at.max(0.) as usize).min(last);
    let t = (at - low as f32).clamp(-0.2, 1.);
    let left: f32 = widths.iter().take(low).sum();
    let (from, to) = (widths.get(low).copied().unwrap_or(0.), widths.get(low + 1).copied());
    (left + from * t, from + (to.unwrap_or(from) - from) * t)
}

#[cfg(test)]
mod tests {
    use super::between;

    #[test]
    fn the_highlight_travels_over_choices_of_different_width() {
        let widths = [60., 100., 80.];
        assert_eq!(between(&widths, 0.), (0., 60.));
        assert_eq!(between(&widths, 0.5), (30., 80.));
        assert_eq!(between(&widths, 1.), (60., 100.));
        assert_eq!(between(&widths, 2.), (160., 80.));
        assert_eq!(between(&[], 0.), (0., 0.));
    }
}
