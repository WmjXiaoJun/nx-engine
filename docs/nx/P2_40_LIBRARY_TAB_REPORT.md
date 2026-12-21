# P2-40 Report — 资源库 / Library tab: visual texture previews + model metadata cards

> **Follow-up:** P2-41 adds the final reference tab — 动画 / Animator (clip
> overview, keyframe lanes, playhead, Sequencer bridge); all 38 E2Es pass. See
> `P2_41_ANIMATOR_TAB_REPORT.md` and RFC 0053.

- Date: 2026-12-21
- Baseline: P2-39 code `94a7fca` / docs `9e24d65` (Rust 573 / 5 ignored; server
  147; MCP 10; 36 Studio E2Es 530 checks; mock 332; CI run `50780545167` 5/5)
- Following the reference screenshot's Library area: adds a **资源库 / Library**
  drawer tab — a read-only visual asset library over `/api/assets`: 269 texture
  cards with real `/api/asset-file` thumbnails + large click-to-preview, 31
  model metadata cards (explicitly no GLB/3D preview), search, kind tabs,
  24-per-page client pagination, refresh. Complements the metadata-list
  Content Library.
- Studio-only (`apps/studio/**`); no server/schema change.
- Goal round 18/20.

## 1. Result

![资源库 / Library: 贴图 269 / 模型 31 / 素材 300, 贴图缩略图网格, 搜索/类型/分页, 右侧 gauge_dial 大图预览](screenshots/studio-library-texture-preview.png)

![资源库模型预览：无 GLB 缩略图/3D 预览，仅元数据卡片](screenshots/studio-library-model-preview.png)

- New drawer tab **资源库 / Library** + statusbar `资源`; panel `zone-library`
  (`#library-body`, `#library-meta`), index 11; Profiler renumbered 12; after
  Content / before Profiler.
- `loadLibrary(force)` GETs `/api/assets`; state `libraryAssets/Attempted/
  Loading/Loaded/Error`, `libraryKind` (default texture), `libraryQuery`,
  `libraryPage`, `librarySelected`; loading/error/retry; `↻ 刷新`.
- `renderLibrary()`: stats `[data-library-stat]` textures/models/total +
  `#library-meta`; read-only note; kind tabs `[data-library-kind]`
  all/texture/model; `#library-search`; `#library-prev`/`#library-next` +
  `#library-page` `第 P / T 页 · 每页 24`; `#library-count` `显示 X / 匹配 Y /
  共 Z`; grid `#library-grid` `.library-card[data-library-kind/path/title]`
  (`aria-pressed`, `.is-selected`); texture `.library-thumb` images via
  `/api/asset-file?path=…`; model `◈` placeholder; preview `#library-preview`
  with `#library-preview-title/kind/path/meta`, decoded
  `#library-preview-image` for texture, `#library-preview-model` for model
  (`无 GLB 缩略图 / 3D 预览`), `#library-preview-empty` when none;
  `#library-empty` for no matches.
- E2E `browser-library-tab-e2e.mjs` (4156 / CDP 9374): **16/16** — counts/meta/
  note/default texture; 24 cards + pager + disabled prev; first thumbnail
  decoded; click texture → selected + decoded big preview; next/prev pages;
  gauge_dial search+preview; model tab 24/31, metadata-only preview; all tab
  13 pages, refresh retains selection; no-match empty; no JS/console errors.
- 37 Studio E2Es **546 checks** green (36 prior/530 + 16); mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Library tab E2E | **16/16** |
| Prior 36 Studio E2Es | 530 checks green (unchanged) |
| **37 Studio real-Chrome E2Es total** | **546 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50783921830` (commit `0ee2df2`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/library-tab-e2e/` (result JSON,
`library-texture-preview.png`, `library-model-preview.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="library"` 资源库 / Library tab +
  statusbar `资源`; `zone-library` panel; Profiler index 12.
- `apps/studio/app.js`: els `libraryBody`/`libraryMeta`; library state fields;
  `loadLibrary`, `renderLibrary`; `setDrawerTab`/`renderAll` hooks.
- `apps/studio/style.css`: `.library-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-library-tab-e2e.mjs`.
- Docs/screenshots: RFC 0052, this report, README/USER_GUIDE/plan/demos README,
  P2_39 follow-up; `studio-library-texture-preview.png`,
  `studio-library-model-preview.png`.

## 4. Still NOT implemented (honest)

- Read-only: no upload/import/rename/delete/tag/favorite/copy-path/drag-to-
  scene; no shared/cloud library/buckets. Textures are original `/api/asset-file`
  images decoded in `<img>` — no zoom/pan/checkerboard/UV; thumbnails are
  `object-fit: cover` crops; broken images dim. Models have **no thumbnail / 3D
  preview** (metadata only, no geometry/material inspection).
- Search/kind/page are client-side over loaded assets; page size fixed 24; no
  server paging/sort/virtualization; kind/search changes reset page to 0;
  refresh keeps selection only if still present.
- Reference UI still missing: separate Animator tab; Profiler is client `api()`
  timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity is in-memory/client-
  derived; hierarchy/parent-child, vertex/edge snapping, true ring occlusion,
  crossfade/frame-accurate shot playback, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project thumbnails, keymap expansion; P2-2 legacy browser E2Es not re-run.
