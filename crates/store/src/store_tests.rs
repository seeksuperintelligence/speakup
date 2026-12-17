use super::*;
use crate::disk::test_dir;
use std::fs;

fn entry(id: u64, text: &str) -> Entry {
    Entry { id, at: 1_790_000_000 + id as i64, text: text.into(), seconds: 2.5, model: "m".into(), ..Entry::default() }
}

fn say(store: &Store, text: &str) -> u64 {
    let id = store.next_id();
    store.add(entry(id, text));
    id
}

fn texts(store: &Store) -> Vec<String> {
    store.history().into_iter().map(|e| e.text).collect()
}

fn file(dir: &Path) -> String {
    fs::read_to_string(dir.join("history.jsonl")).unwrap()
}

#[test]
fn history_comes_back_newest_first() {
    let dir = test_dir("history");
    let store = Store::open(&dir).unwrap();
    assert!(store.is_new());
    let full = Entry { heard: "um one".into(), app: Some("Notes".into()), levels: vec![0, 200, 255], ..entry(store.next_id(), "one \"two\"\nthree ⌘ é") };
    store.add(full.clone());
    say(&store, "second");
    drop(store);
    let store = Store::open(&dir).unwrap();
    assert!(!store.is_new());
    assert_eq!(store.history()[1], full);
    assert_eq!(texts(&store)[0], "second");
    assert_eq!(file(&dir).lines().count(), 2);
}

#[test]
fn deleted_text_is_gone_from_every_file() {
    let dir = test_dir("delete");
    let store = Store::open(&dir).unwrap();
    let secret = say(&store, "the secret words");
    say(&store, "harmless");
    assert!(store.flush());
    assert!(file(&dir).contains("secret"));
    store.delete(&[secret]);
    assert!(store.flush());
    for item in fs::read_dir(&dir).unwrap() {
        let bytes = fs::read(item.unwrap().path()).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("secret"));
    }
    assert_eq!(texts(&store), ["harmless"]);
}

#[test]
fn added_and_deleted_at_once_never_reaches_the_file() {
    let dir = test_dir("quick");
    let store = Store::open(&dir).unwrap();
    for _ in 0..50 {
        let id = say(&store, "gone");
        store.delete(&[id]);
    }
    say(&store, "stays");
    assert!(store.flush());
    assert!(!file(&dir).contains("gone"));
    drop(store);
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["stays"]);
}

#[test]
fn undo_puts_entries_back_in_their_place() {
    let dir = test_dir("undo");
    let store = Store::open(&dir).unwrap();
    let ids: Vec<u64> = ["a", "b", "c"].iter().map(|t| say(&store, t)).collect();
    let b = store.history()[1].clone();
    store.delete(&ids[1..2]);
    assert_eq!(texts(&store), ["c", "a"]);
    store.restore(std::slice::from_ref(&b));
    store.restore(&[b]);
    assert_eq!(texts(&store), ["c", "b", "a"]);
    drop(store);
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["c", "b", "a"]);
}

#[test]
fn ids_never_repeat_even_after_deleting_everything() {
    let dir = test_dir("ids");
    let store = Store::open(&dir).unwrap();
    assert_ne!(store.next_id(), store.next_id());
    let ids: Vec<u64> = (0..3).map(|_| say(&store, "x")).collect();
    store.delete(&ids);
    drop(store);
    let store = Store::open(&dir).unwrap();
    assert!(store.history().is_empty());
    assert!(store.next_id() > ids[2]);
}

#[test]
fn a_broken_line_costs_only_itself() {
    let dir = test_dir("broken");
    let store = Store::open(&dir).unwrap();
    say(&store, "first");
    say(&store, "second");
    drop(store);
    let whole = fs::read(dir.join("history.jsonl")).unwrap();
    fs::write(dir.join("history.jsonl"), &whole[..whole.len() - 9]).unwrap();
    let store = Store::open(&dir).unwrap();
    assert_eq!(texts(&store), ["first"]);
    say(&store, "third");
    drop(store);
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["third", "first"]);

    let mut noise = b"\xff\xfe nonsense\n\n".to_vec();
    noise.extend(fs::read(dir.join("history.jsonl")).unwrap());
    fs::write(dir.join("history.jsonl"), noise).unwrap();
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["third", "first"]);
}

#[test]
fn a_crash_keeps_the_running_dictation() {
    let dir = test_dir("draft");
    let store = Store::open(&dir).unwrap();
    say(&store, "before");
    let id = store.next_id();
    for words in ["I", "I was", "I was saying"] {
        store.draft(&entry(id, words));
    }
    assert!(store.flush());
    // The same files, as a crash would leave them.
    let after = test_dir("draft-after");
    for name in ["history.jsonl", "draft.json"] {
        fs::copy(dir.join(name), after.join(name)).unwrap();
    }
    let again = Store::open(&after).unwrap();
    assert_eq!(texts(&again), ["I was saying", "before"]);
    assert!(again.flush());
    assert!(!after.join("draft.json").exists());
    assert!(again.next_id() > id);
}

#[test]
fn an_ended_draft_does_not_come_back() {
    let dir = test_dir("ended");
    let store = Store::open(&dir).unwrap();
    let id = store.next_id();
    store.draft(&entry(id, "half"));
    assert!(store.flush());
    store.add(entry(id, "half done"));
    store.draft(&entry(id, "half"));
    let next = store.next_id();
    store.draft(&entry(next, "cancelled"));
    store.drop_draft(next);
    store.draft(&entry(next, "cancelled late"));
    drop(store);
    assert!(!dir.join("draft.json").exists());
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["half done"]);
}

#[test]
fn the_next_dictation_may_start_before_the_last_one_is_added() {
    let dir = test_dir("overlap");
    let store = Store::open(&dir).unwrap();
    let (first, second) = (store.next_id(), store.next_id());
    store.draft(&entry(second, "second grows"));
    store.add(entry(first, "first done"));
    assert!(store.flush());
    assert!(dir.join("draft.json").exists());
    assert_eq!(texts(&store), ["first done"]);
}

#[test]
fn dropping_an_older_dictation_keeps_the_running_draft() {
    let dir = test_dir("drop-older");
    let store = Store::open(&dir).unwrap();
    let (first, second) = (store.next_id(), store.next_id());
    store.draft(&entry(second, "second"));
    // The first one ended with nothing heard while the second one is spoken.
    store.drop_draft(first);
    store.draft(&entry(second, "second grows"));
    assert!(store.flush());
    // The files as a crash would leave them.
    let after = test_dir("drop-older-after");
    fs::copy(dir.join("draft.json"), after.join("draft.json")).unwrap();
    assert_eq!(texts(&Store::open(&after).unwrap()), ["second grows"]);
}

#[test]
fn drafts_are_written_at_most_four_times_a_second() {
    let dir = test_dir("pace");
    let store = Store::open(&dir).unwrap();
    let id = store.next_id();
    let (mut versions, start) = (std::collections::HashSet::new(), Instant::now());
    while start.elapsed() < Duration::from_millis(1100) {
        store.draft(&entry(id, &format!("{:?}", start.elapsed())));
        versions.extend(fs::read(dir.join("draft.json")).ok());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!((1..=6).contains(&versions.len()), "{}", versions.len());
}

#[test]
fn settings_survive_and_unknown_ones_do_no_harm() {
    let dir = test_dir("settings");
    let store = Store::open(&dir).unwrap();
    let mine = Settings { live: false, keep: Keep::Last(50), zoom: Some(1.1), words: vec!["GPUI".into()], ..Settings::default() };
    store.save_settings(&mine).unwrap();
    drop(store);
    let path = dir.join("settings.json");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\n  \"live\": false"));
    fs::write(&path, text.replacen('{', "{\n  \"from_the_future\": [1],", 1)).unwrap();
    let store = Store::open(&dir).unwrap();
    assert_eq!(store.settings(), mine);
    assert!(!store.is_new());
    assert!(!dir.join("settings.broken.json").exists());
}

#[test]
fn the_light_is_on_unless_turned_off() {
    let dir = test_dir("settings-glow");
    // Saved before the light was there.
    fs::write(dir.join("settings.json"), r#"{ "live": true, "sounds": false }"#).unwrap();
    assert!(Store::open(&dir).unwrap().settings().glow);
    let store = Store::open(&dir).unwrap();
    store.save_settings(&Settings { glow: false, ..Settings::default() }).unwrap();
    drop(store);
    assert!(!Store::open(&dir).unwrap().settings().glow);
}

#[test]
fn broken_settings_are_kept_aside() {
    let dir = test_dir("settings-broken");
    fs::write(dir.join("settings.json"), "{ \"live\": fal").unwrap();
    assert_eq!(Store::open(&dir).unwrap().settings(), Settings::default());
    assert_eq!(fs::read_to_string(dir.join("settings.broken.json")).unwrap(), "{ \"live\": fal");

    // One bad value costs only that value.
    fs::write(dir.join("settings.json"), r#"{ "live": false, "keep": "Forever", "zoom": null, "sounds": false }"#).unwrap();
    let settings = Store::open(&dir).unwrap().settings();
    assert_eq!(settings, Settings { live: false, sounds: false, ..Settings::default() });
}

#[test]
fn a_disk_that_refuses_is_told_and_tried_again() {
    let dir = test_dir("refuses");
    let store = Store::open(&dir).unwrap();
    // A folder in the place of the file makes every write fail.
    fs::create_dir_all(dir.join("history.jsonl/x")).unwrap();
    say(&store, "still here");
    assert!(!store.flush());
    assert!(store.save_settings(&Settings::default()).is_err());
    fs::remove_dir_all(dir.join("history.jsonl")).unwrap();
    drop(store);
    assert_eq!(texts(&Store::open(&dir).unwrap()), ["still here"]);
}

#[test]
fn over_counts_what_would_go() {
    let history: Vec<Entry> = (0..12).map(|id| entry(id, "x")).collect();
    assert_eq!(over(&history, Keep::Everything), 0);
    assert_eq!(over(&history, Keep::Last(10)), 2);
    assert_eq!(over(&history, Keep::Last(50)), 0);
}
