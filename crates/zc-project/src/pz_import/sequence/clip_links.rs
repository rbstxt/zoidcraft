use super::*;

pub(crate) fn parse_clip_link_address(parts: &[Value]) -> Option<(u64, usize, usize)> {
    match parts.len() {
        // Canonical CM3 / Zoidium 5-element address: [0, 1|2, trackIdx, 0, clipIdx]
        5 => {
            let track_kind = parts[1].as_u64()?;
            let track_idx = usize::try_from(parts[2].as_u64()?).ok()?;
            let clip_idx = usize::try_from(parts[4].as_u64()?).ok()?;
            Some((track_kind, track_idx, clip_idx))
        }
        // Legacy pre-core22 3-element address: [trackType(0=video|1=audio), trackIdx, clipIdx]
        3 => {
            let legacy_kind = parts[0].as_u64()?;
            let track_kind = match legacy_kind {
                0 => 1,
                1 => 2,
                _ => return None,
            };
            let track_idx = usize::try_from(parts[1].as_u64()?).ok()?;
            let clip_idx = usize::try_from(parts[2].as_u64()?).ok()?;
            Some((track_kind, track_idx, clip_idx))
        }
        // Backwards-compatible synthetic 4-element address: [0, 1|2, trackIdx, clipIdx]
        4 => {
            let track_kind = parts[1].as_u64()?;
            let track_idx = usize::try_from(parts[2].as_u64()?).ok()?;
            let clip_idx = usize::try_from(parts[3].as_u64()?).ok()?;
            Some((track_kind, track_idx, clip_idx))
        }
        _ => None,
    }
}

pub(crate) fn resolve_clip_links(
    clip_links_val: &Value,
    seq: &mut Sequence,
    video_clip_index_maps: &[Vec<Option<usize>>],
    audio_clip_index_maps: &[Vec<Option<usize>>],
) {
    if let Some(seed) = clip_links_val.get("seed") {
        seq.preserved
            .insert("clipLinks.seed".to_owned(), seed.clone());
    }

    // Reset any stale or orphaned `clip.link` values before resolving active link groups.
    for vt in &mut seq.video_tracks {
        for clip in &mut vt.clips {
            clip.link = None;
        }
    }
    for at in &mut seq.audio_tracks {
        for clip in &mut at.clips {
            clip.link = None;
        }
    }

    let Some(links) = clip_links_val.get("links").and_then(Value::as_object) else {
        return;
    };

    for (link_key, entry) in links {
        let Ok(link_id) = link_key.parse::<u32>() else {
            continue;
        };
        let Some(clips) = entry.get("clips").and_then(Value::as_array) else {
            continue;
        };
        // Collect resolved member locations first so singleton groups (< 2 valid clips) are pruned cleanly.
        let mut members: Vec<(u64, usize, usize, Uuid)> = Vec::new();
        let mut seen_uuids: BTreeSet<Uuid> = BTreeSet::new();
        for addr in clips {
            let Some(parts) = addr.as_array() else {
                continue;
            };
            let Some((track_kind, track_idx, raw_clip_idx)) = parse_clip_link_address(parts) else {
                continue;
            };
            match track_kind {
                1 => {
                    let Some(kept_clip_idx) = video_clip_index_maps
                        .get(track_idx)
                        .and_then(|m| m.get(raw_clip_idx))
                        .copied()
                        .flatten()
                    else {
                        continue;
                    };
                    if let Some(clip) = seq
                        .video_tracks
                        .get(track_idx)
                        .and_then(|t| t.clips.get(kept_clip_idx))
                        && seen_uuids.insert(clip.id)
                    {
                        members.push((1, track_idx, kept_clip_idx, clip.id));
                    }
                }
                2 => {
                    let Some(kept_clip_idx) = audio_clip_index_maps
                        .get(track_idx)
                        .and_then(|m| m.get(raw_clip_idx))
                        .copied()
                        .flatten()
                    else {
                        continue;
                    };
                    if let Some(clip) = seq
                        .audio_tracks
                        .get(track_idx)
                        .and_then(|t| t.clips.get(kept_clip_idx))
                        && seen_uuids.insert(clip.id)
                    {
                        members.push((2, track_idx, kept_clip_idx, clip.id));
                    }
                }
                _ => {}
            }
        }

        // Zoidium object-history.js:17-31: prune singleton link groups (< 2 resolved clips).
        if members.len() < 2 {
            continue;
        }

        let mut uuids = Vec::with_capacity(members.len());
        for (track_kind, track_idx, kept_clip_idx, clip_id) in members {
            match track_kind {
                1 => {
                    if let Some(clip) = seq
                        .video_tracks
                        .get_mut(track_idx)
                        .and_then(|t| t.clips.get_mut(kept_clip_idx))
                        && clip.link.is_none()
                    {
                        clip.link = Some(link_id);
                    }
                }
                2 => {
                    if let Some(clip) = seq
                        .audio_tracks
                        .get_mut(track_idx)
                        .and_then(|t| t.clips.get_mut(kept_clip_idx))
                        && clip.link.is_none()
                    {
                        clip.link = Some(link_id);
                    }
                }
                _ => {}
            }
            uuids.push(clip_id);
        }
        seq.clip_links.insert(link_id, uuids);
    }
}
