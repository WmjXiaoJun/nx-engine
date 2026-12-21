# P2-32 Report — 性能 / Profiler tab: client `api()` round-trip sampling + server metrics

> **Follow-up:** P2-33 adds opt-in camera-shot auto-sync + sync-status
> indicator; all 30 E2Es pass. See `P2_33_CAMERA_SHOT_AUTOSYNC_REPORT.md` and
> RFC 0045.

- Date: 2026-12-21
- Baseline: P2-31 code `36ecb76` / docs `6a766fe` (Rust 573 / 5 ignored; server
  147; MCP 10; 28 Studio E2Es 427 checks; mock 332; CI run `50657207573` 5/5)
- Goal round 13 (max extended to 16). User supplied a Talos UI screenshot
  (bottom tabs Activity / Jobs / Content / Library / Output Log / Undo
  History / Profiler / Animator) and asked to continue referencing it. This
  slice adds the **Profiler** tab: client `api()` timings + per-route table +
  latest samples + server metrics/runtime preview. **Client-side only, not a
  realtime 60 fps GPU profiler**; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![New 性能 / Profiler drawer tab: API sampling stats, server metrics, recent samples](screenshots/studio-profiler-tab.png)

- New drawer tab `性能 / Profiler`, statusbar `性能`, panel `zone-profiler`
  (`#profiler-body`, `#profiler-meta`); `setDrawerTab` accepts `profiler`;
  `renderAll` re-renders it while active.
- `api()` now times every call with `performance.now()` and calls
  `recordApiTiming(method,url,ms,ok)` in `finally`: capped 300-sample ring
  `{at,method,route,ms,ok,revision}` (query stripped), `perfTotalCount`,
  `perfSessionStart`; active tab auto-refreshes after 200 ms.
- Panel:
  - stat cards `[data-perf-stat]`: samples / total / avg / p95 / max /
    failures / applies / last_apply / runtime / undo_depth / checkpoints /
    scene (entities; materials in note) / logs (raw numeric `data-value`);
  - per-route table (route/method/count/avg/p95/max/errors, 7 columns, sorted
    by total time; `data-route` etc on `.profiler-route-row`);
  - latest 15 samples newest-first (time/method/route/ms/OK-ERR/rN);
  - `#profiler-refresh` re-render only; `#profiler-clear` resets client
    window/total/session and logs `已清空 Profiler 采样…` (server metrics not
    cleared); `#profiler-empty` when no samples;
  - honest note: client `api()` round-trips + server metrics/runtime preview,
    PNG baked frames — **not a realtime 60 fps GPU/frame profiler**.
- New E2E `browser-profiler-e2e.mjs` (4165 / CDP 9365): **11/11** — tab opens;
  initial `/api/state`+`/api/scene` route rows/stats; row columns/order; honest
  note; apply/undo/redo produce separate `/api/apply`, `/api/undo`, `/api/redo`
  rows; latest list ≤15 includes redo; server metrics; clear→empty/log; new
  undo after clear sampled again; no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Profiler E2E | **11/11** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shell | 10 / 11 / 25 |
| Assets / legacy / scene picker | 18 / 58 / 11 |
| **29 Studio real-Chrome E2Es total** | **438 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50749434021` (commit `94695a2`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/profiler-e2e/` (result JSON + `profiler-tab.png`
/ `profiler-routes.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="profiler"` tab + statusbar
  `性能` button; `zone-profiler` panel (`#profiler-title`, `#profiler-meta`,
  `#profiler-body`).
- `apps/studio/app.js`: `els.profilerBody`; state `perfSamples`,
  `perfTotalCount`, `perfRenderTimer`, `perfSessionStart`; `api()` timing
  wrapper + `recordApiTiming`; `percentile`, `perfMs`,
  `clearProfilerSamples`, `renderProfiler`; `setDrawerTab`/`renderAll` hooks.
- `apps/studio/style.css`: `.profiler-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-profiler-e2e.mjs`.
- Docs/screenshot: RFC 0044, this report, README/USER_GUIDE/plan/demos README,
  P2_31 follow-up; `studio-profiler-tab.png`.

## 4. Still NOT implemented (honest)

- Profiler covers only client `api()` round-trips (fetch+JSON parse) and a few
  server metrics/runtime preview values: no main-thread renderAll timings, JS
  long tasks/heap, per-frame GPU/CPU frame time, draw calls, flame graph,
  tracing, network waterfall or 60 fps viewport; samples in-memory, cap 300,
  not persisted/exported; query stripped; runtime polling dominates counts;
  p95 nearest-rank on small windows; clear doesn't clear server metrics.
- Reference UI still has separate **Undo History**, **Activity** (per-change
  Diff/Revert), **Content / Library**, **Animator** tabs not added here;
  Jobs remains viewer-only; hierarchy/parent-child, AABB pivot, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  clip/track management, F-curves, autokey, live animation evaluation, live
  60 fps viewport/frame streaming, project assets/thumbnails, keymap expansion;
  P2-2 legacy browser E2Es not re-run.
