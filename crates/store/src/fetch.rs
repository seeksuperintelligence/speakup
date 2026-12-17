//! Gets one file over HTTPS and goes on where it stopped when the connection breaks.

use crate::downloads::{Inner, Rules, Run, Source};
use sha2::{Digest, Sha256};
use speakup_core::ModelState;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ureq::tls::{RootCerts, TlsConfig};

const NO_CONNECTION: &str = "No connection. Try again when you are online.";
const BUSY: &str = "Hugging Face does not answer right now. Try again in a few minutes.";
const GONE: &str = "This file is no longer on Hugging Face. Choose another model.";
const CHANGED: &str = "This file has changed on Hugging Face. Update SpeakUp or choose another model.";
const DAMAGED: &str = "The file arrived damaged. Try again.";
const FULL: &str = "The disk is full. Make some room and try again.";

const BETWEEN_EVENTS: Duration = Duration::from_millis(100);

/// No cookies, no token, and nothing that says who is asking.
pub fn agent(rules: &Rules) -> ureq::Agent {
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .user_agent(concat!("SpeakUp/", env!("CARGO_PKG_VERSION")))
        .https_only(rules.https_only)
        .http_status_as_error(false)
        .timeout_resolve(Some(rules.connect))
        .timeout_connect(Some(rules.connect))
        .timeout_recv_response(Some(rules.silence.max(rules.connect)))
        .timeout_per_read(Some(rules.silence))
        .tls_config(tls)
        .build()
        .into()
}

enum Problem {
    /// Somebody paused or cancelled.
    Stopped,
    /// Worth another try. The sentence is for when no try helps.
    Again(&'static str),
    /// Another try would end the same way.
    Final { why: String, delete: bool },
}

fn end(why: &str, delete: bool) -> Problem {
    Problem::Final { why: why.into(), delete }
}

fn disk_trouble(e: io::Error) -> Problem {
    log::error!("writing the model failed: {e}");
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => end(FULL, false),
        _ => end("The model could not be saved. Check the disk and try again.", false),
    }
}

pub fn run(inner: &Inner, id: &'static str, source: &Source, run: &Arc<Run>) {
    let mut part = None;
    let Err(problem) = get(inner, id, source, run, &mut part) else { return };
    let mut done = part.as_ref().map_or(0, |part| part.done);
    if let Problem::Final { why, delete } = problem {
        if delete {
            drop(part);
            let _ = crate::disk::remove(&inner.part(id));
            done = 0;
        }
        inner.report(id, run, ModelState::Failed { done, why });
    }
}

fn get(inner: &Inner, id: &'static str, source: &Source, run: &Arc<Run>, slot: &mut Option<Part>) -> Result<(), Problem> {
    let part = slot.insert(Part::open(&inner.part(id), source, run)?);
    let mut tracker = Tracker { inner, id, run, samples: VecDeque::new(), told: None };
    let rules = &inner.rules;

    let needed = source.bytes - part.done + inner.promised_to_others(id) + if part.done < source.bytes { rules.spare } else { 0 };
    let free = (rules.free)(&inner.part(id));
    if part.done < source.bytes && free < needed {
        let missing = (needed - free).div_ceil(100_000_000) as f64 / 10.;
        return Err(end(&format!("Not enough space on this Mac. Free up {missing:.1} GB and try again."), false));
    }

    let mut last_byte = Instant::now();
    let mut wait = rules.first_wait;
    while part.done < source.bytes {
        let before = part.done;
        let result = receive(source, run, part, &mut tracker, &mut last_byte);
        if run.is_stopped() {
            return Err(Problem::Stopped);
        }
        let why = match result {
            Ok(()) if part.done == source.bytes => break,
            // The server closed the connection too early.
            Ok(()) => NO_CONNECTION,
            Err(Problem::Again(why)) => why,
            Err(other) => return Err(other),
        };
        if part.done > before {
            wait = rules.first_wait;
        }
        if last_byte.elapsed() + wait > rules.patience {
            return Err(end(why, false));
        }
        tracker.waiting(part.done);
        run.sleep(wait);
        if run.is_stopped() {
            return Err(Problem::Stopped);
        }
        wait = (wait * 2).min(rules.longest_wait);
    }

    inner.report(id, run, ModelState::Checking);
    part.file.sync_all().map_err(disk_trouble)?;
    if !part.is_right(&source.sha256) {
        log::error!("{id} has the wrong SHA-256");
        return Err(end(DAMAGED, true));
    }
    inner.finish(id, run).map_err(disk_trouble)
}

/// One request, and as much of the answer as arrives.
fn receive(source: &Source, run: &Run, part: &mut Part, tracker: &mut Tracker, last_byte: &mut Instant) -> Result<(), Problem> {
    let mut request = run.agent.get(&source.url);
    if part.done > 0 {
        request = request.header("Range", format!("bytes={}-", part.done));
    }
    let answer = request.call().map_err(|e| {
        log::warn!("download: {e}");
        Problem::Again(NO_CONNECTION)
    })?;
    let header = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok());
    match answer.status().as_u16() {
        206 => match header("content-range").and_then(content_range) {
            Some((_, Some(total))) if total != source.bytes => return Err(end(CHANGED, true)),
            Some((Some(from), _)) if from == part.done => {}
            // Not the piece that was asked for. The next try takes the whole file.
            _ => return Err(part.start_over().err().unwrap_or(Problem::Again(BUSY))),
        },
        200 => {
            if header("content-length").and_then(|v| v.parse().ok()).is_some_and(|size: u64| size != source.bytes) {
                return Err(end(CHANGED, true));
            }
            if part.done > 0 {
                part.start_over()?;
            }
        }
        416 => {
            return Err(match header("content-range").and_then(content_range) {
                Some((_, Some(total))) if total != source.bytes => end(CHANGED, true),
                _ => part.start_over().err().unwrap_or(Problem::Again(BUSY)),
            });
        }
        // Hugging Face answers 401 for what does not exist.
        401 | 403 | 404 | 410 => return Err(end(GONE, false)),
        status @ (408 | 425 | 429 | 500..) => {
            log::warn!("download: status {status}");
            return Err(Problem::Again(BUSY));
        }
        status => {
            log::error!("download: status {status}");
            return Err(end(BUSY, false));
        }
    }

    let mut body = answer.into_body().into_reader();
    let mut piece = vec![0; 128 * 1024];
    loop {
        let n = match body.read(&mut piece) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) => {
                log::warn!("download: {e}");
                return Err(Problem::Again(NO_CONNECTION));
            }
        };
        if run.is_stopped() {
            return Err(Problem::Stopped);
        }
        if part.done + n as u64 > source.bytes {
            return Err(end(CHANGED, true));
        }
        part.write(&piece[..n]).map_err(disk_trouble)?;
        *last_byte = Instant::now();
        tracker.arrived(part.done);
    }
}

/// "bytes 100-199/200" and "bytes */200": where it begins, and the size of the whole file.
fn content_range(value: &str) -> Option<(Option<u64>, Option<u64>)> {
    let (range, total) = value.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    Some((range.split('-').next()?.trim().parse().ok(), total.trim().parse().ok()))
}

/// The file while it grows. Its hash grows along, so the check at the end takes no time.
struct Part {
    file: File,
    hash: Sha256,
    done: u64,
}

impl Part {
    fn open(path: &Path, source: &Source, run: &Run) -> Result<Part, Problem> {
        let file = OpenOptions::new().create(true).read(true).append(true).open(path).map_err(disk_trouble)?;
        let mut part = Part { file, hash: Sha256::new(), done: 0 };
        if part.file.metadata().map_err(disk_trouble)?.len() > source.bytes {
            part.start_over()?;
        }
        let mut piece = vec![0; 1024 * 1024];
        loop {
            if run.is_stopped() {
                return Err(Problem::Stopped);
            }
            match part.file.read(&mut piece).map_err(disk_trouble)? {
                0 => return Ok(part),
                n => {
                    part.hash.update(&piece[..n]);
                    part.done += n as u64;
                }
            }
        }
    }

    fn start_over(&mut self) -> Result<(), Problem> {
        self.file.set_len(0).map_err(disk_trouble)?;
        self.hash = Sha256::new();
        self.done = 0;
        Ok(())
    }

    fn write(&mut self, piece: &[u8]) -> io::Result<()> {
        if let Err(e) = self.file.write_all(piece) {
            // Some of it may be there. The file must end where the hash ends.
            let _ = self.file.set_len(self.done);
            return Err(e);
        }
        self.hash.update(piece);
        self.done += piece.len() as u64;
        Ok(())
    }

    fn is_right(&self, sha256: &str) -> bool {
        let hash: String = self.hash.clone().finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        sha256.is_empty() || hash.eq_ignore_ascii_case(sha256)
    }
}

/// Tells how far it is, not too often, with a speed that does not jump around.
struct Tracker<'a> {
    inner: &'a Inner,
    id: &'static str,
    run: &'a Arc<Run>,
    /// The last three seconds.
    samples: VecDeque<(Instant, u64)>,
    told: Option<Instant>,
}

impl Tracker<'_> {
    fn arrived(&mut self, done: u64) {
        let now = Instant::now();
        if self.told.is_some_and(|at| now - at < BETWEEN_EVENTS) {
            return;
        }
        self.told = Some(now);
        // A download that started over counts from there.
        if self.samples.back().is_some_and(|(_, before)| *before > done) {
            self.samples.clear();
        }
        self.samples.push_back((now, done));
        while self.samples.len() > 2 && self.samples.front().is_some_and(|(at, _)| now - *at > Duration::from_secs(3)) {
            self.samples.pop_front();
        }
        let (since, from) = self.samples[0];
        let time = (now - since).as_secs_f64();
        // The first moments say nothing about the speed.
        let speed = if time < 0.4 { 0 } else { ((done - from) as f64 / time) as u64 };
        self.inner.report(self.id, self.run, ModelState::Downloading { done, speed });
    }

    /// The connection is gone and the next try comes soon.
    fn waiting(&mut self, done: u64) {
        self.samples.clear();
        self.inner.report(self.id, self.run, ModelState::Downloading { done, speed: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_content_range() {
        assert_eq!(content_range("bytes 100-199/200"), Some((Some(100), Some(200))));
        assert_eq!(content_range("bytes */200"), Some((None, Some(200))));
        assert_eq!(content_range("bytes 5-9/*"), Some((Some(5), None)));
        assert_eq!(content_range("lines 5"), None);
    }
}
