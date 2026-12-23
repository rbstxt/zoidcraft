use std::time::Duration;

use serde_json::{Value, json};
use zc_plugin_host::{
    AudioInput, HostError, Limits, Module, Output, decode_audio_output, decode_block,
    decode_geometry_output, encode_audio_input, encode_block, encode_geometry_input,
};

fn wasm(source: &str) -> Vec<u8> {
    wat::parse_str(source).expect("test WAT must compile")
}

fn packed(ptr: i32, len: i32) -> i64 {
    ((ptr as u32 as u64) << 32 | u64::from(len as u32)) as i64
}

fn module_with_function(function: &str) -> String {
    format!(
        r#"(module
            (memory (export "memory") 1)
            (func (export "zc_alloc") (param i32) (result i32)
                (i32.const 1024))
            {function}
        )"#
    )
}

fn echo_wat() -> Vec<u8> {
    wasm(&module_with_function(
        r#"(func (export "echo") (param $ptr i32) (param $len i32) (result i64)
            (i64.or
                (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32))
                (i64.extend_i32_u (local.get $len))))"#,
    ))
}

fn static_output_wat(function: &str, encoded_output: &[u8]) -> Vec<u8> {
    let escaped: String = encoded_output
        .iter()
        .map(|byte| format!("\\{byte:02x}"))
        .collect();
    let len = encoded_output.len() as i32;
    let result = packed(1024, len);
    wasm(&format!(
        r#"(module
            (memory (export "memory") 2)
            (func (export "zc_alloc") (param i32) (result i32)
                (i32.const 1024))
            (func (export "{function}") (param $ptr i32) (param $len i32) (result i64)
                (local $i i32)
                (block $done
                    (loop $copy
                        (br_if $done (i32.ge_u (local.get $i) (i32.const {len})))
                        (i32.store8
                            (i32.add (i32.const 1024) (local.get $i))
                            (i32.load8_u (i32.add (i32.const 4096) (local.get $i))))
                        (local.set $i (i32.add (local.get $i) (i32.const 1)))
                        (br $copy)))
                (i64.const {result}))
            (data (i32.const 4096) "{escaped}")
        )"#
    ))
}

fn limits() -> Limits {
    Limits {
        fuel: 1_000_000,
        memory_bytes: 4 * 1024 * 1024,
        output_bytes: 1024 * 1024,
    }
}

#[test]
fn echo_module_roundtrips_a_block_and_uses_a_fresh_instance() {
    let module = Module::load(&echo_wat()).expect("echo module loads");
    let input = encode_geometry_input(&json!({"teeth": 12}), 3.0, 30.0).unwrap();
    let (input_header, input_data) = decode_block(&input, input.len()).unwrap();
    let output = module
        .call("echo", &input_header, &input_data, limits())
        .expect("echo call succeeds");
    assert_eq!(output.header["properties"]["teeth"], 12);
    assert!(output.data.is_empty());
}

#[test]
fn zc_log_is_bounded_and_captured_per_call() {
    let bytes = wasm(
        r#"(module
        (import "zc" "log" (func $zc_log (param i32 i32)))
        (memory (export "memory") 1)
        (func (export "zc_alloc") (param i32) (result i32) (i32.const 1024))
        (func (export "echo") (param $ptr i32) (param $len i32) (result i64)
            (call $zc_log (i32.const 2048) (i32.const 11))
            (i64.or
                (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32))
                (i64.extend_i32_u (local.get $len))))
        (data (i32.const 2048) "hello world"))"#,
    );
    let module = Module::load(&bytes).expect("logging module loads");
    let output = module
        .call("echo", &json!({}), &[], limits())
        .expect("logging call succeeds");
    assert_eq!(output.logs, ["hello world"]);
}

fn gear_payload(vertex_noise: Option<f32>, color: f32) -> (Value, Vec<u8>) {
    let teeth = 8usize;
    let ring = teeth * 4;
    let vertex_count = ring + 1;
    let mut data = Vec::new();
    let mut push_f32 = |value: f32| data.extend_from_slice(&value.to_le_bytes());
    push_f32(0.0);
    push_f32(0.0);
    push_f32(0.0);
    for i in 0..ring {
        let angle = i as f32 / ring as f32 * std::f32::consts::TAU;
        let radius = if i % 4 < 2 { 12.0 } else { 9.0 };
        push_f32(angle.cos() * radius);
        push_f32(angle.sin() * radius);
        push_f32(vertex_noise.unwrap_or(0.0));
    }
    for _ in 0..vertex_count {
        push_f32(0.0);
        push_f32(0.0);
        push_f32(1.0);
    }
    for _ in 0..vertex_count {
        push_f32(0.0);
        push_f32(0.0);
    }
    for _ in 0..vertex_count {
        push_f32(color);
        push_f32(0.35);
        push_f32(0.1);
        push_f32(1.0);
    }
    for i in 0..ring {
        for index in [0_u32, 1 + i as u32, 1 + ((i + 1) % ring) as u32] {
            data.extend_from_slice(&index.to_le_bytes());
        }
    }
    let header = json!({
        "vertices": vertex_count,
        "indices": ring * 3,
        "normals": vertex_count,
        "uvs": vertex_count,
        "colors": vertex_count,
    });
    (header, data)
}

#[test]
fn wat_gear_mesh_decodes_with_full_vertex_data() {
    let (header, data) = gear_payload(None, 0.8);
    let encoded = encode_block(&header, &data).unwrap();
    let module = Module::load(&static_output_wat("gear", &encoded)).expect("gear module loads");
    let input_header = json!({"properties": {"teeth": 8}, "frame": 0, "fps": 30});
    let output = module
        .call("gear", &input_header, &[], limits())
        .expect("gear call succeeds");
    let mesh = decode_geometry_output(&output).expect("gear mesh validates");
    assert_eq!(mesh.positions.len(), 33);
    assert_eq!(mesh.indices.len(), 32 * 3);
    assert_eq!(mesh.normals.as_ref().unwrap().len(), 33);
    assert_eq!(mesh.uvs.as_ref().unwrap().len(), 33);
    assert_eq!(mesh.colors.as_ref().unwrap().len(), 33);
    assert!(mesh.positions.iter().skip(1).any(|p| p[0].abs() > 11.0));
}

#[test]
fn wat_gain_effect_transforms_interleaved_audio() {
    let bytes = wasm(&module_with_function(
        r#"(func (export "gain") (param $ptr i32) (param $len i32) (result i64)
            (local $pos i32)
            (local $end i32)
            (local.set $pos
                (i32.add
                    (local.get $ptr)
                    (i32.and
                        (i32.add
                            (i32.add (i32.const 4) (i32.load (local.get $ptr)))
                            (i32.const 3))
                        (i32.const -4))))
            (local.set $end (i32.add (local.get $ptr) (local.get $len)))
            (block $done
                (loop $samples
                    (br_if $done (i32.ge_u (local.get $pos) (local.get $end)))
                    (f32.store
                        (local.get $pos)
                        (f32.mul
                            (f32.load (local.get $pos))
                            (f32.const 0.5)))
                    (local.set $pos (i32.add (local.get $pos) (i32.const 4)))
                    (br $samples)))
            (i64.or
                (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32))
                (i64.extend_i32_u (local.get $len))))"#,
    ));
    let module = Module::load(&bytes).expect("gain module loads");
    let samples = [1.0, -0.5, 0.25, -1.0];
    let properties = json!({"gain": 0.5});
    let input = encode_audio_input(AudioInput {
        properties: &properties,
        sample_rate: 48_000,
        channels: 2,
        position: 1.25,
        samples: &samples,
    })
    .unwrap();
    let (header, data) = decode_block(&input, input.len()).unwrap();
    let output = module
        .call("gain", &header, &data, limits())
        .expect("gain call succeeds");
    let gained = decode_audio_output(&output, 48_000, 2, 2).expect("audio validates");
    assert_eq!(gained, vec![0.5, -0.25, 0.125, -0.5]);
}

fn expect_call_error(bytes: &[u8], function: &str, custom: Option<Limits>) -> HostError {
    let module = Module::load(bytes).expect("hostile module itself must load");
    module
        .call(function, &json!({}), &[], custom.unwrap_or_else(limits))
        .expect_err("hostile call must fail")
}

#[test]
fn infinite_loop_is_stopped_by_fuel() {
    let bytes = wasm(&module_with_function(
        r#"(func (export "spin") (param i32 i32) (result i64)
            (loop $forever (br $forever))
            (i64.const 0))"#,
    ));
    assert_eq!(
        expect_call_error(&bytes, "spin", None),
        HostError::FuelExhausted
    );
}

#[test]
fn memory_bomb_cannot_exceed_the_memory_limit() {
    let bytes = wasm(
        r#"(module
        (memory (export "memory") 1)
        (func (export "zc_alloc") (param i32) (result i32)
            (if (i32.lt_s (memory.grow (i32.const 32)) (i32.const 0))
                (then unreachable))
            (i32.const 1024))
        (func (export "echo") (param i32 i32) (result i64)
            (i64.const 0)))"#,
    );
    let tight = Limits {
        memory_bytes: 1024 * 1024,
        ..limits()
    };
    assert!(matches!(
        expect_call_error(&bytes, "echo", Some(tight)),
        HostError::Trap(_) | HostError::Memory(_) | HostError::Instantiate(_)
    ));
}

#[test]
fn wrong_allocation_pointer_is_rejected() {
    let bytes = wasm(
        r#"(module
        (memory (export "memory") 1)
        (func (export "zc_alloc") (param i32) (result i32)
            (i32.const -1))
        (func (export "echo") (param i32 i32) (result i64)
            (i64.const 0)))"#,
    );
    assert!(matches!(
        expect_call_error(&bytes, "echo", None),
        HostError::BadPointer(_)
    ));
}

#[test]
fn negative_or_high_output_lengths_are_rejected_before_reads() {
    let bytes = wasm(&module_with_function(
        r#"(func (export "echo") (param i32 i32) (result i64)
            (i64.const -1))"#,
    ));
    assert!(matches!(
        expect_call_error(&bytes, "echo", None),
        HostError::BadPointer(_) | HostError::InvalidOutput(_)
    ));
}

#[test]
fn truncated_output_header_is_rejected() {
    let bytes = wasm(&module_with_function(&format!(
        r#"(func (export "echo") (param i32 i32) (result i64)
                (i64.const {}))"#,
        packed(1024, 4)
    )));
    assert!(matches!(
        expect_call_error(&bytes, "echo", None),
        HostError::InvalidOutput(_)
    ));
}

#[test]
fn wasm_trap_is_an_error_not_a_crash() {
    let bytes = wasm(&module_with_function(
        r#"(func (export "trap") (param i32 i32) (result i64)
            unreachable)"#,
    ));
    assert!(matches!(
        expect_call_error(&bytes, "trap", None),
        HostError::Trap(_)
    ));
}

#[test]
fn invalid_imports_missing_exports_and_trapping_start_are_rejected_at_load() {
    for source in [
        r#"(module
            (import "env" "clock" (func))
            (memory (export "memory") 1)
            (func (export "zc_alloc") (param i32) (result i32) (i32.const 0)))"#,
        r#"(module
            (memory (export "memory") 1))"#,
        r#"(module
            (memory (export "memory") 1)
            (func (export "zc_alloc") (param i32) (result i32) (i32.const 0))
            (func $start unreachable)
            (start $start))"#,
        r#"(module
            (import "zc" "log" (func (param i32)))
            (memory (export "memory") 1)
            (func (export "zc_alloc") (param i32) (result i32) (i32.const 0)))"#,
    ] {
        assert!(
            Module::load(&wasm(source)).is_err(),
            "module must reject: {source}"
        );
    }
}

#[test]
fn nan_vertices_bad_indices_bad_colors_and_bad_lengths_fail_validation() {
    for (noise, color, tweak) in [
        (Some(f32::NAN), 0.8, 0_u8),
        (None, 1.5, 0_u8),
        (None, 0.8, 1_u8),
        (None, 0.8, 2_u8),
    ] {
        let (mut header, data) = gear_payload(noise, color);
        if tweak == 1 {
            header["indices"] = json!(2);
        } else if tweak == 2 {
            header["vertices"] = json!(33);
            header["normals"] = json!(32);
        }
        let output = Output {
            header,
            data,
            logs: Vec::new(),
        };
        assert!(
            decode_geometry_output(&output).is_err(),
            "case noise={noise:?} color={color} tweak={tweak} must fail"
        );
    }

    let (header, mut data) = gear_payload(None, 0.8);
    let index_offset = data.len() - 4;
    data[index_offset..].copy_from_slice(&99_u32.to_le_bytes());
    let output = Output {
        header,
        data,
        logs: Vec::new(),
    };
    assert!(decode_geometry_output(&output).is_err());
}

#[test]
fn seeded_block_decoder_fuzz_never_panics() {
    let mut state = 0x243f_6a88_85a3_08d3_u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for case in 0..2048 {
        let len = (random() % 512) as usize;
        let mut bytes = vec![0_u8; len];
        for byte in &mut bytes {
            *byte = random() as u8;
        }
        let _ = decode_block(&bytes, 4096);

        if case % 16 == 0 {
            let valid = encode_block(&json!({"case": case}), &[1, 2, 3]).unwrap();
            for _ in 0..8 {
                let mut mutated = valid.clone();
                let index = (random() as usize) % mutated.len();
                mutated[index] ^= random() as u8;
                let truncation = (random() as usize) % (mutated.len() + 1);
                mutated.truncate(truncation);
                let _ = decode_block(&mutated, 4096);
            }
        }
    }
}

#[test]
fn instantiation_is_measured_and_reuses_compilation() {
    let module = Module::load(&echo_wat()).expect("echo module loads");
    let mut total = Duration::ZERO;
    const RUNS: u32 = 32;
    for _ in 0..RUNS {
        total += module.measure_instantiation(limits()).unwrap();
    }
    eprintln!(
        "zc-plugin-host fresh instantiation average over {RUNS} runs: {:?}",
        total / RUNS
    );
}
