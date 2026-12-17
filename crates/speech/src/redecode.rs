//! Live text from a model that cannot stream: decode the open segment again every few hundred
//! milliseconds, hand out words that two passes agree on, close the segment at a pause.
use crate::agree::{Agreement, Sure, join};
use crate::sound::Sound;
use crate::vad::{FRAME, Vad, activity, quietest};
use std::time::{Duration, Instant};
use transcribe_cpp as t;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// New audio needed before another pass.
    pub interval_ms: u32,
    /// Share of the time the model may be busy; slow models get fewer passes, not a backlog.
    pub max_duty: f32,
    /// Passes that must agree, and newest words that always wait.
    pub agree: usize,
    pub hold: usize,
    /// After this much quiet the last word is complete and need not wait for another one.
    pub settle_ms: u32,
    /// A pause this long closes the segment for good.
    pub cut_silence_ms: u32,
    /// From this length on, a shorter pause will do; at `max_segment_ms` it is cut at the quietest point.
    pub soft_segment_ms: u32,
    pub max_segment_ms: u32,
    /// Quiet kept in front of speech, and silence added behind the last word.
    pub lead_ms: u32,
    pub tail_ms: u32,
    /// The segment is padded with silence up to this length.
    pub min_input_ms: u32,
    pub vad_on: f32,
    /// Voiced audio needed before the model is asked at all.
    pub min_speech_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interval_ms: 300,
            max_duty: 0.6,
            agree: 2,
            hold: 1,
            settle_ms: 250,
            cut_silence_ms: 1_500,
            soft_segment_ms: 12_000,
            max_segment_ms: 20_000,
            lead_ms: 300,
            tail_ms: 200,
            min_input_ms: 1_000,
            vad_on: 0.5,
            min_speech_ms: 96,
        }
    }
}

/// What one call to [`Redecode::feed`] changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    /// Words to append. They never change again.
    pub committed: String,
    /// The current guess for what follows.
    pub tentative: String,
    pub decoded: bool,
    pub closed_segment: bool,
}

pub struct Redecode<'a> {
    session: &'a mut t::Session,
    run: t::RunOptions,
    vad: &'a mut Vad,
    set: Settings,
    sound: &'a mut Sound,
    /// First sample of the open segment.
    start: usize,
    last_pass: usize,
    last_cost: Duration,
    agree: Agreement,
    /// The last letter handed out.
    wrote: Option<char>,
    pub passes: usize,
}

const MS: usize = 16;

impl<'a> Redecode<'a> {
    pub fn new(session: &'a mut t::Session, vad: &'a mut Vad, sound: &'a mut Sound, run: t::RunOptions, set: Settings) -> Self {
        vad.reset();
        let agree = Agreement::new(set.agree, set.hold);
        Redecode { session, run, vad, set, sound, start: 0, last_pass: 0, last_cost: Duration::ZERO, agree, wrote: None, passes: 0 }
    }

    pub fn heard_ms(&self) -> u64 {
        (self.sound.len() / MS) as u64
    }

    /// Takes new microphone audio and, when it is time, makes one pass over the open segment.
    pub fn feed(&mut self, pcm: &[f32]) -> t::Result<Step> {
        self.sound.push(pcm);
        self.vad.feed(pcm)?;
        let min_speech = (self.set.min_speech_ms as usize * MS).div_ceil(FRAME);
        let a = activity(self.vad.probs(), self.start / FRAME, self.set.vad_on, min_speech);
        let Some((first, last)) = a.speech else {
            // nothing but quiet: keep just enough to not lose the start of a word
            let keep = self.set.lead_ms as usize * MS;
            if self.agree.committed().is_empty() && self.agree.tentative().is_empty() {
                self.start = self.start.max(self.sound.len().saturating_sub(keep + 10 * FRAME));
                self.last_pass = self.last_pass.max(self.start);
            }
            return Ok(Step::default());
        };
        let begin = (first * FRAME).saturating_sub(self.set.lead_ms as usize * MS).max(self.start);
        let len = self.sound.len() - begin;
        let quiet_ms = a.quiet * FRAME / MS;
        let long = len > self.set.soft_segment_ms as usize * MS;
        let need = if long { self.set.cut_silence_ms.min(400) } else { self.set.cut_silence_ms };
        if quiet_ms >= need as usize {
            let end = (last * FRAME + self.set.tail_ms as usize * MS).min(self.sound.len());
            return self.close(begin, end, end);
        }
        if len > self.set.max_segment_ms as usize * MS {
            // no pause at all: cut where it is quietest in the last third
            let from = (begin + len * 2 / 3) / FRAME;
            let to = self.sound.len() / FRAME;
            let cut = quietest(self.vad.probs(), from..to).map_or(self.sound.len(), |f| f * FRAME + FRAME / 2);
            return self.close(begin, cut, cut);
        }
        // in a pause one pass is enough: the model has heard every word to its end
        let settle = self.set.settle_ms as usize;
        let paused = quiet_ms >= settle;
        if paused {
            if self.last_pass >= last * FRAME + settle * MS {
                return Ok(Step::default());
            }
        } else {
            let fresh = self.sound.len() - self.last_pass;
            let by_cost = self.last_cost.as_secs_f32() / self.set.max_duty.max(0.05) * 16_000.0;
            if fresh < (self.set.interval_ms as usize * MS).max(by_cost as usize) {
                return Ok(Step::default());
            }
        }
        let text = self.decode(begin, self.sound.len(), false)?;
        let sure = self.agree.update(&text, paused);
        Ok(Step { committed: self.append(&sure), tentative: join(self.agree.tentative(), String::new(), self.wrote), decoded: true, closed_segment: false })
    }

    /// The key is released: what is left in the open segment becomes final.
    pub fn finish(&mut self) -> t::Result<Step> {
        let min_speech = (self.set.min_speech_ms as usize * MS).div_ceil(FRAME);
        let a = activity(self.vad.probs(), self.start / FRAME, self.set.vad_on, min_speech);
        let begin = match a.speech {
            Some((first, _)) => (first * FRAME).saturating_sub(self.set.lead_ms as usize * MS).max(self.start),
            None => return Ok(Step::default()),
        };
        self.close(begin, self.sound.len(), self.sound.len())
    }

    fn close(&mut self, begin: usize, end: usize, next: usize) -> t::Result<Step> {
        let text = self.decode(begin, end, true)?;
        let sure = self.agree.finish(&text);
        self.start = next;
        self.last_pass = next;
        Ok(Step { committed: self.append(&sure), tentative: String::new(), decoded: true, closed_segment: true })
    }

    fn decode(&mut self, begin: usize, end: usize, last: bool) -> t::Result<String> {
        let mut input = self.sound.part(begin, end).to_vec();
        if last {
            input.extend(std::iter::repeat_n(0.0, self.set.tail_ms as usize * MS));
        }
        let min = self.set.min_input_ms as usize * MS;
        if input.len() < min {
            input.resize(min, 0.0);
        }
        self.last_pass = self.sound.len();
        self.passes += 1;
        let t0 = Instant::now();
        let r = self.session.run(&input, &self.run);
        self.last_cost = t0.elapsed();
        match r {
            Ok(x) => Ok(x.text),
            // a loop or a cut-off answer still has a usable beginning
            Err(t::Error::OutputRepetition { partial, .. } | t::Error::OutputTruncated { partial, .. }) => {
                Ok(partial.map(|p| p.text).unwrap_or_default())
            }
            Err(e) => Err(e),
        }
    }

    fn append(&mut self, sure: &Sure) -> String {
        let text = sure.text(self.wrote);
        self.wrote = text.chars().last().or(self.wrote);
        text
    }
}
