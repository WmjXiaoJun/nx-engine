# RFC 0046 — 作业历史 / Jobs tab: persistent local operation journal

- Status: implemented (P2-34, client-side Jobs history; **not** a server background queue)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator;
  this slice adds a Jobs tab). Related: RFC 0033 (Output Log / Jobs viewer),
  RFC 0043 (log export), RFC 0044 (Profiler), P2_34 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Tab / panel

- New drawer tab `data-drawer-tab="jobs"` label **作业历史 / Jobs**, statusbar
  `作业` button, panel `zone-jobs` (index 07; Profiler becomes 08) with
  `#jobs-title`, `#jobs-meta`, `#jobs-body`. `setDrawerTab` accepts `'jobs'`;
  `renderAll` re-renders it only while active.
- This is separate from the existing `输出 / 作业` tab (server audit log +
  metrics viewer/export). The reference screenshot also has Activity / Content /
  Library / Undo History / Animator tabs not added here.

## 2. Journal model + recording

- `localStorage['nx.studio.jobs.v1']` = `{version:1, jobs:[…≤100]}`; loaded at
  `init()` by `loadJobsJournal()`; `saveJobsJournal()` on every change.
  `state.jobs` newest-first; `state.jobSeq` makes ids unique per page.
- Entry: `{id, at, kind, route, method, status:'success'|'error', ms, detail,
  revision_before, revision_after}`.
- `api()` captures `jobRevisionBefore` at call start and in `finally` calls
  `recordJobFromApi(method, url, body, elapsed, ok, before)` for routes:
  `/api/apply`→apply, `/api/undo`→undo, `/api/redo`→redo, `/api/restore`→restore,
  `/api/checkpoint`→checkpoint, `/api/save-project`→save-project. Other
  endpoints (reads, prompt, project mgmt, shot auto-sync `set shots` uses
  `/api/apply` so it is recorded as apply) are not journaled.
- Revision inference: apply/redo/restore `before+1`, undo `max(0,before-1)` on
  success; checkpoint/save-project unchanged; failures keep `before`. `ms` is
  the same client `performance.now()` round-trip used by Profiler (not server
  CPU time). `detail`: apply `N 个操作`, checkpoint label, restore id,
  save-project `projects/<name>.json`; else route. `status` is error for
  network/HTTP/parse failures handled by `api()`.
- `recordJob` caps at 100, persists, and if the Jobs tab is active schedules a
  150 ms `renderJobs()` (also re-rendered by `renderAll` while active).

## 3. UI

- Stats cards `[data-job-stat]`: `total`, `success`, `error`, `last_ms`
  (latest job duration), `last_kind` (Chinese label); `#jobs-meta` =
  `N 条 · 成功 X · 失败 Y`.
- Honest note: localStorage client operation journal, max 100, persists across
  reload; **not a server background task queue — no queue/cancel/retry/progress**;
  server metrics remain in 输出 / 作业.
- Toolbar: `#jobs-status-filter` (all/success/error), `#jobs-kind-filter`
  (all + apply/undo/redo/restore/checkpoint/save-project with Chinese labels),
  `#jobs-refresh` (re-render only), `#jobs-clear` (清空作业历史 → save empty,
  transcript log; server metrics untouched), `#jobs-count`
  (`显示 filtered / 共 total 条`).
- List `#jobs-list` newest-first; `.job-row` with `data-job-id/kind/status/ms/
  revision` (`revision` = `"0->1"` style) and spans time / kind / status
  (成功|失败) / ms / rev / detail. Empty: `#jobs-empty` (no jobs vs no filter
  match). Filters only affect the list; persisted journal is untouched.

## 4. Verification

- New real-Chrome `browser-jobs-history-e2e.mjs` (fresh orbit,
  **4163 / CDP 9367**): **12/12**:
  - fresh tab: empty/total 0/no stored jobs; honest note (localStorage, 最多
    100 条, 不是服务端后台任务队列, 无排队/取消/重试/进度);
  - apply → job kind=apply, success, ms>0, `0->1`, detail `1 个操作`, totals
    1/1/0; undo → `1->0`; redo → `0->1`; newest-first `[redo, undo, apply]`;
    stats total 3/success 3/error 0/last_kind 重做;
  - reload → 3 jobs persist in `nx.studio.jobs.v1`, kinds `[redo,undo,apply]`,
    meta `3 条`;
  - status=error filter → empty/`没有匹配当前筛选的作业`/`显示 0 / 共 3 条`;
    kind=apply → 1 row/`显示 1 / 共 3 条`; reset → 3;
  - 清空作业历史 → empty/total 0/stored `[]`/transcript; a new undo afterwards
    is journaled again (undo `1->0`, total 1, stored 1);
  - no JS/console errors.
- Regressions: 31 Studio real-Chrome E2Es (**463 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, profiler 11, shot-autosync 13, jobs-history 12, shell 25, assets
  18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-jobs-history-tab.png`.

## 5. Honest gaps

- Client operation journal only: no server background jobs, queue, worker,
  progress/cancel/retry, persistence beyond browser localStorage, or server-side
  job history; records only api() mutations listed above (not prompt planning,
  renders, exports, project rename/delete, shot auto-sync separately — it is
  recorded as `/api/apply`); 100-entry cap, per-browser, no export, no text/date
  filter, no per-row actions (details/diff/revert), no undo availability flag;
  `ms` is client round-trip, revision inference for restore/checkpoint assumes
  the current server semantics; autosave and manual save both appear as
  save-project; ids only unique per page session.
- Reference UI still has Activity / Content / Library / Undo History / Animator
  tabs; Profiler is client `api()` timings only (not 60 fps GPU); hierarchy/
  parent-child, AABB pivot, vertex/edge snapping, true ring occlusion,
  crossfade/frame-accurate shot playback, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project assets/thumbnails, keymap expansion; P2-2 legacy browser E2Es not
  re-run.
