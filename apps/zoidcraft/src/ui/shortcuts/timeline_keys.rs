use super::*;
use crate::ui::timeline::{TimelineDragState, TimelineReveal, clip_display_name};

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
        ease_timeline_keys(session, timeline, outcome);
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

fn ease_timeline_keys(
    session: &mut Session,
    timeline: &mut TimelineViewState,
    outcome: &mut ShortcutOutcome,
) {
    let rows = timeline.keyframe_rows_cached(session);
    let keys = session.selection.keyframes.clone();
    if keys.is_empty() || session.begin_transaction("Easy Ease").is_err() {
        return;
    }
    let mut changed = false;
    for key in keys {
        let Some(row) = rows.iter().find(|row| {
            row.target_id == key.target_id && row.property == key.property && !row.locked
        }) else {
            continue;
        };
        if crate::ui::timeline::is_custom_keyframe_target(&row.target_id) {
            continue;
        }
        let Some(item) = row
            .keyframes
            .iter()
            .find(|item| (item.local_frame - key.frame).abs() < 1e-6)
        else {
            continue;
        };
        let tween = zc_anim::InterpolationMode::Interpolated
            .to_cm3_tween_code(zc_anim::EasingKind::QuadInOut);
        match session.execute(Command::SetKeyframe {
            target_id: key.target_id,
            property: key.property,
            frame: item.local_frame,
            value: item.value.clone(),
            tween: Some(tween),
        }) {
            Ok(_) => changed = true,
            Err(err) => outcome.last_error = Some(err.to_string()),
        }
    }
    let _ = session.commit_transaction(changed);
}
