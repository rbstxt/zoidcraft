//! RAM preview cache: finished viewport frames keyed by their content.
//!
//! Frames live as GPU textures while that tier has room and as losslessly packed pixels beyond
//! it, under one memory budget. Which frames to keep, render next and give up all follow from one
//! ordering, [`Focus::rank`]: how soon the transport will need a frame.
//!
//! An edit never clears the cache. It changes the keys of the frames it affects, whose old
//! pictures stay behind as stale entries until the memory is needed, so undo finds them again.

use std::collections::HashMap;
use std::sync::Arc;

/// Ranks at and above this belong to frames outside the played range.
const OUTSIDE_RANGE: u64 = 1 << 40;
/// Share of the budget that stale frames may keep while playback competes for memory, and while
/// frames are only filled in ahead of need.
const STALE_SHARE_PLAYING: usize = 8;
const STALE_SHARE_PAUSED: usize = 2;
/// Frames around the playhead whose textures stay on the GPU whatever the tier's share.
pub(crate) const PREFETCH_FRAMES: i64 = 8;
/// Bookkeeping charged per frame so that empty pictures still count.
const ENTRY_OVERHEAD_BYTES: usize = 512;

/// An eighth of the computer's memory: 1 GiB with 8 GB.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_budget_mib() -> u32 {
    static BUDGET: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| budget_mib_for(physical_memory_bytes().unwrap_or(8 << 30)))
}

/// Browsers limit a page to a few gigabytes and do not tell how much there is.
#[cfg(target_arch = "wasm32")]
pub(crate) fn default_budget_mib() -> u32 {
    512
}

#[cfg(not(target_arch = "wasm32"))]
fn budget_mib_for(memory_bytes: u64) -> u32 {
    (memory_bytes / 8 / (1024 * 1024)).clamp(512, 8192) as u32
}

#[cfg(not(target_arch = "wasm32"))]
fn physical_memory_bytes() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        return String::from_utf8(output.stdout).ok()?.trim().parse().ok();
    }
    // Only Linux has this file; elsewhere the caller assumes a small computer.
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let total = info
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib: u64 = total.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib * 1024)
}

/// Where the transport is and where it is heading, in whole frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Focus {
    pub(crate) frame: i64,
    /// Played range as `[start, end)`.
    pub(crate) start: i64,
    pub(crate) end: i64,
    /// `1` or `-1` while playing, `0` while paused.
    pub(crate) direction: i64,
    pub(crate) looping: bool,
}

impl Focus {
    /// How soon `frame` is needed; `0` is the frame under the playhead.
    pub(crate) fn rank(&self, frame: i64) -> u64 {
        let ahead = frame - self.frame;
        if frame < self.start || frame >= self.end {
            return OUTSIDE_RANGE + ahead.unsigned_abs();
        }
        if self.direction == 0 {
            // Outward from the playhead, reaching further ahead than behind.
            return if ahead >= 0 {
                ahead.unsigned_abs()
            } else {
                ahead.unsigned_abs() * 3
            };
        }
        let ahead = ahead * self.direction;
        if ahead >= 0 {
            ahead.unsigned_abs()
        } else if self.looping {
            (ahead + (self.end - self.start)).max(0).unsigned_abs()
        } else {
            OUTSIDE_RANGE + ahead.unsigned_abs()
        }
    }

    /// Up to `limit` frames of the played range that `wanted` accepts, most urgent first, skipping
    /// the `lead` frames that playback passes before a render started now could finish.
    pub(crate) fn frames(
        &self,
        lead: i64,
        limit: usize,
        mut wanted: impl FnMut(i64) -> bool,
    ) -> Vec<i64> {
        let mut found = Vec::new();
        let length = self.end - self.start;
        if length <= 0 || limit == 0 {
            return found;
        }
        if self.direction == 0 {
            let mut ahead = self.frame.max(self.start);
            let mut behind = (self.frame - 1).min(self.end - 1);
            while found.len() < limit && (ahead < self.end || behind >= self.start) {
                let next = if ahead < self.end
                    && (behind < self.start || self.rank(ahead) <= self.rank(behind))
                {
                    ahead += 1;
                    ahead - 1
                } else {
                    behind -= 1;
                    behind + 1
                };
                if wanted(next) {
                    found.push(next);
                }
            }
            return found;
        }
        for step in lead..lead + length {
            let offset = (self.frame - self.start) + step * self.direction;
            if !self.looping && !(0..length).contains(&offset) {
                break;
            }
            let frame = self.start + offset.rem_euclid(length);
            if wanted(frame) {
                found.push(frame);
                if found.len() == limit {
                    break;
                }
            }
        }
        found
    }
}

struct Entry<T> {
    frame: i64,
    /// The picture this timeline frame has now, as opposed to before an edit or at another size.
    valid: bool,
    texture: Option<T>,
    texture_bytes: usize,
    packed: Option<Arc<[u8]>>,
    last_used: u64,
}

impl<T> Entry<T> {
    fn bytes(&self) -> usize {
        let texture = if self.texture.is_some() {
            self.texture_bytes
        } else {
            0
        };
        ENTRY_OVERHEAD_BYTES + texture + self.packed.as_ref().map_or(0, |packed| packed.len())
    }
}

/// Finished frames by content key. `T` is the GPU texture handle.
pub(crate) struct PreviewCache<T> {
    entries: HashMap<u64, Entry<T>>,
    /// Key of the finished picture of each timeline frame, `0` where there is none.
    valid: Vec<u64>,
    budget: usize,
    /// Whether frames can move out of GPU memory.
    packs: bool,
    used: usize,
    texture_bytes: usize,
    stale_bytes: usize,
    tick: u64,
    spans: Vec<(f64, f64)>,
    spans_dirty: bool,
}

impl<T> PreviewCache<T> {
    pub(crate) fn new(budget: usize, packs: bool) -> Self {
        Self {
            entries: HashMap::new(),
            valid: Vec::new(),
            budget,
            packs,
            used: 0,
            texture_bytes: 0,
            stale_bytes: 0,
            tick: 0,
            spans: Vec::new(),
            spans_dirty: false,
        }
    }

    pub(crate) fn used_bytes(&self) -> usize {
        self.used
    }

    /// Forgets everything, stale frames included.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.valid.fill(0);
        self.used = 0;
        self.texture_bytes = 0;
        self.stale_bytes = 0;
        self.spans_dirty = true;
    }

    pub(crate) fn set_budget(&mut self, budget: usize, focus: &Focus) {
        self.budget = budget;
        while self.used > self.budget
            && let Some(victim) = self.least_needed(focus)
        {
            self.remove(victim);
        }
    }

    /// Re-evaluates which frames are valid after an edit or a change of view. `key_of` returns the
    /// key a frame has now.
    pub(crate) fn retarget(&mut self, length: i64, key_of: impl Fn(i64) -> u64) {
        self.valid.clear();
        self.valid
            .resize(usize::try_from(length).unwrap_or_default(), 0);
        self.stale_bytes = 0;
        for (&key, entry) in &mut self.entries {
            let slot = usize::try_from(entry.frame)
                .ok()
                .and_then(|frame| self.valid.get_mut(frame));
            entry.valid = slot.is_some() && key_of(entry.frame) == key;
            if entry.valid {
                if let Some(slot) = slot {
                    *slot = key;
                }
            } else {
                self.stale_bytes += entry.bytes();
            }
        }
        self.spans_dirty = true;
    }

    /// Whether `frame` can be shown now without rendering it.
    pub(crate) fn has_frame(&self, frame: i64) -> bool {
        usize::try_from(frame)
            .ok()
            .and_then(|frame| self.valid.get(frame))
            .is_some_and(|&key| key != 0)
    }

    pub(crate) fn contains(&self, key: u64) -> bool {
        self.entries.contains_key(&key)
    }

    pub(crate) fn texture(&mut self, key: u64) -> Option<&T> {
        self.tick += 1;
        let entry = self.entries.get_mut(&key)?;
        entry.last_used = self.tick;
        entry.texture.as_ref()
    }

    /// Forgets one picture. Returns whether there was one.
    pub(crate) fn discard(&mut self, key: u64) -> bool {
        self.remove(key).is_some()
    }

    /// Packed pixels of a frame that has no texture at the moment.
    pub(crate) fn packed_only(&self, key: u64) -> Option<Arc<[u8]>> {
        self.entries
            .get(&key)
            .filter(|entry| entry.texture.is_none())?
            .packed
            .clone()
    }

    /// Stores the texture of a finished frame, giving up frames that are needed later. Returns
    /// whether it was kept.
    pub(crate) fn insert(
        &mut self,
        key: u64,
        frame: i64,
        valid: bool,
        texture: T,
        bytes: usize,
        focus: &Focus,
    ) -> bool {
        let packed = self.remove(key).and_then(|entry| entry.packed);
        let entry = Entry {
            frame,
            valid,
            texture: Some(texture),
            texture_bytes: bytes,
            packed,
            last_used: self.tick + 1,
        };
        if !self.make_room(entry.bytes(), valid.then(|| focus.rank(frame)), focus) {
            return false;
        }
        self.tick += 1;
        self.add(key, entry);
        self.trim_textures(focus);
        true
    }

    /// Whether a valid frame of this size would be kept if it were rendered now.
    pub(crate) fn has_room(&self, frame: i64, bytes: usize, focus: &Focus) -> bool {
        let bytes = bytes + ENTRY_OVERHEAD_BYTES;
        self.used + bytes <= self.budget
            || (bytes <= self.budget && self.victim(Some(focus.rank(frame)), focus).is_some())
    }

    /// The texture that should be packed next because textures exceed their share of the budget.
    pub(crate) fn next_to_pack(&self, focus: &Focus) -> Option<(u64, &T)> {
        if !self.packs || self.texture_bytes <= self.texture_budget() {
            return None;
        }
        self.entries
            .iter()
            .filter(|(_, entry)| entry.packed.is_none() && !Self::is_imminent(entry, focus))
            .filter_map(|(&key, entry)| Some((key, entry, entry.texture.as_ref()?)))
            .max_by_key(|(_, entry, _)| Self::disposal_order(entry, focus))
            .map(|(key, _, texture)| (key, texture))
    }

    /// Records the packed pixels of a frame whose texture was handed out by [`Self::next_to_pack`].
    pub(crate) fn set_packed(&mut self, key: u64, packed: Arc<[u8]>, focus: &Focus) {
        let Some(mut entry) = self.remove(key) else {
            return;
        };
        if self.texture_bytes + entry.texture_bytes > self.texture_budget()
            && !Self::is_imminent(&entry, focus)
        {
            entry.texture = None;
        }
        entry.packed = Some(packed);
        let rank = entry.valid.then(|| focus.rank(entry.frame));
        if self.make_room(entry.bytes(), rank, focus) {
            self.add(key, entry);
        }
    }

    /// Finished frames of the timeline as sorted `[start, end)` spans.
    pub(crate) fn spans(&mut self) -> &[(f64, f64)] {
        if self.spans_dirty {
            self.spans_dirty = false;
            self.spans.clear();
            for (frame, _) in self.valid.iter().enumerate().filter(|(_, key)| **key != 0) {
                let start = frame as f64;
                match self.spans.last_mut() {
                    Some(span) if span.1 == start => span.1 = start + 1.0,
                    _ => self.spans.push((start, start + 1.0)),
                }
            }
        }
        &self.spans
    }

    fn texture_budget(&self) -> usize {
        if self.packs {
            self.budget / 2
        } else {
            self.budget
        }
    }

    fn add(&mut self, key: u64, entry: Entry<T>) {
        self.used += entry.bytes();
        if entry.texture.is_some() {
            self.texture_bytes += entry.texture_bytes;
        }
        if entry.valid {
            if let Some(slot) = usize::try_from(entry.frame)
                .ok()
                .and_then(|frame| self.valid.get_mut(frame))
            {
                *slot = key;
                self.spans_dirty = true;
            }
        } else {
            self.stale_bytes += entry.bytes();
        }
        self.entries.insert(key, entry);
    }

    fn remove(&mut self, key: u64) -> Option<Entry<T>> {
        let entry = self.entries.remove(&key)?;
        self.used -= entry.bytes();
        if entry.texture.is_some() {
            self.texture_bytes -= entry.texture_bytes;
        }
        if entry.valid {
            if let Some(slot) = usize::try_from(entry.frame)
                .ok()
                .and_then(|frame| self.valid.get_mut(frame))
                && *slot == key
            {
                *slot = 0;
                self.spans_dirty = true;
            }
        } else {
            self.stale_bytes -= entry.bytes();
        }
        Some(entry)
    }

    /// About to be shown, so moving it out of GPU memory would only bring it back at once.
    fn is_imminent(entry: &Entry<T>, focus: &Focus) -> bool {
        entry.valid && focus.rank(entry.frame) <= PREFETCH_FRAMES.unsigned_abs()
    }

    /// Greater means given up earlier: stale frames oldest first, then valid ones by rank.
    fn disposal_order(entry: &Entry<T>, focus: &Focus) -> (bool, u64) {
        if entry.valid {
            (false, focus.rank(entry.frame))
        } else {
            (true, u64::MAX - entry.last_used)
        }
    }

    /// Frees `bytes` for a picture of `rank`, or for one no timeline frame has now when `None`.
    fn make_room(&mut self, bytes: usize, rank: Option<u64>, focus: &Focus) -> bool {
        if bytes > self.budget {
            return false;
        }
        while self.used + bytes > self.budget {
            let Some(victim) = self.victim(rank, focus) else {
                return false;
            };
            self.remove(victim);
        }
        true
    }

    /// The frame to give up for another, if there is one that is needed less.
    fn victim(&self, rank: Option<u64>, focus: &Focus) -> Option<u64> {
        let oldest_stale = || {
            self.entries
                .iter()
                .filter(|(_, entry)| !entry.valid)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(&key, _)| key)
        };
        let Some(rank) = rank else {
            return oldest_stale();
        };
        let stale_share = if focus.direction == 0 {
            STALE_SHARE_PAUSED
        } else {
            STALE_SHARE_PLAYING
        };
        if self.stale_bytes > self.budget / stale_share {
            return oldest_stale();
        }
        self.entries
            .iter()
            .filter(|(_, entry)| entry.valid)
            .map(|(&key, entry)| (focus.rank(entry.frame), key))
            .max()
            .filter(|(other, _)| *other > rank)
            .map(|(_, key)| key)
            .or_else(|| (rank == 0).then(oldest_stale).flatten())
    }

    fn least_needed(&self, focus: &Focus) -> Option<u64> {
        self.entries
            .iter()
            .max_by_key(|(_, entry)| Self::disposal_order(entry, focus))
            .map(|(&key, _)| key)
    }

    /// Drops textures that also exist packed once textures exceed their share.
    fn trim_textures(&mut self, focus: &Focus) {
        while self.packs && self.texture_bytes > self.texture_budget() {
            let Some(key) = self
                .entries
                .iter()
                .filter(|(_, entry)| {
                    entry.texture.is_some()
                        && entry.packed.is_some()
                        && !Self::is_imminent(entry, focus)
                })
                .max_by_key(|(_, entry)| Self::disposal_order(entry, focus))
                .map(|(&key, _)| key)
            else {
                return;
            };
            if let Some(mut entry) = self.remove(key) {
                entry.texture = None;
                self.add(key, entry);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Lossless frame packing
// ---------------------------------------------------------------------------

const OP_LITERAL: u32 = 0;
const OP_REPEAT: u32 = 1;
const OP_ABOVE: u32 = 2;
const MAX_RUN: usize = (1 << 30) - 1;

fn pixel(pixels: &[u8], index: usize) -> u32 {
    let at = index * 4;
    u32::from_le_bytes([pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]])
}

/// Packs RGBA8 rows of `width` pixels as runs copied from the row above, runs of one colour and
/// literal pixels. Fast enough for every frame, and small for the flat areas of motion graphics.
pub(crate) fn pack_frame(pixels: &[u8], width: usize) -> Arc<[u8]> {
    fn emit(out: &mut Vec<u8>, op: u32, count: usize) {
        out.extend_from_slice(&((op << 30) | count as u32).to_le_bytes());
    }
    fn run(from: usize, end: usize, same: impl Fn(usize) -> bool) -> usize {
        (from..end.min(from + MAX_RUN))
            .take_while(|&at| same(at))
            .count()
    }

    let count = pixels.len() / 4;
    let mut out = Vec::new();
    let mut literal_start = 0;
    let mut at = 0;
    while at < count {
        let above = if at >= width {
            run(at, count, |i| pixel(pixels, i) == pixel(pixels, i - width))
        } else {
            0
        };
        let color = pixel(pixels, at);
        let repeat = if above < 3 {
            run(at, count, |i| pixel(pixels, i) == color)
        } else {
            0
        };
        let best = above.max(repeat);
        if best < 3 {
            // Shorter runs would cost more than the pixels they replace.
            at += 1;
            continue;
        }
        if literal_start < at {
            emit(&mut out, OP_LITERAL, at - literal_start);
            out.extend_from_slice(&pixels[literal_start * 4..at * 4]);
        }
        if above >= repeat {
            emit(&mut out, OP_ABOVE, above);
        } else {
            emit(&mut out, OP_REPEAT, repeat);
            out.extend_from_slice(&color.to_le_bytes());
        }
        at += best;
        literal_start = at;
    }
    if literal_start < count {
        emit(&mut out, OP_LITERAL, count - literal_start);
        out.extend_from_slice(&pixels[literal_start * 4..count * 4]);
    }
    out.into()
}

/// Restores the pixels of [`pack_frame`].
pub(crate) fn unpack_frame(packed: &[u8], width: usize, height: usize) -> Vec<u8> {
    let row = width * 4;
    let mut pixels = Vec::with_capacity(row * height);
    let mut rest = packed;
    while let Some((header, body)) = rest.split_at_checked(4) {
        let header = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let bytes = (header as usize & MAX_RUN) * 4;
        rest = body;
        match header >> 30 {
            OP_LITERAL => {
                let (literal, tail) = body.split_at(bytes);
                pixels.extend_from_slice(literal);
                rest = tail;
            }
            OP_REPEAT => {
                let (color, tail) = body.split_at(4);
                for _ in 0..bytes / 4 {
                    pixels.extend_from_slice(color);
                }
                rest = tail;
            }
            _ => {
                // A run can be longer than a row and then reads pixels it has just written.
                let mut left = bytes;
                while left > 0 {
                    let from = pixels.len() - row;
                    let step = left.min(row);
                    pixels.extend_from_within(from..from + step);
                    left -= step;
                }
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 10_000;

    fn paused(frame: i64, start: i64, end: i64) -> Focus {
        Focus {
            frame,
            start,
            end,
            direction: 0,
            looping: true,
        }
    }

    fn playing(frame: i64, start: i64, end: i64) -> Focus {
        Focus {
            direction: 1,
            ..paused(frame, start, end)
        }
    }

    /// A cache with room for `frames` textures of `FRAME` bytes.
    fn cache(frames: usize, packs: bool) -> PreviewCache<i64> {
        let mut cache = PreviewCache::new(frames * (FRAME + ENTRY_OVERHEAD_BYTES), packs);
        cache.retarget(100, key);
        cache
    }

    fn key(frame: i64) -> u64 {
        frame.unsigned_abs() + 1
    }

    fn insert(cache: &mut PreviewCache<i64>, frame: i64, focus: &Focus) -> bool {
        cache.insert(key(frame), frame, true, frame, FRAME, focus)
    }

    #[test]
    fn the_default_budget_follows_the_memory_of_the_computer() {
        assert_eq!(budget_mib_for(8 << 30), 1024);
        assert_eq!(budget_mib_for(2 << 30), 512);
        assert_eq!(budget_mib_for(256 << 30), 8192);
    }

    #[test]
    fn idle_fill_grows_outward_from_the_playhead_inside_the_work_area_and_closes_holes() {
        let focus = paused(20, 10, 40);
        assert_eq!(focus.frames(0, 6, |_| true), [20, 21, 22, 23, 19, 24]);

        // Playback skipped every other frame; exactly those are left to fill.
        let mut cached: Vec<bool> = (0..100).map(|frame| frame % 2 == 0).collect();
        let mut filled = Vec::new();
        while let [next] = focus.frames(0, 1, |frame| !cached[frame as usize])[..] {
            cached[next as usize] = true;
            filled.push(next);
        }
        filled.sort_unstable();
        assert_eq!(filled, (10..40).filter(|f| f % 2 == 1).collect::<Vec<_>>());

        // With the playhead outside the work area the fill still stays inside it.
        assert_eq!(paused(5, 10, 40).frames(0, 2, |_| true), [10, 11]);
        assert_eq!(paused(50, 10, 40).frames(0, 2, |_| true), [39, 38]);
    }

    #[test]
    fn playback_looks_ahead_past_its_latency_and_around_the_loop() {
        let focus = playing(37, 10, 40);
        assert_eq!(focus.frames(1, 4, |_| true), [38, 39, 10, 11]);
        let reverse = Focus {
            direction: -1,
            ..playing(12, 10, 40)
        };
        assert_eq!(reverse.frames(0, 4, |_| true), [12, 11, 10, 39]);
        let once = Focus {
            looping: false,
            ..focus
        };
        assert_eq!(once.frames(1, 4, |_| true), [38, 39]);
    }

    #[test]
    fn spans_show_exactly_the_frames_that_can_be_shown() {
        let mut cache = cache(50, false);
        let focus = paused(0, 0, 100);
        for frame in [3, 1, 2, 7] {
            assert!(insert(&mut cache, frame, &focus));
        }
        // A picture from another preview size is kept but is not a cached frame.
        assert!(cache.insert(900, 5, false, 5, FRAME, &focus));
        assert_eq!(cache.spans(), [(1.0, 4.0), (7.0, 8.0)]);
        assert!(cache.has_frame(2) && !cache.has_frame(5));

        cache.clear();
        assert!(cache.spans().is_empty());
        assert_eq!(cache.used_bytes(), 0);
    }

    #[test]
    fn an_edit_invalidates_the_frames_it_changes_and_undo_brings_them_back() {
        let mut cache = cache(50, false);
        let focus = paused(0, 0, 100);
        for frame in 0..10 {
            insert(&mut cache, frame, &focus);
        }
        let edited = |frame: i64| key(frame) + if frame >= 6 { 1000 } else { 0 };
        cache.retarget(100, edited);
        assert_eq!(cache.spans(), [(0.0, 6.0)]);
        cache.insert(edited(6), 6, true, 6, FRAME, &focus);
        assert_eq!(cache.spans(), [(0.0, 7.0)]);
        cache.retarget(100, key);
        assert_eq!(cache.spans(), [(0.0, 10.0)], "undo");
        // Shortening the composition forgets the frames past its end.
        cache.retarget(4, key);
        assert_eq!(cache.spans(), [(0.0, 4.0)]);
    }

    #[test]
    fn a_full_cache_keeps_the_frames_needed_soonest_and_never_grows_past_its_budget() {
        let mut cache = cache(5, false);
        let budget = cache.budget;
        let focus = paused(50, 0, 100);
        for frame in focus.frames(0, 100, |_| true) {
            let room = cache.has_room(frame, FRAME, &focus);
            assert_eq!(insert(&mut cache, frame, &focus), room);
            assert!(cache.used_bytes() <= budget);
        }
        assert_eq!(cache.spans(), [(49.0, 54.0)], "the fill stopped when full");

        // Playing on, the frame that went by last is the one the loop needs last.
        let focus = playing(53, 0, 100);
        assert!(insert(&mut cache, 54, &focus));
        assert_eq!(cache.spans(), [(49.0, 52.0), (53.0, 55.0)]);

        cache.set_budget(budget / 5, &focus);
        assert_eq!(cache.spans(), [(53.0, 54.0)]);
        cache.set_budget(0, &focus);
        assert!(!insert(&mut cache, 53, &focus));
        assert_eq!(cache.used_bytes(), 0);
    }

    #[test]
    fn stale_frames_are_given_up_before_valid_ones_but_keep_a_share_for_undo() {
        // Playback takes most of the memory; filling in while paused leaves half of it alone.
        for (focus, fresh, old) in [
            (playing(0, 0, 100), (0.0, 14.0), (6.0, 8.0)),
            (paused(0, 0, 100), (0.0, 8.0), (0.0, 8.0)),
        ] {
            let mut cache = cache(16, false);
            for frame in 0..8 {
                insert(&mut cache, frame, &focus);
            }
            cache.retarget(100, |frame| key(frame) + 1000);
            for frame in 0..40 {
                if cache.has_room(frame, FRAME, &focus) {
                    cache.insert(key(frame) + 1000, frame, true, frame, FRAME, &focus);
                }
            }
            assert_eq!(cache.spans(), [fresh]);
            cache.retarget(100, key);
            assert_eq!(cache.spans(), [old], "the newest survived");
        }
    }

    #[test]
    fn textures_beyond_their_share_move_to_packed_memory_and_stay_cached() {
        let mut cache = cache(40, true);
        let focus = playing(0, 0, 100);
        for frame in 0..30 {
            insert(&mut cache, frame, &focus);
        }
        let mut packed = Vec::new();
        while let Some((key, &frame)) = cache.next_to_pack(&focus) {
            packed.push(frame);
            cache.set_packed(key, vec![0; 100].into(), &focus);
        }
        assert_eq!(packed, (21..30).rev().collect::<Vec<_>>(), "needed last");
        assert_eq!(cache.spans(), [(0.0, 30.0)]);
        assert!(cache.packed_only(key(25)).is_some());
        assert!(cache.packed_only(key(0)).is_none());

        // Bringing one back to show it moves another one out instead.
        let focus = playing(25, 0, 100);
        insert(&mut cache, 25, &focus);
        assert_eq!(
            cache.next_to_pack(&focus).map(|(_, &frame)| frame),
            Some(20)
        );
        cache.set_packed(key(20), vec![0; 100].into(), &focus);
        assert!(cache.texture(key(25)).is_some() && cache.texture(key(20)).is_none());
        assert!(cache.next_to_pack(&focus).is_none());
        assert_eq!(cache.spans(), [(0.0, 30.0)]);
        let used = cache.used_bytes();
        cache.clear();
        assert!(used > 0);
        assert_eq!(
            (cache.used, cache.texture_bytes, cache.stale_bytes),
            (0, 0, 0)
        );
    }

    #[test]
    fn packing_is_lossless_and_shrinks_flat_pictures() {
        let (width, height) = (64, 48);
        let mut noise = 1_u32;
        let mut random = || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 24) as u8
        };
        let flat = vec![7_u8; width * height * 4];
        let noisy: Vec<u8> = (0..width * height * 4).map(|_| random()).collect();
        let mut mixed = flat.clone();
        for row in 10..20 {
            for x in 5..30 {
                let at = (row * width + x) * 4;
                mixed[at..at + 4].copy_from_slice(&[x as u8, 0, 9, 255]);
            }
        }
        mixed.truncate(mixed.len() - 4);
        mixed.extend([1, 2, 3, 4]);
        for pixels in [&flat, &noisy, &mixed] {
            let packed = pack_frame(pixels, width);
            assert_eq!(&unpack_frame(&packed, width, height), pixels);
            assert!(packed.len() <= pixels.len() + 4);
        }
        assert!(pack_frame(&flat, width).len() < 32);
        assert!(pack_frame(&mixed, width).len() < mixed.len() / 8);
    }
}
