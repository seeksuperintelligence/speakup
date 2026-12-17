//! A thin ring that fills clockwise from the top, for downloads. Put an icon in the middle with `.child(..)`.

use crate::theme::u;
use gpui::{Bounds, Div, Hsla, PathBuilder, Pixels, canvas, div, point, prelude::*, px};

/// A ring of `size` design pixels with a 2 pixel line: `track` all around, `color` over `fraction` of it.
/// Returns a centred box, so an icon given as a child sits in the middle.
pub fn progress_ring(fraction: f32, size: f32, color: Hsla, track: Hsla) -> Div {
    let fraction = fraction.clamp(0., 1.);
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(size))
        .child(
            canvas(|_, _, _| {}, move |bounds, _, window, _| {
                let line = px(2.);
                if let Some(path) = arc(bounds, line, 1.) {
                    window.paint_path(path, track);
                }
                if fraction > 0.
                    && let Some(path) = arc(bounds, line, fraction)
                {
                    window.paint_path(path, color);
                }
            })
            .absolute()
            .size_full(),
        )
}

/// The part of the circle inside `bounds` from 12 o'clock clockwise, as a stroke `line` wide.
fn arc(bounds: Bounds<Pixels>, line: Pixels, fraction: f32) -> Option<gpui::Path> {
    let radius = (bounds.size.width.min(bounds.size.height) - line) / 2.;
    let centre = bounds.center();
    let at = |turn: f32| {
        let angle = turn * std::f32::consts::TAU;
        point(centre.x + radius * angle.sin(), centre.y - radius * angle.cos())
    };
    let radii = point(radius, radius);
    let mut path = PathBuilder::stroke(line);
    path.move_to(at(0.));
    if fraction >= 0.999 {
        // One arc cannot end where it starts, so a full circle is two halves.
        path.arc_to(radii, px(0.), false, true, at(0.5));
        path.arc_to(radii, px(0.), false, true, at(0.));
    } else {
        path.arc_to(radii, px(0.), fraction > 0.5, true, at(fraction));
    }
    path.build().ok()
}
