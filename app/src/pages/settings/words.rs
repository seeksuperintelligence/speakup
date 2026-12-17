//! "My words": names that must be spelled right, and what to write for something that was said. The row
//! shows how many there are, and opens the editor in place below it.

use super::{reveal, value};
use crate::{
    assets::Icon,
    pages::setting,
    state,
    text_input::{Changed, TextInput},
    theme::{ActiveTheme, RADIUS, u},
    widgets::{Button, ButtonKind, focus_ring},
};
use gpui::{App, Context, Div, Entity, Focusable, IntoElement, Render, Role, ScrollHandle, SharedString, Subscription, Window, div, prelude::*};
use speakup_core::{Replacement, Settings};

/// A line with a text field in it.
const LINE: f32 = 40.;

pub struct WordsEditor {
    open: bool,
    /// Just opened: the page scrolls to show it.
    reveal: bool,
    scroll: ScrollHandle,
    word: Entity<TextInput>,
    said: Entity<TextInput>,
    write: Entity<TextInput>,
    _subs: [Subscription; 4],
}

impl WordsEditor {
    pub fn new(scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let word = cx.new(|cx| TextInput::new("Add a name or a term", window, cx));
        let said = cx.new(|cx| TextInput::new("my email", window, cx));
        let write = cx.new(|cx| TextInput::new("me@example.com", window, cx));
        // The Add buttons come and go with the text.
        let _subs = [
            cx.subscribe(&word, |_, _, _: &Changed, cx| cx.notify()),
            cx.subscribe(&said, |_, _, _: &Changed, cx| cx.notify()),
            cx.subscribe(&write, |_, _, _: &Changed, cx| cx.notify()),
            cx.observe(&state::state(cx), |_, _, cx| cx.notify()),
        ];
        Self { open: false, reveal: false, scroll, word, said, write, _subs }
    }

    fn add_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.word.read(cx).text().to_string();
        state::change(cx, |settings| add_words(settings, &typed));
        clear(&self.word, window, cx);
    }

    fn add_pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (said, write) = (tidy(self.said.read(cx).text()), tidy(self.write.read(cx).text()));
        let missing = if said.is_empty() { &self.said } else { &self.write };
        if said.is_empty() || write.is_empty() {
            let focus = missing.focus_handle(cx);
            return window.focus(&focus, cx);
        }
        state::change(cx, |settings| add_pair(settings, said, write));
        clear(&self.said, window, cx);
        clear(&self.write, window, cx);
        let focus = self.said.focus_handle(cx);
        window.focus(&focus, cx);
    }
}

fn clear(input: &Entity<TextInput>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.set_text("", window, cx));
}

/// One space between words, none around them.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Several at once work too, with commas between them. A word that is there already gets the new spelling.
fn add_words(settings: &mut Settings, typed: &str) {
    for word in typed.split([',', ';']).map(tidy).filter(|word| !word.is_empty()) {
        match settings.words.iter_mut().find(|w| w.to_lowercase() == word.to_lowercase()) {
            Some(same) => *same = word,
            None => settings.words.push(word),
        }
    }
}

/// The same words cannot mean two things, so the newer one wins.
fn add_pair(settings: &mut Settings, said: String, write: String) {
    match settings.replacements.iter_mut().find(|r| r.said.to_lowercase() == said.to_lowercase()) {
        Some(same) => *same = Replacement { said, write },
        None => settings.replacements.push(Replacement { said, write }),
    }
}

/// The box around a text field.
fn field(input: &Entity<TextInput>, window: &Window, cx: &App) -> Div {
    let theme = *cx.theme();
    let focused = input.read(cx).is_focused(window);
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(u(30.))
        .px(u(10.))
        .rounded(u(RADIUS))
        .border_1()
        .border_color(if focused { theme.accent } else { theme.fill_2.opacity(0.) })
        .bg(theme.fill_2)
        .child(input.clone())
}

impl Render for WordsEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let settings = state::state(cx).read(cx).settings.clone();
        let quiet = |text: &'static str| div().flex_none().text_color(theme.text_3).child(text);
        let adding_word = !self.word.read(cx).text().trim().is_empty();
        let adding_pair = !self.said.read(cx).text().is_empty() || !self.write.read(cx).text().is_empty();
        let line = || div().flex().items_center().gap(u(8.)).min_h(u(LINE));
        let count = settings.words.len() + settings.replacements.len();
        let count: SharedString = if count == 0 { "None".into() } else { count.to_string().into() };
        let row = setting(
            "My words",
            div()
                .id("my-words")
                .role(Role::Button)
                .aria_label(SharedString::from(format!("My words, {count}")))
                .aria_expanded(self.open)
                .tab_index(0)
                .flex()
                .rounded(u(6.))
                .cursor_pointer()
                .focus_visible(focus_ring(&theme))
                .child(value(count, if self.open { Icon::ChevronDown } else { Icon::ChevronRight }, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open = !this.open;
                    this.reveal = this.open;
                    if this.open {
                        let focus = this.word.focus_handle(cx);
                        window.focus(&focus, cx);
                    }
                    cx.notify();
                })),
        );
        if !self.open {
            return div().child(row);
        }

        let words = settings.words.iter().enumerate().map(|(ix, word)| {
            let gone = word.clone();
            div()
                .flex()
                .items_center()
                .max_w_full()
                .h(u(28.))
                .pl(u(10.))
                .rounded(u(8.))
                .bg(theme.fill_2)
                .child(div().min_w_0().truncate().child(word.clone()))
                .child(
                    Button::new(("remove-word", ix))
                        .kind(ButtonKind::Quiet)
                        .icon(Icon::Close)
                        .width(26.)
                        .tip(format!("Remove {word}"), None)
                        .on_click(move |_, _, cx| state::change(cx, |s| s.words.retain(|w| *w != gone))),
                )
        });
        let pairs = settings.replacements.iter().enumerate().map(|(ix, pair)| {
            let gone = pair.clone();
            line()
                .min_h(u(32.))
                .child(quiet("When I say"))
                .child(div().min_w_0().truncate().child(pair.said.clone()))
                .child(quiet("write"))
                .child(div().flex_1().min_w_0().truncate().child(pair.write.clone()))
                .child(
                    Button::new(("remove-pair", ix))
                        .kind(ButtonKind::Quiet)
                        .icon(Icon::Close)
                        .tip("Remove", None)
                        .on_click(move |_, _, cx| state::change(cx, |s| s.replacements.retain(|r| *r != gone))),
                )
        });

        let reveal = std::mem::take(&mut self.reveal).then(|| reveal(self.scroll.clone()));
        let editor = div()
            .relative()
            .children(reveal)
            .flex()
            .flex_col()
            .pb(u(8.))
            .when(!settings.words.is_empty(), |el| el.child(div().flex().flex_wrap().gap(u(6.)).pb(u(6.)).children(words)))
            .child(
                line()
                    .child(field(&self.word, window, cx))
                    .when(adding_word, |el| {
                        el.child(
                            Button::new("add-word")
                                .label("Add")
                                .on_click(cx.listener(|this, _, window, cx| this.add_word(window, cx))),
                        )
                    })
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" {
                            this.add_word(window, cx);
                        }
                    })),
            )
            .children(pairs)
            .child(
                line()
                    .child(quiet("When I say"))
                    .child(field(&self.said, window, cx).flex_none().w(u(110.)))
                    .child(quiet("write"))
                    .child(field(&self.write, window, cx))
                    .when(adding_pair, |el| {
                        el.child(
                            Button::new("add-pair")
                                .label("Add")
                                .on_click(cx.listener(|this, _, window, cx| this.add_pair(window, cx))),
                        )
                    })
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "enter" {
                            this.add_pair(window, cx);
                        }
                    })),
            );
        div().child(row).child(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_tidied_and_never_twice() {
        let mut settings = Settings::default();
        add_words(&mut settings, "  Priya   Nair, Ghostty ;, gpui");
        add_words(&mut settings, "GPUI");
        assert_eq!(settings.words, ["Priya Nair", "Ghostty", "GPUI"]);
    }

    #[test]
    fn the_newer_replacement_wins() {
        let mut settings = Settings::default();
        add_pair(&mut settings, "my mail".into(), "a@example.com".into());
        add_pair(&mut settings, "My mail".into(), "b@example.com".into());
        assert_eq!(settings.replacements, [Replacement { said: "My mail".into(), write: "b@example.com".into() }]);
    }
}
