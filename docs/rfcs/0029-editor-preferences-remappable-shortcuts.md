# RFC 0029 — Editor Preferences: snap defaults, per-type modes, remappable tool/space/frame shortcuts

- Status: implemented (P2-17, preferences + keymap slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — Preferences, keymap/shortcuts, snapping
  defaults (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0024 (per-type snap chips), RFC 0025
  (F frame), RFC 0026/0027, P2_17 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Storage and defaults

- `localStorage` key **`nx.studio.prefs.v1`**:
  ```json
  {"version":1,"snapModes":{"grid":true,"angle":true,"scale":true,"surface":false},
   "grid":0.1,"angle":10,"scale":0.25,
   "keymap":{"move":"w","rotate":"e","scale":"r","select":"q","space":"x","frame":"f"}}
  ```
- Never written to the scene, project file, scene history or undo. Per browser
  profile; not synced.
- `loadPrefs()` runs first in `init()`: validates snap values against the
  existing step lists (`0.01..100 m`, `1..90°`, `0.05..1×`), snap mode booleans,
  and the keymap (each one `a–z`, all unique). Invalid/missing values fall back
  to defaults; an invalid keymap falls back to the whole default keymap.
  `savePrefs()` writes the current values.
- Defaults equal the P2-12/P2-15 state: grid/angle/scale on, surface off,
  0.1 m / 10° / 0.25×, W/E/R/Q/X/F.
- Changing the toolbar snap master, per-type chip, or a cycle value now also
  auto-saves `snapModes` + values, so the Preferences form reflects the latest
  live snap state.

## 2. Preferences modal

- Entry: **Edit → 编辑器偏好设置…** (hint Ctrl+,) or **Ctrl/Cmd+,**;
  `#prefs-modal` reuses the `.scene-modal` shell (`EDITOR · PREFERENCES`).
  Escape / backdrop / × close; closes scene/project modals if open.
- **吸附默认值**: checkboxes `#prefs-snap-grid|angle|scale|surface` and value
  selects `#prefs-snap-{grid,angle,scale}-value` built from the step lists
  (`0.5 m`, `15°`, `0.5×`). The toolbar master 吸附 OFF/ON remains the runtime
  gate; Ctrl inverts during drag. Surface description notes AABB hit.
- **快捷键**: six generated rows in `#prefs-keymap`
  (`select#prefs-key-<action>`, data-prefs-key): 移动工具 / 旋转工具 / 缩放工具 /
  选择工具 / 世界⇄局部空间 / 聚焦选中实体. Each select offers a–z.
- **保存偏好** (`#prefs-save`): `collectPrefsForm()` validates values and
  uniqueness (`快捷键不能重复：「移动工具」与「旋转工具」都用了 E`), then sets
  `state.gizmoSnapModes`, `GIZMO_SNAP_M/ANGLE/SCALE`, `state.keymap`, saves to
  localStorage, closes, `syncGizmoToolbar()` + `updateViewportInteraction()`,
  logs `已保存编辑器偏好：GRID … · ANGLE … · SCALE … · SURFACE … · 快捷键 …`.
  Errors (`#prefs-error`) keep the modal open and do not change storage/state.
- **表单恢复默认** (`#prefs-reset`) fills the form with defaults only; Save
  applies them. **取消** closes without applying.
- Keymap handler in `bindGizmoToolbar`: the single-letter key is looked up in
  `KEYMAP_ACTIONS` against `state.keymap`; the matched action calls
  setGizmoTool / toggleGizmoSpace / frameSelectedEntity. Old keys become unbound.
  Fixed shortcuts (Ctrl+A/D/O/, Delete Esc) are unchanged.
- Dynamic UI: tool button titles (`移动工具（G）`), World/Local tooltip key,
  select-tool hint and the no-entity hint use `keyHint(action)`. **Static** quick
  start card / some older copy still shows default W/E/R/Q/X/F (noted in modal).

## 3. Verification

- New real-Chrome `browser-preferences-e2e.mjs`: **17/17**:
  - Ctrl+, opens prefs; defaults checkboxes/values/keymap;
  - change grid .5 / angle 15 / scale .5, angle off, surface on, move=g,
    select=h, frame=j → Save: chips `GRID 0.5m`, `ANGLE 15°` off, `SCALE 0.5×`,
    `SURFACE` on; localStorage matches; modal closes;
  - H selects Select, old W does nothing, G selects Move, J frames selected
    (camera changed + transcript 已聚焦), undo restores camera;
  - reload retains chips and H keymap; reopened form shows persisted values;
  - move=e duplicate → `#prefs-error` 快捷键不能重复, modal stays open, storage
    unchanged; 表单恢复默认 + Save → defaults chips/localStorage; W works again;
  - no JS exceptions/console errors.
- Regressions: all Studio E2Es green (editor 13, transforms 15, multi-select 17,
  box/handles 11, ergonomics 15, camera 14, alt/group 13, surface/ring-fade 12,
  projects 15, shell 25, assets 18, legacy 58, scene picker 11) + mock 332.
- Rust unchanged: **572 passed / 0 failed / 5 ignored**; server 146; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-prefs-defaults.png`,
  `studio-prefs-edited.png`, `studio-prefs-duplicate-error.png`.

## 4. Honest gaps

- Remappable keys cover only the six editor actions (move/rotate/scale/select,
  space, frame); Ctrl+A/D/O/, Delete, Esc, camera/nav mouse buttons, undo/redo,
  box/AX etc. are fixed and not shown in the preferences editor; no conflict
  check against fixed Ctrl shortcuts; no multi-key chords; no import/export or
  per-project keymaps.
- Preferences are per-browser localStorage only: not synced, not in project
  files, no reset-all-site data; no theme/accent/density/unit/autosave/start-card
  preferences; quick-start card and some static copy still show default keys.
- No Preferences for camera navigation speed, snap modes beyond defaults, GPU/
  render quality, or language.
- Still missing: project delete/rename/autosave/unsaved guard, hierarchy/
  parent-child, centre pivot, vertex/edge snapping, Sequencer/camera shots,
  Jobs/Output Log, live 60 fps viewport/frame streaming.
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
