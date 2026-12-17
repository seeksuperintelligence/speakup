//! The waveform in the pill: how loud it was, running from right to left. The right edge is now.

use gpui::{Bounds, Hsla, IntoElement, Pixels, Window, canvas, fill, point, prelude::*, px, size};
use std::collections::VecDeque;

const BARS: usize = 24;
const BAR: f32 = 3.;
const PITCH: f32 = 6.;
const HEIGHT: f32 = 28.;
/// A silent bar is a dot, so silence looks calm and not broken.
const DOT: f32 = 3.;
pub const WIDTH: f32 = BARS as f32 * PITCH - (PITCH - BAR);
/// How long one bar listens.
const BAR_SECONDS: f32 = 0.062;
/// Below this it is silence.
const QUIET: f32 = 0.035;

pub struct Wave {
    /// Finished bars, the newest last.
    bars: VecDeque<f32>,
    /// The loudest moment of the bar that is coming in now.
    coming: f32,
    /// How far it has come in, 0 to 1.
    slid: f32,
    /// The level, quick to rise and slower to fall.
    level: f32,
}

impl Default for Wave {
    fn default() -> Self {
        Self { bars: VecDeque::from([0.; BARS]), coming: 0., slid: 0., level: 0. }
    }
}

impl Wave {
    pub fn advance(&mut self, seconds: f32, level: f32) {
        let level = if level.is_finite() { level.clamp(0., 1.) } else { 0. };
        // A quick fall keeps the dip between two syllables: 60 ms keeps about two thirds of it.
        let time = if level > self.level { 0.012 } else { 0.06 };
        self.level += (level - self.level) * (1. - (-seconds / time).exp());
        self.coming = self.coming.max(self.level);
        // Nothing to hear and nothing left to show: stand still.
        if self.slid == 0. && self.coming < QUIET && self.bars.iter().all(|&bar| bar < QUIET) {
            self.coming = 0.;
            return;
        }
        self.slid += seconds / BAR_SECONDS;
        while self.slid >= 1. {
            self.slid -= 1.;
            self.bars.pop_front();
            self.bars.push_back(self.coming);
            self.coming = self.level;
            if self.coming < QUIET && self.bars.iter().all(|&bar| bar < QUIET) {
                self.slid = 0.;
            }
        }
    }

    /// Position, height and strength of every bar that can be seen.
    fn shapes(&self, still: bool) -> Vec<(f32, f32, f32)> {
        let tall = |level: f32| if level < QUIET { DOT } else { DOT + (HEIGHT - DOT) * level };
        if still {
            // Reduce Motion: nothing travels. The bars stand in place and only get taller and shorter.
            return (0..BARS)
                .map(|ix| {
                    let shape = 0.45 + 0.55 * (ix as f32 * 2.4).sin().abs();
                    (ix as f32 * PITCH, tall(self.level * shape), 0.8)
                })
                .collect();
        }
        self.bars
            .iter()
            .copied()
            .chain([self.coming])
            .enumerate()
            .map(|(ix, level)| {
                let x = (ix as f32 - self.slid) * PITCH;
                let end = WIDTH - BAR;
                // Old sound is softer, and both ends fade while a bar slides in or out.
                let age = (x / end).clamp(0., 1.);
                let edge = (1. + x / PITCH).min(1. - (x - end) / PITCH).clamp(0., 1.);
                (x, tall(level), (0.28 + 0.72 * age.powf(0.8)) * edge)
            })
            .collect()
    }

    pub fn draw(&self, color: Hsla, still: bool) -> impl IntoElement + use<> {
        let shapes = self.shapes(still);
        canvas(|_, _, _| (), move |bounds, _, window, _| {
            for (x, height, strength) in shapes {
                bar(bounds, x, height, color.opacity(strength), window);
            }
        })
        .w(px(WIDTH))
        .h(px(HEIGHT))
        .flex_none()
    }
}

/// `count` dots. With `wave` they take turns standing up, for the moment the last words are worked out.
pub fn dots(count: usize, wave: Option<f32>, color: Hsla) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        for ix in 0..count {
            let up = wave.map_or(0., |seconds| (seconds * 6.5 - ix as f32 * 0.75).sin().max(0.).powi(2));
            bar(bounds, ix as f32 * PITCH, DOT + 8. * up, color.opacity(0.7 + 0.3 * up), window);
        }
    })
    .w(px(dots_width(count)))
    .h(px(HEIGHT))
    .flex_none()
}

pub fn dots_width(count: usize) -> f32 {
    count as f32 * PITCH - (PITCH - BAR)
}

fn bar(bounds: Bounds<Pixels>, x: f32, height: f32, color: Hsla, window: &mut Window) {
    let top = bounds.center().y - px(height / 2.);
    let shape = Bounds::new(point(bounds.left() + px(x), top), size(px(BAR), px(height)));
    window.paint_quad(fill(shape, color).corner_radii(px(BAR / 2.)));
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1. / 60.;

    #[test]
    fn stands_still_in_silence() {
        let mut wave = Wave::default();
        for _ in 0..600 {
            wave.advance(FRAME, 0.01);
            assert_eq!(wave.slid, 0.);
        }
        assert!(wave.shapes(false).iter().all(|(_, height, _)| *height == DOT));
    }

    #[test]
    fn a_word_runs_through_and_leaves() {
        let mut wave = Wave::default();
        for _ in 0..12 {
            wave.advance(FRAME, 0.8);
        }
        assert!(wave.shapes(false).iter().any(|(x, height, _)| *x > 100. && *height > 18.));
        for _ in 0..180 {
            wave.advance(FRAME, 0.);
        }
        assert!(wave.shapes(false).iter().all(|(_, height, _)| *height == DOT));
        assert_eq!(wave.slid, 0.);
    }

    #[test]
    fn bars_move_evenly_and_survive_bad_levels() {
        let mut wave = Wave::default();
        let mut last = None;
        for frame in 0..300 {
            wave.advance(FRAME, if frame % 50 == 0 { f32::NAN } else { 0.5 });
            let x = wave.shapes(false)[0].0;
            if let Some(last) = last {
                let step: f32 = (last - x + PITCH) % PITCH;
                assert!((step - PITCH * FRAME / BAR_SECONDS).abs() < 0.01, "{step}");
            }
            last = Some(x);
        }
    }
}
