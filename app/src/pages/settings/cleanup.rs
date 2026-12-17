//! One sentence that shows what each level of cleanup does, set like the user's own words.

use crate::theme::{ActiveTheme, Theme, u};
use gpui::{App, HighlightStyle, IntoElement, StrikethroughStyle, StyledText, div, prelude::*, px};
use speakup_core::Cleanup;
use std::ops::Range;

/// The words as they were said, and the lowest level that takes each piece away.
const SAID: &[(&str, Option<Cleanup>)] = &[
    ("um", Some(Cleanup::Light)),
    (" I ", None),
    ("I", Some(Cleanup::Light)),
    (" will be there at ten", None),
    (", you know,", Some(Cleanup::Full)),
    (" with the notes.", None),
];

/// The whole sentence with the parts this level removes.
fn marked(level: Cleanup) -> (String, Vec<Range<usize>>) {
    let (mut text, mut removed) = (String::new(), Vec::new());
    for (piece, from) in SAID {
        let start = text.len();
        text.push_str(piece);
        if from.is_some_and(|from| level as u8 >= from as u8) {
            removed.push(start..text.len());
        }
    }
    (text, removed)
}

pub fn sample(level: Cleanup, cx: &App) -> impl IntoElement + use<> {
    let theme: Theme = *cx.theme();
    let (text, removed) = marked(level);
    let gone = HighlightStyle {
        color: Some(theme.text_3),
        strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: Some(theme.text_3) }),
        ..Default::default()
    };
    div()
        .font_family(crate::theme::FONT)
        .text_size(u(16.))
        .line_height(u(24.))
        .child(StyledText::new(text).with_highlights(removed.into_iter().map(|range| (range, gone))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(level: Cleanup) -> String {
        let (mut text, removed) = marked(level);
        removed.into_iter().rev().for_each(|range| text.replace_range(range, ""));
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_sample_keeps_every_real_word() {
        assert_eq!(kept(Cleanup::Off), "um I I will be there at ten, you know, with the notes.");
        assert_eq!(kept(Cleanup::Light), "I will be there at ten, you know, with the notes.");
        assert_eq!(kept(Cleanup::Full), "I will be there at ten with the notes.");
    }
}
