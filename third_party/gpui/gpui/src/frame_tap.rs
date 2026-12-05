#![allow(missing_docs)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const FRAME_TAP_ENV: &str = "ARDIA_FRAME_TAP";
pub const BACKGROUND_ENV: &str = "ARDIA_BACKGROUND";

static FRAME_TAP_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

pub fn frame_tap_dir() -> Option<&'static Path> {
    FRAME_TAP_DIR
        .get_or_init(|| {
            frame_tap_dir_from(
                std::env::var_os(FRAME_TAP_ENV).as_deref(),
                std::env::var_os(BACKGROUND_ENV).as_deref(),
            )
        })
        .as_deref()
}

pub fn films_hidden_windows() -> bool {
    frame_tap_dir().is_some()
}

pub fn frame_tap_dir_from(tap: Option<&OsStr>, background: Option<&OsStr>) -> Option<PathBuf> {
    let tap = tap.filter(|tap| !tap.is_empty())?;
    let background = background?.to_str()?.trim();
    if matches!(background, "" | "0" | "false" | "no") {
        return None;
    }
    Some(PathBuf::from(tap))
}

