# P2-37 Report — Large viewport layout: default-collapsed drawer + 铺满 mode

> **Follow-up:** P2-38 adds the 活动 / Activity tab (session prompt/assistant/
> system feed); all 35 E2Es pass. See `P2_38_ACTIVITY_TAB_REPORT.md` and RFC
> 0050.

- Date: 2026-12-21
- Baseline: P2-36 code `107450c` / docs `0ca3879` (Rust 573 / 5 ignored; server
  147; MCP 10; 33 Studio E2Es 486 checks; mock 332; CI run `50762767252` 5/5)
- Trigger: user feedback — “三维显示的窗口就那么一小块，请你设计一下铺满了”.
  Redesigns the Studio workspace so the 3D view dominates, and adds a one-click
  window-filling 铺满 mode. Studio-only; no server/schema change.
- Goal round 17 (goal extended to 20 rounds on the user's request).

## 1. Before / after (1440×900, inner 1424×805)

| Metric | Before (P2-36) | After: default large | After: 铺满 |
|---|---|---|---|
| Drawer | expanded 292px | **collapsed 26px tab bar** | hidden (display:none) |
| Viewport zone | 1087×424 | 1087×**690** | **1424×717** |
| Stage | 1075×249 | 1075×**511** | 1412×~688 |
| 16:9 rendered/interact scene | **443×249** | **908×511** (≈4.2× area) | **1205×678** (≈7.5× area) |
| Right column | 336px | 336px | hidden (full-window 3D) |

![默认大视口布局：底部抽屉收起为标签栏，3D 视口 908×511，右上角「⤢ 铺满」](screenshots/studio-viewport-large-default.png)

![铺满模式：右侧面板/抽屉隐藏，3D 画面 1205×678，控制条叠加在画面底部](screenshots/studio-viewport-maximized.png)

## 2. What changed

- **Default-collapsed drawer** (`state.drawerCollapsed: true`): only the 26px
  tab bar shows at the bottom; clicking any tab (`setDrawerTab`) expands the
  drawer as before; `#drawer-toggle` collapses; resizer drag still works.
  Collapsed state persisted in
  `localStorage['nx.studio.layout.drawer-collapsed.v1']`.
- **铺满 mode** (`#viewport-maximize-btn` in the viewport header, `⤢ 铺满` ↔
  `⤡ 还原`): `state.viewportMaximized` persisted in
  `localStorage['nx.studio.layout.viewport-max.v1']`; `#app[data-viewport-max]`
  hides `.right-column` + `.drawer`, makes the editor one column, and in 铺满
  overlays `.viewport-controls` / `.runtime-bar` / `.sim-bar` / `.viewport-foot`
  on the bottom of the stage (absolute, z-index 7, translucent) instead of
  spending stage height; transport note hidden; getting-started card hidden
  while maximized (not dismissed). `toggleViewportMaximized()` logs, re-renders
  and re-syncs gizmo geometry (`updateViewportInteraction`). Clicking a
  drawer/statusbar tab or expanding the drawer exits 铺满 first.
- **Surface-snap hint** now prints 3 decimals (`表面吸附 · ground (-0.846, 0.01,
  1.314) …`); with the larger viewport the exact snap point was finer than the
  old 2-decimal hint and the old hint-only error could reach 0.0054 > the 0.005
  tolerance.
- New real-Chrome E2E `browser-viewport-layout-e2e.mjs` (4159 / CDP 9371):
  **16/16** — default geometry/aspect, tab expands drawer & shrinks stage,
  collapse restores, 铺满 hides panels + 1205×678 interactive viewport + absolute
  overlay bars + hidden start card, X drag rev1 + undo in 铺满, 还原 restores
  right column/collapsed drawer/stage, 铺满 persists across reload (and restores
  with drawer still collapsed), no JS/console errors.

## 3. Verification

| Check | Result |
|---|---|
| New real-Chrome viewport layout E2E | **16/16** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Output-log export / profiler / shot auto-sync | 10 / 11 / 13 |
| Jobs history / AABB pivot / history | 12 / 13 / 10 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| Viewport layout | 16 |
| **34 Studio real-Chrome E2Es total** | **502 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50773014963` (commit `b657761`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/viewport-layout-e2e/` (result JSON +
`viewport-default-large.png`, `viewport-maximized.png`).

## 4. Files changed

- `apps/studio/index.html`: `#viewport-maximize-btn` in viewport `.zone-meta`.
- `apps/studio/app.js`: els `viewportMaximizeBtn`; state `drawerCollapsed: true`
  default, `viewportMaximized`; `LAYOUT_*_STORAGE_KEY`; `saveLayoutPrefs`,
  `applyViewportMaximizeState`, `loadLayoutPrefs`, `toggleViewportMaximized`;
  `setDrawerTab`/`toggleDrawer` save prefs and exit 铺满 on expand;
  `updateStartCard` hides card in 铺满; `init` calls `loadLayoutPrefs`;
  button binding; surface hint `toFixed(3)`.
- `apps/studio/style.css`: `.viewport-max-btn` styles and `#app[data-viewport-
  max="true"]` grid/panel hiding + overlay bar layout.
- New E2E `crates/nx_studio_server/scripts/browser-viewport-layout-e2e.mjs`.
- Docs/screenshots: RFC 0049, this report, README/USER_GUIDE/plan/demos README,
  P2_36 follow-up; `studio-viewport-large-default.png`,
  `studio-viewport-maximized.png`.

## 5. Still NOT implemented (honest)

- Layout measured at 1440×900 only; no small-window/mobile breakpoints; no
  browser fullscreen request; 铺满 hides outliner/details + drawer (restore to
  edit them); overlay control bars cover the bottom strip of the image; drawer
  drag-resize height not persisted (only collapsed/max prefs); collapsed default
  hides prompt/transcript until a tab is clicked; start card can still cover
  part of the default large view until closed; 铺满 is still a still-PNG
  viewport, not a live 60fps stream; render is 16:9 so very wide windows still
  letterbox the fitted image; no per-scene aspect override.
- Previous gaps unchanged: Activity / Content / Library / Animator tabs; Profiler
  is client `api()` timings only; Jobs is a client localStorage journal (not a
  server queue); no per-step undo labels/jump/Diff; checkpoints session-scoped;
  hierarchy/parent-child, vertex/edge snapping, true ring occlusion,
  crossfade/frame-accurate shot playback, clip/track management, F-curves,
  autokey, live animation evaluation, live 60 fps viewport/frame streaming,
  project assets/thumbnails, keymap expansion; P2-2 legacy browser E2Es not
  re-run.
