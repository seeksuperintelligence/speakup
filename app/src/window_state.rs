//! Remembers where the main window was. The display is stored by its UUID, which survives restarts,
//! and the position relative to that display, which is how GPUI gives and takes it.

use crate::mac;
use gpui::{App, Bounds, DisplayId, Pixels, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub const DEFAULT_SIZE: (f32, f32) = (780., 580.);
pub const MIN_SIZE: (f32, f32) = (720., 480.);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    display: Option<String>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    full_screen: bool,
}

/// Settings, history and models.
pub fn data_dir() -> PathBuf {
    // Another folder for tests, so that they never touch the real history.
    if let Some(dir) = std::env::var_os("SPEAKUP_DATA_DIR") {
        return dir.into();
    }
    let home = std::env::var_os("HOME").map_or_else(std::env::temp_dir, PathBuf::from);
    home.join("Library/Application Support/SpeakUp")
}

fn file() -> PathBuf {
    data_dir().join("window.json")
}

impl SavedWindow {
    pub fn of(window: &Window, cx: &App) -> Self {
        let state = window.window_bounds();
        // While in full screen this is the size to go back to.
        let bounds = state.get_bounds();
        Self {
            display: window.display(cx).and_then(|display| display.uuid().ok()).map(|uuid| uuid.to_string()),
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            full_screen: matches!(state, WindowBounds::Fullscreen(_)),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        fs::create_dir_all(data_dir())?;
        let part = file().with_extension("json.part");
        fs::write(&part, serde_json::to_vec_pretty(self)?)?;
        Ok(fs::rename(part, file())?)
    }
}

/// Where to open: the saved place if its display is still there, else the middle of the main display.
pub fn restore(cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    let saved = fs::read(file()).ok().and_then(|json| serde_json::from_slice::<SavedWindow>(&json).ok());
    if let Some(saved) = saved {
        let display = cx
            .displays()
            .into_iter()
            .find(|display| display.uuid().is_ok_and(|uuid| Some(uuid.to_string()) == saved.display));
        if let Some(display) = display {
            let bounds = Bounds::new(
                point(px(saved.x), px(saved.y)),
                size(px(saved.width.max(MIN_SIZE.0)), px(saved.height.max(MIN_SIZE.1))),
            );
            return (Some(display.id()), mac::fit_on_display(bounds, display.id(), cx));
        }
    }
    let display = cx.primary_display().map(|display| display.id());
    (display, Bounds::centered(display, size(px(DEFAULT_SIZE.0), px(DEFAULT_SIZE.1)), cx))
}
