# RFC 0043 — Output Log export: filtered TXT / JSON download

- Status: implemented (P2-31, Output Log export slice; still not a persistent Jobs queue)
- Date: 2026-12-21
- Reference: Talos 0.8.3 editor guide — logs / diagnostics
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0033 (Output Log/Jobs viewer), P2_31
  report.
- Studio-only (`apps/studio/**`); no server/schema change (uses existing
  `/api/state.log`).

## 1. UI + export pipeline

- Output Log `.log-filters` gains **`#logs-export-txt` 导出 TXT** and
  **`#logs-export-json` 导出 JSON** (next to 级别 / 搜索 / ↻ 刷新日志). Filter
  note now says logs are exportable as TXT/JSON (still not a persistent job
  queue).
- `exportLogs(format)` uses `filteredLogs()` → `{ all, list }` with the
  **current** `state.logLevel` and trimmed `state.logQuery` (same filter as the
  visible rows). `scene` from `state.server.scene_summary`, `revision` from
  `sceneInfo`, `exported_at` ISO. Entries are exported in `/api/state.log`
  order (oldest → newest; the UI list is newest-first).
- TXT (`text/plain;charset=utf-8`):
  ```
  NX Studio — Output Log export
  exported_at: <ISO>
  scene: <title> (<sceneId>)
  revision: <N>
  filter: level=<level>; query="<query>"
  total_logs: <all>; exported_logs: <list>
  ---
  #<seq> [<level>] <at> <event> r<revision> <message>
  ...
  ```
  Newlines in messages are flattened to ` \n `.
- JSON (`application/json;charset=utf-8`, pretty):
  `{export:"nx-studio-output-log", version:1, exported_at, scene:{id,title,
  revision}, filter:{level,query}, total, count, logs:[…raw entries…]}`.
- Download: `Blob` + object URL + temporary `<a download>` click, URL revoked
  after 2 s. Filename `nx-studio-log-<ISO stamp>[-filtered].<txt|json>`
  (`-filtered` when level ≠ all or query non-empty; stamp from exported_at with
  `:`/`.` → `-`). Zero-match filters still export (count 0 / logs []), total
  still reports all logs.
- `state.lastLogExport = {filename,count,format,at}`; transcript success line
  `已导出 Output Log：<file> · <count>/<total> 条（level=… · query="…"；TXT|JSON）`
  (after the file snapshot; this transcript message is not in the file).
- No server change; no new persisted data; filter controls unchanged.

## 2. Verification

- New real-Chrome `browser-output-log-export-e2e.mjs` (fresh orbit,
  **4166 / CDP 9364**, downloads captured via `Browser.setDownloadBehavior` to
  `out/studio/verify/output-log-export-e2e/downloads/`): **10/10**:
  - Output Log shows both buttons; after an apply + refresh rows include
    `apply` and the count text matches;
  - TXT (all): filename, header/exported_at/scene/revision=1/filter=all/counts;
    exported_logs == total_logs == DOM rows == line count; includes
    `studio.start` and `[success] … apply r1 …`;
  - level=success → JSON `-filtered.json`: export/version/exported_at/scene/
    filter/total/count/logs, count == filtered rows == logs.length, every log
    success, total == all rows;
  - search `apply` (level all) → TXT `-filtered.txt`, filter query `"apply"`,
    exported rows == DOM rows, every line contains apply;
  - zero-match level=error → JSON exported: count 0, logs [], total == all
    rows, filter level error;
  - transcript logs 已导出 Output Log for each export; no JS/console errors.
- Regressions: 28 Studio real-Chrome E2Es (**427 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-output-log-export-buttons.png`,
  `studio-output-log-export-final.png`.

## 3. Honest gaps

- Export covers only the **server audit log** (`/api/state.log`) filtered by
  the current level/search; it does not export the chat transcript/system
  messages, metrics counters, Job history, or a persistent queue; no CSV/XLSX/
  ZIP archive, no scheduled/automatic export, no "copy to clipboard".
- UI shows at most the newest 200 rows but export includes **all** filtered
  entries (counts in the header reflect that); filter state is in-memory (not
  persisted); downloads depend on browser download permissions; the export
  transcript line is a separate entry not included in the snapshot.
- Jobs remains **viewer-only** server counters — no persistent history,
  background job table/retry/cancel/progress, or log retention/rotation.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, keymap expansion; P2-2 legacy browser
  E2Es not re-run.
