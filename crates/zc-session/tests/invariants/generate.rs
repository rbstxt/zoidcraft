use serde_json::json;
use zc_project::{
    LayerMask, MarkerGroup, PresetShapeKind, PropertyTrack, PropertyValue, SequenceControlKind,
    Uuid,
};
use zc_session::{Command, Session};

// The recipes are resolved against the current document, so deleting earlier
// steps during shrinking doesn't leave behind random UUID literals.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub kind: usize,
    pub input: u64,
}

pub fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

macro_rules! recipes {
    ($step:expr; $($pattern:pat => $command:expr),+ $(,)?) => {{
        const COUNT: usize = [$(stringify!($pattern)),+].len();
        const _: () = assert!(COUNT == COMMAND_COUNT);
        let mut index = $step.kind % COUNT;
        let command = loop {
            $(if index == 0 { break $command; } index -= 1;)+
            unreachable!("recipe index {index} exceeds {COUNT}");
        };
        match &command { $($pattern => ()),+ }
        command
    }};
}

pub fn command(session: &Session, step: Step) -> Command {
    use Command::*;
    let input = step.input;
    let valid = input & 3 != 0;
    let flag = input & 4 != 0;
    let index = ((input >> 12) % 8) as usize;
    let number = match (input >> 3) & 15 {
        0 => f64::NAN,
        1 => f64::INFINITY,
        2 => f64::NEG_INFINITY,
        3 => f64::MAX,
        4 => -f64::MAX,
        5 => -0.5,
        _ => f64::from(((input >> 8) % 40) as u32) + 0.25,
    };
    let frame = if valid && input & 0x10000 != 0 {
        index as f64 + 1.0
    } else {
        number
    };
    let doc = session.document();
    let pick = |len: usize| index % len.max(1);
    let video = doc.video_tracks.get(pick(doc.video_tracks.len()));
    let audio = doc.audio_tracks.get(pick(doc.audio_tracks.len()));
    let find_clip = |kind: &str| {
        valid
            .then(|| {
                doc.video_tracks
                    .iter()
                    .flat_map(|track| &track.clips)
                    .find(|clip| clip.kind == kind)
            })
            .flatten()
    };
    let scene = find_clip("scene");
    let shape = find_clip("zoidium:shape-plus/shape-layer");
    let preset = find_clip("preset_shape");
    let precomp = find_clip("zoidium:precomp-plus/precomp");
    let clip = if flag {
        scene.or(shape)
    } else {
        shape.or(scene)
    }
    .or_else(|| {
        video
            .and_then(|track| track.clips.get(pick(track.clips.len())))
            .filter(|_| valid)
    });
    let clip_id = || clip.map(|clip| clip.id.clone()).unwrap_or_default();
    let scene_id = || {
        scene
            .or(clip)
            .map(|clip| clip.id.clone())
            .unwrap_or_default()
    };
    let uuid = |id: &str| Uuid::parse_str(id).unwrap_or_default();
    let shape_id = shape.map_or_else(|| uuid(&clip_id()), |clip| uuid(&clip.id));
    let object_id = || {
        scene
            .and_then(|clip| clip.objects_3d.get(pick(clip.objects_3d.len())))
            .map(|object| object.id.clone())
            .unwrap_or_default()
    };
    let effect_id = || {
        clip.and_then(|clip| clip.effects.get(pick(clip.effects.len())))
            .map(|effect| effect.id.clone())
            .unwrap_or_default()
    };
    let track_id = || {
        if flag { audio } else { video }
            .filter(|_| valid)
            .map(|track| track.id.clone())
            .unwrap_or_default()
    };
    let seq = session.active_sequence();
    let comp = session
        .project
        .compositions
        .keys()
        .nth(pick(session.project.compositions.len()))
        .copied();
    let comp_id = if valid {
        comp.unwrap_or_default()
    } else {
        Uuid::nil()
    };
    let mask_id = || {
        seq.layer_masks
            .values()
            .flatten()
            .next()
            .map(|mask| mask.id.clone())
            .unwrap_or_default()
    };
    let marker = if valid {
        pick(seq.markers.len())
    } else {
        usize::MAX
    };
    let control_id = || {
        seq.controls
            .get(pick(seq.controls.len()))
            .map(|control| control.id.clone())
            .unwrap_or_default()
    };
    let name = || {
        if valid {
            format!("Generated {index}")
        } else {
            String::new()
        }
    };
    let target = || if flag { object_id() } else { clip_id() };
    let property = || if flag { "position" } else { "opacity" }.to_owned();
    let value = || {
        if flag {
            json!([frame, 1, 2])
        } else {
            json!(frame / 40.0)
        }
    };
    let mask = || layer_mask(format!("generated-{index}"), name(), frame, flag);
    recipes!(step;
        NewProject => NewProject,
        SetProjectName { .. } => SetProjectName { name: name() },
        SetResolution { .. } => SetResolution { width: if valid { 32 + index as u32 } else { 0 }, height: 32 },
        SetFps { .. } => SetFps { fps: if valid { [24., 30., 60.][index % 3] } else { number } },
        SetSequenceLength { .. } => SetSequenceLength { frames: if valid { frame * 30.0 } else { number } },
        Undo => Undo,
        Redo => Redo,
        SetFrame { .. } => SetFrame { frame },
        StepFrame { .. } => StepFrame { delta: frame },
        TogglePlay => TogglePlay,
        SetSpeed { .. } => SetSpeed { speed: frame },
        ToggleLoop => ToggleLoop,
        SetWorkAreaBoundary { .. } => SetWorkAreaBoundary { start: flag },
        AddVideoTrack { .. } => AddVideoTrack { name: flag.then(name) },
        AddAudioTrack { .. } => AddAudioTrack { name: flag.then(name) },
        InsertVideoTrack { .. } => InsertVideoTrack { index, name: flag.then(name) },
        InsertAudioTrack { .. } => InsertAudioTrack { index, name: flag.then(name) },
        RemoveTrack { .. } => RemoveTrack { track_id: track_id() },
        SetTrackEnabled { .. } => SetTrackEnabled { track_id: track_id(), enabled: flag },
        SetTrackSolo { .. } => SetTrackSolo { track_id: track_id(), solo: flag },
        SetTrackLocked { .. } => SetTrackLocked { track_id: track_id(), locked: flag },
        AddClip { .. } => AddClip {
            track_id: if flag { audio } else { video }.map(|track| track.id.clone()).unwrap_or_default(),
            kind: if flag { "audio" } else { ["scene", "shape_plus", "shape2d", "precomp"][index % 4] }.to_owned(),
            name: flag.then(name), start: frame * 48.0, length: if valid { 24.0 } else { number },
        },
        MoveClip { .. } => MoveClip { clip_id: clip_id(), target_track_id: flag.then(track_id), start: frame * 40.0 },
        TrimClipLeft { .. } => TrimClipLeft { clip_id: clip_id(), delta_frames: frame, rate_stretch: flag },
        TrimClipRight { .. } => TrimClipRight { clip_id: clip_id(), delta_frames: frame, rate_stretch: flag },
        SplitClip { .. } => SplitClip { clip_id: clip_id(), at_frame: clip.map_or(frame, |clip| clip.start + clip.length / 2.0) },
        DuplicateClip { .. } => DuplicateClip { clip_id: clip_id() },
        DeleteClip { .. } => DeleteClip { clip_id: clip_id() },
        AddObject3D { .. } => AddObject3D {
            clip_id: scene_id(), parent_id: flag.then(object_id).filter(|id| !id.is_empty()),
            kind: ["group", "shape", "text", "camera"][index % 4].to_owned(), name: Some(name()),
        },
        DeleteObject3D { .. } => DeleteObject3D { clip_id: scene_id(), object_id: object_id() },
        DuplicateObject3D { .. } => DuplicateObject3D { clip_id: scene_id(), object_id: object_id() },
        ReorderObject3D { .. } => ReorderObject3D { clip_id: scene_id(), object_id: object_id(), parent_id: flag.then(object_id), index },
        AddEffect { .. } => AddEffect { clip_id: clip_id(), kind: if flag { "effectGroup" } else { "blur" }.to_owned(), name: Some(name()) },
        AddEffectToGroup { .. } => AddEffectToGroup { clip_id: clip_id(), group_id: effect_id(), kind: "boxblur".to_owned(), name: Some(name()) },
        DeleteEffect { .. } => DeleteEffect { clip_id: clip_id(), effect_id: effect_id() },
        DuplicateEffect { .. } => DuplicateEffect { clip_id: clip_id(), effect_id: effect_id() },
        ReorderEffect { .. } => ReorderEffect { clip_id: clip_id(), effect_id: effect_id(), index },
        SetEffectsBypassed { .. } => SetEffectsBypassed { clip_id: clip_id(), effect_ids: vec![effect_id()], bypassed: flag },
        SetPropertyValue { .. } => SetPropertyValue { target_id: target(), property: property(), value: value() },
        TogglePropertyAnimated { .. } => TogglePropertyAnimated { target_id: target(), property: property(), frame },
        SetKeyframe { .. } => SetKeyframe { target_id: target(), property: property(), frame, value: value(), tween: Some(index as u16) },
        DeleteKeyframe { .. } => DeleteKeyframe { target_id: target(), property: property(), frame },
        SetExpression { .. } => SetExpression { target_id: target(), property: property(), expression: flag.then(|| "time * 2".to_owned()) },
        RemoveProperty { .. } => RemoveProperty { target_id: target(), property: property() },
        ResetPropertyList { .. } => ResetPropertyList { target_id: target() },
        ResetProperty { .. } => ResetProperty { target_id: target(), property: property() },
        RunPluginCommand { .. } => RunPluginCommand { plugin_id: "missing".to_owned(), command_id: "none".to_owned(), properties: Default::default() },
        EnablePlugin { .. } => EnablePlugin { plugin_id: if valid { "shape-plus" } else { "" }.to_owned() },
        DisablePlugin { .. } => DisablePlugin { plugin_id: if valid { "shape-plus" } else { "" }.to_owned() },
        DisableAllOptionalPlugins => DisableAllOptionalPlugins,
        InspectState => InspectState,
        ListCommands => ListCommands,
        ListPlugins => ListPlugins,
        UpdateShapePlusPayload { .. } => UpdateShapePlusPayload { clip_id: shape_id, payload: if valid { zc_render::shape_plus::default_shape_plus_payload() } else { json!([]) } },
        AddLayerMask { .. } => AddLayerMask { clip_id: shape_id, mask: mask() },
        UpdateLayerMask { .. } => UpdateLayerMask { clip_id: shape_id, mask_id: mask_id(), mask: mask() },
        RemoveLayerMask { .. } => RemoveLayerMask { clip_id: shape_id, mask_id: mask_id() },
        ReorderLayerMask { .. } => ReorderLayerMask { clip_id: shape_id, mask_id: mask_id(), to_index: index },
        DuplicateLayerMask { .. } => DuplicateLayerMask { clip_id: shape_id, mask_id: mask_id() },
        CreateComposition { .. } => CreateComposition { name: name(), resolution: [32, 32], fps: if valid { 30 } else { 0 }, length_frames: 120 },
        RenameComposition { .. } => RenameComposition { comp_id, name: name() },
        DuplicateComposition { .. } => DuplicateComposition { comp_id },
        DeleteComposition { .. } => DeleteComposition { comp_id },
        PrecomposeClips { .. } => PrecomposeClips { clip_ids: vec![uuid(&clip_id())], name: name() },
        SetActiveComposition { .. } => SetActiveComposition { comp_id: flag.then_some(comp_id).or(comp.filter(|_| valid)) },
        SetPrecompClipTarget { .. } => SetPrecompClipTarget { clip_id: precomp.map_or(Uuid::nil(), |clip| uuid(&clip.id)), composition_id: comp_id },
        UpdateLayerPreserved { .. } => UpdateLayerPreserved { clip_id: uuid(&clip_id()), key: "generated".to_owned(), value: flag.then(|| json!(index)) },
        SetPresetShapeKind { .. } => SetPresetShapeKind { clip_id: preset.map_or(Uuid::nil(), |clip| uuid(&clip.id)), shape_kind: PresetShapeKind::Ellipse },
        SplitText3DIntoLetters { .. } => SplitText3DIntoLetters { clip_id: uuid(&scene_id()), object_id: uuid(&object_id()) },
        AddMarker { .. } => AddMarker { frame, name: name(), color: None },
        UpdateMarker { .. } => UpdateMarker { index: marker, frame, name: name(), color: None },
        DeleteMarker { .. } => DeleteMarker { index: marker },
        AssignMarkerGroup { .. } => AssignMarkerGroup { index: marker, group: flag.then(|| MarkerGroup { name: "Group".to_owned(), color: "#aa6633".to_owned(), hidden: false }) },
        UpdateMarkerGroup { .. } => UpdateMarkerGroup { name: "Group".to_owned(), new_name: Some(name()), color: None, hidden: Some(flag) },
        RemoveMarkerGroup { .. } => RemoveMarkerGroup { name: "Group".to_owned() },
        AddSequenceControl { .. } => AddSequenceControl { name: name(), kind: SequenceControlKind::Slider, value: PropertyValue::Number(frame), min: Some(0.0), max: Some(40.0), step: None, items: None },
        UpdateSequenceControl { .. } => UpdateSequenceControl { control_id: control_id(), name: name(), value: PropertyValue::Number(frame), min: None, max: None, step: None, items: None },
        DeleteSequenceControl { .. } => DeleteSequenceControl { control_id: control_id() },
        ReorderSequenceControl { .. } => ReorderSequenceControl { control_id: control_id(), to_index: index },
        PasteClips { .. } => PasteClips {
            clips: clip.or_else(|| doc.video_tracks.iter().flat_map(|track| &track.clips).next()).map(|clip| {
                let mut clip = clip.clone();
                if !valid { clip.length = number; }
                let video_clip = flag.then(|| {
                    let id = uuid(&clip.id);
                    seq.video_tracks.iter().flat_map(|track| &track.clips).find(|source| source.id == id).cloned()
                }).flatten();
                let layer_masks = video_clip.as_ref()
                    .and_then(|source| seq.layer_masks.get(&source.layer.id)).cloned().unwrap_or_default();
                let precomp_offset = video_clip.as_ref()
                    .and_then(|source| seq.precomp_offsets.get(&source.layer.id)).copied();
                zc_session::ClipSnapshot {
                    track_kind: zc_session::TrackKind::Video, track_id: None, clip,
                    video_clip, audio_clip: None, layer_masks, precomp_offset,
                }
            }).into_iter().collect(),
            target_frame: if valid { frame * 48.0 } else { 1000.0 },
        },
        FreezeClipFrame { .. } => FreezeClipFrame { clip_id: uuid(&clip_id()), frame },
        ReverseClip { .. } => ReverseClip { clip_id: uuid(&clip_id()) },
        RelinkAsset { .. } => RelinkAsset { asset_id: session.project.assets.keys().next().filter(|_| valid).cloned().unwrap_or_default(), filename: "source.wav".to_owned(), bytes: vec![0, 1, 2] },
        PurgeUnusedAssets => PurgeUnusedAssets,
        PastePzJson { .. } => PastePzJson { json: if valid { r#"{"type":4,"name":"Generated"}"# } else { "{" }.to_owned(), hint: Some("object".to_owned()), target_clip_id: Some(scene_id()), parent_object_id: None, target_object_id: None, target_property: None, at_frame: Some(frame) },
        CopyPzJson { .. } => CopyPzJson { kind: "object".to_owned(), clip_id: Some(scene_id()), target_ids: vec![object_id()], property: None },
    )
}

pub(super) const COMMAND_COUNT: usize = 86;

pub fn layer_mask(id: String, name: String, feather: f64, invert: bool) -> LayerMask {
    LayerMask {
        id,
        name,
        enabled: true,
        mode: Default::default(),
        invert,
        feather,
        expansion: 0.0,
        opacity: 1.0,
        closed: true,
        locked: false,
        outline_color: String::new(),
        vertex_ids: Vec::new(),
        vertex_modes: Default::default(),
        path: PropertyTrack::constant(PropertyValue::Json(json!({"commands": []}))),
        preserved: Default::default(),
    }
}
