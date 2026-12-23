use super::*;

impl Scene3DRenderer {
    /// Renders a 3D scene into premultiplied RGBA `color_target` with
    /// `Depth32Float` `depth_target`.
    pub fn render(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
    ) -> Result<(), RenderError> {
        self.render_with_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DRenderOptions::default(),
        )
    }

    /// Renders a 3D scene into premultiplied RGBA `color_target` with
    /// `Depth32Float` `depth_target`, plus optional editor helper wireframe lines
    /// drawn strictly when `input.editing_camera == true`.
    pub fn render_with_extra_lines(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        extra_lines: &[LineVertex],
    ) -> Result<(), RenderError> {
        self.render_with_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DRenderOptions {
                extra_lines,
                ..Default::default()
            },
        )
    }

    /// Renders a 3D scene with full extended options (extra PBR+ texture maps,
    /// Camera+ 3-pass DOF post-pass, editor helper wireframes, lighting mode).
    pub fn render_with_options(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        options: &Scene3DRenderOptions<'_>,
    ) -> Result<(), RenderError> {
        self.render_with_extended_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DExtendedOptions {
                base: *options,
                ..Default::default()
            },
        )
    }

    /// Renders a 3D scene with Wave 2C extended options (AO maps, dynamic shadow map size,
    /// depth-occluded Optical Flares, Material+ surface shading, multi-slot & vertex colors).
    pub fn render_with_extended_options(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        ext: &Scene3DExtendedOptions<'_>,
    ) -> Result<(), RenderError> {
        // Public callers can use the supplied depth texture in a later pass.
        self.render_scene(ctx, color_target, depth_target, input, ext, true)
    }

    pub(crate) fn render_scene(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        ext: &Scene3DExtendedOptions<'_>,
        preserve_depth: bool,
    ) -> Result<(), RenderError> {
        self.render_scene_with_aabbs(
            ctx,
            color_target,
            depth_target,
            input,
            ext,
            &[],
            preserve_depth,
        )
    }
}
