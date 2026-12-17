//! Finds the shortcut in the stream of key events. No system calls, so all of it can be tested.

use speakup_core::{Mods, Shortcut};

pub const ESCAPE: u16 = 53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    KeyDown { repeat: bool },
    KeyUp,
    /// A modifier went down or came up.
    Modifier,
    Click,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub kind: Kind,
    pub code: u16,
    /// The raw CGEventFlags. Besides the usual bits they tell the left key from the right one.
    pub flags: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Down,
    Up,
    Interrupted,
    Escape,
    UserTyped,
    UserClicked,
    /// For the recorder.
    Record(Input),
}

/// What the app wants right now. Small enough for one atomic number, because the event callback must never wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    pub code: u16,
    pub mods: Mods,
    pub alone: bool,
    pub busy: bool,
    pub recording: bool,
}

impl Wish {
    pub fn new(shortcut: &Shortcut) -> Wish {
        Wish { code: shortcut.code, mods: usual(shortcut.code, shortcut.mods), alone: shortcut.alone, busy: false, recording: false }
    }
    pub fn pack(self) -> u64 {
        self.code as u64 | (self.mods.0 as u64) << 16 | (self.alone as u64) << 24 | (self.busy as u64) << 25 | (self.recording as u64) << 26
    }
    pub fn unpack(n: u64) -> Wish {
        Wish { code: n as u16, mods: Mods((n >> 16) as u8), alone: n >> 24 & 1 == 1, busy: n >> 25 & 1 == 1, recording: n >> 26 & 1 == 1 }
    }
}

#[derive(Default)]
pub struct Machine {
    /// The code of the shortcut while it is down.
    held: Option<u16>,
    /// The lone modifier became part of another combination. It means nothing until it comes up.
    spent: Option<u16>,
    /// Keys whose press was kept from the other apps, one bit for each code. Their repeats and their
    /// release must be kept as well, and nothing else.
    kept: [u64; 2],
}

impl Machine {
    /// The shortcut is not down any more, and nobody told us.
    pub fn let_go(&mut self) -> Option<Output> {
        self.held.take().map(|_| Output::Up)
    }

    /// Asks the keyboard itself for releases that never came: a password field had the keyboard, the Mac
    /// slept, or macOS had switched the tap off. A spent key left behind would make the next press count
    /// for nothing.
    pub fn check(&mut self, is_down: impl Fn(u16) -> bool) -> Option<Output> {
        if self.spent.is_some_and(|code| !is_down(code)) {
            self.spent = None;
            return Some(Output::Up);
        }
        if self.held.is_some_and(|code| !is_down(code)) { self.let_go() } else { None }
    }

    /// macOS had switched the tap off, so keys may have gone by unseen. A lone modifier that is still
    /// held may have become Command-C meanwhile, so it no longer counts as talking.
    pub fn lost_track(&mut self) -> Option<Output> {
        self.interrupt()
    }

    /// The lone modifier that is held became part of another combination. Its release still says Up,
    /// so a dictation that already has words does not stay open.
    fn interrupt(&mut self) -> Option<Output> {
        let held = self.held.filter(|held| modifier_bits(*held).is_some())?;
        (self.held, self.spent) = (None, Some(held));
        Some(Output::Interrupted)
    }

    /// Returns true when the event must not reach any app.
    pub fn input(&mut self, wish: Wish, input: Input) -> (bool, Option<Output>) {
        match input.kind {
            // Command-click and Command-drag.
            Kind::Click => (false, self.interrupt().or(wish.busy.then_some(Output::UserClicked))),
            Kind::Modifier => (false, if wish.recording { Some(Output::Record(input)) } else { self.modifier(wish, input) }),
            Kind::KeyDown { repeat } => self.key_down(wish, input, repeat),
            Kind::KeyUp => {
                let kept = self.is_kept(input.code);
                self.keep(input.code, false);
                (kept, if self.held == Some(input.code) { self.let_go() } else { None })
            }
        }
    }

    fn modifier(&mut self, wish: Wish, input: Input) -> Option<Output> {
        let down = modifier_is_down(input.code, input.flags);
        if !down && self.spent == Some(input.code) {
            self.spent = None;
            return Some(Output::Up);
        }
        if !down && self.held == Some(input.code) {
            return self.let_go();
        }
        // Command-Shift-4, Command-Option-Esc, or the other Command: not talking.
        if down && self.held.is_some_and(|held| held != input.code) {
            return self.interrupt();
        }
        let fresh = self.held.is_none() && self.spent.is_none();
        if down && fresh && wish.alone && input.code == wish.code && only_modifier(input.code, input.flags) {
            self.held = Some(input.code);
            return Some(Output::Down);
        }
        None
    }

    fn key_down(&mut self, wish: Wish, input: Input, repeat: bool) -> (bool, Option<Output>) {
        let Input { code, flags, .. } = input;
        if repeat && self.is_kept(code) {
            return (true, None);
        }
        // A fresh press. If the last release was missed, its mark must not swallow anything now.
        self.keep(code, false);
        if wish.recording {
            self.keep(code, true);
            return (true, (!repeat).then_some(Output::Record(input)));
        }
        let mods = usual(code, mods(flags));
        if !wish.alone && code == wish.code && mods == wish.mods && !repeat {
            self.keep(code, true);
            let first = self.held.replace(code).is_none();
            return (true, first.then_some(Output::Down));
        }
        // The modifiers of the shortcut may still be down, so they do not count here.
        if wish.busy && code == ESCAPE && !repeat && (mods.is_none() || self.held.is_some()) {
            self.keep(code, true);
            return (true, Some(Output::Escape));
        }
        if let Some(interrupted) = self.interrupt() {
            return (false, Some(interrupted));
        }
        (false, wish.busy.then_some(Output::UserTyped))
    }

    fn is_kept(&self, code: u16) -> bool {
        self.kept.get(code as usize / 64).is_some_and(|bits| bits >> (code % 64) & 1 == 1)
    }

    fn keep(&mut self, code: u16, yes: bool) {
        if let Some(bits) = self.kept.get_mut(code as usize / 64) {
            *bits = *bits & !(1 << (code % 64)) | (yes as u64) << (code % 64);
        }
    }
}

const CONTROL: u64 = 0x4_0000;
const OPTION: u64 = 0x8_0000;
const SHIFT: u64 = 0x2_0000;
const COMMAND: u64 = 0x10_0000;
const FN: u64 = 0x80_0000;

/// For a modifier key: the bit both sides share, the bit of this key, the bit of its twin.
fn modifier_bits(code: u16) -> Option<(u64, u64, u64)> {
    Some(match code {
        54 => (COMMAND, 0x10, 0x8),
        55 => (COMMAND, 0x8, 0x10),
        56 => (SHIFT, 0x2, 0x4),
        60 => (SHIFT, 0x4, 0x2),
        58 => (OPTION, 0x20, 0x40),
        61 => (OPTION, 0x40, 0x20),
        59 => (CONTROL, 0x1, 0x2000),
        62 => (CONTROL, 0x2000, 0x1),
        63 => (FN, FN, 0),
        _ => return None,
    })
}

pub fn modifier_is_down(code: u16, flags: u64) -> bool {
    let Some((shared, own, twin)) = modifier_bits(code) else { return false };
    // Some remapping tools set only the shared bit. Then that one has to do.
    flags & own != 0 || (flags & shared != 0 && flags & (own | twin) == 0)
}

/// No other modifier is down, not even the same one on the other side. Caps Lock does not count.
pub fn only_modifier(code: u16, flags: u64) -> bool {
    modifier_bits(code).is_some_and(|(shared, _, twin)| flags & (CONTROL | OPTION | SHIFT | COMMAND | FN) & !shared == 0 && flags & twin == 0)
}

pub fn mods(flags: u64) -> Mods {
    [(CONTROL, Mods::CONTROL), (OPTION, Mods::OPTION), (SHIFT, Mods::SHIFT), (COMMAND, Mods::COMMAND), (FN, Mods::FN)]
        .into_iter()
        .filter(|(bit, _)| flags & bit != 0)
        .fold(Mods::NONE, |all, (_, one)| all.with(one))
}

/// macOS sets the fn bit for arrows, F keys and their neighbours by itself, so it says nothing there.
pub fn usual(code: u16, mods: Mods) -> Mods {
    if function_key(code).is_some() || matches!(code, 114..=117 | 119 | 121 | 123..=126) { Mods(mods.0 & !Mods::FN.0) } else { mods }
}

/// The number of an F key.
pub fn function_key(code: u16) -> Option<u8> {
    const CODES: [u16; 20] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];
    CODES.iter().position(|c| *c == code).map(|i| i as u8 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_OPTION: u64 = OPTION | 0x40;
    const LEFT_OPTION: u64 = OPTION | 0x20;
    const SPACE: u16 = 49;

    fn down(code: u16, flags: u64) -> Input {
        Input { kind: Kind::KeyDown { repeat: false }, code, flags }
    }
    fn repeat(code: u16, flags: u64) -> Input {
        Input { kind: Kind::KeyDown { repeat: true }, code, flags }
    }
    fn up(code: u16, flags: u64) -> Input {
        Input { kind: Kind::KeyUp, code, flags }
    }
    fn modifier(code: u16, flags: u64) -> Input {
        Input { kind: Kind::Modifier, code, flags }
    }
    fn right_option() -> Wish {
        Wish::new(&Shortcut::default())
    }
    fn combination() -> Wish {
        Wish::new(&Shortcut { code: SPACE, mods: Mods::CONTROL.with(Mods::OPTION), alone: false, name: "Space".into() })
    }

    #[test]
    fn a_wish_survives_packing() {
        for wish in [right_option(), combination(), Wish { busy: true, ..right_option() }, Wish { recording: true, ..combination() }] {
            assert_eq!(Wish::unpack(wish.pack()), wish);
        }
    }

    #[test]
    fn a_lone_modifier_by_its_side() {
        let (mut m, wish) = (Machine::default(), right_option());
        assert_eq!(m.input(wish, modifier(58, LEFT_OPTION)), (false, None));
        // The right one joins the left one: not alone.
        assert_eq!(m.input(wish, modifier(61, LEFT_OPTION | 0x40)), (false, None));
        assert_eq!(m.input(wish, modifier(61, LEFT_OPTION)), (false, None));
        assert_eq!(m.input(wish, modifier(58, 0)), (false, None));
        assert_eq!(m.input(wish, modifier(61, RIGHT_OPTION)), (false, Some(Output::Down)));
        assert_eq!(m.input(wish, modifier(61, 0)), (false, Some(Output::Up)));
        // With Caps Lock on, and from a tool that does not say which side it was.
        assert_eq!(m.input(wish, modifier(61, RIGHT_OPTION | 0x1_0000)), (false, Some(Output::Down)));
        assert_eq!(m.input(wish, modifier(61, 0x1_0000)), (false, Some(Output::Up)));
        assert_eq!(m.input(wish, modifier(61, OPTION)), (false, Some(Output::Down)));
        // The left one comes while the right one is held, and the right one goes first.
        // That is a combination of two Options, not talking.
        assert_eq!(m.input(wish, modifier(58, RIGHT_OPTION | 0x20)), (false, Some(Output::Interrupted)));
        assert_eq!(m.input(wish, modifier(61, LEFT_OPTION)), (false, Some(Output::Up)));
        assert_eq!(m.input(wish, modifier(58, 0)), (false, None));
    }

    #[test]
    fn a_lone_modifier_in_another_combination() {
        let (mut m, wish) = (Machine::default(), right_option());
        m.input(wish, modifier(61, RIGHT_OPTION));
        assert_eq!(m.input(wish, down(14, RIGHT_OPTION)), (false, Some(Output::Interrupted)));
        assert_eq!(m.input(wish, up(14, RIGHT_OPTION)), (false, None));
        assert_eq!(m.input(wish, down(15, RIGHT_OPTION)), (false, None));
        assert_eq!(m.input(wish, modifier(61, 0)), (false, Some(Output::Up)));
        assert_eq!(m.input(wish, modifier(61, RIGHT_OPTION)), (false, Some(Output::Down)));
        // Command first, then Option: a normal combination from the start.
        let mut m = Machine::default();
        assert_eq!(m.input(wish, modifier(61, RIGHT_OPTION | COMMAND | 0x8)), (false, None));
    }

    const LEFT_COMMAND: u64 = COMMAND | 0x8;
    const C: u16 = 8;

    fn left_command() -> Wish {
        Wish::new(&Shortcut::modifier(55).unwrap())
    }

    /// Feeds the events in and checks that no app lost a single one of them.
    fn play(m: &mut Machine, wish: Wish, inputs: &[Input]) -> Vec<Output> {
        inputs
            .iter()
            .filter_map(|input| {
                let (keep, output) = m.input(wish, *input);
                assert!(!keep, "{input:?} was kept from the apps");
                output
            })
            .collect()
    }

    #[test]
    fn command_shortcuts_pass_through_left_command() {
        use Output::{Down, Interrupted, Up};
        let click = Input { kind: Kind::Click, code: 0, flags: LEFT_COMMAND };
        let cases: [(&str, Vec<Input>); 7] = [
            ("Command-C", vec![modifier(55, LEFT_COMMAND), down(C, LEFT_COMMAND), up(C, LEFT_COMMAND), modifier(55, 0)]),
            ("Command-Tab twice", vec![modifier(55, LEFT_COMMAND), down(48, LEFT_COMMAND), up(48, LEFT_COMMAND), down(48, LEFT_COMMAND), up(48, LEFT_COMMAND), modifier(55, 0)]),
            // Shift goes down before the 4, which the Mac may keep for itself.
            ("Command-Shift-4", vec![modifier(55, LEFT_COMMAND), modifier(56, LEFT_COMMAND | SHIFT | 0x2), modifier(56, LEFT_COMMAND), modifier(55, 0)]),
            ("Command-click", vec![modifier(55, LEFT_COMMAND), click, modifier(55, 0)]),
            ("Command-drag", vec![modifier(55, LEFT_COMMAND), click, click, modifier(55, 0)]),
            ("both Commands", vec![modifier(55, LEFT_COMMAND), modifier(54, LEFT_COMMAND | 0x10), modifier(54, LEFT_COMMAND), modifier(55, 0)]),
            ("Command-Option-Esc", vec![modifier(55, LEFT_COMMAND), modifier(58, LEFT_COMMAND | LEFT_OPTION), down(ESCAPE, LEFT_COMMAND | LEFT_OPTION), up(ESCAPE, LEFT_COMMAND | LEFT_OPTION), modifier(58, LEFT_COMMAND), modifier(55, 0)]),
        ];
        for busy in [false, true] {
            let wish = Wish { busy, ..left_command() };
            for (name, inputs) in &cases {
                let mut m = Machine::default();
                let heard: Vec<_> = play(&mut m, wish, inputs).into_iter().filter(|o| !matches!(o, Output::UserTyped | Output::UserClicked)).collect();
                assert_eq!(heard, [Down, Interrupted, Up], "{name}, busy {busy}");
                // Nothing is left over: the next hold talks again.
                assert_eq!(play(&mut m, wish, &[modifier(55, LEFT_COMMAND), modifier(55, 0)]), [Down, Up], "{name}");
            }
        }
        // The right Command first, then the left one: never alone.
        let mut m = Machine::default();
        assert!(play(&mut m, left_command(), &[modifier(54, COMMAND | 0x10), modifier(55, COMMAND | 0x18), modifier(55, COMMAND | 0x10), modifier(54, 0)]).is_empty());
    }

    #[test]
    fn missed_releases_are_found_by_asking_the_keyboard() {
        let wish = left_command();
        // Held through sleep or the lock screen.
        let mut m = Machine::default();
        m.input(wish, modifier(55, LEFT_COMMAND));
        assert_eq!(m.check(|_| true), None);
        assert_eq!(m.check(|_| false), Some(Output::Up));
        assert_eq!(m.check(|_| false), None);
        assert_eq!(m.input(wish, modifier(55, LEFT_COMMAND)), (false, Some(Output::Down)));
        // Command-C, and the release of Command was missed: the next press must still talk.
        let mut m = Machine::default();
        m.input(wish, modifier(55, LEFT_COMMAND));
        m.input(wish, down(C, LEFT_COMMAND));
        assert_eq!(m.check(|_| false), Some(Output::Up));
        assert_eq!(m.input(wish, modifier(55, LEFT_COMMAND)), (false, Some(Output::Down)));
    }

    #[test]
    fn a_tap_switched_off_and_on_again() {
        let wish = left_command();
        let mut m = Machine::default();
        assert_eq!(m.lost_track(), None);
        m.input(wish, modifier(55, LEFT_COMMAND));
        // Command-C may have gone by while the tap was off.
        assert_eq!(m.lost_track(), Some(Output::Interrupted));
        assert_eq!(m.input(wish, down(C, LEFT_COMMAND)), (false, None));
        assert_eq!(m.input(wish, modifier(55, 0)), (false, Some(Output::Up)));
        assert_eq!(m.input(wish, modifier(55, LEFT_COMMAND)), (false, Some(Output::Down)));
    }

    #[test]
    fn the_globe_key_with_others() {
        let (mut m, wish) = (Machine::default(), Wish::new(&Shortcut::modifier(63).unwrap()));
        // Fn and an arrow is Page Up; Fn and Control is another combination.
        assert_eq!(play(&mut m, wish, &[modifier(63, FN), down(126, FN), up(126, FN), modifier(63, 0)]), [Output::Down, Output::Interrupted, Output::Up]);
        assert_eq!(play(&mut m, wish, &[modifier(63, FN), modifier(59, FN | CONTROL | 0x1), modifier(59, FN), modifier(63, 0)]), [Output::Down, Output::Interrupted, Output::Up]);
    }

    #[test]
    fn a_combination_is_kept_from_other_apps_until_its_release() {
        let (mut m, wish) = (Machine::default(), combination());
        let held = CONTROL | 0x1 | LEFT_OPTION;
        assert_eq!(m.input(wish, down(SPACE, 0)), (false, None));
        assert_eq!(m.input(wish, up(SPACE, 0)), (false, None));
        assert_eq!(m.input(wish, down(SPACE, held | COMMAND)), (false, None));
        assert_eq!(m.input(wish, up(SPACE, held | COMMAND)), (false, None));
        assert_eq!(m.input(wish, down(SPACE, held)), (true, Some(Output::Down)));
        assert_eq!(m.input(wish, repeat(SPACE, held)), (true, None));
        // The modifiers come up first: the spaces that follow belong to nobody.
        assert_eq!(m.input(wish, modifier(59, LEFT_OPTION)), (false, None));
        assert_eq!(m.input(wish, repeat(SPACE, 0)), (true, None));
        assert_eq!(m.input(wish, up(SPACE, 0)), (true, Some(Output::Up)));
        assert_eq!(m.input(wish, down(SPACE, 0)), (false, None));
    }

    #[test]
    fn a_missed_release_does_not_eat_the_next_key() {
        let (mut m, wish) = (Machine::default(), combination());
        m.input(wish, down(SPACE, CONTROL | OPTION));
        assert_eq!(m.let_go(), Some(Output::Up));
        assert_eq!(m.let_go(), None);
        assert_eq!(m.input(wish, down(SPACE, 0)), (false, None));
        assert_eq!(m.input(wish, up(SPACE, 0)), (false, None));
    }

    #[test]
    fn f_keys_work_with_and_without_the_fn_bit() {
        let wish = Wish::new(&Shortcut { code: 96, mods: Mods::NONE, alone: false, name: "F5".into() });
        let mut m = Machine::default();
        assert_eq!(m.input(wish, down(96, FN)), (true, Some(Output::Down)));
        assert_eq!(m.input(wish, up(96, FN)), (true, Some(Output::Up)));
        assert_eq!(m.input(wish, down(96, 0)), (true, Some(Output::Down)));
        assert_eq!(function_key(90), Some(20));
    }

    #[test]
    fn the_globe_key() {
        let (mut m, wish) = (Machine::default(), Wish::new(&Shortcut::modifier(63).unwrap()));
        assert_eq!(m.input(wish, modifier(63, FN)), (false, Some(Output::Down)));
        assert_eq!(m.input(wish, modifier(63, 0)), (false, Some(Output::Up)));
        // An arrow key carries the fn bit, but is no Globe key.
        assert_eq!(m.input(wish, down(123, FN)), (false, None));
    }

    #[test]
    fn escape_and_the_users_own_keys_while_busy() {
        let (mut m, idle) = (Machine::default(), right_option());
        let busy = Wish { busy: true, ..idle };
        assert_eq!(m.input(idle, down(ESCAPE, 0)), (false, None));
        assert_eq!(m.input(busy, down(ESCAPE, 0)), (true, Some(Output::Escape)));
        assert_eq!(m.input(idle, repeat(ESCAPE, 0)), (true, None));
        assert_eq!(m.input(idle, up(ESCAPE, 0)), (true, None));
        assert_eq!(m.input(busy, down(0, 0)), (false, Some(Output::UserTyped)));
        assert_eq!(m.input(busy, Input { kind: Kind::Click, code: 0, flags: 0 }), (false, Some(Output::UserClicked)));
        assert_eq!(m.input(idle, Input { kind: Kind::Click, code: 0, flags: 0 }), (false, None));
        // While the shortcut itself is held.
        m.input(busy, modifier(61, RIGHT_OPTION));
        assert_eq!(m.input(busy, down(ESCAPE, RIGHT_OPTION)), (true, Some(Output::Escape)));
        // Force quit belongs to the Mac.
        let mut m = Machine::default();
        assert_eq!(m.input(busy, down(ESCAPE, COMMAND | OPTION)), (false, Some(Output::UserTyped)));
    }

    #[test]
    fn nothing_reaches_the_apps_while_recording() {
        let (mut m, wish) = (Machine::default(), Wish { recording: true, ..right_option() });
        let press = down(13, COMMAND);
        assert_eq!(m.input(wish, press), (true, Some(Output::Record(press))));
        assert_eq!(m.input(wish, repeat(13, COMMAND)), (true, None));
        // The recorder is done and this is the new shortcut, but the key is still the old press.
        let new = Wish { code: 13, mods: Mods::COMMAND, alone: false, busy: false, recording: false };
        assert_eq!(m.input(new, repeat(13, COMMAND)), (true, None));
        assert_eq!(m.input(new, up(13, 0)), (true, None));
        assert_eq!(m.input(new, down(13, COMMAND)), (true, Some(Output::Down)));
    }
}
