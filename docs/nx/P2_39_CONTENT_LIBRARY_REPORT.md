# P2-39 Report — 内容库 / Content tab: read-only scenes / projects / assets library

> **Follow-up:** P2-40 adds the 资源库 / Library tab (texture thumbnails/big
> previews, model metadata cards, 24-per-page); all 37 E2Es pass. See
> `P2_40_LIBRARY_TAB_REPORT.md` and RFC 0052.

- Date: 2026-12-21
- Baseline: P2-38 code `4469ed4` / docs `3156bfd` (Rust 573 / 5 ignored; server
  147; MCP 10; 35 Studio E2Es 517 checks; mock 332; CI run `50776637943` 5/5)
- Following the reference screenshot's Content/Library area: adds a **内容库 /
  Content** drawer tab combining `/api/scenes` (8), `/api/projects` (saved) and
  `/api/assets` (300) with sub-tabs, search, asset-kind filter, stats, refresh,
  and working 加载场景 / 打开项目 actions. Read-only; assets metadata only; not
  a shared/cloud library.
- Studio-only (`apps/studio/**`); no server/schema change.
- Goal round 17/20.

## 1. Result

![内容库 / Content: 场景 8 / 项目 1 / 资产 300, 场景列表, Orbit Showcase 当前, 搜索/筛选/刷新](screenshots/studio-content-library-scenes.png)

![内容库资产子标签: 只读元数据行、类型筛选与搜索](screenshots/studio-content-library-assets.png)

- New drawer tab **内容库 / Content** + statusbar `内容`; panel `zone-content`
  (`#content-body`, `#content-meta`), index 10; Profiler renumbered 11; placed
  after Activity / before Profiler.
- `loadContent(force)` parallel GETs `/api/scenes` + `/api/projects` +
  `/api/assets`; state `contentTab/contentQuery/contentAssetKind/contentScenes/
  contentProjects/contentAssets/contentAttempted/contentLoading/contentLoaded/
  contentError`; loading/error/retry UI; `↻ 刷新` re-fetches.
- `renderContent()`: stats `[data-content-stat]` scenes/projects/assets/
  revision + `#content-meta`; honest read-only note; sub-tabs
  `[data-content-tab]` 场景/项目/资产; search `#content-search`; asset-kind
  select `#content-kind`; count `#content-count` `显示 X / 匹配 Y / 共 Z`;
  `.content-item[data-content-kind/path]` rows; `#content-empty`; asset limit
  note `#content-limit-note`.
- 场景: current file → `.is-current`/`当前`/`重新加载`; others `加载场景` →
  `openBuiltinScene` (new session/reload). 项目: `打开项目` →
  `openSavedProject` (new session/reload); current path detection. 资产:
  metadata rows (kind/NX/size/mesh/node/material hints, path, `只读`), no
  action; first 100 of matches shown (300 total).
- E2E `browser-content-library-e2e.mjs` (4157 / CDP 9373, seeded project then
  removed it): **13/13** — stats == API counts/meta/note; 8 scenes + current
  Orbit Showcase + count; scene search/clear; seeded project row/action; 300
  assets first 100 + kind select/model filter + north_booster search;
  加载场景 reload → new scene + 当前; 打开项目 reload → project state + 当前;
  refresh keeps subtab/current; no JS/console errors.
- 36 Studio E2Es **530 checks** green (35 prior + 13 content; 517+13); mock 332;
  Rust unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Content Library E2E | **13/13** |
| Prior 35 Studio E2Es (editor…activity, layout, shell, assets, legacy, picker) | 517 checks green (unchanged) |
| **36 Studio real-Chrome E2Es total** | **530 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50780545167` (commit `94a7fca`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/content-library-e2e/` (result JSON, scenes/assets
screenshots).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="content"` 内容库 / Content tab +
  statusbar `内容`; `zone-content` panel; Profiler index 11.
- `apps/studio/app.js`: els `contentBody`/`contentMeta`; content state fields;
  `loadContent`, `renderContent`; `setDrawerTab`/`renderAll` hooks.
- `apps/studio/style.css`: `.content-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-content-library-e2e.mjs`.
- Docs/screenshots: RFC 0051, this report, README/USER_GUIDE/plan/demos README,
  P2_38 follow-up; `studio-content-library-scenes.png`,
  `studio-content-library-assets.png`.

## 4. Still NOT implemented (honest)

- Read-only: no upload/import/new project/delete/rename in this tab (existing
  project modal still handles rename/delete); no asset preview/thumbnail/model
  read/insert; only `/api/assets` metadata rows; client-side search/filter;
  no server pagination/sort/favorites/recent/tags/multi-select; assets first 100
  matches shown, scenes/projects cap 500; not a Talos shared/cloud/buckets cache.
- 加载场景/打开项目 start a new session/reload (existing handlers); no extra
  dirty prompt from this tab; refresh re-fetches all three APIs.
- Reference UI still missing: separate Library / Animator tabs; Profiler is
  client `api()` timings only; Jobs is a client localStorage journal; no
  per-step undo labels/jump/Diff; checkpoints session-scoped; Activity is
  in-memory/client-derived; hierarchy/parent-child, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track
  management, F-curves, autokey, live animation evaluation, live 60 fps
  viewport/frame streaming, project assets/thumbnails, keymap expansion; P2-2
  legacy browser E2Es not re-run.
