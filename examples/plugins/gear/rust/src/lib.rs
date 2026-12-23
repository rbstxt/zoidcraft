//! ZoidCraft API-1 example module: gear mesh, gain audio effect, one command, one importer.
//!
//! The crate has no dependencies on purpose: a plugin must build for `wasm32-unknown-unknown`
//! with a plain stable toolchain. Everything the module needs is a small block codec and a
//! handful of JSON string helpers; a real plugin will probably use `serde_json` instead.

use std::slice;

/// Bump allocator backing `zc_alloc`. A fresh instance is created for every host call,
/// so memory is never freed and the bump pointer simply starts over each time.
static mut ARENA: [u8; 4 * 1024 * 1024] = [0; 4 * 1024 * 1024];
static ARENA_POS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Host entry point: reserves `len` bytes of linear memory for the input block.
/// Raw pointer arithmetic throughout: no references to the static arena are ever created.
#[no_mangle]
pub extern "C" fn zc_alloc(len: i32) -> i32 {
    use std::sync::atomic::Ordering;
    let len = len.max(0) as usize;
    let pos = ARENA_POS.fetch_add(len, Ordering::Relaxed);
    unsafe {
        if pos + len > (*std::ptr::addr_of!(ARENA)).len() {
            return 0;
        }
        std::ptr::addr_of_mut!(ARENA).cast::<u8>().add(pos) as i32
    }
}

struct Block<'a> {
    header: &'a str,
    data: &'a [u8],
}

/// Reads the input block: `u32` header length, header JSON, padding to 4 bytes, then data.
fn parse_block(ptr: i32, len: i32) -> Option<Block<'static>> {
    if ptr <= 0 || len < 4 {
        return None;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr as *const u8, len as usize) };
    let header_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if header_len > bytes.len().saturating_sub(4) {
        return None;
    }
    let padding = (4 - (header_len % 4)) % 4;
    let data_start = 4 + header_len + padding;
    if data_start > bytes.len() {
        return None;
    }
    let header = std::str::from_utf8(&bytes[4..4 + header_len]).ok()?;
    Some(Block {
        header,
        data: &bytes[data_start..],
    })
}

/// Serializes one output block and leaks it into module memory (freed with the instance).
fn write_block(header: &str, data: &[u8]) -> i64 {
    let padding = (4 - (header.len() % 4)) % 4;
    let mut out = Vec::with_capacity(4 + header.len() + padding + data.len());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    out.resize(4 + header.len() + padding, 0);
    out.extend_from_slice(data);
    let len = out.len() as i64;
    let ptr = out.as_ptr() as i64;
    std::mem::forget(out);
    (ptr << 32) | len
}

fn error_block(message: &str) -> i64 {
    let escaped = message.replace('\\', "\\\\").replace('"', "\\\"");
    write_block(&format!("{{\"error\":\"{escaped}\"}}"), &[])
}

// ---------------------------------------------------------------------------
// Minimal JSON value extraction. These helpers scan the flat input headers this
// plugin reads; they are not a general parser.
// ---------------------------------------------------------------------------

/// Finds `"key"` in the header and parses the number directly after the colon.
fn json_number(header: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let start = header.find(&needle)? + needle.len();
    let rest = header[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Finds `"key"` in the header and copies the string value after the colon.
fn json_string(header: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = header.find(&needle)? + needle.len();
    let rest = header[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

/// Extracts the first string of the JSON array stored under `key` (used for `selection`).
fn json_first_array_string(header: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = header.find(&needle)? + needle.len();
    let rest = header[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('[')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

/// Reads a number property out of the flat `properties` object of the input header.
fn property_number(header: &str, key: &str, default: f64) -> f64 {
    json_number(header, key).filter(|v| v.is_finite()).unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Geometry: an extruded gear, star-shaped so the front and back are simple fans.
// Per tooth four outline points alternate the root radius and the tip radius.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn gear(ptr: i32, len: i32) -> i64 {
    let Some(block) = parse_block(ptr, len) else {
        return error_block("malformed input block");
    };
    let teeth = property_number(block.header, "teeth", 12.0).round().clamp(3.0, 200.0) as usize;
    let radius = property_number(block.header, "radius", 30.0).clamp(1.0, 500.0) as f32;
    let thickness = property_number(block.header, "thickness", 8.0).clamp(0.5, 100.0) as f32;

    let root = radius * 0.78;
    let half = thickness * 0.5;
    let outline = teeth * 4;
    // vertices: front center + front ring + back center + back ring
    let vertex_count = outline * 2 + 2;
    let index_count = outline * 3 /* front fan */ + outline * 3 /* back fan */ + outline * 6 /* sides */;

    let mut data = Vec::with_capacity(vertex_count * 12 + index_count * 4);
    let mut push_v = |x: f32, y: f32, z: f32| {
        data.extend_from_slice(&x.to_le_bytes());
        data.extend_from_slice(&y.to_le_bytes());
        data.extend_from_slice(&z.to_le_bytes());
    };
    let tooth = std::f32::consts::TAU / teeth as f32;
    let mut ring = Vec::with_capacity(outline);
    for t in 0..teeth {
        for corner in 0..4 {
            let (frac, r) = match corner {
                0 => (0.0, root),
                1 => (0.2, radius),
                2 => (0.5, radius),
                _ => (0.8, root),
            };
            let angle = (t as f32 + frac) * tooth;
            ring.push((r * angle.cos(), r * angle.sin()));
        }
    }
    push_v(0.0, 0.0, half);
    for &(x, y) in &ring {
        push_v(x, y, half);
    }
    push_v(0.0, 0.0, -half);
    for &(x, y) in &ring {
        push_v(x, y, -half);
    }

    let mut push_i = |index: u32| data.extend_from_slice(&index.to_le_bytes());
    let front_ring = |i: usize| 1 + i as u32;
    let back_center = 1 + outline as u32;
    let back_ring = |i: usize| back_center + 1 + i as u32;
    for i in 0..outline {
        let next = (i + 1) % outline;
        // front fan, counter-clockwise seen from +z
        push_i(0);
        push_i(front_ring(i));
        push_i(front_ring(next));
        // back fan, mirrored so it faces -z
        push_i(back_center);
        push_i(back_ring(next));
        push_i(back_ring(i));
        // side quad as two triangles facing outward (radially away from the axis)
        push_i(front_ring(i));
        push_i(back_ring(i));
        push_i(back_ring(next));
        push_i(front_ring(i));
        push_i(back_ring(next));
        push_i(front_ring(next));
    }

    let header = format!(
        "{{\"vertices\":{vertex_count},\"indices\":{index_count},\"normals\":0,\"uvs\":0,\"colors\":0}}"
    );
    write_block(&header, &data)
}

// ---------------------------------------------------------------------------
// Audio: multiply every interleaved sample by the gain property. The output
// header echoes the layout fields the host validates exactly.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn gain(ptr: i32, len: i32) -> i64 {
    let Some(block) = parse_block(ptr, len) else {
        return error_block("malformed input block");
    };
    let gain = property_number(block.header, "gain", 1.0).clamp(0.0, 4.0) as f32;
    if block.data.len() % 4 != 0 {
        return error_block("audio data is not a whole number of f32 samples");
    }
    let mut out_data = Vec::with_capacity(block.data.len());
    for chunk in block.data.chunks_exact(4) {
        let sample = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        out_data.extend_from_slice(&(sample * gain).to_le_bytes());
    }
    // The input header already carries properties, sampleRate, channels, frames and
    // position in exactly the layout the host validates, so echoing it verbatim is correct.
    write_block(block.header, &out_data)
}

// ---------------------------------------------------------------------------
// Command: add a gear object to the selected clip. Everything is validated and
// applied as one undo step by the host.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn add_gear(ptr: i32, len: i32) -> i64 {
    let Some(block) = parse_block(ptr, len) else {
        return error_block("malformed input block");
    };
    let Some(clip_id) = json_first_array_string(block.header, "selection") else {
        return error_block("select a clip before running Add Gear");
    };
    let teeth = property_number(block.header, "teeth", 12.0)
        .round()
        .clamp(3.0, 200.0);
    // Object ids are assigned by the host when the object is created, so one call cannot
    // set properties on the new object; the teeth property lives on the object itself and
    // the inspector edits it there. The command's own teeth property names the object.
    let commands = format!(
        "[{{\"command\":\"scene.add_object_3d\",\"params\":{{\"clip_id\":\"{clip_id}\",\"kind\":\"zoidcraft.gear/gear\",\"name\":\"Gear ({teeth} teeth)\"}}}}]"
    );
    write_block(&format!("{{\"commands\":{commands}}}"), &[])
}

// ---------------------------------------------------------------------------
// Importer: `.gear` files are tiny text specs, one `key = value` pair per line.
// The project takes the spec's `name` and one video track per `track` line;
// the file itself is registered as a misc asset, so `${asset0}` demonstrably works.
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn import_gear(ptr: i32, len: i32) -> i64 {
    let Some(block) = parse_block(ptr, len) else {
        return error_block("malformed input block");
    };
    let text = String::from_utf8_lossy(block.data);
    let mut project_name = String::new();
    let mut tracks = 0usize;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "name" => project_name = value.trim().to_owned(),
            "track" => tracks += 1,
            _ => {}
        }
    }
    if project_name.is_empty() {
        return error_block("the .gear file has no `name = ...` line");
    }
    let escaped = project_name.replace('\\', "\\\\").replace('"', "\\\"");
    let mut commands = format!(
        "[{{\"command\":\"project.set_name\",\"params\":{{\"name\":\"{escaped}\"}}}}"
    );
    for _ in 0..tracks.min(8) {
        commands.push_str(",{\"command\":\"timeline.add_video_track\",\"params\":{}}");
    }
    commands.push(']');
    let file_len = block.data.len();
    let name = json_string(block.header, "name").unwrap_or_else(|| "spec.gear".to_owned());
    let escaped_name = name.replace('\\', "\\\\").replace('"', "\\\"");
    let header = format!(
        "{{\"commands\":{commands},\"assets\":[{{\"length\":{file_len},\"name\":\"{escaped_name}\",\"kind\":\"misc\"}}]}}"
    );
    write_block(&header, block.data)
}
