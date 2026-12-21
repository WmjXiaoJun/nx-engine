# RFC 0051 — 内容库 / Content tab: read-only scenes / projects / assets library

- Status: implemented (P2-39, reference-aligned Content/Library area; read-only,
  no upload/import/edit)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator).
  Related: RFC 0046 (Jobs), RFC 0048 (History), RFC 0050 (Activity), P2-39
  report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Tab / panel

- New drawer tab `data-drawer-tab="content"` label **内容库 / Content**, statusbar
  `内容`, panel `zone-content` (`#content-title`, `#content-meta`,
  `#content-body`), index 10; Profiler renumbered 11. Placed after Activity and
  before Profiler. `setDrawerTab` accepts `content`; `renderAll` re-renders it
  while active.
- `state`: `contentTab` (`scenes`|`projects`|`assets`, default scenes),
  `contentQuery`, `contentAssetKind` (`all`), `contentScenes`,
  `contentProjects`, `contentAssets`, `contentAttempted`, `contentLoading`,
  `contentLoaded`, `contentError`.
- `loadContent(force=false)` fetches in parallel
  `GET /api/scenes`, `/api/projects`, `/api/assets` via `api()` (so Profiler
  samples them); sets arrays/loaded or error; loading/error/retry state shown in
  `#content-body` (`#content-loading`, `#content-error`, `#content-retry`);
  `↻ 刷新` (`#content-refresh`) calls `loadContent(true)` and re-reads all three.

## 2. Contents

- Stats `[data-content-stat]`: `scenes`, `projects`, `assets`, `revision`;
  `#content-meta` = `场景 N · 项目 M · 资产 K`. Summary note (honest): read-only
  GET APIs; scenes can 加载场景, projects can 打开项目 (both start a new
  session/reload); assets show metadata only (no model/image read, no
  upload/import/edit/delete); not a Talos shared/cloud cache/thumbnail browser.
- Sub-tabs `[data-content-tab]` 场景 N / 项目 M / 资产 K (`role=tab`,
  `aria-selected`); switching clears `contentQuery`. Search `#content-search`
  filters the active sub-tab by title/file/name/path/kind (client-side over the
  loaded lists; spaces trimmed, case-insensitive). Count line `#content-count` =
  `显示 X / 匹配 Y / 共 Z`. Empty state `#content-empty` (no match vs no
  projects/no content).
- 场景: `.content-item[data-content-kind="scene"][data-content-path]
  [data-content-title]`; title, file/entities/materials/KB; current scene (file
  == last segment of `scene_summary.id`) gets `.is-current` + `当前` badge and
  `重新加载` action; others `加载场景` → `openBuiltinScene(item.path, button)` (new
  session, reload). All built-in scenes listed (no 500 cap reached; cap 500).
- 项目: `.content-item[data-content-kind="project"][data-content-path]
  [data-content-title]`; name, title, `projects/<file>`, entities/materials/KB;
  current detection `scene_summary.id` == path / `projects/<file>` /
  `projects/<name>.json`; `打开项目` → `openSavedProject(item.name, button)`
  (new session, reload). Rename/delete remain in the existing 项目 modal.
- 资产: `.content-item[data-content-kind="asset"][data-asset-kind]
  [data-content-path]`; file_name, kind/NX|built-in/KB/(meshes/nodes/materials
  when present), path, `只读` badge; **no action button**. Kind select
  `#content-kind` = 全部类型 + unique kinds from data (e.g. model/material/…);
  `state.contentAssetKind`; search matches file_name/path/kind. First **100**
  matching assets rendered with `#content-limit-note` when truncated (e.g.
  `仅显示前 100 条（匹配 300 条）…`); scenes/projects cap 500.
- CSS `.content-*` in `style.css`.

## 3. Verification

- New real-Chrome `browser-content-library-e2e.mjs` (fresh orbit, seeded
  `POST /api/save-project {name:"content-lib-e2e"}` then cleaned up; **4157 /
  CDP 9373**): **13/13**:
  - loads stats == API counts (8 scenes, 1 project, 300 assets), revision 0,
    meta text; honest note;
  - default scenes: all 8 listed, Orbit Showcase `.is-current`/当前/重新加载,
    count line; scene search `Animation` filters + count; clear restores 8;
  - projects: seeded row name/path/title/meta + 打开项目;
  - assets: 300 total, first 100 shown, count `显示 100 / 匹配 300 / 共 300`,
    kind select includes model; model filter → all model + count matches API;
    search `north_booster` → 1 row `north_booster_hall.glb` with model/只读
    metadata and no action;
  - 加载场景: selected built-in scene loads after reload (scene-name == title,
    `/api/state.scene_summary.id` matches file) and Content marks it 当前;
  - 打开项目: seeded project opens after reload (`scene_summary.id` includes
    name, scene-name == project title) and Content marks it 当前;
  - refresh keeps active project sub-tab/current marker and counts;
  - no JS/console errors.
- Regressions: **36 Studio real-Chrome E2Es (530 checks)** all green — prior 35
  suites (517 checks) unchanged + content-library 13; mock 332. Rust unchanged
  **573 passed / 5 ignored** (server 147; MCP 10).
- Screenshots: `docs/nx/screenshots/studio-content-library-scenes.png`,
  `studio-content-library-assets.png`.

## 4. Honest gaps

- Read-only library only: no upload / import / new project / delete / rename
  (except existing project modal), no asset model or image preview/thumbnails,
  no opening an asset or inserting it into the scene; assets show only list
  metadata from `/api/assets`.
- Client-side search/filter over loaded lists; no server pagination/sorting;
  assets only first 100 of matches rendered, scenes/projects cap 500; no
  multi-select; no favorites/recent/tags; no true shared/cloud cache/buckets
  (Talos library.* domain not implemented).
- Reopening the current scene/project always starts a new session and reloads;
  no dirty-change prompt added by this tab (existing modal behavior); seeded
  projects only exist after save-project; refresh re-fetches all three APIs
  (no caching between refreshes beyond the in-memory loaded lists).
- Reference UI still missing: separate Library / Animator tabs; Profiler is
  client `api()` timings only; Jobs is a client localStorage journal; no
  per-step undo labels/jump/Diff; checkpoints session-scoped; Activity is
  in-memory/clientside; hierarchy/parent-child, vertex/edge snapping, true ring
  occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, keymap expansion; P2-2 legacy browser
  E2Es not re-run.
