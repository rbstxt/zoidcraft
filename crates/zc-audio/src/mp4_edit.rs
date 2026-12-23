//! The edit list of the audio track in an MP4, MOV or M4A file.
//!
//! AAC encoders put about 1000-2000 samples of silence before the first real one, and the edit
//! list says how many to skip. It also says how long after the picture the sound begins. The
//! demuxer reads the list but does not act on it, so the sound would be late or early.

use std::io::{Read, Seek, SeekFrom};

/// Largest `moov` box that is read. The box of a file of many hours is a few MiB.
const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;

/// What to do with the decoded samples, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct AudioEdit {
    /// Silence before the first sample.
    pub delay: f64,
    /// Decoded samples to leave out at the start.
    pub skip: f64,
    /// Length of the sound after `skip`, when the list holds one piece only.
    pub keep: Option<f64>,
}

impl AudioEdit {
    /// Applies the edit to interleaved samples. A list that would remove everything is ignored.
    pub(crate) fn apply(&self, samples: &mut Vec<f32>, rate: u32, channels: u16, limit: usize) {
        let count = |secs: f64| {
            (secs * f64::from(rate))
                .round()
                .min(usize::MAX as f64 / 64.0) as usize
                * usize::from(channels)
        };
        let skip = count(self.skip);
        if skip >= samples.len() {
            return;
        }
        samples.drain(..skip);
        if let Some(keep) = self.keep.map(count).filter(|&keep| keep > 0) {
            samples.truncate(keep);
        }
        let delay = count(self.delay);
        if delay > 0
            && samples
                .len()
                .checked_add(delay)
                .is_some_and(|len| len <= limit)
        {
            samples.splice(..0, std::iter::repeat_n(0.0, delay));
        }
    }
}

/// Finds the edit of the first audio track. Returns `None` for other files and broken lists.
pub(crate) fn read_audio_edit<R: Read + Seek + ?Sized>(source: &mut R) -> Option<AudioEdit> {
    let moov = read_moov(source)?;
    let movie_scale = timescale(child(&moov, b"mvhd")?)?;
    let track = boxes(&moov)
        .filter(|(name, _)| name == b"trak")
        .map(|(_, body)| body)
        .find(|track| {
            child(track, b"mdia")
                .and_then(|media| child(media, b"hdlr"))
                .is_some_and(|handler| handler.get(8..12) == Some(b"soun".as_slice()))
        })?;
    let media_scale = timescale(child(child(track, b"mdia")?, b"mdhd")?)?;
    let list = child(child(track, b"edts")?, b"elst")?;
    parse_list(list, movie_scale, media_scale)
}

fn parse_list(list: &[u8], movie_scale: f64, media_scale: f64) -> Option<AudioEdit> {
    let wide = *list.first()? == 1;
    let entry_len = if wide { 20 } else { 12 };
    let entries = list
        .get(8..)?
        .chunks_exact(entry_len)
        .take(be_u32(list, 4)? as usize);
    let mut edit = AudioEdit::default();
    let mut pieces = 0_usize;
    for entry in entries {
        let (length, start) = if wide {
            (be_u64(entry, 0)? as f64, be_u64(entry, 8)? as i64)
        } else {
            (
                f64::from(be_u32(entry, 0)?),
                i64::from(be_u32(entry, 4)? as i32),
            )
        };
        if start < 0 {
            if pieces == 0 {
                edit.delay += length / movie_scale;
            }
            continue;
        }
        pieces += 1;
        if pieces == 1 {
            edit.skip = start as f64 / media_scale;
            edit.keep = (length > 0.0).then_some(length / movie_scale);
        }
    }
    if pieces != 1 {
        edit.keep = None;
    }
    (pieces > 0).then_some(edit)
}

fn read_moov<R: Read + Seek + ?Sized>(source: &mut R) -> Option<Vec<u8>> {
    let end = source.seek(SeekFrom::End(0)).ok()?;
    let mut at = 0_u64;
    while at < end {
        source.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0_u8; 8];
        source.read_exact(&mut head).ok()?;
        let name = &head[4..8];
        if at == 0 && name != b"ftyp" && name != b"moov" && name != b"wide" && name != b"mdat" {
            return None;
        }
        let (size, head_len) = match be_u32(&head, 0)? {
            0 => (end - at, 8),
            1 => {
                let mut long = [0_u8; 8];
                source.read_exact(&mut long).ok()?;
                (u64::from_be_bytes(long), 16)
            }
            size => (u64::from(size), 8),
        };
        let body = size.checked_sub(head_len)?;
        if name == b"moov" {
            if body > MAX_MOOV_BYTES {
                return None;
            }
            let mut moov = Vec::new();
            source.take(body).read_to_end(&mut moov).ok()?;
            return Some(moov);
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The boxes directly inside `data`, as name and body.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let name = data.get(4..8)?.try_into().ok()?;
        let (size, head_len) = match be_u32(data, 0)? {
            0 => (data.len(), 8),
            1 => (usize::try_from(be_u64(data, 8)?).ok()?, 16),
            size => (size as usize, 8),
        };
        let body = data.get(head_len..size)?;
        data = &data[size..];
        Some((name, body))
    })
}

fn child<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(n, _)| n == name).map(|(_, body)| body)
}

/// Reads the time scale of an `mvhd` or `mdhd` box.
fn timescale(header: &[u8]) -> Option<f64> {
    let at = if *header.first()? == 1 { 20 } else { 12 };
    be_u32(header, at).filter(|&s| s > 0).map(f64::from)
}

fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn be_u64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    }

    fn header(scale: u32) -> Vec<u8> {
        let mut body = vec![0_u8; 12];
        body.extend_from_slice(&scale.to_be_bytes());
        body.extend_from_slice(&[0; 4]);
        body
    }

    fn track(handler: &[u8; 4], scale: u32, entries: &[(u32, i32)]) -> Vec<u8> {
        let mut list = vec![0_u8; 4];
        list.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (length, start) in entries {
            list.extend_from_slice(&length.to_be_bytes());
            list.extend_from_slice(&start.to_be_bytes());
            list.extend_from_slice(&[0, 1, 0, 0]);
        }
        let mut hdlr = vec![0_u8; 8];
        hdlr.extend_from_slice(handler);
        let media = [boxed(b"mdhd", &header(scale)), boxed(b"hdlr", &hdlr)].concat();
        let body = [
            boxed(b"edts", &boxed(b"elst", &list)),
            boxed(b"mdia", &media),
        ]
        .concat();
        boxed(b"trak", &body)
    }

    fn file(tracks: &[Vec<u8>]) -> Vec<u8> {
        let moov = [boxed(b"mvhd", &header(1000)), tracks.concat()].concat();
        [
            boxed(b"ftyp", b"isom"),
            boxed(b"mdat", &[0; 32]),
            boxed(b"moov", &moov),
        ]
        .concat()
    }

    #[test]
    fn reads_the_list_of_the_audio_track() {
        let data = file(&[
            track(b"vide", 15_360, &[(3000, 512)]),
            track(b"soun", 48_000, &[(500, -1), (3000, 1024)]),
        ]);
        let edit = read_audio_edit(&mut Cursor::new(data)).expect("the list is found");
        assert_eq!(edit.delay, 0.5);
        assert_eq!(edit.skip, 1024.0 / 48_000.0);
        assert_eq!(edit.keep, Some(3.0));
    }

    #[test]
    fn does_not_cut_the_end_when_there_are_several_pieces() {
        let data = file(&[track(b"soun", 48_000, &[(1000, 1024), (1000, 96_000)])]);
        let edit = read_audio_edit(&mut Cursor::new(data)).expect("the list is found");
        assert_eq!(edit.keep, None);
    }

    #[test]
    fn broken_files_have_no_edit() {
        let data = file(&[track(b"soun", 48_000, &[(3000, 1024)])]);
        for len in 0..data.len() {
            let _ = read_audio_edit(&mut Cursor::new(&data[..len]));
        }
        assert_eq!(read_audio_edit(&mut Cursor::new(b"RIFF....WAVEfmt ")), None);
        // A size that points before its own header must not loop.
        let mut small = data;
        small[..4].copy_from_slice(&4_u32.to_be_bytes());
        assert_eq!(read_audio_edit(&mut Cursor::new(small)), None);
    }

    #[test]
    fn moves_the_sound_to_its_place() {
        let edit = AudioEdit {
            delay: 0.2,
            skip: 0.1,
            keep: Some(0.3),
        };
        let mut samples: Vec<f32> = (1..=20).map(|n| n as f32).collect();
        edit.apply(&mut samples, 10, 2, 1000);
        assert_eq!(samples, [0.0, 0.0, 0.0, 0.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);

        let everything = AudioEdit { skip: 9.0, ..edit };
        let before = samples.clone();
        everything.apply(&mut samples, 10, 2, 1000);
        assert_eq!(samples, before);
    }
}
