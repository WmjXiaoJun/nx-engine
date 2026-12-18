# RFC-0007: Richer primitives, procedural material patterns & unlit

- Status: accepted (P2-2 first increment)
- Date: 2026-12-18
- Relates to: [DESIGN_V4](../design/DESIGN_V4.md) §3.2 (rendering), [RFC-0002](0002-command-transactions.md) (`set`/`set_material`), [RFC-0006](0006-runtime-preview.md) (runtime preview)

## 1. Goal & non-goals

The P2-1 renderer could only draw `cube`, `sphere`, `plane` with flat PBR colours
(`base_color`, `metallic`, `roughness`, `emissive`). P2-2 starts by making scenes look
substantially richer **without an external asset pipeline**:

- four more primitives (`cylinder`, `cone`, `torus`, `capsule`);
- **procedural colour patterns** on materials (checker / stripes / grid / dots), generated in
  the engine at render time;
- an `unlit` material flag for flat/neon/graphic looks.

It is not a texture-file/glTF asset pipeline, not UV authoring, not image generation, and not
post-processing/IBL/2D/VFX. Those remain planned P2-2+ work.

## 2. Scene schema (additive, optional)

`Primitive` enum gains `cylinder`, `cone`, `torus`, `capsule`. All are about 1 unit and are
scaled by the entity transform:

| primitive | Bevy mesh (approx. dimensions) |
|---|---|
| `cylinder` | radius 0.5, height 1 (upright, Y) |
| `cone` | base radius 0.5, height 1 |
| `torus` | XZ plane, outer Ø 1 (tube Ø 0.25) |
| `capsule` | Y axis, radius 0.25, total height 1 incl. caps |

`Material` gains:

```json
"pattern": {
  "kind": "checker",
  "color_a": [0.9, 0.7, 0.2, 1.0],
  "color_b": [0.1, 0.4, 0.6, 1.0],
  "scale": 8
},
"unlit": true
```

- `pattern` is optional; absent → no texture (old slabs/JSON unchanged).
- `kind` (required when `pattern` exists): `checker | stripes | grid | dots`.
- `color_a` / `color_b`: RGBA floats in `[0, 1]` (alpha is stored; current materials render
  opaque). Defaults: light cream / dark ink (see `Pattern::default()`).
- `scale`: integer `2..=64`, default `8` — number of pattern cells per UV axis.
- `unlit` defaults to `false`; `true` maps to `StandardMaterial::unlit` (colours/patterns are not
  lit by lights; shadows/lighting no longer shade it).

Validation (error code `E008`, paths exact, batch rolled back as usual):
`materials.<id>.pattern.color_a[i]`, `.color_b[i]` finite ∈ [0,1];
`materials.<id>.pattern.scale` ∈ 2..=64. Unknown kinds/fields are parse errors (`E000` or
`C_DESERIALIZE` for a `set` value). Pattern is skipped when serializing if absent; `unlit: false`
is omitted (backwards-compatible round-trip).

## 3. Rendering semantics

- **Pattern texture**: generated on the CPU as 256×256 RGBA8 sRGB, `Image` with linear sampler,
  attached as `StandardMaterial.base_color_texture`. No files, no asset server; one 256 KiB
  texture per patterned material per render app.
- Semantics: `checker` = alternating square cells (top-left cell is `color_a`); `stripes` =
  vertical bands alternating along U; `grid` = `color_a` field with thin `color_b` lines (with
  light anti-aliasing); `dots` = `color_a` field with a `color_b` dot at each cell centre
  (radius ≈ 0.30 cell, anti-aliased). The texture is multiplied by `base_color` as usual; use
  `base_color: [1,1,1,1]` for exact pattern colours.
- **Unlit**: `StandardMaterial.unlit = true`.
- Pure function `nx_bevy_render::pattern_rgba(pattern, resolution) -> Vec<u8>` is public and
  covered by CPU tests.
- Existing `cube/sphere/plane` and non-pattern/non-unlit materials render byte-identically to
  P2-1. The orbit sequence (16 frames) also hashes identically; runtime preview is unaffected.
- Limitations: single 256² texture with no mipmaps (distant patterns may shimmer), one texture
  per material (no dedup), no texture transform, grid/dots are procedural only; UV seams can
  appear with odd checker scales on wrapped meshes (cylinder/torus); capsule poles pinch. Cone
  uses Bevy's polar UV (a grid appears as rings + spokes — visible in the demo, intentional).
  `MeshRenderer.cast_shadow` is still not consumed by the renderer (pre-existing).

## 4. Authoring / commands

- `nx_scene` is the single source of truth; `spawn` / `set entities.<id>.mesh.primitive` accept
  the new primitive names.
- Schema-aware `set` supports:
  - `materials.<id>.pattern` (whole object or `null`; missing pattern is materialised from
    defaults for sub-paths), and sub-paths `pattern.kind`, `pattern.color_a` (whole/array
    elements), `pattern.color_b`, `pattern.scale`;
  - `materials.<id>.unlit` (bool);
  - whole `materials.<id>` replacement remains available.
- `set_material` typed op gains optional `pattern` (replace pattern; omitted = leave; clearing is
  done with `set materials.<id>.pattern = null`), and optional `unlit` (bool).
- `set` paths still cannot create new map entries; new materials are added by replacing the
  whole `materials` map (tracked as an open Known Issue: explicit `add_material` op).
- The Studio prompt lists the new primitive names and `pattern`/`unlit` fields for the LLM.

## 5. Studio controls

- Scene panel "Add" gains `+ 圆柱 / + 圆锥 / + 圆环 / + 胶囊`; entity inspector primitive select
  offers all 7 primitives; duplicate/delete keep working.
- Material tab adds a **PATTERN / UNLIT** block: enable/remove, kind, RGBA ×4 for both colours,
  scale 2..64, unlit checkbox; applies through `set materials.<id>.pattern`/`.unlit` plus
  `set_material` for base fields. New-material form also accepts pattern/unlit. E008 errors are
  shown inline/面板/状态区 and the batch rolls back.
- The Node mock mirrors the schema/operations for offline UI work; it still does not render
  (images are static demos), so real visuals require the Rust server.

## 6. Demo & acceptance

- `demos/scenes/pattern-gallery.json`: 960×540, 12 entities / 7 materials — checker floor, coral
  striped torus + cylinder, teal grid cone, violet/gold dots capsule, pink/cyan unlit neon cube,
  chrome sphere, charcoal plinth. Render: `out/visual_check/pattern-gallery.png` (also
  `docs/nx/screenshots/pattern-gallery.png`).
- Acceptance: CPU pattern tests; 2 ignored GPU tests (orbit sequence + pattern gallery) run
  locally; old-scene pixel-equality regression; Node mock smoke; real backend Studio walkthrough
  (pattern edit, unlit toggle, new primitive spawn/switch/duplicate/delete, E008 rollback); all
  existing tests stay green.
