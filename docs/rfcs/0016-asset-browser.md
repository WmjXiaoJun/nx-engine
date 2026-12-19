# RFC 0016 — Studio asset browser (`/api/assets`, `/api/asset-file`)

- Status: implemented in this iteration (P2-4, P0-C first slice)
- Date: 2026-12-20
- Related: `docs/design/TALOS_ANALYSIS_AND_PLAN.md` (§5 P0-C), RFC 0004
  (Studio API), RFC 0014 (MCP bridge)

## 1. Context

The Talos study named the asset browser as the first missing editor capability
after the MCP bridge. NX editors previously had to type asset paths by hand.
This slice adds a read-only inventory and a Studio `资产` tab that can insert
assets through the normal apply transaction.

## 2. Server API (read-only)

- `GET /api/assets` — scans `<engine_root>/assets/**` for models (`.glb`,
  `.gltf`) and textures (`.png`, `.jpg`, `.jpeg`, `.webp`), depth ≤ 16, cap
  2000 entries. Response:

  ```json
  {
    "root": "assets",
    "counts": {"models": 31, "textures": 269, "total": 300},
    "assets": [
      {"path": "assets/models/nx/facility/north_booster_hall.glb", "kind": "model",
       "bytes": 454168, "is_nx": true, "file_name": "north_booster_hall.glb",
       "nodes": 592, "meshes": 37, "materials": 27},
      {"path": "assets/textures/nx/facility/hud_unit_a.png", "kind": "texture",
       "bytes": 225378, "is_nx": true, "width": 512, "height": 288}
    ]
  }
  ```

  Assets under `assets/**/nx/**` are sorted first. File bytes are not returned
  here. Texture dimensions are read with `image::image_dimensions`; GLB counts
  come from the JSON chunk (`.gltf` is parsed directly). Counts for the current
  tree: **300 assets (31 models / 269 textures), 30 NX assets**.

- `GET /api/asset-file?path=assets/...` — returns the raw bytes with `image/png`,
  `image/jpeg`, `image/webp` or `model/gltf-binary` for thumbnails/previews.
  Security: path must be a percent-decoded, engine-relative `assets/...` path
  with no empty/`.`/`..` segments; it is canonicalized and must stay under
  `<engine_root>/assets`; only allowed extensions are served. (A traversal
  attempt was rejected in the live check.)
- No upload, rename, delete or write endpoints; no auth changes. Studio remains
  loopback-only. The Node mock does not implement these endpoints yet — its
  asset tab reports "unavailable" with a retry action, and existing mock smoke
  is unaffected.

## 3. Studio UI

- New fourth Scene-panel tab **`资产`** (`data-scene-tab="assets"`), lazy
  `GET /api/assets` on first open (retry + error hint on failure).
- Toolbar: search box (path/file), kind filter (all/model/texture), **仅 NX 资产**
  checkbox (on by default → 30 NX cards), refresh. Cards show a 112×72 lazy
  thumbnail via `/api/asset-file` for textures, or a `GLB` tile for models;
  file name, full path, dimensions or node/mesh counts, size, and actions.
- Model action: **设为 `<selectedEntity>` 的模型** → `set
  entities.<id>.model = {path, cast_shadow: true}`.
- Texture action: slot select (`base_color_texture`, `emissive_texture`,
  `normal_texture`, `metallic_roughness_texture`, `occlusion_texture`) +
  **应用到 `<selectedMaterial>`** → `set materials.<id>.<slot> = path`.
  (Selecting a base-colour slot on a pattern material returns the normal
  E008 conflict error from the server.)
- All writes go through `applySceneOps` (`POST /api/apply` with revision +
  generation CAS, validation, render/diff, undo). "复制路径" copies the
  engine-relative reference. Up to 120 cards are shown; search narrows.
- CSS: `.asset-toolbar`, `.asset-list`, `.asset-card`, `.asset-thumb`, etc. in
  `apps/studio/style.css`.

## 4. MCP

`nx-mcp` adds **`nx_list_assets`** (GET `/api/assets`) so external agents can
discover the same inventory; writing an asset still uses `nx_apply`.
`nx-mcp` now exposes 15 tools.

## 5. Verification

- `cargo test -q -p nx_studio_server --lib` — **133/133** (unchanged; new code
  path exercised live below).
- Live server check: `/api/assets` → total 300, models 31, textures 269, nx 30;
  `/api/asset-file` for `hud_unit_a.png` → 200, `image/png`, 225,378 bytes;
  `../README.md` traversal rejected.
- New real Chrome CDP E2E: `crates/nx_studio_server/scripts/browser-assets-e2e.mjs`
  → **14/14** against a fresh real backend + orbit scene:
  - asset tab opens; count line and ~30 NX-only cards; first card
    `north_booster_hall.glb` with 592 nodes; texture thumbnail decoded;
  - search `hud_unit_a` → 1 card; `应用到 ground` → `/api/apply` writes
    `materials.ground.base_color_texture`; After image; **UI undo clears it**;
  - search `north_booster_hall` → 1 model card; apply to `hero_cube` → writes
    `entities.hero_cube.model.path`; After image; **UI undo removes it**;
  - no uncaught JS exceptions / console errors.
  - Screenshot: `docs/nx/screenshots/studio-assets-browser.png`; evidence under
    `out/studio/verify/assets-e2e/`.
- Legacy Studio browser E2E updated for the fourth tab and rerun:
  **58/58**; Node mock smoke **332/332**.
- `nx_mcp` tests rerun (15-tool catalogue).

## 6. Limits / next

- Read-only listing; no uploads, drag-drop, preview-3D, texture slot validation
  UX beyond the existing apply errors, no shared library, no delete/rename.
- The asset list scans every file on each request (300 files now; fine). No
  index/cache/thumbnail generation yet; browser downloads full PNGs and scales.
- No Node-mock `/api/assets`; no MCP asset-write helpers; no thumbnail for GLB.
- Next editor steps remain Sequencer/camera shots, viewport picking/gizmo,
  workspace/projects, jobs/evidence (plan §5 P1).
