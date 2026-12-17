//! One dictation, from the first sample to the final text. Runs on the engine's worker thread.
//!
//! Live text only ever grows: every [`Piece::append`] is typed as it comes and never taken back.
use crate::agree::{continues_at, join, needs_space, split};
use crate::redecode::{self, Redecode};
use crate::sound::Sound;
use crate::vad::{FRAME, Vad, activity, pause_end};
use std::time::Instant;
use transcribe_cpp as t;

const MS: usize = 16;

/// How much of the recording is kept, counted back from its end: 10 minutes, about 40 MB.
pub const KEEP_MS: usize = 600_000;

/// After a pause this long a streaming model has forgotten what came before it. So it may as well
/// rest until the next word: that saves power, and silence cannot turn into words.
const REST_MS: usize = 6_000;

/// What the microphone side hands over next. `next` blocks until there is something.
pub enum Input {
    Audio(Vec<f32>),
    /// The key was released: finish what was said.
    End,
    /// Throw the take away.
    Cancel,
}

pub trait Source {
    fn next(&mut self) -> Input;
}

/// How a model gives live text.
#[derive(Debug, Clone, PartialEq)]
pub enum Live {
    /// The model streams by itself and never changes what it said.
    Stream {
        family: Option<t::StreamExtension>,
        /// Start over at a pause once this much audio went in (models with an upper limit).
        renew_after_ms: Option<u32>,
    },
    /// The open segment is decoded again and again.
    Redecode(redecode::Settings),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub live: Live,
    /// Quiet kept in front of the first word.
    pub lead_ms: u32,
    /// Quiet added after the last sample, so that the last word and its full stop come out.
    pub tail_ms: u32,
    /// After the live text, read the whole take once more and report that as the final text.
    pub second_pass: bool,
}

/// New live text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece<'a> {
    /// Add this to what is already written. It may stop in the middle of a word.
    pub append: &'a str,
    /// A guess at what comes next. Show it, never type it. Streaming models have none.
    pub guess: &'a str,
    /// How much audio the model has been given.
    pub heard_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Take {
    /// Everything that was sent as live text.
    pub live: String,
    /// The text to keep: the second pass if there was one, else the live text.
    pub text: String,
    /// The recording, 16 kHz mono, at most the last [`KEEP_MS`].
    pub audio: Vec<f32>,
    pub had_speech: bool,
    /// From the release of the key to the end of the live text, and to the final text.
    pub live_done_ms: f64,
    pub done_ms: f64,
}

pub enum Outcome {
    Finished(Take),
    Cancelled,
}

/// Runs one dictation. `vad` is needed for `Live::Redecode` and wanted for `Live::Stream`: it keeps
/// silence away from the model, which saves work and stops words made up from noise.
pub fn run(
    session: &mut t::Session,
    vad: &mut Vad,
    run: &t::RunOptions,
    set: &Settings,
    src: &mut dyn Source,
    out: &mut dyn FnMut(Piece),
) -> t::Result<Outcome> {
    match whole_take(session, vad, run, set, src, out) {
        Ok(Some(take)) => Ok(Outcome::Finished(take)),
        // every computation can be stopped, and stopped always means cancelled
        Ok(None) | Err(t::Error::Aborted { .. }) => Ok(Outcome::Cancelled),
        Err(e) => Err(e),
    }
}

fn whole_take(
    session: &mut t::Session,
    vad: &mut Vad,
    run: &t::RunOptions,
    set: &Settings,
    src: &mut dyn Source,
    out: &mut dyn FnMut(Piece),
) -> t::Result<Option<Take>> {
    vad.reset();
    let mut take = Take::default();
    let mut sound = Sound::keep_last(KEEP_MS * MS);
    let released = match &set.live {
        Live::Stream { family, renew_after_ms } => {
            let so = t::StreamOptions { family: family.clone(), ..Default::default() };
            stream(session, vad, run, &so, set, *renew_after_ms, src, out, &mut take, &mut sound)?
        }
        Live::Redecode(r) => repeat(session, vad, run, r, src, out, &mut take, &mut sound)?,
    };
    let Some(released) = released else { return Ok(None) };
    let is_whole = sound.is_whole();
    take.audio = sound.into_pcm();
    take.live_done_ms = released.elapsed().as_secs_f64() * 1e3;
    take.text = take.live.trim().to_string();
    if set.second_pass && take.had_speech && is_whole {
        let mut whole = take.audio.clone();
        whole.extend(std::iter::repeat_n(0.0, set.tail_ms as usize * MS));
        match session.run(&whole, run) {
            Ok(r) if !r.text.trim().is_empty() => take.text = r.text.trim().to_string(),
            Ok(_) => {}
            Err(e @ t::Error::Aborted { .. }) => return Err(e),
            Err(e) => log::warn!("second pass failed, keeping the live text: {e}"),
        }
    }
    take.done_ms = released.elapsed().as_secs_f64() * 1e3;
    Ok(Some(take))
}

/// Most audio given to the model in one call, so that a backlog still shows up word by word.
const BITE: usize = 320 * MS;

/// What one stream has handed out. The library promises that committed text never changes; typed
/// words cannot be taken back, so a broken promise must not reach the cursor either.
#[derive(Default)]
struct Sent(String);

impl Sent {
    /// The part of `text` that is new.
    fn new_in(&mut self, text: &str, last: bool) -> String {
        let new = match text.strip_prefix(self.0.as_str()) {
            Some(new) => new.to_string(),
            None if last => {
                let all = split(text);
                join(&all[continues_at(&split(&self.0), &all)..], String::new(), self.0.chars().last())
            }
            None => return String::new(),
        };
        let new = if self.0.trim().is_empty() { new.trim_start() } else { &new };
        if !new.is_empty() {
            self.0 = text.to_string();
        }
        new.to_string()
    }
}

/// A model that repeats itself or hits its limit has still said something, and can start again.
fn can_go_on<T>(r: t::Result<T>) -> t::Result<Option<T>> {
    match r {
        Ok(x) => Ok(Some(x)),
        Err(e @ (t::Error::OutputTruncated { .. } | t::Error::OutputRepetition { .. } | t::Error::InputTooLong(_))) => {
            log::warn!("speech: starting a new stream: {e}");
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

#[allow(clippy::too_many_arguments)]
fn stream(
    session: &mut t::Session,
    vad: &mut Vad,
    run: &t::RunOptions,
    so: &t::StreamOptions,
    set: &Settings,
    renew_after_ms: Option<u32>,
    src: &mut dyn Source,
    out: &mut dyn FnMut(Piece),
    take: &mut Take,
    sound: &mut Sound,
) -> t::Result<Option<Instant>> {
    let lead = set.lead_ms as usize * MS;
    let mut fed = 0; // samples already given to the model, or skipped as quiet
    loop {
        // wait for speech; the model is not bothered with quiet
        let begin = loop {
            if let Some((first, _)) = activity(vad.probs(), fed / FRAME, 0.5, 2).speech {
                break (first * FRAME).saturating_sub(lead).max(fed);
            }
            fed = fed.max(sound.len().saturating_sub(lead + 8 * FRAME));
            match src.next() {
                Input::Audio(a) => {
                    vad.feed(&a)?;
                    sound.push(&a);
                }
                Input::End => return Ok(Some(Instant::now())),
                Input::Cancel => return Ok(None),
            }
        };
        take.had_speech = true;
        fed = begin;
        let mut st = session.stream(run, so)?;
        let mut sent = Sent::default();
        let mut emit = |st: &t::Stream, take: &mut Take, fed: usize, last: bool| {
            let x = st.text();
            let all = if last && x.full.starts_with(x.committed.as_str()) { &x.full } else { &x.committed };
            let first = sent.0.is_empty();
            let new = sent.new_in(all, last);
            if new.is_empty() && x.tentative.is_empty() {
                return;
            }
            let gap = match (take.live.chars().last(), new.chars().next()) {
                (Some(a), Some(b)) if first && needs_space(a, b) => " ",
                _ => "",
            };
            let append = format!("{gap}{new}");
            take.live.push_str(&append);
            let guess = if last { "" } else { x.tentative.as_str() };
            out(Piece { append: &append, guess, heard_ms: (fed / MS) as u64 });
        };
        // one stream, until a long pause or the end
        loop {
            let mut broken = false;
            while fed < sound.len() && !broken {
                let end = (fed + BITE).min(sound.len());
                let update = can_go_on(st.feed(sound.part(fed, end)))?;
                fed = end;
                broken = update.is_none();
                if update.is_none_or(|u| u.committed_changed || u.tentative_changed) {
                    emit(&st, take, fed, broken);
                }
            }
            if broken {
                break;
            }
            match src.next() {
                Input::Audio(a) => {
                    vad.feed(&a)?;
                    sound.push(&a);
                    let quiet = activity(vad.probs(), begin / FRAME, 0.5, 2).quiet * FRAME;
                    let is_long = renew_after_ms.is_some_and(|limit| fed - begin > limit as usize * MS);
                    // A backlog can hold a long pause with words behind it. A stream that runs through
                    // such a pause loses the first words after it, so it ends right at the pause.
                    let pause = pause_end(vad.probs(), begin / FRAME, 0.5, 2, REST_MS * MS / FRAME).map(|end| end * FRAME);
                    if pause.is_some() || (is_long && quiet > 500 * MS) {
                        let to = pause.unwrap_or(sound.len()).clamp(fed, sound.len());
                        let whole = to == fed || can_go_on(st.feed(sound.part(fed, to)))?.is_some();
                        fed = to;
                        if whole {
                            can_go_on(st.finalize())?;
                        }
                        emit(&st, take, fed, true);
                        drop(st);
                        close(session, run, set, vad, sound, (begin, fed), take, out)?;
                        break;
                    }
                }
                Input::End => {
                    let released = Instant::now();
                    // finalize gives the last word its lookahead itself, as silence
                    can_go_on(st.finalize())?;
                    emit(&st, take, fed, true);
                    drop(st);
                    close(session, run, set, vad, sound, (begin, fed), take, out)?;
                    return Ok(Some(released));
                }
                Input::Cancel => return Ok(None),
            }
        }
    }
}

/// Most sound read again for the closing mark: enough for the last sentence.
const MARK_WINDOW: usize = 6_000 * MS;

/// Marks that close a sentence.
const CLOSING: [char; 3] = ['.', '?', '!'];

/// Parakeet Unified's stream never writes the mark after its last word ("my plan" where one decode
/// of the same sound says "my plan?"), so sentences on both sides of a rest ran together. The end
/// of the stream is read once more in one go, and its closing mark is added when it closes the
/// same last word. Only the mark is taken: the words stay the stream's own.
#[allow(clippy::too_many_arguments)]
fn close(
    session: &mut t::Session,
    run: &t::RunOptions,
    set: &Settings,
    vad: &Vad,
    sound: &Sound,
    (begin, to): (usize, usize),
    take: &mut Take,
    out: &mut dyn FnMut(Piece),
) -> t::Result<()> {
    let Some(last) = take.live.split_whitespace().last() else { return Ok(()) };
    if !last.ends_with(char::is_alphanumeric) {
        return Ok(());
    }
    let spoke_until = activity(vad.probs(), begin / FRAME, 0.5, 2).speech.map_or(to, |(_, end)| end * FRAME);
    let end = (spoke_until + set.tail_ms as usize * MS).clamp(begin, to);
    let mut pcm = sound.part(end.saturating_sub(MARK_WINDOW).max(begin), end).to_vec();
    pcm.extend(std::iter::repeat_n(0.0, set.tail_ms as usize * MS));
    let text = match session.run(&pcm, run) {
        Ok(r) => r.text,
        Err(e @ t::Error::Aborted { .. }) => return Err(e),
        Err(e) => {
            log::warn!("speech: no closing mark: {e}");
            return Ok(());
        }
    };
    let mark = mark_after(&text, last);
    if !mark.is_empty() {
        take.live.push_str(mark);
        out(Piece { append: mark, guess: "", heard_ms: (to / MS) as u64 });
    }
    Ok(())
}

/// The closing mark of `text` when its last word is `last`.
fn mark_after<'a>(text: &'a str, last: &str) -> &'a str {
    let Some(end) = text.split_whitespace().last() else { return "" };
    let word = end.trim_end_matches(CLOSING);
    if word.to_lowercase() == last.to_lowercase() { &end[word.len()..] } else { "" }
}

#[allow(clippy::too_many_arguments)]
fn repeat(
    session: &mut t::Session,
    vad: &mut Vad,
    run: &t::RunOptions,
    set: &redecode::Settings,
    src: &mut dyn Source,
    out: &mut dyn FnMut(Piece),
    take: &mut Take,
    sound: &mut Sound,
) -> t::Result<Option<Instant>> {
    let mut live = Redecode::new(session, vad, sound, run.clone(), set.clone());
    let mut released = None;
    loop {
        let step = match src.next() {
            Input::Audio(a) => live.feed(&a)?,
            Input::End => {
                released = Some(Instant::now());
                live.finish()?
            }
            Input::Cancel => return Ok(None),
        };
        if step.decoded {
            take.live.push_str(&step.committed);
            take.had_speech = true;
            out(Piece { append: &step.committed, guess: &step.tentative, heard_ms: live.heard_ms() });
        }
        if released.is_some() {
            return Ok(released);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_only_adds() {
        let mut s = Sent::default();
        assert_eq!(s.new_in(" Hello", false), "Hello");
        assert_eq!(s.new_in(" Hello wor", false), " wor");
        assert_eq!(s.new_in(" Hello world, how", false), "ld, how");
        // a model that changes its mind waits, and the end still fits behind what stands there
        assert_eq!(s.new_in(" Hello word, how are", false), "");
        assert_eq!(s.new_in(" Hello word, how are you", true), " are you");
    }

    #[test]
    fn a_closing_mark_needs_the_same_last_word() {
        assert_eq!(mark_after("Can you tell Sarah it moved to four o'clock?", "o'clock"), "?");
        assert_eq!(mark_after("my plan.", "Plan"), ".");
        assert_eq!(mark_after("my plans.", "plan"), "");
        assert_eq!(mark_after("my plan", "plan"), "");
        assert_eq!(mark_after("", "plan"), "");
    }

    #[test]
    fn a_stream_without_words_adds_nothing() {
        let mut s = Sent::default();
        assert_eq!(s.new_in("", false), "");
        assert_eq!(s.new_in(" ", false), "");
        assert_eq!(s.new_in(" Yes.", true), "Yes.");
    }
}
