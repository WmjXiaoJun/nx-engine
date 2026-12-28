# RFC 0060 — Per-shot crossfade override: optional `shots[].fade_s` (scene + Studio)

- Status: implemented (P2-48; `nx_scene` + `nx_commands` + Studio)
- Date: 2026-12-29
- Related: P2-28 camera shots in the scene schema (RFC 0040), P2-33 shot
  auto-sync (RFC 0045), P2-47 camera shot sequence crossfade (RFC 0059); P2-48
  report.
- Changes: `nx_scene::CameraShot`, `nx_commands` schema, `apps/studio/**`, new
  Rust + real-Chrome tests. The existing `shots` list and project files stay
  compatible: `fade_s` is optional and omitted from JSON when unset.

## 1. Why

P2-47 added one global crossfade duration (`#shot-fade`, localStorage) for
camera-shot sequence playback. Real shot lists want per-transition control: a
quick 0.2 s blend into a close-up, a hard cut into a title shot, and the
global default everywhere else. P2-48 adds an optional per-shot override that
travels with the shot library (localStorage) and with the scene/project
(`shots[].fade_s`).

## 2. Scene schema and commands

- `CameraShot` gains
  `#[serde(default, skip_serializing_if = "Option::is_none")] pub fade_s: Option<f32>`.
  - missing / `null` → `None` = follow the Studio global crossfade preference;
  - `0.0` → hard cut for the transition into this shot (explicit zero is
    preserved in JSON and is **not** the same as absent);
  - `0.2` etc. → override in seconds;
  - validated as finite within `0..=2` in `Scene::validate`:
    `E005`, path `shots[<i>].fade_s`, message
    `camera shot fade_s must be in 0..=2`. `duration_s` (0.2..=20) and the
    other shot rules are unchanged. Unknown shot fields are still rejected by
    `deny_unknown_fields`.
- `nx_commands` schema: `fade_s` is a `Scalar` with `OptionalScalar`; whole-list
  `set shots = [...]` includes it, the child path `shots.<i>.fade_s` sets a
  number (0..2) or `null` to clear the override. Out-of-range values fail the
  apply with `C_VALIDATION` (HTTP 422 in Studio), path `shots[<i>].fade_s`,
  and nothing is committed. Undo/redo restore the field like any other shot
  data; `diff().shots_changed` sees it.
- `shots` remains omitted while empty; `fade_s` is omitted while `None`. Scenes
  without `fade_s` serialize exactly as before.
- Compatibility caveat: `CameraShot` uses `deny_unknown_fields`, so older
  binaries that predate this field reject scenes containing `fade_s`; the
  current repo version and Studio read it.

## 3. Studio data flow

- Local shot objects may carry `fade_s` (number 0..2). `shotFadeOverride(shot)`
  normalizes: absent/null/blank/non-finite/out-of-range → `null` (follow
  global); otherwise `round(value * 100) / 100`.
- `localShotsPayload` adds `fade_s` only when the override is non-null (absent
  stays absent; 0 stays 0); `sceneStoredShots` maps `fade_s` back and omits it
  when the scene has none (explicit 0 is preserved).
- `shotsMatchScene` / `shotDirtyCount` compare the payloads, so per-shot fade
  changes count as scene differences and are pushed by the existing optional
  auto-sync; manual 「写入场景」 sends the complete list including `fade_s`;
  「从场景载入」 restores overrides from `scene.shots`; Save As / Ctrl+S / open
  project carry them inside `shots`.
- Existing shot operations keep `fade_s`: record creates no override; rename /
  update view / duration / move mutate the object (override kept); duplicate
  deep-clones it; delete removes it with the shot. `createdAt` stays local-only
  and is not sent to the scene.

## 4. UI and playback

- Each `.shot-item` row gets a `跨淡` label and
  `select.shot-fade-override[data-shot-id]`:
  `跟随全局` (`''`), `硬切 0 s`, `0.2 s`, `0.35 s`, `0.8 s`, `1.2 s`; a scene
  value outside the presets (e.g. 0.5) adds a dynamic `<value> s` option so it
  round-trips. `aria-label="镜头 N 跨淡覆盖"`; disabled while the sequence
  plays. Changing it saves localStorage, appends
  `镜头「X」进入时跨淡：0.20 s（覆盖全局 0.80 s；仅序列播放入场）` /
  `硬切（0 s…）` / `跟随全局（当前 0.80 s）`, re-renders and schedules
  auto-sync.
- Playback: for each shot after the first, the transition into it uses
  `shotFadeOverride(shot)`; `null` falls back to the global `state.shotCrossfade`
  (`#shot-fade`). `fadeMs = min(2000, max(0, seconds) * 1000)`; `< 30 ms`
  (including 0) is a hard cut with no snapshot overlay. Everything else from
  P2-47 is unchanged (viewport snapshot overlay, wait for the new `after.png`,
  WAAPI 1→0 fade, stop clears the overlay, first shot never fades, single
  jumps/steps/undo never fade).
- CSS: `.shot-fade-wrap` (flex label, mirrors `.shot-duration-wrap`) and
  `.shot-fade-override` (24 px tall, min-width 78 px, dark theme input).

## 5. Verification

- Rust: new `nx_scene/tests/camera_shots.rs` **4 tests** (parse/round-trip,
  None omitted, explicit 0 kept, 0/2 boundaries, out-of-range paths, duration
  and unknown-field rules unchanged) and `nx_commands/tests/camera_shots.rs`
  **3 tests** (`set shots` with `fade_s`, child-path 0/null, undo/redo,
  out-of-range 422-style `C_VALIDATION`, bad scalar type). Full 12-package
  suite: **580 passed / 0 failed / 5 ignored** (P2-47: 573; +7).
- New real-Chrome `browser-camera-shot-fade-override-e2e.mjs` (fresh orbit,
  **4148 / CDP 9382**): **15/15**:
  - 4 seeded rows → selects `''`, `0.2`, `0`, `''`; options
    `'',0,0.2,0.35,0.8,1.2`; labels/aria; global `#shot-fade` 0.8;
  - D → 1.2 saves `fade_s=1.2` + transcript; back to 跟随全局 removes the key;
  - 写入场景: one apply, rev +1; `shots[1].fade_s=0.2`, `shots[2].fade_s=0`
    explicit, shots 0/3 omit it;
  - local B 0.35 → 从场景载入 restores B 0.2, C 0, A/D follow;
  - 4-shot sequence at global 0.8: overlay inserted exactly twice (observer=2)
    — into shot B with a fade span 80–450 ms (0.2 s override) and into shot D
    with a span 550–1200 ms (follow global); shots A and C create no overlay
    (C's `fade_s: 0` hard cut); camera ends on shot D, revision +4, transcript
    completes, selects survive re-render;
  - hand-crafted API apply with `fade_s=2.5` → HTTP 422, `C_VALIDATION`, path
    `shots[0].fade_s`, message `fade_s must be in 0..=2`, revision/shots
    unchanged;
  - no uncaught JS exceptions / console errors.
- Regressions: all 44 prior Studio real-Chrome E2Es (651 checks) green; total
  **45 E2Es / 666 checks**. Node mock **332/332**.
- Screenshots: `docs/nx/screenshots/studio-shot-fade-override-ui.png` (rows with
  跟随全局 / 0.2 s / 硬切 0 s / 1.2 s) and
  `studio-shot-fade-override-done.png` (after the 4-shot sequence: CURRENT =
  覆盖 D, scene shots 一致).

## 6. Limits / not implemented

- Still **not frame-accurate**: the overlay is one old-frame snapshot taken
  before the apply; the fade starts after the new `after.png` loads. Per-shot
  override controls the duration only — no per-shot easing curve, transition
  type (fade/dissolve/wipe), overlap, or per-shot keyframes.
- The override applies only to the transition into that shot during sequence
  playback; the first shot, single jumps/steps, undo/redo and standalone apply
  never fade; shots' `fade_s` does not affect non-sequence camera moves.
- UI presets are 0/0.2/0.35/0.8/1.2 s; other valid values (e.g. 0.5 from a
  hand-edited scene) are shown and preserved via a dynamic option but cannot be
  typed in the row; storage accepts 0–2 s only (2 s clamp in playback).
- `fade_s` is per shot, not per transition pair; it does not apply to a fade
  out of the last shot, loop wrap (there is no loop), or a future clip timeline.
- Local library and scene `shots` remain two copies: changing the override
  locally does not touch the scene until 写入场景 / auto-sync; undo of a scene
  shots apply does not rewrite the local library (existing P2-28/33 behavior).
- Older binaries reject scenes containing `fade_s` (`deny_unknown_fields`);
  projects saved with overrides need this version to open.
- Snapshot/fade limitations from P2-47 still apply: viewport pixels only (no
  gizmos/HUD/runtime frames), full-size PNG data URL, WAAPI in Chrome, stop
  does not cancel the in-flight apply, sequence wall-clock grows by swap+fade.
- Still missing vs full Talos parity: hierarchy/parent-child, vertex/edge mesh
  snapping, true ring occlusion, frame-accurate crossfade/clip editing, Bezier
  F-curve editing/autokey/onion/clip blending, live animation evaluation, live
  60 fps viewport/frame streaming; Profiler is client `api()` timings only; Jobs
  is a client localStorage journal; no per-step undo labels/jump/Diff;
  checkpoints session-scoped; Activity in-memory/client-derived; P2-2 legacy
  browser E2Es not re-run.
