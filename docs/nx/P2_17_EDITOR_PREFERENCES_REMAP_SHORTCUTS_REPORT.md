# P2-17 Report — Editor preferences: snap defaults / per-type modes, remappable W/E/R/Q/X/F shortcuts, localStorage persistence

> **Follow-up:** P2-18 adds Sequencer-lite (animation clip/track timeline, keyframe
> editing via CAS apply + undo); all regressions pass. See
> `P2_18_SEQUENCER_LITE_ANIMATION_TIMELINE_REPORT.md` and RFC 0030.

- Date: 2026-12-20
- Baseline: P2-16 code `a3ffb77` / docs `7fb637f` (Rust 572 / 5 ignored; server
  146; MCP 10; projects E2E 15/15; surface 12/12; alt/group 13/13; camera 14/14;
  ergonomics 15/15; box/handles 11/11; multi-select 17/17; shell 25/25; editor
  13/13; transforms 15/15; assets 18/18; legacy 58/58; scene picker 11/11; mock
  332; CI run `50600751153` 5/5)
- Goal round 4 (final round of the goal): continue NX editor parity. This slice
  adds **Editor Preferences**: snap defaults / per-type enable flags, remappable
  tool/space/frame shortcuts, validation, reset, and localStorage persistence.
  The remaining gaps (Sequencer, live viewport, hierarchy, project delete/
  rename, etc.) are listed honestly below.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![Preferences modal — edited snap defaults + remapped keys](screenshots/studio-prefs-edited.png)

- Entry: **Edit → 编辑器偏好设置…** or **Ctrl/Cmd+,** → `#prefs-modal`
  (`EDITOR · PREFERENCES`), reusing the scene-modal shell. Closes other modals,
  Esc/backdrop/× close.
- **Snap defaults**: grid/angle/scale/surface checkboxes + value selects
  (`0.5 m`, `15°`, `0.5×`); Save applies to the live toolbar chips, hints and
  drag math; master 吸附 ON/OFF remains the runtime gate; Ctrl still inverts.
  Toolbar chip changes also auto-save the snap modes/values.
- **Keymap**: six rows (移动工具 / 旋转工具 / 缩放工具 / 选择工具 / 世界⇄局部 /
  聚焦选中实体), each a select a–z. Save validates single letters + uniqueness
  (`快捷键不能重复：「移动工具」与「旋转工具」都用了 E`), updates
  `KEYMAP_ACTIONS` lookup in the keydown handler, toolbar button titles, World/
  Local tooltip, select/default hints. Old keys become unbound.
- **Persistence**: `localStorage['nx.studio.prefs.v1']` stores `version`,
  `snapModes`, grid/angle/scale, keymap. `loadPrefs()` first in `init()` validates
  against allowed steps/letters and falls back to defaults on invalid data.
  Never written to the scene/project/history/undo; per browser profile.
- **Validation/reset**: duplicate key keeps the modal open with an error and
  does not change storage; 表单恢复默认 fills defaults (Save to apply), 取消
  discards; saving logs a system message with the active values and persistence
  result.
- E2E `browser-preferences-e2e.mjs`: **17/17** — defaults; edit/save chips +
  localStorage; old W unbound, H Select, G Move, J Frame Selected (camera apply +
  undo); reload retains chips and H; reopened form values; duplicate error; reset
  to defaults + W works again; no JS/console errors.

![Preferences modal — defaults](screenshots/studio-prefs-defaults.png)

![Duplicate shortcut error (move=e vs rotate=e)](screenshots/studio-prefs-duplicate-error.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome preferences E2E (`browser-preferences-e2e.mjs`) | **17/17** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Editor ergonomics E2E | 15/15 |
| Camera navigation E2E | 14/14 |
| Alt duplicate / group / view-ring E2E | 13/13 |
| SURFACE snap + ring fade E2E | 12/12 |
| Workspace projects E2E | 15/15 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **572 passed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 146 / 10 |
| GitHub Actions `nx-ci` | run `50602212789` (commit `0973354`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/preferences-e2e/` (result JSON + defaults/edited/
duplicate-error screenshots). No server/binary rebuild needed for P2-17.

## 3. Files changed

- `apps/studio/index.html`: `#prefs-modal` (snap checkboxes/selects, generated
  keymap container, reset/cancel/save); note about localStorage + static quick
  start keys.
- `apps/studio/app.js`:
  - constants `PREFS_STORAGE_KEY`, `DEFAULT_KEYMAP`, `KEYMAP_ACTIONS`,
    `KEYMAP_ALPHABET`; `state.keymap`;
  - `loadPrefs` (called first in `init`), `savePrefs`, `keyHint`;
  - modal: `prefsError`, `fillPrefsValueSelect`, `fillPrefsForm`,
    `collectPrefsForm`, `openPrefsModal`, `closePrefsModal`, `resetPrefsForm`,
    `savePrefsFromForm`, `bindPrefsModal` (+ Ctrl+, listener);
  - keydown handler uses keymap lookup; toolbar titles/space tooltip/select &
    default hints dynamic; snap toggles/cycles/master auto-save prefs;
  - Edit menu item + action.
- `apps/studio/style.css`: prefs card/section/grid/keymap/action styles.
- New E2E `crates/nx_studio_server/scripts/browser-preferences-e2e.mjs`.
- Docs/screenshots: RFC 0029, this report, README/USER_GUIDE/plan/demos README,
  P2_16 follow-up; `studio-prefs-defaults.png`, `studio-prefs-edited.png`,
  `studio-prefs-duplicate-error.png`.

## 4. Still NOT implemented (honest)

- Keymap covers only 6 actions; fixed shortcuts (Ctrl+A/D/O/, Delete, Esc,
  undo/redo, camera middle-drag/wheel, Shift/Ctrl click) are not remappable or
  listed there; no conflict check against fixed combos, no chords, no import/
  export.
- Preferences are per-browser localStorage only (not synced, not in projects);
  no theme/density/units/language/render-quality/camera-speed/autosave/start-card
  options; quick-start card and some static copy still show default keys.
- No Preferences for project management (delete/rename/autosave/unsaved guard).
- Still missing: hierarchy/parent-child, centre pivot, vertex/edge snapping,
  Sequencer/camera shots, Jobs/Output Log, live 60 fps viewport/frame streaming
  (PNG viewport; camera navigation commit-on-release), skeletal animation/audio/
  UI; P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
