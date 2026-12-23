//! Application-facing plugin audio provider: resolves API-1 audio contributions from the
//! plugin registry snapshot of the audio being mixed, runs the sandboxed module through
//! `zc-plugin-host` and records failures for the inspector. No caching: module input is the
//! audio itself, so every block is computed exactly once per mix either way.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::Value;
use zc_audio::{PluginAudioContext, PluginAudioError, PluginAudioProvider};
use zc_plugin::{AudioContribution, LoadedApiPlugin, PluginRegistry};

use crate::ModuleRuntime;
use crate::plugin_modules::coerce_plugin_properties;

#[derive(Default)]
struct AudioProviderInner {
    runtime: ModuleRuntime,
    /// Most recent module failure per contribution id, for the effect inspector.
    errors: BTreeMap<String, String>,
}

/// Shared plugin audio provider installed on every audio mixing path of the application.
#[derive(Default)]
pub struct PluginModuleAudioProvider {
    inner: Mutex<AudioProviderInner>,
}

impl PluginModuleAudioProvider {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Most recent module failure for one contribution, if any. Used only for display.
    #[must_use]
    pub fn last_error(&self, contribution_id: &str) -> Option<String> {
        self.inner.lock().ok()?.errors.get(contribution_id).cloned()
    }

    /// Snapshot of the most recent failure per contribution id, for error display.
    #[must_use]
    pub fn errors_snapshot(&self) -> BTreeMap<String, String> {
        self.inner
            .lock()
            .map(|inner| inner.errors.clone())
            .unwrap_or_default()
    }

    /// Drops the cached module of one plugin, e.g. when it is disabled, removed or updated.
    /// Correctness never depends on this (resolution checks enabled state and version),
    /// it only bounds memory and forces recompilation.
    pub fn drop_plugin(&self, plugin_id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.runtime.drop_plugin(plugin_id);
        }
    }

    /// Drops every cached module and error, e.g. when plugins are installed or removed.
    pub fn clear(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.runtime = ModuleRuntime::new();
            inner.errors.clear();
        }
    }
}

fn resolve_audio<'a>(
    plugins: &'a PluginRegistry,
    effect_id: &str,
) -> Option<(&'a LoadedApiPlugin, &'a AudioContribution)> {
    let (plugin_id, contribution) = effect_id.split_once('/')?;
    if !plugins.is_enabled(plugin_id) {
        return None;
    }
    let plugin = plugins.api_plugin(plugin_id)?;
    let audio = plugin
        .manifest
        .contributes
        .audio
        .iter()
        .find(|a| a.id == contribution)?;
    Some((plugin, audio))
}

impl PluginAudioProvider for PluginModuleAudioProvider {
    fn plugin_audio_available(&self, plugins: &PluginRegistry, effect_id: &str) -> bool {
        resolve_audio(plugins, effect_id).is_some()
    }

    fn process_plugin_audio(
        &self,
        plugins: &PluginRegistry,
        effect_id: &str,
        properties: &Value,
        context: PluginAudioContext,
        samples: &[f32],
    ) -> Result<Vec<f32>, PluginAudioError> {
        let Some((plugin, audio)) = resolve_audio(plugins, effect_id) else {
            return Err(PluginAudioError::Missing);
        };
        let frames = samples.len() / context.channels as usize;
        let result = self.run_module(plugin, audio, properties, context, samples, frames);
        if let Ok(mut inner) = self.inner.lock() {
            match &result {
                Ok(_) => {
                    inner.errors.remove(effect_id);
                }
                Err(PluginAudioError::Failed(message)) => {
                    inner.errors.insert(effect_id.to_owned(), message.clone());
                }
                Err(PluginAudioError::Missing) => {}
            }
        }
        result
    }
}

impl PluginModuleAudioProvider {
    fn run_module(
        &self,
        plugin: &LoadedApiPlugin,
        audio: &AudioContribution,
        properties: &Value,
        context: PluginAudioContext,
        samples: &[f32],
        frames: usize,
    ) -> Result<Vec<f32>, PluginAudioError> {
        let input: BTreeMap<String, Value> = properties
            .as_object()
            .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        // Unknown stored keys (e.g. a plugin updated in place) are dropped, never fatal:
        // the schema fills every remaining value with defaults and clamps out-of-range ones.
        let input: BTreeMap<String, Value> = input
            .into_iter()
            .filter(|(key, _)| audio.properties.iter().any(|schema| &schema.id == key))
            .collect();
        let coerced = coerce_plugin_properties(&input, &audio.properties)
            .map_err(|err| PluginAudioError::Failed(err.to_string()))?;
        let header = serde_json::json!({
            "properties": coerced,
            "sampleRate": context.sample_rate,
            "channels": context.channels,
            "frames": frames,
            "position": context.position,
        });
        let mut data = Vec::with_capacity(samples.len() * 4);
        for sample in samples {
            data.extend_from_slice(&sample.to_le_bytes());
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| PluginAudioError::Failed("provider lock poisoned".to_owned()))?;
        let module = inner
            .runtime
            .module_for(plugin, &audio.run.module)
            .map_err(|err| PluginAudioError::Failed(err.to_string()))?;
        let output = module
            .call(
                &audio.run.function,
                &header,
                &data,
                zc_plugin_host::Limits::default(),
            )
            .map_err(|err| PluginAudioError::Failed(err.to_string()))?;
        zc_plugin_host::decode_audio_output(&output, context.sample_rate, context.channels, frames)
            .map_err(|err| PluginAudioError::Failed(err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde_json::json;
    use zc_plugin::{PluginValidationHooks, parse_api_plugin_files};
    use zc_project::PropertyTrack;

    use crate::Command;

    /// Gain module: copies the input header region verbatim into the output (every exact-match
    /// header validation then passes automatically) and writes every input sample scaled by 0.5.
    fn gain_module_wasm() -> Vec<u8> {
        wat::parse_str(
            r#"(module
                (memory (export "memory") 4)
                (func (export "zc_alloc") (param i32) (result i32)
                    (i32.const 200000))
                (func (export "process") (param $ptr i32) (param $len i32) (result i64)
                    (local $hlen i32) (local $pad i32) (local $doff i32)
                    (local $i i32) (local $data_len i32) (local $samples i32)
                    (local.set $hlen (i32.load (local.get $ptr)))
                    (local.set $pad
                        (i32.rem_u
                            (i32.sub (i32.const 4) (i32.rem_u (local.get $hlen) (i32.const 4)))
                            (i32.const 4)))
                    (local.set $doff
                        (i32.add (i32.const 4) (i32.add (local.get $hlen) (local.get $pad))))
                    ;; copy the whole header region (length prefix + json + padding) verbatim
                    (local.set $i (i32.const 0))
                    (block $done_copy
                        (loop $copy
                            (br_if $done_copy (i32.ge_u (local.get $i) (local.get $doff)))
                            (i32.store8
                                (i32.add (i32.const 1024) (local.get $i))
                                (i32.load8_u (i32.add (local.get $ptr) (local.get $i))))
                            (local.set $i (i32.add (local.get $i) (i32.const 1)))
                            (br $copy)))
                    ;; scale every f32 sample by 0.5
                    (local.set $data_len (i32.sub (local.get $len) (local.get $doff)))
                    (local.set $samples (i32.div_u (local.get $data_len) (i32.const 4)))
                    (local.set $i (i32.const 0))
                    (block $done_samples
                        (loop $scale
                            (br_if $done_samples (i32.ge_u (local.get $i) (local.get $samples)))
                            (f32.store
                                (i32.add
                                    (i32.add (i32.const 1024) (local.get $doff))
                                    (i32.mul (local.get $i) (i32.const 4)))
                                (f32.mul
                                    (f32.load
                                        (i32.add
                                            (i32.add (local.get $ptr) (local.get $doff))
                                            (i32.mul (local.get $i) (i32.const 4))))
                                    (f32.const 0.5)))
                            (local.set $i (i32.add (local.get $i) (i32.const 1)))
                            (br $scale)))
                    (i64.or
                        (i64.shl (i64.const 1024) (i64.const 32))
                        (i64.extend_i32_u (i32.add (local.get $doff) (local.get $data_len)))))
            )"#,
        )
        .expect("gain WAT compiles")
    }

    /// Trap module: valid wasm that always unreachable-traps, for the failure path.
    fn trapping_module_wasm() -> Vec<u8> {
        wat::parse_str(
            r#"(module
                (memory (export "memory") 1)
                (func (export "zc_alloc") (param i32) (result i32) (i32.const 1024))
                (func (export "process") (param i32 i32) (result i64)
                    unreachable)
            )"#,
        )
        .expect("trap WAT compiles")
    }

    fn audio_plugin_files(wasm_bytes: &[u8]) -> BTreeMap<String, Arc<[u8]>> {
        let manifest = json!({
            "format":"zoidcraft-plugin","api":1,"id":"acme.audio","name":"Audio","version":"1.0.0","author":"A",
            "modules": { "main": "main.wasm" },
            "contributes": {
                "audio": [{
                    "id": "gain", "name": "Gain",
                    "properties": [
                        { "id": "gain", "name": "Gain", "type": "number", "default": 0.5, "min": 0, "max": 2 }
                    ],
                    "run": { "module": "main", "function": "process" }
                }]
            },
        });
        BTreeMap::from([
            (
                "plugin.json".to_owned(),
                Arc::from(serde_json::to_vec(&manifest).unwrap()),
            ),
            ("main.wasm".to_owned(), Arc::from(wasm_bytes)),
        ])
    }

    fn install_audio_plugin(registry: &mut zc_plugin::PluginRegistry, wasm_bytes: &[u8]) {
        let files = audio_plugin_files(wasm_bytes);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        registry
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
    }

    fn tone_project(length_frames: f64) -> zc_project::Project {
        let sr = 48_000u32;
        let mut project = zc_project::Project::new_cm3_default();
        project.sequence.fps = 30;
        project.sequence.length_frames = length_frames;
        let frames = sr as usize;
        let tone: Vec<[f32; 2]> = (0..frames).map(|_| [0.8, 0.8]).collect();
        let wav = zc_audio::encode_wav_f32_stereo(&tone, sr);
        let size = wav.len() as u64;
        project.assets.insert(
            "tone.wav".to_owned(),
            zc_project::AssetRecord {
                id: "tone.wav".to_owned(),
                kind: zc_project::AssetKind::default(),
                source: zc_project::AssetSource::default(),
                filename: "tone.wav".to_owned(),
                url: None,
                external: false,
                bytes: Some(wav.into()),
                missing: false,
                sha256: String::new(),
                size,
                preserved: BTreeMap::new(),
            },
        );
        project.sequence.audio_tracks = vec![zc_project::AudioTrack {
            id: zc_project::Uuid::new_v4(),
            name: "A1".to_owned(),
            enabled: true,
            muted: false,
            solo: false,
            locked: false,
            clips: vec![zc_project::AudioClip {
                id: zc_project::Uuid::new_v4(),
                name: "Tone".to_owned(),
                start: 0.0,
                length: length_frames,
                link: None,
                media: Some("tone.wav".to_owned()),
                time_curve: PropertyTrack::linear_time_curve(length_frames, 30),
                audio: zc_project::AudioClipData::default(),
                effects: Vec::new(),
                preserved: BTreeMap::new(),
            }],
            preserved: BTreeMap::new(),
        }];
        project
    }

    fn mix_session_audio(session: &crate::Session) -> Vec<[f32; 2]> {
        zc_audio::mix_project_audio_with_precomps_filtered(
            &session.project,
            0.0,
            30.0,
            48_000,
            true,
            Some(session.plugin_audio_mix()),
        )
        .expect("mix succeeds")
        .expect("audio present")
    }

    #[test]
    fn plugin_audio_effect_end_to_end_undo_save_missing() {
        let wasm = gain_module_wasm();
        let mut registry = zc_plugin::PluginRegistry::new();
        install_audio_plugin(&mut registry, &wasm);
        let mut session = crate::Session::from_project(tone_project(30.0), registry.clone());

        // 1. Add the plugin audio effect to the audio clip.
        let clip_id = session.document().audio_tracks[0].clips[0].id.clone();
        let result = session
            .execute(Command::AddEffect {
                clip_id: clip_id.clone(),
                kind: "acme.audio/gain".to_owned(),
                name: None,
            })
            .expect("plugin audio effect can be added to an audio clip");
        let effect_id = result["effect_id"].as_str().expect("effect id").to_owned();

        // The schema default lands as a session property and the project carries the effect.
        let doc_clip = &session.document().audio_tracks[0].clips[0];
        let fx = doc_clip
            .effects
            .iter()
            .find(|fx| fx.id == effect_id)
            .expect("effect in document");
        assert_eq!(fx.kind, "acme.audio/gain");
        assert!(fx.properties.contains_key("gain"));
        let project_clip = &session.project.sequence.audio_tracks[0].clips[0];
        assert_eq!(project_clip.effects.len(), 1);
        assert!(
            session.project.plugin_requirements.contains("acme.audio"),
            "the project tracks the plugin requirement"
        );

        // 2. The module halves every sample of the clip's contribution.
        let mixed = mix_session_audio(&session);
        assert!(
            (mixed[500][0] - 0.4).abs() < 1e-3,
            "0.8 tone through 0.5 gain, got {}",
            mixed[500][0]
        );

        // 3. Undo removes the effect (full-volume audio), redo restores it.
        session.execute(Command::Undo).expect("undo");
        assert!(
            session.project.sequence.audio_tracks[0].clips[0]
                .effects
                .is_empty()
        );
        let unmixed = mix_session_audio(&session);
        assert!((unmixed[500][0] - 0.8).abs() < 1e-3);
        session.execute(Command::Redo).expect("redo");
        assert_eq!(
            session.project.sequence.audio_tracks[0].clips[0]
                .effects
                .len(),
            1
        );

        // 4. Save/open round trip: the .zcraft archive codec (asset bytes never embed in
        // JSON) plus a fresh session keeps the effect working.
        let saved = zc_project::save_zcraft_to_bytes(&session.project).expect("serialize project");
        let reopened_project =
            zc_project::load_zcraft_from_bytes(&saved).expect("project round-trips");
        let reopened = crate::Session::from_project(reopened_project.clone(), registry);
        let remixed = mix_session_audio(&reopened);
        let loaded_fx = &reopened_project.sequence.audio_tracks[0].clips[0].effects;
        assert!(
            (remixed[500][0] - 0.4).abs() < 1e-3,
            "reopened project mixes: got {}, effects in loaded project: {loaded_fx:?}",
            remixed[500][0]
        );

        // 5. Missing plugin: silence but every value survives on the effect.
        let missing =
            crate::Session::from_project(reopened_project, zc_plugin::PluginRegistry::new());
        let silent = mix_session_audio(&missing);
        assert!(
            silent
                .iter()
                .all(|frame| frame[0] == 0.0 && frame[1] == 0.0),
            "missing plugin silences the contribution"
        );
        let doc_fx = &missing.document().audio_tracks[0].clips[0].effects[0];
        assert_eq!(doc_fx.kind, "acme.audio/gain");
        assert!(
            doc_fx.properties.contains_key("gain"),
            "values survive without the plugin"
        );
        // And the project model still carries the parameters after a sync round.
        let project_fx = &missing.project.sequence.audio_tracks[0].clips[0].effects[0];
        assert!(project_fx.params.contains_key("gain"));
    }

    #[test]
    fn trapping_module_is_silence_with_a_recorded_error() {
        let wasm = trapping_module_wasm();
        let mut registry = zc_plugin::PluginRegistry::new();
        install_audio_plugin(&mut registry, &wasm);
        let mut session = crate::Session::from_project(tone_project(30.0), registry);
        let clip_id = session.document().audio_tracks[0].clips[0].id.clone();
        session
            .execute(Command::AddEffect {
                clip_id,
                kind: "acme.audio/gain".to_owned(),
                name: None,
            })
            .expect("add effect");
        let mixed = mix_session_audio(&session);
        assert!(
            mixed.iter().all(|frame| frame[0] == 0.0 && frame[1] == 0.0),
            "trapping module output is silence"
        );
        let error = session
            .plugin_audio_provider()
            .last_error("acme.audio/gain");
        assert!(error.is_some(), "module failure is visible");
    }
}
