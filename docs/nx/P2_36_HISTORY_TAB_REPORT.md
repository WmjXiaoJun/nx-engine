# P2-36 Report — 历史 / Undo History tab: undo/redo buttons, checkpoints, Jobs timeline

> **Follow-up:** P2-37 adds the large viewport layout (default-collapsed drawer
> + 铺满 mode); all 34 E2Es pass. See `P2_37_LARGE_VIEWPORT_LAYOUT_REPORT.md`
> and RFC 0049.
>
> **P2-49 follow-up:** checkpoint rows in this tab can now be renamed and
> two-step deleted (`POST /api/checkpoint-rename` / `POST /api/checkpoint-delete`,
> inline form, 4 s arm, persisted + audited; scene/revision/generation/undo
> untouched); all 46 E2Es / 683 checks pass. See
> `P2_49_CHECKPOINT_MANAGEMENT_REPORT.md` and RFC 0061.

- Date: 2026-12-21
- Baseline: P2-35 code `9381314` / docs `fcd4761` (Rust 573 / 5 ignored; server
  147; MCP 10; 32 Studio E2Es 476 checks; mock 332; CI run `50759575980` 5/5)
- Goal round 16/16 (final). Following the user-supplied Talos screenshot
  (Undo History tab), adds a **历史 / Undo History** tab consolidating the
  server undo/redo state, checkpoint create/restore, and the local Jobs-journal
  operation timeline, with in-tab 撤销/重做 buttons. No server change; gaps
  listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![历史 / Undo History tab: 撤销深度 1 / 可撤销 是 / 可重做 否 / 检查点 1 / revision 1; checkpoint 历史点; 撤销/重做/创建检查点](screenshots/studio-history-tab.png)

- New drawer tab `历史 / Undo History`, statusbar `历史`, panel `zone-history`
  (`#history-body`, `#history-meta`); Profiler renumbered 09. Between Jobs and
  Profiler. Existing 状态 tab still exists.
- `renderHistory()`:
  - stats `[data-history-stat]`: undo_depth / can_undo / can_redo / checkpoints
    / revision; `#history-meta` = `撤销深度 N · 可重做 是/否 · 检查点 C`;
  - honest note: server `SceneStore` snapshots only (depth/can flags, no
    labels); checkpoints are current-session server state; timeline comes from
    local Jobs journal (localStorage ≤100, refresh-persistent, not jump/diff);
  - `#history-undo-btn` / `#history-redo-btn` call `undoLast()` / `redoLast()`
    (disabled when busy or can't undo/redo); `#history-checkpoint-label` +
    `#history-checkpoint-btn` call `createCheckpoint(labelInput.value)` (new
    optional `labelOverride` argument; 状态 tab callers unchanged);
  - checkpoints list `.history-checkpoint[data-checkpoint-id]` with label/meta
    + `.history-checkpoint-restore[data-checkpoint-id]` → `restoreCheckpoint`;
    `#history-checkpoint-empty` when none;
  - timeline latest 30 `state.jobs` kinds apply/undo/redo/restore/checkpoint
    (save-project excluded) → `.history-row[data-kind][data-status]
    [data-revision]` (time/kind/成功|失败/rev/detail); `#history-empty` when none.
- New E2E `browser-history-tab-e2e.mjs` (4161 / CDP 9369): **10/10** — fresh
  empty state/disabled buttons/honest note; apply → row (`0->1`, 1 个操作),
  undo_depth≥1/撤销 enabled; in-tab undo → rev0/`1->0`/can flags; in-tab redo →
  rev1/newest-first `[redo, undo, apply]`; create checkpoint `历史点` →
  checkpoint row/stat 1/timeline row/transcript; edit rev2 → restore → rev3,
  hero back to checkpoint pose, restore row, transcript; reload → timeline +
  checkpoint persist (revision 3); no JS/console errors.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome History tab E2E | **10/10** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Jobs history / AABB pivot / history | 12 / 13 / 10 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **33 Studio real-Chrome E2Es total** | **486 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50762767252` (commit `107450c`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/history-tab-e2e/` (result JSON +
`history-tab.png`).

## 3. Files changed

- `apps/studio/index.html`: `data-drawer-tab="history"` tab + statusbar `历史`;
  `zone-history` panel (`#history-title`, `#history-meta`, `#history-body`);
  profiler renumbered 09.
- `apps/studio/app.js`: els `historyBody`/`historyMeta`; `renderHistory()`
  (stats, note, in-tab undo/redo, checkpoint form/list/restore, timeline rows);
  `setDrawerTab`/`renderAll` hooks; `createCheckpoint(labelOverride)` optional
  label argument.
- `apps/studio/style.css`: `.history-*` styles.
- New E2E `crates/nx_studio_server/scripts/browser-history-tab-e2e.mjs`.
- Docs/screenshot: RFC 0048, this report, README/USER_GUIDE/plan/demos README,
  P2_35 follow-up; `studio-history-tab.png`.

## 4. Still NOT implemented (honest)

- No per-step undo/redo labels/stack browser from the server (only depth and
  can flags); no jump/revert to an arbitrary past step or per-step Diff;
  timeline is the local Jobs journal (≤100, 30 shown, excludes save-project and
  non-journaled mutations; clearing Jobs clears it); checkpoints are
  session-scoped (cleared on open scene/load project; no delete/rename/auto
  checkpoints); undo/redo buttons disabled while busy; no new keyboard shortcut/
  help-card update; checkpoint UI duplicates 状态 tab.
- Reference UI still missing: Activity / Content / Library / Animator tabs;
  Profiler is client `api()` timings only (not 60 fps GPU); Jobs is a client
  localStorage journal (not a server queue); hierarchy/parent-child,
  vertex/edge snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, project assets/thumbnails,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
