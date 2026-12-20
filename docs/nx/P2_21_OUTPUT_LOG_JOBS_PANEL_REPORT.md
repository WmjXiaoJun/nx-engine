# P2-21 Report — Output Log / Jobs drawer: server audit log with level/search filters + runtime counter summary

> **Follow-up:** P2-22 adds centre pivot mode (origin-average multi-selection
> pivot toggle); all 19 E2Es pass. See `P2_22_CENTRE_PIVOT_MODE_REPORT.md` and
> RFC 0034.

- Date: 2026-12-20
- Baseline: P2-20 code `eddf658` / docs `cd0ff95` (Rust 573 / 5 ignored; server
  147; MCP 10; 17 Studio E2Es 301 checks; mock 332; CI run `50614997698` 5/5)
- User direction: “请你继续实现”. This iteration adds the **输出 / 作业** drawer:
  a Jobs summary from existing server metrics/runtime preview state and the
  newest-first server audit log with level + free-text filters, refresh, counts
  and empty states. **Viewer only** — no persistent job queue; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Output / Jobs after an apply: summary cards + newest apply log row](screenshots/studio-output-log-after-apply.png)

- Entry: bottom drawer tab **输出 / 作业**, statusbar **输出**, Window menu
  **输出 / 作业（日志）**. Panel `#logs-body` / `#logs-meta`.
- **Jobs summary** `#log-summary` → `.log-stat[data-stat][data-value]`:
  `applies`, `undos`, `redos`, `restores`, `last_apply` (ms or —), `runtime`
  (`未获取` / `未烘焙` / `N 帧 · ms` / `… · 需重烘焙` / `不可用`), `logs`.
  Values come from `/api/state.metrics`, `state.runtime`, and log length; a note
  says this is run counters + current runtime bake state, not a job queue.
- **Audit log** `#log-list`: newest first (max 200 shown), rows
  `.log-row[data-log-seq][data-log-event]` with seq, level, local time, event,
  message, `r<revision>`; levels info/success/warn/error color-coded; empty
  hint `#log-empty`.
- **Filters**: `#log-level` (all/info/success/warn/error), `#log-search`
  (matches seq/event/message/level/revision), `#log-count` (`显示 n / 共 m 条`),
  `#logs-refresh` (re-read `/api/state`). Filter/search update only the rows and
  keep focus; state persists across `renderAll`.
- **Live-ish updates**: `renderAll` calls `renderLogs`; after X-drag apply the
  newest row is `apply` with `revision 0 → 1`, `1 个操作`; summary `applies`
  increments and `last apply` appears; undo adds newest `undo` row and summary
  `undos` updates. `#logs-refresh` remains the explicit fallback.
- New E2E `browser-output-log-e2e.mjs`: **14/14** — initial rows = API log count,
  newest first, studio.start/studio.mode present; counts/meta/summary match
  metrics; live apply + undo rows and counters; level error → empty hint; level
  success → only success rows; search apply → matches; nonsense → empty; clear
  → all; refresh keeps list; no JS/console errors.

![Search with no matches → empty hint](screenshots/studio-output-log-search-empty.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Output Log / Jobs E2E | **14/14** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots | 14 / 18 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **18 Studio real-Chrome E2Es total** | **315 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50616503861` (commit `7c14b7d`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/output-log-e2e/` (result JSON + initial/after-
apply/search-empty screenshots).

## 3. Files changed

- `apps/studio/index.html`: `输出 / 作业` drawer tab, `zone-logs` panel
  (`#logs-body`, `#logs-meta`), statusbar `输出` button.
- `apps/studio/app.js`: els `logsBody`/`logsMeta`; state `logLevel`/`logQuery`;
  Window menu item; `setDrawerTab` allows `logs` + `renderLogs`; `renderAll`
  calls `renderLogs`; new block: `logTimeLabel`, `filteredLogs`,
  `renderLogRows`, `renderLogs`.
- `apps/studio/style.css`: `.logs-body`, `.log-summary`, `.log-stats`,
  `.log-stat*`, `.log-filters`, `#log-level`, `#log-search`, `.log-count`,
  `.log-list`, `.log-row`, `.log-seq/-level/-time/-event/-msg/-rev` styles.
- New E2E `crates/nx_studio_server/scripts/browser-output-log-e2e.mjs`.
- Docs/screenshots: RFC 0033, this report, README/USER_GUIDE/plan/demos README,
  P2_20 follow-up; `studio-output-log-{initial,after-apply,search-empty}.png`.

## 4. Still NOT implemented (honest)

- **No persistent job queue/history**: no job ids/status/duration/artifacts, no
  cancel/retry, no historical render/preview/E2E job list; only live counters +
  current runtime descriptor.
- No log export/download/copy/clear, auto-scroll/streaming, grouping by
  event/source, time-range filter, pagination beyond newest 200, retention
  controls, or merge with the Prompt/Console or 变更审核 tabs.
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  real ring occlusion, live 60 fps viewport/frame streaming, autosave/recovery,
  camera-shot durations/cuts/timed playback/in-project storage, clip/track
  management, F-curves, autokey, live animation evaluation; P2-2 legacy browser
  E2Es not re-run.
