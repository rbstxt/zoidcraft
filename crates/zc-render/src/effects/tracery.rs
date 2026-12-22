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

#[allow(clippy::too_many_arguments)]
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

pub(crate) fn tracery_option(params: &EffectParams, key: &str, default: i32) -> i32 {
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

/// Exact Zoidium Tracery detection target size for a quality index.
pub(crate) fn tracery_detection_size(quality: i32) -> (u32, u32) {
    match quality.clamp(0, 3) {
        0 => (64, 36),
        1 => (128, 72),
        2 => (192, 108),
        _ => (320, 180),
    }
}

/// Zoidium's minimum connected-component area for a detection target.
pub(crate) fn tracery_min_area(width: u32, height: u32) -> usize {
    (((width as f32) * (height as f32) / 4000.0).round() as usize).max(4)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TraceryRegion {
    pub(crate) min_x: usize,
    pub(crate) max_x: usize,
    pub(crate) min_y: usize,
    pub(crate) max_y: usize,
    pub(crate) area: usize,
}

#[derive(Clone, Copy, Default)]
struct RegionStats {
    count: usize,
    min_x: usize,
    max_x: usize,
    min_y: usize,
    max_y: usize,
}

fn find_region_root(parent: &mut [usize], mut index: usize) -> usize {
    let mut root = index;
    while parent[root] != root {
        root = parent[root];
    }
    while parent[index] != root {
        let next = parent[index];
        parent[index] = root;
        index = next;
    }
    root
}

/// Two-pass 4-connected component labeling matching `trDetectRegions` in Zoidium.
/// Input bytes are row-major match strengths. Returns at most `max_regions`,
/// largest first, after dropping components smaller than `min_area`.
pub(crate) fn tracery_detect_regions(
    data: &[u8],
    width: usize,
    height: usize,
    threshold01: f32,
    min_area: usize,
    max_regions: usize,
) -> Vec<TraceryRegion> {
    let len = width.saturating_mul(height);
    if data.len() < len || width == 0 || height == 0 {
        return Vec::new();
    }
    let threshold01 = threshold01.clamp(0.0, 1.0);
    let min_area = min_area.max(1);
    let max_regions = max_regions.max(1);
    let mut labels = vec![0usize; len];
    let mut parent = vec![0usize; len + 1];
    let mut next_id = 0usize;
    parent[0] = 0;

    for y in 0..height {
        for x in 0..width {
            let idx = y * width + x;
            let strength = data[idx];
            if strength == 0 || f32::from(strength) / 255.0 < threshold01 {
                continue;
            }
            let mut left = if x > 0 { labels[idx - 1] } else { 0 };
            let mut up = if y > 0 { labels[idx - width] } else { 0 };
            if left != 0 {
                left = find_region_root(&mut parent, left);
            }
            if up != 0 {
                up = find_region_root(&mut parent, up);
            }
            if left == 0 && up == 0 {
                next_id += 1;
                parent[next_id] = next_id;
                labels[idx] = next_id;
            } else if left != 0 && up == 0 {
                labels[idx] = left;
            } else if left == 0 && up != 0 {
                labels[idx] = up;
            } else if left == up {
                labels[idx] = left;
            } else {
                let keep = left.min(up);
                let merge = left.max(up);
                parent[merge] = keep;
                labels[idx] = keep;
            }
        }
    }

    let mut stats = vec![None::<RegionStats>; next_id + 1];
    for (idx, &label) in labels.iter().enumerate() {
        if label == 0 {
            continue;
        }
        let root = find_region_root(&mut parent, label);
        let x = idx % width;
        let y = idx / width;
        let entry = stats[root].get_or_insert(RegionStats {
            count: 0,
            min_x: width,
            max_x: 0,
            min_y: height,
            max_y: 0,
        });
        entry.count += 1;
        entry.min_x = entry.min_x.min(x);
        entry.max_x = entry.max_x.max(x);
        entry.min_y = entry.min_y.min(y);
        entry.max_y = entry.max_y.max(y);
    }
    let mut regions: Vec<TraceryRegion> = stats
        .into_iter()
        .flatten()
        .filter(|s| s.count >= min_area)
        .map(|s| TraceryRegion {
            min_x: s.min_x,
            max_x: s.max_x,
            min_y: s.min_y,
            max_y: s.max_y,
            area: s.count,
        })
        .collect();
    regions.sort_by(|a, b| {
        b.area
            .cmp(&a.area)
            .then_with(|| a.min_y.cmp(&b.min_y))
            .then_with(|| a.min_x.cmp(&b.min_x))
    });
    regions.truncate(max_regions);
    regions
}

/// Converts connected detection cells into Zoidium overlay point geometry in layer pixels.
pub(crate) fn tracery_points_from_regions(
    regions: &[TraceryRegion],
    detect_w: u32,
    detect_h: u32,
    frame_w: u32,
    frame_h: u32,
    label_mode: i32,
    first_index: usize,
) -> Vec<TraceryOverlayPoint> {
    let frame_wf = frame_w.max(1) as f32;
    let frame_hf = frame_h.max(1) as f32;
    let scale = frame_hf / 1080.0;
    let dw = detect_w.max(1) as f32;
    let dh = detect_h.max(1) as f32;
    regions
        .iter()
        .enumerate()
        .map(|(n, region)| {
            let detected_bw = ((region.max_x - region.min_x + 1) as f32 * (frame_wf / dw)).max(8.0);
            let detected_bh = ((region.max_y - region.min_y + 1) as f32 * (frame_hf / dh)).max(8.0);
            let cx = ((region.min_x + region.max_x + 1) as f32 * 0.5 / dw) * frame_wf;
            let cy = ((region.min_y + region.max_y + 1) as f32 * 0.5 / dh) * frame_hf;
            // Zoidium stores only the scalar point size. Overlay drawing then expands it
            // to the standard 3:2 callout box, exactly as it does for manual points.
            let size = detected_bw.max(detected_bh) / scale.max(1e-4);
            let bw = size * 1.5 * scale;
            let bh = size * scale;
            let dx = ((n % 3) as f32 - 1.0) * 180.0;
            let dy = if n % 2 == 1 { 90.0 } else { -90.0 };
            let lx = cx + dx * scale;
            let ly = cy + dy * scale;
            let index = first_index + n;
            let label =
                tracery_label_text(label_mode, index, "", lx, ly, bw, bh, frame_wf, frame_hf);
            TraceryOverlayPoint {
                cx,
                cy,
                bw,
                bh,
                lx,
                ly,
                size,
                label,
            }
        })
        .collect()
}

/// Small-target detection resources for one Tracery effect instance. Native rendering
/// maps this tiny buffer synchronously immediately after its copy submission, which keeps
/// one project and one frame deterministic. Browser WebGPU cannot block on a queue
/// submission; the wasm32 path therefore keeps the older best-effort asynchronous readback
/// behind `cfg`, and detection there may be empty or trail fast motion.
pub(crate) struct TraceryDetectionState {
    pub(crate) texture: Option<wgpu::Texture>,
    pub(crate) view: Option<wgpu::TextureView>,
    buffer: Option<wgpu::Buffer>,
    width: u32,
    height: u32,
    data: Vec<u8>,
    #[cfg(target_arch = "wasm32")]
    pending: bool,
    #[cfg(target_arch = "wasm32")]
    issued_generation: u64,
    #[cfg(target_arch = "wasm32")]
    completed_generation: std::sync::Arc<std::sync::Mutex<(u64, bool)>>,
    #[cfg(target_arch = "wasm32")]
    valid: bool,
}

impl Default for TraceryDetectionState {
    fn default() -> Self {
        Self::new()
    }
}

impl TraceryDetectionState {
    pub(crate) fn new() -> Self {
        Self {
            texture: None,
            view: None,
            buffer: None,
            width: 0,
            height: 0,
            data: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending: false,
            #[cfg(target_arch = "wasm32")]
            issued_generation: 0,
            #[cfg(target_arch = "wasm32")]
            completed_generation: std::sync::Arc::new(std::sync::Mutex::new((0, false))),
            #[cfg(target_arch = "wasm32")]
            valid: false,
        }
    }

    pub(crate) fn ensure(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height && self.texture.is_some() {
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zc-tracery-detection"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let size = u64::from(width) * u64::from(height) * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-tracery-detection-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.texture = Some(texture);
        self.view = Some(view);
        self.buffer = Some(buffer);
        self.width = width;
        self.height = height;
        self.data = vec![0; size as usize];
        #[cfg(target_arch = "wasm32")]
        {
            self.pending = false;
            self.valid = false;
        }
    }

    pub(crate) fn copy_parts(&self) -> Option<(wgpu::Texture, wgpu::Buffer)> {
        Some((
            self.texture.as_ref()?.clone(),
            self.buffer.as_ref()?.clone(),
        ))
    }

    /// Maps the copy buffer after `submission` and returns tightly packed RGBA8 bytes.
    /// Detection widths are multiples of 64, so their 4-byte rows already satisfy WebGPU's
    /// 256-byte copy row alignment and no padding needs to be stripped.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_blocking(
        &mut self,
        device: &wgpu::Device,
        submission: wgpu::SubmissionIndex,
    ) -> Result<&[u8], EffectError> {
        let Some(buffer) = self.buffer.as_ref() else {
            return Err(EffectError::GpuReadback(
                "tracery detection readback buffer is missing".to_owned(),
            ));
        };
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .map_err(|err| EffectError::GpuReadback(err.to_string()))?;
        rx.recv()
            .map_err(|err| EffectError::GpuReadback(err.to_string()))?
            .map_err(|err| EffectError::GpuReadback(err.to_string()))?;
        {
            let mapped = buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|err| EffectError::GpuReadback(err.to_string()))?;
            self.data.copy_from_slice(&mapped);
        }
        buffer.unmap();
        Ok(self.data.as_slice())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn busy(&self) -> bool {
        self.pending
    }

    /// Polls without blocking and harvests a completed map. Returns the newest tightly
    /// packed RGBA8 detection target when one is available.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn poll_latest(&mut self, device: &wgpu::Device) -> Option<&[u8]> {
        let _ = device.poll(wgpu::PollType::Poll);
        if self.pending {
            let (completed, succeeded) = *self
                .completed_generation
                .lock()
                .expect("tracery detection generation lock");
            if completed >= self.issued_generation {
                if succeeded && let Some(buffer) = &self.buffer {
                    let slice = buffer.slice(..);
                    {
                        let mapped = slice.get_mapped_range().expect("completed tracery map");
                        self.data.copy_from_slice(&mapped);
                    }
                    buffer.unmap();
                    self.valid = true;
                }
                self.pending = false;
            }
        }
        self.valid.then_some(self.data.as_slice())
    }

    /// Prepares an asynchronous map request. The returned closure must be invoked only
    /// after the command encoder containing this frame's copy has been submitted.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn prepare_map_after_submit(
        &mut self,
    ) -> Option<crate::commands::PostSubmitCallback> {
        if self.pending {
            return None;
        }
        let buffer = self.buffer.as_ref()?.clone();
        self.issued_generation = self.issued_generation.wrapping_add(1);
        self.pending = true;
        let completed = std::sync::Arc::clone(&self.completed_generation);
        let generation = self.issued_generation;
        Some(Box::new(move || {
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    *completed.lock().expect("tracery detection generation lock") =
                        (generation, result.is_ok());
                });
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_sort_ties_use_vertical_then_horizontal_position() {
        let mut data = vec![0u8; 4];
        data[1] = 255; // x=1, y=0
        data[2] = 255; // x=0, y=1
        let regions = tracery_detect_regions(&data, 2, 2, 0.5, 1, 24);
        assert_eq!(regions.len(), 2);
        assert_eq!((regions[0].min_y, regions[0].min_x), (0, 1));
        assert_eq!((regions[1].min_y, regions[1].min_x), (1, 0));

        // Separated cells in one row compare horizontal order without merging.
        let mut wide = vec![0u8; 9];
        wide[2] = 255;
        wide[0] = 255;
        let wide_regions = tracery_detect_regions(&wide, 3, 3, 0.5, 1, 24);
        assert_eq!(wide_regions.len(), 2);
        assert_eq!(wide_regions[0].min_x, 0);
        assert_eq!(wide_regions[1].min_x, 2);
    }

    #[test]
    fn detection_sizes_and_min_area_match_zoidium() {
        assert_eq!(tracery_detection_size(0), (64, 36));
        assert_eq!(tracery_detection_size(1), (128, 72));
        assert_eq!(tracery_detection_size(2), (192, 108));
        assert_eq!(tracery_detection_size(3), (320, 180));
        assert_eq!(tracery_detection_size(99), (320, 180));
        assert_eq!(tracery_min_area(64, 36), 4);
        assert_eq!(tracery_min_area(192, 108), 5);
        assert_eq!(tracery_min_area(320, 180), 14);
    }

    #[test]
    fn detected_regions_use_zoidium_point_size_geometry() {
        let region = TraceryRegion {
            min_x: 2,
            max_x: 5,
            min_y: 1,
            max_y: 3,
            area: 12,
        };
        let points = tracery_points_from_regions(&[region], 10, 10, 1000, 1080, 1, 0);
        assert_eq!(points.len(), 1);
        let pt = &points[0];
        assert!((pt.cx - 400.0).abs() < 0.01);
        assert!((pt.cy - 270.0).abs() < 0.01);
        assert!((pt.size - 400.0).abs() < 0.01);
        assert!((pt.bw - 600.0).abs() < 0.01);
        assert!((pt.bh - 400.0).abs() < 0.01);
        assert_eq!(pt.label, "600 x 400");
    }

    #[test]
    fn connected_region_detection_unions_and_sorts_components() {
        let width = 10usize;
        let height = 4usize;
        let mut data = vec![0u8; width * height];
        let put = |data: &mut [u8], x: usize, y: usize, v: u8| data[y * width + x] = v;
        // A U-shaped component joins its left and right arms only on the bottom row.
        for (x, y) in [(0, 0), (5, 0), (0, 1), (5, 1)] {
            put(&mut data, x, y, 220);
        }
        for x in 0..=5 {
            put(&mut data, x, 2, 220);
        }
        // A smaller detached 2x2 component.
        for y in 0..=1 {
            for x in 8..=9 {
                put(&mut data, x, y, 220);
            }
        }
        // Below-threshold cells are ignored even when adjacent to a component.
        put(&mut data, 1, 0, 120);

        let regions = tracery_detect_regions(&data, width, height, 0.5, 1, 24);
        assert_eq!(regions.len(), 2);
        assert_eq!(regions[0].area, 10);
        assert_eq!((regions[0].min_x, regions[0].max_x), (0, 5));
        assert_eq!((regions[0].min_y, regions[0].max_y), (0, 2));
        assert_eq!(regions[1].area, 4);
        assert_eq!((regions[1].min_x, regions[1].max_x), (8, 9));

        let diagonal = [220, 0, 0, 220];
        let split = tracery_detect_regions(&diagonal, 2, 2, 0.5, 1, 24);
        assert_eq!(split.len(), 2, "diagonal cells must not be 4-connected");
    }
}
