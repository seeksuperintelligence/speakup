//! The pages of the window. Each one is a view that watches `State`.

pub mod history;
pub mod models;
pub mod settings;

use crate::{
    assets::{Icon, icon},
    theme::{ActiveTheme, COLUMN, COLUMN_SIDE, CONTENT_TOP, MEDIUM, ROW, TOP, u},
    widgets::{focus_ring, tip},
};
use gpui::{App, Div, ElementId, SharedString, Stateful, div, prelude::*};

/// A whole page: one column, at most `COLUMN` wide and centred, that scrolls between the top strip and
/// the footer. Add `.track_scroll(..)` to the result to follow or move the scroll position.
pub fn page(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    div().id(id).size_full().overflow_y_scroll().child(column(div().pt(u(CONTENT_TOP - TOP)).pb(u(FADE)).child(content)))
}

/// The bottom of a scrolling page fades into the background, so that a row cut by the footer reads as
/// "more below". At the very end only the page's empty bottom lies under it.
pub const FADE: f32 = 16.;

/// Lay it over the bottom of a page, in a `relative` parent.
pub fn fade(cx: &App) -> Div {
    let bg = cx.theme().bg;
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(u(FADE))
        .bg(gpui::linear_gradient(180., gpui::linear_color_stop(bg.opacity(0.), 0.), gpui::linear_color_stop(bg, 1.)))
}

/// The centred column alone, for a page that scrolls in its own way (such as a long list): full width,
/// with `content` `COLUMN` wide at most and at least `COLUMN_SIDE` from the window's edges.
pub fn column(content: impl IntoElement) -> Div {
    div()
        .w_full()
        .flex()
        .justify_center()
        .px(u(COLUMN_SIDE))
        .child(div().w_full().max_w(u(COLUMN)).min_w_0().child(content))
}

/// The quiet heading of a group, 13/18 in `text_3`: "Speech model", "Today".
pub fn group(title: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(u(13.)).line_height(u(18.)).text_color(cx.theme().text_3).child(title.into())
}

/// One setting: its name left in the medium weight, its control right, 48 high.
pub fn setting(name: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(u(16.))
        .h(u(ROW))
        .child(label(name).flex_none())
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
