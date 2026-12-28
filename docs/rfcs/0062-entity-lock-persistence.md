# RFC 0062 — Entity lock persistence + single-entity delete/transform protection

- Status: implemented (P2-50; Studio only)
- Date: 2026-12-29
- Related: P2-12 outliner locks (RFC 0024), P2-13/P2-14 drag guards, P2-19
  project rename, P2-49 checkpoint management; P2-50 report.
- Changes: `apps/studio/app.js`, new real-Chrome E2E. No server, scene or
  project schema change; no Rust change.

## 1. Why

P2-12 locks (`state.lockedEntities`, outliner lock button) were session-only:
a page reload, project open or scene switch silently dropped them, and only
viewport drags/group operations respected them. Two related gaps remained:

- the DETAILS `删除` button and the Delete key on a single locked entity
  bypassed the lock filter (`requestDeleteEntity` had no lock guard, while
  multi-delete already filtered locked ids);
- editing the locked entity's transform through the DETAILS numeric form
  (`set_transform`) was not blocked, contradicting the `不可变换` lock hint.

P2-50 persists locks per scene/project in the browser profile and closes those
two UI bypasses.

## 2. Storage and restore

- New localStorage key **`nx.studio.locks.v1`**:
  `{version:1, scenes:{"<scene key>":[entityId, ...]}}`. The scene key is the
  same `sceneShotKey()` used by camera-shot bookmarks
  (`state.server.scene_summary.id`, falling back to the title): e.g.
  `demos/scenes/orbit-showcase.json` or `projects/<name>.json`.
  Locks stay browser-profile local; they are **not** written to the scene or
  project JSON.
- `loadLocksStore` / `saveLocksStore` read/write the key (guarded try/catch).
  `persistSceneLocks()` writes the current `state.lockedEntities` (strings only)
  under the current scene key, or deletes that entry when the set is empty.
- `syncSceneLocksFromStore()` runs in `refreshSceneQuiet()` right after the
  scene payload is applied: it loads the entry for the current key, intersects
  it with the entities that actually exist in the scene, replaces
  `state.lockedEntities`, and persists only when the set changed (pruning
  stale ids). It therefore restores locks after reload/project open, and keeps
  them consistent across apply/undo/redo and scene switches.
- `migrateSceneLocks(oldKey, newKey)` runs next to `migrateSceneShots` when the
  **current project is renamed**: the old scene key's lock list is merged into
  the new key and the old entry removed.
- Opening a project/scene starts a new session with its own key: locks for the
  previous key stay in storage but do not leak into the new scene, and a fresh
  project key starts empty. Save As does not change the live session or its
  locks.
- `toggleEntityLock(id)` now calls `persistSceneLocks()`; if localStorage fails
  it still locks for the session and the message notes `localStorage 写入失败：
  仅本会话有效`.
- Locks are not part of scene history: undo/redo never adds or removes them.
  Deleting an entity prunes its lock on the next scene refresh; undoing that
  delete restores the entity **unlocked** (the lock record was already pruned).

## 3. Delete and transform protection

- `requestDeleteEntity(id, btn)` (DETAILS `删除` button and single-selection
  Delete key) now refuses locked ids before arming:
  `删除：<id> 已锁定，请先解锁（Outliner 锁图标）` — no two-step arm, no apply.
  `deleteEntity(id)` has the same guard as a second line of defence.
- Multi-selection delete already filters locked ids; if every selected entity
  is locked it logs `删除：选中的实体都已锁定，请先解锁`. Group drag, Alt-drag
  duplication and Alt+click duplication already skip locked entities.
- `applyEntityEdit(id)` now checks the assembled ops: when the entity is locked
  and any op is `set_transform`, the form is refused with
  `变换：<id> 已锁定，请先解锁（Outliner 锁图标）；非变换字段仍可编辑。` in
  `#entity-form-error` plus a transcript entry; no apply. If the form only
  changes non-transform fields (name, mesh/material/model/animator/etc.), it
  still applies — the lock is a transform/delete lock, not a full edit ban.
- Lock wording updated: lock button title `锁定实体 <id>（本机持久化，按场景/
  项目；阻止变换与删除；不写入场景/undo）` / `解锁实体 <id>（本机持久化；
  允许变换与删除）`; viewport hint `🔒 已锁定 <id> · 点击 Outliner 锁图标解锁 ·
  不可变换/删除`; transcript `已锁定 <id>：本机持久化（按场景/项目；阻止变换与
  删除；…）` / `已解锁 <id>：恢复变换与删除`.
- Not blocked by design/limitation: prompt/LLM applies, MCP/API edits, scene
  undo/redo and checkpoint restore operate on the scene server-side and do not
  know about browser locks; visibility toggles, rename/material/light fields,
  copy/duplicate and the Outliner selection/lock buttons themselves still work
  for locked entities.

## 4. Verification

- New real-Chrome `browser-entity-lock-persistence-e2e.mjs` (fresh orbit,
  **4146 / CDP 9384**): **16/16**:
  - fresh orbit: no lock key, aria-pressed=false, hero gizmo handles present;
  - lock hero → `locks.scenes[orbitKey]=[hero_cube]`, aria=true, handles
    removed, hint `已锁定` + `不可变换/删除`, title `本机持久化` +
    `解锁实体`, transcript `已锁定 hero_cube…本机持久化`, revision 0;
  - lock ice_cube → `[hero_cube, ice_cube]`, two locked rows, hero stays
    primary/locked;
  - reload (new-page marker verified) → both locks restored, rows locked, no
    hero handles, hint locked, storage unchanged;
  - Delete key on locked hero → `删除：hero_cube 已锁定，请先解锁`; no arm, no
    apply, rev 0, hero exists; DETAILS `删除` button same (stays `删除`, no
    `btn-danger`), lock record intact;
  - DETAILS numeric transform (`translation-0` → 5) on locked hero → form
    error `变换：hero_cube 已锁定…非变换字段仍可编辑`, transcript, no apply,
    rev 0, hero x unchanged; reset form;
  - unlock hero → storage `[ice_cube]`, handles return, transcript `已解锁…
    恢复变换与删除`;
  - delete unlocked hero (two-step) → rev 1, hero gone, storage `[ice_cube]`,
    ice stays locked, transcript `已删除实体 hero_cube`;
  - scene undo → hero restored unlocked with handles, ice locked, storage
    `[ice_cube]`, rev 0 (locks not undoable);
  - Save As `lock-e2e`: 7 entities, no lock data in project JSON, live session
    orbit rev 0, storage `[ice_cube]`;
  - open project → new rev-0 session with empty project lock key, hero
    unlocked/handles, orbit entry `[ice_cube]` still in localStorage;
  - lock hero in project → `projects/lock-e2e.json=[hero_cube]`, rev 0;
  - rename current project → `projects/lock-e2e-r.json`: old key removed, new
    key `[hero_cube]`, UI still locked (no handles), rev 0, files renamed,
    transcript `已重命名项目`;
  - no uncaught JS exceptions / console errors.
- Regressions: all 46 prior Studio real-Chrome E2Es (683 checks) green; total
  **47 E2Es / 699 checks**. After the final numeric-form guard edit, the three
  lock-related suites (editor ergonomics, alt/group, alt+click duplicate) were
  re-run and stayed green (15/13/12) along with the new suite.
- Rust unchanged (Studio-only slice): **583 passed / 5 ignored**; server 150;
  MCP 10. Node mock **332/332**.
- Screenshots: `docs/nx/screenshots/studio-lock-locked.png`,
  `studio-lock-restored-after-reload.png`,
  `studio-lock-delete-blocked.png`, `studio-lock-project-renamed.png`.

## 5. Limits / not implemented

- Locks live only in the browser profile (`nx.studio.locks.v1`): not in the
  scene/project JSON, not in archive/project export, not in checkpoints, not
  synced across browsers/devices or users. Clearing site data loses them.
- Only the **current project rename** migrates the key. Deleting/trashing a
  project leaves its lock entry behind; creating/opening another project with
  the same name/path would inherit that old entry. External localStorage edits
  are not validated beyond entity existence.
- The server, prompt/LLM applies, MCP tools, undo/redo and checkpoint restore do
  not know about locks: they can transform or delete a locked entity. Lock is a
  client-side accidental-edit guard, not an authorization/permission system.
- Locked entities can still be selected, renamed, re-materialed, re-lit,
  hidden/shown, copied/duplicated (Ctrl+D/Alt duplication skip locked ids;
  the DETAILS 复制 button and material edits are not lock-gated) and edited
  through non-transform form fields; only transform (`set_transform` via gizmo,
  group drag, Alt-drag, numeric form) and delete (single/group/Delete key) are
  blocked.
- No multi-select lock/unlock, lock-all, lock list/manager, search, keyboard
  shortcut, or lock icons in the outliner filter/search; locked state is not
  shown in the rendered viewport image or checkpoints.
- Undoing a delete restores the entity unlocked (the lock record was pruned
  when the entity disappeared); undo/redo never change lock state.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
