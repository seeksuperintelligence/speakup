//! Colours and sizes, kept in a GPUI global so every view can read them with `cx.theme()`.
//!
//! One rule for type: the app speaks SF Pro, the user's own words are set in New York.

use gpui::{App, FontWeight, Global, Hsla, Rems, WindowAppearance, rems, rgb, rgba};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// Behind the page.
    pub bg: Hsla,
    /// Over the blurred desktop, behind the navigation.
    pub sidebar: Hsla,
    pub sidebar_line: Hsla,
    /// The same for the wide left half of the first run page.
    pub welcome: Hsla,
    /// Popups and tooltips.
    pub raised: Hsla,
    pub text: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    /// Hairlines between rows.
    pub line: Hsla,
    /// Buttons.
    pub fill: Hsla,
    pub fill_hover: Hsla,
    pub fill_active: Hsla,
    /// Fields, the track of a segmented control, the row under the pointer.
    pub fill_2: Hsla,
    /// The selected item in the navigation.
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
            bg: rgb(0x151517).into(),
            sidebar: rgba(0x19191bd6).into(),
            sidebar_line: rgba(0xffffff12).into(),
            welcome: rgba(0x19191bc2).into(),
            raised: rgb(0x2c2c2e).into(),
            text: rgb(0xf9fafb).into(),
            text_2: rgb(0xcfd3d6).into(),
            text_3: rgb(0xadb2b8).into(),
            line: rgba(0xffffff24).into(),
            fill: rgba(0xffffff18).into(),
            fill_hover: rgba(0xffffff24).into(),
            fill_active: rgba(0xffffff30).into(),
            fill_2: rgba(0xffffff0f).into(),
            selected: rgba(0xffffff17).into(),
            thumb: rgb(0x48484b).into(),
            track: rgba(0xffffff2b).into(),
            accent: rgb(0x7aaaff).into(),
            accent_fill: rgb(0x3a6cdb).into(),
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
            sidebar: rgba(0xf6f7f9d6).into(),
            sidebar_line: rgba(0x0f111517).into(),
            welcome: rgba(0xf6f7f9b8).into(),
            raised: rgb(0xffffff).into(),
            text: rgb(0x0f1115).into(),
            text_2: rgb(0x3a3e45).into(),
            text_3: rgb(0x5f646c).into(),
            line: rgba(0x0f111526).into(),
            fill: rgba(0x0f111512).into(),
            fill_hover: rgba(0x0f11151c).into(),
            fill_active: rgba(0x0f111528).into(),
            fill_2: rgba(0x0f11150d).into(),
            selected: rgba(0x0f111516).into(),
            thumb: rgb(0xffffff).into(),
            track: rgba(0x0f111529).into(),
            accent: rgb(0x4176e6).into(),
            accent_fill: rgb(0x3a6cdb).into(),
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

/// The font of the user's own words.
/// The dot is part of the name: macOS hides this family from font menus. `app::init` loads it.
pub const SERIF: &str = ".New York";

/// Every page shares one axis: a margin column, then the content.
pub const MARGIN_WIDTH: f32 = 172.;
pub const AXIS_GAP: f32 = 14.;
pub const PAGE_LEFT: f32 = 24.;
pub const PAGE_RIGHT: f32 = 22.;
pub const SIDEBAR_WIDTH: f32 = 152.;
/// Corner of buttons, fields and segmented controls.
pub const RADIUS: f32 = 10.;
