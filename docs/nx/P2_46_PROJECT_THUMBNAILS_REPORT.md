# P2-46 Report — Project thumbnails: after.png snapshot at Save As, URL + lifecycle

> **Follow-up:** P2-47 adds camera shot sequence crossfade (old-frame snapshot
> overlay over the new after.png, `#shot-fade` preference, hard-cut/stop
> paths); all 44 E2Es / 651 checks pass. See
> `P2_47_SHOT_CROSSFADE_REPORT.md` and RFC 0059.

- Date: 2026-12-28
- Baseline: P2-45 code `8fd3cf5` / docs `c1aa163` (Rust 573 / 5 ignored; server
  147; MCP 10; 42 Studio E2Es 622 checks; mock 332; CI run `52321421212` 5/5)
- Goal round 23/28. Closes the “project thumbnails” gap: Save As copies the
  current `after.png` to `projects/<name>.thumb.png`; `/api/projects` exposes
  `thumbnail`/`has_thumbnail`; new `GET /api/project-thumb?name=…`; project
  modal cards and Content Library project rows show real decoded thumbnails;
  rename/trash/restore/purge/empty-trash keep the sidecar in sync.
- Server (`nx_studio_server`) + Studio (`apps/studio/**`); no scene/project
  schema change (sidecar file).

## 1. Result

![项目 / 工作区：另存为 thumb-e2e 后项目卡片显示当前场景 after.png 缩略图（PROJECT / thumb-e2e / meta / 打开项目）](screenshots/studio-project-thumbnail-modal.png)

![内容库 / Content 项目子标签：thumb-e2e 行显示同一缩略图（64×40）](screenshots/studio-project-thumbnail-content.png)

- Server:
  - `save_project_file`: copy `config.out_path("after.png")` →
    `projects/<name>.thumb.png`; missing/empty render clears stale thumb and
    still saves; response adds `has_thumbnail`.
  - `handle_projects`: per item `has_thumbnail` + `thumbnail` URL
    (`/api/project-thumb?name=<percent-encoded>`, `encode_query_component`) or
    `null`.
  - `GET /api/project-thumb`: `query_param` → `percent_decode` →
    `parse_project_name_body` validation → read sidecar → 200 `image/png`
    (`Cache-Control: no-store`) or 404. Method guard.
  - Lifecycle: rename moves sidecar; delete-project moves it to
    `projects/.trash/<name>.thumb.png`; restore moves it back; purge removes
    trash sidecar; empty-trash removes all `*.thumb.png` before rmdir.
- Studio:
  - `renderProjectList`: `.project-card` gets `<img class="project-thumb"
    src="<thumbnail>&v=<modified_unix>" loading="lazy">` or `无缩略图`
    placeholder; CSS 72px cover thumbnail.
  - `renderContent` projects: `<img class="content-project-thumb">` (64×40) or
    `NO THUMB`; existing meta/action unchanged.
  - `.gitignore` ignores `/projects/*.thumb.png` and
    `/projects/.trash/*.thumb.png`; Content-Library E2E cleanup removes its
    seeded thumb too.
- New E2E `browser-project-thumbnails-e2e.mjs` (orbit, 4150 / CDP 9380):
  **13/13** — after.png exists; Save As via modal → API `has_thumbnail`/URL/PNG;
  modal img decoded (naturalWidth/Height) + src cache-bust; Content Library
  project row img decoded; API rename → old 404/new 200 + refreshed modal card;
  delete → live absent/thumb 404/trash list; restore → thumbnail 200 + modal
  decodes; delete+purge → live+trash JSON/thumb files gone, 404; no leftover
  files; no JS/console errors.
- Full Rust suite after server change: **573 passed / 5 ignored**; server 147;
  smoke probe save→thumb 200 image/png 98,663 B.
- 43 Studio E2Es **635 checks** green (42 prior/622 + 13); mock 332.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome project thumbnails E2E | **13/13** |
| Prior 42 Studio E2Es | 622 checks green (unchanged) |
| **43 Studio real-Chrome E2Es total** | **635 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `52326330333` (commit `e616f65`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/project-thumbnails-e2e/` (result JSON,
`project-thumbnail-modal.png`, `project-thumbnail-content.png`).

## 3. Files changed

- `crates/nx_studio_server/src/state.rs`: save-project thumb copy +
  `has_thumbnail`; rename/trash/restore/purge/empty-trash thumbnail lifecycle.
- `crates/nx_studio_server/src/server.rs`: `/api/project-thumb` route +
  `handle_project_thumb`; `/api/projects` thumbnail fields;
  `encode_query_component`.
- `apps/studio/app.js`: project card thumb (`project-thumb`), Content Library
  project thumb (`content-project-thumb`).
- `apps/studio/style.css`: `.project-card .project-thumb`,
  `.content-project-thumb`.
- `.gitignore`: ignore project thumbnail sidecars.
- `crates/nx_studio_server/scripts/browser-content-library-e2e.mjs`: cleanup
  also removes seeded `.thumb.png`.
- New E2E `crates/nx_studio_server/scripts/browser-project-thumbnails-e2e.mjs`.
- Docs/screenshots: RFC 0058, this report, README/USER_GUIDE/plan/demos README,
  P2_45 follow-up; `studio-project-thumbnail-{modal,content}.png`.

## 4. Still NOT implemented (honest)

- Thumbnail is a raw copy of Save-As-time `after.png` (640×360 static render,
  whatever view/lighting); not a dedicated viewport screenshot, not refreshed
  on edits/autosave/open, stale until Save As again; no cover/frame/crop choice;
  fixed CSS cover crop; full PNG (~98–124 KB), no compressed/resized variants,
  no etag/multi-size; cache-bust only `v=modified_unix` + `no-store`.
- No thumbnails for built-in scenes, trash list (response not extended),
  recent/history, asset library; no orphan-sidecar cleanup when JSON is deleted
  outside server lifecycle (gitignore only); no thumbnails in archive exports
  beyond copied files; list does synchronous metadata reads; no drag/reorder via
  thumbs.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  Bezier F-curve editing/autokey/onion/clip blending, live animation
  evaluation, live 60 fps viewport/frame streaming; Profiler is client `api()`
  timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
