//! The History page: everything that was said, newest first.
//!
//! The words themselves stay in `State`. This page only keeps which rows there are (`rows`) and what is
//! selected, and the list builds just the rows that are on screen.

mod entry;
mod find;
mod footer;
mod when;

use crate::{
    assets::{Icon, icon},
    pages::{group, header, row},
    state::{self, Command, State},
    text_input::{self, Changed, TextInput},
    theme::{ActiveTheme, RADIUS, u},
    widgets::Scrollbar,
};
use find::Query;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyDownEvent, ListAlignment, ListOffset,
    ListState, Render, Role, SharedString, Subscription, Task, Window, div, linear_color_stop, linear_gradient, list,
    prelude::*, px,
};
use speakup_core::{Keep, Trigger};
use std::{collections::{HashMap, HashSet}, time::Duration};
use when::Local;

/// One line of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    /// The heading of a day, by its number.
    Day(Local),
    /// The place in `State::history`, and the id.
    Entry(usize, u64),
    /// Everything after this line goes when fewer are kept.
    Cut(usize),
}

impl Row {
    /// The same line as before, even if its number in the history changed.
    fn same(&self, other: &Row) -> bool {
        match (self, other) {
            (Row::Day(a), Row::Day(b)) => a.day == b.day,
            (Row::Entry(_, a), Row::Entry(_, b)) => a == b,
            (Row::Cut(_), Row::Cut(_)) => true,
            _ => false,
        }
    }
}

/// What the footer asks before it happens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asking {
    Nothing,
    /// Keep only this many.
    Fewer(u32),
    DeleteAll,
}

/// What is known about an entry without its words.
#[derive(Clone, Copy, PartialEq)]
struct Known {
    id: u64,
    at: i64,
    bytes: usize,
}

pub struct HistoryPage {
    pub search: Entity<TextInput>,
    focus: FocusHandle,
    list: ListState,
    rows: Vec<Row>,
    known: Vec<Known>,
    days: Vec<Local>,
    today: Local,
    twelve_hours: bool,
    query: Query,
    /// The searched form of every entry, made with the first search and dropped after it.
    folded: Vec<Box<str>>,
    found: usize,
    selected: Option<u64>,
    /// The pointer decides which row is lit, until a key moves the selection.
    pointing: bool,
    copied: Option<(u64, Task<()>)>,
    heard: HashSet<u64>,
    asking: Asking,
    /// Ids that came in while the page was there. They fade in.
    fresh: HashSet<u64>,
    undo_until: Option<Task<()>>,
    keep: Keep,
    _subs: [Subscription; 3],
}

impl Focusable for HistoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The height of an entry with one line of words, which most have. The list corrects it when a row is drawn.
const USUAL_HEIGHT: f32 = 66.;
/// The last rows on screen fade into the footer.
const FADE: f32 = 36.;

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search what you said", window, cx));
        let _subs = [
            cx.observe(&state::state(cx), |this, _, cx| this.follow(cx)),
            cx.subscribe(&search, |this, _, _: &Changed, cx| this.search(cx)),
            // The clock setting, the time zone and the day can change while the app is in the background.
            cx.observe_window_activation(window, |this, _, cx| {
                this.twelve_hours = when::twelve_hour_clock();
                this.days = this.known.iter().map(|known| Local::new(known.at)).collect();
                this.today = Local::default();
                this.follow(cx);
                cx.notify();
            }),
        ];
        let mut this = Self {
            search,
            focus: cx.focus_handle(),
            // 400 px above and below the window are laid out early, so fast scrolling shows no gaps.
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            rows: Vec::new(),
            known: Vec::new(),
            days: Vec::new(),
            today: Local::default(),
            twelve_hours: when::twelve_hour_clock(),
            query: Query::default(),
            folded: Vec::new(),
            found: 0,
            selected: None,
            pointing: false,
            copied: None,
            heard: HashSet::new(),
            asking: Asking::Nothing,
            fresh: HashSet::new(),
            undo_until: None,
            keep: state::state(cx).read(cx).settings.keep,
            _subs,
        };
        this.follow(cx);
        this.fresh.clear();
        this
    }

    /// Row heights changed, for example with the zoom.
    pub fn remeasure(&self) {
        self.list.remeasure();
    }

    // ---- what is in the list

    /// Something in `State` changed, maybe many times a second. Only the history matters here.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let state = state::state(cx);
        let state = state.read(cx);
        let same = self.known.len() == state.history.len()
            && self.known.iter().zip(&state.history).all(|(known, entry)| *known == Known::of(entry));
        let today = Local::now();
        let (keep, deleted) = (state.settings.keep, state.deleted.as_ref().map(|deleted| deleted.at));
        if !same {
            // Asking the system for 5000 local times is slow enough to notice, so known ones are kept.
            let before: HashMap<u64, (i64, Local)> =
                self.known.iter().zip(&self.days).map(|(known, local)| (known.id, (known.at, *local))).collect();
            self.known = state.history.iter().map(Known::of).collect();
            self.days = self
                .known
                .iter()
                .map(|known| match before.get(&known.id) {
                    Some((at, local)) if *at == known.at => *local,
                    _ => Local::new(known.at),
                })
                .collect();
            self.folded = if self.query.is_empty() { Vec::new() } else { fold_all(state) };
            let new: Vec<u64> = self.known.iter().map(|known| known.id).filter(|id| !before.contains_key(id)).collect();
            // Many at once is the history being read from the disk, not something that was just said.
            self.fresh = if new.len() < 30 { new.into_iter().collect() } else { HashSet::new() };
        }
        if !same || today.day != self.today.day {
            self.today = today;
            self.rebuild(cx);
        }
        if keep != self.keep {
            self.keep = keep;
            cx.notify();
        }
        self.offer_undo(deleted, cx);
    }

    /// Finds the rows again and tells the list what changed, so that it stays where it is.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let cut = self.cut();
        if self.asking != Asking::Nothing && cut.is_none() && (self.asking != Asking::DeleteAll || self.known.is_empty()) {
            self.asking = Asking::Nothing; // Nothing is left to ask about.
        }
        let mut rows = Vec::with_capacity(self.known.len() + 16);
        let (mut day, mut cut_drawn) = (None, false);
        self.found = 0;
        for (ix, known) in self.known.iter().enumerate() {
            if !self.query.is_empty() && !self.folded.get(ix).is_some_and(|text| self.query.matches(text)) {
                continue;
            }
            self.found += 1;
            if let Some(cut) = cut
                && ix >= cut
                && !std::mem::replace(&mut cut_drawn, true)
            {
                rows.push(Row::Cut(self.known.len() - cut));
            }
            let local = self.days[ix];
            if day != Some(local.day) {
                day = Some(local.day);
                rows.push(Row::Day(local));
            }
            rows.push(Row::Entry(ix, known.id));
        }
        let start = rows.iter().zip(&self.rows).take_while(|(new, old)| new.same(old)).count();
        let shorter = rows.len().min(self.rows.len()) - start;
        let end = rows.iter().rev().zip(self.rows.iter().rev()).take(shorter).take_while(|(new, old)| new.same(old)).count();
        let (old, new) = (start..self.rows.len() - end, rows.len() - end - start);
        if new > 100 || self.rows.is_empty() {
            // Too many to measure: start with the usual height for all and go back to the same place.
            let top = self.list.logical_scroll_top();
            self.list.reset_with_uniform_height(rows.len(), self.usual_height(cx));
            self.list.scroll_to(top);
        } else if !old.is_empty() || new > 0 {
            self.list.splice(old, new);
        }
        self.rows = rows;
        cx.notify();
    }

    fn usual_height(&self, cx: &App) -> gpui::Pixels {
        px(USUAL_HEIGHT * state::state(cx).read(cx).settings.zoom)
    }

    /// How many stay when the question in the footer is answered with yes.
    fn cut(&self) -> Option<usize> {
        match self.asking {
            Asking::Fewer(keep) => Some(keep as usize).filter(|keep| *keep < self.known.len()),
            _ => None,
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = Query::new(self.search.read(cx).text());
        if query == self.query {
            return;
        }
        let ended = query.is_empty();
        if ended {
            self.folded = Vec::new();
        } else if self.query.is_empty() {
            self.folded = fold_all(state::state(cx).read(cx));
        }
        self.query = query;
        self.rebuild(cx);
        self.list.reset_with_uniform_height(self.rows.len(), self.usual_height(cx));
        if ended && let Some(ix) = self.selected.and_then(|id| self.row_of(id)) {
            // Found it: now show it among the others of that day.
            self.list.scroll_to(ListOffset { item_ix: ix.saturating_sub(2), offset_in_item: px(0.) });
        } else if !ended {
            self.selected = None;
        }
    }

    // ---- one row

    fn row_of(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| matches!(row, Row::Entry(_, known) if *known == id))
    }

    /// The row that is lit: under the pointer, or the one the keys went to.
    fn current(&self, window: &Window) -> Option<u64> {
        if !self.pointing {
            return self.selected.filter(|id| self.row_of(*id).is_some());
        }
        let pointer = window.mouse_position();
        if !self.list.viewport_bounds().contains(&pointer) {
            return None;
        }
        self.rows.iter().enumerate().skip(self.list.logical_scroll_top().item_ix).take(60).find_map(|(ix, row)| match row {
            Row::Entry(_, id) if self.list.bounds_for_item(ix)?.contains(&pointer) => Some(*id),
            _ => None,
        })
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(Row::Entry(_, id)) = self.rows.get(ix) else { return };
        self.selected = Some(*id);
        self.pointing = false;
        self.reveal(ix, cx);
        cx.notify();
    }

    /// Scrolls just as far as needed to see this row. The list's own function for this trusts the heights
    /// of rows that were never drawn, and then ends up hundreds of rows away.
    fn reveal(&self, ix: usize, cx: &App) {
        // The heading belongs to the first one of a day.
        let first = if ix > 0 && matches!(self.rows[ix - 1], Row::Day(_)) { ix - 1 } else { ix };
        let view = self.list.viewport_bounds();
        // The last rows on screen fade out.
        let below = px(FADE * state::state(cx).read(cx).settings.zoom);
        match (self.list.bounds_for_item(first), self.list.bounds_for_item(ix)) {
            (Some(head), Some(row)) if view.size.height > px(0.) => {
                let (up, down) = (head.top() - view.top(), row.bottom() + below - view.bottom());
                if up < px(0.) || head.top() - down < view.top() {
                    if up < px(0.) || down > px(0.) {
                        self.list.scroll_to(ListOffset { item_ix: first, offset_in_item: px(0.) });
                    }
                } else if down > px(0.) {
                    self.list.scroll_by(down);
                }
            }
            _ => self.list.scroll_to(ListOffset { item_ix: first.saturating_sub(1), offset_in_item: px(0.) }),
        }
    }

    /// Moves the selection by this many entries.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let entries: Vec<usize> = (0..self.rows.len()).filter(|ix| matches!(self.rows[*ix], Row::Entry(..))).collect();
        let Some(last) = entries.len().checked_sub(1) else { return };
        let at = self.current(window).and_then(|id| self.row_of(id)).and_then(|ix| entries.iter().position(|e| *e == ix));
        let to = match at {
            Some(0) if by == -1 && !self.query.is_empty() => {
                // Up from the first one goes back to the search.
                self.selected = None;
                window.focus(&self.search.focus_handle(cx), cx);
                cx.notify();
                return;
            }
            Some(at) => at.saturating_add_signed(by).min(last),
            // Nothing is selected yet: start with what is on screen.
            None => {
                let top = self.list.logical_scroll_top().item_ix;
                entries.iter().position(|ix| *ix >= top).unwrap_or(0)
            }
        };
        self.select(entries[to], cx);
    }

    fn copy(&mut self, id: u64, cx: &mut Context<Self>) {
        state::act(Command::Copy(id), cx);
        let timer = cx.background_executor().timer(Duration::from_millis(1200));
        let task = cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        });
        self.copied = Some((id, task));
        cx.notify();
    }

    fn delete(&mut self, id: u64, cx: &mut Context<Self>) {
        // The selection goes to the next one, so that Backspace can be pressed again.
        if self.selected == Some(id) {
            let ids: Vec<u64> = self.rows.iter().filter_map(|row| if let Row::Entry(_, id) = row { Some(*id) } else { None }).collect();
            let at = ids.iter().position(|other| *other == id);
            self.selected = at.and_then(|at| ids.get(at + 1).or(ids.get(at.checked_sub(1)?)).copied());
        }
        state::act(Command::Delete(id), cx);
    }

    fn toggle_heard(&mut self, id: u64, cx: &mut Context<Self>) {
        let differs = state::state(cx).read(cx).history.iter().find(|entry| entry.id == id).is_some_and(entry::heard_differs);
        if !differs {
            return;
        }
        if !self.heard.remove(&id) {
            self.heard.insert(id);
        }
        // The words that come back can need another line.
        if let Some(ix) = self.row_of(id) {
            self.list.remeasure_items(ix..ix + 1);
        }
        cx.notify();
    }

    // ---- keys

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, mods) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        let searching = self.search.read(cx).is_focused(window);
        let plain = !mods.platform && !mods.control && !mods.alt && !mods.function;
        let page = (self.list.viewport_bounds().size.height / self.usual_height(cx)).max(2.) as isize - 1;
        let id = self.current(window);
        if searching {
            match key {
                "down" | "enter" if plain && self.found > 0 => {
                    self.pointing = false;
                    window.focus(&self.focus, cx);
                    self.step(0, window, cx);
                }
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        match key {
            "down" if mods.platform || mods.alt => self.step(isize::MAX, window, cx),
            "up" if mods.platform || mods.alt => self.step(-isize::MAX, window, cx),
            "down" => self.step(1, window, cx),
            "up" => self.step(-1, window, cx),
            "pagedown" => self.step(page, window, cx),
            "pageup" => self.step(-page, window, cx),
            "home" => self.step(-isize::MAX, window, cx),
            "end" => self.step(isize::MAX, window, cx),
            "escape" => self.leave(window, cx),
            "z" if mods.platform && !mods.shift => self.undo(cx),
            _ => {
                let Some(id) = id else { return };
                match key {
                    "c" if mods.platform => self.copy(id, cx),
                    "enter" if plain && self.focus.is_focused(window) => self.copy(id, cx),
                    "space" if plain && self.focus.is_focused(window) => self.toggle_heard(id, cx),
                    "backspace" | "delete" if !event.is_held => {
                        // A key was used, so the keys have the selection now and it moves on from here.
                        self.selected = Some(id);
                        self.pointing = false;
                        self.delete(id, cx);
                    }
                    _ => return,
                }
            }
        }
        cx.stop_propagation();
    }

    /// Esc: first the question in the footer, then the search, then the selection.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking != Asking::Nothing {
            self.ask(Asking::Nothing, cx);
        } else if !self.query.is_empty() {
            self.search.clone().update(cx, |search, cx| search.set_text("", window, cx));
        } else {
            self.selected = None;
            cx.notify();
        }
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let back = state::state(cx).read(cx).deleted.as_ref().map(|deleted| deleted.entries.iter().map(|entry| entry.id).collect::<Vec<_>>());
        let Some(back) = back else { return };
        state::act(Command::UndoDelete, cx);
        self.follow(cx);
        if let [id] = back[..]
            && let Some(ix) = self.row_of(id)
        {
            self.select(ix, cx);
        }
    }
}

impl Known {
    fn of(entry: &speakup_core::Entry) -> Known {
        Known { id: entry.id, at: entry.at, bytes: entry.text.len() + entry.heard.len() }
    }
}

fn fold_all(state: &State) -> Vec<Box<str>> {
    state.history.iter().map(|entry| find::fold(&entry.text)).collect()
}

impl HistoryPage {
    fn search_field(&self, window: &Window, cx: &App) -> impl IntoElement {
        let theme = *cx.theme();
        let focused = self.search.read(cx).is_focused(window);
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .h(u(32.))
            .px(u(9.)) // and one for the border
            .rounded(u(RADIUS))
            .bg(theme.fill_2)
            .border_1()
            .border_color(if focused { theme.accent } else { theme.accent.opacity(0.) })
            .child(icon(Icon::Search, 16.).text_color(theme.text_3))
            .child(self.search.clone())
    }

    /// Shown instead of the list when there is nothing in it.
    fn nothing(&self, cx: &App) -> AnyElement {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        let text: SharedString = if !self.query.is_empty() {
            format!("Nothing found for “{}”", self.search.read(cx).text().trim()).into()
        } else {
            let key = state.settings.shortcut.label();
            let how = if state.settings.trigger == Trigger::Hold { "Hold" } else { "Press" };
            if state.in_use().is_some() {
                format!("{how} {key} and say something. It shows up here.").into()
            } else {
                format!("Get a model first. Then {} {key} and say something. It shows up here.", how.to_lowercase()).into()
            }
        };
        row(group(if self.query.is_empty() { "Nothing yet" } else { "" }, cx), div().max_w(u(420.)).text_color(theme.text_2).child(text))
            .pt(u(6.))
            .into_any_element()
    }

    fn line(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        match self.rows.get(ix).copied() {
            Some(Row::Day(day)) => {
                let gone = self.cut().is_some() && self.rows[..ix].iter().any(|row| matches!(row, Row::Cut(_)));
                div()
                    .px(u(24.))
                    .pt(u(if ix == 0 { 6. } else { 8. }))
                    .pb(u(6.))
                    .when(gone, |el| el.opacity(entry::GONE))
                    .child(group(day.title(&self.today), cx))
                    .into_any_element()
            }
            Some(Row::Cut(count)) => {
                let text = if count == 1 { "1 older one will go".into() } else { format!("{count} older ones will go") };
                let line = row(text, div().h(px(1.)).bg(theme.text_2)).items_center().h(u(38.)).text_color(theme.text_2);
                // A flex box at the top of a list row is only as wide as what is in it, a plain one fills the row.
                div().child(line).into_any_element()
            }
            Some(Row::Entry(at, id)) => self.entry(at, id, window, cx),
            None => div().into_any_element(),
        }
    }
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let empty = self.rows.is_empty();
        let fade = linear_gradient(180., linear_color_stop(theme.bg.opacity(0.), 0.), linear_color_stop(theme.bg, 1.));
        div()
            .id("history")
            .track_focus(&self.focus)
            .key_context("History")
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::key))
            // The Edit menu sends these.
            .on_action(cx.listener(|this, _: &text_input::Copy, window, cx| {
                if let Some(id) = this.current(window) {
                    this.copy(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &text_input::Undo, _, cx| this.undo(cx)))
            // Esc in an empty search field goes back to the list, so that the arrow keys work there.
            .capture_action(cx.listener(|this, _: &text_input::Clear, window, cx| {
                if this.search.read(cx).text().is_empty() {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }
            }))
            .child(header("History", self.search_field(window, cx)))
            .child(
                div()
                    .id("history-list")
                    .role(Role::List)
                    .aria_label("History")
                    .group("scroll")
                    .relative()
                    .flex_1()
                    .min_h_0() // without this the list grows to its full height and never scrolls
                    .on_mouse_move(cx.listener(|this, _, _, cx| {
                        if !std::mem::replace(&mut this.pointing, true) {
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        if this.pointing != *over {
                            this.pointing = *over;
                            cx.notify();
                        }
                    }))
                    .when(empty, |el| el.child(self.nothing(cx)))
                    .when(!empty, |el| {
                        el.child(
                            list(self.list.clone(), cx.processor(|this, ix, window, cx| this.line(ix, window, cx)))
                                .size_full()
                                .pb(u(FADE)),
                        )
                        .child(div().absolute().left_0().right_0().bottom_0().h(u(FADE)).bg(fade))
                        .child(Scrollbar::new("history-scrollbar", &self.list))
                    }),
            )
            .child(self.footer(window, cx))
    }
}
