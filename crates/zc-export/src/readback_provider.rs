//! GPU frame provider that pipelines rendering and readback behind the exporter's encoder.

use std::collections::VecDeque;

use zc_render::{FrameFormat, FrameReadback, ProjectRenderEngine};

use crate::ExportError;
use crate::settings::FrameProvider;

/// A [`FrameProvider`] backed by [`ProjectRenderEngine::render_frame_to_readback`].
///
/// `render` is called with the output-frame index and must queue exactly that frame on the
/// supplied readback. The provider receives frames strictly in submission order and validates
/// that the exporter's frame sequence stays exact.
pub struct ReadbackFrameProvider<R> {
    engine: ProjectRenderEngine,
    readback: FrameReadback,
    render: R,
    queued: VecDeque<u32>,
}

impl<R> ReadbackFrameProvider<R> {
    /// Creates a provider rendering `source`-sized frames into centered `output`-sized frames.
    pub fn new(
        engine: ProjectRenderEngine,
        source: (u32, u32),
        output: (u32, u32),
        format: FrameFormat,
        transparent: bool,
        render: R,
    ) -> Result<Self, zc_render::RenderError>
    where
        R: FnMut(&mut ProjectRenderEngine, u32, &mut FrameReadback) -> Result<(), ExportError>,
    {
        let readback = FrameReadback::new(&engine.ctx, source, output, format, transparent)?;
        Ok(Self {
            engine,
            readback,
            render,
            queued: VecDeque::new(),
        })
    }
}

impl<R> FrameProvider for ReadbackFrameProvider<R>
where
    R: FnMut(&mut ProjectRenderEngine, u32, &mut FrameReadback) -> Result<(), ExportError>,
{
    fn frame_format(&self) -> FrameFormat {
        self.readback.format()
    }

    fn prepare_frame(&mut self, frame_index: u32) -> Result<(), ExportError> {
        (self.render)(&mut self.engine, frame_index, &mut self.readback)?;
        self.queued.push_back(frame_index);
        Ok(())
    }

    fn render_frame(&mut self, frame_index: u32, out: &mut Vec<u8>) -> Result<(), ExportError> {
        if self.queued.is_empty() {
            self.prepare_frame(frame_index)?;
        }
        if self.queued.front().copied() != Some(frame_index) {
            return Err(ExportError::Render(format!(
                "pipelined frame order mismatch: expected {:?}, got {frame_index}",
                self.queued.front()
            )));
        }
        self.readback
            .receive(out)
            .map_err(|err| ExportError::Render(err.to_string()))?;
        self.queued.pop_front();
        Ok(())
    }
}
