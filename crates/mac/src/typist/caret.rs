//! Where the text cursor of the field is on the screen, so that new words can be lit up.
//! Reads positions only, never text. Asked on the typing thread, never on the main one.

use super::Rect;
use crate::ax::Ax;
use objc2_core_foundation::{CFRetained, CFType};
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayBounds, CGGetActiveDisplayList};

/// How long one question may take. Chromium answers in microseconds; a hung app must not hold up the typing.
const LIMIT: f32 = 0.05;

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
}

impl Caret {
    pub fn new(field: Ax) -> Caret {
        field.limit(LIMIT);
        Caret { field, way: None, line_left: None }
    }

    /// The cursor now, if the app tells it in a way that makes sense. The way that worked is tried first next time.
    pub fn mark(&mut self) -> Option<Mark> {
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
                let mut rect = Rect::from(self.field.range_bounds(at, 0).ok()?);
                if rect.h <= 0. && at > 0 {
                    rect = edge(self.field.range_bounds(at - 1, 1).ok()?);
                }
                Some(Mark { rect, at: At::Range(at) })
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
