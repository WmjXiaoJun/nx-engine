# P2-34 Report — 作业历史 / Jobs tab: persistent local operation journal

> **Follow-up:** P2-35 adds AABB-centre pivot (`GET /api/bounds` + 枢轴: AABB);
> all 32 E2Es pass. See `P2_35_AABB_CENTRE_PIVOT_REPORT.md` and RFC 0047.

- Date: 2026-12-21
- Baseline: P2-33 code `1e478b1` / docs `bf69535` (Rust 573 / 5 ignored; server
  147; MCP 10; 30 Studio E2Es 451 checks; mock 332; CI run `50752700411` 5/5)
- Goal round 14/16. Following the user-supplied Talos screenshot (Jobs tab),
  adds a **作业历史 / Jobs** tab: a localStorage-persisted client operation
  journal (apply/undo/redo/restore/checkpoint/save-project) with stats,
  status/kind filters, newest-first rows with revision direction, and clear.
  **Client journal only — not a server background queue**; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![作业历史 / Jobs tab: 3 条 · 成功 3 · 失败 0; redo r0→r1, undo r1→r0, apply r0→r1 rows](screenshots/studio-jobs-history-tab.png)

- New drawer tab `作业历史 / Jobs`, statusbar `作业`, panel `zone-jobs`
  (`#jobs-body`, `#jobs-meta`); Profiler renumbered to 08. Separate from the
  existing `输出 / 作业` (server log + metrics/export).
- `localStorage['nx.studio.jobs.v1']` `{version:1,jobs:[…≤100]}` loaded in
  `init()`; `api()` finally calls `recordJobFromApi` for `/api/apply`,
  `/api/undo`, `/api/redo`, `/api/restore`, `/api/checkpoint`,
  `/api/save-project` with `{id, at, kind, route, method, status, ms, detail,
  revision_before, revision_after}`.
  - revisions: apply/redo/restore +1, undo −1 on success; checkpoint/save
    unchanged; errors keep before.
  - detail: apply `N 个操作`, checkpoint label, restore id, save
    `projects/<name>.json`; ms = client round-trip; status success/error.
  - persisted newest-first, cap 100; active tab auto-renders after 150 ms.
- UI: stats `[data-job-stat]` total/success/error/last_ms/last_kind; honest note
  (localStorage journal, 最多 100 条, 不是服务端后台任务队列, 无排队/取消/重试/
  进度); filters `#jobs-status-filter`/`#jobs-kind-filter`; `#jobs-refresh`
  (re-render only), `#jobs-clear` (清空作业历史), `#jobs-count`; `.job-row`
  (`data-job-id/kind/status/ms/revision`) with time/kind/成功|失败/ms/rev/detail;
  `#jobs-empty` for no jobs or no filter match.
- New E2E `browser-jobs-history-e2e.mjs` (4163 / CDP 9367): **12/12** — fresh
  empty/honest note; apply job (`0->1`, ms>0, 1 个操作, totals 1/1/0); undo
  (`1->0`) + redo (`0->1`) newest-first; reload persists 3 (localStorage + meta
  3 条); status=error filter empty; kind=apply filter 1; reset 3; 清空 →
  empty/total 0/stored []/log; new undo after clear journaled again; no
  JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Jobs history E2E | **12/12** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Jobs history / shell / assets | 12 / 25 / 18 |
| Legacy / scene picker | 58 / 11 |
| **31 Studio real-Chrome E2Es total** | **463 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50755743127` (commit `1e8e8cf`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/jobs-history-e2e/` (result JSON +
`jobs-history-tab.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="jobs"` tab + statusbar `作业`;
  `zone-jobs` panel (`#jobs-title`, `#jobs-meta`, `#jobs-body`); profiler
  renumbered 08.
- `apps/studio/app.js`: els `jobsBody`/`jobsMeta`; state `jobs`,
  `jobsFilterStatus`, `jobsFilterKind`, `jobsRenderTimer`, `jobSeq`;
  `JOBS_STORAGE_KEY`, `JOB_ROUTE_KINDS`, `JOB_KIND_LABELS`; `api()` captures
  `jobRevisionBefore`/calls `recordJobFromApi`; `loadJobsJournal`,
  `saveJobsJournal`, `recordJob`, `recordJobFromApi`, `filteredJobs`,
  `clearJobsHistory`, `renderJobs`; `init` load; `setDrawerTab`/`renderAll`
  hooks.
- `apps/studio/style.css`: `.jobs-body`, `.jobs-list`, `.job-*`.
- New E2E `crates/nx_studio_server/scripts/browser-jobs-history-e2e.mjs`.
- Docs/screenshot: RFC 0046, this report, README/USER_GUIDE/plan/demos README,
  P2_33 follow-up; `studio-jobs-history-tab.png`.

## 4. Still NOT implemented (honest)

- Client journal only — no server background jobs/queue/worker/progress/cancel/
  retry, no server-side history, no persistence beyond browser localStorage,
  no export, no text/date filter, no per-row actions (details/diff/revert),
  no undo-availability flag; 100 cap, per-browser; `ms` is client round-trip
  (not server CPU); revision inference assumes current server semantics for
  restore/checkpoint; autosave/manual save both appear as save-project; not all
  mutations are journaled (prompt planning, project mgmt, renders/exports;
  shot auto-sync shows as `/api/apply`); ids only unique per page session.
- Reference UI still has Activity / Content / Library / Undo History / Animator
  tabs; Profiler is client `api()` timings only (not 60 fps GPU); hierarchy/
  parent-child, AABB pivot, vertex/edge snapping, true ring occlusion,
  crossfade/frame-accurate shot playback, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project assets/thumbnails, keymap expansion; P2-2 legacy browser E2Es not
  re-run.
