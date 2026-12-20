# P2-16 Report — Workspace projects: Save As, project list, open project into a fresh session

> **Follow-up:** P2-17 adds Editor Preferences (snap defaults, six remappable
> shortcuts, localStorage); all regressions pass. See
> `P2_17_EDITOR_PREFERENCES_REMAP_SHORTCUTS_REPORT.md` and RFC 0029.

- Date: 2026-12-20
- Baseline: P2-15 code `0ad7959` / docs `bce4324` (Rust 571 / 5 ignored; server
  145; MCP 10; surface/ring-fade E2E 12/12; alt/group 13/13; camera 14/14;
  ergonomics 15/15; box/handles 11/11; multi-select 17/17; shell 25/25; editor
  13/13; transforms 15/15; assets 18/18; legacy 58/58; scene picker 11/11; mock
  332; CI run `50598941282` 5/5)
- Goal round 3: continue NX editor parity. This slice starts the **Workspace /
  projects** direction: Save As to plain scene JSON, project list, open project
  into a new rev-0 session, current-project marking, invalid-name errors.
  Remaining gaps (Sequencer, preferences, live viewport, etc.) are listed
  honestly.
- Server (`state.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Result

![Projects modal after Save As](screenshots/studio-projects-save-as.png)

### A. Server: `projects/*.json` workspace

- `GET /api/projects` lists `projects/*.json` (invalid JSON skipped):
  `{name, file, path, title, entities, materials, bytes, modified_unix}` sorted
  by modified desc then name; title via existing `scene_title`. Missing dir →
  empty list.
- `POST /api/save-project {name}` → `{ok,name,path,title,entities,materials,bytes}`:
  pretty Scene JSON + trailing newline → `projects/<name>.json` (tmp then
  rename; overwrite existing); logs `project.save`, persists state; **does not
  change live revision/generation/history/label**.
- `POST /api/open-project {name}` → opens `projects/<name>.json` via the
  refactored `StudioState::open_scene_in_dir` (old `open_scene_file` = wrapper
  for `demos/scenes`): canonical parent containment, strict Scene validation,
  fresh session **revision 0**, empty history/checkpoints, cleared preview
  frames, new bootstrap before/after/diff render, label
  `projects/<name>.json`, `scene.open` log.
- Strict name parser `parse_project_name_body`: `{name}` only; trimmed
  1..=48 chars; allows spaces/CJK; rejects path separators, `: * ? " < > |`,
  control chars, leading/trailing dot, `..`, trailing space. Files always direct
  under `projects/`.
- Tests: new parser test; server lib **146**; full Rust **572 / 5 ignored**.

### B. Studio: 项目… toolbar + File menu modal

- `#toolbar-project-btn` 项目… / File → 项目 / 工作区… opens `#project-modal`
  (`WORKSPACE · PROJECTS`), list from `/api/projects`, empty-state text,
  current project marked `CURRENT` (compares `scene_summary.id`).
- Form `#project-save-form`: `#project-name-input` (max 48), 另存为项目,
  status line; Save As → POST → status `已保存 projects/<name>.json · N B · 当前
  revision/历史未变`, system log, list refresh (new card) — modal stays open,
  current scene unchanged. Errors appear in `#project-modal-error`; save refused
  while `state.busy`.
- Project cards `.project-card[data-project-name]`: name, title + path, counts/
  bytes, open label → POST `/api/open-project` then `window.location.reload()`
  into the new session (rev 0, history cleared, initial render).
- Escape / backdrop / × close; closes the scene modal if open; list refreshed on
  each open.
- E2E (`browser-projects-e2e.mjs`) **15/15**: Save As writes file with hero
  original + trailing newline; list entry; live rev/label unchanged; edit to
  rev 1 leaves snapshot untouched; opening card reloads to title = project name,
  rev 0, hero original, 7 entities, id `projects/<name>.json`, undo disabled;
  Save As second copy lists both, current marked, rev 0; invalid `bad/name` →
  error incl. 路径分隔符 and no file; no JS/console errors. Test project files
  removed in finally.

![Opened project session (rev 0, title from project name)](screenshots/studio-projects-opened.png)

![Invalid project name error](screenshots/studio-projects-invalid-name.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome projects E2E (`browser-projects-e2e.mjs`) | **15/15** |
| Editor picking/Move E2E | 13/13 |
| Transforms single E2E | 15/15 |
| Multi-select/group E2E | 17/17 |
| Box select + plane/uniform handles E2E | 11/11 |
| Editor ergonomics E2E | 15/15 |
| Camera navigation E2E | 14/14 |
| Alt duplicate / group / view-ring E2E | 13/13 (after test waits for stable gizmo geometry) |
| SURFACE snap + ring fade E2E | 12/12 |
| Shell E2E | 25/25 |
| Assets + SIM E2E | 18/18 |
| Legacy Studio E2E | 58/58 |
| Scene picker E2E | 11/11 |
| Node mock smoke | 332/332 |
| Rust 12-package suite | **572 passed / 0 failed / 5 ignored** (+1 parser test) |
| `nx_studio_server --lib` / `nx_mcp` | **146** / 10 |
| GitHub Actions `nx-ci` | run `50600751153` (commit `a3ffb77`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/projects-e2e/` (result JSON + save-as/opened/
invalid-name screenshots). Note: the Alt/group E2E's first drag now polls until
the gizmo geometry is stable and starts at 0.42 of the X arrow, avoiding a
post-layout click miss after the extra toolbar button; product behavior
unchanged.

## 3. Files changed

- Server:
  - `state.rs`: `open_scene_in_dir(relative, dir)` refactor;
    `open_scene_file` wrapper; `open_project_file(name)`; `save_project_file(name)`
    (pretty JSON, tmp+rename, log, persist, no revision change).
  - `body.rs`: `parse_project_name_body` + test.
  - `server.rs`: `GET /api/projects`, `POST /api/save-project`,
    `POST /api/open-project` routes/handlers; import.
- Studio:
  - `index.html`: 项目… toolbar button; `#project-modal` (form/status/list);
    save-status span.
  - `app.js`: els/state `projectsCache`; project modal functions
    (`projectModalError`, `renderProjectList`, `refreshProjectList`,
    `openProjectModal`, `closeProjectModal`, `saveCurrentProject`,
    `openSavedProject`, `bindProjectModal`), File menu item/action,
    `bindProjectModal()` init.
  - `style.css`: project form/list/card/empty-state styles.
- New E2E `crates/nx_studio_server/scripts/browser-projects-e2e.mjs`; robustness
  polling in `browser-alt-duplicate-group-e2e.mjs`.
- Docs/screenshots: RFC 0028, this report, README/USER_GUIDE/plan/demos README,
  P2_15 follow-up; `studio-projects-save-as.png`, `studio-projects-opened.png`,
  `studio-projects-invalid-name.png`.

## 4. Still NOT implemented (honest)

- Workspace here = Save As / list / open plain scene JSON: no delete/rename/
  duplicate project, no folders/thumbnails, no new blank scene, no autosave or
  unsaved-change guard, no recent list beyond the sorted project list, no
  project-bundled assets, no metadata beyond name/title; same-name Save As
  overwrites silently.
- No Preferences dialog / remappable keymap, no Jobs/Output Log tabs, no
  Sequencer/camera shots, no hierarchy/parent-child, no centre pivot; no live
  60 fps viewport/frame streaming (PNG viewport; camera navigation remains
  commit-on-release).
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
