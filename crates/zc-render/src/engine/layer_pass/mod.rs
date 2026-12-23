mod layer_compositing;
mod layer_content;
mod matte_rendering;
mod sequence_rendering;
mod shape_and_mask_rendering;
mod text_rendering;
mod text_support;
pub(super) use matte_rendering::TrackMatteMode;
pub(crate) use matte_rendering::uses_track_matte;
use matte_rendering::{
    TRACK_MATTE_FRAGMENT_WGSL, collect_consumed_matte_tracks, lookup_matte_track_index,
    lookup_track_matte_mode, parse_matte_track_index_value, parse_track_matte_mode_value,
    resolve_track_matte_spec,
};
pub(super) use sequence_rendering::shared_shutter_offset;
use text_support::{
    ShapePlusTextFontInfo, build_text_fill_draws, collect_shape_plus_text_font_info,
    extract_shape_plus_prop_string, find_font_asset_hash, hash_paint_ops,
    rasterize_mesh_silhouette_2x2_boxed,
};

use super::*;
