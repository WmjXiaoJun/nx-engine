# RFC 0048 — 历史 / Undo History tab: undo/redo + checkpoints + Jobs timeline

- Status: implemented (P2-36, reference-aligned Undo History tab; server stack has no per-step labels)
- Date: 2026-12-21
- Reference: user-provided Talos editor UI screenshot (bottom tabs Activity /
  Jobs / Content / Library / Output Log / Undo History / Profiler / Animator).
  Related: RFC 0033 (history/checkpoints in 状态), RFC 0046 (Jobs journal),
  P2_36 report.
- Studio-only (`apps/studio/**`); no server/schema change (reuses
  `/api/undo`, `/api/redo`, `/api/checkpoint`, `/api/restore`).
- **Follow-up (P2-49, RFC 0061):** checkpoint rows in this tab now support
  rename and two-step delete (`POST /api/checkpoint-rename` /
  `/api/checkpoint-delete`; inline form, 4 s arm; persisted + audited;
  scene/revision/generation/undo untouched). The Status tab remains
  restore-only.

## 1. Tab / panel

- New drawer tab `data-drawer-tab="history"` label **历史 / Undo History**,
  statusbar `历史`, panel `zone-history` with `#history-title`, `#history-meta`,
  `#history-body`; Profiler renumbered to 09. `setDrawerTab` accepts `history`;
  `renderAll` re-renders it while active (so undo/redo/checkpoint/restore
  results and new Jobs rows show up).
- Positioned between 作业历史 / Jobs and 性能 / Profiler. Existing 状态 tab
  (history/checkpoints) is still present; both operate on the same server state.

## 2. Contents

- Stats `[data-history-stat]`: `undo_depth` (server SceneStore undo stack
  length), `can_undo` (是/否), `can_redo` (是/否), `checkpoints` count,
  `revision`. `#history-meta` = `撤销深度 N · 可重做 是/否 · 检查点 C`.
- Honest note: undo/redo are server `SceneStore` snapshots with only
  depth/can_undo/can_redo (no per-step labels); checkpoints are in the current
  server session (open scene/load project clears them); the operation timeline
  comes from the local Jobs journal (localStorage, max 100, persists reload) and
  is **not** a server history you can jump to/diff at any revision.
- Toolbar: `#history-undo-btn` ↶ 撤销 (calls `undoLast()`, disabled when busy or
  `!can_undo`), `#history-redo-btn` ↷ 重做 (calls `redoLast()`), checkpoint form
  `#history-checkpoint-label` (maxlength 64, Enter also submits) +
  `#history-checkpoint-btn` ＋ 创建检查点 → `createCheckpoint(labelInput.value)`.
  `createCheckpoint(labelOverride)` gained an optional string label (existing
  状态 tab input still works when no override is passed).
- Checkpoints: `#history-checkpoint-list` with `.history-checkpoint
  [data-checkpoint-id]` (label, `id · revision · generation · created_at`) and
  `.history-checkpoint-restore[data-checkpoint-id]` 恢复 (disabled busy) →
  `restoreCheckpoint(id)`; `#history-checkpoint-empty` when none.
- Timeline: latest 30 `state.jobs` entries with kind in
  apply/undo/redo/restore/checkpoint (save-project excluded) → `.history-row
  [data-kind][data-status][data-revision]` with time / kind label + raw kind /
  成功|失败 / `rN` or `rA→rB` / detail; `#history-empty` when none. Clearing the
  Jobs journal (作业历史 / Jobs → 清空作业历史) clears this timeline too.
- All existing transcript/server-audit logging from undoLast/redoLast/
  createCheckpoint/restoreCheckpoint is unchanged; new `/api/undo` etc. calls are
  also journaled by the P2-34 Jobs wrapper.

## 3. Verification

- New real-Chrome `browser-history-tab-e2e.mjs` (fresh orbit, **4161 / CDP
  9369**): **10/10**:
  - fresh tab: undo_depth 0 / can_undo 否 / can_redo 否 / 0 checkpoints /
    revision 0; undo/redo buttons disabled; empty timeline; honest note
    (`仅快照栈`, localStorage Jobs, checkpoint session-scoped, not jump/diff);
  - apply → timeline apply `0->1` `1 个操作`, undo_depth ≥1, 撤销 enabled;
  - in-tab 撤销 → rev0, can_undo 否/can_redo 是, undo disabled/redo enabled,
    undo row `1->0`; in-tab 重做 → rev1, newest-first `[redo 0->1, undo 1->0,
    apply 0->1]`, can_redo 否;
  - create checkpoint with label 历史点 → `.history-checkpoint` (id/label),
    checkpoint stat 1, checkpoint timeline row, transcript 已创建检查点;
  - edit to rev2 → restore button → rev3, hero back at checkpoint pose, restore
    timeline row, transcript 已恢复到检查点, checkpoint still 1;
  - reload → Jobs timeline + checkpoint persist (restore/checkpoint/apply rows,
    revision 3), tab still works; no JS/console errors.
- Regressions: 33 Studio real-Chrome E2Es (**486 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, output-log-
  export 10, profiler 11, shot-autosync 13, jobs-history 12, aabb-pivot 13,
  history 10, shell 25, assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshot: `docs/nx/screenshots/studio-history-tab.png`.

## 4. Honest gaps

- No per-step undo/redo labels or stack browser from the server (`SceneStore`
  only exposes `undo_depth/can_undo/can_redo`); cannot jump/revert to an
  arbitrary past step or view a per-step Diff; timeline is the local Jobs
  journal (client localStorage, max 100, 30 shown, excludes save-project and
  non-journaled mutations); clearing Jobs clears timeline; checkpoints are
  session-scoped (no persistence across open scene/reload restart of server, no
  delete/rename), no queue of auto-checkpoints; undo/redo buttons disabled while
  busy; no keyboard shortcut addition/help-card update; History duplicates the
  existing 状态 tab's checkpoint UI.
- Reference UI still missing: Activity / Content / Library / Animator tabs;
  Profiler is client `api()` timings only (not 60 fps GPU); Jobs is a client
  localStorage journal (not a server queue); hierarchy/parent-child,
  vertex/edge snapping, true ring occlusion, crossfade/frame-accurate shot
  playback, clip/track management, F-curves, autokey, live animation
  evaluation, live 60 fps viewport/frame streaming, project assets/thumbnails,
  keymap expansion; P2-2 legacy browser E2Es not re-run.
