use super::*;

/// Loads a `.zcraft` archive from raw bytes using default security bounds.
pub fn load_zcraft_from_bytes(bytes: &[u8]) -> Result<Project, ProjectError> {
    load_zcraft_from_reader_with_limits(
        bytes,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_RETAINED_ASSET_BYTES,
    )
}

/// Loads a `.zcraft` archive from disk by streaming directly through bounded decoders
/// (never allocating the entire compressed file into memory upfront).
pub fn load_zcraft(path: &Path) -> Result<Project, ProjectError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if meta.len() > MAX_UNCOMPRESSED_ARCHIVE_BYTES {
        return Err(ProjectError::ArchiveTooLarge {
            limit_bytes: MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        });
    }
    let reader = BufReader::new(file);
    load_zcraft_from_reader_with_limits(
        reader,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_RETAINED_ASSET_BYTES,
    )
}

#[cfg(test)]
pub(super) fn load_zcraft_with_limits(
    bytes: &[u8],
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
) -> Result<Project, ProjectError> {
    load_zcraft_from_reader_with_limits(
        bytes,
        max_uncompressed,
        max_json_bytes,
        max_entries,
        max_uncompressed.min(MAX_RETAINED_ASSET_BYTES),
    )
}

pub(super) fn load_zcraft_from_reader_with_limits<R: Read>(
    reader: R,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_retained_assets: u64,
) -> Result<Project, ProjectError> {
    let (limited_raw, raw_exceeded) = LimitedReader::new(reader, max_uncompressed);
    let decoder = GzDecoder::new(limited_raw);
    let (limited, exceeded) = LimitedReader::new(decoder, max_uncompressed);
    let mut archive = tar::Archive::new(limited);

    let mut meta: Option<ZcraftMeta> = None;
    let mut project_bytes: Option<Vec<u8>> = None;
    let mut asset_blobs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut retained_asset_bytes = 0_u64;
    let mut entry_count = 0usize;

    let entries = archive.entries().map_err(|err| {
        if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
            ProjectError::ArchiveTooLarge {
                limit_bytes: max_uncompressed,
            }
        } else {
            ProjectError::Io(err)
        }
    })?;

    for entry_result in entries {
        entry_count += 1;
        if entry_count > max_entries {
            return Err(ProjectError::TooManyEntries { limit: max_entries });
        }

        let mut entry = entry_result.map_err(|err| {
            if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
                ProjectError::ArchiveTooLarge {
                    limit_bytes: max_uncompressed,
                }
            } else {
                ProjectError::Io(err)
            }
        })?;

        let raw_path_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(&raw_path_bytes).map_err(|_| {
            ProjectError::InvalidArchivePath(String::from_utf8_lossy(&raw_path_bytes).into_owned())
        })?;
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            validate_archive_path(raw_path, true)?;
            continue;
        }
        if !entry_type.is_file() {
            return Err(ProjectError::DisallowedEntryType {
                path: raw_path.to_owned(),
                kind: format!("{entry_type:?}"),
            });
        }

        let normalized = validate_archive_path(raw_path, false)?;
        match normalized.as_str() {
            "meta.json" | "manifest.json" => {
                if meta.is_some() {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "duplicate archive manifest entry {normalized:?}"
                    )));
                }
                let raw = read_bounded_json_entry(&mut entry, &normalized, max_json_bytes)
                    .map_err(|err| {
                        map_limit_err(err, &exceeded, &raw_exceeded, max_uncompressed)
                    })?;
                let parsed: ZcraftMeta = serde_json::from_slice(&raw)?;
                if parsed.format != "zoidcraft" {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "unexpected format {:?}",
                        parsed.format
                    )));
                }
                if parsed.schema_version > PROJECT_SCHEMA_VERSION {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "unsupported manifest schema_version {} (max supported: {PROJECT_SCHEMA_VERSION})",
                        parsed.schema_version
                    )));
                }
                meta = Some(parsed);
            }
            "project.json" => {
                if project_bytes.is_some() {
                    return Err(ProjectError::UnsupportedFormat(
                        "duplicate archive entry \"project.json\"".to_owned(),
                    ));
                }
                let raw = read_bounded_json_entry(&mut entry, &normalized, max_json_bytes)
                    .map_err(|err| {
                        map_limit_err(err, &exceeded, &raw_exceeded, max_uncompressed)
                    })?;
                project_bytes = Some(raw);
            }
            path if path.starts_with("assets/") => {
                let asset_id = &path["assets/".len()..];
                if asset_id.is_empty() {
                    return Err(ProjectError::InvalidArchivePath(normalized));
                }
                let declared_size = entry.header().size().unwrap_or(0);
                let remaining_budget = max_retained_assets.saturating_sub(retained_asset_bytes);
                if declared_size > remaining_budget {
                    return Err(ProjectError::ArchiveTooLarge {
                        limit_bytes: max_retained_assets,
                    });
                }
                let reserve = declared_size.min(remaining_budget).min(32 * 1024 * 1024) as usize;
                let mut data = Vec::with_capacity(reserve);
                let mut bounded = (&mut entry).take(remaining_budget.saturating_add(1));
                bounded.read_to_end(&mut data).map_err(|err| {
                    map_limit_err(
                        ProjectError::Io(err),
                        &exceeded,
                        &raw_exceeded,
                        max_uncompressed,
                    )
                })?;
                if (data.len() as u64) > remaining_budget {
                    return Err(ProjectError::ArchiveTooLarge {
                        limit_bytes: max_retained_assets,
                    });
                }
                retained_asset_bytes = retained_asset_bytes.saturating_add(data.len() as u64);
                asset_blobs.insert(asset_id.to_owned(), data);
            }
            _ => {
                // Drain unknown non-asset files through the limited reader to enforce size caps.
                let mut sink = io::sink();
                io::copy(&mut entry, &mut sink).map_err(|err| {
                    map_limit_err(
                        ProjectError::Io(err),
                        &exceeded,
                        &raw_exceeded,
                        max_uncompressed,
                    )
                })?;
            }
        }
    }

    // Drain the remaining compressed stream through `GzDecoder` to EOF so `flate2` verifies
    // the gzip CRC32 & ISIZE trailer and rejects truncated or corrupted `.zcraft` archives.
    let mut remainder = archive.into_inner();
    let mut sink = io::sink();
    io::copy(&mut remainder, &mut sink).map_err(|err| {
        map_limit_err(
            ProjectError::Io(err),
            &exceeded,
            &raw_exceeded,
            max_uncompressed,
        )
    })?;

    let project_bytes = project_bytes.ok_or(ProjectError::MissingEntry("project.json"))?;
    let project_document = prepare_project_document_for_load(&project_bytes)?;

    if let Some(ref meta_doc) = meta
        && let Some(expected) = meta_doc.integrity.get("project.json")
    {
        let actual_size = project_bytes.len() as u64;
        if actual_size != expected.size {
            return Err(ProjectError::IntegrityMismatch {
                entry: "project.json".to_owned(),
                expected: format!("{} bytes", expected.size),
                actual: format!("{actual_size} bytes"),
            });
        }
        let actual = sha256_hex(&project_bytes);
        if actual != expected.sha256 {
            return Err(ProjectError::IntegrityMismatch {
                entry: "project.json".to_owned(),
                expected: expected.sha256.clone(),
                actual,
            });
        }
    }

    let mut project: Project = serde_json::from_value(project_document)?;
    if project.version > PROJECT_SCHEMA_VERSION {
        return Err(ProjectError::UnsupportedFormat(format!(
            "Project from a newer version: project version {} is newer than supported version {PROJECT_SCHEMA_VERSION}; some settings may be unavailable",
            project.version
        )));
    }

    let mut verified_asset_hashes: BTreeMap<String, String> = BTreeMap::new();
    if let Some(ref meta_doc) = meta {
        if !meta_doc.created_utc.is_empty() {
            project.preserved.insert(
                "created_utc".to_owned(),
                serde_json::Value::String(meta_doc.created_utc.clone()),
            );
        }
        if let Some(entry) = meta_doc.integrity.get("project.json") {
            project.preserved.insert(
                "_zcraft_save".to_owned(),
                serde_json::json!({
                    "project_digest": entry.sha256,
                    "modified_utc": meta_doc.modified_utc,
                }),
            );
        }
        let mut features_map: BTreeMap<String, Vec<String>> = project
            .preserved
            .get("manifest_plugin_features")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for req in &meta_doc.required_plugins {
            if !req.id.is_empty() {
                project.plugin_requirements.insert(req.id.clone());
                if let Some(ver) = req
                    .version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    project
                        .plugin_versions
                        .entry(req.id.clone())
                        .or_insert_with(|| ver.to_owned());
                }
                if req.features.is_empty() {
                    features_map.remove(&req.id);
                } else {
                    features_map.insert(req.id.clone(), req.features.clone());
                }
            }
        }
        if features_map.is_empty() {
            project.preserved.remove("manifest_plugin_features");
        } else if let Ok(val) = serde_json::to_value(&features_map) {
            project
                .preserved
                .insert("manifest_plugin_features".to_owned(), val);
        }

        for (asset_id, data) in &asset_blobs {
            let entry_key = format!("assets/{asset_id}");
            if let Some(expected) = meta_doc.integrity.get(&entry_key) {
                let actual_size = data.len() as u64;
                if actual_size != expected.size {
                    return Err(ProjectError::IntegrityMismatch {
                        entry: entry_key,
                        expected: format!("{} bytes", expected.size),
                        actual: format!("{actual_size} bytes"),
                    });
                }
                let actual = sha256_hex(data);
                if actual != expected.sha256 {
                    return Err(ProjectError::IntegrityMismatch {
                        entry: entry_key,
                        expected: expected.sha256.clone(),
                        actual,
                    });
                }
                verified_asset_hashes.insert(asset_id.clone(), actual);
            }
        }
    }

    for (asset_id, record) in &mut project.assets {
        if let Some(data) = asset_blobs.remove(asset_id) {
            let actual_sha = verified_asset_hashes
                .remove(asset_id)
                .unwrap_or_else(|| sha256_hex(&data));
            if !record.sha256.is_empty() && !record.sha256.eq_ignore_ascii_case(&actual_sha) {
                return Err(ProjectError::IntegrityMismatch {
                    entry: format!("assets/{asset_id}"),
                    expected: record.sha256.clone(),
                    actual: actual_sha,
                });
            }
            record.size = data.len() as u64;
            if record.sha256.is_empty() {
                record.sha256 = actual_sha;
            }
            record.bytes = Some(data.into());
            record.missing = false;
        } else if !record.external {
            record.bytes = None;
            record.missing = true;
        }
    }

    sanitize_sequence(&mut project.sequence);
    for comp in project.compositions.values_mut() {
        sanitize_sequence(comp);
    }
    sanitize_loaded_project(&mut project);

    Ok(project)
}
