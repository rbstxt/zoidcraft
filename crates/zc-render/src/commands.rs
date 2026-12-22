//! Frame-level command batching: passes recorded between [`GpuContext::begin_batch`] and
//! [`GpuContext::end_batch`] share command encoders, queue submissions, and one uniform buffer.

use std::num::NonZeroU64;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::context::GpuContext;

/// Encoders returned to a batch before it is submitted. The GPU starts on a long frame early,
/// and motion blur or echo sub-frames never pile up transient resources.
const ENCODERS_PER_SUBMIT: u32 = 24;

const UNIFORM_CHUNK_BYTES: usize = 64 * 1024;

/// Offset alignment every WebGPU device accepts.
pub(crate) const UNIFORM_ALIGN: usize = 256;

#[derive(Debug, Default)]
pub(crate) struct CommandBatch(Mutex<BatchState>);

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type PostSubmitCallback = Box<dyn FnOnce() + Send + 'static>;
#[cfg(target_arch = "wasm32")]
pub(crate) type PostSubmitCallback = Box<dyn FnOnce() + 'static>;

#[derive(Default)]
struct BatchState {
    open: bool,
    encoder: Option<wgpu::CommandEncoder>,
    encoders_recorded: u32,
    /// Uniform bytes gathered since the last submission, written once right before the next one.
    uniform_chunks: Vec<UniformChunk>,
    /// Work that must run only after the encoder containing already-recorded copies is submitted.
    post_submit: Vec<PostSubmitCallback>,
}

impl std::fmt::Debug for BatchState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchState")
            .field("open", &self.open)
            .field("encoder", &self.encoder)
            .field("encoders_recorded", &self.encoders_recorded)
            .field("uniform_chunks", &self.uniform_chunks)
            .field("post_submit_len", &self.post_submit.len())
            .finish()
    }
}

#[derive(Debug)]
struct UniformChunk {
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
}

/// A command encoder that rejoins its batch, or is submitted when no batch is open, on drop.
#[derive(Debug)]
pub(crate) struct FrameEncoder {
    ctx: GpuContext,
    encoder: Option<wgpu::CommandEncoder>,
    /// Submits on drop even while a batch is open.
    isolated: bool,
}

impl Deref for FrameEncoder {
    type Target = wgpu::CommandEncoder;

    fn deref(&self) -> &Self::Target {
        self.encoder
            .as_ref()
            .expect("encoder is present until drop")
    }
}

impl DerefMut for FrameEncoder {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.encoder
            .as_mut()
            .expect("encoder is present until drop")
    }
}

impl Drop for FrameEncoder {
    fn drop(&mut self) {
        let Some(encoder) = self.encoder.take() else {
            return;
        };
        let mut batch = self.ctx.batch_state();
        if !batch.open {
            self.ctx.queue.submit([encoder.finish()]);
            for callback in batch.post_submit.drain(..) {
                callback();
            }
            return;
        }
        batch.encoder = Some(encoder);
        batch.encoders_recorded += 1;
        if self.isolated || batch.encoders_recorded >= ENCODERS_PER_SUBMIT {
            batch.submit(&self.ctx.queue);
        }
    }
}

/// A bindable range of uniform data.
#[derive(Debug, Clone)]
pub(crate) struct UniformSlice {
    buffer: wgpu::Buffer,
    offset: u64,
    size: u64,
}

impl UniformSlice {
    /// Uploads `bytes` into a buffer of their own.
    pub(crate) fn dedicated(device: &wgpu::Device, bytes: &[u8]) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-render uniform"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        buffer
            .slice(..)
            .get_mapped_range_mut()
            .expect("mapped_at_creation buffer range must be valid")
            .copy_from_slice(bytes);
        buffer.unmap();
        Self {
            buffer,
            offset: 0,
            size: bytes.len() as u64,
        }
    }

    pub(crate) fn binding(&self) -> wgpu::BindingResource<'_> {
        self.binding_of_size(self.size)
    }

    /// Binds only the first `size` bytes at this slice's offset.
    pub(crate) fn binding_of_size(&self, size: u64) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: self.offset,
            size: NonZeroU64::new(size),
        })
    }

    /// Binds `size` bytes from the start of the backing buffer for use with a dynamic offset.
    pub(crate) fn dynamic_binding(&self, size: u64) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: 0,
            size: NonZeroU64::new(size),
        })
    }

    /// This slice's dynamic offset in bytes.
    pub(crate) fn dynamic_offset(&self) -> u32 {
        self.offset as u32
    }

    /// Identity of the backing buffer, for sharing one dynamic-offset bind group.
    pub(crate) fn buffer_handle(&self) -> wgpu::Buffer {
        self.buffer.clone()
    }
}

impl BatchState {
    fn write_pending_uniforms(&mut self, queue: &wgpu::Queue) {
        self.encoders_recorded = 0;
        for chunk in &mut self.uniform_chunks {
            queue.write_buffer(&chunk.buffer, 0, &chunk.bytes);
            chunk.bytes.clear();
        }
        // Writes are ordered with submissions, so the first chunk can be refilled right away.
        self.uniform_chunks.truncate(1);
    }

    fn run_post_submit_callbacks(&mut self) {
        for callback in self.post_submit.drain(..) {
            callback();
        }
    }

    fn submit(&mut self, queue: &wgpu::Queue) {
        self.write_pending_uniforms(queue);
        if let Some(encoder) = self.encoder.take() {
            queue.submit([encoder.finish()]);
            self.run_post_submit_callbacks();
        }
    }

    /// Submits a checked-out encoder together with any encoder that already rejoined the
    /// batch. The checked-out encoder is normally the batch encoder itself, temporarily
    /// owned by a `FrameEncoder`; effects that need a mid-frame readback finish it, leave
    /// a fresh encoder in its place, and continue recording after the blocking read.
    fn submit_checked_out(
        &mut self,
        queue: &wgpu::Queue,
        encoder: wgpu::CommandEncoder,
    ) -> wgpu::SubmissionIndex {
        self.write_pending_uniforms(queue);
        let mut commands = Vec::with_capacity(2);
        if let Some(existing) = self.encoder.take() {
            commands.push(existing.finish());
        }
        commands.push(encoder.finish());
        let submission = queue.submit(commands);
        self.run_post_submit_callbacks();
        submission
    }

    fn push_uniform(&mut self, device: &wgpu::Device, bytes: &[u8]) -> UniformSlice {
        let fits = self.uniform_chunks.last().is_some_and(|chunk| {
            chunk.bytes.len().next_multiple_of(UNIFORM_ALIGN) + bytes.len()
                <= chunk.buffer.size() as usize
        });
        if !fits {
            let size = bytes.len().max(UNIFORM_CHUNK_BYTES);
            self.uniform_chunks.push(UniformChunk {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("zc-render uniforms"),
                    size: size as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                bytes: Vec::with_capacity(size),
            });
        }
        let chunk = self.uniform_chunks.last_mut().expect("chunk pushed above");
        let offset = chunk.bytes.len().next_multiple_of(UNIFORM_ALIGN);
        chunk.bytes.resize(offset, 0);
        chunk.bytes.extend_from_slice(bytes);
        UniformSlice {
            buffer: chunk.buffer.clone(),
            offset: offset as u64,
            size: bytes.len() as u64,
        }
    }
}

impl GpuContext {
    fn batch_state(&self) -> MutexGuard<'_, BatchState> {
        self.batch.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The same device with a batch of its own, so engines sharing a device never mix passes.
    pub(crate) fn with_own_batch(mut self) -> Self {
        self.batch = Arc::default();
        self
    }

    /// Starts gathering passes instead of submitting each one.
    pub(crate) fn begin_batch(&self) {
        self.batch_state().open = true;
    }

    /// Submits everything gathered and returns to one submission per encoder.
    pub(crate) fn end_batch(&self) {
        self.submit_batch();
        self.batch_state().open = false;
    }

    /// Submits everything gathered so far. A no-op when no batch is open.
    pub(crate) fn submit_batch(&self) {
        self.batch_state().submit(&self.queue);
    }

    /// Returns the encoder for the next pass. Drop it before another pass is recorded.
    #[must_use]
    pub(crate) fn encoder(&self) -> FrameEncoder {
        let encoder = self.batch_state().encoder.take().unwrap_or_else(|| {
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("zc-render frame encoder"),
                })
        });
        FrameEncoder {
            ctx: self.clone(),
            encoder: Some(encoder),
            isolated: false,
        }
    }

    /// Like [`Self::encoder`], for passes that run a user-written shader. Browsers validate
    /// pipelines asynchronously, so there an invalid shader must only lose its own submission
    /// instead of every pass batched with it.
    #[must_use]
    pub(crate) fn user_shader_encoder(&self) -> FrameEncoder {
        let isolated = cfg!(target_arch = "wasm32");
        if isolated {
            self.submit_batch();
        }
        let mut encoder = self.encoder();
        encoder.isolated = isolated;
        encoder
    }

    /// Finishes and submits a command encoder that is currently checked out through a
    /// `FrameEncoder`, replacing it with a fresh encoder so recording can continue. This
    /// is the mid-frame flush used when an effect must consume GPU output deterministically
    /// before encoding the rest of the frame.
    pub(crate) fn submit_checked_out_encoder(
        &self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> wgpu::SubmissionIndex {
        let fresh = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zc-render frame encoder"),
            });
        let finished = std::mem::replace(encoder, fresh);
        self.batch_state().submit_checked_out(&self.queue, finished)
    }

    /// Stores `bytes` where the next submitted passes can read them as a uniform buffer.
    pub(crate) fn uniform(&self, bytes: &[u8]) -> UniformSlice {
        let mut batch = self.batch_state();
        if batch.open {
            return batch.push_uniform(&self.device, bytes);
        }
        UniformSlice::dedicated(&self.device, bytes)
    }

    /// Runs `callback` immediately after the next queue submission on this context.
    /// Effects use this to arm readback mapping only after the encoder containing their
    /// copy has actually been submitted, which WebGPU validation requires.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn after_next_submit(&self, callback: impl FnOnce() + Send + 'static) {
        self.batch_state().post_submit.push(Box::new(callback));
    }

    /// WebAssembly runs single-threaded here and its WebGPU objects are not `Send`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn after_next_submit(&self, callback: impl FnOnce() + 'static) {
        self.batch_state().post_submit.push(Box::new(callback));
    }
}
