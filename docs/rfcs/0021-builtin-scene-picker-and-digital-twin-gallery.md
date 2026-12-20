# RFC 0021 — Built-in scene picker (`/api/scenes`, `/api/open-scene`) + Digital Twin gallery visibility

- Status: implemented (P2-9, Studio scene switcher + public gallery refresh)
- Date: 2026-12-20
- Related: P2-3 pump hall, P2-5 runtime clock, P2-6 picking, P2-7 Talos shell,
  P2-8 transform tools, P2_9 report

## 1. Problem

The digital twin pump hall was implemented and could be opened with
`start-studio.ps1 -Scene demos\scenes\digital-twin-pump-hall.json`, but:

1. The **public demo gallery** (`demos/index.html`) predated P2-2..P2-8: it had
   no digital twin section, its hero showed only the early minimal scenes, and
   its “limitations” note still claimed “no textures / IBL / post-processing /
   glTF / animation”.
2. Studio could only load the scene passed to `--scene` at server start; there
   was no in-app way to switch to the pump hall / old digital-twin showcase.
3. Default selection chose the alphabetically first entity — on the pump hall
   that was the **camera**, so the gizmo sat off the model and the inspector
   showed camera controls instead of the pump hall.
4. The Getting-started card covered the Digital Twin Station HUD card on dense
   flagship scenes.

## 2. Server: built-in scene endpoints

### `GET /api/scenes` (read-only)

Scans `demos/scenes/*.json` under the engine root, parses each with
`nx_scene::Scene::from_json_str` to get entity/material counts and returns:

```json
{
  "directory": "demos/scenes",
  "scenes": [
    {"path":"demos/scenes/digital-twin-pump-hall.json","file":"digital-twin-pump-hall.json",
     "title":"Digital Twin Pump Hall","entities":25,"materials":13,"bytes":12345},
    ...
  ]
}
```

Featured order: pump hall → digital twin showcase → orbit → animation →
daylight → neon → amber → pattern; unknown files sort last. 8 scenes currently.

### `POST /api/open-scene` — `{"path":"demos/scenes/<name>.json"}`

Strict parser (`body.rs::parse_open_scene_body`): only a single JSON object with
`path`; must be `demos/scenes/<stem>.json`; stem only `[A-Za-z0-9_-]`, not
starting with `.`; length ≤240. Rejects traversal (`../`), subdirectories,
backslashes, absolute paths, other dirs, non-json, extra fields.

`StudioState::open_scene_file` (`state.rs`):

1. Canonicalizes `demos/scenes` and the requested file; requires the file's
   parent to equal that canonical directory. Missing/unsafe → 400 with hint.
2. Reads/parses/validates the scene with `Scene::from_json_str`; invalid → 400.
3. Clones `Config` with `scene_label = path`; constructs a fresh
   `StudioState::new(..., SceneStore::new(scene))` (revision 0, empty
   undo/redo/checkpoints, reset counters) and calls `bootstrap()` — renders the
   initial `before.png`/`after.png`/`diff.png` through the normal
   `nx_bevy_render` subprocess and clears old preview frames.
4. If validation or the initial render fails, the **old state is untouched**
   (new state is built locally).
5. On success logs `scene.open`, writes persistence (`persist_now`), replaces
   `*self`, and returns `{ok, path, title, entities, materials}`.

Opening is deliberately a **new session** (history/checkpoints/usage reset,
`scene_label` changes) and may take ~11 s for the 1440×810 cinematic pump hall.
The browser reloads after success to reset all client state.

Unit tests: parser matrix (14 invalid inputs), and
`open_scene_rejects_bad_paths_without_mutating_state` (missing/traversal/non-json
paths leave revision/title unchanged). Server tests 140 → **142**.

## 3. Studio

- Toolbar right **`场景…`** button, File menu **打开场景…** and **Ctrl+O** open a
  modal (`#scene-modal`) listing GET `/api/scenes` as cards: badge (FLAGSHIP /
  DIGITAL TWIN / EDITOR / ANIMATION / SCENE / PATTERN), title, description,
  entity/material counts, file size, current marker. Cards disable while opening
  and show “正在打开并渲染初始 before/after…（数秒）”. Errors show inline; success
  reloads. Esc / backdrop / × close.
- **Default selection** (`ensureSceneSelection`): prefer `hero_cube`, then
  `pump_hall`, then `pump_station`; otherwise the first `mesh`/`model` entity
  that is not a camera; only then fall back to the first id. Pump hall now opens
  with `pump_hall` selected + gizmo on the model; old digital twin with
  `pump_station`.
- **Getting-started card density rule**: hidden by default when the scene has
  ≥20 entities and not forced, so the flagship HUD is unobstructed; the Window
  menu’s 快速上手 still reopens it. Dismiss sets dismissed + clears forced.
- Instance meta now describes the old showcase as 960×540 (was 640×360).

## 4. Public gallery (`demos/index.html`)

- Hero main image is now the **Digital Twin Pump Hall**; new primary CTA
  `走进数字孪生泵房` anchors `#digital-twin`; nav gains **Digital Twin**.
  Ledger shows digital twin (08 / 591-node GLB / 20 frames).
- New top section `#digital-twin`:
  - 2-second 1280×720 **mp4** generated with ffmpeg from the 20 baked
    1440×810 frames @10 fps (218 KB; muted loop; `preload=none`; poster = peak).
    Clearly labelled “不是实时渲染”.
  - stats grid (25 entities / 13 materials / 592-node GLB / 22 PNG / 20 frames /
    60 Hz clock / 2 channels + 3 bindings / cinematic SSR·SSAO·IBL·fog)
  - launch command + Studio `场景…` one-click instructions
  - four lightbox plates: pump hall static, telemetry peak (frame 10, 40→94 °C
    red), old Digital Twin Showcase (960×540), real Studio screenshot with
    pump_hall selected
  - Studio/editor copy with honest PNG-viewport boundary and report links
  - scene picker screenshot (8 built-in scenes)
- Assets copied under `demos/digital-twin/` (hero/peak/contact-sheet-links,
  showcase, studio screenshots, modal screenshot, preview mp4). No external
  scripts/fonts/CDN; links to GitHub reports are anchors only.
- “Data & honesty” notes updated: old claim “no textures/IBL/post/glTF/animation”
  replaced by the current capability + limits text; added digital twin note and
  archive links (mp4/png/Studio screenshot).
- `demos/verify/check.mjs`: `.mp4` MIME added; lightbox checks anchored to the
  Amber Atelier trigger (twin section adds earlier `[data-lightbox]` triggers);
  full-page evidence capture at 0.75× because the 1440×10903 page exceeds the
  headless compositor budget at 1:1; chapter screenshots now include
  `digital-twin`. Gallery acceptance remains **42/42**, 0 console/network
  problems; updated `demos/verify/*` screenshots/report/desktop-full.png.

## 5. Verification

| Check | Result |
|---|---|
| Rust 12-package suite | **568 passed / 0 failed / 5 ignored** (566 + 2 new server tests) |
| `nx_studio_server --lib` | **142/142** |
| `nx_mcp` | 10/10 (unchanged) |
| New real-Chrome scene picker E2E (`browser-scene-picker-e2e.mjs`) | **11/11** |
| Live open check | fresh minimal → `POST /api/open-scene` pump hall: 25 entities, title Digital Twin Pump Hall, rev 0/gen 0, before.png 1,743,611 B, **10.95 s**; old showcase → 14 entities, 960×540, pump_station |
| Gallery acceptance (`node demos/verify/check.mjs`) | **42/42**, 0 console/network problems (desktop 1440 + mobile 390 + `file://`) |
| Studio regressions | shell **25/25**, editor **13/13**, transforms **15/15**, assets+SIM **18/18**, legacy **58/58**, mock **332/332** |

Scene-picker E2E: modal 8 cards, pump hall first + FLAGSHIP, Escape closes;
opening pump hall after ~11 s shows 25 entities / rev0 / 1440×810 before.png,
default selection pump_hall, overlay `selected · pump_hall`, Getting-started
hidden on dense scene (Window menu reopens), then switching to Digital Twin
Showcase gives 14 entities / 960×540 / pump_station; no JS/console errors.

Screenshots: `docs/nx/screenshots/gallery-digital-twin-section.png`,
`gallery-digital-twin-mobile.png`, `studio-digital-twin-pump-hall.png`,
`studio-scene-picker-modal.png`; gallery evidence in `demos/verify/`.

## 6. Honest gaps / not “all implemented”

- This does **not** implement all remaining Talos-parity gaps: multi-select /
  group transforms / pivot / Move plane & screen handles / uniform Scale /
  surface & vertex snapping / Alt-drag duplicate / locks / hover & ring
  occlusion / per-type snap menus, viewport camera navigation, Sequencer,
  Workspace/projects/prefabs, live frame streaming / WebGL viewport, full
  preferences/keymap/log.
- Digital twin video is **20 baked frames @10 fps**, not real-time rendering.
- Opening a scene is a blocking render + full browser reload; it resets
  history/usage (new session) and takes ~11 s for the pump hall; there is no
  unsaved-work guard (deliberately fresh session) or per-scene thumbnails.
- Scene list is a curated demo directory, not a project browser; only
  `demos/scenes/*.json`; no save-as / open-by-path / external project files.
- Default selection is id-preference based, not saved per scene; quick-switch
  discards old session history (persisted state is overwritten with new scene).
- Getting-started density threshold is a simple `>=20 entities` heuristic.
