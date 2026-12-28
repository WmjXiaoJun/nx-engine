# RFC 0058 — Project thumbnails: after.png snapshot at Save As, URL + lifecycle

- Status: implemented (P2-46; server + Studio)
- Date: 2026-12-28
- Related: P2-16 workspace projects, P2-19 rename, P2-24 recycle bin, P2-39
  Content Library; P2-46 report.
- Changes: `nx_studio_server::{state,server}` and `apps/studio/**`. No schema
  change to scenes/projects; thumbnail is a sidecar file.

## 1. Server storage & API

- **Save As** (`StudioState::save_project_file`, `POST /api/save-project`):
  after writing `projects/<name>.json`, copies the current rendered
  `out_dir/after.png` to **`projects/<name>.thumb.png`**. Missing/empty
  `after.png` clears any stale sidecar and still succeeds (`has_thumbnail:
  false`). Response gains `has_thumbnail: bool`.
- **List** (`GET /api/projects`, `handle_projects`): per project adds
  `has_thumbnail: bool` and `thumbnail: "/api/project-thumb?name=<percent-encoded>"`
  (or `null`). URL component encoding keeps ASCII alnum `-_.~`, percent-encodes
  spaces/CJK/etc (`encode_query_component`).
- **New `GET /api/project-thumb?name=<project>`** (`handle_project_thumb`):
  `query_param` → `percent_decode` → existing `parse_project_name_body`
  validation (same 1..48 chars, no path separators/`..`/reserved chars) → reads
  `projects/<name>.thumb.png`; returns `200 image/png` with `Cache-Control:
  no-store`, or 404 JSON (`项目缩略图不存在…`). Method guard GET only.
- **Lifecycle** (thumbnail always follows its JSON):
  - rename (`rename_project_file`): old `.thumb.png` → new `.thumb.png`
    (overwrites stale new sidecar if present);
  - trash (`delete_project_file`): live thumb → `projects/.trash/<name>.thumb.png`
    (replaces older trash thumb);
  - restore (`restore_project_file`): trash thumb → live thumb;
  - purge (`purge_project_file`): deletes trash thumb;
  - empty trash (`empty_project_trash`): removes all `*.thumb.png` in
    `projects/.trash` before removing the directory.
  - Content-Library/other direct JSON file deletes do not know about sidecars →
    stale `.thumb.png` files may remain on disk (harmless; not listed; gitignored
    via `/projects/*.thumb.png` + `/projects/.trash/*.thumb.png`).
- Thumbnail captured only at Save As; later scene edits do not update an
  existing project's thumbnail until Save As again (Ctrl+S on an open project
  uses `save_project_file` too → refreshes thumb).

## 2. Studio UI

- **Project modal** (`renderProjectList`): each `.project-card` starts with
  `<img class="project-thumb" src="<thumbnail>&v=<modified_unix>"
  loading="lazy" alt="<name> 缩略图">` (cache-bust by modified_unix) or a
  `无缩略图` placeholder if `has_thumbnail` false. CSS: 72px tall, cover crop,
  border/background.
- **Content Library** projects sub-tab (`renderContent`): project row gets
  `<img class="content-project-thumb">` (64×40, cover crop, same src/cache-bust)
  or `NO THUMB` placeholder; existing row meta/action unchanged.
- Card layout grows by image height; modal scrolls; existing project buttons/
  data attributes/text unchanged. Thumbnail image has no action itself.
- Trash list does **not** show thumbnails (the `/api/trash-projects` response
  was not extended); thumbnails reappear after Restore.

## 3. Verification

- Full Rust 12-package suite: **573 passed / 5 ignored** (server lib 147) after
  the server changes; smoke probe: save → `has_thumbnail=true`, list
  `thumbnail=/api/project-thumb?name=p246-probe`, GET returns 200 image/png
  98,663 B.
- New real-Chrome `browser-project-thumbnails-e2e.mjs` (fresh orbit, **4150 /
  CDP 9380**): **13/13**:
  - `/files/after.png` exists; Save As via project modal (`#project-name-input`
    `thumb-e2e`); `/api/projects` item `has_thumbnail=true` + exact thumbnail
    URL; GET thumb 200 non-empty PNG;
  - modal card `img.project-thumb` decoded (naturalWidth/Height > 0), src
    `/api/project-thumb?name=thumb-e2e&v=…`, alt 缩略图; screenshot;
  - Content Library projects search `thumb-e2e` → `img.content-project-thumb`
    decoded (same src/cache-bust); screenshot;
  - API rename → old thumb 404, new 200; modal refresh shows renamed card with
    decoded thumbnail and no old card;
  - delete-project → not in live list, thumb 404, listed in trash;
    restore-project → live item has thumbnail, GET 200, not in trash; modal
    refresh decodes it again;
  - delete + purge → JSON+thumb gone from live & `.trash` (filesystem check),
    thumb 404; no leftover `thumb-e2e*` files; no JS/console errors.
- Regressions: **43 Studio real-Chrome E2Es (635 checks)** all green — 42 prior
  suites (622 checks) + project-thumbnails 13; mock 332. Content-Library E2E
  cleanup now also removes its seeded `.thumb.png`.
- Screenshots: `docs/nx/screenshots/studio-project-thumbnail-modal.png`,
  `studio-project-thumbnail-content.png`.

## 4. Honest gaps

- Thumbnail is simply a copy of Save-As-time `after.png` (the 640×360 static
  post-change render, whatever view/camera/lighting it had); **not** a dedicated
  viewport screenshot, not re-rendered when a scene is edited/autosaved/opened,
  not updated after Save (Ctrl+S on an open project) unless `save_project_file`
  runs, no user-chosen cover/frame/crop, fixed cover-crop CSS; stale after
  edits.
- No thumbnails for built-in scenes, trash list, recent list, asset library, or
  project-open history; no cleanup of orphan sidecars when JSON is deleted
  outside server lifecycle (gitignore only); no thumbnails in `.nx` archive
  exports unless file copied; no multi-size variants/etag/content-negotiation
  (cache-bust via `v=modified_unix`, `no-store` header); list reads sidecar
  metadata synchronously; thumbnails are full 640×360 PNGs (~98–124 KB), not
  compressed thumbnails.
- No browser/server-side image resizing; no alt text beyond `<name> 缩略图`; no
  drag/drop reorder using thumbs; no project card selection state changes.
- Everything else still missing as before: real hierarchy/parent-child,
  vertex/edge mesh snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, Bezier F-curve editing/autokey/onion/clip blending, live animation
  evaluation, live 60 fps viewport/frame streaming; Profiler is client `api()`
  timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
