# RFC-0010: glTF material textures (P2-2, model-assets follow-up)

- Status: accepted, implemented (2026-12-19)
- Relates to: [RFC-0009](0009-model-assets.md), [DIGITAL_TWIN](../design/DIGITAL_TWIN.md),
  [P2_2_MODEL_ASSETS_REPORT](../nx/P2_2_MODEL_ASSETS_REPORT.md)

## 1. Goal

Turn imported glTF/GLB models from "geometry + PBR factors" into **textured PBR materials**:
`baseColorTexture`, `metallicRoughnessTexture`, `normalTexture`, `occlusionTexture` and
`emissiveTexture`. Digital twins often rely on baked/screen graphics, hazard labels, floor plans and
realistic surface maps; games use the exact same path. This is a renderer-only follow-up: no scene
JSON, command, prompt or mock schema change is required.

## 2. Loading

- `GltfAsset` now also stores decoded glTF images:
  `gltf::import_images(&document, asset_parent_dir, &buffers)`.
  This handles images embedded in GLB buffer views (PNG/JPEG) and external image URIs relative to
  the `.gltf` file. Missing/corrupt referenced images fail renderer preflight like missing buffers.
- Images are decoded to Bevy `Image` on demand:
  - 8-bit formats (`R8`, `R8G8`, `R8G8B8`, `R8G8B8A8`) and 16-bit formats are converted to RGBA8
    (16-bit high byte). Float image formats are skipped and the factor-only material remains.
  - sRGB maps use `TextureFormat::Rgba8UnormSrgb` (`baseColor`, `emissive`); linear maps use
    `TextureFormat::Rgba8Unorm` (`metallicRoughness`, `normal`, `occlusion`).
  - Textures are cached by `(image_index, srgb)` for the scene build, so multiple materials/primitives
    share decoded images and handles.
- `StandardMaterial` mapping (same channel layout as glTF/Bevy):
  - `baseColorTexture` -> `base_color_texture` + `base_color_channel`;
  - `metallicRoughnessTexture` -> `metallic_roughness_texture` (G=roughness, B=metallic);
  - `normalTexture` -> `normal_map_texture` + channel; `flip_normal_map_y` stays false;
  - `occlusionTexture` -> `occlusion_texture` (R);
  - `emissiveTexture` -> `emissive_texture` (sRGB) + `emissive` factor.
  - `tex_coord` 1 maps to `UvChannel::Uv1`; other values use `Uv0` (Bevy StandardMaterial supports
    UV0/UV1; UV2+ fall back to UV0 and are not fully supported).
- Vertex inputs: `TEXCOORD_0` and `TEXCOORD_1` are imported (`ATTRIBUTE_UV_0` / `ATTRIBUTE_UV_1`);
  `TANGENT` is imported when present. If a material has a normal map but the mesh has no tangents,
  the renderer tries `Mesh::generate_tangents()` from normals + UV0.

## 3. Demo and observability

- `tools/generate-twin-model.mjs` now embeds an original 128×128 PNG telemetry screen in the GLB
  and wires it as both baseColor and emissive texture on the status-screen material. The digital-twin
  screenshot visibly shows a dark teal UI with line chart and bars.
- Existing textured Bevy assets (`FlightHelmetLowPoly`, `PalmTree`) are used in CPU tests to verify
  all five texture slots and sRGB/linear formats; no network assets are downloaded.

## 4. Limits / not in this increment

- glTF sampler settings (filter/mipmap/wrap), KHR_texture_transform, texture atlas/swizzle remapping,
  UV2+, float image textures, alphaMode/alphaCutoff/transparency mapping and material variants.
- No standalone scene-material `base_color_texture` field / image asset UI yet (only textures owned
  by glTF/GLB models). No DDC/texture compression/hot reload/asset manifest.
- `cast_shadow` still accepted but unused; only triangle primitives are rendered; no skins/morphs/
  glTF animation.
- No mipmap generation: generated images are single-level (linear filtering), sufficient for this
  increment's tests/screens; large textured scenes may need mip chain later.

## 5. Verification expectations

- `nx_bevy_render --lib`: glTF image decode + texture slot wiring tests (base/normal/ORM/emissive),
  sRGB vs linear formats, twin GLB with embedded texture loads.
- Real GPU: existing twin showcase now shows texture (`before` vs pre-texture diff 3,315 px / bbox
  52×79 at the screen; removal of imported model 77,045 px / 14.86%); original orbit and pattern
  GPU tests stay green.
- Studio/browser E2E remains **18/18** (no schema/UI change; renderer refresh only).
- Digital-twin static image and 20-frame sequence re-baked with the textured GLB.
