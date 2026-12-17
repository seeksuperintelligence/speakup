//! Colours and sizes, kept in a GPUI global so every view can read them with `cx.theme()`.
//!
//! One typeface everywhere, SF Pro, in two sizes: 15/20 for everything, 13/18 for group headings and the footer.

use gpui::{App, FontWeight, Global, Hsla, Rems, WindowAppearance, rems, rgb, rgba};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// Behind the page.
    pub bg: Hsla,
    /// Popups and tooltips.
    pub raised: Hsla,
    pub text: Hsla,
    /// Values next to a label, tabs that are not chosen.
    pub text_2: Hsla,
    /// Second lines of a row, the footer.
    pub text_quiet: Hsla,
    /// Headings of groups, times.
    pub text_3: Hsla,
    /// Hairlines between rows.
    pub line: Hsla,
    /// Buttons.
    pub fill: Hsla,
    pub fill_hover: Hsla,
    pub fill_active: Hsla,
    /// Fields, the track of a segmented control, the row under the pointer.
    pub fill_2: Hsla,
    /// The selected tab.
    pub selected: Hsla,
    /// The moving part of a segmented control.
    pub thumb: Hsla,
    /// A switch that is off.
    pub track: Hsla,
    /// Progress, the caret, marks that were added.
    pub accent: Hsla,
    /// Behind white text: the one primary button, a switch that is on.
    pub accent_fill: Hsla,
    pub accent_text: Hsla,
    pub on_accent: Hsla,
    pub red: Hsla,
    /// Waveforms and empty radio buttons at rest.
    pub rest: Hsla,
    pub shadow: Hsla,
}

impl Global for Theme {}

impl Theme {
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: rgb(0x161617).into(),
            raised: rgb(0x2c2c2e).into(),
            text: rgb(0xf5f5f7).into(),
            text_2: rgba(0xffffffa6).into(),
            text_quiet: rgba(0xffffff8c).into(),
            text_3: rgba(0xffffff73).into(),
            line: rgba(0xffffff24).into(),
            fill: rgba(0xffffff18).into(),
            fill_hover: rgba(0xffffff24).into(),
            fill_active: rgba(0xffffff30).into(),
            fill_2: rgba(0xffffff0f).into(),
            selected: rgba(0xffffff17).into(),
            thumb: rgb(0x48484b).into(),
            track: rgba(0xffffff2b).into(),
            accent: rgb(0x7aaaff).into(),
            accent_fill: rgb(0x3d72e6).into(),
            accent_text: rgb(0x7aaaff).into(),
            on_accent: rgb(0xffffff).into(),
            red: rgb(0xff5f57).into(),
            rest: rgb(0x858a91).into(),
            shadow: rgba(0x00000066).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: rgb(0xffffff).into(),
            raised: rgb(0xffffff).into(),
            text: rgb(0x1d1d1f).into(),
            text_2: rgba(0x000000a6).into(),
            text_quiet: rgba(0x0000008c).into(),
            text_3: rgba(0x00000073).into(),
            line: rgba(0x0f111526).into(),
            fill: rgba(0x0f111512).into(),
            fill_hover: rgba(0x0f11151c).into(),
            fill_active: rgba(0x0f111528).into(),
            fill_2: rgba(0x0f11150d).into(),
            selected: rgba(0x0f111516).into(),
            thumb: rgb(0xffffff).into(),
            track: rgba(0x0f111529).into(),
            accent: rgb(0x4176e6).into(),
            accent_fill: rgb(0x3d72e6).into(),
            accent_text: rgb(0x2f63d3).into(),
            on_accent: rgb(0xffffff).into(),
            red: rgb(0xe5484d).into(),
            rest: rgb(0x8b9098).into(),
            shadow: rgba(0x0000001f).into(),
        }
    }

    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
        }
    }
}

/// `cx.theme()` in any view, because `Context<T>` derefs to `App`.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

/// A length in design pixels that grows with the text zoom (cmd+ and cmd-).
/// Use it for everything except hairlines: `.p(u(12.))`, `.text_size(u(14.))`.
pub fn u(design_px: f32) -> Rems {
    rems(design_px / BASE_REM)
}

/// GPUI's default rem size, which is what `u` divides by.
pub const BASE_REM: f32 = 16.;

/// Medium weight of the system font. `FontWeight::MEDIUM` (500) quietly gives the regular one: GPUI reads
/// the medium face as 530, and the CSS rule for 500 then prefers thinner faces. Asking for 530 works.
pub const MEDIUM: FontWeight = FontWeight(530.);

/// The one typeface: SF Pro, as the system names it.
pub const FONT: &str = ".SystemUIFont";

/// The size of the window at scale 1, and the smallest it may get.
pub const WINDOW: (f32, f32) = (720., 560.);
pub const WINDOW_MIN: (f32, f32) = (640., 480.);
/// The strip at the top with the traffic lights and the tabs.
pub const TOP: f32 = 52.;
/// Where the content of a page starts, from the top of the window.
pub const CONTENT_TOP: f32 = 76.;
/// Every page is one column this wide at most, centred in the window.
pub const COLUMN: f32 = 544.;
/// The least room left and right of the column in a narrow window.
pub const COLUMN_SIDE: f32 = 32.;
/// The line at the bottom with the microphone and the key.
pub const FOOTER: f32 = 48.;
pub const FOOTER_SIDE: f32 = 20.;
/// A setting: label left, control right. 44 rather than the design's 48, so that all nine settings fit
/// between the tabs and the footer of a 720 x 560 window.
pub const ROW: f32 = 44.;
/// Corner of buttons, fields and segmented controls.
pub const RADIUS: f32 = 8.;
