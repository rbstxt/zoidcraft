//! Editing model shared by layer masks and Shape+ paths.
//!
//! Both store a Bezier path as a flat `[x, y, inX, inY, outX, outY]` array per vertex, either
//! static, keyframed as whole arrays, or keyframed per number (Zoidium `objects`). Every edit
//! goes through [`EditablePath`], so all three forms follow the same rules and undo steps.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};
use zc_anim::{BezierSegment, EasingKind, InterpolationMode, eval_easing, eval_segment_bezier};
use zc_project::{
    LayerKind, LayerMask, MaskMode, PropertyKeyframe, PropertyTrack, PropertyValue, Uuid,
    VideoClip, parse_path_track_json, serialize_path_track_json,
};
use zc_render::shape_plus::{
    MAT_IDENTITY, MAX_SHAPE_PLUS_VERTICES, Mat2D, group_matrix, mat_inv, mat_mul, mat_transform_pt,
    mat_transform_vec, shape_plus_group_matrix,
};

use crate::{Command, Session, SessionClip, SessionError, TrackKind, eval_session_property_at};

/// Masks a layer renders; further masks would silently have no effect.
pub const MAX_LAYER_MASKS: usize = 32;

const NUMBERS_PER_VERTEX: usize = 6;
const SAME_FRAME: f64 = 1e-3;
const NEW_SHAPE_LAYER_FRAMES: f64 = 180.0;

/// Which path on a clip is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathTarget {
    ShapePlus { item_id: String },
    LayerMask { mask_id: String },
}

/// One vertex; both handles are relative to `point`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PathVertex {
    pub point: [f64; 2],
    pub in_h: [f64; 2],
    pub out_h: [f64; 2],
}

impl PathVertex {
    #[must_use]
    pub const fn corner(point: [f64; 2]) -> Self {
        Self {
            point,
            in_h: [0.0, 0.0],
            out_h: [0.0, 0.0],
        }
    }

    #[must_use]
    pub fn transformed(&self, m: Mat2D) -> Self {
        Self {
            point: mat_transform_pt(self.point, m),
            in_h: mat_transform_vec(self.in_h, m),
            out_h: mat_transform_vec(self.out_h, m),
        }
    }
}

/// A mask or Shape+ path loaded for editing; write it back with [`Session::store_path`].
#[derive(Debug, Clone, PartialEq)]
pub struct EditablePath {
    pub name: String,
    pub track: PropertyTrack,
    pub closed: bool,
    pub locked: bool,
    pub vertex_ids: Vec<String>,
    /// `corner`, `smooth`, `symmetric` or `independent`, one per vertex.
    pub vertex_modes: Vec<String>,
}

fn refuse(message: impl Into<String>) -> SessionError {
    SessionError::InvalidOperation(message.into())
}

fn has_expression(track: &PropertyTrack) -> bool {
    track
        .expression
        .as_deref()
        .is_some_and(|e| !e.trim().is_empty())
}

fn numbers(value: &PropertyValue) -> Vec<f64> {
    match value {
        PropertyValue::Json(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0))
            .collect(),
        _ => Vec::new(),
    }
}

fn array_value(numbers: &[f64]) -> PropertyValue {
    PropertyValue::Json(json!(numbers))
}

fn to_vertices(numbers: &[f64]) -> Vec<PathVertex> {
    numbers
        .as_chunks::<NUMBERS_PER_VERTEX>()
        .0
        .iter()
        .take(MAX_SHAPE_PLUS_VERTICES)
        .map(|n| PathVertex {
            point: [n[0], n[1]],
            in_h: [n[2], n[3]],
            out_h: [n[4], n[5]],
        })
        .collect()
}

/// Flattens vertices into the stored number order.
#[must_use]
pub fn flatten_path_vertices(vertices: &[PathVertex]) -> Vec<f64> {
    vertices
        .iter()
        .flat_map(|v| {
            [
                v.point[0], v.point[1], v.in_h[0], v.in_h[1], v.out_h[0], v.out_h[1],
            ]
        })
        .collect()
}

/// Interpolates between the keys around `frame`; the arriving key holds the easing (CM3).
fn eval_keys<T>(
    keys: &[PropertyKeyframe],
    frame: f64,
    read: impl Fn(&PropertyValue) -> T,
    mix: impl Fn(T, T, &dyn Fn(f64, f64) -> f64) -> T,
) -> Option<T> {
    let before = keys
        .iter()
        .filter(|k| k.frame <= frame)
        .max_by(|a, b| a.frame.total_cmp(&b.frame));
    let after = keys
        .iter()
        .filter(|k| k.frame > frame)
        .min_by(|a, b| a.frame.total_cmp(&b.frame));
    let (k0, k1) = match (before, after) {
        (Some(k0), Some(k1)) => (k0, k1),
        (Some(only), None) | (None, Some(only)) => return Some(read(&only.value)),
        (None, None) => return None,
    };
    let (mode, easing) = InterpolationMode::from_cm3_tween_code(k1.tween as u16);
    let eased = eval_easing(easing, (frame - k0.frame) / (k1.frame - k0.frame));
    let blend = |a: f64, b: f64| match mode {
        InterpolationMode::Discrete => a,
        InterpolationMode::Interpolated => a + (b - a) * eased,
        InterpolationMode::Bezier => eval_segment_bezier(
            BezierSegment {
                start_frame: k0.frame,
                start_value: a,
                out_tangent: k0.control_points[1],
                end_frame: k1.frame,
                end_value: b,
                in_tangent: k1.control_points[0],
            },
            frame,
        ),
    };
    Some(mix(read(&k0.value), read(&k1.value), &blend))
}

fn eval_channel(channel: &PropertyTrack, frame: f64) -> f64 {
    let read = |v: &PropertyValue| v.as_f64().unwrap_or(0.0);
    eval_keys(&channel.keyframes, frame, read, |a, b, blend| blend(a, b))
        .unwrap_or_else(|| read(&channel.value))
}

fn eval_numbers(track: &PropertyTrack, frame: f64) -> Vec<f64> {
    if !track.channels.is_empty() {
        return track
            .channels
            .iter()
            .map(|c| eval_channel(c, frame))
            .collect();
    }
    eval_keys(&track.keyframes, frame, numbers, |a, b, blend| {
        a.into_iter().zip(b).map(|(a, b)| blend(a, b)).collect()
    })
    .unwrap_or_else(|| numbers(&track.value))
}

/// Path vertices of `track` at clip-local `frame`.
#[must_use]
pub fn eval_path_vertices(track: &PropertyTrack, frame: f64) -> Vec<PathVertex> {
    to_vertices(&eval_numbers(track, frame))
}

/// Whether path edits add keyframes.
#[must_use]
pub fn path_is_animated(track: &PropertyTrack) -> bool {
    let live = |t: &PropertyTrack| t.keyframes.len() > 1 || (t.animated && !t.keyframes.is_empty());
    live(track) || track.channels.iter().any(live)
}

/// Clip-local frames that hold a path keyframe, ascending; empty for static paths.
#[must_use]
pub fn path_key_frames(track: &PropertyTrack) -> Vec<f64> {
    if !path_is_animated(track) {
        return Vec::new();
    }
    let mut frames: Vec<f64> = std::iter::once(track)
        .chain(&track.channels)
        .filter(|t| t.keyframes.len() > 1 || t.animated)
        .flat_map(|t| t.keyframes.iter().map(|k| k.frame))
        .collect();
    frames.sort_by(f64::total_cmp);
    frames.dedup_by(|a, b| (*a - *b).abs() < SAME_FRAME);
    frames
}

fn is_linear(key: &PropertyKeyframe) -> bool {
    InterpolationMode::from_cm3_tween_code(key.tween as u16)
        == (InterpolationMode::Interpolated, EasingKind::Linear)
}

fn is_hold(key: &PropertyKeyframe) -> bool {
    key.tween & 0xFF == 0
}

/// Merges per-number channels into whole-path keyframes when that keeps the motion identical.
fn group_channels(track: &mut PropertyTrack) -> Result<(), SessionError> {
    if track.channels.is_empty() {
        return Ok(());
    }
    if track.channels.iter().any(has_expression) {
        return Err(refuse("Path is driven by an expression"));
    }
    let moving: Vec<&PropertyTrack> = track
        .channels
        .iter()
        .filter(|c| c.keyframes.len() > 1)
        .collect();
    let all_move = moving.len() == track.channels.len();
    let (frames, template): (Vec<f64>, Option<&[PropertyKeyframe]>) = match moving.first() {
        None => (path_key_frames(track), None),
        Some(lead) => {
            let same_timing = moving.iter().all(|c| {
                c.keyframes.len() == lead.keyframes.len()
                    && c.keyframes.iter().zip(&lead.keyframes).all(|(a, b)| {
                        (a.frame - b.frame).abs() < SAME_FRAME
                            && a.tween == b.tween
                            && a.control_points == b.control_points
                    })
            });
            let bends_still_numbers = !all_move
                && lead
                    .keyframes
                    .iter()
                    .any(|k| k.is_bezier && k.control_points.iter().any(|cp| cp[1] != 0.0));
            if same_timing && !bends_still_numbers {
                (
                    lead.keyframes.iter().map(|k| k.frame).collect(),
                    Some(&lead.keyframes),
                )
            } else {
                let mut keys = moving.iter().flat_map(|c| &c.keyframes);
                if !(keys.clone().all(is_linear) || keys.all(is_hold)) {
                    return Err(refuse(
                        "Path numbers use different easing. Match their keyframes in the Graph Editor first",
                    ));
                }
                (path_key_frames(track), None)
            }
        }
    };
    let hold = moving
        .first()
        .and_then(|c| c.keyframes.first())
        .is_some_and(is_hold);
    let mut keyframes: Vec<PropertyKeyframe> = frames
        .iter()
        .enumerate()
        .map(|(i, &frame)| {
            let mut key = template.and_then(|keys| keys.get(i)).map_or_else(
                || PropertyKeyframe::linear(frame, PropertyValue::Number(0.0)),
                Clone::clone,
            );
            if template.is_none() && hold {
                key.tween = 0;
                key.easing_index = 0;
            }
            key.value = array_value(&eval_numbers(track, frame));
            key
        })
        .collect();
    keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    track.value = array_value(&eval_numbers(track, frames.first().copied().unwrap_or(0.0)));
    track.animated = !keyframes.is_empty();
    track.keyframes = keyframes;
    track.channels.clear();
    Ok(())
}

impl EditablePath {
    fn new(
        name: String,
        track: PropertyTrack,
        closed: bool,
        locked: bool,
        mut vertex_ids: Vec<String>,
        mode_of: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let first = path_key_frames(&track).first().copied().unwrap_or(0.0);
        let vertices = eval_path_vertices(&track, first);
        vertex_ids.truncate(vertices.len());
        while vertex_ids.len() < vertices.len() {
            vertex_ids.push(unused_vertex_id(&vertex_ids));
        }
        let vertex_modes = vertex_ids
            .iter()
            .zip(&vertices)
            .map(|(id, v)| {
                mode_of(id).unwrap_or_else(|| {
                    let bent = [v.in_h, v.out_h].iter().any(|h| h[0].hypot(h[1]) > 1e-4);
                    if bent { "smooth" } else { "corner" }.to_owned()
                })
            })
            .collect();
        Self {
            name,
            track,
            closed,
            locked,
            vertex_ids,
            vertex_modes,
        }
    }

    #[must_use]
    pub fn from_mask(mask: &LayerMask) -> Self {
        Self::new(
            mask.name.clone(),
            mask.path.clone(),
            mask.closed,
            mask.locked,
            mask.vertex_ids.clone(),
            |id| mask.vertex_modes.get(id).cloned(),
        )
    }

    /// Reads a Shape+ `path` item.
    #[must_use]
    pub fn from_shape_item(item: &Value) -> Self {
        let props = item.get("properties");
        let prop = |key: &str| props.and_then(|p| p.get(key));
        let ids = item
            .get("vertexIds")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let modes = item.get("vertexModes");
        Self::new(
            zc_render::shape_plus::eval_prop_str(prop("name"), 0.0, "Path"),
            prop("path").map_or_else(
                || PropertyTrack::constant(array_value(&[])),
                parse_path_track_json,
            ),
            zc_render::shape_plus::eval_prop_f64(prop("closed"), 0.0, 1.0, None) >= 0.5,
            false,
            ids,
            |id| {
                modes
                    .and_then(|m| m.get(id))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            },
        )
    }

    fn write_shape_item(&self, item: &mut Value) {
        let Some(item) = item.as_object_mut() else {
            return;
        };
        item.insert("vertexIds".to_owned(), json!(self.vertex_ids));
        item.insert("vertexModes".to_owned(), json!(self.modes_by_id()));
        let props = item
            .entry("properties".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        let Some(props) = props.as_object_mut() else {
            return;
        };
        let was_closed =
            zc_render::shape_plus::eval_prop_f64(props.get("closed"), 0.0, 1.0, None) >= 0.5;
        if was_closed != self.closed || !props.contains_key("closed") {
            props.insert("closed".to_owned(), json!(i32::from(self.closed)));
        }
        let is_plain = self.track.channels.is_empty()
            && !path_is_animated(&self.track)
            && !has_expression(&self.track);
        let path = if is_plain {
            json!(eval_numbers(&self.track, 0.0))
        } else {
            serialize_path_track_json(&self.track)
        };
        props.insert("path".to_owned(), path);
    }

    fn modes_by_id(&self) -> BTreeMap<String, String> {
        self.vertex_ids
            .iter()
            .cloned()
            .zip(self.vertex_modes.iter().cloned())
            .collect()
    }

    #[must_use]
    pub fn vertices_at(&self, frame: f64) -> Vec<PathVertex> {
        eval_path_vertices(&self.track, frame)
    }

    fn make_editable(&mut self) -> Result<(), SessionError> {
        if self.locked {
            return Err(refuse(format!("\"{}\" is locked", self.name)));
        }
        if has_expression(&self.track) {
            return Err(refuse("Path is driven by an expression"));
        }
        group_channels(&mut self.track)
    }

    /// Moves vertices without adding or removing any. Animated paths get a key at `frame`.
    pub fn set_vertices(
        &mut self,
        frame: f64,
        vertices: &[PathVertex],
    ) -> Result<(), SessionError> {
        self.make_editable()?;
        let value = array_value(&flatten_path_vertices(vertices));
        if path_is_animated(&self.track) {
            self.put_key(frame, value);
        } else {
            self.track.keyframes.clear();
            self.track.animated = false;
            self.track.value = value;
        }
        Ok(())
    }

    fn put_key(&mut self, frame: f64, value: PropertyValue) {
        let keys = &mut self.track.keyframes;
        if let Some(key) = keys
            .iter_mut()
            .find(|k| (k.frame - frame).abs() < SAME_FRAME)
        {
            key.value = value;
            return;
        }
        let at = keys.partition_point(|k| k.frame < frame);
        // Splitting a segment keeps its easing; a Bezier curve has no meaningful half.
        let tween = keys
            .get(at)
            .or_else(|| keys.last())
            .filter(|k| !k.is_bezier)
            .map_or(1, |k| k.tween);
        let plain = PropertyKeyframe::linear(frame, value);
        keys.insert(
            at,
            PropertyKeyframe::from_cm3_tween(
                frame,
                plain.value,
                tween,
                plain.control_points,
                plain.continuous_tangent,
            ),
        );
    }

    /// Applies one edit to every key, so all keys keep the same vertices.
    fn edit_every_key(&mut self, edit: impl Fn(&mut Vec<PathVertex>)) -> Result<(), SessionError> {
        self.make_editable()?;
        let apply = |value: &mut PropertyValue| {
            let mut vertices = to_vertices(&numbers(value));
            edit(&mut vertices);
            *value = array_value(&flatten_path_vertices(&vertices));
        };
        apply(&mut self.track.value);
        self.track
            .keyframes
            .iter_mut()
            .for_each(|k| apply(&mut k.value));
        Ok(())
    }

    /// Inserts a vertex at `t` on the segment starting at `segment` without changing the curve.
    pub fn insert_on_segment(&mut self, segment: usize, t: f64) -> Result<usize, SessionError> {
        let count = self.vertex_ids.len();
        self.check_room()?;
        if segment >= count || (!self.closed && segment + 1 >= count) {
            return Err(SessionError::InvalidArgument(format!(
                "path has no segment {segment}"
            )));
        }
        self.edit_every_key(|vertices| {
            let next = (segment + 1) % vertices.len().max(1);
            if let (Some(a), Some(b)) = (vertices.get(segment), vertices.get(next)) {
                let (a, middle, b) = split_segment(a, b, t);
                // A one-vertex loop starts and ends on the same vertex.
                if next == segment {
                    vertices[segment].in_h = b.in_h;
                    vertices[segment].out_h = a.out_h;
                } else {
                    vertices[segment] = a;
                    vertices[next] = b;
                }
                vertices.insert(segment + 1, middle);
            }
        })?;
        self.vertex_ids
            .insert(segment + 1, unused_vertex_id(&self.vertex_ids));
        self.vertex_modes.insert(segment + 1, "smooth".to_owned());
        Ok(segment + 1)
    }

    /// Adds a vertex after the last one (on every key).
    pub fn append(&mut self, vertex: PathVertex, mode: &str) -> Result<usize, SessionError> {
        self.check_room()?;
        self.edit_every_key(|vertices| vertices.push(vertex))?;
        self.vertex_ids.push(unused_vertex_id(&self.vertex_ids));
        self.vertex_modes.push(mode.to_owned());
        Ok(self.vertex_ids.len() - 1)
    }

    fn check_room(&self) -> Result<(), SessionError> {
        if self.vertex_ids.len() >= MAX_SHAPE_PLUS_VERTICES {
            return Err(refuse(format!(
                "A path holds up to {MAX_SHAPE_PLUS_VERTICES} vertices"
            )));
        }
        Ok(())
    }

    /// Removes vertices from every key. The caller removes the path when none are left.
    pub fn delete_vertices(&mut self, remove: &BTreeSet<usize>) -> Result<(), SessionError> {
        fn drop_at<T>(items: &mut Vec<T>, remove: &BTreeSet<usize>) {
            let mut index = 0;
            items.retain(|_| {
                index += 1;
                !remove.contains(&(index - 1))
            });
        }
        self.edit_every_key(|vertices| drop_at(vertices, remove))?;
        drop_at(&mut self.vertex_ids, remove);
        drop_at(&mut self.vertex_modes, remove);
        Ok(())
    }

    /// Reverses the drawing direction. A closed path keeps its first vertex.
    pub fn reverse(&mut self) -> Result<(), SessionError> {
        let keep_first = usize::from(self.closed && !self.vertex_ids.is_empty());
        self.edit_every_key(|vertices| {
            vertices.reverse();
            let len = vertices.len();
            vertices.rotate_right(keep_first.min(len));
            for v in vertices {
                std::mem::swap(&mut v.in_h, &mut v.out_h);
            }
        })?;
        self.vertex_ids.reverse();
        self.vertex_ids.rotate_right(keep_first);
        self.vertex_modes.reverse();
        self.vertex_modes.rotate_right(keep_first);
        Ok(())
    }

    /// Makes `index` the first vertex, which Trim Paths and path text start from.
    pub fn set_first_vertex(&mut self, index: usize) -> Result<(), SessionError> {
        if index >= self.vertex_ids.len() {
            return Err(SessionError::InvalidArgument(format!(
                "path has no vertex {index}"
            )));
        }
        if self.closed {
            self.edit_every_key(|vertices| {
                if index < vertices.len() {
                    vertices.rotate_left(index);
                }
            })?;
            self.vertex_ids.rotate_left(index);
            self.vertex_modes.rotate_left(index);
            Ok(())
        } else if index == 0 {
            Ok(())
        } else if index + 1 == self.vertex_ids.len() {
            self.reverse()
        } else {
            Err(refuse("An open path starts at one of its ends"))
        }
    }

    pub fn transform(&mut self, m: Mat2D) -> Result<(), SessionError> {
        self.edit_every_key(|vertices| {
            for v in vertices {
                *v = v.transformed(m);
            }
        })
    }

    #[must_use]
    pub fn has_key_at(&self, frame: f64) -> bool {
        path_key_frames(&self.track)
            .iter()
            .any(|f| (f - frame).abs() < SAME_FRAME)
    }

    /// Turns Mask Path / Path animation on (with a key at `frame`) or off (keeping that pose).
    pub fn set_animated(&mut self, animated: bool, frame: f64) -> Result<(), SessionError> {
        self.make_editable()?;
        if animated == path_is_animated(&self.track) {
            return Ok(());
        }
        let value = array_value(&eval_numbers(&self.track, frame));
        self.track.value = value.clone();
        self.track.animated = animated;
        self.track.keyframes = if animated {
            vec![PropertyKeyframe::linear(frame, value)]
        } else {
            Vec::new()
        };
        Ok(())
    }

    /// Adds a key at `frame`, or removes the one there. Removing the last key ends the animation.
    pub fn toggle_key(&mut self, frame: f64) -> Result<(), SessionError> {
        if !path_is_animated(&self.track) {
            return self.set_animated(true, frame);
        }
        if self.has_key_at(frame) {
            if path_key_frames(&self.track).len() == 1 {
                return self.set_animated(false, frame);
            }
            return self.remove_key(frame);
        }
        self.make_editable()?;
        let value = array_value(&eval_numbers(&self.track, frame));
        self.put_key(frame, value);
        Ok(())
    }

    /// Removes the key at `frame`; the only key of a path stays.
    pub fn remove_key(&mut self, frame: f64) -> Result<(), SessionError> {
        self.make_editable()?;
        if self.track.keyframes.len() < 2 {
            return Err(refuse(
                "The only path keyframe stays. Turn off the stopwatch to end the animation",
            ));
        }
        self.track
            .keyframes
            .retain(|k| (k.frame - frame).abs() >= SAME_FRAME);
        Ok(())
    }

    /// Moves the key at `from` to the free frame `to`.
    pub fn move_key(&mut self, from: f64, to: f64) -> Result<(), SessionError> {
        self.make_editable()?;
        if (from - to).abs() < SAME_FRAME {
            return Ok(());
        }
        if self.has_key_at(to) {
            return Err(refuse(format!("Frame {to} already has a path keyframe")));
        }
        let key = self
            .track
            .keyframes
            .iter_mut()
            .find(|k| (k.frame - from).abs() < SAME_FRAME)
            .ok_or_else(|| SessionError::NotFound(format!("path keyframe at frame {from}")))?;
        key.frame = to;
        self.track
            .keyframes
            .sort_by(|a, b| a.frame.total_cmp(&b.frame));
        Ok(())
    }
}

fn unused_vertex_id(taken: &[String]) -> String {
    (taken.len() + 1..)
        .map(|n| format!("v{n}"))
        .find(|id| !taken.contains(id))
        .unwrap_or_default()
}

/// Exact De Casteljau split at `t`: the updated start, the new vertex, and the updated end.
#[must_use]
pub fn split_segment(
    a: &PathVertex,
    b: &PathVertex,
    t: f64,
) -> (PathVertex, PathVertex, PathVertex) {
    let t = t.clamp(0.01, 0.99);
    let mix = |p: [f64; 2], q: [f64; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
    let sub = |p: [f64; 2], q: [f64; 2]| [p[0] - q[0], p[1] - q[1]];
    let add = |p: [f64; 2], q: [f64; 2]| [p[0] + q[0], p[1] + q[1]];
    let (p1, p2) = (add(a.point, a.out_h), add(b.point, b.in_h));
    let (q0, q1, q2) = (mix(a.point, p1), mix(p1, p2), mix(p2, b.point));
    let (r0, r1) = (mix(q0, q1), mix(q1, q2));
    let s = mix(r0, r1);
    (
        PathVertex {
            out_h: sub(q0, a.point),
            ..*a
        },
        PathVertex {
            point: s,
            in_h: sub(r0, s),
            out_h: sub(r1, s),
        },
        PathVertex {
            in_h: sub(q2, b.point),
            ..*b
        },
    )
}

/// Calls `visit` for every enabled Shape+ `path` item with the group transform above it.
pub fn visit_shape_paths<'a>(
    payload: &'a Value,
    frame: f64,
    visit: &mut dyn FnMut(&'a Value, Mat2D),
) {
    fn walk<'a>(
        items: &'a [Value],
        frame: f64,
        parent: Mat2D,
        visit: &mut dyn FnMut(&'a Value, Mat2D),
    ) {
        for item in items {
            let enabled = item.get("properties").and_then(|p| p.get("enabled"));
            if zc_render::shape_plus::eval_prop_f64(enabled, frame, 1.0, None) < 0.5 {
                continue;
            }
            match item.get("kind").and_then(Value::as_str) {
                Some("group") => {
                    if let Some(children) = item.get("contents").and_then(Value::as_array) {
                        let m = mat_mul(parent, shape_plus_group_matrix(item, frame, None));
                        walk(children, frame, m, visit);
                    }
                }
                Some("path") => visit(item, parent),
                _ => {}
            }
        }
    }
    if let Some(items) = payload.get("contents").and_then(Value::as_array) {
        walk(items, frame, MAT_IDENTITY, visit);
    }
}

fn find_item_mut<'a>(items: &'a mut [Value], id: &str) -> Option<&'a mut Value> {
    let index = items.iter().position(|item| {
        item.get("id").and_then(Value::as_str) == Some(id)
            || item
                .get("contents")
                .and_then(Value::as_array)
                .is_some_and(|c| contains_item(c, id))
    })?;
    if items[index].get("id").and_then(Value::as_str) == Some(id) {
        return items.get_mut(index);
    }
    find_item_mut(items[index].get_mut("contents")?.as_array_mut()?, id)
}

fn contains_item(items: &[Value], id: &str) -> bool {
    items.iter().any(|item| {
        item.get("id").and_then(Value::as_str) == Some(id)
            || item
                .get("contents")
                .and_then(Value::as_array)
                .is_some_and(|c| contains_item(c, id))
    })
}

fn shape_plus_payload(clip: &VideoClip) -> Option<&Value> {
    match &clip.layer.kind {
        LayerKind::Plugin {
            plugin_type,
            payload,
        } if plugin_type.contains("shape-plus") => Some(payload),
        _ => None,
    }
}

/// Outline colour for the mask at `index`, as `#rrggbb`.
#[must_use]
pub fn mask_outline_color(index: usize) -> &'static str {
    const COLORS: [&str; 6] = [
        "#58a6ff", "#f59e0b", "#34d399", "#f472b6", "#a78bfa", "#fb7185",
    ];
    COLORS[index % COLORS.len()]
}

/// A mask with default settings around `path`, coloured and named for position `index`.
#[must_use]
pub fn new_layer_mask(index: usize, path: &EditablePath) -> LayerMask {
    LayerMask {
        id: String::new(),
        name: if path.name.is_empty() {
            format!("Mask {}", index + 1)
        } else {
            path.name.clone()
        },
        enabled: true,
        mode: MaskMode::Add,
        invert: false,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        closed: path.closed,
        locked: false,
        outline_color: mask_outline_color(index).to_owned(),
        vertex_ids: path.vertex_ids.clone(),
        vertex_modes: path.modes_by_id(),
        path: path.track.clone(),
        preserved: BTreeMap::new(),
    }
}

/// A new, unnamed static path.
#[must_use]
pub fn new_path(vertices: &[PathVertex], modes: Vec<String>, closed: bool) -> EditablePath {
    EditablePath {
        name: String::new(),
        track: PropertyTrack::constant(array_value(&flatten_path_vertices(vertices))),
        closed,
        locked: false,
        vertex_ids: (1..=vertices.len()).map(|i| format!("v{i}")).collect(),
        vertex_modes: modes,
    }
}

impl Session {
    fn project_clip(&self, clip_id: Uuid) -> Option<&VideoClip> {
        self.active_sequence()
            .video_tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == clip_id)
    }

    fn document_clip(&self, clip_id: Uuid) -> Option<&SessionClip> {
        let (kind, track, clip) = self.document.find_clip_location(&clip_id.to_string())?;
        (kind == TrackKind::Video).then(|| &self.document.video_tracks[track].clips[clip])
    }

    /// Runs `edit` as one undo step, rolling everything back when it fails.
    fn as_one_step<T>(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Self) -> Result<T, SessionError>,
    ) -> Result<T, SessionError> {
        if self.history.is_in_transaction() {
            return edit(self);
        }
        self.begin_transaction(label)?;
        match edit(self) {
            Ok(out) => {
                self.commit_transaction(true)?;
                Ok(out)
            }
            Err(err) => {
                self.cancel_transaction()?;
                Err(err)
            }
        }
    }

    /// Loads a mask or Shape+ path for editing.
    #[must_use]
    pub fn editable_path(&self, clip_id: Uuid, target: &PathTarget) -> Option<EditablePath> {
        let clip = self.project_clip(clip_id)?;
        match target {
            PathTarget::LayerMask { mask_id } => self
                .active_sequence()
                .layer_masks
                .get(&clip.layer.id)?
                .iter()
                .find(|m| m.id == *mask_id)
                .map(EditablePath::from_mask),
            PathTarget::ShapePlus { item_id } => {
                let mut found = None;
                visit_shape_paths(shape_plus_payload(clip)?, 0.0, &mut |item, _| {
                    if item.get("id").and_then(Value::as_str) == Some(item_id) {
                        found = Some(EditablePath::from_shape_item(item));
                    }
                });
                found
            }
        }
    }

    /// Writes an edited path back (one undo step outside a transaction).
    pub fn store_path(
        &mut self,
        clip_id: Uuid,
        target: &PathTarget,
        path: &EditablePath,
    ) -> Result<(), SessionError> {
        let clip = self
            .project_clip(clip_id)
            .ok_or_else(|| SessionError::NotFound(format!("video clip '{clip_id}'")))?;
        let command = match target {
            PathTarget::LayerMask { mask_id } => {
                let mut mask = self
                    .active_sequence()
                    .layer_masks
                    .get(&clip.layer.id)
                    .and_then(|masks| masks.iter().find(|m| m.id == *mask_id))
                    .cloned()
                    .ok_or_else(|| SessionError::NotFound(format!("mask '{mask_id}'")))?;
                mask.path = path.track.clone();
                mask.closed = path.closed;
                mask.vertex_ids.clone_from(&path.vertex_ids);
                mask.vertex_modes = path.modes_by_id();
                Command::UpdateLayerMask {
                    clip_id,
                    mask_id: mask_id.clone(),
                    mask,
                }
            }
            PathTarget::ShapePlus { item_id } => {
                let mut payload = shape_plus_payload(clip).cloned().unwrap_or(Value::Null);
                let item = payload
                    .get_mut("contents")
                    .and_then(Value::as_array_mut)
                    .and_then(|items| find_item_mut(items, item_id))
                    .ok_or_else(|| SessionError::NotFound(format!("Shape+ path '{item_id}'")))?;
                path.write_shape_item(item);
                Command::UpdateShapePlusPayload { clip_id, payload }
            }
        };
        self.execute(command).map(|_| ())
    }

    /// Loads a path, applies `edit`, and stores it.
    pub fn edit_path<T>(
        &mut self,
        clip_id: Uuid,
        target: &PathTarget,
        edit: impl FnOnce(&mut EditablePath) -> Result<T, SessionError>,
    ) -> Result<T, SessionError> {
        let mut path = self
            .editable_path(clip_id, target)
            .ok_or_else(|| SessionError::NotFound("path".to_owned()))?;
        let out = edit(&mut path)?;
        self.store_path(clip_id, target, &path)?;
        Ok(out)
    }

    /// Adds `path` to a clip: as a path in a new painted group on Shape+ layers, else as a mask.
    pub fn add_path(
        &mut self,
        clip_id: Uuid,
        path: &EditablePath,
        fill: bool,
    ) -> Result<PathTarget, SessionError> {
        let clip = self
            .project_clip(clip_id)
            .ok_or_else(|| SessionError::NotFound(format!("video clip '{clip_id}'")))?;
        let Some(payload) = shape_plus_payload(clip) else {
            let index = self
                .active_sequence()
                .layer_masks
                .get(&clip.layer.id)
                .map_or(0, Vec::len);
            let out = self.execute(Command::AddLayerMask {
                clip_id,
                mask: new_layer_mask(index, path),
            })?;
            return Ok(PathTarget::LayerMask {
                mask_id: out["mask_id"].as_str().unwrap_or_default().to_owned(),
            });
        };
        let mut payload = payload.clone();
        let mut next_id = zc_render::shape_plus::parse_shape_plus_document(&payload)
            .next_id
            .max(payload.get("nextId").and_then(Value::as_u64).unwrap_or(1));
        let mut take_id = || {
            next_id += 1;
            format!("s{}", next_id - 1)
        };
        let item_id = take_id();
        let mut item = json!({
            "id": item_id,
            "kind": "path",
            "properties": {
                "name": if path.name.is_empty() { "Path" } else { &path.name },
                "enabled": 1
            }
        });
        path.write_shape_item(&mut item);
        let mut contents = vec![item];
        if fill {
            contents.push(json!({
                "id": take_id(),
                "kind": "fill",
                "properties": {
                    "name": "Fill", "enabled": 1, "color": [0.95, 0.95, 0.98], "opacity": 0.85,
                    "fillRule": "nonzero", "composite": "below"
                }
            }));
        }
        contents.push(json!({
            "id": take_id(),
            "kind": "stroke",
            "properties": {
                "name": "Stroke", "enabled": 1, "color": [1.0, 1.0, 1.0], "opacity": 1.0,
                "width": 2.0, "cap": "round", "join": "round", "miterLimit": 4.0,
                "composite": "below"
            }
        }));
        let group = json!({
            "id": take_id(),
            "kind": "group",
            "properties": {
                "name": if path.name.is_empty() { "Drawn Path" } else { &path.name },
                "enabled": 1, "anchor": [0.0, 0.0], "position": [0.0, 0.0],
                "scale": [1.0, 1.0], "rotation": 0.0, "opacity": 1.0
            },
            "contents": contents
        });
        if !payload.is_object() {
            payload = json!({ "schemaVersion": 1, "renderVersion": 1 });
        }
        payload["nextId"] = json!(next_id);
        match payload.get_mut("contents").and_then(Value::as_array_mut) {
            Some(items) => items.push(group),
            None => payload["contents"] = json!([group]),
        }
        self.execute(Command::UpdateShapePlusPayload { clip_id, payload })?;
        Ok(PathTarget::ShapePlus { item_id })
    }

    /// Adds an empty Shape+ layer at the playhead on a new top track and selects it.
    pub fn add_empty_shape_layer(&mut self) -> Result<Uuid, SessionError> {
        self.as_one_step("Add Shape+ Layer", |s| {
            let start = s.playback.current_frame.round().max(0.0);
            let track = s.execute(Command::AddVideoTrack { name: None })?;
            let kind = "zoidium:shape-plus/shape-layer";
            let clip = s.execute(Command::AddClip {
                track_id: track["track_id"].as_str().unwrap_or_default().to_owned(),
                kind: kind.to_owned(),
                name: Some("Shape+".to_owned()),
                start,
                length: NEW_SHAPE_LAYER_FRAMES,
            })?;
            let id = clip["clip_id"].as_str().unwrap_or_default();
            let clip_id = Uuid::parse_str(id)
                .map_err(|e| SessionError::InvalidArgument(format!("clip id '{id}': {e}")))?;
            s.execute(Command::UpdateShapePlusPayload {
                clip_id,
                payload: json!({
                    "schemaVersion": 1, "renderVersion": 1, "nextId": 1, "contents": []
                }),
            })?;
            s.selection.select_clip(id, Some(kind), false)?;
            Ok(clip_id)
        })
    }

    /// Removes a mask, or a Shape+ path together with the group it leaves unpainted.
    pub fn remove_path(&mut self, clip_id: Uuid, target: &PathTarget) -> Result<(), SessionError> {
        let command = match target {
            PathTarget::LayerMask { mask_id } => Command::RemoveLayerMask {
                clip_id,
                mask_id: mask_id.clone(),
            },
            PathTarget::ShapePlus { item_id } => {
                let mut payload = self
                    .project_clip(clip_id)
                    .and_then(shape_plus_payload)
                    .cloned()
                    .ok_or_else(|| SessionError::NotFound(format!("Shape+ layer '{clip_id}'")))?;
                let id = single_path_group(&payload, item_id).unwrap_or_else(|| item_id.clone());
                if !zc_render::shape_plus::remove_shape_plus_item(&mut payload, &id)
                    .map_err(|e| refuse(e.to_string()))?
                {
                    return Err(SessionError::NotFound(format!("Shape+ path '{item_id}'")));
                }
                Command::UpdateShapePlusPayload { clip_id, payload }
            }
        };
        self.execute(command).map(|_| ())
    }

    /// Matrix from a path's own space to centred, y-up composition space at the playhead.
    fn path_to_composition(&self, clip_id: Uuid, target: &PathTarget) -> Option<Mat2D> {
        let doc_clip = self.document_clip(clip_id)?;
        let frame = self.playback.current_frame - doc_clip.start;
        let local = match target {
            PathTarget::LayerMask { .. } => self.mask_to_layer(),
            PathTarget::ShapePlus { item_id } => {
                let mut group = None;
                let payload = shape_plus_payload(self.project_clip(clip_id)?)?;
                visit_shape_paths(payload, frame, &mut |item, m| {
                    if item.get("id").and_then(Value::as_str) == Some(item_id) {
                        group = Some(m);
                    }
                });
                group?
            }
        };
        Some(mat_mul(layer_matrix(doc_clip, frame), local))
    }

    /// Mask space (pixels, top-left, y down) to layer space (centred, y up).
    fn mask_to_layer(&self) -> Mat2D {
        let [w, h] = self.document.resolution.map(f64::from);
        [1.0, 0.0, 0.0, -1.0, -w * 0.5, h * 0.5]
    }

    /// Clips a path can be converted to at the playhead, topmost first: Shape+ layers for a
    /// mask, other visual layers for a Shape+ path. Locked and hidden tracks are left out.
    #[must_use]
    pub fn path_conversion_targets(&self, source: &PathTarget) -> Vec<(Uuid, String)> {
        let wants_shape = matches!(source, PathTarget::LayerMask { .. });
        let frame = self.playback.current_frame;
        self.document
            .video_tracks
            .iter()
            .rev()
            .filter(|t| t.enabled && !t.locked)
            .flat_map(|t| &t.clips)
            .filter(|c| {
                frame >= c.start
                    && frame < c.start + c.length
                    && c.kind.contains("shape-plus") == wants_shape
                    && !c.kind.contains("camera-plus")
            })
            .filter_map(|c| Some((Uuid::parse_str(&c.id).ok()?, c.name.clone())))
            .collect()
    }

    /// Moves a mask to a Shape+ layer or a Shape+ path to another layer's masks, keeping its
    /// place in the picture and its animation. A mask without `dest` gets a new Shape+ layer.
    pub fn convert_path(
        &mut self,
        clip_id: Uuid,
        target: &PathTarget,
        dest: Option<Uuid>,
    ) -> Result<(Uuid, PathTarget), SessionError> {
        let missing = || SessionError::NotFound("path".to_owned());
        let mut path = self.editable_path(clip_id, target).ok_or_else(missing)?;
        let to_comp = self
            .path_to_composition(clip_id, target)
            .ok_or_else(missing)?;
        let source_start = self.document_clip(clip_id).ok_or_else(missing)?.start;
        self.as_one_step("Convert Path", |s| {
            let to_shape = matches!(target, PathTarget::LayerMask { .. });
            let dest = match dest {
                Some(dest) => dest,
                None if to_shape => s.add_empty_shape_layer()?,
                None => return Err(refuse("Choose the layer that gets the mask")),
            };
            let clip = s.document_clip(dest).ok_or_else(missing)?;
            let (start, frame) = (clip.start, s.playback.current_frame - clip.start);
            let mut from_dest = layer_matrix(clip, frame);
            if !to_shape {
                from_dest = mat_mul(from_dest, s.mask_to_layer());
            }
            let to_dest =
                mat_inv(from_dest).ok_or_else(|| refuse("The target layer is scaled to zero"))?;
            path.transform(mat_mul(to_dest, to_comp))?;
            for key in &mut path.track.keyframes {
                key.frame += source_start - start;
            }
            let added = s.add_path(dest, &path, true)?;
            if to_shape == matches!(added, PathTarget::LayerMask { .. }) {
                return Err(refuse("The target layer does not take this kind of path"));
            }
            s.remove_path(clip_id, target)?;
            Ok((dest, added))
        })
    }

    /// Copies one path. A private matrix records where its vertices were in the composition,
    /// while the path itself stays in its own editable coordinates.
    pub fn copy_path_json(
        &self,
        clip_id: Uuid,
        target: &PathTarget,
    ) -> Result<String, SessionError> {
        let missing = || SessionError::NotFound("path".to_owned());
        let clip = self.project_clip(clip_id).ok_or_else(missing)?;
        let to_comp = self
            .path_to_composition(clip_id, target)
            .ok_or_else(missing)?;
        let matrix = json!(to_comp);
        if let PathTarget::LayerMask { mask_id } = target {
            let mask = self
                .active_sequence()
                .layer_masks
                .get(&clip.layer.id)
                .and_then(|masks| masks.iter().find(|m| m.id == *mask_id))
                .ok_or_else(missing)?;
            let text = zc_project::serialize_pz_masks_json(std::slice::from_ref(mask));
            let mut json: Value = serde_json::from_str(&text)
                .map_err(|e| SessionError::InvalidOperation(e.to_string()))?;
            json["zoidcraftPathToComp"] = matrix;
            return Ok(json.to_string());
        }
        let path = self.editable_path(clip_id, target).ok_or_else(missing)?;
        let mut item = json!({
            "id": "s1", "kind": "path", "properties": { "name": path.name, "enabled": 1 }
        });
        path.write_shape_item(&mut item);
        Ok(json!({
            "schemaVersion": 1,
            "renderVersion": 1,
            "nextId": 2,
            "contents": [item],
            "zoidcraftPathToComp": matrix,
        })
        .to_string())
    }

    /// Pastes copied masks or Shape+ paths onto a clip, converting to what that layer holds.
    /// Returns `None` when `text` holds no path, so other paste handlers can take it.
    pub fn paste_paths(
        &mut self,
        clip_id: Uuid,
        text: &str,
    ) -> Result<Option<Vec<PathTarget>>, SessionError> {
        let Some(copied) = parse_copied_paths(text) else {
            return Ok(None);
        };
        let onto_shape = self
            .project_clip(clip_id)
            .and_then(shape_plus_payload)
            .is_some();
        let mask_to_layer = self.mask_to_layer();
        self.as_one_step("Paste Path", |s| {
            let mut added = Vec::with_capacity(copied.len());
            let frame = s
                .document_clip(clip_id)
                .map(|clip| s.playback.current_frame - clip.start)
                .unwrap_or(0.0);
            let dest_layer = s
                .document_clip(clip_id)
                .map(|clip| layer_matrix(clip, frame))
                .unwrap_or(MAT_IDENTITY);
            let dest_reference = if onto_shape {
                dest_layer
            } else {
                mat_mul(dest_layer, mask_to_layer)
            };
            let from_dest = mat_inv(dest_reference)
                .ok_or_else(|| refuse("The target layer is scaled to zero"))?;
            for source in copied {
                let (mut path, source_to_comp) = match source {
                    CopiedPath::Mask(mask, matrix) => (
                        EditablePath::from_mask(&mask),
                        matrix.unwrap_or(mask_to_layer),
                    ),
                    CopiedPath::Shape(path, matrix) => (path, matrix.unwrap_or(MAT_IDENTITY)),
                };
                path.locked = false;
                path.transform(mat_mul(from_dest, source_to_comp))?;
                added.push(s.add_path(clip_id, &path, true)?);
            }
            Ok(Some(added))
        })
    }
}

enum CopiedPath {
    Mask(Box<LayerMask>, Option<Mat2D>),
    Shape(EditablePath, Option<Mat2D>),
}

fn copied_matrix(json: &Value) -> Option<Mat2D> {
    let arr = json.get("zoidcraftPathToComp")?.as_array()?;
    if arr.len() != 6 {
        return None;
    }
    let mut out = MAT_IDENTITY;
    for (i, v) in arr.iter().enumerate() {
        out[i] = v.as_f64().filter(|n| n.is_finite())?;
    }
    Some(out)
}

fn parse_copied_paths(text: &str) -> Option<Vec<CopiedPath>> {
    use zc_project::{PzClipboardHint, PzClipboardPayload};
    let json: Value = serde_json::from_str(text.trim()).ok()?;
    let matrix = copied_matrix(&json);
    let is_path = |v: &Value| {
        v.get("kind").and_then(Value::as_str) == Some("path")
            && v.get("properties").and_then(|p| p.get("path")).is_some()
    };
    if let Some(items) = json.get("contents").and_then(Value::as_array) {
        return (!items.is_empty() && items.iter().all(is_path)).then(|| {
            items
                .iter()
                .map(|i| CopiedPath::Shape(EditablePath::from_shape_item(i), matrix))
                .collect()
        });
    }
    let is_mask = |v: &Value| is_path(v) && v.get("mode").is_some();
    let all_masks = is_mask(&json)
        || json
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(is_mask));
    if !all_masks {
        return None;
    }
    match zc_project::parse_pz_clipboard_text(text, PzClipboardHint::Masks)
        .ok()?
        .payload
    {
        PzClipboardPayload::LayerMasks(masks) => Some(
            masks
                .into_iter()
                .map(|m| CopiedPath::Mask(Box::new(m), matrix))
                .collect(),
        ),
        _ => None,
    }
}

/// The group around `item_id` when that path is its only geometry.
fn single_path_group(payload: &Value, item_id: &str) -> Option<String> {
    const PAINT: [&str; 4] = ["fill", "stroke", "gradientFill", "gradientStroke"];
    fn walk(items: &[Value], item_id: &str) -> Option<String> {
        items.iter().find_map(|item| {
            let children = item.get("contents").and_then(Value::as_array)?;
            let id_of = |v: &Value| v.get("id").and_then(Value::as_str).map(ToOwned::to_owned);
            let holds_path = children
                .iter()
                .any(|c| id_of(c).as_deref() == Some(item_id));
            let only_paint_left = children.iter().all(|c| {
                id_of(c).as_deref() == Some(item_id)
                    || c.get("kind")
                        .and_then(Value::as_str)
                        .is_some_and(|k| PAINT.contains(&k))
            });
            if holds_path {
                only_paint_left.then(|| id_of(item)).flatten()
            } else {
                walk(children, item_id)
            }
        })
    }
    walk(payload.get("contents")?.as_array()?, item_id)
}

/// Layer transform at clip-local `frame`: layer space to composition space.
fn layer_matrix(clip: &SessionClip, frame: f64) -> Mat2D {
    let value = |key: &str| {
        clip.properties
            .get(key)
            .map(|p| eval_session_property_at(p, frame))
    };
    let pair = |key: &str, default: f64| {
        let v = value(key);
        let axis = |i: usize| {
            v.as_ref()
                .and_then(|v| v.get(i))
                .and_then(Value::as_f64)
                .unwrap_or(default)
        };
        [axis(0), axis(1)]
    };
    group_matrix(
        pair("anchor", 0.0),
        pair("position", 0.0),
        pair("scale", 1.0),
        value("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0),
        0.0,
        0.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> PathVertex {
        PathVertex {
            point: [x, y],
            in_h: [0.0, 0.0],
            out_h: [0.0, 0.0],
        }
    }

    fn triangle() -> EditablePath {
        new_path(
            &[point(-20.0, -10.0), point(20.0, -10.0), point(0.0, 25.0)],
            vec!["corner".to_owned(); 3],
            true,
        )
    }

    fn add_video_clip(session: &mut Session, start: f64) -> Uuid {
        let track_id = session.document.video_tracks[0].id.clone();
        let id = session
            .execute(Command::AddClip {
                track_id,
                kind: "scene".to_owned(),
                name: Some("Plain Layer".to_owned()),
                start,
                length: 120.0,
            })
            .expect("add plain clip")["clip_id"]
            .as_str()
            .expect("clip id")
            .to_owned();
        Uuid::parse_str(&id).expect("uuid")
    }

    fn masks_on(session: &Session, clip_id: Uuid) -> &[LayerMask] {
        let clip = session
            .active_sequence()
            .video_tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.id == clip_id)
            .expect("project clip");
        session
            .active_sequence()
            .layer_masks
            .get(&clip.layer.id)
            .map_or(&[], Vec::as_slice)
    }

    #[test]
    fn pasted_mask_path_keeps_geometry_but_not_mask_settings() {
        let mut session = Session::new();
        let clip_id = add_video_clip(&mut session, 0.0);
        let target = session
            .add_path(clip_id, &triangle(), true)
            .expect("add mask path");
        let PathTarget::LayerMask { mask_id } = target.clone() else {
            panic!("plain layer must receive a mask");
        };

        let mut mask = masks_on(&session, clip_id)
            .iter()
            .find(|m| m.id == mask_id)
            .expect("source mask")
            .clone();
        mask.mode = zc_project::MaskMode::Subtract;
        mask.invert = true;
        mask.feather = 42.0;
        mask.expansion = 12.0;
        mask.opacity = 0.35;
        session
            .execute(Command::UpdateLayerMask {
                clip_id,
                mask_id: mask_id.clone(),
                mask,
            })
            .expect("style source mask");

        let json = session
            .copy_path_json(clip_id, &target)
            .expect("copy mask path");
        let pasted = session
            .paste_paths(clip_id, &json)
            .expect("paste path")
            .expect("clipboard holds a path");
        assert_eq!(pasted.len(), 1);
        let PathTarget::LayerMask { mask_id: pasted_id } = &pasted[0] else {
            panic!("mask clipboard pasted onto a plain layer must stay a mask");
        };
        assert_ne!(*pasted_id, mask_id);

        let pasted_mask = masks_on(&session, clip_id)
            .iter()
            .find(|m| &m.id == pasted_id)
            .expect("pasted mask");
        assert_eq!(pasted_mask.mode, zc_project::MaskMode::Add);
        assert!(!pasted_mask.invert);
        assert_eq!(pasted_mask.feather, 0.0);
        assert_eq!(pasted_mask.expansion, 0.0);
        assert_eq!(pasted_mask.opacity, 1.0);
        assert_eq!(
            eval_path_vertices(&pasted_mask.path, 0.0),
            eval_path_vertices(
                &masks_on(&session, clip_id)
                    .iter()
                    .find(|m| m.id == mask_id)
                    .expect("source mask")
                    .path,
                0.0,
            )
        );
    }

    #[test]
    fn shape_path_clipboard_pastes_as_mask_in_one_undo_step() {
        let mut session = Session::new();
        let shape_clip = session.add_empty_shape_layer().expect("shape layer");
        let shape_target = session
            .add_path(shape_clip, &triangle(), true)
            .expect("add shape path");
        assert!(matches!(shape_target, PathTarget::ShapePlus { .. }));
        let json = session
            .copy_path_json(shape_clip, &shape_target)
            .expect("copy shape path");

        let plain_clip = add_video_clip(&mut session, 0.0);
        let undo_before = session.history.undo_len();
        let pasted = session
            .paste_paths(plain_clip, &json)
            .expect("paste shape path")
            .expect("clipboard holds a path");
        assert!(matches!(pasted[0], PathTarget::LayerMask { .. }));
        assert_eq!(masks_on(&session, plain_clip).len(), 1);
        assert_eq!(session.history.undo_len(), undo_before + 1);

        session.execute(Command::Undo).expect("undo paste");
        assert!(masks_on(&session, plain_clip).is_empty());
    }

    #[test]
    fn converting_keyframed_mask_to_shape_plus_preserves_timing_and_undo() {
        let mut session = Session::new();
        let plain_clip = add_video_clip(&mut session, 20.0);
        let target = session
            .add_path(plain_clip, &triangle(), true)
            .expect("add mask path");
        session
            .edit_path(plain_clip, &target, |path| {
                path.set_animated(true, 0.0)?;
                path.toggle_key(10.0)
            })
            .expect("animate mask path");
        let before = session
            .editable_path(plain_clip, &target)
            .expect("source path");
        assert_eq!(path_key_frames(&before.track).len(), 2);

        let undo_before = session.history.undo_len();
        let (shape_clip, shape_target) = session
            .convert_path(plain_clip, &target, None)
            .expect("convert to Shape+");
        assert!(matches!(shape_target, PathTarget::ShapePlus { .. }));
        assert!(masks_on(&session, plain_clip).is_empty());
        assert_eq!(session.history.undo_len(), undo_before + 1);

        let converted = session
            .editable_path(shape_clip, &shape_target)
            .expect("converted path");
        assert_eq!(path_key_frames(&converted.track), vec![20.0, 30.0]);
        assert_eq!(
            converted.vertices_at(20.0).len(),
            before.vertices_at(0.0).len()
        );

        session.execute(Command::Undo).expect("undo conversion");
        assert_eq!(masks_on(&session, plain_clip).len(), 1);
    }
}
