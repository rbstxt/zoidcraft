//! Track mattes name their source by the position of a track, or mean "the track above" when they
//! name none. Every change of the track order has to go through [`remap_track_mattes`], or a clip
//! would silently be cut out by another track.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use zc_project::{Sequence, Uuid, VideoTrack};

use crate::{Session, SessionProperty};

const INDEX_KEYS: [&str; 3] = ["matteTrackIndex", "trackMatteIndex", "matte_track_index"];
const MODE_KEYS: [&str; 4] = ["trackMatte", "matteType", "track_matte", "matte_type"];

/// Track IDs and names in track order, taken before the order changes.
pub(crate) type TrackNames = Vec<(Uuid, String)>;

/// Tracks and clips whose matte source is gone, so that their matte was switched off.
#[derive(Default)]
pub(crate) struct ClearedMattes {
    tracks: Vec<Uuid>,
    clips: Vec<Uuid>,
}

pub(crate) fn track_names(seq: &Sequence) -> TrackNames {
    seq.video_tracks
        .iter()
        .map(|track| (track.id, track.name.clone()))
        .collect()
}

fn has_mode(map: &BTreeMap<String, Value>) -> bool {
    MODE_KEYS
        .iter()
        .filter_map(|key| map.get(*key))
        .any(|mode| !mode.is_null() && *mode != json!(0))
}

fn clear_matte(map: &mut BTreeMap<String, Value>) {
    for key in INDEX_KEYS.into_iter().chain(MODE_KEYS) {
        map.remove(key);
    }
    // An explicit disabled mode blocks fallback to a lower-priority matte.
    map.insert("trackMatte".to_owned(), json!(0));
}

fn matte_index(value: &Value, names: &TrackNames) -> Option<usize> {
    if let Some(number) = value.as_f64() {
        return (number >= 0.0).then(|| number.round() as usize);
    }
    if let Some(text) = value.as_str().map(str::trim) {
        return text.parse().ok().or_else(|| {
            names
                .iter()
                .position(|(id, name)| name == text || id.to_string() == text)
        });
    }
    matte_index(value.get("value")?, names)
}

fn set_matte_index(value: &mut Value, index: usize) {
    if value.get("value").is_some() {
        set_matte_index(&mut value["value"], index);
    } else {
        *value = json!(index);
    }
}

/// Moves the sources that `map` names. Returns whether it names one and whether one is gone.
fn update_map(
    map: &mut BTreeMap<String, Value>,
    names: &TrackNames,
    new_index: &impl Fn(usize) -> Option<usize>,
) -> (bool, bool) {
    let (mut named, mut gone) = (false, false);
    for key in INDEX_KEYS {
        if let Some(value) = map.get_mut(key)
            && let Some(old) = matte_index(value, names)
        {
            named = true;
            match new_index(old) {
                Some(new) => set_matte_index(value, new),
                None => gone = true,
            }
        }
    }
    if gone {
        clear_matte(map);
    }
    (named, gone)
}

/// Keeps every matte on its source. `tracks` come with their old position, `names` describe all
/// old tracks, and `new_index` gives the new position of an old one (`None` if it is gone).
pub(crate) fn remap_track_mattes<'a>(
    tracks: impl Iterator<Item = (usize, &'a mut VideoTrack)>,
    names: &TrackNames,
    new_index: impl Fn(usize) -> Option<usize>,
) -> ClearedMattes {
    let mut cleared = ClearedMattes::default();
    for (old_index, track) in tracks {
        let Some(position) = new_index(old_index) else {
            continue;
        };
        let (track_named, mut track_gone) = update_map(&mut track.preserved, names, &new_index);
        // The source without a name is the track above. It gets a name only if it moves away.
        let mut moved_to = None;
        let mut source_gone = track_gone;
        if !track_named && old_index + 1 < names.len() {
            match new_index(old_index + 1) {
                Some(new) if new == position + 1 => {}
                Some(new) => moved_to = Some(new),
                None => source_gone = true,
            }
        }
        let track_mode = has_mode(&track.preserved);
        if track_mode && !track_named {
            if let Some(new) = moved_to {
                track.preserved.insert(INDEX_KEYS[0].to_owned(), json!(new));
            } else if source_gone {
                clear_matte(&mut track.preserved);
                track_gone = true;
            }
        }
        if track_gone {
            cleared.tracks.push(track.id);
        }
        for clip in &mut track.clips {
            let (clip_named, clip_gone) = update_map(&mut clip.preserved, names, &new_index);
            let (layer_named, layer_gone) =
                update_map(&mut clip.layer.preserved, names, &new_index);
            let own_mode = has_mode(&clip.preserved) || has_mode(&clip.layer.preserved);
            let named = clip_named || layer_named;
            if clip_gone || layer_gone || (source_gone && own_mode && !named) {
                clear_matte(&mut clip.preserved);
                clear_matte(&mut clip.layer.preserved);
                cleared.clips.push(clip.id);
            } else if let Some(new) = moved_to
                && (own_mode || track_mode)
                && !named
            {
                clip.layer
                    .preserved
                    .insert(INDEX_KEYS[0].to_owned(), json!(new));
            }
        }
    }
    cleared
}

impl Session {
    /// Call after a video track was put into the document at `index`, before the project follows.
    pub(crate) fn insert_matte_track_references(&mut self, index: usize) {
        self.remap_project_track_mattes(|old| Some(old + usize::from(old >= index)));
    }

    /// Call after a video track was taken out of the document, before the project follows.
    pub(crate) fn remove_matte_track_references(&mut self, removed_id: &str) {
        self.document.track_matte.remove(removed_id);
        let Some(index) = self
            .active_sequence()
            .video_tracks
            .iter()
            .position(|track| track.id.to_string() == removed_id)
        else {
            return;
        };
        self.remap_project_track_mattes(|old| match old.cmp(&index) {
            std::cmp::Ordering::Less => Some(old),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(old - 1),
        });
    }

    /// Updates the project, which still has the old track order, and mirrors the mattes that were
    /// switched off into the editable document.
    fn remap_project_track_mattes(&mut self, new_index: impl Fn(usize) -> Option<usize>) {
        let seq = self.active_sequence_mut();
        let names = track_names(seq);
        let cleared =
            remap_track_mattes(seq.video_tracks.iter_mut().enumerate(), &names, new_index);
        for id in cleared.tracks {
            clear_matte(self.document.track_matte.entry(id.to_string()).or_default());
        }
        for id in cleared.clips {
            let id = id.to_string();
            if let Some(clip) = self
                .document
                .video_tracks
                .iter_mut()
                .flat_map(|track| &mut track.clips)
                .find(|clip| clip.id == id)
            {
                clip.properties.remove("matteType");
                clip.properties.insert(
                    "trackMatte".to_owned(),
                    SessionProperty::static_value(json!(0)),
                );
            }
        }
    }
}
