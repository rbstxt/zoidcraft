//! Bounded, pure-Rust ZIP archive reader for untrusted shader packs.
//!
//! Supports Store (method 0) and Deflate (method 8 via `flate2`), rejects path traversal,
//! symlinks, encrypted entries, multi-disk archives, and zip bombs via streaming size caps.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

use flate2::read::DeflateDecoder;

use crate::pack::{
    MAX_PACK_FILES, MAX_PACK_SINGLE_FILE_BYTES, MAX_PACK_TOTAL_BYTES, PackImportError,
    is_forbidden_script_path, normalize_relative_pack_path,
};

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CD_SIGNATURE: u32 = 0x0201_4b50;
const LFH_SIGNATURE: u32 = 0x0403_4b50;
const MAX_EOCD_SEARCH: usize = 65_535 + 22;

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let min_pos = bytes.len().saturating_sub(MAX_EOCD_SEARCH);
    let mut pos = bytes.len() - 22;
    loop {
        if read_u32_le(bytes, pos) == Some(EOCD_SIGNATURE) {
            let comment_len = usize::from(read_u16_le(bytes, pos + 20)?);
            if pos + 22 + comment_len == bytes.len() {
                return Some(pos);
            }
        }
        if pos == min_pos {
            break;
        }
        pos -= 1;
    }
    None
}

fn is_ignored_os_metadata(path: &str) -> bool {
    path.starts_with("__MACOSX/")
        || path == "__MACOSX"
        || path.ends_with("/.DS_Store")
        || path == ".DS_Store"
        || path.ends_with("/Thumbs.db")
        || path == "Thumbs.db"
}

/// Extracts all non-script files from an untrusted `.zip` buffer into a normalized
/// relative-path map, enforcing entry count, per-file size, total uncompressed size,
/// and path-traversal limits.
fn extract_zip_files_impl(
    bytes: &[u8],
    drop_script_files: bool,
) -> Result<BTreeMap<String, Arc<[u8]>>, PackImportError> {
    let eocd = find_eocd(bytes)
        .ok_or_else(|| PackImportError::InvalidArchive("not a valid ZIP archive".to_owned()))?;

    let disk_num = read_u16_le(bytes, eocd + 4).unwrap_or(1);
    let cd_disk = read_u16_le(bytes, eocd + 6).unwrap_or(1);
    if disk_num != 0 || cd_disk != 0 {
        return Err(PackImportError::InvalidArchive(
            "multi-disk ZIP archives are not supported".to_owned(),
        ));
    }

    let total_entries = usize::from(read_u16_le(bytes, eocd + 10).unwrap_or(0));
    let cd_size = read_u32_le(bytes, eocd + 12).unwrap_or(0) as usize;
    let cd_offset = read_u32_le(bytes, eocd + 16).unwrap_or(0) as usize;
    if total_entries == usize::from(u16::MAX)
        || cd_size == u32::MAX as usize
        || cd_offset == u32::MAX as usize
    {
        return Err(PackImportError::InvalidArchive(
            "ZIP64 archives are not supported for shader packs".to_owned(),
        ));
    }
    if total_entries > MAX_PACK_FILES {
        return Err(PackImportError::TooManyFiles {
            limit: MAX_PACK_FILES,
        });
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd)
        .ok_or_else(|| {
            PackImportError::InvalidArchive("ZIP central directory out of bounds".to_owned())
        })?;

    let mut raw_files: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
    let mut cursor = cd_offset;
    let mut file_count = 0usize;
    let mut total_uncompressed = 0u64;

    for _ in 0..total_entries {
        if cursor + 46 > cd_end || read_u32_le(bytes, cursor) != Some(CD_SIGNATURE) {
            return Err(PackImportError::InvalidArchive(
                "corrupt ZIP central directory entry".to_owned(),
            ));
        }

        let version_made_by = read_u16_le(bytes, cursor + 4).unwrap_or(0);
        let gp_flag = read_u16_le(bytes, cursor + 8).unwrap_or(0);
        let method = read_u16_le(bytes, cursor + 10).unwrap_or(u16::MAX);
        let comp_size = read_u32_le(bytes, cursor + 20).unwrap_or(0) as usize;
        let uncomp_size = u64::from(read_u32_le(bytes, cursor + 24).unwrap_or(0));
        let name_len = usize::from(read_u16_le(bytes, cursor + 28).unwrap_or(0));
        let extra_len = usize::from(read_u16_le(bytes, cursor + 30).unwrap_or(0));
        let comment_len = usize::from(read_u16_le(bytes, cursor + 32).unwrap_or(0));
        let ext_attr = read_u32_le(bytes, cursor + 38).unwrap_or(0);
        let local_offset = read_u32_le(bytes, cursor + 42).unwrap_or(0) as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        let next_cursor = name_end + extra_len + comment_len;
        if next_cursor > cd_end {
            return Err(PackImportError::InvalidArchive(
                "ZIP central directory entry truncated".to_owned(),
            ));
        }

        let raw_name = std::str::from_utf8(&bytes[name_start..name_end]).map_err(|_| {
            PackImportError::InvalidPath("non-UTF-8 file name in ZIP archive".to_owned())
        })?;
        cursor = next_cursor;

        // Reject Unix symlinks inside ZIP archives.
        if (version_made_by >> 8) == 3 && ((ext_attr >> 16) & 0o170_000) == 0o120_000 {
            return Err(PackImportError::InvalidPath(format!(
                "symlinks are not allowed in packs: {raw_name}"
            )));
        }

        if raw_name.ends_with('/') {
            // Still validate directory path to catch traversal attempts.
            let trimmed = raw_name.trim_end_matches('/');
            if !trimmed.is_empty() && !is_ignored_os_metadata(trimmed) {
                let _ = normalize_relative_pack_path(trimmed)?;
            }
            continue;
        }

        let normalized = normalize_relative_pack_path(raw_name)?;
        if is_ignored_os_metadata(&normalized)
            || (drop_script_files && is_forbidden_script_path(&normalized))
        {
            continue;
        }

        file_count += 1;
        if file_count > MAX_PACK_FILES {
            return Err(PackImportError::TooManyFiles {
                limit: MAX_PACK_FILES,
            });
        }

        if (gp_flag & 0x0001) != 0 {
            return Err(PackImportError::InvalidArchive(format!(
                "encrypted ZIP entry is not supported: {normalized}"
            )));
        }
        if uncomp_size > MAX_PACK_SINGLE_FILE_BYTES {
            return Err(PackImportError::FileTooLarge {
                path: normalized,
                limit_bytes: MAX_PACK_SINGLE_FILE_BYTES,
            });
        }

        if local_offset + 30 > bytes.len()
            || read_u32_le(bytes, local_offset) != Some(LFH_SIGNATURE)
        {
            return Err(PackImportError::InvalidArchive(format!(
                "corrupt local file header for {normalized}"
            )));
        }
        let lf_name_len = usize::from(read_u16_le(bytes, local_offset + 26).unwrap_or(0));
        let lf_extra_len = usize::from(read_u16_le(bytes, local_offset + 28).unwrap_or(0));
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lf_name_len))
            .and_then(|v| v.checked_add(lf_extra_len))
            .ok_or_else(|| {
                PackImportError::InvalidArchive("ZIP data offset overflow".to_owned())
            })?;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| {
                PackImportError::InvalidArchive(format!("truncated ZIP entry: {normalized}"))
            })?;
        let compressed = &bytes[data_start..data_end];

        let decoded: Vec<u8> = match method {
            0 => {
                if compressed.len() as u64 > MAX_PACK_SINGLE_FILE_BYTES {
                    return Err(PackImportError::FileTooLarge {
                        path: normalized,
                        limit_bytes: MAX_PACK_SINGLE_FILE_BYTES,
                    });
                }
                compressed.to_vec()
            }
            8 => {
                let mut decoder =
                    DeflateDecoder::new(compressed).take(MAX_PACK_SINGLE_FILE_BYTES + 1);
                let mut out = Vec::new();
                decoder.read_to_end(&mut out).map_err(|err| {
                    PackImportError::InvalidArchive(format!(
                        "failed to deflate ZIP entry {normalized}: {err}"
                    ))
                })?;
                if out.len() as u64 > MAX_PACK_SINGLE_FILE_BYTES {
                    return Err(PackImportError::FileTooLarge {
                        path: normalized,
                        limit_bytes: MAX_PACK_SINGLE_FILE_BYTES,
                    });
                }
                out
            }
            other => {
                return Err(PackImportError::InvalidArchive(format!(
                    "unsupported ZIP compression method {other} for {normalized}"
                )));
            }
        };

        total_uncompressed = total_uncompressed.saturating_add(decoded.len() as u64);
        if total_uncompressed > MAX_PACK_TOTAL_BYTES {
            return Err(PackImportError::PackTooLarge {
                limit_bytes: MAX_PACK_TOTAL_BYTES,
            });
        }

        raw_files.insert(normalized, Arc::from(decoded));
    }

    Ok(strip_single_wrapper_folder(raw_files))
}

/// Extracts a shader-pack ZIP, dropping script files before validation.
pub fn extract_zip_pack_files(
    bytes: &[u8],
) -> Result<BTreeMap<String, Arc<[u8]>>, PackImportError> {
    extract_zip_files_impl(bytes, true)
}

/// Extracts an API-1 plugin ZIP. Unlike legacy declarative shader packs,
/// `.wasm` module files are data for the sandboxed host and must be preserved.
/// They are never executed by this crate.
pub fn extract_zip_plugin_files(
    bytes: &[u8],
) -> Result<BTreeMap<String, Arc<[u8]>>, PackImportError> {
    extract_zip_files_impl(bytes, false)
}

/// If `manifest.json` / `bundle.json` is not at the archive root, and every file lies inside
/// one shared top-level folder that contains `manifest.json` or `bundle.json`, strips that
/// wrapper folder prefix.
pub(crate) fn strip_single_wrapper_folder(
    files: BTreeMap<String, Arc<[u8]>>,
) -> BTreeMap<String, Arc<[u8]>> {
    if files.contains_key("manifest.json")
        || files.contains_key("bundle.json")
        || files.contains_key("plugin.json")
        || files.is_empty()
    {
        return files;
    }
    let mut prefix: Option<&str> = None;
    for path in files.keys() {
        let Some((first, _)) = path.split_once('/') else {
            return files;
        };
        match prefix {
            None => prefix = Some(first),
            Some(existing) if existing == first => {}
            Some(_) => return files,
        }
    }
    let Some(root) = prefix else {
        return files;
    };
    let manifest_key = format!("{root}/manifest.json");
    let bundle_key = format!("{root}/bundle.json");
    let plugin_key = format!("{root}/plugin.json");
    if !files.contains_key(&manifest_key)
        && !files.contains_key(&bundle_key)
        && !files.contains_key(&plugin_key)
    {
        return files;
    }
    let strip = format!("{root}/");
    files
        .into_iter()
        .filter_map(|(path, data)| {
            path.strip_prefix(&strip)
                .map(|rest| (rest.to_owned(), data))
        })
        .collect()
}

/// Creates a minimal valid ZIP archive (Store or Deflate) from `(path, bytes)` entries.
/// Used by unit and integration tests to synthesize clean-room shader packs.
#[cfg(any(test, feature = "test-support"))]
pub fn write_zip_entries(entries: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    let mut out = Vec::new();
    let mut central_dir = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let local_offset = out.len() as u32;
        let (method, payload): (u16, Vec<u8>) = if deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).expect("deflate write");
            (8, enc.finish().expect("deflate finish"))
        } else {
            (0, data.to_vec())
        };
        let crc = crc32_ieee(data);
        let comp_len = payload.len() as u32;
        let uncomp_len = data.len() as u32;

        // Local file header
        out.extend_from_slice(&LFH_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory entry
        central_dir.extend_from_slice(&CD_SIGNATURE.to_le_bytes());
        central_dir.extend_from_slice(&0x0314u16.to_le_bytes()); // Unix + 2.0
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&method.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&comp_len.to_le_bytes());
        central_dir.extend_from_slice(&uncomp_len.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central_dir.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes()); // regular file
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central_dir.len() as u32;
    out.extend_from_slice(&central_dir);

    // End of central directory record
    out.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(any(test, feature = "test-support"))]
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
