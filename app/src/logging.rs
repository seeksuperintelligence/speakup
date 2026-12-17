//! A small log file for when something does not work. It never contains anything that was said.

use log::{LevelFilter, Log, Metadata, Record};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// When the file is larger than this at start, it becomes `speakup.old.log` and a new one begins.
const LIMIT: u64 = 1_000_000;

struct Logger {
    file: Option<Mutex<File>>,
    to_terminal: bool,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // Other crates only get to speak when something is wrong.
        metadata.target().starts_with("speakup") || metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |now| now.as_secs_f64());
        let line = format!("{seconds:.3} {:5} {}: {}\n", record.level(), record.target(), record.args());
        if self.to_terminal {
            eprint!("{line}");
        }
        if let Some(file) = &self.file
            && let Ok(mut file) = file.lock()
        {
            file.write_all(line.as_bytes()).ok();
        }
    }

    fn flush(&self) {}
}

pub fn start(dir: &Path) {
    let path = dir.join("speakup.log");
    if fs::metadata(&path).is_ok_and(|file| file.len() > LIMIT) {
        fs::rename(&path, dir.join("speakup.old.log")).ok();
    }
    let file = OpenOptions::new().create(true).append(true).open(&path).ok().map(Mutex::new);
    let logger = Logger { file, to_terminal: std::env::var_os("SPEAKUP_LOG").is_some() };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    // A crash leaves its reason behind.
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        before(info);
    }));
}
