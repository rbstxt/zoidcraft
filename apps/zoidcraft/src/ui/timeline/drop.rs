//! Drag-and-drop placement for media tiles, imported files, and clip moves.

use super::*;
use egui::DragAndDrop;
use serde_json::json;

/// Typed egui drag payload carried from Project Media / Assets tiles.
#[derive(Debug, Clone)]
pub(crate) struct MediaDragPayload {
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) asset_id: Option<String>,
    pub(crate) length: f64,
}

/// One timeline row in document track order, with screen-space vertical bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DropTrackRow {
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) locked: bool,
}

impl DropTrackRow {
    fn height(self) -> f32 {
        (self.bottom - self.top).abs().max(1.0)
    }

    fn center(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    fn contains(self, y: f32) -> bool {
        let top = self.top.min(self.bottom);
        let bottom = self.top.max(self.bottom);
        y >= top && y < bottom
    }
}

/// Whether larger document track indices are visually lower or higher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropStackDirection {
    /// Audio tracks: A1 at the top, larger indices lower.
    TopDown,
    /// Video tracks: V1 at the bottom, larger indices higher.
    BottomUp,
}

/// Pure track-drop placement result shared by tiles, files, and clip moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DropPlacement {
    /// Drop onto an existing document-array track index at `frame`.
    ExistingTrack { index: usize, frame: f64 },
    /// Insert a new document-array track at `index`, then place at `frame`.
    InsertTrack {
        index: usize,
        frame: f64,
        line_y: f32,
    },
    /// The target row is locked.
    Rejected,
}

fn boundary_tolerance(row_h: f32) -> f32 {
    (row_h * 0.30).max(6.0).min(row_h * 0.45)
}

fn boundary_candidates(
    rows: &[DropTrackRow],
    direction: DropStackDirection,
) -> Vec<(usize, f32, f32)> {
    if rows.is_empty() {
        return Vec::new();
    }
    let bottom_up = direction == DropStackDirection::BottomUp;
    let mut out = Vec::with_capacity(rows.len() + 1);
    let first_h = rows[0].height();
    let first_y = if bottom_up {
        rows[0].bottom
    } else {
        rows[0].top
    };
    out.push((0, first_y, first_h));
    for i in 1..rows.len() {
        let h = rows[i - 1].height().min(rows[i].height());
        let y = if bottom_up {
            (rows[i - 1].top + rows[i].bottom) * 0.5
        } else {
            (rows[i - 1].bottom + rows[i].top) * 0.5
        };
        out.push((i, y, h));
    }
    let last = rows.len() - 1;
    let last_h = rows[last].height();
    let last_y = if bottom_up {
        rows[last].top
    } else {
        rows[last].bottom
    };
    out.push((rows.len(), last_y, last_h));
    out
}

/// Plans a track drop from rows, pointer Y, frame, dragged length, locked flags, and an overlap predicate.
///
/// `rows` are in document track order. The overlap predicate receives the row index and reports whether
/// `[frame, frame + length)` overlaps clips on that row. Boundary tolerance follows Zoidium:
/// `max(6 px, 30% row)` capped at 45% of the row.
pub(crate) fn plan_track_drop(
    rows: &[DropTrackRow],
    direction: DropStackDirection,
    pointer_y: f32,
    frame: f64,
    length: f64,
    mut overlaps: impl FnMut(usize) -> bool,
) -> DropPlacement {
    let frame = frame.max(0.0);
    debug_assert!(length.is_finite() && length > 0.0);
    if rows.is_empty() {
        return DropPlacement::InsertTrack {
            index: 0,
            frame,
            line_y: pointer_y,
        };
    }

    let candidates = boundary_candidates(rows, direction);
    let mut best_boundary: Option<(usize, f32, f32)> = None;
    for &(index, y, row_h) in &candidates {
        let tolerance = boundary_tolerance(row_h);
        let dist = (pointer_y - y).abs();
        if dist <= tolerance && best_boundary.is_none_or(|(_, _, best_dist)| dist < best_dist) {
            best_boundary = Some((index, y, dist));
        }
    }
    if let Some((index, line_y, _)) = best_boundary {
        return DropPlacement::InsertTrack {
            index,
            frame,
            line_y,
        };
    }

    if let Some((index, row)) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.contains(pointer_y))
    {
        if row.locked {
            return DropPlacement::Rejected;
        }
        if overlaps(index) {
            // Above the row for video and below it for audio: away from the Video/Audio divider.
            let insertion_index = index + 1;
            let boundary_y = candidates
                .iter()
                .find(|&&(boundary_index, _, _)| boundary_index == insertion_index)
                .map(|&(_, y, _)| y)
                .unwrap_or(row.top);
            return DropPlacement::InsertTrack {
                index: insertion_index,
                frame,
                line_y: boundary_y,
            };
        }
        return DropPlacement::ExistingTrack { index, frame };
    }

    let min_top = rows
        .iter()
        .map(|row| row.top.min(row.bottom))
        .fold(f32::INFINITY, f32::min);
    let max_bottom = rows
        .iter()
        .map(|row| row.top.max(row.bottom))
        .fold(f32::NEG_INFINITY, f32::max);
    let visually_above = pointer_y < min_top;
    let visually_below = pointer_y > max_bottom;
    if visually_above || visually_below {
        let index = match (direction, visually_above) {
            (DropStackDirection::TopDown, true) | (DropStackDirection::BottomUp, false) => 0,
            (DropStackDirection::TopDown, false) | (DropStackDirection::BottomUp, true) => {
                rows.len()
            }
        };
        let line_y = if visually_above { min_top } else { max_bottom };
        return DropPlacement::InsertTrack {
            index,
            frame,
            line_y,
        };
    }

    // Small vertical gaps can appear when a pane header strip or fractional row scaling separates
    // otherwise abutting rows. Empty lane space still means track insertion at the nearest boundary.
    if let Some(&(index, line_y, _)) = candidates
        .iter()
        .min_by(|a, b| (pointer_y - a.1).abs().total_cmp(&(pointer_y - b.1).abs()))
    {
        DropPlacement::InsertTrack {
            index,
            frame,
            line_y,
        }
    } else {
        DropPlacement::InsertTrack {
            index: rows.len(),
            frame,
            line_y: pointer_y,
        }
    }
}

/// Marks the place where a drop will insert a new track.
pub(crate) fn paint_track_insert_line(painter: &egui::Painter, lanes_rect: Rect, line_y: f32) {
    let line = MARKER_GREEN;
    // Kept inside the pane, so the line at an outer edge is not cut in half.
    let y = line_y
        .round()
        .min(lanes_rect.bottom() - 1.0)
        .max(lanes_rect.top() + 1.0);
    for (half_height, alpha) in [(3.0, 60), (2.0, 90), (1.0, 255)] {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(lanes_rect.left(), y - half_height),
                pos2(lanes_rect.right(), y + half_height),
            ),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(line.r(), line.g(), line.b(), alpha),
        );
    }
}

fn snap_new_clip_start(
    raw_start: f64,
    length: f64,
    targets: &[f64],
    fps: f64,
    zoom: f64,
    enabled: bool,
) -> (f64, Option<f64>) {
    let raw_end = raw_start + length;
    let (snapped_l, hit_l) = snap_frame(raw_start, targets, fps, zoom, enabled);
    let (snapped_r, hit_r) = snap_frame(raw_end, targets, fps, zoom, enabled);
    match (hit_l, hit_r) {
        (Some(tl), Some(tr)) => {
            let dl = (frame_to_px(tl, fps, zoom) - frame_to_px(raw_start, fps, zoom)).abs();
            let dr = (frame_to_px(tr, fps, zoom) - frame_to_px(raw_end, fps, zoom)).abs();
            if dl <= dr {
                (snapped_l, Some(tl))
            } else {
                (snapped_r - length, Some(tr))
            }
        }
        (Some(tl), None) => (snapped_l, Some(tl)),
        (None, Some(tr)) => (snapped_r - length, Some(tr)),
        (None, None) => (raw_start, None),
    }
}

/// Screen-space geometry of one timeline lane pane captured or used for a drop.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LaneDropGeometry {
    pub(crate) rect: Rect,
    pub(crate) row_height: f32,
    pub(crate) scroll_y: f32,
    pub(crate) scroll_x: f64,
    pub(crate) zoom: f64,
    pub(crate) fps: f64,
}

/// OS file-drop target geometry for both timeline lane panes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MediaFileDropTarget {
    pub(crate) pointer: Pos2,
    pub(crate) video: LaneDropGeometry,
    pub(crate) audio: LaneDropGeometry,
}

impl MediaFileDropTarget {
    pub(crate) fn lane(self, kind: TrackKind) -> LaneDropGeometry {
        match kind {
            TrackKind::Video => self.video,
            TrackKind::Audio => self.audio,
        }
    }
}

/// Result of planning inside the live session, including the absolute snap-guide frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlannedMediaDrop {
    pub(crate) placement: DropPlacement,
    pub(crate) snap_abs: Option<f64>,
}

pub(crate) fn drop_stack_direction(kind: TrackKind) -> DropStackDirection {
    match kind {
        TrackKind::Video => DropStackDirection::BottomUp,
        TrackKind::Audio => DropStackDirection::TopDown,
    }
}

/// Plans an existing clip move in a lane. Unlike new-media placement, clips in `exclude_ids`
/// (the dragged selection itself) do not count as overlaps.
pub(crate) fn plan_clip_move_drop_in_lane(
    session: &Session,
    kind: TrackKind,
    lane: LaneDropGeometry,
    pointer: Pos2,
    frame: f64,
    length: f64,
    exclude_ids: &BTreeSet<String>,
) -> Option<DropPlacement> {
    if !lane.rect.contains(pointer) {
        return None;
    }
    let tracks = match kind {
        TrackKind::Video => &session.document().video_tracks,
        TrackKind::Audio => &session.document().audio_tracks,
    };
    let rows: Vec<DropTrackRow> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let (y0, y1) =
                track_row_y_bounds(kind, index, lane.row_height, lane.rect, lane.scroll_y);
            DropTrackRow {
                top: y0,
                bottom: y1,
                locked: track.locked,
            }
        })
        .collect();
    let frame = frame.max(0.0);
    Some(plan_track_drop(
        &rows,
        drop_stack_direction(kind),
        pointer.y,
        frame,
        length,
        |index| {
            tracks.get(index).is_some_and(|track| {
                track.clips.iter().any(|clip| {
                    !exclude_ids.contains(&clip.id)
                        && clip.start < frame + length - 1e-6
                        && frame < clip.start + clip.length - 1e-6
                })
            })
        },
    ))
}

pub(crate) fn media_track_kind(kind: &str) -> TrackKind {
    if kind == "audio" {
        TrackKind::Audio
    } else {
        TrackKind::Video
    }
}

pub(crate) fn plan_media_drop_in_lane(
    session: &Session,
    kind: TrackKind,
    lane: LaneDropGeometry,
    pointer: Pos2,
    length: f64,
    snap_enabled: bool,
) -> Option<PlannedMediaDrop> {
    if !lane.rect.contains(pointer) {
        return None;
    }
    let tracks = match kind {
        TrackKind::Video => &session.document().video_tracks,
        TrackKind::Audio => &session.document().audio_tracks,
    };
    let rows: Vec<DropTrackRow> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let (y0, y1) =
                track_row_y_bounds(kind, index, lane.row_height, lane.rect, lane.scroll_y);
            DropTrackRow {
                top: y0,
                bottom: y1,
                locked: track.locked,
            }
        })
        .collect();
    let content_x = f64::from(pointer.x - lane.rect.left()) + lane.scroll_x;
    let raw_start = px_to_frame(content_x, lane.fps, lane.zoom).round().max(0.0);
    let targets = collect_clip_snap_targets(session, &BTreeSet::new());
    let (frame, snap_abs) = snap_new_clip_start(
        raw_start,
        length,
        &targets,
        lane.fps,
        lane.zoom,
        snap_enabled,
    );
    let frame = frame.max(0.0);
    let placement = plan_track_drop(
        &rows,
        drop_stack_direction(kind),
        pointer.y,
        frame,
        length,
        |index| {
            tracks.get(index).is_some_and(|track| {
                track.clips.iter().any(|clip| {
                    clip.start < frame + length - 1e-6 && frame < clip.start + clip.length - 1e-6
                })
            })
        },
    );
    Some(PlannedMediaDrop {
        placement,
        snap_abs,
    })
}

/// Builds the typed payload for a tile or asset. Imported media duration metadata is preferred;
/// otherwise this uses the same length as the established click-add path.
pub(crate) fn make_media_drag_payload(
    session: &Session,
    kind: &str,
    title: &str,
    asset_id: Option<&str>,
) -> MediaDragPayload {
    let fps = session.document().fps.max(1.0);
    let duration_secs = asset_id
        .and_then(|aid| session.project.assets.get(aid))
        .and_then(|asset| {
            asset
                .preserved
                .get("durationSecs")
                .or_else(|| asset.preserved.get("duration_secs"))
                .and_then(Value::as_f64)
        })
        .filter(|secs| secs.is_finite() && *secs > 0.0);
    let length = duration_secs
        .map(|secs| (secs * fps).round().max(1.0))
        .unwrap_or_else(|| session.active_sequence().length_frames.clamp(1.0, 150.0));
    MediaDragPayload {
        kind: kind.to_owned(),
        title: title.to_owned(),
        asset_id: asset_id.map(str::to_owned),
        length,
    }
}

/// Adds a clip on an already chosen track and applies the same defaults/selection as click-add.
/// The caller owns the surrounding transaction when one is needed.
pub(crate) fn add_media_clip_on_track(
    session: &mut Session,
    track_id: String,
    kind: &str,
    title: &str,
    asset_id: Option<&str>,
    start: f64,
    length: f64,
) -> Option<String> {
    let res = session
        .execute(Command::AddClip {
            track_id,
            kind: kind.to_owned(),
            name: Some(title.to_owned()),
            start: start.max(0.0),
            length: length.max(1.0),
        })
        .ok()?;
    let clip_id = res.get("clip_id").and_then(Value::as_str)?.to_owned();
    if let Some(aid) = asset_id {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: clip_id.clone(),
            property: "assetId".to_owned(),
            value: json!(aid),
        });
    }

    if kind == "scene" {
        let _ = session.execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "camera".to_owned(),
            name: Some("Camera".to_owned()),
        });
        if let Ok(light_res) = session.execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "spot_light".to_owned(),
            name: Some("Spot Light".to_owned()),
        }) && let Some(light_id) = light_res.get("object_id").and_then(Value::as_str)
        {
            let _ = session.execute(Command::SetPropertyValue {
                target_id: light_id.to_owned(),
                property: "position".to_owned(),
                value: json!([0.0, 10.0, 0.0]),
            });
        }
        let _ = session.execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "text".to_owned(),
            name: Some("Text".to_owned()),
        });
    }

    let _ = session.selection.select_clip(&clip_id, Some(kind), false);
    Some(clip_id)
}

/// Resolves a planned placement to a track id, inserting a track when required.
/// Must be called inside the caller's undo transaction for multi-command drops.
pub(crate) fn track_id_for_drop_placement(
    session: &mut Session,
    kind: TrackKind,
    placement: DropPlacement,
) -> Option<String> {
    match placement {
        DropPlacement::ExistingTrack { index, .. } => {
            let tracks = match kind {
                TrackKind::Video => &session.document().video_tracks,
                TrackKind::Audio => &session.document().audio_tracks,
            };
            tracks.get(index).map(|track| track.id.clone())
        }
        DropPlacement::InsertTrack { index, .. } => {
            let command = match kind {
                TrackKind::Video => Command::InsertVideoTrack { index, name: None },
                TrackKind::Audio => Command::InsertAudioTrack { index, name: None },
            };
            session.execute(command).ok().and_then(|res| {
                res.get("track_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
        }
        DropPlacement::Rejected => None,
    }
}

/// Links a newly created video/audio pair in the project model inside the caller's transaction.
/// Timeline editing reads the project-level `link`/`clip_links` data when it needs pairing, and
/// undo snapshots the whole project, so this stays part of the same atomic import/drop step.
pub(crate) fn link_clip_pair(session: &mut Session, first_clip_id: &str, second_clip_id: &str) {
    let Ok(first_uuid) = zc_project::Uuid::parse_str(first_clip_id) else {
        return;
    };
    let Ok(second_uuid) = zc_project::Uuid::parse_str(second_clip_id) else {
        return;
    };
    let seq = session.active_sequence_mut();
    let link_id = seq.clip_links.keys().copied().max().unwrap_or(0) + 1;
    for track in &mut seq.video_tracks {
        for clip in &mut track.clips {
            if clip.id == first_uuid || clip.id == second_uuid {
                clip.link = Some(link_id);
            }
        }
    }
    for track in &mut seq.audio_tracks {
        for clip in &mut track.clips {
            if clip.id == first_uuid || clip.id == second_uuid {
                clip.link = Some(link_id);
            }
        }
    }
    seq.clip_links
        .insert(link_id, vec![first_uuid, second_uuid]);
}

pub(crate) fn placement_frame(placement: DropPlacement) -> f64 {
    match placement {
        DropPlacement::ExistingTrack { frame, .. } | DropPlacement::InsertTrack { frame, .. } => {
            frame
        }
        DropPlacement::Rejected => 0.0,
    }
}

fn imported_video_asset_has_audio(session: &Session, asset_id: Option<&str>) -> bool {
    asset_id
        .and_then(|aid| session.project.assets.get(aid))
        .and_then(|asset| asset.preserved.get("hasAudio"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn add_linked_audio_companion(
    session: &mut Session,
    video_clip_id: &str,
    title: &str,
    asset_id: &str,
    start: f64,
    length: f64,
) -> Option<String> {
    let chosen_track_id = session
        .document()
        .audio_tracks
        .iter()
        .find(|track| {
            !track.locked
                && !track.clips.iter().any(|clip| {
                    clip.start < start + length - 1e-6 && start < clip.start + clip.length - 1e-6
                })
        })
        .map(|track| track.id.clone());
    let track_id = chosen_track_id.or_else(|| {
        session
            .execute(Command::AddAudioTrack { name: None })
            .ok()
            .and_then(|res| {
                res.get("track_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
    })?;
    let audio_clip_id = add_media_clip_on_track(
        session,
        track_id,
        "audio",
        title,
        Some(asset_id),
        start,
        length,
    )?;
    link_clip_pair(session, video_clip_id, &audio_clip_id);
    Some(audio_clip_id)
}

/// Executes a tile drop as one undo step, including any track insertion.
pub(crate) fn execute_media_payload_drop(
    session: &mut Session,
    payload: &MediaDragPayload,
    placement: DropPlacement,
) -> Option<String> {
    if matches!(placement, DropPlacement::Rejected) {
        return None;
    }
    let track_kind = media_track_kind(&payload.kind);
    let started_tx = session
        .begin_transaction(format!("Add {}", payload.title))
        .is_ok();
    let track_id = track_id_for_drop_placement(session, track_kind, placement);
    let created = track_id.and_then(|track_id| {
        add_media_clip_on_track(
            session,
            track_id,
            &payload.kind,
            &payload.title,
            payload.asset_id.as_deref(),
            placement_frame(placement),
            payload.length,
        )
    });
    if let Some(video_clip_id) = created.clone()
        && payload.kind == "video"
        && imported_video_asset_has_audio(session, payload.asset_id.as_deref())
        && let Some(asset_id) = payload.asset_id.as_deref()
    {
        let _ = add_linked_audio_companion(
            session,
            &video_clip_id,
            &payload.title,
            asset_id,
            placement_frame(placement),
            payload.length,
        );
        let _ = session
            .selection
            .select_clip(&video_clip_id, Some("video"), false);
    }
    if started_tx && session.history.is_in_transaction() {
        let _ = session.commit_transaction(created.is_some());
    }
    created
}

pub(crate) fn lane_geometry(
    rect: Rect,
    row_height: f32,
    scroll_y: f32,
    state: &TimelineViewState,
    fps: f64,
) -> LaneDropGeometry {
    LaneDropGeometry {
        rect,
        row_height,
        scroll_y,
        scroll_x: state.scroll_x,
        zoom: state.zoom,
        fps,
    }
}

fn file_extension_kind(path: Option<&std::path::Path>) -> &'static str {
    let ext = path
        .and_then(|path| path.extension())
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "wav" | "mp3" | "ogg" | "flac" | "aac" | "m4a" | "opus"
    ) {
        "audio"
    } else {
        "video"
    }
}

/// Handles typed media-tile drops and paints timeline previews. Also paints a best-effort
/// insertion preview for OS files hovering over the timeline (the real import computes its exact length).
#[allow(clippy::too_many_arguments)]
pub(crate) fn process_timeline_media_drop(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut TimelineViewState,
    palette: &ThemePalette,
    video_lanes_rect: Rect,
    audio_lanes_rect: Rect,
    effective_audio_h: f32,
    max_video_scroll: f32,
    max_audio_scroll: f32,
    max_scroll_x: f64,
    fps: f64,
    action: &mut TimelineAction,
) {
    let payload = DragAndDrop::payload::<MediaDragPayload>(ui.ctx());
    let os_file_hover = payload.is_none() && ui.input(|i| !i.raw.hovered_files.is_empty());
    if payload.is_none() && !os_file_hover {
        return;
    }
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()))
    else {
        return;
    };

    let (kind, length, is_os_file) = if let Some(payload) = &payload {
        (payload.kind.as_str(), payload.length, false)
    } else {
        let path = ui.input(|i| {
            i.raw
                .hovered_files
                .first()
                .and_then(|file| file.path.clone())
        });
        (file_extension_kind(path.as_deref()), 150.0, true)
    };
    let track_kind = media_track_kind(kind);
    let (lanes_rect, row_height, _scroll_y, max_scroll_y) = match track_kind {
        TrackKind::Video => (
            video_lanes_rect,
            state.video_track_height,
            state.video_scroll_y,
            max_video_scroll,
        ),
        TrackKind::Audio => (
            audio_lanes_rect,
            effective_audio_h,
            state.audio_scroll_y,
            max_audio_scroll,
        ),
    };

    // Edge auto-scroll while dragging inside or close to the fitting lane pane.
    let near_lane = lanes_rect
        .expand2(vec2(AUTO_SCROLL_MARGIN_PX, AUTO_SCROLL_MARGIN_PX))
        .contains(pointer);
    if near_lane && !is_os_file && !ui.input(|i| i.pointer.any_released()) {
        // Only the outer edge scrolls. In a low pane a wider margin would cover whole rows and move
        // them away from under the pointer.
        let margin_y = AUTO_SCROLL_MARGIN_PX.min(row_height * 0.25);
        let step_x = 14.0;
        if pointer.x > lanes_rect.right() - AUTO_SCROLL_MARGIN_PX {
            state.scroll_x = (state.scroll_x + step_x).min(max_scroll_x);
        } else if pointer.x < lanes_rect.left() + AUTO_SCROLL_MARGIN_PX {
            state.scroll_x = (state.scroll_x - step_x).max(0.0);
        }
        let step_y = row_height * 0.35;
        match track_kind {
            TrackKind::Video => {
                if pointer.y < lanes_rect.top() + margin_y {
                    state.video_scroll_y = (state.video_scroll_y + step_y).min(max_scroll_y);
                } else if pointer.y > lanes_rect.bottom() - margin_y {
                    state.video_scroll_y = (state.video_scroll_y - step_y).max(0.0);
                }
            }
            TrackKind::Audio => {
                if pointer.y > lanes_rect.bottom() - margin_y {
                    state.audio_scroll_y = (state.audio_scroll_y + step_y).min(max_scroll_y);
                } else if pointer.y < lanes_rect.top() + margin_y {
                    state.audio_scroll_y = (state.audio_scroll_y - step_y).max(0.0);
                }
            }
        }
        ui.ctx().request_repaint();
    }

    let scroll_y = match track_kind {
        TrackKind::Video => state.video_scroll_y,
        TrackKind::Audio => state.audio_scroll_y,
    };
    let lane = lane_geometry(lanes_rect, row_height, scroll_y, state, fps);
    let snap_enabled = state.snap_enabled && !ui.input(|i| i.modifiers.alt);
    let Some(planned) =
        plan_media_drop_in_lane(session, track_kind, lane, pointer, length, snap_enabled)
    else {
        return;
    };

    if let Some(abs) = planned.snap_abs {
        state.snap_guide_x =
            Some(lanes_rect.left() + (frame_to_px(abs, fps, state.zoom) - state.scroll_x) as f32);
    }

    let rejected = matches!(planned.placement, DropPlacement::Rejected);
    ui.ctx().set_cursor_icon(if rejected {
        CursorIcon::NotAllowed
    } else {
        CursorIcon::Grabbing
    });

    let overlay = ui.painter().with_clip_rect(lanes_rect);
    match planned.placement {
        DropPlacement::ExistingTrack { index, frame } => {
            let (y0, y1) = track_row_y_bounds(track_kind, index, row_height, lanes_rect, scroll_y);
            let (cy0, cy1) = clip_y_bounds(track_kind, y0, y1);
            let x0 =
                lanes_rect.left() + (frame_to_px(frame, fps, state.zoom) - state.scroll_x) as f32;
            let x1 = lanes_rect.left()
                + (frame_to_px(frame + length, fps, state.zoom) - state.scroll_x) as f32;
            let preview = Rect::from_min_max(pos2(x0, cy0), pos2(x1.max(x0 + 2.0), cy1));
            overlay.rect_filled(
                preview,
                CornerRadius::ZERO,
                rgb_to_color32_alpha(palette.clip_selected, 125),
            );
            paint_crisp_border_1px(&overlay, preview, Color32::BLACK);
        }
        DropPlacement::InsertTrack { line_y, .. } => {
            paint_track_insert_line(&overlay, lanes_rect, line_y);
        }
        DropPlacement::Rejected => {}
    }

    if is_os_file || !ui.input(|i| i.pointer.any_released()) {
        return;
    }
    let Some(payload) = payload else {
        return;
    };
    if rejected {
        state.set_status_toast("Track is locked", ui.input(|i| i.time));
        return;
    }
    if let Some(clip_id) = execute_media_payload_drop(session, &payload, planned.placement) {
        action.clips_modified = true;
        action.open_edit_clip_id = Some(clip_id.clone());
        if matches!(payload.kind.as_str(), "text" | "text_2d") {
            action.edit_text_clip_id = Some(clip_id);
        }
    }
}

fn is_centered_2d_kind(kind: &str) -> bool {
    matches!(
        kind,
        "text"
            | "text_2d"
            | "shape"
            | "preset_shape"
            | "zoidium:shape-plus/shape-layer"
            | "image"
            | "video"
            | "composite"
            | "zoidium:precomp-plus/precomp"
    )
}

/// Handles a typed media-tile release over the viewport. Returns true when a clip was created.
pub(crate) fn process_viewport_media_drop(
    ui: &mut Ui,
    session: &mut Session,
    panel_rect: Rect,
    canvas_rect: Rect,
) -> Option<String> {
    let payload = DragAndDrop::payload::<MediaDragPayload>(ui.ctx())?;
    let pointer = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()))?;
    if !panel_rect.contains(pointer) {
        return None;
    }
    let is_audio = media_track_kind(&payload.kind) == TrackKind::Audio;
    ui.ctx().set_cursor_icon(if is_audio {
        CursorIcon::NotAllowed
    } else {
        CursorIcon::Grabbing
    });
    if is_audio || !ui.input(|i| i.pointer.any_released()) {
        return None;
    }

    let index = session.document().video_tracks.len();
    let start = session.playback.current_frame.round().max(0.0);
    let started_tx = session
        .begin_transaction(format!("Add {}", payload.title))
        .is_ok();
    let mut created = None;
    if let Some(track_id) = session
        .execute(Command::InsertVideoTrack { index, name: None })
        .ok()
        .and_then(|res| {
            res.get("track_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
    {
        created = add_media_clip_on_track(
            session,
            track_id,
            &payload.kind,
            &payload.title,
            payload.asset_id.as_deref(),
            start,
            payload.length,
        );
        if let Some(clip_id) = created.clone()
            && is_centered_2d_kind(&payload.kind)
        {
            let [seq_w, _seq_h] = session.document().resolution;
            let ratio = (canvas_rect.width() / seq_w as f32).max(1e-4);
            let x = (pointer.x - canvas_rect.center().x) / ratio;
            let y = -(pointer.y - canvas_rect.center().y) / ratio;
            let _ = session.execute(Command::SetPropertyValue {
                target_id: clip_id,
                property: "position".to_owned(),
                value: json!([x, y]),
            });
        }
        if let Some(video_clip_id) = created.clone()
            && payload.kind == "video"
            && imported_video_asset_has_audio(session, payload.asset_id.as_deref())
            && let Some(asset_id) = payload.asset_id.as_deref()
        {
            let _ = add_linked_audio_companion(
                session,
                &video_clip_id,
                &payload.title,
                asset_id,
                start,
                payload.length,
            );
            let _ = session
                .selection
                .select_clip(&video_clip_id, Some("video"), false);
        }
    }
    if started_tx && session.history.is_in_transaction() {
        let _ = session.commit_transaction(created.is_some());
    }
    created
}

/// Captures timeline lane geometry for an OS file drop at the current pointer position.
pub(crate) fn file_drop_target_from_state(
    state: &TimelineViewState,
    pointer: Pos2,
    fps: f64,
) -> Option<MediaFileDropTarget> {
    let video_rect = state.last_video_lanes_rect?;
    let audio_rect = state.last_audio_lanes_rect?;
    if !video_rect.contains(pointer) && !audio_rect.contains(pointer) {
        return None;
    }
    Some(MediaFileDropTarget {
        pointer,
        video: LaneDropGeometry {
            rect: video_rect,
            row_height: state.video_track_height,
            scroll_y: state.video_scroll_y,
            scroll_x: state.scroll_x,
            zoom: state.zoom,
            fps,
        },
        audio: LaneDropGeometry {
            rect: audio_rect,
            row_height: state.last_audio_lane_row_height,
            scroll_y: state.audio_scroll_y,
            scroll_x: state.scroll_x,
            zoom: state.zoom,
            fps,
        },
    })
}

/// Plans an imported file's placement using the drop-time lane geometry and current document rows.
pub(crate) fn plan_file_drop(
    session: &Session,
    target: MediaFileDropTarget,
    kind: TrackKind,
    length: f64,
) -> Option<PlannedMediaDrop> {
    plan_media_drop_in_lane(
        session,
        kind,
        target.lane(kind),
        target.pointer,
        length,
        true,
    )
}

#[cfg(test)]
pub(crate) mod drop_tests {
    use super::*;

    fn rows(count: usize, locked: &[usize]) -> Vec<DropTrackRow> {
        (0..count)
            .map(|i| DropTrackRow {
                top: 100.0 - (i + 1) as f32 * 30.0,
                bottom: 100.0 - i as f32 * 30.0,
                locked: locked.contains(&i),
            })
            .collect()
    }

    #[test]
    fn boundary_tolerance_prefers_track_insertion() {
        // Bottom-up rows: row 0 is y 70..100, row 1 is y 40..70.
        let rs = rows(2, &[]);
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 70.0, 12.0, 20.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 12.0,
                line_y: 70.0
            }
        );
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 78.0, 12.0, 20.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 12.0,
                line_y: 70.0
            }
        );
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 86.0, 12.0, 20.0, |_| {
                false
            }),
            DropPlacement::ExistingTrack {
                index: 0,
                frame: 12.0
            }
        );
    }

    #[test]
    fn outer_empty_space_and_empty_rows_insert_tracks() {
        let rs = rows(2, &[]);
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 20.0, 3.0, 10.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 2,
                frame: 3.0,
                line_y: 40.0
            }
        );
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 130.0, 3.0, 10.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 0,
                frame: 3.0,
                line_y: 100.0
            }
        );
        assert_eq!(
            plan_track_drop(&[], DropStackDirection::BottomUp, 88.0, 3.0, 10.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 0,
                frame: 3.0,
                line_y: 88.0
            }
        );
    }

    #[test]
    fn overlap_on_an_audio_row_inserts_below_it() {
        let rows = [0.0_f32, 30.0].map(|top| DropTrackRow {
            top,
            bottom: top + 30.0,
            locked: false,
        });
        assert_eq!(
            plan_track_drop(&rows, DropStackDirection::TopDown, 15.0, 5.0, 10.0, |i| i
                == 0),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 5.0,
                line_y: 30.0
            }
        );
    }

    #[test]
    fn overlap_inserts_above_and_locked_rows_reject() {
        let rs = rows(2, &[]);
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::BottomUp, 85.0, 30.0, 20.0, |i| i
                == 0),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 30.0,
                line_y: 70.0
            }
        );
        let locked = rows(2, &[0]);
        assert_eq!(
            plan_track_drop(
                &locked,
                DropStackDirection::BottomUp,
                85.0,
                0.0,
                20.0,
                |_| false
            ),
            DropPlacement::Rejected
        );
    }

    #[test]
    fn top_down_audio_orientation_uses_audio_outer_indices() {
        let rs = vec![
            DropTrackRow {
                top: 100.0,
                bottom: 150.0,
                locked: false,
            },
            DropTrackRow {
                top: 150.0,
                bottom: 200.0,
                locked: false,
            },
        ];
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::TopDown, 80.0, 0.0, 20.0, |_| false),
            DropPlacement::InsertTrack {
                index: 0,
                frame: 0.0,
                line_y: 100.0
            }
        );
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::TopDown, 220.0, 0.0, 20.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 2,
                frame: 0.0,
                line_y: 200.0
            }
        );
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::TopDown, 150.0, 0.0, 20.0, |_| {
                false
            }),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 0.0,
                line_y: 150.0
            }
        );
    }

    #[test]
    fn audio_overlap_inserts_visually_above_the_occupied_row() {
        let rs = vec![
            DropTrackRow {
                top: 100.0,
                bottom: 150.0,
                locked: false,
            },
            DropTrackRow {
                top: 150.0,
                bottom: 200.0,
                locked: false,
            },
        ];
        assert_eq!(
            plan_track_drop(&rs, DropStackDirection::TopDown, 175.0, 8.0, 20.0, |i| i
                == 1),
            DropPlacement::InsertTrack {
                index: 1,
                frame: 8.0,
                line_y: 150.0
            }
        );
    }
    #[test]
    fn video_tile_drop_with_sound_adds_linked_audio_in_one_undo_step() {
        let mut session = Session::new();
        let mut preserved = BTreeMap::new();
        preserved.insert("hasAudio".to_owned(), json!(true));
        session.project.assets.insert(
            "video-with-sound".to_owned(),
            zc_project::AssetRecord {
                id: "video-with-sound".to_owned(),
                kind: zc_project::AssetKind::Av,
                source: zc_project::AssetSource::File,
                filename: "movie.mp4".to_owned(),
                url: None,
                external: false,
                bytes: None,
                missing: false,
                sha256: String::new(),
                size: 0,
                preserved,
            },
        );
        let payload = MediaDragPayload {
            kind: "video".to_owned(),
            title: "movie.mp4".to_owned(),
            asset_id: Some("video-with-sound".to_owned()),
            length: 30.0,
        };
        let video_clip_id = execute_media_payload_drop(
            &mut session,
            &payload,
            DropPlacement::InsertTrack {
                index: 1,
                frame: 20.0,
                line_y: 0.0,
            },
        )
        .expect("video tile drop creates its video clip");
        assert_eq!(session.document().video_tracks.len(), 2);
        assert_eq!(session.document().audio_tracks[0].clips.len(), 1);
        let audio_clip_id = session.document().audio_tracks[0].clips[0].id.clone();
        assert_eq!(
            session.selection.clip_ids.first(),
            Some(&video_clip_id),
            "the video clip, not its linked audio companion, stays selected"
        );
        assert!(session.active_sequence().clip_links.values().any(|ids| {
            ids.iter().any(|id| id.to_string() == video_clip_id)
                && ids.iter().any(|id| id.to_string() == audio_clip_id)
        }));

        let undone = session
            .execute(Command::Undo)
            .expect("undo executes")
            .get("undone")
            .and_then(Value::as_bool);
        assert_eq!(undone, Some(true));
        assert_eq!(session.document().video_tracks.len(), 1);
        assert_eq!(session.document().audio_tracks[0].clips.len(), 0);
        assert!(session.active_sequence().clip_links.is_empty());
    }
}
