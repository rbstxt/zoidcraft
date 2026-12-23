use std::collections::HashMap;
use std::sync::Arc;

use thiserror::Error;
#[cfg(not(target_arch = "wasm32"))]
use tracing::{debug, warn};

use crate::commands::CommandBatch;

/// Default pooled GPU render-target memory budget (256 MiB per Spec 04 §5.1).
pub const DEFAULT_TARGET_POOL_MAX_BYTES: usize = 256 * 1024 * 1024;

/// Errors produced by the GPU rendering engine.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("failed to acquire a compatible wgpu adapter: {0}")]
    NoAdapter(String),
    #[error("failed to request wgpu device: {0}")]
    RequestDevice(String),
    #[error("failed to map GPU readback buffer: {0}")]
    BufferMap(String),
    #[error("GPU device poll failed: {0}")]
    DevicePoll(String),
    #[error("invalid render target dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("invalid pixel buffer length: expected {expected} bytes, got {actual}")]
    InvalidBufferSize { expected: usize, actual: usize },
    #[error("unsupported texture format for operation: {0:?}")]
    UnsupportedFormat(wgpu::TextureFormat),
    #[error("failed to encode PNG image: {0}")]
    ImageEncode(String),
    #[error("shader error: {0}")]
    Shader(String),
    #[error("effect error: {0}")]
    Effect(String),
    #[error("a video did not deliver its next frame in time")]
    MediaStalled,
}

/// Maximum number of asynchronous WebGPU validation errors retained for host diagnostics.
#[cfg(target_arch = "wasm32")]
const MAX_ASYNC_VALIDATION_ERRORS: usize = 64;

#[cfg(target_arch = "wasm32")]
thread_local! {
    static ASYNC_VALIDATION_ERRORS: std::cell::RefCell<std::collections::VecDeque<String>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

#[cfg(target_arch = "wasm32")]
fn record_async_validation_error(message: String) {
    ASYNC_VALIDATION_ERRORS.with_borrow_mut(|errors| {
        while errors.len() >= MAX_ASYNC_VALIDATION_ERRORS {
            errors.pop_front();
        }
        errors.push_back(message);
    });
}

/// Drains asynchronous GPU validation errors captured from deferred WebGPU error scopes
/// on `wasm32` (always empty on native targets where scopes resolve synchronously).
#[must_use]
pub fn take_async_validation_errors() -> Vec<String> {
    #[cfg(target_arch = "wasm32")]
    {
        ASYNC_VALIDATION_ERRORS.with_borrow_mut(|errors| errors.drain(..).collect())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Vec::new()
    }
}

/// Awaits a `wgpu::ErrorScopeGuard` on both native and browser WebGPU backends.
pub async fn pop_validation_error_async(scope: wgpu::ErrorScopeGuard) -> Option<wgpu::Error> {
    let error = scope.pop().await;
    #[cfg(target_arch = "wasm32")]
    if let Some(ref err) = error {
        let msg = err.to_string();
        tracing::error!("GPU validation failed: {msg}");
        web_sys::console::error_1(&format!("[zc-render] GPU validation failed: {msg}").into());
        record_async_validation_error(msg);
    }
    error
}

/// Returns validation errors when the backend can deliver them synchronously.
///
/// On `wasm32` WebGL2, scopes resolve immediately and are returned synchronously.
/// On browser WebGPU where `popErrorScope()` returns a JS `Promise`, the future is
/// awaited on the browser microtask queue and any validation failure is both logged
/// to `tracing` + `console.error` and retained for [`take_async_validation_errors`].
pub(crate) fn pop_validation_error(scope: wgpu::ErrorScopeGuard) -> Option<wgpu::Error> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        pollster::block_on(scope.pop())
    }
    #[cfg(target_arch = "wasm32")]
    {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let mut validation = Box::pin(scope.pop());
        match validation
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(error) => {
                if let Some(ref err) = error {
                    let msg = err.to_string();
                    tracing::error!("GPU shader validation failed: {msg}");
                    web_sys::console::error_1(
                        &format!("[zc-render] GPU shader validation failed: {msg}").into(),
                    );
                }
                error
            }
            Poll::Pending => {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Some(error) = validation.await {
                        let msg = error.to_string();
                        tracing::error!("Async WebGPU shader validation failed: {msg}");
                        web_sys::console::error_1(
                            &format!("[zc-render] Async WebGPU shader validation failed: {msg}")
                                .into(),
                        );
                        record_async_validation_error(msg);
                    }
                });
                None
            }
        }
    }
}

/// Shared handle to a `wgpu` device and command queue.
///
/// Supports both standalone headless execution (CLI / tests / offline export)
/// and zero-copy sharing with a GUI host (such as `egui-wgpu`).
#[derive(Clone, Debug)]
pub struct GpuContext {
    pub device: Arc<wgpu::Device>,
    pub queue: Arc<wgpu::Queue>,
    pub(crate) batch: Arc<CommandBatch>,
}

impl GpuContext {
    /// Creates a headless GPU context, falling back to a software adapter when
    /// no hardware GPU is available (e.g. headless CI runners).
    pub fn new_headless() -> Result<Self, RenderError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            pollster::block_on(Self::new_headless_async())
        }
        #[cfg(target_arch = "wasm32")]
        {
            Err(RenderError::NoAdapter("use from_shared on wasm32".into()))
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn new_headless_async() -> Result<Self, RenderError> {
        let instance = wgpu::Instance::default();

        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
        {
            Ok(adapter) => adapter,
            Err(hw_err) => {
                warn!(
                    error = %hw_err,
                    "no hardware wgpu adapter found; retrying with fallback software adapter"
                );
                instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::LowPower,
                        force_fallback_adapter: true,
                        ..Default::default()
                    })
                    .await
                    .map_err(|fb_err| {
                        RenderError::NoAdapter(format!("hardware: {hw_err}; fallback: {fb_err}"))
                    })?
            }
        };

        let info = adapter.get_info();
        debug!(
            name = %info.name,
            backend = ?info.backend,
            device_type = ?info.device_type,
            "acquired headless wgpu adapter"
        );

        // The default limits stop large exports (8K RGBA) well below what desktop GPUs allow.
        let adapter_limits = adapter.limits();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("zc-render headless device"),
                required_features: adapter.features()
                    & (wgpu::Features::TIMESTAMP_QUERY
                        | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
                required_limits: wgpu::Limits {
                    max_buffer_size: adapter_limits.max_buffer_size,
                    max_storage_buffer_binding_size: adapter_limits.max_storage_buffer_binding_size,
                    ..Default::default()
                },
                ..Default::default()
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        Ok(Self::from_shared(Arc::new(device), Arc::new(queue)))
    }

    /// Wraps an externally managed `wgpu::Device` and `wgpu::Queue` for
    /// zero-copy rendering inside a desktop UI host.
    pub fn from_shared(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>) -> Self {
        Self {
            device,
            queue,
            batch: Arc::default(),
        }
    }

    /// Returns a reference to the underlying `wgpu::Device`.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Returns a reference to the underlying `wgpu::Queue`.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Returns once the GPU has finished everything submitted so far.
    ///
    /// Unlike a blocking `Device::poll`, which keeps every other thread from submitting until it
    /// returns, this leaves a device shared with a UI usable in the meantime.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_until_done(&self) -> Result<(), RenderError> {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let done = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&done);
        self.queue
            .on_submitted_work_done(move || signal.store(true, Ordering::Release));
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.device
                .poll(wgpu::PollType::Poll)
                .map_err(|e| RenderError::DevicePoll(e.to_string()))?;
            if done.load(Ordering::Acquire) {
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(RenderError::DevicePoll("the GPU stopped responding".into()));
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }

    /// Validates 2D texture dimensions against `width > 0`, `height > 0`, the device's
    /// `max_texture_dimension_2d`, and overflow-safe row/total byte counts.
    pub fn validate_dimensions(
        &self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<usize, RenderError> {
        let max_dim = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        let bpp = bytes_per_pixel(format);
        let bpp_u32 =
            u32::try_from(bpp).map_err(|_| RenderError::InvalidDimensions { width, height })?;
        width
            .checked_mul(bpp_u32)
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(bpp))
            .ok_or(RenderError::InvalidDimensions { width, height })
    }

    /// Validates RGBA8 texture dimensions AND the row-padded staging buffer size against
    /// both `max_texture_dimension_2d` and `max_buffer_size` before rendering or allocating.
    ///
    /// Returns `(padded_bytes_per_row, staging_buffer_size, tightly_packed_byte_len)`.
    pub fn validate_rgba8_readback_dimensions(
        &self,
        width: u32,
        height: u32,
    ) -> Result<(u32, u64, usize), RenderError> {
        let packed_bytes =
            self.validate_dimensions(width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let unpadded_bytes_per_row = width
            .checked_mul(4)
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row
            .div_ceil(align)
            .checked_mul(align)
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        let staging_size = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(RenderError::InvalidDimensions { width, height })?;
        if staging_size > self.device.limits().max_buffer_size {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        Ok((padded_bytes_per_row, staging_size, packed_bytes))
    }

    /// Allocates an `Rgba8Unorm` texture and uploads tightly packed RGBA8 pixels.
    pub fn create_rgba8_texture(
        &self,
        label: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<RenderTarget, RenderError> {
        let expected = self.validate_dimensions(width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        if rgba.len() != expected {
            return Err(RenderError::InvalidBufferSize {
                expected,
                actual: rgba.len(),
            });
        }

        let target = RenderTarget::new(
            self,
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            Some(label),
        )?;

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        Ok(target)
    }

    /// Allocates an `Rgba16Float` texture and uploads tightly packed IEEE-754 half-float
    /// RGBA16F texels (`width * height * 4` `u16` values, 8 bytes per texel).
    pub fn create_rgba16f_texture(
        &self,
        label: &str,
        width: u32,
        height: u32,
        rgba_f16_bits: &[u16],
    ) -> Result<RenderTarget, RenderError> {
        let expected_bytes =
            self.validate_dimensions(width, height, wgpu::TextureFormat::Rgba16Float)?;
        let bytes: &[u8] = bytemuck::cast_slice(rgba_f16_bits);
        if bytes.len() != expected_bytes {
            return Err(RenderError::InvalidBufferSize {
                expected: expected_bytes,
                actual: bytes.len(),
            });
        }

        let target = RenderTarget::new(
            self,
            width,
            height,
            wgpu::TextureFormat::Rgba16Float,
            Some(label),
        )?;

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 8),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        Ok(target)
    }
}

/// Converts a 32-bit IEEE-754 float to IEEE-754 binary16 (half-float) bit representation.
#[must_use]
pub fn f32_to_f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;

    if exp == 0xFF {
        // Inf or NaN
        return if frac == 0 {
            sign | 0x7C00
        } else {
            sign | 0x7E00 | ((frac >> 13) as u16)
        };
    }

    let unbiased = exp - 127 + 15;
    if unbiased >= 31 {
        return sign | 0x7C00;
    }
    if unbiased <= 0 {
        if unbiased < -10 {
            return sign;
        }
        let mantissa = (frac | 0x0080_0000) >> (1 - unbiased);
        let rounded = (mantissa + 0x1000) >> 13;
        return sign | (rounded as u16);
    }

    let rounded = frac + 0x1000;
    if rounded >= 0x0080_0000 {
        return sign | (((unbiased + 1) as u16) << 10);
    }
    sign | ((unbiased as u16) << 10) | ((rounded >> 13) as u16)
}

/// Owned 2D GPU texture and default view used as a render target or depth buffer.
#[derive(Debug)]
pub struct RenderTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

impl RenderTarget {
    /// Allocates a new 2D render target with appropriate usage flags for `format`.
    pub fn new(
        ctx: &GpuContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        label: Option<&str>,
    ) -> Result<Self, RenderError> {
        ctx.validate_dimensions(width, height, format)?;

        let is_depth = matches!(
            format,
            wgpu::TextureFormat::Depth32Float
                | wgpu::TextureFormat::Depth24Plus
                | wgpu::TextureFormat::Depth24PlusStencil8
                | wgpu::TextureFormat::Depth16Unorm
        );

        let usage = if is_depth {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
        };

        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Self {
            texture,
            view,
            width,
            height,
            format,
        })
    }

    /// Estimated VRAM footprint of this render target in bytes.
    pub fn byte_size(&self) -> usize {
        let bpp = bytes_per_pixel(self.format);
        (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(bpp)
    }
}

/// Returns the texel byte size for common render target formats.
pub fn bytes_per_pixel(format: wgpu::TextureFormat) -> usize {
    match format {
        wgpu::TextureFormat::R8Unorm | wgpu::TextureFormat::R8Snorm => 1,
        wgpu::TextureFormat::R16Float
        | wgpu::TextureFormat::Rg8Unorm
        | wgpu::TextureFormat::Depth16Unorm => 2,
        wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rg32Float => 8,
        wgpu::TextureFormat::Rgba32Float => 16,
        _ => 4,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TargetKey {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
}

#[derive(Debug)]
struct PooledEntry {
    target: RenderTarget,
    last_used_epoch: u64,
    bytes: usize,
}

/// Reusable pool of GPU render targets keyed by `(width, height, format)` with
/// frame-epoch trimming and a hard VRAM byte cap to prevent unbounded leaks
/// across viewport resizes or long playback sessions.
#[derive(Debug)]
pub struct TargetPool {
    buckets: HashMap<TargetKey, Vec<PooledEntry>>,
    pooled_bytes: usize,
    pooled_count: usize,
    max_bytes: usize,
    epoch: u64,
}

impl Default for TargetPool {
    fn default() -> Self {
        Self::new(DEFAULT_TARGET_POOL_MAX_BYTES)
    }
}

impl TargetPool {
    /// Creates an empty pool with the given hard idle VRAM byte budget.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            buckets: HashMap::new(),
            pooled_bytes: 0,
            pooled_count: 0,
            max_bytes,
            epoch: 0,
        }
    }

    /// Advances the internal frame epoch counter.
    pub fn begin_frame(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
    }

    /// Acquires a render target matching `(width, height, format)`, reusing an
    /// idle pooled target if available or allocating a fresh one otherwise.
    pub fn acquire(
        &mut self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<RenderTarget, RenderError> {
        let key = TargetKey {
            width,
            height,
            format,
        };
        if let Some(entries) = self.buckets.get_mut(&key)
            && let Some(entry) = entries.pop()
        {
            self.pooled_bytes = self.pooled_bytes.saturating_sub(entry.bytes);
            self.pooled_count = self.pooled_count.saturating_sub(1);
            return Ok(entry.target);
        }

        RenderTarget::new(ctx, width, height, format, Some("zc-render pooled target"))
    }

    /// Returns a render target to the pool for reuse, evicting oldest idle
    /// targets as needed so `pooled_bytes()` never exceeds `max_bytes()`.
    pub fn release(&mut self, target: RenderTarget) {
        let bytes = target.byte_size();
        if self.max_bytes == 0 || bytes > self.max_bytes {
            // Drop immediately instead of exceeding budget.
            return;
        }

        let key = TargetKey {
            width: target.width,
            height: target.height,
            format: target.format,
        };
        let entry = PooledEntry {
            target,
            last_used_epoch: self.epoch,
            bytes,
        };

        self.buckets.entry(key).or_default().push(entry);
        self.pooled_bytes = self.pooled_bytes.saturating_add(bytes);
        self.pooled_count = self.pooled_count.saturating_add(1);

        self.evict_to_budget();
    }

    /// Releases all pooled targets that were not used during the current frame
    /// epoch (`last_used_epoch < self.epoch`).
    pub fn trim_unused(&mut self) {
        self.trim_stale(0);
    }

    /// Releases all pooled targets older than `max_age_frames` epochs.
    pub fn trim_stale(&mut self, max_age_frames: u64) {
        let cutoff = self.epoch.saturating_sub(max_age_frames);
        let mut removed_bytes = 0usize;
        let mut removed_count = 0usize;

        self.buckets.retain(|_, entries| {
            entries.retain(|entry| {
                if entry.last_used_epoch < cutoff {
                    removed_bytes = removed_bytes.saturating_add(entry.bytes);
                    removed_count = removed_count.saturating_add(1);
                    false
                } else {
                    true
                }
            });
            !entries.is_empty()
        });

        self.pooled_bytes = self.pooled_bytes.saturating_sub(removed_bytes);
        self.pooled_count = self.pooled_count.saturating_sub(removed_count);
    }

    /// Drops every idle render target held in the pool immediately.
    pub fn clear(&mut self) {
        self.buckets.clear();
        self.pooled_bytes = 0;
        self.pooled_count = 0;
    }

    /// Updates the VRAM byte budget and immediately evicts excess idle targets.
    pub fn set_max_bytes(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
        self.evict_to_budget();
    }

    /// Current idle VRAM footprint tracked by this pool in bytes.
    pub fn pooled_bytes(&self) -> usize {
        self.pooled_bytes
    }

    /// Number of idle render targets currently stored in this pool.
    pub fn pooled_count(&self) -> usize {
        self.pooled_count
    }

    /// Maximum idle VRAM byte budget configured for this pool.
    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    fn evict_to_budget(&mut self) {
        while self.pooled_bytes > self.max_bytes {
            let mut oldest: Option<(TargetKey, usize, u64)> = None;
            for (&key, entries) in &self.buckets {
                for (idx, entry) in entries.iter().enumerate() {
                    let is_older = match oldest {
                        None => true,
                        Some((_, _, best_epoch)) => entry.last_used_epoch < best_epoch,
                    };
                    if is_older {
                        oldest = Some((key, idx, entry.last_used_epoch));
                    }
                }
            }

            let Some((key, idx, _)) = oldest else {
                break;
            };

            if let Some(entries) = self.buckets.get_mut(&key) {
                let removed = entries.swap_remove(idx);
                self.pooled_bytes = self.pooled_bytes.saturating_sub(removed.bytes);
                self.pooled_count = self.pooled_count.saturating_sub(1);
                if entries.is_empty() {
                    self.buckets.remove(&key);
                }
            }
        }
    }
}

/// Reads back an 8-bit 4-channel render target into tightly packed RGBA8 bytes
/// in top-down row order, stripping `wgpu`'s 256-byte row alignment padding
/// and unmapping the staging buffer before dropping it.
pub fn readback_rgba8(
    ctx: &GpuContext,
    target: &RenderTarget,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let mut staging = None;
    readback_rgba8_with_staging(ctx, target, &mut staging, out)
}

/// Reads back an 8-bit 4-channel render target into tightly packed RGBA8 bytes,
/// reusing a caller-owned `MAP_READ` staging buffer across frames when its capacity
/// is sufficient.
#[cfg(not(target_arch = "wasm32"))]
pub fn readback_rgba8_with_staging(
    ctx: &GpuContext,
    target: &RenderTarget,
    staging_slot: &mut Option<(wgpu::Buffer, u64)>,
    out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    let layout = Rgba8Readback::new(ctx, target)?;
    let needs_alloc = staging_slot
        .as_ref()
        .is_none_or(|(_, cap)| *cap < layout.size);
    if needs_alloc {
        *staging_slot = Some((layout.create_staging(ctx), layout.size));
    }
    let staging = &staging_slot.as_ref().expect("staging buffer allocated").0;
    layout.submit_copy(ctx, target, staging);
    ctx.wait_until_done()?;

    let (tx, rx) = std::sync::mpsc::channel();
    staging
        .slice(0..layout.size)
        .map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });

    if let Err(e) = ctx.device.poll(wgpu::PollType::wait_indefinitely()) {
        *staging_slot = None;
        return Err(RenderError::DevicePoll(e.to_string()));
    }

    let mapped = rx
        .recv()
        .map_err(|e| RenderError::BufferMap(e.to_string()))
        .and_then(|res| res.map_err(|e| RenderError::BufferMap(e.to_string())));
    if let Err(err) = mapped {
        *staging_slot = None;
        return Err(err);
    }

    layout.copy_mapped(staging, out)
}

/// Synchronous GPU readback is unavailable in the browser. Use [`readback_rgba8_async`].
#[cfg(target_arch = "wasm32")]
pub fn readback_rgba8_with_staging(
    _ctx: &GpuContext,
    _target: &RenderTarget,
    _staging_slot: &mut Option<(wgpu::Buffer, u64)>,
    _out: &mut Vec<u8>,
) -> Result<(), RenderError> {
    Err(RenderError::BufferMap(
        "use readback_rgba8_async on wasm32".into(),
    ))
}

/// Reads a render target as tightly packed RGBA8 bytes in top-down row order.
/// Browser implementations yield while the device maps the staging buffer.
pub async fn readback_rgba8_async(
    ctx: &GpuContext,
    target: &RenderTarget,
) -> Result<Vec<u8>, RenderError> {
    use std::future::poll_fn;
    use std::sync::Mutex;
    use std::task::{Poll, Waker};

    #[derive(Default)]
    struct Mapping {
        result: Option<Result<(), wgpu::BufferAsyncError>>,
        waker: Option<Waker>,
    }

    let layout = Rgba8Readback::new(ctx, target)?;
    let staging = layout.create_staging(ctx);
    layout.submit_copy(ctx, target, &staging);
    let mapping = Arc::new(Mutex::new(Mapping::default()));
    let callback_mapping = Arc::clone(&mapping);
    staging
        .slice(0..layout.size)
        .map_async(wgpu::MapMode::Read, move |result| {
            let waker = {
                let mut state = callback_mapping.lock().expect("readback mapping lock");
                state.result = Some(result);
                state.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });

    #[cfg(not(target_arch = "wasm32"))]
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| RenderError::DevicePoll(e.to_string()))?;

    // wgpu's WebGL2 backend needs explicit device polling. Yield a browser task
    // between polls so the GPU can advance. Browser WebGPU delivers the callback itself.
    #[cfg(target_arch = "wasm32")]
    if ctx.device.adapter_info().backend == wgpu::Backend::Gl {
        let pending = || {
            mapping
                .lock()
                .expect("readback mapping lock")
                .result
                .is_none()
        };
        while pending() {
            ctx.device
                .poll(wgpu::PollType::Poll)
                .map_err(|e| RenderError::DevicePoll(e.to_string()))?;
            if pending() {
                yield_to_browser().await?;
            }
        }
    }

    poll_fn(|cx| {
        let mut state = mapping.lock().expect("readback mapping lock");
        if let Some(result) = state.result.take() {
            Poll::Ready(result.map_err(|e| RenderError::BufferMap(e.to_string())))
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await?;

    let mut pixels = Vec::new();
    layout.copy_mapped(&staging, &mut pixels)?;
    Ok(pixels)
}

#[cfg(target_arch = "wasm32")]
async fn yield_to_browser() -> Result<(), RenderError> {
    use wasm_bindgen::JsCast;

    let global = js_sys::global();
    let timer = js_sys::Promise::new(&mut |resolve, reject| {
        let result = if let Some(window) = global.dyn_ref::<web_sys::Window>() {
            window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
        } else if let Some(worker) = global.dyn_ref::<web_sys::WorkerGlobalScope>() {
            worker.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
        } else {
            Err("no browser timer available".into())
        };
        if let Err(err) = result {
            let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &err);
        }
    });
    wasm_bindgen_futures::JsFuture::from(timer)
        .await
        .map(|_| ())
        .map_err(|e| RenderError::DevicePoll(format!("could not schedule GPU poll: {e:?}")))
}

struct Rgba8Readback {
    stride: u32,
    size: u64,
    row_len: usize,
    packed_len: usize,
    swap_rb: bool,
}

impl Rgba8Readback {
    fn new(ctx: &GpuContext, target: &RenderTarget) -> Result<Self, RenderError> {
        let (stride, size, packed_len) =
            ctx.validate_rgba8_readback_dimensions(target.width, target.height)?;
        let swap_rb = match target.format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            other => return Err(RenderError::UnsupportedFormat(other)),
        };
        Ok(Self {
            stride,
            size,
            row_len: target.width as usize * 4,
            packed_len,
            swap_rb,
        })
    }

    fn create_staging(&self, ctx: &GpuContext) -> wgpu::Buffer {
        ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-render rgba8 readback staging"),
            size: self.size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    }

    fn submit_copy(&self, ctx: &GpuContext, target: &RenderTarget, staging: &wgpu::Buffer) {
        let mut encoder = ctx.encoder();
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );
        drop(encoder);
        ctx.submit_batch();
    }

    fn copy_mapped(&self, staging: &wgpu::Buffer, out: &mut Vec<u8>) -> Result<(), RenderError> {
        out.clear();
        out.reserve(self.packed_len);
        let padded_stride = self.stride as usize;
        let result = staging
            .slice(0..self.size)
            .get_mapped_range()
            .map(|mapped| {
                if !self.swap_rb && padded_stride == self.row_len {
                    out.extend_from_slice(&mapped[..self.packed_len]);
                    return;
                }
                for row in mapped.chunks_exact(padded_stride) {
                    let src_row = &row[..self.row_len];
                    if self.swap_rb {
                        for px in src_row.as_chunks::<4>().0 {
                            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                        }
                    } else {
                        out.extend_from_slice(src_row);
                    }
                }
            });
        staging.unmap();
        result.map_err(|e| RenderError::BufferMap(e.to_string()))
    }
}
