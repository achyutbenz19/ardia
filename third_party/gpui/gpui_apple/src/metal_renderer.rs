use crate::metal_atlas::{AtlasReclaimer, MetalAtlas};

mod frame_tap;
use anyhow::{Context as _, Result};
use block2::RcBlock;
use gpui::{
    AtlasTextureId, Bounds, ContentMask, Corners, DevicePixels, PaintSurface, PaintedPath,
    PrimitiveBatch, ScaledPixels, Scene, SceneBatch, Size, point, quad_depth, quad_depth_scale,
    size,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use image::{Rgba32FImage, RgbaImage};
use objc2::{Message, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFRetained, CFString, CGSize};
use objc2_core_graphics::{
    CGColorSpace, kCGColorSpaceDisplayP3, kCGColorSpaceExtendedDisplayP3, kCGColorSpaceExtendedSRGB,
};
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferGetWidthOfPlane, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};
use objc2_foundation::{NSRange, NSString};
#[cfg(target_os = "macos")]
use objc2_metal::MTLCopyAllDevices;
use objc2_metal::{
    MTLBlendFactor, MTLBlendOperation, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandEncoder, MTLCommandQueue, MTLCompareFunction, MTLCreateSystemDefaultDevice,
    MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice, MTLDrawable, MTLGPUFamily,
    MTLLibrary, MTLLoadAction, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState,
    MTLResourceOptions, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage, MTLViewport,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use objc2_metal::{MTLBlitCommandEncoder, MTLOrigin, MTLRegion, MTLSize};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer, CATransaction};
use parking_lot::{Condvar, Mutex};

use std::{
    cell::Cell,
    mem,
    mem::MaybeUninit,
    ops::Range,
    ptr,
    rc::Rc,
    slice,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(not(feature = "runtime_shaders"))]
const SHADERS_METALLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shaders.metallib"));
#[cfg(feature = "runtime_shaders")]
const SHADERS_SOURCE_FILE: &str = include_str!(concat!(env!("OUT_DIR"), "/stitched_shaders.metal"));
/// Metal requires the offset a buffer is bound at to be 256-byte aligned.
const INSTANCE_BUFFER_ALIGNMENT: usize = 256;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;
const GROUP_TEXTURE_STEP: usize = 64;
const GROUP_DEPTH_CACHE: usize = 4;

pub type Context = Arc<Mutex<InstanceBufferPool>>;
pub type Renderer = MetalRenderer;

pub fn new_renderer(
    context: self::Context,
    transparent: bool,
    use_display_p3: bool,
    deep_color: bool,
) -> Result<Renderer> {
    MetalRenderer::new_with_deep_color(context, transparent, use_display_p3, deep_color)
}

#[allow(missing_docs)]
pub fn drawable_pixel_format(deep_color: bool) -> MTLPixelFormat {
    if deep_color {
        MTLPixelFormat::RGBA16Float
    } else {
        MTLPixelFormat::BGRA8Unorm
    }
}

fn layer_color_space_name(use_display_p3: bool, deep_color: bool) -> Option<&'static CFString> {
    unsafe {
        match (use_display_p3, deep_color) {
            (false, false) => None,
            (true, false) => Some(kCGColorSpaceDisplayP3),
            (false, true) => Some(kCGColorSpaceExtendedSRGB),
            (true, true) => Some(kCGColorSpaceExtendedDisplayP3),
        }
    }
}

#[allow(missing_docs)]
pub fn drawable_bytes_per_pixel(format: MTLPixelFormat) -> Result<usize> {
    match format {
        MTLPixelFormat::BGRA8Unorm => Ok(4),
        MTLPixelFormat::RGBA16Float => Ok(8),
        other => anyhow::bail!("unsupported drawable pixel format {other:?}"),
    }
}

#[allow(missing_docs)]
pub fn drawable_pixels_to_rgba8(format: MTLPixelFormat, bytes: &[u8]) -> Result<Vec<u8>> {
    match format {
        MTLPixelFormat::BGRA8Unorm => Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[blue, green, red, alpha]| [red, green, blue, alpha])
            .collect()),
        MTLPixelFormat::RGBA16Float => Ok(half_floats(bytes)
            .map(|value| (value.clamp(0., 1.) * 255.).round() as u8)
            .collect()),
        other => anyhow::bail!("unsupported drawable pixel format {other:?}"),
    }
}

#[allow(missing_docs)]
pub fn drawable_pixels_to_rgba_f32(format: MTLPixelFormat, bytes: &[u8]) -> Result<Vec<f32>> {
    match format {
        MTLPixelFormat::BGRA8Unorm => Ok(drawable_pixels_to_rgba8(format, bytes)?
            .into_iter()
            .map(|value| f32::from(value) / 255.)
            .collect()),
        MTLPixelFormat::RGBA16Float => Ok(half_floats(bytes).collect()),
        other => anyhow::bail!("unsupported drawable pixel format {other:?}"),
    }
}

fn half_floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| half_to_f32(u16::from_le_bytes(pair)))
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1. } else { -1. };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0. => f32::INFINITY,
        31 => f32::NAN,
        _ => (1. + fraction / 1024.) * 2f32.powi(exponent - 15),
    }
}

pub struct InstanceBufferPool {
    buffer_size: usize,
    buffers: Vec<InstanceBuffer>,
    users: Vec<std::sync::Weak<AtomicBool>>,
}

const MAX_POOLED_INSTANCE_BUFFERS: usize = 2;
const DEFAULT_INSTANCE_BUFFER_SIZE: usize = 256 * 1024;

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self {
            buffer_size: DEFAULT_INSTANCE_BUFFER_SIZE,
            buffers: Vec::new(),
            users: Vec::new(),
        }
    }
}

#[allow(missing_docs)]
#[derive(Debug)]
pub struct InstanceBufferPoolUser {
    idle: Arc<AtomicBool>,
    pool: std::sync::Weak<Mutex<InstanceBufferPool>>,
}

impl InstanceBufferPoolUser {
    #[allow(missing_docs)]
    pub fn set_idle(&self, idle: bool) {
        self.idle.store(idle, Ordering::Release);
    }
}

impl Drop for InstanceBufferPoolUser {
    fn drop(&mut self) {
        self.idle.store(true, Ordering::Release);
        if let Some(pool) = self.pool.upgrade() {
            pool.lock().shrink_if_every_user_idle();
        }
    }
}

struct InstanceBuffer {
    metal_buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: usize,
}

// SAFETY: Each buffer has one CPU writer and returns to the mutex-protected pool only after GPU completion.
unsafe impl Send for InstanceBuffer {}

impl InstanceBufferPool {
    pub(crate) fn reset(&mut self, buffer_size: usize) {
        self.buffer_size = buffer_size;
        self.buffers.clear();
    }

    #[allow(missing_docs)]
    pub fn register_user(pool: &Arc<Mutex<Self>>) -> InstanceBufferPoolUser {
        let idle = Arc::new(AtomicBool::new(false));
        let mut locked = pool.lock();
        locked.users.retain(|user| user.strong_count() > 0);
        locked.users.push(Arc::downgrade(&idle));
        InstanceBufferPoolUser {
            idle,
            pool: Arc::downgrade(pool),
        }
    }

    #[allow(missing_docs)]
    pub fn every_user_idle(&mut self) -> bool {
        self.users.retain(|user| user.strong_count() > 0);
        self.users
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .all(|idle| idle.load(Ordering::Acquire))
    }

    #[allow(missing_docs)]
    pub fn shrink_if_every_user_idle(&mut self) -> bool {
        if !self.every_user_idle() {
            return false;
        }
        self.reset(DEFAULT_INSTANCE_BUFFER_SIZE);
        true
    }

    #[allow(missing_docs)]
    pub fn buffer_size(&self) -> usize {
        self.buffer_size
    }

    fn acquire(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
        unified_memory: bool,
    ) -> Result<InstanceBuffer> {
        if let Some(buffer) = self.buffers.pop() {
            return Ok(buffer);
        }
        let options = if unified_memory {
            MTLResourceOptions::StorageModeShared
                // Buffers are write only which can benefit from the combined cache
                // https://developer.apple.com/documentation/metal/mtlresourceoptions/cpucachemodewritecombined
                | MTLResourceOptions::CPUCacheModeWriteCombined
        } else {
            MTLResourceOptions::StorageModeManaged
        };
        let buffer = device
            .newBufferWithLength_options(self.buffer_size, options)
            .with_context(|| format!("allocating {}-byte instance buffer", self.buffer_size))?;
        Ok(InstanceBuffer {
            metal_buffer: buffer,
            size: self.buffer_size,
        })
    }

    fn release(&mut self, buffer: InstanceBuffer) {
        if buffer.size == self.buffer_size && self.buffers.len() < MAX_POOLED_INSTANCE_BUFFERS {
            self.buffers.push(buffer)
        }
    }
}

#[allow(missing_docs)]
#[cfg(any(test, feature = "test-support"))]
pub struct GpuQueueStall(Retained<objc2::runtime::AnyObject>);

#[cfg(any(test, feature = "test-support"))]
unsafe impl Send for GpuQueueStall {}

#[cfg(any(test, feature = "test-support"))]
impl GpuQueueStall {
    #[allow(missing_docs)]
    pub fn release(&self) {
        let _: () = unsafe { objc2::msg_send![&*self.0, setSignaledValue: 1u64] };
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for GpuQueueStall {
    fn drop(&mut self) {
        self.release();
    }
}

const TRANSACTION_SCHEDULE_WAIT: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, PartialEq)]
enum HandoffState {
    Waiting,
    Scheduled,
    HandedOff,
    ScheduledAfterHandOff,
}

struct TransactionHandoff {
    state: Mutex<HandoffState>,
    changed: Condvar,
}

impl Default for TransactionHandoff {
    fn default() -> Self {
        Self {
            state: Mutex::new(HandoffState::Waiting),
            changed: Condvar::new(),
        }
    }
}

impl TransactionHandoff {
    fn mark_scheduled(&self) -> bool {
        let mut state = self.state.lock();
        if *state == HandoffState::HandedOff {
            *state = HandoffState::ScheduledAfterHandOff;
            return true;
        }
        *state = HandoffState::Scheduled;
        self.changed.notify_all();
        false
    }

    fn is_scheduled_after_hand_off(&self) -> bool {
        *self.state.lock() == HandoffState::ScheduledAfterHandOff
    }

    fn wait_for_schedule(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock();
        while *state == HandoffState::Waiting {
            if self.changed.wait_until(&mut state, deadline).timed_out() {
                break;
            }
        }
        if *state == HandoffState::Scheduled {
            true
        } else {
            *state = HandoffState::HandedOff;
            false
        }
    }
}

#[allow(missing_docs)]
#[derive(Clone, Default)]
pub struct DrawablesInUse(Arc<std::sync::atomic::AtomicUsize>);

#[allow(missing_docs)]
impl DrawablesInUse {
    pub fn count(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn has_free_drawable(&self, maximum: usize) -> bool {
        self.count() + 2 <= maximum
    }

    pub fn lease(&self) -> DrawableLease {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        DrawableLease(self.0.clone())
    }
}

#[allow(missing_docs)]
pub struct DrawableLease(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for DrawableLease {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

struct PipelineSet {
    pipelines: Rc<Pipelines>,
    mask: Option<Rc<Pipelines>>,
    group: Option<Rc<GroupPipelines>>,
    mask_group: Option<Rc<GroupPipelines>>,
}

#[allow(missing_docs)]
pub struct CompositedTarget {
    pub index: usize,
    pub origin: [f32; 2],
    pub drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    pub lease: DrawableLease,
}

#[allow(missing_docs)]
pub type DeferredPresentReady = Arc<dyn Fn() + Send + Sync>;

#[allow(missing_docs)]
pub struct DeferredPresent {
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    composited: Vec<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    handoff: Arc<TransactionHandoff>,
    layer: Retained<CAMetalLayer>,
    layer_opaque: bool,
    format_generation: u64,
    current_format_generation: Arc<AtomicU64>,
}

impl DeferredPresent {
    #[allow(missing_docs)]
    pub fn is_ready(&self) -> bool {
        self.handoff.is_scheduled_after_hand_off()
    }

    #[allow(missing_docs)]
    pub fn is_stale(&self) -> bool {
        self.current_format_generation.load(Ordering::Acquire) != self.format_generation
    }

    #[allow(missing_docs)]
    pub fn present(self) {
        set_layer_opacity(&self.layer, self.layer_opaque);
        self.drawable.present();
        for drawable in &self.composited {
            drawable.present();
        }
    }
}

fn set_layer_opacity(layer: &CAMetalLayer, opaque: bool) {
    if layer.isOpaque() != opaque {
        layer.setOpaque(opaque);
    }
}

enum DisplayLinkMode {
    Detached,
    Attached {
        drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    },
}

pub struct MetalRenderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    layer: Option<Retained<CAMetalLayer>>,
    is_apple_gpu: bool,
    is_unified_memory: bool,
    presents_with_transaction: bool,
    display_link_mode: DisplayLinkMode,
    /// For headless rendering, tracks whether output should be opaque
    opaque: bool,
    /// Whether the last scene drawn to the layer let native views show through it.
    shows_native_views: bool,
    transaction_presents_handed_off: u64,
    deferred_present_ready: Option<DeferredPresentReady>,
    deferred_present: Option<DeferredPresent>,
    composited_targets: Vec<CompositedTarget>,
    composited_rendered: Vec<usize>,
    composited_frames: u64,
    command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    library: Retained<ProtocolObject<dyn MTLLibrary>>,
    use_display_p3: bool,
    drawable_format: MTLPixelFormat,
    format_generation: Arc<AtomicU64>,
    pipeline_format: MTLPixelFormat,
    pipelines_for_other_formats: Vec<(MTLPixelFormat, PipelineSet)>,
    pipeline_builds: u64,
    presented_stale_format: bool,
    pipelines: Rc<Pipelines>,
    mask_pipelines: Option<Rc<Pipelines>>,
    group_pipelines: Option<Rc<GroupPipelines>>,
    mask_group_pipelines: Option<Rc<GroupPipelines>>,
    depth_write_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_test_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    group_depth_textures: Vec<Retained<ProtocolObject<dyn MTLTexture>>>,
    group_textures: Vec<Retained<ProtocolObject<dyn MTLTexture>>>,
    group_masks: Vec<Option<Retained<ProtocolObject<dyn MTLTexture>>>>,
    instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    sprite_atlas: Arc<MetalAtlas>,
    _atlas_reclaimer: AtlasReclaimer,
    core_video_texture_cache: CFRetained<CVMetalTextureCache>,
    /// Offscreen render target reused across `render_scene` calls when
    /// rendering headlessly without reading pixels back.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    headless_render_target: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    frame_tap: Option<frame_tap::FrameTap>,
}

impl MetalRenderer {
    /// Creates a new MetalRenderer with a CAMetalLayer for window-based rendering.
    pub fn new(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        transparent: bool,
        use_display_p3: bool,
    ) -> Result<Self> {
        Self::new_with_deep_color(instance_buffer_pool, transparent, use_display_p3, false)
    }

    #[allow(missing_docs)]
    pub fn new_with_deep_color(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        transparent: bool,
        use_display_p3: bool,
        deep_color: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = CAMetalLayer::new();
        Self::configure_layer(&layer, &device, transparent, use_display_p3, deep_color);
        Self::new_internal(
            device,
            Some(layer),
            !transparent,
            use_display_p3,
            drawable_pixel_format(deep_color),
            instance_buffer_pool,
        )
    }

    pub fn from_layer(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        layer: &CAMetalLayer,
        transparent: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = layer.retain();
        Self::configure_layer(&layer, &device, transparent, false, false);
        Self::new_internal(
            device,
            Some(layer),
            !transparent,
            false,
            drawable_pixel_format(false),
            instance_buffer_pool,
        )
    }

    fn configure_layer(
        layer: &CAMetalLayer,
        device: &ProtocolObject<dyn MTLDevice>,
        transparent: bool,
        use_display_p3: bool,
        deep_color: bool,
    ) {
        layer.setDevice(Some(device));
        layer.setPixelFormat(drawable_pixel_format(deep_color));
        if let Some(name) = layer_color_space_name(use_display_p3, deep_color) {
            if let Some(color_space) = CGColorSpace::with_name(Some(name)) {
                layer.setColorspace(Some(&color_space));
            } else {
                log::error!("unable to create the {name} color space");
            }
        }
        // Support direct-to-display rendering if the window is not transparent
        // https://developer.apple.com/documentation/metal/managing-your-game-window-for-metal-in-macos
        layer.setOpaque(!transparent);
        layer.setMaximumDrawableCount(3);
        // Allow texture reading for visual tests and UI automation screenshots
        // (captures without ScreenCaptureKit). Only debug builds pay the
        // presentation cost, even when `test-support` is compiled in.
        #[cfg(all(feature = "test-support", debug_assertions))]
        layer.setFramebufferOnly(false);
        if gpui::frame_tap::films_hidden_windows() {
            layer.setFramebufferOnly(false);
        }
        layer.setAllowsNextDrawableTimeout(false);
        layer.setNeedsDisplayOnBoundsChange(true);
        // UIKit sizes a view's backing layer itself; only AppKit-hosted
        // layers need to track their superlayer's bounds.
        #[cfg(target_os = "macos")]
        layer.setAutoresizingMask(
            objc2_quartz_core::CAAutoresizingMask::LayerWidthSizable
                | objc2_quartz_core::CAAutoresizingMask::LayerHeightSizable,
        );
    }

    /// Creates a new headless MetalRenderer for offscreen rendering without a window.
    ///
    /// This renderer can render scenes to images without requiring a CAMetalLayer,
    /// window, or AppKit. Use `render_scene_to_image()` to render scenes.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn new_headless(instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>) -> Result<Self> {
        let device = Self::create_device()?;
        Self::new_internal(
            device,
            None,
            true,
            false,
            drawable_pixel_format(false),
            instance_buffer_pool,
        )
    }

    fn set_drawable_format(&mut self, format: MTLPixelFormat) -> Result<bool> {
        if format == self.drawable_format {
            return Ok(false);
        }
        self.drawable_format = format;
        self.format_generation.fetch_add(1, Ordering::AcqRel);
        #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
        {
            self.headless_render_target = None;
        }
        Ok(true)
    }

    fn bind_pipelines_for(&mut self, format: MTLPixelFormat) -> Result<()> {
        if format == self.pipeline_format {
            return Ok(());
        }
        let incoming = match self
            .pipelines_for_other_formats
            .iter()
            .position(|(cached, _)| *cached == format)
        {
            Some(index) => self.pipelines_for_other_formats.swap_remove(index).1,
            None => {
                let pipelines = Rc::new(Pipelines::new(&self.device, &self.library, format)?);
                self.pipeline_builds += 1;
                PipelineSet {
                    pipelines,
                    mask: None,
                    group: None,
                    mask_group: None,
                }
            }
        };
        let outgoing = PipelineSet {
            pipelines: mem::replace(&mut self.pipelines, incoming.pipelines),
            mask: mem::replace(&mut self.mask_pipelines, incoming.mask),
            group: mem::replace(&mut self.group_pipelines, incoming.group),
            mask_group: mem::replace(&mut self.mask_group_pipelines, incoming.mask_group),
        };
        self.pipelines_for_other_formats
            .push((self.pipeline_format, outgoing));
        self.pipeline_format = format;
        Ok(())
    }

    fn generation_for(&self, format: MTLPixelFormat) -> u64 {
        let current = self.format_generation.load(Ordering::Acquire);
        if format == self.drawable_format {
            current
        } else {
            current.wrapping_sub(1)
        }
    }

    #[allow(missing_docs)]
    pub fn presented_stale_format(&self) -> bool {
        self.presented_stale_format
    }

    #[allow(missing_docs)]
    pub fn pipeline_builds(&self) -> u64 {
        self.pipeline_builds
    }

    #[allow(missing_docs)]
    pub fn drawable_format(&self) -> MTLPixelFormat {
        self.drawable_format
    }

    #[allow(missing_docs)]
    pub fn set_deep_color(&mut self, deep_color: bool) -> Result<bool> {
        self.set_deep_color_with(deep_color, |name| CGColorSpace::with_name(Some(name)))
    }

    fn set_deep_color_with(
        &mut self,
        deep_color: bool,
        color_space_named: impl Fn(&CFString) -> Option<CFRetained<CGColorSpace>>,
    ) -> Result<bool> {
        let format = drawable_pixel_format(deep_color);
        if format == self.drawable_format {
            return Ok(false);
        }
        let color_space = match (
            &self.layer,
            layer_color_space_name(self.use_display_p3, deep_color),
        ) {
            (Some(_), Some(name)) => Some(
                color_space_named(name)
                    .with_context(|| format!("unable to create the {name} color space"))?,
            ),
            _ => None,
        };
        self.set_drawable_format(format)?;
        if let Some(layer) = &self.layer {
            layer.setPixelFormat(format);
            layer.setColorspace(color_space.as_deref());
        }
        Ok(true)
    }

    #[cfg(target_os = "macos")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        // Prefer low‐power integrated GPUs on Intel Mac. On Apple
        // Silicon, there is only ever one GPU, so this is equivalent to
        // `metal::Device::system_default()`.
        if let Some(device) = MTLCopyAllDevices()
            .iter()
            .min_by_key(|device| (device.isRemovable(), !device.isLowPower()))
        {
            Ok(device)
        } else {
            // For some reason `all()` can return an empty list, see https://github.com/zed-industries/zed/issues/37689
            // In that case, we fall back to the system default device.
            log::error!(
                "Unable to enumerate Metal devices; attempting to use system default device"
            );
            Self::system_default_device()
        }
    }

    #[cfg(target_os = "ios")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        Self::system_default_device()
    }

    fn system_default_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        MTLCreateSystemDefaultDevice().context("accessing a compatible Metal device")
    }

    fn new_internal(
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        layer: Option<Retained<CAMetalLayer>>,
        opaque: bool,
        use_display_p3: bool,
        drawable_format: MTLPixelFormat,
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    ) -> Result<Self> {
        #[cfg(feature = "runtime_shaders")]
        let library = device
            .newLibraryWithSource_options_error(
                &NSString::from_str(SHADERS_SOURCE_FILE),
                Some(&objc2_metal::MTLCompileOptions::new()),
            )
            .context("building Metal library")?;
        #[cfg(not(feature = "runtime_shaders"))]
        let library = device
            .newLibraryWithData_error(&dispatch2::DispatchData::from_static_bytes(
                SHADERS_METALLIB,
            ))
            .context("loading Metal library")?;

        // Shared memory can be used only if CPU and GPU share the same memory space.
        // https://developer.apple.com/documentation/metal/setting-resource-storage-modes
        // iOS does not support managed resources. Its simulator may report a
        // non-unified host GPU even though resources must still use shared storage.
        let is_unified_memory = cfg!(target_os = "ios") || device.hasUnifiedMemory();
        // Only Apple GPUs can create shared-storage textures on macOS.
        // https://developer.apple.com/documentation/metal/mtlgpufamily
        let is_apple_gpu = device.supportsFamily(MTLGPUFamily::Apple1);

        let pipelines = Rc::new(Pipelines::new(&device, &library, drawable_format)?);

        let depth_write_state = build_depth_stencil_state(&device, true)?;
        let depth_test_state = build_depth_stencil_state(&device, false)?;

        let command_queue = device.newCommandQueue().context("creating command queue")?;
        let supports_shared_storage = cfg!(target_os = "ios") || is_apple_gpu;
        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "PlatformWindow::sprite_atlas requires Arc, not Send or Sync"
        )]
        let sprite_atlas = Arc::new(MetalAtlas::new(device.clone(), supports_shared_storage));
        let atlas_reclaimer = AtlasReclaimer::new(&sprite_atlas);
        let mut cache = ptr::null_mut();
        // SAFETY: The output pointer is writable and both optional attribute dictionaries are absent.
        let status = unsafe {
            CVMetalTextureCache::create(None, None, &device, None, ptr::NonNull::from(&mut cache))
        };
        anyhow::ensure!(
            status == kCVReturnSuccess,
            "creating CoreVideo Metal texture cache: status {status}"
        );
        let cache = ptr::NonNull::new(cache).context("retrieving CoreVideo Metal texture cache")?;
        // SAFETY: The successful create call transfers ownership of this non-null cache.
        let core_video_texture_cache = unsafe { CFRetained::from_raw(cache) };

        let frame_tap = layer
            .as_ref()
            .and(gpui::frame_tap::frame_tap_dir())
            .map(frame_tap::FrameTap::new);
        Ok(Self {
            device,
            layer,
            presents_with_transaction: false,
            display_link_mode: DisplayLinkMode::Detached,
            is_apple_gpu,
            is_unified_memory,
            opaque,
            shows_native_views: false,
            transaction_presents_handed_off: 0,
            deferred_present_ready: None,
            deferred_present: None,
            composited_targets: Vec::new(),
            composited_rendered: Vec::new(),
            composited_frames: 0,
            command_queue,
            library,
            use_display_p3,
            drawable_format,
            format_generation: Arc::default(),
            pipeline_format: drawable_format,
            pipelines_for_other_formats: Vec::new(),
            pipeline_builds: 1,
            presented_stale_format: false,
            pipelines,
            mask_pipelines: None,
            group_pipelines: None,
            mask_group_pipelines: None,
            depth_write_state,
            depth_test_state,
            depth_texture: None,
            group_depth_textures: Vec::new(),
            group_textures: Vec::new(),
            group_masks: Vec::new(),
            instance_buffer_pool,
            sprite_atlas,
            _atlas_reclaimer: atlas_reclaimer,
            core_video_texture_cache,
            #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
            headless_render_target: None,
            frame_tap,
        })
    }

    pub fn layer(&self) -> Option<&CAMetalLayer> {
        self.layer.as_deref()
    }

    pub fn layer_ptr(&self) -> *mut CAMetalLayer {
        self.layer
            .as_ref()
            .map(|layer| Retained::as_ptr(layer).cast_mut())
            .unwrap_or(ptr::null_mut())
    }

    pub fn sprite_atlas(&self) -> &Arc<MetalAtlas> {
        &self.sprite_atlas
    }

    /// Draw the next frame into `drawable` instead of asking the layer for one.
    ///
    /// A `CAMetalDisplayLink` hands out each frame's drawable early enough for
    /// the frame to reach the display on time; `nextDrawable` would instead
    /// wait for the compositor to release one. Pass `None` once the frame is
    /// done, so a drawable the frame did not use goes back to the layer.
    ///
    /// Returns the drawable this replaces: after a frame, `Some` means the
    /// frame neither drew nor presented.
    ///
    /// This is a setter rather than a guard scoped to one frame because the
    /// window releases its lock on the renderer while GPUI draws.
    pub fn set_frame_drawable(
        &mut self,
        drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    ) -> Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> {
        match &mut self.display_link_mode {
            DisplayLinkMode::Attached { drawable: current } => mem::replace(current, drawable),
            DisplayLinkMode::Detached => {
                // Only a live link hands out drawables, and a link is detached
                // only after it has been invalidated.
                debug_assert!(
                    drawable.is_none(),
                    "received a display link drawable while detached"
                );
                None
            }
        }
    }

    /// Record whether a `CAMetalDisplayLink` drives the layer. While one
    /// does, frames are drawn only into the drawables it hands out.
    pub fn set_display_link_attached(&mut self, attached: bool) {
        self.display_link_mode = if attached {
            DisplayLinkMode::Attached { drawable: None }
        } else {
            DisplayLinkMode::Detached
        };
    }

    pub fn is_display_link_attached(&self) -> bool {
        matches!(self.display_link_mode, DisplayLinkMode::Attached { .. })
    }

    pub fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
    }

    pub fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.presents_with_transaction = presents_with_transaction;
        if let Some(layer) = &self.layer {
            layer.setPresentsWithTransaction(presents_with_transaction);
        }
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        if let Some(layer) = &self.layer {
            layer.setDrawableSize(CGSize::new(size.width.0 as f64, size.height.0 as f64));
        }
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        self.opaque = !transparent;
        if let Some(layer) = &self.layer {
            layer.setOpaque(self.opaque && !self.shows_native_views);
        }
    }

    pub fn destroy(&self) {
        // nothing to do
    }

    #[allow(missing_docs)]
    pub fn draw(
        &mut self,
        scene: &Scene,
    ) -> Option<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let composited = mem::take(&mut self.composited_targets);
        let layer = match &self.layer {
            Some(l) => l.clone(),
            None => {
                log::error!(
                    "draw() called on headless renderer - use render_scene_to_image() instead"
                );
                return None;
            }
        };
        // Native views sit beneath the layer, so it can only be opaque, and
        // eligible for direct-to-display presentation, while none are showing.
        let shows_native_views = scene.has_native_views();
        let drawable = match &mut self.display_link_mode {
            DisplayLinkMode::Attached { drawable } => {
                let Some(drawable) = drawable.take() else {
                    log::error!("skipped a frame drawn outside its display link's update");
                    return None;
                };
                drawable
            }
            DisplayLinkMode::Detached => {
                let Some(drawable) = layer.nextDrawable() else {
                    log::error!(
                        "failed to retrieve next drawable, drawable size: {:?}",
                        layer.drawableSize()
                    );
                    return None;
                };
                drawable
            }
        };
        // A display link's drawable was sized when the link handed it out,
        // which can be before a resize the layer has since taken.
        let texture = drawable.texture();
        let viewport_size: Size<DevicePixels> = size(
            (texture.width() as i32).into(),
            (texture.height() as i32).into(),
        );

        let command_buffer =
            match self.render_frame_with(scene, &drawable.texture(), viewport_size, &composited) {
                Ok(command_buffer) => command_buffer,
                Err(error) => {
                    log::error!("failed to render: {error:#}");
                    return None;
                }
            };
        self.shows_native_views = shows_native_views;
        self.presented_stale_format = texture.pixelFormat() != self.drawable_format;
        let layer_opaque = self.opaque && !shows_native_views;
        if let Some(tap) = self.frame_tap.as_mut() {
            tap.capture(&self.device, &command_buffer, &texture);
        }

        let rendered = mem::take(&mut self.composited_rendered);
        let (composited, group_leases): (Vec<_>, Vec<_>) = composited
            .into_iter()
            .filter(|target| rendered.contains(&target.index))
            .map(|target| (target.drawable, target.lease))
            .unzip();
        if !group_leases.is_empty() {
            let group_leases = Cell::new(Some(group_leases));
            let release_group_leases = RcBlock::new(
                move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                    group_leases.take();
                },
            );
            unsafe {
                command_buffer.addCompletedHandler(RcBlock::as_ptr(&release_group_leases));
            }
            self.composited_frames += 1;
        }
        if self.presents_with_transaction {
            self.present_in_transaction(&command_buffer, drawable, composited, layer, layer_opaque);
        } else {
            set_layer_opacity(&layer, layer_opaque);
            command_buffer.presentDrawable(ProtocolObject::from_ref(&*drawable));
            for drawable in &composited {
                command_buffer.presentDrawable(ProtocolObject::from_ref(&**drawable));
            }
            command_buffer.commit();
        }
        Some(command_buffer)
    }

    fn present_in_transaction(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
        composited: Vec<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
        layer: Retained<CAMetalLayer>,
        layer_opaque: bool,
    ) {
        let handoff = Arc::new(TransactionHandoff::default());
        let ready = self.deferred_present_ready.clone();
        let presents_itself = ready
            .is_none()
            .then(|| (drawable.clone(), composited.clone()));
        let scheduled = {
            let handoff = handoff.clone();
            RcBlock::new(
                move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                    if !handoff.mark_scheduled() {
                        return;
                    }
                    if let Some(ready) = &ready {
                        ready();
                    } else if let Some((drawable, composited)) = &presents_itself {
                        CATransaction::begin();
                        drawable.present();
                        for drawable in composited {
                            drawable.present();
                        }
                        CATransaction::commit();
                    }
                },
            )
        };
        unsafe {
            command_buffer.addScheduledHandler(RcBlock::as_ptr(&scheduled));
        }
        command_buffer.commit();
        if handoff.wait_for_schedule(TRANSACTION_SCHEDULE_WAIT) {
            set_layer_opacity(&layer, layer_opaque);
            drawable.present();
            for drawable in &composited {
                drawable.present();
            }
        } else {
            self.transaction_presents_handed_off += 1;
            if self.deferred_present_ready.is_some() {
                let format_generation = self.generation_for(drawable.texture().pixelFormat());
                self.deferred_present = Some(DeferredPresent {
                    drawable,
                    composited,
                    handoff,
                    layer,
                    layer_opaque,
                    format_generation,
                    current_format_generation: self.format_generation.clone(),
                });
            } else {
                set_layer_opacity(&layer, layer_opaque);
            }
        }
    }

    #[allow(missing_docs)]
    pub fn transaction_presents_handed_off(&self) -> u64 {
        self.transaction_presents_handed_off
    }

    #[allow(missing_docs)]
    pub fn set_deferred_present_ready(&mut self, ready: Option<DeferredPresentReady>) {
        self.deferred_present_ready = ready;
        if self.deferred_present_ready.is_none() {
            self.deferred_present = None;
        }
    }

    #[allow(missing_docs)]
    pub fn take_deferred_present(&mut self) -> Option<DeferredPresent> {
        self.deferred_present.take()
    }

    #[allow(missing_docs)]
    pub fn set_composited_targets(&mut self, targets: Vec<CompositedTarget>) {
        self.composited_targets = targets;
    }

    #[allow(missing_docs)]
    pub fn composited_frames(&self) -> u64 {
        self.composited_frames
    }

    #[allow(missing_docs)]
    pub fn records_frames(&self) -> bool {
        self.frame_tap.is_some()
    }

    #[allow(missing_docs)]
    pub fn supplied_drawable_format(&self) -> Option<MTLPixelFormat> {
        match &self.display_link_mode {
            DisplayLinkMode::Attached {
                drawable: Some(drawable),
            } => Some(drawable.texture().pixelFormat()),
            _ => None,
        }
    }

    #[allow(missing_docs)]
    pub fn supplied_drawable_size(&self) -> Option<Size<DevicePixels>> {
        match &self.display_link_mode {
            DisplayLinkMode::Attached {
                drawable: Some(drawable),
            } => {
                let texture = drawable.texture();
                Some(size(
                    DevicePixels(texture.width() as i32),
                    DevicePixels(texture.height() as i32),
                ))
            }
            _ => None,
        }
    }

    #[allow(missing_docs)]
    pub fn encode_scene_into(
        &mut self,
        scene: &Scene,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let viewport_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        self.render_frame(scene, texture, viewport_size)
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        self.render_frame_with(scene, texture, viewport_size, &[])
    }

    fn render_frame_with(
        &mut self,
        scene: &Scene,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        composited: &[CompositedTarget],
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        self.composited_rendered.clear();
        let mut writer = InstanceBufferWriter::new(
            &self.device,
            &self.instance_buffer_pool,
            self.is_unified_memory,
        )?;
        let instance_bindings = write_instances(scene, &mut writer).with_context(|| {
            format!(
                "writing instance data: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces",
                scene.paths.len(),
                scene.shadows.len(),
                scene.quads.len(),
                scene.underlines.len(),
                scene.monochrome_sprites.len(),
                scene.polychrome_sprites.len(),
                scene.surfaces.len(),
            )
        })?;
        let mut surface_textures = Vec::new();
        let command_buffer = self.draw_primitives_to_texture(
            scene,
            &instance_bindings,
            texture,
            viewport_size,
            &mut surface_textures,
            &mut writer,
            composited,
        )?;
        let atlas_read = Cell::new(Some(self.sprite_atlas.gpu_reads().read()));

        let instance_buffer_pool = self.instance_buffer_pool.clone();
        let frame_resources = Cell::new(Some((writer.finish(), surface_textures)));
        let block = RcBlock::new(
            move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                if let Some((instance_buffer, _surface_textures)) = frame_resources.take() {
                    instance_buffer_pool.lock().release(instance_buffer);
                }
                drop(atlas_read.take());
            },
        );
        // SAFETY: Metal copies the live block and invokes it once after this frame completes.
        // Its captures own the frame resources and use the pool mutex when returning the buffer.
        unsafe {
            command_buffer.addCompletedHandler(RcBlock::as_ptr(&block));
        }

        Ok(command_buffer)
    }

    /// Renders the scene to a texture and returns the pixel data as an RGBA image.
    /// This does not present the frame to screen - useful for visual testing
    /// where we want to capture what would be rendered without displaying it.
    ///
    /// Note: This requires a layer-backed renderer. For headless rendering,
    /// use `render_scene_to_image()` instead.
    #[cfg(any(test, feature = "test-support"))]
    pub fn render_to_image(&mut self, scene: &Scene) -> Result<RgbaImage> {
        let layer = self
            .layer
            .clone()
            .ok_or_else(|| anyhow::anyhow!("render_to_image requires a layer-backed renderer"))?;
        let viewport_size = layer.drawableSize();
        let viewport_size: Size<DevicePixels> = size(
            (viewport_size.width.ceil() as i32).into(),
            (viewport_size.height.ceil() as i32).into(),
        );
        // CAMetalDisplayLink owns the drawable, so render into a texture we own.
        self.render_offscreen(scene, viewport_size)
    }

    /// Renders a scene to an image without requiring a window or CAMetalLayer.
    ///
    /// This is the primary method for headless rendering. It creates an offscreen
    /// texture, renders the scene to it, and returns the pixel data as an RGBA image.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<RgbaImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene_to_image: {:?}", size);
        }

        // Headless callers do not have a Cocoa event-loop pool to release
        // autoreleased command buffers and render-pass descriptors.
        objc2::rc::autoreleasepool(|_| self.render_offscreen(scene, size))
    }

    /// Renders a scene into a new offscreen texture of `size` and reads it
    /// back, without presenting anything.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn render_offscreen(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<RgbaImage> {
        let texture = self.render_offscreen_texture(scene, size)?;
        read_texture_to_image(&texture)
    }

    #[allow(missing_docs)]
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene_to_float_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<Rgba32FImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene_to_float_image: {:?}", size);
        }
        objc2::rc::autoreleasepool(|_| {
            let texture = self.render_offscreen_texture(scene, size)?;
            read_texture_to_float_image(&texture)
        })
    }

    #[allow(missing_docs)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn stall_gpu_queue(&self) -> Result<GpuQueueStall> {
        let device: &objc2::runtime::AnyObject = self.device.as_ref();
        let event: Option<Retained<objc2::runtime::AnyObject>> =
            unsafe { objc2::msg_send![device, newSharedEvent] };
        let event = event.context("creating a shared event")?;
        let blocker = self
            .command_queue
            .commandBuffer()
            .context("creating the stalling command buffer")?;
        let blocker_object: &objc2::runtime::AnyObject = blocker.as_ref();
        let _: () =
            unsafe { objc2::msg_send![blocker_object, encodeWaitForEvent: &*event, value: 1u64] };
        blocker.commit();
        Ok(GpuQueueStall(event))
    }

    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn render_offscreen_texture(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_offscreen: {:?}", size);
        }

        let texture_descriptor = MTLTextureDescriptor::new();
        // SAFETY: The dimensions are positive and this descriptor creates a 2D texture.
        unsafe {
            texture_descriptor.setWidth(size.width.0 as usize);
            texture_descriptor.setHeight(size.height.0 as usize);
        }
        texture_descriptor.setPixelFormat(self.drawable_format);
        texture_descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        // Like the atlas, only Apple GPUs can create shared textures on macOS;
        // Intel Macs cannot, even with unified memory. iOS has no managed storage.
        let uses_shared_storage = cfg!(target_os = "ios") || self.is_apple_gpu;
        texture_descriptor.setStorageMode(if uses_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let target_texture = self
            .device
            .newTextureWithDescriptor(&texture_descriptor)
            .context("allocating offscreen render target")?;

        let command_buffer = self.render_frame(scene, &target_texture, size)?;

        // Managed textures require an explicit blit synchronize before the CPU
        // can read back the rendered data. Without this, get_bytes returns
        // stale zeros.
        if !uses_shared_storage {
            let blit = command_buffer
                .blitCommandEncoder()
                .context("creating blit command encoder")?;
            blit.synchronizeResource(ProtocolObject::from_ref(&*target_texture));
            blit.endEncoding();
        }

        command_buffer.commit();
        command_buffer.waitUntilCompleted();

        Ok(target_texture)
    }

    /// Renders a scene to a reused offscreen texture without reading pixels
    /// back or blocking on GPU completion.
    ///
    /// This mirrors the CPU cost of presenting a frame to a window (scene
    /// encoding, instance buffer writes, command submission) and is used by
    /// headless benchmark rendering, where the produced pixels are never
    /// inspected.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene: {:?}", size);
        }

        objc2::rc::autoreleasepool(|_| {
            let needs_new_target = self.headless_render_target.as_ref().is_none_or(|texture| {
                texture.width() != size.width.0 as usize
                    || texture.height() != size.height.0 as usize
                    || texture.pixelFormat() != self.drawable_format
            });
            if needs_new_target {
                let texture_descriptor = MTLTextureDescriptor::new();
                unsafe {
                    texture_descriptor.setWidth(size.width.0 as usize);
                    texture_descriptor.setHeight(size.height.0 as usize);
                }
                texture_descriptor.setPixelFormat(self.drawable_format);
                texture_descriptor
                    .setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
                texture_descriptor.setStorageMode(MTLStorageMode::Private);
                self.headless_render_target = Some(
                    self.device
                        .newTextureWithDescriptor(&texture_descriptor)
                        .context("allocating headless render target")?,
                );
            }
            let target_texture = self
                .headless_render_target
                .clone()
                .context("retrieving headless render target")?;

            let command_buffer = self.render_frame(scene, &target_texture, size)?;

            // Commit without waiting, mirroring presentation to a real window where
            // the CPU doesn't block on the GPU.
            command_buffer.commit();
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_primitives_to_texture(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
        writer: &mut InstanceBufferWriter,
        composited: &[CompositedTarget],
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        self.bind_pipelines_for(texture.pixelFormat())?;
        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        if scene.groups.is_empty() {
            self.group_textures.clear();
            self.group_masks.clear();
            self.group_depth_textures.clear();
        }
        let mut next_group_texture = 0;
        let group_targets = self.encode_groups(
            scene,
            (texture.pixelFormat(), viewport_size),
            &command_buffer,
            writer,
            surface_textures,
            &mut next_group_texture,
            composited,
        )?;
        let depth_texture = self.depth_texture_matching(texture)?;
        let pipelines = self.pipelines.clone();
        let groups = if scene.groups.is_empty() {
            None
        } else {
            Some(self.group_pipelines(texture.pixelFormat(), false)?)
        };
        self.encode_pass(
            scene,
            instance_bindings,
            texture,
            viewport_size,
            [0., 0.],
            if self.opaque { 1. } else { 0. },
            &depth_texture,
            &group_targets,
            surface_textures,
            &command_buffer,
            (&pipelines, groups.as_deref()),
        )?;
        Ok(command_buffer)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_groups(
        &mut self,
        scene: &Scene,
        (format, window): (MTLPixelFormat, Size<DevicePixels>),
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        writer: &mut InstanceBufferWriter,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
        next_group_texture: &mut usize,
        composited: &[CompositedTarget],
    ) -> Result<Vec<Option<GroupTarget>>> {
        let mut targets = Vec::with_capacity(scene.groups.len());
        for (index, group) in scene.groups.iter().enumerate() {
            let Some(bounds) =
                group_pixel_bounds(group.bounds, window).filter(|_| group.alpha > 0.)
            else {
                targets.push(None);
                continue;
            };
            let content = group.content.borrow();
            let inner = self.encode_groups(
                &content,
                (format, window),
                command_buffer,
                writer,
                surface_textures,
                next_group_texture,
                &[],
            )?;
            if let Some(target) = composited.iter().find(|target| {
                target.index == index && target.drawable.texture().pixelFormat() == format
            }) {
                let bindings = write_instances(&content, writer)?;
                let texture = target.drawable.texture();
                let texture_size = size(
                    DevicePixels(texture.width() as i32),
                    DevicePixels(texture.height() as i32),
                );
                let depth_texture = self.group_depth_texture_matching(&texture)?;
                let pipelines = self.pipelines.clone();
                let groups = if content.groups.is_empty() {
                    None
                } else {
                    Some(self.group_pipelines(format, false)?)
                };
                self.encode_pass(
                    &content,
                    &bindings,
                    &texture,
                    texture_size,
                    target.origin,
                    0.,
                    &depth_texture,
                    &inner,
                    surface_textures,
                    command_buffer,
                    (&pipelines, groups.as_deref()),
                )?;
                self.composited_rendered.push(index);
                targets.push(None);
                continue;
            }
            let bindings = write_instances(&content, writer)?;
            let texture = self.group_texture(*next_group_texture, bounds, format)?;
            *next_group_texture += 1;
            let texture_size = size(
                DevicePixels(texture.width() as i32),
                DevicePixels(texture.height() as i32),
            );
            let pass_origin = [bounds.origin.x.0, bounds.origin.y.0];
            let depth_texture = self.group_depth_texture_matching(&texture)?;
            let pipelines = self.pipelines.clone();
            let groups = if content.groups.is_empty() {
                None
            } else {
                Some(self.group_pipelines(format, false)?)
            };
            self.encode_pass(
                &content,
                &bindings,
                &texture,
                texture_size,
                pass_origin,
                0.,
                &depth_texture,
                &inner,
                surface_textures,
                command_buffer,
                (&pipelines, groups.as_deref()),
            )?;
            let needs_mask = !content.native_views.is_empty()
                || inner.iter().flatten().any(|target| target.mask.is_some());
            let mask = if needs_mask {
                let mask = self.group_mask(*next_group_texture - 1, &texture)?;
                let mask_pipelines = self.mask_pipelines(format)?;
                let mask_groups = if content.groups.is_empty() {
                    None
                } else {
                    Some(self.group_pipelines(format, true)?)
                };
                self.encode_pass(
                    &content,
                    &bindings,
                    &mask,
                    texture_size,
                    pass_origin,
                    0.,
                    &depth_texture,
                    &inner,
                    surface_textures,
                    command_buffer,
                    (&mask_pipelines, mask_groups.as_deref()),
                )?;
                Some(mask)
            } else {
                None
            };
            targets.push(Some(GroupTarget {
                texture,
                composite: GroupComposite {
                    bounds,
                    alpha: group.alpha.min(1.),
                    has_mask: u32::from(mask.is_some()),
                },
                mask,
            }));
        }
        Ok(targets)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_pass(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        origin: [f32; 2],
        clear_alpha: f64,
        depth_texture: &ProtocolObject<dyn MTLTexture>,
        group_targets: &[Option<GroupTarget>],
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        (pipelines, group_pipelines): (&Pipelines, Option<&GroupPipelines>),
    ) -> Result<()> {
        let command_encoder = new_command_encoder_for_texture(
            command_buffer,
            texture,
            depth_texture,
            viewport_size,
            MTLClearColor {
                red: 0.,
                green: 0.,
                blue: 0.,
                alpha: clear_alpha,
            },
        )?;
        let depth_scale = quad_depth_scale(scene.quads.len());
        // SAFETY: Metal copies both values, which match every vertex shader's
        // `GlobalInputIndex_ViewportSize` and `GlobalInputIndex_DepthScale` arguments.
        let viewport = [
            viewport_size,
            size(
                DevicePixels(origin[0] as i32),
                DevicePixels(origin[1] as i32),
            ),
        ];
        unsafe {
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&viewport).cast(),
                mem::size_of_val(&viewport),
                GlobalInputIndex::ViewportSize as usize,
            );
            command_encoder.setFragmentBytes_length_atIndex(
                ptr::NonNull::from(&origin).cast(),
                mem::size_of_val(&origin),
                GlobalInputIndex::PassOrigin as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&depth_scale).cast(),
                mem::size_of_val(&depth_scale),
                GlobalInputIndex::DepthScale as usize,
            );
        }

        self.draw_opaque_quads(
            pipelines,
            scene.quads.len(),
            instance_bindings,
            &command_encoder,
        );
        command_encoder.setDepthStencilState(Some(&self.depth_test_state));

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches_with_groups() {
            let batch = match batch {
                SceneBatch::Group(index) => {
                    let depth = quad_depth(quad_cursor, depth_scale) as f64;
                    command_encoder.setViewport(MTLViewport {
                        originX: 0.0,
                        originY: 0.0,
                        width: i32::from(viewport_size.width) as f64,
                        height: i32::from(viewport_size.height) as f64,
                        znear: depth,
                        zfar: depth,
                    });
                    if let Some(Some(target)) = group_targets.get(index)
                        && let Some(group_pipelines) = group_pipelines
                    {
                        self.draw_group(group_pipelines, target, &command_encoder);
                    }
                    continue;
                }
                SceneBatch::Primitives(batch) => batch,
            };
            // Quad shaders assign each quad its own depth.
            // In every other batch type, the depth is fixed to the position of the quad cursor.
            let (znear, zfar) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                (0.0, 1.0)
            } else {
                let depth = quad_depth(quad_cursor, depth_scale) as f64;
                (depth, depth)
            };
            command_encoder.setViewport(MTLViewport {
                originX: 0.0,
                originY: 0.0,
                width: i32::from(viewport_size.width) as f64,
                height: i32::from(viewport_size.height) as f64,
                znear,
                zfar,
            });

            match batch {
                PrimitiveBatch::Shadows(range) => {
                    self.draw_shadows(pipelines, range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    self.draw_quads(pipelines, range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_path_tiles(
                        pipelines,
                        tiles_start..path_tile_cursor,
                        instance_bindings,
                        &command_encoder,
                    )
                }
                PrimitiveBatch::Underlines(range) => {
                    self.draw_underlines(pipelines, range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::MonochromeSprites { texture_id, range } => self
                    .draw_monochrome_sprites(
                        pipelines,
                        texture_id,
                        range,
                        instance_bindings,
                        &command_encoder,
                    ),
                PrimitiveBatch::PolychromeSprites { texture_id, range } => self
                    .draw_polychrome_sprites(
                        pipelines,
                        texture_id,
                        range,
                        instance_bindings,
                        &command_encoder,
                    ),
                PrimitiveBatch::Surfaces(range) => {
                    if let Err(error) = self.draw_surfaces(
                        pipelines,
                        &scene.surfaces[range.clone()],
                        range.start,
                        instance_bindings,
                        &command_encoder,
                        surface_textures,
                    ) {
                        command_encoder.endEncoding();
                        return Err(error);
                    }
                }
                PrimitiveBatch::NativeViews(range) => {
                    self.draw_native_views(pipelines, range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
            }
        }

        command_encoder.endEncoding();
        Ok(())
    }

    fn group_texture(
        &mut self,
        index: usize,
        bounds: Bounds<ScaledPixels>,
        format: MTLPixelFormat,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        let width = bounds.size.width.0.ceil() as usize;
        let height = bounds.size.height.0.ceil() as usize;
        if let Some(texture) = self.group_textures.get(index)
            && texture.width() >= width
            && texture.height() >= height
            && texture.pixelFormat() == format
        {
            return Ok(texture.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        unsafe {
            descriptor.setWidth(width.next_multiple_of(GROUP_TEXTURE_STEP));
            descriptor.setHeight(height.next_multiple_of(GROUP_TEXTURE_STEP));
        }
        descriptor.setPixelFormat(format);
        descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        descriptor.setStorageMode(MTLStorageMode::Private);
        let texture = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating opacity group texture")?;
        if index < self.group_textures.len() {
            self.group_textures[index] = texture.clone();
        } else {
            self.group_textures.push(texture.clone());
        }
        Ok(texture)
    }

    fn group_depth_texture_matching(
        &mut self,
        target: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(depth) = self
            .group_depth_textures
            .iter()
            .find(|depth| depth.width() == target.width() && depth.height() == target.height())
        {
            return Ok(depth.clone());
        }
        let main = self.depth_texture.take();
        let result = self.depth_texture_matching(target);
        let created = mem::replace(&mut self.depth_texture, main);
        if let Some(depth) = created {
            if self.group_depth_textures.len() >= GROUP_DEPTH_CACHE {
                self.group_depth_textures.remove(0);
            }
            self.group_depth_textures.push(depth);
        }
        result
    }

    fn draw_group(
        &self,
        pipelines: &GroupPipelines,
        target: &GroupTarget,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        let draws: &[&Retained<ProtocolObject<dyn MTLRenderPipelineState>>] =
            if target.mask.is_some() {
                &[&pipelines.erase, &pipelines.add]
            } else {
                &[&pipelines.single]
            };
        let mask = target.mask.as_ref().unwrap_or(&target.texture);
        for pipeline in draws {
            command_encoder.setRenderPipelineState(pipeline);
            unsafe {
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&target.composite).cast(),
                    mem::size_of::<GroupComposite>(),
                    GroupInputIndex::Group as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&target.texture),
                    GroupInputIndex::Texture as usize,
                );
                command_encoder
                    .setFragmentTexture_atIndex(Some(mask), GroupInputIndex::Mask as usize);
                command_encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                );
            }
        }
    }

    fn mask_pipelines(&mut self, format: MTLPixelFormat) -> Result<Rc<Pipelines>> {
        if let Some(pipelines) = &self.mask_pipelines {
            return Ok(pipelines.clone());
        }
        let pipelines = Rc::new(Pipelines::new_mask(&self.device, &self.library, format)?);
        self.mask_pipelines = Some(pipelines.clone());
        Ok(pipelines)
    }

    fn group_pipelines(
        &mut self,
        format: MTLPixelFormat,
        mask: bool,
    ) -> Result<Rc<GroupPipelines>> {
        let cached = if mask {
            &mut self.mask_group_pipelines
        } else {
            &mut self.group_pipelines
        };
        if let Some(pipelines) = cached {
            return Ok(pipelines.clone());
        }
        let pipelines = Rc::new(GroupPipelines::new(
            &self.device,
            &self.library,
            format,
            mask,
        )?);
        *cached = Some(pipelines.clone());
        Ok(pipelines)
    }

    fn group_mask(
        &mut self,
        index: usize,
        texture: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(Some(mask)) = self.group_masks.get(index)
            && mask.width() == texture.width()
            && mask.height() == texture.height()
            && mask.pixelFormat() == texture.pixelFormat()
        {
            return Ok(mask.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        unsafe {
            descriptor.setWidth(texture.width());
            descriptor.setHeight(texture.height());
        }
        descriptor.setPixelFormat(texture.pixelFormat());
        descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        descriptor.setStorageMode(MTLStorageMode::Private);
        let mask = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating opacity group mask")?;
        if self.group_masks.len() <= index {
            self.group_masks.resize(index + 1, None);
        }
        self.group_masks[index] = Some(mask.clone());
        Ok(mask)
    }

    fn depth_texture_matching(
        &mut self,
        target: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(depth_texture) = &self.depth_texture
            && depth_texture.width() == target.width()
            && depth_texture.height() == target.height()
        {
            return Ok(depth_texture.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        // SAFETY: The size is the size of an existing render target, which the device supports.
        unsafe {
            descriptor.setWidth(target.width());
            descriptor.setHeight(target.height());
        }
        descriptor.setPixelFormat(MTLPixelFormat::Depth32Float);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        // The depth buffer never leaves its render pass, so Apple GPUs can keep
        // it in tile memory without allocating any backing store.
        descriptor.setStorageMode(if self.is_apple_gpu {
            MTLStorageMode::Memoryless
        } else {
            MTLStorageMode::Private
        });
        let depth_texture = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating depth texture")?;
        self.depth_texture = Some(depth_texture.clone());
        Ok(depth_texture)
    }

    fn draw_opaque_quads(
        &self,
        pipelines: &Pipelines,
        quad_count: usize,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quad_count == 0 {
            return;
        }
        let quad_count_value = quad_count as u32;

        command_encoder.setRenderPipelineState(&pipelines.opaque_quads);
        command_encoder.setDepthStencilState(Some(&self.depth_write_state));
        // SAFETY: The scene's quads and the copied count match the shader layouts and slots.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&quad_count_value).cast(),
                mem::size_of_val(&quad_count_value),
                QuadInputIndex::QuadCount as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quad_count,
                0,
            );
        }
    }

    fn draw_native_views(
        &self,
        pipelines: &Pipelines,
        native_views: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if native_views.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&pipelines.native_views);
        // SAFETY: The NativeViewBounds instances match the shader layout and slot.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.native_views.buffer),
                instance_bindings.native_views.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                native_views.len(),
                native_views.start,
            );
        }
    }

    fn draw_path_tiles(
        &self,
        pipelines: &Pipelines,
        tiles: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if tiles.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&pipelines.path_tiles);
        // SAFETY: The scene's tile range and its curves and paints match the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_curves.buffer),
                instance_bindings.path_curves.offset,
                PathTileInputIndex::Curves as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                tiles.len(),
                tiles.start,
            );
        }
    }

    fn draw_shadows(
        &self,
        pipelines: &Pipelines,
        shadows: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if shadows.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&pipelines.shadows);
        // SAFETY: The scene's shadow range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                shadows.len(),
                shadows.start,
            );
        }
    }

    fn draw_quads(
        &self,
        pipelines: &Pipelines,
        quads: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quads.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&pipelines.quads);
        // SAFETY: The scene's quad range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quads.len(),
                quads.start,
            );
        }
    }

    fn draw_underlines(
        &self,
        pipelines: &Pipelines,
        underlines: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if underlines.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&pipelines.underlines);
        // SAFETY: The scene's underline range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                underlines.len(),
                underlines.start,
            );
        }
    }

    fn draw_monochrome_sprites(
        &self,
        pipelines: &Pipelines,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&pipelines.monochrome_sprites);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_polychrome_sprites(
        &self,
        pipelines: &Pipelines,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&pipelines.polychrome_sprites);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_surfaces(
        &mut self,
        pipelines: &Pipelines,
        surfaces: &[PaintSurface],
        first_surface: usize,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }

        command_encoder.setRenderPipelineState(&pipelines.surfaces);
        // SAFETY: The SurfaceBounds instances match the shader layout and slot.
        // Metal retains the buffers, and writer.finish publishes CPU writes before submission.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.surfaces.buffer),
                instance_bindings.surfaces.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
        }

        for (index, surface) in surfaces.iter().enumerate() {
            let image_buffer = &surface.image_buffer;
            let texture_size = size(
                DevicePixels::from(CVPixelBufferGetWidth(image_buffer) as i32),
                DevicePixels::from(CVPixelBufferGetHeight(image_buffer) as i32),
            );

            let pixel_format = CVPixelBufferGetPixelFormatType(image_buffer);
            anyhow::ensure!(
                pixel_format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                "unsupported surface pixel format: {pixel_format:#x}"
            );

            let plane_texture = |plane, format| -> Result<CFRetained<CVMetalTexture>> {
                let width = CVPixelBufferGetWidthOfPlane(image_buffer, plane);
                let height = CVPixelBufferGetHeightOfPlane(image_buffer, plane);
                let mut texture = ptr::null_mut();
                // SAFETY: The buffer has two planes matching these formats and dimensions, and the output pointer is writable.
                let status = unsafe {
                    CVMetalTextureCache::create_texture_from_image(
                        None,
                        &self.core_video_texture_cache,
                        image_buffer,
                        None,
                        format,
                        width,
                        height,
                        plane,
                        ptr::NonNull::from(&mut texture),
                    )
                };
                anyhow::ensure!(
                    status == kCVReturnSuccess,
                    "creating CoreVideo Metal texture for plane {plane}: status {status}"
                );
                let texture =
                    ptr::NonNull::new(texture).context("retrieving CoreVideo Metal texture")?;
                // SAFETY: The successful create call transfers ownership of this non-null texture.
                Ok(unsafe { CFRetained::from_raw(texture) })
            };
            let y_texture = plane_texture(0, MTLPixelFormat::R8Unorm)?;
            let cb_cr_texture = plane_texture(1, MTLPixelFormat::RG8Unorm)?;
            let y_metal_texture =
                CVMetalTextureGetTexture(&y_texture).context("retrieving luma Metal texture")?;
            let cb_cr_metal_texture = CVMetalTextureGetTexture(&cb_cr_texture)
                .context("retrieving chroma Metal texture")?;

            // SAFETY: The size is copied from a live value, and both planes match their shader texture slots.
            // The frame completion handler retains the CoreVideo wrappers until GPU reads finish.
            unsafe {
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&texture_size).cast(),
                    mem::size_of_val(&texture_size),
                    SurfaceInputIndex::TextureSize as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&y_metal_texture),
                    SurfaceInputIndex::YTexture as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&cb_cr_metal_texture),
                    SurfaceInputIndex::CbCrTexture as usize,
                );
            }
            surface_textures.extend([y_texture, cb_cr_texture]);

            // SAFETY: This draws one instance within the uploaded scene's surface range.
            unsafe {
                command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    1,
                    first_surface + index,
                );
            }
        }
        Ok(())
    }
}

fn new_command_encoder_for_texture(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    depth_texture: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
    clear_color: MTLClearColor,
) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
    let render_pass_descriptor = MTLRenderPassDescriptor::new();
    // SAFETY: Index zero is within the render pass's color attachment array.
    let color_attachment = unsafe {
        render_pass_descriptor
            .colorAttachments()
            .objectAtIndexedSubscript(0)
    };
    color_attachment.setTexture(Some(texture));
    color_attachment.setStoreAction(MTLStoreAction::Store);
    color_attachment.setLoadAction(MTLLoadAction::Clear);
    color_attachment.setClearColor(clear_color);

    let depth_attachment = render_pass_descriptor.depthAttachment();
    depth_attachment.setTexture(Some(depth_texture));
    depth_attachment.setLoadAction(MTLLoadAction::Clear);
    depth_attachment.setClearDepth(0.0);
    // The depth buffer is only needed within this pass.
    depth_attachment.setStoreAction(MTLStoreAction::DontCare);

    let command_encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&render_pass_descriptor)
        .context("creating render command encoder")?;
    command_encoder.setViewport(MTLViewport {
        originX: 0.0,
        originY: 0.0,
        width: i32::from(viewport_size.width) as f64,
        height: i32::from(viewport_size.height) as f64,
        znear: 0.0,
        zfar: 1.0,
    });
    Ok(command_encoder)
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn read_texture_bytes(texture: &ProtocolObject<dyn MTLTexture>) -> Result<(u32, u32, Vec<u8>)> {
    let width = texture.width() as u32;
    let height = texture.height() as u32;
    let bytes_per_row = width as usize * drawable_bytes_per_pixel(texture.pixelFormat())?;
    let mut pixels = vec![0u8; height as usize * bytes_per_row];

    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: width as usize,
            height: height as usize,
            depth: 1,
        },
    };
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            ptr::NonNull::from(pixels.as_mut_slice()).cast(),
            bytes_per_row,
            region,
            0,
        );
    }
    Ok((width, height, pixels))
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn read_texture_to_image(texture: &ProtocolObject<dyn MTLTexture>) -> Result<RgbaImage> {
    let (width, height, pixels) = read_texture_bytes(texture)?;
    let pixels = drawable_pixels_to_rgba8(texture.pixelFormat(), &pixels)?;
    RgbaImage::from_raw(width, height, pixels).context("creating RGBA image from pixel data")
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn read_texture_to_float_image(texture: &ProtocolObject<dyn MTLTexture>) -> Result<Rgba32FImage> {
    let (width, height, pixels) = read_texture_bytes(texture)?;
    let pixels = drawable_pixels_to_rgba_f32(texture.pixelFormat(), &pixels)?;
    Rgba32FImage::from_raw(width, height, pixels)
        .context("creating a float RGBA image from pixel data")
}

#[derive(Clone)]
struct Pipelines {
    path_tiles: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    shadows: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    quads: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    opaque_quads: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    underlines: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    monochrome_sprites: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    polychrome_sprites: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    surfaces: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    native_views: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
}

struct GroupPipelines {
    single: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    erase: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    add: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
}

impl GroupPipelines {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        library: &ProtocolObject<dyn MTLLibrary>,
        format: MTLPixelFormat,
        mask: bool,
    ) -> Result<Self> {
        let build = |label: &str, fragment: &str, blend: Blend| {
            build_pipeline_state(
                device,
                library,
                label,
                "group_vertex",
                fragment,
                format,
                blend,
            )
        };
        let erase = build("group_erase", "group_erase_fragment", Blend::Erase)?;
        if mask {
            return Ok(Self {
                single: erase.clone(),
                erase,
                add: build("mask_group_add", "group_mask_add_fragment", Blend::Add)?,
            });
        }
        Ok(Self {
            single: build("groups", "group_fragment", Blend::Premultiplied)?,
            erase,
            add: build("group_add", "group_fragment", Blend::Add)?,
        })
    }
}

impl Pipelines {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        library: &ProtocolObject<dyn MTLLibrary>,
        format: MTLPixelFormat,
    ) -> Result<Self> {
        let build = |label: &str, shader: &str, blend: Blend| {
            build_pipeline_state(
                device,
                library,
                label,
                &format!("{shader}_vertex"),
                &format!("{shader}_fragment"),
                format,
                blend,
            )
        };
        Ok(Self {
            path_tiles: build("path_tiles", "path_tile", Blend::SourceOver)?,
            shadows: build("shadows", "shadow", Blend::SourceOver)?,
            quads: build("quads", "quad", Blend::SourceOver)?,
            opaque_quads: build("opaque_quads", "opaque_quad", Blend::Off)?,
            underlines: build("underlines", "underline", Blend::SourceOver)?,
            monochrome_sprites: build(
                "monochrome_sprites",
                "monochrome_sprite",
                Blend::SourceOver,
            )?,
            polychrome_sprites: build(
                "polychrome_sprites",
                "polychrome_sprite",
                Blend::SourceOver,
            )?,
            surfaces: build("surfaces", "surface", Blend::SourceOver)?,
            native_views: build("native_views", "native_view", Blend::Erase)?,
        })
    }

    fn new_mask(
        device: &ProtocolObject<dyn MTLDevice>,
        library: &ProtocolObject<dyn MTLLibrary>,
        format: MTLPixelFormat,
    ) -> Result<Self> {
        let build = |label: &str, shader: &str, blend: Blend| {
            build_pipeline_state(
                device,
                library,
                label,
                &format!("{shader}_vertex"),
                &format!("{shader}_fragment"),
                format,
                blend,
            )
        };
        Ok(Self {
            path_tiles: build("mask_path_tiles", "path_tile", Blend::Erase)?,
            shadows: build("mask_shadows", "shadow", Blend::Erase)?,
            quads: build("mask_quads", "quad", Blend::Erase)?,
            opaque_quads: build("mask_opaque_quads", "opaque_quad", Blend::Erase)?,
            underlines: build("mask_underlines", "underline", Blend::Erase)?,
            monochrome_sprites: build(
                "mask_monochrome_sprites",
                "monochrome_sprite",
                Blend::Erase,
            )?,
            polychrome_sprites: build(
                "mask_polychrome_sprites",
                "polychrome_sprite",
                Blend::Erase,
            )?,
            surfaces: build("mask_surfaces", "surface", Blend::Erase)?,
            native_views: build("mask_native_views", "native_view", Blend::SourceOver)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blend {
    Off,
    SourceOver,
    Premultiplied,
    Add,
    Erase,
}

impl Blend {
    fn source_factors(self) -> (MTLBlendFactor, MTLBlendFactor) {
        match self {
            Blend::Off | Blend::SourceOver => (MTLBlendFactor::SourceAlpha, MTLBlendFactor::One),
            Blend::Premultiplied | Blend::Add => (MTLBlendFactor::One, MTLBlendFactor::One),
            Blend::Erase => (MTLBlendFactor::Zero, MTLBlendFactor::Zero),
        }
    }
}

fn build_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: MTLPixelFormat,
    blend: Blend,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str(vertex_fn_name))
        .with_context(|| format!("locating vertex function {vertex_fn_name}"))?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str(fragment_fn_name))
        .with_context(|| format!("locating fragment function {fragment_fn_name}"))?;

    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(label)));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(pixel_format);
    color_attachment.setBlendingEnabled(blend != Blend::Off);
    color_attachment.setRgbBlendOperation(MTLBlendOperation::Add);
    color_attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
    let (source_rgb, source_alpha) = blend.source_factors();
    color_attachment.setSourceRGBBlendFactor(source_rgb);
    color_attachment.setSourceAlphaBlendFactor(source_alpha);
    let destination = if blend == Blend::Add {
        MTLBlendFactor::One
    } else {
        MTLBlendFactor::OneMinusSourceAlpha
    };
    color_attachment.setDestinationRGBBlendFactor(destination);
    color_attachment.setDestinationAlphaBlendFactor(destination);
    descriptor.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);

    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {label} render pipeline"))
}

fn build_depth_stencil_state(
    device: &ProtocolObject<dyn MTLDevice>,
    write_depth: bool,
) -> Result<Retained<ProtocolObject<dyn MTLDepthStencilState>>> {
    let descriptor = MTLDepthStencilDescriptor::new();
    descriptor.setDepthCompareFunction(MTLCompareFunction::Greater);
    descriptor.setDepthWriteEnabled(write_depth);
    device
        .newDepthStencilStateWithDescriptor(&descriptor)
        .context("creating depth stencil state")
}

#[derive(Clone)]
struct InstanceBinding {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    offset: usize,
}

struct InstanceBindings {
    quads: InstanceBinding,
    path_tiles: InstanceBinding,
    path_curves: InstanceBinding,
    path_paints: InstanceBinding,
    shadows: InstanceBinding,
    underlines: InstanceBinding,
    monochrome_sprites: InstanceBinding,
    polychrome_sprites: InstanceBinding,
    surfaces: InstanceBinding,
    native_views: InstanceBinding,
}

fn write_instances(scene: &Scene, writer: &mut InstanceBufferWriter) -> Result<InstanceBindings> {
    let mut path_paints = Vec::with_capacity(scene.paths.len());
    let mut path_curves = Vec::new();
    let mut path_tiles = Vec::new();
    for path in &scene.paths {
        path.append_to(&mut path_paints, &mut path_curves, &mut path_tiles);
    }
    Ok(InstanceBindings {
        quads: writer.write(&scene.quads)?,
        path_tiles: writer.write(&path_tiles)?,
        path_curves: writer.write(&path_curves)?,
        path_paints: writer.write(&path_paints)?,
        shadows: writer.write(&scene.shadows)?,
        underlines: writer.write(&scene.underlines)?,
        monochrome_sprites: writer.write(&scene.monochrome_sprites)?,
        polychrome_sprites: writer.write(&scene.polychrome_sprites)?,
        surfaces: writer.write_iter(scene.surfaces.iter().map(|surface| SurfaceBounds {
            bounds: surface.bounds,
            content_mask: surface.content_mask,
        }))?,
        native_views: writer.write_iter(scene.native_views.iter().map(|native_view| {
            NativeViewBounds {
                bounds: if native_view.round_visible_clip {
                    native_view
                        .bounds
                        .intersect(&native_view.content_mask.bounds)
                } else {
                    native_view.bounds
                },
                content_mask: native_view.content_mask,
                opacity: erased_opacity(native_view.opacity),
                hole_corner_radii: native_view.hole_corner_radii,
            }
        }))?,
    })
}

struct InstanceBufferWriter {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    pool: Arc<Mutex<InstanceBufferPool>>,
    unified_memory: bool,
    filled: Vec<(InstanceBuffer, usize)>,
    current: InstanceBuffer,
    offset: usize,
}

impl InstanceBufferWriter {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        pool: &Arc<Mutex<InstanceBufferPool>>,
        unified_memory: bool,
    ) -> Result<Self> {
        let current = pool.lock().acquire(device, unified_memory)?;
        Ok(Self {
            device: device.retain(),
            pool: pool.clone(),
            unified_memory,
            filled: Vec::new(),
            current,
            offset: 0,
        })
    }

    fn allocate<T>(&mut self, count: usize) -> Result<(InstanceBinding, &mut [MaybeUninit<T>])> {
        let size = mem::size_of::<T>() * count;
        let mut offset = self.offset.next_multiple_of(INSTANCE_BUFFER_ALIGNMENT);
        if offset + size > self.current.size {
            self.grow(size)?;
            offset = 0;
        }
        self.offset = offset + size;

        let binding = InstanceBinding {
            buffer: self.current.metal_buffer.clone(),
            offset,
        };
        // SAFETY: The aligned reservation lies within this frame's exclusively owned buffer and does not overlap prior writes.
        let values = unsafe {
            let start = self
                .current
                .metal_buffer
                .contents()
                .as_ptr()
                .cast::<u8>()
                .add(offset);
            slice::from_raw_parts_mut(start.cast::<MaybeUninit<T>>(), count)
        };
        Ok((binding, values))
    }

    fn write<T>(&mut self, values: &[T]) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        // SAFETY: The disjoint source and destination hold the same number of T values, and the destination stays MaybeUninit.
        unsafe {
            ptr::copy_nonoverlapping(
                values.as_ptr(),
                destination.as_mut_ptr().cast::<T>(),
                values.len(),
            );
        }
        Ok(binding)
    }

    fn write_iter<T>(
        &mut self,
        values: impl ExactSizeIterator<Item = T>,
    ) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        for (slot, value) in destination.iter_mut().zip(values) {
            slot.write(value);
        }
        Ok(binding)
    }

    fn grow(&mut self, required: usize) -> Result<()> {
        let mut pool = self.pool.lock();
        let buffer_size = (pool.buffer_size * 2)
            .max(required.next_power_of_two())
            .min(MAX_INSTANCE_BUFFER_SIZE);
        anyhow::ensure!(
            buffer_size >= required,
            "instance buffer needs {required} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE}"
        );
        anyhow::ensure!(
            buffer_size > self.current.size,
            "frame instance data exceeds the {MAX_INSTANCE_BUFFER_SIZE}-byte maximum"
        );
        if buffer_size != pool.buffer_size {
            log::info!("increased instance buffer size to {buffer_size}");
            pool.reset(buffer_size);
        }
        let buffer = pool.acquire(&self.device, self.unified_memory)?;
        drop(pool);

        let filled = mem::replace(&mut self.current, buffer);
        self.filled.push((filled, self.offset));
        self.offset = 0;
        Ok(())
    }

    fn finish(self) -> InstanceBuffer {
        let Self {
            unified_memory,
            filled,
            current,
            offset,
            ..
        } = self;

        if !unified_memory {
            for (buffer, written) in &filled {
                if *written == 0 {
                    continue;
                }
                buffer.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: *written,
                });
            }
            if offset > 0 {
                current.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: offset,
                });
            }
        }

        // Metal retains encoded resources until the command buffer completes.
        // Only the final, largest buffer is worth keeping in the pool.
        drop(filled);
        current
    }
}

/// Vertex buffer slots bound once per render pass and shared by every
/// pipeline. Each primitive's own slots start after these.
#[repr(C)]
enum GlobalInputIndex {
    ViewportSize = 0,
    DepthScale = 1,
    PassOrigin = 6,
}

#[repr(C)]
enum ShadowInputIndex {
    Shadows = 2,
}

#[repr(C)]
enum QuadInputIndex {
    Quads = 2,
    QuadCount = 3,
}

#[repr(C)]
enum UnderlineInputIndex {
    Underlines = 2,
}

#[repr(C)]
enum SpriteInputIndex {
    Sprites = 2,
    AtlasTextureSize = 3,
    AtlasTexture = 4,
}

#[repr(C)]
enum SurfaceInputIndex {
    Surfaces = 2,
    TextureSize = 3,
    YTexture = 4,
    CbCrTexture = 5,
}

#[repr(C)]
enum GroupInputIndex {
    Group = 2,
    Texture = 0,
    Mask = 1,
}

#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct GroupComposite {
    pub bounds: Bounds<ScaledPixels>,
    pub alpha: f32,
    pub has_mask: u32,
}

struct GroupTarget {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    mask: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    composite: GroupComposite,
}

fn group_pixel_bounds(
    bounds: Bounds<ScaledPixels>,
    window: Size<DevicePixels>,
) -> Option<Bounds<ScaledPixels>> {
    let left = bounds.left().0.floor().max(0.);
    let top = bounds.top().0.floor().max(0.);
    let right = bounds.right().0.ceil().min(window.width.0 as f32);
    let bottom = bounds.bottom().0.ceil().min(window.height.0 as f32);
    (right > left && bottom > top && right.is_finite() && bottom.is_finite()).then(|| Bounds {
        origin: point(ScaledPixels(left), ScaledPixels(top)),
        size: size(ScaledPixels(right - left), ScaledPixels(bottom - top)),
    })
}

#[repr(C)]
enum PathTileInputIndex {
    Tiles = 2,
    Curves = 3,
    Paints = 4,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct SurfaceBounds {
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
}

#[allow(missing_docs)]
#[derive(Clone, Debug, PartialEq)]
#[repr(C)]
pub struct NativeViewBounds {
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
    pub opacity: f32,
    pub hole_corner_radii: Corners<ScaledPixels>,
}

fn erased_opacity(opacity: f32) -> f32 {
    if opacity.is_nan() {
        1.
    } else {
        opacity.clamp(0., 1.)
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
pub struct MetalHeadlessRenderer {
    renderer: MetalRenderer,
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl MetalHeadlessRenderer {
    pub fn new() -> Result<Self> {
        let instance_buffer_pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let renderer = MetalRenderer::new_headless(instance_buffer_pool)?;
        Ok(Self { renderer })
    }

    #[allow(missing_docs)]
    pub fn drawable_format(&self) -> MTLPixelFormat {
        self.renderer.drawable_format
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl gpui::PlatformHeadlessRenderer for MetalHeadlessRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<image::RgbaImage> {
        self.renderer.render_scene_to_image(scene, size)
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        self.renderer.render_scene(scene, size)
    }

    fn render_scene_to_float_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<image::Rgba32FImage> {
        self.renderer.render_scene_to_float_image(scene, size)
    }

    fn set_deep_color(&mut self, deep_color: bool) -> anyhow::Result<()> {
        self.renderer
            .set_drawable_format(drawable_pixel_format(deep_color))
            .map(|_| ())
    }

    fn sprite_atlas(&self) -> Arc<dyn gpui::PlatformAtlas> {
        self.renderer.sprite_atlas().clone()
    }
}

