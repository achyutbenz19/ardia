//! Shrinks a hidden window's drawables so their memory goes back to the system.
//!
//! A `CAMetalLayer` keeps a pool of full-window drawables. Changing its
//! `drawableSize` releases the pooled drawables of the old size, while the one
//! on screen stays the layer's contents until the next frame replaces it. So a
//! hidden window parks at a tiny drawable size and keeps showing its last frame,
//! and it gets its full size back before drawing again.

use super::renderer::{self, Renderer};
use gpui::{DevicePixels, Size, size};

pub(super) const PARKED_DRAWABLE_SIZE: Size<DevicePixels> = size(DevicePixels(1), DevicePixels(1));

const PARK_DRAWABLES_ENV: &str = "ARDIA_GPUI_PARK_DRAWABLES";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParkReason {
    Occlusion,
    Idle,
}

#[derive(Debug)]
pub(super) struct DrawableParking {
    enabled: bool,
    parked: Option<(Size<DevicePixels>, ParkReason)>,
    pool_user: Option<renderer::InstanceBufferPoolUser>,
}

impl Default for DrawableParking {
    fn default() -> Self {
        Self {
            enabled: true,
            parked: None,
            pool_user: None,
        }
    }
}

impl DrawableParking {
    pub(super) fn from_env() -> Self {
        Self {
            enabled: std::env::var(PARK_DRAWABLES_ENV).map_or(true, |value| value != "0"),
            parked: None,
            pool_user: None,
        }
    }

    pub(super) fn sharing(mut self, instance_buffer_pool: &renderer::Context) -> Self {
        self.pool_user = Some(renderer::InstanceBufferPool::register_user(
            instance_buffer_pool,
        ));
        self
    }

    fn release_pool(&self, instance_buffer_pool: &renderer::Context) {
        if let Some(user) = &self.pool_user {
            user.set_idle(true);
        }
        instance_buffer_pool.lock().shrink_if_every_user_idle();
    }

    pub(super) fn is_parked(&self) -> bool {
        self.parked.is_some()
    }

    pub(super) fn is_occlusion_parked(&self) -> bool {
        matches!(self.parked, Some((_, ParkReason::Occlusion)))
    }

    pub(super) fn is_idle_parked(&self) -> bool {
        matches!(self.parked, Some((_, ParkReason::Idle)))
    }

    pub(super) fn park(&mut self, current: Size<DevicePixels>) -> Option<Size<DevicePixels>> {
        if !self.enabled {
            return None;
        }
        if let Some((_, reason)) = &mut self.parked {
            *reason = ParkReason::Occlusion;
            return None;
        }
        if area(current) <= area(PARKED_DRAWABLE_SIZE) {
            return None;
        }
        self.parked = Some((current, ParkReason::Occlusion));
        Some(PARKED_DRAWABLE_SIZE)
    }

    pub(super) fn park_idle(&mut self, current: Size<DevicePixels>) -> Option<Size<DevicePixels>> {
        if !self.enabled || self.is_parked() || area(current) <= area(PARKED_DRAWABLE_SIZE) {
            return None;
        }
        self.parked = Some((current, ParkReason::Idle));
        Some(PARKED_DRAWABLE_SIZE)
    }

    pub(super) fn unpark(&mut self) -> Option<Size<DevicePixels>> {
        self.parked.take().map(|(full_size, _)| full_size)
    }

    pub(super) fn resize(&mut self, new_size: Size<DevicePixels>) -> Option<Size<DevicePixels>> {
        match &mut self.parked {
            Some((full_size, _)) => {
                *full_size = new_size;
                None
            }
            None => Some(new_size),
        }
    }
}

pub(super) fn park_layer(
    parking: &mut DrawableParking,
    renderer: &mut Renderer,
    instance_buffer_pool: &renderer::Context,
) {
    let Some(layer) = renderer.layer() else {
        return;
    };
    let current = layer.drawableSize();
    let current = size(
        DevicePixels(current.width.round() as i32),
        DevicePixels(current.height.round() as i32),
    );
    if let Some(parked_size) = parking.park(current) {
        renderer.update_drawable_size(parked_size);
        parking.release_pool(instance_buffer_pool);
    }
}

pub(super) fn park_layer_idle(
    parking: &mut DrawableParking,
    renderer: &mut Renderer,
    instance_buffer_pool: &renderer::Context,
) -> bool {
    let Some(layer) = renderer.layer() else {
        return false;
    };
    let current = layer.drawableSize();
    let current = size(
        DevicePixels(current.width.round() as i32),
        DevicePixels(current.height.round() as i32),
    );
    if let Some(parked_size) = parking.park_idle(current) {
        renderer.update_drawable_size(parked_size);
        parking.release_pool(instance_buffer_pool);
        return true;
    }
    false
}

pub(super) fn unpark_layer(parking: &mut DrawableParking, renderer: &mut Renderer) -> bool {
    match parking.unpark() {
        Some(full_size) => {
            if let Some(user) = &parking.pool_user {
                user.set_idle(false);
            }
            renderer.update_drawable_size(full_size);
            true
        }
        None => false,
    }
}

fn area(size: Size<DevicePixels>) -> i64 {
    i64::from(size.width.0.max(0)) * i64::from(size.height.0.max(0))
}

