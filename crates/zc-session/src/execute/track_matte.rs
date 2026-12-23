use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{Session, SessionProperty};

const INDEX_KEYS: [&str; 3] = ["matteTrackIndex", "trackMatteIndex", "matte_track_index"];

fn clear_matte(map: &mut BTreeMap<String, Value>) {
    for key in INDEX_KEYS
        .into_iter()
        .chain(["track_matte", "matteType", "matte_type"])
    {
        map.remove(key);
    }
    // An explicit disabled mode blocks fallback to a lower-priority matte.
    map.insert("trackMatte".to_owned(), json!(0));
}

fn update_matte_index(value: &mut Value, index: usize, removed_aliases: &[&str]) -> bool {
    if let Some(wrapped) = value.get_mut("value") {
        return update_matte_index(wrapped, index, removed_aliases);
    }
    let target = if let Some(name) = value.as_str().map(str::trim) {
        match name.parse::<usize>() {
            Ok(target) => target,
            Err(_) => return removed_aliases.contains(&name),
        }
    } else if let Some(target) = value.as_f64().filter(|target| *target >= 0.0) {
        target.round() as usize
    } else {
        return false;
    };
    if target == index {
        return true;
    }
    if target > index {
        *value = json!(target - 1);
    }
    false
}

fn update_matte_map(
    map: &mut BTreeMap<String, Value>,
    index: usize,
    removed_aliases: &[&str],
) -> bool {
    let mut deleted = false;
    for key in INDEX_KEYS {
        if let Some(value) = map.get_mut(key) {
            deleted |= update_matte_index(value, index, removed_aliases);
        }
    }
    if deleted {
        clear_matte(map);
    }
    deleted
}

impl Session {
    pub(super) fn remove_matte_track_references(&mut self, removed_id: &str) {
        self.document.track_matte.remove(removed_id);
        // Project tracks still use the old indices. Update preserved selectors
        // there, and mirror any disabled modes into the editable document.
        let seq = self
            .document
            .active_composition_id
            .and_then(|id| self.project.compositions.get_mut(&id))
            .unwrap_or(&mut self.project.sequence);
        let Some(index) = seq
            .video_tracks
            .iter()
            .position(|track| track.id.to_string() == removed_id)
        else {
            return;
        };
        let name = seq.video_tracks[index].name.clone();
        let mut removed_aliases = vec![removed_id];
        if !seq.video_tracks[..index]
            .iter()
            .any(|track| track.name == name || track.id.to_string() == name)
        {
            removed_aliases.push(&name);
        }
        for (old_index, track) in seq.video_tracks.iter_mut().enumerate() {
            if old_index == index {
                continue;
            }
            let doc_track_id = track.id.to_string();
            let mut doc_track = self
                .document
                .video_tracks
                .iter_mut()
                .find(|track| track.id == doc_track_id);
            if update_matte_map(&mut track.preserved, index, &removed_aliases)
                && doc_track.is_some()
            {
                clear_matte(self.document.track_matte.entry(doc_track_id).or_default());
            }
            for clip in &mut track.clips {
                let deleted = update_matte_map(&mut clip.preserved, index, &removed_aliases)
                    | update_matte_map(&mut clip.layer.preserved, index, &removed_aliases);
                if deleted {
                    clear_matte(&mut clip.preserved);
                    clear_matte(&mut clip.layer.preserved);
                    let id = clip.id.to_string();
                    if let Some(clip) = doc_track
                        .as_deref_mut()
                        .and_then(|track| track.clips.iter_mut().find(|clip| clip.id == id))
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
    }
}
