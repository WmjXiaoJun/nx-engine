# P2-7 Report — Talos-referenced editor shell layout + theme (Studio shell v2)

> **Follow-up:** P2-8 adds the Rotate/Scale transform tools, World/Local space,
> snapping and W/E/R/Q toolstrip inside this shell. Shell E2E still passes 25/25.
> See `P2_8_EDITOR_TRANSFORM_TOOLS_ROTATE_SCALE_REPORT.md` and RFC 0020.

- Date: 2026-12-20
- Baseline: P2-6 code `fc37b48` / docs `d3858a5` (566 Rust passed / 5 ignored;
  editor E2E 13/13; assets+SIM 18/18; legacy 58/58; mock 332; CI run
  `50555671605` 5/5)
- User direction: “下一步 然后你找一下他的编辑器样式布局风格 按照那个来做”.
  I re-fetched and read the **Talos 0.8.3 editor guide** sections *The interface*,
  *The shell*, *The theme*, *The Output Log*, *Editor Preferences*,
  *Viewport modes*, *Play controls*:
  <https://docs.talosengine.ai/0.8/guides/editor.md> (local extraction
  `out/talos-ref/editor.md`). RFC 0019 records reference → implementation.
- Scope: **Studio web shell + theme only**, no Rust/server/API changes. It mirrors
  the Talos editor *arrangement and reference palette*; it is a web approximation
  of a native egui editor, not a pixel clone/product equivalence.

## 1. Result

![NX Studio Talos-referenced editor shell](screenshots/studio-talos-editor-shell.png)

### Shell order (Talos guide → NX)

Talos guide: menubar → one-row toolbar (transport centred) → full-width status
bar → right column 320 pt with **Outliner over Details**, claimed before the
drawer so it runs full height → bottom drawer spanning **only the viewport** →
viewport fills the centre.

NX now does the same:

1. **Menubar** (30 px): `NX Studio EDITOR`, menus **文件 / 编辑 / 视图 / 窗口 / 帮助**
   (popover; real actions below), right-side model badge / service connection /
   refresh. The duplicated scene label moved to the toolbar only.
2. **Toolbar** (34 px, one fixed CSS grid row, never wraps): left `AUTOSAVE` +
   state text, **Undo**, **Redo** (moved from Review), `资产…`, `导入模型…`;
   centre existing **Play / 单步 / 重置** transport (green play icon, red reset)
   + `AUTHORING` / `PLAYING` / `RUNTIME` mode mark; right project name +
   `设置 ⚙`. Buttons call the same handlers as before (one behaviour, not a
   second implementation).
3. **Right column** (336 px, full toolbar→statusbar height): `OUTLINER · DETAILS`
   `场景 / 详情` with existing 4 tabs 实体 / 材质 / 设置 / 资产. Entities tab now
   renders an **OUTLINER** strip (entity count) + search/type filter + add grid +
   scrollable entity list (~27vh) and then a **DETAILS** strip (selected id) +
   the existing entity inspector. Other tabs are Details pages. Eye toggle and
   duplicate/delete/name/transform editors remain.
4. **Drawer** (292 px default, centre column only): tabs **提示 / 控制台**,
   **变更审核**, **状态**; pointer-draggable top splitter; `▾ 收起` collapse
   toggle (restores previous height); statusbar shortcut buttons open tabs.
   Pending plans auto-switch to visible Review; **Reject** returns to Prompt;
   sending a prompt brings Prompt up; accepted/undone results stay visible.
5. **Status bar** (24 px, full width): left 提示/审核/状态 + play line
   (`Authoring · 未运行` / `待审核变更` / `播放中` / `处理中：…`); right
   `rev · gen`, `NX native`, `Service · 本地`, saved state, Demos/GitHub.
   Old site-footer removed/hidden.
6. **Viewport**: top-left overlay names the scene + BEFORE/AFTER mode, and the
   selected entity id in **orange** (`#f0a030`), matching Talos'
   `viewport.overlay` / `viewport.selection`. A dismissible **GETTING STARTED**
   card sits top-right (close ×; reopen from 窗口 → 显示快速上手卡片).
   Picking/gizmo overlay still receives clicks under those (pointer-events:none).
7. **Menus are functional**: refresh, open Assets, focus prompt; undo/redo,
   duplicate/delete selected; Before/After/Diff, toggle drawer, reset view;
   drawer tabs, show getting-started; Talos guide/GitHub links. Esc or clicking
   outside closes; opening one closes the previous.

### Theme (values from Talos guide "The theme")

| Role | Talos reference | NX P2-7 |
|---|---|---|
| window | `#1A1A1A` | `--bg`/app/body `#1a1a1a` |
| panels | `#242424` | `--panel` `#242424` |
| menu/header strip | `#1C1C1C` | menubar, zone heads, drawer bar, statusbar `#1c1c1c` |
| borders | `#383838` | `--line` `#383838` |
| recessed fields | `#1E1E1E` | `--input` `#1e1e1e` |
| buttons | `#3C3C3C` | neutral `#2c2c2c`/border `#3c3c3c`; hover `#3c3c3c` |
| text | `#DCDCDC` / `#9E9E9E` / `#6B6B6B` | exact variables |
| accent | `#0E6BB8`–`#2C7FE8` | `#2c7fe8` primary/selected tabs/active drawer underline |
| selection | orange | viewport selected id + gizmo marker; selected row uses blue accent fill |
| body / rows / radii | 12.5 pt / 20 pt / 3 px | body 12.5 px; rows 20–23 px; radii 2–3 px |

Old orange accent literals in CSS were bulk-replaced with the blue accent;
gradients/shadows on core controls were removed in the override layer. Screens
below show the Review and Status drawer tabs.

![Review drawer on the new shell](screenshots/studio-talos-editor-review.png)

![Status drawer on the new shell](screenshots/studio-talos-editor-status.png)

![Assets Details page on the new shell](screenshots/studio-talos-editor-assets.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome shell E2E (`browser-shell-e2e.mjs`) | **25/25** — see below |
| Editor picking/gizmo E2E regression | **13/13** |
| Assets + SIM E2E regression | **18/18** |
| Legacy Studio E2E regression | **58/58** |
| Node mock smoke | **332/332** |
| Rust suite | unchanged (no Rust changes): 566 passed / 5 ignored; server 140; MCP 10 |
| Real backend | fresh `nx-studio-server` + orbit-showcase; pending prompt → Review auto-switch → Reject → Prompt verified |
| GitHub Actions `nx-ci` | run `50559066704` (commit `581bc0c`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Shell E2E covers: 5 menu labels; one-row toolbar contains Undo + Play + project
name; right column beside viewport, full height to statusbar; drawer only under
viewport; statusbar full width; viewport >2× right column; computed theme values
(`rgb(26,26,26)`, `rgb(36,36,36)`, `rgb(28,28,28)`, `rgb(56,56,56)`, accent
`rgb(44,127,232)`, text `rgb(220,220,220)`, 12.5px); OUTLINER,DETAILS strips +
4 tabs + selected hero; viewport title + orange selected id (`rgb(240,160,48)`);
drawer tab switching; statusbar tab; Window→状态; Escape closes menu; start card
close/reopen; toolbar Settings/Assets switch Details tabs; drawer collapse/
expand restores height; splitter drag grows drawer; pending prompt auto-switches
to visible Review; Reject returns to Prompt; no JS exceptions/console errors.
Artifacts: `out/studio/verify/shell-e2e/` (result JSON + screenshots),
`out/studio/verify/{editor-shell,shell-assets,shell-legacy}/`.
Screenshots copied to `docs/nx/screenshots/studio-talos-editor-*.png`.

## 3. Honest gaps

- **Web approximation, not native Talos.** Studio is DOM/CSS; Talos is egui drawn
  with the game image in one pass. Palette/shell arrangement matched, not the
  product.
- **Viewport is still a PNG** with `object-fit: contain` (black bars in the wide
  panel). Talos re-renders its offscreen target at the panel's shape/size and
  fills the viewport; NX has no follow-panel re-render / live streaming.
- Menus are a functional subset: no File New/Open/Save project, Cut/Copy/Paste,
  Frame Selected, Editor Preferences, keymap, Export. No global shortcut system.
- Right column: Outliner + Details are strips inside one scroll (not two
  independently resizable panes); no folders/locks; AABB entity picking only.
- Drawer tabs are Prompt/Review/Status, not Talos Activity/Jobs/Content/Log; no
  log severity chips/search, no per-tab badges.
- No Editor Preferences / teal-violet accent / UI scale / font size / density.
- Previous gaps remain: Move-only gizmo, single-select, no Rotate/Scale, no
  viewport camera navigation, no Sequencer/prefabs/workspace, no live 60 fps.
- Responsive fallback stacks the right column below centre at <860 px; tested at
  1440×900.

## 4. Files changed

- `apps/studio/index.html` — rewritten Talos shell (all old ids preserved).
- `apps/studio/app.js` — drawer/menu/statusbar/chrome/start-card/outliner strips.
- `apps/studio/style.css` — Talos palette + P2-7 shell/theme override layer.
- `crates/nx_studio_server/scripts/browser-shell-e2e.mjs` — new 25-check E2E.
- Docs: RFC 0019, this report, README, USER_GUIDE, TALOS plan, demos README,
  P2_6 report follow-up note; 4 screenshots.
