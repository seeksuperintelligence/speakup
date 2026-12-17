//! The pages of the window. Each one is a view that watches `State`, drawn inside the main panel.
//! A page is its title line and a body of groups: a grey label over a box of rows.

pub mod history;
pub mod models;
pub mod settings;

use crate::{
    assets::{Icon, icon},
    theme::{ActiveTheme, MEDIUM, PANEL_RADIUS, PANEL_SIDE, PANEL_TOP, ROW, TITLE, TITLE_BELOW, u},
    widgets::{focus_ring, surface, tip},
};
use gpui::{AnyElement, App, Div, ElementId, FontWeight, SharedString, Stateful, div, prelude::*, px};

/// A whole page that scrolls: the title line, then `content`, which scrolls under it inside the panel.
/// For a page that scrolls in its own way (a list, a tracked scroll handle) use `titled` and `scroller`.
pub fn page(id: impl Into<ElementId>, title: impl Into<SharedString>, content: impl IntoElement, cx: &App) -> Div {
    titled(title, None, div().relative().size_full().child(scroller(id, content)).children(fades(cx)), cx)
}

/// The title of a page, 20/26 semibold, with `right` (such as the search field) at the end of its line,
/// and `body` filling the rest of the panel. The body is `relative`, for fades and scroll bars.
pub fn titled(title: impl Into<SharedString>, right: Option<AnyElement>, body: impl IntoElement, cx: &App) -> Div {
    let theme = *cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(u(16.))
                .h(u(TITLE))
                .mt(u(PANEL_TOP))
                // The fade under the title takes the rest of the room below it.
                .mb(u(TITLE_BELOW - FADE))
                .px(u(PANEL_SIDE))
                .child(
                    div()
                        .text_size(u(20.))
                        .line_height(u(TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .truncate()
                        .child(title.into()),
                )
                .children(right.map(|right| div().flex().flex_none().items_center().child(right))),
        )
        .child(div().relative().flex_1().min_h_0().child(body))
}

/// The scrolling part of a page: `content` 24 from the panel's sides, with room at the top and the bottom
/// for the fades. Add `.track_scroll(..)` to follow or move the scroll position.
pub fn scroller(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    div().id(id).size_full().overflow_y_scroll().child(inset(div().pt(u(FADE)).pb(u(PANEL_SIDE)).child(content)))
}

/// Content 24 from the panel's sides, for a page that scrolls in its own way, such as one row of a list.
pub fn inset(content: impl IntoElement) -> Div {
    div().w_full().px(u(PANEL_SIDE)).child(div().w_full().min_w_0().child(content))
}

/// Content scrolls under the title line and ends at the panel's bottom; both edges fade into the panel,
/// so that a row cut there reads as "more". At rest only the empty room of `scroller` lies under them.
pub const FADE: f32 = 12.;

/// The two fades over a scrolling body: put them into its `relative` parent with `.children(fades(cx))`.
/// They stay clear of the panel's round corners.
pub fn fades(cx: &App) -> [Div; 2] {
    let bg = cx.theme().bg;
    let edge = |el: Div| el.absolute().left(u(PANEL_RADIUS)).right(u(PANEL_RADIUS)).h(u(FADE));
    let gradient = |angle| gpui::linear_gradient(angle, gpui::linear_color_stop(bg.opacity(0.), 0.), gpui::linear_color_stop(bg, 1.));
    [edge(div()).top_0().bg(gradient(0.)), edge(div()).bottom_0().bg(gradient(180.))]
}

/// The quiet label of a group, 13/18 in `text_3`, 4 in from the box's edge: "Dictation", "Today".
pub fn heading(title: impl Into<SharedString>, cx: &App) -> Div {
    div().pl(u(4.)).text_size(u(13.)).line_height(u(18.)).text_color(cx.theme().text_3).child(title.into())
}

/// A group: its label, 8 above a box with `rows` and lines between them, and 20 below the box.
pub fn group(title: impl Into<SharedString>, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    div().flex().flex_col().pb(u(20.)).child(heading(title, cx).pb(u(8.))).child(lines(surface(cx), rows, cx))
}

/// `rows` in `container`, one under the other, with a 1 px line between two. The line lies over the top
/// of the row below, so a 48 row stays 48 apart from the next, as in the design.
pub fn lines(container: Div, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let line = cx.theme().line;
    container.flex().flex_col().children(rows.into_iter().enumerate().map(|(ix, row)| {
        div().relative().child(row).when(ix > 0, |el| el.child(div().absolute().top_0().left_0().right_0().h(px(1.)).bg(line)))
    }))
}

/// One setting in a box: its name left, its control right, 48 high, 16 in on the left and 14 on the right.
pub fn setting(name: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(u(16.))
        .h(u(ROW))
        .pl(u(16.))
        .pr(u(14.))
        .child(div().flex_none().child(name.into()))
        .child(div().flex().items_center().justify_end().min_w_0().child(control))
}

/// A small icon that does something, with a 28 square to hit and a tooltip. `size` is the icon's own size.
/// Add `.on_click(..)`.
pub fn icon_button(id: impl Into<ElementId>, name: Icon, size: f32, tooltip: &'static str, cx: &App) -> Stateful<Div> {
    untipped_icon_button(id, name, size, tooltip, cx).tooltip(tip(tooltip, None))
}

/// `icon_button` for a tooltip of its own: add `.tooltip(..)`.
pub fn untipped_icon_button(id: impl Into<ElementId>, name: Icon, size: f32, label: &'static str, cx: &App) -> Stateful<Div> {
    let theme = *cx.theme();
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(28.))
        .rounded(u(6.))
        .group("icon-button")
        .cursor_pointer()
        .active(move |style| style.opacity(0.7))
        .focus_visible(focus_ring(&theme))
        .child(
            icon(name, size)
                .text_color(theme.text_3)
                .group_hover("icon-button", move |style| style.text_color(theme.text)),
        )
}

/// Body text in the medium weight, for names and labels.
pub fn label(text: impl Into<SharedString>) -> Div {
    div().font_weight(MEDIUM).child(text.into())
}

/// "477 MB", "1.4 GB".
pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 999.5 { format!("{mb:.0} MB") } else { format!("{:.1} GB", mb / 1e3) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_read_like_in_finder() {
        assert_eq!(super::size(476_987_432), "477 MB");
        assert_eq!(super::size(999_600_000), "1.0 GB");
        assert_eq!(super::size(1_440_000_000), "1.4 GB");
        assert_eq!(super::size(0), "0 MB");
    }
}
