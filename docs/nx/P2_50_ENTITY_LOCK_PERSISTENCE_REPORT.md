# P2-50 Report — Entity lock persistence + single-entity delete/transform protection

> **Follow-up:** P2-51 adds local shot-library undo/redo (`#shot-undo` /
> `#shot-redo`, 9 recorded operations, per-scene in-memory stacks, redo cleared
> by a new local mutation); all 48 E2Es / 716 checks pass. See
> `P2_51_SHOT_LIBRARY_UNDO_REDO_REPORT.md` and RFC 0063.

- Date: 2026-12-29
- Baseline: P2-49 code `4a44e5a` / docs `64c7f88` (Rust 583 / 5 ignored; server
  150; MCP 10; 46 Studio E2Es 683 checks; mock 332; CI run `52342533991` 5/5)
- Goal round 27/28. Closes the “lock persistence / delete protection” gap:
  outliner entity locks are now persisted per scene/project in
  `nx.studio.locks.v1`, restored on reload/project open, migrated when the
  current project is renamed, and pruned to existing entities. A locked entity
  is now also refused by the DETAILS `删除` button, the Delete key on a single
  selection, and the DETAILS numeric transform form (`set_transform`); group
  delete/drag guards and lock wording are aligned.
- Studio only (`apps/studio/**` + new E2E); no server, scene or project schema
  change; no Rust change.

## 1. Result

![刷新后锁定恢复：Outliner 中 hero_cube / ice_cube 均为锁定图标（无手柄），视口提示「已锁定 hero_cube · 点击 Outliner 锁图标解锁 · 不可变换/删除」](screenshots/studio-lock-restored-after-reload.png)

![删除被拦截：锁定 hero_cube 时 DETAILS「删除」与 Delete 键都不会进入两步确认/提交，转录提示「删除：hero_cube 已锁定，请先解锁（Outliner 锁图标）」](screenshots/studio-lock-delete-blocked.png)

![当前项目重命名 lock-e2e → lock-e2e-r：项目卡、标题/路径更新，锁定记录随之迁移（old key 删除、new key=[hero_cube]）](screenshots/studio-lock-project-renamed.png)

- Storage (`nx.studio.locks.v1`): `{version:1, scenes:{"<scene key>":[id...]}}`,
  key = same `sceneShotKey()` as camera shots (`demos/scenes/...json` /
  `projects/<name>.json`). `persistSceneLocks` writes/removes the entry from
  `state.lockedEntities`; `syncSceneLocksFromStore` runs in
  `refreshSceneQuiet` (after the scene payload), intersects with existing
  entities, replaces the Set and persists only when it changed (prunes stale
  ids); `migrateSceneLocks` merges the old key into the new one when the
  current project is renamed (called next to `migrateSceneShots`).
- Behaviour:
  - reload / project open restores locks (per key; a different scene/project
    does not inherit the previous scene's locks; Save As keeps the live key);
  - unlock/remove updates storage; localStorage failure still locks for the
    session and says `localStorage 写入失败：仅本会话有效`;
  - undo/redo never changes locks; deleting an entity prunes its lock on the
    next scene refresh, so undo restores it unlocked;
  - titles/hints/messages updated: `本机持久化（按场景/项目；阻止变换与删除；不写入
    场景/undo）`, `解锁实体 …（本机持久化；允许变换与删除）`, viewport hint
    `…不可变换/删除`.
- Protection:
  - `requestDeleteEntity` + `deleteEntity` refuse locked ids:
    `删除：<id> 已锁定，请先解锁（Outliner 锁图标）`; no two-step arm, no apply.
    Multi-delete already filters locked (and logs `删除：选中的实体都已锁定，
    请先解锁`); group drag / Alt-drag / Alt+click already skip locked.
  - `applyEntityEdit` refuses only when the assembled ops contain
    `set_transform` and the entity is locked: `变换：<id> 已锁定，请先解锁
    （Outliner 锁图标）；非变换字段仍可编辑。` in `#entity-form-error` +
    transcript; non-transform fields (name/mesh/material/model/animator/…)
    still apply.
- New E2E `browser-entity-lock-persistence-e2e.mjs` (fresh orbit, 4146 / CDP
  9384): **16/16** — fresh state; lock hero + ice (storage/aria/rows/hint/title/
  transcript, rev 0); reload restores both (new-page marker verified); Delete
  key + DETAILS 删除 refusal on locked hero; DETAILS numeric transform refusal
  (form error/transcript/no apply/x unchanged); unlock returns handles;
  two-step delete of unlocked hero (rev 1, storage `[ice_cube]`); undo restores
  hero unlocked with handles (locks not undoable); Save As project has no lock
  data + orbit entry retained; opening project = new rev-0 session with empty
  project key, hero unlocked; lock hero in project keyed under
  `projects/lock-e2e.json`; rename current project migrates key to
  `projects/lock-e2e-r.json` (old key gone, new key `[hero_cube]`, UI still
  locked, rev 0, files renamed); no JS/console errors.
- Regressions: 46 prior Studio E2Es (683 checks) green; total **47 E2Es / 699
  checks**. After the final numeric-form guard edit, the three lock-related
  suites (editor ergonomics 15/15, alt/group 13/13, alt+click 12/12) were
  re-run and stayed green with the new suite (16/16).
- Rust unchanged (Studio-only): **583 passed / 5 ignored**; server 150; MCP 10.
  Node mock **332/332**.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome entity lock persistence E2E | **16/16** |
| Lock-related prior E2Es re-run after final guard | 15/15 + 13/13 + 12/12 |
| Prior 46 Studio E2Es | 683 checks green (unchanged baseline) |
| **47 Studio real-Chrome E2Es total** | **699 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **583 passed / 0 failed / 5 ignored** (unchanged; Studio-only) |
| `nx_studio_server --lib` / `nx_mcp` | 150 / 10 |
| GitHub Actions `nx-ci` | run `52347774468` (commit `90f691a`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/entity-lock-persistence-e2e/` (result JSON,
`lock-locked.png`, `lock-restored-after-reload.png`,
`lock-delete-blocked.png`, `lock-project-renamed.png`).

## 3. Files changed

- `apps/studio/app.js`: `LOCKS_STORAGE_KEY`; `loadLocksStore` /
  `saveLocksStore` / `persistSceneLocks` / `syncSceneLocksFromStore` /
  `migrateSceneLocks`; `toggleEntityLock` persists + new wording; lock
  title/hint; `refreshSceneQuiet` sync; project-rename migration;
  `requestDeleteEntity`/`deleteEntity` lock guards; `applyEntityEdit`
  `set_transform` guard.
- New E2E
  `crates/nx_studio_server/scripts/browser-entity-lock-persistence-e2e.mjs`.
- Docs/screenshots: RFC 0062, this report, README/USER_GUIDE/plan/demos README,
  P2-49 follow-up, P2_12 report + RFC 0024 follow-up;
  `studio-lock-{locked,restored-after-reload,delete-blocked,project-renamed}.png`.

## 4. Still NOT implemented (honest)

- Locks are browser-profile localStorage only: not in the scene/project JSON,
  archive export, checkpoints, or sync; clearing site data loses them. Only the
  **current project rename** migrates the key — trashing/deleting a project
  leaves its lock entry, and a new project reusing the same name/path would
  inherit it.
- The server, prompt/LLM applies, MCP tools, undo/redo and checkpoint restore
  ignore locks; this is an accidental-edit guard, not permissions/multi-user
  auth. Locked entities can still be renamed, re-materialed, re-lit,
  hidden/shown, copied (DETAILS 复制), and edited through non-transform form
  fields; only transform (`set_transform`) and delete are blocked.
- No multi-select lock/unlock, lock-all, lock manager/list/filter, shortcut,
  or lock indication in the rendered viewport image/checkpoints.
- Undo of a delete restores the entity unlocked (lock record pruned when it
  disappeared); undo/redo never change locks.
- E2E timeouts rely on page-level markers after reload/open-project (stale DOM
  no longer satisfies the waits); the first run found only harness selector
  mistakes (lock button is a sibling of `.entity-row`) and a substring check
  matching `btn-danger-ghost`, all fixed in the E2E.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
