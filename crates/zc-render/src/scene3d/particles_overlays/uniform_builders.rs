use super::*;

#[allow(dead_code)]
pub(crate) fn build_scene_uniforms(
    camera: &CameraParams,
    lights: &[SceneLight],
    shadow_assign: &ShadowAssignment,
    linear_lighting: bool,
    shadow_map_size_2d: u32,
) -> SceneUniforms {
    build_scene_uniforms_with_sizes(
        camera,
        lights,
        shadow_assign,
        linear_lighting,
        shadow_map_size_2d,
        POINT_SHADOW_MAP_SIZE,
    )
}

pub(crate) fn build_scene_uniforms_with_sizes(
    camera: &CameraParams,
    lights: &[SceneLight],
    shadow_assign: &ShadowAssignment,
    linear_lighting: bool,
    shadow_map_size_2d: u32,
    point_shadow_map_size: u32,
) -> SceneUniforms {
    let count = lights.len().min(MAX_SCENE_LIGHTS);
    let mut gpu_lights = [LightGpu::zeroed(); MAX_SCENE_LIGHTS];

    for (idx, (dst, src)) in gpu_lights
        .iter_mut()
        .zip(lights.iter().take(count))
        .enumerate()
    {
        let dir = vec3_normalize([
            src.target[0] - src.position[0],
            src.target[1] - src.position[1],
            src.target[2] - src.position[2],
        ]);
        let distance = if src.distance.is_finite() {
            src.distance.max(0.0)
        } else {
            0.0
        };
        let decay = if src.decay.is_finite() {
            src.decay.max(0.0)
        } else {
            1.0
        };

        if is_area_light_sentinel(src) {
            let half_w = if src.angle_deg.is_finite() {
                src.angle_deg.clamp(0.05, 500.0)
            } else {
                10.0
            };
            let half_h = (-(src.penumbra + 1000.0)).clamp(0.05, 500.0);
            let u_axis = vec3_normalize(src.ground_color);
            *dst = LightGpu {
                color_intensity: [src.color[0], src.color[1], src.color[2], src.intensity],
                ground_kind: [u_axis[0], u_axis[1], u_axis[2], 6.0],
                position_distance: [src.position[0], src.position[1], src.position[2], distance],
                direction_cos_outer: [dir[0], dir[1], dir[2], half_w],
                cos_inner_decay_penumbra: [half_h, decay, 0.0, shadow_assign.light_slots[idx]],
            };
            continue;
        }

        if is_ies_light_sentinel(src) {
            // GPU kind 7 samples the light's independent two-dimensional photometric
            // slice from the shared IES atlas. `x` carries this light's atlas slot;
            // `direction_cos_outer.xyz` is the beam forward axis.
            *dst = LightGpu {
                color_intensity: [src.color[0], src.color[1], src.color[2], src.intensity],
                ground_kind: [0.0, 0.0, 0.0, 7.0],
                position_distance: [src.position[0], src.position[1], src.position[2], distance],
                direction_cos_outer: [dir[0], dir[1], dir[2], 0.0],
                cos_inner_decay_penumbra: [idx as f32, decay, 0.0, shadow_assign.light_slots[idx]],
            };
            continue;
        }

        if is_portal_light_sentinel(src) {
            let half_w = if src.angle_deg.is_finite() {
                src.angle_deg.clamp(0.05, 500.0)
            } else {
                12.0
            };
            let half_h = (-(src.penumbra + 3000.0)).clamp(0.05, 500.0);
            let u_axis = vec3_normalize(src.ground_color);
            *dst = LightGpu {
                color_intensity: [src.color[0], src.color[1], src.color[2], src.intensity],
                ground_kind: [u_axis[0], u_axis[1], u_axis[2], 8.0],
                position_distance: [src.position[0], src.position[1], src.position[2], distance],
                direction_cos_outer: [dir[0], dir[1], dir[2], half_w],
                cos_inner_decay_penumbra: [half_h, decay, 0.0, shadow_assign.light_slots[idx]],
            };
            continue;
        }

        let outer_rad = (src.angle_deg.clamp(1.0, 89.5)) * (PI / 180.0);
        let penumbra = if src.penumbra.is_finite() {
            src.penumbra.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let inner_rad = outer_rad * (1.0 - penumbra);

        *dst = LightGpu {
            color_intensity: [src.color[0], src.color[1], src.color[2], src.intensity],
            ground_kind: [
                src.ground_color[0],
                src.ground_color[1],
                src.ground_color[2],
                (src.kind as u32) as f32,
            ],
            position_distance: [src.position[0], src.position[1], src.position[2], distance],
            direction_cos_outer: [dir[0], dir[1], dir[2], outer_rad.cos()],
            cos_inner_decay_penumbra: [
                inner_rad.cos(),
                decay,
                penumbra,
                shadow_assign.light_slots[idx],
            ],
        };
    }

    let mut shadow_view_projs = [mat4_identity(); MAX_SHADOW_MAPS_2D];
    let mut shadow_biases = [0.0_f32; MAX_SHADOW_MAPS_2D];
    for &(slot, vp, bias) in &shadow_assign.spot_dir_casters {
        shadow_view_projs[slot] = vp;
        shadow_biases[slot] = bias;
    }

    let point_texel = 1.0 / (point_shadow_map_size.max(1) as f32);
    let mut point_shadow_params =
        [[SHADOW_CAMERA_NEAR, SHADOW_CAMERA_FAR, 0.0, point_texel]; MAX_POINT_SHADOW_LIGHTS];
    for &(pslot, _, near, far, bias) in &shadow_assign.point_casters {
        point_shadow_params[pslot] = [near, far, bias, point_texel];
    }

    let primary_bias = shadow_assign
        .spot_dir_casters
        .first()
        .map(|c| c.2)
        .unwrap_or(0.0);

    let shadow_texel = 1.0 / (shadow_map_size_2d.max(1) as f32);

    SceneUniforms {
        view_proj: camera.view_proj,
        view: camera.view,
        shadow_view_projs,
        camera_pos_light_count: [
            camera.eye_position[0],
            camera.eye_position[1],
            camera.eye_position[2],
            count as f32,
        ],
        shadow_params: [
            shadow_assign.spot_dir_casters.len() as f32,
            primary_bias,
            shadow_texel,
            if linear_lighting { 1.0 } else { 0.0 },
        ],
        shadow_biases,
        point_shadow_params,
        lights: gpu_lights,
    }
}

pub(crate) fn build_object_uniforms(
    draw: &MeshDrawCall<'_>,
    extra_maps: &MeshExtraMaps<'_>,
    has_ao_map: bool,
    neg_scale: bool,
) -> ObjectUniforms {
    let m = &draw.material;
    let mut bitflags: u32 = 0;
    if draw.albedo_view.is_some() {
        bitflags |= 1 << 0;
    }
    if draw.normal_view.is_some() {
        bitflags |= 1 << 1;
    }
    if draw.matcap_view.is_some() {
        bitflags |= 1 << 2;
    }
    if m.flat_shading {
        bitflags |= 1 << 3;
    }
    if draw.receive_shadow && m.receive_shadow {
        bitflags |= 1 << 4;
    }
    if neg_scale {
        bitflags |= 1 << 5;
    }
    if extra_maps.emissive_view.is_some() {
        bitflags |= 1 << 6;
    }
    if extra_maps.roughness_view.is_some() {
        bitflags |= 1 << 7;
    }
    if extra_maps.metalness_view.is_some() {
        bitflags |= 1 << 8;
    }
    if extra_maps.alpha_view.is_some() {
        bitflags |= 1 << 9;
    }
    if extra_maps.env_view.is_some() {
        bitflags |= 1 << 10;
    }
    if m.albedo_premultiplied {
        bitflags |= 1 << 11;
    }
    if m.use_vertex_color {
        bitflags |= 1 << 12;
    }
    if has_ao_map {
        bitflags |= 1 << 13;
    }
    if m.ao_enabled || (has_ao_map && m.ao_intensity > 0.0) {
        bitflags |= 1 << 14;
    }
    if m.cel_enabled {
        bitflags |= 1 << 15;
    }
    if m.fresnel_enabled {
        bitflags |= 1 << 16;
    }
    if m.ramp_enabled {
        bitflags |= 1 << 17;
    }
    if m.bump_noise_enabled && m.bump_strength.is_finite() && m.bump_strength.abs() > 1e-6 {
        bitflags |= 1 << 18;
    }
    if m.reflection_enabled {
        bitflags |= 1 << 19;
    }
    if m.bump_mip_falloff {
        bitflags |= 1 << 20;
    }

    let emissive_intensity = if m.emissive_intensity.is_finite() {
        m.emissive_intensity.max(0.0)
    } else {
        1.0
    };
    let reflection_intensity = if m.reflection_intensity.is_finite() {
        m.reflection_intensity.max(0.0)
    } else {
        1.0
    };
    let alpha_test = if m.alpha_test.is_finite() {
        m.alpha_test.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bump_strength = if m.bump_strength.is_finite() {
        m.bump_strength.clamp(-10.0, 10.0)
    } else {
        0.0
    };
    let bump_noise_scale = if m.bump_noise_scale.is_finite() {
        m.bump_noise_scale.clamp(0.01, 1024.0)
    } else {
        4.0
    };
    let env_rotation = if m.env_rotation.is_finite() {
        m.env_rotation
    } else {
        0.0
    };
    let ao_intensity = if m.ao_intensity.is_finite() {
        m.ao_intensity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ao_distance = if m.ao_distance.is_finite() {
        m.ao_distance.max(0.001)
    } else {
        1.0
    };
    let cel_steps = if m.cel_steps.is_finite() {
        m.cel_steps.max(1.0)
    } else {
        4.0
    };
    let cel_smoothness = if m.cel_smoothness.is_finite() {
        m.cel_smoothness.clamp(0.0, 1.0)
    } else {
        0.1
    };
    let cel_specular_steps = if m.cel_specular_steps.is_finite() {
        m.cel_specular_steps.max(1.0)
    } else {
        6.0
    };
    let fresnel_power = if m.fresnel_power.is_finite() {
        m.fresnel_power.max(0.01)
    } else {
        4.0
    };
    let fresnel_mix_strength = if m.fresnel_mix_strength.is_finite() {
        m.fresnel_mix_strength.clamp(0.0, 1.0)
    } else {
        0.7
    };
    let ramp_factor = if m.ramp_factor.is_finite() {
        m.ramp_factor.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let proj_rot = if m.proj_rotation.is_finite() {
        m.proj_rotation
    } else {
        0.0
    };
    let slot_filter = m.material_slot_filter.unwrap_or(u32::MAX);
    let packed_modes = (m.uv_projection & 0xFF) | ((m.ramp_source & 0xFF) << 8);

    ObjectUniforms {
        model: draw.model,
        normal_matrix: draw.normal_matrix,
        base_color_opacity: [m.base_color[0], m.base_color[1], m.base_color[2], m.opacity],
        emissive_intensity: [
            m.emissive[0],
            m.emissive[1],
            m.emissive[2],
            emissive_intensity,
        ],
        pbr_params: [
            m.roughness.clamp(0.04, 1.0),
            m.metalness.clamp(0.0, 1.0),
            m.shininess.max(1.0),
            m.normal_scale.max(0.0),
        ],
        specular_refl: [
            m.specular_color[0],
            m.specular_color[1],
            m.specular_color[2],
            reflection_intensity,
        ],
        uv_transform_a: [
            m.uv_offset[0],
            m.uv_offset[1],
            m.uv_repeat[0],
            m.uv_repeat[1],
        ],
        uv_transform_b: [
            m.uv_center[0],
            m.uv_center[1],
            m.uv_rotation.cos(),
            m.uv_rotation.sin(),
        ],
        extra_params: [alpha_test, bump_strength, bump_noise_scale, env_rotation],
        flags: [bitflags, m.shading as u32, slot_filter, packed_modes],
        ao_color_intensity: [m.ao_color[0], m.ao_color[1], m.ao_color[2], ao_intensity],
        ao_cel_params: [ao_distance, cel_steps, cel_smoothness, cel_specular_steps],
        fresnel_color_power: [
            m.fresnel_color[0],
            m.fresnel_color[1],
            m.fresnel_color[2],
            fresnel_power,
        ],
        fresnel_ramp_proj: [
            fresnel_mix_strength,
            ramp_factor,
            proj_rot.cos(),
            proj_rot.sin(),
        ],
        proj_scale_translate: [
            m.proj_scale[0],
            m.proj_scale[1],
            m.proj_translate[0],
            m.proj_translate[1],
        ],
        env_color_top: [
            m.reflection_env_color_top[0],
            m.reflection_env_color_top[1],
            m.reflection_env_color_top[2],
            0.0,
        ],
        env_color_bottom: [
            m.reflection_env_color_bottom[0],
            m.reflection_env_color_bottom[1],
            m.reflection_env_color_bottom[2],
            0.0,
        ],
        ramp_stops: m.ramp_colors,
    }
}
