# RFC 0061 — Checkpoint rename and two-step delete in the History tab

- Status: implemented (P2-49; server + Studio)
- Date: 2026-12-29
- Related: P2-36 History / Undo History tab (RFC 0048), P2-1 checkpoint
  snapshots persisted in the state file; P2-49 report.
- Changes: `nx_studio_server::{body,server,state,config}`, `apps/studio/**`, new
  Rust + real-Chrome tests. No scene/project schema change: checkpoints stay
  server-session snapshots persisted in the state file (not in project JSON).

## 1. Why

Checkpoints could be created and restored, but not managed: a mislabeled
checkpoint stayed mislabeled until the server restarted, and the only way to
drop one was to let FIFO eviction (capacity 64) push it out. P2-49 adds
**rename** and **two-step delete** for checkpoints in the History tab, without
touching the scene, revision, generation or undo/redo stacks.

## 2. HTTP API

### `POST /api/checkpoint-rename` — `{"id": "cp-1", "label": "new label"}`

- Body: object with exactly `id` and `label` (both required; unknown fields
  rejected). `id` follows the `/api/restore` rules: string, trimmed, non-empty,
  1..=128 characters (`MAX_MODEL_ID_CHARS`). `label`: string, max 120 characters
  (`MAX_CHECKPOINT_LABEL_CHARS`), trimmed and **must not be empty** (unlike the
  optional label of `POST /api/checkpoint`). Bad bodies → `400 E_BAD_REQUEST`.
- Unknown id → `404 E_CHECKPOINT_NOT_FOUND` (with `checkpoint: id`), state
  unchanged.
- Success → `200`, payload = the current state at top level + `checkpoint`
  summary (`{id,label,revision,generation}`) + a nested `state` copy.
- Only the label changes. Snapshot bytes, checkpoint order/ids, revision,
  generation, undo/redo stacks and the selected model are untouched; the change
  is appended to the audit log as event `checkpoint.rename` (with
  `checkpoint`, revision and generation fields) and immediately persisted via
  `persist_now("checkpoint.rename")`.

### `POST /api/checkpoint-delete` — `{"id": "cp-1"}`

- Body: exactly `{"id": "..."}`; same id rules; `400` on bad bodies, `404
  E_CHECKPOINT_NOT_FOUND` on an unknown id.
- Success → `200`, payload = state + `deleted` summary + nested `state`.
- The checkpoint is removed from the list; remaining order is preserved.
  Nothing else changes (scene/revision/generation/undo/redo untouched); log
  event `checkpoint.delete` (message includes the removed label and remaining
  count); persisted immediately via `persist_now("checkpoint.delete")`.
- The id is not reused (`checkpoint_seq` is monotonic and only skipped over
  occupied ids). A deleted checkpoint cannot be restored: `POST /api/restore`
  returns `404 E_CHECKPOINT_NOT_FOUND`; other checkpoints still restore.
- Both routes are POST-only (`405 E_METHOD_NOT_ALLOWED` + `Allow: post`), are
  listed in the unknown-route hint, `--help`/USAGE and the server help text.

## 3. Studio UI (History / Undo History tab)

- Each `.history-checkpoint` row now has an action group
  `.history-checkpoint-actions`: `恢复` (unchanged `.history-checkpoint-restore`),
  `重命名` (`.history-checkpoint-rename`, `data-checkpoint-id`) and `删除`
  (`.history-checkpoint-delete`, `data-checkpoint-id`).
- **Rename**: clicking `重命名` sets `state.checkpointRenameId = id`, marks the
  row `.is-renaming`, disables that row's rename button and renders an inline
  form `.history-checkpoint-rename-form`:
  `#history-checkpoint-rename-input` (maxlength 120, prefilled with the current
  label, focused/selected, `aria-label="检查点 <id> 新标签"`), `保存`
  (`#history-checkpoint-rename-save`, submit) and `取消`
  (`#history-checkpoint-rename-cancel`). Enter saves; Escape cancels; `取消`
  closes without a request. A whitespace-only or >120-character label is
  rejected locally in `#history-checkpoint-error` (no API call, form stays).
- **Delete**: two-step. First click arms `state.checkpointDeleteArmed = id`:
  the button becomes `确认删除`, gains `btn-danger`, and its title says to click
  again; a 4 s timer disarms it. The second click sends the delete. Arming and
  renaming are mutually exclusive. The arm is client memory only and clears on
  reload/close.
- Both operations run under `state.busy = 'checkpoint'` (controls disabled
  while in flight): `POST`, `applyServerState(payload.state)` when present,
  `refreshSceneQuiet()` to reload checkpoints, transcript entries:
  - `已重命名检查点 <id> →「<label>」（仅标签；不改快照/顺序/revision/generation/undo）`
  - `已删除检查点 <id>（<label>）：快照移除，不可恢复；场景/revision/generation/undo 不变`
  - failures append `重命名检查点失败：…` / `删除检查点失败：…`; on `404`
    the edit/arm state is cleared and the list refreshes (stale-row case).
- The Status tab still shows the restore-only checkpoint list and gains a
  `#checkpoint-manage-note` pointing to the History tab for rename/delete.
- Rename/delete are NOT pushed to undo/redo, are not Jobs timeline rows (those
  only record client apply/undo/redo/restore/checkpoint/save-project ops) and
  are recorded only in the server audit log (`checkpoint.rename` /
  `checkpoint.delete`).

## 4. Verification

- New `server::tests::checkpoint_rename_and_delete_over_http` (persistence
  enabled): seeds cp-1..cp-3; rename trims/labels, response shape, order,
  revision/generation/undo untouched, log event, persisted label; unknown id
  404; 9 bad bodies 400; delete removes cp-2, keeps cp-1/cp-3 order, response
  `deleted` summary, revision/undo untouched, log event, persisted removal;
  deleted cp-2 restore → 404; bad delete bodies 400. New `body.rs` parser tests
  for rename/delete (`checkpoint_rename_requires_id_and_non_empty_label`,
  `checkpoint_delete_requires_a_single_id`). Full 12-package suite: **583
  passed / 0 failed / 5 ignored** (P2-48: 580; +3). `nx_studio_server --lib`:
  150 passed.
- New real-Chrome `browser-checkpoint-management-e2e.mjs` (fresh orbit, **4147
  / CDP 9383**): **17/17**:
  - 3 seeded checkpoints listed in order with 恢复/重命名/删除 actions; Status
    tab lists them (newest first) and its note points to History;
  - rename form opens prefilled/focused with aria label and `.is-renaming`;
    whitespace-only label rejected inline, form stays, label unchanged, no busy;
  - rename cp-2 → 乙 · 重命名 and cp-3 → 丙 · 重命名: UI + `GET /api/scene`,
    order/ids preserved, revision/generation/undo untouched, transcript logs;
    cancel on cp-1 leaves 甲 unchanged;
  - first 删除 click arms 确认删除 + btn-danger + 再次点击 title, no deletion;
    4 s timeout disarms; second click removes cp-2 (2 rows cp-1/cp-3), API
    checkpoints [cp-1, cp-3], revision/generation 0, no undo, transcript logs;
  - deleted cp-2 restore → 404; restoring cp-1 still works (revision 1,
    remaining checkpoints intact, renamed labels kept, transcript);
  - reload: 2 checkpoints persist with renamed labels (cp-3 丙 · 重命名, cp-2
    gone), checkpoint stat 2, revision 1;
  - stale row: API deletes cp-3 behind the UI; renaming stale cp-3 → 404,
    transcript error, list refreshes to cp-1 only, busy cleared, revision 1;
  - API overlong rename label → 400 (label unchanged), unknown delete → 404;
    audit log contains `checkpoint.rename:cp-2/cp-3` and
    `checkpoint.delete:cp-2/cp-3`; no JS exceptions/console errors.
- Regressions: all 45 prior Studio real-Chrome E2Es (666 checks) green; total
  **46 E2Es / 683 checks**; Node mock **332/332**.
- Screenshots: `docs/nx/screenshots/studio-checkpoint-rename-inline.png`,
  `studio-checkpoint-delete-armed.png`, `studio-checkpoint-management-done.png`.

## 5. Limits / not implemented

- Management lives only in the **History / Undo History** tab; the Status tab
  remains restore-only (a note points to History).
- Delete is irreversible: no checkpoint trash, no undo/redo for rename/delete,
  no bulk delete / clear-all / multi-select, no reorder, no label history or
  duplicate-label check, no timestamp display (the checkpoint summary still has
  only id/label/revision/generation), no compare/diff or export/import of
  checkpoints, no thumbnails, no search/filter.
- Checkpoints remain server-session snapshots persisted in the state file
  (FIFO 64): opening another scene/project resets them; restarting the server
  resumes the persisted list; rename/delete persist across restart while the
  id sequence is not reset.
- No per-checkpoint version/ETag: concurrent rename/delete from two clients is
  last-write-wins (the stale-row 404 path refreshes the list, it does not
  merge). Loopback single-user server only.
- Rename/delete are not Jobs timeline entries (audit log only); the History
  timeline still shows only apply/undo/redo/restore/checkpoint.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
