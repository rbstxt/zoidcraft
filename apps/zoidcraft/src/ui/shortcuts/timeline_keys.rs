use super::*;
use crate::ui::timeline::{
    TimelineDragState, TimelineReveal, clip_display_name, collect_keyframe_rows_with_reveal,
};
use serde_json::{Value, json};
use zc_session::{KeyframeRef, SessionProperty};

pub(super) fn dispatch(
    ctx: &Context,
    session: &mut Session,
    timeline: &mut TimelineViewState,
    outcome: &mut ShortcutOutcome,
) -> bool {
    let pressed = ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key: Key::D,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } if cmd_shift(*modifiers) => Some((Key::D, false)),
            egui::Event::Key {
                key: Key::A,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } if cmd_only(*modifiers) => Some((Key::A, true)),
            egui::Event::Key {
                key: key @ (Key::Delete | Key::Backspace),
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } if shift_only(*modifiers) => Some((*key, false)),
            egui::Event::Key {
                key: key @ (Key::OpenBracket | Key::CloseBracket),
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } if !modifiers.shift && !modifiers.ctrl && !modifiers.command => {
                Some((*key, modifiers.alt))
            }
            egui::Event::Key {
                key:
                    key @ (Key::P
                    | Key::S
                    | Key::R
                    | Key::T
                    | Key::A
                    | Key::U
                    | Key::E
                    | Key::I
                    | Key::O
                    | Key::J
                    | Key::K
                    | Key::B
                    | Key::N
                    | Key::Enter
                    | Key::F9),
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } if no_mods(*modifiers) => Some((*key, false)),
            _ => None,
        })
    });
    let Some((key, alt)) = pressed else {
        return false;
    };

    if key == Key::D {
        split_selected_clips_at_playhead(session, key, outcome);
    } else if matches!(key, Key::J | Key::K) {
        if !timeline.focused {
            return false;
        }
        let current = session.playback.current_frame;
        let rows = timeline.keyframe_rows_cached(session);
        let frames = rows.iter().flat_map(|row| {
            row.keyframes
                .iter()
                .map(|item| row.frame_offset + item.local_frame)
        });
        let last = session.document().sequence_length - 1.0;
        let target = if key == Key::J {
            frames
                .filter(|frame| *frame >= 0.0 && *frame < current - 1e-6)
                .max_by(f64::total_cmp)
        } else {
            frames
                .filter(|frame| *frame <= last && *frame > current + 1e-6)
                .min_by(f64::total_cmp)
        };
        if let Some(frame) = target {
            exec(session, Command::SetFrame { frame }, key, outcome);
        }
    } else if matches!(key, Key::B | Key::N) {
        exec(
            session,
            Command::SetWorkAreaBoundary {
                start: key == Key::B,
            },
            key,
            outcome,
        );
    } else if key == Key::F9 {
        ease_keys(session, session.selection.keyframes.clone(), outcome);
    } else if matches!(key, Key::Delete | Key::Backspace) {
        ripple_delete(session, outcome);
    } else if key == Key::A && alt {
        select_all(session, timeline);
    } else {
        let Some(primary) = session.selection.clip_ids.first() else {
            return false;
        };
        match key {
            Key::I | Key::O => {
                if let Some((_, clip)) = find_clip(session, primary) {
                    let frame = if key == Key::I {
                        clip.start
                    } else {
                        clip.start + clip.length - 1.0
                    };
                    exec(session, Command::SetFrame { frame }, key, outcome);
                }
            }
            Key::OpenBracket | Key::CloseBracket => align_edges(session, key, alt, outcome),
            Key::Enter => {
                if matches!(timeline.drag_state, TimelineDragState::None)
                    && let Some((track, clip)) = find_clip(session, primary)
                    && !track.locked
                {
                    let name = clip_display_name(clip).to_owned();
                    timeline.drag_state = TimelineDragState::InlineRenamingClip {
                        clip_id: clip.id.clone(),
                        buffer: name.clone(),
                        original_name: name,
                        just_opened: true,
                    };
                    timeline.reveal_rename = true;
                }
            }
            _ => {
                let now = ctx.input(|input| input.time);
                let reveal = match key {
                    Key::P => TimelineReveal::Position,
                    Key::S => TimelineReveal::Scale,
                    Key::R => TimelineReveal::Rotation,
                    Key::T => TimelineReveal::Opacity,
                    Key::A => TimelineReveal::Anchor,
                    Key::E => TimelineReveal::Effects,
                    Key::U => {
                        let double = timeline
                            .last_reveal_u
                            .is_some_and(|then| now - then <= 0.35);
                        timeline.last_reveal_u = if double { None } else { Some(now) };
                        if double {
                            TimelineReveal::Modified
                        } else {
                            TimelineReveal::Animated
                        }
                    }
                    _ => return false,
                };
                if key != Key::U {
                    timeline.last_reveal_u = None;
                }
                timeline.reveal = if timeline.reveal == reveal && key != Key::U {
                    TimelineReveal::Default
                } else {
                    reveal
                };
                timeline.keyframe_scroll_y = 0.0;
            }
        }
    }
    outcome.mark_handled(key);
    true
}

fn find_clip<'a>(
    session: &'a Session,
    id: &str,
) -> Option<(&'a zc_session::SessionTrack, &'a zc_session::SessionClip)> {
    session
        .document()
        .video_tracks
        .iter()
        .chain(&session.document().audio_tracks)
        .find_map(|track| {
            track
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (track, clip))
        })
}

fn align_edges(session: &mut Session, key: Key, trim: bool, outcome: &mut ShortcutOutcome) {
    let left = key == Key::OpenBracket;
    let frame = session.playback.current_frame.round();
    let ids = session.selection.clip_ids.clone();
    let label = if trim {
        "Trim to Playhead"
    } else {
        "Move to Playhead"
    };
    if session.begin_transaction(label).is_err() {
        return;
    }
    let mut changed = false;
    for id in ids {
        let Some((track, clip)) = find_clip(session, &id) else {
            continue;
        };
        if track.locked {
            continue;
        }
        let end = clip.start + clip.length;
        let edge = if left { clip.start } else { end };
        let delta = frame - edge;
        if delta.abs() < 1e-6 {
            continue;
        }
        let (start, length) = match (trim, left) {
            (false, _) => (clip.start + delta, clip.length),
            (true, true) => (frame, end - frame),
            (true, false) => (clip.start, frame - clip.start),
        };
        if start < 0.0
            || length < 1.0
            || track.clips.iter().any(|other| {
                other.id != id
                    && start < other.start + other.length - 1e-6
                    && start + length > other.start + 1e-6
            })
        {
            continue;
        }
        let command = match (trim, left) {
            (false, _) => Command::MoveClip {
                clip_id: id,
                target_track_id: None,
                start,
            },
            (true, true) => Command::TrimClipLeft {
                clip_id: id,
                delta_frames: delta,
                rate_stretch: false,
            },
            (true, false) => Command::TrimClipRight {
                clip_id: id,
                delta_frames: delta,
                rate_stretch: false,
            },
        };
        match session.execute(command) {
            Ok(_) => changed = true,
            Err(err) => outcome.last_error = Some(err.to_string()),
        }
    }
    let _ = session.commit_transaction(changed);
}

fn property<'a>(
    session: &'a Session,
    target: &str,
    name: &str,
) -> Option<(&'a SessionProperty, f64)> {
    let doc = session.document();
    if target == "sequence" {
        return doc
            .sequence_properties
            .get(name)
            .map(|property| (property, 0.0));
    }
    doc.video_tracks
        .iter()
        .chain(&doc.audio_tracks)
        .flat_map(|track| &track.clips)
        .find_map(|clip| {
            if clip.id == target {
                return clip
                    .properties
                    .get(name)
                    .map(|property| (property, clip.start));
            }
            if let Some(object) = clip.objects_3d.iter().find(|object| object.id == target) {
                return object
                    .properties
                    .get(name)
                    .map(|property| (property, clip.start));
            }
            clip.effects
                .iter()
                .find(|effect| effect.id == target)
                .and_then(|effect| effect.properties.get(name))
                .map(|property| (property, clip.start))
        })
}

pub(super) fn ease_keys(
    session: &mut Session,
    keys: Vec<KeyframeRef>,
    outcome: &mut ShortcutOutcome,
) {
    if keys.is_empty() || session.begin_transaction("Easy Ease").is_err() {
        return;
    }
    let mut changed = false;
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert((
            key.target_id.clone(),
            key.property.clone(),
            key.frame.to_bits(),
        )) {
            continue;
        }
        let Some((prop, _)) = property(session, &key.target_id, &key.property) else {
            continue;
        };
        let Some(index) = prop
            .keyframes
            .iter()
            .position(|item| key.matches_frame(item.frame))
        else {
            continue;
        };
        let frame = prop.keyframes[index].frame;
        let incoming = index
            .checked_sub(1)
            .map(|prev| (frame - prop.keyframes[prev].frame) / 3.0);
        let outgoing = prop
            .keyframes
            .get(index + 1)
            .map(|next| (next.frame - frame) / 3.0);
        let handles = [
            [-incoming.unwrap_or(0.0), 0.0],
            [outgoing.unwrap_or(0.0), 0.0],
        ];
        let tween =
            zc_anim::InterpolationMode::Bezier.to_cm3_tween_code(zc_anim::EasingKind::Linear);
        match session.set_keyframe_bezier_handles(
            &key.target_id,
            &key.property,
            frame,
            handles,
            true,
            Some(tween),
        ) {
            Ok(()) => changed = true,
            Err(err) => outcome.last_error = Some(err.to_string()),
        }
    }
    let _ = session.commit_transaction(changed);
}

struct ClipboardKey {
    target: String,
    property: String,
    offset: f64,
    value: Value,
    tween: u16,
    points: [[f64; 2]; 2],
    continuous: bool,
}

impl ClipboardKey {
    fn to_json(&self) -> Value {
        json!({
            "target": self.target,
            "property": self.property,
            "offset": self.offset,
            "value": self.value,
            "tween": self.tween,
            "points": self.points,
            "continuous": self.continuous,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let pts = obj.get("points")?.as_array()?;
        if pts.len() != 2 {
            return None;
        }
        let parse_pt = |p: &Value| -> Option<[f64; 2]> {
            let a = p.as_array()?;
            if a.len() != 2 {
                return None;
            }
            Some([a[0].as_f64()?, a[1].as_f64()?])
        };
        Some(Self {
            target: obj.get("target")?.as_str()?.to_owned(),
            property: obj.get("property")?.as_str()?.to_owned(),
            offset: obj.get("offset")?.as_f64()?,
            value: obj.get("value")?.clone(),
            tween: u16::try_from(obj.get("tween")?.as_u64()?).ok()?,
            points: [parse_pt(&pts[0])?, parse_pt(&pts[1])?],
            continuous: obj.get("continuous")?.as_bool()?,
        })
    }
}

pub(super) fn copy_keyframes(
    ctx: &Context,
    session: &Session,
    clipboard: &mut ClipboardAccess<'_>,
    outcome: &mut ShortcutOutcome,
) -> bool {
    if session.selection.keyframes.is_empty() {
        return false;
    }
    let mut keys = Vec::new();
    for key in &session.selection.keyframes {
        let Some((property, clip_start)) = property(session, &key.target_id, &key.property) else {
            continue;
        };
        if let Some(item) = property
            .keyframes
            .iter()
            .find(|item| key.matches_frame(item.frame))
        {
            keys.push(ClipboardKey {
                target: key.target_id.clone(),
                property: key.property.clone(),
                offset: clip_start + item.frame,
                value: item.value.clone(),
                tween: item.tween,
                points: item.control_points,
                continuous: item.continuous_tangent,
            });
        }
    }
    if keys.is_empty() || keys.len() != session.selection.keyframes.len() {
        outcome.last_error = Some("Some selected keyframes cannot be copied".to_owned());
        return false;
    }
    let origin = keys
        .iter()
        .map(|key| key.offset)
        .fold(f64::INFINITY, f64::min);
    for key in &mut keys {
        key.offset -= origin;
    }
    let count = keys.len();
    let payload = json!({
        "zoidcraft_keyframes": keys.iter().map(ClipboardKey::to_json).collect::<Vec<_>>(),
    });
    let Ok(text) = serde_json::to_string(&payload) else {
        return false;
    };
    if !(clipboard.write)(ctx, &text) {
        outcome.last_error = Some("Could not copy keyframes".to_owned());
        return false;
    }
    outcome.mark_handled(Key::C);
    outcome.consumed_clipboard_events = true;
    outcome.status_message = Some(format!("Copied {count} keyframes"));
    true
}

pub(super) fn paste_keyframes(
    session: &mut Session,
    timeline: &TimelineViewState,
    text: &str,
    outcome: &mut ShortcutOutcome,
) -> bool {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(raw_keys) = map.get("zoidcraft_keyframes").and_then(Value::as_array) else {
        return false;
    };
    let Some(keys) = raw_keys
        .iter()
        .map(ClipboardKey::from_json)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    outcome.mark_handled(Key::V);
    outcome.consumed_clipboard_events = true;
    let explicit = timeline
        .keyframe_paste_target
        .as_ref()
        .filter(|(target, name)| property(session, target, name).is_some());
    let playhead = session.playback.current_frame.round();
    let mut operations = Vec::new();
    for key in &keys {
        let targets: Vec<(&str, &str)> = if let Some((target, name)) = explicit {
            vec![(target, name)]
        } else if session.selection.clip_ids.is_empty()
            || session.selection.clip_ids.contains(&key.target)
            || session.selection.object_3d_ids.contains(&key.target)
            || session.selection.effect_ids.contains(&key.target)
        {
            vec![(&key.target, &key.property)]
        } else {
            session
                .selection
                .clip_ids
                .iter()
                .map(|target| (target.as_str(), key.property.as_str()))
                .collect()
        };
        for (target, name) in targets {
            let Some((prop, offset)) = property(session, target, name) else {
                continue;
            };
            let frame = playhead + key.offset - offset;
            let sample = &prop.default_value;
            if frame >= 0.0 && frame.is_finite() && comparable_values(sample, &key.value) {
                operations.push((target.to_owned(), name.to_owned(), frame, key));
            }
        }
    }
    if operations.is_empty() {
        outcome.last_error = Some("Select a compatible property at the playhead".to_owned());
        return true;
    }
    if session.begin_transaction("Paste Keyframes").is_err() {
        return true;
    }
    let mut selected = Vec::new();
    for (target, name, frame, key) in operations {
        match session.execute(Command::SetKeyframe {
            target_id: target.clone(),
            property: name.clone(),
            frame,
            value: key.value.clone(),
            tween: Some(key.tween),
        }) {
            Ok(_) => {
                let _ = session.set_keyframe_bezier_handles(
                    &target,
                    &name,
                    frame,
                    key.points,
                    key.continuous,
                    Some(key.tween),
                );
                selected.push(KeyframeRef::new(&target, &name, None, frame));
            }
            Err(err) => outcome.last_error = Some(err.to_string()),
        }
    }
    let _ = session.commit_transaction(!selected.is_empty());
    if !selected.is_empty() {
        outcome.status_message = Some(format!("Pasted {} keyframes", selected.len()));
        session.selection.keyframes = selected;
    }
    true
}

fn comparable_values(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len(),
        (Value::Null, _) => true,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

fn select_all(session: &mut Session, timeline: &TimelineViewState) {
    if !session.selection.keyframes.is_empty() || timeline.keyframe_paste_target.is_some() {
        session.selection.keyframes = collect_keyframe_rows_with_reveal(session, timeline.reveal)
            .into_iter()
            .filter(|row| !row.locked)
            .flat_map(|row| {
                row.keyframes.into_iter().map(move |key| {
                    KeyframeRef::new(&row.target_id, &row.property, None, key.local_frame)
                })
            })
            .collect();
    } else {
        let clips = session
            .document()
            .video_tracks
            .iter()
            .chain(&session.document().audio_tracks)
            .filter(|track| !track.locked)
            .flat_map(|track| &track.clips)
            .map(|clip| clip.id.clone())
            .collect();
        session.selection.clear_clips();
        session.selection.clip_ids = clips;
    }
}

fn ripple_delete(session: &mut Session, outcome: &mut ShortcutOutcome) {
    let clips = session.selection.clip_ids.clone();
    if clips.is_empty() || session.begin_transaction("Ripple Delete").is_err() {
        return;
    }
    let mut moves = Vec::new();
    for track in session
        .document()
        .video_tracks
        .iter()
        .chain(&session.document().audio_tracks)
        .filter(|track| !track.locked)
    {
        let mut ordered: Vec<_> = track.clips.iter().collect();
        ordered.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut removed_length = 0.0;
        for clip in ordered {
            if clips.contains(&clip.id) {
                removed_length += clip.length;
            } else if removed_length > 0.0 {
                moves.push((
                    clip.id.clone(),
                    track.id.clone(),
                    (clip.start - removed_length).max(0.0),
                ));
            }
        }
    }
    let mut changed = false;
    for clip_id in clips {
        match session.execute(Command::DeleteClip { clip_id }) {
            Ok(_) => changed = true,
            Err(err) => outcome.last_error = Some(err.to_string()),
        }
    }
    if let Err(err) = session.move_clips_atomic(&moves) {
        let _ = session.cancel_transaction();
        outcome.last_error = Some(err.to_string());
    } else {
        let _ = session.commit_transaction(changed);
    }
}
