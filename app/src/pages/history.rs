//! The History page: everything that was said, newest first, under the day it was said.
//!
//! The words themselves stay in `State`. This page only keeps which rows there are (`rows`) and what is
//! selected, and the list builds just the rows that are on screen.

mod entry;
mod find;
mod when;

use crate::{
    assets::{Icon, icon},
    pages::{heading, inset, titled},
    state::{self, Command, State},
    text_input::{self, Changed, TextInput},
    theme::{ActiveTheme, RADIUS, u},
    widgets::{Scrollbar, surface},
    window::side::UNDO,
};
use find::Query;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyDownEvent, ListAlignment, ListOffset,
    ListState, Render, Role, SharedString, Subscription, Task, Window, div, list, prelude::*, px,
};
use std::{collections::{HashMap, HashSet}, time::Duration};
use when::Local;

/// One line of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    /// The heading of a day, by its number.
    Day(Local),
    /// The place in `State::history`, and the id.
    Entry(usize, u64),
}

impl Row {
    /// The same line as before, even if its number in the history changed.
    fn same(&self, other: &Row) -> bool {
        match (self, other) {
            (Row::Day(a), Row::Day(b)) => a.day == b.day,
            (Row::Entry(_, a), Row::Entry(_, b)) => a == b,
            _ => false,
        }
    }
}

/// What is known about an entry without its words.
#[derive(Clone, Copy, PartialEq)]
struct Known {
    id: u64,
    at: i64,
    bytes: usize,
}

pub struct HistoryPage {
    search: Entity<TextInput>,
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
    /// Cmd-F asked for the search field, which is only there by itself when there is something to search.
    finding: bool,
    selected: Option<u64>,
    /// The pointer decides which row is lit, until a key moves the selection.
    pointing: bool,
    copied: Option<(u64, Task<()>)>,
    heard: HashSet<u64>,
    /// Ids that came in while the page was there. They fade in, once.
    fresh: HashSet<u64>,
    fading: Option<Task<()>>,
    /// An entry to scroll to once the list has measured the rows that just changed around it.
    reveal_later: Option<u64>,
    _subs: [Subscription; 3],
}

impl Focusable for HistoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The height of an entry with one line of words, which most have: 13 + 20 + 13 and the line above it.
/// The list corrects it when a row is drawn.
const USUAL_HEIGHT: f32 = 47.;
/// Space under the last box, and what `reveal` keeps free below a row.
const BOTTOM: f32 = 24.;
/// Between a day's box and the next day's label, and between that label and its box.
const BETWEEN_DAYS: f32 = 20.;
const UNDER_DAY: f32 = 8.;

/// How many rows the list built since the last `take_built`, to prove that only the visible ones are.
#[cfg(feature = "shots")]
static BUILT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "shots")]
pub fn take_built() -> usize {
    BUILT.swap(0, std::sync::atomic::Ordering::Relaxed)
}

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search", window, cx));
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
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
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
            finding: false,
            selected: None,
            pointing: false,
            copied: None,
            heard: HashSet::new(),
            fresh: HashSet::new(),
            fading: None,
            reveal_later: None,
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

    /// Cmd-F: the search field, also when there are only a few entries.
    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = true;
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
    }

    // ---- what is in the list

    /// Something in `State` changed, maybe many times a second. Only the history matters here.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let state = state::state(cx);
        let state = state.read(cx);
        let same = self.known.len() == state.history.len()
            && self.known.iter().zip(&state.history).all(|(known, entry)| *known == Known::of(entry));
        let today = Local::now();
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
            // Only once, not again each time the row scrolls back into view.
            let timer = cx.background_executor().timer(Duration::from_millis(300));
            self.fading = Some(cx.spawn(async move |this, cx| {
                timer.await;
                this.update(cx, |this, _| this.fresh.clear()).ok();
            }));
        }
        if !same || today.day != self.today.day {
            self.today = today;
            self.rebuild(cx);
        }
    }

    /// Finds the rows again and tells the list what changed, so that it stays where it is.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::with_capacity(self.known.len() + 16);
        let mut day = None;
        self.found = 0;
        for (ix, known) in self.known.iter().enumerate() {
            if !self.query.is_empty() && !self.folded.get(ix).is_some_and(|text| self.query.matches(text)) {
                continue;
            }
            self.found += 1;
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
        // A row's place in its day's box sets its height: the one before the change and the one after it
        // can have become the first or last of a day, or of the list.
        let around = start.saturating_sub(1)..(start + new + 1).min(rows.len());
        if !around.is_empty() && !self.rows.is_empty() {
            self.list.remeasure_items(around);
        }
        self.rows = rows;
        cx.notify();
    }

    fn usual_height(&self, cx: &App) -> gpui::Pixels {
        px(USUAL_HEIGHT * crate::app::scale(cx))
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

    fn shows_search(&self, window: &Window, cx: &App) -> bool {
        !self.known.is_empty() || self.finding || !self.query.is_empty() || self.search.read(cx).is_focused(window)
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
        let below = px(BOTTOM * crate::app::scale(cx));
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
            Some(0) if by == -1 && self.shows_search(window, cx) => {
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

    /// At once: the footer offers "Undo" for a while.
    fn delete(&mut self, id: u64, cx: &mut Context<Self>) {
        // The selection goes to the next one, so that Backspace can be pressed again.
        if self.selected == Some(id) {
            let ids: Vec<u64> = self.rows.iter().filter_map(|row| if let Row::Entry(_, id) = row { Some(*id) } else { None }).collect();
            self.selected = next_after(&ids, id);
        }
        state::act(Command::Delete(id), cx);
        self.follow(cx);
        // The rows around the gap are measured again in the next frame; until then their place is unknown.
        self.reveal_later = self.selected.filter(|_| !self.pointing);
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

    /// Esc: first the search, then the selection.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.query.is_empty() {
            self.search.clone().update(cx, |search, cx| search.set_text("", window, cx));
        } else {
            self.finding = false;
            self.selected = None;
            cx.notify();
        }
    }

    /// Only while the footer still offers it.
    fn undo(&mut self, cx: &mut Context<Self>) {
        let back = state::state(cx)
            .read(cx)
            .deleted
            .as_ref()
            .filter(|deleted| deleted.at.elapsed() < UNDO)
            .map(|deleted| deleted.entries.iter().map(|entry| entry.id).collect::<Vec<_>>());
        let Some(back) = back else { return };
        state::act(Command::UndoDelete, cx);
        self.follow(cx);
        if let [id] = back[..]
            && self.row_of(id).is_some()
        {
            self.selected = Some(id);
            self.pointing = false;
            self.reveal_later = Some(id);
            cx.notify();
        }
    }
}

impl Known {
    fn of(entry: &speakup_core::Entry) -> Known {
        Known { id: entry.id, at: entry.at, bytes: entry.text.len() + entry.heard.len() }
    }
}

/// Which one is selected when `id` goes: the one below it, or above it at the end.
fn next_after(ids: &[u64], id: u64) -> Option<u64> {
    let at = ids.iter().position(|other| *other == id)?;
    ids.get(at + 1).or(ids.get(at.checked_sub(1)?)).copied()
}

fn fold_all(state: &State) -> Vec<Box<str>> {
    state.history.iter().map(|entry| find::fold(&entry.text)).collect()
}

// ---------------------------------------------------------------------------------------------- drawing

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
            .border_color(if focused { theme.accent } else { theme.surface_border })
            .text_size(u(14.))
            .child(icon(Icon::Search, 16.).text_color(theme.text_3))
            .child(div().flex_1().min_w_0().child(self.search.clone()))
    }

    /// Instead of the list when there is nothing in it: one row in a box, where the first entry would be.
    fn nothing(&self, cx: &App) -> impl IntoElement {
        let text: SharedString = if self.query.is_empty() {
            "What you say shows up here.".into()
        } else {
            format!("Nothing found for “{}”", self.search.read(cx).text().trim()).into()
        };
        let (y, x) = entry::PAD;
        surface(cx).py(u(y)).px(u(x)).line_height(u(20.)).text_color(cx.theme().text_quiet).child(text)
    }

    fn line(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(feature = "shots")]
        BUILT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let content = match self.rows.get(ix).copied() {
            // The first day starts at the top, every other one 20 under the box before it.
            Some(Row::Day(day)) => div()
                .when(ix > 0, |el| el.pt(u(BETWEEN_DAYS)))
                .pb(u(UNDER_DAY))
                .child(heading(day.title(&self.today), cx))
                .into_any_element(),
            Some(Row::Entry(at, id)) => {
                // Each row draws its own part of the day's box.
                let first = ix == 0 || matches!(self.rows[ix - 1], Row::Day(_));
                let last = !matches!(self.rows.get(ix + 1), Some(Row::Entry(..)));
                let end = ix + 1 == self.rows.len();
                div().when(end, |el| el.pb(u(BOTTOM))).child(self.entry(at, id, (first, last), cx)).into_any_element()
            }
            None => return div().into_any_element(),
        };
        inset(content).into_any_element()
    }
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(id) = self.reveal_later.take() {
            cx.on_next_frame(window, move |this, _, cx| {
                if let Some(ix) = this.row_of(id) {
                    this.reveal(ix, cx);
                    cx.notify();
                }
            });
        }
        let empty = self.rows.is_empty();
        let searching = self.shows_search(window, cx);
        // The list's own room above the first day, under the title line's fade.
        let top = crate::pages::FADE;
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
                    this.finding = false;
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }
            }))
            .child(titled(
                "History",
                searching.then(|| div().w(u(220.)).child(self.search_field(window, cx)).into_any_element()),
                div()
                    .id("history-list")
                    .role(Role::List)
                    .aria_label("History")
                    .group("scroll")
                    .relative()
                    .size_full()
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
                    .when(empty, |el| el.child(inset(self.nothing(cx)).pt(u(top))))
                    .when(!empty, |el| {
                        el.child(list(self.list.clone(), cx.processor(|this, ix, _, cx| this.line(ix, cx))).size_full().pt(u(top)))
                            .children(crate::pages::fades(cx))
                            .child(Scrollbar::new("history-scrollbar", &self.list))
                    }),
                cx,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::next_after;

    #[test]
    fn after_a_delete_the_selection_moves_on() {
        assert_eq!(next_after(&[5, 4, 3], 4), Some(3));
        assert_eq!(next_after(&[5, 4, 3], 3), Some(4));
        assert_eq!(next_after(&[5], 5), None);
        assert_eq!(next_after(&[5, 4], 9), None);
    }
}
