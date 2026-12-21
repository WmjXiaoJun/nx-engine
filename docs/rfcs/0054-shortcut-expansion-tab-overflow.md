# RFC 0054 — Shortcut expansion (11 remappable actions) + single-row drawer tabs

- Status: implemented (P2-42, polish slice: close the long-listed “keymap
  expansion” gap and fix the 12-tab drawer bar wrapping introduced by the
  Content/Library/Animator tabs)
- Date: 2026-12-21
- Related: RFC 0049 (large viewport layout), RFC 0053 (Animator), P2-42 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Remappable keymap: 6 → 11 actions

- `DEFAULT_KEYMAP` / `KEYMAP_ACTIONS` (single letters a–z, existing conflict
  rules unchanged):
  - existing: move=w, rotate=e, scale=r, select=q, space=x, frame=f
  - new: **maximize=m** (铺满视口), **duplicate=d** (复制选中实体),
    **undo=z** (撤销), **redo=y** (重做), **save=s** (保存项目)
- Global keydown (already guards `ctrl/meta/alt`, inputs/textarea/select/
  contentEditable): dispatches new actions to `toggleViewportMaximized()`,
  `duplicateSelectedEntities()`, `undoLast()`, `redoLast()`,
  `saveCurrentProjectFile()`.
  - Ctrl+Z / Ctrl+Y / Ctrl+D / Ctrl+S remain separate fixed combos and are
    unchanged; single letters run only without modifiers and outside typing.
  - `s` on a built-in scene opens the same 另存为项目 modal as Ctrl+S (no silent
    save); on a saved project it saves to the current project.
- **Backward compatibility** (`loadPrefs`): old saved prefs with only the
  original 6 actions are no longer rejected; missing actions are filled from
  `DEFAULT_KEYMAP` (invalid letters/duplicates still reject the whole map).
  Old custom remaps (e.g. move=g, select=h, frame=j) are preserved and new
  actions get defaults (m/d/z/y/s).
- Prefs modal renders all 11 selects automatically (`#prefs-keymap`,
  `data-prefs-key`); reset form restores all 11 defaults; duplicate validation
  covers all 11; save message still lists the tool keys.
- Help card: new ids `#start-card-line-1/2/4`; `syncStartCardShortcuts()` rebuilds
  the lines from `keyHint()` (called from `updateStartCard()` and after prefs
  save). Line 1: select/move/rotate/scale; line 2: space/frame/maximize + snap
  values; line 4: duplicate/undo/redo/save + note that Ctrl+Z/Y/D/S still work.
  So remapped keys are reflected in the card (e.g. K 铺满视口 / U 撤销).

## 2. Drawer tab bar: 12 tabs in one scrollable row

- Root cause: the expanded drawer bar is fixed 25px high and 12 tab buttons
  (after adding History/Activity/Content/Library/Animator) shrank and wrapped
  their text onto two lines, overlapping content.
- Fix (CSS): `.drawer-tabs { flex:1 1 auto; min-width:0; overflow-x:auto;
  overflow-y:hidden; scrollbar-width:thin }` (+ 4px webkit scrollbar);
  `.drawer-tab { flex:0 0 auto; white-space:nowrap }`;
  `.drawer-bar .drawer-spacer { flex:0 0 0 }`.
- `applyDrawerState()`: when the drawer is expanded, the active tab calls
  `scrollIntoView({block:'nearest', inline:'nearest'})` so the far-right tabs
  (Library/Animator/Profiler) are visible when selected (via click, statusbar
  button or code). Bar stays 25px high.
- Note: the P2-41 report said “14 drawer tabs”; the actual count is **12**
  (`prompt, review, status, sequencer, logs, jobs, history, activity, content,
  library, animator, profiler`). Corrected here and in the follow-up notes.

## 3. Verification

- New real-Chrome `browser-shortcut-expansion-e2e.mjs` (fresh orbit, **4154 /
  CDP 9376**): **24/24**:
  - prefs: 11 selects; old defaults w/e/r/q/x/f; new m/d/z/y/s; labels
    铺满视口/复制选中实体/撤销/重做/保存项目; help card default text includes
    W/Q, M 铺满视口, D/Z/Y/S + Ctrl note;
  - real keydown: `m` toggles 铺满 on/off; `d` duplicates 7→8 entities (rev1);
    `z` undo rev0/7; `y` redo rev1/8; `z` rev0/7; `s` opens 另存为项目 modal
    (has `#project-name-input`), close;
  - remap maximize→k, undo→u: saved in localStorage, help card shows K/U; old
    `m` no longer toggles; `k` toggles; `d` dupe then old `z` does not undo
    (rev stays 1); `u` undoes; 表单恢复默认 restores 11 defaults in form +
    storage; `k` dead, `m` works again;
  - old 6-action prefs (move=g, select=h, frame=j) after reload: custom G/H/J
    preserved, M works, help shows G/H/J/M; prefs form shows g/h/j + defaults
    m/d/z/y/s;
  - drawer strip: 12 tabs, one unique offsetTop, all white-space nowrap,
    scrollWidth 1044 > clientWidth 986, active profiler inside strip, bar
    height 25; switching to Animator also scrolled into view; no JS/console
    errors.
- Regressions: **39 Studio real-Chrome E2Es (584 checks)** all green — 38 prior
  suites (560 checks) + shortcut 24; `browser-preferences-e2e.mjs` updated only
  its modal-open select count 6→11 and passes 17/17; mock 332. Rust unchanged
  **573 passed / 5 ignored** (server 147; MCP 10).
- Screenshots: `docs/nx/screenshots/studio-shortcut-prefs-11-actions.png`,
  `studio-shortcut-tabs-single-row.png`.

## 4. Honest gaps

- New shortcuts are single letters only (a–z); no custom modifier/chord
  bindings; fixed Ctrl+Z/Y/D/S/A and Delete/Escape remain non-remappable. Single
  letter undo/redo/duplicate/save can be surprising; they are ignored while
  typing in inputs/selects and when Ctrl/Meta/Alt is held. No “reset just one
  action”; no per-workspace keymap; no conflict warning with browser shortcuts
  beyond preventDefault; prefs storage `version` remains 1 (missing actions are
  merged).
- Drawer tab strip now scrolls horizontally (thin scrollbar); no wheel-to-
  horizontal handler, no overflow dropdown/chevrons, no drag-scroll; 12 labels
  still exceed 986px at 1440×900 so some tabs are off-screen until scrolled;
  scrollIntoView uses nearest inline scrolling. Drawer collapse/expand,
  viewport, and shell behavior unchanged.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  F-curves/drag keys/autokey/onion/clip blending, live animation evaluation,
  live 60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
