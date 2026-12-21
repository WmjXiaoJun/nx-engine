# P2-31 Report — Output Log export: filtered TXT / JSON download

> **Follow-up:** P2-32 adds the 性能 / Profiler tab (client `api()` timing
> sampling + server metrics, reference Talos UI); all 29 E2Es pass. See
> `P2_32_PROFILER_TAB_REPORT.md` and RFC 0044.

- Date: 2026-12-21
- Baseline: P2-30 code `8d01bdf` / docs `6afc27e` (Rust 573 / 5 ignored; server
  147; MCP 10; 27 Studio E2Es 417 checks; mock 332; CI run `50655149336` 5/5)
- Goal round 12/12 (final). Adds **导出 TXT / 导出 JSON** to Output Log: the
  current level/search-filtered `/api/state.log` audit trail downloads as a file
  with metadata header (TXT) or a structured JSON export; zero-match filters
  still export. Closes the "log export" gap only — Jobs remains viewer-only.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Output Log with 导出 TXT / 导出 JSON buttons next to level/search/refresh](screenshots/studio-output-log-export-buttons.png)

- `.log-filters` adds `#logs-export-txt` / `#logs-export-json`; note updated to
  say logs can be exported TXT/JSON but are still not a persistent job queue.
- `exportLogs(format)` uses `filteredLogs()` (current `state.logLevel` +
  trimmed `state.logQuery`), current scene title/id + revision, `exported_at`.
  - TXT header: `NX Studio — Output Log export`, `exported_at`, `scene`,
    `revision`, `filter: level=…; query="…"`, `total_logs: N; exported_logs: M`,
    `---`, then `#seq [level] at event rN message` lines (message newlines
    flattened).
  - JSON: `{export:"nx-studio-output-log", version:1, exported_at, scene:{id,
    title,revision}, filter:{level,query}, total, count, logs:[raw entries]}`.
  - Filename `nx-studio-log-<ISO stamp>[-filtered].<txt|json>`; `-filtered`
    when level/query active. Blob + `<a download>`; URL revoked after 2 s.
    Zero-match exports still work (count 0, logs [], total all).
  - Transcript logs `已导出 Output Log：<file> · M/N 条（level=…；TXT|JSON）`;
    `state.lastLogExport` records filename/count/format/at.
- New E2E `browser-output-log-export-e2e.mjs` (4166 / CDP 9364; downloads via
  `Browser.setDownloadBehavior`): **10/10** — buttons; TXT all (header, counts,
  `studio.start`, `[success] … apply r1`); level=success → filtered JSON
  (count == rows == logs.length, all success, total all); search `apply` →
  filtered TXT (every line apply); level=error → JSON count 0/logs []; filter
  reset; transcript log; no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome Output Log export E2E | **10/10** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / shell / assets | 10 / 25 / 18 |
| Legacy / scene picker | 58 / 11 |
| **28 Studio real-Chrome E2Es total** | **427 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50657207573` (commit `36ecb76`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/output-log-export-e2e/` (result JSON + downloads
TXT/JSON + screenshots).

## 3. Files changed

- `apps/studio/app.js`: `exportLogs(format)` (TXT/JSON builders, Blob download,
  filename suffix, transcript/error log, `state.lastLogExport`); `#logs-export-
  txt`/`#logs-export-json` buttons; updated Output Log note.
- New E2E `crates/nx_studio_server/scripts/browser-output-log-export-e2e.mjs`.
- Docs/screenshots: RFC 0043, this report, README/USER_GUIDE/plan/demos README,
  P2_30 follow-up; `studio-output-log-export-buttons.png`,
  `studio-output-log-export-final.png`.

## 4. Still NOT implemented (honest)

- Only the **server audit log** is exported (current filter); not the transcript,
  metrics counters, Job history or a persistent queue; no CSV/XLSX/ZIP, no
  automatic/scheduled export, no clipboard copy; UI shows newest 200 rows while
  export includes all filtered entries; filter state is in-memory; downloads
  need browser permission; the export transcript line isn't in the snapshot.
- Jobs remains viewer-only server counters — no persistent history, background
  job table/retry/cancel/progress, log retention/rotation.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, keymap expansion; P2-2 legacy browser
  E2Es not re-run.
