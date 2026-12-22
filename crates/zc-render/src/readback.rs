//! Pipelined export readback: a compute pass turns each rendered frame into the exact bytes an
//! encoder consumes, and a ring of staging buffers lets the GPU, the copy and the encoder overlap.

use std::collections::VecDeque;
use std::sync::mpsc;

use crate::context::{GpuContext, RenderError, RenderTarget};

/// Byte layout of an exported frame, tightly packed and top-down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameFormat {
    /// Straight-alpha RGBA, 4 bytes per pixel.
    Rgba8,
    /// Planar 4:2:0 (Y, U, V) in BT.709 limited range at even dimensions. Odd logical sizes
    /// repeat their last column or row onto the required 4:2:0 padding pixel.
    Yuv420,
}

impl FrameFormat {
    /// Byte length of one `width` x `height` frame, or `None` on overflow.
    #[must_use]
    pub fn byte_len(self, width: u32, height: u32) -> Option<usize> {
        let (w, h) = (width as usize, height as usize);
        match self {
            Self::Rgba8 => w.checked_mul(h)?.checked_mul(4),
            Self::Yuv420 => {
                // 4:2:0 bitstreams carry even dimensions; edge pixels are replicated onto
                // the padding column/row, so callers must reserve space for them.
                let w = w.next_multiple_of(2);
                let h = h.next_multiple_of(2);
                let luma = w.checked_mul(h)?;
                let chroma = (w / 2).checked_mul(h / 2)?;
                luma.checked_add(chroma.checked_mul(2)?)
            }
        }
    }
}

const PACK_WGSL: &str = r"
struct Params {
    src_size: vec2<u32>,
    dst_size: vec2<u32>,
    offset: vec2<i32>,
    even_height: u32,
    y_stride: u32,
    transparent: u32,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;
@group(0) @binding(2) var<storage, read_write> words: array<u32>;

fn output_texel(pos: vec2<u32>) -> vec4<f32> {
    let p = vec2<i32>(min(pos, params.dst_size - vec2<u32>(1u))) + params.offset;
    if (any(p < vec2<i32>(0)) || any(p >= vec2<i32>(params.src_size))) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0 - f32(params.transparent));
    }
    return textureLoad(src, p, 0);
}

@compute @workgroup_size(8, 8)
fn pack_rgba(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= params.dst_size)) {
        return;
    }
    var c = vec4<u32>(output_texel(id.xy) * 255.0 + 0.5);
    if (params.transparent == 0u) {
        c.a = 255u;
    } else if (c.a == 0u) {
        c = vec4<u32>(0u);
    } else {
        c = vec4<u32>(min((c.rgb * 255u + c.a / 2u) / c.a, vec3<u32>(255u)), c.a);
    }
    words[id.y * params.dst_size.x + id.x] = c.r | (c.g << 8u) | (c.b << 16u) | (c.a << 24u);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Each invocation packs one 8x2 block: 16 luma, 4 U and 4 V samples.
@compute @workgroup_size(8, 8)
fn pack_yuv420(@builtin(global_invocation_id) id: vec3<u32>) {
    let origin = id.xy * vec2<u32>(8u, 2u);
    if (origin.x >= params.y_stride || origin.y >= params.even_height) {
        return;
    }
    var y_words = array<u32, 4>(0u, 0u, 0u, 0u);
    var u_word = 0u;
    var v_word = 0u;
    for (var i = 0u; i < 4u; i++) {
        var sum = vec3<f32>(0.0);
        for (var j = 0u; j < 4u; j++) {
            let x = i * 2u + (j & 1u);
            let row = j >> 1u;
            let c = output_texel(origin + vec2<u32>(x, row)).rgb;
            sum += c;
            let y = u32(16.5 + 219.0 * luma(c));
            y_words[row * 2u + (x >> 2u)] |= y << ((x & 3u) * 8u);
        }
        let c = sum * 0.25;
        let l = luma(c);
        u_word |= u32(128.5 + 224.0 * (c.b - l) / 1.8556) << (i * 8u);
        v_word |= u32(128.5 + 224.0 * (c.r - l) / 1.5748) << (i * 8u);
    }
    let y_row = params.y_stride / 4u;
    let y_base = origin.y * y_row + id.x * 2u;
    words[y_base] = y_words[0];
    words[y_base + 1u] = y_words[1];
    words[y_base + y_row] = y_words[2];
    words[y_base + y_row + 1u] = y_words[3];
    let c_row = params.y_stride / 8u;
    let u_base = params.even_height * y_row;
    let c_index = id.y * c_row + id.x;
    words[u_base + c_index] = u_word;
    words[u_base + c_row * (params.even_height / 2u) + c_index] = v_word;
}
";

struct InFlightFrame {
    staging: wgpu::Buffer,
    submission: wgpu::SubmissionIndex,
    mapped: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

/// Reads finished frames back without stalling the renderer.
///
/// [`FrameReadback::submit`] queues the conversion and copy of one frame and returns at once;
/// [`FrameReadback::receive`] waits for the oldest queued frame only. Buffers are reused, so
/// memory stays proportional to the largest number of frames in flight.
pub struct FrameReadback {
    ctx: GpuContext,
    source: (u32, u32),
    output: (u32, u32),
    format: FrameFormat,
    y_stride: u32,
    buffer_size: u64,
    groups: (u32, u32),
    pipeline: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    packed: wgpu::Buffer,
    free: Vec<wgpu::Buffer>,
    in_flight: VecDeque<InFlightFrame>,
}

impl FrameReadback {
    /// Prepares readback of premultiplied `source`-sized frames as `output`-sized `format` frames.
    ///
    /// When the sizes differ, the frame is centred: larger sources are cropped, smaller ones get
    /// a black (or, with `transparent`, clear) border. Without `transparent`, alpha is opaque.
    pub fn new(
        ctx: &GpuContext,
        source: (u32, u32),
        output: (u32, u32),
        format: FrameFormat,
        transparent: bool,
    ) -> Result<Self, RenderError> {
        let (width, height) = output;
        let invalid = || RenderError::InvalidDimensions { width, height };
        ctx.validate_dimensions(source.0, source.1, wgpu::TextureFormat::Rgba8Unorm)?;
        if width == 0 || height == 0 {
            return Err(invalid());
        }
        let y_stride = width.checked_next_multiple_of(8).ok_or_else(invalid)?;
        let even_height = height.checked_next_multiple_of(2).ok_or_else(invalid)?;
        let (packed_len, entry_point, groups) = match format {
            FrameFormat::Rgba8 => (
                format.byte_len(width, height),
                "pack_rgba",
                (width.div_ceil(8), height.div_ceil(8)),
            ),
            FrameFormat::Yuv420 => (
                format.byte_len(y_stride, even_height),
                "pack_yuv420",
                (width.div_ceil(64), height.div_ceil(16)),
            ),
        };
        let buffer_size = packed_len.ok_or_else(invalid)? as u64;
        let limits = ctx.device.limits();
        if buffer_size > limits.max_buffer_size
            || buffer_size > limits.max_storage_buffer_binding_size
        {
            return Err(invalid());
        }

        let centre = |src: u32, dst: u32| {
            (src.saturating_sub(dst) / 2) as i32 - (dst.saturating_sub(src) / 2) as i32
        };
        let params_data: [u32; 12] = [
            source.0,
            source.1,
            width,
            height,
            centre(source.0, width).cast_unsigned(),
            centre(source.1, height).cast_unsigned(),
            even_height,
            y_stride,
            u32::from(transparent),
            0,
            0,
            0,
        ];
        let params = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-render export readback params"),
            size: std::mem::size_of_val(&params_data) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue
            .write_buffer(&params, 0, bytemuck::cast_slice(&params_data));
        let packed = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-render export packed frame"),
            size: buffer_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render export pack shader"),
                source: wgpu::ShaderSource::Wgsl(PACK_WGSL.into()),
            });
        let pipeline = ctx
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("zc-render export pack pipeline"),
                layout: None,
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        Ok(Self {
            ctx: ctx.clone(),
            source,
            output,
            format,
            y_stride,
            buffer_size,
            groups,
            pipeline,
            params,
            packed,
            free: Vec::new(),
            in_flight: VecDeque::new(),
        })
    }

    /// Size the renderer must produce.
    #[must_use]
    pub fn source_size(&self) -> (u32, u32) {
        self.source
    }

    /// Byte layout returned by [`FrameReadback::receive`].
    #[must_use]
    pub fn format(&self) -> FrameFormat {
        self.format
    }

    /// Number of submitted frames that were not received yet.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Queues conversion and copy of `target`. The target may be reused right away.
    pub fn submit(&mut self, target: &RenderTarget) -> Result<(), RenderError> {
        if (target.width, target.height) != self.source {
            return Err(RenderError::InvalidDimensions {
                width: target.width,
                height: target.height,
            });
        }
        let device = &self.ctx.device;
        let staging = self.free.pop().unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("zc-render export readback staging"),
                size: self.buffer_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render export pack bind group"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.packed.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("zc-render export readback encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("zc-render export pack pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(self.groups.0, self.groups.1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.packed, 0, &staging, 0, self.buffer_size);
        let submission = self.ctx.queue.submit(std::iter::once(encoder.finish()));

        let (tx, mapped) = mpsc::channel();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        self.in_flight.push_back(InFlightFrame {
            staging,
            submission,
            mapped,
        });
        Ok(())
    }

    /// Waits for the oldest submitted frame and copies its bytes into `out`.
    pub fn receive(&mut self, out: &mut Vec<u8>) -> Result<(), RenderError> {
        let frame = self
            .in_flight
            .pop_front()
            .ok_or_else(|| RenderError::BufferMap("no frame was submitted".to_owned()))?;
        self.ctx
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(frame.submission),
                timeout: None,
            })
            .map_err(|e| RenderError::DevicePoll(e.to_string()))?;
        frame
            .mapped
            .recv()
            .map_err(|e| RenderError::BufferMap(e.to_string()))?
            .map_err(|e| RenderError::BufferMap(e.to_string()))?;

        out.clear();
        let (width, height) = self.output;
        let copied = frame.staging.slice(..).get_mapped_range().map(|bytes| {
            let width = width.next_multiple_of(2) as usize;
            let stride = self.y_stride as usize;
            if self.format == FrameFormat::Rgba8 || width == stride {
                out.extend_from_slice(&bytes);
                return;
            }
            let height = height.next_multiple_of(2) as usize;
            let (y_plane, chroma) = bytes.split_at(stride * height);
            for row in y_plane.chunks_exact(stride) {
                out.extend_from_slice(&row[..width]);
            }
            for row in chroma.chunks_exact(stride / 2) {
                out.extend_from_slice(&row[..width / 2]);
            }
        });
        frame.staging.unmap();
        copied.map_err(|e| RenderError::BufferMap(e.to_string()))?;
        self.free.push(frame.staging);
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn context() -> Option<GpuContext> {
        match GpuContext::new_headless() {
            Ok(ctx) => Some(ctx),
            Err(RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => None,
            Err(err) => panic!("failed to initialize headless GpuContext: {err}"),
        }
    }

    fn test_pixels(width: u32, height: u32, seed: u32) -> Vec<u8> {
        (0..width * height)
            .flat_map(|i| {
                let a = [255, 128, 0, 7][(i % 4) as usize];
                let c = |k: u32| ((i * k + seed * 31) % (a + 1)) as u8;
                [c(7), c(13), c(29), a as u8]
            })
            .collect()
    }

    fn yuv(rgb: [f64; 3]) -> [f64; 3] {
        let [r, g, b] = rgb.map(|c| c / 255.0);
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        [
            16.0 + 219.0 * l,
            128.0 + 224.0 * (b - l) / 1.8556,
            128.0 + 224.0 * (r - l) / 1.5748,
        ]
    }

    #[test]
    fn frames_in_flight_arrive_in_order_with_straight_alpha() {
        let Some(ctx) = context() else { return };
        let (w, h) = (13, 9);
        let mut readback =
            FrameReadback::new(&ctx, (w, h), (w, h), FrameFormat::Rgba8, true).unwrap();
        let mut out = Vec::new();
        let frames: Vec<Vec<u8>> = (0..5).map(|seed| test_pixels(w, h, seed)).collect();
        for pair in frames.chunks(3) {
            for pixels in pair {
                let target = ctx.create_rgba8_texture("frame", w, h, pixels).unwrap();
                readback.submit(&target).unwrap();
            }
            assert_eq!(readback.in_flight(), pair.len());
            for pixels in pair {
                readback.receive(&mut out).unwrap();
                assert_eq!(out, crate::unpremultiply_rgba8(pixels));
            }
        }
        assert!(readback.receive(&mut out).is_err());
    }

    #[test]
    fn differing_sizes_are_centred_with_crop_or_border() {
        let Some(ctx) = context() else { return };
        let pixels = test_pixels(8, 4, 1);
        let target = ctx.create_rgba8_texture("fit", 8, 4, &pixels).unwrap();
        // Cropped horizontally by 2 on each side, bordered vertically by 1 on each side.
        let mut readback =
            FrameReadback::new(&ctx, (8, 4), (4, 6), FrameFormat::Rgba8, false).unwrap();
        let mut out = Vec::new();
        readback.submit(&target).unwrap();
        readback.receive(&mut out).unwrap();
        for (i, px) in out.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 4, i / 4);
            let expected = if (1..5).contains(&y) {
                let s = ((y - 1) * 8 + x + 2) * 4;
                [pixels[s], pixels[s + 1], pixels[s + 2], 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(*px, expected, "pixel {x},{y}");
        }
    }

    #[test]
    fn yuv420_matches_bt709_limited_range_and_repeats_odd_edges() {
        let Some(ctx) = context() else { return };
        for (w, h) in [(16, 4), (21, 7)] {
            let pixels = test_pixels(w, h, 3);
            let target = ctx.create_rgba8_texture("yuv", w, h, &pixels).unwrap();
            let mut readback =
                FrameReadback::new(&ctx, (w, h), (w, h), FrameFormat::Yuv420, false).unwrap();
            let mut out = Vec::new();
            readback.submit(&target).unwrap();
            readback.receive(&mut out).unwrap();
            assert_eq!(Some(out.len()), FrameFormat::Yuv420.byte_len(w, h));

            let (ew, eh) = (
                w.next_multiple_of(2) as usize,
                h.next_multiple_of(2) as usize,
            );
            let rgb = |x: usize, y: usize| {
                let s = (y.min(h as usize - 1) * w as usize + x.min(w as usize - 1)) * 4;
                [0, 1, 2].map(|k| f64::from(pixels[s + k]))
            };
            let close = |got: u8, want: f64| (f64::from(got) - want).abs() <= 0.51;
            for y in 0..eh {
                for x in 0..ew {
                    let want = yuv(rgb(x, y))[0];
                    assert!(close(out[y * ew + x], want), "luma {x},{y} of {w}x{h}");
                }
            }
            for y in 0..eh / 2 {
                for x in 0..ew / 2 {
                    let block = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .map(|(dx, dy)| rgb(x * 2 + dx, y * 2 + dy));
                    let mean = [0, 1, 2].map(|k| block.iter().map(|c| c[k]).sum::<f64>() / 4.0);
                    let [_, u, v] = yuv(mean);
                    let at = ew * eh + y * (ew / 2) + x;
                    assert!(close(out[at], u), "U {x},{y} of {w}x{h}");
                    assert!(close(out[at + ew * eh / 4], v), "V {x},{y} of {w}x{h}");
                }
            }
        }
    }
}
