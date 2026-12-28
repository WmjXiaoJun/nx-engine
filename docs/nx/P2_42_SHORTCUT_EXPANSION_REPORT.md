# P2-42 Report — Shortcut expansion (11 remappable actions) + single-row drawer tabs

> **Follow-up:** P2-43 adds Sequencer drag-to-retime keyframes; all 40 E2Es
> pass. See `P2_43_SEQUENCER_KEY_DRAG_REPORT.md` and RFC 0055.

- Date: 2026-12-21
- Baseline: P2-41 code `3141fdd` / docs `9bdfb69` (Rust 573 / 5 ignored; server
  147; MCP 10; 38 Studio E2Es 560 checks; mock 332; CI run `50787433189` 5/5)
- Goal round 20/20 (final). Closes the repeatedly-listed “keymap expansion” gap
  (6 → 11 remappable single-key actions, backward-compatible prefs, dynamic help
  card) and fixes the drawer tab bar wrap: **12** tabs (P2-41 report said 14 —
  corrected) now sit in one horizontally scrollable row with the active tab
  scrolled into view. No server/schema change.
- Studio-only (`apps/studio/**`).

## 1. Result

![偏好快捷键：11 个可重映射动作，新增 铺满视口/复制选中实体/撤销/重做/保存项目](screenshots/studio-shortcut-prefs-11-actions.png)

![12 个抽屉标签单行横向滚动；选中 Profiler 自动滚入视野，抽屉条仍 25px](screenshots/studio-shortcut-tabs-single-row.png)

- **Keymap 6 → 11**: `DEFAULT_KEYMAP` / `KEYMAP_ACTIONS` add `maximize=m`,
  `duplicate=d`, `undo=z`, `redo=y`, `save=s`; old `w/e/r/q/x/f` unchanged.
  Global single-key handler (no modifiers, not typing) calls
  `toggleViewportMaximized()`, `duplicateSelectedEntities()`, `undoLast()`,
  `redoLast()`, `saveCurrentProjectFile()`. Fixed Ctrl+Z/Y/D/S/A remain
  unchanged; `s` on a built-in scene opens the same 另存为项目 modal as Ctrl+S.
- **Old prefs compatibility**: `loadPrefs` fills missing actions from
  `DEFAULT_KEYMAP` instead of rejecting the whole map; invalid letters and
  duplicates still reject. Old custom g/h/j remaps are preserved.
- **Prefs UI**: 11 selects auto-generated; reset restores all 11 defaults;
  duplicate validation across all 11; save message unchanged.
- **Dynamic help card**: `syncStartCardShortcuts()` (from `updateStartCard()` +
  after prefs save) rebuilds `#start-card-line-1/2/4` from `keyHint()`:
  W/E/R/Q tools, X/F/M line, new D/Z/Y/S line + Ctrl note; remapped K/U show
  immediately.
- **Single-row drawer tabs**: `.drawer-tabs` flex 1, overflow-x auto, thin 4px
  scrollbar; `.drawer-tab` flex none + nowrap; spacer 0; `applyDrawerState()`
  scrolls the active tab into view when expanded. Bar remains 25px; 12 tabs,
  scrollWidth 1044 vs clientWidth 986 at 1440×900.
- New E2E `browser-shortcut-expansion-e2e.mjs` (4154 / CDP 9376): **24/24** —
  defaults/labels, help text, real M toggle, D/Z/Y/Z sequence, S modal, remap
  K/U (old keys dead, new work, help updates), reset defaults, old 6-action
  prefs merge after reload (g/h/j kept + m/d/z/y/s filled), 12 tabs single row &
  active visible; no JS/console errors.
- `browser-preferences-e2e.mjs` only updated its modal-open wait select count
  6→11; passes 17/17. All 39 E2Es **584 checks** green; mock 332; Rust
  unchanged 573 / 5 ignored.

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome shortcut expansion + tab strip E2E | **24/24** |
| Preferences E2E (select count updated 6→11) | 17/17 |
| Prior 37 other suites | unchanged green |
| **39 Studio real-Chrome E2Es total** | **584 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50791703022` (commit `51261a7`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/shortcut-expansion-e2e/` (result JSON,
`shortcut-prefs-11-actions.png`, `shortcut-tabs-single-row.png`).

## 3. Files changed

- `apps/studio/app.js`: `DEFAULT_KEYMAP` + `KEYMAP_ACTIONS` (+5 actions); global
  keydown dispatch for maximize/duplicate/undo/redo/save; `loadPrefs` fills
  missing actions; `syncStartCardShortcuts` + calls; `applyDrawerState` active
  tab scrollIntoView.
- `apps/studio/index.html`: help card ids + line 2/4 new key hints.
- `apps/studio/style.css`: single-row scrollable `.drawer-tabs`, non-shrinking
  nowrap tabs, spacer 0.
- New E2E `crates/nx_studio_server/scripts/browser-shortcut-expansion-e2e.mjs`.
- Updated E2E `crates/nx_studio_server/scripts/browser-preferences-e2e.mjs`
  (waits for 11 keymap selects, was 6).
- Docs/screenshots: RFC 0054, this report, README/USER_GUIDE/plan/demos README,
  P2_41 follow-up/count correction; `studio-shortcut-prefs-11-actions.png`,
  `studio-shortcut-tabs-single-row.png`.

## 4. Still NOT implemented (honest)

- Single-letter keymap only (a–z); no modifier/chord remapping; fixed
  Ctrl+Z/Y/D/S/A + Delete/Escape remain non-remappable; no per-action reset;
  no per-workspace keymap; no interactive conflict check beyond duplicate-letter
  validation; single-key undo/redo/duplicate/save can surprise (ignored in
  inputs and with Ctrl/Meta/Alt); prefs `version` stays 1 (missing actions
  merged from defaults).
- Drawer tabs scroll horizontally via thin scrollbar; no wheel-to-horizontal
  helper, overflow dropdown, chevrons or drag scroll; 12 labels exceed the
  986px strip at 1440×900 so some tabs require scrolling (active is scrolled
  into view). Drawer/viewport/shell behavior otherwise unchanged.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge
  snapping, true ring occlusion, crossfade/frame-accurate shot playback,
  F-curves/drag keys/autokey/onion/clip blending, live animation evaluation,
  live 60 fps viewport/frame streaming, project thumbnails; Profiler is client
  `api()` timings only; Jobs is a client localStorage journal; no per-step undo
  labels/jump/Diff; checkpoints session-scoped; Activity in-memory/client-
  derived; P2-2 legacy browser E2Es not re-run.
