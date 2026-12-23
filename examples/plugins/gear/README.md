# Gear — an API-1 module plugin example

One small Rust module (`rust/src/lib.rs`, no dependencies) implements all four module
contribution kinds of the ZoidCraft plugin API:

| Contribution | Function | What it does |
|---|---|---|
| `geometry` | `gear` | Extruded gear mesh with animatable teeth, radius and thickness. |
| `audio` | `gain` | Multiplies every audio sample by the gain property. |
| `commands` | `add_gear` | Adds a gear object to the selected clip as one undo step. |
| `importers` | `import_gear` | Reads `.gear` text files (`name = ...`) and applies them to the project. |

## Building

You need a stable Rust toolchain with the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
cd rust
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/zc_plugin_gear.wasm ../main.wasm
```

The folder then is a complete plugin: `plugin.json` plus `main.wasm`. Copy it into the
plugins folder of ZoidCraft (or zip it as `gear.zcplugin`) and enable it in the plugin list.

## How it works

The host writes one input block into module memory at the address `zc_alloc` returns and
calls the contribution function with `(ptr, len)`. A block is a little-endian `u32` JSON
header length, the header JSON, zero padding to a multiple of 4 bytes, then raw binary data
(mesh data, interleaved `f32` audio, or file bytes for importers). The function writes its
output block in the same layout anywhere in memory and returns `(ptr << 32) | len` packed
into an `i64`. Every call runs in a fresh instance, so memory never has to be freed.

Because the plugin has no dependencies it parses the few header values it needs with the
small string helpers at the top of `lib.rs`; a real plugin will want `serde_json` instead.
The workspace tests re-implement the same contributions in WebAssembly text format, so no
compiled binary is committed to the repository.
