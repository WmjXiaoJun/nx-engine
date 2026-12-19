# RFC-0009: glTF / GLB model assets for entities (P2-2, first asset increment)

- Status: accepted, implemented (P2-2, 2026-12-19)
- Relates to: [DESIGN_V4](../design/DESIGN_V4.md) §3.3, [DIGITAL_TWIN](../design/DIGITAL_TWIN.md),
  [RFC-0007](0007-materials-and-primitives.md) (primitive meshes + material schema)

## 1. Goal and positioning

Digital-twin scenes need imported equipment, buildings, production lines and city assets; games need
imported props and characters. The current `mesh.primitive` path can only draw built-in primitives.
This increment adds **the first real asset pipeline slice**: one entity can reference one **glTF 2.0
or binary GLB** file, rendered with its mesh hierarchy and PBR factors.

Digital-twin-first means the schema stays declarative JSON, paths are portable and safe, and the
renderer remains deterministic/headless. Games get the same asset mechanism for free.

Out of scope for this increment: glTF textures/images, normal/ORM/emissive maps, skinning, morph
targets, glTF animation clips, sparse//Draco/KTX2/meshopt compression, external buffers outside the
same directory layout, asset browser upload UI, hot reload, DDC. They remain follow-up work.

## 2. Scene data (additive, backward compatible)

`Entity` gets an optional `model` field. The existing `mesh` + `primitive` path is unchanged.

```json
"entities": {
  "pump_station": {
    "transform": {"translation": [0, 0, 0], "scale": [1, 1, 1]},
    "model": {
      "path": "assets/models/nx/pump_station.glb",
      "material": "steel",
      "cast_shadow": true
    }
  }
}
```

- `Entity.model: Option<ModelRenderer>`, omitted when `None`.
- `ModelRenderer`:
  - `path: String` — required. Project-relative **asset path**:
    - non-empty, max 240 bytes; forward-slash only; no backslash, colon, leading slash or drive;
    - starts with `assets/`; no empty, `.` or `..` segments;
    - ends with `.glb` or `.gltf` (case-insensitive).
    - Path syntax is validated by `nx_scene` (`E013`); file existence/parse is checked by the renderer
      at load time (it returns an error naming the entity and path).
  - `material: Option<String>` — optional scene-material override. When present it must reference an
    existing `materials.<id>` (`E004` otherwise). When omitted, each glTF primitive uses its glTF
    PBR factors.
  - `cast_shadow: bool` — default `true`; omitted in JSON when true (same convention as
    `mesh.cast_shadow`). Accepted now; shadow-caster enforcement follows the same existing
    primitive limitation.
- An entity may have both `mesh` (primitive) and `model`; both render. In practice a model entity only
  uses `model`. `hidden` skips the model as well. `Entity.transform` is the parent transform of the
  imported glTF scene (unit scale is scene units; glTF metres map 1:1 to scene units).

### Validation (`E013`, `error_code::ASSET`)

- Invalid `model.path` → `E013` at `entities.<id>.model.path`, with a hint showing the allowed form.
- Unknown `model.material` → existing `E004` at `entities.<id>.model.material`.
- Strict JSON typing/unknown fields are inherited (`deny_unknown_fields`): e.g.
  `model: []`, wrong field types, unknown fields → `E000` on import / `C_DESERIALIZE` via `set`.

## 3. Commands (`nx_commands`, schema-aware `set`)

- `set entities.<id>.model = {path, material?, cast_shadow?}` replaces/creates the whole model object;
  `null` removes it (and the key is omitted from serialized JSON).
- Sub-paths: `entities.<id>.model.path`, `.material` (value or `null` to clear), `.cast_shadow`.
  If `model` is absent, a sub-path materializes `{path: "", cast_shadow: true}` first; final validation
  reports `E013` at `.path` until a valid path is set (same atomic-rollback/op-attribution rules as
  animator).
- `spawn` accepts an `entity.model` object through the Entity schema. No new typed op.

## 4. Renderer (`nx_bevy_render`)

- Before building the headless app, every visible `entity.model.path` is imported with the `gltf`
  crate (relative to the process current directory — run from `engine/`). Missing/invalid files
  return `Err("entity `<id>` failed to load model asset `<path>`: ...")` before a screenshot is
  accepted. Sequence renders fail without leaving partial frames.
- Import the glTF **default scene**; flatten node world transforms; spawn every triangle primitive
  as a child of the owning nx entity, so the entity's transform remains the single scene-level
  transform (and animation/motion moves the whole model).
- Vertex data: `POSITION` required; `NORMAL` used when present (missing normals computed by Bevy);
  `TEXCOORD_0` used when present; `indices` converted to u32 when present. `Strip` / fan / line
  primitives are skipped in this increment.
- Material:
  - If `model.material` is set, all primitives use that scene material (including existing pattern /
    unlit behaviour).
  - Otherwise map glTF PBR factors (`baseColorFactor`, `metallicFactor`, `roughnessFactor`,
    `emissiveFactor`) into `StandardMaterial`. glTF textures/maps are ignored in this increment
    (factors still render).
- Determinism: the same file and transforms render the same pixels; helper functions for loading
  and conversion are unit-tested without GPU where possible. GPU test is `#[ignore]` by default,
  matches the existing render-test policy.
- Import path root currently is `assets/...` relative to cwd. There is no server-side asset manifest
  or DDC yet; a 404/parse error is a render failure, not a scene apply mutation.

## 5. Studio / mock / LLM / demo

- Studio entity editor adds a **MODEL** block (always available for an entity):
  - `path` text input (`#model-path`, `name="model-path"`), `material` select (glTF default or scene
    material id) (`#model-material`), `cast_shadow` checkbox (`#model-cast-shadow`).
  - Applying with a non-empty path sends one whole-object `set entities.<id>.model = {...}` (or
    `null` when cleared); empty path removes an existing model. No new op.
  - `entityType` treats entities with `model` as mesh-type (label `model` if no primitive).
- Studio server prompt + `apply` schema document `Entity.model`, path rules, `E013`, material
  override and set usage; the current scene summary lists model entities.
- Node mock mirrors `E013` validation, `model` object/sub-path set, `material` reference and
  `null` removal (no renderer, so it validates/stores only). Smoke tests cover the model field.
- Demo: `demos/scenes/digital-twin-showcase.json` + generated
  `assets/models/nx/twin_pump_station.glb` (procedural multi-part equipment model) with a
  digital-twin lighting/stage; docs screenshots/contact sheet.
- Digital-twin direction/roadmap is documented in [DIGITAL_TWIN](../design/DIGITAL_TWIN.md);
  README headline becomes "AI rendering engine for digital twins & games".

## 6. Verification expectations

- `nx_scene`: path acceptance/rejection matrix, material ref, strict JSON, round-trip defaults.
- `nx_commands`: whole model/null/sub-paths/material clearing, default materialization, E013
  rollback/attribution, spawn with model, old scene round-trip.
- `nx_bevy_render`: load existing small glTF/GLB assets (e.g. `assets/models/cube/cube.gltf`,
  `assets/models/GltfPrimitives/gltf_primitives.glb`) and a generated twin GLB; real GPU render
  screenshot; missing asset error; no regression on existing primitives/patterns.
- `nx_studio_server`: prompt includes model fields and schema test; mock smoke updated.
- Browser E2E (optional but desired): edit `#model-path` on the digital-twin demo, apply, see rev/state
  and screenshot.

## 7. Future (not this increment)

Textures/maps, glTF animations, Draco/KTX2, asset manifest/listing/search UI, upload/import CLI,
reload/cache, USD/OBJ/FBX/IFC/point-cloud adapters, world coordinate/georeferencing, telemetry
bindings and dashboard overlays — the latter are the core of the digital-twin roadmap.
