# NX facility texture pack — North Booster Pump Hall

Original, procedural PNGs for the indoor pump-hall digital twin
(`demos/scenes/digital-twin-pump-hall.json` and its GLB model). Generated
deterministically with zero npm dependencies by
[`tools/generate-facility-textures.mjs`](../../../../tools/generate-facility-textures.mjs)
(uses [`tools/raster-lib.mjs`](../../../../tools/raster-lib.mjs) for the tiny
canvas, built-in 5x7 font, noise and PNG encoder).

```powershell
# from engine/
node tools/generate-facility-textures.mjs            # rebuild all 22 PNGs
node tools/generate-facility-textures.mjs floor hud  # rebuild matching names only
```

Same script version → byte-identical PNGs (verified two full runs). No external
images, fonts or downloads; all imagery is math, the built-in bitmap font and
hand-placed vector/procedural details. Same MIT OR Apache-2.0 license as NX.
Do not hand-edit; edit the generator and re-run it.

## Files

| file(s) | size | use |
|---|---|---|
| `hall_floor_albedo.png` | 1024×768 | wet polished concrete: slab joints, puddles, oil, scuffs, baked cyan/warm reflections, yellow lane + bay paint, A1–A3 stencils |
| `hall_floor_normal.png` | 1024×768 | tangent-space normal derived from the height field (joints, puddles, pads, bolts) |
| `hall_floor_mr.png` | 1024×768 | R=255, G=roughness (wet puddles ≈0.19–0.35, dry concrete ≈0.65–0.90), B=metallic 0 |
| `hall_floor_ao.png` | 1024×768 | grayscale occlusion (joints, plinth pads, wall contact, edge falloff) |
| `hall_backwall.png` | 1280×640 | back wall: 5-bay tall daylight windows, corrugated steel, fascia sign “NORTH BOOSTER PUMP HALL” + “NX WATER / PUMP HALL 01”, pipes/valve/vent/cable tray, warm lamps, hazard plinth, dark floor junction |
| `hall_leftwall.png` | 1024×512 | side wall: 7 window bays receding in perspective, I-beam columns, mezzanine railing hint, sloped pipe + valve, lamps, hazard strip. Text-free so it can be reused mirrored as the right wall |
| `hud_station.png` | 640×900 | “DIGITAL TWIN STATION” hologram: isometric wireframe hall with pump circles A1–A3, EFF 92 % ring, 24 h energy bars, OK/ON/ALM chips, telemetry KPIs + unit table |
| `hud_unit_a.png` / `_b.png` / `_c.png` | 512×288 | floating unit cards “PUMP UNIT A1/A2/A3”: flow/head/press/temp/vib/energy rows, status chips (RUNNING+NORMAL / NORMAL / WATCH), flow-trend waveform, load meter |
| `gauge_dial.png` | 192×192 | pressure gauge face: metallic bezel, 0–10 BAR ticks + numerals, red 8–10 zone, orange needle at ≈6.8 BAR |
| `label_a1.png` / `label_a2.png` / `label_a3.png` | 256×80 | “PUMP A1/A2/A3” + “CENTRIFUGAL PUMP” nameplates |
| `label_f201.png` / `label_f202.png` | 256×80 | “F-201/F-202” + “FILTER VESSEL” nameplates |
| `label_control.png` | 384×80 | “CONTROL ROOM” sign |
| `label_hv.png` | 256×128 | red/white “DANGER” + “HIGH VOLTAGE” warning sign with hazard border |
| `paint_detail.png` | 256×256 | tileable paint detail (drips, scuffs, scratches; mean ≈0.85) multiplied by paint base colours |
| `steel_detail.png` | 256×256 | tileable horizontal brushed steel + grime (mean ≈0.80) |
| `roof_detail.png` | 256×256 | tileable vertical corrugation ribs + grime (mean ≈0.85) |
| `hazard_stripe.png` | 256×64 | repeating yellow/black diagonal hazard band (tiles horizontally) |

## Mapping / channel notes

- **Floor UV:** world `x[-15,15] → u`, world `z[-11,11] → v`; image top row is
  the far/back wall (`z = -11`), bottom row the near/front (`z = +11`). The
  yellow bay brackets/stencils are centred on the real pump positions
  (`x = -5.25, 0, 5.25`) so they frame the runtime floor rings; the floor
  around the centre bay is kept deliberately dark for the holographic rings.
- **Walls:** image top = up, `u = world x`. Solid unlit/emissive backdrop, so the
  windows are authored near-white/cool blue for runtime bloom and the lower
  ~15–20 % is a dark plinth/floor junction. The left wall is mirrored on the
  right wall, hence no lettering.
- **HUD cards / station:** opaque dark-navy holograms (base ≈ `#061722`) with
  cyan borders, corner brackets, scanlines and soft glows. Text is rendered
  from the built-in 5x7 font at 2–5× supersampling for clean anti-aliased edges.
  Card/stage material multiplies the whole texture, so keeping the artwork cyan
  + white lets the runtime alert tint (`material.emissive`) recolour it cleanly;
  amber is reserved for WATCH / alarm accents.
- **Detail maps:** grayscale-ish RGB to multiply material factors; all tile in
  both axes (torus noise) and stay subtle. `paint_detail` 0.847,
  `steel_detail` 0.797, `roof_detail` 0.849 mean luminance.
