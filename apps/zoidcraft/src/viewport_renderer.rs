//! Preview resolution, viewport cameras, and property evaluation helpers.

use super::*;

pub(crate) fn hash_optional_str(opt: Option<&str>) -> u64 {
    let Some(s) = opt else {
        return 0;
    };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    fnv_mix(&mut h, s.as_bytes());
    h.max(1)
}

pub(crate) fn pack_camera_bits(cam: &EditorCameraState) -> [u32; 9] {
    [
        cam.position.x.to_bits(),
        cam.position.y.to_bits(),
        cam.position.z.to_bits(),
        cam.target.x.to_bits(),
        cam.target.y.to_bits(),
        cam.target.z.to_bits(),
        cam.fov_deg.to_bits(),
        cam.near.to_bits(),
        cam.far.to_bits(),
    ]
}

/// Resolves the effective preview resolution divisor from Player+ settings.
///
/// When `exact_effects` is `true` (or Player+ is disabled), returns `1` to force full-resolution
/// effect evaluation without reduced-resolution downsampling; when `false`, allows the selected
/// `preview_quality` and optional `adaptive_quality` divisor optimization.
pub(crate) fn effective_preview_divisor(
    player_plus_enabled: bool,
    preview_quality: ui::layout::PreviewQuality,
    adaptive_quality: bool,
    adaptive_divisor: u32,
    exact_effects: bool,
) -> u32 {
    if !player_plus_enabled || exact_effects {
        return 1;
    }
    let base_div = preview_quality.divisor();
    if adaptive_quality {
        base_div.max(adaptive_divisor.clamp(1, 8))
    } else {
        base_div
    }
}

/// Computes preview texture dimensions in sequence pixels, independent of the viewport layout.
pub(crate) fn compute_preview_render_resolution(
    seq_resolution: [u32; 2],
    divisor: u32,
    max_texture_dimension: u32,
) -> (u32, u32) {
    let div = divisor.max(1);
    let scale = |dimension: u32| {
        let dimension = dimension.max(1);
        (dimension / div)
            .max(dimension.min(64))
            .min(max_texture_dimension.max(1))
    };
    (scale(seq_resolution[0]), scale(seq_resolution[1]))
}

/// Formats a GPU render error into a concise single-line transient UI toast message.
pub(crate) fn format_viewport_render_error_toast(err_msg: &str) -> String {
    let collapsed: String = err_msg.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (prefix, body) = if let Some(rest) = trimmed
        .strip_prefix("shader error:")
        .or_else(|| trimmed.strip_prefix("Shader error:"))
    {
        ("Shader error: ", rest.trim())
    } else if lower.contains("shader") || lower.contains("glsl") || lower.contains("wgsl") {
        ("Shader error: ", trimmed)
    } else {
        ("Viewport render error: ", trimmed)
    };
    const MAX_BODY_CHARS: usize = 160;
    let body_count = body.chars().count();
    if body_count > MAX_BODY_CHARS {
        let truncated: String = body
            .chars()
            .take(MAX_BODY_CHARS.saturating_sub(3))
            .collect();
        format!("{prefix}{truncated}...")
    } else {
        format!("{prefix}{body}")
    }
}

pub(crate) fn selected_single_scene3d_clip_uuid(session: &Session) -> Option<Uuid> {
    if session.selection.clip_ids.len() != 1 {
        return None;
    }
    let clip_id_str = session.selection.clip_ids.first()?;
    let clip_uuid = Uuid::parse_str(clip_id_str).ok()?;
    let is_scene3d = session.active_sequence().video_tracks.iter().any(|track| {
        track.clips.iter().any(|clip| {
            clip.id == clip_uuid && matches!(clip.layer.kind, LayerKind::Scene3D { .. })
        })
    });
    is_scene3d.then_some(clip_uuid)
}

pub(crate) fn is_camera_3d_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "camera"
            | "zoidium:camera-plus/camera"
            | "zoidium:camera-plus/camera_plus"
            | "zoidium:camera-plus/camera-plus"
            | "zoidium:camera_plus/camera"
            | "zoidium:camera_plus/camera_plus"
            | "zoidcraft:camera-plus/camera"
            | "zoidcraft:camera-plus/camera-plus"
    )
}

pub(crate) fn is_camera_plus_3d_kind(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "zoidium:camera-plus/camera"
            | "zoidium:camera-plus/camera_plus"
            | "zoidium:camera-plus/camera-plus"
            | "zoidium:camera_plus/camera"
            | "zoidium:camera_plus/camera_plus"
            | "zoidcraft:camera-plus/camera"
            | "zoidcraft:camera-plus/camera-plus"
    )
}

pub(crate) fn eval_prop_vec3_at(
    prop: Option<&SessionProperty>,
    local_frame: f64,
    fallback: Vec3,
) -> Vec3 {
    let Some(p) = prop else {
        return fallback;
    };
    let read_vec3 = |v: &Value| -> Option<Vec3> {
        let arr = v.as_array()?;
        if arr.len() >= 3 {
            Some(Vec3::new(
                arr[0].as_f64()? as f32,
                arr[1].as_f64()? as f32,
                arr[2].as_f64()? as f32,
            ))
        } else {
            None
        }
    };
    if p.keyframes.is_empty() {
        return read_vec3(&p.default_value).unwrap_or(fallback);
    }
    if p.keyframes.len() == 1 || local_frame <= p.keyframes[0].frame {
        return read_vec3(&p.keyframes[0].value)
            .or_else(|| read_vec3(&p.default_value))
            .unwrap_or(fallback);
    }
    let last = &p.keyframes[p.keyframes.len() - 1];
    if local_frame >= last.frame {
        return read_vec3(&last.value)
            .or_else(|| read_vec3(&p.default_value))
            .unwrap_or(fallback);
    }
    let idx = p
        .keyframes
        .partition_point(|k| k.frame <= local_frame)
        .clamp(1, p.keyframes.len() - 1);
    let k0 = &p.keyframes[idx - 1];
    let k1 = &p.keyframes[idx];
    let v0 = read_vec3(&k0.value).unwrap_or(fallback);
    let v1 = read_vec3(&k1.value).unwrap_or(v0);
    let span = k1.frame - k0.frame;
    if span <= 1e-9 {
        return v0;
    }
    let (mode, easing) = InterpolationMode::from_cm3_tween_code(k1.tween);
    match mode {
        InterpolationMode::Discrete => v0,
        InterpolationMode::Interpolated => {
            let u = ((local_frame - k0.frame) / span).clamp(0.0, 1.0);
            let e = eval_easing(easing, u) as f32;
            v0 + (v1 - v0) * e
        }
        InterpolationMode::Bezier => {
            let eval_ch = |a: f32, b: f32| {
                eval_segment_bezier(
                    BezierSegment {
                        start_frame: k0.frame,
                        start_value: f64::from(a),
                        out_tangent: k0.control_points[1],
                        end_frame: k1.frame,
                        end_value: f64::from(b),
                        in_tangent: k1.control_points[0],
                    },
                    local_frame,
                ) as f32
            };
            Vec3::new(
                eval_ch(v0.x, v1.x),
                eval_ch(v0.y, v1.y),
                eval_ch(v0.z, v1.z),
            )
        }
    }
}

pub(crate) fn eval_euler_order_3d(obj: &SessionObject3D, local_frame: f64) -> GeomEulerOrder {
    let idx = eval_prop_f64(obj.properties.get("rotationOrder"), local_frame, 0.0).round() as i32;
    match idx {
        1 => GeomEulerOrder::XZY,
        2 => GeomEulerOrder::YXZ,
        3 => GeomEulerOrder::YZX,
        4 => GeomEulerOrder::ZXY,
        5 => GeomEulerOrder::ZYX,
        _ => GeomEulerOrder::XYZ,
    }
}

pub(crate) fn compute_session_object_world_matrix(
    objects: &[SessionObject3D],
    object_id: &str,
    local_frame: f64,
    depth: usize,
) -> Mat4 {
    if depth >= 32 {
        return Mat4::IDENTITY;
    }
    let Some(obj) = objects.iter().find(|o| o.id == object_id) else {
        return Mat4::IDENTITY;
    };
    let parent = obj.parent_id.as_deref().map_or(Mat4::IDENTITY, |pid| {
        compute_session_object_world_matrix(objects, pid, local_frame, depth + 1)
    });
    let tf = Transform3D {
        position: eval_prop_vec3_at(obj.properties.get("position"), local_frame, Vec3::ZERO),
        rotation: eval_prop_vec3_at(obj.properties.get("rotation"), local_frame, Vec3::ZERO),
        scale: eval_prop_vec3_at(obj.properties.get("scale"), local_frame, Vec3::ONE),
        euler_order: eval_euler_order_3d(obj, local_frame),
    };
    parent * tf.to_matrix()
}

/// Computes `CameraParams` for a specific 3D scene camera chosen in the viewport Camera Switcher,
/// allowing `ViewportGpuPresenter` to render through `RenderOverrides.editing_camera`.
pub(crate) fn resolve_scene_camera_override_params(
    session: &Session,
    clip_uuid: Uuid,
    active_camera_id: &str,
    frame: f64,
    width: f32,
    height: f32,
) -> Option<CameraParams> {
    let clip_id_str = clip_uuid.to_string();
    let clip: &SessionClip = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip_id_str)?;
    let cam_obj = clip
        .objects_3d
        .iter()
        .find(|o| o.id == active_camera_id && is_camera_3d_kind(&o.kind))?;

    let local_frame = frame - clip.start;
    let w = width.max(1.0);
    let h = height.max(1.0);
    let aspect = (w / h).max(0.01);

    let world = compute_session_object_world_matrix(&clip.objects_3d, &cam_obj.id, local_frame, 0);
    let view = if world.determinant().abs() > 1e-8 {
        world.inverse()
    } else {
        Mat4::IDENTITY
    };
    let view_cols = view.to_cols_array_2d();
    let eye = world.w_axis.truncate().to_array();

    let cam_kind =
        eval_prop_f64(cam_obj.properties.get("camera.kind"), local_frame, 0.0).round() as i32;
    let zoom = (eval_prop_f64(cam_obj.properties.get("zoom"), local_frame, 1.0) as f32).max(1e-4);
    let near = (eval_prop_f64(cam_obj.properties.get("near"), local_frame, 0.1) as f32).max(1e-4);
    let far =
        (eval_prop_f64(cam_obj.properties.get("far"), local_frame, 5000.0) as f32).max(near + 1.0);
    let film_offset_x = cam_obj
        .properties
        .get("filmOffsetX")
        .or_else(|| cam_obj.properties.get("film_offset_x"))
        .map_or(0.0, |p| eval_prop_f64(Some(p), local_frame, 0.0)) as f32;
    let film_offset_y = cam_obj
        .properties
        .get("filmOffsetY")
        .or_else(|| cam_obj.properties.get("film_offset_y"))
        .map_or(0.0, |p| eval_prop_f64(Some(p), local_frame, 0.0)) as f32;

    if cam_kind == 1 {
        return Some(CameraParams::orthographic_film_offset(
            view_cols,
            eye,
            w,
            h,
            zoom,
            film_offset_x,
            film_offset_y,
            near,
            far,
        ));
    }

    let focal_prop = cam_obj
        .properties
        .get("focalLength")
        .or_else(|| cam_obj.properties.get("focal_length"));
    let gate_prop = cam_obj
        .properties
        .get("filmGate")
        .or_else(|| cam_obj.properties.get("film_gate"));
    let focal_length = (eval_prop_f64(focal_prop, local_frame, 35.0) as f32).max(1e-3);
    let film_gate = (eval_prop_f64(gate_prop, local_frame, 36.0) as f32).max(1e-3);
    let uses_film_gate = is_camera_plus_3d_kind(&cam_obj.kind)
        || (film_gate - 36.0).abs() > 1e-4
        || focal_prop.is_some_and(|p| p.animated || p.keyframes.len() > 1)
        || (focal_length - 35.0).abs() > 1e-4;
    let has_film_offset = film_offset_x.abs() > 1e-6 || film_offset_y.abs() > 1e-6;

    if uses_film_gate {
        Some(CameraParams::perspective_film_gate(
            view_cols,
            eye,
            focal_length,
            film_gate,
            aspect,
            zoom,
            film_offset_x,
            film_offset_y,
            near,
            far,
        ))
    } else if has_film_offset {
        let base_fov = (eval_prop_f64(cam_obj.properties.get("fov"), local_frame, 60.0) as f32)
            .clamp(1.0, 179.0);
        let fov_rad = base_fov.to_radians();
        let film_height = film_gate / aspect.max(1.0);
        let equiv_focal = (film_height * 0.5) / (fov_rad * 0.5).tan().max(1e-5);
        Some(CameraParams::perspective_film_gate(
            view_cols,
            eye,
            equiv_focal,
            film_gate,
            aspect,
            zoom,
            film_offset_x,
            film_offset_y,
            near,
            far,
        ))
    } else {
        let base_fov = (eval_prop_f64(cam_obj.properties.get("fov"), local_frame, 60.0) as f32)
            .clamp(1.0, 179.0);
        let fov_rad = base_fov.to_radians();
        let eff_rad = (2.0 * ((fov_rad * 0.5).tan() / zoom).atan())
            .clamp(1.0_f32.to_radians(), 179.0_f32.to_radians());
        let proj = mat4_perspective_rh(eff_rad, aspect, near, far);
        let vp = (Mat4::from_cols_array_2d(&proj) * view).to_cols_array_2d();
        Some(CameraParams {
            view: view_cols,
            proj,
            view_proj: vp,
            eye_position: eye,
        })
    }
}

pub(crate) fn find_non_overlapping_start(
    clips: &[zc_session::SessionClip],
    mut start: f64,
    length: f64,
) -> f64 {
    loop {
        if let Some(blocker) = clips
            .iter()
            .find(|c| c.start < start + length - 1e-6 && start < c.start + c.length - 1e-6)
        {
            start = (blocker.start + blocker.length).ceil();
        } else {
            return start;
        }
    }
}

/// Auto-selects the default `Scene` clip on `V1` (or first `"scene"` clip in the sequence)
/// on fresh blank startup so inspectors are immediately populated instead of blank.
pub(crate) fn auto_select_default_scene_clip(session: &mut Session) {
    let scene_clip_id = session
        .document()
        .video_tracks
        .first()
        .and_then(|v1| v1.clips.iter().find(|c| c.kind == "scene"))
        .or_else(|| {
            session
                .document()
                .video_tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.kind == "scene")
        })
        .map(|c| c.id.clone());
    if let Some(clip_id) = scene_clip_id {
        let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    }
}

pub(crate) fn find_target_property_and_local_frame<'a>(
    session: &'a Session,
    target_id: &str,
    prop_key: &str,
) -> Option<(Option<&'a SessionProperty>, f64)> {
    let global_frame = session.playback.current_frame;
    let doc = session.document();
    if target_id == "sequence" {
        return Some((doc.sequence_properties.get(prop_key), global_frame));
    }
    for track in doc.video_tracks.iter().chain(doc.audio_tracks.iter()) {
        for clip in &track.clips {
            let local_frame = global_frame - clip.start;
            if clip.id == target_id {
                return Some((clip.properties.get(prop_key), local_frame));
            }
            if let Some(obj) = clip.objects_3d.iter().find(|o| o.id == target_id) {
                return Some((obj.properties.get(prop_key), local_frame));
            }
            if let Some(fx) = clip.effects.iter().find(|e| e.id == target_id) {
                return Some((fx.properties.get(prop_key), local_frame));
            }
        }
    }
    None
}

pub(crate) fn eval_prop_alpha_if_rgba(prop: &SessionProperty, local_frame: f64) -> Option<f64> {
    let rgba_alpha = |v: &Value| -> Option<f64> {
        let arr = v.as_array()?;
        if arr.len() == 4 && arr[0].is_number() && arr[1].is_number() && arr[2].is_number() {
            arr[3].as_f64()
        } else {
            None
        }
    };
    if prop.keyframes.is_empty() {
        return rgba_alpha(&prop.default_value);
    }
    if !prop.animated || prop.keyframes.len() == 1 || local_frame <= prop.keyframes[0].frame {
        return rgba_alpha(&prop.keyframes[0].value).or_else(|| rgba_alpha(&prop.default_value));
    }
    let last = &prop.keyframes[prop.keyframes.len() - 1];
    if local_frame >= last.frame {
        return rgba_alpha(&last.value).or_else(|| rgba_alpha(&prop.default_value));
    }
    let idx = prop
        .keyframes
        .partition_point(|k| k.frame <= local_frame)
        .clamp(1, prop.keyframes.len() - 1);
    let k0 = &prop.keyframes[idx - 1];
    let k1 = &prop.keyframes[idx];
    let a0 = rgba_alpha(&k0.value).or_else(|| rgba_alpha(&prop.default_value))?;
    let a1 = rgba_alpha(&k1.value).unwrap_or(a0);
    let span = k1.frame - k0.frame;
    if span <= 1e-9 {
        return Some(a0);
    }
    let (mode, easing) = InterpolationMode::from_cm3_tween_code(k1.tween);
    Some(match mode {
        InterpolationMode::Discrete => a0,
        InterpolationMode::Interpolated => {
            let u = ((local_frame - k0.frame) / span).clamp(0.0, 1.0);
            a0 + (a1 - a0) * eval_easing(easing, u)
        }
        InterpolationMode::Bezier => eval_segment_bezier(
            BezierSegment {
                start_frame: k0.frame,
                start_value: a0,
                out_tangent: k0.control_points[1],
                end_frame: k1.frame,
                end_value: a1,
                in_tangent: k1.control_points[0],
            },
            local_frame,
        ),
    })
}

pub(crate) fn build_eyedropper_command(
    session: &Session,
    target_id: String,
    prop_key: String,
    rgb: [f64; 3],
) -> Command {
    let found = find_target_property_and_local_frame(session, &target_id, &prop_key);
    let (animated, local_frame, value) = match found {
        Some((prop_opt, local_frame)) => {
            let normalized_frame = local_frame.round();
            let animated = prop_opt.is_some_and(|p| p.animated);
            let value = if let Some(alpha) =
                prop_opt.and_then(|p| eval_prop_alpha_if_rgba(p, normalized_frame))
            {
                json!([rgb[0], rgb[1], rgb[2], alpha.clamp(0.0, 1.0)])
            } else {
                json!(rgb)
            };
            (animated, normalized_frame, value)
        }
        None => (false, 0.0, json!(rgb)),
    };
    if animated {
        Command::SetKeyframe {
            target_id,
            property: prop_key,
            frame: local_frame,
            value,
            tween: None,
        }
    } else {
        Command::SetPropertyValue {
            target_id,
            property: prop_key,
            value,
        }
    }
}

// ---------------------------------------------------------------------------
// Hash Helpers
// ---------------------------------------------------------------------------

pub(crate) fn fnv_mix(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

pub(crate) fn fnv_mix_f64(hash: &mut u64, val: f64) {
    fnv_mix(hash, &val.to_bits().to_le_bytes());
}

pub(crate) struct FnvWriter<'a>(pub(crate) &'a mut u64);

impl std::io::Write for FnvWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        fnv_mix(self.0, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Scalar Property Evaluation Helper (Audio Meter & Export Volume/Pan)
// ---------------------------------------------------------------------------

pub(crate) fn eval_prop_f64(
    prop: Option<&SessionProperty>,
    local_frame: f64,
    fallback: f64,
) -> f64 {
    let Some(p) = prop else {
        return fallback;
    };
    if p.keyframes.is_empty() {
        return p.default_value.as_f64().unwrap_or(fallback);
    }
    if p.keyframes.len() == 1 {
        return p.keyframes[0].value.as_f64().unwrap_or(fallback);
    }
    let kfs = &p.keyframes;
    if local_frame <= kfs[0].frame {
        return kfs[0].value.as_f64().unwrap_or(fallback);
    }
    let last = &kfs[kfs.len() - 1];
    if local_frame >= last.frame {
        return last.value.as_f64().unwrap_or(fallback);
    }
    let idx = kfs
        .partition_point(|k| k.frame <= local_frame)
        .clamp(1, kfs.len() - 1);
    let k0 = &kfs[idx - 1];
    let k1 = &kfs[idx];
    let v0 = k0.value.as_f64().unwrap_or(fallback);
    let v1 = k1.value.as_f64().unwrap_or(v0);
    let span = k1.frame - k0.frame;
    if span <= 1e-9 {
        return v0;
    }
    let (mode, easing) = InterpolationMode::from_cm3_tween_code(k1.tween);
    match mode {
        InterpolationMode::Discrete => v0,
        InterpolationMode::Interpolated => {
            let u = ((local_frame - k0.frame) / span).clamp(0.0, 1.0);
            let e = eval_easing(easing, u);
            v0 + (v1 - v0) * e
        }
        InterpolationMode::Bezier => eval_segment_bezier(
            BezierSegment {
                start_frame: k0.frame,
                start_value: v0,
                out_tangent: k0.control_points[1],
                end_frame: k1.frame,
                end_value: v1,
                in_tangent: k1.control_points[0],
            },
            local_frame,
        ),
    }
}

impl ZoidCraftApp {
    /// Records the outcome of a live GPU viewport render pass:
    /// - Clears `last_viewport_render_error` as soon as a frame renders cleanly.
    /// - Logs `tracing::error!` and emits a transient UI error toast ONLY when the error
    ///   message changes (preventing 60Hz stderr flooding on broken GLSL/WGSL shaders).
    pub(crate) fn record_viewport_render_result(&mut self, result: Result<bool, String>) -> bool {
        match result {
            Ok(_) => {
                self.last_viewport_render_error = None;
                false
            }
            Err(err_msg) => {
                if self.last_viewport_render_error.as_deref() != Some(err_msg.as_str()) {
                    self.last_viewport_render_error = Some(err_msg.clone());
                    tracing::error!("viewport GPU render error: {err_msg}");
                    self.show_toast(format_viewport_render_error_toast(&err_msg));
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Makes the preview and the audio mix look at the project again after a change that did not go
    /// through the session's history.
    pub(crate) fn invalidate_project_hash_caches(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.project_changed();
        }
        self.cached_audio_mix_hash = None;
        self.last_audio_peaks_sync_rev = None;
    }

    pub(crate) fn apply_eyedropper_color(
        &mut self,
        target_id: String,
        prop_key: String,
        rgb: [f64; 3],
    ) {
        let cmd = build_eyedropper_command(&self.session, target_id, prop_key, rgb);
        if let Err(err) = self.session.execute(cmd) {
            self.show_toast(format!("Failed to apply sampled color: {err}"));
        } else {
            self.show_toast("Sampled color from viewport");
        }
    }

    pub(crate) fn handle_eyedropper_click(&mut self, ctx: &egui::Context) -> bool {
        let clipped_capture_rect = |canvas: Rect| -> Rect {
            self.last_viewport_rect
                .map_or(canvas, |vp| canvas.intersect(vp))
        };

        if self.eyedropper_swallow_pointer {
            if let Some(canvas_rect) = self.last_canvas_rect {
                let capture_rect = clipped_capture_rect(canvas_rect);
                if capture_rect.width() > 0.0 && capture_rect.height() > 0.0 {
                    Area::new(Id::unique("zc_eyedropper_capture"))
                        .order(Order::Foreground)
                        .fixed_pos(capture_rect.min)
                        .show(ctx, |ui| {
                            let _ = ui.allocate_rect(capture_rect, egui::Sense::click_and_drag());
                        });
                }
            }
            ctx.input_mut(|i| {
                i.events.retain(|ev| {
                    !matches!(
                        ev,
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            ..
                        }
                    )
                });
            });
            if !ctx.input(|i| i.pointer.primary_down()) {
                self.eyedropper_swallow_pointer = false;
            }
            if self.pending_eyedropper.is_none() {
                return false;
            }
        }

        let Some((target_id, prop_key)) = self.pending_eyedropper.clone() else {
            return false;
        };

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.pending_eyedropper = None;
            ctx.input_mut(|i| {
                i.events.retain(|ev| {
                    !matches!(
                        ev,
                        egui::Event::Key {
                            key: Key::Escape,
                            pressed: true,
                            ..
                        }
                    )
                });
            });
            return true;
        }

        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        if let Some(canvas_rect) = self.last_canvas_rect {
            let capture_rect = clipped_capture_rect(canvas_rect);
            if capture_rect.width() > 0.0 && capture_rect.height() > 0.0 {
                Area::new(Id::unique("zc_eyedropper_capture"))
                    .order(Order::Foreground)
                    .fixed_pos(capture_rect.min)
                    .show(ctx, |ui| {
                        let resp = ui.allocate_rect(capture_rect, egui::Sense::click_and_drag());
                        let _ = resp.on_hover_cursor(egui::CursorIcon::Crosshair);
                    });
            }
        }

        let clicked_pos = ctx.input(|i| {
            if i.pointer.primary_pressed() {
                i.pointer.interact_pos()
            } else {
                None
            }
        });

        if let (Some(pos), Some(canvas_rect)) = (clicked_pos, self.last_canvas_rect)
            && clipped_capture_rect(canvas_rect).contains(pos)
        {
            let nx = (pos.x - canvas_rect.left()) / canvas_rect.width().max(1.0);
            let ny = (pos.y - canvas_rect.top()) / canvas_rect.height().max(1.0);
            self.sample_viewport_color((target_id, prop_key), nx, ny);
            self.pending_eyedropper = None;
            self.eyedropper_swallow_pointer = true;
            ctx.input_mut(|i| {
                i.events.retain(|ev| {
                    !matches!(
                        ev,
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            ..
                        }
                    )
                });
            });
        }
        false
    }
}

#[cfg(test)]
mod viewport_renderer_unit_tests {
    use super::*;
    use crate::ui::layout::PreviewQuality;

    #[test]
    fn exact_effects_forces_full_resolution_divisor() {
        assert_eq!(
            effective_preview_divisor(true, PreviewQuality::Quarter, false, 1, false),
            4
        );
        assert_eq!(
            effective_preview_divisor(true, PreviewQuality::Quarter, false, 1, true),
            1
        );
        assert_eq!(
            effective_preview_divisor(true, PreviewQuality::Half, true, 4, false),
            4
        );
        assert_eq!(
            effective_preview_divisor(true, PreviewQuality::Half, true, 4, true),
            1
        );
        assert_eq!(
            effective_preview_divisor(false, PreviewQuality::Eighth, true, 8, false),
            1
        );
    }

    #[test]
    fn selected_single_scene3d_clip_uuid_resolves_inside_active_precomp() {
        let mut session = Session::new();
        let created = session
            .execute(Command::CreateComposition {
                name: "Nested 3D Comp".to_owned(),
                resolution: [1280, 720],
                fps: 30,
                length_frames: 120,
            })
            .expect("create nested composition");
        let comp_id = Uuid::parse_str(
            created
                .get("comp_id")
                .and_then(|v| v.as_str())
                .expect("comp_id string"),
        )
        .expect("comp_id uuid");

        session
            .execute(Command::SetActiveComposition {
                comp_id: Some(comp_id),
            })
            .expect("enter precomp");
        let track_id = session.document().video_tracks[0].id.clone();
        let added = session
            .execute(Command::AddClip {
                track_id,
                kind: "scene".to_owned(),
                name: Some("Nested Scene".to_owned()),
                start: 0.0,
                length: 60.0,
            })
            .expect("add 3D scene clip inside precomp");
        let scene_clip_id = added
            .get("clip_id")
            .and_then(|v| v.as_str())
            .expect("clip_id")
            .to_owned();
        let expected_uuid = Uuid::parse_str(&scene_clip_id).expect("clip uuid");

        let _ = session
            .selection
            .select_clip(scene_clip_id, Some("scene"), false);
        assert_eq!(
            selected_single_scene3d_clip_uuid(&session),
            Some(expected_uuid),
            "Editing Camera must detect selected 3D Scene clips inside the active nested precomp"
        );
    }
}
