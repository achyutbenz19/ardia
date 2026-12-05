use anyhow::{Context as _, Result, ensure};
use dispatch2::{
    _dispatch_source_type_data_add, DispatchObject, DispatchQueue, DispatchRetained, DispatchSource,
};
use etagere::BucketedAtlasAllocator;
use gpui::{
    AtlasBackend, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind, AtlasTextureList,
    AtlasTile, Bounds, DevicePixels, PlatformAtlas, Point, Size,
};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::{
    MTLDevice, MTLOrigin, MTLPixelFormat, MTLRegion, MTLSize, MTLStorageMode, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage,
};
use parking_lot::Mutex;
use std::{
    borrow::Cow,
    collections::{BTreeSet, VecDeque},
    ffi::c_void,
    ptr::NonNull,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

pub struct MetalAtlas(Mutex<AtlasState<MetalAtlasTextures>>);

pub(crate) type AtlasReclaimable = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct ReadProgress {
    outstanding: BTreeSet<u64>,
    retired: usize,
}

impl ReadProgress {
    fn finished_through(&self, serial: u64) -> bool {
        self.outstanding
            .first()
            .is_none_or(|oldest| *oldest > serial)
    }
}

#[derive(Default)]
pub(crate) struct AtlasGpuReads {
    submitted: AtomicU64,
    progress: Mutex<ReadProgress>,
    on_reclaimable: Mutex<Option<AtlasReclaimable>>,
}

pub(crate) struct AtlasRead {
    reads: Arc<AtlasGpuReads>,
    serial: u64,
}

impl Drop for AtlasRead {
    fn drop(&mut self) {
        self.reads.finish(self.serial);
    }
}

impl AtlasGpuReads {
    pub(crate) fn begin(&self) -> u64 {
        let mut progress = self.progress.lock();
        let serial = self.submitted.fetch_add(1, Ordering::AcqRel) + 1;
        progress.outstanding.insert(serial);
        serial
    }

    pub(crate) fn read(self: &Arc<Self>) -> AtlasRead {
        AtlasRead {
            serial: self.begin(),
            reads: self.clone(),
        }
    }

    pub(crate) fn finish(&self, serial: u64) {
        let wake = {
            let mut progress = self.progress.lock();
            progress.outstanding.remove(&serial);
            progress.retired > 0
        };
        if !wake {
            return;
        }
        let notify = self.on_reclaimable.lock().clone();
        if let Some(notify) = notify {
            notify();
        }
    }

    pub(crate) fn notify_reclaimable_with(&self, notify: AtlasReclaimable) {
        *self.on_reclaimable.lock() = Some(notify);
    }

    pub(crate) fn latest_submitted(&self) -> u64 {
        self.submitted.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn outstanding_reads(&self) -> usize {
        self.progress.lock().outstanding.len()
    }

    fn retire_unless_finished(&self, serial: u64) -> bool {
        let mut progress = self.progress.lock();
        if progress.finished_through(serial) {
            return false;
        }
        progress.retired += 1;
        true
    }
}

impl MetalAtlas {
    pub(crate) fn new(
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        supports_shared_storage: bool,
    ) -> Self {
        MetalAtlas(Mutex::new(AtlasState::new(MetalAtlasTextures {
            device,
            supports_shared_storage,
            monochrome_textures: AtlasTextureList::default(),
            polychrome_textures: AtlasTextureList::default(),
            gpu_reads: Arc::default(),
            retired_tiles: VecDeque::new(),
            #[cfg(test)]
            retired_tiles_examined: 0,
        })))
    }

    pub(crate) fn gpu_reads(&self) -> Arc<AtlasGpuReads> {
        self.0.lock().backend.gpu_reads.clone()
    }

    pub(crate) fn reclaim_finished_tiles(&self) {
        self.0.lock().backend.reclaim_finished_tiles();
    }

    #[cfg(test)]
    fn retired_tile_count(&self) -> usize {
        self.0.lock().backend.retired_tiles.len()
    }

    /// Returns the GPU texture backing `id`, or `None` once every tile in it
    /// has been removed. A scene can still reference such a texture when a
    /// cached view replays a paint from before the image was dropped, so
    /// callers must skip those sprites rather than assume the texture exists.
    pub(crate) fn metal_texture(
        &self,
        id: AtlasTextureId,
    ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        Some(self.0.lock().backend.texture(id)?.metal_texture.clone())
    }
}

pub(crate) struct AtlasReclaimer {
    source: DispatchRetained<DispatchSource>,
    #[cfg(test)]
    atlas: *const MetalAtlas,
}

impl AtlasReclaimer {
    pub(crate) fn new(atlas: &Arc<MetalAtlas>) -> Self {
        Self::on_queue(atlas, DispatchQueue::main())
    }

    fn on_queue(atlas: &Arc<MetalAtlas>, queue: &DispatchQueue) -> Self {
        let context = Weak::into_raw(Arc::downgrade(atlas));
        let source = unsafe {
            let source = DispatchSource::new(
                &raw const _dispatch_source_type_data_add as *mut _,
                0,
                0,
                Some(queue),
            );
            source.set_context(context as *mut c_void);
            source.set_event_handler_f(reclaim_atlas);
            source.set_cancel_handler_f(release_reclaimer_context);
            source.resume();
            source
        };
        let notify_source = source.clone();
        atlas
            .gpu_reads()
            .notify_reclaimable_with(Arc::new(move || notify_source.merge_data(1)));
        Self {
            source,
            #[cfg(test)]
            atlas: context,
        }
    }

    #[cfg(test)]
    fn reclaim_now(&self) {
        reclaim_atlas(self.atlas as *mut c_void);
    }
}

impl Drop for AtlasReclaimer {
    fn drop(&mut self) {
        self.source.cancel();
    }
}

extern "C" fn reclaim_atlas(context: *mut c_void) {
    let atlas =
        std::mem::ManuallyDrop::new(unsafe { Weak::from_raw(context as *const MetalAtlas) });
    if let Some(atlas) = atlas.upgrade() {
        atlas.reclaim_finished_tiles();
    }
}

extern "C" fn release_reclaimer_context(context: *mut c_void) {
    drop(unsafe { Weak::from_raw(context as *const MetalAtlas) });
}

struct MetalAtlasTextures {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    supports_shared_storage: bool,
    monochrome_textures: AtlasTextureList<MetalAtlasTexture>,
    polychrome_textures: AtlasTextureList<MetalAtlasTexture>,
    gpu_reads: Arc<AtlasGpuReads>,
    retired_tiles: VecDeque<(u64, AtlasTile)>,
    #[cfg(test)]
    retired_tiles_examined: usize,
}

impl PlatformAtlas for MetalAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        self.0.lock().get_or_insert_with(key, build)
    }

    fn remove(&self, key: &AtlasKey) {
        self.0.lock().remove(key);
    }

    fn accepts_half_float_images(&self) -> bool {
        true
    }

    fn eviction_generation(&self) -> u64 {
        self.0.lock().eviction_generation()
    }
}

impl MetalAtlasTextures {
    fn insert_upload(
        &mut self,
        kind: AtlasTextureKind,
        half_float: bool,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        let upload = AtlasUpload::new(kind, half_float, size, bytes)?;
        let tile = self.allocate(size, kind, upload.format)?;
        let texture = self
            .texture(tile.texture_id)
            .context("looking up allocated atlas texture")?;
        texture.upload(tile.bounds.origin, &upload)?;
        Ok(tile)
    }
}

impl AtlasBackend for MetalAtlasTextures {
    fn insert(
        &mut self,
        kind: AtlasTextureKind,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        self.insert_upload(kind, false, size, bytes)
    }

    fn insert_for_key(
        &mut self,
        key: &AtlasKey,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        self.insert_upload(key.texture_kind(), key.has_half_float_pixels(), size, bytes)
    }

    fn remove(&mut self, tile: AtlasTile) {
        self.reclaim_finished_tiles();
        let serial = self.gpu_reads.latest_submitted();
        if self.gpu_reads.retire_unless_finished(serial) {
            self.retired_tiles.push_back((serial, tile));
        } else {
            self.release_tile(tile);
        }
    }
}

impl MetalAtlasTextures {
    fn reclaim_finished_tiles(&mut self) {
        if self.retired_tiles.is_empty() {
            return;
        }
        let mut finished = Vec::new();
        {
            let mut progress = self.gpu_reads.progress.lock();
            while let Some((serial, _)) = self.retired_tiles.front() {
                #[cfg(test)]
                {
                    self.retired_tiles_examined += 1;
                }
                if !progress.finished_through(*serial) {
                    break;
                }
                if let Some((_, tile)) = self.retired_tiles.pop_front() {
                    finished.push(tile);
                }
            }
            progress.retired = self.retired_tiles.len();
        }
        for tile in finished {
            self.release_tile(tile);
        }
    }

    fn release_tile(&mut self, tile: AtlasTile) {
        let id = tile.texture_id;

        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };

        let Some(texture_slot) = textures
            .textures
            .iter_mut()
            .find(|texture| texture.as_ref().is_some_and(|v| v.id == id))
        else {
            return;
        };

        if let Some(mut texture) = texture_slot.take() {
            texture.allocator.deallocate(tile.tile_id.into());
            texture.decrement_ref_count();
            if texture.is_unreferenced() {
                textures.free_list.push(id.index as usize);
            } else {
                *texture_slot = Some(texture);
            }
        }
    }
}

impl MetalAtlasTextures {
    fn allocate(
        &mut self,
        size: Size<DevicePixels>,
        texture_kind: AtlasTextureKind,
        format: MTLPixelFormat,
    ) -> Result<AtlasTile> {
        self.reclaim_finished_tiles();
        {
            let textures = match texture_kind {
                AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
                AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
                AtlasTextureKind::Subpixel => unreachable!(),
            };

            if let Some(tile) = textures
                .iter_mut()
                .rev()
                .filter(|texture| texture.format == format)
                .find_map(|texture| texture.allocate(size))
            {
                return Ok(tile);
            }
        }

        let texture = self.push_texture(size, texture_kind, format)?;
        texture.allocate(size).context("allocating atlas tile")
    }

    fn push_texture(
        &mut self,
        min_size: Size<DevicePixels>,
        kind: AtlasTextureKind,
        format: MTLPixelFormat,
    ) -> Result<&mut MetalAtlasTexture> {
        const DEFAULT_ATLAS_SIZE: Size<DevicePixels> = Size {
            width: DevicePixels(512),
            height: DevicePixels(512),
        };
        const MAX_ATLAS_SIZE: Size<DevicePixels> = Size {
            width: DevicePixels(16384),
            height: DevicePixels(16384),
        };
        let size = min_size.min(&MAX_ATLAS_SIZE).max(&DEFAULT_ATLAS_SIZE);
        let texture_descriptor = MTLTextureDescriptor::new();
        unsafe {
            texture_descriptor.setWidth(size.width.0 as usize);
            texture_descriptor.setHeight(size.height.0 as usize);
        }
        texture_descriptor.setPixelFormat(format);
        texture_descriptor.setUsage(MTLTextureUsage::ShaderRead);
        // Shared memory mode can be used only on Apple GPU families
        // https://developer.apple.com/documentation/metal/mtlresourceoptions/storagemodeshared
        texture_descriptor.setStorageMode(if self.supports_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let metal_texture = self
            .device
            .newTextureWithDescriptor(&texture_descriptor)
            .context("allocating atlas texture")?;

        let texture_list = match kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };

        let index = texture_list.free_list.pop().unwrap_or_else(|| {
            let index = texture_list.textures.len();
            texture_list.textures.push(None);
            index
        });

        let atlas_texture = MetalAtlasTexture {
            id: AtlasTextureId {
                index: index as u32,
                kind,
            },
            allocator: etagere::BucketedAtlasAllocator::new(size_to_etagere(size)),
            metal_texture,
            format,
            live_atlas_keys: 0,
        };

        Ok(texture_list.textures[index].insert(atlas_texture))
    }

    fn texture(&self, id: AtlasTextureId) -> Option<&MetalAtlasTexture> {
        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &self.monochrome_textures,
            AtlasTextureKind::Polychrome => &self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };
        textures.textures.get(id.index as usize)?.as_ref()
    }
}

struct MetalAtlasTexture {
    id: AtlasTextureId,
    allocator: BucketedAtlasAllocator,
    metal_texture: Retained<ProtocolObject<dyn MTLTexture>>,
    format: MTLPixelFormat,
    live_atlas_keys: u32,
}

impl MetalAtlasTexture {
    fn allocate(&mut self, size: Size<DevicePixels>) -> Option<AtlasTile> {
        let allocation = self.allocator.allocate(size_to_etagere(size))?;
        let tile = AtlasTile {
            texture_id: self.id,
            tile_id: allocation.id.into(),
            bounds: Bounds {
                origin: point_from_etagere(allocation.rectangle.min),
                size,
            },
            padding: 0,
        };
        self.live_atlas_keys += 1;
        Some(tile)
    }

    fn upload(&self, origin: Point<DevicePixels>, upload: &AtlasUpload<'_>) -> Result<()> {
        ensure!(
            self.id.kind == upload.kind && self.format == upload.format,
            "atlas upload kind does not match texture"
        );
        ensure!(
            origin.x.0 >= 0
                && origin.y.0 >= 0
                && (origin.x.0 as usize)
                    .checked_add(upload.size.width.0 as usize)
                    .is_some_and(|end| end <= self.metal_texture.width())
                && (origin.y.0 as usize)
                    .checked_add(upload.size.height.0 as usize)
                    .is_some_and(|end| end <= self.metal_texture.height()),
            "atlas upload is outside texture bounds"
        );
        let region = MTLRegion {
            origin: MTLOrigin {
                x: origin.x.0 as usize,
                y: origin.y.0 as usize,
                z: 0,
            },
            size: MTLSize {
                width: upload.size.width.0 as usize,
                height: upload.size.height.0 as usize,
                depth: 1,
            },
        };
        // SAFETY: Validated bytes cover every row of the checked region in this CPU-accessible texture.
        // The borrowed bytes remain live for the copy; GPU ordering is a separate caller requirement.
        unsafe {
            self.metal_texture
                .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    region,
                    0,
                    NonNull::from(upload.bytes).cast(),
                    upload.bytes_per_row,
                );
        }
        Ok(())
    }

    fn decrement_ref_count(&mut self) {
        self.live_atlas_keys -= 1;
    }

    fn is_unreferenced(&mut self) -> bool {
        self.live_atlas_keys == 0
    }
}

struct AtlasUpload<'a> {
    kind: AtlasTextureKind,
    format: MTLPixelFormat,
    size: Size<DevicePixels>,
    bytes: &'a [u8],
    bytes_per_row: usize,
}

impl<'a> AtlasUpload<'a> {
    fn new(
        kind: AtlasTextureKind,
        half_float: bool,
        size: Size<DevicePixels>,
        bytes: &'a [u8],
    ) -> Result<Self> {
        ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "atlas dimensions must be positive"
        );
        let (format, bytes_per_pixel) = match (kind, half_float) {
            (AtlasTextureKind::Monochrome, false) => (MTLPixelFormat::A8Unorm, 1),
            (AtlasTextureKind::Polychrome, true) => (MTLPixelFormat::RGBA16Float, 8),
            (AtlasTextureKind::Polychrome, false) => (MTLPixelFormat::BGRA8Unorm, 4),
            (AtlasTextureKind::Monochrome, true) => {
                anyhow::bail!("monochrome atlas tiles have no half-float format")
            }
            (AtlasTextureKind::Subpixel, _) => unreachable!(),
        };
        let bytes_per_row = (size.width.0 as usize)
            .checked_mul(bytes_per_pixel)
            .context("calculating atlas row byte count")?;
        let byte_count = bytes_per_row
            .checked_mul(size.height.0 as usize)
            .context("calculating atlas byte count")?;
        ensure!(
            bytes.len() >= byte_count,
            "atlas upload byte length is {}, expected at least {byte_count}",
            bytes.len()
        );
        Ok(Self {
            kind,
            format,
            size,
            bytes,
            bytes_per_row,
        })
    }
}

fn size_to_etagere(size: Size<DevicePixels>) -> etagere::Size {
    etagere::Size::new(size.width.into(), size.height.into())
}

fn point_from_etagere(value: etagere::Point) -> Point<DevicePixels> {
    Point {
        x: DevicePixels::from(value.x),
        y: DevicePixels::from(value.y),
    }
}

