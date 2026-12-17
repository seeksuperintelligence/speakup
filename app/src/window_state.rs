//! Remembers where the main window was. The display is stored by its UUID, which survives restarts,
//! and the position relative to that display, which is how GPUI gives and takes it.

use crate::{mac, theme};
use gpui::{App, Bounds, DisplayId, Pixels, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

/// At scale 1. The window is opened at the size times the scale.
pub const DEFAULT_SIZE: (f32, f32) = theme::WINDOW;
pub const MIN_SIZE: (f32, f32) = theme::WINDOW_MIN;

/// The scales cmd + and cmd - step through. The automatic one is never below 1.
pub const STEPS: [f32; 9] = [0.86, 0.93, 1., 1.09, 1.17, 1.27, 1.36, 1.46, 1.6];

/// The scale that makes the 15 pt text look like 13 pt on a classic 109 ppi display, on this display.
/// On a MacBook at its default resolution that is 1. With "More Space" the points are smaller, so it grows.
pub fn automatic_scale(points_per_inch: Option<f32>) -> f32 {
    let Some(ppi) = points_per_inch else { return 1. };
    let wanted = 13. * (ppi / 109.).sqrt() / 14.;
    nearest(wanted.max(1.))
}

/// The step nearest to `scale`.
pub fn nearest(scale: f32) -> f32 {
    STEPS.into_iter().min_by(|a, b| (a - scale).abs().total_cmp(&(b - scale).abs())).unwrap_or(1.)
}

/// The next step up (`by` = 1) or down (-1) from `scale`.
pub fn step(scale: f32, by: i32) -> f32 {
    let at = STEPS.iter().position(|step| *step == nearest(scale)).unwrap_or(2) as i32;
    STEPS[(at + by).clamp(0, STEPS.len() as i32 - 1) as usize]
}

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

/// Where to open: the saved place if its display is still there, else the middle of the main display
/// at the default size times the scale. The smallest size grows with the scale too.
pub fn restore(scale: impl Fn(Option<DisplayId>, &App) -> f32, cx: &App) -> (Option<DisplayId>, Bounds<Pixels>) {
    let saved = fs::read(file()).ok().and_then(|json| serde_json::from_slice::<SavedWindow>(&json).ok());
    if let Some(saved) = saved {
        let display = cx
            .displays()
            .into_iter()
            .find(|display| display.uuid().is_ok_and(|uuid| Some(uuid.to_string()) == saved.display));
        if let Some(display) = display {
            let scale = scale(Some(display.id()), cx);
            let bounds = Bounds::new(
                point(px(saved.x), px(saved.y)),
                size(px(saved.width.max(MIN_SIZE.0 * scale)), px(saved.height.max(MIN_SIZE.1 * scale))),
            );
            return (Some(display.id()), mac::fit_on_display(bounds, display.id(), cx));
        }
    }
    let display = cx.primary_display().map(|display| display.id());
    let scale = scale(display, cx);
    (display, Bounds::centered(display, size(px(DEFAULT_SIZE.0 * scale), px(DEFAULT_SIZE.1 * scale)), cx))
}

#[cfg(test)]
mod tests {
    use super::{automatic_scale, step};

    #[test]
    fn the_scale_follows_the_size_of_a_point() {
        assert_eq!(automatic_scale(None), 1.);
        // A 27 inch display at 2560 x 1440, and a MacBook Pro 14 at its default.
        assert_eq!(automatic_scale(Some(109.)), 1.);
        assert_eq!(automatic_scale(Some(127.)), 1.);
        // The same MacBook with "More Space".
        assert_eq!(automatic_scale(Some(152.)), 1.09);
        assert_eq!(automatic_scale(Some(400.)), 1.6);
    }

    #[test]
    fn steps_stop_at_both_ends() {
        assert_eq!(step(1., 1), 1.09);
        assert_eq!(step(1.04, -1), 0.93);
        assert_eq!(step(1.6, 1), 1.6);
        assert_eq!(step(0.86, -1), 0.86);
    }
}
