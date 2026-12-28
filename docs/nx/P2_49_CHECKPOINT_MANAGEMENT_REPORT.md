# P2-49 Report — Checkpoint rename + two-step delete in the History tab

> **Follow-up:** P2-50 adds entity lock persistence + single-entity
> delete/transform protection (`nx.studio.locks.v1`, reload restore,
> project-rename migration, Delete button/key and numeric transform guards);
> all 47 E2Es / 699 checks pass. See
> `P2_50_ENTITY_LOCK_PERSISTENCE_REPORT.md` and RFC 0062.

- Date: 2026-12-29
- Baseline: P2-48 code `e990352` / docs `8068e8b` (Rust 580 / 5 ignored; server
  147; MCP 10; 45 Studio E2Es 666 checks; mock 332; CI run `52337368743` 5/5)
- Goal round 26/28. Closes the “no checkpoint delete/rename” gap: checkpoints
  can be renamed in place and deleted with a two-step confirm from the History /
  Undo History tab, via `POST /api/checkpoint-rename` / `POST
  /api/checkpoint-delete`. Neither operation touches the scene, revision,
  generation or undo/redo stacks; both persist the state file and log audit
  events. Deleted checkpoints can no longer be restored.
- Server (`nx_studio_server::{body,server,state,config}`) + Studio History/Status
  tabs + new Rust and real-Chrome tests. No scene/project schema change.

## 1. Result

![历史 / Undo History：检查点行新增 恢复 / 重命名 / 删除；cp-3 内联重命名表单（预填 丙、保存/取消），cp-2 已改名为 乙 · 重命名](screenshots/studio-checkpoint-rename-inline.png)

![两步删除已触发：cp-2 的按钮变为红色「确认删除」（再次点击才删除；4 秒后自动解除）](screenshots/studio-checkpoint-delete-armed.png)

![管理后刷新：cp-2 已删除，保留 cp-1（甲）与 cp-3（丙 · 重命名），检查点计数 2、revision 1](screenshots/studio-checkpoint-management-done.png)

- Server API:
  - `POST /api/checkpoint-rename {id,label}`: `id` trimmed 1..=128 (same as
    `/api/restore`), `label` required/trimmed 1..=120 (empty or whitespace
    rejected; create's label stays optional); body must be exactly those two
    fields. 200 → state + `checkpoint` summary + nested `state`; unknown id →
    404 `E_CHECKPOINT_NOT_FOUND`; bad body → 400. Only the label changes:
    snapshot/order/ids/revision/generation/undo/selected model untouched; audit
    log `checkpoint.rename`; `persist_now`.
  - `POST /api/checkpoint-delete {id}`: same id rules; 200 → state + `deleted`
    summary + nested `state`; removes one snapshot, preserves remaining order;
    scene/revision/generation/undo untouched; audit log `checkpoint.delete`
    (removed label + remaining count); `persist_now`; id not reused
    (`checkpoint_seq` monotonic); restore of the deleted id → 404, other
    checkpoints restore normally.
  - Routes POST-only with method guards; added to the unknown-route hint,
    `--help`/USAGE (`config.rs`) and the server route help.
  - Parser tests (`body.rs`): rename requires id + non-empty label, trims,
    enforces 120-char/128-char limits, rejects unknown fields/null/non-string;
    delete requires exactly one id. HTTP test
    `checkpoint_rename_and_delete_over_http` (persistence enabled): ordering,
    response shape, revision/generation/undo untouched, audit log events,
    persisted label/removal, 404/400 paths, deleted-id restore 404.
- Studio UI (History / Undo History tab):
  - Row actions `恢复 / 重命名 / 删除` (`.history-checkpoint-actions`);
    inline rename form (`#history-checkpoint-rename-input` prefilled/focused,
    maxlength 120, `aria-label="检查点 <id> 新标签"`, `保存`/`取消`, Enter saves,
    Esc cancels, row `.is-renaming`); whitespace/overlong label rejected inline
    in `#history-checkpoint-error` with no request.
  - Two-step delete: first click → `确认删除` + `btn-danger` + 再次点击 title,
    4 s auto-disarm; second click → `POST /api/checkpoint-delete`; arm and
    rename are mutually exclusive; arm is memory-only.
  - Both ops run under `busy='checkpoint'`, apply the returned state, refresh
    `scene.checkpoints`, and log `已重命名检查点 …` / `已删除检查点 …`; 404 on a
    stale row logs `重命名检查点失败` / `删除检查点失败`, clears edit/arm state and
    refreshes the list.
  - Status tab keeps its restore-only list and gains `#checkpoint-manage-note`
    pointing to the History tab for rename/delete.
- New E2E `browser-checkpoint-management-e2e.mjs` (fresh orbit, 4147 / CDP
  9383): **17/17** — 3 checkpoints listed/ordered with actions; Status note;
  inline form prefill/focus/aria/is-renaming; whitespace reject; rename cp-2
  and cp-3 persisted in UI + API with order/revision/undo untouched; cancel;
  two-step arm + 4 s disarm + confirm delete cp-2; deleted restore 404;
  restore cp-1 still rev 1 with remaining labels; reload keeps renamed cp-3
  and deleted cp-2 (stat 2, rev 1); stale row 404 refresh; overlong rename 400
  and unknown delete 404; audit log contains `checkpoint.rename:cp-2/cp-3` +
  `checkpoint.delete:cp-2/cp-3`; no JS/console errors.
- Rust: new parser tests (2) + HTTP test (1); full 12-package suite **583
  passed / 0 failed / 5 ignored** (580 + 3); `nx_studio_server --lib` 150; MCP 10.
- Regressions: 45 prior Studio E2Es (666 checks) green; total **46 E2Es / 683
  checks**; mock **332/332**.

## 2. Verification

| Check | Result |
|---|---|
| New `nx_studio_server` parser + HTTP tests | 3 (147 → 150 lib tests) |
| Rust 12-package suite | **583 passed / 0 failed / 5 ignored** |
| New real-Chrome checkpoint management E2E | **17/17** |
| Prior 45 Studio E2Es | 666 checks green (unchanged) |
| **46 Studio real-Chrome E2Es total** | **683 checks green** |
| Node mock smoke | 332/332 |
| GitHub Actions `nx-ci` | run `52342533991` (commit `4a44e5a`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/checkpoint-management-e2e/` (result JSON,
`checkpoint-management-rows.png`, `checkpoint-rename-inline.png`,
`checkpoint-delete-armed.png`, `checkpoint-management-done.png`).

## 3. Files changed

- `crates/nx_studio_server/src/body.rs`: `parse_checkpoint_rename_body`,
  `parse_checkpoint_delete_body` + parser tests.
- `crates/nx_studio_server/src/state.rs`: `rename_checkpoint`,
  `delete_checkpoint` (logs + persistence + response).
- `crates/nx_studio_server/src/server.rs`: routes + handlers; method guards test;
  `checkpoint_rename_and_delete_over_http`; API hint; help text.
- `crates/nx_studio_server/src/config.rs`: USAGE endpoint list + test.
- `apps/studio/app.js`: checkpoint rename/delete state, helpers, functions;
  History row actions/inline form/error; Status note.
- `apps/studio/style.css`: `.history-checkpoint-actions`,
  `.history-checkpoint.is-renaming`, `.history-checkpoint-rename-form`,
  `.history-checkpoint-rename-input`.
- New E2E
  `crates/nx_studio_server/scripts/browser-checkpoint-management-e2e.mjs`.
- Docs/screenshots: RFC 0061, this report, README/USER_GUIDE/plan/demos README,
  P2-48 follow-up; `studio-checkpoint-{rename-inline,delete-armed,management-done}.png`.

## 4. Still NOT implemented (honest)

- Management only in the History / Undo History tab; the Status tab list stays
  restore-only (note added).
- Delete is irreversible: no checkpoint trash/restore, no undo/redo for
  rename/delete, no bulk delete/clear-all/multi-select, no reorder, no label
  history/duplicate check, no timestamps (summary still id/label/revision/
  generation), no compare/diff, no export/import, no thumbnails, no search.
- Rename/delete are not Jobs timeline rows (audit log only); the History
  timeline still shows only apply/undo/redo/restore/checkpoint.
- No per-checkpoint version/ETag: two clients editing concurrently are
  last-write-wins (the stale row's 404 refreshes the list; no merge). Loopback
  single-user server only.
- Checkpoints remain in-memory session snapshots persisted in the state file
  (FIFO 64): opening another scene/project resets them; restart resumes the
  persisted list (renames/deletes persist); deleted ids are never reused.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
