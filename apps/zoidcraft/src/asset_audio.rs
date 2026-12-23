//! Samples of audio and video assets. Import, reopened projects, playback and export all decode
//! here, so that an asset sounds the same everywhere.

use super::*;

/// Encoded bytes of an asset, in the project or on the disk.
#[derive(Debug, Clone)]
pub(crate) enum AudioSource {
    Bytes(Arc<[u8]>),
    #[cfg(not(target_arch = "wasm32"))]
    File(PathBuf),
}

/// Decoded samples of an asset and the waveform the timeline draws.
#[derive(Clone)]
pub(crate) struct DecodedAudio {
    pub(crate) buffer: Arc<AudioBuffer>,
    pub(crate) peaks: Arc<AudioWaveformPeaks>,
}

impl DecodedAudio {
    pub(crate) fn new(buffer: AudioBuffer) -> Self {
        let peaks = WaveformPeaks::from_audio_buffer(&buffer);
        Self {
            peaks: Arc::new(AudioWaveformPeaks {
                points_per_sec: f64::from(peaks.points_per_sec()),
                min_buf: peaks.min_peaks().to_vec(),
                max_buf: peaks.max_peaks().to_vec(),
            }),
            buffer: Arc::new(buffer),
        }
    }
}

/// File name extension of an asset in lower case, or an empty string.
pub(crate) fn asset_extension(rec: &AssetRecord) -> String {
    Path::new(&rec.filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

impl AudioSource {
    /// Returns `None` when the bytes are neither in the project nor in a local file.
    pub(crate) fn of(rec: &AssetRecord) -> Option<Self> {
        if let Some(bytes) = &rec.bytes {
            return Some(Self::Bytes(Arc::clone(bytes)));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = local_disk_path_from_asset_url(rec.url.as_deref())
            && path.is_file()
        {
            return Some(Self::File(path));
        }
        None
    }

    /// Decodes the samples. `ext` is the file name extension without the dot.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn decode(&self, ext: &str) -> Result<AudioBuffer, AudioError> {
        self.decode_built_in(ext)
    }

    /// Decodes the samples. `ext` is the file name extension without the dot.
    ///
    /// FFmpeg comes first for video files: it knows every codec and keeps the sound in step with
    /// the picture when it starts late or has gaps. Audio files need it only if the built-in
    /// decoder does not know the codec.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn decode(&self, ext: &str) -> Result<AudioBuffer, AudioError> {
        if is_video_extension(ext) {
            return match self.decode_with_ffmpeg(ext) {
                Err(err) if !matches!(err, AudioError::NoAudioTrack) => {
                    tracing::debug!("FFmpeg could not read the audio: {err}");
                    self.decode_built_in(ext)
                }
                done => done,
            };
        }
        match self.decode_built_in(ext) {
            Err(err) if !matches!(err, AudioError::EmptyInput) => {
                self.decode_with_ffmpeg(ext).map_err(|_| err)
            }
            done => done,
        }
    }

    fn decode_built_in(&self, ext: &str) -> Result<AudioBuffer, AudioError> {
        match self {
            Self::Bytes(bytes) => decode_audio_shared(Arc::clone(bytes), Some(ext)),
            #[cfg(not(target_arch = "wasm32"))]
            Self::File(path) => decode_audio_file(path, Some(ext)),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn decode_with_ffmpeg(&self, ext: &str) -> Result<AudioBuffer, AudioError> {
        match self {
            Self::File(path) => run_ffmpeg(path),
            Self::Bytes(bytes) => {
                // An MP4 file cannot be read from a pipe when its index is at the end.
                let file = TempFile::write(bytes, ext)
                    .map_err(|err| AudioError::Decode(err.to_string()))?;
                run_ffmpeg(&file.0)
            }
        }
    }
}

/// A file that is removed when it is no longer needed.
#[cfg(not(target_arch = "wasm32"))]
struct TempFile(PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl TempFile {
    fn write(bytes: &[u8], ext: &str) -> std::io::Result<Self> {
        let ext: String = ext.chars().filter(char::is_ascii_alphanumeric).collect();
        let file =
            Self(std::env::temp_dir().join(format!("zoidcraft-{}.{ext}", Uuid::new_v4().simple())));
        fs::write(&file.0, bytes)?;
        Ok(file)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Decodes the first audio stream to 48 kHz stereo, starting at time zero of the file.
#[cfg(not(target_arch = "wasm32"))]
fn run_ffmpeg(path: &Path) -> Result<AudioBuffer, AudioError> {
    use std::io::Read;

    let failed = |err: std::io::Error| AudioError::Decode(err.to_string());
    let mut child = zc_render::video::tool_command(zc_render::video::resolve_ffmpeg_binary_path())
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-vn"])
        // Silence where the sound starts after the picture, and in gaps.
        .args(["-af", "aresample=async=1:first_pts=0"])
        .args(["-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AudioError::Decode("FFmpeg has no output pipe".to_owned()));
    };
    // A damaged file can fill the pipe with messages, so both pipes are read at the same time.
    let messages = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.by_ref().take(64 * 1024).read_to_end(&mut text);
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        String::from_utf8_lossy(&text).into_owned()
    });

    let mut samples: Vec<f32> = Vec::new();
    let mut chunk = vec![0_u8; 256 * 1024];
    let mut held = 0;
    let mut read_error = None;
    while samples.len() < MAX_DECODED_AUDIO_SAMPLES {
        let end = match stdout.read(&mut chunk[held..]) {
            Ok(0) => break,
            Ok(count) => held + count,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => {
                read_error = Some(err);
                break;
            }
        };
        let (whole, rest) = chunk[..end].as_chunks::<4>();
        samples.extend(whole.iter().map(|bytes| f32::from_le_bytes(*bytes)));
        held = rest.len();
        chunk.copy_within(end - held..end, 0);
    }
    if samples.len() >= MAX_DECODED_AUDIO_SAMPLES {
        tracing::warn!("the audio of {} is too long and was cut", path.display());
        samples.truncate(MAX_DECODED_AUDIO_SAMPLES);
        let _ = child.kill();
    }
    drop(stdout);
    let status = child.wait().map_err(failed)?;
    let messages = messages.join().unwrap_or_default();
    if let Some(err) = read_error {
        return Err(failed(err));
    }
    if messages.contains("matches no streams") {
        return Err(AudioError::NoAudioTrack);
    }
    if samples.is_empty() && !status.success() {
        return Err(AudioError::Decode(
            messages
                .lines()
                .last()
                .unwrap_or("FFmpeg failed")
                .to_owned(),
        ));
    }
    samples.truncate(samples.len() / 2 * 2);
    samples.shrink_to_fit();
    Ok(AudioBuffer {
        sample_rate: STANDARD_SAMPLE_RATE,
        channels: 2,
        samples_interleaved_f32: samples,
    })
}

/// One asset for [`decode_in_background`].
#[cfg(not(target_arch = "wasm32"))]
struct DecodeJob {
    asset_id: String,
    filename: String,
    ext: String,
    source: AudioSource,
}

/// The asset, or the message to show.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type DecodeResult = Result<(String, DecodedAudio), String>;

/// Decodes on a few threads, in order. The threads stop when the receiver is dropped.
#[cfg(not(target_arch = "wasm32"))]
fn decode_in_background(mut jobs: Vec<DecodeJob>) -> Receiver<DecodeResult> {
    let (tx, rx) = mpsc::channel();
    let threads = thread::available_parallelism()
        .map_or(1, |n| n.get() / 2)
        .clamp(1, 4)
        .min(jobs.len());
    jobs.reverse();
    let queue = Arc::new(std::sync::Mutex::new(jobs));
    for _ in 0..threads {
        let (queue, tx) = (Arc::clone(&queue), tx.clone());
        let work = move || {
            loop {
                let job = queue.lock().ok().and_then(|mut jobs| jobs.pop());
                let Some(job) = job else { return };
                let result = match job.source.decode(&job.ext) {
                    Ok(buffer) if !buffer.is_empty() => {
                        Ok((job.asset_id, DecodedAudio::new(buffer)))
                    }
                    Ok(_) | Err(AudioError::NoAudioTrack) => continue,
                    Err(err) => Err(format!(
                        "Could not read the audio of {}: {err}",
                        job.filename
                    )),
                };
                if tx.send(result).is_err() {
                    return;
                }
            }
        };
        if let Err(err) = thread::Builder::new()
            .name("zc-audio-decode".to_owned())
            .spawn(work)
        {
            tracing::warn!("could not start an audio decode thread: {err}");
        }
    }
    rx
}

impl ZoidCraftApp {
    /// Keeps the samples of an asset. The timeline picks up the waveform on the next frame.
    pub(crate) fn store_decoded_audio(&mut self, asset_id: String, audio: DecodedAudio) {
        self.asset_waveform_peaks
            .insert(asset_id.clone(), audio.peaks);
        self.decoded_audio.insert(asset_id, audio.buffer);
        self.cached_audio_mix_hash = None;
        self.last_audio_peaks_sync_rev = None;
    }

    pub(crate) fn clear_audio_caches(&mut self) {
        self.decoded_audio.clear();
        self.asset_waveform_peaks.clear();
        self.timeline.audio_peaks.clear();
        self.cached_audio_mix_hash = None;
        self.last_audio_peaks_sync_rev = None;
        self.last_audio_peaks_asset_count = 0;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pending_audio_decodes = None;
        }
    }

    /// Decodes the audio of the project that was just opened: every audio file, also those only in
    /// Media, and every video with an audio clip.
    pub(crate) fn rebuild_audio_caches(&mut self) {
        self.clear_audio_caches();
        let project = &self.session.project;
        let on_timeline: HashSet<&str> = std::iter::once(&project.sequence.audio_tracks)
            .chain(project.compositions.values().map(|c| &c.audio_tracks))
            .flatten()
            .flat_map(|track| &track.clips)
            .filter_map(|clip| clip.media.as_deref())
            .collect();
        let wanted = project.assets.iter().filter_map(|(id, rec)| {
            let ext = asset_extension(rec);
            if !is_audio_extension(&ext) && !on_timeline.contains(id.as_str()) {
                return None;
            }
            Some((id.clone(), rec.filename.clone(), ext, AudioSource::of(rec)?))
        });

        #[cfg(target_arch = "wasm32")]
        {
            // Videos are decoded by the browser.
            let wanted: Vec<_> = wanted
                .filter(|(_, _, ext, _)| !is_video_extension(ext))
                .collect();
            for (id, filename, ext, source) in wanted {
                match source.decode(&ext) {
                    Ok(buffer) => self.store_decoded_audio(id, DecodedAudio::new(buffer)),
                    Err(err) => tracing::warn!("could not read the audio of {filename}: {err}"),
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let jobs: Vec<DecodeJob> = wanted
                .map(|(asset_id, filename, ext, source)| DecodeJob {
                    asset_id,
                    filename,
                    ext,
                    source,
                })
                .collect();
            if !jobs.is_empty() {
                self.pending_audio_decodes = Some(decode_in_background(jobs));
            }
        }
    }

    /// Takes over what the decode threads have finished.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_audio_decodes(&mut self, ctx: &egui::Context) {
        while let Some(rx) = &self.pending_audio_decodes {
            match rx.try_recv() {
                Ok(Ok((asset_id, audio))) => self.store_decoded_audio(asset_id, audio),
                Ok(Err(message)) => self.show_toast(message),
                Err(TryRecvError::Disconnected) => self.pending_audio_decodes = None,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// Start of every tone burst in seconds.
    fn bursts(buffer: &AudioBuffer) -> Vec<f64> {
        let rate = f64::from(buffer.sample_rate);
        let mut last = f64::NEG_INFINITY;
        let mut starts = Vec::new();
        for (index, frame) in buffer
            .samples_interleaved_f32
            .chunks_exact(usize::from(buffer.channels))
            .enumerate()
        {
            if frame[0].abs() > 0.2 {
                let time = index as f64 / rate;
                if time - last > 0.1 {
                    starts.push(time);
                }
                last = time;
            }
        }
        starts
    }

    fn ffmpeg(args: &[&str], out: &Path) -> bool {
        zc_render::video::tool_command(zc_render::video::resolve_ffmpeg_binary_path())
            .args(["-v", "error", "-nostdin", "-y"])
            .args(args)
            .arg(out)
            .status()
            .is_ok_and(|status| status.success())
    }

    fn assert_near(found: &[f64], expected: &[f64], what: &str) {
        assert!(
            found.len() == expected.len()
                && found
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 0.004),
            "{what}: bursts at {found:?}, expected {expected:?}"
        );
    }

    /// The same sound must be at the same time in every container, from memory, from a file, and
    /// with either decoder.
    #[test]
    fn audio_keeps_its_place_on_the_clock_of_the_video() {
        if !zc_render::video::ffprobe_binary_available() {
            eprintln!("skipped: FFmpeg is not installed");
            return;
        }
        let picture = ["-f", "lavfi", "-i", "color=s=32x32:r=30:d=2"];
        let sound = "aevalsrc='if(lt(mod(t,1),0.05),0.8*sin(2*PI*1000*t),0)':s=48000:d=2";
        let late = [&picture[..], &["-itsoffset", "0.5"]].concat();
        let cases: [(&str, &[&str], &[&str], &[f64]); 4] = [
            (
                "mp4",
                &picture,
                &["-c:v", "mpeg4", "-c:a", "aac"],
                &[0.0, 1.0],
            ),
            ("mp4", &late, &["-c:v", "mpeg4", "-c:a", "aac"], &[0.5, 1.5]),
            (
                "mkv",
                &late,
                &["-c:v", "mpeg4", "-c:a", "flac"],
                &[0.5, 1.5],
            ),
            ("m4a", &[], &["-c:a", "aac"], &[0.0, 1.0]),
        ];
        for (ext, before, codecs, expected) in cases {
            let file = TempFile::write(&[], ext).expect("temporary file");
            let args = [before, &["-f", "lavfi", "-i", sound], codecs].concat();
            assert!(ffmpeg(&args, &file.0), "FFmpeg makes a {ext} file");
            let bytes: Arc<[u8]> = fs::read(&file.0).expect("read it back").into();
            for source in [AudioSource::File(file.0.clone()), AudioSource::Bytes(bytes)] {
                let decoded = source.decode(ext).expect("decode");
                assert_near(&bursts(&decoded), expected, ext);
                if ext != "mkv" {
                    let decoded = source.decode_built_in(ext).expect("built-in decode");
                    assert_near(&bursts(&decoded), expected, &format!("built-in {ext}"));
                }
            }
        }
    }

    #[test]
    fn video_without_sound_is_not_an_error() {
        if !zc_render::video::ffprobe_binary_available() {
            eprintln!("skipped: FFmpeg is not installed");
            return;
        }
        let file = TempFile::write(&[], "mkv").expect("temporary file");
        let args = [
            "-f",
            "lavfi",
            "-i",
            "color=s=32x32:r=30:d=1",
            "-c:v",
            "mpeg4",
        ];
        assert!(ffmpeg(&args, &file.0));
        assert!(matches!(
            AudioSource::File(file.0.clone()).decode("mkv"),
            Err(AudioError::NoAudioTrack)
        ));
    }

    /// A packet that cannot be decoded must not pull the rest of the sound forward.
    #[test]
    fn damaged_packets_leave_a_gap() {
        if !zc_render::video::ffprobe_binary_available() {
            eprintln!("skipped: FFmpeg is not installed");
            return;
        }
        let file = TempFile::write(&[], "aac").expect("temporary file");
        let sound = "aevalsrc='if(lt(mod(t,1),0.05),0.8*sin(2*PI*1000*t),0)':s=48000:d=3";
        assert!(ffmpeg(
            &["-f", "lavfi", "-i", sound, "-c:a", "aac"],
            &file.0
        ));
        let mut bytes = fs::read(&file.0).expect("read it back");
        let whole = bursts(&decode_audio_bytes(&bytes, Some("aac")).expect("decode"));
        // Frames 50 to 59, which are 1.07 to 1.28 s, begin with an element that is not allowed.
        let (mut at, mut frame) = (0, 0);
        while at + 7 <= bytes.len() {
            let len = (usize::from(bytes[at + 3] & 3) << 11)
                | (usize::from(bytes[at + 4]) << 3)
                | usize::from(bytes[at + 5] >> 5);
            assert!(len > 7, "every frame has a length");
            if (50..60).contains(&frame) {
                bytes[at + 7] = 0xa0;
            }
            at += len;
            frame += 1;
        }
        let damaged = bursts(&decode_audio_bytes(&bytes, Some("aac")).expect("decode"));
        let (Some(last_whole), Some(last_damaged)) = (whole.last(), damaged.last()) else {
            panic!("both have a burst at the end");
        };
        assert!(
            (last_whole - last_damaged).abs() < 0.001,
            "{whole:?} and {damaged:?}"
        );
    }

    /// The built-in decoder does not know Matroska. A reopened project must find the sound with
    /// FFmpeg like the import did, off the UI thread, and draw its waveform.
    #[test]
    fn reopened_project_has_the_audio_of_its_videos() {
        if !zc_render::video::ffprobe_binary_available() {
            eprintln!("skipped: FFmpeg is not installed");
            return;
        }
        let file = TempFile::write(&[], "mkv").expect("temporary file");
        let args = ["-f", "lavfi", "-i", "sine=d=1", "-c:a", "flac"];
        assert!(ffmpeg(&args, &file.0));

        let mut app = crate::app_tests::make_headless_app_for_test();
        let project = &mut app.session.project;
        let good = project.insert_binary_asset(
            AssetKind::Av,
            "video.mkv".to_owned(),
            fs::read(&file.0).expect("read it back"),
        );
        let bad = project.insert_binary_asset(
            AssetKind::Av,
            "broken.wav".to_owned(),
            b"not a sound".to_vec(),
        );
        let track_id = app.session.document().audio_tracks[0].id.clone();
        let clip_id = app
            .session
            .execute(Command::AddClip {
                track_id,
                kind: "audio".to_owned(),
                name: None,
                start: 0.0,
                length: 30.0,
            })
            .expect("add a clip")["clip_id"]
            .as_str()
            .expect("clip id")
            .to_owned();
        let set_asset = |app: &mut ZoidCraftApp, asset_id: &str| {
            app.session
                .execute(Command::SetPropertyValue {
                    target_id: clip_id.clone(),
                    property: "assetId".to_owned(),
                    value: json!(asset_id),
                })
                .expect("set the asset");
            app.sync_timeline_audio_peaks();
            app.timeline.audio_peaks.contains_key(&clip_id)
        };
        set_asset(&mut app, &good);

        app.rebuild_audio_caches();
        let ctx = egui::Context::default();
        let started = Instant::now();
        while app.pending_audio_decodes.is_some() {
            assert!(started.elapsed() < Duration::from_secs(60), "decoding ends");
            app.poll_audio_decodes(&ctx);
            thread::sleep(Duration::from_millis(5));
        }
        let buffer = app.decoded_audio.get(&good).expect("the video has sound");
        assert!((buffer.duration_secs() - 1.0).abs() < 0.01);
        assert!(!app.decoded_audio.contains_key(&bad));

        assert!(set_asset(&mut app, &good), "the clip shows its waveform");
        assert!(
            !set_asset(&mut app, &bad),
            "a clip with another asset does not keep the old waveform"
        );
    }
}
