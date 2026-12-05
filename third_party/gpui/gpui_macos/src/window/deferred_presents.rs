use super::{FrameSource, MacWindowState, frame_drawable, gesture_present, native_views};
use crate::renderer::{DeferredPresent, DeferredPresentReady};
use dispatch2::{
    _dispatch_source_type_data_add, DispatchObject, DispatchQueue, DispatchRetained, DispatchSource,
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    ffi::c_void,
    mem,
    rc::{Rc, Weak},
    sync::Arc,
};

pub(super) trait Pending {
    fn is_ready(&self) -> bool;
    fn is_stale(&self) -> bool;
}

pub(super) trait Supersedes {
    fn over(self, older: Self) -> Self;
}

impl Pending for DeferredPresent {
    fn is_ready(&self) -> bool {
        DeferredPresent::is_ready(self)
    }

    fn is_stale(&self) -> bool {
        DeferredPresent::is_stale(self)
    }
}

pub(super) struct DeferredPresents<P, L> {
    pending: VecDeque<(P, L)>,
    carried: Option<L>,
    presented: u64,
    superseded: u64,
}

impl<P, L> Default for DeferredPresents<P, L> {
    fn default() -> Self {
        Self {
            pending: VecDeque::new(),
            carried: None,
            presented: 0,
            superseded: 0,
        }
    }
}

impl<P: Pending, L: Supersedes> DeferredPresents<P, L> {
    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub(super) fn holds_layouts(&self) -> bool {
        !self.pending.is_empty() || self.carried.is_some()
    }

    pub(super) fn release_stale(&mut self) {
        while let Some(index) = self
            .pending
            .iter()
            .position(|(present, _)| present.is_stale())
        {
            let Some((present, layout)) = self.pending.remove(index) else {
                break;
            };
            drop(present);
            self.carry(layout);
            self.superseded += 1;
        }
    }

    fn carry(&mut self, layout: L) {
        self.carried = Some(match self.carried.take() {
            Some(older) => layout.over(older),
            None => layout,
        });
    }

    fn with_carried(&mut self, layout: L) -> L {
        match self.carried.take() {
            Some(older) => layout.over(older),
            None => layout,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.pending.len()
    }

    pub(super) fn presented(&self) -> u64 {
        self.presented
    }

    pub(super) fn superseded(&self) -> u64 {
        self.superseded
    }

    pub(super) fn push(&mut self, present: P, layout: L) {
        self.pending.push_back((present, layout));
    }

    pub(super) fn take_ready(&mut self) -> Option<(P, L)> {
        self.release_stale();
        let newest = self
            .pending
            .iter()
            .rposition(|(present, _)| present.is_ready() && !present.is_stale())?;
        let mut taken = self.pending.drain(..=newest);
        let (mut present, mut layout) = taken.next()?;
        for (newer_present, newer_layout) in taken {
            drop(mem::replace(&mut present, newer_present));
            layout = newer_layout.over(layout);
            self.superseded += 1;
        }
        self.presented += 1;
        let layout = self.with_carried(layout);
        Some((present, layout))
    }

    pub(super) fn supersede_all(&mut self, layout: L) -> L {
        let mut older: Option<L> = self.carried.take();
        for (present, pending_layout) in self.pending.drain(..) {
            drop(present);
            older = Some(match older {
                Some(older) => pending_layout.over(older),
                None => pending_layout,
            });
            self.superseded += 1;
        }
        match older {
            Some(older) => layout.over(older),
            None => layout,
        }
    }

    pub(super) fn clear(&mut self) {
        self.pending.clear();
        self.carried = None;
    }
}

pub(super) struct DeferredPresentDelivery {
    source: DispatchRetained<DispatchSource>,
}

impl DeferredPresentDelivery {
    pub(super) fn new(window_state: Weak<Mutex<MacWindowState>>) -> Self {
        let window_state = Weak::into_raw(window_state);
        let source = unsafe {
            let source = DispatchSource::new(
                &raw const _dispatch_source_type_data_add as *mut _,
                0,
                0,
                Some(DispatchQueue::main()),
            );
            source.set_context(window_state as *mut c_void);
            source.set_event_handler_f(present_ready_frame);
            source.set_cancel_handler_f(release_delivery_context);
            source.resume();
            source
        };
        Self { source }
    }

    pub(super) fn ready(&self) -> DeferredPresentReady {
        let source = self.source.clone();
        Arc::new(move || source.merge_data(1))
    }
}

impl Drop for DeferredPresentDelivery {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

extern "C" fn release_delivery_context(context: *mut c_void) {
    drop(unsafe { Weak::from_raw(context as *const Mutex<MacWindowState>) });
}

extern "C" fn present_ready_frame(context: *mut c_void) {
    let window_state =
        mem::ManuallyDrop::new(unsafe { Weak::from_raw(context as *const Mutex<MacWindowState>) });
    if let Some(window_state) = window_state.upgrade() {
        present_ready(&window_state);
    }
}

fn present_ready(window_state: &Rc<Mutex<MacWindowState>>) {
    let mut lock = window_state.lock();
    let Some((present, layout)) = lock.deferred_presents.take_ready() else {
        return;
    };
    let gesture_started = layout.gesture_started;
    let presented_with_transaction = lock.renderer.presents_with_transaction();
    lock.renderer.set_presents_with_transaction(true);
    drop(lock);
    frame_drawable::in_transaction(|| {
        present.present();
        native_views::apply_layout(window_state, layout);
    });
    frame_drawable::flush_transaction();
    let (metal_frames, in_gesture, wake_non_gesture) = {
        let mut lock = window_state.lock();
        let metal_frames = match &lock.frame_source {
            FrameSource::Metal(metal_frames) => Some(metal_frames.clone()),
            FrameSource::DisplayLink(_) => None,
        };
        let in_gesture = metal_frames
            .as_ref()
            .is_some_and(|frames| frames.is_in_gesture_mode());
        let keep_transactional = presented_with_transaction || in_gesture;
        lock.renderer
            .set_presents_with_transaction(keep_transactional);
        let wake_non_gesture = !in_gesture
            && lock.unpresented_frames > 0
            && !lock.closed.load(std::sync::atomic::Ordering::Acquire)
            && !lock.keeps_drawables_parked();
        let executor = wake_non_gesture.then(|| {
            lock.unpresented_frames = 1;
            lock.foreground_executor.clone()
        });
        if executor.is_none()
            && !in_gesture
            && !lock.in_frame_callback
            && lock.deferred_presents.is_empty()
        {
            lock.flush_pending_traffic_light();
        }
        (metal_frames, in_gesture, executor)
    };
    if let (Some(metal_frames), Some(started)) = (&metal_frames, gesture_started) {
        metal_frames.record_deferred_gesture_present(started);
    }
    if in_gesture && let Some(metal_frames) = &metal_frames {
        gesture_present::present_if_due(window_state, metal_frames);
    } else if let Some(executor) = wake_non_gesture {
        let weak = Rc::downgrade(window_state);
        executor
            .spawn(async move {
                if let Some(window_state) = weak.upgrade() {
                    let mut lock = window_state.lock();
                    if let Some(mut callback) = lock.request_frame_callback.take() {
                        drop(lock);
                        callback(gpui::RequestFrameOptions {
                            require_presentation: true,
                            signal_source: gpui::FrameRequestSource::NativeCallback,
                            ..Default::default()
                        });
                        window_state.lock().request_frame_callback = Some(callback);
                        native_views::check_pointer_after_frame(&window_state);
                    }
                }
            })
            .detach();
    }
    native_views::check_pointer_after_frame(window_state);
}

