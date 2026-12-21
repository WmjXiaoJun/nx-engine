# RFC 0049 — Large viewport layout: default-collapsed drawer + 铺满 mode

- Status: implemented (P2-37, UI layout redesign; no server/schema change)
- Date: 2026-12-21
- Trigger: user feedback — the 3D view was only a small box; make it fill the
  workspace. Reference: user-provided Talos editor screenshot (bottom Activity /
  Undo History tab bar only, large central 3D view).
- Studio-only (`apps/studio/**`).

## 1. Problem (measured at 1440×900, inner 1424×805)

- `.zone-viewport` was 1087×424; `#viewport-stage` 1075×249, but the 16:9 PNG is
  `object-fit: contain`, so the interactive scene (`#viewport-interact`) was
  only **443×249**. Most of the stage width was letterboxing, and the default
  expanded drawer took 292px of the 717px editor height.
- The viewport controlled by far too little of the window.

## 2. Default large layout

- `state.drawerCollapsed` default changed `false` → **`true`**: only the 26px
  drawer tab bar is shown at the bottom (all 8 tabs still one click away; the
  active tab is highlighted; `▸ 展开` toggles). Clicking any tab calls
  `setDrawerTab(tab, {expand:true})` and expands the drawer; `#drawer-toggle`
  collapses it again. Existing drawer-resizer drag still works when expanded.
- Result: viewport zone 1087×**690**; stage 1075×**511**; interactive 16:9
  scene **908×511** (≈4.2× area, was 443×249). Right column stays 336px and the
  drawer still spans only the viewport column (existing shell geometry checks
  pass unchanged).
- Drawer collapsed state persists in
  `localStorage['nx.studio.layout.drawer-collapsed.v1']` (`'1'` collapsed,
  `'0'` expanded); default when unset is collapsed. Saved on tab click/toggle.

## 3. 铺满 (maximize) mode

- New header button **`#viewport-maximize-btn`** in `.zone-meta`: idle
  `⤢ 铺满`, active `⤡ 还原` (`aria-pressed`, `.is-on`, tooltip). State
  `state.viewportMaximized`, persisted in
  `localStorage['nx.studio.layout.viewport-max.v1']`; `loadLayoutPrefs()` in
  `init`, `saveLayoutPrefs()` on changes, `applyViewportMaximizeState()` writes
  `#app[data-viewport-max="true|false"]` and button labels,
  `toggleViewportMaximized(force)` logs a system message, re-renders, and calls
  `updateViewportInteraction()` so gizmo geometry tracks the new stage.
- CSS when `data-viewport-max="true"`:
  - `.editor-main { grid-template-columns: minmax(0, 1fr) }`,
    `.right-column { display:none }`, `.drawer { display:none }` — the 3D
    viewport gets the full 1424px window width; status/top bars remain.
  - `.viewport-main { position:relative }`, `.viewport-stage { flex:1 1 auto }`;
    lower bars (`.viewport-controls`, `.runtime-bar`, `.sim-bar`,
    `.viewport-foot`) become `position:absolute` overlays at the stage bottom
    (bottom 90 / 58 / 28 / 6px, z-index 7, translucent background + border +
    blur); `.transport-note` hidden in this mode. They no longer consume stage
    height.
  - Getting-started card hidden while maximized (not dismissed — returns when
    restored); `updateStartCard()` includes `state.viewportMaximized`.
- Measured: stage 1412×~688, interactive 16:9 scene **1205×678** (≈7.5× original
  area; 85% of window width), control bars overlay the bottom of the image.
- Restore: click `⤡ 还原`, or click any bottom/statusbar drawer tab:
  `setDrawerTab` / `toggleDrawer(expand)` exit maximize first (state false,
  pref saved), then expand the drawer. X-axis drag and undo are verified inside
  铺满; prefs survive reload.
- `#viewport-maximize-btn` itself is outside the stage (zone header), so it is
  always available to exit.

## 4. Other change

- Surface-snap drag hint coordinates now print 3 decimals instead of 2
  (`表面吸附 · ground (-0.846, 0.01, 1.314) …`), because the larger viewport
  produces finer snap hits; the old 2-decimal hint could differ from the exact
  snapped pivot by >0.005 (surface E2E point tolerance). 3 decimals is the
  honest value of the applied pivot.

## 5. Verification

- New real-Chrome `browser-viewport-layout-e2e.mjs` (fresh orbit, **4159 / CDP
  9371**): **16/16**:
  - default: drawer collapsed/26px/body hidden, right 336px; zone 690px high,
    stage 1075×511; interactive 908×511, aspect ≈16:9, area > 400000; 铺满
    button idle; start card available;
  - clicking the logs tab expands the drawer (logs panel visible, height ≥120)
    and shrinks the stage; collapsing restores stage within 4px;
  - 铺满: right column + drawer `display:none`, zone/stage ≥1380px wide, button
    还原; interactive 1205×678, aspect ≈16:9, area > 700000, stage ≥620px;
    start card hidden; control bars `position:absolute`;
  - X drag in 铺满 applies (rev1, hero moves); undo restores rev0;
  - 还原 restores right column 336px + collapsed drawer + default stage;
  - reload keeps 铺满 (`max=1`, right hidden, stage ≥620); restoring after
    reload yields `max=0`, `drawer=1`, default stage; no JS/console errors.
- Regressions: **34 Studio real-Chrome E2Es (502 checks)** all green — prior 33
  suites unchanged (shell 25, legacy 58 etc.) plus viewport-layout 16; mock 332.
  Surface E2E re-run 12/12 after the hint precision change.
- Rust unchanged: **573 passed / 5 ignored**; server 147; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-viewport-large-default.png`,
  `studio-viewport-maximized.png`.

## 6. Honest gaps

- Tuned/measured at 1440×900 only; no explicit smaller-window/mobile
  breakpoints; browser fullscreen (F11) not invoked; maximize hides
  outliner/details and the drawer (restore to edit them); overlay control bars
  in 铺满 cover the bottom strip of the rendered image; drawer drag-resize height
  is not persisted (only collapsed/max prefs are); collapsed default hides the
  prompt/transcript until a tab is clicked; start card can still cover part of
  the large default view until closed; 铺满 is still a still-PNG viewport, not a
  live 60fps stream; the render is 16:9 so wide windows still letterbox slightly
  around the fitted image; no per-scene aspect override.
