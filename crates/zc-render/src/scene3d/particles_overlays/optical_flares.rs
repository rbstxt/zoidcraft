use super::*;

pub(crate) fn create_optical_flare_bind_group_layout(ctx: &GpuContext) -> wgpu::BindGroupLayout {
    ctx.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zc-render optical flare bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        })
}

pub(super) fn optical_flare_legacy_elements(
    flare: &OpticalFlareDrawCall,
) -> ([OpticalFlareElement; MAX_OPTICAL_FLARE_ELEMENTS], u32) {
    // Compatibility path for ZoidCraft's flat flare controls and external callers that do
    // not carry a serialized Zoidium stack: synthesize a small independent-element stack
    // instead of collapsing the elements into one scalar profile.
    let mut elements = [OpticalFlareElement::default(); MAX_OPTICAL_FLARE_ELEMENTS];
    let mut count = 0usize;
    let mut push =
        |element_type: u32, distance: f32, scale: f32, aspect: f32, opacity: f32, seed: f32| {
            if count >= MAX_OPTICAL_FLARE_ELEMENTS || opacity <= 0.001 {
                return;
            }
            elements[count] = OpticalFlareElement {
                element_type,
                visible: true,
                distance,
                rotation_rad: 0.0,
                opacity,
                scale,
                aspect_ratio: aspect.max(0.01),
                animate: 1.0,
                texture_mode: 0,
                illumination_radius: 100.0,
                falloff: 0.5,
                matte_shape: 0,
                matte_start: 25.0,
                matte_fade: 25.0,
                blend_mode: 0,
                seed,
                color: [1.0, 1.0, 1.0],
            };
            count += 1;
        };

    push(0, 0.0, 1.0, 1.0, 1.0, 5.001);
    if flare.ghosts > 0 {
        push(
            1,
            0.385,
            0.6,
            1.0,
            (flare.ghosts as f32 / 4.0).clamp(0.15, 1.0),
            5.101,
        );
    }
    if flare.anamorphic > 0.001 {
        push(3, 0.0, 0.9, 4.4, flare.anamorphic.clamp(0.0, 1.5), 5.301);
    }
    if flare.starburst_rays > 0 {
        push(
            4,
            0.0,
            0.6,
            1.0,
            (flare.starburst_rays as f32 / 8.0).clamp(0.2, 1.2),
            5.401,
        );
    }
    if flare.ring_intensity > 0.001 {
        push(
            8,
            1.2,
            0.85,
            1.0,
            flare.ring_intensity.clamp(0.0, 1.5),
            5.801,
        );
    }
    (elements, count as u32)
}

pub(super) fn optical_flare_finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_optical_flares_pass(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    flare_bgl: &wgpu::BindGroupLayout,
    flare_pipeline: &wgpu::RenderPipeline,
    depth_nearest_sampler: &wgpu::Sampler,
    color_target: &RenderTarget,
    depth_target: &RenderTarget,
    flares: &[OpticalFlareDrawCall],
) {
    let width = color_target.width.max(1) as f32;
    let height = color_target.height.max(1) as f32;
    let aspect = width / height;

    let mut prepared = Vec::with_capacity(flares.len());
    for flare in flares {
        let brightness = if flare.brightness.is_finite() {
            flare.brightness.max(0.0)
        } else {
            0.0
        };
        if brightness <= 0.0 {
            continue;
        }
        let scale = if flare.scale.is_finite() {
            flare.scale.max(0.01)
        } else {
            1.0
        };
        let anamorphic = if flare.anamorphic.is_finite() {
            flare.anamorphic.clamp(0.0, 4.0)
        } else {
            0.0
        };
        let ring = if flare.ring_intensity.is_finite() {
            flare.ring_intensity.clamp(0.0, 4.0)
        } else {
            0.0
        };
        let rot = if flare.rotation_rad.is_finite() {
            flare.rotation_rad
        } else {
            0.0
        };
        let ndc_x = if flare.screen_pos_ndc[0].is_finite() {
            flare.screen_pos_ndc[0]
        } else {
            continue;
        };
        let ndc_y = if flare.screen_pos_ndc[1].is_finite() {
            flare.screen_pos_ndc[1]
        } else {
            continue;
        };
        let depth_ndc = if flare.depth_ndc.is_finite() {
            flare.depth_ndc
        } else {
            1.0
        };
        let (legacy_elements, legacy_count) = optical_flare_legacy_elements(flare);
        let use_serialized_stack = flare.element_count > 0;
        let elements = if use_serialized_stack {
            flare.elements
        } else {
            legacy_elements
        };
        let element_count = if use_serialized_stack {
            flare.element_count.min(MAX_OPTICAL_FLARE_ELEMENTS as u32)
        } else {
            legacy_count
        };
        if element_count == 0 {
            continue;
        }

        let mut elements_a = [[0.0_f32; 4]; MAX_OPTICAL_FLARE_ELEMENTS];
        let mut elements_b = [[0.0_f32; 4]; MAX_OPTICAL_FLARE_ELEMENTS];
        let mut elements_c = [[0.0_f32; 4]; MAX_OPTICAL_FLARE_ELEMENTS];
        let mut elements_d = [[0.0_f32; 4]; MAX_OPTICAL_FLARE_ELEMENTS];
        let mut elements_color = [[0.0_f32; 4]; MAX_OPTICAL_FLARE_ELEMENTS];
        for (i, element) in elements.iter().take(element_count as usize).enumerate() {
            elements_a[i] = [
                optical_flare_finite(element.scale, 1.0).max(0.0),
                optical_flare_finite(element.aspect_ratio, 1.0).max(0.01),
                optical_flare_finite(element.seed, 0.0),
                optical_flare_finite(element.opacity, 0.0).max(0.0),
            ];
            elements_b[i] = [
                optical_flare_finite(element.rotation_rad, 0.0),
                optical_flare_finite(element.distance, 0.0),
                optical_flare_finite(element.animate, 0.0),
                element.texture_mode as f32,
            ];
            elements_c[i] = [
                optical_flare_finite(element.illumination_radius, 100.0),
                optical_flare_finite(element.falloff, 0.5),
                optical_flare_finite(element.matte_start, 25.0),
                optical_flare_finite(element.matte_fade, 25.0),
            ];
            elements_d[i] = [
                element.matte_shape as f32,
                element.blend_mode as f32,
                element.element_type as f32,
                if element.visible { 1.0 } else { 0.0 },
            ];
            elements_color[i] = [
                optical_flare_finite(element.color[0], 1.0).max(0.0),
                optical_flare_finite(element.color[1], 1.0).max(0.0),
                optical_flare_finite(element.color[2], 1.0).max(0.0),
                0.0,
            ];
        }

        // The synthesized legacy stack colors through the global tint (`color_mode = 0`);
        // serialized Zoidium stacks carry per-element colors and use their saved mode.
        let color_mode = if use_serialized_stack {
            flare.color_mode.min(2)
        } else {
            0
        };
        let u = OpticalFlareUniforms {
            pos_depth_aspect: [ndc_x, ndc_y, depth_ndc, aspect],
            resolution_inv: [width, height, 1.0 / width, 1.0 / height],
            color_brightness: [
                if flare.color[0].is_finite() {
                    flare.color[0].max(0.0)
                } else {
                    1.0
                },
                if flare.color[1].is_finite() {
                    flare.color[1].max(0.0)
                } else {
                    1.0
                },
                if flare.color[2].is_finite() {
                    flare.color[2].max(0.0)
                } else {
                    1.0
                },
                brightness,
            ],
            center_aspect_rotation: [
                optical_flare_finite(flare.center_layout[0], 0.0),
                optical_flare_finite(flare.center_layout[1], 0.0),
                optical_flare_finite(flare.global_aspect_ratio, 1.0).clamp(0.01, 20.0),
                rot,
            ],
            scale_evolution_time: [
                scale,
                optical_flare_finite(flare.evolution_rad, 0.0),
                optical_flare_finite(flare.time_seconds, 0.0).max(0.0),
                optical_flare_finite(flare.gpu_quality, 1.0).clamp(0.0, 1.0),
            ],
            flicker_mode_count: [
                optical_flare_finite(flare.flicker_amount, 0.0).clamp(0.0, 1.0),
                optical_flare_finite(flare.flicker_speed, 2.0).max(0.0),
                color_mode as f32,
                element_count as f32,
            ],
            occlusion_legacy: [
                if flare.occlusion_enabled { 1.0 } else { 0.0 },
                // Negative marks the synthesized flat-control compatibility stack; serialized
                // Zoidium stacks keep the exact center-axis fade behavior.
                if use_serialized_stack {
                    anamorphic
                } else {
                    -anamorphic
                },
                ring,
                (flare.starburst_rays.min(24)) as f32,
            ],
            elements_a,
            elements_b,
            elements_c,
            elements_d,
            elements_color,
        };
        let ubo = ctx.uniform(bytemuck::bytes_of(&u));
        let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render optical flare bg"),
            layout: flare_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubo.binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_target.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(depth_nearest_sampler),
                },
            ],
        });
        prepared.push(bg);
    }

    if prepared.is_empty() {
        return;
    }

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("zc-render optical flares pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color_target.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(flare_pipeline);
    for bg in &prepared {
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }
}
