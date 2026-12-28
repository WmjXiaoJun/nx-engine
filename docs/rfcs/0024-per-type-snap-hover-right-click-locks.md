# RFC 0024 — Per-type snapping chips, handle hover highlight, right-click drag cancel, session locks

- Status: implemented (P2-12, editor ergonomics)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — **Transform gizmos → Snapping / Undo,
  cancel, locks** and **The interface** (hover/active colours)
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0020 (snap constants), RFC 0022/0023
  (multi-select/handles), P2_12 report.
- Studio-only (`apps/studio/**`); no server/schema change.
- **Follow-up (P2-50, RFC 0062):** these session locks now persist per
  scene/project in localStorage `nx.studio.locks.v1` (restore on reload/project
  open, prune stale ids, migrate on current-project rename) and also block
  single-entity delete (DETAILS 删除 / Delete key) and DETAILS numeric transform
  (`set_transform`); multi-delete/group/Alt guards already skipped locks.

## 1. Per-type snapping (GRID / ANGLE / SCALE)

Talos shows three toggle chips (grid / angle / scale) with value menus. NX now
shows three chips next to the master 吸附 switch:

- `#gizmo-snap-grid` — `GRID 0.1m` (steps 0.01 / 0.05 / 0.1 / 0.5 / 1 / 5 / 10 /
  50 / 100 m)
- `#gizmo-snap-angle` — `ANGLE 10°` (1 / 5 / 10 / 15 / 30 / 45 / 90°)
- `#gizmo-snap-scale` — `SCALE 0.25×` (0.05 / 0.1 / 0.25 / 0.5 / 1×)

- **Plain click** toggles that type; **Shift+click** cycles its step (the value
  menu is replaced by a cycle; tooltips list the sequence). Chips show
  `is-on` / `aria-pressed` = master ON **and** that type enabled.
- Master `#gizmo-snap-toggle` stays: OFF makes every type off; ON restores each
  per-type mode (e.g. GRID still off if it was off).
- State: `state.gizmoSnapModes = {grid, angle, scale}`; values remain the
  existing `let GIZMO_SNAP_M / GIZMO_ANGLE_SNAP_DEG / GIZMO_SCALE_SNAP` so every
  drag hint/message and snap calculation uses the current value. The old readout
  `#gizmo-snap-label` is kept hidden with the same text for existing tests.
- `gizmoSnapActive(event, type)`: effective enable = master ON && type != off,
  inverted by Ctrl (Ctrl inverts the per-type toggle during that drag).
  Move / Move-plane use `grid`; Rotate uses `angle`; Scale / uniform use `scale`.
- Verification: chips initial texts/aria; Shift+click GRID 0.1→0.5 m and hidden
  label `0.5 m · 10° · 0.25×`; plain click toggles only GRID; master OFF all
  false; master ON `false,true,true`; cycling returns to 0.1 m.

## 2. Hover highlight

- `pointermove` on `#viewport-interact` (when not dragging/box-dragging) calls
  `gizmoHandleAt` and stores `state.viewportGizmo.hoverKey`:
  `axis:x|y|z`, `ring:x|y|z|view`, `plane:xy|xz|yz`, `uniform`; only rebuilds when
  the key changes. `pointerleave` clears it. Starting a drag clears hover.
- Hovered handle is drawn in `#ffe066` like the active (dragging) one: axis
  lines/arrows, rotation rings incl. view ring, plane squares, uniform centre
  box. Other handles keep their normal colours. No hover when the primary is
  locked (no handles at all).
- Verification: mouse over X axis → `#gizmo-axis-x` stroke `#ffe066`, Y stays
  `#86e894`; move away → X returns `#ff6f6f`.

## 3. Right-click cancels a drag

- `pointerdown` button 2 on the viewport cancels an active gizmo drag or box
  drag; a capture-phase window `contextmenu` listener also cancels and
  suppresses the menu while dragging, and the viewport always suppresses its
  context menu. No ops are written; hover updates on the next pointer move.
- Left-button `pointerup` after the right-click cancel is a no-op (drag already
  null). Escape and pointercancel/lostpointercapture still work.
- Verification: mid-X-drag right press+release → revision stays 0, hero
  translation unchanged, no busy lock, axes still present.

## 4. Session entity locks

Talos locks are editor/session state, not a scene write. NX implements the same
shape in the Studio UI:

- `state.lockedEntities` (`Set`) — **session only**, not persisted, not in
  /api/apply, not in undo, reset on reload/open-scene.
- Each Outliner row gets a lock toggle `#entity-lock-<id>`
  (`data-lock-entity`, `aria-pressed`, `🔒`/`🔓`); `.is-locked` styles.
  Clicking only toggles the lock (no request, no undo entry); logs a system note.
- **Locked primary**: its marker/label stays, but all gizmo handles (axes,
  rings, planes, uniform) are not drawn; hint becomes
  `🔒 已锁定 <id> · 点击 Outliner 锁图标解锁 · 不可变换`; `beginGizmoDrag` also
  returns early defensively. Selection and Outliner/Details editing still work.
- **Locked non-primary member in a group**: `beginGizmoDrag` filters
  `selectedEntityIds()` through `!isEntityLocked(id)`, so only unlocked members
  are targets; the unlocked primary remains pivot. Example: hero locked, Shift
  add steel (primary steel) → X drag moves only steel; hero unchanged; one undo
  restores steel.
- Unlocking restores handles and normal hint. Ctrl+A includes locked entities
  (they simply do not move). No "lock all"/"unlock all" yet; locks survive
  apply/undo because state lives outside server scene.

Verification: lock hero → no handles + locked hint + marker kept; Shift-add
steel → handles appear at steel; group drag moves steel only; undo; unlock hero
→ handles and normal hint return.

## 5. Verification summary

- New real-Chrome `browser-editor-ergonomics-e2e.mjs`: **15/15** (details above;
  no JS exceptions/console errors).
- Regressions: editor 13/13, transforms 15/15, multi-select 17/17, box/handles
  11/11, shell 25/25, assets+SIM 18/18, legacy 58/58, scene picker 11/11, mock
  332/332. Rust unchanged: 570 passed / 5 ignored; server 144; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-editor-snap-chips-hover.png`,
  `studio-editor-locked-primary.png`.

## 6. Honest gaps

- Step selection is Shift+click cycling, **not** a popup value menu; no custom
  typed values; chip labels omit the space in `0.1m` (legacy hidden label keeps
  `0.1 m`); timing/geometry tools (surface, vertex) snaps still absent; no
  "snap to selection/ bounds" etc.
- Hover is a flat highlight only; no tooltips-on-handles, no hover ghost,
  no cursor change, no far-half ring fade or occlusion. During drag, hover state
  is cleared and not updated.
- Locks are session-only (not persisted to a project, cleared on reload); no
  lock-all/unlock-all; locked selection still shows Details inputs and can be
  edited through Details fields (lock only guards viewport gizmo drags), no
  delete guard, no hierarchical lock inheritance.
- Still missing: camera navigation/frame selected, Move centre/screen ring,
  Alt+drag duplicate, surface/vertex snapping, hierarchy/parent-child,
  Sequencer/Workspace/preferences/keymap, Jobs/Output Log, open-by-path/save-as,
  live 60 fps viewport/frame streaming.
