# RFC 0044 — 性能 / Profiler drawer tab: client `api()` timings + server metrics

- Status: implemented (P2-32, Profiler tab slice; client-side timings, not a GPU profiler)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs
  Activity / Jobs / Content / Library / Output Log / Undo History / Profiler /
  Animator). Related: RFC 0033 (Output Log/Jobs viewer), RFC 0043 (log export),
  P2_32 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. New tab / panel

- New drawer tab `data-drawer-tab="profiler"` label **性能 / Profiler**, a
  statusbar `性能` button, and a seventh panel
  `<section class="zone zone-profiler drawer-panel" data-drawer-panel="profiler">`
  with `#profiler-title`, `#profiler-meta`, `#profiler-body`. `setDrawerTab`
  accepts `'profiler'`; `renderAll()` re-renders it only while active.
- Reference screenshot also shows separate Undo History / Profiler tabs; this
  slice only adds Profiler. History/checkpoints remain in 状态 for now.

## 2. Sampling (`api()` wrapper)

- `api(method,url,body)` records `performance.now()` at start and in
  `finally` calls `recordApiTiming(method,url,ms,ok)` (ok = response parsed as
  JSON object and returned; network/HTTP/parse errors are `ok:false`).
- `state.perfSamples` is a capped ring buffer (max 300) of
  `{at, method, route, ms (rounded 2 decimals), ok, revision}`; route = URL
  without query string. `state.perfTotalCount` counts all requests; session
  starts at `state.perfSessionStart`. When the Profiler tab is active, a
  200 ms debounced `renderProfiler()` refreshes the panel after samples.
- No server change: server metrics still come from `state.server.metrics`
  (`applies/undos/redos/restores/last_apply_ms`), `state.runtime.preview_ms`,
  `sceneInfo.history.undo_depth`, checkpoints, entity/material counts, log size.

## 3. Panel contents

- Stat cards (`[data-perf-stat]`): `samples` (window), `total`, `avg`, `p95`,
  `max`, `failures`, `applies`, `last_apply`, `runtime`, `undo_depth`,
  `checkpoints`, `scene` (entities; materials in note), `logs`.
- Honest note: samples are client `api()` round-trips (`performance.now`);
  the viewport is still PNG baked frames — **not a realtime 60 fps GPU/frame
  streaming profiler, no per-frame GPU draw-call capture**.
- Route table `#profiler-route-table` (`.profiler-route-row` with
  `data-route/method/count/avg/p95/max/errors`, 7 columns): grouped by
  `METHOD route`, sorted by total time desc; `p95` = nearest-rank percentile.
- Latest 15 samples (`#profiler-samples`, newest first) with time, method,
  route, ms, OK/ERR, scene revision. Runtime polling (`/api/runtime/query`)
  naturally fills much of the list.
- `#profiler-refresh` (↻ 刷新采样) only re-renders (no request);
  `#profiler-clear` (清空采样) resets window/total/session start and logs
  `已清空 Profiler 采样…`; empty state `#profiler-empty`. Server metrics are
  not cleared.
- `#profiler-meta` = `采样 N · 累计 M · 会话 Ss`.

## 4. Verification

- New real-Chrome `browser-profiler-e2e.mjs` (fresh orbit, **4165 / CDP 9365**):
  **11/11**:
  - Profiler tab opens; initial `/api/state` + `/api/scene` samples fill the
    route table/stats; rows have 7 numeric columns with count≥1, p95≥avg,
    max≥p95, errors≥0; honest note mentions api()/PNG/not 60 fps/metrics;
  - X drag → `/api/apply` row (count≥1, avg>0, applies≥1); undo →
    `/api/undo`; redo → `/api/redo` rows; recent list ≤15 newest-first includes
    the just-issued redo; server `last_apply`/`undo_depth`/`scene`/`logs`
    stats present;
  - 清空采样 → empty state/zero stats/no rows + `已清空 Profiler 采样` log;
  - fresh undo after clear is sampled again (auto update, total>0);
  - no JS/console errors.
- Regressions: 29 Studio real-Chrome E2Es (**438 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, profiler 11, shell 25, assets 18, legacy 58, scene picker 11;
  mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-profiler-tab.png`.

## 5. Honest gaps

- Only client `api()` request round-trips (fetch + JSON parse) and a few server
  metrics/runtime preview timings; **no** main-thread renderAll timings, JS long
  tasks/heap, per-frame GPU/CPU frame times, draw calls, flame graph, tracing,
  network waterfall, or 60 fps viewport. Samples are in-memory, capped 300, not
  persisted/exported; routes strip query strings; runtime polling dominates
  counts; `p95` is nearest-rank on a small window; clearing does not clear
  server metrics; session timer resets on clear.
- Still missing from the reference UI: separate Undo History tab, Activity feed
  with per-change Diff/Revert, Content/Library tabs, Animator tab; Jobs remains
  viewer-only (no persistent queue/history); hierarchy/parent-child, AABB pivot,
  vertex/edge snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, project assets/thumbnails,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
