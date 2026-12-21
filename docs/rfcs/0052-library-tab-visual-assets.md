# RFC 0052 — 资源库 / Library tab: visual texture previews + model metadata cards

- Status: implemented (P2-40, reference-aligned Library area; read-only visual
  browser, not a shared/cloud asset library)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator).
  Related: RFC 0051 (Content Library metadata list), P2-40 report.
- Studio-only (`apps/studio/**`); no server/schema change. Reuses existing
  `GET /api/assets` and `GET /api/asset-file?path=…`.

## 1. Tab / data

- New drawer tab `data-drawer-tab="library"` label **资源库 / Library**, statusbar
  `资源`, panel `zone-library` (`#library-title`, `#library-meta`,
  `#library-body`), index 11; Profiler renumbered 12. Placed after Content and
  before Profiler. `setDrawerTab` accepts `library`; `renderAll` re-renders it
  while active.
- `state`: `libraryAssets`, `libraryAttempted`, `libraryLoading`,
  `libraryLoaded`, `libraryError`, `libraryKind` (default **texture**),
  `libraryQuery`, `libraryPage` (0-based), `librarySelected` (path).
- `loadLibrary(force)` GETs `/api/assets` via `api()`; loading / error / retry
  UI (`#library-loading`, `#library-error`, `#library-retry`); `↻ 刷新`
  (`#library-refresh`) forces a re-read, preserves kind/page and the selected
  asset if still present.

## 2. Rendering

- Stats `[data-library-stat]`: `textures`, `models`, `total`; `#library-meta` =
  `贴图 T · 模型 M · 素材 N` (orbit: 269 / 31 / 300). Honest note: local
  `/api/assets` read-only visual browser; textures via `/api/asset-file`
  thumbnails + large preview; models metadata only (no GLB thumbnail / 3D
  preview); no upload/import/edit/delete; not a Talos shared/cloud cache;
  client pagination 24 per page.
- Kind tabs `[data-library-kind]` 全部 N / 贴图 T / 模型 M (`role=tab`,
  `aria-selected`); search `#library-search` matches file_name/path; both reset
  `libraryPage=0`. Refresh button; count `#library-count` `显示 X / 匹配 Y /
  共 Z`.
- Pager: `#library-prev` / `#library-next` (`‹ 上一页` / `下一页 ›`, disabled at
  ends), `#library-page` `第 P / T 页 · 每页 24`. `T` = max(1,
  ceil(filtered/24)); page clamped. Filter+search are client-side over loaded
  assets.
- Grid `#library-grid`: `.library-card[data-library-kind][data-library-path]
  [data-library-title]` `<button>` with `aria-pressed` and `.is-selected`.
  - texture: `.library-thumb` `<img loading=lazy src="/api/asset-file?path=…">`
    inside `.library-thumb-wrap`, name + `TEXTURE · KB`; broken images get
    `.is-broken` (no crash).
  - model: `◈` placeholder in `.library-thumb-wrap` (no image), name +
    `MODEL · KB`.
  - clicking a card sets `librarySelected` and re-renders.
- Preview aside `#library-preview` (sticky right, 260px) + `.library-main` flex
  row with the grid:
  - none: `#library-preview-empty` hint.
  - texture: `#library-preview-title`, `#library-preview-kind`, decoded big
    `#library-preview-image` (`/api/asset-file?path=…`), meta line
    (`kind · NX|built-in · KB · meshes/nodes/materials if present`),
    `#library-preview-path`.
  - model: title/kind + `#library-preview-model` with `◈` and text
    `模型不在此预览（无 GLB 缩略图 / 3D 预览）`, meta/path; **no**
    `#library-preview-image`.
- Empty result: `#library-empty` `没有匹配的资源…`.
- CSS `.library-*` in `style.css`.

## 3. Verification

- New real-Chrome `browser-library-tab-e2e.mjs` (fresh orbit; **4156 / CDP
  9374**): **16/16**:
  - stats == API counts (269 textures / 31 models / 300), meta, default 贴图;
    honest note;
  - default page 24 texture cards, count `显示 24 / 匹配 269 / 共 300`, pager
    `第 1 / 12 页 · 每页 24`, prev disabled;
  - first thumbnail uses `/api/asset-file` and decodes (naturalWidth > 0);
  - click texture → selected state + big preview image decoded, same
    title/path/kind;
  - 下一页 changes cards (24, first path differs, prev enabled); 上一页 returns
    page 1 same card;
  - search `gauge_dial` → 1 card, `显示 1 / 匹配 1 / 共 300`, single page,
    buttons disabled; click → preview is gauge_dial and decoded;
  - 模型 tab: 24 model cards, `显示 24 / 匹配 31 / 共 300`, `第 1 / 2 页`, no
    thumbnail images; click → metadata-only preview (`无 GLB 缩略图 / 3D 预览`,
    kind model, meshes/nodes metadata, no image);
  - 全部 tab: `第 1 / 13 页`, count `显示 24 / 匹配 300 / 共 300`, selected
    model preview retained; refresh keeps 全部/page 1/preview/counts;
  - no-match search: empty hint, `显示 0 / 匹配 0 / 共 300`, `第 1 / 1 页`;
    clear restores;
  - no JS/console errors.
- Regressions: **37 Studio real-Chrome E2Es (546 checks)** all green — 36 prior
  suites (530 checks) + library 16; mock 332. Rust unchanged **573 passed / 5
  ignored** (server 147; MCP 10).
- Screenshots: `docs/nx/screenshots/studio-library-texture-preview.png`,
  `studio-library-model-preview.png`.

## 4. Honest gaps

- Read-only: no upload/import/rename/delete/tag/favorite; no cloud/shared
  library/buckets; no drag-to-scene/insert; no copy-path action.
- Textures are shown from `/api/asset-file`; large preview is the original
  image decoded in an `<img>` (no zoom/pan/checkerboard/UV/size-fill mode);
  thumbnails are CSS `object-fit: cover` crops; broken images just dim.
- Models have **no thumbnail / 3D preview** — metadata-only cards; no GLB
  geometry/material inspection; no per-mesh collapse; asset metadata only.
- Search/kind filters/pagination are client-side over loaded `/api/assets`; page
  size fixed at 24; no server paging/sort; no virtualized list; all cards in
  the current page load their thumbnails (lazy where supported).
- Refresh re-fetches all assets; selected asset retained only if still present;
  page resets to 0 on kind/search changes (not on refresh).
- Reference UI still missing: separate Animator tab; Profiler is client `api()`
  timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity is in-memory/client-
  derived; hierarchy/parent-child, vertex/edge snapping, true ring occlusion,
  crossfade/frame-accurate shot playback, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project thumbnails, keymap expansion; P2-2 legacy browser E2Es not re-run.
