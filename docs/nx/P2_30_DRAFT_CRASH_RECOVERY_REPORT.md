# P2-30 Report — Local draft / crash recovery: `nx.studio.draft.v1`, 恢复草稿 / 丢弃草稿 banner

> **Follow-up:** P2-31 adds Output Log TXT/JSON export (filtered audit log
> download); all 28 E2Es pass. See `P2_31_OUTPUT_LOG_EXPORT_REPORT.md` and
> RFC 0043.

- Date: 2026-12-21
- Baseline: P2-29 code `d870692` / docs `209cd6b` (Rust 573 / 5 ignored; server
  147; MCP 10; 26 Studio E2Es 405 checks; mock 332; CI run `50649850903` 5/5)
- Goal round 11/12. Closes part of the “not crash/draft recovery” gap from
  P2-29: a localStorage snapshot is written on every scene revision change; on
  load a differing draft for the same scene shows a banner with **恢复草稿**
  (whole-scene apply) / **丢弃草稿**. Single-slot, per-browser; no automatic
  restore; gaps listed.
- Studio-only (`apps/studio/**`); no server/schema change.

## 1. Result

![On reopen after a simulated crash: draft revision 2 vs current revision 0, 恢复草稿 / 丢弃草稿 banner](screenshots/studio-draft-recovery-banner.png)

- `localStorage['nx.studio.draft.v1']` =
  `{version:1, sceneId, title, revision, savedAt, scene}`; `writeDraftNow()` at
  the end of `renderAll()` writes synchronously whenever `(revision, sceneId)`
  changes (draftChecked && no pending notice); no timer, no unload listener.
- `checkDraftForRecovery()` after `loadInitial()`: no draft → record current;
  equal scene or other scene → silently clear; otherwise `state.draftNotice` +
  `#draft-banner` text (`草稿 revision N · 当前 revision M · 保存于 ISO`) + log
  `发现未保存草稿…`.
- **恢复草稿** `#draft-restore-btn` → `draftRestoreOps`: one apply batch
  `set settings/runtime/animations/telemetry/bindings/shots/entities/materials`
  (one revision, undoable); verifies no busy; success removes draft, hides
  banner, logs `已恢复未保存草稿（草稿 revision N → 当前 revision M）；草稿已
  清除，记得保存项目…`; **does not save the project file** (autosave/Ctrl+S
  separate). `overlays` is not in apply schema → not restored (log warns when
  it differs).
- **丢弃草稿** `#draft-discard-btn`: removes draft, hides banner, keeps current
  scene, logs `已丢弃未保存草稿（revision N）`.
- Equal draft on reload (server still has the same revision) is cleared with
  **no banner**; pending notice blocks draft overwrites.
- New E2E `browser-draft-recovery-e2e.mjs` (4167 / CDP 9363): **12/12** — Save
  As A/open rev0; edit rev1 → draft rev1; reload with server still rev1 → no
  banner/draft cleared; edit rev2 → reopen A via API (server rev0) + reload →
  banner `草稿 revision 2 · 当前 revision 0` + log; 恢复草稿 → rev1, scene
  entities/materials/settings equal draft, draft cleared/banner hidden/log,
  project file still original; edit rev2 → reopen → banner → 丢弃草稿 → rev0
  original, cleared; reload after discard → no draft/banner; no JS/console
  errors. (The E2E auto-accepts the existing beforeunload dirty prompt to
  simulate a crash.)

![After 恢复草稿: scene back to draft pose (rev 1), banner gone, draft cleared, 项目未保存 badge remains](screenshots/studio-draft-recovery-restored.png)

## 2. Verification

| Check | Result |
|---|---|
| New real-Chrome draft recovery E2E | **12/12** |
| Editor / transforms / multi-select / box+handles | 13 / 15 / 17 / 11 |
| Ergonomics / camera / alt+group / surface | 15 / 14 / 13 / 12 |
| Projects / preferences / sequencer | 15 / 17 / 15 |
| Project management / camera shots / output log | 14 / 18 / 14 |
| Centre pivot / alt-click / trash+new | 13 / 12 / 11 |
| Shot timeline / shot management / trash purge | 11 / 12 / 10 |
| Scene shots / autosave / draft recovery | 11 / 10 / 12 |
| Shell / assets / legacy / scene picker | 25 / 18 / 58 / 11 |
| **27 Studio real-Chrome E2Es total** | **417 checks green** |
| Node mock smoke | 332/332 |
| Rust 12-package suite | unchanged **573 passed / 0 failed / 5 ignored** |
| `nx_studio_server --lib` / `nx_mcp` | 147 / 10 |
| GitHub Actions `nx-ci` | run `50655149336` (commit `8d01bdf`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/draft-recovery-e2e/` (result JSON + banner/
restored screenshots).

## 3. Files changed

- `apps/studio/index.html`: `#draft-banner` (dot, `#draft-banner-text`,
  `#draft-restore-btn`, `#draft-discard-btn`) after the resume banner.
- `apps/studio/app.js`: els `draftBanner`/`draftBannerText`/`draftRestoreBtn`/
  `draftDiscardBtn`; state `draftChecked`/`draftNotice`/`draftSavedRevision`/
  `draftSavedSceneId`; `DRAFT_STORAGE_KEY`; `readDraft`, `clearDraftStorage`,
  `writeDraftNow`, `renderDraftBanner`, `checkDraftForRecovery`,
  `draftRestoreOps`, `restoreDraft`, `discardDraft`; renderAll end hooks;
  loadInitial `checkDraftForRecovery()`; bind buttons.
- `apps/studio/style.css`: `.draft-banner`, dot, text, buttons.
- New E2E `crates/nx_studio_server/scripts/browser-draft-recovery-e2e.mjs`.
- Docs/screenshots: RFC 0042, this report, README/USER_GUIDE/plan/demos README,
  P2_29 follow-up; `studio-draft-recovery-banner.png`,
  `studio-draft-recovery-restored.png`.

## 4. Still NOT implemented (honest)

- Single-slot, per-browser localStorage: editing another scene overwrites the
  prior scene's draft; no cross-tab/other-browser recovery, no draft history/
  versions, no selection/camera UI state, no server-side draft; if the page
  dies mid-apply the previous revision is what is recoverable (no WAL); pending
  notice freezes snapshots and restore overwrites edits made while banner is up
  (no merge); no automatic restore; overlays not restored (not in apply schema);
  restore does not save the project; interactive reload still shows the
  beforeunload dirty prompt.
- Still missing: hierarchy/parent-child, AABB pivot, vertex/edge snapping, true
  ring occlusion, crossfade/frame-accurate shot playback, clip/track management,
  F-curves, autokey, live animation evaluation, live 60 fps viewport/frame
  streaming, project assets/thumbnails, persistent Jobs queue/log export, keymap
  expansion; P2-2 legacy browser E2Es not re-run.
