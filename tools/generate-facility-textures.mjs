#!/usr/bin/env node
/**
 * Original procedural texture pack for the indoor "North Booster Pump Hall"
 * digital-twin showcase (demos/scenes/digital-twin-pump-hall.json).
 *
 * Everything here is generated from math + the tiny built-in 5x7 raster font in
 * tools/raster-lib.mjs: zero npm dependencies, deterministic bytes, no external
 * images. Output goes to assets/textures/nx/facility/.
 *
 *   node tools/generate-facility-textures.mjs            # build all
 *   node tools/generate-facility-textures.mjs floor hud  # build matching names
 *
 * Asset list:
 *   hall_floor_{albedo,normal,mr,ao}.png   1024x768  wet polished concrete hall floor
 *   hall_backwall.png                      1280x640  back wall (windows + signage)
 *   hall_leftwall.png                      1024x512  side wall (receding windows)
 *   hud_station.png                        640x900   digital twin station hologram
 *   hud_unit_{a,b,c}.png                   512x288   floating unit telemetry cards
 *   gauge_dial.png                         192x192   pressure gauge dial
 *   label_a{1,2,3}.png / label_f20{1,2}.png 256x80   equipment nameplates
 *   label_control.png                      384x80    control room sign
 *   label_hv.png                           256x128   DANGER high voltage sign
 *   paint_detail.png / steel_detail.png / roof_detail.png  256x256 GLB detail maps
 *   hazard_stripe.png                      256x64    yellow/black diagonal hazard band
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  Canvas, clampByte, hash2, smoothNoise, fbm, normalFromHeight, drawText, textWidth,
} from './raster-lib.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUT_DIR = path.join(ROOT, 'assets', 'textures', 'nx', 'facility');

// ---------------------------------------------------------------------------
// Math / colour helpers
// ---------------------------------------------------------------------------
const TAU = Math.PI * 2;
const DEG = Math.PI / 180;
const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
const lerp = (a, b, t) => a + (b - a) * t;
/** Hermite step; works for a > b too (used to fade toward an earlier value). */
const smooth = (a, b, x) => {
  const t = clamp((x - a) / (b - a));
  return t * t * (3 - 2 * t);
};
const mix3 = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
const mul3 = (a, k) => [a[0] * k, a[1] * k, a[2] * k];
const hex = (h) => [(h >> 16) & 255, (h >> 8) & 255, h & 255];

const C = {
  bgDeep: [2, 8, 13],
  navy: [6, 23, 34], // #061722, station panel base
  navy2: [4, 16, 25],
  navy3: [9, 32, 46],
  cyan: [58, 232, 255],
  cyanHot: [164, 250, 255],
  cyanSoft: [112, 226, 244],
  cyanMid: [36, 172, 202],
  cyanDim: [24, 96, 120],
  cyanDeep: [12, 54, 70],
  teal: [48, 222, 196],
  green: [72, 255, 198],
  amber: [255, 180, 52],
  amberHot: [255, 218, 132],
  amberDim: [150, 94, 28],
  red: [255, 86, 64],
  white: [236, 252, 255],
  text: [200, 236, 246],
  muted: [112, 158, 176],
  steelBlue: [64, 96, 122],
  steelHi: [160, 196, 216],
  steelDark: [20, 34, 46],
  yellow: [226, 186, 58],
};

// ---------------------------------------------------------------------------
// Pixel / SDF drawing primitives (all anti-aliased via analytic coverage)
// ---------------------------------------------------------------------------
function addPx(c, x, y, col, a = 1) {
  if (x < 0 || y < 0 || x >= c.width || y >= c.height || a <= 0) return;
  const i = (y * c.width + x) * 3;
  c.data[i] = clampByte(c.data[i] + col[0] * a);
  c.data[i + 1] = clampByte(c.data[i + 1] + col[1] * a);
  c.data[i + 2] = clampByte(c.data[i + 2] + col[2] * a);
}

function scalePx(c, x, y, k) {
  if (x < 0 || y < 0 || x >= c.width || y >= c.height) return;
  const i = (y * c.width + x) * 3;
  c.data[i] = clampByte(c.data[i] * k);
  c.data[i + 1] = clampByte(c.data[i + 1] * k);
  c.data[i + 2] = clampByte(c.data[i + 2] * k);
}

function fillRect(c, x0, y0, x1, y1, col, alpha = 1, additive = false) {
  const xa = Math.max(0, Math.round(x0));
  const xb = Math.min(c.width, Math.round(x1));
  const ya = Math.max(0, Math.round(y0));
  const yb = Math.min(c.height, Math.round(y1));
  for (let y = ya; y < yb; y += 1) {
    for (let x = xa; x < xb; x += 1) {
      if (additive) addPx(c, x, y, col, alpha);
      else c.blend(x, y, col, alpha);
    }
  }
}

/** Rounded-rectangle signed distance (negative inside). */
function rrSDF(px, py, x0, y0, x1, y1, r) {
  const hw = (x1 - x0) / 2 - r;
  const hh = (y1 - y0) / 2 - r;
  const dx = Math.abs(px - (x0 + x1) / 2) - hw;
  const dy = Math.abs(py - (y0 + y1) / 2) - hh;
  return Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - r;
}

function fillRR(c, x0, y0, x1, y1, r, col, alpha = 1, additive = false) {
  const xa = Math.max(0, Math.floor(x0 - 1));
  const xb = Math.min(c.width - 1, Math.ceil(x1 + 1));
  const ya = Math.max(0, Math.floor(y0 - 1));
  const yb = Math.min(c.height - 1, Math.ceil(y1 + 1));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const cov = clamp(0.5 - rrSDF(x + 0.5, y + 0.5, x0, y0, x1, y1, r)) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

/** Filled rounded rect with a vertical gradient. */
function fillGradRR(c, x0, y0, x1, y1, r, colTop, colBot, alpha = 1) {
  const xa = Math.max(0, Math.floor(x0 - 1));
  const xb = Math.min(c.width - 1, Math.ceil(x1 + 1));
  const ya = Math.max(0, Math.floor(y0 - 1));
  const yb = Math.min(c.height - 1, Math.ceil(y1 + 1));
  for (let y = ya; y <= yb; y += 1) {
    const t = clamp((y - y0) / (y1 - y0));
    const col = mix3(colTop, colBot, t);
    for (let x = xa; x <= xb; x += 1) {
      const cov = clamp(0.5 - rrSDF(x + 0.5, y + 0.5, x0, y0, x1, y1, r)) * alpha;
      if (cov > 0) c.blend(x, y, col, cov);
    }
  }
}

/** Rounded-rect outline with the band lying inside the rectangle. */
function strokeRR(c, x0, y0, x1, y1, r, t, col, alpha = 1, additive = false) {
  const xa = Math.max(0, Math.floor(x0 - 2));
  const xb = Math.min(c.width - 1, Math.ceil(x1 + 2));
  const ya = Math.max(0, Math.floor(y0 - 2));
  const yb = Math.min(c.height - 1, Math.ceil(y1 + 2));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const d = rrSDF(x + 0.5, y + 0.5, x0, y0, x1, y1, r);
      const band = Math.abs(d + t / 2) - t / 2;
      const cov = clamp(0.5 - band) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

/** Soft additive halo hugging a rounded rectangle. */
function glowRR(c, x0, y0, x1, y1, r, col, radius, strength) {
  const pad = radius * 2.6 + 2;
  const xa = Math.max(0, Math.floor(x0 - pad));
  const xb = Math.min(c.width - 1, Math.ceil(x1 + pad));
  const ya = Math.max(0, Math.floor(y0 - pad));
  const yb = Math.min(c.height - 1, Math.ceil(y1 + pad));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const d = rrSDF(x + 0.5, y + 0.5, x0, y0, x1, y1, r);
      const fall = d <= 0 ? 1 : Math.exp(-d / radius);
      addPx(c, x, y, col, strength * fall);
    }
  }
}

/** Additive round glow blob (centre-weighted Gaussian). */
function addGlow(c, cx, cy, radius, col, strength) {
  const R = radius * 2.8;
  const xa = Math.max(0, Math.floor(cx - R));
  const xb = Math.min(c.width - 1, Math.ceil(cx + R));
  const ya = Math.max(0, Math.floor(cy - R));
  const yb = Math.min(c.height - 1, Math.ceil(cy + R));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const d = Math.hypot(x + 0.5 - cx, y + 0.5 - cy) / radius;
      if (d > 2.8) continue;
      addPx(c, x, y, col, strength * Math.exp(-d * d));
    }
  }
}

function segDist(px, py, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const l2 = dx * dx + dy * dy;
  const t = l2 > 0 ? clamp(((px - ax) * dx + (py - ay) * dy) / l2) : 0;
  return Math.hypot(px - (ax + dx * t), py - (ay + dy * t));
}

/** Anti-aliased line segment with optional glow. */
function line(c, x0, y0, x1, y1, w, col, opts = {}) {
  const { alpha = 1, additive = false, glow = 0, glowCol = null } = opts;
  const pad = w / 2 + 1 + (glow ? glow * 2.6 : 0);
  const xa = Math.max(0, Math.floor(Math.min(x0, x1) - pad));
  const xb = Math.min(c.width - 1, Math.ceil(Math.max(x0, x1) + pad));
  const ya = Math.max(0, Math.floor(Math.min(y0, y1) - pad));
  const yb = Math.min(c.height - 1, Math.ceil(Math.max(y0, y1) + pad));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const d = segDist(x + 0.5, y + 0.5, x0, y0, x1, y1) - w / 2;
      if (glow && d > 0) addPx(c, x, y, glowCol ?? col, Math.exp(-d / glow) * glow * 0.5 * alpha);
      const cov = clamp(0.5 - d) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

/** Dashed straight line, pattern measured from (x0,y0). */
function dashLine(c, x0, y0, x1, y1, w, col, dash, gap, opts = {}) {
  const len = Math.hypot(x1 - x0, y1 - y0);
  if (len <= 0) return;
  const ux = (x1 - x0) / len;
  const uy = (y1 - y0) / len;
  for (let s = 0; s < len; s += dash + gap) {
    const e = Math.min(len, s + dash);
    line(c, x0 + ux * s, y0 + uy * s, x0 + ux * e, y0 + uy * e, w, col, opts);
  }
}

function fillCircle(c, cx, cy, r, col, alpha = 1, additive = false) {
  const xa = Math.max(0, Math.floor(cx - r - 1));
  const xb = Math.min(c.width - 1, Math.ceil(cx + r + 1));
  const ya = Math.max(0, Math.floor(cy - r - 1));
  const yb = Math.min(c.height - 1, Math.ceil(cy + r + 1));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const cov = clamp(0.5 - (Math.hypot(x + 0.5 - cx, y + 0.5 - cy) - r)) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

function ring(c, cx, cy, r, w, col, opts = {}) {
  const { alpha = 1, additive = false, glow = 0, glowCol = null } = opts;
  const pad = w / 2 + 1 + (glow ? glow * 2.6 : 0);
  const xa = Math.max(0, Math.floor(cx - r - pad));
  const xb = Math.min(c.width - 1, Math.ceil(cx + r + pad));
  const ya = Math.max(0, Math.floor(cy - r - pad));
  const yb = Math.min(c.height - 1, Math.ceil(cy + r + pad));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const d = Math.abs(Math.hypot(x + 0.5 - cx, y + 0.5 - cy) - r) - w / 2;
      if (glow && d > 0) addPx(c, x, y, glowCol ?? col, Math.exp(-d / glow) * glow * 0.5 * alpha);
      const cov = clamp(0.5 - d) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

/**
 * Arc with screen-space angles (0 = east, positive sweeps clockwise on screen).
 * Sweeps up to 360 degrees; round caps are approximated by endpoint discs.
 */
function arc(c, cx, cy, r, a0, a1, w, col, opts = {}) {
  const { alpha = 1, additive = false, glow = 0, glowCol = null, cap = true } = opts;
  const lo = Math.min(a0, a1);
  const hi = Math.max(a0, a1);
  const sweep = hi - lo;
  const pad = w / 2 + 1 + (glow ? glow * 2.6 : 0);
  const xa = Math.max(0, Math.floor(cx - r - pad));
  const xb = Math.min(c.width - 1, Math.ceil(cx + r + pad));
  const ya = Math.max(0, Math.floor(cy - r - pad));
  const yb = Math.min(c.height - 1, Math.ceil(cy + r + pad));
  const e0x = cx + Math.cos(lo * DEG) * r;
  const e0y = cy + Math.sin(lo * DEG) * r;
  const e1x = cx + Math.cos(hi * DEG) * r;
  const e1y = cy + Math.sin(hi * DEG) * r;
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const px = x + 0.5;
      const py = y + 0.5;
      const dx = px - cx;
      const dy = py - cy;
      const dist = Math.hypot(dx, dy);
      const ringD = Math.abs(dist - r) - w / 2;
      let ang = Math.atan2(dy, dx) / DEG;
      let rel = ((ang - lo) % 360 + 360) % 360;
      let d = 99;
      if (rel <= sweep || sweep >= 359.9) d = ringD;
      else if (cap) {
        d = Math.min(Math.hypot(px - e0x, py - e0y), Math.hypot(px - e1x, py - e1y)) - w / 2;
      }
      if (glow && d > 0) addPx(c, x, y, glowCol ?? col, Math.exp(-d / glow) * glow * 0.5 * alpha);
      const cov = clamp(0.5 - d) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

/** Ellipse outline (approximate pixel distance from the implicit curve). */
function ellipseRing(c, cx, cy, rx, ry, w, col, opts = {}) {
  const { alpha = 1, additive = false, glow = 0, glowCol = null } = opts;
  const pad = w / 2 + 1 + (glow ? glow * 2.6 : 0);
  const xa = Math.max(0, Math.floor(cx - rx - pad));
  const xb = Math.min(c.width - 1, Math.ceil(cx + rx + pad));
  const ya = Math.max(0, Math.floor(cy - ry - pad));
  const yb = Math.min(c.height - 1, Math.ceil(cy + ry + pad));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const nx = (x + 0.5 - cx) / rx;
      const ny = (y + 0.5 - cy) / ry;
      const rr = Math.hypot(nx, ny);
      if (rr < 1e-5) continue;
      const grad = Math.hypot(nx / rx, ny / ry) / rr;
      const d = Math.abs(rr - 1) / Math.max(grad, 1e-6) - w / 2;
      if (glow && d > 0) addPx(c, x, y, glowCol ?? col, Math.exp(-d / glow) * glow * 0.5 * alpha);
      const cov = clamp(0.5 - d) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

function ellipseFill(c, cx, cy, rx, ry, col, alpha = 1, additive = false) {
  const xa = Math.max(0, Math.floor(cx - rx - 1));
  const xb = Math.min(c.width - 1, Math.ceil(cx + rx + 1));
  const ya = Math.max(0, Math.floor(cy - ry - 1));
  const yb = Math.min(c.height - 1, Math.ceil(cy + ry + 1));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const nx = (x + 0.5 - cx) / rx;
      const ny = (y + 0.5 - cy) / ry;
      const rr = Math.hypot(nx, ny);
      if (rr < 1e-5) continue;
      const grad = Math.hypot(nx / rx, ny / ry) / rr;
      const cov = clamp(0.5 - (rr - 1) / Math.max(grad, 1e-6)) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

function pointInPoly(px, py, pts) {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i, i += 1) {
    const xi = pts[i][0];
    const yi = pts[i][1];
    const xj = pts[j][0];
    const yj = pts[j][1];
    if ((yi > py) !== (yj > py) && px < ((xj - xi) * (py - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

/** Anti-aliased polygon fill via 3x3 supersampling. */
function fillPoly(c, pts, col, alpha = 1, additive = false) {
  let xa = Infinity;
  let xb = -Infinity;
  let ya = Infinity;
  let yb = -Infinity;
  for (const [px, py] of pts) {
    xa = Math.min(xa, px);
    xb = Math.max(xb, px);
    ya = Math.min(ya, py);
    yb = Math.max(yb, py);
  }
  xa = Math.max(0, Math.floor(xa) - 1);
  xb = Math.min(c.width - 1, Math.ceil(xb) + 1);
  ya = Math.max(0, Math.floor(ya) - 1);
  yb = Math.min(c.height - 1, Math.ceil(yb) + 1);
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      let hits = 0;
      for (let sy = 0; sy < 3; sy += 1) {
        for (let sx = 0; sx < 3; sx += 1) {
          if (pointInPoly(x + (sx + 0.5) / 3, y + (sy + 0.5) / 3, pts)) hits += 1;
        }
      }
      const cov = (hits / 9) * alpha;
      if (cov <= 0) continue;
      if (additive) addPx(c, x, y, col, cov);
      else c.blend(x, y, col, cov);
    }
  }
}

// ---------------------------------------------------------------------------
// Crisp anti-aliased text rendered from the built-in 5x7 raster font.
// The glyphs are rasterised at 2-5x supersampling then box-downsampled, which
// keeps the industrial dot-matrix character without jagged edges. Blurred
// copies of the mask provide cheap holographic glow / drop shadow.
// ---------------------------------------------------------------------------
const MASK_PAD = 1;
const maskCache = new Map();
const blurCache = new Map();

function measureText(text, scale, tracking = 1) {
  const str = String(text).toUpperCase();
  let cursor = 0;
  for (const ch of str) cursor += ch === ' ' ? 4 * scale : (5 + tracking) * scale;
  return Math.max(0, cursor - tracking * scale);
}

function getMask(text, scale, tracking = 1) {
  const str = String(text).toUpperCase();
  const key = `${str}|${scale}|${tracking}`;
  const cached = maskCache.get(key);
  if (cached) return cached;
  let ss = 2;
  while (ss < 6 && Math.abs(scale * ss - Math.round(scale * ss)) > 1e-6) ss += 1;
  const hiScale = Math.max(1, Math.round(scale * ss));
  const hiW = Math.max(1, Math.ceil(measureText(str, hiScale, tracking)) + 2 * ss);
  const hiH = 7 * hiScale + 2 * ss;
  const tmp = new Canvas(hiW, hiH, [0, 0, 0]);
  drawText(tmp, str, ss, ss, hiScale, [255, 255, 255], { tracking });
  const w = Math.ceil(hiW / ss);
  const h = Math.ceil(hiH / ss);
  const mask = new Float32Array(w * h);
  for (let y = 0; y < h; y += 1) {
    for (let x = 0; x < w; x += 1) {
      let sum = 0;
      for (let sy = 0; sy < ss; sy += 1) {
        const hy = y * ss + sy;
        if (hy >= hiH) continue;
        for (let sx = 0; sx < ss; sx += 1) {
          const hx = x * ss + sx;
          if (hx >= hiW) continue;
          sum += tmp.data[(hy * hiW + hx) * 3] / 255;
        }
      }
      mask[y * w + x] = sum / (ss * ss);
    }
  }
  const info = { key, str, w, h, mask, scale, tracking };
  maskCache.set(key, info);
  return info;
}

function boxBlurPass(src, w, h, r, horizontal) {
  const dst = new Float32Array(w * h);
  const win = r * 2 + 1;
  if (horizontal) {
    for (let y = 0; y < h; y += 1) {
      const row = y * w;
      let sum = 0;
      for (let i = -r; i <= r; i += 1) sum += src[row + clamp(i, 0, w - 1)];
      for (let x = 0; x < w; x += 1) {
        dst[row + x] = sum / win;
        sum += src[row + clamp(x + r + 1, 0, w - 1)] - src[row + clamp(x - r, 0, w - 1)];
      }
    }
  } else {
    for (let x = 0; x < w; x += 1) {
      let sum = 0;
      for (let i = -r; i <= r; i += 1) sum += src[clamp(i, 0, h - 1) * w + x];
      for (let y = 0; y < h; y += 1) {
        dst[y * w + x] = sum / win;
        sum += src[clamp(y + r + 1, 0, h - 1) * w + x] - src[clamp(y - r, 0, h - 1) * w + x];
      }
    }
  }
  return dst;
}

function blurCached(m, radius) {
  const r = Math.max(1, Math.round(radius));
  const key = `${m.key}|b${r}`;
  const hit = blurCache.get(key);
  if (hit) return hit;
  let a = m.mask;
  for (let pass = 0; pass < (r >= 4 ? 2 : 1); pass += 1) {
    const b = boxBlurPass(a, m.w, m.h, r, true);
    a = boxBlurPass(b, m.w, m.h, r, false);
  }
  blurCache.set(key, a);
  return a;
}

/** Sample a cached text mask at canvas pixel (x,y) (top-left of text = x,y). */
function maskAt(m, x, y) {
  const ix = Math.round(x) + MASK_PAD;
  const iy = Math.round(y) + MASK_PAD;
  if (ix < 0 || iy < 0 || ix >= m.w || iy >= m.h) return 0;
  return m.mask[iy * m.w + ix];
}

/**
 * Draw AA text. `x,y` is the top-left of the glyph box, aligned as requested.
 * Returns the box { x, y, w, h } of the drawn glyphs.
 */
function drawTextC(c, text, x, y, scale, col, opts = {}) {
  const {
    align = 'left', tracking = 1, alpha = 1, glow = 0, glowCol = null,
    glowRadius = 5, shadow = 0, gradient = null, additive = false,
  } = opts;
  const m = getMask(text, scale, tracking);
  const cw = Math.max(0, m.w - 2 * MASK_PAD);
  let px = align === 'center' ? x - cw / 2 : align === 'right' ? x - cw : x;
  px = Math.round(px) - MASK_PAD;
  const py = Math.round(y) - MASK_PAD;
  if (shadow > 0) {
    const bl = blurCached(m, 2);
    for (let j = 0; j < m.h; j += 1) {
      for (let i = 0; i < m.w; i += 1) {
        const a = bl[j * m.w + i] * shadow;
        if (a > 0.004) c.blend(px + i + 1, py + j + 1, [0, 0, 0], Math.min(1, a));
      }
    }
  }
  if (glow > 0) {
    const bl = blurCached(m, glowRadius);
    const gc = glowCol ?? col;
    for (let j = 0; j < m.h; j += 1) {
      for (let i = 0; i < m.w; i += 1) {
        const a = bl[j * m.w + i] * glow * alpha;
        if (a > 0.002) addPx(c, px + i, py + j, gc, a);
      }
    }
  }
  for (let j = 0; j < m.h; j += 1) {
    for (let i = 0; i < m.w; i += 1) {
      const a = m.mask[j * m.w + i] * alpha;
      if (a <= 0.003) continue;
      let color = col;
      if (gradient) {
        const t = clamp((j - MASK_PAD) / (7 * scale), 0, 1);
        color = mix3(col, gradient, t);
      }
      if (additive) addPx(c, px + i, py + j, color, a);
      else c.blend(px + i, py + j, color, a);
    }
  }
  return { x: px + MASK_PAD, y: py + MASK_PAD, w: cw, h: m.h - 2 * MASK_PAD };
}

// ---------------------------------------------------------------------------
// Shared HUD chrome helpers
// ---------------------------------------------------------------------------
/** L-shaped viewfinder brackets behind/around a rectangle. */
function cornerBrackets(c, x0, y0, x1, y1, len, thick, col, alpha = 1, glow = 0) {
  const o = { alpha, glow, glowCol: col };
  // top-left
  line(c, x0, y0, x0 + len, y0, thick, col, o);
  line(c, x0, y0, x0, y0 + len, thick, col, o);
  // top-right
  line(c, x1, y0, x1 - len, y0, thick, col, o);
  line(c, x1, y0, x1, y0 + len, thick, col, o);
  // bottom-left
  line(c, x0, y1, x0 + len, y1, thick, col, o);
  line(c, x0, y1, x0, y1 - len, thick, col, o);
  // bottom-right
  line(c, x1, y1, x1 - len, y1, thick, col, o);
  line(c, x1, y1, x1, y1 - len, thick, col, o);
}

/** Horizontal scanline texture inside a rectangle; keeps text readable. */
function scanlines(c, x0, y0, x1, y1, step = 3, alpha = 0.1, clip = null) {
  const xa = Math.max(0, Math.ceil(x0));
  const xb = Math.min(c.width - 1, Math.floor(x1));
  const ya = Math.max(0, Math.ceil(y0));
  const yb = Math.min(c.height - 1, Math.floor(y1));
  for (let y = ya; y <= yb; y += 1) {
    if (((y - Math.round(y0)) % step + step) % step !== 0) continue;
    for (let x = xa; x <= xb; x += 1) {
      if (clip && !clip(x + 0.5, y + 0.5)) continue;
      scalePx(c, x, y, 1 - alpha);
    }
  }
}

/** Soft vignette + deterministic sensor grain over a rectangle. */
function vignetteGrain(c, x0, y0, x1, y1, strength = 0.3, grain = 3, seed = 1) {
  const cx = (x0 + x1) / 2;
  const cy = (y0 + y1) / 2;
  const hw = (x1 - x0) / 2;
  const hh = (y1 - y0) / 2;
  const xa = Math.max(0, Math.floor(x0));
  const xb = Math.min(c.width - 1, Math.ceil(x1));
  const ya = Math.max(0, Math.floor(y0));
  const yb = Math.min(c.height - 1, Math.ceil(y1));
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const r = Math.hypot((x - cx) / hw, (y - cy) / hh);
      const k = 1 - strength * smooth(0.6, 1.35, r);
      const g = (hash2(x, y, seed) - 0.5) * 2 * grain;
      const i = (y * c.width + x) * 3;
      c.data[i] = clampByte(c.data[i] * k + g);
      c.data[i + 1] = clampByte(c.data[i + 1] * k + g);
      c.data[i + 2] = clampByte(c.data[i + 2] * k + g);
    }
  }
}

// ---------------------------------------------------------------------------
// 1) HALL FLOOR 1024x768 鈥?world x[-15,15] -> u, world z[-11,11] -> v
//    (top row = far/back z=-11, bottom row = near/front z=+11)
// ---------------------------------------------------------------------------

/** Bay paint + stencils follow the real pump coordinates in the demo scene. */
const FLOOR_BAYS = [
  { cx: -5.25, cz: -0.15, label: 'A1' },
  { cx: 0.0, cz: 0.35, label: 'A2' },
  { cx: 5.25, cz: 0.85, label: 'A3' },
];

function buildFloor() {
  const W = 1024;
  const H = 768;
  const albedo = new Canvas(W, H, [0, 0, 0]);
  const mr = new Canvas(W, H, [255, 128, 0]);
  const ao = new Canvas(W, H, [210, 210, 210]);
  const height = new Canvas(W, H, [128, 128, 128]);

  const PX_PER_MX = W / 30;
  const PX_PER_MZ = H / 22;
  const xJoints = [-10.5, -5.25, 0, 5.25, 10.5];
  const zJoints = [-8.25, -2.75, 2.75, 8.25];

  // Irregular standing-water patches; the centre of the hall is kept dark so
  // the runtime holographic floor rings can pop.
  const puddles = [
    [-2.7, -1.7, 2.05, 2.5, 0.96],
    [2.7, -3.05, 2.1, 1.9, 0.92],
    [8.6, 3.1, 2.5, 1.95, 0.95],
    [-8.5, 5.5, 2.6, 1.5, 0.9],
    [6.9, -5.6, 2.4, 1.3, 0.86],
    [-6.1, 5.4, 1.7, 1.25, 0.78],
    [11.4, -4.2, 1.9, 1.6, 0.86],
    [-12.0, -3.2, 1.8, 1.35, 0.8],
    [1.6, 7.4, 2.05, 1.05, 0.72],
    [-1.7, -7.3, 2.2, 0.95, 0.72],
    [3.35, 3.0, 1.25, 1.05, 0.64],
    [-3.35, 3.25, 1.3, 1.2, 0.62],
  ];

  // ---- painted safety markings (world-space segments, metres) ----
  const paintSegs = [];
  const addPaint = (ax, az, bx, bz, width) => {
    paintSegs.push({
      ax, az, bx, bz, hw: width / 2,
      minx: Math.min(ax, bx) - width / 2 - 0.08,
      maxx: Math.max(ax, bx) + width / 2 + 0.08,
      minz: Math.min(az, bz) - width / 2 - 0.08,
      maxz: Math.max(az, bz) + width / 2 + 0.08,
    });
  };
  // Outer walkway lane edges + front/back stop lines.
  addPaint(-8.45, -7.25, -8.45, 8.25, 0.13);
  addPaint(8.45, -7.25, 8.45, 8.25, 0.13);
  addPaint(-8.45, 6.9, 8.45, 6.9, 0.13);
  addPaint(-8.45, -5.95, 8.45, -5.95, 0.11);
  // Dashed corridor centre lines between the bays.
  for (const lx of [-2.625, 2.625]) {
    for (let z = -5.6; z < 7.8; z += 1.45) addPaint(lx, z, lx, Math.min(z + 0.68, 7.9), 0.075);
  }
  // Bay rectangles: thin continuous outline + heavier corner brackets.
  for (const b of FLOOR_BAYS) {
    const x0 = b.cx - 2.34;
    const x1 = b.cx + 2.34;
    const z0 = b.cz - 2.34;
    const z1 = b.cz + 2.34;
    addPaint(x0, z0, x1, z0, 0.055);
    addPaint(x0, z1, x1, z1, 0.055);
    addPaint(x0, z0, x0, z1, 0.055);
    addPaint(x1, z0, x1, z1, 0.055);
    const arm = 0.68;
    const w = 0.14;
    for (const [cx_, cz_, sx, sz] of [[x0, z0, 1, 1], [x1, z0, -1, 1], [x0, z1, 1, -1], [x1, z1, -1, -1]]) {
      addPaint(cx_, cz_, cx_ + sx * arm, cz_, w);
      addPaint(cx_, cz_, cx_, cz_ + sz * arm, w);
    }
    // small stencil underline
    addPaint(b.cx - 0.62, b.cz + 3.74, b.cx + 0.62, b.cz + 3.74, 0.06);
  }

  // Stencils "A1" "A2" "A3" painted on the front apron of each bay.
  const stencils = FLOOR_BAYS.map((b) => {
    const m = getMask(b.label, 4.5, 1.5);
    const cw = m.w - 2 * MASK_PAD;
    const ch = m.h - 2 * MASK_PAD;
    const pxCenter = ((b.cx + 15) / 30) * W;
    const pyCenter = ((b.cz + 3.05 + 11) / 22) * H;
    return { m, x0: Math.round(pxCenter - cw / 2), y0: Math.round(pyCenter - ch / 2) };
  });

  // Bay anchor bolts (4 per plinth pad).
  const bolts = [];
  for (const b of FLOOR_BAYS) {
    for (const sx of [-1.28, 1.28]) for (const sz of [-1.2, 1.2]) bolts.push([b.cx + sx, b.cz + sz]);
  }

  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const X = ((x + 0.5) / W) * 30 - 15;
      const Z = ((y + 0.5) / H) * 22 - 11;
      const absX = Math.abs(X);

      // --- base concrete: large mottling, medium cloudy variation, fine grain
      const n1 = fbm(X * 0.42 + 3.1, Z * 0.42 + 8.7, 23, 4);
      const n2 = fbm(X * 1.7 + 1.3, Z * 1.7 + 5.2, 41, 3);
      const n3 = fbm(X * 7.5 + 0.5, Z * 7.5 + 2.0, 57, 2);
      const grain = hash2(x, y, 13);
      const panelX = Math.floor((X + 10.5) / 5.25);
      const panelZ = Math.floor((Z + 8.25) / 5.5);
      const panelTint = hash2(panelX, panelZ, 77) - 0.5;
      const lum = clamp(0.46
        + 0.34 * (n1 - 0.5)
        + 0.22 * (n2 - 0.5)
        + 0.12 * (n3 - 0.5)
        + 0.16 * panelTint
        + 0.055 * (grain - 0.5));
      let col = mix3([10, 17, 24], [48, 64, 79], lum);
      // exposed aggregate flecks catch a little light on the dry patches
      if (grain > 0.982) col = mix3(col, [118, 138, 150], ((grain - 0.982) / 0.018) * 0.3);
      else if (grain < 0.012) col = mul3(col, 0.72);

      // --- expansion joints / slab seams
      let dJoint = 999;
      for (const jx of xJoints) dJoint = Math.min(dJoint, Math.abs(X - jx) * PX_PER_MX);
      for (const jz of zJoints) dJoint = Math.min(dJoint, Math.abs(Z - jz) * PX_PER_MZ);
      const groove = 1 - smooth(0.0, 3.4, dJoint);
      const lip = smooth(1.2, 3.2, dJoint) * (1 - smooth(3.2, 5.6, dJoint));
      col = mul3(col, 1 - 0.72 * groove);
      col = [col[0] + lip * 8, col[1] + lip * 10, col[2] + lip * 12];

      // --- standing water mask (blobs + fbm break-up + damp corridors)
      let pField = 0;
      for (const [px_, pz_, rx, rz, s] of puddles) {
        const q = ((X - px_) / rx) ** 2 + ((Z - pz_) / rz) ** 2;
        if (q < 9) pField = Math.max(pField, s * Math.exp(-0.5 * q));
      }
      const pNoise = fbm(X * 0.62 + 17.3, Z * 0.62 + 4.9, 91, 4);
      let damp = 0;
      for (const lx of [-2.625, 2.625]) damp = Math.max(damp, 0.24 * Math.exp(-(((X - lx) / 0.8) ** 2)));
      damp = Math.max(damp, 0.12 * smooth(-3, 9, X));
      const wetField = pField + (pNoise - 0.5) * 0.95 + damp;
      const wet = smooth(0.46, 0.68, wetField);

      // --- oil / coolant stains around the pump plinths
      let oilField = 0;
      for (const b of FLOOR_BAYS) {
        for (const [ox, oz, rx, rz, s] of [
          [0.95, 1.7, 0.85, 0.55, 0.92],
          [-1.1, -1.25, 0.72, 0.46, 0.72],
          [0.3, -1.85, 0.56, 0.36, 0.62],
          [-0.9, 1.45, 0.46, 0.32, 0.56],
        ]) {
          const q = ((X - b.cx - ox) / rx) ** 2 + ((Z - b.cz - oz) / rz) ** 2;
          if (q < 9) oilField = Math.max(oilField, s * Math.exp(-0.5 * q));
        }
      }
      const oilN = fbm(X * 2.3 + 11.1, Z * 2.3 + 7.7, 131, 3);
      const oil = smooth(0.44, 0.86, oilField + (oilN - 0.5) * 0.9);

      // --- wet darkening + colour shift
      if (wet > 0) {
        col = mul3(col, 1 - 0.46 * wet);
        col = [col[0] * 0.96, col[1] * 0.99, col[2] + 3 * wet];
      }
      if (oil > 0) col = mix3(col, [7, 11, 15], oil * 0.66);

      // --- baked specular reflections: cool window columns + warm lamp pools
      let cyan = 0;
      for (const [sx, sw, ss] of [[-3.2, 0.64, 0.82], [-0.2, 0.58, 0.68], [2.9, 0.68, 0.94], [5.9, 0.68, 0.9], [8.9, 0.86, 0.8]]) {
        cyan += Math.exp(-(((X - sx) / sw) ** 2)) * ss;
      }
      cyan = Math.min(1.1, cyan + 0.16 * smooth(-3.5, 9.0, X) * (0.45 + 0.55 * n1));
      const farFade = 0.22 + 0.78 * clamp((8.6 - Z) / 17.6);
      const stri = 0.78 + 0.22 * smoothNoise(X * 5.2 + 3, Z * 1.5, 211);
      let warm = 0;
      warm += 1.0 * Math.exp(-(((X + 8.6) / 0.85) ** 2)) * (0.4 + 0.6 * Math.exp(-(((Z - 2.5) / 3.2) ** 2)));
      warm += 0.85 * Math.exp(-(((X - 11.6) / 0.9) ** 2)) * Math.exp(-(((Z - 1.5) / 3.4) ** 2));
      warm += 0.36 * smooth(6.0, 10.5, Z) * (0.35 + 0.65 * Math.exp(-((X / 6) ** 2)));
      warm += 0.55 * Math.exp(-(((X - 1.0) / 2.2) ** 2)) * Math.exp(-(((Z + 7.6) / 1.8) ** 2));
      const ringSuppress = 0.26 + 0.74 * smooth(2.15, 4.5, Math.hypot(X / 1.16, (Z - 0.35) / 0.96));
      const ripple = 0.86 + 0.14 * Math.sin(Z * 4.1 + X * 2.3 + n2 * 5.0);
      const reflK = (0.1 + 0.72 * wet) * stri * ripple * ringSuppress;
      const cAdd = cyan * farFade * reflK;
      const wAdd = warm * ripple * reflK;
      col = [
        col[0] + cAdd * 92 + wAdd * 112,
        col[1] + cAdd * 150 + wAdd * 72,
        col[2] + cAdd * 172 + wAdd * 32,
      ];

      // --- pump plinth anti-slip pads (dark graphite steel) + corner bolts
      let padD = 99;
      for (const b of FLOOR_BAYS) {
        const d = rrSDF(X, Z, b.cx - 1.62, b.cz - 1.55, b.cx + 1.62, b.cz + 1.55, 0.22);
        if (d < padD) padD = d;
      }
      const padCov = clamp(0.5 - padD * PX_PER_MX);
      if (padCov > 0) {
        const pn = smoothNoise(X * 9.0, Z * 9.0, 173);
        let pcol = [14 + 5 * pn, 21 + 6 * pn, 28 + 7 * pn];
        if (padD > -0.07) pcol = [pcol[0] + 12, pcol[1] + 15, pcol[2] + 18];
        col = mix3(col, pcol, padCov * 0.93);
      }
      let boltHole = 0;
      let boltRim = 0;
      for (const [bx, bz] of bolts) {
        if (Math.abs(X - bx) > 0.2 || Math.abs(Z - bz) > 0.2) continue;
        const d = Math.hypot(X - bx, Z - bz);
        boltHole = Math.max(boltHole, 1 - smooth(0.05, 0.075, d));
        boltRim = Math.max(boltRim, smooth(0.075, 0.105, d) * (1 - smooth(0.11, 0.145, d)));
      }
      if (boltRim > 0) col = mix3(col, [92, 108, 120], boltRim * 0.7);
      if (boltHole > 0) col = mix3(col, [3, 6, 9], boltHole * 0.92);

      // --- roughness (G channel; R=255, B=metallic 0)
      let rough = clamp(0.77 + 0.2 * (n1 - 0.5) + 0.14 * (n2 - 0.5) + 0.06 * (grain - 0.5), 0.63, 0.93);
      rough = lerp(rough, 0.2 + 0.13 * n2 + 0.04 * (grain - 0.5), wet);
      rough = lerp(rough, 0.33 + 0.12 * oilN, oil * 0.72);
      rough = lerp(rough, 0.92, groove * 0.8);
      rough = lerp(rough, 0.52, padCov);

      // --- occlusion
      let aoV = 0.88 + 0.08 * (n1 - 0.5) * 2 + 0.04 * (n2 - 0.5) * 2;
      aoV *= 1 - 0.52 * groove;
      aoV *= 1 - 0.1 * oil;
      aoV *= 1 - 0.42 * smooth(10.6, 11.6, absX);
      aoV *= 1 - 0.5 * smooth(-7.5, -8.75, Z);
      aoV *= 1 - 0.25 * smooth(0.74, 1.16, Math.hypot(X / 15, Z / 11));
      aoV *= lerp(1, 0.6, padCov);
      aoV *= 1 - 0.5 * boltHole;

      // --- height (R channel) for the normal map
      let hv = 128 + 26 * (n1 - 0.5) + 18 * (n2 - 0.5) + 8 * (n3 - 0.5) + 6 * (grain - 0.5);
      hv -= 74 * groove;
      hv += 10 * lip;
      hv = lerp(hv, 118 + 2 * Math.sin(Z * 2.8 + X * 1.7), wet * 0.92);
      hv += 12 * padCov;
      hv -= 30 * boltHole;

      // --- painted yellow safety markings, worn by traffic + water
      let pCov = 0;
      for (const s of paintSegs) {
        if (X < s.minx || X > s.maxx || Z < s.minz || Z > s.maxz) continue;
        const d = segDist(X, Z, s.ax, s.az, s.bx, s.bz) - s.hw;
        if (d < 0.05) pCov = Math.max(pCov, clamp(0.5 - d * PX_PER_MX));
      }
      let stCov = 0;
      for (const s of stencils) {
        const v = maskAt(s.m, x - s.x0, y - s.y0);
        if (v > stCov) stCov = v;
      }
      if (pCov > 0 || stCov > 0) {
        const wn = fbm(X * 2.4 + 2.0, Z * 2.4 + 6.0, 307, 3);
        const wn2 = smoothNoise(X * 13, Z * 13, 311);
        let wear = clamp(0.4 + 0.68 * wn + 0.2 * (wn2 - 0.5), 0.16, 1);
        wear *= 1 - 0.45 * groove;
        wear *= 1 - 0.3 * oil;
        const pc = [196 + 14 * (n2 - 0.5) * 2, 159 + 12 * (n2 - 0.5) * 2, 47 + 8 * (n2 - 0.5) * 2];
        const pa = Math.max(pCov, stCov) * wear * 0.86;
        col = mix3(col, pc, pa);
        rough = lerp(rough, 0.56, pa);
        aoV *= 1 - 0.06 * Math.max(pCov, stCov);
        hv += 2.5 * Math.max(pCov, stCov);
      }

      const ai = (y * W + x) * 3;
      albedo.data[ai] = clampByte(col[0]);
      albedo.data[ai + 1] = clampByte(col[1]);
      albedo.data[ai + 2] = clampByte(col[2]);
      mr.data[ai] = 255;
      mr.data[ai + 1] = clampByte(rough * 255);
      mr.data[ai + 2] = 0;
      const av = clampByte(clamp(aoV, 0.14, 1) * 255);
      ao.data[ai] = av;
      ao.data[ai + 1] = av;
      ao.data[ai + 2] = av;
      const hb = clampByte(clamp(hv, 0, 255));
      height.data[ai] = hb;
      height.data[ai + 1] = hb;
      height.data[ai + 2] = hb;
    }
  }

  // ---- scuffs, drag marks and tyre arcs drawn over the albedo (subtle wear)
  let seed = 0x1a2b3c4d;
  const rnd = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 4294967296;
  };
  for (let i = 0; i < 108; i += 1) {
    let px;
    let py;
    if (rnd() < 0.55) {
      const b = FLOOR_BAYS[Math.floor(rnd() * FLOOR_BAYS.length)];
      px = ((b.cx + (rnd() - 0.5) * 6.4 + 15) / 30) * W;
      py = ((b.cz + (rnd() - 0.5) * 6.4 + 11) / 22) * H;
    } else {
      px = rnd() * W;
      py = rnd() * H;
    }
    const ang = rnd() * Math.PI;
    const len = 10 + rnd() * 64;
    const dx = Math.cos(ang) * len;
    const dy = Math.sin(ang) * len;
    const dark = rnd() < 0.42;
    const c = dark ? [4, 7, 10] : [126, 146, 158];
    const alpha = (dark ? 0.1 : 0.055) + rnd() * 0.07;
    line(albedo, px - dx / 2, py - dy / 2, px + dx / 2, py + dy / 2, 1 + rnd() * 1.5, c, { alpha });
    if (rnd() < 0.35) {
      const off = (rnd() - 0.5) * 8;
      line(albedo, px - dx * 0.2 + off, py - dy * 0.2 + off, px + dx * 0.35 + off, py + dy * 0.35 + off, 1, c, { alpha: alpha * 0.8 });
    }
  }
  // Faint rubber arcs sweeping through the two service corridors.
  for (const [cxp, cyp, r, a0, a1, alpha] of [
    [318, 430, 190, 200, 255, 0.07],
    [306, 448, 206, 202, 252, 0.06],
    [720, 360, 170, 215, 268, 0.055],
    [736, 378, 186, 216, 266, 0.05],
  ]) {
    arc(albedo, cxp, cyp, r, a0, a1, 4.2, [5, 8, 11], { alpha });
  }

  const normal = normalFromHeight(height, 2.2);

  return {
    'hall_floor_albedo.png': albedo.png(),
    'hall_floor_normal.png': normal.png(),
    'hall_floor_mr.png': mr.png(),
    'hall_floor_ao.png': ao.png(),
  };
}

// ---------------------------------------------------------------------------
// Registry + CLI
// ---------------------------------------------------------------------------
const BUILDERS = [
  ['floor', buildFloor],
  ['backwall', buildBackWall],
  ['leftwall', buildLeftWall],
  ['hud_station', buildHudStation],
  ['hud_cards', buildHudCards],
  ['gauge', buildGaugeDial],
  ['labels', buildLabels],
  ['details', buildDetailMaps],
  ['hazard', buildHazardStripe],
];

function main() {
  const filters = process.argv.slice(2).map((s) => s.toLowerCase());
  const selected = BUILDERS.filter(([name]) => filters.length === 0 || filters.some((f) => name.includes(f)));
  if (selected.length === 0) {
    console.error(`no builders matched filters: ${filters.join(', ')}`);
    process.exitCode = 1;
    return;
  }
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const files = [];
  for (const [name, build] of selected) {
    const t0 = Date.now();
    const outputs = build();
    for (const [file, bytes] of Object.entries(outputs)) {
      fs.writeFileSync(path.join(OUT_DIR, file), bytes);
      files.push({ file: `assets/textures/nx/facility/${file}`, bytes: bytes.length });
    }
    console.error(`[${name}] ${Date.now() - t0} ms`);
  }
  console.log(JSON.stringify({ outDir: path.relative(ROOT, OUT_DIR).replaceAll('\\', '/'), count: files.length, files }, null, 2));
}

// ---------------------------------------------------------------------------
// Shared industrial backdrop helpers (walls)
// ---------------------------------------------------------------------------

function blurField(src, w, h, r, passes = 1) {
  let a = src;
  for (let p = 0; p < passes; p += 1) {
    a = boxBlurPass(a, w, h, r, true);
    a = boxBlurPass(a, w, h, r, false);
  }
  return a;
}

/** Vertical steel I-beam column with flange highlight, rim light and bolts. */
function drawSteelColumn(c, xc, halfW, yTop, yBot, opts = {}) {
  const {
    rimSide = 0,
    rimCol = [86, 146, 178],
    rimStrength = 0.42,
    baseA = [12, 22, 32],
    baseB = [48, 70, 90],
    boltStep = 56,
  } = opts;
  const xa = Math.floor(xc - halfW - 2);
  const xb = Math.ceil(xc + halfW + 2);
  const ya = Math.max(0, Math.floor(yTop));
  const yb = Math.min(c.height, Math.ceil(yBot));
  for (let y = ya; y < yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const u = (x + 0.5 - xc) / halfW;
      const au = Math.abs(u);
      if (au > 1.08) continue;
      const cov = clamp(0.5 + (1 - au) * halfW);
      let k = 0.64 + 0.36 * smooth(0.42, 0.72, au) - 0.44 * smooth(0.88, 1.0, au);
      k *= 0.92 + 0.16 * smoothNoise(x * 0.3, y * 0.025, 19);
      k *= 0.82 + 0.18 * smooth(yTop, yTop + 44, y + 0.5) * smooth(yBot, yBot - 34, y + 0.5);
      let col = mix3(baseA, baseB, clamp(k));
      const fl = Math.exp(-(((au - 0.67) / 0.05) ** 2));
      col = [col[0] + fl * 32, col[1] + fl * 42, col[2] + fl * 52];
      if (boltStep > 0 && au < 0.44) {
        const dy = (((y - yTop) % boltStep) + boltStep) % boltStep - boltStep * 0.5;
        const d = Math.hypot(x + 0.5 - xc, dy);
        if (d < 3.6) col = mix3(col, [7, 12, 18], (1 - smooth(2.0, 3.4, d)) * 0.88);
        else if (d < 5.2) col = mix3(col, [104, 130, 150], (1 - smooth(4.0, 5.2, d)) * 0.55);
      }
      if (rimSide !== 0 && u * rimSide > 0.66) {
        const rk = smooth(0.66, 1.0, u * rimSide) * rimStrength;
        col = [col[0] + rimCol[0] * rk, col[1] + rimCol[1] * rk, col[2] + rimCol[2] * rk];
      }
      col = mul3(col, 1 - 0.42 * smooth(0.93, 1.05, au));
      c.blend(x, y, col, cov);
    }
  }
}

/** Vertical cylindrical pipe with a specular stripe and grime. */
function drawPipeV(c, xc, y0, y1, r, opts = {}) {
  const { base = [50, 82, 98], hi = [194, 226, 238], seed = 3 } = opts;
  const xa = Math.floor(xc - r - 2);
  const xb = Math.ceil(xc + r + 2);
  const ya = Math.max(0, Math.floor(y0));
  const yb = Math.min(c.height, Math.ceil(y1));
  for (let y = ya; y < yb; y += 1) {
    const v = y + 0.5;
    const edgeFade = smooth(y0, y0 + 2.5, v) * smooth(y1, y1 - 2.5, v);
    for (let x = xa; x <= xb; x += 1) {
      const u = (x + 0.5 - xc) / r;
      if (Math.abs(u) > 1.05) continue;
      const cov = clamp((1 - Math.abs(u)) * r + 0.5) * edgeFade;
      const lit = 0.3 + 0.7 * clamp(0.56 - u * 0.62) ** 1.2;
      const spec = Math.exp(-(((u + 0.42) / 0.15) ** 2));
      const grime = 0.88 + 0.24 * smoothNoise(x * 0.28, y * 0.035, seed);
      let col = mul3(mix3(mul3(base, 0.42), base, lit), grime);
      col = [col[0] + hi[0] * spec * 0.6, col[1] + hi[1] * spec * 0.6, col[2] + hi[2] * spec * 0.6];
      col = mul3(col, 1 - 0.52 * smooth(0.8, 1.0, Math.abs(u)));
      c.blend(x, y, col, cov);
    }
  }
}

/** Horizontal cylindrical pipe (same shading, transposed). */
function drawPipeH(c, yc, x0, x1, r, opts = {}) {
  const { base = [50, 82, 98], hi = [194, 226, 238], seed = 7 } = opts;
  const ya = Math.floor(yc - r - 2);
  const yb = Math.ceil(yc + r + 2);
  const xa = Math.max(0, Math.floor(x0));
  const xb = Math.min(c.width, Math.ceil(x1));
  for (let x = xa; x < xb; x += 1) {
    const uFade = smooth(x0, x0 + 2.5, x + 0.5) * smooth(x1, x1 - 2.5, x + 0.5);
    for (let y = ya; y <= yb; y += 1) {
      const u = (y + 0.5 - yc) / r;
      if (Math.abs(u) > 1.05) continue;
      const cov = clamp((1 - Math.abs(u)) * r + 0.5) * uFade;
      const lit = 0.3 + 0.7 * clamp(0.56 - u * 0.62) ** 1.2;
      const spec = Math.exp(-(((u + 0.42) / 0.15) ** 2));
      const grime = 0.88 + 0.24 * smoothNoise(x * 0.04, y * 0.3, seed);
      let col = mul3(mix3(mul3(base, 0.42), base, lit), grime);
      col = [col[0] + hi[0] * spec * 0.6, col[1] + hi[1] * spec * 0.6, col[2] + hi[2] * spec * 0.6];
      col = mul3(col, 1 - 0.52 * smooth(0.8, 1.0, Math.abs(u)));
      c.blend(x, y, col, cov);
    }
  }
}

/** Dark bolted pipe clamp band. */
function drawClampBand(c, xc, yc, halfW, halfH) {
  fillRR(c, xc - halfW, yc - halfH, xc + halfW, yc + halfH, 2, [14, 23, 32], 0.96);
  fillRect(c, xc - halfW + 2, yc - halfH, xc + halfW - 2, yc - halfH + 2, [94, 118, 136], 0.62);
  fillRect(c, xc - halfW + 2, yc + halfH - 2, xc + halfW - 2, yc + halfH, [4, 8, 12], 0.7);
  fillCircle(c, xc - halfW + 5, yc, 1.9, [8, 13, 18], 0.95);
  fillCircle(c, xc + halfW - 5, yc, 1.9, [8, 13, 18], 0.95);
  fillCircle(c, xc - halfW + 4.5, yc - 0.5, 0.8, [150, 172, 186], 0.7);
  fillCircle(c, xc + halfW - 5.5, yc - 0.5, 0.8, [150, 172, 186], 0.7);
}

/** Louvered wall vent with bevelled steel frame + horizontal slats. */
function drawVent(c, x0, y0, x1, y1, opts = {}) {
  const { frame = [64, 88, 106], dark = [9, 16, 23], alpha = 1, pitch = 9 } = opts;
  for (let y = Math.floor(y0 - 2); y <= Math.ceil(y1 + 2); y += 1) {
    for (let x = Math.floor(x0 - 2); x <= Math.ceil(x1 + 2); x += 1) {
      const d = rrSDF(x + 0.5, y + 0.5, x0, y0, x1, y1, 4);
      const cov = clamp(0.5 - d) * alpha;
      if (cov <= 0) continue;
      let col;
      if (d > -5.2) {
        const bevel = 1 - smooth(-5.2, -1.0, d);
        col = mix3([30, 46, 62], frame, bevel * 0.82);
        col = [col[0] + bevel * 26, col[1] + bevel * 30, col[2] + bevel * 34];
      } else {
        const rel = ((((y - y0 - 5) % pitch) + pitch) % pitch) / pitch;
        const k = rel < 0.3 ? lerp(0.3, 0.95, rel / 0.3) : lerp(0.95, 0.1, (rel - 0.3) / 0.7);
        const gx = 0.68 + 0.32 * smooth(x0, x1, x + 0.5);
        col = mix3(dark, [82, 106, 124], k * gx);
        col = mul3(col, 0.5 + 0.5 * smooth(-5, -15, d));
      }
      c.blend(x, y, col, cov);
    }
  }
  for (const [bx, by] of [[x0 + 9, y0 + 9], [x1 - 9, y0 + 9], [x0 + 9, y1 - 9], [x1 - 9, y1 - 9]]) {
    fillCircle(c, bx, by, 2.5, [8, 13, 18], 0.92);
    fillCircle(c, bx - 0.6, by - 0.6, 1.1, [150, 174, 188], 0.65);
  }
}

/** Caged warm bulkhead wall lamp (with additive bloom halo). */
function drawBulkhead(c, cx, cy, size = 10, glowStrength = 0.45) {
  addGlow(c, cx, cy, size * 5.2, [255, 168, 72], glowStrength);
  addGlow(c, cx, cy, size * 2.0, [255, 222, 158], glowStrength * 0.9);
  fillCircle(c, cx, cy, size + 3.6, [9, 16, 22], 0.96);
  ring(c, cx, cy, size + 2.6, 2.6, [96, 110, 120], { alpha: 0.96 });
  fillCircle(c, cx, cy, size, [255, 206, 122], 1);
  fillCircle(c, cx, cy, size * 0.62, [255, 244, 214], 1);
  line(c, cx - size, cy, cx + size, cy, 1.5, [22, 30, 36], { alpha: 0.85 });
  line(c, cx, cy - size, cx, cy + size, 1.5, [22, 30, 36], { alpha: 0.85 });
  line(c, cx - size * 0.7, cy - size * 0.7, cx + size * 0.7, cy + size * 0.7, 1.3, [22, 30, 36], { alpha: 0.7 });
  line(c, cx - size * 0.7, cy + size * 0.7, cx + size * 0.7, cy - size * 0.7, 1.3, [22, 30, 36], { alpha: 0.7 });
}

/** Red/orange valve handwheel. */
function drawValve(c, cx, cy, r) {
  addGlow(c, cx, cy, r * 1.9, [255, 128, 64], 0.16);
  ring(c, cx, cy, r, 3.2, [208, 86, 46], { alpha: 1 });
  ring(c, cx, cy, r * 0.62, 2.2, [182, 72, 38], { alpha: 1 });
  for (let i = 0; i < 4; i += 1) {
    const a = (i * Math.PI) / 2 + Math.PI / 4;
    line(c, cx, cy, cx + Math.cos(a) * r, cy + Math.sin(a) * r, 2.6, [200, 82, 44], { alpha: 1 });
  }
  fillCircle(c, cx, cy, r * 0.24, [234, 146, 92], 1);
  fillCircle(c, cx, cy, r * 0.13, [38, 26, 20], 1);
  ring(c, cx, cy, r - 0.5, 1.0, [255, 178, 128], { alpha: 0.5 });
}

/** Worn yellow/black diagonal hazard band painted onto the current canvas. */
function hazardBand(c, x0, y0, x1, y1, opts = {}) {
  const { period = 30, seed = 3, strength = 0.9, yellow = [220, 178, 44], black = [13, 15, 16] } = opts;
  const xa = Math.max(0, Math.floor(x0));
  const xb = Math.min(c.width - 1, Math.ceil(x1) - 1);
  const ya = Math.max(0, Math.floor(y0));
  const yb = Math.min(c.height - 1, Math.ceil(y1) - 1);
  for (let y = ya; y <= yb; y += 1) {
    for (let x = xa; x <= xb; x += 1) {
      const q = (((x + y) / period) % 1 + 1) % 1;
      const dq = Math.min(q, Math.abs(q - 0.5), 1 - q) * period / Math.SQRT2;
      const m = clamp(dq + 0.5);
      const isYellow = q < 0.5 ? m : 1 - m;
      let col = mix3(black, yellow, isYellow);
      const grad = 1.08 - 0.26 * ((y - y0) / Math.max(1, y1 - y0));
      const n = fbm(x * 0.035 + seed, y * 0.07 + seed * 2.1, seed, 3);
      const scuff = hash2(x >> 1, y, seed + 9);
      const wear = clamp(0.5 + 0.5 * n + 0.24 * (scuff - 0.5), 0.1, 1);
      col = mul3(col, grad * (0.8 + 0.3 * n));
      c.blend(x, y, col, clamp(strength * wear));
      if (scuff > 0.985) c.blend(x, y, [150, 148, 132], 0.2);
    }
  }
}

// ---------------------------------------------------------------------------
// 2) BACK WALL 1280x640 鈥?image top = up, u = world x
//    Dark blue steel cladding, 5-bay tall factory window band on the centre/
//    right, framed "NORTH BOOSTER PUMP HALL" fascia sign, left service zone
//    (pipes, valve, vent, cable tray), wall lamps, hazard plinth and dark floor
//    junction (bottom ~15%).
// ---------------------------------------------------------------------------
function buildBackWall() {
  const W = 1280;
  const H = 640;
  const c = new Canvas(W, H, [0, 0, 0]);
  const winMask = new Float32Array(W * H);
  const winX0 = 438;
  const winX1 = 1104;
  const winY0 = 132;
  const winY1 = 424;
  const bayN = 5;
  const bayGap = 12;
  const bayW = (winX1 - winX0 - (bayN - 1) * bayGap) / bayN;
  const bays = [];
  for (let i = 0; i < bayN; i += 1) {
    const x0 = winX0 + i * (bayW + bayGap);
    bays.push({ x0, x1: x0 + bayW, i });
  }
  const HEADER_Y = 120;
  const PLINTH_Y = 500;
  const SKIRT_Y = 534;
  const FLOOR_Y = 542;
  const seamYs = [208, 290, 372, 452];
  const fr = 5;
  const mw = 4;
  const paneW = (bayW - 2 * fr - 2 * mw) / 3;
  const paneH = (winY1 - winY0 - 2 * fr - 3 * mw) / 4;

  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const px = x + 0.5;
      const py = y + 0.5;
      let col;
      if (y < 30) {
        // dark ceiling shadow with a truss silhouette + hanging cable
        const truss = 0.5 + 0.5 * Math.cos(((x - 90) * TAU) / 172);
        const b = 0.3 + 0.42 * truss + 0.28 * (y / 30);
        col = [5 + 6 * b, 10 + 9 * b, 15 + 11 * b];
        const cab = Math.exp(-(((x - 620 - 18 * Math.sin(y * 0.09)) / 2.2) ** 2));
        col = [col[0] + cab * 8, col[1] + cab * 12, col[2] + cab * 15];
      } else if (y < HEADER_Y) {
        // dark header fascia behind the sign
        const brushed = 0.5 + 0.5 * smoothNoise(x * 0.014, y * 0.22, 7);
        const grime = fbm(x * 0.006, y * 0.013 + 3.2, 17, 3);
        const b = 0.18 + 0.28 * brushed + 0.3 * grime + 0.12 * ((y - 30) / 90);
        col = mix3([7, 14, 22], [28, 43, 57], clamp(b));
        const sx = ((x - 32) % 214 + 214) % 214;
        if (sx < 2) col = mul3(col, 0.52);
        else if (sx < 4) col = [col[0] + 13, col[1] + 17, col[2] + 21];
        if (y < 33) col = mix3(col, [76, 98, 116], ((33 - y) / 3) * 0.75);
        if (y > 115) col = mix3(col, [66, 88, 106], ((y - 115) / 5) * 0.65);
      } else if (y < PLINTH_Y) {
        // ---- corrugated / panelled steel cladding ----
        const rib = 0.5 + 0.5 * Math.cos(((x + 2.5 * Math.sin(y * 0.012)) * TAU) / 13);
        const ribShade = Math.pow(rib, 1.35);
        const grime = fbm(x * 0.0055 + 1.3, y * 0.0028 + 5.3, 21, 3);
        const vert = 0.5 + 0.5 * smoothNoise(x * 0.06, y * 0.008, 27);
        const b = 0.2 + 0.34 * ribShade + 0.2 * (grime - 0.5) + 0.12 * smooth(120, 500, y) + 0.08 * (vert - 0.5);
        col = mix3([9, 18, 27], [50, 73, 93], clamp(b));
        for (const sy of seamYs) {
          const d = Math.abs(py - sy);
          if (d < 2.6) col = mul3(col, 0.46 + 0.5 * (d / 2.6));
          else if (d < 4.4) col = [col[0] + 5, col[1] + 7, col[2] + 9];
        }

        // ---- window band (5 bays, 3x4 panes each, dark steel mullions) ----
        if (px > winX0 - 9 && px < winX1 + 9 && py > winY0 - 9 && py < winY1 + 9) {
          if (px < winX0 || px > winX1 || py < winY0 || py > winY1) {
            // outer reveal / frame
            const dEdge = Math.min(
              Math.abs(px - winX0), Math.abs(px - winX1),
              Math.abs(py - winY0), Math.abs(py - winY1),
            );
            const kk = 1 - smooth(0, 5, dEdge);
            col = mix3([16, 28, 38], [86, 114, 134], kk * 0.85);
          } else {
            let bay = null;
            for (const b2 of bays) {
              if (px >= b2.x0 && px <= b2.x1) { bay = b2; break; }
            }
            if (!bay) {
              // thick mullion column between bays
              const nextBay = bays.find((b2) => px < b2.x0);
              const prevBay = bays.filter((b2) => b2.x1 < px).pop();
              const dd = nextBay ? nextBay.x0 - px : px - prevBay.x1;
              const kk = Math.sin(clamp(dd / bayGap) * Math.PI);
              col = mix3([17, 29, 40], [98, 128, 148], 0.24 + 0.72 * kk);
            } else {
              const lx = px - bay.x0;
              const ly = py - winY0;
              const bh = winY1 - winY0;
              if (lx < fr || lx > bayW - fr || ly < fr || ly > bh - fr) {
                // bay frame; brighter lip on the pane side
                const dPane = Math.min(lx - fr, bayW - fr - lx, ly - fr, bh - fr - ly);
                const kk = 1 - smooth(-1, 3, dPane);
                col = mix3([15, 26, 36], [70, 98, 118], 0.3 + 0.6 * kk);
              } else {
                const cx = (lx - fr) / (paneW + mw);
                const ci = Math.min(2, Math.floor(cx));
                const fxx = (lx - fr) - ci * (paneW + mw);
                const cyv = (ly - fr) / (paneH + mw);
                const ri = Math.min(3, Math.floor(cyv));
                const fyy = (ly - fr) - ri * (paneH + mw);
                if (fxx > paneW) {
                  // vertical mullion (rounded steel bar)
                  const kk = Math.sin(clamp(fxx - paneW, 0, mw) / mw * Math.PI);
                  col = mix3([20, 33, 44], [92, 122, 142], 0.25 + 0.7 * kk);
                } else if (fyy > paneH) {
                  // horizontal transom
                  const kk = Math.sin(clamp(fyy - paneH, 0, mw) / mw * Math.PI);
                  col = mix3([18, 31, 42], [84, 114, 134], 0.25 + 0.72 * kk);
                } else {
                  // ---- glowing daylight pane ----
                  const pxIn = fxx;
                  const pyIn = fyy;
                  const pv = hash2(ci + bay.i * 5, ri, 51);
                  const haze = fbm(px * 0.014 + bay.i * 2.3, py * 0.022, 33, 3);
                  const cloud = fbm((px + py * 0.55) * 0.012 + bay.i * 4.1, (py - px * 0.25) * 0.014, 39, 3);
                  const vAll = py / winY1;
                  let g = 0.68 + 0.22 * (1 - vAll) + 0.13 * (pv - 0.5) + 0.34 * (haze - 0.5) + 0.26 * (cloud - 0.5);
                  const gl = Math.exp(-(((px * 0.55 + py - (winY0 + 150 + bay.i * 46)) / 26) ** 2)) * 0.16;
                  g = clamp(g + gl, 0.12, 1.0);
                  let pc = mix3([70, 110, 148], [233, 248, 255], g);
                  const relY = py / winY1;
                  // outside walkway / storm-rail silhouette across the lower panes
                  if (relY > 0.735 && relY < 0.752 && px > winX0 && px < winX1) pc = mul3(pc, 0.5);
                  for (const b2 of bays) {
                    const postX = (b2.x0 + b2.x1) * 0.5;
                    if (Math.abs(px - postX) < 2.0 && relY > 0.55) pc = mul3(pc, 0.55);
                  }
                  // dust / depth near the frame
                  const ex = Math.min(pxIn, paneW - pxIn, pyIn, paneH - pyIn);
                  if (ex < 2.2) pc = mul3(pc, 0.66 + 0.34 * (ex / 2.2));
                  pc = mul3(pc, 0.8 + 0.2 * smooth(winY0, winY0 + 56, py));
                  col = pc;
                  winMask[y * W + x] = clamp((g - 0.25) / 0.75);
                }
              }
            }
          }
        }
      } else if (y < SKIRT_Y) {
        // plinth band below the wall (hazard strip painted on top later)
        const brushed = 0.5 + 0.5 * smoothNoise(x * 0.018, y * 0.3, 11);
        const b = 0.24 + 0.28 * brushed + 0.14 * smooth(PLINTH_Y, SKIRT_Y, y);
        col = mix3([8, 15, 22], [31, 47, 61], b);
        if (y < PLINTH_Y + 3) col = mix3(col, [76, 100, 118], ((PLINTH_Y + 3 - y) / 3) * 0.6);
        const sx = x % 160;
        if (sx < 2) col = mul3(col, 0.6);
      } else if (y < FLOOR_Y) {
        // skirting lip
        const t = (y - SKIRT_Y) / (FLOOR_Y - SKIRT_Y);
        col = mix3([46, 64, 80], [9, 15, 21], t);
      } else {
        // dark floor junction with soft window / lamp reflections
        const ft = (py - FLOOR_Y) / (H - FLOOR_Y);
        const r = Math.pow(1 - ft, 1.6);
        let fc = [4 + 2 * (1 - ft), 8 + 4 * (1 - ft), 12 + 6 * (1 - ft)];
        let ref = 0;
        for (const b2 of bays) {
          const cx = (b2.x0 + b2.x1) / 2;
          ref += Math.exp(-(((px - cx) / (bayW * 0.52)) ** 2));
        }
        fc = [fc[0] + ref * r * 44, fc[1] + ref * r * 88, fc[2] + ref * r * 116];
        const w1 = Math.exp(-(((px - 368) / 34) ** 2)) * 0.8;
        const w2 = Math.exp(-(((px - 1206) / 30) ** 2)) * 0.7;
        fc = [fc[0] + (w1 + w2) * r * 92, fc[1] + (w1 + w2) * r * 56, fc[2] + (w1 + w2) * r * 24];
        const sheen = 0.5 + 0.5 * Math.sin(ft * 38 + px * 0.02);
        fc = mul3(fc, 0.86 + 0.18 * sheen * (1 - ft));
        col = fc;
      }
      const ai = (y * W + x) * 3;
      c.data[ai] = clampByte(col[0]);
      c.data[ai + 1] = clampByte(col[1]);
      c.data[ai + 2] = clampByte(col[2]);
    }
  }

  // ---- atmospheric bloom from the window mask ----
  const wb1 = blurField(winMask, W, H, 6, 2);
  const wb2 = blurField(winMask, W, H, 24, 2);
  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const k = y * W + x;
      addPx(c, x, y, [44, 104, 146], wb1[k] * 0.95);
      addPx(c, x, y, [25, 56, 82], wb2[k] * 1.5);
    }
  }

  // ---- sill + horizontal girt beam under the windows ----
  fillRect(c, winX0 - 12, winY1, winX1 + 12, winY1 + 7, [20, 33, 45], 0.96);
  fillRect(c, winX0 - 12, winY1, winX1 + 12, winY1 + 2, [106, 134, 154], 0.7);
  fillRect(c, winX0 - 12, winY1 + 6, winX1 + 12, winY1 + 8, [4, 8, 12], 0.8);
  fillRect(c, 56, 438, 1244, 454, [24, 38, 52], 0.97);
  fillRect(c, 56, 438, 1244, 440, [102, 130, 150], 0.78);
  fillRect(c, 56, 452, 1244, 454, [5, 9, 13], 0.85);
  for (let x = 82; x < 1238; x += 62) {
    fillCircle(c, x, 446, 2.8, [8, 13, 18], 0.95);
    fillCircle(c, x - 0.6, 445.4, 1.2, [140, 162, 176], 0.6);
  }
  // second narrow stringer above the plinth
  fillRect(c, 56, 482, 404, 492, [20, 32, 44], 0.95);
  fillRect(c, 56, 482, 404, 484, [82, 106, 124], 0.62);
  fillRect(c, 1148, 482, 1244, 492, [20, 32, 44], 0.95);
  fillRect(c, 1148, 482, 1244, 484, [82, 106, 124], 0.62);

  // ---- worn hazard band along the plinth ----
  hazardBand(c, 62, 508, 1246, 524, { period: 30, seed: 9, strength: 0.88 });

  // ---- under-window louver vents ----
  drawVent(c, 646, 464, 800, 494);
  drawVent(c, 916, 464, 1068, 494);

  // ---- left service zone: tray, pipes, valve, vent, junction box ----
  // cable tray
  fillRect(c, 66, 150, 402, 176, [9, 16, 23], 0.9);
  for (let x = 72; x < 400; x += 20) {
    fillRect(c, x, 152, x + 5, 174, [32, 48, 62], 0.95);
    fillRect(c, x, 152, x + 5, 154, [92, 114, 130], 0.55);
  }
  // cables
  const cableSpecs = [[0, 158, 2.8, [52, 126, 130]], [1, 163, 2.4, [124, 92, 48]], [2, 167, 2.6, [50, 68, 90]], [3, 171, 2.3, [36, 104, 94]]];
  for (const [k, yb, rad, cc] of cableSpecs) {
    for (let sx = 68; sx < 400; sx += 12) {
      const yy0 = yb + Math.sin(sx * 0.045 + k * 1.7) * 1.8;
      const yy1 = yb + Math.sin((sx + 12) * 0.045 + k * 1.7) * 1.8;
      line(c, sx, yy0, sx + 13, yy1, rad, cc, { alpha: 0.92 });
      line(c, sx, yy0 - 0.8, sx + 13, yy1 - 0.8, rad * 0.34, [196, 220, 228], { alpha: 0.28 });
    }
  }
  fillRect(c, 66, 144, 402, 148, [72, 94, 112], 0.95);
  fillRect(c, 66, 144, 402, 145.5, [150, 174, 190], 0.6);
  fillRect(c, 66, 176, 402, 180, [44, 62, 78], 0.95);
  for (const bx of [78, 232, 396]) {
    fillRect(c, bx - 3, 140, bx + 3, 184, [20, 32, 42], 0.96);
    fillCircle(c, bx, 148, 2.2, [10, 15, 21], 0.9);
    fillCircle(c, bx, 176, 2.2, [10, 15, 21], 0.9);
  }

  // vertical pipes (left)
  drawPipeV(c, 86, 128, 534, 9.2, { base: [46, 84, 96], hi: [176, 218, 226], seed: 3 });
  drawPipeV(c, 105, 128, 534, 7.2, { base: [52, 74, 98], hi: [178, 208, 230], seed: 5 });
  for (const cy of [196, 302, 408, 500]) drawClampBand(c, 96, cy, 30, 6);

  // light-duty horizontal pipe + red valve wheel
  drawPipeH(c, 404, 66, 404, 8.8, { base: [50, 76, 94], hi: [174, 204, 222], seed: 7 });
  for (const cx of [182, 318, 388]) drawClampBand(c, cx, 404, 7, 13);
  drawValve(c, 258, 404, 15);
  fillCircle(c, 88, 404, 11.5, [24, 36, 48], 0.98);
  fillCircle(c, 88, 404, 7.5, [50, 72, 88], 0.9);

  // big louvered intake vent on the left wall
  drawVent(c, 150, 204, 302, 306);
  // junction box + conduit
  fillRR(c, 326, 196, 388, 252, 4, [20, 31, 42], 0.97);
  strokeRR(c, 326, 196, 388, 252, 4, 2.2, [92, 118, 136], 0.85);
  fillRect(c, 334, 204, 380, 222, [8, 15, 21], 0.96);
  fillCircle(c, 342, 213, 2.6, [104, 244, 176], 0.95);
  fillCircle(c, 342, 213, 4.6, [80, 230, 170], 0.16);
  fillRect(c, 350, 216, 374, 218, [80, 150, 166], 0.6);
  fillRect(c, 334, 228, 356, 230, [80, 112, 128], 0.5);
  fillRect(c, 334, 236, 368, 238, [80, 112, 128], 0.4);
  fillCircle(c, 381, 244, 2.6, [12, 18, 24], 0.95);
  fillRect(c, 353, 252, 361, 534, [24, 36, 46], 0.96);
  fillRect(c, 353, 252, 355.5, 534, [86, 110, 126], 0.5);
  for (const cy of [300, 400, 490]) fillRect(c, 349, cy, 365, cy + 7, [14, 22, 30], 0.96);

  // ---- right service zone: riser pipe, conduit, vent ----
  drawPipeV(c, 1168, 132, 534, 8.6, { base: [48, 80, 96], hi: [176, 214, 226], seed: 11 });
  for (const cy of [226, 352, 476]) drawClampBand(c, 1168, cy, 17, 6);
  fillRect(c, 1148, 330, 1240, 337, [24, 36, 47], 0.95);
  fillRect(c, 1148, 330, 1240, 331.5, [88, 112, 130], 0.55);
  drawVent(c, 1182, 400, 1240, 470);
  fillRect(c, 1240, 132, 1246, 534, [10, 18, 25], 0.7);

  // ---- structural columns (drawn over cladding + window jambs) ----
  drawSteelColumn(c, 40, 20, 26, 544, { rimSide: 1, rimStrength: 0.3 });
  drawSteelColumn(c, 420, 16, 30, 542, { rimSide: 1, rimStrength: 0.5, boltStep: 52 });
  drawSteelColumn(c, 1122, 17, 30, 542, { rimSide: -1, rimStrength: 0.5, boltStep: 52 });
  drawSteelColumn(c, 1258, 16, 26, 544, { rimSide: -1, rimStrength: 0.3 });
  // column base plates
  for (const [cx_, hw] of [[40, 26], [420, 22], [1122, 23], [1258, 22]]) {
    fillRR(c, cx_ - hw, 524, cx_ + hw, 542, 2, [17, 27, 37], 0.96);
    fillRect(c, cx_ - hw + 3, 525, cx_ + hw - 3, 527, [90, 112, 130], 0.6);
    fillCircle(c, cx_ - hw + 7, 534, 2.2, [7, 12, 17], 0.95);
    fillCircle(c, cx_ + hw - 7, 534, 2.2, [7, 12, 17], 0.95);
  }

  // ---- warm wall lamps ----
  drawBulkhead(c, 368, 172, 10, 0.5);
  drawBulkhead(c, 1210, 250, 10, 0.48);
  drawBulkhead(c, 64, 452, 8, 0.3);

  // ---- fascia sign ----
  // hex "NX" badge on the left of the header
  const lx = 116;
  const ly = 76;
  const lr = 27;
  for (let i = 0; i < 6; i += 1) {
    const a0 = ((-90 + i * 60) * Math.PI) / 180;
    const a1 = ((-90 + (i + 1) * 60) * Math.PI) / 180;
    line(c, lx + Math.cos(a0) * lr, ly + Math.sin(a0) * lr, lx + Math.cos(a1) * lr, ly + Math.sin(a1) * lr, 2.6, [118, 232, 250], { alpha: 0.95, glow: 4 });
  }
  ring(c, lx, ly, lr - 6, 1.4, [255, 190, 70], { alpha: 0.75 });
  drawTextC(c, 'NX', lx, ly - 10, 2.4, [255, 226, 150], { align: 'center', tracking: 1.5, glow: 0.4, glowCol: [255, 170, 60], glowRadius: 4 });

  const signY = 42;
  drawTextC(c, 'NORTH BOOSTER PUMP HALL', 640, signY, 6, [255, 247, 216], {
    align: 'center', tracking: 1.5, gradient: [255, 208, 126],
    glow: 0.5, glowCol: [255, 170, 66], glowRadius: 7, shadow: 0.65,
  });
  // soft amber aura under the sign lettering
  {
    const m = getMask('NORTH BOOSTER PUMP HALL', 6, 1.5);
    const bl = blurCached(m, 16);
    const cw = m.w - 2 * MASK_PAD;
    const px0 = Math.round(640 - cw / 2) - MASK_PAD;
    const py0 = Math.round(signY) - MASK_PAD;
    for (let j = 0; j < m.h; j += 1) {
      for (let i = 0; i < m.w; i += 1) addPx(c, px0 + i, py0 + j, [255, 156, 56], bl[j * m.w + i] * 0.42);
    }
  }
  drawTextC(c, 'NX WATER  /  PUMP HALL 01', 640, 93, 2, [255, 224, 152], {
    align: 'center', tracking: 1.5, glow: 0.32, glowCol: [255, 170, 66], glowRadius: 4,
  });
  // accent lines flanking the sub-sign
  line(c, 300, 100, 474, 100, 2, [255, 190, 78], { alpha: 0.62 });
  line(c, 806, 100, 980, 100, 2, [255, 190, 78], { alpha: 0.62 });
  fillCircle(c, 292, 100, 2.6, [255, 208, 110], 0.85);
  fillCircle(c, 988, 100, 2.6, [255, 208, 110], 0.85);
  // header bolts
  for (let x = 80; x < 1210; x += 94) {
    fillCircle(c, x, 37, 2.4, [104, 130, 146], 0.55);
    fillCircle(c, x, 112, 2.4, [104, 130, 146], 0.55);
  }

  // ---- final atmosphere: vignette + subtle grain ----
  vignetteGrain(c, 0, 24, W, H, 0.3, 2.4, 7);

  return { 'hall_backwall.png': c.png() };
}

// ---------------------------------------------------------------------------
// 3) LEFT WALL 1024x512 鈥?also reused (mirrored) for the right wall, so it
//    carries no text. A row of tall windows recedes in perspective toward the
//    back, with structural columns, a mezzanine railing hint, a sloped pipe
//    run, warm bulkhead lamps and the same dark floor junction.
// ---------------------------------------------------------------------------
function buildLeftWall() {
  const W = 1024;
  const H = 512;
  const c = new Canvas(W, H, [0, 0, 0]);
  const winMask = new Float32Array(W * H);
  const edgeY = (y0, x) => y0 + (280 - y0) * 0.28 * (x / W);
  const bays = [
    { x0: 62, x1: 262 },
    { x0: 300, x1: 466 },
    { x0: 496, x1: 626 },
    { x0: 650, x1: 748 },
    { x0: 770, x1: 842 },
    { x0: 860, x1: 912 },
    { x0: 928, x1: 966 },
  ];
  bays.forEach((b, i) => { b.i = i; });

  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const px = x + 0.5;
      const py = y + 0.5;
      const yBeamT = edgeY(42, px);
      const yBeamB = edgeY(58, px);
      const yFloor = edgeY(432, px);
      let col;
      if (py < yBeamT) {
        // dark ceiling wedge with diagonal truss shadows
        const diag = 0.5 + 0.5 * Math.cos(((x + y * 1.7) * TAU) / 246);
        const cb = 0.3 + 0.36 * diag + 0.34 * (py / Math.max(1, yBeamT));
        col = [6 + 6 * cb, 11 + 9 * cb, 16 + 11 * cb];
      } else if (py < yBeamB) {
        // sloped top I-beam
        const bt = (py - yBeamT) / Math.max(1, yBeamB - yBeamT);
        const b2 = 0.36 + 0.48 * Math.sin(bt * Math.PI) + 0.14 * smoothNoise(x * 0.03, y * 0.2, 83);
        col = mix3([14, 24, 34], [76, 98, 116], clamp(b2));
        if (bt < 0.16) col = mix3(col, [132, 156, 172], 0.55);
        if (bt > 0.86) col = mul3(col, 0.48);
      } else if (py < yFloor - 14) {
        // cladding: ribs compress toward the vanishing point on the right
        const t = x / W;
        const rib = 0.5 + 0.5 * Math.cos(TAU * 25 * (1 / (1 - 0.55 * t)));
        const ribShade = Math.pow(rib, 1.35);
        const grime = fbm(x * 0.0055 + 4.0, y * 0.004 + 8.0, 61, 3);
        const vert = 0.5 + 0.5 * smoothNoise(x * 0.05, y * 0.01, 67);
        const b = 0.2 + 0.34 * ribShade + 0.2 * (grime - 0.5) + 0.12 * smooth(yBeamB, yFloor, py) + 0.08 * (vert - 0.5);
        col = mix3([9, 18, 27], [48, 71, 91], clamp(b));
        for (const sy0 of [150, 250, 342]) {
          const d = Math.abs(py - edgeY(sy0, px));
          if (d < 2.2) col = mul3(col, 0.46 + 0.5 * (d / 2.2));
          else if (d < 3.8) col = [col[0] + 5, col[1] + 7, col[2] + 9];
        }

        // ---- receding window bays ----
        let bay = null;
        for (const b2 of bays) {
          if (px >= b2.x0 && px <= b2.x1) { bay = b2; break; }
        }
        if (bay) {
          const bw = bay.x1 - bay.x0;
          const yTop = edgeY(66, px);
          const yBot = edgeY(420, px);
          const bh = yBot - yTop;
          const lx = px - bay.x0;
          const ly = py - yTop;
          if (py > yTop - 8 && py < yBot + 8 && (py < yTop || py > yBot || lx < 4 || lx > bw - 4)) {
            const dEdge = Math.min(Math.abs(px - bay.x0), Math.abs(px - bay.x1), Math.abs(py - yTop), Math.abs(py - yBot));
            const kk = 1 - smooth(0, 6, dEdge);
            col = mix3([15, 26, 36], [84, 112, 132], 0.24 + 0.62 * kk);
          } else if (py > yTop && py < yBot && lx >= 4 && lx <= bw - 4) {
            const fw = bw > 120 ? 5 : bw > 60 ? 4 : 3;
            const mw = bw > 100 ? 4 : bw > 50 ? 3 : 2;
            const cols = bw > 150 ? 4 : bw > 70 ? 3 : 2;
            const rows = bw > 150 ? 4 : 3;
            const pw = (bw - 2 * fw - (cols - 1) * mw) / cols;
            const ph = (bh - 2 * fw - (rows - 1) * mw) / rows;
            const lxx = lx - fw;
            const lyy = ly - fw;
            if (lxx < 0 || lyy < 0 || lxx > bw - 2 * fw || lyy > bh - 2 * fw) {
              // bay frame
              const dPane = Math.min(lxx, bw - 2 * fw - lxx, lyy, bh - 2 * fw - lyy);
              const kk = 1 - smooth(-1, 3, dPane);
              col = mix3([15, 26, 36], [72, 100, 120], 0.3 + 0.6 * kk);
            } else {
              const ci = Math.min(cols - 1, Math.floor(lxx / (pw + mw)));
              const fx = lxx - ci * (pw + mw);
              const ri = Math.min(rows - 1, Math.floor(lyy / (ph + mw)));
              const fy = lyy - ri * (ph + mw);
              if (fx > pw) {
                const kk = Math.sin(clamp(fx - pw, 0, mw) / mw * Math.PI);
                col = mix3([20, 33, 44], [92, 122, 142], 0.25 + 0.7 * kk);
              } else if (fy > ph) {
                const kk = Math.sin(clamp(fy - ph, 0, mw) / mw * Math.PI);
                col = mix3([18, 31, 42], [84, 114, 134], 0.25 + 0.72 * kk);
              } else {
                const pv = hash2(ci + bay.i * 7, ri, 59);
                const haze = fbm(px * 0.016 + bay.i * 2.3, py * 0.024, 73, 3);
                const cloud = fbm((px + py * 0.55) * 0.013 + bay.i * 3.7, (py - px * 0.25) * 0.015, 79, 3);
                const vAll = (py - edgeY(66, bay.x0)) / (edgeY(420, bay.x0) - edgeY(66, bay.x0));
                let g = 0.68 + 0.2 * (1 - clamp(vAll, 0, 1)) + 0.13 * (pv - 0.5) + 0.34 * (haze - 0.5) + 0.26 * (cloud - 0.5);
                g = clamp(g, 0.1, 1.0);
                let pc = mix3([68, 108, 146], [233, 248, 255], g);
                if (vAll > 0.74 && vAll < 0.76) pc = mul3(pc, 0.55);
                if (vAll > 0.9) pc = mix3(pc, [74, 104, 134], 0.35);
                const ex = Math.min(fx, pw - fx, fy, ph - fy);
                if (ex < 1.8) pc = mul3(pc, 0.68 + 0.32 * (ex / 1.8));
                pc = mul3(pc, 0.8 + 0.2 * smooth(0, 50, ly));
                col = pc;
                winMask[y * W + x] = clamp((g - 0.25) / 0.75);
              }
            }
          }
        }
      } else if (py < yFloor) {
        // skirting strip
        const t2 = (py - (yFloor - 14)) / 14;
        col = mix3([42, 58, 74], [8, 13, 19], t2);
      } else {
        // dark floor with window + lamp reflections
        const ft = (py - yFloor) / Math.max(1, H - yFloor);
        const r = Math.pow(1 - ft, 1.5);
        let fc = [4 + 2 * (1 - ft), 8 + 4 * (1 - ft), 12 + 6 * (1 - ft)];
        let ref = 0;
        for (const b of bays) {
          const cx = (b.x0 + b.x1) / 2;
          const w = (b.x1 - b.x0) * 0.54;
          ref += Math.exp(-(((px - cx) / w) ** 2));
        }
        fc = [fc[0] + ref * r * 38, fc[1] + ref * r * 78, fc[2] + ref * r * 104];
        const ww = Math.exp(-(((px - 282) / 42) ** 2)) * 0.8 + Math.exp(-(((px - 636) / 34) ** 2)) * 0.7;
        fc = [fc[0] + ww * r * 92, fc[1] + ww * r * 56, fc[2] + ww * r * 22];
        const sheen = 0.5 + 0.5 * Math.sin(ft * 30 + px * 0.025);
        fc = mul3(fc, 0.86 + 0.18 * sheen * (1 - ft));
        col = fc;
      }
      const ai = (y * W + x) * 3;
      c.data[ai] = clampByte(col[0]);
      c.data[ai + 1] = clampByte(col[1]);
      c.data[ai + 2] = clampByte(col[2]);
    }
  }

  // ---- window bloom ----
  const wb1 = blurField(winMask, W, H, 5, 2);
  const wb2 = blurField(winMask, W, H, 20, 2);
  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const k = y * W + x;
      addPx(c, x, y, [40, 96, 136], wb1[k] * 0.9);
      addPx(c, x, y, [22, 52, 76], wb2[k] * 1.5);
    }
  }

  // ---- top beam rivets ----
  for (let x = 18; x < 1016; x += 44) {
    const yy = (edgeY(42, x) + edgeY(58, x)) / 2;
    const rr = lerp(2.6, 1.1, x / W);
    fillCircle(c, x, yy, rr, [9, 15, 21], 0.9);
    fillCircle(c, x - 0.5, yy - 0.5, rr * 0.42, [140, 162, 176], 0.55);
  }

  // ---- sloped horizontal pipe run along the wall ----
  for (let x = 0; x <= 1008; x += 1) {
    const yc = edgeY(316, x);
    const r = lerp(11.5, 4.4, x / W);
    const ya = Math.floor(yc - r - 2);
    const yb = Math.ceil(yc + r + 2);
    for (let y = ya; y <= yb; y += 1) {
      const u = (y + 0.5 - yc) / r;
      if (Math.abs(u) > 1.05) continue;
      const cov = clamp((1 - Math.abs(u)) * r + 0.5);
      const lit = 0.3 + 0.7 * clamp(0.56 - u * 0.62) ** 1.2;
      const spec = Math.exp(-(((u + 0.42) / 0.15) ** 2));
      const grime = 0.88 + 0.24 * smoothNoise(x * 0.05, y * 0.3, 91);
      let pc = mul3(mix3([22, 39, 50], [56, 86, 102], lit), grime);
      pc = [pc[0] + 186 * spec * 0.55, pc[1] + 216 * spec * 0.55, pc[2] + 228 * spec * 0.55];
      pc = mul3(pc, 1 - 0.5 * smooth(0.8, 1.0, Math.abs(u)));
      c.blend(x, y, pc, cov);
    }
  }
  for (const cx of [130, 312, 480, 642, 780, 890]) {
    const kk = cx / W;
    drawClampBand(c, cx, edgeY(316, cx), lerp(9, 4.5, kk), lerp(8.5, 4.6, kk));
  }
  drawValve(c, 548, edgeY(316, 548), 15);

  // ---- far-end vertical riser pipes (right edge of the image) ----
  drawPipeV(c, 997, 128, edgeY(440, 997), 7.5, { base: [46, 80, 96], hi: [176, 214, 226], seed: 21 });
  drawPipeV(c, 1010, 128, edgeY(440, 1010), 5.6, { base: [50, 72, 96], hi: [178, 208, 230], seed: 23 });
  for (const cy of [206, 300, 376]) drawClampBand(c, 1003, cy, 19, lerp(5.5, 3.6, cy / H));

  // ---- perspective steel columns between / beside the window bays ----
  const cols = [
    [38, 18, 46], [282, 13, 46], [484, 10, 44], [636, 7.5, 42],
    [752, 5.5, 0], [850, 4.2, 0], [921, 3.2, 0], [972, 2.2, 0],
  ];
  for (const [xc, hw, boltStep] of cols) {
    drawSteelColumn(c, xc, hw, edgeY(24, xc), edgeY(438, xc), {
      rimSide: 1, rimStrength: 0.48, boltStep, baseA: [12, 22, 32], baseB: [50, 72, 92],
    });
    // base plate
    const yb = edgeY(438, xc);
    fillRR(c, xc - hw - 3, yb - 8, xc + hw + 3, yb + 2, 1.5, [18, 28, 38], 0.95);
    fillRect(c, xc - hw - 1, yb - 7, xc + hw + 1, yb - 5.5, [94, 116, 134], 0.55);
  }

  // ---- warm bulkhead lamps on the columns ----
  drawBulkhead(c, 282, edgeY(148, 282), 10, 0.46);
  drawBulkhead(c, 636, edgeY(150, 636), 8.5, 0.42);
  drawBulkhead(c, 921, edgeY(154, 921), 5.6, 0.3);

  // ---- mezzanine railing hint following the perspective ----
  // toe board shadow along the floor line
  for (let x = 0; x < 962; x += 1) {
    const yf = edgeY(432, x);
    for (let y = Math.floor(yf - 9); y < Math.floor(yf); y += 1) {
      c.blend(x, y, [25, 38, 52], 0.78);
      if (y === Math.floor(yf - 9)) c.blend(x, y, [88, 110, 128], 0.4);
    }
  }
  // top rail + mid rail as tapered polylines
  const railSpecs = [[338, 5.4, 2.4, [112, 140, 160]], [382, 3.2, 1.5, [80, 106, 126]]];
  for (const [ry, wNear, wFar, hiCol] of railSpecs) {
    let prev = null;
    for (let x = 0; x <= 962; x += 10) {
      const xx = Math.min(962, x);
      const yy = edgeY(ry, xx);
      if (prev) {
        const w = lerp(wNear, wFar, xx / 962);
        line(c, prev[0], prev[1], xx, yy, w, [17, 28, 39], { alpha: 0.98 });
        line(c, prev[0], prev[1] - w * 0.32, xx, yy - w * 0.32, Math.max(1, w * 0.28), hiCol, { alpha: 0.55 });
      }
      prev = [xx, yy];
    }
  }
  // vertical posts (spacing tightens with depth)
  const posts = [14, 88, 162, 234, 304, 370, 432, 488, 538, 582, 620, 652, 680, 704, 724, 740, 760, 782, 804, 826, 846, 864, 882, 898, 912, 926, 938, 948, 956, 962];
  for (const xc of posts) {
    const yTop = edgeY(338, xc);
    const yBot = edgeY(432, xc) + 1;
    const w = lerp(5.4, 2.0, xc / 962);
    fillRR(c, xc - w / 2, yTop - w * 0.2, xc + w / 2, yBot, 1, [17, 28, 39], 0.98);
    fillRect(c, xc - w / 2 + 0.6, yTop, xc - w / 2 + 1.5, yBot, [104, 132, 152], 0.42);
    fillRR(c, xc - w, yBot - 5, xc + w, yBot + 2, 1, [11, 19, 27], 0.95);
    fillRect(c, xc - w + 1, yBot - 5, xc + w - 1, yBot - 4, [76, 98, 116], 0.5);
  }

  // ---- worn hazard strip along the sloped skirting (fades into the distance) ----
  for (let x = 0; x < 830; x += 1) {
    const yf = edgeY(432, x);
    const y0 = yf - 13;
    const y1 = yf - 5;
    const fade = 1 - smooth(620, 830, x);
    for (let y = Math.floor(y0); y < Math.ceil(y1); y += 1) {
      const covY = clamp(Math.min(y + 1 - y0, y1 - y)) ;
      if (covY <= 0) continue;
      const q = (((x + y) / 26) % 1 + 1) % 1;
      const dq = Math.min(q, Math.abs(q - 0.5), 1 - q) * 26 / Math.SQRT2;
      const m = clamp(dq + 0.5);
      const isYellow = q < 0.5 ? m : 1 - m;
      const n = fbm(x * 0.035 + 4, y * 0.08 + 8, 13, 3);
      const scuff = hash2(x >> 1, y, 17);
      const wear = clamp(0.52 + 0.5 * n + 0.24 * (scuff - 0.5), 0.12, 1);
      const base = mix3([14, 16, 16], [210, 170, 46], isYellow);
      c.blend(x, y, mul3(base, 0.82 + 0.3 * n), clamp(0.9 * wear * fade * covY));
    }
  }

  // ---- atmosphere: vignette + grain ----
  vignetteGrain(c, 0, 0, W, H, 0.32, 2.3, 11);

  return { 'hall_leftwall.png': c.png() };
}

// ---------------------------------------------------------------------------
// 4) DIGITAL TWIN STATION HUD 640x900 (opaque glowing hologram panel)
// ---------------------------------------------------------------------------
function buildHudStation() {
  const W = 640;
  const H = 900;
  const c = new Canvas(W, H, [2, 7, 11]);
  const X0 = 16;
  const Y0 = 14;
  const X1 = 624;
  const Y1 = 886;
  const cyan = C.cyan;
  const cyanHot = C.cyanHot;
  const amber = C.amber;

  // ---- soft outer halo then opaque panel body ----
  glowRR(c, X0, Y0, X1, Y1, 16, [36, 150, 190], 16, 0.45);
  fillGradRR(c, X0, Y0, X1, Y1, 16, [9, 30, 45], [4, 15, 24], 1);
  // subtle inner glow fields
  addGlow(c, 170, 90, 210, [22, 92, 120], 0.32);
  addGlow(c, 520, 760, 190, [18, 76, 100], 0.25);
  // faint engineering grid
  for (let gx = X0 + 20; gx < X1; gx += 32) {
    line(c, gx, Y0 + 4, gx, Y1 - 4, 1, [36, 104, 126], { alpha: 0.09 });
  }
  for (let gy = Y0 + 20; gy < Y1; gy += 32) {
    line(c, X0 + 4, gy, X1 - 4, gy, 1, [36, 104, 126], { alpha: 0.07 });
  }

  // ---- header ----
  drawTextC(c, 'NX WATER  //  NORTH BOOSTER PUMP HALL', 44, 35, 1.35, [126, 196, 214], { tracking: 1.5 });
  drawTextC(c, 'LIVE', 598, 34, 1.35, [124, 255, 214], { align: 'right', tracking: 1.5, glow: 0.4, glowCol: [70, 255, 200], glowRadius: 4 });
  fillCircle(c, 558, 42, 3.4, [96, 255, 208], 1, true);
  addGlow(c, 558, 42, 9, [70, 255, 190], 0.5);
  drawTextC(c, '14:32:08', 598, 50, 1.15, [96, 156, 174], { align: 'right', tracking: 1.3 });

  drawTextC(c, 'DIGITAL TWIN STATION', 320, 62, 4, [238, 253, 255], {
    align: 'center', tracking: 1.2, gradient: [112, 232, 252],
    glow: 0.45, glowCol: [50, 196, 236], glowRadius: 7, shadow: 0.6,
  });
  drawTextC(c, 'FACILITY TELEMETRY  //  HALL 01  //  NODE NX-01', 320, 100, 1.5, [122, 202, 220], {
    align: 'center', tracking: 1.5,
  });

  // divider
  line(c, 40, 122, 600, 122, 1.2, [42, 122, 146], { alpha: 0.7 });
  for (let x = 60; x < 590; x += 40) line(c, x, 119, x, 125, 1, [50, 136, 160], { alpha: 0.5 });
  fillPoly(c, [[320, 117], [325, 122], [320, 127], [315, 122]], [116, 238, 252], 0.95, true);
  line(c, 40, 122, 86, 122, 1.8, cyan, { alpha: 0.85, glow: 2 });
  line(c, 554, 122, 600, 122, 1.8, cyan, { alpha: 0.85, glow: 2 });

  // ======================= 01 路 facility overview =======================
  drawTextC(c, '01 / FACILITY OVERVIEW', 42, 136, 1.8, [154, 238, 250], { tracking: 1.3, glow: 0.22, glowRadius: 4 });
  drawTextC(c, 'SYNC 60 HZ  //  AXON 30', 598, 139, 1.15, [96, 160, 180], { align: 'right', tracking: 1.2 });

  const box1 = [40, 158, 600, 446];
  fillRR(c, box1[0], box1[1], box1[2], box1[3], 6, [4, 18, 27], 0.72);
  strokeRR(c, box1[0], box1[1], box1[2], box1[3], 6, 1.2, [42, 124, 150], 0.6);
  cornerBrackets(c, box1[0], box1[1], box1[2], box1[3], 14, 2, [104, 232, 250], 0.85, 2);
  drawTextC(c, 'HALL A  //  DIGITAL TWIN', 54, 168, 1.15, [100, 166, 184], { tracking: 1.2 });
  drawTextC(c, '3 / 3 ONLINE', 586, 168, 1.15, [124, 246, 214], { align: 'right', tracking: 1.2, glow: 0.25, glowCol: [70, 255, 200], glowRadius: 3 });

  // isometric wireframe pump hall
  {
    const cx = 330;
    const cy = 316;
    const AX = 16.8;
    const AZ = 7.4;
    const HZ = 7.2;
    const XR = 6.6;
    const ZR = 4.9;
    const WH = 4.2;
    const iso = (X, Z, Y = 0) => [cx + (X - Z) * AX, cy + (X + Z) * AZ - Y * HZ];
    const fA = iso(-XR, -ZR);
    const fB = iso(XR, -ZR);
    const fC = iso(XR, ZR);
    const fD = iso(-XR, ZR);
    const tA = iso(-XR, -ZR, WH);
    const tB = iso(XR, -ZR, WH);
    const tD = iso(-XR, ZR, WH);

    // translucent wall fills (additive so the grid behind stays visible)
    fillPoly(c, [tA, tB, fB, fA], [14, 86, 112], 0.26, true);
    fillPoly(c, [tA, tD, fD, fA], [10, 62, 86], 0.3, true);
    fillPoly(c, [fA, fB, fC, fD], [14, 72, 96], 0.17, true);

    // floor grid
    for (let i = 0; i <= 8; i += 1) {
      const X = -XR + (i * 2 * XR) / 8;
      const a = iso(X, -ZR);
      const b = iso(X, ZR);
      line(c, a[0], a[1], b[0], b[1], 1, [34, 132, 158], { alpha: 0.5 });
    }
    for (let j = 0; j <= 8; j += 1) {
      const Z = -ZR + (j * 2 * ZR) / 8;
      const a = iso(-XR, Z);
      const b = iso(XR, Z);
      line(c, a[0], a[1], b[0], b[1], 1, [34, 132, 158], { alpha: 0.5 });
    }
    // bay corridor lane hints
    for (const lx of [-2.45, 2.45]) {
      const a = iso(lx, -ZR);
      const b = iso(lx, ZR);
      dashLine(c, a[0], a[1], b[0], b[1], 1.1, [86, 214, 234], 6, 5, { alpha: 0.6 });
    }

    // tall glowing windows on the back wall
    for (const [u0, u1] of [[0.08, 0.2], [0.26, 0.38], [0.44, 0.56], [0.62, 0.74], [0.8, 0.92]]) {
      const wx0 = -XR + 2 * XR * u0;
      const wx1 = -XR + 2 * XR * u1;
      const a = iso(wx0, -ZR, 1.15);
      const b = iso(wx1, -ZR, 1.15);
      const cc = iso(wx1, -ZR, 3.35);
      const dd = iso(wx0, -ZR, 3.35);
      fillPoly(c, [a, b, cc, dd], [96, 206, 232], 0.3, true);
      line(c, a[0], a[1], b[0], b[1], 1.1, [148, 242, 255], { alpha: 0.85, glow: 3 });
      line(c, dd[0], dd[1], cc[0], cc[1], 1.1, [148, 242, 255], { alpha: 0.85, glow: 3 });
      line(c, a[0], a[1], dd[0], dd[1], 1, [148, 242, 255], { alpha: 0.7 });
      line(c, b[0], b[1], cc[0], cc[1], 1, [148, 242, 255], { alpha: 0.7 });
      const m0 = iso(wx0, -ZR, 2.25);
      const m1 = iso(wx1, -ZR, 2.25);
      line(c, m0[0], m0[1], m1[0], m1[1], 1, [130, 232, 250], { alpha: 0.5 });
    }
    // back-wall structural posts
    for (const X of [-2.2, 2.2]) {
      const a = iso(X, -ZR, 0);
      const b = iso(X, -ZR, WH);
      line(c, a[0], a[1], b[0], b[1], 1.2, [86, 190, 212], { alpha: 0.5 });
    }

    // wire edges: wall tops / uprights / floor boundary
    for (const [p, q, w, a] of [
      [tA, tB, 1.5, 0.82], [tA, tD, 1.5, 0.82],
      [fA, tA, 1.2, 0.55], [fB, tB, 1.2, 0.6], [fD, tD, 1.2, 0.55],
    ]) line(c, p[0], p[1], q[0], q[1], w, [106, 224, 244], { alpha: a, glow: 2 });
    for (const [p, q] of [[fA, fB], [fB, fC], [fC, fD], [fD, fA]]) {
      line(c, p[0], p[1], q[0], q[1], 1.7, [96, 236, 252], { alpha: 0.9, glow: 3 });
    }
    // corner "target" ticks on the floor boundary
    for (const [p, q] of [[fA, fB], [fB, fC], [fC, fD], [fD, fA]]) {
      const mx = (p[0] + q[0]) / 2;
      const my = (p[1] + q[1]) / 2;
      line(c, mx - 3, my - 3, mx + 3, my + 3, 1, [200, 250, 255], { alpha: 0.8 });
      line(c, mx - 3, my + 3, mx + 3, my - 3, 1, [200, 250, 255], { alpha: 0.8 });
    }

    // three glowing pump circles with bay labels
    const pumps = [[-4.0, 1.0, 'A1'], [0, 1.0, 'A2'], [4.0, 1.0, 'A3']];
    for (const [X, Z, label] of pumps) {
      const [px_, py_] = iso(X, Z, 0);
      ellipseFill(c, px_, py_, 25, 10.6, [24, 146, 168], 0.26, true);
      ellipseRing(c, px_, py_, 25, 10.6, 1.9, [102, 244, 255], { alpha: 0.96, glow: 5 });
      ellipseRing(c, px_, py_, 15.5, 6.6, 1.0, [70, 194, 218], { alpha: 0.72 });
      fillCircle(c, px_, py_ - 1, 2.6, [196, 252, 255], 0.98, true);
      addGlow(c, px_, py_, 18, [60, 210, 235], 0.2);
      line(c, px_, py_ - 3, px_, py_ - 19, 1.3, [86, 212, 234], { alpha: 0.8, glow: 2 });
      fillCircle(c, px_, py_ - 20, 2.0, [156, 246, 255], 0.9, true);
      // bay tag sits on a small dark chip in front of the circle (keeps it legible over the window glow)
      fillRR(c, px_ - 15, py_ + 12, px_ + 15, py_ + 27, 3, [4, 18, 27], 0.84);
      strokeRR(c, px_ - 15, py_ + 12, px_ + 15, py_ + 27, 3, 1, [90, 210, 232], 0.65);
      drawTextC(c, label, px_, py_ + 15, 1.4, [190, 251, 255], { align: 'center', tracking: 1.2, glow: 0.22, glowRadius: 3 });
    }

    // small axes triad (bottom right of the frame)
    line(c, 556, 417, 576, 417, 1.4, [255, 184, 70], { alpha: 0.85 });
    line(c, 556, 417, 547, 425, 1.4, [104, 238, 250], { alpha: 0.85 });
    line(c, 556, 417, 556, 406, 1.4, [104, 238, 250], { alpha: 0.6 });
    drawTextC(c, 'X', 580, 411, 1.0, [255, 194, 92], { tracking: 1.2 });
    drawTextC(c, 'Z', 539, 425, 1.0, [124, 236, 250], { tracking: 1.2 });
    // scale bar + footer labels of the frame
    line(c, 56, 424, 116, 424, 1.4, [100, 190, 210], { alpha: 0.8 });
    line(c, 56, 420, 56, 428, 1.4, [100, 190, 210], { alpha: 0.8 });
    line(c, 116, 420, 116, 428, 1.4, [100, 190, 210], { alpha: 0.8 });
    drawTextC(c, '10 M', 124, 417, 1.1, [110, 176, 194], { tracking: 1.2 });
    drawTextC(c, 'GRID 30 x 22 M  //  ISO 30', 302, 431, 1.05, [96, 158, 176], { align: 'center', tracking: 1.2 });
    drawTextC(c, 'LIVE TOPOLOGY', 586, 431, 1.05, [104, 196, 212], { align: 'right', tracking: 1.2 });
  }

  // ======================= 02 路 efficiency + 03 路 energy =======================
  // left box
  fillRR(c, 40, 462, 286, 634, 6, [4, 18, 27], 0.72);
  strokeRR(c, 40, 462, 286, 634, 6, 1.2, [42, 124, 150], 0.6);
  cornerBrackets(c, 40, 462, 286, 634, 12, 2, [104, 232, 250], 0.8, 2);
  drawTextC(c, '02 / EFFICIENCY', 54, 473, 1.45, [154, 238, 250], { tracking: 1.3 });
  drawTextC(c, 'RUNTIME', 272, 475, 1.05, [96, 160, 180], { align: 'right', tracking: 1.2 });
  {
    const ecx = 163;
    const ecy = 556;
    const er = 52;
    const a0 = 135;
    const sweep = 270;
    const a1 = a0 + sweep;
    arc(c, ecx, ecy, er, a0, a1, 9, [14, 58, 74], { alpha: 0.96 });
    // tick marks around the dial
    for (let i = 0; i <= 10; i += 1) {
      const ang = (a0 + (i / 10) * sweep) * DEG;
      const r0 = er + 7.5;
      const r1 = er + (i % 5 === 0 ? 11.5 : 9.8);
      line(c, ecx + Math.cos(ang) * r0, ecy + Math.sin(ang) * r0, ecx + Math.cos(ang) * r1, ecy + Math.sin(ang) * r1, i % 5 === 0 ? 1.7 : 1.1, i % 5 === 0 ? [150, 226, 240] : [70, 148, 168], { alpha: 0.8 });
    }
    // target marker at 90 %
    {
      const ang = (a0 + 0.9 * sweep) * DEG;
      line(c, ecx + Math.cos(ang) * (er - 7), ecy + Math.sin(ang) * (er - 7), ecx + Math.cos(ang) * (er + 5), ecy + Math.sin(ang) * (er + 5), 1.3, amber, { alpha: 0.75 });
    }
    const prog = 0.92;
    const pEnd = a0 + prog * sweep;
    arc(c, ecx, ecy, er, a0, pEnd, 8.6, [62, 226, 250], { glow: 6, glowCol: [44, 190, 230] });
    arc(c, ecx, ecy, er, a0, pEnd, 2.4, [200, 252, 255], { alpha: 0.88 });
    // start / end caps
    {
      const sa = a0 * DEG;
      const ea = pEnd * DEG;
      fillCircle(c, ecx + Math.cos(sa) * er, ecy + Math.sin(sa) * er, 3.4, [212, 252, 255], 1, true);
      addGlow(c, ecx + Math.cos(ea) * er, ecy + Math.sin(ea) * er, 11, [90, 236, 255], 0.55);
      fillCircle(c, ecx + Math.cos(ea) * er, ecy + Math.sin(ea) * er, 4.2, [226, 253, 255], 1, true);
    }
    drawTextC(c, 'EFF', ecx, 525, 1.5, [124, 204, 222], { align: 'center', tracking: 1.6 });
    drawTextC(c, '92%', ecx, 540, 3.4, [238, 253, 255], { align: 'center', tracking: 1.2, gradient: [116, 236, 252], glow: 0.35, glowCol: [60, 200, 236], glowRadius: 5 });
    drawTextC(c, 'TARGET 90%', ecx, 572, 1.05, [100, 164, 182], { align: 'center', tracking: 1.2 });
    drawTextC(c, 'PUMP TRAIN EFFICIENCY', ecx, 614, 1.15, [118, 186, 204], { align: 'center', tracking: 1.2 });
  }
  // right box
  fillRR(c, 302, 462, 600, 634, 6, [4, 18, 27], 0.72);
  strokeRR(c, 302, 462, 600, 634, 6, 1.2, [42, 124, 150], 0.6);
  cornerBrackets(c, 302, 462, 600, 634, 12, 2, [104, 232, 250], 0.8, 2);
  drawTextC(c, '03 / ENERGY TREND', 316, 473, 1.45, [154, 238, 250], { tracking: 1.3 });
  drawTextC(c, '24 H  //  KW', 586, 475, 1.05, [96, 160, 180], { align: 'right', tracking: 1.2 });
  {
    const vals = [46, 52, 49, 58, 55, 62, 59, 66, 63, 69, 66, 72, 70, 73, 71, 76];
    const bx = 346;
    const baseY = 586;
    const barW = 10;
    const gap = 5.07;
    const hMax = 62;
    const yOf = (v) => baseY - (v / 80) * hMax;
    // grid + labels
    for (const gv of [40, 80]) {
      const gy = yOf(gv);
      dashLine(c, bx - 4, gy, 584, gy, 1, [36, 104, 124], 3, 4, { alpha: 0.6 });
      drawTextC(c, String(gv), 336, gy - 5, 1.0, [92, 148, 166], { align: 'right', tracking: 1.2 });
    }
    drawTextC(c, '0', 336, baseY - 5, 1.0, [92, 148, 166], { align: 'right', tracking: 1.2 });
    line(c, bx - 4, baseY, 584, baseY, 1.2, [66, 152, 174], { alpha: 0.75 });
    // bars
    for (let i = 0; i < vals.length; i += 1) {
      const x0 = bx + i * (barW + gap);
      const y0 = yOf(vals[i]);
      const last = i === vals.length - 1;
      const topCol = last ? [255, 192, 74] : (i >= 12 ? [86, 232, 250] : [60, 206, 228]);
      const botCol = last ? [176, 100, 22] : [14, 80, 100];
      for (let yy = Math.floor(y0); yy < baseY; yy += 1) {
        const t = (yy - y0) / Math.max(1, baseY - y0);
        const bc = mix3(topCol, botCol, Math.pow(t, 0.85));
        fillRect(c, x0, yy, x0 + barW, yy + 1, bc, 0.9);
      }
      fillRect(c, x0, Math.floor(y0), x0 + barW, Math.floor(y0) + 1.6, last ? [255, 232, 170] : [172, 248, 255], 0.95);
      if (last) addGlow(c, x0 + barW / 2, y0 + 4, 16, [255, 176, 60], 0.35);
    }
    // trend polyline through the tops
    let prev = null;
    for (let i = 0; i < vals.length; i += 1) {
      const p = [bx + i * (barW + gap) + barW / 2, yOf(vals[i]) - 3.4];
      if (prev) line(c, prev[0], prev[1], p[0], p[1], 1.2, [198, 248, 255], { alpha: 0.6 });
      prev = p;
    }
    for (let i = 0; i < vals.length; i += 1) {
      const p = [bx + i * (barW + gap) + barW / 2, yOf(vals[i]) - 3.4];
      fillCircle(c, p[0], p[1], i === vals.length - 1 ? 2.1 : 1.2, i === vals.length - 1 ? [255, 234, 176] : [198, 248, 255], 0.95, i === vals.length - 1);
    }
    drawTextC(c, 'NOW 76 KW', 316, 606, 1.25, [255, 196, 96], { tracking: 1.2, glow: 0.25, glowCol: [255, 160, 50], glowRadius: 3 });
    drawTextC(c, 'PEAK 76  //  14:00', 586, 607, 1.05, [104, 164, 182], { align: 'right', tracking: 1.2 });
  }

  // ======================= 04 路 status chips =======================
  drawTextC(c, '04 / SYSTEM STATUS', 42, 646, 1.45, [154, 238, 250], { tracking: 1.3 });
  drawTextC(c, 'UPDATED 1 S AGO', 598, 648, 1.05, [96, 160, 180], { align: 'right', tracking: 1.2 });
  {
    const chip = (x0, x1, tint, caption, value, valueScale = 2.0) => {
      const y0 = 662;
      const y1 = 696;
      fillRR(c, x0, y0, x1, y1, 7, tint, 0.13);
      fillRR(c, x0, y0, x1, y1, 7, [4, 16, 24], 0.45);
      strokeRR(c, x0, y0, x1, y1, 7, 1.4, tint, 0.72);
      // left accent strip
      fillRR(c, x0 + 1.5, y0 + 6, x0 + 4.5, y1 - 6, 1.5, tint, 0.85);
      fillCircle(c, x0 + 19, (y0 + y1) / 2, 4.0, tint, 1, true);
      addGlow(c, x0 + 19, (y0 + y1) / 2, 11, tint, 0.38);
      drawTextC(c, caption, x0 + 31, 674, 1.35, [128, 190, 206], { tracking: 1.25 });
      drawTextC(c, value, x1 - 13, 671, valueScale, tint, {
        align: 'right', tracking: 1.3, glow: 0.32, glowCol: tint, glowRadius: 4, shadow: 0.45,
      });
    };
    chip(42, 204, [76, 255, 198], 'PUMPS', 'OK', 2.1);
    chip(216, 366, [86, 228, 255], 'LINK', 'ON', 2.1);
    chip(378, 534, [255, 178, 48], 'ALARMS', 'ALM', 2.0);
    drawTextC(c, '1 ALERT', 598, 674, 1.3, [255, 190, 82], { align: 'right', tracking: 1.2, glow: 0.28, glowCol: [255, 150, 40], glowRadius: 3 });
  }

  // ======================= 05 路 live telemetry =======================
  drawTextC(c, '05 / LIVE TELEMETRY', 42, 708, 1.45, [154, 238, 250], { tracking: 1.3 });
  drawTextC(c, 'STREAM 10 HZ', 598, 710, 1.05, [96, 160, 180], { align: 'right', tracking: 1.2 });
  {
    // KPI strip
    line(c, 230, 728, 230, 780, 1, [40, 112, 134], { alpha: 0.5 });
    line(c, 418, 728, 418, 780, 1, [40, 112, 134], { alpha: 0.5 });
    const kpi = (x, caption, value, unit, tint) => {
      drawTextC(c, caption, x, 726, 1.25, [108, 176, 196], { tracking: 1.3 });
      const vb = drawTextC(c, value, x, 742, 3.4, [236, 252, 255], { tracking: 1.1, gradient: tint, glow: 0.22, glowCol: tint, glowRadius: 5 });
      drawTextC(c, unit, vb.x + vb.w + 9, 754, 1.3, [126, 204, 222], { tracking: 1.2 });
    };
    kpi(44, 'TOTAL FLOW', '3780', 'M3/H', [120, 236, 252]);
    kpi(244, 'HEAD', '32', 'M', [120, 236, 252]);
    kpi(432, 'TEMP', '41', 'C', [255, 204, 112]);
    // tiny status ticks under the KPIs
    drawTextC(c, '+2.4% VS 24H', 44, 773, 1.0, [100, 230, 190], { tracking: 1.1 });
    drawTextC(c, 'NOMINAL', 244, 773, 1.0, [100, 180, 200], { tracking: 1.1 });
    drawTextC(c, '+2 C', 432, 773, 1.0, [255, 190, 86], { tracking: 1.1 });
  }
  {
    // unit table
    const hy = 788;
    drawTextC(c, 'UNIT', 56, hy, 1.1, [94, 156, 176], { tracking: 1.3 });
    drawTextC(c, 'FLOW', 150, hy, 1.1, [94, 156, 176], { tracking: 1.3 });
    drawTextC(c, 'PRESS', 330, hy, 1.1, [94, 156, 176], { tracking: 1.3 });
    drawTextC(c, 'STATE', 584, hy, 1.1, [94, 156, 176], { align: 'right', tracking: 1.3 });
    line(c, 42, 802, 598, 802, 1, [50, 132, 154], { alpha: 0.6 });
    const rows = [
      ['A1', '1280 M3/H', '0.82 MPA', 'RUN', [118, 246, 216]],
      ['A2', '1190 M3/H', '0.79 MPA', 'RUN', [118, 246, 216]],
      ['A3', '1310 M3/H', '0.84 MPA', 'WATCH', [255, 184, 66]],
    ];
    rows.forEach(([unit, flow, press, state, tint], i) => {
      const ry = 808 + i * 18;
      drawTextC(c, unit, 56, ry, 1.55, [222, 248, 255], { tracking: 1.25 });
      drawTextC(c, flow, 150, ry, 1.55, [210, 240, 248], { tracking: 1.2 });
      drawTextC(c, press, 330, ry, 1.55, [210, 240, 248], { tracking: 1.2 });
      fillCircle(c, 504, ry + 5.6, 2.5, tint, 1, true);
      drawTextC(c, state, 584, ry, 1.55, tint, { align: 'right', tracking: 1.25, glow: 0.22, glowCol: tint, glowRadius: 3 });
      if (i < rows.length - 1) dashLine(c, 42, ry + 14, 598, ry + 14, 1, [40, 110, 132], 2, 4, { alpha: 0.5 });
    });
  }

  // footer
  line(c, 42, 860, 598, 860, 1, [46, 124, 146], { alpha: 0.6 });
  drawTextC(c, 'NX-WATER // DIGITAL TWIN CORE 4.2.1', 44, 866, 1.1, [86, 148, 168], { tracking: 1.2 });
  drawTextC(c, 'SCAN 60 HZ // LINK STABLE', 596, 866, 1.1, [86, 148, 168], { align: 'right', tracking: 1.2 });
  fillCircle(c, 320, 871, 2.6, [100, 240, 210], 0.9, true);

  // ---- hologram finishing pass ----
  scanlines(c, 18, 16, 622, 884, 3, 0.085, (x, y) => rrSDF(x, y, X0, Y0, X1, Y1, 16) < -1);
  addGlow(c, 320, 6, 240, [40, 140, 170], 0.22);
  vignetteGrain(c, X0, Y0, X1, Y1, 0.22, 2.0, 21);
  // crisp border + viewfinder brackets on top of everything
  strokeRR(c, X0 + 0.5, Y0 + 0.5, X1 - 0.5, Y1 - 0.5, 16, 1.8, [74, 198, 226], 0.62);
  strokeRR(c, 25, 23, 615, 877, 11, 1, [38, 112, 138], 0.42);
  cornerBrackets(c, 11, 9, 629, 891, 32, 3.4, [146, 244, 255], 0.96, 3);
  cornerBrackets(c, 27, 25, 613, 875, 15, 1.6, [104, 226, 246], 0.62, 2);
  // ruler ticks down both edges
  for (let ty = 140; ty < 850; ty += 48) {
    line(c, 6, ty, 13, ty, 1.2, [86, 200, 224], { alpha: 0.5 });
    line(c, 627, ty, 634, ty, 1.2, [86, 200, 224], { alpha: 0.5 });
  }
  return { 'hud_station.png': c.png() };
}

// ---------------------------------------------------------------------------
// 5) FLOATING EQUIPMENT HUD CARDS 512x288 (A1 / A2 / A3)
// ---------------------------------------------------------------------------
const HUD_UNITS = [
  {
    key: 'a', file: 'hud_unit_a.png', title: 'PUMP UNIT A1', unitNo: '01', serial: 'NX-A1-0042',
    rows: [['FLOW', '1280 M3/H'], ['HEAD', '32 M'], ['PRESS', '0.82 MPA'], ['TEMP', '41 C'], ['VIB', '1.8 MM/S']],
    chips: [['RUNNING', 'fill', [96, 240, 222]], ['NORMAL', 'outline', [86, 222, 246]]],
    load: 94, phase: 0.3, seed: 11,
  },
  {
    key: 'b', file: 'hud_unit_b.png', title: 'PUMP UNIT A2', unitNo: '02', serial: 'NX-A2-0043',
    rows: [['FLOW', '1190 M3/H'], ['HEAD', '31 M'], ['PRESS', '0.79 MPA'], ['TEMP', '40 C'], ['ENERGY', '76 KW']],
    chips: [['NORMAL', 'fill', [96, 240, 222]]],
    load: 86, phase: 1.7, seed: 23,
  },
  {
    key: 'c', file: 'hud_unit_c.png', title: 'PUMP UNIT A3', unitNo: '03', serial: 'NX-A3-0044',
    rows: [['FLOW', '1310 M3/H'], ['HEAD', '33 M'], ['PRESS', '0.84 MPA'], ['TEMP', '43 C'], ['VIB', '2.4 MM/S']],
    chips: [['WATCH', 'fill', [255, 178, 48]]],
    load: 97, phase: 3.1, seed: 37,
  },
];

function drawCardChip(c, x0, y0, text, tint, style, scale = 1.8) {
  const tw = measureText(text, scale, 1.3);
  const w = Math.ceil(tw) + 24;
  const h = 27;
  if (style === 'fill') {
    fillRR(c, x0, y0, x0 + w, y0 + h, 5, [4, 16, 24], 0.55);
    fillRR(c, x0, y0, x0 + w, y0 + h, 5, tint, 0.17);
    strokeRR(c, x0, y0, x0 + w, y0 + h, 5, 1.5, tint, 0.9);
    fillRR(c, x0 + 1.6, y0 + 6, x0 + 4.4, y0 + h - 6, 1.4, tint, 0.9);
  } else {
    fillRR(c, x0, y0, x0 + w, y0 + h, 5, [4, 16, 24], 0.55);
    strokeRR(c, x0, y0, x0 + w, y0 + h, 5, 1.3, tint, 0.66);
  }
  drawTextC(c, text, x0 + w / 2, y0 + (h - 7 * scale) / 2, scale, style === 'fill' ? tint : [140, 224, 242], {
    align: 'center', tracking: 1.3, glow: style === 'fill' ? 0.3 : 0, glowCol: tint, glowRadius: 4,
  });
  return w;
}

function buildHudCard(u) {
  const W = 512;
  const H = 288;
  const c = new Canvas(W, H, [2, 7, 11]);
  const X0 = 8;
  const Y0 = 8;
  const X1 = 504;
  const Y1 = 280;
  const cyan = [86, 228, 255];

  glowRR(c, X0, Y0, X1, Y1, 11, [36, 150, 190], 13, 0.42);
  fillGradRR(c, X0, Y0, X1, Y1, 11, [9, 29, 43], [4, 14, 23], 1);
  addGlow(c, 120, 42, 180, [22, 92, 120], 0.3);
  // faint grid
  for (let gx = X0 + 16; gx < X1; gx += 24) line(c, gx, Y0 + 4, gx, Y1 - 4, 1, [36, 104, 126], { alpha: 0.07 });
  for (let gy = Y0 + 16; gy < Y1; gy += 24) line(c, X0 + 4, gy, X1 - 4, gy, 1, [36, 104, 126], { alpha: 0.06 });

  // ---- header ----
  drawTextC(c, 'ASSET TELEMETRY  //  LIVE LINK', 28, 13, 1.0, [96, 162, 182], { tracking: 1.25 });
  drawTextC(c, 'LIVE', 484, 13, 1.0, [124, 255, 214], { align: 'right', tracking: 1.25 });
  fillCircle(c, 449, 18.2, 2.6, [96, 255, 208], 1, true);
  addGlow(c, 449, 18.2, 7, [70, 255, 190], 0.45);
  drawTextC(c, u.title, 28, 26, 3, [238, 253, 255], {
    tracking: 1.2, gradient: [118, 230, 250], glow: 0.36, glowCol: [50, 196, 236], glowRadius: 6, shadow: 0.55,
  });
  drawTextC(c, 'NX-WATER', 484, 25, 1.35, [132, 206, 224], { align: 'right', tracking: 1.4 });
  drawTextC(c, `UNIT ${u.unitNo}  //  HALL A`, 484, 40, 1.0, [96, 160, 180], { align: 'right', tracking: 1.2 });

  // divider
  line(c, 22, 59, 490, 59, 1, [50, 134, 156], { alpha: 0.66 });
  line(c, 22, 59, 92, 59, 1.7, cyan, { alpha: 0.85, glow: 2 });
  line(c, 420, 59, 490, 59, 1.7, cyan, { alpha: 0.85, glow: 2 });
  fillPoly(c, [[256, 55], [260, 59], [256, 63], [252, 59]], [130, 238, 252], 0.9, true);

  // ---- telemetry rows ----
  u.rows.forEach(([label, value], i) => {
    const y = 72 + i * 25;
    drawTextC(c, label, 28, y, 2, [116, 186, 204], { tracking: 1.25 });
    drawTextC(c, value, 326, y, 2, [228, 250, 255], { align: 'right', tracking: 1.25, glow: 0.14, glowCol: [70, 200, 230], glowRadius: 3 });
    // dotted leader between label and value
    const lx = 28 + Math.ceil(measureText(label, 2, 1.25)) + 10;
    const rx = 326 - Math.ceil(measureText(value, 2, 1.25)) - 10;
    for (let dx = lx; dx < rx; dx += 5.5) fillCircle(c, dx, y + 11.2, 0.85, [84, 156, 176], 0.62);
    if (i < u.rows.length - 1) line(c, 28, y + 20.5, 328, y + 20.5, 1, [40, 110, 132], { alpha: 0.42 });
  });

  // vertical divider between values and trend column
  dashLine(c, 338, 70, 338, 240, 1, [44, 122, 146], 3, 4, { alpha: 0.55 });

  // ---- status row ----
  line(c, 28, 200, 328, 200, 1, [50, 132, 154], { alpha: 0.55 });
  line(c, 28, 200, 74, 200, 1.6, cyan, { alpha: 0.7, glow: 2 });
  drawTextC(c, 'STATUS', 28, 211, 2, [116, 186, 204], { tracking: 1.25 });
  {
    let cx = 118;
    for (const [text, style, tint] of u.chips) {
      const w = drawCardChip(c, cx, 204, text, tint, style, 1.8);
      cx += w + 8;
    }
  }

  // ---- right column: flow trend ----
  drawTextC(c, 'FLOW TREND', 346, 72, 1.35, [134, 208, 226], { tracking: 1.3 });
  drawTextC(c, '24 H', 484, 74, 1.0, [96, 160, 180], { align: 'right', tracking: 1.2 });
  {
    const bx0 = 346;
    const bx1 = 484;
    const by0 = 90;
    const by1 = 168;
    const mid = (by0 + by1) / 2 + 2;
    fillRR(c, bx0, by0, bx1, by1, 4, [3, 14, 21], 0.82);
    strokeRR(c, bx0, by0, bx1, by1, 4, 1.1, [40, 118, 142], 0.62);
    for (const gy of [by0 + 22, mid, by1 - 22]) {
      dashLine(c, bx0 + 5, gy, bx1 - 5, gy, 1, [36, 104, 124], 2.5, 4.5, { alpha: 0.55 });
    }
    // tiny column grid
    for (let gx = bx0 + 22; gx < bx1 - 6; gx += 22) line(c, gx, by0 + 5, gx, by1 - 5, 1, [30, 86, 104], { alpha: 0.22 });
    const N = 72;
    const pts = [];
    for (let i = 0; i < N; i += 1) {
      const t = i / (N - 1);
      const env = 0.72 + 0.28 * Math.sin(t * Math.PI * 1.15 + 0.45);
      const s = 0.55 * Math.sin(t * 9.2 + u.phase)
        + 0.28 * Math.sin(t * 19.4 + u.phase * 2.3)
        + 0.18 * Math.sin(t * 33.0 + u.phase * 4.1)
        + 0.13 * (hash2(i, 7, u.seed) - 0.5);
      pts.push([bx0 + 5 + t * (bx1 - bx0 - 10), mid + s * env * 18.5]);
    }
    // soft area fill under the trace
    for (let i = 0; i < N; i += 1) {
      const p = pts[i];
      const next = pts[Math.min(N - 1, i + 1)];
      const x = p[0];
      const xEnd = Math.min(bx1 - 4, next[0]);
      for (let xx = Math.floor(x); xx < xEnd; xx += 1) fillRect(c, xx, p[1], xx + 1, by1 - 4, [30, 150, 182], 0.16, true);
    }
    // faint second trace
    for (let i = 0; i < N - 1; i += 1) {
      const a = pts[i];
      const b = pts[i + 1];
      line(c, a[0], mid - (a[1] - mid) * 0.55, b[0], mid - (b[1] - mid) * 0.55, 1, [70, 160, 186], { alpha: 0.45 });
    }
    // main waveform
    for (let i = 0; i < N - 1; i += 1) {
      const a = pts[i];
      const b = pts[i + 1];
      line(c, a[0], a[1], b[0], b[1], 1.9, [124, 242, 255], { alpha: 0.96, glow: 3, glowCol: [60, 200, 238] });
    }
    const last = pts[N - 1];
    addGlow(c, last[0], last[1], 9, [90, 240, 255], 0.55);
    fillCircle(c, last[0], last[1], 2.6, [226, 253, 255], 1, true);
    drawTextC(c, '00:00', bx0 + 5, by1 - 13, 0.9, [86, 148, 166], { tracking: 1.1 });
    drawTextC(c, 'NOW', bx1 - 5, by1 - 13, 0.9, [128, 208, 226], { align: 'right', tracking: 1.1 });
    drawTextC(c, 'M3/H', bx1 - 5, by0 + 4, 0.9, [94, 160, 180], { align: 'right', tracking: 1.1 });
  }

  // ---- load meter ----
  drawTextC(c, 'LOAD', 346, 178, 1.35, [134, 208, 226], { tracking: 1.3 });
  drawTextC(c, `${u.load}%`, 484, 175, 1.85, [232, 252, 255], { align: 'right', tracking: 1.2, glow: 0.22, glowCol: [70, 210, 240], glowRadius: 4 });
  {
    const filled = Math.round((u.load / 100) * 12);
    const segW = 9.4;
    const gap = 2.2;
    for (let i = 0; i < 12; i += 1) {
      const sx = 346 + i * (segW + gap);
      const on = i < filled;
      const amber = u.key === 'c' && i >= 10;
      const col = amber ? [255, 178, 48] : [82, 230, 252];
      fillRR(c, sx, 195, sx + segW, 204, 1.6, on ? col : [18, 54, 68], on ? 0.9 : 0.9);
      if (on) fillRect(c, sx + 1, 196, sx + segW - 1, 197.4, [220, 252, 255], 0.5);
    }
  }
  drawTextC(c, 'LINK STABLE', 346, 214, 0.95, [94, 160, 180], { tracking: 1.1 });
  drawTextC(c, u.key === 'c' ? 'CHECK' : 'NOMINAL', 484, 214, 0.95, u.key === 'c' ? [255, 186, 82] : [108, 236, 196], { align: 'right', tracking: 1.1 });

  // ---- barcode + serial ----
  {
    let bx = 398;
    let k = 0;
    while (bx < 484) {
      const w = 0.9 + Math.floor(hash2(k, u.seed, 5) * 3) * 0.9;
      fillRect(c, bx, 228, Math.min(484, bx + w), 236, [110, 208, 226], 0.55);
      bx += w + 1.1 + Math.floor(hash2(k, u.seed + 1, 5) * 2) * 0.8;
      k += 1;
    }
    drawTextC(c, u.serial, 484, 238, 0.92, [92, 154, 174], { align: 'right', tracking: 1.2 });
  }

  // ---- footer ----
  line(c, 22, 249, 490, 249, 1, [44, 118, 140], { alpha: 0.55 });
  drawTextC(c, 'NX-WATER // DIGITAL TWIN HUD // 4.2.1', 28, 254, 1.0, [86, 148, 168], { tracking: 1.2 });
  drawTextC(c, 'SCAN 60 HZ // AES-256', 484, 254, 0.95, [86, 148, 168], { align: 'right', tracking: 1.2 });

  // ---- hologram finishing ----
  scanlines(c, 10, 10, 502, 278, 3, 0.08, (x, y) => rrSDF(x, y, X0, Y0, X1, Y1, 11) < -1);
  vignetteGrain(c, X0, Y0, X1, Y1, 0.22, 1.9, 31 + u.seed);
  strokeRR(c, X0 + 0.5, Y0 + 0.5, X1 - 0.5, Y1 - 0.5, 11, 1.7, [74, 198, 226], 0.6);
  strokeRR(c, 16, 16, 496, 272, 7, 1, [38, 112, 138], 0.38);
  cornerBrackets(c, 4, 4, 508, 284, 24, 2.8, [146, 244, 255], 0.95, 3);
  cornerBrackets(c, 18, 18, 494, 270, 11, 1.4, [104, 226, 246], 0.58, 2);
  // small outer ruler ticks on the left / right edges
  for (let ty = 74; ty < 262; ty += 34) {
    line(c, 2, ty, 7, ty, 1, [86, 200, 224], { alpha: 0.45 });
    line(c, 505, ty, 510, ty, 1, [86, 200, 224], { alpha: 0.45 });
  }
  return { [u.file]: c.png() };
}

function buildHudCards() {
  return Object.assign({}, ...HUD_UNITS.map((u) => buildHudCard(u)));
}

// ---------------------------------------------------------------------------
// 6) PRESSURE GAUGE DIAL 192x192 鈥?dark dial face, metallic bezel, 0..10 BAR
// ---------------------------------------------------------------------------
function buildGaugeDial() {
  const S = 192;
  const cx = 96;
  const cy = 96;
  const c = new Canvas(S, S, [2, 7, 11]);
  // bezel + dial face, pixel by pixel (analytic rings)
  for (let y = 0; y < S; y += 1) {
    for (let x = 0; x < S; x += 1) {
      const dx = x + 0.5 - cx;
      const dy = y + 0.5 - cy;
      const d = Math.hypot(dx, dy);
      const ang = Math.atan2(dy, dx);
      let col = [2, 6, 10];
      if (d <= 96) {
        if (d > 89.7) {
          const lit = clamp(0.5 + 0.5 * Math.cos(ang - 2.2));
          let meta = mix3([36, 44, 52], [184, 202, 214], clamp(lit * 0.95));
          meta = mul3(meta, 0.86 + 0.14 * Math.sin(d * 5.4));
          if (d < 90.7) meta = mul3(meta, 0.5);
          if (d > 95.2) meta = mul3(meta, 0.55);
          col = meta;
        } else if (d > 85.8) {
          const t = (d - 85.8) / (89.7 - 85.8);
          const lit = clamp(0.5 + 0.5 * Math.cos(ang - 2.2));
          col = mix3([9, 14, 19], [82, 98, 112], clamp(lit * (0.35 + 0.65 * Math.sin(t * Math.PI))));
          if (t < 0.16) col = mul3(col, 0.55);
        } else {
          const rT = d / 85.8;
          const lit = clamp(0.5 + 0.5 * Math.cos(ang - 2.2));
          col = mix3([27, 41, 52], [8, 15, 22], Math.pow(rT, 1.35));
          col = [col[0] + 8 * lit * (1 - rT), col[1] + 10 * lit * (1 - rT), col[2] + 12 * lit * (1 - rT)];
          const n = fbm(x * 0.09, y * 0.09, 5, 2);
          col = mul3(col, 0.92 + 0.18 * n);
        }
      }
      c.set(x, y, col);
    }
  }
  addGlow(c, cx, cy, 96, [12, 40, 56], 0.1);
  // red zone band from 8 to 10 BAR
  arc(c, cx, cy, 81.5, -9, 45, 3.4, [240, 104, 52], { alpha: 0.92, glow: 2, glowCol: [255, 110, 50] });
  // ticks: 0.25 BAR minor, whole BAR major
  for (let i = 0; i <= 40; i += 1) {
    const v = i / 4;
    const ang = (-225 + v * 27) * DEG;
    const major = i % 4 === 0;
    const r0 = major ? 65 : 72;
    line(c, cx + Math.cos(ang) * r0, cy + Math.sin(ang) * r0, cx + Math.cos(ang) * 78, cy + Math.sin(ang) * 78, major ? 2.6 : 1.1, major ? [232, 244, 250] : [132, 154, 168], { alpha: major ? 0.96 : 0.85 });
  }
  // numerical labels 0 2 4 6 8 10
  for (const v of [0, 2, 4, 6, 8, 10]) {
    const aUp = (-135 + (v / 10) * 270) * DEG;
    const r = 52;
    const lx = cx + Math.sin(aUp) * r;
    const ly = cy - Math.cos(aUp) * r;
    drawTextC(c, String(v), lx, ly - 5.4, 1.5, v >= 8 ? [255, 196, 150] : [228, 240, 246], { align: 'center', tracking: 1.2, shadow: 0.5 });
  }
  drawTextC(c, 'BAR', cx, 146, 1.6, [214, 232, 240], { align: 'center', tracking: 1.7 });
  // orange needle at 6.8 BAR
  {
    const aUp = (-135 + 0.68 * 270) * DEG;
    const dir = [Math.sin(aUp), -Math.cos(aUp)];
    const perp = [-dir[1], dir[0]];
    const tip = [cx + dir[0] * 62, cy + dir[1] * 62];
    const tail = [cx - dir[0] * 17, cy - dir[1] * 17];
    const baseL = [cx + perp[0] * 4.6, cy + perp[1] * 4.6];
    const baseR = [cx - perp[0] * 4.6, cy - perp[1] * 4.6];
    const tipL = [tip[0] + perp[0] * 1.0, tip[1] + perp[1] * 1.0];
    const tipR = [tip[0] - perp[0] * 1.0, tip[1] - perp[1] * 1.0];
    const tailL = [tail[0] + perp[0] * 3.0, tail[1] + perp[1] * 3.0];
    const tailR = [tail[0] - perp[0] * 3.0, tail[1] - perp[1] * 3.0];
    const shift = (pts) => pts.map(([qx, qy]) => [qx + 2.2, qy + 2.8]);
    fillPoly(c, shift([baseL, baseR, tipR, tip, tipL]), [0, 0, 0], 0.34);
    fillPoly(c, shift([tailL, baseL, baseR, tailR]), [0, 0, 0], 0.3);
    fillPoly(c, [tailL, baseL, baseR, tailR], [170, 82, 30], 1);
    fillPoly(c, [baseL, baseR, tipR, tip, tipL], [252, 120, 26], 1);
    line(c, cx + perp[0] * 1.9, cy + perp[1] * 1.9, tip[0] + perp[0] * 0.35, tip[1] + perp[1] * 0.35, 1.3, [255, 214, 140], { alpha: 0.75 });
    addGlow(c, tip[0], tip[1], 9, [255, 140, 46], 0.35);
  }
  // hub cap
  fillCircle(c, cx, cy, 13.5, [22, 31, 40], 1);
  ring(c, cx, cy, 13.2, 2.4, [138, 156, 170], 0.9);
  ring(c, cx, cy, 10.2, 1.2, [70, 86, 98], 0.9);
  arc(c, cx, cy, 10.4, -170, -100, 2.0, [176, 196, 210], { alpha: 0.5 });
  fillCircle(c, cx, cy, 5.2, [244, 116, 28], 1);
  fillCircle(c, cx - 1.1, cy - 1.3, 2.0, [255, 206, 130], 0.85);
  // glass sheen
  arc(c, cx, cy, 68, -168, -112, 12, [180, 224, 240], { alpha: 0.045, additive: true });
  arc(c, cx, cy, 78.5, -160, -120, 2.2, [200, 232, 242], { alpha: 0.18, additive: true });
  // bezel screws
  for (let i = 0; i < 4; i += 1) {
    const a = (i * Math.PI) / 2 + Math.PI / 4;
    const sx = cx + Math.cos(a) * 92.6;
    const sy = cy + Math.sin(a) * 92.6;
    fillCircle(c, sx, sy, 2.2, [10, 14, 18], 0.9);
    fillCircle(c, sx - 0.5, sy - 0.5, 0.9, [190, 204, 214], 0.6);
  }
  vignetteGrain(c, 0, 0, S, S, 0.25, 2.0, 13);
  return { 'gauge_dial.png': c.png() };
}

// ---------------------------------------------------------------------------
// 7) EQUIPMENT NAMEPLATES + HIGH VOLTAGE SIGN
// ---------------------------------------------------------------------------
function buildNameplate({ file, width, height, title, sub, titleScale, subScale, titleY, subY, seed = 1, accent = [232, 186, 62] }) {
  const W = width;
  const H = height;
  const c = new Canvas(W, H, [0, 0, 0]);
  // dark navy brushed plate
  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const u = x / W;
      const v = y / H;
      const br = smoothNoise(x * 0.04, y * 0.55, seed * 3 + 1);
      const n = fbm(x * 0.022 + seed * 2.3, y * 0.05 + seed, seed, 3);
      const sheen = Math.exp(-(((u - 0.28 + v * 0.18) / 0.3) ** 2)) * 0.16;
      const b = 0.36 + 0.2 * (br - 0.5) + 0.34 * (n - 0.5) + 0.2 * (1 - v) + sheen;
      const col = mix3([4, 12, 21], [20, 41, 58], clamp(b));
      c.set(x, y, col);
    }
  }
  // border stack: steel -> dark inset -> thin yellow line
  strokeRR(c, 0.8, 0.8, W - 0.8, H - 0.8, 6, 2.4, [152, 174, 188], 0.95);
  strokeRR(c, 3.3, 3.3, W - 3.3, H - 3.3, 4, 1.0, [14, 26, 38], 0.9);
  strokeRR(c, 5.5, 5.5, W - 5.5, H - 5.5, 2.6, 1.35, accent, 0.86);
  addGlow(c, W / 2, 8, 74, [34, 114, 144], 0.17);
  // rivets
  for (const [rx, ry] of [[11.5, 11.5], [W - 11.5, 11.5], [11.5, H - 11.5], [W - 11.5, H - 11.5]]) {
    fillCircle(c, rx, ry, 3.1, [8, 14, 20], 0.95);
    ring(c, rx, ry, 2.5, 1.3, [128, 148, 162], 0.85);
    fillCircle(c, rx - 0.6, ry - 0.6, 0.9, [206, 222, 232], 0.7);
  }
  // top-centre yellow notch
  fillRect(c, W / 2 - 17, 2.0, W / 2 + 17, 4.4, accent, 0.92);
  // title
  drawTextC(c, title, W / 2, titleY, titleScale, [242, 253, 255], {
    align: 'center', tracking: 1.4, gradient: [178, 234, 248], glow: 0.26, glowCol: [60, 200, 232], glowRadius: 5, shadow: 0.55,
  });
  // divider with centre diamond
  const dy = Math.round(titleY + 7 * titleScale + 4.4);
  line(c, W / 2 - 66, dy, W / 2 - 8, dy, 1.2, accent, { alpha: 0.62 });
  line(c, W / 2 + 8, dy, W / 2 + 66, dy, 1.2, accent, { alpha: 0.62 });
  fillPoly(c, [[W / 2, dy - 3], [W / 2 + 3, dy], [W / 2, dy + 3], [W / 2 - 3, dy]], accent, 0.9, true);
  // sublabel
  drawTextC(c, sub, W / 2, subY, subScale, [160, 218, 234], {
    align: 'center', tracking: 1.7, glow: 0.12, glowCol: [70, 190, 220], glowRadius: 3,
  });
  // bottom micro ticks
  const ty = H - 9;
  for (const dx of [-22, 0, 22]) {
    fillRect(c, W / 2 + dx - 5, ty, W / 2 + dx + 5, ty + 1.6, dx === 0 ? accent : [80, 140, 160], dx === 0 ? 0.8 : 0.55);
  }
  vignetteGrain(c, 0, 0, W, H, 0.2, 1.6, seed + 3);
  return c.png();
}

function buildLabels() {
  const out = {};
  const pumps = [['a1', 'PUMP A1'], ['a2', 'PUMP A2'], ['a3', 'PUMP A3']];
  pumps.forEach(([key, title], i) => {
    out[`label_${key}.png`] = buildNameplate({
      file: key, width: 256, height: 80, title, sub: 'CENTRIFUGAL PUMP',
      titleScale: 3.5, subScale: 1.45, titleY: 12, subY: 47.5, seed: 11 + i,
    });
  });
  [['f201', 'F-201'], ['f202', 'F-202']].forEach(([key, title], i) => {
    out[`label_${key}.png`] = buildNameplate({
      file: key, width: 256, height: 80, title, sub: 'FILTER VESSEL',
      titleScale: 4, subScale: 1.55, titleY: 9.5, subY: 47, seed: 21 + i,
    });
  });
  out['label_control.png'] = buildNameplate({
    file: 'control', width: 384, height: 80, title: 'CONTROL ROOM',
    sub: 'NX WATER  /  AUTHORIZED PERSONNEL ONLY', titleScale: 4, subScale: 1.35, titleY: 10, subY: 47.5, seed: 31,
  });
  out['label_hv.png'] = buildHvLabel();
  return out;
}

function buildHvLabel() {
  const W = 256;
  const H = 128;
  const c = new Canvas(W, H, [12, 13, 13]);
  // hazard-striped outer frame
  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const q = (((x + y) / 22) % 1 + 1) % 1;
      const dq = Math.min(q, Math.abs(q - 0.5), 1 - q) * 22 / Math.SQRT2;
      const m = clamp(dq + 0.5);
      const isY = q < 0.5 ? m : 1 - m;
      const n = fbm(x * 0.04 + 3, y * 0.08 + 6, 5, 3);
      const wear = clamp(0.66 + 0.42 * n, 0.3, 1.05);
      c.set(x, y, mul3(mix3([16, 17, 17], [230, 184, 40], isY), 0.84 + 0.26 * n + wear * 0.08));
    }
  }
  // white plate + red header band
  fillRR(c, 9.5, 9.5, 246.5, 118.5, 4, [236, 238, 232], 1);
  for (let y = 10; y < 64; y += 1) {
    const t = (y - 10) / 54;
    fillRect(c, 10, y, 246, y + 1, mix3([214, 36, 32], [172, 20, 24], t), 1);
  }
  fillRect(c, 10, 10, 246, 12, [250, 108, 92], 0.45);
  // white body texture / slight paper grain later
  strokeRR(c, 9.5, 9.5, 246.5, 118.5, 4, 1.5, [56, 22, 20], 0.7);
  // DANGER
  drawTextC(c, 'DANGER', 128, 22, 4, [250, 250, 244], {
    align: 'center', tracking: 1.5, shadow: 0.6,
  });
  // warning triangles each side of DANGER
  for (const tx of [35, 221]) {
    fillPoly(c, [[tx, 22], [tx + 11.5, 42], [tx - 11.5, 42]], [248, 248, 238], 0.98);
    fillRect(c, tx - 1.6, 28, tx + 1.6, 36.5, [188, 26, 28], 1);
    fillCircle(c, tx, 39.2, 1.7, [188, 26, 28], 1);
  }
  // HIGH VOLTAGE
  drawTextC(c, 'HIGH VOLTAGE', 128, 70, 2.8, [194, 26, 28], {
    align: 'center', tracking: 1.1, shadow: 0.28,
  });
  // micro legal line
  drawTextC(c, 'AUTHORIZED PERSONNEL ONLY', 128, 95, 1.15, [36, 38, 40], {
    align: 'center', tracking: 1.2,
  });
  line(c, 52, 110, 204, 110, 1.4, [188, 44, 38], { alpha: 0.5 });
  fillCircle(c, 128, 110, 2.4, [188, 44, 38], 0.7);
  // small corner rivets on the plate
  for (const [rx, ry] of [[15, 15], [241, 15], [15, 113], [241, 113]]) {
    fillCircle(c, rx, ry, 2.2, [60, 22, 20], 0.75);
    fillCircle(c, rx - 0.5, ry - 0.5, 0.8, [250, 232, 220], 0.5);
  }
  // wear: scratches + dust
  let seed = 0x51a7c0de;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  for (let i = 0; i < 16; i += 1) {
    const x = rnd() * W;
    const y = rnd() * H;
    const len = 8 + rnd() * 28;
    line(c, x, y, x + len, y + (rnd() - 0.5) * 5, 1, rnd() < 0.5 ? [255, 255, 250] : [20, 20, 18], { alpha: 0.08 + rnd() * 0.08 });
  }
  vignetteGrain(c, 0, 0, W, H, 0.24, 2.4, 41);
  return c.png();
}

// ---------------------------------------------------------------------------
// 8) EMBEDDED GLB DETAIL MAPS 256x256 鈥?gentle, tileable, grayscale-ish
// ---------------------------------------------------------------------------
function tileNoise(u, v, cx, cy, seed) {
  const x = u * cx;
  const y = v * cy;
  const xi = Math.floor(x);
  const yi = Math.floor(y);
  const fx = x - xi;
  const fy = y - yi;
  const sx = fx * fx * (3 - 2 * fx);
  const sy = fy * fy * (3 - 2 * fy);
  const wrap = (i, n) => ((i % n) + n) % n;
  const w = (i, j) => hash2(wrap(i, cx), wrap(j, cy), seed);
  const a = w(xi, yi);
  const b = w(xi + 1, yi);
  const cc = w(xi, yi + 1);
  const d = w(xi + 1, yi + 1);
  return a + (b - a) * sx + (cc - a) * sy + (a - b - cc + d) * sx * sy;
}

function tileFbm(u, v, baseCells, seed, octaves = 4) {
  let val = 0;
  let amp = 0.5;
  let tot = 0;
  let cells = baseCells;
  for (let o = 0; o < octaves; o += 1) {
    val += amp * tileNoise(u, v, cells, cells, seed + o * 101);
    tot += amp;
    amp *= 0.5;
    cells *= 2;
  }
  return val / tot;
}

/** Rescale a grayscale canvas to a target mean, then apply a faint cool tint. */
function finishDetail(c, target, tint = [0.988, 0.998, 1.014]) {
  const n = c.width * c.height * 3;
  let sum = 0;
  for (let i = 0; i < n; i += 1) sum += c.data[i];
  const k = (target * 255 * n) / Math.max(1, sum);
  let sumL = 0;
  for (let i = 0; i < n; i += 3) {
    const r = clampByte(c.data[i] * k * tint[0]);
    const g = clampByte(c.data[i + 1] * k * tint[1]);
    const b = clampByte(c.data[i + 2] * k * tint[2]);
    c.data[i] = r;
    c.data[i + 1] = g;
    c.data[i + 2] = b;
    sumL += 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  return sumL / (255 * c.width * c.height);
}

function buildPaintDetail() {
  const S = 256;
  const c = new Canvas(S, S, [0, 0, 0]);
  for (let y = 0; y < S; y += 1) {
    for (let x = 0; x < S; x += 1) {
      const u = (x + 0.5) / S;
      const v = (y + 0.5) / S;
      let f = 0.85;
      f += (tileFbm(u, v, 4, 71, 4) - 0.5) * 0.12;
      f += (tileFbm(u, v, 12, 83, 3) - 0.5) * 0.06;
      f += (tileNoise(u, v, 56, 4, 21) - 0.5) * 0.09; // vertical drip bands
      f += (tileNoise(u, v, 96, 3, 29) - 0.5) * 0.05;
      f += (tileNoise(u, v, 8, 8, 41) - 0.5) * 0.08; // worn / polished patches
      f += (hash2(x, y, 7) - 0.5) * 0.035;
      c.set(x, y, [f * 255, f * 255, f * 255]);
    }
  }
  // scuffs + scratches (short diagonal strokes, a few chips)
  let seed = 0x77a1c3d5;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  for (let i = 0; i < 42; i += 1) {
    const x = rnd() * S;
    const y = rnd() * S;
    const ang = rnd() * Math.PI;
    const len = 6 + rnd() * 24;
    const light = rnd() < 0.55;
    line(c, x, y, x + Math.cos(ang) * len, y + Math.sin(ang) * len, 0.9 + rnd() * 1.4, light ? [255, 255, 255] : [20, 22, 24], { alpha: 0.08 + rnd() * 0.12 });
  }
  for (let i = 0; i < 14; i += 1) {
    const x = rnd() * S;
    const y = rnd() * S;
    fillCircle(c, x, y, 1.2 + rnd() * 2.4, [40, 42, 44], 0.22 + rnd() * 0.15);
  }
  const mean = finishDetail(c, 0.85);
  console.error(`[details] paint_detail mean=${mean.toFixed(3)}`);
  return c.png();
}

function buildSteelDetail() {
  const S = 256;
  const c = new Canvas(S, S, [0, 0, 0]);
  for (let y = 0; y < S; y += 1) {
    for (let x = 0; x < S; x += 1) {
      const u = (x + 0.5) / S;
      const v = (y + 0.5) / S;
      let f = 0.80;
      f += (tileNoise(u, v, 2, 96, 77) - 0.5) * 0.17; // bold horizontal brush bands
      f += (tileNoise(u, v, 4, 200, 79) - 0.5) * 0.10; // fine brush
      f += (tileFbm(u, v, 3, 83, 4) - 0.5) * 0.12; // grime clouds
      f += (tileNoise(u, v, 6, 6, 87) - 0.5) * 0.07;
      f += (hash2(x, y, 9) - 0.5) * 0.02;
      c.set(x, y, [f * 255, f * 255, f * 255]);
    }
  }
  // full-width horizontal polish / smudge lines keep the horizontal brush read
  let seed = 0x2c3e4f50;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  for (let i = 0; i < 26; i += 1) {
    const y = Math.floor(rnd() * S);
    const light = rnd() < 0.5;
    fillRect(c, 0, y, S, y + 1 + Math.floor(rnd() * 2), light ? [255, 255, 255] : [16, 18, 20], 0.06 + rnd() * 0.08);
  }
  for (let i = 0; i < 10; i += 1) {
    const x = rnd() * S;
    const y = rnd() * S;
    fillCircle(c, x, y, 3 + rnd() * 8, [36, 34, 30], 0.06 + rnd() * 0.06);
  }
  const mean = finishDetail(c, 0.80, [0.992, 0.997, 1.01]);
  console.error(`[details] steel_detail mean=${mean.toFixed(3)}`);
  return c.png();
}

function buildRoofDetail() {
  const S = 256;
  const c = new Canvas(S, S, [0, 0, 0]);
  for (let y = 0; y < S; y += 1) {
    for (let x = 0; x < S; x += 1) {
      const u = (x + 0.5) / S;
      const v = (y + 0.5) / S;
      const rib = Math.cos(u * TAU * 16); // 16 vertical corrugation ribs
      let f = 0.85;
      f += rib * 0.08;
      f += Math.abs(rib) * 0.015;
      f += (tileFbm(u, v, 4, 61, 3) - 0.5) * 0.09;
      f += (tileNoise(u, v, 40, 3, 67) - 0.5) * 0.075; // vertical grime streaks
      f += (tileNoise(u, v, 8, 8, 73) - 0.5) * 0.05;
      f += (hash2(x, y, 3) - 0.5) * 0.028;
      // faint horizontal lap seam
      f -= Math.exp(-(((v - 0.5) / 0.016) ** 2)) * 0.07;
      c.set(x, y, [f * 255, f * 255, f * 255]);
    }
  }
  let seed = 0x3a4b5c6d;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  for (let i = 0; i < 22; i += 1) {
    const x = rnd() * S;
    const y = rnd() * S;
    line(c, x, y, x + (rnd() - 0.5) * 8, y + 14 + rnd() * 34, 1 + rnd() * 2, rnd() < 0.5 ? [255, 255, 255] : [22, 24, 26], { alpha: 0.05 + rnd() * 0.07 });
  }
  const mean = finishDetail(c, 0.85, [0.994, 1.0, 1.006]);
  console.error(`[details] roof_detail mean=${mean.toFixed(3)}`);
  return c.png();
}

function buildDetailMaps() {
  return {
    'paint_detail.png': buildPaintDetail(),
    'steel_detail.png': buildSteelDetail(),
    'roof_detail.png': buildRoofDetail(),
  };
}

// ---------------------------------------------------------------------------
// 9) HAZARD STRIPE 256x64 鈥?repeating yellow/black diagonal band
// ---------------------------------------------------------------------------
function buildHazardStripe() {
  const W = 256;
  const H = 64;
  const c = new Canvas(W, H, [0, 0, 0]);
  const period = 32; // divides 256, so the band tiles horizontally
  for (let y = 0; y < H; y += 1) {
    for (let x = 0; x < W; x += 1) {
      const q = (((x + y) / period) % 1 + 1) % 1;
      const dq = Math.min(q, Math.abs(q - 0.5), 1 - q) * period / Math.SQRT2;
      const m = clamp(dq + 0.5);
      const isY = q < 0.5 ? m : 1 - m;
      let col = mix3([14, 15, 15], [236, 188, 34], isY);
      const shade = 1.07 - 0.24 * (y / (H - 1));
      const n = fbm(x * 0.035 + 2, y * 0.075 + 5, 5, 3);
      const k = clamp(0.6 + 0.52 * n, 0.32, 1.08);
      col = mul3(col, shade * k);
      // chipped paint reveals dark primer
      const chip = smooth(0.62, 0.8, fbm(x * 0.09 + 9, y * 0.13 + 2, 11, 2));
      col = mix3(col, [22, 24, 22], chip * 0.45);
      c.set(x, y, col);
    }
  }
  let seed = 0x6d5c4b3a;
  const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
  for (let i = 0; i < 22; i += 1) {
    const x = rnd() * W;
    const y = rnd() * H;
    const len = 8 + rnd() * 34;
    line(c, x, y, x + len, y + (rnd() - 0.5) * 3, 1, rnd() < 0.5 ? [150, 148, 130] : [8, 9, 9], { alpha: 0.08 + rnd() * 0.1 });
  }
  // soft edge shadow top/bottom
  for (let x = 0; x < W; x += 1) {
    for (let k = 0; k < 3; k += 1) {
      scalePx(c, x, k, 0.72 + 0.1 * k);
      scalePx(c, x, H - 1 - k, 0.72 + 0.1 * k);
    }
  }
  vignetteGrain(c, 0, 0, W, H, 0.12, 2.0, 5);
  return { 'hazard_stripe.png': c.png() };
}

main();
