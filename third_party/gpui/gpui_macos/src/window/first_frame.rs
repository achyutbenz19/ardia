//! Presenting a new window's first frame while it opens.
//!
//! A window that waits for its first frame request shows nothing until the
//! next display refresh after AppKit starts its frame source. Drawing the
//! first scene as the window opens, presented with the Core Animation
//! transaction that orders the window in, puts it on screen with content.

use gpui::{DevicePixels, Size};

const SYNC_FIRST_FRAME_ENV: &str = "ARDIA_GPUI_SYNC_FIRST_FRAME";

/// Whether a window may still present its first frame synchronously.
#[derive(Debug)]
pub(super) struct FirstFrame {
    enabled: bool,
    claimed: bool,
}

impl Default for FirstFrame {
    fn default() -> Self {
        Self {
            enabled: true,
            claimed: false,
        }
    }
}

impl FirstFrame {
    /// On unless `ARDIA_GPUI_SYNC_FIRST_FRAME=0`.
    pub(super) fn from_env() -> Self {
        Self::from_setting(std::env::var(SYNC_FIRST_FRAME_ENV).ok().as_deref())
    }

    fn from_setting(value: Option<&str>) -> Self {
        Self {
            enabled: value.is_none_or(|value| value.trim() != "0"),
            claimed: false,
        }
    }

    /// Claims the one synchronous first frame. Returns `false` when disabled
    /// or already claimed, so every later frame comes from the frame source.
    pub(super) fn claim(&mut self) -> bool {
        if !self.enabled || self.claimed {
            return false;
        }
        self.claimed = true;
        true
    }

    /// Gives up the synchronous first frame, as when the window has already
    /// drawn through its frame source.
    pub(super) fn forgo(&mut self) {
        self.claimed = true;
    }
}

/// Whether a layer whose drawables are `drawable` can show a view of
/// `view` device pixels unstretched.
pub(super) fn drawable_fits(drawable: Size<DevicePixels>, view: Size<DevicePixels>) -> bool {
    drawable == view && drawable.width.0 > 0 && drawable.height.0 > 0
}

