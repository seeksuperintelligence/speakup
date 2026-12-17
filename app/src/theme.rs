//! Colours and sizes, kept in a GPUI global so every view can read them with `cx.theme()`.
//!
//! One typeface everywhere, SF Pro: 15/20 for everything, 13/18 for group labels, 20/26 for page titles.
//! The window is a sidebar on `window_bg` and one panel; the content sits in boxes (`widgets::surface`).

use gpui::{App, FontWeight, Global, Hsla, Rems, WindowAppearance, rems, rgb, rgba};
use speakup_core::Look;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// The window itself, behind the sidebar and around the panel.
    pub window_bg: Hsla,
    /// Behind the page: the main panel.
    pub bg: Hsla,
    /// The panel's 1 px edge.
    pub panel_border: Hsla,
    /// A box (`widgets::surface`), its 1 px edge and the highlight along its top.
    pub surface: Hsla,
    pub surface_border: Hsla,
    pub highlight: Hsla,
    /// The chosen item of the sidebar, and its edge.
    pub nav: Hsla,
    pub nav_border: Hsla,
    /// The icon square in the sidebar's bottom box.
    pub well: Hsla,
    /// Popups and tooltips.
    pub raised: Hsla,
    pub text: Hsla,
    /// Values next to a label, tabs that are not chosen.
    pub text_2: Hsla,
    /// Second lines of a row.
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
            window_bg: rgb(0x111113).into(),
            bg: rgb(0x161618).into(),
            panel_border: rgba(0xffffff12).into(),
            surface: rgb(0x1b1b1e).into(),
            surface_border: rgba(0xffffff14).into(),
            highlight: rgba(0xffffff0a).into(),
            nav: rgb(0x232327).into(),
            nav_border: rgba(0xffffff12).into(),
            well: rgba(0xffffff0f).into(),
            raised: rgb(0x2c2c2e).into(),
            text: rgb(0xf5f5f7).into(),
            text_2: rgba(0xffffffa3).into(),
            text_quiet: rgba(0xffffff99).into(),
            text_3: rgba(0xffffff80).into(),
            line: rgba(0xffffff0f).into(),
            fill: rgb(0x2b2b30).into(),
            fill_hover: rgb(0x333339).into(),
            fill_active: rgb(0x242428).into(),
            fill_2: rgba(0xffffff0f).into(),
            selected: rgba(0xffffff17).into(),
            thumb: rgb(0x36363c).into(),
            track: rgba(0xffffff2b).into(),
            accent: rgb(0x5b8ef5).into(),
            accent_fill: rgb(0x3b74ec).into(),
            accent_text: rgb(0x8db4ff).into(),
            on_accent: rgb(0xffffff).into(),
            red: rgb(0xff5f57).into(),
            rest: rgb(0x858a91).into(),
            shadow: rgba(0x00000055).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            window_bg: rgb(0xececef).into(),
            bg: rgb(0xf7f7f8).into(),
            panel_border: rgba(0x00000012).into(),
            surface: rgb(0xffffff).into(),
            surface_border: rgba(0x00000014).into(),
            highlight: rgba(0xffffff00).into(),
            nav: rgb(0xffffff).into(),
            nav_border: rgba(0x00000014).into(),
            well: rgba(0x0000000d).into(),
            raised: rgb(0xffffff).into(),
            text: rgb(0x1d1d1f).into(),
            text_2: rgba(0x000000a6).into(),
            text_quiet: rgba(0x0000009c).into(),
            text_3: rgba(0x00000094).into(),
            line: rgba(0x0000000f).into(),
            fill: rgb(0xffffff).into(),
            fill_hover: rgb(0xf4f4f6).into(),
            fill_active: rgb(0xe8e8eb).into(),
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

    /// The colours for a setting, when it says which.
    pub fn for_look(look: Look) -> Option<Self> {
        match look {
            Look::Auto => None,
            Look::Light => Some(Self::light()),
            Look::Dark => Some(Self::dark()),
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
pub const WINDOW: (f32, f32) = (900., 640.);
pub const WINDOW_MIN: (f32, f32) = (760., 540.);
/// The sidebar: its width, the room at its sides, and where its first item starts. The traffic lights
/// sit in the middle of the first `TOP`.
pub const SIDEBAR: f32 = 208.;
pub const SIDEBAR_SIDE: f32 = 12.;
pub const NAV_TOP: f32 = 56.;
pub const TOP: f32 = 52.;
/// An item of the sidebar, and the room between two.
pub const NAV_ITEM: f32 = 36.;
pub const NAV_GAP: f32 = 2.;
/// The main panel: its distance from the window's top, right and bottom edges, its corner, and the room
/// inside it at the sides and at the top.
pub const PANEL_INSET: f32 = 8.;
pub const PANEL_RADIUS: f32 = 12.;
pub const PANEL_SIDE: f32 = 24.;
pub const PANEL_TOP: f32 = 22.;
/// The page title's line, and the room under it.
pub const TITLE: f32 = 26.;
pub const TITLE_BELOW: f32 = 18.;
/// The corner of a box (`widgets::surface`).
pub const BOX_RADIUS: f32 = 14.;
/// A setting in a box: label left, control right.
pub const ROW: f32 = 48.;
/// Buttons: their height and corner. Fields and segmented controls share the corner.
pub const BUTTON: f32 = 32.;
pub const RADIUS: f32 = 9.;
