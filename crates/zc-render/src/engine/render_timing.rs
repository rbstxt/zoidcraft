use super::*;

impl ProjectRenderEngine {
    /// Enables cost measurement for interactive preview frames. Measurement is inactive by
    /// default so hidden render-time UI adds no timing or synchronization work.
    pub fn set_render_time_profiling(&mut self, enabled: bool) {
        self.render_time_profiling = enabled;
        if !enabled {
            self.active_render_times = None;
            self.gpu_render_time_active = false;
            self.gpu_render_time_failed = false;
            self.timestamp_query_set = None;
            self.timestamp_resolve_buffer = None;
            self.timestamp_readback_buffer = None;
            self.timestamp_capacity = 0;
            self.timestamp_next = 0;
            self.timestamp_spans.clear();
        }
    }

    /// Takes the cost report collected by the most recent render call. CPU encode times are
    /// always collected while profiling is on; GPU timestamps replace them only when every
    /// recorded span read back successfully.
    pub fn take_render_time_report(&mut self) -> Option<RenderTimeReport> {
        let cpu_report = self.active_render_times.take()?;
        if self.gpu_render_time_active
            && !self.gpu_render_time_failed
            && let Some(gpu_report) = self.read_gpu_render_times()
        {
            return Some(gpu_report);
        }
        Some(cpu_report)
    }

    pub(crate) fn prepare_render_time_measurement(&mut self, project: &Project) {
        self.timestamp_spans.clear();
        self.timestamp_next = 0;
        self.gpu_render_time_active = false;
        self.gpu_render_time_failed = false;
        if self.active_render_times.is_none() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let gpu_timestamps = {
            let required =
                wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
            !self.render_time_force_cpu && self.ctx.device.features().contains(required)
        };
        #[cfg(target_arch = "wasm32")]
        let gpu_timestamps = false;
        if !gpu_timestamps {
            return;
        }
        let clip_count = project
            .sequence
            .video_tracks
            .iter()
            .map(|track| track.clips.len() as u32)
            .sum::<u32>();
        // Several passes can revisit one timeline clip (for example as a track matte), so keep
        // generous headroom while staying below wgpu's 4096-query ceiling.
        let needed = clip_count
            .saturating_mul(8)
            .saturating_add(64)
            .clamp(64, wgpu::QUERY_SET_MAX_QUERIES);
        if needed > self.timestamp_capacity {
            let byte_len = u64::from(needed) * 8;
            self.timestamp_query_set =
                Some(self.ctx.device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("zc-render layer timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: needed,
                }));
            self.timestamp_resolve_buffer =
                Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("zc-render layer timestamp resolve"),
                    size: byte_len,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }));
            self.timestamp_readback_buffer =
                Some(self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("zc-render layer timestamp readback"),
                    size: byte_len,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }));
            self.timestamp_capacity = needed;
        }
        self.gpu_render_time_active = true;
    }

    pub(crate) fn write_render_timestamp(&mut self, query_index: u32) {
        if let Some(query_set) = self.timestamp_query_set.as_ref().cloned() {
            let mut encoder = self.ctx.encoder();
            encoder.write_timestamp(&query_set, query_index);
        }
    }

    pub(crate) fn start_gpu_render_span(
        &mut self,
        clip_id: String,
        track_id: String,
    ) -> Option<u32> {
        if !self.gpu_render_time_active {
            return None;
        }
        if self.timestamp_next + 1 >= self.timestamp_capacity {
            self.gpu_render_time_failed = true;
            return None;
        }
        let start_query = self.timestamp_next;
        self.timestamp_next += 2;
        self.timestamp_spans.push(RenderTimestampSpan {
            clip_id,
            track_id,
            start_query,
        });
        self.write_render_timestamp(start_query);
        Some(start_query)
    }

    pub(crate) fn end_gpu_render_span(&mut self, start_query: u32) {
        self.write_render_timestamp(start_query + 1);
    }

    pub(crate) fn encode_gpu_timestamp_readback(&mut self) {
        if !self.gpu_render_time_active || self.gpu_render_time_failed || self.timestamp_next == 0 {
            return;
        }
        let (Some(query_set), Some(resolve), Some(readback)) = (
            self.timestamp_query_set.as_ref().cloned(),
            self.timestamp_resolve_buffer.as_ref().cloned(),
            self.timestamp_readback_buffer.as_ref().cloned(),
        ) else {
            self.gpu_render_time_failed = true;
            return;
        };
        let byte_len = u64::from(self.timestamp_next) * 8;
        let mut encoder = self.ctx.encoder();
        encoder.resolve_query_set(&query_set, 0..self.timestamp_next, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, byte_len);
    }
}
