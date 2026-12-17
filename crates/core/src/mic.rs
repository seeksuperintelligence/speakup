//! Microphones.

use serde::{Deserialize, Serialize};

/// Which microphone SpeakUp listens to. It never changes the Mac's own setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MicChoice {
    /// Follows the input chosen in System Settings.
    #[default]
    SameAsMac,
    /// One device, by the id that survives unplugging. The name is kept to show it while it is away.
    Device { uid: String, name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    BuiltIn,
    Usb,
    Bluetooth,
    /// Display, Thunderbolt, PCI and the like.
    Wired,
    /// The microphone of a nearby iPhone.
    Phone,
    /// Made by software, such as OBS or Zoom.
    Virtual,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Connection::BuiltIn => "Built in",
            Connection::Usb => "USB",
            Connection::Bluetooth => "Bluetooth",
            Connection::Wired => "Wired",
            Connection::Phone => "iPhone",
            Connection::Virtual => "Virtual",
        }
    }
}

/// An input the Mac has right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub uid: String,
    pub name: String,
    pub connection: Connection,
    /// The Mac's own choice.
    pub is_default: bool,
}

/// Real inputs first, then the virtual ones, each by name.
pub fn sort(mics: &mut [Mic]) {
    mics.sort_by(|a, b| {
        (a.connection == Connection::Virtual, a.name.to_lowercase()).cmp(&(b.connection == Connection::Virtual, b.name.to_lowercase()))
    });
}

impl MicChoice {
    /// The microphone this choice means right now: the chosen one, or the Mac's when that one is away.
    pub fn resolve<'a>(&self, mics: &'a [Mic]) -> Option<&'a Mic> {
        let default = || mics.iter().find(|m| m.is_default).or_else(|| mics.first());
        match self {
            MicChoice::SameAsMac => default(),
            MicChoice::Device { uid, .. } => mics.iter().find(|m| m.uid == *uid).or_else(default),
        }
    }

    /// The chosen microphone is not plugged in, so another one stands in for it.
    pub fn is_away(&self, mics: &[Mic]) -> bool {
        matches!(self, MicChoice::Device { uid, .. } if !mics.iter().any(|m| m.uid == *uid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mic(uid: &str, connection: Connection, is_default: bool) -> Mic {
        Mic { uid: uid.into(), name: uid.into(), connection, is_default }
    }

    #[test]
    fn falls_back_to_the_macs_choice_and_comes_back() {
        let all = [mic("pods", Connection::Bluetooth, true), mic("usb", Connection::Usb, false)];
        let chosen = MicChoice::Device { uid: "usb".into(), name: "usb".into() };
        assert_eq!(chosen.resolve(&all).unwrap().uid, "usb");
        assert!(!chosen.is_away(&all));
        assert_eq!(chosen.resolve(&all[..1]).unwrap().uid, "pods");
        assert!(chosen.is_away(&all[..1]));
        assert_eq!(MicChoice::SameAsMac.resolve(&all).unwrap().uid, "pods");
        assert!(MicChoice::SameAsMac.resolve(&[]).is_none());
    }

    #[test]
    fn virtual_inputs_come_last() {
        let mut all = vec![mic("a obs", Connection::Virtual, false), mic("z usb", Connection::Usb, false), mic("b mac", Connection::BuiltIn, true)];
        sort(&mut all);
        assert_eq!(all.iter().map(|m| m.uid.as_str()).collect::<Vec<_>>(), ["b mac", "z usb", "a obs"]);
    }
}
