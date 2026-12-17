//! Every state of the History page. Positions are for the default window size.

use crate::Studio;
use gpui::{AnyWindowHandle, Keystroke, point, px};
use speakup::{state, theme::Theme, window::Section, window_state::DEFAULT_SIZE};
use std::time::{Duration, Instant};

pub fn draw(studio: &mut Studio) {
    if !studio.filter.is_empty() && !studio.filter.contains("history") {
        return;
    }
    let at = |x: f32, y: f32| point(px(x), px(y));
    for (theme, look) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        studio.set(|_| {});
        let window = studio.window(theme, DEFAULT_SIZE);
        let any: AnyWindowHandle = window.into();
        let name = |state: &str| format!("history-{look}-{state}");
        studio.go(window, Section::History);
        studio.pointer(any, at(360., 20.));
        studio.shot(any, &name("normal"));

        studio.pointer(any, at(400., 176.));
        studio.settle();
        studio.shot(any, &name("pointer"));
        studio.click(any, at(588., 176.));
        studio.shot(any, &name("copied"));
        studio.click(any, at(200., 176.));
        studio.shot(any, &name("heard"));
        studio.click(any, at(200., 176.));
        studio.pointer(any, at(360., 20.));

        studio.keys(any, &["down", "down", "down"]);
        studio.shot(any, &name("keys"));
        studio.keys(any, &["backspace"]);
        studio.shot(any, &name("deleted"));
        studio.keys(any, &["cmd-z"]);
        studio.shot(any, &name("undone"));

        studio.keys(any, &["cmd-f", "t", "h", "e", "space", "n", "o"]);
        studio.shot(any, &name("search"));
        studio.keys(any, &["x", "y"]);
        studio.shot(any, &name("nothing-found"));
        studio.keys(any, &["escape", "escape"]);

        studio.set(|state| state.history.truncate(4));
        studio.shot(any, &name("few"));
        studio.set(|state| state.history.clear());
        studio.shot(any, &name("empty"));
        studio.set(|state| {
            let long = "I think we should keep the first version small. ".repeat(14);
            state.history[1].text = long.trim().into();
        });
        studio.shot(any, &name("long"));
    }
    many(studio);
    for (size, zoom, name) in [((640., 480.), 1., "history-small"), ((720., 560.), 1.6, "history-zoomed"), ((1300., 800.), 1., "history-wide")] {
        studio.set(|state| state.settings.zoom = Some(zoom));
        let window = studio.window(Theme::dark(), size);
        studio.go(window, Section::History);
        studio.shot(window.into(), name);
    }
}

/// Five thousand entries: how long one frame takes while moving, searching and scrolling.
fn many(studio: &mut Studio) {
    studio.set(|state| {
        let some = state.history.clone();
        state.history = (0..5000)
            .map(|ix| {
                let entry = &some[ix % some.len()];
                speakup_core::Entry { id: 9000 - ix as u64, at: entry.at - ix as i64 * 2500, text: format!("{} Number {ix}.", entry.text), ..entry.clone() }
            })
            .collect();
    });
    let started = Instant::now();
    let window = studio.window(Theme::dark(), DEFAULT_SIZE);
    let any: AnyWindowHandle = window.into();
    studio.go(window, Section::History);
    println!("5000 entries: opened in {:?}", started.elapsed());
    let time = |studio: &mut Studio, what: &str, key: &'static str| {
        let mut times: Vec<Duration> = (0..20)
            .map(|_| {
                let started = Instant::now();
                let key = Keystroke::parse(key).expect("not a key");
                studio
                    .cx
                    .update_window(any, |_, window, cx| {
                        window.dispatch_keystroke(key, cx);
                        window.draw(cx).clear(cx);
                    })
                    .ok();
                studio.cx.run_until_parked();
                started.elapsed()
            })
            .collect();
        times.sort();
        println!("5000 entries: {what} {:?}, slowest {:?}", times[10], times[19]);
    };
    time(studio, "arrow", "down");
    time(studio, "page", "pagedown");
    time(studio, "delete", "backspace");
    studio.shot(any, "history-many-scrolled");
    time(studio, "end and back", "end");
    studio.shot(any, "history-many-end");
    studio.keys(any, &["cmd-f"]);
    time(studio, "search", "e");
    studio.keys(any, &["cmd-a", "m", "u", "t", "e", "x", "space", "4", "9", "9", "4"]);
    studio.shot(any, "history-many-search");
    // Leave nothing behind for the pictures after these.
    studio.cx.update(|cx| state::state(cx).update(cx, |state, _| state.deleted = None));
}
