use super::*;

// ---------------------------------------------------------------------------
// PropertyTrack Evaluation (`zc-anim` + `zc-expr` + `zc-plugin`)
// ---------------------------------------------------------------------------

pub(crate) type ResolvedPropertyTrack<'a> = (
    &'a PropertyTrack,
    Option<&'a VideoClip>,
    Option<Uuid>,
    Option<Uuid>,
    Option<Uuid>,
);

pub(crate) struct EngineExprContext<'a> {
    pub(crate) env: &'a EvalEnv<'a>,
    pub(crate) track: &'a PropertyTrack,
    pub(crate) base_value: &'a PropertyValue,
    pub(crate) self_prop_id: HandleId,
}

impl<'a> EngineExprContext<'a> {
    pub(crate) fn find_clip_by_id(&self, clip_id: Uuid) -> Option<&'a VideoClip> {
        for track in &self.env.sequence.video_tracks {
            if let Some(clip) = track.clips.iter().find(|c| c.id == clip_id) {
                return Some(clip);
            }
        }
        None
    }

    pub(crate) fn find_layer_owner(&self, layer_id: Uuid) -> Option<(&'a VideoClip, &'a Layer)> {
        fn find_in_layer(layer: &Layer, target: Uuid) -> Option<&Layer> {
            if layer.id == target {
                return Some(layer);
            }
            if let LayerKind::Composite { layers } = &layer.kind {
                for child in layers {
                    if let Some(found) = find_in_layer(child, target) {
                        return Some(found);
                    }
                }
            }
            None
        }
        for track in &self.env.sequence.video_tracks {
            for clip in &track.clips {
                if let Some(layer) = find_in_layer(&clip.layer, layer_id) {
                    return Some((clip, layer));
                }
            }
        }
        None
    }

    pub(crate) fn find_object_owner(
        &self,
        obj_id: Uuid,
    ) -> Option<(&'a VideoClip, &'a Layer, Option<Uuid>, &'a Object3D)> {
        fn walk_objs(
            objs: &[Object3D],
            parent_id: Option<Uuid>,
            target: Uuid,
        ) -> Option<(Option<Uuid>, &Object3D)> {
            for o in objs {
                if o.id == target {
                    return Some((parent_id, o));
                }
                if let Object3DKind::Group { children, .. } = &o.kind
                    && let Some(found) = walk_objs(children, Some(o.id), target)
                {
                    return Some(found);
                }
            }
            None
        }
        fn walk_layer(layer: &Layer, target: Uuid) -> Option<(&Layer, Option<Uuid>, &Object3D)> {
            match &layer.kind {
                LayerKind::Scene3D { objects, .. } => {
                    walk_objs(objects, None, target).map(|(p, o)| (layer, p, o))
                }
                LayerKind::Composite { layers } => {
                    layers.iter().find_map(|child| walk_layer(child, target))
                }
                _ => None,
            }
        }
        for track in &self.env.sequence.video_tracks {
            for clip in &track.clips {
                if let Some((layer, parent_obj, obj)) = walk_layer(&clip.layer, obj_id) {
                    return Some((clip, layer, parent_obj, obj));
                }
            }
        }
        None
    }

    pub(crate) fn find_effect_owner(
        &self,
        fx_id: Uuid,
    ) -> Option<(&'a VideoClip, &'a Layer, Option<Uuid>, &'a EffectInstance)> {
        fn walk_fx(
            effects: &[EffectInstance],
            parent_fx: Option<Uuid>,
            target: Uuid,
        ) -> Option<(Option<Uuid>, &EffectInstance)> {
            for fx in effects {
                if fx.id == target {
                    return Some((parent_fx, fx));
                }
                if let EffectKind::EffectGroup { children, .. } = &fx.kind
                    && let Some(found) = walk_fx(children, Some(fx.id), target)
                {
                    return Some(found);
                }
            }
            None
        }
        fn walk_layer(
            layer: &Layer,
            target: Uuid,
        ) -> Option<(&Layer, Option<Uuid>, &EffectInstance)> {
            if let Some((p, fx)) = walk_fx(&layer.effects, None, target) {
                return Some((layer, p, fx));
            }
            if let LayerKind::Composite { layers } = &layer.kind {
                for child in layers {
                    if let Some(found) = walk_layer(child, target) {
                        return Some(found);
                    }
                }
            }
            None
        }
        for track in &self.env.sequence.video_tracks {
            for clip in &track.clips {
                if let Some((layer, parent_fx, fx)) = walk_layer(&clip.layer, fx_id) {
                    return Some((clip, layer, parent_fx, fx));
                }
            }
        }
        None
    }

    pub(crate) fn resolve_property_track(
        &self,
        id: &HandleId,
    ) -> Option<ResolvedPropertyTrack<'a>> {
        if id == &self.self_prop_id {
            let clip = self
                .env
                .active_clip_id
                .and_then(|cid| self.find_clip_by_id(cid));
            return Some((
                self.track,
                clip,
                self.env.active_layer_id,
                self.env.active_object_id,
                self.env.active_effect_id,
            ));
        }
        let s = id.as_str();
        let rest = s.strip_prefix("prop:")?;
        if let Some(after) = rest.strip_prefix("clip:") {
            let (uuid_str, prop_name) = after.split_once(':')?;
            let clip_id = Uuid::parse_str(uuid_str).ok()?;
            let clip = self.find_clip_by_id(clip_id)?;
            if prop_name.eq_ignore_ascii_case("time") {
                return Some((
                    &clip.time_curve,
                    Some(clip),
                    Some(clip.layer.id),
                    None,
                    None,
                ));
            }
            return None;
        }
        if let Some(after) = rest.strip_prefix("layer:") {
            let (uuid_str, prop_name) = after.split_once(':')?;
            let layer_id = Uuid::parse_str(uuid_str).ok()?;
            let (clip, layer) = self.find_layer_owner(layer_id)?;
            let track = lookup_layer_property_track(layer, prop_name)?;
            return Some((track, Some(clip), Some(layer.id), None, None));
        }
        if let Some(after) = rest.strip_prefix("obj:") {
            let (uuid_str, prop_name) = after.split_once(':')?;
            let obj_id = Uuid::parse_str(uuid_str).ok()?;
            let (clip, layer, _, obj) = self.find_object_owner(obj_id)?;
            let track = lookup_object_property_track(obj, prop_name)?;
            return Some((track, Some(clip), Some(layer.id), Some(obj.id), None));
        }
        if let Some(after) = rest.strip_prefix("fx:") {
            let (uuid_str, prop_name) = after.split_once(':')?;
            let fx_id = Uuid::parse_str(uuid_str).ok()?;
            let (clip, layer, _, fx) = self.find_effect_owner(fx_id)?;
            let track = lookup_effect_property_track(fx, prop_name)?;
            return Some((track, Some(clip), Some(layer.id), None, Some(fx.id)));
        }
        None
    }

    pub(crate) fn resolve_target_world_matrix(
        &self,
        owner: Option<&HandleId>,
    ) -> Result<(Mat4, &'a VideoClip, &'a Layer, Option<Uuid>), ExprError> {
        let target_obj_id = if let Some(h) = owner {
            if let Some(u) = h
                .as_str()
                .strip_prefix("obj:")
                .and_then(|s| Uuid::parse_str(s).ok())
            {
                Some(u)
            } else {
                self.env.active_object_id
            }
        } else {
            self.env.active_object_id
        };
        if let Some(obj_id) = target_obj_id
            && let Some((clip, layer, _, _)) = self.find_object_owner(obj_id)
            && let LayerKind::Scene3D { objects, .. } = &layer.kind
        {
            let cycle_key = format!("world:{obj_id}");
            if !self.env.expr_stack.borrow_mut().insert(cycle_key.clone()) {
                return Err(ExprError::CycleDetected(cycle_key));
            }
            let local_frame = self.env.abs_frame - clip.start;
            let fps = self.env.fps.max(1.0);
            let scene_env = EvalEnv {
                frame: local_frame,
                abs_frame: self.env.abs_frame,
                time: (local_frame + clip.cut()[0]) / fps,
                fps,
                active_clip_id: Some(clip.id),
                cut: clip.cut(),
                active_layer_id: Some(layer.id),
                active_object_id: None,
                active_effect_id: None,
                active_property_id: None,
                ..self.env.clone()
            };
            let graph = evaluate_scene_graph_3d(objects, Mat4::IDENTITY, &scene_env);
            self.env.expr_stack.borrow_mut().remove(&cycle_key);
            if let Some(&idx) = graph.by_uuid.get(&obj_id) {
                return Ok((graph.nodes[idx].world_mat, clip, layer, Some(obj_id)));
            }
        }
        // Fallback: find active layer or first 3D scene in sequence.
        if let Some(layer_id) = self.env.active_layer_id
            && let Some((clip, layer)) = self.find_layer_owner(layer_id)
        {
            return Ok((Mat4::IDENTITY, clip, layer, None));
        }
        for track in &self.env.sequence.video_tracks {
            for clip in &track.clips {
                if clip.length > 0.0
                    && self.env.abs_frame >= clip.start
                    && self.env.abs_frame < clip.start + clip.length
                    && matches!(clip.layer.kind, LayerKind::Scene3D { .. })
                {
                    return Ok((Mat4::IDENTITY, clip, &clip.layer, None));
                }
            }
        }
        Err(ExprError::RuntimeError(
            "Expression could not find a 3D scene".to_owned(),
        ))
    }

    pub(crate) fn resolve_scene_camera_gl(
        &self,
        clip: &'a VideoClip,
        layer: &'a Layer,
    ) -> Result<(Mat4, Mat4), ExprError> {
        let LayerKind::Scene3D { objects, .. } = &layer.kind else {
            return Err(ExprError::RuntimeError(
                "toScreen()/fromScreen() requires a 3D scene camera".to_owned(),
            ));
        };
        let cycle_key = format!("cam:{}", layer.id);
        if !self.env.expr_stack.borrow_mut().insert(cycle_key.clone()) {
            return Err(ExprError::CycleDetected(cycle_key));
        }
        let local_frame = self.env.abs_frame - clip.start;
        let fps = self.env.fps.max(1.0);
        let scene_env = EvalEnv {
            frame: local_frame,
            abs_frame: self.env.abs_frame,
            time: (local_frame + clip.cut()[0]) / fps,
            fps,
            active_clip_id: Some(clip.id),
            cut: clip.cut(),
            active_layer_id: Some(layer.id),
            active_object_id: None,
            active_effect_id: None,
            active_property_id: None,
            ..self.env.clone()
        };
        let graph = evaluate_scene_graph_3d(objects, Mat4::IDENTITY, &scene_env);
        let mut cam_out: Option<(Mat4, Mat4)> = None;
        let res_w = self.env.sequence_resolution[0].max(1) as f32;
        let res_h = self.env.sequence_resolution[1].max(1) as f32;
        let aspect = res_w / res_h;

        for node in &graph.nodes {
            if !node.render_enabled {
                continue;
            }
            if let Object3DKind::Camera(cam) = &node.obj.kind {
                let obj_env = scene_env.with_object(node.obj.id);
                let node_env = obj_env.with_parent_props(&node.parent_props);
                let parent_mat = node
                    .parent
                    .map_or(Mat4::IDENTITY, |p| graph.nodes[p].world_mat);
                let params = build_camera_params_from_node(
                    cam,
                    node.obj,
                    parent_mat,
                    node.local_pos,
                    node.local_rot,
                    node.local_scale,
                    node.euler_order,
                    &node_env,
                    [res_w, res_h],
                );
                let view = Mat4::from_cols_array_2d(&params.view);
                let zoom = if node_env.plugins.is_enabled("camera-plus") {
                    eval_f32(&cam.zoom, &node_env).max(1e-4)
                } else {
                    1.0
                };
                let near = (cam.near as f32).max(1e-4);
                let far = (cam.far as f32).max(near + 1.0);
                // GL NDC depth [-1, +1] matching Zoidium `world.js:5-14`.
                let proj_gl = match cam.kind {
                    CameraKind::Perspective => {
                        let eff_fov = eval_camera_effective_fov_deg(cam, aspect, &node_env);
                        zc_geom::CameraProjection::Perspective {
                            fov_deg: eff_fov,
                            aspect,
                            near,
                            far,
                        }
                        .to_gl_matrix()
                    }
                    CameraKind::Orthographic => {
                        let half_h = (0.05 * res_h) / zoom;
                        let half_w = half_h * aspect;
                        zc_geom::CameraProjection::Orthographic {
                            left: -half_w,
                            right: half_w,
                            top: half_h,
                            bottom: -half_h,
                            near,
                            far,
                        }
                        .to_gl_matrix()
                    }
                };
                cam_out = Some((view, proj_gl));
                break;
            }
        }
        self.env.expr_stack.borrow_mut().remove(&cycle_key);
        cam_out.ok_or_else(|| {
            ExprError::RuntimeError("Expression could not find a rendering camera".to_owned())
        })
    }
}
