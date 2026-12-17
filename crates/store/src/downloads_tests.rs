use super::*;
use crate::disk::test_dir;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What the pretend Hugging Face does with one request.
#[derive(Clone, Copy)]
enum Answer {
    /// The whole rest, as asked.
    Good,
    /// Closes the connection after this many bytes.
    Cut(usize),
    /// Stops sending after this many bytes, but keeps the connection open.
    Hang(usize),
    /// A few bytes every few milliseconds.
    Slow,
    /// Knows no Range and always sends everything.
    Whole,
    Status(u16),
    /// Sends the visitor to another address, as Hugging Face does.
    Redirect,
}

struct Server {
    url: String,
    /// Where each request wanted to begin.
    asked: Arc<Mutex<Vec<Option<u64>>>>,
}

fn serve(file: Vec<u8>, answers: &'static [Answer]) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/model.gguf", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (log, count) = (asked.clone(), AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let answer = answers[count.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1)];
            let (file, log) = (file.clone(), log.clone());
            std::thread::spawn(move || reply(stream.unwrap(), &file, answer, &log));
        }
    });
    Server { url, asked }
}

fn reply(mut stream: TcpStream, file: &[u8], answer: Answer, asked: &Mutex<Vec<Option<u64>>>) -> Option<()> {
    let mut from = None;
    for line in BufReader::new(stream.try_clone().ok()?).lines() {
        let line = line.ok()?.to_lowercase();
        assert!(!line.starts_with("cookie") && !line.starts_with("authorization"));
        if let Some(range) = line.strip_prefix("range: bytes=") {
            from = range.trim_end_matches('-').parse().ok();
        }
        if line.is_empty() {
            break;
        }
    }
    asked.lock().unwrap().push(from);
    if let Answer::Redirect = answer {
        return write!(stream, "HTTP/1.1 302 Found\r\nlocation: /elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok();
    }
    if let Answer::Status(status) = answer {
        return write!(stream, "HTTP/1.1 {status} No\r\ncontent-length: 2\r\nconnection: close\r\n\r\nno").ok();
    }
    let start = from.filter(|_| !matches!(answer, Answer::Whole));
    let rest = match start {
        Some(start) if start as usize >= file.len() => {
            return write!(stream, "HTTP/1.1 416 No\r\ncontent-range: bytes */{}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n", file.len()).ok();
        }
        Some(start) => {
            write!(stream, "HTTP/1.1 206 Part\r\ncontent-range: bytes {start}-{}/{}\r\n", file.len() - 1, file.len()).ok()?;
            &file[start as usize..]
        }
        None => {
            write!(stream, "HTTP/1.1 200 OK\r\n").ok()?;
            file
        }
    };
    write!(stream, "content-length: {}\r\nconnection: close\r\n\r\n", rest.len()).ok()?;
    match answer {
        Answer::Cut(n) => stream.write_all(&rest[..n]).ok(),
        Answer::Hang(n) => {
            stream.write_all(&rest[..n]).ok()?;
            std::thread::sleep(Duration::from_secs(30));
            None
        }
        Answer::Slow => {
            for piece in rest.chunks(10_000) {
                stream.write_all(piece).ok()?;
                std::thread::sleep(Duration::from_millis(10));
            }
            Some(())
        }
        _ => stream.write_all(rest).ok(),
    }
}

const SIZE: usize = 1_000_000;

fn model() -> Vec<u8> {
    (0..SIZE).map(|i| (i * 7 + i / 251) as u8).collect()
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Short, but not so short that a Mac busy with other things fails the tests.
fn quick() -> Rules {
    Rules {
        connect: Duration::from_secs(20),
        silence: Duration::from_secs(3),
        first_wait: Duration::from_millis(20),
        longest_wait: Duration::from_millis(50),
        patience: Duration::from_secs(8),
        spare: 0,
        https_only: false,
        ..Rules::default()
    }
}

struct Test {
    downloads: Downloads,
    events: Receiver<(&'static str, ModelState)>,
    dir: PathBuf,
}

fn test(name: &str, server: &Server, rules: Rules) -> Test {
    in_dir(test_dir(name), server, rules, sha(&model()))
}

fn in_dir(dir: PathBuf, server: &Server, rules: Rules, sha256: String) -> Test {
    let source = Source { url: server.url.clone(), bytes: SIZE as u64, sha256 };
    let (sender, events) = channel();
    let downloads = Downloads::with(dir.clone(), move |_| Some(source.clone()), rules, move |id, state| drop(sender.send((id, state))));
    Test { downloads, events, dir }
}

impl Test {
    fn until(&self, what: impl Fn(&ModelState) -> bool) -> Vec<ModelState> {
        let mut seen = Vec::new();
        loop {
            let (_, state) = self.events.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("nothing more after {seen:?}"));
            seen.push(state);
            if what(seen.last().unwrap()) {
                return seen;
            }
        }
    }
    fn until_end(&self) -> Vec<ModelState> {
        self.until(|s| matches!(s, ModelState::Ready | ModelState::Failed { .. }))
    }
    fn until_bytes(&self, n: u64) {
        self.until(|s| matches!(s, ModelState::Downloading { done, .. } if *done >= n));
    }
    fn assert_ready(&self) {
        let seen = self.until_end();
        assert_eq!(seen.last(), Some(&ModelState::Ready), "{seen:?}");
        assert_eq!(seen[seen.len() - 2], ModelState::Checking);
        assert_eq!(std::fs::read(self.downloads.path("m")).unwrap(), model());
        assert_eq!(self.downloads.state("m"), ModelState::Ready);
        assert!(!self.part().exists());
    }
    fn failure(&self) -> (u64, String) {
        match self.until_end().pop() {
            Some(ModelState::Failed { done, why }) => (done, why),
            other => panic!("{other:?}"),
        }
    }
    fn part(&self) -> PathBuf {
        self.dir.join("m.gguf.part")
    }
}

#[test]
fn a_whole_file_also_after_a_redirect() {
    let server = serve(model(), &[Answer::Redirect, Answer::Good]);
    let t = test("whole", &server, quick());
    assert_eq!(t.downloads.state("m"), ModelState::Absent);
    t.downloads.start("m");
    t.downloads.start("m");
    t.assert_ready();
    assert_eq!(server.asked.lock().unwrap().len(), 2);
    t.downloads.remove("m");
    assert_eq!(t.until(|s| *s == ModelState::Absent).len(), 1);
    assert_eq!(std::fs::read_dir(&t.dir).unwrap().count(), 0);
}

#[test]
fn goes_on_after_the_connection_breaks() {
    let server = serve(model(), &[Answer::Cut(300_000), Answer::Status(503), Answer::Cut(200_000), Answer::Hang(1000), Answer::Redirect, Answer::Good]);
    let t = test("cut", &server, quick());
    t.downloads.start("m");
    t.assert_ready();
    let asked = server.asked.lock().unwrap().clone();
    assert_eq!(asked, [None, Some(300_000), Some(300_000), Some(500_000), Some(501_000), Some(501_000)]);
}

#[test]
fn starts_over_when_the_server_knows_no_range() {
    let server = serve(model(), &[Answer::Cut(300_000), Answer::Whole]);
    let t = test("no-range", &server, quick());
    t.downloads.start("m");
    t.assert_ready();
}

#[test]
fn a_wrong_hash_is_deleted() {
    let server = serve(model(), &[Answer::Good]);
    let t = in_dir(test_dir("hash"), &server, quick(), sha(b"something else"));
    t.downloads.start("m");
    assert_eq!(t.failure(), (0, "The file arrived damaged. Try again.".into()));
    assert_eq!(std::fs::read_dir(&t.dir).unwrap().count(), 0);
}

#[test]
fn without_a_hash_the_size_is_enough() {
    let server = serve(model(), &[Answer::Good]);
    let t = in_dir(test_dir("no-hash"), &server, quick(), String::new());
    t.downloads.start("m");
    t.assert_ready();
}

#[test]
fn pause_and_go_on_also_in_a_new_run_of_the_app() {
    let server = serve(model(), &[Answer::Slow]);
    let t = test("pause", &server, quick());
    t.downloads.start("m");
    t.until_bytes(200_000);
    t.downloads.pause("m");
    let Some(ModelState::Paused { done }) = t.until(|s| matches!(s, ModelState::Paused { .. })).pop() else { panic!() };
    assert!(done >= 200_000);
    std::thread::sleep(Duration::from_millis(200));
    assert!(t.events.try_recv().is_err(), "nothing may come after the pause");
    // Right after each other, as an impatient person does it.
    for _ in 0..5 {
        t.downloads.start("m");
        t.downloads.pause("m");
    }
    let dir = t.dir.clone();
    drop(t);
    std::thread::sleep(Duration::from_millis(100));
    let t = in_dir(dir, &server, quick(), sha(&model()));
    assert!(matches!(t.downloads.state("m"), ModelState::Paused { done } if done >= 200_000));
    t.downloads.start("m");
    t.assert_ready();
}

#[test]
fn pause_wakes_a_silent_connection() {
    let server = serve(model(), &[Answer::Hang(100_000), Answer::Good]);
    let t = test("silent", &server, Rules { silence: Duration::from_secs(20), ..quick() });
    t.downloads.start("m");
    t.until_bytes(1);
    t.downloads.pause("m");
    let start = Instant::now();
    t.downloads.start("m");
    t.assert_ready();
    assert!(start.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_silent_connection_shows_no_speed() {
    let server = serve(model(), &[Answer::Slow, Answer::Hang(0)]);
    let t = test("quiet", &server, Rules { silence: Duration::from_secs(20), ..quick() });
    t.downloads.start("m");
    let seen = t.until(|s| matches!(s, ModelState::Downloading { speed: 1.., .. }));
    let Some(ModelState::Downloading { speed, .. }) = seen.last() else { panic!() };
    assert!((1..1_100_000).contains(speed), "{speed}");
    t.downloads.cancel("m");
    t.downloads.0.jobs().entry("m").and_modify(|job| {
        job.state = ModelState::Downloading { done: 5, speed: 9 };
        job.heard = Instant::now().checked_sub(QUIET * 2);
    });
    t.until(|s| *s == ModelState::Downloading { done: 5, speed: 0 });
}

#[test]
fn cancel_deletes_everything() {
    let server = serve(model(), &[Answer::Slow]);
    let t = test("cancel", &server, quick());
    t.downloads.start("m");
    t.until_bytes(100_000);
    t.downloads.cancel("m");
    assert_eq!(t.until(|s| !matches!(s, ModelState::Downloading { .. })), [ModelState::Absent]);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(std::fs::read_dir(&t.dir).unwrap().count(), 0);
    t.downloads.start("m");
    t.assert_ready();
}

#[test]
fn a_changed_size_is_noticed_before_the_download() {
    let server = serve(vec![1; SIZE + 5], &[Answer::Good]);
    let t = test("changed", &server, quick());
    t.downloads.start("m");
    assert!(t.failure().1.contains("has changed"));
    // Also when a part is here, and when the new file is even shorter than the part.
    for file in [vec![1; SIZE + 5], vec![1; 10]] {
        std::fs::write(t.part(), vec![1; 50_000]).unwrap();
        let t = in_dir(t.dir.clone(), &serve(file, &[Answer::Good]), quick(), String::new());
        assert_eq!(t.downloads.state("m"), ModelState::Paused { done: 50_000 });
        t.downloads.start("m");
        assert_eq!(t.failure().0, 0);
        assert!(!t.part().exists());
    }
}

#[test]
fn a_missing_file_fails_at_once() {
    let server = serve(model(), &[Answer::Status(404)]);
    let t = test("missing", &server, quick());
    t.downloads.start("m");
    assert!(t.failure().1.contains("no longer on Hugging Face"));
    assert!(matches!(t.downloads.state("m"), ModelState::Failed { .. }));
    assert_eq!(server.asked.lock().unwrap().len(), 1);
}

#[test]
fn gives_up_without_a_connection_and_keeps_the_part() {
    let server = serve(model(), &[Answer::Cut(300_000), Answer::Cut(0)]);
    let t = test("offline", &server, quick());
    t.downloads.start("m");
    assert_eq!(t.failure(), (300_000, "No connection. Try again when you are online.".into()));
    assert!(server.asked.lock().unwrap().len() > 4);
    assert_eq!(std::fs::metadata(t.part()).unwrap().len(), 300_000);
}

#[test]
fn asks_for_room_first() {
    let server = serve(model(), &[Answer::Good]);
    let t = test("room", &server, Rules { spare: 500_000_000, free: |_| 100_000_000, ..quick() });
    t.downloads.start("m");
    assert_eq!(t.failure().1, "Not enough space on this Mac. Free up 0.5 GB and try again.");
    assert!(server.asked.lock().unwrap().is_empty());
}

#[test]
fn two_at_once() {
    let server = serve(model(), &[Answer::Slow]);
    let t = test("two", &server, quick());
    t.downloads.start("m");
    t.downloads.start("n");
    t.until_end();
    t.until_end();
    for id in ["m", "n"] {
        assert_eq!(std::fs::read(t.downloads.path(id)).unwrap(), model());
    }
}

/// The real road: HTTPS, the redirect to their storage, and Range there.
#[test]
#[ignore = "needs the internet"]
fn real_file_from_hugging_face() {
    let source = Source {
        url: "https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/a9b2d61c20ae4ddf3644edb34969e8185a485448/silero-vad-v6.2-F32.gguf".into(),
        bytes: 1_241_056,
        sha256: "0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6".into(),
    };
    let dir = test_dir("real");
    let (sender, events) = channel();
    let downloads = Downloads::with(dir.clone(), move |_| Some(source.clone()), Rules::default(), move |id, s| drop(sender.send((id, s))));
    let t = Test { downloads, events, dir };
    t.downloads.start("m");
    let seen = t.until_end();
    assert_eq!(seen.last(), Some(&ModelState::Ready), "{seen:?}");
    let whole = std::fs::read(t.downloads.path("m")).unwrap();
    t.downloads.remove("m");
    std::fs::write(t.part(), &whole[..700_000]).unwrap();
    t.downloads.start("m");
    let seen = t.until_end();
    assert_eq!(seen.last(), Some(&ModelState::Ready), "{seen:?}");
    assert!(seen.iter().all(|s| !matches!(s, ModelState::Downloading { done, .. } if *done < 700_000)), "{seen:?}");
}
