use super::*;

/// Serializes `project` into an in-memory `.zcraft` (gzip + TAR) archive byte vector.
///
/// Validates all reader security bounds (JSON entry size, JSON nesting depth, entry count,
/// archive paths, and uncompressed stream size) before producing archive bytes so a save
/// can never overwrite a readable file with an unreadable archive.
pub fn save_zcraft_to_bytes(project: &Project) -> Result<Vec<u8>, ProjectError> {
    save_zcraft_to_bytes_with_limits(
        project,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_JSON_NESTING_DEPTH,
    )
}

/// Streams `project` as a `.zcraft` (single-member gzip + TAR) archive directly into `writer`.
pub fn save_zcraft_to_writer<W: Write>(project: &Project, writer: W) -> Result<(), ProjectError> {
    save_zcraft_to_writer_with_limits(
        project,
        writer,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_JSON_NESTING_DEPTH,
    )
}

pub(crate) fn save_zcraft_to_bytes_with_limits(
    project: &Project,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_json_depth: usize,
) -> Result<Vec<u8>, ProjectError> {
    let mut out = Vec::new();
    save_zcraft_to_writer_with_limits(
        project,
        &mut out,
        max_uncompressed,
        max_json_bytes,
        max_entries,
        max_json_depth,
    )?;
    Ok(out)
}

pub(crate) fn save_zcraft_to_writer_with_limits<W: Write>(
    project: &Project,
    writer: W,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_json_depth: usize,
) -> Result<(), ProjectError> {
    // Reject non-finite floats (which `serde_json` would silently write as `null`)
    // via a zero-allocation pass before writing JSON or touching disk.
    validate_finite_floats(project)?;

    // Manifest metadata travels with the in-memory project but belongs only in
    // manifest.json. Older archives may also have written it to project.json.
    let project_json = if project.preserved.contains_key("created_utc")
        || project.preserved.contains_key("_zcraft_save")
    {
        let mut document = project.clone();
        document.preserved.remove("created_utc");
        document.preserved.remove("_zcraft_save");
        serde_json::to_vec_pretty(&document)?
    } else {
        serde_json::to_vec_pretty(project)?
    };
    if (project_json.len() as u64) > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: "project.json".to_owned(),
            limit_bytes: max_json_bytes,
        });
    }
    check_json_depth(&project_json, max_json_depth)?;

    let project_digest = sha256_hex(&project_json);
    let mut integrity = BTreeMap::new();
    integrity.insert(
        "project.json".to_owned(),
        IntegrityEntry {
            size: project_json.len() as u64,
            sha256: project_digest.clone(),
        },
    );

    let max_retained_assets = max_uncompressed.min(MAX_RETAINED_ASSET_BYTES);
    let mut missing_assets = Vec::new();
    let mut embedded_assets: Vec<(String, &[u8])> = Vec::new();
    let mut compression_probe: Vec<(String, &[u8])> = Vec::new();
    let mut total_embedded_asset_bytes = 0_u64;
    for (asset_key, record) in &project.assets {
        if let Some(bytes) = record.bytes.as_deref() {
            let entry_path = format!("assets/{asset_key}");
            validate_archive_path(&entry_path, false)?;
            total_embedded_asset_bytes =
                total_embedded_asset_bytes.saturating_add(bytes.len() as u64);
            if total_embedded_asset_bytes > max_retained_assets {
                return Err(ProjectError::ArchiveTooLarge {
                    limit_bytes: max_retained_assets,
                });
            }
            let sha256 = if is_valid_sha256_hex(&record.sha256) && record.size == bytes.len() as u64
            {
                record.sha256.to_ascii_lowercase()
            } else {
                sha256_hex(bytes)
            };
            integrity.insert(
                entry_path.clone(),
                IntegrityEntry {
                    size: bytes.len() as u64,
                    sha256,
                },
            );
            compression_probe.push((record.filename.clone(), bytes));
            embedded_assets.push((entry_path, bytes));
        } else if record.missing {
            missing_assets.push(asset_key.clone());
        } else if !record.external {
            return Err(ProjectError::UnsupportedFormat(format!(
                "asset {:?} cannot be saved because its bytes could not be read; relink or reimport it before saving",
                record.filename
            )));
        }
    }

    let total_entries = 2usize.saturating_add(embedded_assets.len());
    if total_entries > max_entries {
        return Err(ProjectError::TooManyEntries { limit: max_entries });
    }

    let now_utc = current_utc_iso8601();
    let created_utc = project
        .preserved
        .get("created_utc")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map_or_else(|| now_utc.clone(), ToOwned::to_owned);

    let modified_utc = project
        .preserved
        .get("_zcraft_save")
        .filter(|metadata| metadata["project_digest"].as_str() == Some(project_digest.as_str()))
        .and_then(|metadata| metadata["modified_utc"].as_str())
        .filter(|timestamp| !timestamp.is_empty())
        .map_or(now_utc, ToOwned::to_owned);

    let saved_features: BTreeMap<String, Vec<String>> = project
        .preserved
        .get("manifest_plugin_features")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let required_plugins: Vec<ManifestPluginRequirement> = project
        .plugin_requirements
        .iter()
        .map(|id| ManifestPluginRequirement {
            id: id.clone(),
            version: project.plugin_versions.get(id).cloned(),
            features: saved_features.get(id).cloned().unwrap_or_default(),
        })
        .collect();

    let manifest = ZcraftMeta {
        format: "zoidcraft".to_owned(),
        schema_version: PROJECT_SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        project_name: project.name.clone(),
        created_utc,
        modified_utc,
        imported_from_pz_version: project.imported_from_pz_version,
        required_plugins,
        missing_assets,
        integrity,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    if (manifest_json.len() as u64) > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: "manifest.json".to_owned(),
            limit_bytes: max_json_bytes,
        });
    }
    check_json_depth(&manifest_json, max_json_depth)?;

    // Measure exact uncompressed TAR bytes written (including GNU long-name records,
    // padding, and EOF trailer) so the limit matches `LimitedReader` byte-for-byte.
    struct LimitedWriter<W> {
        inner: W,
        written: u64,
        limit: u64,
        exceeded: bool,
    }

    impl<W: Write> Write for LimitedWriter<W> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let next = self.written.saturating_add(buf.len() as u64);
            if next > self.limit {
                self.exceeded = true;
                return Err(io::Error::other("archive uncompressed size limit exceeded"));
            }
            let n = self.inner.write(buf)?;
            self.written = self.written.saturating_add(n as u64);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    let compression = choose_archive_gzip_compression(&compression_probe);
    let encoder = GzEncoder::new(writer, compression);
    let limited_writer = LimitedWriter {
        inner: encoder,
        written: 0,
        limit: max_uncompressed,
        exceeded: false,
    };
    let mut builder = tar::Builder::new(limited_writer);

    let write_res: Result<(), ProjectError> = (|| {
        append_tar_file(&mut builder, "manifest.json", &manifest_json)?;
        append_tar_file(&mut builder, "project.json", &project_json)?;
        for (entry_path, bytes) in embedded_assets {
            append_tar_file(&mut builder, &entry_path, bytes)?;
        }
        builder.finish()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        if builder.get_ref().exceeded {
            return Err(ProjectError::ArchiveTooLarge {
                limit_bytes: max_uncompressed,
            });
        }
        return Err(err);
    }

    let limited = builder.into_inner()?;
    if limited.exceeded || limited.written > max_uncompressed {
        return Err(ProjectError::ArchiveTooLarge {
            limit_bytes: max_uncompressed,
        });
    }
    let _writer = limited.inner.finish()?;
    Ok(())
}

/// Atomically writes `project` as a `.zcraft` archive to `path`, streaming directly
/// through a crash-safe temporary file without buffering the full compressed archive in RAM.
pub fn save_zcraft(project: &Project, path: &Path) -> Result<(), ProjectError> {
    write_atomic_with(path, |writer| save_zcraft_to_writer(project, writer))
}

/// Atomically writes a `.zcraft` archive while polling `should_cancel` during streaming.
/// Cancellation discards the temporary file before rename, so any previous project file
/// remains byte-for-byte untouched.
pub fn save_zcraft_cancellable<F>(
    project: &Project,
    path: &Path,
    should_cancel: F,
) -> Result<(), ProjectError>
where
    F: Fn() -> bool,
{
    struct CancelWriter<'a, W, F> {
        inner: &'a mut W,
        should_cancel: &'a F,
    }

    impl<W: Write, F: Fn() -> bool> Write for CancelWriter<'_, W, F> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if (self.should_cancel)() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "save cancelled"));
            }
            self.inner.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            if (self.should_cancel)() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "save cancelled"));
            }
            self.inner.flush()
        }
    }

    write_atomic_with_pre_rename(
        path,
        |writer| {
            if should_cancel() {
                return Err(ProjectError::Cancelled);
            }
            let mut cancelling_writer = CancelWriter {
                inner: writer,
                should_cancel: &should_cancel,
            };
            match save_zcraft_to_writer(project, &mut cancelling_writer) {
                Ok(()) if should_cancel() => Err(ProjectError::Cancelled),
                Ok(()) => Ok(()),
                Err(_) if should_cancel() => Err(ProjectError::Cancelled),
                Err(err) => Err(err),
            }
        },
        || {
            if should_cancel() {
                Err(ProjectError::Cancelled)
            } else {
                Ok(())
            }
        },
    )
}
