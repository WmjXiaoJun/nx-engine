# P2-48 Report — Per-shot crossfade override: optional `shots[].fade_s`

> **Follow-up:** P2-49 adds checkpoint rename + two-step delete in the History
> tab (server API + inline form/arm, persistence/audit, stale-row 404 refresh);
> all 46 E2Es / 683 checks pass. See
> `P2_49_CHECKPOINT_MANAGEMENT_REPORT.md` and RFC 0061.

- Date: 2026-12-29
- Baseline: P2-47 code `2860504` / docs `885ed90` (Rust 573 / 5 ignored; server
  147; MCP 10; 44 Studio E2Es 651 checks; mock 332; CI run `52331499723` 5/5)
- Goal round 25/28. Closes the “per-shot transition” gap left by P2-47: each
  camera shot can now override the sequence crossfade with `fade_s` (0..2 s;
  0 = hard cut for that transition; absent/null = follow the global `#shot-fade`
  preference). The override lives in localStorage, serializes into scene
  `shots[]`, travels with saved projects, participates in shot auto-sync, and
  is editable per row.
- Server/schema (`nx_scene`, `nx_commands`) + Studio (`apps/studio/**`) + new
  Rust and real-Chrome tests; existing scenes/shots stay compatible because
  `fade_s` is optional and omitted while unset.

## 1. Result

![镜头列表：每行新增「跨淡」覆盖下拉（覆盖 A 跟随全局 / 覆盖 B 0.2 s / 覆盖 C 硬切 0 s / 覆盖 D 1.2 s）；上方全局仍为 跨淡 0.8s](screenshots/studio-shot-fade-override-ui.png)

![4 镜头序列播放完成（全局 0.8 s + B 0.2 s + C 硬切 + D 跟随全局）：CURRENT = 覆盖 D，场景 shots 一致，行内覆盖仍保留](screenshots/studio-shot-fade-override-done.png)

- Schema (`nx_scene::CameraShot`):
  - new `#[serde(default, skip_serializing_if = "Option::is_none")] pub fade_s:
    Option<f32>`; missing/null → `None` (follow global); `0.0` → hard cut and
    stays explicit; any value must be finite in `0..=2` (`E005`, path
    `shots[<i>].fade_s`, `camera shot fade_s must be in 0..=2`); `duration_s`
    0.2..=20 and `deny_unknown_fields` unchanged.
  - `nx_commands`: shot schema adds `fade_s => Scalar, OptionalScalar`; whole
    `set shots` and child `shots.<i>.fade_s` (number or `null`) work; bad values
    fail with `C_VALIDATION` (HTTP 422), path `shots[<i>].fade_s`, nothing
    committed; undo/redo and `shots_changed` see it.
- Studio:
  - `shotFadeOverride(shot)` normalizes to `null` (follow) or 0..2 rounded to
    2 decimals; `localShotsPayload` includes `fade_s` only when set (0 stays 0);
    `sceneStoredShots` maps it back and omits absent; `shotsMatchScene` /
    `shotDirtyCount` compare it, so auto-sync and dirty notes include overrides.
  - 写入场景 / 从场景载入 / Save As / open project carry `fade_s`; record has no
    override; rename/update-view/duration/move keep it; duplicate clones it;
    delete removes it.
  - Each row gets `跨淡` + `select.shot-fade-override[data-shot-id]`:
    跟随全局 / 硬切 0 s / 0.2 / 0.35 / 0.8 / 1.2 s (+ dynamic option for other
    scene values); disabled while playing; `aria-label="镜头 N 跨淡覆盖"`;
    change saves localStorage, logs (`进入时跨淡：0.20 s…` / `硬切（0 s…）` /
    `跨淡覆盖：跟随全局（当前 0.80 s）`), re-renders and schedules auto-sync.
  - Playback: transition into each shot after the first uses that shot's
    override, else `state.shotCrossfade`; `fadeMs = min(2000, max(0, s) * 1000)`;
    `0` is a hard cut with no overlay. P2-47 overlay/wait/WAAPI/stop behavior is
    unchanged; first shot, jumps/steps and undo never fade.
- New E2E `browser-camera-shot-fade-override-e2e.mjs` (fresh orbit, 4148 / CDP
  9382): **15/15** — row selects `''/0.2/0/''`; options/aria; D→1.2 writes and
  logs, back to 跟随全局 removes; 写入场景 preserves 0.2 / explicit 0 / omits
  absent; 从场景载入 restores local B 0.35→0.2; 4-shot sequence at global 0.8
  inserts the overlay exactly twice — shot B fade span 80–450 ms (0.2 s
  override), shot D span 550–1200 ms (follow global), shots A/C none (C hard
  cut); camera ends on D, revision +4; transcript completes; API `fade_s=2.5`
  → 422 `C_VALIDATION` path `shots[0].fade_s` with no commit; no JS/console
  errors.
- Rust: new `nx_scene/tests/camera_shots.rs` (4 tests) and
  `nx_commands/tests/camera_shots.rs` (3 tests); full suite **580 passed / 0
  failed / 5 ignored** (573 + 7). Server/MCP counts unchanged (147 / 10).
- Regressions: 44 prior Studio E2Es (651 checks) green; total **45 E2Es / 666
  checks**; mock **332/332**.

## 2. Verification

| Check | Result |
|---|---|
| New Rust `camera_shots` tests | 4 (scene) + 3 (commands) |
| Rust 12-package suite | **580 passed / 0 failed / 5 ignored** |
| New real-Chrome fade override E2E | **15/15** |
| Prior 44 Studio E2Es | 651 checks green (unchanged) |
| **45 Studio real-Chrome E2Es total** | **666 checks green** |
| Node mock smoke | 332/332 |
| GitHub Actions `nx-ci` | run `52337368743` (commit `e990352`): **5/5 jobs success** — core Ubuntu + Windows, Bevy integration crates, wasm32 check, Studio mock smoke 332 |

Artifacts: `out/studio/verify/camera-shot-fade-override-e2e/` (result JSON,
`shot-fade-override-ui.png`, `shot-fade-override-done.png`, retained samples).

## 3. Files changed

- `crates/nx_scene/src/lib.rs`: `CameraShot.fade_s` + validation.
- `crates/nx_commands/src/lib.rs`: shot schema `fade_s => Scalar,
  OptionalScalar` + doc comment.
- New tests: `crates/nx_scene/tests/camera_shots.rs`,
  `crates/nx_commands/tests/camera_shots.rs`.
- `apps/studio/app.js`: `shotFadeOverride`; local/scene payload mapping;
  `updateCameraShotFade`; per-row `跨淡` select; playback per-shot fade.
- `apps/studio/style.css`: `.shot-fade-wrap`, `.shot-fade-override`.
- New E2E
  `crates/nx_studio_server/scripts/browser-camera-shot-fade-override-e2e.mjs`.
- Docs/screenshots: RFC 0060, this report, README/USER_GUIDE/plan/demos README,
  P2-47 crossfade report + RFC 0059 follow-up;
  `studio-shot-fade-override-{ui,done}.png`.

## 4. Still NOT implemented (honest)

- Not frame-accurate: still one old-frame PNG snapshot per transition, faded
  after the new `after.png` loads; per-shot override changes only the duration
  — no per-shot easing/curve, transition type (fade/dissolve/wipe), overlap or
  transition keyframes; the first shot, jumps/steps/undo and standalone apply
  never fade; no fade-out of the last shot, no loop/wrap.
- UI presets are 0/0.2/0.35/0.8/1.2 s; other valid values (e.g. 0.5 from a
  hand-edited scene) are preserved/shown via a dynamic option but cannot be
  typed in the row; playback clamps at 2 s; <30 ms is treated as a hard cut.
- Local library and scene `shots` remain two copies: local override edits need
  写入场景 or auto-sync; undoing a scene `shots` apply does not rewrite the
  local library; opening a project in a fresh browser still needs 从场景载入.
- Older binaries reject scenes containing `fade_s` (`deny_unknown_fields`).
- P2-47 limitations remain: viewport pixels only (no gizmos/HUD/runtime
  frames), full-size PNG data URL, WAAPI in Chrome, stop does not cancel the
  in-flight apply, sequence wall-clock grows by swap+fade; per-shot fade is not
  undoable as a local edit (scene steps are).
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
