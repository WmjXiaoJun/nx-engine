#!/usr/bin/env node
/**
 * Generates the flagship "North Booster Pump Hall" digital-twin demo:
 *   - assets/models/nx/facility/north_booster_hall.glb
 *   - demos/scenes/digital-twin-pump-hall.json
 *
 * Prerequisite textures: run `node tools/generate-facility-textures.mjs` first
 * (original procedural PNGs under assets/textures/nx/facility/).
 *
 * Zero npm dependencies; deterministic. All geometry and imagery are original
 * procedural content created for NX.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUT_DIR = path.join(ROOT, 'assets', 'models', 'nx', 'facility');
const OUT = path.join(OUT_DIR, 'north_booster_hall.glb');
const TEX_DIR = path.join(ROOT, 'assets', 'textures', 'nx', 'facility');
const SCENE = path.join(ROOT, 'demos', 'scenes', 'digital-twin-pump-hall.json');

const readTexture = (name) => {
  const file = path.join(TEX_DIR, name);
  if (!fs.existsSync(file)) throw new Error(`missing facility texture ${file}; run tools/generate-facility-textures.mjs first`);
  return fs.readFileSync(file);
};

// ---------------------------------------------------------------------------
// Geometry primitives
// ---------------------------------------------------------------------------
function box(sx, sy, sz) {
  const hx = sx / 2;
  const hy = sy / 2;
  const hz = sz / 2;
  const faces = [
    { n: [1, 0, 0], v: [[1, -1, -1], [1, 1, -1], [1, 1, 1], [1, -1, 1]] },
    { n: [-1, 0, 0], v: [[-1, -1, 1], [-1, 1, 1], [-1, 1, -1], [-1, -1, -1]] },
    { n: [0, 1, 0], v: [[-1, 1, -1], [-1, 1, 1], [1, 1, 1], [1, 1, -1]] },
    { n: [0, -1, 0], v: [[-1, -1, 1], [-1, -1, -1], [1, -1, -1], [1, -1, 1]] },
    { n: [0, 0, 1], v: [[-1, -1, 1], [1, -1, 1], [1, 1, 1], [-1, 1, 1]] },
    { n: [0, 0, -1], v: [[1, -1, -1], [-1, -1, -1], [-1, 1, -1], [1, 1, -1]] },
  ];
  const positions = [];
  const normals = [];
  const uvs = [];
  const indices = [];
  // Bevy/glTF image origin is top-left: v=0 is the top of the PNG.
  const uv = [[0, 1], [1, 1], [1, 0], [0, 0]];
  for (const face of faces) {
    const base = positions.length / 3;
    for (let i = 0; i < 4; i += 1) {
      positions.push(face.v[i][0] * hx, face.v[i][1] * hy, face.v[i][2] * hz);
      normals.push(...face.n);
      uvs.push(...uv[i]);
    }
    indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }
  return { positions, normals, uvs, indices };
}

function cylinder(radius, height, segments = 20) {
  const positions = [];
  const normals = [];
  const uvs = [];
  const indices = [];
  const half = height / 2;
  for (let i = 0; i <= segments; i += 1) {
    const a = (i / segments) * Math.PI * 2;
    const cx = Math.cos(a);
    const cz = Math.sin(a);
    positions.push(radius * cx, -half, radius * cz);
    normals.push(cx, 0, cz);
    uvs.push(i / segments, 0);
    positions.push(radius * cx, half, radius * cz);
    normals.push(cx, 0, cz);
    uvs.push(i / segments, 1);
  }
  for (let i = 0; i < segments; i += 1) {
    const bottom0 = i * 2;
    const top0 = bottom0 + 1;
    const bottom1 = bottom0 + 2;
    const top1 = bottom0 + 3;
    indices.push(bottom0, top0, top1, bottom0, top1, bottom1);
  }
  const topCenter = positions.length / 3;
  positions.push(0, half, 0);
  normals.push(0, 1, 0);
  uvs.push(0.5, 0.5);
  const topRing = positions.length / 3;
  for (let i = 0; i <= segments; i += 1) {
    const a = (i / segments) * Math.PI * 2;
    positions.push(radius * Math.cos(a), half, radius * Math.sin(a));
    normals.push(0, 1, 0);
    uvs.push(0.5 + 0.5 * Math.cos(a), 0.5 + 0.5 * Math.sin(a));
  }
  for (let i = 0; i < segments; i += 1) indices.push(topCenter, topRing + i + 1, topRing + i);
  const bottomCenter = positions.length / 3;
  positions.push(0, -half, 0);
  normals.push(0, -1, 0);
  uvs.push(0.5, 0.5);
  const bottomRing = positions.length / 3;
  for (let i = 0; i <= segments; i += 1) {
    const a = (i / segments) * Math.PI * 2;
    positions.push(radius * Math.cos(a), -half, radius * Math.sin(a));
    normals.push(0, -1, 0);
    uvs.push(0.5 + 0.5 * Math.cos(a), 0.5 - 0.5 * Math.sin(a));
  }
  for (let i = 0; i < segments; i += 1) indices.push(bottomCenter, bottomRing + i, bottomRing + i + 1);
  return { positions, normals, uvs, indices };
}

function sphere(radius, lat = 12, lon = 20) {
  const positions = [];
  const normals = [];
  const uvs = [];
  const indices = [];
  for (let i = 0; i <= lat; i += 1) {
    const phi = -Math.PI / 2 + (Math.PI * i) / lat;
    const y = Math.sin(phi);
    const r = Math.cos(phi);
    for (let j = 0; j <= lon; j += 1) {
      const a = (2 * Math.PI * j) / lon;
      const x = Math.cos(a) * r;
      const z = Math.sin(a) * r;
      positions.push(radius * x, radius * y, radius * z);
      normals.push(x, y, z);
      uvs.push(j / lon, i / lat);
    }
  }
  for (let i = 0; i < lat; i += 1) {
    for (let j = 0; j < lon; j += 1) {
      const a = i * (lon + 1) + j;
      const b = a + 1;
      const c = a + lon + 1;
      const d = c + 1;
      indices.push(a, c, b, b, c, d);
    }
  }
  return { positions, normals, uvs, indices };
}

function torus(majorR, minorR, majorSeg = 36, minorSeg = 8) {
  const positions = [];
  const normals = [];
  const uvs = [];
  const indices = [];
  for (let i = 0; i <= majorSeg; i += 1) {
    const u = (i / majorSeg) * Math.PI * 2;
    const cu = Math.cos(u);
    const su = Math.sin(u);
    for (let j = 0; j <= minorSeg; j += 1) {
      const v = (j / minorSeg) * Math.PI * 2;
      const cv = Math.cos(v);
      const sv = Math.sin(v);
      positions.push((majorR + minorR * cv) * cu, minorR * sv, (majorR + minorR * cv) * su);
      normals.push(cv * cu, sv, cv * su);
      uvs.push(i / majorSeg, j / minorSeg);
    }
  }
  for (let i = 0; i < majorSeg; i += 1) {
    for (let j = 0; j < minorSeg; j += 1) {
      const a = i * (minorSeg + 1) + j;
      const b = (i + 1) * (minorSeg + 1) + j;
      const c = (i + 1) * (minorSeg + 1) + j + 1;
      const d = i * (minorSeg + 1) + j + 1;
      indices.push(a, d, b, b, d, c);
    }
  }
  return { positions, normals, uvs, indices };
}

// Unit floor quad (y=0): u along +x, v along +z, +Y normal.
function floorQuad() {
  return {
    positions: [-0.5, 0, -0.5, -0.5, 0, 0.5, 0.5, 0, 0.5, 0.5, 0, -0.5],
    normals: [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0],
    uvs: [0, 0, 0, 1, 1, 1, 1, 0],
    indices: [0, 1, 2, 0, 2, 3],
  };
}

// Unit vertical quad facing +Z: u along +x, v along +y.
function wallQuad() {
  return {
    positions: [-0.5, -0.5, 0, 0.5, -0.5, 0, 0.5, 0.5, 0, -0.5, 0.5, 0],
    normals: [0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1],
    uvs: [0, 1, 1, 1, 1, 0, 0, 0],
    indices: [0, 1, 2, 0, 2, 3],
  };
}

// ---------------------------------------------------------------------------
// GLB builder
// ---------------------------------------------------------------------------
const builder = {
  bytes: [],
  length: 0,
  bufferViews: [],
  accessors: [],
  meshes: [],
};
const nodes = [];

function align4() {
  const padding = (4 - (builder.length % 4)) % 4;
  if (padding > 0) {
    builder.bytes.push(Buffer.alloc(padding));
    builder.length += padding;
  }
}

function addBufferView(typedArray, target) {
  align4();
  const bytes = Buffer.isBuffer(typedArray)
    ? typedArray
    : Buffer.from(typedArray.buffer, typedArray.byteOffset, typedArray.byteLength);
  const offset = builder.length;
  builder.bytes.push(bytes);
  builder.length += bytes.length;
  builder.bufferViews.push({ buffer: 0, byteOffset: offset, byteLength: bytes.length, target });
  return builder.bufferViews.length - 1;
}

function addAccessor(typedArray, { type, componentType, count, target, min, max }) {
  const bufferView = addBufferView(typedArray, target);
  const accessor = { bufferView, componentType, count, type };
  if (min) accessor.min = min;
  if (max) accessor.max = max;
  builder.accessors.push(accessor);
  return builder.accessors.length - 1;
}

function addMesh(name, geometry, materialIndex) {
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < geometry.positions.length; i += 3) {
    for (let axis = 0; axis < 3; axis += 1) {
      min[axis] = Math.min(min[axis], geometry.positions[i + axis]);
      max[axis] = Math.max(max[axis], geometry.positions[i + axis]);
    }
  }
  const position = addAccessor(Float32Array.from(geometry.positions), {
    type: 'VEC3',
    componentType: 5126,
    count: geometry.positions.length / 3,
    target: 34962,
    min,
    max,
  });
  const normal = addAccessor(Float32Array.from(geometry.normals), {
    type: 'VEC3',
    componentType: 5126,
    count: geometry.normals.length / 3,
    target: 34962,
  });
  const texcoord = addAccessor(Float32Array.from(geometry.uvs), {
    type: 'VEC2',
    componentType: 5126,
    count: geometry.uvs.length / 2,
    target: 34962,
  });
  let indexAccessor = null;
  if (geometry.indices) {
    indexAccessor = addAccessor(Uint32Array.from(geometry.indices), {
      type: 'SCALAR',
      componentType: 5125,
      count: geometry.indices.length,
      target: 34963,
    });
  }
  const primitive = {
    attributes: { POSITION: position, NORMAL: normal, TEXCOORD_0: texcoord },
    material: materialIndex,
  };
  if (indexAccessor !== null) primitive.indices = indexAccessor;
  builder.meshes.push({ name, primitives: [primitive] });
  return builder.meshes.length - 1;
}

const Q_X90 = [0.7071067811865476, 0, 0, 0.7071067811865476];
const Q_Z90 = [0, 0, 0.7071067811865476, 0.7071067811865476];
function qY(deg) {
  const half = (deg * Math.PI) / 360;
  return [0, Math.sin(half), 0, Math.cos(half)];
}
function qX(deg) {
  const half = (deg * Math.PI) / 360;
  return [Math.sin(half), 0, 0, Math.cos(half)];
}

// ---------------------------------------------------------------------------
// Materials
// ---------------------------------------------------------------------------
const materials = [];
const MAT = {};
function defineMat(key, name, baseColor, metallic, roughness, extra = {}) {
  MAT[key] = materials.length;
  materials.push({
    name,
    pbrMetallicRoughness: { baseColorFactor: baseColor, metallicFactor: metallic, roughnessFactor: roughness },
    ...extra,
  });
}

// Structural / equipment materials.
defineMat('concrete', 'Concrete plinth', [0.29, 0.3, 0.32, 1], 0.0, 0.86);
defineMat('steel_dark', 'Dark structural steel', [0.06, 0.075, 0.095, 1], 0.8, 0.44);
defineMat('steel_light', 'Brushed galvanized steel', [0.52, 0.57, 0.62, 1], 0.92, 0.28);
defineMat('steel_pipe', 'Painted steel pipe', [0.27, 0.34, 0.4, 1], 0.72, 0.34);
defineMat('motor_blue', 'Motor enamel blue', [0.015, 0.12, 0.42, 1], 0.55, 0.3);
defineMat('motor_blue_light', 'Motor rib blue', [0.04, 0.24, 0.62, 1], 0.55, 0.3);
defineMat('pump_teal', 'Pump enamel teal', [0.02, 0.25, 0.34, 1], 0.55, 0.32);
defineMat('pump_teal_dark', 'Pump hub dark teal', [0.012, 0.14, 0.2, 1], 0.62, 0.36);
defineMat('painted_blue', 'Industrial pipe blue', [0.025, 0.16, 0.38, 1], 0.48, 0.34);
defineMat('painted_orange', 'Industrial pipe orange', [0.75, 0.26, 0.04, 1], 0.45, 0.38);
defineMat('safety_yellow', 'Safety yellow', [0.95, 0.63, 0.035, 1], 0.22, 0.42);
defineMat('safety_orange', 'Coupling guard orange', [0.92, 0.28, 0.035, 1], 0.3, 0.36);
defineMat('valve_red', 'Valve handwheel red', [0.55, 0.045, 0.03, 1], 0.35, 0.38);
defineMat('rubber_black', 'Rubber black', [0.014, 0.016, 0.018, 1], 0.0, 0.82);
defineMat('glass_dark', 'Dark window glass', [0.004, 0.018, 0.028, 1], 0.5, 0.1);
defineMat('cabin_paint', 'Electrical cabinet paint', [0.075, 0.105, 0.15, 1], 0.42, 0.4);
defineMat('roof_dark', 'Roof steel', [0.035, 0.045, 0.055, 1], 0.55, 0.5);
defineMat('gauge_strip', 'Tank level gauge strip', [0.02, 0.08, 0.09, 1], 0.0, 0.35, {
  emissiveFactor: [0.06, 0.65, 0.75],
});
defineMat('lamp_cool', 'Cool linear luminaire', [0.8, 0.9, 1, 1], 0.0, 0.35, {
  emissiveFactor: [1.25, 1.55, 1.9],
});
defineMat('lamp_warm', 'Warm wall lamp', [1.0, 0.75, 0.45, 1], 0.0, 0.35, {
  emissiveFactor: [1.6, 0.9, 0.4],
});
defineMat('holo_cyan', 'Holographic cyan emitter', [0.015, 0.15, 0.19, 1], 0.0, 0.34, {
  emissiveFactor: [0.12, 0.95, 1.25],
});
defineMat('holo_dim', 'Holographic dim blue', [0.008, 0.055, 0.075, 1], 0.0, 0.38, {
  emissiveFactor: [0.035, 0.3, 0.4],
});
defineMat('holo_warm', 'Holographic amber accents', [0.15, 0.06, 0.01, 1], 0.0, 0.34, {
  emissiveFactor: [0.95, 0.42, 0.08],
});

// Hall surfaces: external texture maps are attached after images/textures exist.
defineMat('hall_floor', 'Wet polished concrete floor', [1, 1, 1, 1], 1.0, 1.0);
defineMat('hall_backwall', 'Back wall - windows and cladding', [1, 1, 1, 1], 0.0, 0.8);
defineMat('hall_leftwall', 'Left wall - windows and cladding', [1, 1, 1, 1], 0.0, 0.8);
defineMat('hall_rightwall', 'Right wall - cladding', [1, 1, 1, 1], 0.0, 0.8);

const GEOM = {
  cube: () => box(1, 1, 1),
  cyl: () => cylinder(0.5, 1, 24),
  sphere: () => sphere(0.5, 12, 20),
  ring_thin: () => torus(0.5, 0.012, 44, 6),
  ring_hand: () => torus(0.5, 0.07, 28, 8),
  quad: () => floorQuad(),
};
const wallGeom = () => wallQuad();
const meshCache = new Map();
function meshFor(kind, matKey) {
  const key = `${kind}:${matKey}`;
  if (!meshCache.has(key)) {
    const geometry = kind === 'wallquad' ? wallGeom() : (GEOM[kind] ?? GEOM.cube)();
    meshCache.set(key, addMesh(`${kind}_${matKey}`, geometry, MAT[matKey]));
  }
  return meshCache.get(key);
}

function addNode(name, kind, matKey, pos, opts = {}) {
  const node = { name, mesh: meshFor(kind, matKey), translation: pos };
  if (opts.rotation) node.rotation = opts.rotation;
  if (opts.scale) node.scale = opts.scale;
  nodes.push(node);
}
function boxNode(name, matKey, pos, size, opts = {}) {
  addNode(name, 'cube', matKey, pos, { scale: size, rotation: opts.rotation });
}
function cyl(name, matKey, pos, diameter, height, axis = 'y', opts = {}) {
  let rotation = opts.rotation;
  if (!rotation && axis === 'x') rotation = Q_Z90;
  if (!rotation && axis === 'z') rotation = Q_X90;
  addNode(name, 'cyl', matKey, pos, { scale: [diameter, height, diameter], rotation });
}
function sphereNode(name, matKey, pos, size, opts = {}) {
  addNode(name, 'sphere', matKey, pos, { scale: size, rotation: opts.rotation });
}
function ringNode(name, matKey, pos, diameter, opts = {}) {
  addNode(name, opts.handwheel ? 'ring_hand' : 'ring_thin', matKey, pos, {
    scale: [diameter, diameter, diameter],
    rotation: opts.rotation,
  });
}
function quadNode(name, matKey, pos, size, rotation) {
  addNode(name, 'wallquad', matKey, pos, { scale: size, rotation });
}

// ---------------------------------------------------------------------------
// Hall envelope, structure and environment
// ---------------------------------------------------------------------------
const HALL = { x: 11.6, zBack: -8.75, zFront: 12.2, height: 8.2, roofY: 8.62 };
const CAM = [9.35, 4.7, 10.35];
const CAM_TARGET = [0.1, 2.3, 0.1];

function buildHall() {
  // 30 x 22 m wet concrete floor, 22 m wide / 8.2 m tall wall panels.
  addNode('HallFloor', 'quad', 'hall_floor', [0, 0, 0], { scale: [30, 1, 22] });
  quadNode('HallBackWall', 'hall_backwall', [0, 4.1, HALL.zBack], [22, HALL.height, 1]);
  quadNode('HallLeftWall', 'hall_leftwall', [-HALL.x, 4.1, 1.0], [22, HALL.height, 1], qY(90));
  quadNode('HallRightWall', 'hall_rightwall', [HALL.x, 4.1, 1.0], [22, HALL.height, 1], qY(-90));
  boxNode('HallRoof', 'roof_dark', [0, HALL.roofY, 0], [27.5, 0.32, 23.8]);

  // Roof trusses.
  for (let i = 0; i < 6; i += 1) {
    const z = -7.2 + i * 3.3;
    boxNode(`RoofTruss_${i}`, 'steel_dark', [0, 8.22, z], [22.8, 0.3, 0.16]);
  }
  for (let i = 0; i < 5; i += 1) {
    const x = -10.4 + i * 5.2;
    boxNode(`RoofCrossBeam_${i}`, 'steel_dark', [x, 8.28, 0.2], [0.18, 0.22, 20.2]);
  }
  // Hanging ties / hangers from roof.
  for (const x of [-8.8, -4.4, 0, 4.4, 8.8]) {
    for (const z of [-5.2, 2.6]) {
      boxNode(`RoofHanger_${x}_${z}`, 'steel_dark', [x, 7.4, z], [0.06, 1.6, 0.06]);
    }
  }

  // Structural columns along left and right walls.
  for (const x of [-11.05, 11.05]) {
    for (const z of [-8.0, -5.3, -2.6, 0.1, 2.8, 5.5, 8.2]) {
      boxNode(`Column_${x}_${z}`, 'steel_dark', [x, 4.1, z], [0.34, 8.2, 0.34]);
      boxNode(`ColumnBase_${x}_${z}`, 'steel_dark', [x, 0.12, z], [0.52, 0.2, 0.52]);
    }
  }
  // Back-wall pilasters between window bays.
  for (const x of [-9.5, -4.7, 0.1, 4.9, 9.7]) {
    boxNode(`BackPilaster_${x}`, 'steel_dark', [x, 4.1, -8.48], [0.3, 8.2, 0.24]);
  }
  // High-level steel wall beams.
  for (const y of [2.65, 5.95]) {
    boxNode(`BackWallBeam_${y}`, 'steel_dark', [0, y, -8.46], [21.8, 0.18, 0.16]);
  }
  // Concrete wall skirting.
  boxNode('BackSkirt', 'concrete', [0, 0.32, -8.5], [21.8, 0.64, 0.16]);
  boxNode('LeftSkirt', 'concrete', [-11.38, 0.32, 1.0], [0.16, 0.64, 20.8]);

  // Mezzanine walkway along the back wall, with steel railings.
  boxNode('MezzDeck', 'steel_dark', [0, 4.02, -7.86], [22.4, 0.1, 1.72]);
  boxNode('MezzFrontBeam', 'steel_dark', [0, 3.95, -7.02], [22.4, 0.2, 0.14]);
  boxNode('MezzMidBeam', 'steel_dark', [0, 3.9, -8.62], [22.4, 0.2, 0.12]);
  for (const x of [-10.2, -5.2, -0.2, 4.8, 9.8]) {
    boxNode(`MezzPost_${x}`, 'steel_dark', [x, 1.97, -7.15], [0.14, 3.94, 0.14]);
  }
  // Railing posts, rails and kick plate at z=-7.02.
  for (let i = 0; i <= 15; i += 1) {
    const x = -10.9 + i * 1.456;
    boxNode(`RailPost_${i}`, 'steel_light', [x, 4.6, -6.96], [0.052, 1.12, 0.052]);
  }
  boxNode('RailTop', 'steel_light', [0, 5.16, -6.96], [22.1, 0.055, 0.055]);
  boxNode('RailMid', 'steel_light', [0, 4.62, -6.96], [22.1, 0.038, 0.038]);
  boxNode('RailKick', 'steel_dark', [0, 4.18, -6.96], [22.1, 0.22, 0.035]);

  // Stair/ladder to the mezzanine on the far left (simple industrial rails).
  for (let i = 0; i < 10; i += 1) {
    const t = i / 9;
    const y = 0.55 + t * 3.4;
    const z = -3.8 - t * 3.1;
    boxNode(`MeezStairStep_${i}`, 'steel_dark', [-10.45, y, z], [0.78, 0.055, 0.3]);
  }
  for (const sx of [-10.86, -10.04]) {
    boxNode(`MeezStairRail_${sx}`, 'steel_light', [sx, 2.45, -5.35], [0.05, 2.4, 4.1], { rotation: qX(-40) });
  }

  // Hanging linear luminaires (cool LED bars).
  for (const [i, x] of [-6.6, -2.2, 2.2, 6.6].entries()) {
    for (const z of [-5.4, 0.4]) {
      boxNode(`LampHousing_${i}_${z}`, 'steel_dark', [x, 6.64, z], [2.25, 0.12, 0.34]);
      boxNode(`LampEmit_${i}_${z}`, 'lamp_cool', [x, 6.565, z], [2.05, 0.04, 0.22]);
      for (const dx of [-0.85, 0.85]) {
        boxNode(`LampRod_${i}_${z}_${dx}`, 'steel_dark', [x + dx, 7.35, z], [0.035, 1.35, 0.035]);
      }
    }
  }
  // Wall lamps over the back wall (emissive bars) to warm the steelwork.
  for (const x of [-7.8, -1.8, 4.2]) {
    boxNode(`WallLamp_${x}`, 'lamp_warm', [x, 6.05, -8.4], [1.4, 0.075, 0.08]);
  }

  // Overhead service pipes running across the back of the hall.
  for (const spec of [
    ['OverheadPipeBlue', 'painted_blue', 6.55, -7.35, 0.17, 21.2],
    ['OverheadPipeOrange', 'painted_orange', 6.9, -7.15, 0.13, 21.2],
    ['OverheadPipeSteel', 'steel_pipe', 7.2, -7.42, 0.12, 21.2],
  ]) {
    const [name, mat, y, z, dia, len] = spec;
    cyl(name, mat, [0, y, z], dia, len, 'x');
    for (const x of [-9.4, -4.8, 0, 4.8, 9.4]) {
      cyl(`${name}Flange_${x}`, 'steel_light', [x, y, z], dia * 1.6, 0.075, 'x');
      boxNode(`${name}Hanger_${x}`, 'steel_dark', [x, y + 0.5, z], [0.045, 1.0, 0.045]);
    }
  }
  // Wall-mounted cable tray, left wall.
  boxNode('CableTray', 'steel_dark', [-11.2, 6.55, 1.2], [0.32, 0.08, 18.2]);
  for (let i = 0; i < 8; i += 1) {
    boxNode(`CableTrayBracket_${i}`, 'steel_dark', [-11.18, 6.35, -7.0 + i * 2.4], [0.5, 0.06, 0.08]);
  }
  for (const z of [-6.2, -1.2, 4.2, 8.8]) {
    cyl(`Cable_${z}_a`, 'rubber_black', [-11.14, 6.67, z], 0.07, 18.2, 'z');
    cyl(`Cable_${z}_b`, 'rubber_black', [-11.05, 6.67, z + 0.2], 0.05, 18.2, 'z');
  }
}

// ---------------------------------------------------------------------------
// Three large pump trains
// ---------------------------------------------------------------------------
const PUMPS = [
  { key: 'a', x: -5.25, z: -0.15 },
  { key: 'b', x: 0.0, z: 0.35 },
  { key: 'c', x: 5.25, z: 0.85 },
];

function buildPump(p) {
  const { key, x: cx, z: cz } = p;
  const axisY = 0.92;
  const tag = key.toUpperCase();

  // Concrete inertia block + steel skid.
  boxNode(`Plinth_${tag}`, 'concrete', [cx, 0.125, cz], [4.95, 0.25, 1.95]);
  boxNode(`PlinthTop_${tag}`, 'concrete', [cx, 0.255, cz], [4.85, 0.02, 1.85]);
  for (const dz of [-0.56, 0.56]) {
    boxNode(`SkidRail_${tag}_${dz}`, 'steel_dark', [cx, 0.33, cz + dz], [4.55, 0.14, 0.13]);
  }
  for (const dx of [-1.85, 0, 1.85]) {
    boxNode(`SkidCross_${tag}_${dx}`, 'steel_dark', [cx + dx, 0.33, cz], [0.14, 0.14, 1.3]);
  }
  // Safety toe strips on the plinth edges.
  for (const dz of [-0.985, 0.985]) {
    boxNode(`PlinthTape_${tag}_${dz}`, 'safety_yellow', [cx, 0.257, cz + dz], [4.9, 0.012, 0.045]);
  }

  // Pump motor (axis along X, fan end towards +X / camera).
  cyl(`Motor_${tag}`, 'motor_blue', [cx + 1.05, axisY, cz], 0.96, 1.4, 'x');
  for (let i = 0; i < 7; i += 1) {
    cyl(`MotorFin_${tag}_${i}`, 'motor_blue_light', [cx + 0.5 + i * 0.17, axisY, cz], 1.01, 0.04, 'x');
  }
  cyl(`MotorFanCowl_${tag}`, 'steel_dark', [cx + 1.86, axisY, cz], 1.04, 0.24, 'x');
  cyl(`MotorFanGrille_${tag}`, 'rubber_black', [cx + 1.995, axisY, cz], 0.82, 0.025, 'x');
  for (let i = 0; i < 6; i += 1) {
    const a = (i / 6) * Math.PI * 2;
    boxNode(`MotorGrilleSpoke_${tag}_${i}`, 'steel_dark', [cx + 2.015, axisY + 0.29 * Math.cos(a), cz + 0.29 * Math.sin(a)], [0.018, 0.035, 0.035]);
  }
  boxNode(`MotorTerminal_${tag}`, 'motor_blue_light', [cx + 1.0, axisY + 0.56, cz], [0.38, 0.26, 0.36]);
  boxNode(`MotorTerminalLid_${tag}`, 'steel_dark', [cx + 1.0, axisY + 0.705, cz], [0.42, 0.035, 0.4]);
  for (const dx of [0.62, 1.48]) {
    for (const dz of [-0.32, 0.32]) {
      boxNode(`MotorFoot_${tag}_${dx}_${dz}`, 'steel_dark', [cx + dx, 0.43, cz + dz], [0.24, 0.16, 0.18]);
    }
  }

  // Coupling guard + shaft.
  boxNode(`CouplingGuard_${tag}`, 'safety_orange', [cx - 0.14, axisY - 0.02, cz], [0.82, 0.38, 0.42]);
  cyl(`CouplingShaft_${tag}`, 'steel_light', [cx - 0.14, axisY, cz], 0.28, 0.8, 'x');

  // Volute casing and flanges.
  cyl(`PumpVolute_${tag}`, 'pump_teal', [cx - 0.9, axisY, cz], 1.24, 0.62, 'x');
  cyl(`PumpBackFlange_${tag}`, 'pump_teal_dark', [cx - 0.57, axisY, cz], 1.36, 0.075, 'x');
  cyl(`PumpFrontFlange_${tag}`, 'pump_teal_dark', [cx - 1.24, axisY, cz], 1.36, 0.075, 'x');
  cyl(`PumpFrontCover_${tag}`, 'pump_teal_dark', [cx - 1.36, axisY, cz], 0.68, 0.2, 'x');
  cyl(`PumpHubCap_${tag}`, 'steel_light', [cx - 1.5, axisY, cz], 0.3, 0.1, 'x');
  for (let i = 0; i < 8; i += 1) {
    const a = (i / 8) * Math.PI * 2;
    cyl(`PumpBolt_${tag}_${i}`, 'steel_light', [cx - 1.445, axisY + 0.51 * Math.cos(a), cz + 0.51 * Math.sin(a)], 0.075, 0.06, 'x');
  }

  // Suction path: pump -> floor-level header at z=-2.25.
  cyl(`SuctionPipe_${tag}`, 'painted_blue', [cx - 1.84, axisY, cz], 0.34, 1.22, 'x');
  for (const x of [cx - 1.27, cx - 2.39]) {
    cyl(`SuctionFlange_${tag}_${x}`, 'steel_light', [x, axisY, cz], 0.52, 0.07, 'x');
  }
  sphereNode(`SuctionElbowHigh_${tag}`, 'painted_blue', [cx - 2.48, axisY, cz], [0.38, 0.38, 0.38]);
  cyl(`SuctionDrop_${tag}`, 'painted_blue', [cx - 2.48, 0.685, cz], 0.34, 0.47, 'y');
  sphereNode(`SuctionElbowLow_${tag}`, 'painted_blue', [cx - 2.48, 0.42, cz], [0.38, 0.38, 0.38]);
  cyl(`SuctionReturn_${tag}`, 'painted_blue', [cx - 2.48, 0.42, (cz - 2.25) / 2], 0.34, Math.abs(cz + 2.25), 'z');
  sphereNode(`SuctionHeaderTee_${tag}`, 'painted_blue', [cx - 2.48, 0.42, -2.25], [0.44, 0.44, 0.44]);

  // Discharge riser, gate valve and return to the top header.
  cyl(`DischargeRiser_${tag}`, 'painted_blue', [cx - 0.9, 2.2, cz], 0.32, 1.32, 'y');
  cyl(`DischargeFlangeLow_${tag}`, 'steel_light', [cx - 0.9, 1.58, cz], 0.5, 0.07, 'y');
  cyl(`DischargeFlangeHigh_${tag}`, 'steel_light', [cx - 0.9, 2.74, cz], 0.5, 0.07, 'y');
  boxNode(`GateValveBody_${tag}`, 'steel_dark', [cx - 0.9, 2.2, cz], [0.42, 0.38, 0.4]);
  cyl(`GateValveBonnet_${tag}`, 'steel_dark', [cx - 0.9, 2.42, cz], 0.25, 0.16, 'y');
  cyl(`GateValveStem_${tag}`, 'steel_light', [cx - 0.9, 2.56, cz], 0.07, 0.3, 'y');
  ringNode(`GateValveWheel_${tag}`, 'valve_red', [cx - 0.9, 2.7, cz], 0.46, { handwheel: true });
  sphereNode(`DischargeElbowHigh_${tag}`, 'painted_blue', [cx - 0.9, 2.86, cz], [0.36, 0.36, 0.36]);
  cyl(`DischargeReturn_${tag}`, 'painted_blue', [cx - 0.9, 2.86, (cz - 2.65) / 2], 0.32, Math.abs(cz + 2.65), 'z');
  sphereNode(`DischargeHeaderTee_${tag}`, 'painted_blue', [cx - 0.9, 2.86, -2.65], [0.44, 0.44, 0.44]);

  // Gauge mounting stub (the dial face is a scene entity using gauge_dial.png).
  cyl(`GaugeStub_${tag}`, 'steel_dark', [cx - 0.9, 2.0, cz + 0.15], 0.28, 0.16, 'z');

  // Holographic scan rings around the front hub and tick marks on the floor.
  ringNode(`PumpHoloRingInner_${tag}`, 'holo_cyan', [cx - 1.52, axisY, cz], 1.72, { rotation: Q_Z90 });
  ringNode(`PumpHoloRingOuter_${tag}`, 'holo_dim', [cx - 1.56, axisY, cz], 1.98, { rotation: Q_Z90 });
  for (const [dy, dz] of [[0.86, 0], [-0.86, 0], [0, 0.86], [0, -0.86]]) {
    sphereNode(`PumpHoloNode_${tag}_${dy}_${dz}`, 'holo_cyan', [cx - 1.55, axisY + dy, cz + dz], [0.065, 0.065, 0.065]);
  }
  ringNode(`FloorRingOuter_${tag}`, 'holo_cyan', [cx, 0.022, cz], 4.52);
  ringNode(`FloorRingInner_${tag}`, 'holo_dim', [cx, 0.024, cz], 3.74);
  for (let i = 0; i < 20; i += 1) {
    const a = (i / 20) * Math.PI * 2;
    const r = 2.26;
    const marker = i % 5 === 0 ? 'holo_warm' : 'holo_cyan';
    boxNode(`FloorRingTick_${tag}_${i}`, marker, [cx + r * Math.cos(a), 0.026, cz + r * Math.sin(a)], [i % 5 === 0 ? 0.075 : 0.045, 0.006, i % 5 === 0 ? 0.16 : 0.1], { rotation: qY(90 - (a * 180) / Math.PI) });
  }
}

function buildPumpHeaders() {
  cyl('SuctionHeader', 'painted_blue', [0, 0.42, -2.25], 0.42, 15.6, 'x');
  cyl('DischargeHeader', 'painted_blue', [0, 2.86, -2.65], 0.42, 15.2, 'x');
  for (const x of [-7.2, -3.6, 0, 3.6, 7.2]) {
    cyl(`SuctionHeaderFlange_${x}`, 'steel_light', [x, 0.42, -2.25], 0.58, 0.09, 'x');
    cyl(`DischargeHeaderFlange_${x}`, 'steel_light', [x, 2.86, -2.65], 0.58, 0.09, 'x');
  }
  // Blow-down / drain drops at the ends of the headers.
  for (const x of [-7.3, 7.3]) {
    sphereNode(`DischargeHeaderElbow_${x}`, 'painted_blue', [x, 2.86, -2.65], [0.46, 0.46, 0.46]);
    cyl(`DischargeHeaderDrop_${x}`, 'painted_blue', [x, 1.64, -2.65], 0.4, 2.44, 'y');
    sphereNode(`DischargeHeaderFoot_${x}`, 'steel_dark', [x, 0.42, -2.65], [0.5, 0.18, 0.5]);
    boxNode(`DischargeHeaderFootPad_${x}`, 'concrete', [x, 0.1, -2.65], [0.8, 0.2, 0.8]);
  }
}

// ---------------------------------------------------------------------------
// Filter vessels (F-201/F-202), electrical cabinets, misc. industrial details
// ---------------------------------------------------------------------------
const VESSELS = [
  { key: 'f201', x: -9.25, z: -3.0 },
  { key: 'f202', x: -9.25, z: -1.1 },
];

function buildVessel(v) {
  const { key, x, z } = v;
  boxNode(`VesselBase_${key}`, 'concrete', [x, 0.12, z], [1.6, 0.24, 1.6]);
  cyl(`VesselSkirt_${key}`, 'steel_dark', [x, 0.36, z], 1.26, 0.24, 'y');
  cyl(`VesselBody_${key}`, 'painted_blue', [x, 1.97, z], 1.24, 3.24, 'y');
  for (const y of [0.58, 1.82, 3.15]) {
    cyl(`VesselBand_${key}_${y}`, 'steel_light', [x, y, z], 1.29, 0.075, 'y');
  }
  sphereNode(`VesselDome_${key}`, 'painted_blue', [x, 3.59, z], [1.24, 0.78, 1.24]);
  cyl(`VesselTopNozzle_${key}`, 'steel_light', [x, 4.01, z], 0.26, 0.16, 'y');
  // Ladder on the front.
  for (const dx of [-0.17, 0.17]) {
    cyl(`VesselLadderRail_${key}_${dx}`, 'steel_light', [x + dx, 1.95, z + 0.67], 0.035, 3.22, 'y');
  }
  for (let i = 0; i < 10; i += 1) {
    cyl(`VesselRung_${key}_${i}`, 'steel_light', [x, 0.45 + i * 0.31, z + 0.67], 0.03, 0.34, 'x');
  }
  boxNode(`VesselGaugeStrip_${key}`, 'gauge_strip', [x - 0.38, 1.85, z + 0.635], [0.055, 2.25, 0.035]);
  for (let i = 0; i < 7; i += 1) {
    boxNode(`VesselGaugeTick_${key}_${i}`, 'steel_dark', [x - 0.3, 0.9 + i * 0.32, z + 0.64], [0.1, 0.018, 0.02]);
  }
  // Vessel top outlet elbow to the rear overhead pipes.
  sphereNode(`VesselTopElbow_${key}`, 'steel_pipe', [x, 4.09, z], [0.24, 0.24, 0.24]);
  cyl(`VesselTopPipe_${key}`, 'steel_pipe', [x, 4.09, (z - 5.0) / 2], 0.22, Math.abs(z + 5.0), 'z');
  sphereNode(`VesselTopPipeTee_${key}`, 'steel_pipe', [x, 4.09, -5.0], [0.3, 0.3, 0.3]);
}

function buildElectricalCabinets() {
  for (const [i, z] of [-4.85, -3.85, -2.85].entries()) {
    const x = -10.78;
    boxNode(`ElecCabinet_${i}`, 'cabin_paint', [x, 1.28, z], [0.58, 2.3, 0.86]);
    boxNode(`ElecCabinetDoor_${i}`, 'cabin_paint', [x + 0.3, 1.3, z], [0.03, 2.02, 0.72]);
    boxNode(`ElecCabinetHandle_${i}`, 'steel_light', [x + 0.335, 1.28, z + 0.26], [0.045, 0.22, 0.045]);
    for (let j = 0; j < 4; j += 1) {
      boxNode(`ElecVent_${i}_${j}`, 'rubber_black', [x + 0.322, 0.52 + j * 0.075, z], [0.012, 0.035, 0.52]);
    }
    boxNode(`ElecPlinth_${i}`, 'steel_dark', [x, 0.09, z], [0.62, 0.18, 0.9]);
  }
  // Protective bollards in front of the electrical cabinets.
  for (const z of [-5.35, -2.4]) {
    cyl(`CabinetBollard_${z}`, 'safety_yellow', [-9.95, 0.48, z], 0.15, 0.96, 'y');
    ringNode(`CabinetBollardBand_${z}`, 'rubber_black', [-9.95, 0.75, z], 0.152);
  }
}

function buildSmallDetails() {
  // A pair of floor-mounted junction boxes / transmitter enclosures near pump A.
  for (const [i, x] of [-7.4, -6.9].entries()) {
    const z = 2.2 + i * 0.55;
    boxNode(`JunctionBox_${i}`, 'cabin_paint', [x, 0.62, z], [0.45, 0.62, 0.36]);
    boxNode(`JunctionBoxLid_${i}`, 'cabin_paint', [x, 0.94, z], [0.47, 0.035, 0.38]);
    cyl(`JunctionConduit_${i}`, 'steel_pipe', [x, 0.38, z], 0.07, 0.5, 'y');
  }
  // Floor safety bollards at the front corners of the pump bay.
  for (const x of [-8.1, -2.7, 7.9]) {
    cyl(`FloorBollard_${x}`, 'safety_yellow', [x, 0.47, 2.75], 0.16, 0.94, 'y');
    ringNode(`FloorBollardBand_${x}`, 'rubber_black', [x, 0.67, 2.75], 0.162);
  }
  // Hanging chain hoist trolley on a roof beam above pump B.
  boxNode('CraneTrolley', 'steel_dark', [1.6, 7.9, 0.35], [0.9, 0.32, 0.55]);
  cyl('CraneChain', 'steel_light', [1.6, 7.0, 0.35], 0.035, 1.55, 'y');
  boxNode('CraneHookBlock', 'safety_yellow', [1.6, 6.22, 0.35], [0.24, 0.26, 0.2]);
}

buildHall();
for (const pump of PUMPS) buildPump(pump);
buildPumpHeaders();
for (const vessel of VESSELS) buildVessel(vessel);
buildElectricalCabinets();
buildSmallDetails();

// Root node.
const rootIndex = nodes.length;
nodes.push({
  name: 'NorthBoosterPumpHall',
  children: nodes.map((_, index) => index),
});

// ---------------------------------------------------------------------------
// Textures for GLB materials: external floor/walls + embedded detail maps
// ---------------------------------------------------------------------------
const images = [];
const textures = [];
const samplers = [{ magFilter: 9729, minFilter: 9987, wrapS: 10497, wrapT: 10497 }];

function addImageUri(name) {
  images.push({ uri: `../../../textures/nx/facility/${name}` });
  textures.push({ source: images.length - 1, sampler: 0 });
  return textures.length - 1;
}
function addImageBytes(bytes) {
  const view = addBufferView(bytes, undefined);
  images.push({ bufferView: view, mimeType: 'image/png' });
  textures.push({ source: images.length - 1, sampler: 0 });
  return textures.length - 1;
}
function setPbrTexture(matKey, field, texIndex) {
  const material = materials[MAT[matKey]];
  if (field === 'normal') material.normalTexture = { index: texIndex };
  else if (field === 'occlusion') material.occlusionTexture = { index: texIndex };
  else if (field === 'emissive') material.emissiveTexture = { index: texIndex };
  else material.pbrMetallicRoughness[field] = { index: texIndex };
}

// External PBR maps for floor and hall walls.
const floorAlbedo = addImageUri('hall_floor_albedo.png');
const floorNormal = addImageUri('hall_floor_normal.png');
const floorMr = addImageUri('hall_floor_mr.png');
const floorAo = addImageUri('hall_floor_ao.png');
for (const [field, index] of [
  ['baseColorTexture', floorAlbedo],
  ['metallicRoughnessTexture', floorMr],
  ['normal', floorNormal],
  ['occlusion', floorAo],
]) setPbrTexture('hall_floor', field, index);

const backWallTex = addImageUri('hall_backwall.png');
const leftWallTex = addImageUri('hall_leftwall.png');
for (const [key, texIndex] of [
  ['hall_backwall', backWallTex],
  ['hall_leftwall', leftWallTex],
  ['hall_rightwall', leftWallTex],
]) {
  setPbrTexture(key, 'baseColorTexture', texIndex);
  setPbrTexture(key, 'emissive', texIndex);
  materials[MAT[key]].emissiveFactor = [0.95, 1.0, 1.12];
}

// Embedded detail maps (subtle paint / metal / roof variation).
const paintTex = addImageBytes(readTexture('paint_detail.png'));
const steelTex = addImageBytes(readTexture('steel_detail.png'));
const roofTex = addImageBytes(readTexture('roof_detail.png'));
for (const key of ['motor_blue', 'motor_blue_light', 'pump_teal', 'pump_teal_dark', 'painted_blue', 'painted_orange', 'safety_yellow', 'safety_orange', 'valve_red', 'cabin_paint']) {
  setPbrTexture(key, 'baseColorTexture', paintTex);
}
for (const key of ['steel_dark', 'steel_light', 'steel_pipe', 'concrete']) {
  setPbrTexture(key, 'baseColorTexture', steelTex);
}
setPbrTexture('roof_dark', 'baseColorTexture', roofTex);

align4();
const bin = Buffer.concat(builder.bytes);
const gltf = {
  asset: { version: '2.0', generator: 'nx engine tools/generate-facility-demo.mjs' },
  scene: 0,
  scenes: [{ name: 'NorthBoosterPumpHall', nodes: [rootIndex] }],
  nodes,
  meshes: builder.meshes,
  materials,
  images,
  textures,
  samplers,
  accessors: builder.accessors,
  bufferViews: builder.bufferViews,
  buffers: [{ byteLength: bin.length }],
};
const jsonText = JSON.stringify(gltf);
const json = Buffer.from(jsonText, 'utf8');
const jsonPad = (4 - (json.length % 4)) % 4;
const jsonChunk = Buffer.concat([json, Buffer.alloc(jsonPad, 0x20)]);
const binPad = (4 - (bin.length % 4)) % 4;
const binChunk = Buffer.concat([bin, Buffer.alloc(binPad, 0)]);
const total = 12 + 8 + jsonChunk.length + 8 + binChunk.length;
const out = Buffer.alloc(total);
out.writeUInt32LE(0x46546c67, 0);
out.writeUInt32LE(2, 4);
out.writeUInt32LE(total, 8);
out.writeUInt32LE(jsonChunk.length, 12);
out.writeUInt32LE(0x4e4f534a, 16);
jsonChunk.copy(out, 20);
const binHeader = 20 + jsonChunk.length;
out.writeUInt32LE(binChunk.length, binHeader);
out.writeUInt32LE(0x004e4942, binHeader + 4);
binChunk.copy(out, binHeader + 8);

fs.mkdirSync(OUT_DIR, { recursive: true });
fs.writeFileSync(OUT, out);

// A tiny reusable quad for texture panels whose material must be a bindable
// *scene* material (HUD cards / labels / gauges). Scene mesh cubes use Bevy's
// built-in UV layout; this asset uses our top-left UVs so text is upright.
function writeUnitUiQuadGlb() {
  const positions = new Float32Array([-0.5, -0.5, 0, 0.5, -0.5, 0, 0.5, 0.5, 0, -0.5, 0.5, 0]);
  const normals = new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1]);
  const uvs = new Float32Array([0, 1, 1, 1, 1, 0, 0, 0]);
  const indices = new Uint32Array([0, 1, 2, 0, 2, 3]);
  const parts = [
    Buffer.from(positions.buffer),
    Buffer.from(normals.buffer),
    Buffer.from(uvs.buffer),
    Buffer.from(indices.buffer),
  ];
  const bufferViews = [];
  let offset = 0;
  for (const part of parts) {
    bufferViews.push({ buffer: 0, byteOffset: offset, byteLength: part.length });
    offset += part.length;
  }
  const binData = Buffer.concat(parts);
  const json = JSON.stringify({
    asset: { version: '2.0', generator: 'nx engine tools/generate-facility-demo.mjs' },
    scene: 0,
    scenes: [{ name: 'UiQuad', nodes: [0] }],
    nodes: [{ name: 'UiQuad', mesh: 0 }],
    meshes: [{ name: 'UiQuad', primitives: [{ attributes: { POSITION: 0, NORMAL: 1, TEXCOORD_0: 2 }, indices: 3, material: 0 }] }],
    materials: [{ name: 'UiQuadBase', pbrMetallicRoughness: { baseColorFactor: [1, 1, 1, 1], metallicFactor: 0, roughnessFactor: 0.6 } }],
    accessors: [
      { bufferView: 0, componentType: 5126, count: 4, type: 'VEC3', min: [-0.5, -0.5, 0], max: [0.5, 0.5, 0] },
      { bufferView: 1, componentType: 5126, count: 4, type: 'VEC3' },
      { bufferView: 2, componentType: 5126, count: 4, type: 'VEC2' },
      { bufferView: 3, componentType: 5125, count: 6, type: 'SCALAR' },
    ],
    bufferViews,
    buffers: [{ byteLength: binData.length }],
  });
  const jsonBytes = Buffer.from(json, 'utf8');
  const jsonPad = (4 - (jsonBytes.length % 4)) % 4;
  const jsonChunk = Buffer.concat([jsonBytes, Buffer.alloc(jsonPad, 0x20)]);
  const binPad = (4 - (binData.length % 4)) % 4;
  const binChunk = Buffer.concat([binData, Buffer.alloc(binPad, 0)]);
  const total = 12 + 8 + jsonChunk.length + 8 + binChunk.length;
  const glb = Buffer.alloc(total);
  glb.writeUInt32LE(0x46546c67, 0);
  glb.writeUInt32LE(2, 4);
  glb.writeUInt32LE(total, 8);
  glb.writeUInt32LE(jsonChunk.length, 12);
  glb.writeUInt32LE(0x4e4f534a, 16);
  jsonChunk.copy(glb, 20);
  const bh = 20 + jsonChunk.length;
  glb.writeUInt32LE(binChunk.length, bh);
  glb.writeUInt32LE(0x004e4942, bh + 4);
  binChunk.copy(glb, bh + 8);
  fs.writeFileSync(path.join(OUT_DIR, 'unit_ui_quad.glb'), glb);
  return glb.length;
}
const uiQuadBytes = writeUnitUiQuadGlb();
const UI_QUAD = 'assets/models/nx/facility/unit_ui_quad.glb';

// ---------------------------------------------------------------------------
// Scene JSON: environment model + HUD panels + labels + telemetry/lights/camera
// ---------------------------------------------------------------------------
const CAM_YAW = (Math.atan2(CAM[0] - CAM_TARGET[0], CAM[2] - CAM_TARGET[2]) * 180) / Math.PI;
const CAM_PITCH = (-Math.atan2(CAM[1] - CAM_TARGET[1], Math.hypot(CAM[0] - CAM_TARGET[0], CAM[2] - CAM_TARGET[2])) * 180) / Math.PI;
const yawToCamera = (x, z) => (Math.atan2(CAM[0] - x, CAM[2] - z) * 180) / Math.PI;

const TEX_BASE = 'assets/textures/nx/facility';
function hudMaterial(file) {
  return {
    base_color: [1.0, 1.0, 1.0, 1.0],
    metallic: 0.0,
    roughness: 0.34,
    emissive: [1.12, 1.26, 1.42],
    base_color_texture: `${TEX_BASE}/${file}`,
    emissive_texture: `${TEX_BASE}/${file}`,
  };
}
function unlitTextureMaterial(file) {
  return {
    base_color: [1.0, 1.0, 1.0, 1.0],
    metallic: 0.0,
    roughness: 0.5,
    unlit: true,
    base_color_texture: `${TEX_BASE}/${file}`,
  };
}

const sceneMaterials = {
  hud_a: hudMaterial('hud_unit_a.png'),
  hud_b: hudMaterial('hud_unit_b.png'),
  hud_c: hudMaterial('hud_unit_c.png'),
  hud_station: hudMaterial('hud_station.png'),
  gauge_face: unlitTextureMaterial('gauge_dial.png'),
  label_a1: unlitTextureMaterial('label_a1.png'),
  label_a2: unlitTextureMaterial('label_a2.png'),
  label_a3: unlitTextureMaterial('label_a3.png'),
  label_f201: unlitTextureMaterial('label_f201.png'),
  label_f202: unlitTextureMaterial('label_f202.png'),
  label_control: unlitTextureMaterial('label_control.png'),
  label_hv: unlitTextureMaterial('label_hv.png'),
  holo_veil: {
    base_color: [0.06, 0.36, 0.48, 0.13],
    metallic: 0.0,
    roughness: 0.22,
    emissive: [0.012, 0.085, 0.125],
    alpha_mode: 'blend',
  },
};

const entities = {};
entities.camera = {
  description: 'cinematic three-quarter view into the North Booster Pump Hall',
  camera: { fov_deg: 41.0, near: 0.1, far: 120.0, active: true },
  transform: { translation: CAM, rotation_euler_deg: [Number(CAM_PITCH.toFixed(2)), Number(CAM_YAW.toFixed(2)), 0.0] },
};
entities.window_key = {
  description: 'cool daylight key streaming through the hall windows',
  light: { type: 'directional', color: [0.58, 0.72, 1.0], intensity: 15000.0 },
  transform: { rotation_euler_deg: [-48.0, 34.0, 0.0] },
};
entities.rim_blue = {
  description: 'cold blue fill from the window wall and holographic projectors',
  light: { type: 'point', color: [0.18, 0.5, 1.0], intensity: 4800.0, range: 30.0 },
  transform: { translation: [-6.4, 5.0, -4.6] },
};
entities.top_cool = {
  description: 'overhead cool fill from the linear luminaires',
  light: { type: 'point', color: [0.76, 0.86, 1.0], intensity: 4200.0, range: 28.0 },
  transform: { translation: [1.4, 6.2, 0.4] },
};
entities.warm_work = {
  description: 'warm work light near the control aisle',
  light: { type: 'point', color: [1.0, 0.7, 0.4], intensity: 2200.0, range: 24.0 },
  transform: { translation: [7.7, 4.4, 4.4] },
};
entities.front_fill = {
  description: 'camera-side cool fill to reveal the blue pump enamel and steel detail',
  light: { type: 'point', color: [0.72, 0.84, 1.0], intensity: 5200.0, range: 26.0 },
  transform: { translation: [8.4, 4.0, 7.6] },
};
entities.pump_hall = {
  name: 'North Booster Pump Hall',
  description: 'flagship indoor industrial pump-hall digital twin: 3 pump trains, filter vessels, wet concrete, steel structure, holographic rings',
  tags: ['twin', 'pump-hall', 'model', 'facility', 'flagship'],
  model: { path: 'assets/models/nx/facility/north_booster_hall.glb', cast_shadow: true },
  transform: { translation: [0.0, 0.0, 0.0] },
};

// Floating holographic cards above each pump.
const HUD_CARDS = [
  { id: 'hud_a', material: 'hud_a', x: -5.0, y: 4.55, z: 0.55, size: [2.5, 1.406, 0.03] },
  { id: 'hud_b', material: 'hud_b', x: -0.05, y: 4.35, z: 0.92, size: [2.5, 1.406, 0.03] },
  { id: 'hud_c', material: 'hud_c', x: 4.82, y: 4.15, z: 1.32, size: [2.42, 1.361, 0.03] },
];
for (const hud of HUD_CARDS) {
  entities[hud.id] = {
    name: hud.id === 'hud_a' ? 'Unit A1 HUD' : hud.id === 'hud_b' ? 'Unit A2 HUD' : 'Unit A3 HUD',
    description: 'floating holographic equipment card (texture panel, emissive)',
    tags: ['twin', 'hologram', 'hud'],
    model: { path: UI_QUAD, material: hud.material, cast_shadow: false },
    transform: { translation: [hud.x, hud.y, hud.z], rotation_euler_deg: [0.0, Number(yawToCamera(hud.x, hud.z).toFixed(1)), 0.0], scale: hud.size },
  };
}
// Translucent holographic backing veils (real alpha blending, RFC-0015): a
// slightly larger sheet behind each HUD card, rendered in the forward
// transparent pass after the opaque HUD geometry.
function addVeil(id, card, margin) {
  const yaw = yawToCamera(card.x, card.z);
  const rad = (yaw * Math.PI) / 180;
  entities[id] = {
    name: `${id} holographic veil`,
    description: 'semi-transparent holographic backing sheet (alpha blend; 13% coverage)',
    tags: ['twin', 'hologram', 'alpha-blend'],
    mesh: { primitive: 'cube', material: 'holo_veil', cast_shadow: false },
    transform: {
      translation: [card.x - 0.045 * Math.sin(rad), card.y, card.z - 0.045 * Math.cos(rad)],
      rotation_euler_deg: [0.0, Number(yaw.toFixed(1)), 0.0],
      scale: [card.size[0] + margin, card.size[1] + margin, 0.008],
    },
  };
}
for (const hud of HUD_CARDS) addVeil(`${hud.id}_veil`, hud, 0.22);
// Big right-hand digital twin station panel.
entities.hud_station = {
  name: 'Digital Twin Station Panel',
  description: 'large floating holographic overview: wireframe hall, efficiency ring, energy trend, status chips',
  tags: ['twin', 'hologram', 'station'],
  model: { path: UI_QUAD, material: 'hud_station', cast_shadow: false },
  transform: { translation: [7.1, 3.45, 2.35], rotation_euler_deg: [0.0, Number(yawToCamera(7.1, 2.35).toFixed(1)), 0.0], scale: [2.2, 3.1, 0.035] },
};
addVeil('hud_station_veil', { x: 7.1, y: 3.45, z: 2.35, size: [2.2, 3.1] }, 0.2);

// Pressure gauge faces on each pump discharge riser.
for (const pump of PUMPS) {
  const key = pump.key;
  const gx = pump.x - 0.9;
  const gy = 2.0;
  const gz = pump.z + 0.25;
  entities[`gauge_${key}`] = {
    name: `Pressure Gauge ${key.toUpperCase()}`,
    description: 'pressure gauge dial (scene material, unlit)',
    tags: ['twin', 'gauge'],
    model: { path: UI_QUAD, material: 'gauge_face', cast_shadow: false },
    transform: { translation: [gx, gy, gz], rotation_euler_deg: [0.0, Number((yawToCamera(gx, gz) * 0.55).toFixed(1)), 0.0], scale: [0.27, 0.27, 0.02] },
  };
}

// Equipment nameplates on the plinth fronts.
for (const pump of PUMPS) {
  const key = pump.key;
  const plateMaterial = key === 'a' ? 'label_a1' : key === 'b' ? 'label_a2' : 'label_a3';
  entities[`label_${key}`] = {
    name: `Nameplate Pump ${key.toUpperCase()}`,
    description: 'equipment nameplate (scene material, unlit)',
    tags: ['twin', 'label'],
    model: { path: UI_QUAD, material: plateMaterial, cast_shadow: false },
    transform: { translation: [pump.x - 1.55, 0.155, pump.z + 0.985], rotation_euler_deg: [0.0, Number((yawToCamera(pump.x - 1.55, pump.z + 0.985) * 0.25).toFixed(1)), 0.0], scale: [0.66, 0.2, 0.014] },
  };
}
// Filter vessel labels.
for (const vessel of VESSELS) {
  entities[`label_${vessel.key}`] = {
    name: `Nameplate ${vessel.key === 'f201' ? 'F-201' : 'F-202'}`,
    description: 'filter vessel nameplate',
    tags: ['twin', 'label'],
    model: { path: UI_QUAD, material: `label_${vessel.key}`, cast_shadow: false },
    transform: { translation: [vessel.x, 2.62, vessel.z + 0.655], rotation_euler_deg: [0.0, Number((yawToCamera(vessel.x, vessel.z + 0.655) * 0.3).toFixed(1)), 0.0], scale: [0.58, 0.18, 0.014] },
  };
}
// Electrical cabinet safety labels (on cabinet fronts facing +X; rotate label 90° around Y).
entities.label_control = {
  name: 'Control Room Door Sign',
  description: 'electrical/control room sign',
  tags: ['twin', 'label'],
  model: { path: UI_QUAD, material: 'label_control', cast_shadow: false },
  transform: { translation: [-10.36, 2.32, -3.85], rotation_euler_deg: [0.0, 90.0, 0.0], scale: [0.62, 0.14, 0.014] },
};
entities.label_hv = {
  name: 'High Voltage Warning Sign',
  description: 'DANGER HIGH VOLTAGE warning plate',
  tags: ['twin', 'label'],
  model: { path: UI_QUAD, material: 'label_hv', cast_shadow: false },
  transform: { translation: [-10.36, 1.5, -2.85], rotation_euler_deg: [0.0, 90.0, 0.0], scale: [0.3, 0.15, 0.014] },
};

// Telemetry: bearing temperature rises to a peak at 1.0 s, then cools; valve
// state is a step alarm. Bindings tint HUD A + station + HUD C in alert state.
const bearingSamples = [
  [0.0, 40.0],
  [0.3, 47.0],
  [0.6, 60.0],
  [0.85, 82.0],
  [1.0, 94.0],
  [1.2, 84.0],
  [1.5, 58.0],
  [1.8, 44.0],
  [2.0, 40.0],
];
const telemetry = {
  bearing_temp: { unit: 'C', samples: bearingSamples.map(([t, v]) => ({ t, v })) },
  valve_state: {
    unit: 'bool',
    interpolation: 'step',
    samples: [
      { t: 0.0, v: 0.0 },
      { t: 0.8, v: 1.0 },
      { t: 1.5, v: 0.0 },
      { t: 2.0, v: 0.0 },
    ],
  },
};
const bindings = {
  bearing_hud_a: {
    channel: 'bearing_temp', target: 'material.emissive', material: 'hud_a',
    input: [40.0, 90.0], from: [1.12, 1.26, 1.42], to: [1.9, 0.38, 0.24],
  },
  bearing_station: {
    channel: 'bearing_temp', target: 'material.emissive', material: 'hud_station',
    input: [40.0, 90.0], from: [1.12, 1.26, 1.42], to: [1.9, 0.38, 0.24],
  },
  valve_hud_c: {
    channel: 'valve_state', target: 'material.emissive', material: 'hud_c',
    input: [0.0, 1.0], from: [1.12, 1.26, 1.42], to: [1.9, 0.62, 0.2],
  },
};

// Render-time telemetry text (RFC-0015). These labels replace the painted
// temperature values on HUD A and the station KPI with the live channel value;
// at the 1.0 s peak (>= 80 C) they switch to the alert colour as well.
function hudOverlay(card, u, v, options) {
  const yaw = yawToCamera(card.x, card.z);
  const rad = (yaw * Math.PI) / 180;
  const lx = (u - 0.5) * card.size[0];
  const ly = (0.5 - v) * card.size[1];
  return {
    channel: 'bearing_temp',
    format: options.format,
    position: [
      Number((card.x + lx * Math.cos(rad)).toFixed(4)),
      Number((card.y + ly).toFixed(4)),
      Number((card.z - lx * Math.sin(rad)).toFixed(4)),
    ],
    rotation_euler_deg: [0.0, Number(yaw.toFixed(2)), 0.0],
    world_height: options.world_height,
    erase: options.erase,
    background: options.background,
    color: [0.88, 0.96, 1.0],
    alert_color: [1.0, 0.46, 0.32],
    alert_above: 80.0,
  };
}
const hudACard = HUD_CARDS.find((card) => card.id === 'hud_a');
const stationCard = { x: 7.1, y: 3.45, z: 2.35, size: [2.2, 3.1] };
const overlays = {
  bearing_hud_a: hudOverlay(hudACard, 302 / 512, 154 / 288, {
    format: '{value:.0} C',
    world_height: 0.074,
    erase: [0.34, 0.13],
    background: [0.0275, 0.106, 0.157],
  }),
  bearing_station: hudOverlay(stationCard, 451 / 640, (742 + 12) / 900, {
    format: '{value:.0}',
    world_height: 0.082,
    erase: [0.16, 0.12],
    background: [0.035, 0.129, 0.188],
  }),
};

const scene = {
  version: 1,
  revision: 0,
  settings: {
    width: 1440,
    height: 810,
    clear_color: [0.004, 0.006, 0.01],
    active_camera: 'camera',
    bloom: true,
    cinematic: true,
  },
  runtime: { fps: 10, duration_s: 2.0, loop: true },
  telemetry,
  bindings,
  overlays,
  materials: sceneMaterials,
  entities,
};
fs.mkdirSync(path.dirname(SCENE), { recursive: true });
fs.writeFileSync(SCENE, `${JSON.stringify(scene, null, 2)}\n`);

console.log(
  JSON.stringify({
    glb: path.relative(ROOT, OUT),
    glb_bytes: out.length,
    nodes: nodes.length,
    meshes: builder.meshes.length,
    materials: materials.length,
    images: images.length,
    scene: path.relative(ROOT, SCENE),
    entities: Object.keys(entities).length,
    scene_materials: Object.keys(sceneMaterials).length,
  }),
);
