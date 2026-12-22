#![forbid(unsafe_code)]

//! Clean-room native plugin registry, live toggling, project dependency locks,
//! and lossless unknown-plugin payload preservation for ZoidCraft.

pub mod catalog;
pub mod descriptor;
pub mod pack;
pub mod pack_zip;
pub mod persistence;
pub mod registry;
pub mod trapcode;

pub use catalog::{EXPERIMENTAL_WARNING, builtin_plugins};
pub use descriptor::{PluginCategory, PluginDescriptor, PluginKind};
pub use pack::{
    ImportedGroupPreset, ImportedShaderEffect, InstalledPackSummary, InstalledShaderPack,
    MAX_PACK_ENTRIES, MAX_PACK_FILES, MAX_PACK_GROUP_DEPTH, MAX_PACK_SHADER_BYTES,
    MAX_PACK_SINGLE_FILE_BYTES, MAX_PACK_THUMBNAIL_BYTES, MAX_PACK_TOTAL_BYTES,
    PACK_SUMMARY_FILENAME, PackImportError, PreparedShaderPackImport, SkippedPackEntry,
    import_pack_from_path, import_pack_from_zip_bytes, is_valid_pack_identifier,
    load_installed_pack_from_dir, parse_shader_pack_files, persist_pack_to_dir,
    remove_installed_pack_dir, scan_installed_pack_summaries,
};
#[cfg(any(test, feature = "test-support"))]
pub use pack_zip::write_zip_entries;
pub use persistence::{PluginSettingsState, PreservedPluginData};
pub use registry::{
    NewerPluginVersion, PluginError, PluginRegistry, compare_semver_versions,
    is_saved_plugin_version_newer,
};
