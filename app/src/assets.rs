//! Icons compiled into the binary. GPUI only uses the alpha of an SVG and paints it in the
//! element's `text_color`, so one file works in every colour.

use crate::theme::u;
use anyhow::Result;
use gpui::{AssetSource, SharedString, Styled, Svg, svg};
use std::borrow::Cow;

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),* }

        impl Icon {
            pub const fn path(self) -> &'static str {
                match self { $(Icon::$name => concat!("icons/", $file, ".svg")),* }
            }
        }

        const FILES: &[(&str, &[u8])] = &[
            $((concat!("icons/", $file, ".svg"), include_bytes!(concat!("../assets/icons/", $file, ".svg")))),*
        ];
    };
}

icons! {
    Models = "models", History = "history", Settings = "settings",
    Mic = "mic", MicOff = "mic-off", Type = "type",
    ArrowOut = "arrow-out", Check = "check", Close = "close", Copy = "copy", Ear = "ear",
    Pause = "pause", Resume = "resume", Search = "search", Trash = "trash", UpDown = "up-down",
    ChevronDown = "chevron-down", ChevronRight = "chevron-right", ArrowDown = "arrow-down", Retry = "retry", Download = "download",
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES.iter().find(|(name, _)| *name == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| (*name).into()).collect())
    }
}

/// An icon of `size` design pixels. Colour it with `.text_color(..)`.
pub fn icon(icon: Icon, size: f32) -> Svg {
    svg().path(icon.path()).size(u(size)).flex_none()
}
