# RFC 0019 — Talos-style editor shell, Outliner/Details right column, drawer and theme

- Status: implemented (P2-7, Studio-only shell/theme slice)
- Date: 2026-12-20
- Reference read directly (2026-12-20): Talos Engine 0.8.3 editor guide
  <https://docs.talosengine.ai/0.8/guides/editor.md> — sections **The interface**,
  **The shell**, **The theme**, **The Output Log**, **Editor Preferences**,
  **Viewport modes**, **Play controls**. Local copy used for extraction:
  `out/talos-ref/editor.md` (not committed).
- Related: RFC 0018 (P2-6 picking/gizmo), RFC 0017 (runtime clock), P2_7 report,
  `TALOS_ANALYSIS_AND_PLAN.md`

## 1. What the reference actually says

The Talos guide is unusually explicit about its editor chrome; this iteration
uses those facts rather than inventing a “Talos-like” look:

| Talos reference | NX P2-7 implementation |
|---|---|
| **Theme**: window `#1A1A1A`, panels `#242424`, header strip + menu bar `#1C1C1C`, borders `#383838`, recessed fields `#1E1E1E`, buttons `#3C3C3C`, text `#DCDCDC` over `#9E9E9E` over `#6B6B6B`, accent blue `#0E6BB8`–`#2C7FE8`, 12.5 pt body, 20 pt rows, 3 px radii | CSS variables set to exactly these surface/text values; body `12.5px`; rows `~20–22px`; radii `2–3px`; accent `#2C7FE8`; old orange accent literals bulk-replaced with blue; selection still **orange** (`#f0a030`) as in Talos' `SELECTION` constant; primary buttons blue, neutral controls `#2C2C2C`/`#3C3C3C`; gradients/shadows removed from shell. |
| **Shell order**: menubar (top) → toolbar (one row, top) → status bar (bottom, full width) → right column 320 pt (Outliner over Details, claimed before drawer, runs full height) → drawer (bottom, spans viewport only) → viewport centre | Menubar (30 px) → one-row toolbar (34 px) → status bar (24 px, full width) → right column 336 px full height (toolbar→bottom) → drawer (292 px default) inside centre stack above status bar, beside right column → viewport fills remaining centre area. Grid: `minmax(0,1fr) 336px`; `center-stack` = viewport + drawer. |
| **Toolbar**: one row, not wrapped; left Save/Undo/Redo/Import/Export; centre Edit + transport (green Play, Pause, Step, red Stop); right project name, Settings, Close project | Single-row CSS grid (left 1fr / centre auto / right 1fr). Left: autosave state, **Undo**, **Redo** (moved here from Review), 资产… / 导入模型… (focus Assets tab). Centre: existing Play / Step / Reset transport (green play icon, red reset icon) + `AUTHORING` mode mark. Right: project name + 设置 ⚙. No wrapped toolbar. |
| **Viewport**: game image across the panel; top-left painted overlay names the open scene and authoring/playing; selected entity id in orange under it; view menus float top-left | Top-left overlay: scene title + BEFORE/AFTER chip + `selected · <id>` in orange; hidden when no selection. Overlay is pointer-events:none so picking still reaches the image. Existing Before/After/Diff stays below the stage (still PNG, not live renderer). **Getting started** card top-right (closes; Window menu reopens). |
| **Outliner + Details**: right column, tree over inspector, each under a header strip; search over tree; rows kind mark + name + dim id; selection fills row in accent | Right column is `#scene-panel`. Entities tab now has an **OUTLINER** strip (count), search/type filter, add grid, entity list (max 27vh scroll), then a **DETAILS** strip (selected id) and the existing entity editor. Materials/Settings/Assets tabs remain Details pages. Rows show type mark/name/id/tags; selected row uses blue accent fill; eye button stays (P2-6). |
| **Drawer**: bottom of viewport column only; tabs, resizable/collapsible; status bar buttons open drawer tabs | Drawer has tabs **提示 / 控制台**, **变更审核**, **状态**; resizable splitter (pointer drag), collapse toggle, statusbar `提示/审核/状态` buttons. Pending plan auto-switches to **Review** (visible); Reject switches back to **Prompt**; accepted stays on Review. |
| **Status bar**: full width; left drawer buttons + play line; right build/service/saved | Left: drawer shortcut buttons + play line (`Authoring · 未运行` / `待审核变更` / `播放中` / `处理中: …`). Right: `rev · gen`, `NX native`, `Service · 本地`, saved state, Demos/GitHub links. Bottom site-footer removed/hidden. |
| **Menu bar**: File/Edit/View/Window/Help with actions and shortcut hints | Chinese `文件 / 编辑 / 视图 / 窗口 / 帮助` buttons with a popover. Real actions: refresh, open Assets, focus prompt, undo/redo, duplicate/delete selected, Before/After/Diff, toggle drawer, reset view, drawer tabs, show Getting-started card, Talos guide/GitHub links. Esc/outside click closes. |

## 2. What changed in code

- `apps/studio/index.html`: rewritten to the Talos shell: menubar, toolbar,
  `editor-main` (`center-stack` + `right-column`), drawer, full-width statusbar;
  preserved every existing id used by JS/E2E (prompt/review/status bodies,
  scene panel/tabs, runtime/SIM bars, viewport overlay/gizmo, etc.). The old
  four-quadrant `workspace` grid is gone. Undo/Redo moved to the toolbar;
  `#review-body`, `#status-body`, `#prompt-input` etc. now live in drawer panels.
- `apps/studio/app.js`: new drawer state (`drawerTab`, `drawerCollapsed`),
  `applyDrawerState`/`setDrawerTab`/`toggleDrawer`, menu definitions and
  `openMenu`/`runMenuAction`/`bindMenus`, resizer drag, start-card state,
  `renderEditorChrome()` (toolbar project/save, statusbar, viewport overlay
  scene + selected id, toolbar mode), OUTLINER/DETAILS strips in the entities
  tab, auto-switch to Review on pending, back to Prompt on Reject, prompt tab on
  send. `selectEntity` refreshes chrome; old `renderTopbar` calls it.
- `apps/studio/style.css`: top `:root` surfaces/text/radii changed to Talos
  values; bulk accent replacement from orange to blue (`255,178,94` → `44,127,232`
  etc.); appended a full P2-7 shell override layer (menubar/popover, toolbar,
  geometry, drawer/resizer, Outliner/Details strips, statusbar, start card,
  blue primary buttons, responsive fallback). **No Rust/server changes.**
- New E2E: `crates/nx_studio_server/scripts/browser-shell-e2e.mjs` (**25 checks**).
- No API/schema changes; all CLI/HTTP/MCP contracts unchanged (20 tools, runtime
  clock, picking, assets all still work; E2Es re-run).

## 3. Verification (real Chrome 1440×900, fresh server, orbit-showcase)

- **Shell E2E 25/25**: menubar 5 items; one-row toolbar with undo/play/project;
  geometry right column beside viewport, full height to statusbar; drawer only
  under viewport; statusbar full width; right column 336 px; computed theme
  colours exactly `rgb(26,26,26)` / `rgb(36,36,36)` / `rgb(28,28,28)` /
  `rgb(56,56,56)` / accent `rgb(44,127,232)` / text `rgb(220,220,220)` / 12.5px;
  OUTLINER,DETAILS strips + 4 tabs + selected hero; viewport scene title +
  orange selected id (`rgb(240,160,48)`); drawer tab switching; statusbar tab;
  Window→状态; Escape closes menu; start card close/reopen; toolbar Settings/
  Assets switch Details tabs; drawer collapse/expand preserves height; splitter
  drag grows drawer; pending prompt auto-switches to visible Review; Reject back
  to Prompt; no JS exceptions/console errors.
- Regressions: editor picking/gizmo E2E **13/13**; asset+SIM E2E **18/18**;
  legacy Studio E2E **58/58**; Node mock smoke **332/332**.
- Rust: unchanged from P2-6 — 12-package **566 passed / 0 failed / 5 ignored**;
  `nx_studio_server --lib` 140; `nx_mcp` 10. (No Rust files changed.)
- Screenshots: `docs/nx/screenshots/studio-talos-editor-shell.png`,
  `studio-talos-editor-review.png`, `studio-talos-editor-status.png`,
  `studio-talos-editor-assets.png` (from the shell E2E).

## 4. Honest gaps (this is a web approximation, not native Talos)

- NX Studio remains a browser DOM/CSS app; Talos' editor is native egui drawn
  with the game image in one pass. Matching the palette/shell arrangement is
  not matching the engine product.
- Viewport is still a rendered PNG with `object-fit: contain` (black bars in a
  wide viewport). Talos re-renders the offscreen target at the panel's shape/size
  and fills it; NX does **not** do follow-panel re-render / live streaming yet.
- Menus are a compact functional subset (no File New/Open/Save project,
  Cut/Copy/Paste, Frame Selected, Preferences, keymap, Export); no keyboard
  shortcut system beyond browser defaults/tooltips; no Window visibility toggles
  for Outliner/Details.
- Outliner/Details is one right-column scroll with strips (not two independently
  resizable panes); no folders/locks/pivot; entity-level AABB picking still.
- Drawer has 3 tabs (Prompt/Review/Status), not Talos' Activity/Jobs/Content/Log;
  no per-tab badges/output-log severity filters.
- No Editor Preferences / accent-teal/violet / UI scale / font size / density.
- Earlier gaps remain: Move-only, single-select, no Rotate/Scale, no viewport
  camera navigation, no sequencer/prefabs/projects, no live 60 fps renderer.
- Responsive fallback stacks the right column below the centre at <860 px;
  tested layout is desktop 1440×900.

## 5. Next

Functional editor depth after the shell: Rotate/Scale + local/world/pivot or
multi-select (then sequencer/camera shots, workspace/projects); live renderer /
frame streaming for a real Talos-like viewport.
