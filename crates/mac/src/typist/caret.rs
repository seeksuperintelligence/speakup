//! Where the text cursor of the field is on the screen, so that new words can be lit up.
//! Reads positions only, never text. Asked on the typing thread, never on the main one.

use super::Rect;
use crate::ax::Ax;
use objc2_core_foundation::{CFRetained, CFType};
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayBounds, CGGetActiveDisplayList};
use std::time::{Duration, Instant};

/// How long one question may take. Chromium answers in microseconds; a hung app must not hold up the typing.
const LIMIT: f32 = 0.05;
/// A look at the cursor that takes longer than this, or this many looks in a row that find none before any
/// was found, and the app is not asked again in this dictation. Each look is several questions, so a hung
/// app would otherwise hold up every word by a fifth of a second.
const SLOW: Duration = Duration::from_millis(60);
const NEVER: u8 = 4;

/// The two ways apps tell where the cursor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// `AXBoundsForRange` with the empty selection: text views and the textarea of a web page.
    Range,
    /// `AXSelectedTextMarkerRange`: rich text editors on web pages, where the range way answers with nonsense.
    Marker,
}

/// The cursor at one moment.
pub struct Mark {
    pub rect: Rect,
    at: At,
}

enum At {
    Range(usize),
    Marker(CFRetained<CFType>),
}

// SAFETY: a text marker range is an immutable value, and only the typing thread holds it.
unsafe impl Send for Mark {}

pub struct Caret {
    field: Ax,
    way: Option<Way>,
    /// Where lines begin, as far as seen, for a word that wrapped when the app gives no bounds of its own.
    line_left: Option<f64>,
    trust: Trust,
}

/// Whether the app is still worth asking.
#[derive(Default)]
struct Trust {
    found: bool,
    misses: u8,
    gone: bool,
}

impl Trust {
    fn after(&mut self, found: bool, took: Duration) {
        self.found |= found;
        self.misses = if found { 0 } else { self.misses.saturating_add(1) };
        self.gone |= took > SLOW || (!self.found && self.misses >= NEVER);
    }
}

impl Caret {
    pub fn new(field: Ax) -> Caret {
        field.limit(LIMIT);
        Caret { field, way: None, line_left: None, trust: Trust::default() }
    }

    /// The cursor now, if the app tells it in a way that makes sense. The way that worked is tried first next time.
    pub fn mark(&mut self) -> Option<Mark> {
        if self.trust.gone {
            return None;
        }
        let start = Instant::now();
        let mark = self.look();
        self.trust.after(mark.is_some(), start.elapsed());
        if self.trust.gone {
            log::info!("no light in this app, it answers too slowly or never");
        }
        mark.filter(|_| !self.trust.gone)
    }

    fn look(&mut self) -> Option<Mark> {
        let frame = self.field.frame().ok().map(Rect::from);
        let screens = screens();
        let first = self.way.unwrap_or(Way::Range);
        let other = if first == Way::Range { Way::Marker } else { Way::Range };
        for way in [first, other] {
            if let Some(mark) = self.ask(way).filter(|mark| valid(mark.rect, frame, &screens)) {
                self.way = Some(way);
                return Some(mark);
            }
        }
        None
    }

    /// Some apps give an empty cursor no height. Then it stands at the right edge of the letter before it.
    fn ask(&self, way: Way) -> Option<Mark> {
        let edge = |r: [f64; 4]| Rect { x: r[0] + r[2], y: r[1], w: 0., h: r[3] };
        match way {
            Way::Range => {
                let (at, len) = self.field.range("AXSelectedTextRange").ok()?;
                (len == 0).then_some(())?;
                let empty = Rect::from(self.field.range_bounds(at, 0).ok()?);
                let before = (at > 0).then(|| self.field.range_bounds(at - 1, 1).ok()).flatten().map(edge);
                Some(Mark { rect: cursor(empty, before), at: At::Range(at) })
            }
            Way::Marker => {
                let range = self.field.marker_range().ok()?;
                let mut rect = Rect::from(self.field.marker_bounds(&range).ok()?);
                if rect.h <= 0. {
                    rect = edge(self.field.marker_before(&range).and_then(|before| self.field.marker_bounds(&before)).ok()?);
                }
                Some(Mark { rect, at: At::Marker(range) })
            }
        }
    }

    /// The word between two marks of the cursor, `units` long in UTF-16. Without the first mark (an empty
    /// field has no cursor to show) only the app's own bounds of the word can tell.
    pub fn word(&mut self, before: Option<&Mark>, after: &Mark, units: usize) -> Option<Rect> {
        if self.trust.gone {
            return None;
        }
        let own = match (before.map(|b| &b.at), &after.at) {
            (_, At::Range(end)) if *end >= units && units > 0 => self.field.range_bounds(end - units, units).ok(),
            (Some(At::Marker(a)), At::Marker(b)) => self.field.marker_span(a, b).and_then(|span| self.field.marker_bounds(&span)).ok(),
            _ => None,
        };
        let own = own.map(Rect::from);
        let Some(before) = before else {
            return own.filter(|own| own.h > 0. && own.h <= after.rect.h * 1.5 && same_line(*own, after.rect) && own.w > 0.);
        };
        let word = word_rect(before.rect, after.rect, own, self.line_left)?;
        if !same_line(before.rect, after.rect) {
            self.line_left = Some(self.line_left.map_or(word.x, |left| left.min(word.x)));
        }
        Some(word)
    }
}

impl From<[f64; 4]> for Rect {
    fn from([x, y, w, h]: [f64; 4]) -> Rect {
        Rect { x, y, w, h }
    }
}

/// The displays, in the same coordinates as Accessibility: from the top left of the first screen, down.
fn screens() -> Vec<Rect> {
    let mut ids: [CGDirectDisplayID; 16] = [0; 16];
    let mut count = 0;
    if unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) }.0 != 0 {
        return vec![];
    }
    ids[..count as usize].iter().map(|id| {
        let b = CGDisplayBounds(*id);
        Rect { x: b.origin.x, y: b.origin.y, w: b.size.width, h: b.size.height }
    }).collect()
}

/// Room around the field: a cursor at its very edge, or a field that just grew a line.
const SLACK: f64 = 12.;

/// A rectangle only counts when it is the size of a line of text, lies in the field and on a screen.
/// Some apps answer with zeros or with the bottom of the screen.
fn valid(rect: Rect, field: Option<Rect>, screens: &[Rect]) -> bool {
    let Rect { x, y, w, h } = rect;
    let sane = [x, y, w, h].iter().all(|v| v.is_finite()) && (6. ..=120.).contains(&h) && w >= 0.;
    let in_field = field.is_none_or(|f| {
        x >= f.x - SLACK && x + w <= f.x + f.w + SLACK && y >= f.y - SLACK && y + h <= f.y + f.h + SLACK
    });
    let (cx, cy) = (x + w / 2., y + h / 2.);
    let on_screen = screens.iter().any(|s| cx >= s.x && cx <= s.x + s.w && cy >= s.y && cy <= s.y + s.h);
    sane && in_field && on_screen
}

/// The cursor from the app's answer for the empty range and the right edge of the letter before it.
/// AppKit's text views answer for the empty range with the right x but one line too high; the letter
/// before is on the right line. After a wrap the two differ in x as well, and the empty range is right.
fn cursor(empty: Rect, before: Option<Rect>) -> Rect {
    match before {
        Some(before) if empty.h <= 0. || ((empty.x - before.x).abs() < 1. && !same_line(empty, before)) => before,
        _ => empty,
    }
}

fn same_line(a: Rect, b: Rect) -> bool {
    (a.y + a.h / 2. - b.y - b.h / 2.).abs() < a.h.min(b.h) / 2.
}

/// The word lies between the cursor before and after it. After a line wrap it is the part on the new
/// line: the app's own bounds of the word when they are one line high, or else from where lines begin.
fn word_rect(before: Rect, after: Rect, own: Option<Rect>, line_left: Option<f64>) -> Option<Rect> {
    let line = |r: Rect| r.h > 0. && r.h <= after.h * 1.5 && same_line(r, after) && r.x <= after.x + 1. && r.x + r.w >= after.x - 1.;
    if let Some(own) = own.filter(|own| line(*own) && own.w > 0.) {
        return Some(own);
    }
    let left = if same_line(before, after) { before.x } else { line_left? };
    (after.x > left).then_some(Rect { x: left, y: after.y, w: after.x - left, h: after.h })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn an_app_that_answers_slowly_or_never_is_not_asked_again() {
        let quick = Duration::from_millis(1);
        let mut trust = Trust::default();
        trust.after(true, SLOW * 2);
        assert!(trust.gone, "one slow look is enough");
        let mut trust = Trust::default();
        for _ in 0..NEVER - 1 {
            trust.after(false, quick);
        }
        assert!(!trust.gone);
        trust.after(false, quick);
        assert!(trust.gone, "never an answer");
        // An empty field has no cursor at first, and some lines have none: once one was found, misses are fine.
        let mut trust = Trust::default();
        trust.after(true, quick);
        for _ in 0..20 {
            trust.after(false, quick);
        }
        assert!(!trust.gone);
    }

    #[test]
    fn only_a_line_in_the_field_on_a_screen_counts() {
        let field = Some(r(100., 100., 560., 120.));
        let screens = [r(0., 0., 1512., 982.), r(-1920., -200., 1920., 1080.)];
        assert!(valid(r(120., 110., 0., 20.), field, &screens));
        assert!(valid(r(659., 110., 0., 20.), field, &screens), "at the right edge");
        // Chromium's answer for the range way in a rich text editor.
        assert!(!valid(r(0., 982., 0., 0.), field, &screens));
        assert!(!valid(r(120., 110., 0., 0.), field, &screens), "the marker way in a textarea");
        assert!(!valid(r(120., 110., 0., 5.), field, &screens));
        assert!(!valid(r(120., 100., 0., 121.), None, &screens));
        assert!(!valid(r(700., 110., 0., 20.), field, &screens), "outside the field");
        assert!(!valid(r(120., 110., f64::NAN, 20.), field, &screens));
        assert!(valid(r(-1000., 300., 0., 20.), None, &screens), "a screen left of the first one");
        assert!(!valid(r(2000., 300., 0., 20.), None, &screens), "on no screen");
    }

    #[test]
    fn the_cursor_of_an_appkit_text_view_is_on_its_own_line() {
        // Measured in an NSTextView: the empty range one line above the letter before it.
        let edge = r(267.4, 1531., 0., 21.);
        assert_eq!(cursor(r(267.4, 1510., 0., 21.), Some(edge)), edge);
        // Chromium's textarea gives the right one.
        assert_eq!(cursor(r(267.4, 1531., 0., 21.), Some(edge)), r(267.4, 1531., 0., 21.));
        // At the start of a wrapped line the letter before ends the line above.
        assert_eq!(cursor(r(165., 1552., 0., 21.), Some(edge)), r(165., 1552., 0., 21.));
        assert_eq!(cursor(r(165., 1552., 0., 0.), Some(edge)), edge, "no height");
        assert_eq!(cursor(r(165., 1510., 0., 21.), None), r(165., 1510., 0., 21.));
    }

    #[test]
    fn the_word_is_between_the_cursors_and_on_the_new_line_after_a_wrap() {
        let before = r(140., 110., 0., 20.);
        let after = r(190., 110., 0., 20.);
        assert_eq!(word_rect(before, after, None, None), Some(r(140., 110., 50., 20.)));
        // The app's own bounds win when they are on the cursor's line.
        assert_eq!(word_rect(before, after, Some(r(141., 109., 48., 22.)), None), Some(r(141., 109., 48., 22.)));
        // Bounds over two lines are no good.
        assert_eq!(word_rect(before, after, Some(r(100., 90., 560., 40.)), None), Some(r(140., 110., 50., 20.)));
        let wrapped = r(160., 137., 0., 20.);
        assert_eq!(word_rect(r(640., 110., 0., 20.), wrapped, Some(r(112., 137., 48., 20.)), None), Some(r(112., 137., 48., 20.)));
        assert_eq!(word_rect(r(640., 110., 0., 20.), wrapped, None, Some(112.)), Some(r(112., 137., 48., 20.)));
        assert_eq!(word_rect(r(640., 110., 0., 20.), wrapped, None, None), None);
        assert_eq!(word_rect(after, after, None, None), None, "nothing between them");
    }
}
