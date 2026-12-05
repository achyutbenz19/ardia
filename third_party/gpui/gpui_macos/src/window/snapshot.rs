use crate::renderer::{self, Renderer};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::Scene;
use image::{ImageBuffer, Pixel, Rgba32FImage, RgbaImage, imageops};
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_foundation::NSError;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLDevice, MTLOrigin, MTLPixelFormat, MTLResourceOptions, MTLSize, MTLStorageMode, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage,
};
use std::{
    slice, thread,
    time::{Duration, Instant},
};

const GPU_DEADLINE: Duration = Duration::from_secs(2);
const GPU_POLL_INTERVAL: Duration = Duration::from_micros(200);

struct Snapshot {
    width: u32,
    height: u32,
    output_width: u32,
    output_height: u32,
    format: MTLPixelFormat,
    bytes: Vec<u8>,
}

impl Snapshot {
    fn fit<P: Pixel + 'static>(
        &self,
        image: Option<ImageBuffer<P, Vec<P::Subpixel>>>,
    ) -> Result<ImageBuffer<P, Vec<P::Subpixel>>> {
        let image = image.context("creating an image from the snapshot")?;
        if image.dimensions() == (self.output_width, self.output_height) {
            Ok(image)
        } else {
            Ok(imageops::resize(
                &image,
                self.output_width,
                self.output_height,
                imageops::FilterType::Triangle,
            ))
        }
    }

    fn fit_float(&self, image: Option<Rgba32FImage>) -> Result<Rgba32FImage> {
        let image = image.context("creating an image from the snapshot")?;
        if image.dimensions() == (self.output_width, self.output_height) {
            return Ok(image);
        }
        let (low, high) = image
            .as_raw()
            .iter()
            .filter(|value| value.is_finite())
            .fold((0f32, 1f32), |(low, high), &value| {
                (low.min(value), high.max(value))
            });
        if (low, high) == (0., 1.) {
            return self.fit(Some(image));
        }
        let span = high - low;
        let (width, height) = image.dimensions();
        let unit = Rgba32FImage::from_raw(
            width,
            height,
            image
                .into_raw()
                .into_iter()
                .map(|value| (value - low) / span)
                .collect(),
        );
        let fitted = self.fit(unit)?;
        let (width, height) = fitted.dimensions();
        Rgba32FImage::from_raw(
            width,
            height,
            fitted
                .into_raw()
                .into_iter()
                .map(|value| value * span + low)
                .collect(),
        )
        .context("restoring the snapshot's extended range")
    }
}

pub(super) fn render_scene_to_image(
    renderer: &mut Renderer,
    scene: &Scene,
    scale: f32,
) -> Result<RgbaImage> {
    let snapshot = render_snapshot(renderer, scene, scale)?;
    let pixels = renderer::drawable_pixels_to_rgba8(snapshot.format, &snapshot.bytes)?;
    snapshot.fit(RgbaImage::from_raw(snapshot.width, snapshot.height, pixels))
}

pub(super) fn render_scene_to_float_image(
    renderer: &mut Renderer,
    scene: &Scene,
    scale: f32,
) -> Result<Rgba32FImage> {
    let snapshot = render_snapshot(renderer, scene, scale)?;
    let pixels = renderer::drawable_pixels_to_rgba_f32(snapshot.format, &snapshot.bytes)?;
    snapshot.fit_float(Rgba32FImage::from_raw(
        snapshot.width,
        snapshot.height,
        pixels,
    ))
}

fn render_snapshot(renderer: &mut Renderer, scene: &Scene, scale: f32) -> Result<Snapshot> {
    ensure!(
        scale.is_finite() && scale > 0. && scale <= 1.,
        "render_to_image scale must be in (0, 1], got {scale}"
    );
    let layer = renderer
        .layer()
        .context("render_to_image requires a layer-backed renderer")?;
    let device = layer.device().context("the window's layer has no device")?;
    let format = layer.pixelFormat();
    let drawable_size = layer.drawableSize();
    let width = drawable_size.width.ceil() as usize;
    let height = drawable_size.height.ceil() as usize;
    ensure!(
        width > 0 && height > 0,
        "render_to_image needs a window with a drawable, got {width}x{height}"
    );
    let output_width = ((width as f32 * scale).floor() as u32).max(1);
    let output_height = ((height as f32 * scale).floor() as u32).max(1);
    let mip_level = mip_level_for(scale, width.max(height));

    let (readback, rendered) = autoreleasepool(|_| -> Result<_> {
        let target = new_render_target(&device, width, height, mip_level + 1, format)?;
        let rendered = renderer
            .encode_scene_into(scene, &target)
            .context("the renderer failed to render the snapshot")?;
        let readback = encode_read_back(&device, &rendered, &target, mip_level)?;
        rendered.commit();
        Ok((readback, rendered))
    })?;
    wait_for_gpu(|| rendered.status(), || rendered.error())?;

    Ok(Snapshot {
        width: readback.width as u32,
        height: readback.height as u32,
        output_width,
        output_height,
        format,
        bytes: readback.bytes(),
    })
}

fn mip_level_for(scale: f32, longest_side: usize) -> usize {
    let wanted = (1. / scale).log2().floor().max(0.) as usize;
    wanted.min(longest_side.ilog2() as usize)
}

fn new_render_target(
    device: &ProtocolObject<dyn MTLDevice>,
    width: usize,
    height: usize,
    mip_levels: usize,
    format: MTLPixelFormat,
) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
    let descriptor = MTLTextureDescriptor::new();
    unsafe {
        descriptor.setWidth(width);
        descriptor.setHeight(height);
        descriptor.setMipmapLevelCount(mip_levels);
    }
    descriptor.setPixelFormat(format);
    descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .context("allocating the snapshot target")
}

fn wait_for_gpu(
    status: impl Fn() -> MTLCommandBufferStatus,
    error: impl FnOnce() -> Option<Retained<NSError>>,
) -> Result<()> {
    let deadline = Instant::now() + GPU_DEADLINE;
    loop {
        match status() {
            MTLCommandBufferStatus::Completed => return Ok(()),
            MTLCommandBufferStatus::Error => {
                bail!("the GPU failed to render the snapshot: {:?}", error())
            }
            _ if Instant::now() >= deadline => {
                bail!("timed out waiting for the GPU to finish the snapshot")
            }
            _ => thread::sleep(GPU_POLL_INTERVAL),
        }
    }
}

struct Readback {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    width: usize,
    height: usize,
    byte_count: usize,
}

impl Readback {
    fn bytes(&self) -> Vec<u8> {
        unsafe {
            slice::from_raw_parts(
                self.buffer.contents().as_ptr().cast::<u8>(),
                self.byte_count,
            )
        }
        .to_vec()
    }
}

fn encode_read_back(
    device: &ProtocolObject<dyn MTLDevice>,
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    target: &ProtocolObject<dyn MTLTexture>,
    mip_level: usize,
) -> Result<Readback> {
    let width = (target.width() >> mip_level).max(1);
    let height = (target.height() >> mip_level).max(1);
    let bytes_per_row = width * renderer::drawable_bytes_per_pixel(target.pixelFormat())?;
    let byte_count = bytes_per_row * height;
    let buffer = device
        .newBufferWithLength_options(byte_count, MTLResourceOptions::StorageModeShared)
        .context("allocating the snapshot readback buffer")?;
    let blit = command_buffer
        .blitCommandEncoder()
        .context("creating the snapshot blit encoder")?;
    if mip_level > 0 {
        blit.generateMipmapsForTexture(target);
    }
    unsafe {
        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
            target,
            0,
            mip_level,
            MTLOrigin { x: 0, y: 0, z: 0 },
            MTLSize {
                width,
                height,
                depth: 1,
            },
            &buffer,
            0,
            bytes_per_row,
            byte_count,
        );
    }
    blit.endEncoding();
    Ok(Readback {
        buffer,
        width,
        height,
        byte_count,
    })
}

