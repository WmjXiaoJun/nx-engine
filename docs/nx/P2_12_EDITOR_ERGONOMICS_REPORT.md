# P2-12 Report — Per-type snap chips, handle hover highlight, right-click drag cancel, session locks

> **Follow-up:** P2-13 adds viewport camera navigation (middle-drag orbit,
> Shift+middle pan, drag/wheel dolly) and F Frame Selected; commit-on-release
> PNG re-render. Regressions still pass. See
> `P2_13_VIEWPORT_CAMERA_NAVIGATION_REPORT.md` and RFC 0025.
>
> **P2-50 follow-up:** the outliner locks introduced here are no longer
> session-only: they persist per scene/project in localStorage
> `nx.studio.locks.v1`, restore on reload/project open, migrate on current
> project rename, and now also block single-entity delete (DETAILS 删除 / Delete
> key) and DETAILS numeric transform (`set_transform`). Multi-delete/group/Alt
> guards already skipped locks. See `P2_50_ENTITY_LOCK_PERSISTENCE_REPORT.md`
> and RFC 0062.

- Date: 2026-12-20
- Baseline: P2-11 code `b62561a` / docs `ca97816` (Rust 570 / 5 ignored; server
  144; MCP 10; box/handles E2E 11/11; multi-select 17/17; shell 25/25; editor
  13/13; transforms 15/15; assets 18/18; legacy 58/58; scene picker 11/11; mock
  332; CI run `50592892070` 5/5)
- User direction: “好下一步开始 请你全部都完成了再和我汇报”. This iteration
  implements the next slice of the remaining editor list: **per-type snapping
  (GRID/ANGLE/SCALE chips + values), gizmo hover highlight, right-click cancel,
  session locks**. Still not full Talos parity; remaining gaps listed honestly.
- Studio-only (`apps/studio/**`) + docs/tests; no server change.

## 1. Result

![Per-type snap chips + hover highlight (X axis yellow)](screenshots/studio-editor-snap-chips-hover.png)

### A. Per-type snapping chips

- Toolstrip now shows three chips beside the master 吸附 switch:
  **`GRID 0.1m`**, **`ANGLE 10°`**, **`SCALE 0.25×`**, each with
  `aria-pressed` / `.is-on`.
- **Plain click** toggles that type; **Shift+click** cycles its step:
  grid 0.01 / 0.05 / 0.1 / 0.5 / 1 / 5 / 10 / 50 / 100 m; angle 1 / 5 / 10 / 15 /
  30 / 45 / 90°; scale 0.05 / 0.1 / 0.25 / 0.5 / 1×. Tooltips list the sequence.
- Master `吸附 ON/OFF` remains: OFF makes all off; ON restores per-type modes.
  Ctrl during a drag inverts the effective per-type toggle.
- Move / Move-plane use grid; Rotate uses angle; Scale / uniform use scale; all
  drag hints/messages use the live values. The old `#gizmo-snap-label` readout
  is kept hidden with the same text (`0.1 m · 10° · 0.25×`) for old tests.
- E2E: initial texts/aria; Shift+click GRID 0.1→0.5 m + label update; plain click
  only GRID off; master OFF all false; master ON `false,true,true`; cycling back
  to 0.1 m; chip on.

### B. Handle hover highlight

- Hovering any gizmo handle (axis line/arrow, rotation ring, view ring, plane
  square, uniform box) draws it in `#ffe066` (same as active); leaving restores
  the normal colour. `hoverKey` in `state.viewportGizmo`; only rebuilds on key
  change; cleared on leave and at drag start; no hover while primary is locked.
- E2E: hover X axis → X stroke `#ffe066`, Y remains `#86e894`; move away → X
  returns `#ff6f6f`.

### C. Right-click drag cancel

- Right pointerdown on the viewport cancels an active gizmo or box drag; a
  capture-phase window `contextmenu` handler cancels + suppresses the menu while
  dragging; the viewport always suppresses its context menu. No ops written,
  drag cleared, hover resumes on next move.
- E2E: right press mid-X-drag → revision 0, hero translation unchanged, no busy
  lock, axes still present. Esc/pointercancel still work.

### D. Session entity locks

- Outliner each row now has `#entity-lock-<id>` (`🔒`/`🔓`, aria-pressed,
  `.is-locked`). `state.lockedEntities` is a **session-only Set** — not written
  to the scene, not in apply/undo, cleared on reload/open-scene.
- Locked primary: marker/label kept, **all gizmo handles suppressed**, hint
  `🔒 已锁定 <id> · 点击 Outliner 锁图标解锁 · 不可变换`; drag start defensively
  refused. Locked non-primary members are filtered out of group drag targets;
  the unlocked primary pivot and unlocked members still transform.
- E2E: lock hero → no handles, locked hint, marker kept; Shift-add steel (pivot
  steel) → handles; X drag moves **only steel** (hero unchanged); one undo
  restores steel; unlock hero → handles + normal hint restored.
- Locked entities can still be selected and edited via Details fields (locks
  guard viewport gizmo drags only); no lock-all/unlock-all; not persisted.

![Locked primary: marker kept, no gizmo handles, lock icon lit](screenshots/studio-editor-locked-primary.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome ergonomics E2E (`browser-editor-ergonomics-e2e.mjs`) | **15/15** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **570 passed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 144 / 10 |
| GitHub Actions `nx-ci` | run `50594157844` (commit `491bbfc`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Ergonomics E2E covers all four features end-to-end in real Chrome (15 checks
above); artifacts `out/studio/verify/editor-ergonomics-e2e/` (result JSON +
hover and locked screenshots). No JS exceptions or console errors.

## 3. Files changed

- `apps/studio/index.html`: three snap chips (`data-snap-type` grid/angle/scale);
  hidden legacy `#gizmo-snap-label`.
- `apps/studio/app.js`: `gizmoSnapModes`, mutable snap values + step lists,
  `gizmoSnapActive(event,type)`, `toggleSnapMode`, `cycleSnapValue`, chip sync;
  `gizmoHoverKey` + hover state and hover colours on axes/rings/planes/uniform;
  right-button/contextmenu cancel; `isEntityLocked`/`toggleEntityLock`, Outliner
  lock button + classes, locked-primary handle/hint guard, group filter; per-drag
  snap type wiring.
- `apps/studio/style.css`: snap chips, lock button (on/off), locked-id colour.
- New E2E `crates/nx_studio_server/scripts/browser-editor-ergonomics-e2e.mjs`.
- Docs/screenshots: RFC 0024, this report, README/USER_GUIDE/plan/demos README,
  P2_11 follow-up; `studio-editor-snap-chips-hover.png`,
  `studio-editor-locked-primary.png`.

## 4. Still NOT implemented (honest)

- Value menus are replaced by **Shift+click cycling** (no popup, no typed custom
  values); no surface/vertex snapping; no snap-to-selection; grid display stays
  hidden legacy text.
- Hover is flat highlight only (no handle tooltips, ghost, cursor, far-half ring
  fade/occlusion).
- Locks are session-only, no lock-all, no delete guard, no hierarchy
  inheritance; Details field edits still write locked entities.
- Still missing: camera navigation / frame selected, Move centre/screen ring,
  rotate view-ring drag test, Alt+drag duplicate, hierarchy/parent-child,
  Sequencer/camera shots, Workspace/projects, preferences/keymap, Jobs/Output
  Log, open-by-path/save-as, and a live 60 fps viewport/frame streaming.
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
