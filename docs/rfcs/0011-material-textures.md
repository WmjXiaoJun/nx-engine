# RFC-0011: Scene material image textures (PBR maps)

- Status: accepted, implemented (2026-12-20)
- Relates to: [RFC-0010](0010-gltf-textures.md), [RFC-0007](0007-materials-and-primitives.md),
  [DIGITAL_TWIN](../design/DIGITAL_TWIN.md)

## 1. Goal

RFC-0010 made glTF-owned textures render. Digital twins also need **scene materials** to reference
standalone image files directly (a deck plate, a warning sign, a telemetry screen, a floor plan,
equipment catalog textures) without wrapping them in a glTF model. This increment adds five optional
image-path fields to `Material`, with validation, schema-aware `set`, real renderer support, Studio
editing, prompt/mock support and a digital-twin demo update.

## 2. Data (additive, optional)

`Material` keeps all existing fields and gains:

```json
"materials": {
  "telemetry_board": {
    "base_color": [1.0, 1.0, 1.0, 1.0],
    "metallic": 0.0,
    "roughness": 0.45,
    "emissive": [1.0, 1.0, 1.0],
    "base_color_texture": "assets/textures/nx/twin_telemetry_screen.png",
    "emissive_texture": "assets/textures/nx/twin_telemetry_screen.png"
  }
}
```

Fields (all `Option<String>`, default `None`, omitted when None):

| field | color space | channel semantics / use |
|---|---|---|
| `base_color_texture` | sRGB | multiplied by `base_color` |
| `metallic_roughness_texture` | linear | G=roughness, B=metallic (two-channel images read R=roughness/G=metallic, Bevy convention) |
| `normal_texture` | linear | tangent-space normal map; needs mesh tangents |
| `occlusion_texture` | linear | R = ambient occlusion |
| `emissive_texture` | sRGB | multiplied by `emissive` (zero emissive factor → no emitted light) |

- **Path rules** (`is_valid_texture_path`, `MAX_TEXTURE_PATH_BYTES = 240`): non-empty, ≤240 bytes,
  `assets/` prefix, forward slashes only, no backslash/colon/leading slash, no empty/`.`/`..`
  segments, extension `.png`, `.jpg` or `.jpeg` (case-insensitive). Invalid → **`E013`**
  (`error_code::ASSET`) at `materials.<id>.<field>`.
- `pattern` + `base_color_texture` are mutually exclusive (both occupy the base-colour texture slot):
  final validation reports **`E008`** at `materials.<id>.base_color_texture` (same E008 for the
  conflict regardless of which field was edited last; removing either resolves it).
- Path syntax valid but file missing/corrupt is a **renderer preflight error** naming material, field
  and path (like model files); `nx_scene::validate` stays pure data validation.
- Old scenes serialize and round-trip unchanged.

## 3. Commands / set

- `set materials.<id>.<field> = "assets/textures/x.png"` sets/replaces; `null` clears.
- Missing/false scalar fields can be created via `set` (`OptionalScalar`), existing `pattern`/`unlit`
  and `set_material` semantics untouched. `set materials = {...}` can also replace the whole map.
- Invalid path final validation rolls back with `E013`; pattern+base_color_texture conflict rolls
  back with `E008`; errors carry material field path and op attribution as usual.
- Strict JSON typing applies (`null` allowed; non-string → `C_DESERIALIZE`).

## 4. Renderer

- Add direct `image` dependency (`png` + `jpeg`) and resolve texture paths relative to process cwd,
  with the same workspace-root fallback used by glTF assets.
- Preflight `validate_material_textures(scene)` decodes every referenced file before building the
  app (material id + field + path in error).
- `nx_material_to_bevy` loads each set texture into a Bevy `Image`:
  - baseColor/emissive: `Rgba8UnormSrgb`; normal/metallicRoughness/occlusion: `Rgba8Unorm`;
  - `ImageSampler::linear()`;
  - fills `base_color_texture`, `metallic_roughness_texture`, `normal_map_texture`,
    `occlusion_texture`, `emissive_texture` on `StandardMaterial`, in addition to the existing
    scalar factors / `pattern` / `unlit` mappings.
- If any material uses `normal_texture`, built-in primitive meshes get `generate_tangents()` once
  before spawn (normal-map support for cube/sphere/plane/new primitives; best effort).
- Precedence: a valid scene has at most one of pattern/base_color_texture; texture wins only if both
  are present in unvalidated/internal use.

## 5. Studio / prompt / mock / demo

- Studio material editor adds five text inputs (`#material-base-color-texture`,
  `#material-metallic-roughness-texture`, `#material-normal-texture`,
  `#material-occlusion-texture`, `#material-emissive-texture`); empty clears with `null`, non-empty
  sets the field path; values prefilled from the selected material. ReadMaterialForm emits per-field
  `set` ops only on change. New-material creation can keep the existing fields (textures editable
  after creation).
- LLM system prompt + apply schema document these fields, path rules, E013/E008, color-space
  expectations, `set`/`null` usage and the emissive multiplication rule.
- Node mock validates paths and pattern/base_texture conflict, supports set/subpath/null, and smoke
  tests cover valid/invalid/rollback paths.
- Demo: a procedural `tools/generate-twin-textures.mjs` writes standalone PNG files under
  `assets/textures/nx/` (telemetry screen, deck panel, etc.). `digital-twin-showcase` uses at least
  one external scene-material texture (base_color and/or emissive) so the real screenshot differences
  are visible; screenshots/contact sheet are re-baked.
- Public `nx_material_to_bevy` tests cover texture loading + all five slots and pattern conflict rules.

## 6. Limits / future

- No sampler parameters, KHR_texture_transform, UV2+, float images, alphaMode/transparency,
  texture arrays, compression, mipmap generation or hot reload. Textures are still loaded in full
  at render time (no DDC). Asset manifest/search UI remains future (the five fields use the same
  `assets/...` path convention as glTF).
- Normal maps require tangents; primitives get best-effort generated tangents; glTF meshes use
  imported/generated tangents as in RFC-0010.

## 7. Verification expectations

- nx_scene: path matrix (valid/invalid extensions, traversal, 240-byte boundary), E013 paths,
  pattern conflict E008, round-trip/omission, old scenes unchanged.
- nx_commands: set/clear/subpath creation, strict types, conflict rollback, path attribution,
  undo/redo/whole-map round-trip.
- Renderer CPU tests: material textures load and wire all five slots, sRGB/linear formats,
  pattern/base precedence, preflight missing-file error; GPU test with a scene-material texture.
- Studio mock smoke + browser/model E2E regression; prompt schema tests.
