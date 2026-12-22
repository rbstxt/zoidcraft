//! Content fingerprints of rendered frames.
//!
//! A [`FrameFingerprint`] maps every frame of a sequence to a 64-bit key of exactly what that
//! frame's picture depends on, so finished frames can be kept across edits: an edit changes the
//! keys of the frames it can affect and of no others, and undoing it restores the old keys.
//!
//! It is built in one pass over the project, once per edit. Looking up a frame's key is a binary
//! search over the clip boundaries.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;

use serde::Serialize;
use serde_json::Value;
use serde_json::ser::{CharEscape, Formatter, Serializer};
use zc_plugin::PluginRegistry;
use zc_project::{
    AssetRecord, Layer, LayerKind, Project, Sequence, SequenceControl, Uuid, VideoClip,
};

use crate::effects::canonical_effect_id;
use crate::engine::{hash_asset_record, uses_track_matte};

/// 64-bit content hash fed one machine word at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContentHash(u64);

impl ContentHash {
    const SEED: Self = Self(0xcbf2_9ce4_8422_2325);

    #[inline]
    fn word(&mut self, word: u64) {
        let mixed = (self.0 ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }

    fn f64(&mut self, value: f64) {
        self.word(value.to_bits());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.word(bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut word = [0_u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.word(u64::from_le_bytes(word));
        }
    }

    fn uuid(&mut self, id: Uuid) {
        self.bytes(id.as_bytes());
    }
}

/// Folds extra discriminators (preview size, camera override, ...) into a frame key.
#[must_use]
pub fn mix_key(key: u64, salts: &[u64]) -> u64 {
    let mut hash = ContentHash(key);
    for &salt in salts {
        hash.word(salt);
    }
    hash.0
}

/// Fingerprint of all enabled plugins and their configuration values.
#[must_use]
pub fn plugin_registry_hash(plugins: &PluginRegistry) -> u64 {
    let refs = References::default();
    let mut scan = Scan::new(&refs);
    for id in plugins.enabled_ids() {
        scan.add(id);
        scan.add(&plugins.plugin_config(id));
    }
    scan.hash.0
}

fn asset_hash(record: &AssetRecord) -> u64 {
    let mut hash = ContentHash(hash_asset_record(record));
    // The same content can turn up later, or at another path the decoders read it from.
    hash.word(u64::from(record.missing));
    hash.word(u64::from(record.bytes.is_some()));
    hash.bytes(record.url.as_deref().unwrap_or_default().as_bytes());
    hash.0
}

/// What a clip's picture reads besides its own content.
#[derive(Debug, Clone, Copy, Default)]
struct Reads {
    /// The sequence's `ctl_*` controls.
    controls: bool,
    /// The other clips under the playhead, visible or not.
    siblings: bool,
    /// Any clip of the sequence, or the sequence at another time.
    sequence: bool,
}

impl Reads {
    fn union(self, other: Self) -> Self {
        Self {
            controls: self.controls || other.controls,
            siblings: self.siblings || other.siblings,
            sequence: self.sequence || other.sequence,
        }
    }
}

/// Hash of a piece of the document together with what else it reads.
#[derive(Debug, Clone, Default)]
struct Content {
    hash: u64,
    reads: Reads,
    /// Compositions it embeds directly.
    compositions: Vec<Uuid>,
}

/// Strings that point from one part of the project to another.
#[derive(Default)]
struct References<'a> {
    /// Asset hash by every string an asset can be looked up with.
    assets: HashMap<&'a str, u64>,
    compositions: HashSet<Uuid>,
    /// Tracks, clips and layers of the sequence being scanned.
    layer_ids: HashSet<Uuid>,
    layer_names: HashSet<&'a str>,
    bypassed_effects: Option<&'a BTreeSet<Uuid>>,
}

/// Streams serializable values into a hash and notes the references they contain.
struct Scan<'a> {
    refs: &'a References<'a>,
    hash: ContentHash,
    compositions: Vec<Uuid>,
    text: String,
    key: String,
    in_key: bool,
    expressions: bool,
    follows: bool,
    controls: bool,
    layers: bool,
    temporal: bool,
    adjustment: bool,
}

impl<'a> Scan<'a> {
    fn new(refs: &'a References<'a>) -> Self {
        Self {
            refs,
            hash: ContentHash::SEED,
            compositions: Vec::new(),
            text: String::new(),
            key: String::new(),
            in_key: false,
            expressions: false,
            follows: false,
            controls: false,
            layers: false,
            temporal: false,
            adjustment: false,
        }
    }

    fn add<T: Serialize + ?Sized>(&mut self, value: &T) {
        // Map keys, tags and lengths all go through the formatter, so nothing is written out.
        if value
            .serialize(&mut Serializer::with_formatter(
                io::sink(),
                HashFormatter(self),
            ))
            .is_err()
        {
            // Only maps with keys JSON cannot express fail; the hash already covers the value up
            // to that point.
            self.hash.word(1);
        }
    }

    fn on_key(&mut self, key: &str) {
        self.follows |= key == "follow_position";
    }

    fn on_string(&mut self, key: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if key == "expression" {
            self.expressions = true;
            return;
        }
        if text.starts_with(['{', '[']) {
            // Material graphs and shape trees may be embedded as JSON text.
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                self.scan_value(key, &value);
            }
            return;
        }
        self.controls |= text.contains("ctl_");
        if let Ok(id) = Uuid::parse_str(text) {
            if key == "id" {
                if self
                    .refs
                    .bypassed_effects
                    .is_some_and(|bypassed| bypassed.contains(&id))
                {
                    self.hash.word(2);
                }
            } else if self.refs.compositions.contains(&id) {
                self.compositions.push(id);
            } else {
                self.layers |= self.refs.layer_ids.contains(&id);
            }
        }
        if key == "name" {
            return;
        }
        self.adjustment |= key == "type" && text == "adjustment";
        self.temporal |= samples_other_frames(text);
        if matches!(key, "id" | "type" | "kind") {
            return;
        }
        self.layers |= is_layer_reference(text) || self.refs.layer_names.contains(text);
        if let Some(&asset) = self.refs.assets.get(text) {
            self.hash.word(asset);
        }
    }

    fn scan_value(&mut self, key: &str, value: &Value) {
        match value {
            Value::String(text) => self.on_string(key, text),
            Value::Array(items) => items.iter().for_each(|item| self.scan_value(key, item)),
            Value::Object(map) => {
                for (key, value) in map {
                    self.on_key(key);
                    self.scan_value(key, value);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Ends the scan. `cameras` tells whether the sequence has timeline camera layers, which a
    /// layer sampled at another time picks up at that time.
    fn finish(self, cameras: bool) -> Content {
        let looks_around = self.expressions || self.follows;
        Content {
            hash: self.hash.0,
            reads: Reads {
                controls: self.controls || self.expressions,
                siblings: looks_around,
                // Expressions can name any clip or layer, whether or not it is active at
                // this frame, and the audio hooks can read the sound tracks. Only
                // sequence-wide knowledge is safe for them.
                sequence: self.layers
                    || self.expressions
                    || (self.temporal && (self.adjustment || looks_around || cameras)),
            },
            compositions: self.compositions,
        }
    }
}

/// Effects and shader inputs that evaluate their layer at frames other than the current one.
fn samples_other_frames(id: &str) -> bool {
    if id.len() > 48 {
        return false;
    }
    let id = id.rsplit(['/', ':']).next().unwrap_or(id);
    matches!(id, "timeSample")
        || matches!(
            canonical_effect_id(id),
            "timeoffset"
                | "posterizetime"
                | "posterizetime-legacy"
                | "framemix"
                | "echo"
                | "smartmotionblur"
                | "timedisplacement"
                | "ccwidetime"
                | "timedifference"
                | "vhs"
                | "datamosh"
        )
}

fn is_layer_reference(text: &str) -> bool {
    ["track:", "layer:", "clip:", "layer-input:"]
        .iter()
        .any(|prefix| {
            text.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
}

/// Turns `serde_json`'s token stream into hash input instead of text.
struct HashFormatter<'s, 'a>(&'s mut Scan<'a>);

impl HashFormatter<'_, '_> {
    fn token(&mut self, tag: u64, bits: u64) -> io::Result<()> {
        self.0.hash.word(tag);
        self.0.hash.word(bits);
        Ok(())
    }
}

macro_rules! hash_integers {
    ($($method:ident: $ty:ty),*) => {$(
        fn $method<W: ?Sized + io::Write>(&mut self, _: &mut W, value: $ty) -> io::Result<()> {
            self.token(3, value as u64)
        }
    )*};
}

impl Formatter for HashFormatter<'_, '_> {
    hash_integers! {
        write_i8: i8, write_i16: i16, write_i32: i32, write_i64: i64,
        write_u8: u8, write_u16: u16, write_u32: u32
    }

    fn write_u64<W: ?Sized + io::Write>(&mut self, _: &mut W, value: u64) -> io::Result<()> {
        self.token(3, value)
    }

    fn write_null<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.token(4, 0)
    }

    fn write_bool<W: ?Sized + io::Write>(&mut self, _: &mut W, value: bool) -> io::Result<()> {
        self.token(5, u64::from(value))
    }

    fn write_f32<W: ?Sized + io::Write>(&mut self, _: &mut W, value: f32) -> io::Result<()> {
        self.token(6, u64::from(value.to_bits()))
    }

    fn write_f64<W: ?Sized + io::Write>(&mut self, _: &mut W, value: f64) -> io::Result<()> {
        self.token(7, value.to_bits())
    }

    fn begin_string<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.0.text.clear();
        Ok(())
    }

    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        _: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        self.0.text.push_str(fragment);
        Ok(())
    }

    fn write_char_escape<W: ?Sized + io::Write>(
        &mut self,
        _: &mut W,
        escape: CharEscape,
    ) -> io::Result<()> {
        self.0.text.push(match escape {
            CharEscape::Quote => '"',
            CharEscape::ReverseSolidus => '\\',
            CharEscape::Solidus => '/',
            CharEscape::Backspace => '\u{8}',
            CharEscape::FormFeed => '\u{c}',
            CharEscape::LineFeed => '\n',
            CharEscape::CarriageReturn => '\r',
            CharEscape::Tab => '\t',
            CharEscape::AsciiControl(byte) => char::from(byte),
        });
        Ok(())
    }

    fn end_string<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        let scan = &mut *self.0;
        scan.hash.bytes(scan.text.as_bytes());
        let text = std::mem::take(&mut scan.text);
        if scan.in_key {
            scan.on_key(&text);
            // Keep both buffers so scanning does not allocate per string.
            scan.text = std::mem::replace(&mut scan.key, text);
        } else {
            let key = std::mem::take(&mut scan.key);
            scan.on_string(&key, &text);
            scan.key = key;
            scan.text = text;
        }
        Ok(())
    }

    fn begin_array<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.token(8, 0)
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.token(9, 0)
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.token(10, 0)
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.token(11, 0)
    }

    fn begin_object_key<W: ?Sized + io::Write>(&mut self, _: &mut W, _: bool) -> io::Result<()> {
        self.0.in_key = true;
        Ok(())
    }

    fn end_object_key<W: ?Sized + io::Write>(&mut self, _: &mut W) -> io::Result<()> {
        self.0.in_key = false;
        Ok(())
    }
}

/// A clip on the timeline as the fingerprint sees it.
struct ClipEntry {
    start: f64,
    end: f64,
    /// Composited onto the canvas (its track is enabled and not soloed out).
    visible: bool,
    /// Steers other layers even when its own track is soloed out.
    camera: bool,
    content: Content,
    /// Hash of what only layers that look at this clip can see: names, track, matte settings.
    identity: u64,
}

struct ScannedSequence {
    settings: Content,
    controls: Content,
    /// Sound the audio-expression hooks can read.
    audio: Content,
    /// Name and length, which only expressions can read.
    header: u64,
    clips: Vec<ClipEntry>,
}

impl ScannedSequence {
    fn new<'a>(
        project_refs: &mut References<'a>,
        sequence: &'a Sequence,
        extra_controls: &[SequenceControl],
    ) -> Self {
        project_refs.layer_ids.clear();
        project_refs.layer_names.clear();
        project_refs.bypassed_effects =
            (!sequence.bypassed_effects.is_empty()).then_some(&sequence.bypassed_effects);
        for track in &sequence.video_tracks {
            project_refs.layer_ids.insert(track.id);
            project_refs.layer_names.insert(&track.name);
            for key in ["zoidiumId", "_zoidiumLayerInputId", "id"] {
                if let Some(id) = track.preserved.get(key).and_then(Value::as_str) {
                    project_refs.layer_names.insert(id);
                }
            }
            for clip in &track.clips {
                project_refs.layer_ids.insert(clip.id);
                project_refs.layer_ids.insert(clip.layer.id);
                project_refs.layer_names.insert(&clip.layer.name);
            }
        }
        for id in sequence.track_layer_input_ids.values() {
            project_refs.layer_names.insert(id);
        }
        let refs = &*project_refs;

        let mut settings = Scan::new(refs);
        settings.hash.uuid(sequence.id);
        settings.add(&sequence.resolution);
        settings.add(&sequence.fps);
        settings.add(&sequence.exact_fps);
        settings.add(&sequence.background_color);
        settings.add(&sequence.motion_blur);
        // Sequence-level plugin data can steer rendering. The work area only chooses which
        // frames playback asks for, so changing it must not throw away finished pictures.
        let mut preserved_count = 0u64;
        for (key, value) in &sequence.preserved {
            if matches!(key.as_str(), "workAreaStartSeconds" | "workAreaEndSeconds") {
                continue;
            }
            preserved_count += 1;
            settings.hash.bytes(key.as_bytes());
            settings.add(value);
        }
        settings.hash.word(preserved_count);

        let mut controls = Scan::new(refs);
        controls.add(&sequence.controls);
        controls.add(extra_controls);

        let mut audio = Scan::new(refs);
        audio.add(&sequence.audio_tracks);

        let mut header = ContentHash::SEED;
        header.bytes(sequence.name.as_bytes());
        header.f64(sequence.length_frames);

        let any_solo = sequence.video_tracks.iter().any(|track| track.solo);
        let cameras = sequence.video_tracks.iter().any(|track| {
            track
                .clips
                .iter()
                .any(|clip| matches!(clip.layer.kind, LayerKind::CameraLayer { .. }))
        });
        let mut clips = Vec::new();
        for (track_index, track) in sequence.video_tracks.iter().enumerate() {
            let mut track_scan = Scan::new(refs);
            track_scan.hash.uuid(track.id);
            track_scan.hash.word(track_index as u64);
            track_scan.hash.bytes(track.name.as_bytes());
            track_scan.add(&(track.enabled, track.solo));
            track_scan.add(&track.preserved);
            track_scan.add(&sequence.track_layer_input_ids.get(&track.id));
            for clip in &track.clips {
                let VideoClip {
                    id,
                    name,
                    start,
                    length,
                    link,
                    media,
                    time_curve,
                    layer,
                    preserved,
                } = clip;
                if *length <= 0.0 {
                    continue;
                }
                let mut scan = Scan::new(refs);
                scan.hash.uuid(*id);
                scan.hash.f64(*start);
                scan.hash.word(u64::from(track.is_3d));
                scan.add(time_curve);
                scan.add(preserved);
                scan.add(&(*link, media.as_deref()));
                scan.add(&track.preserved);
                scan.add(&sequence.track_layer_input_ids.get(&track.id));
                scan_layer(&mut scan, sequence, layer);
                let mut content = scan.finish(cameras);
                content.reads.siblings |= uses_track_matte(sequence, track, clip, track_index);

                let mut identity = track_scan.hash;
                identity.bytes(name.as_bytes());
                identity.bytes(layer.name.as_bytes());
                clips.push(ClipEntry {
                    start: *start,
                    end: start + length,
                    visible: track.enabled && (!any_solo || track.solo),
                    camera: track.enabled && matches!(layer.kind, LayerKind::CameraLayer { .. }),
                    content,
                    identity: identity.0,
                });
            }
        }
        Self {
            settings: settings.finish(cameras),
            controls: controls.finish(cameras),
            audio: audio.finish(cameras),
            header: header.0,
            clips,
        }
    }

    /// Everything in the sequence, for whatever may read all of it.
    fn whole(&self) -> Content {
        let mut hash = ContentHash::SEED;
        let mut reads = Reads::default();
        let mut compositions = Vec::new();
        hash.word(self.header);
        for content in [&self.settings, &self.controls, &self.audio]
            .into_iter()
            .chain(self.clips.iter().map(|clip| &clip.content))
        {
            hash.word(content.hash);
            reads = reads.union(content.reads);
            compositions.extend_from_slice(&content.compositions);
        }
        for clip in &self.clips {
            hash.word(clip.identity);
            hash.f64(clip.end);
        }
        Content {
            hash: hash.0,
            reads,
            compositions,
        }
    }
}

/// Adds a layer and what the sequence stores beside it, leaving out its name.
fn scan_layer(scan: &mut Scan<'_>, sequence: &Sequence, layer: &Layer) {
    let Layer {
        id,
        name: _,
        kind,
        resolution,
        position,
        scale,
        rotation,
        anchor,
        opacity,
        blending,
        effects,
        preserved,
    } = layer;
    scan.hash.uuid(*id);
    if let LayerKind::Composite { layers } = kind {
        scan.hash.word(layers.len() as u64);
        for child in layers {
            scan_layer(scan, sequence, child);
        }
    } else {
        scan.add(kind);
    }
    scan.add(resolution);
    scan.add(&(position, scale, rotation, anchor, opacity));
    scan.add(blending);
    scan.add(effects);
    scan.add(preserved);
    scan.add(&(
        sequence.layer_masks.get(id),
        sequence.precomp_offsets.get(id),
        sequence.camera_layer_objects.get(id),
        sequence.scene_backdrops.get(id),
        sequence.layer_3d_props.get(id),
    ));
}

/// Whole-composition contents, computed when something embeds them.
struct Compositions {
    contents: HashMap<Uuid, Content>,
    root_controls: u64,
}

impl Compositions {
    /// Hash of `content` including every composition it embeds, at any depth.
    fn resolve(&self, content: &Content) -> u64 {
        if content.compositions.is_empty() {
            return content.hash;
        }
        let mut hash = ContentHash(content.hash);
        let mut seen = HashSet::new();
        let mut pending: Vec<Uuid> = content.compositions.iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            let Some(nested) = self.contents.get(&id).filter(|_| seen.insert(id)) else {
                continue;
            };
            hash.uuid(id);
            hash.word(nested.hash);
            if nested.reads.controls {
                hash.word(self.root_controls);
            }
            pending.extend(nested.compositions.iter().rev());
        }
        hash.0
    }
}

/// Per-frame content keys of one sequence. See the [module documentation](self).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameFingerprint {
    /// Frames where the set of active clips changes, ascending.
    bounds: Vec<f64>,
    /// `hashes[i]` covers the frames before `bounds[i]`; the last one is open-ended.
    hashes: Vec<u64>,
    /// How many frames away a frame can sample its neighbours, or 0 when nothing
    /// gathers other frames. Motion blur with a wide shutter reaches up to 4.
    reach: u32,
}

impl FrameFingerprint {
    /// Fingerprints the root sequence, or `active_composition` when it is being edited.
    #[must_use]
    pub fn new(
        project: &Project,
        active_composition: Option<Uuid>,
        plugins: &PluginRegistry,
    ) -> Self {
        let mut refs = References::default();
        for (key, record) in &project.assets {
            let hash = asset_hash(record);
            let legacy = record
                .preserved
                .get("legacy_pz_asset_key")
                .and_then(Value::as_str);
            for alias in [
                Some(key.as_str()),
                Some(record.id.as_str()),
                Some(record.filename.as_str()),
                record.url.as_deref(),
                legacy,
            ]
            .into_iter()
            .flatten()
            .filter(|alias| !alias.is_empty())
            {
                // Two assets can share a file name; either may be the one that is found.
                refs.assets
                    .entry(alias)
                    .and_modify(|other| {
                        if *other != hash {
                            *other = mix_key(*other, &[hash]);
                        }
                    })
                    .or_insert(hash);
            }
        }
        refs.compositions
            .extend(project.compositions.keys().copied());

        let active = active_composition.and_then(|id| project.compositions.get(&id));
        if active.is_some() {
            refs.compositions.insert(project.sequence.id);
        }
        let sequence = active.unwrap_or(&project.sequence);
        // Expressions in a composition fall back to the controls of the root sequence.
        let fallback_controls: &[SequenceControl] = if active.is_some() {
            &project.sequence.controls
        } else {
            &[]
        };
        let scanned = ScannedSequence::new(&mut refs, sequence, fallback_controls);

        let mut compositions = Compositions {
            contents: HashMap::new(),
            root_controls: scanned.controls.hash,
        };
        let mut pending: Vec<Uuid> = scanned.whole().compositions;
        while let Some(id) = pending.pop() {
            if compositions.contents.contains_key(&id) {
                continue;
            }
            let Some(nested) = project
                .compositions
                .get(&id)
                .or_else(|| (project.sequence.id == id).then_some(&project.sequence))
            else {
                continue;
            };
            let content = ScannedSequence::new(&mut refs, nested, &[]).whole();
            pending.extend_from_slice(&content.compositions);
            compositions.contents.insert(id, content);
        }

        Self::from_scan(
            &scanned,
            &compositions,
            plugin_registry_hash(plugins),
            sequence.motion_blur.enabled || scanned.clips.iter().any(|clip| clip.camera),
        )
    }

    fn from_scan(
        scanned: &ScannedSequence,
        compositions: &Compositions,
        plugins: u64,
        motion_blur: bool,
    ) -> Self {
        let mut base = ContentHash::SEED;
        base.word(plugins);
        base.word(compositions.resolve(&scanned.settings));
        let controls = mix_key(compositions.resolve(&scanned.controls), &[scanned.header]);
        let controls_read = scanned.controls.reads;
        let whole = OnceCell::new();
        let resolved: Vec<u64> = scanned
            .clips
            .iter()
            .map(|clip| compositions.resolve(&clip.content))
            .collect();

        // Clips become active and inactive as the sweep moves from bound to bound. Indices are in
        // stacking order, so the active set always folds bottom to top.
        let mut events: Vec<(f64, bool, usize)> = Vec::with_capacity(scanned.clips.len() * 2);
        for (index, clip) in scanned.clips.iter().enumerate() {
            events.push((clip.start, true, index));
            events.push((clip.end, false, index));
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut active = BTreeSet::new();
        let mut bounds = Vec::new();
        let mut hashes = Vec::new();
        let segment = |active: &BTreeSet<usize>| {
            let mut hash = base;
            let mut reads = scanned.settings.reads;
            for &index in active {
                let clip = &scanned.clips[index];
                if clip.visible || clip.camera {
                    hash.word(resolved[index]);
                    hash.word(u64::from(clip.visible));
                    reads = reads.union(clip.content.reads);
                }
            }
            if reads.controls {
                reads = reads.union(controls_read);
            }
            if reads.siblings {
                for &index in active {
                    let clip = &scanned.clips[index];
                    hash.word(clip.identity);
                    hash.word(resolved[index]);
                    reads = reads.union(clip.content.reads);
                }
            }
            if reads.controls {
                hash.word(controls);
            }
            if reads.sequence {
                hash.word(*whole.get_or_init(|| compositions.resolve(&scanned.whole())));
            }
            hash.0
        };
        let mut next = 0;
        while next < events.len() {
            let at = events[next].0;
            hashes.push(segment(&active));
            bounds.push(at);
            while let Some(&(frame, starts, index)) = events.get(next)
                && frame.total_cmp(&at).is_eq()
            {
                if starts {
                    active.insert(index);
                } else {
                    active.remove(&index);
                }
                next += 1;
            }
        }
        hashes.push(segment(&active));
        Self {
            bounds,
            hashes,
            reach: if motion_blur { 4 } else { 0 },
        }
    }

    fn segment(&self, frame: f64) -> usize {
        self.bounds.partition_point(|&bound| bound <= frame)
    }

    /// Content key of `frame`. Frames with equal keys have identical pictures.
    #[must_use]
    pub fn frame_key(&self, frame: f64) -> u64 {
        let segment = self.segment(frame);
        let mut hash = ContentHash(self.hashes.get(segment).copied().unwrap_or_default());
        hash.f64(frame);
        if self.reach > 0 {
            // Clip bounds may sit anywhere inside a frame, so the sweep segments the
            // frame itself belongs to are not enough: every segment a sample can touch
            // between frame - reach and frame + reach goes in, oldest first.
            let reach = f64::from(self.reach);
            let first = self.segment(frame - reach);
            let last = self.segment(frame + reach);
            for (offset, neighbour) in self.hashes[first..=last].iter().enumerate() {
                if first + offset != segment {
                    hash.word(*neighbour);
                }
            }
        }
        hash.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zc_project::{
        AssetKind, AssetRecord, AssetSource, CompatMode, CustomProperty, EffectInstance,
        EffectKind, Layer, LayerKind, Object3D, Object3DKind, PropertyKeyframe, PropertyTrack,
        PropertyValue, Sequence, SequenceControlKind, Uuid, VideoTrack,
    };

    fn key_at_start(project: &Project, plugins: &PluginRegistry) -> u64 {
        FrameFingerprint::new(project, None, plugins).frame_key(0.0)
    }

    #[test]
    fn every_rendered_mutation_changes_the_frame_key() {
        let mut project = Project::new_cm3_default();
        let mut plugins = PluginRegistry::new();

        let base = key_at_start(&project, &plugins);
        assert_eq!(
            base,
            key_at_start(&project, &plugins),
            "hash must be deterministic"
        );

        // 1. Resolution change
        project.sequence.resolution = [1280, 720];
        let h_res = key_at_start(&project, &plugins);
        assert_ne!(h_res, base, "resolution change must invalidate cache hash");

        // 2. Track 3D flag change
        project.sequence.video_tracks[0].is_3d = true;
        let h_3d = key_at_start(&project, &plugins);
        assert_ne!(h_3d, h_res, "track.is_3d toggle must invalidate cache hash");

        // 3. Clip time_curve expression & keyframe change
        project.sequence.video_tracks[0].clips[0]
            .time_curve
            .expression = Some("time * 2.0".to_owned());
        let h_time = key_at_start(&project, &plugins);
        assert_ne!(
            h_time, h_3d,
            "time_curve expression change must invalidate cache hash"
        );

        // 4. Layer preserved mask / shadows / backgroundColor mutation
        project.sequence.video_tracks[0].clips[0]
            .layer
            .preserved
            .insert("mask".to_owned(), json!({"enabled": true, "invert": false}));
        let h_mask = key_at_start(&project, &plugins);
        assert_ne!(
            h_mask, h_time,
            "layer.preserved mask change must invalidate cache hash"
        );

        // 5. Scene3D shadow_mode (compat mode) change
        if let LayerKind::Scene3D { shadow_mode, .. } =
            &mut project.sequence.video_tracks[0].clips[0].layer.kind
        {
            *shadow_mode = CompatMode::Legacy;
        }
        let h_compat = key_at_start(&project, &plugins);
        assert_ne!(
            h_compat, h_mask,
            "Scene3D compat shadow_mode change must invalidate cache hash"
        );

        // 6. Custom shader + uniform + Bezier handle mutation
        let mut custom_track = PropertyTrack::number(1.0);
        custom_track.animated = true;
        custom_track.keyframes = vec![
            PropertyKeyframe::linear(0.0, PropertyValue::Number(0.0)),
            PropertyKeyframe::linear(30.0, PropertyValue::Number(1.0)),
        ];
        project.sequence.video_tracks[0].clips[0]
            .layer
            .effects
            .push(EffectInstance {
                id: Uuid::new_v4(),
                name: "Custom".to_owned(),
                kind: EffectKind::CustomShader {
                    frag_shader: "void main() { gl_FragColor = vec4(1.0); }".to_owned(),
                    custom_properties: vec![CustomProperty {
                        name: "Strength".to_owned(),
                        prop_type: Some(0),
                        track: custom_track,
                        metadata: Default::default(),
                    }],
                },
                enabled: PropertyTrack::option(1),
                params: Default::default(),
                preserved: Default::default(),
            });
        let h_shader = key_at_start(&project, &plugins);
        assert_ne!(
            h_shader, h_compat,
            "adding custom shader effect must invalidate cache hash"
        );

        if let EffectKind::CustomShader { frag_shader, .. } =
            &mut project.sequence.video_tracks[0].clips[0].layer.effects[0].kind
        {
            *frag_shader = "void main() { gl_FragColor = vec4(0.5); }".to_owned();
        }
        let h_frag = key_at_start(&project, &plugins);
        assert_ne!(
            h_frag, h_shader,
            "custom shader source edit must invalidate cache hash"
        );

        if let EffectKind::CustomShader {
            custom_properties, ..
        } = &mut project.sequence.video_tracks[0].clips[0].layer.effects[0].kind
        {
            custom_properties[0].track.keyframes[1].control_points[0] = [-15.0, 0.25];
        }
        let h_bez = key_at_start(&project, &plugins);
        assert_ne!(
            h_bez, h_frag,
            "Bezier control point edit must invalidate cache hash"
        );

        // 7. Font change on a Text2D layer
        let text_layer = Layer::new(
            "Title",
            LayerKind::Text2D {
                text: "Hello".to_owned(),
                font: Some("font_a".to_owned()),
                size: 48,
                shapes: Vec::new(),
            },
            [1920, 1080],
        );
        project.sequence.video_tracks[0].clips[0].layer = Layer::new(
            "Comp",
            LayerKind::Composite {
                layers: vec![text_layer],
            },
            [1920, 1080],
        );
        let h_font_a = key_at_start(&project, &plugins);
        if let LayerKind::Composite { layers } =
            &mut project.sequence.video_tracks[0].clips[0].layer.kind
            && let LayerKind::Text2D { font, .. } = &mut layers[0].kind
        {
            *font = Some("font_b".to_owned());
        }
        let h_font_b = key_at_start(&project, &plugins);
        assert_ne!(
            h_font_b, h_font_a,
            "font change inside Composite Text2D must invalidate cache hash"
        );

        fn add_child(project: &mut Project, kind: LayerKind) {
            if let LayerKind::Composite { layers } =
                &mut project.sequence.video_tracks[0].clips[0].layer.kind
            {
                layers.push(Layer::new("Child", kind, [1920, 1080]));
            }
        }

        // 8. Equal-length asset byte replacement with empty sha256
        project.assets.insert(
            "raw_tex".to_owned(),
            AssetRecord {
                id: "raw_tex".to_owned(),
                kind: AssetKind::Image,
                source: AssetSource::File,
                filename: "tex.png".to_owned(),
                url: None,
                external: false,
                bytes: Some(vec![1, 2, 3, 4].into()),
                missing: false,
                sha256: String::new(),
                size: 4,
                preserved: Default::default(),
            },
        );
        add_child(
            &mut project,
            LayerKind::Image {
                image: Some("raw_tex".to_owned()),
            },
        );
        let h_asset_1 = key_at_start(&project, &plugins);
        project.assets.get_mut("raw_tex").unwrap().bytes = Some(vec![1, 2, 3, 5].into());
        let h_asset_2 = key_at_start(&project, &plugins);
        assert_ne!(
            h_asset_2, h_asset_1,
            "equal-length asset byte change with empty sha256 must invalidate cache hash"
        );

        // 9. Nested composition (Precomp+) mutation
        let comp_id = Uuid::new_v4();
        let comp_seq = Sequence {
            background_color: [0.2, 0.3, 0.4, 1.0],
            ..Sequence::default()
        };
        project.compositions.insert(comp_id, comp_seq);
        add_child(
            &mut project,
            LayerKind::PrecompRef {
                composition_id: comp_id,
            },
        );
        let h_comp_1 = key_at_start(&project, &plugins);
        project
            .compositions
            .get_mut(&comp_id)
            .unwrap()
            .background_color = [0.8, 0.3, 0.4, 1.0];
        let h_comp_2 = key_at_start(&project, &plugins);
        assert_ne!(
            h_comp_2, h_comp_1,
            "nested composition mutation must invalidate cache hash"
        );

        // 10. Plugin enable/disable AND plugin config mutation
        let was_enabled = plugins.is_enabled("player-plus");
        if was_enabled {
            let _ = plugins.disable("player-plus", &Default::default());
        } else {
            let _ = plugins.enable("player-plus");
        }
        let h_plugin_toggle = key_at_start(&project, &plugins);
        assert_ne!(
            h_plugin_toggle, h_comp_2,
            "plugin toggle must invalidate cache hash"
        );

        let _ = plugins.enable("player-plus");
        let h_cfg_before = key_at_start(&project, &plugins);
        let _ = plugins.set_plugin_config("player-plus", json!({"previewScale": 0.5}));
        let h_cfg_after = key_at_start(&project, &plugins);
        assert_ne!(
            h_cfg_after, h_cfg_before,
            "plugin config change must invalidate cache hash"
        );

        // 11. 3D Text text_scale_mode & Model properties mutation
        let mut text_obj = Object3D::new_perspective_camera();
        text_obj.kind = Object3DKind::Text3D(Box::default());
        let mut scene_proj = Project::new_cm3_default();
        if let LayerKind::Scene3D { objects, .. } =
            &mut scene_proj.sequence.video_tracks[0].clips[0].layer.kind
        {
            objects.push(text_obj);
        }
        let h_text_a = key_at_start(&scene_proj, &plugins);
        if let LayerKind::Scene3D { objects, .. } =
            &mut scene_proj.sequence.video_tracks[0].clips[0].layer.kind
            && let Object3DKind::Text3D(td) = &mut objects[1].kind
        {
            td.text_scale_mode = CompatMode::Legacy;
        }
        let h_text_b = key_at_start(&scene_proj, &plugins);
        assert_ne!(
            h_text_b, h_text_a,
            "Text3D text_scale_mode change must invalidate cache hash"
        );
    }

    const SECOND: f64 = 30.0;

    fn clip(start: f64, length: f64, kind: LayerKind) -> VideoClip {
        VideoClip {
            id: Uuid::new_v4(),
            name: format!("Clip {start}"),
            start,
            length,
            link: None,
            media: None,
            time_curve: PropertyTrack::number(0.0),
            layer: Layer::new(format!("Layer {start}"), kind, [1920, 1080]),
            preserved: Default::default(),
        }
    }

    fn track(clips: Vec<VideoClip>) -> VideoTrack {
        VideoTrack {
            id: Uuid::new_v4(),
            name: "V".to_owned(),
            enabled: true,
            solo: false,
            locked: false,
            is_3d: false,
            clips,
            preserved: Default::default(),
        }
    }

    /// A background clip from 0 to 10 s below a clip from 5 to 6 s.
    fn two_tracks() -> Project {
        let mut project = Project::new_cm3_default();
        project.sequence.video_tracks = vec![
            track(vec![clip(0.0, 10.0 * SECOND, LayerKind::Generator)]),
            track(vec![clip(5.0 * SECOND, SECOND, LayerKind::Generator)]),
        ];
        project.sequence.length_frames = 10.0 * SECOND;
        project
    }

    fn effect(id: &str) -> EffectInstance {
        EffectInstance {
            id: Uuid::new_v4(),
            name: "Effect".to_owned(),
            kind: EffectKind::Standard(id.to_owned()),
            enabled: PropertyTrack::option(1),
            params: Default::default(),
            preserved: Default::default(),
        }
    }

    /// Frames of the first ten seconds whose key differs between two states of a project.
    fn changed_frames(before: &Project, after: &Project) -> Vec<u32> {
        let plugins = PluginRegistry::new();
        let before = FrameFingerprint::new(before, None, &plugins);
        let after = FrameFingerprint::new(after, None, &plugins);
        (0..300)
            .filter(|&frame| {
                before.frame_key(f64::from(frame)) != after.frame_key(f64::from(frame))
            })
            .collect()
    }

    #[test]
    fn editing_a_clip_changes_only_the_frames_it_covers_and_undo_restores_them() {
        let before = two_tracks();
        let mut after = before.clone();
        after.sequence.video_tracks[1].clips[0].layer.opacity = PropertyTrack::number(0.5);
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );

        after.sequence.video_tracks[1].clips[0].layer.opacity = PropertyTrack::number(1.0);
        assert_eq!(changed_frames(&before, &after), Vec::<u32>::new(), "undo");

        // Trimming the end leaves the frames that still show the clip alone.
        after.sequence.video_tracks[1].clips[0].length = 20.0;
        assert_eq!(
            changed_frames(&before, &after),
            (170..180).collect::<Vec<_>>()
        );
    }

    #[test]
    fn edits_that_cannot_be_seen_change_no_frame() {
        let mut before = two_tracks();
        before.sequence.video_tracks.push(track(vec![clip(
            0.0,
            10.0 * SECOND,
            LayerKind::Generator,
        )]));
        before.sequence.video_tracks[2].enabled = false;

        let mut after = before.clone();
        after.name = "Renamed".to_owned();
        after.sequence.video_tracks[0].locked = true;
        after.sequence.video_tracks[0].name = "Background".to_owned();
        after.sequence.video_tracks[1].clips[0].name = "Title".to_owned();
        after.sequence.video_tracks[2].clips[0].layer.opacity = PropertyTrack::number(0.1);
        after.sequence.video_tracks[2].clips[0].start = 60.0;
        after.sequence.length_frames = 900.0;
        after.sequence.audio_tracks.clear();
        after.assets.insert("unused".to_owned(), image_asset(1));
        assert_eq!(changed_frames(&before, &after), Vec::<u32>::new());

        // Hiding a track changes only the frames that showed it.
        after.sequence.video_tracks[1].enabled = false;
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );
    }

    fn image_asset(byte: u8) -> AssetRecord {
        AssetRecord {
            id: "image".to_owned(),
            kind: AssetKind::Image,
            source: AssetSource::File,
            filename: "image.png".to_owned(),
            url: None,
            external: false,
            bytes: Some(vec![byte].into()),
            missing: false,
            sha256: String::new(),
            size: 1,
            preserved: Default::default(),
        }
    }

    #[test]
    fn replacing_an_asset_changes_the_frames_that_use_it() {
        let mut before = two_tracks();
        before.sequence.video_tracks[1].clips[0].layer.kind = LayerKind::Image {
            image: Some("image".to_owned()),
        };
        before.assets.insert("image".to_owned(), image_asset(1));
        let mut after = before.clone();
        after.assets.insert("image".to_owned(), image_asset(2));
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );
    }

    #[test]
    fn expressions_depend_on_the_whole_sequence_and_the_controls() {
        let mut before = two_tracks();
        before.sequence.video_tracks[1].enabled = false;
        before.sequence.controls.push(SequenceControl {
            id: "c".to_owned(),
            name: "Amount".to_owned(),
            kind: SequenceControlKind::default(),
            track: PropertyTrack::number(1.0),
            preserved: Default::default(),
        });
        let mut after = before.clone();
        after.sequence.video_tracks[1].clips[0].layer.opacity = PropertyTrack::number(0.5);
        after.sequence.controls[0].track = PropertyTrack::number(2.0);
        assert_eq!(changed_frames(&before, &after), Vec::<u32>::new());

        let expression = Some("layer(\"Layer 150\").opacity".to_owned());
        for project in [&mut before, &mut after] {
            project.sequence.video_tracks[0].clips[0]
                .layer
                .opacity
                .expression = expression.clone();
        }
        assert_eq!(
            changed_frames(&before, &after).len(),
            300,
            "a control changed"
        );
        after.sequence.controls[0].track = PropertyTrack::number(1.0);
        // Only the clip edit is left. It cannot be seen - the track is disabled and the
        // frames are far away - but an expression can name any layer and sample any time,
        // so no frame the expression is live at can be trusted any more.
        assert_eq!(
            changed_frames(&before, &after).len(),
            300,
            "an expression can read any layer at any time"
        );
        after.sequence.video_tracks[1].clips[0].layer.opacity = PropertyTrack::number(1.0);
        assert_eq!(
            changed_frames(&before, &after),
            Vec::<u32>::new(),
            "undoing the edit restores every frame"
        );
    }

    #[test]
    fn an_adjustment_layer_that_samples_other_times_depends_on_the_whole_sequence() {
        let mut before = two_tracks();
        before.sequence.video_tracks[1].clips[0].layer.kind = LayerKind::Adjustment;
        before.sequence.video_tracks[0].clips[0].length = 4.0 * SECOND;
        let edit = |project: &Project| {
            let mut after = project.clone();
            after.sequence.video_tracks[0].clips[0].layer.opacity = PropertyTrack::number(0.5);
            changed_frames(project, &after)
        };
        assert_eq!(edit(&before), (0..120).collect::<Vec<_>>());
        before.sequence.video_tracks[1].clips[0]
            .layer
            .effects
            .push(effect("timeoffset"));
        assert_eq!(edit(&before), (0..120).chain(150..180).collect::<Vec<_>>());
    }

    #[test]
    fn a_layer_reference_makes_a_clip_depend_on_the_layer_it_names() {
        let mut before = two_tracks();
        before.sequence.video_tracks[0].enabled = false;
        let mut displacement = effect("layerinputdisplacement");
        displacement
            .params
            .insert("source".to_owned(), PropertyTrack::text("Layer 0"));
        before.sequence.video_tracks[1].clips[0]
            .layer
            .effects
            .push(displacement);
        let mut after = before.clone();
        after.sequence.video_tracks[0].clips[0].layer.opacity = PropertyTrack::number(0.5);
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );
    }

    #[test]
    fn motion_blur_reads_across_clip_boundaries() {
        let mut before = two_tracks();
        before.sequence.motion_blur.enabled = true;
        let mut after = before.clone();
        after.sequence.video_tracks[1].clips[0].layer.opacity = PropertyTrack::number(0.5);
        assert_eq!(
            changed_frames(&before, &after),
            (146..184).collect::<Vec<_>>()
        );
    }

    #[test]
    fn motion_blur_reads_segments_that_start_and_end_inside_one_frame() {
        let mut before = Project::new_cm3_default();
        before.sequence.motion_blur.enabled = true;
        before.sequence.video_tracks = vec![track(vec![
            clip(0.0, 10.2, LayerKind::Generator),
            clip(10.2, 0.3, LayerKind::Generator),
        ])];
        before.sequence.length_frames = 300.0;
        let mut after = before.clone();
        // The second clip lives entirely inside frame 10 (bounds 10.2 and 10.5): a wide
        // shutter still samples it, although no neighbour frame's own segment shows it.
        after.sequence.video_tracks[0].clips[1].layer.opacity = PropertyTrack::number(0.5);
        let frames = changed_frames(&before, &after);
        assert!(
            frames.contains(&10),
            "frame 10 must notice the clip inside it: {frames:?}"
        );
    }

    #[test]
    fn fingerprinting_two_hundred_clips_stays_interactive() {
        let mut project = Project::new_cm3_default();
        let clips = (0..200)
            .map(|index| clip(index as f64 * 3.0, 2.0, LayerKind::Generator))
            .collect();
        project.sequence.video_tracks = vec![track(clips)];
        project.sequence.length_frames = 600.0;
        let plugins = PluginRegistry::new();

        // The first build also populates the scan's assets; edits re-run the whole scan,
        // so measure repeated constructions and take the least noisy one.
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            let fingerprint = FrameFingerprint::new(&project, None, &plugins);
            best = best.min(start.elapsed());
            std::hint::black_box(fingerprint);
        }
        // Written straight to the terminal because the harness captures print output:
        // the measurement must be visible in CI logs even when the test passes.
        use std::io::Write as _;
        let _ = writeln!(
            std::io::stderr(),
            "fingerprinting 200 clips takes {best:?} in this build"
        );
        // The interactive budget is 1 ms in the release app. CI tests run unoptimized,
        // where the same scan costs an order of magnitude more; this bound still catches
        // a scan that turns quadratic in the number of clips.
        assert!(
            best < std::time::Duration::from_millis(20),
            "fingerprinting 200 clips took {best:?}"
        );
    }

    #[test]
    fn nested_compositions_are_followed_at_any_depth() {
        let (inner, outer) = (Uuid::new_v4(), Uuid::new_v4());
        let mut before = two_tracks();
        for (id, kind) in [
            (inner, LayerKind::Generator),
            (
                outer,
                LayerKind::PrecompRef {
                    composition_id: inner,
                },
            ),
        ] {
            before.compositions.insert(
                id,
                Sequence {
                    id,
                    video_tracks: vec![track(vec![clip(0.0, SECOND, kind)])],
                    ..Sequence::default()
                },
            );
        }
        before.sequence.video_tracks[1].clips[0].layer.kind = LayerKind::PrecompRef {
            composition_id: outer,
        };
        let mut after = before.clone();
        let edited = |project: &mut Project, layer: &dyn Fn(&mut Layer)| {
            let nested = project
                .compositions
                .get_mut(&inner)
                .expect("inner composition");
            layer(&mut nested.video_tracks[0].clips[0].layer);
        };
        edited(&mut after, &|layer| {
            layer.opacity = PropertyTrack::number(0.5);
        });
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );

        // Compositions that contain each other end the walk instead of looping.
        edited(&mut after, &|layer| {
            layer.kind = LayerKind::PrecompRef {
                composition_id: outer,
            };
        });
        assert_eq!(
            changed_frames(&before, &after),
            (150..180).collect::<Vec<_>>()
        );
    }
}
