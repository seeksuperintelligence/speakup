//! Every state of the History page. Positions are for the default window size.

use crate::Studio;
use gpui::{AnyWindowHandle, Keystroke, point, px};
use speakup::{pages::history, state, theme::Theme, window::Section, window_state::DEFAULT_SIZE};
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

        studio.pointer(any, at(500., 123.));
        studio.settle();
        studio.shot(any, &name("pointer"));
        studio.click(any, at(814., 123.));
        studio.shot(any, &name("copied"));
        studio.click(any, at(300., 123.));
        studio.shot(any, &name("heard"));
        studio.click(any, at(300., 123.));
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
    many(studio, Theme::dark(), "dark");
    many(studio, Theme::light(), "light");
    for (size, zoom, name) in [((760., 540.), 1., "history-small"), ((900. * 1.46, 640. * 1.46), 1.46, "history-zoomed"), ((1300., 800.), 1., "history-wide")] {
        studio.set(|state| state.settings.zoom = Some(zoom));
        let window = studio.window(Theme::dark(), size);
        studio.go(window, Section::History);
        studio.shot(window.into(), name);
    }
}

/// Two thousand entries: how long one frame takes while moving, searching and scrolling, and how many
/// rows the list builds for one frame, which shows that it builds only those on screen.
fn many(studio: &mut Studio, theme: Theme, look: &str) {
    const MANY: usize = 2000;
    studio.set(|state| {
        let some = state.history.clone();
        state.history = (0..MANY)
            .map(|ix| {
                let entry = &some[ix % some.len()];
                speakup_core::Entry { id: 9000 - ix as u64, at: some[0].at - ix as i64 * 2500, text: format!("{} Number {ix}.", entry.text), ..entry.clone() }
            })
            .collect();
    });
    let started = Instant::now();
    let window = studio.window(theme, DEFAULT_SIZE);
    let any: AnyWindowHandle = window.into();
    studio.go(window, Section::History);
    println!("{MANY} entries: opened in {:?}", started.elapsed());
    let built = |studio: &mut Studio, what: &str| {
        history::take_built();
        studio.cx.update_window(any, |_, window, cx| window.draw(cx).clear(cx)).ok();
        println!("{MANY} entries, {what}: one frame built {} rows", history::take_built());
    };
    built(studio, "at the top");
    studio.shot(any, &format!("history-{look}-many"));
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
        println!("{MANY} entries: {what} {:?}, slowest {:?}", times[10], times[19]);
    };
    time(studio, "arrow", "down");
    time(studio, "page", "pagedown");
    time(studio, "delete", "backspace");
    studio.settle();
    built(studio, "scrolled");
    studio.shot(any, &format!("history-{look}-many-scrolled"));
    time(studio, "end and back", "end");
    studio.settle();
    built(studio, "at the end");
    studio.shot(any, &format!("history-{look}-many-end"));
    studio.keys(any, &["cmd-f"]);
    time(studio, "search", "e");
    studio.keys(any, &["cmd-a", "m", "u", "t", "e", "x", "space", "1", "9", "9", "7"]);
    built(studio, "searching");
    studio.shot(any, &format!("history-{look}-many-search"));
    // Leave nothing behind for the pictures after these.
    studio.cx.update(|cx| state::state(cx).update(cx, |state, _| state.deleted = None));
}
