# RFC 0042 — Local draft/crash recovery: `nx.studio.draft.v1`, 恢复草稿 / 丢弃草稿 banner

- Status: implemented (P2-30, draft/crash recovery slice; localStorage, single slot)
- Date: 2026-12-21
- Reference: Talos 0.8.3 editor guide — recovery / unsaved changes
  (<https://docs.talosengine.ai/0.8/guides/editor.md>, local copy
  `out/talos-ref/editor.md`). Related: RFC 0041 (project autosave), P2_30 report.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Draft snapshot

- Key `localStorage['nx.studio.draft.v1']`, payload
  `{ version: 1, sceneId, title, revision, savedAt, scene }` where `sceneId` is
  `sceneShotKey()` (`scene_summary.id`, e.g. `projects/A.json` or
  `demos/scenes/orbit-showcase.json`), `scene` is the full scene JSON at the
  last revision.
- `writeDraftNow()` runs at the end of every `renderAll()`; it writes
  **synchronously** only when `draftChecked && !draftNotice` and the current
  `(revision, sceneId)` differs from `draftSavedRevision`/`draftSavedSceneId`.
  So every apply/undo/redo/restore revision change (and any other state refresh
  that changes revision) snapshots the scene immediately, even with autosave
  off. No timer, no beforeunload/pagehide listener (reliable after a crash of
  the tab/JS; nothing needs to run at unload).
- `checkDraftForRecovery()` runs once after `loadInitial()` (post
  `renderAll`). With no draft it only records the current revision as saved.
  - draft sceneId ≠ current scene or `JSON.stringify(draft.scene) ===
    JSON.stringify(current scene)` (server still has the same state) → remove
    the draft, **no banner**;
  - otherwise store `state.draftNotice = {sceneId,title,revision,
    currentRevision,savedAt,scene}`, show the banner, log `发现未保存草稿…`.
- Banner: `#draft-banner` (after the resume banner): dot + `#draft-banner-text`
  (`发现未保存的编辑草稿：<title> · 草稿 revision N · 当前 revision M · 保存于
  <ISO>。恢复会用草稿覆盖当前场景（整场景一次 apply，可 undo）；丢弃则保留当前
  场景。`) + `#draft-restore-btn` 恢复草稿 + `#draft-discard-btn` 丢弃草稿.

## 2. Restore / discard

- `restoreDraft()` → `draftRestoreOps(draft.scene)` → one `applySceneOps`
  batch (one revision, undoable): `set settings`, `runtime` (draft value or
  `null`), `animations`, `telemetry`, `bindings`, `shots` (or `[]`), `entities`,
  `materials`. `version`/`revision` are not set. **`overlays` is not in the
  apply schema** → not restored; if current vs draft overlays differ, the log
  warns. On success: remove draft, clear notice/banner, update saved markers to
  the new revision, log `已恢复未保存草稿（草稿 revision N → 当前 revision M）；
  草稿已清除，记得保存项目…`, `renderAll()`. Restore does **not** save the
  project file (autosave/Ctrl+S remain separate).
- `discardDraft()`: remove draft, hide banner, update saved markers to the
  current revision, log `已丢弃未保存草稿（revision N），保留当前场景。`,
  `renderAll()` (scene unchanged).
- While a notice is pending, `writeDraftNow` is skipped, so the old draft is not
  overwritten; edits made before choosing are not captured until the banner is
  resolved.
- The existing P2-31 `beforeunload` dirty guard still prompts when leaving a
  dirty project; if the user confirms leaving, the draft survives and is
  offered on return. A real crash skips that prompt.

## 3. Verification

- New real-Chrome `browser-draft-recovery-e2e.mjs` (fresh orbit,
  **4167 / CDP 9363**, CDP auto-accepts the beforeunload dialog to simulate a
  crash): **12/12**:
  - Save As A → open A rev0; edit → rev1 and draft
    `{sceneId:'projects/A.json', revision:1, moved hero, savedAt}`;
  - reload while server still rev1 → equal draft cleared silently, no banner;
  - edit → rev2/draft rev2; reopen A via API + reload (server back at rev0) →
    banner `草稿 revision 2 · 当前 revision 0 · 保存于…` + `发现未保存草稿`;
  - 恢复草稿 → one apply rev1, entities/materials/settings equal draft, hero
    moved, draft cleared/banner hidden, log `已恢复未保存草稿…草稿已清除`;
    project file still original (autosave off);
  - edit → rev2/draft; reopen → banner → 丢弃草稿 → scene rev0 original, draft
    cleared/banner hidden, log `已丢弃未保存草稿`; reload → no draft/banner;
  - no JS/console errors.
- Regressions: 27 Studio real-Chrome E2Es (**417 checks**) all green — editor 13,
  transforms 15, multi-select 17, box/handles 11, ergonomics 15, camera 14,
  alt/group 13, surface 12, projects 15, preferences 17, sequencer 15,
  project-management 14, camera-shots 18, output-log 14, centre-pivot 13,
  alt-click 12, trash/new 11, shot-timeline 11, shot-management 12,
  trash-purge 10, scene-shots 11, autosave 10, draft-recovery 12, shell 25,
  assets 18, legacy 58, scene picker 11; mock 332.
- Rust unchanged: **573 passed / 0 failed / 5 ignored**; server **147**; MCP 10.
- Screenshots: `docs/nx/screenshots/studio-draft-recovery-banner.png`,
  `studio-draft-recovery-restored.png`.

## 4. Honest gaps

- Single-slot, per-browser localStorage: editing another scene overwrites the
  previous scene's draft; no cross-tab/other-browser recovery; no draft
  history/versions; no draft of unsaved prompt or view state (selection, camera
  UI state); no server-side draft.
- Snapshot is written on revision changes only; if the page dies **during** an
  in-flight apply, the previous revision's draft is what can be recovered
  (that's expected; no write-ahead log). Notice pending blocks new snapshots;
  restore overwrites any edits made while the banner was up. No automatic
  restore; user must choose. `overlays` not in apply schema → not restored;
  `runtime` absent in draft is written as `null` (clears runtime).
- Restore does not save the project file; user still needs autosave/Ctrl+S.
  beforeunload dirty prompt still fires on interactive reload (user confirms).
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, persistent Jobs queue/log export, keymap
  expansion; P2-2 legacy browser E2Es not re-run.
