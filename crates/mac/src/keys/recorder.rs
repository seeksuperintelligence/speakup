//! "Press the keys you want": turns what the user presses into a shortcut, or says why it cannot be one.

use super::KeyEvent;
use super::machine::{ESCAPE, Input, Kind, function_key, modifier_is_down, mods, only_modifier, usual};
use speakup_core::{Mods, Shortcut};

const CAPS_LOCK: u16 = 57;

const BLOCKS_TYPING: &str = "That would block typing it";
const NEEDED: &str = "You need that key for other things";
const MAC_USES_IT: &str = "Your Mac uses that one";
const TERMINALS_USE_IT: &str = "Terminals use that one";
const TWO_MODIFIERS: &str = "Add a key, or press one of them alone";
const CAPS: &str = "Caps Lock cannot be held down";

#[derive(Default)]
pub struct Recorder {
    /// The modifier that went down first and has no company so far.
    lone: Option<u16>,
    /// All modifiers since the hands were off the keyboard, when there was more than one.
    several: Mods,
}

impl Recorder {
    /// `name` gives the name of a key in the user's keyboard layout.
    pub fn input(&mut self, input: Input, name: impl Fn(u16) -> String) -> KeyEvent {
        match input.kind {
            Kind::Modifier => self.modifier(input),
            _ => {
                *self = Recorder::default();
                key(input.code, usual(input.code, mods(input.flags)), name(input.code))
            }
        }
    }

    fn modifier(&mut self, Input { code, flags, .. }: Input) -> KeyEvent {
        if code == CAPS_LOCK {
            return KeyEvent::Refused { tried: "Caps Lock".into(), why: CAPS };
        }
        let held = mods(flags);
        if modifier_is_down(code, flags) {
            if only_modifier(code, flags) {
                (self.lone, self.several) = (Some(code), Mods::NONE);
            } else {
                (self.lone, self.several) = (None, self.several.with(held));
            }
        } else if held.is_none() {
            let Recorder { lone, several } = std::mem::take(self);
            if let Some(shortcut) = lone.filter(|lone| *lone == code).and_then(Shortcut::modifier) {
                return KeyEvent::Recorded(shortcut);
            }
            if !several.is_none() {
                return KeyEvent::Refused { tried: symbols(several), why: TWO_MODIFIERS };
            }
        }
        KeyEvent::Held(symbols(held))
    }
}

fn symbols(mods: Mods) -> String {
    mods.symbols().trim_end().to_string()
}

fn key(code: u16, mods: Mods, name: String) -> KeyEvent {
    if code == ESCAPE && mods.is_none() {
        return KeyEvent::RecordingCancelled;
    }
    let shortcut = Shortcut { code, mods, alone: false, name };
    match refusal(&shortcut) {
        Some(why) => KeyEvent::Refused { tried: shortcut.symbol(), why },
        None => KeyEvent::Recorded(shortcut),
    }
}

/// Why this cannot be the shortcut. Compares letters by name, because ⌘Q is where the layout has its Q.
fn refusal(shortcut: &Shortcut) -> Option<&'static str> {
    const C: Mods = Mods::CONTROL;
    const O: Mods = Mods::OPTION;
    const S: Mods = Mods::SHIFT;
    const M: Mods = Mods::COMMAND;
    if function_key(shortcut.code).is_some() {
        return None;
    }
    let name = shortcut.name.as_str();
    let is = |names: &[&str]| names.contains(&name);
    let without_shift = Mods(shortcut.mods.0 & !S.0);
    if without_shift.is_none() {
        let prints = name == "Space" || name.starts_with("Keypad") || name.chars().count() == 1;
        // Arrows are one character long too.
        return Some(if prints && !is(ARROWS) { BLOCKS_TYPING } else { NEEDED });
    }
    // Moving the cursor, switching spaces and deleting words, with any one modifier.
    let one = without_shift.0.count_ones() == 1;
    if name == "Esc" || one && without_shift != Mods::FN && (is(ARROWS) || is(&["Delete", "Forward Delete", "Tab"])) {
        return Some(MAC_USES_IT);
    }
    let taken = match without_shift {
        M if shortcut.mods.has(S) && is(&["3", "4", "5", "6"]) => true,
        M => is(&["Q", "W", "C", "V", "X", "A", "Z", "S", "N", "O", "P", "T", "F", "H", "M", "Space", "Return", ",", "`"]),
        m if m == C.with(M) => is(&["Q", "F", "Space"]),
        m if m == O.with(M) => is(&["D", "H", "M", "V", "W", "Space"]),
        Mods::FN => is(&["A", "C", "D", "E", "F", "H", "M", "N", "Q"]),
        C if is(&["C", "D", "Z"]) => return Some(TERMINALS_USE_IT),
        _ => false,
    };
    taken.then_some(MAC_USES_IT)
}

const ARROWS: &[&str] = &["←", "→", "↑", "↓"];

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROL: u64 = 0x4_0001;
    const OPTION_RIGHT: u64 = 0x8_0040;
    const SHIFT: u64 = 0x2_0002;
    const COMMAND: u64 = 0x10_0008;
    const FN: u64 = 0x80_0000;

    fn name(code: u16) -> String {
        match code {
            0 => "A",
            12 => "Q",
            13 => "W",
            38 => "J",
            18 => "1",
            49 => "Space",
            36 => "Return",
            48 => "Tab",
            96 => "F5",
            123 => "←",
            8 => "C",
            14 => "E",
            _ => "?",
        }
        .into()
    }
    fn press(r: &mut Recorder, code: u16, flags: u64) -> KeyEvent {
        r.input(Input { kind: Kind::KeyDown { repeat: false }, code, flags }, name)
    }
    fn modifier(r: &mut Recorder, code: u16, flags: u64) -> KeyEvent {
        r.input(Input { kind: Kind::Modifier, code, flags }, name)
    }
    fn why(code: u16, flags: u64) -> Option<&'static str> {
        match press(&mut Recorder::default(), code, flags) {
            KeyEvent::Refused { why, .. } => Some(why),
            KeyEvent::Recorded(_) => None,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn shows_what_is_held_and_takes_the_first_combination() {
        let mut r = Recorder::default();
        assert_eq!(modifier(&mut r, 59, CONTROL), KeyEvent::Held("⌃".into()));
        assert_eq!(modifier(&mut r, 61, CONTROL | OPTION_RIGHT), KeyEvent::Held("⌃⌥".into()));
        let KeyEvent::Recorded(shortcut) = press(&mut r, 49, CONTROL | OPTION_RIGHT) else { panic!() };
        assert_eq!(shortcut.label(), "⌃⌥Space");
        assert_eq!((shortcut.code, shortcut.alone), (49, false));
    }

    #[test]
    fn a_modifier_alone_counts_when_it_comes_up() {
        let mut r = Recorder::default();
        assert_eq!(modifier(&mut r, 61, OPTION_RIGHT), KeyEvent::Held("⌥".into()));
        assert_eq!(modifier(&mut r, 61, 0), KeyEvent::Recorded(Shortcut::modifier(61).unwrap()));
        assert_eq!(modifier(&mut r, 63, FN), KeyEvent::Held("fn".into()));
        assert_eq!(modifier(&mut r, 63, 0), KeyEvent::Recorded(Shortcut::modifier(63).unwrap()));
    }

    #[test]
    fn two_modifiers_without_a_key_are_explained() {
        let mut r = Recorder::default();
        modifier(&mut r, 59, CONTROL);
        modifier(&mut r, 61, CONTROL | OPTION_RIGHT);
        assert_eq!(modifier(&mut r, 59, OPTION_RIGHT), KeyEvent::Held("⌥".into()));
        assert_eq!(modifier(&mut r, 61, 0), KeyEvent::Refused { tried: "⌃⌥".into(), why: TWO_MODIFIERS });
        // And the next try starts fresh, also after a refused key.
        modifier(&mut r, 55, COMMAND);
        assert!(matches!(press(&mut r, 12, COMMAND), KeyEvent::Refused { .. }));
        assert_eq!(modifier(&mut r, 55, 0), KeyEvent::Held("".into()));
    }

    #[test]
    fn escape_leaves() {
        assert_eq!(press(&mut Recorder::default(), ESCAPE, 0), KeyEvent::RecordingCancelled);
    }

    #[test]
    fn keys_people_need_stay_free() {
        for (code, flags) in [(0, 0), (0, SHIFT), (18, 0), (49, 0), (49, SHIFT)] {
            assert_eq!(why(code, flags), Some(BLOCKS_TYPING), "{code}");
        }
        for (code, flags) in [(36, 0), (123, FN), (48, 0)] {
            assert_eq!(why(code, flags), Some(NEEDED), "{code}");
        }
        for (code, flags) in [(12, COMMAND), (13, COMMAND), (48, COMMAND), (48, COMMAND | SHIFT), (49, COMMAND), (12, COMMAND | CONTROL), (123, CONTROL | FN), (14, FN)] {
            assert_eq!(why(code, flags), Some(MAC_USES_IT), "{code}");
        }
        assert_eq!(why(8, CONTROL), Some(TERMINALS_USE_IT));
        for (code, flags) in [(49, OPTION_RIGHT), (49, CONTROL), (96, 0), (96, FN), (38, COMMAND), (38, COMMAND | SHIFT), (49, FN), (0, CONTROL | OPTION_RIGHT)] {
            assert_eq!(why(code, flags), None, "{code}");
        }
    }
}
