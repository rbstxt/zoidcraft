//! Project lifecycle (new/open/save/`.pz` export), autosave & recovery
//! snapshots, settings, modals, and status overlays.

use super::*;

pub(crate) const TOAST_LIFETIME: Duration = Duration::from_secs(4);

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MAX_RECOVERY_SNAPSHOTS: usize = 10;

/// Total disk budget for retained recovery snapshots. Rotation always keeps the newest
/// snapshot even if that single file exceeds the budget.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const MAX_RECOVERY_STORAGE_BYTES: u64 = 256 * 1024 * 1024;

/// Key stored in `Sequence::preserved` inside `.zcraft` saves (stripped on `.pz` export) to
/// persist enabled safe built-in plugins across GUI save & reload without polluting vanilla CM3 `.pz`.
pub(crate) const ZOIDCRAFT_ENABLED_PLUGINS_KEY: &str = "zoidcraftEnabledPlugins";

/// Assets larger than 8 MiB with a local file `url` are converted to lightweight external
/// references inside periodic recovery snapshots so autosave never copies or gzips huge videos.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES: usize = 8 * 1024 * 1024;

/// `localStorage` metadata key for browser autosave snapshots.
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_AUTOSAVE_META_KEY: &str = "zoidcraft.autosave.v1.meta";

/// `localStorage` chunk key prefix (`{WEB_AUTOSAVE_CHUNK_PREFIX}{index}`).
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_AUTOSAVE_CHUNK_PREFIX: &str = "zoidcraft.autosave.v1.chunk.";

/// Maximum characters stored per `localStorage` chunk key (512 KiB).
#[cfg(target_arch = "wasm32")]
pub(crate) const WEB_AUTOSAVE_CHUNK_CHARS: usize = 512 * 1024;

/// Maximum total base64-encoded bytes permitted for a browser autosave snapshot (~4 MiB,
/// staying comfortably within standard 5 MiB `localStorage` quotas).
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const WEB_AUTOSAVE_MAX_ENCODED_BYTES: usize = 4 * 1024 * 1024;

/// Threshold above which embedded assets are externalized in web autosave fallback snapshots.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const WEB_AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES: usize = 256 * 1024;

// ---------------------------------------------------------------------------
// Base64 & Chunked Web Autosave Codec (Zero External Crates)
// ---------------------------------------------------------------------------
#[cfg(any(target_arch = "wasm32", test))]
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ALPHABET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(BASE64_ALPHABET[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut clean = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if !b.is_ascii_whitespace() {
            clean.push(b);
        }
    }
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_owned());
    }
    let decode_val = |b: u8| -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok(u32::from(b - b'A')),
            b'a'..=b'z' => Ok(u32::from(b - b'a') + 26),
            b'0'..=b'9' => Ok(u32::from(b - b'0') + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte: 0x{b:02x}")),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for (idx, chunk) in clean.as_chunks::<4>().0.iter().enumerate() {
        let is_last = (idx + 1) * 4 == clean.len();
        let pad = if chunk[2] == b'=' && chunk[3] == b'=' {
            if !is_last {
                return Err("unexpected base64 padding before end".to_owned());
            }
            2
        } else if chunk[3] == b'=' {
            if !is_last {
                return Err("unexpected base64 padding before end".to_owned());
            }
            1
        } else {
            0
        };
        let v0 = decode_val(chunk[0])?;
        let v1 = decode_val(chunk[1])?;
        let v2 = if pad == 2 { 0 } else { decode_val(chunk[2])? };
        let v3 = if pad >= 1 { 0 } else { decode_val(chunk[3])? };
        let triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((triple >> 16) & 0xFF) as u8);
        if pad < 2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if pad == 0 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(any(target_arch = "wasm32", test))]
fn clone_project_with_asset_byte_cap(src: &Project, max_asset_bytes: usize) -> Project {
    let mut assets = BTreeMap::new();
    for (k, rec) in &src.assets {
        let drop_bytes = rec
            .bytes
            .as_ref()
            .is_some_and(|b| b.len() > max_asset_bytes);
        let copy = if drop_bytes {
            AssetRecord {
                id: rec.id.clone(),
                kind: rec.kind,
                source: rec.source,
                filename: rec.filename.clone(),
                url: rec.url.clone(),
                external: true,
                bytes: None,
                missing: true,
                sha256: rec.sha256.clone(),
                size: rec.size,
                preserved: rec.preserved.clone(),
            }
        } else {
            rec.clone()
        };
        assets.insert(k.clone(), copy);
    }
    Project {
        version: src.version,
        name: src.name.clone(),
        assets,
        media: src.media.clone(),
        sequence: src.sequence.clone(),
        compositions: src.compositions.clone(),
        composition_ids: src.composition_ids.clone(),
        plugin_requirements: src.plugin_requirements.clone(),
        plugin_versions: src.plugin_versions.clone(),
        imported_from_pz_version: src.imported_from_pz_version,
        preserved: src.preserved.clone(),
    }
}

/// Encodes `project` into size-guarded, chunked base64 + JSON metadata suitable for browser
/// `window.localStorage` persistence. Automatically externalizes large embedded assets if the
/// full archive would exceed `max_encoded_bytes`.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn encode_web_autosave_chunks(
    project: &Project,
    timestamp_secs: u64,
    max_encoded_bytes: usize,
    chunk_chars: usize,
) -> Result<(String, Vec<String>, u64), String> {
    let step = chunk_chars.max(1024);
    let mut assets_externalized = false;
    let mut raw_bytes = zc_project::save_zcraft_to_bytes(project)
        .map_err(|e| format!("failed to serialize web autosave snapshot: {e}"))?;
    let mut encoded = encode_base64(&raw_bytes);

    if encoded.len() > max_encoded_bytes {
        let trimmed =
            clone_project_with_asset_byte_cap(project, WEB_AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES);
        raw_bytes = zc_project::save_zcraft_to_bytes(&trimmed)
            .map_err(|e| format!("failed to serialize trimmed web autosave snapshot: {e}"))?;
        encoded = encode_base64(&raw_bytes);
        assets_externalized = true;
    }

    if encoded.len() > max_encoded_bytes {
        let metadata_only = clone_project_with_asset_byte_cap(project, 0);
        raw_bytes = zc_project::save_zcraft_to_bytes(&metadata_only)
            .map_err(|e| format!("failed to serialize lightweight web autosave snapshot: {e}"))?;
        encoded = encode_base64(&raw_bytes);
        assets_externalized = true;
    }

    if encoded.len() > max_encoded_bytes {
        return Err(format!(
            "web autosave snapshot ({} bytes encoded) exceeds browser storage budget ({} bytes)",
            encoded.len(),
            max_encoded_bytes
        ));
    }

    let chunks: Vec<String> = encoded
        .as_bytes()
        .chunks(step)
        .map(|slice| std::str::from_utf8(slice).unwrap_or_default().to_owned())
        .collect();
    let digest = sha256_hex(&raw_bytes);
    let raw_len = raw_bytes.len() as u64;
    let meta = json!({
        "version": 1_u32,
        "project_name": project.name,
        "timestamp_secs": timestamp_secs,
        "raw_bytes": raw_len,
        "chunks": chunks.len(),
        "sha256": digest,
        "assets_externalized": assets_externalized,
    });
    let meta_json =
        serde_json::to_string(&meta).map_err(|e| format!("failed to encode autosave meta: {e}"))?;
    Ok((meta_json, chunks, raw_len))
}

/// Validates and decodes chunked base64 + JSON metadata produced by [`encode_web_autosave_chunks`].
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn decode_web_autosave_chunks(
    meta_json: &str,
    chunks: &[String],
) -> Result<(Project, u64, u64), String> {
    let meta: Value = serde_json::from_str(meta_json)
        .map_err(|e| format!("invalid web autosave metadata: {e}"))?;
    let version = meta.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version != 1 {
        return Err(format!("unsupported web autosave version: {version}"));
    }
    let expected_chunks = meta
        .get("chunks")
        .and_then(Value::as_u64)
        .ok_or_else(|| "web autosave metadata missing chunk count".to_owned())?
        as usize;
    if expected_chunks == 0 || chunks.len() != expected_chunks {
        return Err(format!(
            "web autosave chunk count mismatch (expected {expected_chunks}, got {})",
            chunks.len()
        ));
    }
    let expected_sha = meta
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| "web autosave metadata missing sha256".to_owned())?;
    let timestamp_secs = meta
        .get("timestamp_secs")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    let total_len: usize = chunks.iter().map(String::len).sum();
    let mut joined = String::with_capacity(total_len);
    for chunk in chunks {
        joined.push_str(chunk);
    }
    let raw_bytes = decode_base64(&joined)?;
    let actual_sha = sha256_hex(&raw_bytes);
    if actual_sha != expected_sha {
        return Err("web autosave snapshot failed SHA-256 integrity check".to_owned());
    }
    let project = zc_project::load_zcraft_from_bytes(&raw_bytes)
        .map_err(|e| format!("failed to load web autosave project: {e}"))?;
    Ok((project, timestamp_secs, raw_bytes.len() as u64))
}

#[cfg(target_arch = "wasm32")]
static WEB_UNSAVED_DIRTY: AtomicBool = AtomicBool::new(false);

#[cfg(target_arch = "wasm32")]
static WEB_BEFOREUNLOAD_REGISTERED: AtomicBool = AtomicBool::new(false);

#[cfg(target_arch = "wasm32")]
struct WebAutosaveRuntime {
    startup_checked: bool,
    last_autosave_at: Instant,
    last_autosave_revision: u64,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WEB_AUTOSAVE_RUNTIME: std::cell::RefCell<WebAutosaveRuntime> =
        std::cell::RefCell::new(WebAutosaveRuntime {
            startup_checked: false,
            last_autosave_at: Instant::now(),
            last_autosave_revision: 0,
        });
}

/// Updates the global unsaved-changes flag read by the browser `beforeunload` listener.
#[cfg(target_arch = "wasm32")]
pub(crate) fn set_web_unsaved_dirty(dirty: bool) {
    WEB_UNSAVED_DIRTY.store(dirty, Ordering::Relaxed);
}

/// Registers a single idempotent `window` `beforeunload` handler that prompts the user before
/// leaving or closing the tab whenever [`set_web_unsaved_dirty`] is `true`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn register_web_beforeunload_guard() -> bool {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    if WEB_BEFOREUNLOAD_REGISTERED.swap(true, Ordering::SeqCst) {
        return true;
    }
    let Some(window) = web_sys::window() else {
        WEB_BEFOREUNLOAD_REGISTERED.store(false, Ordering::SeqCst);
        return false;
    };
    let window_js: &JsValue = window.as_ref();
    let Ok(add_listener_val) =
        js_sys::Reflect::get(window_js, &JsValue::from_str("addEventListener"))
    else {
        WEB_BEFOREUNLOAD_REGISTERED.store(false, Ordering::SeqCst);
        return false;
    };
    let Ok(add_listener) = add_listener_val.dyn_into::<js_sys::Function>() else {
        WEB_BEFOREUNLOAD_REGISTERED.store(false, Ordering::SeqCst);
        return false;
    };

    let handler = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
        if !WEB_UNSAVED_DIRTY.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(prevent) = js_sys::Reflect::get(&event, &JsValue::from_str("preventDefault"))
            && let Ok(func) = prevent.dyn_into::<js_sys::Function>()
        {
            let _ = func.call0(&event);
        }
        let _ = js_sys::Reflect::set(
            &event,
            &JsValue::from_str("returnValue"),
            &JsValue::from_str(""),
        );
    });

    let attached = add_listener
        .call2(
            window_js,
            &JsValue::from_str("beforeunload"),
            handler.as_ref(),
        )
        .is_ok();
    if attached {
        handler.forget();
        true
    } else {
        WEB_BEFOREUNLOAD_REGISTERED.store(false, Ordering::SeqCst);
        false
    }
}

#[cfg(target_arch = "wasm32")]
fn web_local_storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

#[cfg(target_arch = "wasm32")]
fn read_web_autosave_chunk_count(storage: &web_sys::Storage) -> usize {
    storage
        .get_item(WEB_AUTOSAVE_META_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|meta| meta.get("chunks").and_then(Value::as_u64))
        .unwrap_or(0) as usize
}

/// Saves a chunked, quota-guarded recovery snapshot of `session` into browser `localStorage`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn save_web_autosave_snapshot(
    session: &Session,
) -> Result<RecoverySnapshotInfo, String> {
    let storage =
        web_local_storage().ok_or_else(|| "Browser localStorage is unavailable".to_owned())?;
    let project = prepare_project_for_zcraft_save(session);
    let timestamp_secs = (js_sys::Date::now() / 1000.0).max(0.0) as u64;
    let (meta_json, chunks, raw_len) = encode_web_autosave_chunks(
        &project,
        timestamp_secs,
        WEB_AUTOSAVE_MAX_ENCODED_BYTES,
        WEB_AUTOSAVE_CHUNK_CHARS,
    )?;

    let prev_chunks = read_web_autosave_chunk_count(&storage);
    let chunk_key = |idx: usize| format!("{WEB_AUTOSAVE_CHUNK_PREFIX}{idx}");
    let written_keys = || {
        (0..chunks.len())
            .map(chunk_key)
            .chain([WEB_AUTOSAVE_META_KEY.to_owned()])
    };
    let previous: Vec<Option<String>> = written_keys()
        .map(|key| storage.get_item(&key).ok().flatten())
        .collect();
    let stored = chunks
        .iter()
        .chain([&meta_json])
        .zip(written_keys())
        .all(|(value, key)| storage.set_item(&key, value).is_ok());
    if !stored {
        // Free the space first, then put the previous snapshot back: an older one beats none.
        for key in written_keys() {
            let _ = storage.remove_item(&key);
        }
        for (key, value) in written_keys().zip(&previous) {
            if let Some(value) = value {
                let _ = storage.set_item(&key, value);
            }
        }
        return Err("Browser localStorage quota exceeded while saving autosave".to_owned());
    }
    for stale_idx in chunks.len()..prev_chunks {
        let key = format!("{WEB_AUTOSAVE_CHUNK_PREFIX}{stale_idx}");
        let _ = storage.remove_item(&key);
    }

    Ok(RecoverySnapshotInfo {
        filename: format!("browser-autosave-{timestamp_secs}.zcraft"),
        timestamp_secs,
        size_bytes: raw_len,
        path: PathBuf::from(WEB_AUTOSAVE_META_KEY),
    })
}

/// Reads lightweight metadata for an existing browser `localStorage` recovery snapshot without
/// decoding the full project archive.
#[cfg(target_arch = "wasm32")]
pub(crate) fn peek_web_autosave_info() -> Option<RecoverySnapshotInfo> {
    let storage = web_local_storage()?;
    let meta_json = storage.get_item(WEB_AUTOSAVE_META_KEY).ok()??;
    let meta: Value = serde_json::from_str(&meta_json).ok()?;
    if meta.get("version").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let chunk_count = meta.get("chunks").and_then(Value::as_u64)? as usize;
    if chunk_count == 0 {
        return None;
    }
    // Quick check that the first chunk exists before advertising recovery.
    storage
        .get_item(&format!("{WEB_AUTOSAVE_CHUNK_PREFIX}0"))
        .ok()??;
    let timestamp_secs = meta
        .get("timestamp_secs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let size_bytes = meta.get("raw_bytes").and_then(Value::as_u64).unwrap_or(0);
    Some(RecoverySnapshotInfo {
        filename: format!("browser-autosave-{timestamp_secs}.zcraft"),
        timestamp_secs,
        size_bytes,
        path: PathBuf::from(WEB_AUTOSAVE_META_KEY),
    })
}

/// Loads and verifies the saved browser `localStorage` autosave [`Project`] snapshot.
#[cfg(target_arch = "wasm32")]
pub(crate) fn load_web_autosave_snapshot() -> Result<Project, String> {
    let storage =
        web_local_storage().ok_or_else(|| "Browser localStorage is unavailable".to_owned())?;
    let meta_json = storage
        .get_item(WEB_AUTOSAVE_META_KEY)
        .ok()
        .flatten()
        .ok_or_else(|| "No browser autosave snapshot found".to_owned())?;
    let meta: Value = serde_json::from_str(&meta_json)
        .map_err(|e| format!("invalid browser autosave metadata: {e}"))?;
    let chunk_count = meta
        .get("chunks")
        .and_then(Value::as_u64)
        .ok_or_else(|| "browser autosave metadata missing chunk count".to_owned())?
        as usize;
    let mut chunks = Vec::with_capacity(chunk_count);
    for idx in 0..chunk_count {
        let key = format!("{WEB_AUTOSAVE_CHUNK_PREFIX}{idx}");
        let chunk = storage
            .get_item(&key)
            .ok()
            .flatten()
            .ok_or_else(|| format!("missing browser autosave chunk {idx}"))?;
        chunks.push(chunk);
    }
    let (project, _, _) = decode_web_autosave_chunks(&meta_json, &chunks)?;
    Ok(project)
}

/// Removes any stored browser `localStorage` autosave snapshot and all of its chunks.
#[cfg(target_arch = "wasm32")]
pub(crate) fn clear_web_autosave_snapshot() {
    let Some(storage) = web_local_storage() else {
        return;
    };
    let count = read_web_autosave_chunk_count(&storage).max(16);
    for idx in 0..count {
        let key = format!("{WEB_AUTOSAVE_CHUNK_PREFIX}{idx}");
        let _ = storage.remove_item(&key);
    }
    let _ = storage.remove_item(WEB_AUTOSAVE_META_KEY);
}

// ---------------------------------------------------------------------------
// Top-Level ZoidCraft Desktop Application
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingUnsavedAction {
    NewProject,
    OpenProject,
    OpenPluginTemplate(String, String),
    #[cfg(not(target_arch = "wasm32"))]
    OpenDroppedProject(PathBuf),
    #[cfg(target_arch = "wasm32")]
    OpenDroppedWebProject(web::File),
    CloseWindow,
}

struct ProjectSaveSnapshot {
    project: Project,
    omitted_embedded_count: usize,
    missing_asset_names: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ProjectSaveCompletion {
    result: Result<(), zc_project::ProjectError>,
    omitted_embedded_count: usize,
    missing_asset_names: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PendingProjectSave {
    pub rx: Receiver<ProjectSaveCompletion>,
    pub cancel: Arc<AtomicBool>,
    pub target_path: PathBuf,
    /// Undo history revision that is being written.
    pub revision: u64,
    pub include_assets: bool,
    pub started_at: Instant,
    pub stop_requested: bool,
    /// Another project was opened since, so the result says nothing about the open one.
    pub detached: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub(crate) enum RestorePointContinuation {
    UnsavedAction(PendingUnsavedAction),
    RestoreSnapshot(PathBuf),
    DisablePlugins(Vec<String>),
    DisableAllOptionalPlugins,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PendingRestorePointBackup {
    pub rx: Receiver<Result<RecoverySnapshotInfo, String>>,
    pub continuation: RestorePointContinuation,
}

/// Computes the bottom-center anchor point inside the viewport for the non-blocking
/// crash-recovery banner so it never obscures the top toolbar, sidebar, top-left viewport
/// HUD, or floating Graph Editor titlebar.
#[cfg(test)]
pub(crate) fn recovery_banner_anchor_pos(viewport_rect: Option<Rect>) -> Option<Pos2> {
    let vp = viewport_rect?;
    if vp.width() <= 60.0 || vp.height() <= 40.0 {
        return None;
    }
    Some(Pos2::new(
        vp.center().x.round(),
        (vp.bottom() - 10.0).round(),
    ))
}

/// Height reserved at the top of the viewport for floating HUD pills (gizmo/camera/guides/FPS)
/// so top-center banners never cover the viewport toolbar.
pub(crate) const VIEWPORT_HUD_TOP_CLEARANCE_PX: f32 = 40.0;

/// Computes `(clamped_banner_width, viewport_inner_bounds)` strictly within
/// `viewport_rect.shrink(8.0)` so viewport banners never spill onto the Media sidebar
/// even at compact `800×540` window sizes.
pub(crate) fn compute_viewport_banner_bounds(
    viewport_rect: Rect,
    max_width: f32,
) -> Option<(f32, Rect)> {
    compute_viewport_banner_bounds_with_top_inset(viewport_rect, max_width, 8.0)
}

/// Computes `(clamped_banner_width, viewport_inner_bounds)` clamped within `viewport_rect`
/// with a custom top inset (e.g. below the floating viewport HUD toolbar).
pub(crate) fn compute_viewport_banner_bounds_with_top_inset(
    viewport_rect: Rect,
    max_width: f32,
    top_inset: f32,
) -> Option<(f32, Rect)> {
    let min_x = viewport_rect.left() + 8.0;
    let max_x = viewport_rect.right() - 8.0;
    let min_y = (viewport_rect.top() + top_inset).min(viewport_rect.bottom() - 8.0);
    let max_y = viewport_rect.bottom() - 8.0;
    let bounds = Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y));
    if bounds.width() <= 40.0 || bounds.height() <= 30.0 {
        return None;
    }
    let width = bounds.width().min(max_width).floor();
    Some((width, bounds))
}

/// Clamped placement geometry for transient bottom-right status/error toasts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StatusToastBounds {
    pub(crate) bounds: Rect,
    pub(crate) anchor_pos: Pos2,
    pub(crate) max_width: f32,
}

/// Computes strictly clamped bottom-right toast bounds inside `viewport_rect` (left of the
/// 44px Audio Level Meter + 3px divider reserve) with a bounded maximum width so long error
/// messages wrap cleanly and never overlap Track A1 or the right VU meter.
#[cfg(test)]
pub(crate) fn compute_status_toast_bounds(
    viewport_rect: Option<Rect>,
    screen_rect: Rect,
) -> StatusToastBounds {
    compute_status_toast_bounds_with_bottom_inset(viewport_rect, screen_rect, 0.0)
}

/// Computes strictly clamped bottom-right toast bounds inside `viewport_rect` with an optional
/// `extra_bottom_inset` (e.g., to lift the toast strictly above the autosave Recovery banner).
pub(crate) fn compute_status_toast_bounds_with_bottom_inset(
    viewport_rect: Option<Rect>,
    screen_rect: Rect,
    extra_bottom_inset: f32,
) -> StatusToastBounds {
    const EDGE_PAD: f32 = 10.0;
    const VU_METER_RESERVE: f32 = 56.0; // 44px VU meter + 3px divider + 9px margin
    const MAX_TOAST_WIDTH: f32 = 420.0;

    let base = viewport_rect
        .map(|vp| vp.intersect(screen_rect))
        .filter(|vp| vp.width() >= 80.0 && vp.height() >= 40.0)
        .unwrap_or(screen_rect);

    let left = (base.left() + EDGE_PAD).min(base.right());
    let top = (base.top() + EDGE_PAD).min(base.bottom());
    let right_margin = if base.width() > 240.0 {
        VU_METER_RESERVE
    } else {
        EDGE_PAD
    };
    let right = (base.right() - right_margin)
        .max(left + 40.0)
        .min(base.right());
    let bottom_pad = EDGE_PAD + extra_bottom_inset.max(0.0);
    let bottom = (base.bottom() - bottom_pad)
        .max(top + 20.0)
        .min(base.bottom());
    let bounds = Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom));
    let max_width = bounds.width().clamp(40.0, MAX_TOAST_WIDTH).floor();
    StatusToastBounds {
        bounds,
        anchor_pos: Pos2::new(bounds.right().round(), bounds.bottom().round()),
        max_width,
    }
}

/// Formats a concise missing-plugin banner label with explicit total count and `+{N} more`
/// overflow suffix so long lists never clip mid-word (hover tooltip always lists every plugin).
pub(crate) fn format_missing_plugins_banner_summary(
    plugin_names: &[String],
    narrow: bool,
) -> String {
    match plugin_names {
        [] => String::new(),
        [only] => format!("Disabled plugin (1): {only}"),
        [first, second] => {
            if !narrow && first.chars().count() + second.chars().count() <= 24 {
                format!("Disabled plugins (2): {first}, {second}")
            } else {
                format!("Disabled plugins (2): {first}, +1 more")
            }
        }
        [first, second, rest @ ..] => {
            let total = 2 + rest.len();
            if !narrow && first.chars().count() + second.chars().count() <= 22 {
                format!(
                    "Disabled plugins ({total}): {first}, {second}, +{} more",
                    rest.len()
                )
            } else {
                format!("Disabled plugins ({total}): {first}, +{} more", total - 1)
            }
        }
    }
}

/// Formats a concise non-blocking banner summary when an opened project was saved with
/// newer versions of currently enabled plugins.
pub(crate) fn format_newer_plugins_banner_summary(
    newer_plugins: &[zc_plugin::NewerPluginVersion],
    narrow: bool,
) -> String {
    match newer_plugins {
        [] => String::new(),
        [only] => {
            if narrow {
                format!("Newer plugin: {} ({})", only.name, only.saved_version)
            } else {
                format!(
                    "Newer plugin version: {} (saved {}, installed {})",
                    only.name, only.saved_version, only.installed_version
                )
            }
        }
        [first, second] => {
            if !narrow && first.name.chars().count() + second.name.chars().count() <= 24 {
                format!("Newer plugin versions (2): {}, {}", first.name, second.name)
            } else {
                format!("Newer plugin versions (2): {}, +1 more", first.name)
            }
        }
        [first, second, rest @ ..] => {
            let total = 2 + rest.len();
            if !narrow && first.name.chars().count() + second.name.chars().count() <= 22 {
                format!(
                    "Newer plugin versions ({total}): {}, {}, +{} more",
                    first.name,
                    second.name,
                    rest.len()
                )
            } else {
                format!(
                    "Newer plugin versions ({total}): {}, +{} more",
                    first.name,
                    total - 1
                )
            }
        }
    }
}

/// Formats a Unix timestamp (seconds) as clean human-readable `YYYY-MM-DD HH:MM UTC`
/// using Howard Hinnant's civil-from-days conversion (zero external dependencies).
pub(crate) fn format_recovery_timestamp(timestamp_secs: u64) -> String {
    if timestamp_secs == 0 {
        return "unsaved snapshot".to_owned();
    }
    let secs_per_day = 86_400_u64;
    let days = (timestamp_secs / secs_per_day) as i64;
    let secs_of_day = timestamp_secs % secs_per_day;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;

    // Civil date from days since 1970-01-01.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Detects built-in plugins required by the currently open project that are disabled in
/// `session.plugins`, producing zero false positives on a fresh blank project.
pub(crate) fn collect_disabled_required_plugins(session: &Session) -> Vec<String> {
    let mut required = session.active_plugin_dependencies();
    if !session.project.compositions.is_empty() {
        required.insert("precomp-plus".to_owned());
    }
    for track in &session.document().video_tracks {
        for clip in &track.clips {
            if clip.kind.eq_ignore_ascii_case("precomp")
                || clip.kind.to_ascii_lowercase().contains("precomp-plus")
            {
                required.insert("precomp-plus".to_owned());
            }
            for obj in &clip.objects_3d {
                let kind_lc = obj.kind.to_ascii_lowercase();
                if kind_lc == "flare" || kind_lc.contains("optical-flare") {
                    required.insert("optical-flares".to_owned());
                }
            }
        }
    }
    required
        .into_iter()
        .filter(|id| !id.is_empty() && id != "unknown" && !session.plugins.is_enabled(id))
        .collect()
}

// ---------------------------------------------------------------------------
// Real Disk Autosave & Crash Recovery Helpers (Zero External Crates)
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_recovery_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("ZoidCraft")
                .join("recovery");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata).join("ZoidCraft").join("recovery");
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("zoidcraft").join("recovery");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("zoidcraft")
                .join("recovery");
        }
    }
    std::env::temp_dir().join("zoidcraft-recovery")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn parse_autosave_timestamp_secs(filename: &str, fallback_secs: u64) -> u64 {
    let Some(stem) = filename
        .strip_prefix("autosave-")
        .or_else(|| filename.strip_prefix("manual-"))
        .and_then(|s| s.strip_suffix(".zcraft"))
    else {
        return fallback_secs;
    };
    let head = stem.split('-').next().unwrap_or(stem);
    head.parse::<u64>().unwrap_or(fallback_secs)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn list_recovery_snapshots_in_dir(dir: &Path) -> Vec<RecoverySnapshotInfo> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut snapshots = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(filename) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if !(filename.starts_with("autosave-") || filename.starts_with("manual-"))
            || !filename.ends_with(".zcraft")
        {
            continue;
        }
        let meta = entry.metadata().ok();
        let size_bytes = meta.as_ref().map_or(0, fs::Metadata::len);
        let modified_secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let timestamp_secs = parse_autosave_timestamp_secs(&filename, modified_secs);
        snapshots.push(RecoverySnapshotInfo {
            filename,
            timestamp_secs,
            size_bytes,
            path,
        });
    }
    snapshots.sort_by(|a, b| {
        b.timestamp_secs
            .cmp(&a.timestamp_secs)
            .then_with(|| b.filename.cmp(&a.filename))
    });
    snapshots
}

/// Selects old recovery snapshots for deletion using count and total-size limits.
/// `snapshots` must be newest-first. Index 0 is never selected: losing the newest
/// restore point would defeat crash recovery even when it alone exceeds the budget.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn recovery_snapshot_paths_to_prune(
    snapshots: &[RecoverySnapshotInfo],
    max_keep: usize,
    max_bytes: u64,
) -> Vec<PathBuf> {
    let keep_count = max_keep.max(1);
    let mut prune: Vec<PathBuf> = snapshots
        .iter()
        .skip(keep_count)
        .map(|snap| snap.path.clone())
        .collect();
    let mut total: u64 = snapshots
        .iter()
        .take(keep_count)
        .map(|snap| snap.size_bytes)
        .sum();
    if total <= max_bytes {
        return prune;
    }
    for snap in snapshots
        .iter()
        .take(keep_count)
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if total <= max_bytes {
            break;
        }
        total = total.saturating_sub(snap.size_bytes);
        prune.push(snap.path.clone());
    }
    prune
}

#[cfg(not(target_arch = "wasm32"))]
fn clean_shutdown_marker_path(dir: &Path) -> PathBuf {
    dir.join("last-clean-exit")
}

/// Records a clean process exit. The marker's mtime is intentionally the authoritative
/// value: it is monotonic with respect to immutable snapshot files even within one second.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_clean_shutdown_marker(dir: &Path) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let _ = zc_project::write_atomic(
        &clean_shutdown_marker_path(dir),
        secs.to_string().as_bytes(),
    );
}

/// Returns the newest recovery snapshot produced after the last clean shutdown.
/// A missing marker is treated conservatively as a crash/interrupted first run.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn latest_crash_recovery_snapshot_in_dir(dir: &Path) -> Option<RecoverySnapshotInfo> {
    let latest = list_recovery_snapshots_in_dir(dir).into_iter().next()?;
    let marker = clean_shutdown_marker_path(dir);
    let Ok(marker_meta) = fs::metadata(&marker) else {
        return Some(latest);
    };
    let marker_mtime = marker_meta.modified().ok()?;
    let snapshot_mtime = fs::metadata(&latest.path).ok()?.modified().ok()?;
    if snapshot_mtime > marker_mtime {
        Some(latest)
    } else {
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_recovery_snapshot_to_dir(
    project: &Project,
    dir: &Path,
    max_keep: usize,
) -> Result<RecoverySnapshotInfo, String> {
    save_recovery_snapshot_with_kind(project, dir, max_keep, false)
}

/// Writes a manual restore point. Manual points are listed for recovery but are exempt
/// from automatic count/size rotation and remain until the user deletes them.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_manual_recovery_snapshot_to_dir(
    project: &Project,
    dir: &Path,
) -> Result<RecoverySnapshotInfo, String> {
    save_recovery_snapshot_with_kind(project, dir, MAX_RECOVERY_SNAPSHOTS, true)
}

#[cfg(not(target_arch = "wasm32"))]
fn save_recovery_snapshot_with_kind(
    project: &Project,
    dir: &Path,
    max_keep: usize,
    manual: bool,
) -> Result<RecoverySnapshotInfo, String> {
    fs::create_dir_all(dir).map_err(|e| format!("failed to create recovery directory: {e}"))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let prefix = if manual { "manual" } else { "autosave" };
    let mut candidate_name = format!("{prefix}-{secs}-{millis:03}.zcraft");
    let mut path = dir.join(&candidate_name);
    let mut seq = 1u32;
    while path.exists() {
        candidate_name = format!("{prefix}-{secs}-{millis:03}-{seq}.zcraft");
        path = dir.join(&candidate_name);
        seq = seq.saturating_add(1);
    }

    save_zcraft(project, &path).map_err(|e| format!("failed to write recovery snapshot: {e}"))?;
    if let Err(err) = load_zcraft(&path) {
        let _ = fs::remove_file(&path);
        return Err(format!("recovery snapshot failed verification: {err}"));
    }
    let size_bytes = fs::metadata(&path).map_or(0, |m| m.len());

    // Prune older automatic snapshots beyond count and total-size limits. Manual restore
    // points are exempt and remain until the user deletes them.
    let automatic: Vec<RecoverySnapshotInfo> = list_recovery_snapshots_in_dir(dir)
        .into_iter()
        .filter(|snap| snap.filename.starts_with("autosave-"))
        .collect();
    for old_path in
        recovery_snapshot_paths_to_prune(&automatic, max_keep, MAX_RECOVERY_STORAGE_BYTES)
    {
        let _ = fs::remove_file(old_path);
    }

    Ok(RecoverySnapshotInfo {
        filename: candidate_name,
        timestamp_secs: secs,
        size_bytes,
        path,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b))
        && ca == cb
    {
        return true;
    }
    // Also check canonical parent + exact filename in case one path does not exist yet.
    if let (Some(ap), Some(af), Some(bp), Some(bf)) =
        (a.parent(), a.file_name(), b.parent(), b.file_name())
        && af == bf
        && let (Ok(cap), Ok(cbp)) = (fs::canonicalize(ap), fs::canonicalize(bp))
        && cap == cbp
    {
        return true;
    }
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn validate_save_without_assets_target(
    current_file: Option<&Path>,
    target_path: &Path,
) -> Result<(), String> {
    if let Some(current) = current_file
        && paths_refer_to_same_file(current, target_path)
    {
        return Err(
            "Choose a separate output path when saving without assets so embedded media in the current project is preserved."
                .to_owned(),
        );
    }
    Ok(())
}

fn sync_saved_plugin_versions(
    plugin_requirements: &BTreeSet<String>,
    plugin_versions: &mut BTreeMap<String, String>,
    plugins: &PluginRegistry,
) {
    for id in plugin_requirements {
        let Some(desc) = plugins.get(id) else {
            continue;
        };
        // Keep existing saved versions that are newer semver OR use a foreign numbering
        // scheme (such as Zoidium's bare integer versions like "57").
        let keep_existing = plugin_versions.get(id).is_some_and(|saved| {
            let trimmed = saved.trim();
            !trimmed.is_empty()
                && !matches!(
                    zc_plugin::compare_semver_versions(trimmed, &desc.version),
                    Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                )
        });
        if !keep_existing {
            plugin_versions.insert(id.clone(), desc.version.clone());
        }
    }
}

/// Prepares a cloned [`Project`] for native `.zcraft` saving, syncing active plugin
/// requirements and recording all currently enabled safe built-in plugins inside
/// `sequence.preserved["zoidcraftEnabledPlugins"]` so reopening preserves the exact look.
pub(crate) fn prepare_project_for_zcraft_save(session: &Session) -> Project {
    let mut project = session.project.clone();
    for dep in session.active_plugin_dependencies() {
        project.plugin_requirements.insert(dep);
    }
    sync_saved_plugin_versions(
        &project.plugin_requirements,
        &mut project.plugin_versions,
        &session.plugins,
    );
    let mut enabled: Vec<String> = session
        .plugins
        .enabled_ids()
        .iter()
        .filter(|id| id.as_str() != "core")
        .cloned()
        .collect();
    enabled.sort();
    enabled.dedup();
    if enabled.is_empty() {
        project
            .sequence
            .preserved
            .remove(ZOIDCRAFT_ENABLED_PLUGINS_KEY);
    } else {
        project
            .sequence
            .preserved
            .insert(ZOIDCRAFT_ENABLED_PLUGINS_KEY.to_owned(), json!(enabled));
    }
    project
}

/// Builds a lightweight recovery [`Project`] snapshot for background periodic autosave
/// without copying or gzipping embedded assets larger than
/// [`AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES`] when they already have a local `url`.
/// Leaves `session.project` completely untouched.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prepare_project_for_autosave(session: &Session) -> Project {
    let src = &session.project;
    let mut assets = BTreeMap::new();
    for (k, rec) in &src.assets {
        let should_externalize = rec.url.is_some()
            && rec
                .bytes
                .as_ref()
                .is_some_and(|b| b.len() > AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES);
        let copy = if should_externalize {
            AssetRecord {
                id: rec.id.clone(),
                kind: rec.kind,
                source: rec.source,
                filename: rec.filename.clone(),
                url: rec.url.clone(),
                external: true,
                bytes: None,
                missing: rec.missing,
                sha256: rec.sha256.clone(),
                size: rec.size,
                preserved: rec.preserved.clone(),
            }
        } else {
            rec.clone()
        };
        assets.insert(k.clone(), copy);
    }

    let mut plugin_requirements = src.plugin_requirements.clone();
    for dep in session.active_plugin_dependencies() {
        plugin_requirements.insert(dep);
    }
    let mut plugin_versions = src.plugin_versions.clone();
    sync_saved_plugin_versions(&plugin_requirements, &mut plugin_versions, &session.plugins);
    let mut sequence = src.sequence.clone();
    let mut enabled: Vec<String> = session
        .plugins
        .enabled_ids()
        .iter()
        .filter(|id| id.as_str() != "core")
        .cloned()
        .collect();
    enabled.sort();
    enabled.dedup();
    if enabled.is_empty() {
        sequence.preserved.remove(ZOIDCRAFT_ENABLED_PLUGINS_KEY);
    } else {
        sequence
            .preserved
            .insert(ZOIDCRAFT_ENABLED_PLUGINS_KEY.to_owned(), json!(enabled));
    }

    Project {
        version: src.version,
        name: src.name.clone(),
        assets,
        media: src.media.clone(),
        sequence,
        compositions: src.compositions.clone(),
        composition_ids: src.composition_ids.clone(),
        plugin_requirements,
        plugin_versions,
        imported_from_pz_version: src.imported_from_pz_version,
        preserved: src.preserved.clone(),
    }
}

/// Extracts persisted enabled built-in plugin IDs saved into `sequence.preserved` by
/// [`prepare_project_for_zcraft_save`].
pub(crate) fn extract_saved_enabled_plugins(project: &Project) -> Vec<String> {
    let Some(arr) = project
        .sequence
        .preserved
        .get(ZOIDCRAFT_ENABLED_PLUGINS_KEY)
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn prepare_project_for_pz_export(session: &Session) -> Project {
    let mut project = session.project.clone();
    for dep in session.active_plugin_dependencies() {
        project.plugin_requirements.insert(dep);
    }
    // Never pollute vanilla CM3 `.pz` archives with ZoidCraft-only persisted plugin state.
    project
        .sequence
        .preserved
        .remove(ZOIDCRAFT_ENABLED_PLUGINS_KEY);
    project
}

pub(crate) fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Project".to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl ZoidCraftApp {
    pub(crate) fn show_toast(&mut self, message: impl Into<String>) {
        self.status_toast = Some((message.into(), Instant::now()));
    }

    pub(crate) fn has_unsaved_changes(&self) -> bool {
        self.session.is_dirty() || self.session.history.is_in_transaction()
    }

    pub(crate) fn needs_confirmation_before_replace_or_close(&self) -> bool {
        self.has_unsaved_changes() || self.active_export.is_some()
    }

    pub(crate) fn update_window_title(&mut self, ctx: &egui::Context) {
        let dirty = if self.has_unsaved_changes() { "*" } else { "" };
        let mode_tag = if self.session.plugins.is_vanilla_cm3_mode() {
            " (Core Mode)"
        } else {
            ""
        };
        let name = &self.session.document().project_name;
        let title = format!("ZoidCraft{mode_tag} - {name}{dirty}");
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.maybe_init_web_persistence();
            set_web_unsaved_dirty(self.needs_confirmation_before_replace_or_close());
            self.maybe_periodic_web_autosave(ctx);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn maybe_init_web_persistence(&mut self) {
        let should_check = WEB_AUTOSAVE_RUNTIME.with(|rt| {
            let mut rt = rt.borrow_mut();
            if rt.startup_checked {
                false
            } else {
                rt.startup_checked = true;
                rt.last_autosave_at = Instant::now();
                rt.last_autosave_revision = self.session.revision();
                true
            }
        });
        if should_check {
            let _ = register_web_beforeunload_guard();
            if self.startup_recovery_banner.is_none()
                && !self.has_unsaved_changes()
                && let Some(info) = peek_web_autosave_info()
            {
                self.startup_recovery_banner = Some(info);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn maybe_periodic_web_autosave(&mut self, ctx: &egui::Context) {
        let rev = self.session.revision();
        let needs_snapshot = self.session.is_dirty()
            && WEB_AUTOSAVE_RUNTIME.with(|rt| rt.borrow().last_autosave_revision != rev);
        if !needs_snapshot {
            return;
        }
        let elapsed = WEB_AUTOSAVE_RUNTIME.with(|rt| rt.borrow().last_autosave_at.elapsed());
        let Some(interval) = self
            .workspace
            .panels
            .app_settings
            .automatic_backup_interval()
        else {
            return;
        };
        if elapsed >= interval && !self.session.history.is_in_transaction() {
            WEB_AUTOSAVE_RUNTIME.with(|rt| {
                rt.borrow_mut().last_autosave_at = Instant::now();
            });
            match save_web_autosave_snapshot(&self.session) {
                Ok(_) => {
                    WEB_AUTOSAVE_RUNTIME.with(|rt| {
                        rt.borrow_mut().last_autosave_revision = rev;
                    });
                }
                Err(err) => {
                    tracing::warn!("web autosave snapshot failed: {err}");
                }
            }
        } else {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn handle_restore_web_autosave(&mut self) {
        match load_web_autosave_snapshot() {
            Ok(project) => {
                let before_restore = self.session.snapshot();
                self.load_project_into_session(project, None);
                self.session
                    .history
                    .push("Restore Browser Autosave", before_restore);
                self.startup_recovery_banner = None;
                let rev = self.session.revision();
                WEB_AUTOSAVE_RUNTIME.with(|rt| {
                    let mut rt = rt.borrow_mut();
                    rt.last_autosave_at = Instant::now();
                    rt.last_autosave_revision = rev;
                });
                self.show_toast("Restored browser autosave snapshot");
            }
            Err(err) => {
                self.show_toast(format!("Failed to restore browser autosave: {err}"));
            }
        }
    }

    pub(crate) fn reset_ephemeral_ui_state(&mut self) {
        self.pending_eyedropper = None;
        self.eyedropper_swallow_pointer = false;
        self.last_viewport_render_error = None;

        // Reset ephemeral panel states (plugin_notice, shader_editor, expr_editor,
        // tree drag/rename states, pickers, floating windows) while preserving user
        // layout splits, preferences, export settings, and probed FFmpeg status.
        let mut fresh_panels = PanelsState::default();
        std::mem::swap(
            &mut fresh_panels.objects_split,
            &mut self.workspace.panels.objects_split,
        );
        std::mem::swap(
            &mut fresh_panels.effects_split,
            &mut self.workspace.panels.effects_split,
        );
        std::mem::swap(
            &mut fresh_panels.prop_columns,
            &mut self.workspace.panels.prop_columns,
        );
        std::mem::swap(
            &mut fresh_panels.export_settings,
            &mut self.workspace.panels.export_settings,
        );
        std::mem::swap(
            &mut fresh_panels.export_status,
            &mut self.workspace.panels.export_status,
        );
        std::mem::swap(
            &mut fresh_panels.export_queue,
            &mut self.workspace.panels.export_queue,
        );
        fresh_panels.export_queue_running = self.workspace.panels.export_queue_running;
        std::mem::swap(
            &mut fresh_panels.recovery_snapshots,
            &mut self.workspace.panels.recovery_snapshots,
        );
        std::mem::swap(
            &mut fresh_panels.app_settings,
            &mut self.workspace.panels.app_settings,
        );
        self.workspace.panels = fresh_panels;
        self.workspace.panels.plugin_notice = None;
        self.workspace.panels.floating_windows.clear_focus();
        self.workspace.audio_meter = Default::default();
        self.workspace.viewport_draw_tool = None;

        self.timeline.drag_state = TimelineDragState::None;
        self.timeline.snap_guide_x = None;
        self.timeline.box_selected_clips.clear();
        self.viewport.drag_state = ViewportDragState::None;
        self.viewport.active_draw_tool = None;
        self.viewport.active_camera_id = None;
        self.viewport.reset_2d_view();

        self.graph_editor.focused_property = None;
        self.graph_editor.selected_keys.clear();
        self.graph_editor.handles.clear();
        self.graph_editor.track_cache = None;
        self.graph_editor.drag_state = GraphDragState::None;
        self.graph_editor.snap_guide_frame = None;
        self.graph_editor.solo_track = None;
        self.graph_editor.hidden_tracks.clear();
        self.graph_editor.show_all_easings_popup = false;
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn needs_restore_point_before_replace(&self) -> bool {
        // A clean disk-backed project can already be recovered by reopening its file. Dirty
        // in-memory edits cannot, so destructive replacement first captures them as a verified
        // automatic restore point.
        self.session.is_dirty()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_restore_point_backup_then(&mut self, continuation: RestorePointContinuation) -> bool {
        if let Some(pending) = self.pending_restore_point_backup.as_mut() {
            // The backup modal blocks project edits; if a close request arrives meanwhile, the
            // newest requested action takes priority when the backup finishes.
            pending.continuation = continuation;
            return true;
        }
        if self.session.history.is_in_transaction() {
            let _ = self.session.commit_transaction(true);
        }
        let project = prepare_project_for_zcraft_save(&self.session);
        let recovery_dir = self.recovery_dir.clone();
        let (tx, rx) = mpsc::channel();
        match thread::Builder::new()
            .name("zc-restore-point-backup".to_owned())
            .spawn(move || {
                let res =
                    save_recovery_snapshot_to_dir(&project, &recovery_dir, MAX_RECOVERY_SNAPSHOTS);
                let _ = tx.send(res);
            }) {
            Ok(_) => {
                self.pending_restore_point_backup =
                    Some(PendingRestorePointBackup { rx, continuation });
                true
            }
            Err(err) => {
                self.failed_restore_point_backup = Some((err.to_string(), continuation));
                true
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn backup_before_unsaved_action(&mut self, action: PendingUnsavedAction) -> bool {
        self.needs_restore_point_before_replace()
            && self.start_restore_point_backup_then(RestorePointContinuation::UnsavedAction(action))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_pending_restore_point_backup(&mut self, ctx: &egui::Context) {
        let outcome = {
            let Some(pending) = self.pending_restore_point_backup.as_ref() else {
                return;
            };
            pending.rx.try_recv()
        };
        match outcome {
            Ok(result) => {
                let pending = self
                    .pending_restore_point_backup
                    .take()
                    .expect("restore-point backup was present while polling");
                match result {
                    Ok(_info) => {
                        self.last_autosave_at = Instant::now();
                        self.last_autosave_revision = self.session.revision();
                        self.refresh_recovery_snapshots();
                        self.perform_restore_point_continuation(pending.continuation, ctx);
                    }
                    Err(err) => {
                        self.failed_restore_point_backup = Some((err, pending.continuation));
                    }
                }
            }
            Err(TryRecvError::Disconnected) => {
                let pending = self
                    .pending_restore_point_backup
                    .take()
                    .expect("restore-point backup was present while polling");
                self.failed_restore_point_backup = Some((
                    "background restore-point worker stopped".to_owned(),
                    pending.continuation,
                ));
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn perform_restore_point_continuation(
        &mut self,
        continuation: RestorePointContinuation,
        ctx: &egui::Context,
    ) {
        match continuation {
            RestorePointContinuation::UnsavedAction(action) => {
                self.perform_pending_unsaved_action_after_backup(action, ctx);
            }
            RestorePointContinuation::RestoreSnapshot(path) => {
                self.perform_restore_recovery_snapshot(&path);
            }
            RestorePointContinuation::DisablePlugins(plugin_ids) => {
                self.perform_disable_plugins(&plugin_ids);
            }
            RestorePointContinuation::DisableAllOptionalPlugins => {
                self.perform_disable_all_optional_plugins();
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn show_restore_point_backup_modals(&mut self, ctx: &egui::Context) {
        if self.pending_restore_point_backup.is_some() {
            Area::new(Id::unique("zc_restore_backup_backdrop"))
                .order(Order::Foreground)
                .fixed_pos(Pos2::ZERO)
                .show(ctx, |ui| {
                    let screen = ctx.input(|i| i.viewport_rect());
                    let _ = ui.allocate_rect(screen, egui::Sense::click());
                    ui.painter().rect_filled(
                        screen,
                        CornerRadius::ZERO,
                        Color32::from_black_alpha(110),
                    );
                });
            egui::Window::new("Backing up project")
                .id(Id::unique("zc_restore_backup_progress"))
                .order(Order::Tooltip)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("Saving a restore point before replacing the current project...");
                });
        }

        let Some((error, continuation)) = self.failed_restore_point_backup.clone() else {
            return;
        };
        let mut continue_without_backup = false;
        let mut keep_current = false;
        egui::Window::new("Backup failed")
            .id(Id::unique("zc_restore_backup_failed"))
            .order(Order::Tooltip)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "The current project could not be backed up: {error}"
                ));
                ui.label("Continuing may discard unsaved work if the next step fails.");
                ui.horizontal(|ui| {
                    if ui.button("Keep current project").clicked() {
                        keep_current = true;
                    }
                    if ui.button("Continue without backup").clicked() {
                        continue_without_backup = true;
                    }
                });
            });
        if keep_current {
            self.failed_restore_point_backup = None;
        } else if continue_without_backup {
            self.failed_restore_point_backup = None;
            self.perform_restore_point_continuation(continuation, ctx);
        }
    }

    pub(crate) fn handle_new_project(&mut self) {
        if self.needs_confirmation_before_replace_or_close() {
            self.pending_unsaved_dialog = Some(PendingUnsavedAction::NewProject);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.backup_before_unsaved_action(PendingUnsavedAction::NewProject) {
            return;
        }
        self.perform_new_project();
    }

    pub(crate) fn perform_new_project(&mut self) {
        self.detach_active_export();
        self.pending_media_imports.clear();
        #[cfg(target_arch = "wasm32")]
        self.web.clear_pending();
        #[cfg(not(target_arch = "wasm32"))]
        self.detach_background_saves();
        if self.session.history.is_in_transaction() {
            let _ = self.session.cancel_transaction();
        }
        let _ = self.session.execute(Command::NewProject);
        apply_default_project_fps(
            &mut self.session,
            self.workspace.panels.app_settings.default_fps,
        );
        self.session.selection.clear_all();
        auto_select_default_scene_clip(&mut self.session);
        self.session.playback.editing_camera = false;
        self.current_file = None;
        self.workspace.project_has_disk_backing = false;
        self.pending_unsaved_dialog = None;
        #[cfg(not(target_arch = "wasm32"))]
        self.restart_autosave_interval();
        #[cfg(target_arch = "wasm32")]
        {
            set_web_unsaved_dirty(false);
            clear_web_autosave_snapshot();
        }
        self.invalidate_project_hash_caches();
        self.cached_missing_plugins_revision = None;
        self.cached_missing_plugins.clear();
        self.dismissed_missing_plugins.clear();
        self.newer_plugin_versions_banner = self
            .session
            .plugins
            .newer_enabled_plugin_versions(&self.session.project.plugin_versions);
        self.newer_plugin_versions_dismissed = false;
        self.reset_live_audio_output();
        self.audio_clock.set_frame(0.0);
        self.last_audio_epoch = self.session.playback.epoch_id;
        self.last_audio_frame = 0.0;
        self.clear_audio_caches();
        self.reset_ephemeral_ui_state();
        self.viewport.camera.reset();
        self.force_single_render = true;
        sync_export_settings_from_session(
            &self.session,
            &mut self.workspace.panels.export_settings,
        );
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate();
        }
        self.show_toast("Created new default project");
    }

    /// Opens a project template contributed by an enabled API-1 plugin. Goes through the same
    /// unsaved-changes confirmation as opening any other project, then loads the template
    /// bytes as a new unsaved project so the original plugin file is never modified.
    pub(crate) fn handle_open_plugin_template(&mut self, plugin_id: &str, template_id: &str) {
        if self.needs_confirmation_before_replace_or_close() {
            self.pending_unsaved_dialog = Some(PendingUnsavedAction::OpenPluginTemplate(
                plugin_id.to_owned(),
                template_id.to_owned(),
            ));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.backup_before_unsaved_action(PendingUnsavedAction::OpenPluginTemplate(
            plugin_id.to_owned(),
            template_id.to_owned(),
        )) {
            return;
        }
        self.perform_open_plugin_template(plugin_id, template_id);
    }

    pub(crate) fn perform_open_plugin_template(&mut self, plugin_id: &str, template_id: &str) {
        let found = self
            .session
            .plugins
            .api_plugin(plugin_id)
            .filter(|plugin| self.session.plugins.is_enabled(plugin_id))
            .and_then(|plugin| {
                plugin
                    .templates
                    .iter()
                    .find(|template| template.id == template_id)
                    .map(|template| (template.name.clone(), template.bytes.clone()))
            });
        let Some((template_name, bytes)) = found else {
            self.show_toast(format!("Template '{template_id}' is not available"));
            return;
        };
        match zc_project::load_zcraft_from_bytes(&bytes) {
            Ok(project) => {
                self.load_project_into_session(project, None);
                self.show_toast(format!("Opened template '{template_name}'"));
            }
            Err(err) => {
                self.show_toast(format!(
                    "Template '{template_name}' could not be opened: {err}"
                ));
            }
        }
    }

    pub(crate) fn handle_open_project(&mut self) {
        if self.needs_confirmation_before_replace_or_close() {
            self.pending_unsaved_dialog = Some(PendingUnsavedAction::OpenProject);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.backup_before_unsaved_action(PendingUnsavedAction::OpenProject) {
            return;
        }
        self.perform_open_project();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn perform_open_project(&mut self) {
        self.pause_playback_for_modal_dialog();
        let chosen = rfd::FileDialog::new()
            .add_filter("ZoidCraft & .pz Projects", &["zcraft", "pz"])
            .pick_file();
        self.last_tick = Instant::now();
        let Some(path) = chosen else {
            return;
        };
        self.open_project_from_path(&path);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_project_from_path(&mut self, path: &Path) {
        let is_pz = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pz"));

        if is_pz {
            self.finish_open_pz(path, import_pz(path));
        } else {
            self.finish_open_zcraft(path, load_zcraft(path));
        }
    }

    fn damaged_parts_notice(&self) -> Option<String> {
        fn has_damaged_payload(preserved: &BTreeMap<String, Value>) -> bool {
            preserved.contains_key("damaged_payload")
        }
        fn push_if_damaged(out: &mut Vec<String>, preserved: &BTreeMap<String, Value>, name: &str) {
            if has_damaged_payload(preserved) {
                out.push(name.to_owned());
            }
        }
        fn collect_object(object: &zc_project::Object3D, out: &mut Vec<String>) {
            push_if_damaged(out, &object.preserved, &object.name);
            if let zc_project::Object3DKind::Group { children, .. } = &object.kind {
                for child in children {
                    collect_object(child, out);
                }
            }
        }
        fn collect_layer(layer: &zc_project::Layer, out: &mut Vec<String>) {
            push_if_damaged(out, &layer.preserved, &layer.name);
            for effect in &layer.effects {
                push_if_damaged(out, &effect.preserved, &effect.name);
            }
            match &layer.kind {
                LayerKind::Composite { layers } => {
                    for child in layers {
                        collect_layer(child, out);
                    }
                }
                LayerKind::Scene3D { objects, .. } => {
                    for object in objects {
                        collect_object(object, out);
                    }
                }
                _ => {}
            }
        }
        fn collect_sequence(sequence: &zc_project::Sequence, out: &mut Vec<String>) {
            for track in &sequence.video_tracks {
                push_if_damaged(out, &track.preserved, &track.name);
                for clip in &track.clips {
                    push_if_damaged(out, &clip.preserved, &clip.name);
                    collect_layer(&clip.layer, out);
                }
            }
            for track in &sequence.audio_tracks {
                push_if_damaged(out, &track.preserved, &track.name);
                for clip in &track.clips {
                    push_if_damaged(out, &clip.preserved, &clip.name);
                    push_if_damaged(out, &clip.audio.preserved, &clip.audio.name);
                }
            }
        }

        let mut names = Vec::new();
        collect_sequence(&self.session.project.sequence, &mut names);
        for composition in self.session.project.compositions.values() {
            collect_sequence(composition, &mut names);
        }
        if names.is_empty() {
            return None;
        }
        let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let extra = names.len().saturating_sub(3);
        let list = if extra > 0 {
            format!("{shown}, +{extra} more")
        } else {
            shown
        };
        Some(format!(
            "Some parts could not be read: {list}; data preserved"
        ))
    }

    fn missing_media_relink_notice(&self) -> Option<String> {
        let names: Vec<String> = self
            .session
            .project
            .assets
            .values()
            .filter(|rec| rec.missing)
            .map(|rec| rec.filename.clone())
            .collect();
        if names.is_empty() {
            return None;
        }
        let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let extra = names.len().saturating_sub(3);
        let list = if extra > 0 {
            format!("{shown}, +{extra} more")
        } else {
            shown
        };
        Some(format!(
            "missing media: {list}; use Media panel > Relink Missing File"
        ))
    }

    pub(crate) fn finish_open_pz(
        &mut self,
        path: &Path,
        result: Result<zc_project::PzImportResult, zc_project::ProjectError>,
    ) {
        let plugins = self.session.plugins.clone();
        match result {
            Ok(imported) => {
                let warn_count = imported.warnings.len();
                let missing_plugins =
                    plugins.missing_required_plugins(&imported.project.plugin_requirements);
                self.load_project_into_session(imported.project, None);
                if !missing_plugins.is_empty() {
                    let missing_labels: Vec<&str> = missing_plugins
                        .iter()
                        .map(|id| plugins.get(id).map_or(id.as_str(), |p| p.name.as_str()))
                        .collect();
                    self.workspace.panels.plugin_notice = Some(format!(
                        "Imported project references disabled plugins: {}",
                        missing_labels.join(", ")
                    ));
                }
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("project.pz");
                let mut msg = if warn_count > 0 {
                    format!("Imported {name} ({warn_count} compatibility warning(s))")
                } else {
                    format!("Imported {name}")
                };
                if let Some(damaged) = self.damaged_parts_notice() {
                    msg.push_str("; ");
                    msg.push_str(&damaged);
                }
                if let Some(missing) = self.missing_media_relink_notice() {
                    msg.push_str("; ");
                    msg.push_str(&missing);
                }
                self.show_toast(msg);
            }
            Err(err) => self.show_toast(format!("Failed to import .pz: {err}")),
        }
    }

    pub(crate) fn finish_open_zcraft(
        &mut self,
        path: &Path,
        result: Result<Project, zc_project::ProjectError>,
    ) {
        match result {
            Ok(project) => {
                self.load_project_into_session(project, Some(path.to_path_buf()));
                let missing_plugins = self
                    .session
                    .plugins
                    .missing_required_plugins(&self.session.project.plugin_requirements);
                if !missing_plugins.is_empty() {
                    let missing_labels: Vec<&str> = missing_plugins
                        .iter()
                        .map(|id| {
                            self.session
                                .plugins
                                .get(id)
                                .map_or(id.as_str(), |p| p.name.as_str())
                        })
                        .collect();
                    self.workspace.panels.plugin_notice = Some(format!(
                        "Loaded project requires disabled plugins: {}",
                        missing_labels.join(", ")
                    ));
                }
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("project.zcraft");
                let mut msg = format!("Opened {name}");
                if let Some(damaged) = self.damaged_parts_notice() {
                    msg.push_str("; ");
                    msg.push_str(&damaged);
                }
                if let Some(missing) = self.missing_media_relink_notice() {
                    msg.push_str("; ");
                    msg.push_str(&missing);
                }
                self.show_toast(msg);
            }
            Err(err) => self.show_toast(format!("Failed to open .zcraft: {err}")),
        }
    }

    pub(crate) fn load_project_into_session(&mut self, project: Project, path: Option<PathBuf>) {
        self.detach_active_export();
        self.pending_media_imports.clear();
        #[cfg(target_arch = "wasm32")]
        self.web.clear_pending();
        #[cfg(not(target_arch = "wasm32"))]
        self.detach_background_saves();
        let mut plugins = self.session.plugins.clone();
        // Automatically re-enable safe built-in plugins recorded when this `.zcraft` was saved
        // so reopening a saved project renders identically without a false warning banner.
        for plugin_id in extract_saved_enabled_plugins(&project) {
            let _ = plugins.enable(&plugin_id);
        }
        self.session = Session::from_project(project, plugins);
        let (undo_entries, undo_bytes) = self.workspace.panels.app_settings.undo_limits();
        self.session.history.set_limits(undo_entries, undo_bytes);
        self.session.selection.clear_all();
        self.session.mark_saved();
        self.workspace.project_has_disk_backing = path.is_some();
        self.current_file = path;
        self.pending_unsaved_dialog = None;
        #[cfg(not(target_arch = "wasm32"))]
        self.restart_autosave_interval();
        self.invalidate_project_hash_caches();
        self.cached_missing_plugins_revision = None;
        self.cached_missing_plugins.clear();
        self.dismissed_missing_plugins.clear();
        self.newer_plugin_versions_banner = self
            .session
            .plugins
            .newer_enabled_plugin_versions(&self.session.project.plugin_versions);
        self.newer_plugin_versions_dismissed = false;
        self.reset_live_audio_output();
        self.audio_clock
            .set_frame(self.session.playback.current_frame);
        self.last_audio_epoch = self.session.playback.epoch_id;
        self.last_audio_frame = self.session.playback.current_frame;
        self.rebuild_audio_caches();
        #[cfg(target_arch = "wasm32")]
        self.register_web_project_videos();
        self.reset_ephemeral_ui_state();
        self.viewport.camera.reset();
        self.force_single_render = true;
        sync_export_settings_from_session(
            &self.session,
            &mut self.workspace.panels.export_settings,
        );
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate();
        }
    }

    pub(crate) fn handle_save_project(&mut self, include_assets: bool) -> bool {
        // Commit any active inspector/viewport drag transaction before saving so the saved
        // snapshot and `mark_saved()` revision agree cleanly.
        if self.session.history.is_in_transaction() {
            let _ = self.session.commit_transaction(true);
        }

        let target_path = if include_assets && let Some(existing) = self.current_file.clone() {
            existing
        } else {
            self.pause_playback_for_modal_dialog();
            let base = sanitize_filename(&self.session.document().project_name);
            let default_name = if include_assets {
                format!("{base}.zcraft")
            } else {
                format!("{base}-no-assets.zcraft")
            };
            #[cfg(target_arch = "wasm32")]
            let chosen = Some(PathBuf::from(default_name));
            #[cfg(not(target_arch = "wasm32"))]
            let chosen = rfd::FileDialog::new()
                .add_filter("ZoidCraft Project", &["zcraft"])
                .set_file_name(default_name)
                .save_file();
            self.last_tick = Instant::now();
            let Some(chosen) = chosen else {
                return false;
            };
            chosen
        };

        #[cfg(not(target_arch = "wasm32"))]
        {
            self.start_project_save_to_path(&target_path, include_assets)
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.save_project_to_path(&target_path, include_assets)
        }
    }

    fn prepare_project_save_snapshot(
        &mut self,
        target_path: &Path,
        include_assets: bool,
    ) -> Option<ProjectSaveSnapshot> {
        #[cfg(target_arch = "wasm32")]
        let _ = target_path;
        if self.session.history.is_in_transaction() {
            let _ = self.session.commit_transaction(true);
        }

        #[cfg(not(target_arch = "wasm32"))]
        if !include_assets
            && let Err(msg) =
                validate_save_without_assets_target(self.current_file.as_deref(), target_path)
        {
            self.show_toast(msg);
            return None;
        }

        let mut project_to_save = prepare_project_for_zcraft_save(&self.session);
        let missing_asset_names = if include_assets {
            project_to_save
                .assets
                .values()
                .filter(|rec| rec.missing)
                .map(|rec| rec.filename.clone())
                .collect()
        } else {
            Vec::new()
        };
        let mut omitted_embedded_count = 0usize;
        if !include_assets {
            for rec in project_to_save.assets.values_mut() {
                if rec.bytes.take().is_some() {
                    omitted_embedded_count += 1;
                    rec.external = true;
                    rec.missing = true;
                } else {
                    rec.external = true;
                }
            }
        }
        Some(ProjectSaveSnapshot {
            project: project_to_save,
            omitted_embedded_count,
            missing_asset_names,
        })
    }

    fn saved_project_message(
        target_path: &Path,
        include_assets: bool,
        omitted_embedded_count: usize,
        missing_asset_names: &[String],
        newer_edits_remain: bool,
    ) -> String {
        let name = target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project.zcraft");
        let mut msg = if include_assets {
            format!("Saved {name}")
        } else if omitted_embedded_count > 0 {
            format!(
                "Saved {name} without assets ({omitted_embedded_count} embedded asset(s) omitted; current project intact)"
            )
        } else {
            format!("Saved {name} (without assets)")
        };
        if newer_edits_remain {
            msg.push_str("; newer edits remain unsaved");
        }
        if include_assets && !missing_asset_names.is_empty() {
            let shown = missing_asset_names
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let extra = missing_asset_names.len().saturating_sub(3);
            if extra > 0 {
                msg.push_str(&format!("; missing media recorded: {shown}, +{extra} more"));
            } else {
                msg.push_str(&format!("; missing media recorded: {shown}"));
            }
        }
        msg
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn save_project_to_path(
        &mut self,
        target_path: &Path,
        include_assets: bool,
    ) -> bool {
        let Some(snapshot) = self.prepare_project_save_snapshot(target_path, include_assets) else {
            return false;
        };

        #[cfg(not(target_arch = "wasm32"))]
        let result = save_zcraft(&snapshot.project, target_path).map_err(|err| err.to_string());
        #[cfg(target_arch = "wasm32")]
        let result = web::download_project(
            &snapshot.project,
            target_path,
            zc_project::save_zcraft_to_bytes,
        );
        match result {
            Ok(()) => {
                if include_assets {
                    self.current_file = Some(target_path.to_path_buf());
                    self.workspace.project_has_disk_backing = true;
                    self.session.mark_saved();
                    #[cfg(target_arch = "wasm32")]
                    {
                        set_web_unsaved_dirty(false);
                        clear_web_autosave_snapshot();
                    }
                }
                let msg = Self::saved_project_message(
                    target_path,
                    include_assets,
                    snapshot.omitted_embedded_count,
                    &snapshot.missing_asset_names,
                    false,
                );
                self.show_toast(msg);
                true
            }
            Err(err) => {
                self.show_toast(format!("Failed to save project: {err}"));
                false
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_project_save_to_path(
        &mut self,
        target_path: &Path,
        include_assets: bool,
    ) -> bool {
        if let Some(pending) = &self.pending_project_save {
            if !pending.detached
                && !pending.stop_requested
                && include_assets
                && pending.include_assets
                && pending.revision == self.session.history.revision()
                && pending.target_path == target_path
            {
                return true;
            }
            self.show_toast("A project save is already in progress");
            return false;
        }
        let Some(snapshot) = self.prepare_project_save_snapshot(target_path, include_assets) else {
            return false;
        };

        let revision = self.session.history.revision();
        let target = target_path.to_path_buf();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let spawn_res = thread::Builder::new()
            .name("zc-project-save".to_owned())
            .spawn(move || {
                let result =
                    zc_project::save_zcraft_cancellable(&snapshot.project, &target, || {
                        worker_cancel.load(Ordering::Relaxed)
                    });
                let _ = tx.send(ProjectSaveCompletion {
                    result,
                    omitted_embedded_count: snapshot.omitted_embedded_count,
                    missing_asset_names: snapshot.missing_asset_names,
                });
            });
        match spawn_res {
            Ok(_) => {
                self.pending_project_save = Some(PendingProjectSave {
                    rx,
                    cancel,
                    target_path: target_path.to_path_buf(),
                    revision,
                    include_assets,
                    started_at: Instant::now(),
                    stop_requested: false,
                    detached: false,
                });
                true
            }
            Err(err) => {
                self.show_toast(format!("Failed to start project save: {err}"));
                false
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_pending_project_save(&mut self, ctx: &egui::Context) {
        let outcome = {
            let Some(pending) = self.pending_project_save.as_ref() else {
                return;
            };
            pending.rx.try_recv()
        };

        match outcome {
            Ok(completion) => {
                let pending = self
                    .pending_project_save
                    .take()
                    .expect("pending save was present while polling");
                let revision_unchanged =
                    !pending.detached && self.session.history.revision() == pending.revision;
                match completion.result {
                    Ok(()) => {
                        if pending.include_assets && !pending.detached {
                            self.current_file = Some(pending.target_path.clone());
                            self.workspace.project_has_disk_backing = true;
                            self.session.history.mark_revision_saved(pending.revision);
                        }
                        let msg = Self::saved_project_message(
                            &pending.target_path,
                            pending.include_assets,
                            completion.omitted_embedded_count,
                            &completion.missing_asset_names,
                            pending.include_assets && !pending.detached && !revision_unchanged,
                        );
                        self.show_toast(msg);
                        if let Some(action) = self.pending_post_save_action.take() {
                            if (pending.include_assets && revision_unchanged)
                                || !self.needs_confirmation_before_replace_or_close()
                            {
                                self.perform_pending_unsaved_action(action, ctx);
                            } else {
                                self.pending_unsaved_dialog = Some(action);
                            }
                        }
                    }
                    Err(zc_project::ProjectError::Cancelled) => {
                        self.show_toast("Save stopped before replacing the project file");
                        if let Some(action) = self.pending_post_save_action.take() {
                            self.pending_unsaved_dialog = Some(action);
                        }
                    }
                    Err(err) => {
                        self.show_toast(format!("Failed to save project: {err}"));
                        if let Some(action) = self.pending_post_save_action.take() {
                            self.pending_unsaved_dialog = Some(action);
                        }
                    }
                }
            }
            Err(TryRecvError::Disconnected) => {
                self.pending_project_save = None;
                if let Some(action) = self.pending_post_save_action.take() {
                    self.pending_unsaved_dialog = Some(action);
                }
                self.show_toast("Failed to save project: background save worker stopped");
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
    }

    /// Lets a save of the project that is being replaced finish, without its result touching the
    /// next project: that one would otherwise take over the file name and overwrite the file.
    #[cfg(not(target_arch = "wasm32"))]
    fn detach_background_saves(&mut self) {
        self.pending_autosave = None;
        if let Some(pending) = self.pending_project_save.as_mut() {
            pending.detached = true;
        }
    }

    /// Revisions of the replaced project mean nothing for the one that is open now.
    #[cfg(not(target_arch = "wasm32"))]
    fn restart_autosave_interval(&mut self) {
        self.last_autosave_revision = self.session.revision();
        self.last_autosave_at = Instant::now();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn show_project_save_progress(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_project_save.as_mut() else {
            return;
        };
        if pending.started_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        egui::Window::new("Still working")
            .id(Id::unique("zc_project_save_still_working"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("Saving the project is taking longer than expected.");
                ui.horizontal(|ui| {
                    if ui.button("Keep waiting").clicked() {
                        pending.started_at = Instant::now();
                    }
                    if ui.button("Stop").clicked() {
                        pending.stop_requested = true;
                        pending.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
    }

    pub(crate) fn handle_export_pz(&mut self) -> bool {
        // Commit any active inspector/viewport drag transaction before exporting so the
        // exported archive includes the latest edits cleanly.
        if self.session.history.is_in_transaction() {
            let _ = self.session.commit_transaction(true);
        }

        self.pause_playback_for_modal_dialog();
        let base = sanitize_filename(&self.session.document().project_name);
        let default_name = format!("{base}.pz");
        #[cfg(target_arch = "wasm32")]
        let chosen = Some(PathBuf::from(default_name));
        #[cfg(not(target_arch = "wasm32"))]
        let chosen = rfd::FileDialog::new()
            .add_filter("Project Archive (.pz)", &["pz"])
            .set_file_name(default_name)
            .save_file();
        self.last_tick = Instant::now();
        let Some(target_path) = chosen else {
            return false;
        };

        let project_to_export = prepare_project_for_pz_export(&self.session);
        #[cfg(not(target_arch = "wasm32"))]
        let result = export_pz(&project_to_export, &target_path).map_err(|err| err.to_string());
        #[cfg(target_arch = "wasm32")]
        let result = web::download_project(
            &project_to_export,
            &target_path,
            zc_project::export_pz_to_bytes,
        );
        match result {
            Ok(()) => {
                let name = target_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("project.pz");
                self.show_toast(format!("Exported .pz project: {name}"));
                true
            }
            Err(err) => {
                self.show_toast(format!("Failed to export .pz project: {err}"));
                false
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_recovery_snapshots(&mut self) {
        self.workspace.panels.recovery_snapshots =
            list_recovery_snapshots_in_dir(&self.recovery_dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_pending_autosave(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.pending_autosave.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(rev)) => {
                self.pending_autosave = None;
                self.last_autosave_revision = rev;
                self.refresh_recovery_snapshots();
            }
            Ok(Err(err)) => {
                self.pending_autosave = None;
                tracing::warn!("autosave recovery snapshot failed: {err}");
            }
            Err(TryRecvError::Disconnected) => {
                self.pending_autosave = None;
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn maybe_periodic_autosave(&mut self, ctx: &egui::Context) {
        self.poll_pending_autosave(ctx);
        if self.pending_autosave.is_some() {
            return;
        }
        let rev = self.session.revision();
        let needs_snapshot = self.session.is_dirty() && rev != self.last_autosave_revision;
        if !needs_snapshot {
            return;
        }
        let Some(interval) = self
            .workspace
            .panels
            .app_settings
            .automatic_backup_interval()
        else {
            return;
        };
        // A drag in progress only puts the backup off until it ends.
        if self.last_autosave_at.elapsed() >= interval && !self.session.history.is_in_transaction()
        {
            self.last_autosave_at = Instant::now();
            let recovery_project = prepare_project_for_autosave(&self.session);
            let recovery_dir = self.recovery_dir.clone();
            let (tx, rx) = mpsc::channel();
            let spawn_res =
                thread::Builder::new()
                    .name("zc-autosave".to_owned())
                    .spawn(move || {
                        let res = save_recovery_snapshot_to_dir(
                            &recovery_project,
                            &recovery_dir,
                            MAX_RECOVERY_SNAPSHOTS,
                        )
                        .map(|_| rev);
                        let _ = tx.send(res);
                    });
            match spawn_res {
                Ok(_) => {
                    self.pending_autosave = Some(rx);
                    ctx.request_repaint_after(Duration::from_millis(200));
                }
                Err(err) => {
                    tracing::warn!("failed to spawn zc-autosave thread: {err}");
                }
            }
        } else {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_save_recovery_snapshot_now(&mut self) {
        if self.session.history.is_in_transaction() {
            let _ = self.session.commit_transaction(true);
        }
        if self.pending_autosave.is_some() {
            self.show_toast("A recovery snapshot is already in progress");
            return;
        }
        let project_to_save = prepare_project_for_zcraft_save(&self.session);
        let revision = self.session.revision();
        let recovery_dir = self.recovery_dir.clone();
        let (tx, rx) = mpsc::channel();
        match thread::Builder::new()
            .name("zc-manual-restore-point".to_owned())
            .spawn(move || {
                let res = save_manual_recovery_snapshot_to_dir(&project_to_save, &recovery_dir)
                    .map(|_| revision);
                let _ = tx.send(res);
            }) {
            Ok(_) => {
                self.pending_autosave = Some(rx);
                self.show_toast("Saving recovery snapshot...");
            }
            Err(err) => {
                self.show_toast(format!("Failed to start recovery snapshot: {err}"));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_restore_recovery_snapshot(&mut self, path: &Path) {
        if self.needs_restore_point_before_replace() {
            // Validate the selected point before spending time and storage backing up the
            // current project. A broken restore point must leave the current project untouched.
            if let Err(err) = load_zcraft(path) {
                self.show_toast(format!("Failed to restore recovery snapshot: {err}"));
                return;
            }
            if self.start_restore_point_backup_then(RestorePointContinuation::RestoreSnapshot(
                path.to_path_buf(),
            )) {
                return;
            }
        }
        self.perform_restore_recovery_snapshot(path);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn perform_restore_recovery_snapshot(&mut self, path: &Path) {
        match load_zcraft(path) {
            Ok(project) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("recovery snapshot")
                    .to_owned();
                let before_restore = self.session.snapshot();
                self.load_project_into_session(project, None);
                // Mark the restored snapshot dirty (`*`) so unsaved-changes protection triggers
                // until the user explicitly saves, while allowing Cmd+Z to undo the restore.
                self.session
                    .history
                    .push("Restore Recovery Snapshot", before_restore);
                self.startup_recovery_banner = None;
                self.last_autosave_at = Instant::now();
                self.last_autosave_revision = self.session.revision();
                self.show_toast(format!("Restored recovery snapshot: {name}"));
            }
            Err(err) => {
                self.show_toast(format!("Failed to restore recovery snapshot: {err}"));
            }
        }
    }

    pub(crate) fn handle_disable_plugins(&mut self, plugin_ids: Vec<String>) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.start_restore_point_backup_then(RestorePointContinuation::DisablePlugins(
            plugin_ids.clone(),
        )) {
            return;
        }
        self.perform_disable_plugins(&plugin_ids);
    }

    pub(crate) fn handle_disable_all_optional_plugins(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.start_restore_point_backup_then(RestorePointContinuation::DisableAllOptionalPlugins)
        {
            return;
        }
        self.perform_disable_all_optional_plugins();
    }

    fn perform_disable_plugins(&mut self, plugin_ids: &[String]) {
        let mut blocked = 0usize;
        for plugin_id in plugin_ids {
            if self.session.plugins.is_enabled(plugin_id)
                && self
                    .session
                    .execute(Command::DisablePlugin {
                        plugin_id: plugin_id.clone(),
                    })
                    .is_err()
            {
                blocked += 1;
            }
        }
        if blocked > 0 {
            self.workspace.panels.plugin_notice = Some(format!(
                "{blocked} plugin(s) remained enabled because they are in use by the active project."
            ));
        } else {
            self.workspace.panels.plugin_notice = None;
        }
        self.invalidate_project_hash_caches();
        self.cached_missing_plugins_revision = None;
        self.force_single_render = true;
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate();
        }
    }

    fn perform_disable_all_optional_plugins(&mut self) {
        match self.session.execute(Command::DisableAllOptionalPlugins) {
            Ok(val) => {
                let blocked_count = val
                    .get("blocked")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                if blocked_count > 0 {
                    self.workspace.panels.plugin_notice = Some(format!(
                        "{blocked_count} plugin(s) remained enabled because they are in use by the active project."
                    ));
                } else {
                    self.workspace.panels.plugin_notice = Some("Switched to Core Mode.".to_owned());
                }
            }
            Err(err) => {
                self.workspace.panels.plugin_notice = Some(err.to_string());
            }
        }
        self.invalidate_project_hash_caches();
        self.cached_missing_plugins_revision = None;
        self.force_single_render = true;
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate();
        }
    }

    pub(crate) fn visible_missing_required_plugins(&mut self) -> Vec<String> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.shader_packs.pending_startup_scan.is_some() {
            return Vec::new();
        }
        let rev = self.session.revision();
        if self.cached_missing_plugins_revision != Some(rev) {
            self.cached_missing_plugins = collect_disabled_required_plugins(&self.session);
            self.cached_missing_plugins_revision = Some(rev);
        }
        self.cached_missing_plugins
            .iter()
            .filter(|id| !self.dismissed_missing_plugins.contains(*id))
            .cloned()
            .collect()
    }

    pub(crate) fn visible_newer_plugin_versions(&self) -> &[zc_plugin::NewerPluginVersion] {
        if self.newer_plugin_versions_dismissed {
            &[]
        } else {
            &self.newer_plugin_versions_banner
        }
    }

    #[cfg(test)]
    pub(crate) fn dismiss_newer_plugin_versions_banner(&mut self) {
        self.newer_plugin_versions_dismissed = true;
    }

    pub(crate) fn enable_required_plugins(&mut self, plugin_ids: &[String]) {
        let mut enabled_names = Vec::new();
        for plugin_id in plugin_ids {
            if self
                .session
                .execute(Command::EnablePlugin {
                    plugin_id: plugin_id.clone(),
                })
                .is_ok()
            {
                let label = self
                    .session
                    .plugins
                    .get(plugin_id)
                    .map_or_else(|| plugin_id.clone(), |p| p.name.clone());
                enabled_names.push(label);
                self.dismissed_missing_plugins.remove(plugin_id);
            }
        }
        self.invalidate_project_hash_caches();
        self.cached_missing_plugins_revision = None;
        self.workspace.panels.plugin_notice = None;
        self.force_single_render = true;
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate();
        }
        if !enabled_names.is_empty() {
            self.show_toast(format!(
                "Enabled required {}: {}",
                if enabled_names.len() == 1 {
                    "plugin"
                } else {
                    "plugins"
                },
                enabled_names.join(", ")
            ));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_delete_recovery_snapshot(&mut self, path: &Path) {
        match fs::remove_file(path) {
            Ok(()) => {
                if self
                    .startup_recovery_banner
                    .as_ref()
                    .is_some_and(|b| b.path == path)
                {
                    self.startup_recovery_banner = None;
                }
                self.refresh_recovery_snapshots();
                self.show_toast("Deleted recovery snapshot");
            }
            Err(err) => {
                self.show_toast(format!("Failed to delete recovery snapshot: {err}"));
            }
        }
    }

    pub(crate) fn perform_pending_unsaved_action(
        &mut self,
        pending: PendingUnsavedAction,
        ctx: &egui::Context,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.backup_before_unsaved_action(pending.clone()) {
            return;
        }
        self.perform_pending_unsaved_action_after_backup(pending, ctx);
    }

    fn perform_pending_unsaved_action_after_backup(
        &mut self,
        pending: PendingUnsavedAction,
        ctx: &egui::Context,
    ) {
        match pending {
            PendingUnsavedAction::NewProject => self.perform_new_project(),
            PendingUnsavedAction::OpenProject => self.perform_open_project(),
            PendingUnsavedAction::OpenPluginTemplate(plugin_id, template_id) => {
                self.perform_open_plugin_template(&plugin_id, &template_id);
            }
            #[cfg(not(target_arch = "wasm32"))]
            PendingUnsavedAction::OpenDroppedProject(path) => {
                self.open_project_from_path(&path);
            }
            #[cfg(target_arch = "wasm32")]
            PendingUnsavedAction::OpenDroppedWebProject(file) => self.open_web_project(file),
            PendingUnsavedAction::CloseWindow => {
                self.detach_active_export();
                self.allow_close_now = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn show_unsaved_changes_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_unsaved_dialog.clone() else {
            return;
        };

        let has_unsaved = self.has_unsaved_changes();
        let has_export = self.active_export.is_some();

        let action_label = match &pending {
            PendingUnsavedAction::NewProject => "creating a new project",
            PendingUnsavedAction::OpenProject => "opening another project",
            PendingUnsavedAction::OpenPluginTemplate(_, _) => "opening a project template",
            #[cfg(not(target_arch = "wasm32"))]
            PendingUnsavedAction::OpenDroppedProject(_) => "opening another project",
            #[cfg(target_arch = "wasm32")]
            PendingUnsavedAction::OpenDroppedWebProject(_) => "opening another project",
            PendingUnsavedAction::CloseWindow => "closing ZoidCraft",
        };

        let (modal_title, prompt_text) = match (has_export, has_unsaved) {
            (true, true) => (
                "Export In Progress & Unsaved Changes",
                format!(
                    "An export is currently running and '{}' has unsaved changes. Cancel export and save before {action_label}?",
                    self.session.document().project_name
                ),
            ),
            (true, false) => (
                "Export In Progress",
                format!("An export is currently running. Cancel the export before {action_label}?"),
            ),
            (false, _) => (
                "Unsaved Changes",
                format!(
                    "Save changes to '{}' before {action_label}?",
                    self.session.document().project_name
                ),
            ),
        };

        let mut choice: Option<u8> = None;
        Area::new(Id::unique("zc_unsaved_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.input(|i| i.viewport_rect());
                let _ = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(150),
                );
            });

        egui::Window::new(modal_title)
            .id(Id::unique("zc_unsaved_changes_modal"))
            .order(Order::Tooltip)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0, self.theme.accent()))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(prompt_text)
                        .font(self.theme.font(FONT_SMALL))
                        .color(TEXT_BRIGHT),
                );
                ui.add_space(12.0);
                let primary_fill = Color32::from_rgb(0x2d, 0x67, 0xc4);
                let primary_stroke = Stroke::new(1.0, Color32::from_rgb(0x52, 0x8b, 0xe4));
                let destructive_fill = Color32::from_rgb(0x6e, 0x25, 0x25);
                let destructive_stroke = Stroke::new(1.0, WARNING_BAR);
                let destructive_text = Color32::from_rgb(0xf6, 0xd8, 0xd8);
                let neutral_stroke = Stroke::new(1.0, BORDER_PANEL);
                let btn_min_size = Vec2::new(78.0, 26.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if has_unsaved {
                        let save_lbl = if has_export {
                            "Cancel Export & Save"
                        } else {
                            "Save"
                        };
                        let discard_lbl = if has_export {
                            "Cancel Export & Don't Save"
                        } else {
                            "Don't Save"
                        };
                        let save_btn = egui::Button::new(
                            egui::RichText::new(save_lbl)
                                .font(self.theme.font(FONT_SMALL))
                                .color(TEXT_BRIGHT),
                        )
                        .fill(primary_fill)
                        .stroke(primary_stroke)
                        .corner_radius(CornerRadius::same(2))
                        .min_size(btn_min_size);
                        if ui.add(save_btn).clicked() {
                            choice = Some(1);
                        }

                        let discard_btn = egui::Button::new(
                            egui::RichText::new(discard_lbl)
                                .font(self.theme.font(FONT_SMALL))
                                .color(destructive_text),
                        )
                        .fill(destructive_fill)
                        .stroke(destructive_stroke)
                        .corner_radius(CornerRadius::same(2))
                        .min_size(btn_min_size);
                        if ui.add(discard_btn).clicked() {
                            choice = Some(2);
                        }
                    } else {
                        let proceed_lbl = if matches!(pending, PendingUnsavedAction::CloseWindow) {
                            "Cancel Export & Close"
                        } else {
                            "Cancel Export & Proceed"
                        };
                        let proceed_btn = egui::Button::new(
                            egui::RichText::new(proceed_lbl)
                                .font(self.theme.font(FONT_SMALL))
                                .color(destructive_text),
                        )
                        .fill(destructive_fill)
                        .stroke(destructive_stroke)
                        .corner_radius(CornerRadius::same(2))
                        .min_size(btn_min_size);
                        if ui.add(proceed_btn).clicked() {
                            choice = Some(2);
                        }
                    }
                    let cancel_lbl = if has_export { "Keep Running" } else { "Cancel" };
                    let cancel_btn = egui::Button::new(
                        egui::RichText::new(cancel_lbl)
                            .font(self.theme.font(FONT_SMALL))
                            .color(TEXT_PRIMARY),
                    )
                    .fill(BG_BUTTON)
                    .stroke(neutral_stroke)
                    .corner_radius(CornerRadius::same(2))
                    .min_size(btn_min_size);
                    if ui.add(cancel_btn).clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                        choice = Some(0);
                    }
                });
            });

        match choice {
            Some(0) => {
                self.pending_unsaved_dialog = None;
            }
            Some(1) => {
                if self.session.history.is_in_transaction() {
                    let _ = self.session.commit_transaction(true);
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.pending_unsaved_dialog = None;
                    self.pending_post_save_action = Some(pending.clone());
                    if !self.handle_save_project(true) {
                        self.pending_post_save_action = None;
                        self.pending_unsaved_dialog = Some(pending);
                    }
                }
                #[cfg(target_arch = "wasm32")]
                {
                    if self.handle_save_project(true) {
                        self.pending_unsaved_dialog = None;
                        self.perform_pending_unsaved_action(pending, ctx);
                    }
                }
            }
            Some(2) => {
                if self.session.history.is_in_transaction() {
                    let _ = self.session.cancel_transaction();
                }
                self.pending_unsaved_dialog = None;
                self.perform_pending_unsaved_action(pending, ctx);
            }
            _ => {}
        }
    }

    pub(crate) fn show_status_overlays(&mut self, ctx: &egui::Context) {
        // OS file drag-and-drop hover indicator.
        let hovered_count = ctx.input(|i| i.raw.hovered_files.len());
        if hovered_count > 0 {
            Area::new(Id::unique("zc_drop_overlay"))
                .order(Order::Foreground)
                .interactable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    Frame::NONE
                        .fill(BG_TITLE)
                        .stroke(Stroke::new(2.0, self.theme.accent()))
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            let label = if hovered_count == 1 {
                                "Drop .zcraft, .pz, or media file to open or import".to_owned()
                            } else {
                                format!(
                                    "Drop {hovered_count} files (.zcraft, .pz, or media) to open or import"
                                )
                            };
                            ui.label(
                                egui::RichText::new(label)
                                    .font(self.theme.font(FONT_SMALL))
                                    .color(TEXT_BRIGHT),
                            );
                        });
                });
        }

        // Non-blocking missing-plugin warning banner anchored at top-center of the viewport
        // (strictly clamped within `viewport_rect.shrink(8.0)`) with 1-click plugin enablement
        // or pack import when an imported pack is not installed on this machine.
        if self.pending_eyedropper.is_none() {
            let missing_plugins = self.visible_missing_required_plugins();
            if !missing_plugins.is_empty() {
                let enableable: Vec<String> = missing_plugins
                    .iter()
                    .filter(|id| self.session.plugins.get(id).is_some())
                    .cloned()
                    .collect();
                let not_installed_count = missing_plugins.len().saturating_sub(enableable.len());
                let plugin_names: Vec<String> = missing_plugins
                    .iter()
                    .map(|id| {
                        self.session
                            .plugins
                            .get(id)
                            .map_or_else(|| format!("{id} (not installed)"), |p| p.name.clone())
                    })
                    .collect();
                let full_list = plugin_names.join(", ");
                let mut enable_clicked = false;
                let mut import_pack_clicked = false;
                let mut dismiss_clicked = false;

                let (banner_w, clamp_bounds) = self
                    .last_viewport_rect
                    .and_then(|vp| {
                        compute_viewport_banner_bounds_with_top_inset(
                            vp,
                            560.0,
                            VIEWPORT_HUD_TOP_CLEARANCE_PX,
                        )
                    })
                    .map_or((480.0, None), |(w, b)| (w, Some(b)));
                let inner_w = (banner_w - 18.0).max(120.0);

                let mut area =
                    Area::new(Id::unique("zc_missing_plugins_banner")).order(Order::Middle);
                if let Some(bounds) = clamp_bounds {
                    let left = (bounds.center().x - banner_w * 0.5)
                        .clamp(
                            bounds.left(),
                            (bounds.right() - banner_w).max(bounds.left()),
                        )
                        .round();
                    area = area
                        .constrain_to(bounds)
                        .fixed_pos(Pos2::new(left, bounds.top().round()));
                } else {
                    area = area.anchor(Align2::CENTER_TOP, Vec2::new(0.0, 10.0));
                }

                let warn_border = Color32::from_rgb(0xd4, 0x9b, 0x38);
                let enable_fill = Color32::from_rgb(0x2d, 0x67, 0xc4);
                let enable_stroke = Stroke::new(1.0, Color32::from_rgb(0x52, 0x8b, 0xe4));
                let narrow = banner_w < 380.0;
                let text_font = self
                    .theme
                    .font(if narrow { FONT_COMPACT } else { FONT_SMALL });
                let action_label = if !enableable.is_empty() {
                    if narrow {
                        "Enable Plugins"
                    } else {
                        "Enable Required Plugins"
                    }
                } else if narrow {
                    "Import Pack..."
                } else {
                    "Import Effect Pack..."
                };

                area.show(ctx, |ui| {
                    Frame::NONE
                        .fill(BG_TITLE)
                        .stroke(Stroke::new(1.0, warn_border))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(inner_w);
                            ui.set_max_width(inner_w);
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, 24.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let dismiss_btn = egui::Button::new(
                                        egui::RichText::new("×")
                                            .font(self.theme.font(FONT_SMALL))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .fill(BG_BUTTON)
                                    .stroke(Stroke::new(1.0, BORDER_PANEL))
                                    .corner_radius(CornerRadius::same(2))
                                    .min_size(Vec2::new(22.0, 22.0));
                                    if ui
                                        .add(dismiss_btn)
                                        .on_hover_text("Dismiss for this session")
                                        .clicked()
                                    {
                                        dismiss_clicked = true;
                                    }

                                    let action_btn = egui::Button::new(
                                        egui::RichText::new(action_label)
                                            .font(text_font.clone())
                                            .color(TEXT_BRIGHT),
                                    )
                                    .fill(enable_fill)
                                    .stroke(enable_stroke)
                                    .corner_radius(CornerRadius::same(2))
                                    .min_size(Vec2::new(0.0, 22.0));
                                    if ui.add(action_btn).clicked() {
                                        if !enableable.is_empty() {
                                            enable_clicked = true;
                                        } else {
                                            import_pack_clicked = true;
                                        }
                                    }

                                    let avail_lbl_w = ui.available_width().max(40.0);
                                    let msg = format_missing_plugins_banner_summary(
                                        &plugin_names,
                                        narrow,
                                    );
                                    let tooltip = if not_installed_count > 0 {
                                        format!(
                                            "This project references {} missing or disabled {}:\n{}\n\nEmbedded custom shaders still render without modifying the project.",
                                            plugin_names.len(),
                                            if plugin_names.len() == 1 {
                                                "plugin"
                                            } else {
                                                "plugins"
                                            },
                                            full_list
                                        )
                                    } else {
                                        format!(
                                            "This project uses features from {} disabled {}:\n{}",
                                            plugin_names.len(),
                                            if plugin_names.len() == 1 {
                                                "plugin"
                                            } else {
                                                "plugins"
                                            },
                                            full_list
                                        )
                                    };
                                    ui.add_sized(
                                        [avail_lbl_w, 20.0],
                                        egui::Label::new(
                                            egui::RichText::new(msg)
                                                .font(text_font)
                                                .color(Color32::from_rgb(0xf2, 0xd1, 0x8b)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(tooltip);
                                },
                            );
                        });
                });

                if enable_clicked {
                    self.enable_required_plugins(&enableable);
                } else if import_pack_clicked {
                    self.handle_import_effect_pack_zip();
                } else if dismiss_clicked {
                    for id in missing_plugins {
                        self.dismissed_missing_plugins.insert(id);
                    }
                }
            }

            let newer_plugins = self.visible_newer_plugin_versions().to_vec();
            if !newer_plugins.is_empty() {
                let top_inset = VIEWPORT_HUD_TOP_CLEARANCE_PX
                    + if self.visible_missing_required_plugins().is_empty() {
                        0.0
                    } else {
                        38.0
                    };
                let (banner_w, clamp_bounds) = self
                    .last_viewport_rect
                    .and_then(|vp| {
                        compute_viewport_banner_bounds_with_top_inset(vp, 560.0, top_inset)
                    })
                    .map_or((480.0, None), |(w, b)| (w, Some(b)));
                let inner_w = (banner_w - 18.0).max(120.0);
                let narrow = banner_w < 380.0;
                let text_font = self
                    .theme
                    .font(if narrow { FONT_COMPACT } else { FONT_SMALL });
                let warn_border = Color32::from_rgb(0xd4, 0x9b, 0x38);
                let mut dismiss_clicked = false;

                let mut area =
                    Area::new(Id::unique("zc_newer_plugin_versions_banner")).order(Order::Middle);
                if let Some(bounds) = clamp_bounds {
                    let left = (bounds.center().x - banner_w * 0.5)
                        .clamp(
                            bounds.left(),
                            (bounds.right() - banner_w).max(bounds.left()),
                        )
                        .round();
                    area = area
                        .constrain_to(bounds)
                        .fixed_pos(Pos2::new(left, bounds.top().round()));
                } else {
                    area = area.anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_inset));
                }

                let summary = format_newer_plugins_banner_summary(&newer_plugins, narrow);
                let detail_lines: Vec<String> = newer_plugins
                    .iter()
                    .map(|entry| {
                        format!(
                            "• {}: saved {} (installed {})",
                            entry.name, entry.saved_version, entry.installed_version
                        )
                    })
                    .collect();
                let tooltip = format!(
                    "This project was saved with a newer version of {}:\n{}\n\nSome newer settings may not appear here, and unknown saved data is kept intact.",
                    if newer_plugins.len() == 1 {
                        "this plugin"
                    } else {
                        "these plugins"
                    },
                    detail_lines.join("\n")
                );

                area.show(ctx, |ui| {
                    Frame::NONE
                        .fill(BG_TITLE)
                        .stroke(Stroke::new(1.0, warn_border))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(inner_w);
                            ui.set_max_width(inner_w);
                            ui.allocate_ui_with_layout(
                                Vec2::new(inner_w, 24.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let dismiss_btn = egui::Button::new(
                                        egui::RichText::new("×")
                                            .font(self.theme.font(FONT_SMALL))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .fill(BG_BUTTON)
                                    .stroke(Stroke::new(1.0, BORDER_PANEL))
                                    .corner_radius(CornerRadius::same(2))
                                    .min_size(Vec2::new(22.0, 22.0));
                                    if ui
                                        .add(dismiss_btn)
                                        .on_hover_text("Dismiss for this project")
                                        .clicked()
                                    {
                                        dismiss_clicked = true;
                                    }

                                    let avail_lbl_w = ui.available_width().max(40.0);
                                    ui.add_sized(
                                        [avail_lbl_w, 20.0],
                                        egui::Label::new(
                                            egui::RichText::new(summary)
                                                .font(text_font)
                                                .color(Color32::from_rgb(0xf2, 0xd1, 0x8b)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(tooltip);
                                },
                            );
                        });
                });

                if dismiss_clicked {
                    self.newer_plugin_versions_dismissed = true;
                }
            }
        }

        // Non-blocking startup crash-recovery banner positioned cleanly at the bottom-center
        // of the viewport and strictly clamped inside `viewport_rect.shrink(8.0)` so even at
        // 800×540 it never spills left onto the Media sidebar.
        let mut recovery_banner_extra_bottom_inset = 0.0_f32;
        if self.pending_eyedropper.is_none()
            && let Some(snap) = self.startup_recovery_banner.clone()
        {
            let mut restore_clicked = false;
            let mut dismiss_clicked = false;
            let formatted_ts = format_recovery_timestamp(snap.timestamp_secs);
            let (banner_w, clamp_bounds) = self
                .last_viewport_rect
                .and_then(|vp| compute_viewport_banner_bounds(vp, 460.0))
                .map_or((420.0, None), |(w, b)| (w, Some(b)));
            let inner_w = (banner_w - 18.0).max(120.0);
            let narrow = banner_w < 360.0;
            let text_font = self
                .theme
                .font(if narrow { FONT_COMPACT } else { FONT_SMALL });

            let mut area = Area::new(Id::unique("zc_recovery_banner")).order(Order::Middle);
            if let Some(bounds) = clamp_bounds {
                let left = (bounds.center().x - banner_w * 0.5)
                    .clamp(
                        bounds.left(),
                        (bounds.right() - banner_w).max(bounds.left()),
                    )
                    .round();
                area = area
                    .constrain_to(bounds)
                    .pivot(Align2::LEFT_BOTTOM)
                    .fixed_pos(Pos2::new(left, bounds.bottom().round()));
            } else {
                area = area.anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -14.0));
            }
            let banner_resp = area.show(ctx, |ui| {
                Frame::NONE
                    .fill(BG_TITLE)
                    .stroke(Stroke::new(1.0, self.theme.accent()))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, 24.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let dismiss_btn = egui::Button::new(
                                    egui::RichText::new("Dismiss")
                                        .font(text_font.clone())
                                        .color(TEXT_PRIMARY),
                                )
                                .fill(BG_BUTTON)
                                .stroke(Stroke::new(1.0, BORDER_PANEL))
                                .corner_radius(CornerRadius::same(2))
                                .min_size(Vec2::new(0.0, 22.0));
                                if ui.add(dismiss_btn).clicked() {
                                    dismiss_clicked = true;
                                }

                                let restore_btn = egui::Button::new(
                                    egui::RichText::new("Restore")
                                        .font(text_font.clone())
                                        .color(TEXT_BRIGHT),
                                )
                                .fill(Color32::from_rgb(0x2d, 0x67, 0xc4))
                                .stroke(Stroke::new(1.0, Color32::from_rgb(0x52, 0x8b, 0xe4)))
                                .corner_radius(CornerRadius::same(2))
                                .min_size(Vec2::new(0.0, 22.0));
                                if ui.add(restore_btn).clicked() {
                                    restore_clicked = true;
                                }

                                let label_w = ui.available_width().max(40.0);
                                let banner_label = format!("Recovery: {formatted_ts}");
                                ui.add_sized(
                                    [label_w, 20.0],
                                    egui::Label::new(
                                        egui::RichText::new(banner_label)
                                            .font(text_font)
                                            .color(TEXT_BRIGHT),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(format!("Autosave snapshot: {}", snap.filename));
                            },
                        );
                    });
            });
            recovery_banner_extra_bottom_inset =
                (banner_resp.response.rect.height() + 10.0).max(46.0);
            if restore_clicked {
                #[cfg(not(target_arch = "wasm32"))]
                self.handle_restore_recovery_snapshot(&snap.path);
                #[cfg(target_arch = "wasm32")]
                self.handle_restore_web_autosave();
            } else if dismiss_clicked {
                self.startup_recovery_banner = None;
            }
        }

        // Eyedropper active banner.
        if self.pending_eyedropper.is_some() {
            Area::new(Id::unique("zc_eyedropper_banner"))
                .order(Order::Foreground)
                .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 10.0))
                .show(ctx, |ui| {
                    Frame::NONE
                        .fill(BG_TITLE)
                        .stroke(Stroke::new(1.0, self.theme.accent()))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(
                                    "Eyedropper active: click inside viewport to pick color (Esc to cancel)",
                                )
                                .font(self.theme.font(FONT_SMALL))
                                .color(TEXT_BRIGHT),
                            );
                        });
                });
        }

        // Transient status/error toast clamped strictly inside viewport_rect (left of the VU meter
        // and offset strictly above the autosave Recovery banner whenever visible).
        if let Some((msg, created)) = &self.status_toast {
            if created.elapsed() < TOAST_LIFETIME {
                let text = msg.clone();
                let is_error = text.starts_with("Shader error:")
                    || text.starts_with("Viewport render error:")
                    || text.starts_with("Failed");
                let screen_rect = ctx.input(|i| i.viewport_rect());
                let placement = compute_status_toast_bounds_with_bottom_inset(
                    self.last_viewport_rect,
                    screen_rect,
                    recovery_banner_extra_bottom_inset,
                );
                let inner_max_w = (placement.max_width - 20.0).max(40.0);
                Area::new(Id::unique("zc_status_toast"))
                    .order(Order::Foreground)
                    .interactable(false)
                    .pivot(Align2::RIGHT_BOTTOM)
                    .fixed_pos(placement.anchor_pos)
                    .constrain_to(placement.bounds)
                    .show(ctx, |ui| {
                        Frame::NONE
                            .fill(BG_PANEL)
                            .stroke(Stroke::new(
                                1.0,
                                if is_error { WARNING_BAR } else { BORDER_PANEL },
                            ))
                            .corner_radius(CornerRadius::ZERO)
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_max_width(inner_max_w);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(text)
                                            .font(self.theme.font(FONT_SMALL))
                                            .color(TEXT_PRIMARY),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                self.status_toast = None;
            }
        }
    }
}

#[cfg(test)]
mod web_persistence_tests {
    use super::*;

    #[test]
    fn base64_roundtrip_handles_all_padding_lengths() {
        for sample in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            b"ZoidCraft web persistence 0123456789+/=",
            &[0x00, 0x01, 0x02, 0xfe, 0xff, 0x80, 0x7f],
        ] {
            let enc = encode_base64(sample);
            let dec = decode_base64(&enc).expect("decode valid base64");
            assert_eq!(dec, sample);
        }
        assert!(decode_base64("abc").is_err(), "bad length must fail");
        assert!(decode_base64("!!!!").is_err(), "invalid char must fail");
    }

    #[test]
    fn web_autosave_chunks_roundtrip_and_reject_corruption() {
        let mut project = Project::new_cm3_default();
        project.name = "WebRecoveryDemo".to_owned();
        let aid = project.insert_binary_asset(
            AssetKind::Image,
            "badge.png",
            vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4],
        );

        let (meta_json, mut chunks, raw_len) = encode_web_autosave_chunks(
            &project,
            1_730_000_000,
            WEB_AUTOSAVE_MAX_ENCODED_BYTES,
            1024,
        )
        .expect("encode web autosave chunks");
        assert!(raw_len > 0);
        assert!(!chunks.is_empty());

        let (restored, ts, decoded_len) =
            decode_web_autosave_chunks(&meta_json, &chunks).expect("decode web autosave chunks");
        assert_eq!(ts, 1_730_000_000);
        assert_eq!(decoded_len, raw_len);
        assert_eq!(restored.name, "WebRecoveryDemo");
        assert_eq!(
            restored.assets.get(&aid).and_then(|a| a.bytes.as_deref()),
            Some([0x89, b'P', b'N', b'G', 1, 2, 3, 4].as_slice())
        );

        // Corrupt a byte in the first chunk and ensure SHA-256 verification fails.
        if let Some(first) = chunks.first_mut() {
            let flipped = if first.starts_with('A') { 'B' } else { 'A' };
            first.replace_range(0..1, &flipped.to_string());
        }
        assert!(
            decode_web_autosave_chunks(&meta_json, &chunks).is_err(),
            "corrupted chunk must fail integrity check"
        );
    }

    #[test]
    fn web_autosave_externalizes_oversized_assets_to_stay_within_quota() {
        let mut project = Project::new_cm3_default();
        project.name = "QuotaFallback".to_owned();
        // Create pseudo-random incompressible payload that exceeds a tight 16 KiB test quota.
        let mut big = Vec::with_capacity(24 * 1024);
        let mut state: u32 = 0x1234_5678;
        for _ in 0..(24 * 1024) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            big.push((state >> 24) as u8);
        }
        let aid = project.insert_binary_asset(AssetKind::Av, "clip.mp4", big);

        let (meta_json, chunks, _) =
            encode_web_autosave_chunks(&project, 1_730_000_123, 16 * 1024, 2048)
                .expect("fallback metadata-only snapshot must fit within quota");
        let meta: Value = serde_json::from_str(&meta_json).expect("meta json");
        assert_eq!(
            meta.get("assets_externalized").and_then(Value::as_bool),
            Some(true)
        );
        let (restored, _, _) =
            decode_web_autosave_chunks(&meta_json, &chunks).expect("decode fallback snapshot");
        assert_eq!(restored.name, "QuotaFallback");
        let rec = restored
            .assets
            .get(&aid)
            .expect("asset record preserved in fallback");
        assert!(rec.external);
        assert!(rec.bytes.is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod recovery_rotation_tests {
    use super::*;

    fn snapshot(idx: usize, size_bytes: u64) -> RecoverySnapshotInfo {
        RecoverySnapshotInfo {
            filename: format!("autosave-{idx:03}-000.zcraft"),
            timestamp_secs: 1_000 + idx as u64,
            size_bytes,
            path: PathBuf::from(format!("/tmp/autosave-{idx:03}-000.zcraft")),
        }
    }

    #[test]
    fn recovery_rotation_enforces_count_and_size_but_keeps_newest() {
        // Newest-first input: count rotation drops everything after max_keep.
        let snaps = vec![
            snapshot(5, 90),
            snapshot(4, 90),
            snapshot(3, 90),
            snapshot(2, 90),
        ];
        let prune = recovery_snapshot_paths_to_prune(&snaps, 3, 1_000);
        assert_eq!(prune, vec![snaps[3].path.clone()]);

        // Size rotation removes oldest extra points first while retaining index 0 even
        // when the newest snapshot alone exceeds the configured budget.
        let prune = recovery_snapshot_paths_to_prune(&snaps, 4, 100);
        assert!(prune.contains(&snaps[3].path));
        assert!(prune.contains(&snaps[2].path));
        assert!(!prune.contains(&snaps[0].path));

        let oversized_newest = vec![snapshot(9, 10_000), snapshot(8, 10_000)];
        let prune = recovery_snapshot_paths_to_prune(&oversized_newest, 2, 100);
        assert_eq!(prune, vec![oversized_newest[1].path.clone()]);
    }

    #[test]
    fn manual_restore_points_survive_automatic_rotation() {
        let dir = std::env::temp_dir().join(format!("zc-manual-recovery-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create recovery test dir");
        let project = Project::new_cm3_default();
        let manual = save_manual_recovery_snapshot_to_dir(&project, &dir).expect("manual point");
        save_recovery_snapshot_to_dir(&project, &dir, 1).expect("automatic point 1");
        save_recovery_snapshot_to_dir(&project, &dir, 1).expect("automatic point 2");

        let snapshots = list_recovery_snapshots_in_dir(&dir);
        assert!(
            snapshots
                .iter()
                .any(|snap| snap.filename == manual.filename),
            "manual restore point must survive automatic rotation"
        );
        assert!(
            snapshots
                .iter()
                .filter(|snap| snap.filename.starts_with("autosave-"))
                .count()
                <= 1,
            "automatic restore points must still rotate"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_recovery_banner_depends_on_clean_exit_marker() {
        let dir = std::env::temp_dir().join(format!("zc-recovery-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create recovery test dir");
        let snap_path = dir.join("autosave-1000-000.zcraft");
        fs::write(&snap_path, b"not-a-real-project").expect("write snapshot");

        assert!(
            latest_crash_recovery_snapshot_in_dir(&dir).is_some(),
            "a snapshot without a clean-exit marker is treated as crash recovery"
        );

        write_clean_shutdown_marker(&dir);
        assert!(
            latest_crash_recovery_snapshot_in_dir(&dir).is_none(),
            "a snapshot older than the clean-exit marker must not prompt again"
        );

        let crash_path = dir.join("autosave-1001-000.zcraft");
        fs::write(&crash_path, b"not-a-real-project").expect("write crash snapshot");
        assert_eq!(
            latest_crash_recovery_snapshot_in_dir(&dir).map(|s| s.filename),
            Some("autosave-1001-000.zcraft".to_owned()),
            "a newer snapshot after the clean-exit marker indicates an unclean shutdown"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
