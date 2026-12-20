# RFC 0028 — Workspace projects: Save As, project list, open project into a new session

- Status: implemented (P2-16, workspace/projects slice)
- Date: 2026-12-20
- Reference: Talos 0.8.3 editor guide — projects/workspace, opening and saving
  scenes (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0021 (built-in scene picker / open
  scene), P2_16 report.
- Server (`state.rs`, `body.rs`, `server.rs`) + Studio (`apps/studio/**`).

## 1. Storage model

Saved projects are plain Scene JSON files under `<engine_root>/projects/`:

```
projects/
  my-project.json       # pretty JSON + trailing newline, identical to a scene
```

The file is a normal scene (can be inspected/versioned/reopened by path), not a
wrapper bundle. Saving is **Save As**: it writes an independent snapshot of the
current scene and never changes the live revision, history, checkpoints, scene
label or camera state. Opening a project starts a new Studio session exactly like
opening a built-in scene: strict validation, fresh revision 0, empty
history/checkpoints, cleared preview frames, new bootstrap before/after/diff
render, new `scene_label = "projects/<name>.json"`.

## 2. HTTP API

- `GET /api/projects` → `{directory:"projects", projects:[{name, file, path,
  title, entities, materials, bytes, modified_unix}]}`. Reads `projects/*.json`;
  invalid/non-JSON files are skipped, missing dir → empty list. Sorted by
  `modified_unix` descending, then name. `title` uses the existing
  `scene_title("projects/<name>.json")` (words title-cased).
- `POST /api/save-project` body `{name}` (strict; see below) → `{ok, name, path,
  title, entities, materials, bytes}`. Creates `projects/` if needed; serializes
  the current Scene pretty + `\n`; writes `.name.saving.tmp` then replaces
  `projects/<name>.json` (existing file overwritten). Adds a `project.save` log
  entry and persists state; scene revision/generation unchanged.
- `POST /api/open-project` body `{name}` → same shape as `/api/open-scene`
  (`{ok, path, title, entities, materials}`). Reuses the new private
  `StudioState::open_scene_in_dir(relative, dir)` (the old `open_scene_file` is
  now a wrapper with `demos/scenes`; `open_project_file(name)` passes
  `projects`). Canonicalized parent must equal the canonical project dir; only
  direct `projects/*.json` files are reachable.
- **Name rules** (`parse_project_name_body`, also used for save): body only
  `{name}`; string trimmed; 1..=48 chars; no leading/trailing dot, no `..`; no
  control chars, no `/ \ : * ? " < > |`; no trailing space. Spaces and CJK are
  allowed. The file is always `projects/<name>.json`. Errors are 400 with a hint.
- Tests: `project_name_accepts_safe_names_and_rejects_paths` (valid spaces/CJK;
  many invalid forms); server lib **146**; full Rust **572 / 5 ignored**.

## 3. Studio UI

- New toolbar button **`#toolbar-project-btn` 项目…** and File → 项目 / 工作区…
  open `#project-modal` (same `.scene-modal` shell, eyebrow
  `WORKSPACE · PROJECTS`, title 项目 / 工作区).
- The modal contains:
  - note: Save As writes `projects/<name>.json`, doesn't change revision/undo;
    opening starts a new session (rev 0, history/checkpoints/preview cleared,
    initial before/after re-rendered);
  - `#project-modal-error` (errors), `#project-save-form` with
    `#project-name-input` (maxlength 48, autocomplete off), submit
    `#project-save-btn` 另存为项目, `#project-save-status` feedback line;
  - `#project-list` of `.scene-card.project-card[data-project-name]` buttons:
    `PROJECT` badge (+ `CURRENT` when the open session is that project), name,
    title + path, counts/bytes, open label; empty state text when none;
    each card calls `openSavedProject(name, button)`.
- `saveCurrentProject()`: refuses while `state.busy` (message), POSTs
  `/api/save-project`, sets status `已保存 projects/<name>.json · N B · 当前
  revision/历史未变`, logs a system message, refreshes the list (card appears,
  stamped as up to date), keeps the modal open; server errors shown in the error
  node; button disabled while in flight.
- `openSavedProject()`: disables cards, shows opening label, POSTs
  `/api/open-project`, then `window.location.reload()` (new Studio session:
  history UI, runtime frames, badges from the server's new state). On error
  cards re-enable and the message is shown.
- The modal is reloaded from `/api/projects` each open (cached list shown
  immediately); Escape / backdrop / × close; closes the scene modal if open.
  Invalid names (e.g. `bad/name`) show the server's 400 hint and create no file.
- Current project detection compares `scene_summary.id` with `projects/<name>.json`.

## 4. Verification

- New real-Chrome `browser-projects-e2e.mjs`: **15/15**:
  - initial orbit rev 0 / 7 entities; toolbar opens modal, list loads;
  - Save As `e2e-proj-<pid>` writes pretty JSON (hero original, trailing newline),
    status line, listed by `/api/projects` (title/counts/path/bytes), live
    revision + scene label unchanged;
  - edit after save (X drag → rev 1) leaves the saved file untouched;
  - open project card → reload: title = project name, rev 0, hero original,
    7 entities, `scene_summary.id = projects/<name>.json`, undo disabled;
  - Save As second copy from opened project: both listed, current marked,
    revision stays 0; invalid `bad/name` → error incl. 路径分隔符, no file;
  - no JS exceptions/console errors. Test project files removed in `finally`.
- Regressions: all Studio E2Es (13/15/17/11/15/14/13/12/25/18/58/11) + mock 332;
  the Alt/group E2E now waits for stable gizmo geometry before the Alt drag
  (0.42 of the arrow) to avoid a post-layout click miss — test-only robustness.
- Rust: **572 passed / 0 failed / 5 ignored**; server **146**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-projects-save-as.png`,
  `studio-projects-opened.png`, `studio-projects-invalid-name.png`.

## 5. Honest gaps

- "Workspace" here = Save As / list / open of plain scene JSON; **no**
  rename/delete/duplicate project, no project folders or thumbnails, no recent
  projects persistence beyond the sorted list, no new blank scene, no autosave,
  no unsaved-change guard when opening another project/scene, no assets bundled
  per project (relative asset paths still resolve from the workspace), no
  project-level metadata beyond the file name/title.
- Saving over an existing project name silently overwrites it (no confirm).
- No Preferences dialog / remappable keymap; no Jobs/Output Log tabs; no
  Sequencer/camera shots; no live 60 fps viewport/frame streaming (PNG viewport;
  camera navigation commit-on-release).
- P2-2 legacy browser E2Es (model/material/telemetry/animation) not re-run.
