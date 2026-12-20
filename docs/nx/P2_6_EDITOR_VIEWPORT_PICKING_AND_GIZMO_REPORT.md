# P2-6 Report — Editor viewport picking, world-axis Move gizmo, snapping, visibility toggle

> **Follow-up:** P2-7 restyles the whole Studio shell after the Talos 0.8.3
> editor guide (menubar/toolbar, full-height Outliner·Details right column,
> viewport-only drawer, full-width statusbar, reference palette). Picking/gizmo
> behaviour is unchanged and its E2E still passes 13/13. See
> `P2_7_TALOS_EDITOR_SHELL_AND_THEME_REPORT.md` and RFC 0019.

- Date: 2026-12-20
- Baseline: P2-5 code `0826210` / docs `ca6e6f9` (562 Rust passed / 5 ignored; CI
  run `50526687740` 5/5; assets+SIM E2E 18/18; legacy 58/58; mock 332)
- User direction: continue the **editor**, reference
  <https://docs.talosengine.ai/0.8/> carefully, implement as much as possible.
  The Talos 0.8.3 editor guide sections **Selection, Outliner and view state** /
  **Transform gizmos** / **Undo History** were re-fetched and used as the design
  reference (see RFC 0018). This is the first honest editor-interaction slice on
  NX's PNG viewport; it does **not** turn NX into a full Talos-equivalent editor.

## 1. What now works (real backend + real Chrome)

![Editor selection marker + X/Y/Z move gizmo](screenshots/studio-editor-gizmo.png)

1. **Click the rendered image to select** — CPU raycast through the active
   scene camera (`POST /api/pick`, normalized image coords). It removes the
   `object-fit: contain` letterbox so the click is the actual pixel. Orbit
   scene: click hero point → `hero_cube` selected (mesh, 5.12 m, 5 tested).
   Pump hall: hall click → `pump_hall` (model, tested 19; whole asset).
2. **World-axis Move gizmo** over the selected entity: ring + crosshair + id
   marker and red X / green Y / blue Z arrows (~78 px, perspective-correct,
   world axes). Gizmo updates for selection, after apply/undo, on resize; hidden
   for Node mock, runtime-frame view, playback and while busy.
3. **Drag-an-axis Move** with ghost preview and live Δ readout; **0.1 m grid
   snapping**, hold **Ctrl** to disable; **Esc** / pointer cancel cancels with no
   write. One drag = **one apply** (`set entities.<id>.transform.translation`),
   so Before/After/Diff, revision/generation CAS and **undo** all work; apply
   failure leaves the scene untouched. E2E: X drag took hero `[-0.2,0.8,0]` →
   `[1.0,0.8,0]` rev1, Y/Z unchanged; UI undo restored exactly.
4. **Outliner eye toggle** per entity row: applies
   `entities.<id>.hidden` (the field the renderer already honours); row is
   struck through, marker/gizmo disappears, CPU picking ignores hidden entities;
   undo makes it visible and pickable again. Unknown/hidden scene data remains
   valid; this is scene data (persisted, undoable), not a separate view state.
5. **MCP `nx_pick`** `{x, y, time_s?}` → nearest drawn entity; **20 tools** now.
6. Selection via outliner still works; duplicate/delete/name/transform editors
   from P1/P2 remain; the existing baked-preview bar and fixed-step SIM bar are
   untouched and clearly separate.

![After X-axis drag + apply, before undo](screenshots/studio-editor-gizmo-moved.png)

## 2. Server pick contract

`POST /api/pick`, strict `{x:0..1, y:0..1, time_s?:0..86400}` (no other fields).
Response `{hit, name, kind, distance, tested, time_s, x, y}` or `hit:null`.
Ray from active camera (fov/aspect, Euler YXZ, at `time_s`), skip hidden and
non-drawn (camera/light) entities; primitive AABBs; model assets use glTF/GLB
POSITION min/max × node world matrices with a per-path cache; nearest t wins.
**AABB/bounds-based**, not triangle-exact or per-submesh. Implemented in
`crates/nx_studio_server/src/pick.rs`, body parser in `body.rs`, route/handler in
`server.rs`; `glam`/`gltf` added to the server crate.

## 3. Studio implementation notes

- `.viewport-interact` overlay is sized to the contained image rect
  (`naturalWidth/Height` + stage rect); re-computed each redraw and every 120 ms
  so scrollbar/layout shifts after selection cannot desync clicks.
- JS mirrors the camera projection/quaternion for marker + gizmo; axis drag
  intersects pointer rays with a plane through the entity origin containing the
  axis and facing the camera; projects onto the axis for Δ (then snap).
- SVG generated with `createElementNS` (no untrusted innerHTML). Pointer capture;
  Escape/pointercancel/lostcapture cancel. Original viewport bars remain.
- Outliner row now `li.entity-li` with a sibling eye button (styled); entity row
  selection unchanged. Mock server/visibility: pick endpoint absent on Node mock,
  overlay is hidden there (mock smoke 332 unchanged).

## 4. Tests / evidence

| Check | Result |
|---|---|
| Rust 12-package suite | **566 passed / 0 failed / 5 ignored** (562 + 4 new) |
| `nx_studio_server --lib` | **140/140** (136 + 2 ray + 1 GLB bounds + 1 pick-body parser) |
| `nx_mcp` | **10/10** (catalogue 20 tools; play-proxy test also proxies `nx_pick`) |
| Real Chrome editor E2E (`browser-editor-e2e.mjs`) | **13/13** — marker; X/Y/Z handles; real click pick after outliner selection; X drag apply + After; 0.1 m snap; Y/Z unchanged; UI undo exact; eye hide writes `hidden=true`; hidden excluded from pick; undo restores visibility + pickability; no JS/console errors |
| Asset browser + SIM E2E regression | **18/18** |
| Legacy Studio E2E | **58/58** |
| Node mock smoke | **332/332** |
| Live hall pick | `POST /api/pick (0.5,0.5)` → `pump_hall` / `North Booster Pump Hall` / model / tested 19 |
| GPU tests | renderer unchanged; last green 4/4 at P2-4, not rerun |
| GitHub Actions `nx-ci` | run `50555671605` (commit `fc37b48`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/editor-e2e/` (result JSON, server logs,
screenshots); docs screenshots
`docs/nx/screenshots/studio-editor-gizmo.png`, `studio-editor-gizmo-moved.png`.
Other E2E regressions ran in `out/studio/verify/assets-editor-regress/`,
`legacy-editor-regress/`.

## 5. Honest gaps vs Talos editor (not "all implemented")

- Move only — **no Rotate/Scale gizmos**, axis planes, pivot, local/world toggle.
- **Single selection** only — no multi-select/box/lasso/group move.
- Entity-level **AABB** picking; hall is one entity; no submesh/surface/triangle
  picking, no ID-buffer/depth readback.
- No viewport camera orbit/pan; camera remains an entity edited in Scene panel.
- No workspace/project launcher, sequencer/camera shots, prefabs, folders/locks,
  editor preferences, Undo History UI beyond existing undo/redo buttons, or live
  60 fps viewport / frame streaming.
- Snap fixed 0.1 m; Ctrl temporarily off; no per-user snap setting.
- Apply still runs the normal full render/before-after bake (seconds), not an
  interactive drag at 60 fps.
- Talos' editor is a native egui app with full input/session/workspace/play
  pipelines; NX's is browser Studio + HTTP server. This slice adopts interaction
  semantics, not the full product surface.

## 6. Files changed

- `crates/nx_studio_server/src/{pick.rs(new),body.rs,server.rs,lib.rs}`,
  `Cargo.toml` (`glam`, `gltf`).
- `crates/nx_mcp/src/lib.rs` (+`nx_pick`, test, catalogue 20).
- `apps/studio/{index.html,app.js,style.css}` (overlay/gizmo/pick/eye).
- `crates/nx_studio_server/scripts/browser-editor-e2e.mjs` (new, 13 checks).
- Docs: RFC 0018, this report, README/USER_GUIDE/plan/demos README/MCP README
  and RFC 0014 updates; screenshots.
