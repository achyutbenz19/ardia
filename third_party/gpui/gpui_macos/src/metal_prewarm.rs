use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::autoreleasepool;
use objc2_quartz_core::CATransaction;

use crate::renderer;

const KILL_SWITCH: &str = "ARDIA_GPUI_PREWARM";

static STARTED: AtomicBool = AtomicBool::new(false);

fn allowed_by(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0" | "false" | "off" | "no"))
}

fn claim(started: &AtomicBool) -> bool {
    !started.swap(true, Ordering::AcqRel)
}

pub(crate) fn start() {
    if !allowed_by(std::env::var(KILL_SWITCH).ok().as_deref()) || !claim(&STARTED) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("gpui-metal-prewarm".into())
        .spawn(warm);
    if let Err(problem) = spawned {
        log::warn!("couldn't start the Metal prewarm thread: {problem}");
    }
}

fn warm() {
    autoreleasepool(|_| {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let renderer = renderer::new_renderer(renderer::Context::default(), false, true, false);
        if let Err(problem) = &renderer {
            log::warn!("Metal prewarm failed: {problem:#}");
        }
        drop(renderer);
        CATransaction::commit();
    });
}

