//! Shared CPU-side Tracery overlay state packing.
//!
//! The fragment shader needs ordered point records, exact label text and the separate
//! Zoidium overlay colors. Those do not fit in the shared 256-byte effect uniform block,
//! so they are uploaded as a small RGBA16F data texture and read with `textureLoad`.

use super::params::ascii_char_bitmap_5x7;
use super::*;
use crate::context::f32_to_f16_bits;

pub(crate) const TRACERY_DATA_WIDTH: usize = 256;
pub(crate) const TRACERY_DATA_HEIGHT: usize = 31;
pub(crate) const TRACERY_MAX_POINTS: usize = 30;
pub(crate) const TRACERY_MAX_LABEL_CHARS: usize = 24;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TraceryOverlayPoint {
    pub(crate) cx: f32,
    pub(crate) cy: f32,
    pub(crate) bw: f32,
    pub(crate) bh: f32,
    pub(crate) lx: f32,
    pub(crate) ly: f32,
    pub(crate) size: f32,
    pub(crate) label: String,
}

pub(crate) struct TraceryDataTexture {
    pub(crate) _texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pixels: Vec<u16>,
}

impl TraceryDataTexture {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zc-tracery-overlay-data"),
            size: wgpu::Extent3d {
                width: TRACERY_DATA_WIDTH as u32,
                height: TRACERY_DATA_HEIGHT as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _texture: texture,
            view,
            pixels: vec![0; TRACERY_DATA_WIDTH * TRACERY_DATA_HEIGHT * 4],
        }
    }

    pub(crate) fn write(
        &mut self,
        queue: &wgpu::Queue,
        params: &EffectParams,
        points: &[TraceryOverlayPoint],
    ) {
        pack_tracery_overlay_data(params, points, &mut self.pixels);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self._texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&self.pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((TRACERY_DATA_WIDTH * 8) as u32),
                rows_per_image: Some(TRACERY_DATA_HEIGHT as u32),
            },
            wgpu::Extent3d {
                width: TRACERY_DATA_WIDTH as u32,
                height: TRACERY_DATA_HEIGHT as u32,
                depth_or_array_layers: 1,
            },
        );
    }
}

fn put4(pixels: &mut [u16], x: usize, y: usize, value: [f32; 4]) {
    let base = (y * TRACERY_DATA_WIDTH + x) * 4;
    for (c, v) in value.into_iter().enumerate() {
        pixels[base + c] = f32_to_f16_bits(v);
    }
}

fn percent_or(params: &EffectParams, key: &str, default: f32) -> f32 {
    let v = params.float_or(key, default);
    if v <= 1.0 && !params.values.contains_key(key) {
        v * 100.0
    } else {
        v
    }
}

fn point_coord(
    params: &EffectParams,
    key: &str,
    legacy_pos: Option<[f32; 2]>,
    axis: usize,
    default: f32,
) -> f32 {
    if params.values.contains_key(key) {
        percent_or(params, key, default)
    } else if let Some(pos) = legacy_pos {
        pos[axis].clamp(0.0, 1.0) * 100.0
    } else {
        default
    }
}

/// Collects the six manual Zoidium track markers in layer pixel coordinates.
pub(crate) fn collect_manual_tracery_points(
    params: &EffectParams,
    width: u32,
    height: u32,
) -> Vec<TraceryOverlayPoint> {
    let w = width.max(1) as f32;
    let h = height.max(1) as f32;
    let scale = h / 1080.0;
    let label_mode = tracery_option(params, "labelMode", 0);
    let mut out = Vec::new();
    for n in 1..=6usize {
        if !params.bool_or(&format!("point{n}Enable"), n == 1) {
            continue;
        }
        let legacy = params
            .values
            .contains_key(&format!("point{n}Pos"))
            .then(|| params.vec2_or(&format!("point{n}Pos"), [0.5, 0.5]));
        let x_pct = point_coord(params, &format!("point{n}X"), legacy, 0, 50.0);
        let y_pct = point_coord(params, &format!("point{n}Y"), legacy, 1, 50.0);
        let size = params.float_or(&format!("point{n}Size"), 120.0).max(1.0);
        let label = params
            .string(&format!("point{n}Label"))
            .unwrap_or("")
            .to_owned();
        let dx = params.float_or(&format!("point{n}LabelDX"), 150.0);
        let dy = params.float_or(&format!("point{n}LabelDY"), -70.0);
        let cx = x_pct * 0.01 * w;
        let cy = y_pct * 0.01 * h;
        let bw = size * 1.5 * scale;
        let bh = size * scale;
        let lx = cx + dx * scale;
        let ly = cy + dy * scale;
        let index = out.len();
        let label = tracery_label_text(label_mode, index, &label, lx, ly, bw, bh, w, h);
        out.push(TraceryOverlayPoint {
            cx,
            cy,
            bw,
            bh,
            lx,
            ly,
            size,
            label,
        });
    }
    out
}

pub(crate) fn tracery_label_text(
    mode: i32,
    index: usize,
    custom: &str,
    lx: f32,
    ly: f32,
    bw: f32,
    bh: f32,
    frame_w: f32,
    frame_h: f32,
) -> String {
    let fallback = format!("P{}", index + 1);
    match mode {
        0 => format!(
            "X: {}  Y: {}",
            (lx - frame_w * 0.5).round() as i32,
            (frame_h * 0.5 - ly).round() as i32
        ),
        1 => format!("{} x {}", bw.round() as i32, bh.round() as i32),
        2 => format!("{} px", (bw * bh).round() as i32),
        4 if !custom.is_empty() => custom.to_owned(),
        _ => fallback,
    }
}

fn tracery_option(params: &EffectParams, key: &str, default: i32) -> i32 {
    if let Some(items) = zc_project::effect_option_items("tracery", key)
        && let Some(EffectParamValue::String(label)) = params.values.get(key)
    {
        return zc_project::effect_option_index(items, label, default.max(0) as usize) as i32;
    }
    params.int_or(key, default)
}

fn bool_alias(params: &EffectParams, key: &str, alias: &str, default: bool) -> bool {
    if params.values.contains_key(alias) {
        params.bool_or(alias, default)
    } else {
        params.bool_or(key, default)
    }
}

fn float_alias(params: &EffectParams, key: &str, alias: &str, default: f32) -> f32 {
    if params.values.contains_key(alias) {
        params.float_or(alias, default)
    } else {
        params.float_or(key, default)
    }
}

fn b01(v: bool) -> f32 {
    if v { 1.0 } else { 0.0 }
}

fn rgba(
    params: &EffectParams,
    key: &str,
    default: [f32; 3],
    opacity_key: &str,
    opacity: f32,
) -> [f32; 4] {
    let rgb = params.vec3_or(key, default);
    [
        rgb[0],
        rgb[1],
        rgb[2],
        params.float_or(opacity_key, opacity).clamp(0.0, 1.0),
    ]
}

/// Packs row 0 style state and rows 1..=30 point records as half floats.
pub(crate) fn pack_tracery_overlay_data(
    params: &EffectParams,
    points: &[TraceryOverlayPoint],
    pixels: &mut [u16],
) {
    pixels.fill(0);
    let h = params.resolution[1].max(1.0);
    let scale = h / 1080.0;
    let opacity = params.float_or("opacity", 1.0).clamp(0.0, 1.0);

    let line_type = tracery_option(params, "lineType", 0) as f32;
    put4(
        pixels,
        0,
        0,
        [
            scale,
            opacity,
            line_type,
            float_alias(params, "lineThickness", "lineWidth", 3.6),
        ],
    );
    put4(
        pixels,
        1,
        0,
        rgba(params, "lineColor", [1.0, 1.0, 1.0], "lineOpacity", 1.0),
    );
    put4(
        pixels,
        2,
        0,
        [
            params.float_or("splineTension", 0.0),
            params.float_or("splineContinuity", 0.0),
            params.float_or("splineBias", 0.0),
            params.float_or("lineCorner", 0.5),
        ],
    );
    put4(
        pixels,
        3,
        0,
        [
            b01(params.bool_or("dashEnable", false)),
            params.float_or("dashLength", 10.0),
            params.float_or("dashGap", 5.0),
            b01(params.bool_or("arrowEnable", false)),
        ],
    );
    put4(
        pixels,
        4,
        0,
        rgba(params, "arrowColor", [0.6, 0.6, 1.0], "arrowOpacity", 1.0),
    );
    put4(
        pixels,
        5,
        0,
        [
            params.float_or("arrowSize", 23.0),
            params.float_or("arrowAngle", 0.4),
            params.float_or("arrowPosition", 0.7),
            b01(params.bool_or("arrowFilled", true)),
        ],
    );
    put4(
        pixels,
        6,
        0,
        [
            b01(bool_alias(params, "boxEnable", "showBoxes", true)),
            tracery_option(params, "boxShape", 0) as f32,
            float_alias(params, "boxLineWidth", "boxWidth", 2.0),
            tracery_option(params, "boxFill", 0) as f32,
        ],
    );
    put4(
        pixels,
        7,
        0,
        rgba(params, "boxColor", [1.0, 1.0, 1.0], "boxOpacity", 1.0),
    );
    put4(
        pixels,
        8,
        0,
        rgba(
            params,
            "boxFillColor",
            [1.0, 1.0, 1.0],
            "boxFillOpacity",
            0.25,
        ),
    );
    put4(
        pixels,
        9,
        0,
        [
            tracery_option(params, "markerShape", 0) as f32,
            params.float_or("markerSize", 14.0),
            params.float_or("markerRotation", 0.0).to_radians(),
            params.float_or("markerSides", 5.0),
        ],
    );
    put4(
        pixels,
        10,
        0,
        rgba(
            params,
            "markerColor",
            [1.0, 0.15, 0.15],
            "markerOpacity",
            1.0,
        ),
    );
    put4(
        pixels,
        11,
        0,
        [
            b01(bool_alias(params, "gridEnable", "showGrid", false)),
            tracery_option(params, "gridMode", 0) as f32,
            float_alias(params, "gridDivisions", "gridSize", 8.0),
            params.float_or("gridOpacity", 0.25).clamp(0.0, 1.0),
        ],
    );
    let grid_rgb = params.vec3_or("gridColor", [1.0, 1.0, 1.0]);
    put4(
        pixels,
        12,
        0,
        [
            grid_rgb[0],
            grid_rgb[1],
            grid_rgb[2],
            b01(params.bool_or("markerFilled", true)),
        ],
    );
    put4(
        pixels,
        13,
        0,
        [
            b01(params.bool_or("labelsEnable", true)),
            tracery_option(params, "labelMode", 0) as f32,
            params.float_or("labelFontSize", 20.0),
            params.float_or("labelOpacity", 1.0).clamp(0.0, 1.0),
        ],
    );
    let label_rgb = params.vec3_or("labelColor", [1.0, 1.0, 1.0]);
    put4(
        pixels,
        14,
        0,
        [
            label_rgb[0],
            label_rgb[1],
            label_rgb[2],
            b01(params.bool_or("showHandles", false)),
        ],
    );
    put4(
        pixels,
        15,
        0,
        [
            points.len().min(TRACERY_MAX_POINTS) as f32,
            b01(params.bool_or("alphaLayer", false)),
            b01(bool_alias(params, "linesEnable", "showLines", true)),
            0.0,
        ],
    );

    for (index, point) in points.iter().take(TRACERY_MAX_POINTS).enumerate() {
        let row = index + 1;
        put4(pixels, 0, row, [point.cx, point.cy, point.bw, point.bh]);
        put4(pixels, 1, row, [point.lx, point.ly, point.size, 1.0]);
        let font_px = params.float_or("labelFontSize", 20.0).max(6.0) * scale;
        let pad = 8.0 * scale;
        let cell_w = font_px * 6.0 / 7.0;
        let chars: Vec<char> = point.label.chars().take(TRACERY_MAX_LABEL_CHARS).collect();
        let text_len = chars.len() as f32;
        let text_w = (text_len * cell_w).max(cell_w);
        put4(
            pixels,
            2,
            row,
            [text_len, font_px, text_w + pad * 2.0, font_px + pad * 1.4],
        );
        for char_index in 0..TRACERY_MAX_LABEL_CHARS {
            let rows = chars
                .get(char_index)
                .map_or([0; 7], |ch| ascii_char_bitmap_5x7(*ch));
            let x = 3 + char_index * 2;
            put4(
                pixels,
                x,
                row,
                [
                    f32::from(rows[0]),
                    f32::from(rows[1]),
                    f32::from(rows[2]),
                    f32::from(rows[3]),
                ],
            );
            put4(
                pixels,
                x + 1,
                row,
                [
                    f32::from(rows[4]),
                    f32::from(rows[5]),
                    f32::from(rows[6]),
                    0.0,
                ],
            );
        }
    }
}
