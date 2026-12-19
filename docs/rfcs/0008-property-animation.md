# RFC-0008: Property animation clips, animators & timeline scrub

- Status: accepted, implemented (P2-2 animation, first increment)
- Date: 2026-12-18
- Relates to: [DESIGN_V4](../design/DESIGN_V4.md) §3.4, [RFC-0006](0006-runtime-preview.md) (baked runtime preview), [RFC-0002](0002-command-transactions.md) (`set`), [RFC-0007](0007-materials-and-primitives.md) (visual schema)
- Implementation / evidence: [P2_2_ANIMATION_REPORT.md](../nx/P2_2_ANIMATION_REPORT.md) (2026-12-19)

## 1. Goal & non-goals

The runtime preview could only play procedural `motion` (spin / orbit). This increment adds
**keyframed transform property clips** — the design's first animation layer — so authors and
LLMs can write JSON keyframes, bind a clip to an entity, and **scrub / play** the result in the
Studio's existing baked-frame runtime preview.

In scope: transform channels (`translation`, `rotation_euler_deg`, `scale`), per-key easing
(`linear`, `step`, `smooth`), clip duration / loop, per-entity playback `speed` / `loop`,
schema validation, `set` editing, runtime preview integration, timeline scrub + animator editor.

Out of scope: skeletal/morph animation, skinning, state machines/blending, IK, retargeting,
Sequencer timelines, curve editor, audio sync, external animation files; runtime interpolation is
baked into preview frames (not a live 60 fps evaluator).

## 2. Scene data (additive, optional)

```json
"runtime": {"fps": 12, "duration_s": 2.0, "loop": true},
"animations": {
  "bounce": {
    "duration_s": 2.0,
    "loop": true,
    "tracks": [
      {
        "target": "hero_cube",
        "property": "transform.translation",
        "keys": [
          {"at": 0.0, "value": [0.0, 0.8, -0.1], "easing": "smooth"},
          {"at": 0.5, "value": [0.0, 1.95, -0.1], "easing": "smooth"},
          {"at": 1.0, "value": [0.0, 0.8, -0.1]}
        ]
      }
    ]
  }
},
"entities": {
  "hero_cube": {"mesh": {"primitive": "cube", "material": "stripes_coral"}, "animator": {"clip": "bounce", "speed": 1.0, "loop": true}}
}
```

- `Scene.animations`: map `clip_id → AnimationClip`, default `{}`, omitted when empty. Clip ids
  follow the same id rule (`[A-Za-z_][A-Za-z0-9_-]{0,63}`).
- `AnimationClip`:
  - `duration_s: f32`, finite, `0.1..=600.0`.
  - `loop: bool` default `true` (clip-level loop preference).
  - `tracks: Vec<AnimationTrack>` default empty.
- `AnimationTrack`: `target` = existing entity id; `property` ∈
  `transform.translation` | `transform.rotation_euler_deg` | `transform.scale`;
  `keys` = non-empty array of `{at, value:[f32;3], easing?}`.
- `AnimKey`: `at` seconds from clip start (default `0.0`), finite, `0..=duration_s`, and keys must
  be **strictly increasing** (ascending); `value` = absolute channel value in `Transform` units;
  `easing` ∈ `linear` (default; omitted when linear) | `step` | `smooth`.
  **Easing belongs to the segment that starts at that key** (irrelevant for the last key):
  `linear` lerp; `step` holds the key's value until the next key; `smooth` = smoothstep
  `3u² − 2u³`.
- `Entity.animator: Option<Animator>`: `{clip: String, speed: f32 default 1.0, loop: bool
  default true}`; `speed` finite `0.01..=20.0`; `clip` must name an existing clip.
  One animator per entity. Tracks are absolute and target-specific (two entities need two tracks).
- `animations_changed` is added to `SceneDiff`; animator changes appear in `changed_entities`.
- Static render and `Scene.transform` are untouched: static renders draw the **authored**
  transforms. Previews evaluate animations (so `frame-000` can differ from static when keys at
  `t=0` differ from authored values — see §4). Old scenes serialize without the new keys.

## 3. Evaluation semantics (`Scene::entity_transform_at`)

Order for each entity at preview time `t`:

1. author `transform`;
2. apply `motion` (spin/orbit) if present (as in RFC-0006);
3. if `animator` is present and the clip exists, replace **only** the channels that have tracks
   with the clip's sampled values; channels without tracks keep the result of steps 1–2.

Clip-local time:

- `local = t * animator.speed`; if `local <= 0` or non-finite → clip start.
- effective looping = `clip.loop && animator.loop`.
- looping: `local.rem_euclid(duration_s)` (exactly `duration_s` wraps to `0`).
- non-looping: `local.min(duration_s)` (holds at the last sample).
- Tracks hold the first value before the first key and the last value after the last key; a
  single-key track is constant.
- Euler rotation is interpolated **component-wise in degrees** (no gimbal-safe slerp); use
  quaternion-correct keys where that matters.

`runtime` (or defaults: 8 fps, 2 s, loop) still defines preview frame times `k / fps` and count
`max(2, ceil(duration_s*fps))`; animation clips are sampled at those global times. Clip
durations can differ from `runtime.duration_s`; looping/clamping follows §3. `supports_runtime_preview`
is now `runtime.is_some() || has_motion() || has_animation()` (an animator alone — even without a
`runtime` block — makes Play/Step available with default settings). The runtime descriptor shape
is unchanged; `available=false` reason text becomes `"scene has no runtime, motion or animation"`.

## 4. Validation (`E012`, `error_code::ANIMATION`)

Exact paths, with normal rollback/attribution:

- `animations.<id>.duration_s` — finite and 0.1..=600; invalid clip id at `animations.<id>`.
- `animations.<clip>.tracks[i].target` — unknown entity.
- `animations.<clip>.tracks[i].keys` — empty.
- `animations.<clip>.tracks[i].keys[j].at` — non-finite, `< 0`, `> duration_s`, or not strictly
  increasing (reported on the offending key).
- `animations.<clip>.tracks[i].keys[j].value[k]` — non-finite.
- `animations.<clip>.tracks[i]` — duplicate `(target, property)` track in one clip.
- `entities.<id>.animator.clip` — unknown clip; `entities.<id>.animator.speed` — out of
  `0.01..=20` or non-finite.

Strict JSON: `animations`/clip/track/key/animator positions reject arrays (including elements
inside `tracks`/`keys`), duplicate object keys are rejected; unknown property/easing strings and
unknown fields are parse errors (`E000` / `C_DESERIALIZE` for `set` values).

## 5. Commands

- `set animations = { ... }`: replaces the whole clip map (works when the scene had no animations
  yet); `{}` clears it. This is the way to add new clips.
- `set animations.<existing_clip> = { ... }` and sub-paths: `duration_s`, `loop`, `tracks`
  (whole array), `tracks.N` (object), `tracks.N.target`, `tracks.N.property`,
  `tracks.N.keys` (whole array), `tracks.N.keys.M` (object), `keys.M.at`, `keys.M.value`,
  `keys.M.value.K`, `keys.M.easing`. `animations.<new_clip>` still fails with
  `C_PATH_NOT_FOUND` (use whole `animations`; `set` never creates map entries).
- `set entities.<id>.animator = {...}` / `null`; sub-paths `clip`, `speed`, `loop` materialise a
  default animator (`clip: ""` — final validation reports E012 until a valid clip is set).
  `animator = []` is `C_DESERIALIZE`.
- No new typed op this increment (`set_animator` is a possible future convenience); invalid
  animation states are rolled back atomically and attributed like other validation failures.
- LLM prompt documents `animations` / `animator` and the `set` usage; the Studio animator editor
  sends `set entities.<id>.animator` (object / null). Keyframes themselves are edited in JSON (or
  by an LLM via `set animations`), per design there is no curve editor.

## 6. Renderer, Studio & demo

- `nx_bevy_render` needs no new path: `render_scene_sequence` already sets each frame from
  `entity_transform_at`; animation is picked up automatically and remains deterministic. Static
  renders remain authored. Runtime preview (`/api/runtime`, `/api/runtime/preview`, frame files)
  works unchanged; any animator makes `available=true`; frames are invalidated on animator/clip
  changes like any other scene change.
- Studio runtime bar adds a **scrub slider** (frame 0..N-1 with frame/time label): scrubbing pauses
  playback and shows the chosen baked frame; if preview is dirty it bakes once on commit then
  shows that frame. Play/Pause/Step/Reset stay. Entity inspector adds **ANIMATION**: clip select
  (`None` or clip ids with duration/track count), `speed`, `loop`, apply/remove; E012 errors show
  and roll back. A read-only clip list may be shown in Settings. Mock server supports
  `set animations` / `set entities.<id>.animator` for offline tests (still no rendering).
- Demo: `demos/scenes/animation-showcase.json` (640×360, fps 12, 2 s → **24 frames**, 5 clips /
  5 animated entities: bouncing+spinning cube, elliptical chrome orb, pulsing capsule, wobbling
  torus, floating neon sign; static cone; pattern materials). `nx_render_sequence` bakes the
  frames; docs screenshots / contact sheet in `docs/nx/screenshots/`.

## 7. Limits / next

- Transform channels only (no material/light/camera tracks yet), absolute values only (no
  relative/additive tracks), component-wise Euler interpolation, one clip per entity, no
  crossfade/blending/state machine/skeletal/IK/asset animation files, no curve editor.
- Frames are baked (same 4–6 s class cost as RFC-0006 for 24 frames, state lock held); scrub
  moves over baked frames. Preview length comes from `runtime`; clips longer than the preview are
  only partially seen unless `runtime.duration_s` is raised (max 4 s, max 48 frames), or looped.
- The animation is not a live simulation; Play/Pause/Step/scrub are deterministic samples.
- Future: `set_animator` typed op, material/light tracks, state machine + blending, skeletal
  animation, Sequencer events, live runtime loop, asset (glTF) animation import.
