use super::*;
use crate::disk::test_dir;
use plist::{Dictionary, Value};

fn old_app(name: &str, shortcut: &str, mode: &str, recent: &str, history: &str) -> std::path::PathBuf {
    let home = test_dir(name);
    std::fs::create_dir_all(home.join("Library/Preferences")).unwrap();
    std::fs::create_dir_all(home.join(".speakup")).unwrap();
    let mut saved = Dictionary::new();
    saved.insert("binding".into(), Value::Data(shortcut.into()));
    saved.insert("mode".into(), Value::String(mode.into()));
    saved.insert("recent".into(), Value::Data(recent.into()));
    Value::Dictionary(saved).to_file_binary(home.join("Library/Preferences/local.speakup.plist")).unwrap();
    std::fs::write(home.join(".speakup/history.txt"), history).unwrap();
    home
}

#[test]
fn shift_with_a_letter_becomes_right_option() {
    let home = old_app("import-shift", r#"{"mods":131072,"code":13,"name":"⇧W","modifierOnly":false}"#, "toggle", "[]", "");
    let found = import_old(&home).unwrap();
    assert_eq!(found.shortcut, Some(Shortcut::default()));
    assert_eq!(found.replaced.as_deref(), Some("⇧W"));
    assert!(!found.hold && found.history.is_empty());
}

#[test]
fn good_shortcuts_are_taken_over() {
    let shortcut = |json: &str| convert(serde_json::from_str(json).unwrap());
    let (space, replaced) = shortcut(r#"{"mods":786432,"code":49,"name":"⌃⌥Space","modifierOnly":false}"#);
    let space = space.unwrap();
    assert_eq!((space.label().as_str(), space.code, replaced), ("⌃⌥Space", 49, None));
    assert_eq!(shortcut(r#"{"mods":0,"code":96,"name":"F5","modifierOnly":false}"#).0.unwrap().label(), "F5");
    assert_eq!(shortcut(r#"{"mods":0,"code":62,"name":"Right ⌃ Control","modifierOnly":true}"#).0.unwrap().label(), "Right Control");
}

#[test]
fn history_gets_its_dates_from_the_recent_list() {
    let history = "[stt 1.45s, cleanup 0.44s]\nRAW:   um oldest\nCLEAN: oldest\n\n[stt 0.68s, cleanup 0.04s]\nRAW:   -\nCLEAN: -\n\n\
        [stt 0.68s, cleanup 0.20s]\nRAW:   two\n\nlines\nCLEAN: two\n\nlines\n\n[stt 0.68s, cleanup 0.20s]\nRAW:   newest\nCLEAN: newest\n\n";
    let recent = r#"[{"text":"only here","date":800000300.5},{"text":"newest","date":800000200.5},{"text":"two\n\nlines","date":800000100.25}]"#;
    let home = old_app("import-history", "{}", "hold", recent, history);
    let found = import_old(&home).unwrap();
    assert!(found.hold && found.shortcut.is_none());
    let short: Vec<_> = found.history.iter().map(|e| (e.text.as_str(), e.heard.as_str(), e.at - FROM_1970_TO_2001 - 800_000_000)).collect();
    assert_eq!(short, [("only here", "", 300), ("newest", "", 200), ("two\n\nlines", "", 100), ("oldest", "um oldest", 99)]);

    let store = crate::Store::open(&home.join("new")).unwrap();
    store.import(&found.history);
    assert_eq!(store.history(), found.history);
}

#[test]
fn nothing_to_import_on_a_fresh_mac() {
    assert_eq!(import_old(&test_dir("import-none")), None);
}

/// The real thing on this Mac. Prints counts only, never a word of it.
#[test]
#[ignore = "reads the old app's own files"]
fn real_old_app() {
    let home = std::env::home_dir().unwrap();
    let found = import_old(&home).unwrap();
    println!("{} entries, {} with a different heard text, hold {}, shortcut {:?}, replaced {:?}",
        found.history.len(), found.history.iter().filter(|e| !e.heard.is_empty()).count(), found.hold,
        found.shortcut.map(|s| s.label()), found.replaced);
}
