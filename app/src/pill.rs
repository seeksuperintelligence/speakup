//! The pill: a small overlay at the bottom of the screen you work on, with your voice and your words.
//!
//! The window is made once, hidden, when the app starts. Showing it is then only a move and an
//! `orderFrontRegardless`, so it is there on the first frame after the key goes down. While it is
//! hidden macOS stops its display link and it costs nothing.

use crate::{mac, state::{self, Phase}};
use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext as _, Bounds, Context, IntoElement, Render, Subscription, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, rgb,
    size,
};
use std::time::Duration;

/// Wide enough for the longest pill plus its shadow.
pub const WINDOW: (f32, f32) = (560., 108.);
/// From the bottom of the pill to the Dock or the screen edge.
const GAP: f32 = 22.;
const PILL_HEIGHT: f32 = 44.;
const FADE: Duration = Duration::from_millis(170);

pub struct PillView {
    _subs: [Subscription; 1],
}

impl PillView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { _subs: [cx.observe(&state::state(cx), |_, _, cx| cx.notify())] }
    }
}

impl Render for PillView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = state::state(cx).read(cx).phase.clone();
        div().size_full().flex().items_center().justify_center().when(phase != Phase::Idle, |el| {
            el.child(div().h(px(PILL_HEIGHT)).px(px(18.)).rounded_full().bg(rgb(0x111113)).text_color(gpui::white()).child(format!("{phase:?}")))
        })
    }
}

/// The window around the view.
pub struct Pill {
    window: WindowHandle<PillView>,
    shown: bool,
    hiding: Option<Task<()>>,
}

impl Pill {
    /// Makes the hidden window.
    pub fn create(cx: &mut App) -> Task<Result<Pill>> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(WINDOW.0), px(WINDOW.1))))),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            // GPUI slows inactive windows to 30 fps, and this window is never active.
            inactive_frame_interval: Some(Duration::from_secs_f64(1. / 60.)),
            ..Default::default()
        };
        let opening = cx.open_window(options, |_, cx| cx.new(PillView::new));
        cx.spawn(async move |cx| {
            let window = opening.await?;
            cx.update(|cx| {
                window.update(cx, |_, window, _| {
                    let native = mac::ns_window(window).context("the pill has no NSWindow")?;
                    mac::make_overlay(&native);
                    anyhow::Ok(())
                })
            })??;
            Ok(Pill { window, shown: false, hiding: None })
        })
    }

    /// Shows or hides the window so that it fits what is going on.
    pub fn follow(&mut self, phase: &Phase, cx: &mut App) -> Result<()> {
        let wanted = *phase != Phase::Idle;
        if wanted == self.shown {
            return Ok(());
        }
        self.shown = wanted;
        if wanted { self.show(cx) } else { self.hide(cx) }
    }

    fn show(&mut self, cx: &mut App) -> Result<()> {
        self.hiding = None; // Cancels an `orderOut` that is still waiting.
        self.window.update(cx, |_, window, _| {
            let native = mac::ns_window(window).context("the pill has no NSWindow")?;
            if let Some(screen) = mac::active_screen() {
                let gap = (GAP - (WINDOW.1 - PILL_HEIGHT) / 2.) as f64;
                mac::place_bottom_center(&native, &screen, WINDOW.0 as f64, WINDOW.1 as f64, gap);
            }
            mac::show_without_focus(&native);
            Ok(())
        })?
    }

    fn hide(&mut self, cx: &mut App) -> Result<()> {
        let window = self.window;
        self.hiding = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(FADE).await;
            cx.update(|cx| {
                window
                    .update(cx, |_, window, _| {
                        if let Some(native) = mac::ns_window(window) {
                            mac::hide(&native);
                        }
                    })
                    .ok();
            });
        }));
        Ok(())
    }
}
