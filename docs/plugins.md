# ZoidCraft plugins (API 1)

A plugin adds things to ZoidCraft without changing the application. It is a folder, or the same folder zipped as
`name.zcplugin`. Zoidium plugins are JavaScript and are not supported; the importer for declarative shader packs stays and
produces the same installed plugin as this format.

Two levels, and a plugin may use both:

1. **Data contributions** need no code: effects, presets, themes, fonts, templates, expression functions, macro commands.
2. **Modules** are sandboxed WebAssembly for what data cannot describe: geometry, project-editing commands, importers, audio.

## Manifest: `plugin.json`

```json
{
  "format": "zoidcraft-plugin",
  "api": 1,
  "id": "acme.starter",
  "name": "Starter",
  "version": "1.0.0",
  "author": "Acme",
  "description": "One line for the plugin list.",
  "license": "MIT",
  "modules": { "main": "main.wasm" },
  "contributes": {
    "effects":   [{ "id": "glow", "name": "Soft Glow", "category": "Stylize", "shader": "glow.glsl", "properties": [] }],
    "presets":   [{ "id": "lower", "name": "Lower Third", "kind": "clip", "file": "lower.json" }],
    "themes":    [{ "id": "dusk", "name": "Dusk", "file": "dusk.json" }],
    "fonts":     [{ "id": "inter", "name": "Inter", "file": "Inter.ttf" }],
    "templates": [{ "id": "intro", "name": "Intro", "file": "intro.zcraft" }],
    "functions": [{ "name": "bounce", "params": ["t", "height"], "body": "abs(sin(t * PI)) * height" }],
    "commands":  [{ "id": "stagger", "name": "Stagger Clips", "properties": [], "run": { "module": "main", "function": "stagger" } }],
    "geometry":  [{ "id": "gear", "name": "Gear", "properties": [], "run": { "module": "main", "function": "gear" } }],
    "importers": [{ "id": "lottie", "name": "Lottie", "extensions": ["json"], "run": { "module": "main", "function": "import" } }],
    "audio":     [{ "id": "crush", "name": "Bit Crush", "properties": [], "run": { "module": "main", "function": "crush" } }]
  }
}
```

- `id` is lower-case letters, digits, `-` and one or more `.`-separated parts. The full id of a contribution is `plugin-id/contribution-id`;
  projects store only that id, the plugin version and the property values.
- Unknown keys under `contributes` are kept in the "skipped" list with a reason and never stop the rest from loading.
  An unknown `api` stops the plugin with a clear message.
- One broken contribution is skipped with a reason. The others still load.

## Properties

Every contribution with `properties` uses one schema, so the inspector, keyframes, expressions, undo and presets work the
same way as for built-in objects:

```json
{ "id": "teeth", "name": "Teeth", "type": "number", "default": 12, "min": 3, "max": 200, "step": 1, "animated": true, "group": "Shape", "help": "Shown as the tooltip." }
```

`type` is `number`, `vector2`, `vector3`, `color`, `boolean`, `choice` (with `options`), `text`, `gradient`, `curve`, `asset` or `layer`.
Values outside the range are clamped, wrong types fall back to the default.

## Data contributions

- **presets**: `kind` is `clip`, `effects`, `shape`, `text`, `particles`, `material`, `easing` or `export`. They appear in the picker of that kind,
  marked with the plugin name. Today only `clip` (the media library, next to the built-in starter presets) and `effects` (the effect picker,
  applied as an editable effect stack in one undo step) have a picker; the file of an `effects` preset is effect preset JSON in the same shape
  shader pack group presets use, the file of a `clip` preset is `{ "kind": "<clip kind>", "name": "...", "properties": { ... } }` with clip
  property values. The other six kinds have no picker in ZoidCraft yet, so they stay inactive and the plugin's card says why instead of
  loading them silently.
- **themes** appear in the Color profile dropdown of the settings next to the built-in profiles and "My themes". The file is a
  Zoidium theme file (`{ "version": 1, "theme": { ... } }`). Selecting one works like selecting a user theme; disabling the plugin
  removes it and falls back to a built-in profile. Themes are read-only mirrors — duplicating one in the Theme Editor copies it
  into "My themes".
- **templates** appear under "Plugin templates" in the Assets tab, marked with the plugin name. The file is a `.zcraft` project
  archive; opening a template loads it as a new unsaved project after the usual unsaved-changes confirmation.
- **fonts** are usable everywhere a font is referenced: the text font picker lists them without touching the disk, and rendering,
  export and reopened projects resolve them by contribution id (`plugin/font-id`), font name or file name even when the project never
  embedded a copy. Choosing one in the picker still embeds it into the project so the project stays portable.
- **functions**: written in the normal expression language, available to every expression as `name(...)`. They can call built-in
  functions and functions of the same plugin that appear before them, so recursion cannot be written.
- **commands** can also be a macro: `"run": { "steps": "steps.json" }`, an array of editor commands in the JSON form that
  `zoidcraft-cli control` accepts. `"${name}"` is replaced by the property of that name, `"${selection}"` by the selected clip ids.

## Modules

Modules run in an interpreter with no access to files, network, clock, randomness or the rest of the application. The same input
always gives the same output, so results can be cached and exports match the preview.

A module exports `memory`, `zc_alloc(len: i32) -> i32` and its functions as `(ptr: i32, len: i32) -> i64`. The result is
`(ptr << 32) | len` of an output block in module memory. The only import offered is `zc.log(ptr: i32, len: i32)`.
A new instance is created for every call, so no state can leak from one call into the next.

Input and output are a block: `u32` little-endian length of a JSON header, the header, padding to 4 bytes, then raw binary data.
The header may be `{ "error": "message" }`, which is shown to the user.

| Kind | Input header | Input data | Output header | Output data |
|---|---|---|---|---|
| command | `properties`, `frame`, `fps`, `selection`, `project` | none | `commands` | none |
| geometry | `properties`, `frame`, `fps` | none | `vertices`, `indices`, `normals`, `uvs`, `colors` | `f32` positions, optional normals, UVs, colors, then `u32` indices |
| importer | `name` | file bytes | `commands`, `assets` | asset bytes, in order |
| audio | `properties`, `sampleRate`, `channels`, `frames`, `position` | interleaved `f32` | same layout | interleaved `f32` of the same length |

- All commands of one call are validated first and then applied as a single undo step. If one fails, nothing changes.
- Limits per call: a fuel budget, 256 MiB memory, 64 MiB output, 4 million vertices. Reaching one is an error of that contribution, never of the application.
- Geometry is called again only if its property values change, or on every frame if it sets `"usesTime": true`.
- An audio function gets blocks of a fixed length and must not depend on the block position, except through `position`.

## Missing plugins

A project opens without the plugin. Its objects and effects stay in the project with all values, are drawn as nothing, and are listed
in one notice with the plugin name. Installing the plugin brings them back.

## Where the code lives

- `crates/zc-plugin`: manifest, validation, installation, registry. No GUI, no execution.
- `crates/zc-plugin-host`: runs modules (`wasmi`), checks limits, encodes and decodes blocks. It knows nothing about projects.
- `crates/zc-session`: macro and module commands, one undo step.
- `crates/zc-render`, `crates/zc-audio`: call geometry and audio through a trait object given to them by the application.
- `examples/plugins/`: small plugins that the tests install and run.
