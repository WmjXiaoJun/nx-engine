# RFC 0033 — Output Log / Jobs drawer: server audit log + runtime counters

- Status: implemented (P2-21, output/jobs slice; **viewer only, no persistent job queue**)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Output Log / Jobs
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: `/api/state.log`, `/api/state.metrics`,
  runtime preview (P2-1), P2_21 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Entry and layout

- New bottom-drawer tab **输出 / 作业** (`data-drawer-tab="logs"`), statusbar
  **输出** button, Window → **输出 / 作业（日志）** (`drawer:logs`).
  `setDrawerTab` allows `logs` and calls `renderLogs()`; `renderAll()` calls
  `renderLogs()` so apply/undo/refresh updates the view.
- Panel: `zone-logs` → header `06 输出 / 作业 · Output Log · Jobs`, meta
  `#logs-meta` (`N 条 · apply K · undo U`), body `#logs-body`.
- **Jobs summary** (`#log-summary` → `.log-stats`): `.log-stat[data-stat]`
  cards with `data-value`:
  - `applies`, `undos`, `redos`, `restores` — `state.server.metrics`;
  - `last_apply` — `metrics.last_apply_ms` (`—` when absent);
  - `runtime` — current baked runtime descriptor: `未获取` / `未烘焙` /
    `N 帧 · X ms` / `N 帧 · X ms · 需重烘焙` / `不可用`
    (`state.runtime.preview_ms`, frames count, `dirty`);
  - `logs` — server log entry count.
  A field note explains Jobs = server run counters + runtime preview bake state,
  Output Log = `/api/state.log`, and that this is a viewer, not a persistent job
  queue.
- **Filters**: `#log-level` (`all / info / success / warn / error`),
  `#log-search` (case-insensitive substring over `seq`, `event`, `message`,
  `level`, `revision`), `#logs-refresh` (re-reads `/api/state` via
  `refreshStateQuiet`, then `renderLogs`), `#log-count`
  (`显示 n / 共 m 条`).
- **Log list** `#log-list`: newest first, max 200 displayed rows; each
  `.log-row[data-log-seq][data-log-event]` shows `#seq`, level
  (`.log-level-{info|success|warn|error}`), local time (`toLocaleTimeString`),
  event, message, `r<revision>` when present; title has exact `at`/revision.
  Empty states: `服务端暂无日志。` or `没有匹配当前级别 / 搜索的日志。`
  (`#log-empty`).
- State `logLevel` / `logQuery` persist across `renderAll`; filter/search
  changes call `renderLogRows()` only (controls keep focus). Apply/undo rows
  appear without manual refresh because `applySceneOps` triggers `renderAll`
  after the state refresh; `#logs-refresh` is the explicit fallback.

## 2. Verification

- New real-Chrome `browser-output-log-e2e.mjs` (fresh orbit): **14/14**:
  - tab exists in drawer/statusbar/menu; initial rows = `/api/state.log`
    count, newest first, includes `studio.start`/`studio.mode`;
  - `#log-count`, `#logs-meta`, summary `logs`/`applies`/`undos` match API;
  - X-drag apply → newest row `event=apply`, message has `revision 0 → 1` and
    `1 个操作`; `applies` increments, `last apply` != `—`, meta updates live;
  - undo → newest row `event=undo`, summary `undos` matches metrics;
  - level `error` → empty hint; `success` → only success rows; search `apply`
    → matching rows; nonsense → empty hint; clear → all rows; refresh keeps list;
  - no JS exceptions / console errors.
- Regressions: 18 Studio real-Chrome E2Es (**315 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, shell 25, assets 18,
  legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-output-log-initial.png`,
  `studio-output-log-after-apply.png`, `studio-output-log-search-empty.png`.

## 3. Honest gaps

- **No persistent job queue/history**: no job id/status/duration/artifacts list,
  no cancel/retry, no historical render/preview/E2E jobs — only live server
  counters and the current runtime-preview descriptor.
- No log export/download/copy/clear, no auto-scroll/streaming (only updates on
  renderAll / refresh), no grouping by event/source, no time-range filter, no
  pagination beyond newest 200 displayed, no client-console merge (the Prompt /
  Console and 变更审核 tabs remain separate), no retention controls.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, live 60 fps viewport/frame streaming, autosave/recovery,
  camera-shot durations/cuts/timed playback/in-project storage, clip/track
  management, F-curves, autokey, live animation evaluation; P2-2 legacy browser
  E2Es not re-run.
