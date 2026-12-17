//! The two kinds of card: the large one with the model in use, and the small ones of the grid.

use super::{Doing, HERO, ModelsPage, Shown, even_digits, once, words};
use crate::{
    assets::{Icon, icon},
    pages::{icon_button, size},
    state::{self, Command},
    theme::{ActiveTheme, BOX_RADIUS, BUTTON, MEDIUM, RADIUS, Theme, u},
    widgets::{Button, ButtonKind, Progress, raised, tip},
};
use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, Div, FontWeight, HighlightStyle, Hsla, IntoElement, KeyDownEvent, Role, SharedString, Stateful,
    StyledText, div, point, prelude::*, px, relative, rgb,
};

/// The large card on top: name, sentence, the link and the tag; under a line, three cells.
pub fn hero(shown: Shown, cx: &mut Context<ModelsPage>) -> AnyElement {
    let theme = *cx.theme();
    let (info, doing) = (shown.info, shown.doing);
    let failed = matches!(doing, Doing::Retry | Doing::Broken | Doing::NoRoom);
    let line = shown.note.clone().unwrap_or_else(|| info.about.into());
    let bar = matches!(doing, Doing::Loading | Doing::Paused | Doing::Checking).then(|| bar(&shown, &theme));
    let cell = |value: String, name: &'static str, first: bool| {
        // A third each, with the line and the room after it inside the third, like the design's grid.
        div()
            .flex_none()
            .w(relative(1. / 3.))
            .min_w_0()
            .when(!first, |el| el.border_l_1().border_color(theme.panel_border).pl(u(18.)))
            .child(div().text_size(u(17.)).line_height(u(24.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.text).truncate().child(value))
            // The design's label is 13 text on a 15/20 line, so its line is 20 high and it sits a little low on it.
            .child(div().h(u(20.)).pt(u(2.)).text_size(u(13.)).line_height(u(18.)).text_color(theme.text_quiet).child(name))
    };
    let (languages, languages_name) = words::languages(info);

    // The bin comes and goes with the pointer, so it takes no room: it hangs left of the link, and the
    // link and the tag never move.
    let bin = bin(&shown, cx);
    let binned = bin.is_some();
    let right = div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(14.))
        .children(bin.map(|bin| div().absolute().top_0().bottom_0().right(relative(1.)).mr(u(14.)).flex().items_center().child(bin)))
        .child(link(info.id, &theme))
        .child(div().flex().items_center().gap(u(6.)).children(actions(&shown, Size::Large, &theme, cx)));
    let top = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Long words end before the bin rather than under it.
                .when(binned, |el| el.pr(u(BUTTON + 14.)))
                .child(div().text_size(u(20.)).line_height(u(26.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.text).truncate().child(info.name))
                .child(
                    div()
                        .id("line")
                        .when(failed, |el| el.tooltip(tip(line.clone(), None)))
                        .text_color(theme.text_quiet)
                        .font_features(even_digits())
                        .truncate()
                        .child(line),
                ),
        )
        .child(right);
    // The line under the top part becomes the bar while the model downloads.
    let divider = div()
        .relative()
        .mt(u(16.))
        .h(px(1.))
        .bg(theme.panel_border)
        .children(bar.map(|bar| div().absolute().left_0().right_0().top(px(-1.5)).child(bar)));
    let cells = div()
        .flex()
        .pt(u(14.))
        .font_features(even_digits())
        .child(cell(words::accuracy(info), "Accuracy", true))
        .child(cell(size(info.bytes), "Size", false))
        .child(cell(languages, languages_name, false));

    let lit = shown.in_use;
    let shadow = if lit { ring(&theme) } else { raised(&theme) };
    frame(&shown, cx)
        .h(u(HERO))
        .pt(u(18.))
        .pb(u(18.))
        .pl(u(20.))
        .pr(u(18.))
        .rounded(u(BOX_RADIUS))
        .border_1()
        .border_color(if lit { theme.accent_fill.opacity(0.5) } else { theme.surface_border })
        .map(|el| {
            if theme.dark && lit {
                el.bg(gpui::linear_gradient(180., gpui::linear_color_stop(rgb(0x202024), 0.), gpui::linear_color_stop(rgb(0x1a1a1d), 1.)))
            } else {
                el.bg(theme.surface)
            }
        })
        .shadow(shadow)
        .child(top)
        .child(divider)
        .child(cells)
        .into_any_element()
}

/// A small card of the grid: name and arrow, one line, and at the bottom what can be done with it.
pub fn card(shown: Shown, height: f32, narrow: bool, cx: &mut Context<ModelsPage>) -> AnyElement {
    let theme = *cx.theme();
    let info = shown.info;
    let id = info.id;
    let hover: Hsla = if theme.dark { rgb(0x1f1f23).into() } else { rgb(0xfcfcfd).into() };
    let top = div()
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(div().flex_1().min_w_0().text_size(u(16.)).line_height(u(22.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.text).truncate().child(info.name))
                // The row is 24 high, as the design's 24 link box makes it; the 28 square to hit reaches 2
                // above and below.
                .child(
                    icon_button("page", Icon::ArrowOut, 14., "Open on Hugging Face", cx)
                        .my(u(-2.))
                        // The design's 24 box ends at the padding; this 28 one has the same middle.
                        .mr(u(-2.))
                        .on_click(once(move |_, _, cx| state::act(Command::OpenPage(id), cx))),
                ),
        )
        .child(div().mt(u(2.)).text_size(u(13.)).line_height(u(18.)).text_color(theme.text_quiet).line_clamp(2).child(info.about));

    frame(&shown, cx)
        .h(u(height))
        .pt(u(16.))
        .pb(u(16.))
        .pl(u(18.))
        .pr(u(16.))
        .flex()
        .flex_col()
        .justify_between()
        .rounded(u(BOX_RADIUS))
        .border_1()
        .border_color(theme.surface_border)
        .bg(theme.surface)
        .shadow(raised(&theme))
        .hover(move |style| style.bg(hover))
        .child(top)
        .child(bottom(&shown, narrow, &theme, cx))
        .into_any_element()
}

/// The part every card shares: it knows the pointer and the keyboard, and Esc takes back a question.
fn frame(shown: &Shown, cx: &mut Context<ModelsPage>) -> Stateful<Div> {
    let id = shown.info.id;
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(shown.info.name)
        .when_some(words::told(shown), |el, told| el.aria_description(told))
        .track_focus(&shown.focus)
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .text_size(u(15.))
        .line_height(u(20.))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.hover(id, *hovered, cx)))
        .when(shown.doing == Doing::Asking, |el| {
            el.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.ask(None, cx);
                    cx.stop_propagation();
                }
            }))
        })
}

/// The bottom of a small card. It is always the same height, so the card never moves.
fn bottom(shown: &Shown, narrow: bool, theme: &Theme, cx: &mut Context<ModelsPage>) -> AnyElement {
    let info = shown.info;
    let note = shown.note.clone().unwrap_or_default();
    let quiet = |text: SharedString| div().text_color(theme.text_quiet).truncate().child(text);
    let accurate = || {
        let number = words::accuracy(info);
        let bold = HighlightStyle { font_weight: Some(MEDIUM), color: Some(theme.text), ..Default::default() };
        let len = number.len();
        div().text_color(theme.text_quiet).truncate().child(StyledText::new(format!("{number} accurate")).with_highlights([(0..len, bold)]))
    };
    let left: Div = match shown.doing {
        Doing::Loading | Doing::Paused | Doing::Checking => {
            let row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(u(10.))
                .h(u(BUTTON))
                .mb(u(8.))
                // In the smallest window the time left can be cut short, so all of it is in a tooltip too.
                .child(quiet(note.clone().into()).id("note").min_w_0().font_features(even_digits()).tooltip(tip(note, None)))
                .child(div().flex().flex_none().gap(u(6.)).children(actions(shown, Size::Small { narrow }, theme, cx)));
            return div().text_size(u(13.)).line_height(u(18.)).child(row).child(bar(shown, theme)).into_any_element();
        }
        Doing::Retry | Doing::Broken => div()
            .child(div().id("why").text_color(theme.text).font_weight(MEDIUM).truncate().tooltip(tip(note.clone(), None)).child(note))
            .child(quiet(size(info.bytes).into())),
        Doing::Asking => div().child(div().text_color(theme.text).font_weight(MEDIUM).child("Delete it?")).child(quiet(format!("Frees {}", size(info.bytes)).into())),
        Doing::NoRoom => div().child(accurate()).child(quiet(note.into())),
        _ => div().child(accurate()).child(quiet(size(info.bytes).into())),
    };
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(u(10.))
        .text_size(u(13.))
        .line_height(u(18.))
        .font_features(even_digits())
        .child(left.flex_1().min_w_0())
        .child(div().flex().flex_none().items_center().gap(u(6.)).children(bin(shown, cx)).children(actions(shown, Size::Small { narrow }, theme, cx)))
        .into_any_element()
}

/// The buttons of a card for its state. Each keeps its id in every state, so the keyboard focus stays
/// on it while it changes.
/// Which card the buttons are for.
#[derive(Clone, Copy, PartialEq)]
enum Size {
    Large,
    /// `narrow`: the window is so small that Download goes without its icon.
    Small { narrow: bool },
}

fn actions(shown: &Shown, card: Size, theme: &Theme, cx: &mut Context<ModelsPage>) -> Vec<AnyElement> {
    let id = shown.info.id;
    let send = |command: Command| once(move |_, _, cx| state::act(command.clone(), cx));
    let pause = |paused: bool| {
        let (name, glyph, command) = if paused { ("Resume", Icon::Resume, Command::Download(id)) } else { ("Pause", Icon::Pause, Command::Pause(id)) };
        Button::new("pause").icon(glyph).tip(name, None).on_click(send(command)).into_any_element()
    };
    let cancel = || Button::new("cancel").icon(Icon::Close).tip("Cancel download", None).on_click(send(Command::CancelDownload(id))).into_any_element();
    let retry = |command| Button::new("action").icon(Icon::Retry).label("Try again").on_click(send(command)).into_any_element();
    match shown.doing {
        // The one blue button of the app: the first model, before there is any.
        Doing::Get => {
            let kind = if card == Size::Large { ButtonKind::Primary } else { ButtonKind::Plain };
            let button = Button::new("action").kind(kind).label("Download").on_click(send(Command::Download(id)));
            let button = if card == (Size::Small { narrow: true }) { button } else { button.icon(Icon::Download) };
            vec![button.into_any_element()]
        }
        Doing::NoRoom => vec![no_room(card == Size::Large, theme)],
        Doing::Loading => vec![pause(false), cancel()],
        Doing::Paused => vec![pause(true), cancel()],
        Doing::Checking if card == Size::Large => vec![tag("Checking", None, theme)],
        Doing::Checking => Vec::new(),
        Doing::Retry => vec![retry(Command::Download(id))],
        Doing::Broken => vec![retry(Command::Use(id))],
        Doing::Here => vec![Button::new("action").label("Use").on_click(send(Command::Use(id))).into_any_element()],
        Doing::Starting => vec![tag("Loading", None, theme)],
        Doing::InUse => vec![tag("In use", Some(Icon::Check), theme)],
        Doing::Asking => {
            let focus = shown.focus.clone();
            let keep = Button::new("keep")
                .kind(ButtonKind::Quiet)
                .icon(Icon::Close)
                .tip("Keep it", None)
                .on_click(once(cx.listener(|this, _: &ClickEvent, _, cx| this.ask(None, cx))));
            let delete = Button::new("action").label("Delete").on_click(once(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.ask(None, cx);
                // The card goes back to Download, so the focus stays in it rather than getting lost.
                window.focus(&focus, cx);
                state::act(Command::Remove(id), cx);
            })));
            vec![keep.into_any_element(), delete.into_any_element()]
        }
    }
}

/// The bin, for a model on this Mac, while the pointer or the keyboard is in its card.
fn bin(shown: &Shown, cx: &mut Context<ModelsPage>) -> Option<AnyElement> {
    if !shown.hovered || !shown.doing.deletable() {
        return None;
    }
    let (id, focus) = (shown.info.id, shown.focus.clone());
    let button = Button::new("bin").kind(ButtonKind::Quiet).icon(Icon::Trash).tip("Delete", None).on_click(once(cx.listener(
        move |this, _: &ClickEvent, window, cx| {
            this.ask(Some(id), cx);
            // So that Esc reaches the card, also after a click.
            window.focus(&focus, cx);
        },
    )));
    Some(button.into_any_element())
}

/// "Hugging Face" and the arrow, in the large card.
fn link(id: &'static str, theme: &Theme) -> Stateful<Div> {
    let (rest, hover) = (theme.text_3, theme.text);
    div()
        .id("page")
        .role(Role::Link)
        .aria_label("Open on Hugging Face")
        .tab_index(0)
        .group("link")
        .flex()
        .items_center()
        .gap(u(4.))
        .h(u(24.))
        .text_size(u(13.))
        .text_color(rest)
        .cursor_pointer()
        .hover(move |style| style.text_color(hover))
        .tooltip(tip("Open on Hugging Face", None))
        .on_click(once(move |_, _, cx| state::act(Command::OpenPage(id), cx)))
        .child("Hugging Face")
        .child(icon(Icon::ArrowOut, 14.).text_color(rest).group_hover("link", move |style| style.text_color(hover)))
}

/// A small label that says what the model is doing: blue "In use", or quiet "Loading".
fn tag(text: &'static str, glyph: Option<Icon>, theme: &Theme) -> AnyElement {
    let (bg, color) = if glyph.is_some() { (theme.accent_fill.opacity(0.15), theme.accent_text) } else { (theme.fill_2, theme.text_2) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .h(u(26.))
        .px(u(10.))
        .rounded(u(8.))
        .bg(bg)
        .text_size(u(13.))
        .font_weight(MEDIUM)
        .text_color(color)
        .children(glyph.map(|glyph| icon(glyph, 13.).text_color(color)))
        .child(text)
        .into_any_element()
}

/// Download, greyed: the disk has too little room. In a small card it is only the icon, so that the
/// space that is missing fits beside it.
fn no_room(label: bool, theme: &Theme) -> AnyElement {
    div()
        .id("action")
        .role(Role::Button)
        .aria_label("Download, not enough space")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(u(7.))
        .h(u(BUTTON))
        .map(|el| if label { el.px(u(14.)) } else { el.w(u(BUTTON)) })
        .rounded(u(RADIUS))
        .border_1()
        .border_color(theme.surface_border)
        .text_size(u(14.))
        .font_weight(MEDIUM)
        .text_color(theme.text_3)
        .tooltip(tip("Not enough space", None))
        .child(icon(Icon::Download, 16.).text_color(theme.text_3))
        .when(label, |el| el.child("Download"))
        .into_any_element()
}

/// The 4 px bar of a download: blue while it arrives, grey while it waits or is checked.
fn bar(shown: &Shown, theme: &Theme) -> AnyElement {
    let arriving = matches!(shown.model, speakup_core::ModelState::Downloading { .. });
    let color: Hsla = if arriving { theme.accent } else { theme.rest };
    Progress::new("bar", words::fraction(shown.info, &shown.model)).color(color).into_any_element()
}

/// The blue edge of the model in use: a 3 px ring of blue at 12% around it, and the top highlight.
fn ring(theme: &Theme) -> Vec<BoxShadow> {
    let edge = |color, spread: f32, inset, y: f32| BoxShadow { color, offset: point(px(0.), px(y)), blur_radius: px(0.), spread_radius: px(spread), inset };
    vec![edge(gpui::white().opacity(if theme.dark { 0.05 } else { 0. }), 0., true, 1.), edge(theme.accent_fill.opacity(0.12), 3., false, 0.)]
}
