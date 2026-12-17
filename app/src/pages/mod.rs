//! The pages of the window. Each one is a view that watches `State`.

pub mod history;
pub mod models;
pub mod settings;
pub mod welcome;

use crate::theme::{AXIS_GAP, ActiveTheme, MARGIN_WIDTH, MEDIUM, PAGE_LEFT, PAGE_RIGHT, u};
use gpui::{App, Div, FontWeight, SharedString, div, prelude::*};

/// One line of a page: the margin column, then the content. Everything on every page sits on this axis.
pub fn row(margin: impl IntoElement, content: impl IntoElement) -> Div {
    div()
        .flex()
        .gap(u(AXIS_GAP))
        .pl(u(PAGE_LEFT))
        .pr(u(PAGE_RIGHT))
        .child(div().flex_none().w(u(MARGIN_WIDTH)).child(margin))
        .child(div().flex_1().min_w_0().child(content))
}

/// The top of a page: its name in the margin, something useful next to it.
pub fn header(title: &'static str, content: impl IntoElement) -> Div {
    let title = div().text_size(u(20.)).line_height(u(26.)).font_weight(FontWeight::SEMIBOLD).child(title);
    row(title, content).flex_none().h(u(56.)).items_center()
}

/// The quiet heading of a group.
pub fn group(title: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(u(14.))
        .line_height(u(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().text_3)
        .child(title.into())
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
