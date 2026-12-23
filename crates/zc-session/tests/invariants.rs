//! Document contracts, in failure-priority order:
//! 1. Typed commands never panic or introduce non-finite document values.
//! 2. Errors preserve the project, document, selection, history and dirty state.
//! 3. Each undoable edit round-trips through one undo and redo, across save points.
//! 4. Native saves are byte-stable. PZ preserves its representable timeline data.
//! 5. References resolve without cycles, and copies own distinct identities.
//! 6. Incremental sync agrees with a rebuild. Equal preview keys imply equal pixels.
//! 7. Splits preserve evaluated animation, and changing FPS and back preserves timing.

#[path = "invariants/generate.rs"]
mod generate;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use generate::{COMMAND_COUNT, Step, command, next};
use serde_json::json;
use zc_project::{Layer, LayerKind, Project, Sequence, Uuid};
use zc_render::cache::FrameFingerprint;
use zc_session::{Command, Session};

const SEEDS: [u64; 5] = [
    0x53a9_149d,
    0x63db_5c11,
    0x78be_0453,
    0x1ee7_bace,
    0x87d3_8493,
];

fn fixture() -> Session {
    let mut session = Session::new();
    session
        .execute(Command::SetResolution {
            width: 32,
            height: 32,
        })
        .unwrap();
    let video = session.document().video_tracks[0].id.clone();
    let audio = session.document().audio_tracks[0].id.clone();
    for (kind, track_id, start) in [
        ("shape_plus", &video, 360.0),
        ("preset_shape", &video, 400.0),
        ("precomp", &video, 440.0),
        ("audio", &audio, 8.0),
    ] {
        session
            .execute(Command::AddClip {
                track_id: track_id.clone(),
                kind: kind.to_owned(),
                name: Some(kind.to_owned()),
                start,
                length: 24.0,
            })
            .unwrap();
    }
    let shape = Uuid::parse_str(&session.document().video_tracks[0].clips[1].id).unwrap();
    session
        .execute(Command::AddLayerMask {
            clip_id: shape,
            mask: generate::layer_mask("initial".to_owned(), "Mask".to_owned(), 3.0, false),
        })
        .unwrap();
    let asset =
        session
            .project
            .insert_binary_asset(zc_project::AssetKind::Av, "source.wav", vec![1, 2]);
    let audio_id = session.document().audio_tracks[0].clips[0].id.clone();
    session
        .execute(Command::SetPropertyValue {
            target_id: audio_id,
            property: "assetId".to_owned(),
            value: json!(asset),
        })
        .unwrap();
    let scene = session.document().video_tracks[0].clips[0].id.clone();
    session
        .execute(Command::AddEffect {
            clip_id: scene.clone(),
            kind: "boxblur".to_owned(),
            name: None,
        })
        .unwrap();
    session
        .execute(Command::SetKeyframe {
            target_id: scene.clone(),
            property: "opacity".to_owned(),
            frame: 10.0,
            value: json!(0.25),
            tween: None,
        })
        .unwrap();
    session
        .execute(Command::SetExpression {
            target_id: scene,
            property: "opacity".to_owned(),
            expression: Some("value".to_owned()),
        })
        .unwrap();
    session
        .execute(Command::AddMarker {
            frame: 12.0,
            name: "Cue".to_owned(),
            color: None,
        })
        .unwrap();
    session
        .execute(Command::AssignMarkerGroup {
            index: 0,
            group: Some(zc_project::MarkerGroup {
                name: "Group".to_owned(),
                color: "#aa6633".to_owned(),
                hidden: false,
            }),
        })
        .unwrap();
    let scene = session.document().video_tracks[0].clips[0].id.clone();
    session
        .selection
        .select_clip(scene, Some("scene"), false)
        .unwrap();
    session.history.clear();
    session.mark_saved();
    session
}

fn same_state(a: &zc_session::SessionSnapshot, b: &zc_session::SessionSnapshot) -> bool {
    a.project == b.project && a.document == b.document && a.selection == b.selection
}

fn history(session: &Session) -> (usize, usize, usize, u64, bool) {
    (
        session.history.undo_len(),
        session.history.redo_len(),
        session.history.total_bytes(),
        session.revision(),
        session.is_dirty(),
    )
}

fn check_step(session: &mut Session, step: Step) -> Result<(), String> {
    let command = command(session, step);
    let id = command.id();
    let undoable = command.is_undoable();
    let before = session.snapshot();
    let before_history = history(session);
    let outcome = catch_unwind(AssertUnwindSafe(|| session.execute(command)))
        .map_err(|_| format!("panic executing {id}"))?;
    let after = session.snapshot();
    zc_project::validate_finite_floats(&after).map_err(|error| format!("{id}: {error}"))?;
    if outcome.is_err() {
        if !same_state(&before, &after) || history(session) != before_history {
            return Err(format!("{id}: error changed state ({outcome:?})"));
        }
        return Ok(());
    }
    if undoable && history(session).0 != before_history.0 {
        if history(session).0 != before_history.0 + 1 {
            return Err(format!("{id}: edit added more than one undo step"));
        }
        let save_after_edit = step.input & 0x100 != 0;
        if save_after_edit {
            session.mark_saved();
        }
        let after_dirty = session.is_dirty();
        session.execute(Command::Undo).unwrap();
        // Clean view-only history remains clean in either direction.
        let view_only = id == "comp.set_active";
        if !same_state(&before, &session.snapshot())
            || (!save_after_edit && session.is_dirty() != before_history.4)
            || (save_after_edit && !view_only && !session.is_dirty())
        {
            return Err(format!(
                "{id}: undo did not restore the prior state and save point"
            ));
        }
        session.execute(Command::Redo).unwrap();
        if !same_state(&after, &session.snapshot()) || session.is_dirty() != after_dirty {
            return Err(format!(
                "{id}: redo did not restore the edited state and save point"
            ));
        }
    } else if undoable && !same_state(&before, &after) {
        return Err(format!("{id}: edit omitted its undo step"));
    }
    Ok(())
}

fn run(steps: &[Step]) -> Result<(), String> {
    let mut session = fixture();
    for &step in steps {
        let id = command(&session, step).id();
        check_step(&mut session, step)?;
        references(&session)?;
        if step.kind == 0 {
            continue;
        }
        let incremental = session.project.clone();
        session.sync_to_project();
        if incremental != session.project {
            let previous = serde_json::to_value(incremental).unwrap();
            let full = serde_json::to_value(&session.project).unwrap();
            return Err(format!(
                "{id}: incremental project differs from full sync at {}",
                difference(&previous, &full)
            ));
        }
    }
    Ok(())
}

fn difference(before: &serde_json::Value, after: &serde_json::Value) -> String {
    match (before, after) {
        (serde_json::Value::Object(before), serde_json::Value::Object(after)) => {
            for key in before.keys().chain(after.keys()) {
                if before.get(key) != after.get(key) {
                    return match (before.get(key), after.get(key)) {
                        (Some(a), Some(b)) => format!("{key}.{}", difference(a, b)),
                        _ => key.clone(),
                    };
                }
            }
        }
        (serde_json::Value::Array(before), serde_json::Value::Array(after)) => {
            for (index, (a, b)) in before.iter().zip(after).enumerate() {
                if a != b {
                    return format!("[{index}].{}", difference(a, b));
                }
            }
        }
        _ => {}
    }
    format!("({before} vs {after})")
}

fn object_ids(objects: &[zc_project::Object3D], ids: &mut BTreeSet<Uuid>) -> Result<(), String> {
    for object in objects {
        insert(ids, object.id)?;
        if let zc_project::Object3DKind::Group { children, .. } = &object.kind {
            object_ids(children, ids)?;
        }
    }
    Ok(())
}

fn effect_ids(
    effects: &[zc_project::EffectInstance],
    ids: &mut BTreeSet<Uuid>,
) -> Result<(), String> {
    for effect in effects {
        insert(ids, effect.id)?;
        if let zc_project::EffectKind::EffectGroup { children, .. } = &effect.kind {
            effect_ids(children, ids)?;
        }
    }
    Ok(())
}

fn layer_refs(
    layer: &Layer,
    ids: &mut BTreeSet<Uuid>,
    targets: &mut Vec<Uuid>,
    layer_ids: &mut BTreeSet<Uuid>,
) -> Result<(), String> {
    insert(ids, layer.id)?;
    layer_ids.insert(layer.id);
    effect_ids(&layer.effects, ids)?;
    match &layer.kind {
        LayerKind::Scene3D { objects, .. } => object_ids(objects, ids)?,
        LayerKind::PrecompRef { composition_id } => targets.push(*composition_id),
        LayerKind::Composite { layers } => {
            for layer in layers {
                layer_refs(layer, ids, targets, layer_ids)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn insert(ids: &mut BTreeSet<Uuid>, id: Uuid) -> Result<(), String> {
    ids.insert(id)
        .then_some(())
        .ok_or_else(|| format!("duplicate UUID {id}"))
}

fn composition_refs(
    project: &Project,
    active: &mut BTreeSet<Uuid>,
    complete: &mut BTreeSet<Uuid>,
    graph: &BTreeMap<Uuid, Vec<Uuid>>,
    id: Uuid,
) -> Result<(), String> {
    if complete.contains(&id) {
        return Ok(());
    }
    if !active.insert(id) {
        return Err(format!("composition cycle at {id}"));
    }
    for target in &graph[&id] {
        if !project.compositions.contains_key(target) {
            return Err(format!("missing composition {target}"));
        }
        composition_refs(project, active, complete, graph, *target)?;
    }
    active.remove(&id);
    complete.insert(id);
    Ok(())
}

fn references(session: &Session) -> Result<(), String> {
    let project = &session.project;
    for id in project
        .composition_ids
        .values()
        .copied()
        .chain(session.document().active_composition_id)
    {
        if !project.compositions.contains_key(&id) {
            return Err(format!("dangling composition alias {id}"));
        }
    }
    let mut ids = BTreeSet::new();
    let mut graph = BTreeMap::new();
    let media = project
        .media
        .iter()
        .map(|item| item.id.to_string())
        .collect::<BTreeSet<_>>();
    for item in &project.media {
        insert(&mut ids, item.id)?;
        if let Some(asset) = &item.asset_id
            && !project.assets.contains_key(asset)
        {
            return Err(format!("missing asset {asset}"));
        }
    }
    for seq in std::iter::once(&project.sequence).chain(project.compositions.values()) {
        insert(&mut ids, seq.id)?;
        let targets = graph.entry(seq.id).or_insert_with(Vec::new);
        let mut layers = BTreeSet::new();
        for track in &seq.video_tracks {
            insert(&mut ids, track.id)?;
            for clip in &track.clips {
                insert(&mut ids, clip.id)?;
                layer_refs(&clip.layer, &mut ids, targets, &mut layers)?;
            }
        }
        for track in &seq.audio_tracks {
            insert(&mut ids, track.id)?;
            for clip in &track.clips {
                insert(&mut ids, clip.id)?;
            }
        }
        for asset in seq
            .video_tracks
            .iter()
            .flat_map(|track| &track.clips)
            .filter_map(|clip| clip.media.as_ref())
            .chain(
                seq.audio_tracks
                    .iter()
                    .flat_map(|track| &track.clips)
                    .filter_map(|clip| clip.media.as_ref()),
            )
        {
            if !project.assets.contains_key(asset) && !media.contains(asset) {
                return Err(format!("dangling clip media {asset}"));
            }
        }
        for layer in seq
            .layer_masks
            .keys()
            .chain(seq.precomp_offsets.keys())
            .chain(seq.camera_layer_objects.keys())
            .chain(seq.scene_backdrops.keys())
            .chain(seq.layer_3d_props.keys())
        {
            if !layers.contains(layer) {
                return Err(format!("stale layer side table for {layer}"));
            }
        }
        for masks in seq.layer_masks.values() {
            let mask_ids: BTreeSet<_> = masks.iter().map(|mask| &mask.id).collect();
            if mask_ids.len() != masks.len() {
                return Err("duplicate mask IDs on a layer".to_owned());
            }
        }
        for track in seq.track_layer_input_ids.keys() {
            if !seq
                .video_tracks
                .iter()
                .any(|candidate| candidate.id == *track)
            {
                return Err(format!("stale layer input alias for track {track}"));
            }
        }
        let mut groups = BTreeMap::new();
        for group in seq
            .markers
            .iter()
            .filter_map(|marker| marker.group.as_ref())
        {
            if groups
                .insert(&group.name, group)
                .is_some_and(|other| other != group)
            {
                return Err(format!("conflicting marker group {}", group.name));
            }
        }
    }
    let mut complete = BTreeSet::new();
    for &id in graph.keys() {
        composition_refs(project, &mut BTreeSet::new(), &mut complete, &graph, id)?;
    }
    for track in &session.document().video_tracks {
        for clip in &track.clips {
            let parents: BTreeMap<_, _> = clip
                .objects_3d
                .iter()
                .map(|obj| (&obj.id, obj.parent_id.as_ref()))
                .collect();
            if parents.len() != clip.objects_3d.len() {
                return Err(format!("duplicate object ID in {}", clip.id));
            }
            for id in parents.keys() {
                let mut visited = BTreeSet::new();
                let mut current = Some(*id);
                while let Some(id) = current {
                    if !visited.insert(id) {
                        return Err(format!("object parent cycle at {id}"));
                    }
                    current = *parents
                        .get(id)
                        .ok_or_else(|| format!("missing object parent {id}"))?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn generated_command_sequences_obey_document_contracts() {
    for seed in SEEDS {
        let mut rng = seed;
        let mut steps: Vec<_> = (0..COMMAND_COUNT)
            .map(|kind| Step {
                kind,
                input: next(&mut rng),
            })
            .collect();
        for index in (1..steps.len()).rev() {
            steps.swap(index, next(&mut rng) as usize % (index + 1));
        }
        // Reset is sampled last so every sweep exercises the rich starting document.
        steps.sort_by_key(|step| step.kind == 0);
        if let Err(failure) = run(&steps) {
            // Find a deletion-minimal reproducer of this specific failure.
            let mut index = 0;
            while index < steps.len() {
                let mut shorter = steps.clone();
                shorter.remove(index);
                if run(&shorter).err().as_deref() == Some(&failure) {
                    steps = shorter;
                    index = 0;
                } else {
                    index += 1;
                }
            }
            let mut session = fixture();
            let commands: Vec<_> = steps
                .iter()
                .map(|&step| {
                    let command = command(&session, step);
                    let _ = check_step(&mut session, step);
                    command
                })
                .collect();
            panic!("seed {seed:#x}: {failure}\ncommands: {commands:?}\nrecipes: {steps:?}");
        }
    }
}

fn native_roundtrip(project: &Project) {
    let saved = zc_project::save_zcraft_to_bytes(project).unwrap();
    let loaded = zc_project::load_zcraft_from_bytes(&saved).unwrap();
    assert!(
        saved == zc_project::save_zcraft_to_bytes(&loaded).unwrap(),
        "saving the loaded project changed the archive at {}",
        difference(
            &serde_json::to_value(project).unwrap(),
            &serde_json::to_value(&loaded).unwrap()
        )
    );
}

fn pz_timing(sequence: &Sequence) -> Vec<(String, f64, f64)> {
    sequence
        .video_tracks
        .iter()
        .flat_map(|track| &track.clips)
        .map(|clip| (clip.name.clone(), clip.start, clip.length))
        .chain(
            sequence
                .audio_tracks
                .iter()
                .flat_map(|track| &track.clips)
                .map(|clip| (clip.name.clone(), clip.start, clip.length)),
        )
        .collect()
}

#[test]
fn generated_formats_round_trip() {
    for seed in SEEDS {
        let mut session = fixture();
        let command = Command::SetProjectName {
            name: format!("Project {seed:#x}"),
        };
        session.execute(command.clone()).unwrap();
        let project = session.to_project();
        let result = catch_unwind(|| {
            native_roundtrip(&project);
            let saved = zc_project::export_pz_to_bytes(&project).unwrap();
            let loaded = zc_project::import_pz_from_bytes(&saved).unwrap().project;
            assert_eq!(project.name, loaded.name);
            assert_eq!(project.sequence.resolution, loaded.sequence.resolution);
            assert_eq!(project.sequence.fps, loaded.sequence.fps);
            assert_eq!(project.sequence.markers, loaded.sequence.markers);
            assert_eq!(pz_timing(&project.sequence), pz_timing(&loaded.sequence));
            assert_eq!(project.compositions.len(), loaded.compositions.len());
            let before = &project.sequence.video_tracks[0].clips;
            let after = &loaded.sequence.video_tracks[0].clips;
            assert_eq!(before.len(), after.len());
            for (before, after) in before.iter().zip(after) {
                assert_eq!(
                    std::mem::discriminant(&before.layer.kind),
                    std::mem::discriminant(&after.layer.kind)
                );
                let before_opacity = &before.layer.opacity;
                let after_opacity = &after.layer.opacity;
                assert_eq!(before_opacity.expression, after_opacity.expression);
                for frame in [0.0, 4.0, 10.0, 16.0] {
                    assert!(
                        (evaluate(before_opacity, frame) - evaluate(after_opacity, frame)).abs()
                            < 1e-8
                    );
                }
                assert_eq!(
                    project
                        .sequence
                        .layer_masks
                        .get(&before.layer.id)
                        .map(Vec::len),
                    loaded
                        .sequence
                        .layer_masks
                        .get(&after.layer.id)
                        .map(Vec::len),
                );
                assert_eq!(before.layer.effects.len(), after.layer.effects.len());
            }
            for asset in project.assets.values() {
                assert!(
                    loaded
                        .assets
                        .values()
                        .any(|imported| imported.bytes == asset.bytes)
                );
            }
        });
        assert!(result.is_ok(), "seed {seed:#x}, commands: [{command:?}]");
    }
}

fn evaluate(track: &zc_project::PropertyTrack, frame: f64) -> f64 {
    if track.keyframes.is_empty() {
        return track.value.as_f64().unwrap();
    }
    let mut dynamic = zc_anim::DynamicProperty::new_animated(
        track
            .keyframes
            .iter()
            .map(|key| {
                let mut result = zc_anim::Keyframe::bezier(
                    key.frame,
                    key.value.as_f64().unwrap(),
                    key.control_points[0],
                    key.control_points[1],
                );
                result.set_cm3_tween_code(key.tween as u16);
                result
            })
            .collect(),
    );
    dynamic.animated = track.animated;
    dynamic.static_behavior = match track.static_behavior {
        zc_project::StaticBehavior::Constant => zc_anim::StaticBehavior::Constant,
        zc_project::StaticBehavior::Linear => zc_anim::StaticBehavior::Linear,
    };
    dynamic.evaluate(frame)
}

#[test]
fn generated_split_and_fps_round_trips_preserve_animation() {
    for seed in SEEDS {
        let mut rng = seed;
        let mut session = Session::new();
        let id = session.document().video_tracks[0].clips[0].id.clone();
        let commands = [
            Command::SetKeyframe {
                target_id: id.clone(),
                property: "opacity".to_owned(),
                frame: 0.0,
                value: json!(0.125),
                tween: Some(1),
            },
            Command::SetKeyframe {
                target_id: id.clone(),
                property: "opacity".to_owned(),
                frame: 120.0,
                value: json!(0.875),
                tween: Some([0, 1, 3, 0x101][(next(&mut rng) % 4) as usize]),
            },
            Command::SplitClip {
                clip_id: id,
                at_frame: (next(&mut rng) % 100 + 20) as f64,
            },
            Command::SetFps { fps: 24.0 },
            Command::SetFps { fps: 30.0 },
        ];
        for command in &commands[..2] {
            session.execute(command.clone()).unwrap();
        }
        let original = session.project.sequence.video_tracks[0].clips[0].clone();
        session.execute(commands[2].clone()).unwrap();
        let split = session.project.sequence.clone();
        for frame in 0..original.length as u32 {
            let frame = f64::from(frame);
            let part = split.video_tracks[0]
                .clips
                .iter()
                .find(|clip| clip.start <= frame && frame < clip.start + clip.length)
                .unwrap();
            for (before, after) in [
                (&original.layer.opacity, &part.layer.opacity),
                (&original.time_curve, &part.time_curve),
            ] {
                assert!(
                    (evaluate(before, frame) - evaluate(after, frame - part.start)).abs() < 1e-8,
                    "seed {seed:#x}, commands: {:?}, frame {frame}",
                    &commands[..3]
                );
            }
        }
        for command in &commands[3..] {
            session.execute(command.clone()).unwrap();
        }
        let actual = &session.project.sequence;
        assert_eq!(
            split.video_tracks[0].clips.len(),
            actual.video_tracks[0].clips.len(),
            "seed {seed:#x}, commands: {commands:?}"
        );
        for (before, after) in split.video_tracks[0]
            .clips
            .iter()
            .zip(&actual.video_tracks[0].clips)
        {
            assert!(
                (before.start - after.start).abs() < 1e-8
                    && (before.length - after.length).abs() < 1e-8,
                "seed {seed:#x}, commands: {commands:?}"
            );
            assert_eq!(
                before.layer.opacity.keyframes.len(),
                after.layer.opacity.keyframes.len(),
                "seed {seed:#x}, commands: {commands:?}"
            );
            for (left, right) in before
                .layer
                .opacity
                .keyframes
                .iter()
                .zip(&after.layer.opacity.keyframes)
            {
                assert!(
                    (left.frame - right.frame).abs() < 1e-8,
                    "seed {seed:#x}, commands: {commands:?}"
                );
            }
        }
    }
}

#[test]
fn generated_preview_keys_agree_with_pixels() {
    let mut engine = match zc_render::engine::ProjectRenderEngine::new_headless() {
        Ok(engine) => engine,
        Err(error) if std::env::var_os("ZOIDCRAFT_REQUIRE_GPU").is_none() => {
            eprintln!("skipping GPU pixel comparison: {error}");
            return;
        }
        Err(error) => panic!("GPU required for preview key test: {error}"),
    };
    let mut project = Project::new_cm3_default();
    project.sequence.resolution = [32, 32];
    let clip = &project.sequence.video_tracks[0].clips[0];
    let id = clip.id.to_string();
    project.sequence.scene_backdrops.insert(
        clip.layer.id,
        zc_project::SceneBackdrop {
            mode: 1,
            color: [0.0; 3],
            opacity: zc_project::PropertyTrack::number(1.0),
        },
    );
    let mut session = Session::from_project(project, zc_plugin::PluginRegistry::new());
    let mut pictures = BTreeMap::new();
    for seed in SEEDS {
        let command = Command::SetPropertyValue {
            target_id: id.clone(),
            property: "backgroundColor".to_owned(),
            value: json!([(seed % 127) as f64 / 127.0, 0.25, 0.5]),
        };
        session.execute(command.clone()).unwrap();
        let fingerprint = FrameFingerprint::new(&session.project, None, &session.plugins);
        let mut rebuilt = Session::from_project(session.project.clone(), session.plugins.clone());
        rebuilt.sync_to_project();
        let full = FrameFingerprint::new(&rebuilt.project, None, &rebuilt.plugins);
        for frame in [0.0, 15.0] {
            let key = fingerprint.frame_key(frame);
            assert_eq!(
                key,
                full.frame_key(frame),
                "seed {seed:#x}, commands: [{command:?}]"
            );
            let pixels = engine
                .render_frame_rgba8(&session.project, &session.plugins, frame, 32, 32)
                .unwrap();
            if let Some(previous) = pictures.insert(key, pixels.clone()) {
                assert_eq!(previous, pixels, "seed {seed:#x}, commands: [{command:?}]");
            }
        }
    }
    assert!(
        pictures.values().collect::<BTreeSet<_>>().len() > 1,
        "preview edits should change the rendered picture"
    );
}

#[test]
fn undo_restores_the_deleted_active_composition() {
    let mut session = Session::new();
    let create = Command::CreateComposition {
        name: "Child".to_owned(),
        resolution: [32, 32],
        fps: 30,
        length_frames: 24,
    };
    session.execute(create).unwrap();
    let id = *session.project.compositions.keys().next().unwrap();
    session
        .execute(Command::SetActiveComposition { comp_id: Some(id) })
        .unwrap();
    session.mark_saved();
    let before = session.snapshot();
    session
        .execute(Command::DeleteComposition { comp_id: id })
        .unwrap();
    assert_eq!(session.document().active_composition_id, None);
    session.execute(Command::Undo).unwrap();
    assert!(same_state(&before, &session.snapshot()));
    assert!(!session.is_dirty());
    session.execute(Command::Redo).unwrap();
    assert_eq!(session.document().active_composition_id, None);
    assert!(session.is_dirty());
}

#[test]
fn nonfinite_clipboard_and_mask_values_fail_atomically() {
    let mut session = fixture();
    let clip = Uuid::parse_str(&session.document().video_tracks[0].clips[1].id).unwrap();
    let mut snapshots = session.copy_clips(&[clip]).unwrap();
    snapshots[0]
        .clip
        .properties
        .get_mut("time")
        .unwrap()
        .keyframes[0]
        .frame = f64::NAN;
    let mut mask = generate::layer_mask("broken".to_owned(), "Broken".to_owned(), 0.0, false);
    mask.path
        .keyframes
        .push(zc_project::PropertyKeyframe::linear(
            f64::INFINITY,
            zc_project::PropertyValue::Number(0.0),
        ));
    let commands = [
        Command::PasteClips {
            clips: snapshots,
            target_frame: 20.0,
        },
        Command::AddLayerMask {
            clip_id: clip,
            mask,
        },
        Command::AddClip {
            track_id: session.document().video_tracks[0].id.clone(),
            kind: "scene".to_owned(),
            name: None,
            start: f64::MAX,
            length: f64::MAX,
        },
    ];
    let before = session.snapshot();
    let before_history = history(&session);
    for command in commands {
        let id = command.id();
        assert!(
            session.execute(command).is_err(),
            "{id} accepted an invalid value"
        );
        assert!(
            same_state(&before, &session.snapshot()),
            "{id} changed state"
        );
        assert_eq!(before_history, history(&session), "{id} changed history");
    }
}

#[test]
fn removing_matte_tracks_preserves_and_clears_explicit_references() {
    let mut session = Session::new();
    for name in ["Middle", "Matte"] {
        session
            .execute(Command::AddVideoTrack {
                name: Some(name.to_owned()),
            })
            .unwrap();
    }
    let mut project = session.to_project();
    let middle = project.sequence.video_tracks[1].id;
    let matte = project.sequence.video_tracks[2].id;
    project
        .sequence
        .track_layer_input_ids
        .insert(matte, "matte-input".to_owned());
    let first = &mut project.sequence.video_tracks[0];
    first.preserved.insert("trackMatte".to_owned(), json!(1));
    first
        .preserved
        .insert("matteTrackIndex".to_owned(), json!({"value": 2}));
    let mut session = Session::from_project(project, zc_plugin::PluginRegistry::new());
    session
        .execute(Command::RemoveTrack {
            track_id: middle.to_string(),
        })
        .unwrap();
    assert_eq!(
        session.project.sequence.video_tracks[0].preserved["matteTrackIndex"],
        json!({"value": 1})
    );
    session
        .execute(Command::RemoveTrack {
            track_id: matte.to_string(),
        })
        .unwrap();
    let preserved = &session.project.sequence.video_tracks[0].preserved;
    assert!(!preserved.contains_key("matteTrackIndex"));
    assert_eq!(preserved["trackMatte"], json!(0));
    assert!(
        !session
            .project
            .sequence
            .track_layer_input_ids
            .contains_key(&matte)
    );
    session.execute(Command::Undo).unwrap();
    assert_eq!(
        session.project.sequence.video_tracks[0].preserved["matteTrackIndex"],
        json!({"value": 1})
    );
}

#[test]
fn generated_extreme_keyframe_edits_keep_bezier_handles_finite() {
    for seed in SEEDS {
        let mut rng = seed;
        let mut session = Session::new();
        let clip = session.document().video_tracks[0].clips[0].id.clone();
        let endpoint = (next(&mut rng) % 7 + 2) as f64;
        let command = |frame, value| Command::SetKeyframe {
            target_id: clip.clone(),
            property: "opacity".to_owned(),
            frame,
            value: json!(value),
            tween: Some(0x101),
        };
        let first = command(0.0, -f64::MAX);
        let second = command(endpoint, -f64::MAX / 2.0);
        session.execute(first.clone()).unwrap();
        session.execute(second.clone()).unwrap();
        session
            .set_keyframe_bezier_handles(
                &clip,
                "opacity",
                0.0,
                [[-1.0, 0.0], [1.0, f64::MAX / 8.0]],
                true,
                Some(0x101),
            )
            .unwrap();
        let edit = command(endpoint, f64::MAX);
        session.execute(edit.clone()).unwrap();
        assert!(
            zc_project::validate_finite_floats(&session.snapshot()).is_ok(),
            "seed {seed:#x}, commands: [{first:?}, {second:?}, set Bezier handles, {edit:?}]"
        );
    }
}

#[test]
fn overflowing_fps_conversion_is_atomic_across_compositions() {
    let mut session = Session::new();
    session
        .execute(Command::CreateComposition {
            name: "Child".to_owned(),
            resolution: [32, 32],
            fps: 30,
            length_frames: 24,
        })
        .unwrap();
    let id = *session.project.compositions.keys().next().unwrap();
    session
        .execute(Command::SetActiveComposition { comp_id: Some(id) })
        .unwrap();
    session
        .execute(Command::AddMarker {
            frame: f64::MAX,
            name: "Far future".to_owned(),
            color: None,
        })
        .unwrap();
    let before = session.snapshot();
    let before_history = history(&session);
    assert!(session.execute(Command::SetFps { fps: 60.0 }).is_err());
    assert!(same_state(&before, &session.snapshot()));
    assert_eq!(before_history, history(&session));
}

#[test]
fn inserting_tracks_keeps_every_matte_on_its_source() {
    let mut session = Session::new();
    for name in ["Matte", "Other"] {
        session
            .execute(Command::AddVideoTrack {
                name: Some(name.to_owned()),
            })
            .unwrap();
    }
    let mut project = session.to_project();
    let tracks = &mut project.sequence.video_tracks;
    // The first track is cut out by the track above, the second one by a numbered track.
    tracks[0]
        .preserved
        .insert("trackMatte".to_owned(), json!(1));
    tracks[1]
        .preserved
        .insert("trackMatte".to_owned(), json!(3));
    tracks[1]
        .preserved
        .insert("matteTrackIndex".to_owned(), json!(2));
    let mut session = Session::from_project(project, zc_plugin::PluginRegistry::new());
    session
        .execute(Command::InsertVideoTrack {
            index: 1,
            name: None,
        })
        .unwrap();
    let tracks = &session.project.sequence.video_tracks;
    assert_eq!(tracks[0].preserved["matteTrackIndex"], json!(2));
    assert_eq!(
        tracks[0].clips[0].layer.preserved["matteTrackIndex"],
        json!(2)
    );
    assert_eq!(tracks[2].preserved["matteTrackIndex"], json!(3));
    // A track on top moves nothing.
    session
        .execute(Command::InsertVideoTrack {
            index: 4,
            name: None,
        })
        .unwrap();
    let tracks = &session.project.sequence.video_tracks;
    assert_eq!(tracks[0].preserved["matteTrackIndex"], json!(2));
    assert_eq!(tracks[2].preserved["matteTrackIndex"], json!(3));
}

#[test]
fn precomposing_moves_bypassed_effects_mattes_and_layer_inputs() {
    for matte_is_selected in [true, false] {
        let mut session = Session::new();
        session
            .execute(Command::AddVideoTrack { name: None })
            .unwrap();
        let matte_track = session.document().video_tracks[1].id.clone();
        let clip = session.document().video_tracks[0].clips[0].id.clone();
        let matte = session
            .execute(Command::AddClip {
                track_id: matte_track.clone(),
                kind: "text_2d".to_owned(),
                name: None,
                start: 0.0,
                length: 30.0,
            })
            .unwrap()["clip_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let effect = session
            .execute(Command::AddEffect {
                clip_id: clip.clone(),
                kind: "boxblur".to_owned(),
                name: None,
            })
            .unwrap()["effect_id"]
            .as_str()
            .unwrap()
            .to_owned();
        session
            .execute(Command::SetEffectsBypassed {
                clip_id: clip.clone(),
                effect_ids: vec![effect.clone()],
                bypassed: true,
            })
            .unwrap();
        let mut project = session.to_project();
        project.sequence.motion_blur.enabled = true;
        project.sequence.video_tracks[0].clips[0]
            .layer
            .preserved
            .insert("matteType".to_owned(), json!(1));
        project
            .sequence
            .track_layer_input_ids
            .insert(Uuid::parse_str(&matte_track).unwrap(), "input".to_owned());
        let mut session = Session::from_project(project, zc_plugin::PluginRegistry::new());

        let mut clip_ids = vec![Uuid::parse_str(&clip).unwrap()];
        if matte_is_selected {
            clip_ids.push(Uuid::parse_str(&matte).unwrap());
        }
        session
            .execute(Command::PrecomposeClips {
                clip_ids,
                name: "Child".to_owned(),
            })
            .unwrap();
        let effect = Uuid::parse_str(&effect).unwrap();
        assert!(session.project.sequence.bypassed_effects.is_empty());
        let child = session.project.compositions.values().next().unwrap();
        assert!(child.bypassed_effects.contains(&effect));
        assert!(child.motion_blur.enabled);
        let clip = &child.video_tracks[0].clips[0];
        let mode = ["matteType", "trackMatte"]
            .into_iter()
            .find_map(|key| clip.preserved.get(key).or(clip.layer.preserved.get(key)));
        if matte_is_selected {
            assert_eq!(mode, Some(&json!(1)));
            assert_eq!(
                child.track_layer_input_ids.get(&child.video_tracks[1].id),
                Some(&"input".to_owned())
            );
        } else {
            // The matte stayed outside, so nothing inside may take its place.
            assert_eq!(mode, Some(&json!(0)));
            assert!(child.track_layer_input_ids.is_empty());
        }
    }
}
