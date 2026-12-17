//! The key that starts a dictation: one key with modifiers, or a modifier alone.

use serde::{Deserialize, Serialize};

/// Modifier keys, as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mods(pub u8);

impl Mods {
    pub const NONE: Mods = Mods(0);
    pub const CONTROL: Mods = Mods(1);
    pub const OPTION: Mods = Mods(2);
    pub const SHIFT: Mods = Mods(4);
    pub const COMMAND: Mods = Mods(8);
    pub const FN: Mods = Mods(16);

    pub const fn has(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }
    pub const fn with(self, other: Mods) -> Mods {
        Mods(self.0 | other.0)
    }
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
    /// In the order macOS writes them.
    pub fn symbols(self) -> String {
        [(Mods::FN, "fn "), (Mods::CONTROL, "⌃"), (Mods::OPTION, "⌥"), (Mods::SHIFT, "⇧"), (Mods::COMMAND, "⌘")]
            .into_iter()
            .filter(|(m, _)| self.has(*m))
            .map(|(_, s)| s)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shortcut {
    /// The Mac's key code. For a modifier alone it is the code of that modifier, so left and right differ.
    pub code: u16,
    /// Modifiers held together with the key. Empty for a modifier alone.
    pub mods: Mods,
    /// The key is itself a modifier, such as right Option.
    pub alone: bool,
    /// The key's name in the user's keyboard layout: "Right Option", "Space", "W".
    pub name: String,
}

impl Default for Shortcut {
    fn default() -> Self {
        Shortcut::modifier(61).expect("right Option is a modifier")
    }
}

impl Shortcut {
    /// A modifier key alone, by its key code.
    pub fn modifier(code: u16) -> Option<Shortcut> {
        let name = match code {
            54 => "Right Command",
            55 => "Left Command",
            56 => "Left Shift",
            57 => "Caps Lock",
            58 => "Left Option",
            59 => "Left Control",
            60 => "Right Shift",
            61 => "Right Option",
            62 => "Right Control",
            63 => "Globe",
            _ => return None,
        };
        Some(Shortcut { code, mods: Mods::NONE, alone: true, name: name.into() })
    }

    /// The modifier this key is, when it is one.
    pub fn own_modifier(&self) -> Option<Mods> {
        Some(match self.code {
            54 | 55 => Mods::COMMAND,
            56 | 60 => Mods::SHIFT,
            58 | 61 => Mods::OPTION,
            59 | 62 => Mods::CONTROL,
            63 => Mods::FN,
            _ => return None,
        })
    }

    /// Short, for a key cap: "⌥", "⌃⌥Space".
    pub fn symbol(&self) -> String {
        match self.own_modifier().filter(|_| self.alone) {
            Some(Mods::FN) => "fn".into(),
            Some(own) => own.symbols(),
            None => format!("{}{}", self.mods.symbols(), self.name),
        }
    }

    /// In words, for a sentence: "Right Option", "⌃⌥Space".
    pub fn label(&self) -> String {
        if self.alone { self.name.clone() } else { self.symbol() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_like_macos_writes_them() {
        assert_eq!(Shortcut::default().label(), "Right Option");
        assert_eq!(Shortcut::default().symbol(), "⌥");
        let space = Shortcut { code: 49, mods: Mods::CONTROL.with(Mods::OPTION), alone: false, name: "Space".into() };
        assert_eq!(space.label(), "⌃⌥Space");
        assert_eq!(Shortcut::modifier(63).unwrap().symbol(), "fn");
        assert!(Shortcut::modifier(13).is_none());
    }
}
