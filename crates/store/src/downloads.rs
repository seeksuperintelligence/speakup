//! Models on their way from Hugging Face to this Mac. One thread for each download, so several can run at once.

use crate::{disk, fetch};
use speakup_core::{ModelState, catalog};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A download that hears nothing for this long shows a speed of 0.
const QUIET: Duration = Duration::from_secs(3);

/// What to get, and how to know that it is right.
#[derive(Clone, Debug)]
pub struct Source {
    pub url: String,
    pub bytes: u64,
    /// Empty means that only the size is checked.
    pub sha256: String,
}

/// Waiting times and limits, so that the tests do not take minutes.
#[derive(Clone)]
pub struct Rules {
    pub connect: Duration,
    /// Nothing arrives for this long: the connection is dead.
    pub silence: Duration,
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// Give up after this long without a single new byte.
    pub patience: Duration,
    /// Room that has to stay free on the disk.
    pub spare: u64,
    pub free: fn(&Path) -> u64,
    pub https_only: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            connect: Duration::from_secs(15),
            silence: Duration::from_secs(20),
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(15),
            patience: Duration::from_secs(120),
            spare: 500_000_000,
            free: disk::free_bytes,
            https_only: true,
        }
    }
}

/// Dropping it pauses everything. What has arrived stays for the next time.
pub struct Downloads(Arc<Inner>);

pub struct Inner {
    dir: PathBuf,
    find: Box<dyn Fn(&str) -> Option<Source> + Send + Sync>,
    pub rules: Rules,
    jobs: Mutex<HashMap<&'static str, Job>>,
    events: Sender<(&'static str, ModelState)>,
}

#[derive(Default)]
struct Job {
    state: ModelState,
    heard: Option<Instant>,
    /// The running download. `None` as soon as somebody stopped it, even if its thread is still on its way out.
    run: Option<Arc<Run>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    No,
    KeepPart,
    DeletePart,
}

/// One start of one download.
pub struct Run {
    pub agent: ureq::Agent,
    stop: Mutex<Stop>,
    stopped: Condvar,
}

impl Run {
    fn new(rules: &Rules) -> Run {
        Run { agent: fetch::agent(rules), stop: Mutex::new(Stop::No), stopped: Condvar::new() }
    }

    pub fn stop(&self) -> Stop {
        *self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_stopped(&self) -> bool {
        self.stop() != Stop::No
    }

    /// Waits, but not longer than until somebody stops the download.
    pub fn sleep(&self, time: Duration) {
        let stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.stopped.wait_timeout_while(stop, time, |stop| *stop == Stop::No));
    }

    fn end(&self, how: Stop) {
        *self.stop.lock().unwrap_or_else(PoisonError::into_inner) = how;
        self.stopped.notify_all();
        // Wakes the thread when it waits for the network.
        self.agent.clone().shutdown();
    }
}

impl Downloads {
    /// `events` is called on a thread of its own, in the right order, at most about ten times a second for each model.
    pub fn new(models_dir: PathBuf, events: impl Fn(&'static str, ModelState) + Send + Sync + 'static) -> Downloads {
        let find = |id: &str| catalog::find(id).map(|m| Source { url: m.url(), bytes: m.bytes, sha256: m.sha256.into() });
        Self::with(models_dir, find, Rules::default(), events)
    }

    pub(crate) fn with(
        dir: PathBuf,
        find: impl Fn(&str) -> Option<Source> + Send + Sync + 'static,
        rules: Rules,
        events: impl Fn(&'static str, ModelState) + Send + 'static,
    ) -> Downloads {
        if let Err(e) = disk::private_dir(&dir) {
            log::error!("no folder for the models: {e}");
        }
        let (sender, receiver) = channel();
        let inner = Arc::new(Inner { dir, find: Box::new(find), rules, jobs: Mutex::default(), events: sender });
        let weak = Arc::downgrade(&inner);
        std::thread::spawn(move || pass_on(receiver, weak, events));
        Downloads(inner)
    }

    /// Also knows finished and half finished files from an earlier run of the app.
    pub fn state(&self, id: &str) -> ModelState {
        let jobs = self.0.jobs();
        match jobs.get(id) {
            Some(job) if job.run.is_some() || matches!(job.state, ModelState::Failed { .. }) => job.state.clone(),
            _ => self.0.on_disk(id),
        }
    }

    /// Starts, or goes on where it stopped. Nothing happens when it already runs.
    pub fn start(&self, id: &'static str) {
        let Some(source) = (self.0.find)(id) else { return log::error!("there is no model called {id}") };
        let mut jobs = self.0.jobs();
        let here = self.0.on_disk(id);
        let job = jobs.entry(id).or_default();
        if job.run.is_some() {
            return;
        }
        if here == ModelState::Ready {
            return self.0.tell(id, job, ModelState::Ready);
        }
        let run = Arc::new(Run::new(&self.0.rules));
        let before = job.thread.take();
        let (inner, for_thread) = (self.0.clone(), run.clone());
        job.run = Some(run);
        let done = if let ModelState::Paused { done } = here { done } else { 0 };
        self.0.tell(id, job, ModelState::Downloading { done, speed: 0 });
        job.thread = Some(std::thread::spawn(move || {
            // Two threads in one file would spoil it.
            if let Some(before) = before {
                let _ = before.join();
            }
            fetch::run(&inner, id, &source, &for_thread);
            if for_thread.stop() == Stop::DeletePart {
                let _ = disk::remove(&inner.part(id));
            }
        }));
    }

    /// Stops and keeps what has arrived.
    pub fn pause(&self, id: &'static str) {
        self.end(id, Stop::KeepPart);
    }

    /// Stops and deletes what has arrived.
    pub fn cancel(&self, id: &'static str) {
        self.end(id, Stop::DeletePart);
    }

    /// Deletes the model and gives the space back at once. Unload it first: macOS keeps the space of a file that is open.
    pub fn remove(&self, id: &'static str) {
        if let Err(e) = disk::remove(&self.path(id)) {
            log::error!("could not delete {id}: {e}");
        }
        self.end(id, Stop::DeletePart);
    }

    /// Where the finished file is, or will be.
    pub fn path(&self, id: &str) -> PathBuf {
        self.0.path(id)
    }

    fn end(&self, id: &'static str, how: Stop) {
        let mut jobs = self.0.jobs();
        let job = jobs.entry(id).or_default();
        let run = job.run.take();
        if let Some(run) = &run {
            run.end(how);
        }
        if how == Stop::DeletePart {
            let _ = disk::remove(&self.0.part(id));
        } else if run.is_none() {
            return;
        }
        let state = self.0.on_disk(id);
        self.0.tell(id, job, state);
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        for job in self.0.jobs().values_mut() {
            if let Some(run) = job.run.take() {
                run.end(Stop::KeepPart);
            }
        }
    }
}

impl Inner {
    fn jobs(&self) -> MutexGuard<'_, HashMap<&'static str, Job>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.gguf"))
    }

    pub fn part(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.gguf.part"))
    }

    fn on_disk(&self, id: &str) -> ModelState {
        let Some(source) = (self.find)(id) else { return ModelState::Absent };
        let size = |path: PathBuf| std::fs::metadata(path).ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
        if size(self.path(id)) == source.bytes {
            return ModelState::Ready;
        }
        match size(self.part(id)) {
            done if done > 0 && done <= source.bytes => ModelState::Paused { done },
            _ => ModelState::Absent,
        }
    }

    /// Sends while the jobs are locked, so the events come in the order in which things happened.
    fn tell(&self, id: &'static str, job: &mut Job, state: ModelState) {
        job.heard = Some(Instant::now());
        if job.state != state || state == ModelState::Ready {
            job.state = state.clone();
            let _ = self.events.send((id, state));
        }
    }

    /// Something new from a running download. Ignored when it was stopped in the meantime.
    pub fn report(&self, id: &'static str, run: &Arc<Run>, state: ModelState) {
        let mut jobs = self.jobs();
        let Some(job) = jobs.get_mut(id).filter(|job| job.run.as_ref().is_some_and(|r| Arc::ptr_eq(r, run))) else { return };
        if matches!(state, ModelState::Ready | ModelState::Failed { .. }) {
            job.run = None;
        }
        self.tell(id, job, state);
    }

    /// Gives the finished file its name, unless somebody cancelled in the last moment.
    pub fn finish(&self, id: &'static str, run: &Arc<Run>) -> std::io::Result<()> {
        let jobs = self.jobs();
        if run.is_stopped() {
            return Ok(());
        }
        std::fs::rename(self.part(id), self.path(id))?;
        drop(jobs);
        self.report(id, run, ModelState::Ready);
        Ok(())
    }

    /// What the other running downloads still need on the disk.
    pub fn promised_to_others(&self, id: &str) -> u64 {
        let left = |id: &str, state: &ModelState| match state {
            ModelState::Downloading { done, .. } | ModelState::Waiting { done } => (self.find)(id).map_or(0, |s| s.bytes.saturating_sub(*done)),
            _ => 0,
        };
        self.jobs().iter().filter(|(other, job)| **other != id && job.run.is_some()).map(|(other, job)| left(other, &job.state)).sum()
    }

    fn mark_quiet_ones(&self) {
        for (id, job) in self.jobs().iter_mut() {
            if let ModelState::Downloading { done, speed: 1.. } = job.state
                && job.heard.is_some_and(|at| at.elapsed() > QUIET)
            {
                self.tell(id, job, ModelState::Downloading { done, speed: 0 });
            }
        }
    }
}

fn pass_on(receiver: Receiver<(&'static str, ModelState)>, inner: Weak<Inner>, events: impl Fn(&'static str, ModelState)) {
    loop {
        match receiver.recv_timeout(Duration::from_secs(1)) {
            Ok((id, state)) => events(id, state),
            Err(RecvTimeoutError::Timeout) => {
                if let Some(inner) = inner.upgrade() {
                    inner.mark_quiet_ones();
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
#[path = "downloads_tests.rs"]
mod tests;
