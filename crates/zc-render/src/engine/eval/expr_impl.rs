use super::*;

impl ExprContext for EngineExprContext<'_> {
    // Expressions count frames and key times from where the clip started before any split or
    // trim, so `wiggle()`, `random()` and formulas on `frame` do not jump at a cut.
    fn frame(&self) -> f64 {
        self.env.clock_frame()
    }

    fn time(&self) -> f64 {
        self.env.time
    }

    fn property_local_frame(&self, id: &HandleId) -> Option<f64> {
        if id == &self.self_prop_id {
            return Some(self.env.clock_frame());
        }
        let (_, clip_opt, _, _, _) = self.resolve_property_track(id)?;
        Some(match clip_opt {
            Some(c) => (self.env.abs_frame - c.start) + c.cut()[0],
            None => self.env.abs_frame,
        })
    }

    fn fps(&self) -> f64 {
        self.env.fps
    }

    fn value(&self) -> ExprValue {
        property_value_to_expr(self.base_value)
    }

    fn properties(&self) -> BTreeMap<String, ExprValue> {
        self.env.parent_props.clone()
    }

    fn this_property_id(&self) -> Option<HandleId> {
        Some(self.self_prop_id.clone())
    }

    fn this_object_id(&self) -> Option<HandleId> {
        self.env
            .active_object_id
            .map(|id| HandleId::new(format!("obj:{id}")))
    }

    fn this_layer_id(&self) -> Option<HandleId> {
        self.env
            .active_layer_id
            .map(|id| HandleId::new(format!("layer:{id}")))
    }

    fn this_clip_id(&self) -> Option<HandleId> {
        self.env
            .active_clip_id
            .map(|id| HandleId::new(format!("clip:{id}")))
    }

    fn handle_name(&self, id: &HandleId) -> Option<String> {
        let s = id.as_str();
        if s == "seq" {
            return Some(self.env.sequence.name.clone());
        }
        if let Some(u) = s
            .strip_prefix("clip:")
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            return self.find_clip_by_id(u).map(|c| c.name.clone());
        }
        if let Some(u) = s
            .strip_prefix("layer:")
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            return self.find_layer_owner(u).map(|(_, l)| l.name.clone());
        }
        if let Some(u) = s.strip_prefix("obj:").and_then(|v| Uuid::parse_str(v).ok()) {
            return self.find_object_owner(u).map(|(_, _, _, o)| o.name.clone());
        }
        if let Some(u) = s.strip_prefix("fx:").and_then(|v| Uuid::parse_str(v).ok()) {
            return self.find_effect_owner(u).map(|(_, _, _, f)| f.name.clone());
        }
        if let Some(rest) = s.strip_prefix("prop:")
            && let Some((_, prop_name)) = rest.rsplit_once(':')
        {
            return Some(prop_name.to_owned());
        }
        None
    }

    fn parent_of(&self, id: &HandleId, levels: usize) -> Result<Option<HandleRef>, ExprError> {
        if levels == 0 {
            return Ok(None);
        }
        let mut current: Option<HandleRef> = if let Some(rest) = id.as_str().strip_prefix("prop:") {
            if let Some(after) = rest.strip_prefix("obj:") {
                after
                    .split_once(':')
                    .map(|(u, _)| HandleRef::Object(HandleId::new(format!("obj:{u}"))))
            } else if let Some(after) = rest.strip_prefix("fx:") {
                after
                    .split_once(':')
                    .map(|(u, _)| HandleRef::Effect(HandleId::new(format!("fx:{u}"))))
            } else if let Some(after) = rest.strip_prefix("layer:") {
                after
                    .split_once(':')
                    .map(|(u, _)| HandleRef::Layer(HandleId::new(format!("layer:{u}"))))
            } else if let Some(after) = rest.strip_prefix("clip:") {
                after
                    .split_once(':')
                    .map(|(u, _)| HandleRef::Clip(HandleId::new(format!("clip:{u}"))))
            } else {
                None
            }
        } else if let Some(u) = id
            .as_str()
            .strip_prefix("obj:")
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            self.find_object_owner(u).map(|(_, layer, parent_obj, _)| {
                if let Some(po) = parent_obj {
                    HandleRef::Object(HandleId::new(format!("obj:{po}")))
                } else {
                    HandleRef::Layer(HandleId::new(format!("layer:{}", layer.id)))
                }
            })
        } else if let Some(u) = id
            .as_str()
            .strip_prefix("fx:")
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            self.find_effect_owner(u).map(|(_, layer, parent_fx, _)| {
                if let Some(pf) = parent_fx {
                    HandleRef::Effect(HandleId::new(format!("fx:{pf}")))
                } else {
                    HandleRef::Layer(HandleId::new(format!("layer:{}", layer.id)))
                }
            })
        } else if let Some(u) = id
            .as_str()
            .strip_prefix("layer:")
            .and_then(|v| Uuid::parse_str(v).ok())
        {
            self.find_layer_owner(u)
                .map(|(clip, _)| HandleRef::Clip(HandleId::new(format!("clip:{}", clip.id))))
        } else if id.as_str().starts_with("clip:") {
            Some(HandleRef::Sequence)
        } else {
            None
        };

        for _ in 1..levels {
            let Some(ref cur) = current else {
                return Ok(None);
            };
            current = match cur {
                HandleRef::Object(hid)
                | HandleRef::Effect(hid)
                | HandleRef::Layer(hid)
                | HandleRef::Clip(hid)
                | HandleRef::Property(hid) => self.parent_of(hid, 1)?,
                HandleRef::Sequence | HandleRef::Controls | HandleRef::Marker => None,
            };
        }
        Ok(current)
    }

    fn property_value(&self, id: &HandleId) -> Result<ExprValue, ExprError> {
        if id == &self.self_prop_id {
            return Ok(self.value());
        }
        // Special sequence-level properties (`thisComp.property("Resolution")`, etc.)
        if let Some(seq_prop) = id.as_str().strip_prefix("prop:seq:") {
            return match seq_prop.to_ascii_lowercase().as_str() {
                "resolution" => Ok(ExprValue::vec2(
                    f64::from(self.env.sequence_resolution[0]),
                    f64::from(self.env.sequence_resolution[1]),
                )),
                "rate" | "fps" => Ok(ExprValue::Number(self.env.fps)),
                "length" | "duration" => Ok(ExprValue::Number(self.env.sequence.length_frames)),
                _ => Err(ExprError::NotFound(format!(
                    "sequence property '{seq_prop}'"
                ))),
            };
        }

        let key = id.as_str().to_owned();
        if !self.env.expr_stack.borrow_mut().insert(key.clone()) {
            return Err(ExprError::CycleDetected(key));
        }

        let res = if let Some((track, clip_opt, layer_id, obj_id, fx_id)) =
            self.resolve_property_track(id)
        {
            let fps = self.env.fps.max(1.0);
            let target_local_frame =
                clip_opt.map_or(self.env.abs_frame, |c| self.env.abs_frame - c.start);
            let target_time = if let Some(c) = clip_opt {
                eval_track_keyframes_only(&c.time_curve, target_local_frame)
                    .as_f64()
                    .unwrap_or(target_local_frame / fps)
            } else {
                target_local_frame / fps
            };
            let target_env = EvalEnv {
                frame: target_local_frame,
                abs_frame: self.env.abs_frame,
                time: target_time,
                fps,
                active_clip_id: clip_opt.map(|c| c.id),
                cut: clip_opt.map_or([0.0; 2], VideoClip::cut),
                active_layer_id: layer_id,
                active_object_id: obj_id,
                active_effect_id: fx_id,
                active_property_id: Some(key.clone()),
                ..self.env.clone()
            };
            let val = eval_property_track_checked(track, &target_env)?;
            Ok(property_value_to_expr(&val))
        } else {
            Err(ExprError::NotFound(format!("property '{}'", id.as_str())))
        };

        self.env.expr_stack.borrow_mut().remove(&key);
        res
    }

    fn property_value_at_time(&self, id: &HandleId, seconds: f64) -> Result<ExprValue, ExprError> {
        let sample_frame = seconds * self.env.fps;
        if id == &self.self_prop_id {
            // P7 P0-7: Sample grouped multi-channel tracks cleanly without running expressions.
            let raw = eval_track_base_only(self.track, sample_frame - self.env.cut[0]);
            return Ok(property_value_to_expr(&raw));
        }
        if let Some((track, clip, _, _, _)) = self.resolve_property_track(id) {
            let head = clip.map_or(0.0, |c| c.cut()[0]);
            let raw = eval_track_base_only(track, sample_frame - head);
            return Ok(property_value_to_expr(&raw));
        }
        self.property_value(id)
    }

    fn property_velocity(&self, id: &HandleId, at_time: f64) -> Result<ExprValue, ExprError> {
        // P7 P0-7: Zoidium differentiates around `frame / fps` with `dt = 0.01` (`inv_2dt = 50`).
        let dt = 0.01;
        let center_t = if id == &self.self_prop_id && self.env.fps > 0.0 {
            self.frame() / self.env.fps
        } else {
            at_time
        };
        let v_plus = self.property_value_at_time(id, center_t + dt)?;
        let v_minus = self.property_value_at_time(id, center_t - dt)?;
        let inv_2dt = 1.0 / (2.0 * dt);
        match (&v_plus, &v_minus) {
            (ExprValue::Number(a), ExprValue::Number(b)) => {
                Ok(ExprValue::Number((a - b) * inv_2dt))
            }
            (ExprValue::Array(a), ExprValue::Array(b)) => {
                let len = a.len().max(b.len());
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    let va = a.get(i).and_then(ExprValue::as_f64).unwrap_or(0.0);
                    let vb = b.get(i).and_then(ExprValue::as_f64).unwrap_or(0.0);
                    out.push(ExprValue::Number((va - vb) * inv_2dt));
                }
                Ok(ExprValue::Array(out))
            }
            _ => Ok(ExprValue::Number(0.0)),
        }
    }

    fn property_num_keys(&self, id: &HandleId) -> usize {
        if let Some((track, _, _, _, _)) = self.resolve_property_track(id) {
            sorted_unique_key_frames(track).len()
        } else {
            0
        }
    }

    fn property_key(
        &self,
        id: &HandleId,
        index_1based: usize,
    ) -> Result<KeyframeRecord, ExprError> {
        if index_1based >= 1
            && let Some((track, clip, _, _, _)) = self.resolve_property_track(id)
        {
            let head = clip.map_or(0.0, |c| c.cut()[0]);
            let frames = sorted_unique_key_frames(track);
            if let Some(&kf_frame) = frames.get(index_1based - 1) {
                let val = eval_track_base_only(track, kf_frame);
                return Ok(KeyframeRecord {
                    index: index_1based,
                    time: if self.env.fps > 0.0 {
                        (kf_frame + head) / self.env.fps
                    } else {
                        0.0
                    },
                    value: property_value_to_expr(&val),
                });
            }
        }
        Err(ExprError::RangeError(format!(
            "keyframe index {index_1based} out of range on '{}'",
            id.as_str()
        )))
    }

    fn layer(&self, query: &NameOrIndex) -> Result<HandleId, ExprError> {
        match query {
            NameOrIndex::Index(idx) => {
                if *idx >= 1
                    && let Some(track) = self.env.sequence.video_tracks.get((*idx - 1) as usize)
                    && let Some(clip) = track.clips.iter().find(|c| {
                        c.length > 0.0
                            && self.env.abs_frame >= c.start
                            && self.env.abs_frame < c.start + c.length
                    })
                {
                    return Ok(HandleId::new(format!("layer:{}", clip.layer.id)));
                }
                Err(ExprError::NotFound(format!("layer index {idx}")))
            }
            NameOrIndex::Name(name) => {
                for track in &self.env.sequence.video_tracks {
                    for clip in &track.clips {
                        if clip.length > 0.0
                            && self.env.abs_frame >= clip.start
                            && self.env.abs_frame < clip.start + clip.length
                            && (clip.layer.name == *name
                                || clip.name == *name
                                || track.name == *name)
                        {
                            return Ok(HandleId::new(format!("layer:{}", clip.layer.id)));
                        }
                    }
                }
                for track in &self.env.sequence.video_tracks {
                    for clip in &track.clips {
                        if clip.length > 0.0
                            && self.env.abs_frame >= clip.start
                            && self.env.abs_frame < clip.start + clip.length
                            && (clip.layer.name.eq_ignore_ascii_case(name)
                                || clip.name.eq_ignore_ascii_case(name))
                        {
                            return Ok(HandleId::new(format!("layer:{}", clip.layer.id)));
                        }
                    }
                }
                Err(ExprError::NotFound(format!("layer '{name}'")))
            }
        }
    }

    fn effect(&self, owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        fn find_fx<'b>(effects: &'b [EffectInstance], name: &str) -> Option<&'b EffectInstance> {
            for fx in effects {
                if fx.name == name {
                    return Some(fx);
                }
                match &fx.kind {
                    EffectKind::Standard(id) if id == name => return Some(fx),
                    EffectKind::Plugin { effect_id, .. } if effect_id == name => return Some(fx),
                    EffectKind::EffectGroup { children, .. } => {
                        if let Some(found) = find_fx(children, name) {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }
            effects.iter().find(|fx| fx.name.eq_ignore_ascii_case(name))
        }

        let target_layer_id = owner
            .and_then(|h| {
                h.as_str()
                    .strip_prefix("layer:")
                    .and_then(|u| Uuid::parse_str(u).ok())
            })
            .or(self.env.active_layer_id);

        if let Some(owner_h) = owner
            && let Some(u) = owner_h
                .as_str()
                .strip_prefix("fx:")
                .and_then(|v| Uuid::parse_str(v).ok())
            && let Some((_, _, _, parent_fx)) = self.find_effect_owner(u)
            && let EffectKind::EffectGroup { children, .. } = &parent_fx.kind
            && let Some(found) = find_fx(children, name)
        {
            return Ok(HandleId::new(format!("fx:{}", found.id)));
        }

        if let Some(lid) = target_layer_id
            && let Some((_, layer)) = self.find_layer_owner(lid)
            && let Some(found) = find_fx(&layer.effects, name)
        {
            return Ok(HandleId::new(format!("fx:{}", found.id)));
        }
        Err(ExprError::NotFound(format!("effect '{name}'")))
    }

    fn effect_param(&self, effect_id: &HandleId, param: &str) -> Result<HandleId, ExprError> {
        if let Some(u) = effect_id
            .as_str()
            .strip_prefix("fx:")
            .and_then(|v| Uuid::parse_str(v).ok())
            && let Some((_, _, _, fx)) = self.find_effect_owner(u)
            && lookup_effect_property_track(fx, param).is_some()
        {
            return Ok(HandleId::new(format!("prop:fx:{u}:{param}")));
        }
        Err(ExprError::NotFound(format!(
            "effect '{}'.param('{param}')",
            effect_id.as_str()
        )))
    }

    fn object(&self, owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        fn find_obj<'b>(objs: &'b [Object3D], name: &str) -> Option<&'b Object3D> {
            for o in objs {
                if o.name == name {
                    return Some(o);
                }
                if let Object3DKind::Group { children, .. } = &o.kind
                    && let Some(found) = find_obj(children, name)
                {
                    return Some(found);
                }
            }
            for o in objs {
                if o.name.eq_ignore_ascii_case(name) {
                    return Some(o);
                }
                if let Object3DKind::Group { children, .. } = &o.kind
                    && let Some(found) = find_obj(children, name)
                {
                    return Some(found);
                }
            }
            None
        }

        if let Some(owner_h) = owner {
            if let Some(u) = owner_h
                .as_str()
                .strip_prefix("obj:")
                .and_then(|v| Uuid::parse_str(v).ok())
                && let Some((_, _, _, parent_obj)) = self.find_object_owner(u)
                && let Object3DKind::Group { children, .. } = &parent_obj.kind
                && let Some(found) = find_obj(children, name)
            {
                return Ok(HandleId::new(format!("obj:{}", found.id)));
            }
            if let Some(u) = owner_h
                .as_str()
                .strip_prefix("layer:")
                .and_then(|v| Uuid::parse_str(v).ok())
                && let Some((_, layer)) = self.find_layer_owner(u)
                && let LayerKind::Scene3D { objects, .. } = &layer.kind
                && let Some(found) = find_obj(objects, name)
            {
                return Ok(HandleId::new(format!("obj:{}", found.id)));
            }
        }

        if let Some(lid) = self.env.active_layer_id
            && let Some((_, layer)) = self.find_layer_owner(lid)
            && let LayerKind::Scene3D { objects, .. } = &layer.kind
            && let Some(found) = find_obj(objects, name)
        {
            return Ok(HandleId::new(format!("obj:{}", found.id)));
        }
        Err(ExprError::NotFound(format!("object '{name}'")))
    }

    fn property(&self, owner: Option<&HandleId>, name: &str) -> Result<HandleId, ExprError> {
        if let Some(owner_h) = owner {
            let s = owner_h.as_str();
            if s == "seq" {
                return Ok(HandleId::new(format!("prop:seq:{name}")));
            }
            if let Some(u) = s.strip_prefix("obj:").and_then(|v| Uuid::parse_str(v).ok())
                && let Some((_, _, _, obj)) = self.find_object_owner(u)
                && lookup_object_property_track(obj, name).is_some()
            {
                return Ok(HandleId::new(format!("prop:obj:{u}:{name}")));
            }
            if let Some(u) = s.strip_prefix("fx:").and_then(|v| Uuid::parse_str(v).ok())
                && let Some((_, _, _, fx)) = self.find_effect_owner(u)
                && lookup_effect_property_track(fx, name).is_some()
            {
                return Ok(HandleId::new(format!("prop:fx:{u}:{name}")));
            }
            if let Some(u) = s
                .strip_prefix("layer:")
                .and_then(|v| Uuid::parse_str(v).ok())
                && let Some((_, layer)) = self.find_layer_owner(u)
                && lookup_layer_property_track(layer, name).is_some()
            {
                return Ok(HandleId::new(format!("prop:layer:{u}:{name}")));
            }
            if let Some(u) = s
                .strip_prefix("clip:")
                .and_then(|v| Uuid::parse_str(v).ok())
                && self.find_clip_by_id(u).is_some()
                && name.eq_ignore_ascii_case("time")
            {
                return Ok(HandleId::new(format!("prop:clip:{u}:time")));
            }
            return Err(ExprError::NotFound(format!(
                "property '{name}' on '{}'",
                owner_h.as_str()
            )));
        }

        // Unqualified property lookup: try active object -> active effect -> active layer -> active clip.
        if let Some(oid) = self.env.active_object_id
            && let Some((_, _, _, obj)) = self.find_object_owner(oid)
            && lookup_object_property_track(obj, name).is_some()
        {
            return Ok(HandleId::new(format!("prop:obj:{oid}:{name}")));
        }
        if let Some(fid) = self.env.active_effect_id
            && let Some((_, _, _, fx)) = self.find_effect_owner(fid)
            && lookup_effect_property_track(fx, name).is_some()
        {
            return Ok(HandleId::new(format!("prop:fx:{fid}:{name}")));
        }
        if let Some(lid) = self.env.active_layer_id
            && let Some((_, layer)) = self.find_layer_owner(lid)
            && lookup_layer_property_track(layer, name).is_some()
        {
            return Ok(HandleId::new(format!("prop:layer:{lid}:{name}")));
        }
        if let Some(cid) = self.env.active_clip_id
            && name.eq_ignore_ascii_case("time")
        {
            return Ok(HandleId::new(format!("prop:clip:{cid}:time")));
        }
        Err(ExprError::NotFound(format!("property '{name}'")))
    }

    fn prop(&self, path: &str) -> Result<HandleId, ExprError> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(ExprError::NotFound("empty prop path".to_owned()));
        }
        if let Some(rel) = trimmed.strip_prefix("./") {
            return self.property(None, rel);
        }
        if let Some(rel) = trimmed.strip_prefix("../") {
            let cur_owner = self
                .this_object_id()
                .or_else(|| self.this_layer_id())
                .or_else(|| self.this_clip_id());
            if let Some(cur_h) = cur_owner
                && let Ok(Some(parent_ref)) = self.parent_of(&cur_h, 1)
            {
                let parent_id = match parent_ref {
                    HandleRef::Object(h)
                    | HandleRef::Layer(h)
                    | HandleRef::Clip(h)
                    | HandleRef::Effect(h)
                    | HandleRef::Property(h) => Some(h),
                    HandleRef::Sequence => Some(HandleId::new("seq")),
                    HandleRef::Controls | HandleRef::Marker => None,
                };
                return self.property(parent_id.as_ref(), rel);
            }
            return Err(ExprError::NotFound(format!("prop('{path}')")));
        }

        let parts: Vec<&str> = trimmed
            .trim_start_matches('/')
            .split('/')
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(ExprError::NotFound(format!("prop('{path}')")));
        }
        if parts.len() == 1 {
            return self.property(None, parts[0]);
        }
        let mut current = self.layer(&NameOrIndex::Name(parts[0].to_owned()))?;
        for seg in &parts[1..parts.len() - 1] {
            if let Ok(obj_h) = self.object(Some(&current), seg) {
                current = obj_h;
            } else if let Ok(fx_h) = self.effect(Some(&current), seg) {
                current = fx_h;
            } else {
                return Err(ExprError::NotFound(format!(
                    "prop('{path}') segment '{seg}'"
                )));
            }
        }
        self.property(Some(&current), parts[parts.len() - 1])
    }

    fn control(&self, name: &str, stable_id: Option<&str>) -> Result<ExprValue, ExprError> {
        // P7 P0-2: When explicit `stable_id` is given, NEVER fall back to `name`.
        let ctrl_opt = if let Some(sid) = stable_id {
            self.env
                .sequence
                .controls
                .iter()
                .find(|c| c.id == sid)
                .or_else(|| {
                    self.env
                        .project
                        .sequence
                        .controls
                        .iter()
                        .find(|c| c.id == sid)
                })
        } else {
            self.env
                .sequence
                .controls
                .iter()
                .find(|c| c.name == name)
                .or_else(|| {
                    self.env
                        .project
                        .sequence
                        .controls
                        .iter()
                        .find(|c| c.name == name)
                })
        };

        if let Some(ctrl) = ctrl_opt {
            if let Some(cached) = self.env.controls.borrow().get(&ctrl.id).cloned() {
                return Ok(cached);
            }
            // Lazy evaluation with cycle detection (supports forward references between controls).
            let cycle_key = format!("ctrl:{}", ctrl.id);
            if !self.env.expr_stack.borrow_mut().insert(cycle_key.clone()) {
                return Err(ExprError::CycleDetected(cycle_key));
            }
            let empty_props = BTreeMap::new();
            let ctrl_env = EvalEnv {
                frame: self.env.abs_frame,
                abs_frame: self.env.abs_frame,
                time: self.env.abs_frame / self.env.fps.max(1.0),
                fps: self.env.fps.max(1.0),
                sequence_resolution: self.env.sequence_resolution,
                project: self.env.project,
                sequence: self.env.sequence,
                plugins: self.env.plugins,
                controls: self.env.controls,
                parent_props: &empty_props,
                active_clip_id: None,
                active_layer_id: None,
                active_object_id: None,
                active_effect_id: None,
                active_property_id: Some(cycle_key.clone()),
                expr_stack: self.env.expr_stack,
                cut: [0.0; 2],
            };
            let evaluated = eval_sequence_control_value(ctrl, &ctrl_env);
            self.env.expr_stack.borrow_mut().remove(&cycle_key);
            if let Ok(val) = &evaluated {
                let mut map = self.env.controls.borrow_mut();
                map.insert(ctrl.id.clone(), val.clone());
                map.insert(ctrl.name.clone(), val.clone());
            }
            return evaluated;
        }

        // Fallback to pre-populated cache map (for unit tests injecting synthetic controls).
        if let Some(sid) = stable_id {
            return self
                .env
                .controls
                .borrow()
                .get(sid)
                .cloned()
                .ok_or_else(|| ExprError::NotFound(format!("control '{name}' (id '{sid}')")));
        }
        self.env
            .controls
            .borrow()
            .get(name)
            .cloned()
            .ok_or_else(|| ExprError::NotFound(format!("control '{name}'")))
    }

    fn sequence_markers(&self) -> Vec<(f64, String)> {
        let fps = self.env.fps.max(1.0);
        self.env
            .sequence
            .markers
            .iter()
            .map(|marker| (marker.frame / fps, marker.label.clone()))
            .collect()
    }

    fn to_world(&self, owner: Option<&HandleId>, local: [f64; 3]) -> Result<[f64; 3], ExprError> {
        let (world_mat, _, _, _) = self.resolve_target_world_matrix(owner)?;
        let p = world_mat.transform_point3(Vec3::new(
            local[0] as f32,
            local[1] as f32,
            local[2] as f32,
        ));
        Ok([f64::from(p.x), f64::from(p.y), f64::from(p.z)])
    }

    fn from_world(&self, owner: Option<&HandleId>, world: [f64; 3]) -> Result<[f64; 3], ExprError> {
        let (world_mat, _, _, _) = self.resolve_target_world_matrix(owner)?;
        if world_mat.determinant().abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "Expression cannot invert a zero-scale transform".to_owned(),
            ));
        }
        let p = world_mat.inverse().transform_point3(Vec3::new(
            world[0] as f32,
            world[1] as f32,
            world[2] as f32,
        ));
        Ok([f64::from(p.x), f64::from(p.y), f64::from(p.z)])
    }

    fn world_position(&self, owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        let (world_mat, _, _, _) = self.resolve_target_world_matrix(owner)?;
        let p = world_mat.w_axis.truncate();
        Ok([f64::from(p.x), f64::from(p.y), f64::from(p.z)])
    }

    fn world_rotation(&self, owner: Option<&HandleId>) -> Result<[f64; 3], ExprError> {
        let (world_mat, _, _, _) = self.resolve_target_world_matrix(owner)?;
        let e = mat4_to_euler(world_mat, GeomEulerOrder::XYZ);
        Ok([f64::from(e.x), f64::from(e.y), f64::from(e.z)])
    }

    fn to_screen(&self, owner: Option<&HandleId>, local: [f64; 3]) -> Result<[f64; 3], ExprError> {
        let (world_mat, clip, layer, _) = self.resolve_target_world_matrix(owner)?;
        let (view, proj_gl) = self.resolve_scene_camera_gl(clip, layer)?;
        let world_p = world_mat.transform_point3(Vec3::new(
            local[0] as f32,
            local[1] as f32,
            local[2] as f32,
        ));
        let clip_v = proj_gl * (view * world_p.extend(1.0));
        if clip_v.w.abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "toScreen() singular camera projection".to_owned(),
            ));
        }
        let ndc = clip_v.truncate() / clip_v.w;
        let res_w = self.env.sequence_resolution[0].max(1) as f32;
        let res_h = self.env.sequence_resolution[1].max(1) as f32;
        let px = (ndc.x + 1.0) * res_w * 0.5;
        let py = (1.0 - ndc.y) * res_h * 0.5;

        // Apply scene layer's 2D transform in sequence pixels (matching `world.js:154-155`).
        let layer_env = EvalEnv {
            frame: self.env.abs_frame - clip.start,
            abs_frame: self.env.abs_frame,
            active_clip_id: Some(clip.id),
            cut: clip.cut(),
            active_layer_id: Some(layer.id),
            active_object_id: None,
            active_effect_id: None,
            active_property_id: None,
            ..self.env.clone()
        };
        let lpos = eval_vec2(&layer.position, &layer_env);
        let lscale = eval_vec2(&layer.scale, &layer_env);
        let lrot = eval_f32(&layer.rotation, &layer_env);
        let layer_mat = Mat4::from_scale_rotation_translation(
            Vec3::new(lscale[0], lscale[1], 1.0),
            Quat::from_rotation_z(lrot),
            Vec3::new(lpos[0], lpos[1], 0.0),
        );
        let lp = layer_mat.transform_point3(Vec3::new(px - res_w * 0.5, res_h * 0.5 - py, 0.0));
        Ok([
            f64::from(lp.x + res_w * 0.5),
            f64::from(res_h * 0.5 - lp.y),
            f64::from(ndc.z),
        ])
    }

    fn from_screen(
        &self,
        owner: Option<&HandleId>,
        screen: [f64; 3],
    ) -> Result<[f64; 3], ExprError> {
        let (world_mat, clip, layer, _) = self.resolve_target_world_matrix(owner)?;
        if world_mat.determinant().abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "Expression cannot invert a zero-scale transform".to_owned(),
            ));
        }
        let (view, proj_gl) = self.resolve_scene_camera_gl(clip, layer)?;
        let res_w = self.env.sequence_resolution[0].max(1) as f32;
        let res_h = self.env.sequence_resolution[1].max(1) as f32;

        let layer_env = EvalEnv {
            frame: self.env.abs_frame - clip.start,
            abs_frame: self.env.abs_frame,
            active_clip_id: Some(clip.id),
            cut: clip.cut(),
            active_layer_id: Some(layer.id),
            active_object_id: None,
            active_effect_id: None,
            active_property_id: None,
            ..self.env.clone()
        };
        let lpos = eval_vec2(&layer.position, &layer_env);
        let lscale = eval_vec2(&layer.scale, &layer_env);
        let lrot = eval_f32(&layer.rotation, &layer_env);
        let layer_mat = Mat4::from_scale_rotation_translation(
            Vec3::new(lscale[0], lscale[1], 1.0),
            Quat::from_rotation_z(lrot),
            Vec3::new(lpos[0], lpos[1], 0.0),
        );
        if layer_mat.determinant().abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "Expression cannot invert a zero-scale layer".to_owned(),
            ));
        }
        let un_layer = layer_mat.inverse().transform_point3(Vec3::new(
            screen[0] as f32 - res_w * 0.5,
            res_h * 0.5 - screen[1] as f32,
            0.0,
        ));
        let sx = un_layer.x + res_w * 0.5;
        let sy = res_h * 0.5 - un_layer.y;
        let ndc = Vec4::new(
            sx * 2.0 / res_w - 1.0,
            1.0 - sy * 2.0 / res_h,
            screen[2] as f32,
            1.0,
        );
        let vp = proj_gl * view;
        if vp.determinant().abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "fromScreen() singular camera matrix".to_owned(),
            ));
        }
        let world_h = vp.inverse() * ndc;
        if world_h.w.abs() < 1e-12 {
            return Err(ExprError::RuntimeError(
                "fromScreen() singular unproject".to_owned(),
            ));
        }
        let world_p = world_h.truncate() / world_h.w;
        let local_p = world_mat.inverse().transform_point3(world_p);
        Ok([
            f64::from(local_p.x),
            f64::from(local_p.y),
            f64::from(local_p.z),
        ])
    }
}
