#!/usr/bin/env node
/**
 * Generates the procedural digital-twin pump-station GLB used by
 * demos/scenes/digital-twin-showcase.json.
 *
 * Zero npm dependencies. Output is deterministic (same bytes for the same
 * inputs) and written to assets/models/nx/twin_pump_station.glb.
 *
 *   node tools/generate-twin-model.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const OUT = path.join(ROOT, 'assets', 'models', 'nx', 'twin_pump_station.glb');

const materials = [
  { name: 'skid_paint', pbrMetallicRoughness: { baseColorFactor: [0.16, 0.19, 0.21, 1], metallicFactor: 0.55, roughnessFactor: 0.5 } },
  { name: 'teal_enamel', pbrMetallicRoughness: { baseColorFactor: [0.035, 0.37, 0.4, 1], metallicFactor: 0.5, roughnessFactor: 0.34 } },
  { name: 'safety_orange', pbrMetallicRoughness: { baseColorFactor: [0.95, 0.29, 0.045, 1], metallicFactor: 0.35, roughnessFactor: 0.32 } },
  { name: 'brushed_steel', pbrMetallicRoughness: { baseColorFactor: [0.68, 0.72, 0.76, 1], metallicFactor: 0.95, roughnessFactor: 0.24 } },
  { name: 'safety_yellow', pbrMetallicRoughness: { baseColorFactor: [0.96, 0.67, 0.05, 1], metallicFactor: 0.25, roughnessFactor: 0.42 } },
  { name: 'status_teal', pbrMetallicRoughness: { baseColorFactor: [0.015, 0.05, 0.05, 1], metallicFactor: 0, roughnessFactor: 0.3 }, emissiveFactor: [0.02, 0.55, 0.5] },
  { name: 'beacon_amber', pbrMetallicRoughness: { baseColorFactor: [0.08, 0.035, 0.005, 1], metallicFactor: 0, roughnessFactor: 0.32 }, emissiveFactor: [0.9, 0.32, 0.02] },
  { name: 'cabinet_graphite', pbrMetallicRoughness: { baseColorFactor: [0.07, 0.085, 0.1, 1], metallicFactor: 0.4, roughnessFactor: 0.5 } },
];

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
  const uv = [[0, 0], [1, 0], [1, 1], [0, 1]];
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

function cylinder(radius, height, segments = 24) {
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
  // Top cap (outward +Y; fan winding is reversed relative to raw ring order).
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
  // Bottom cap (outward -Y).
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

const builder = {
  bytes: [],
  length: 0,
  bufferViews: [],
  accessors: [],
  meshes: [],
};

function align4() {
  const padding = (4 - (builder.length % 4)) % 4;
  if (padding > 0) {
    builder.bytes.push(Buffer.alloc(padding));
    builder.length += padding;
  }
}

function addBufferView(typedArray, target) {
  align4();
  const bytes = Buffer.from(typedArray.buffer, typedArray.byteOffset, typedArray.byteLength);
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
  const indices = addAccessor(Uint32Array.from(geometry.indices), {
    type: 'SCALAR',
    componentType: 5125,
    count: geometry.indices.length,
    target: 34963,
  });
  builder.meshes.push({
    name,
    primitives: [{ attributes: { POSITION: position, NORMAL: normal, TEXCOORD_0: texcoord }, indices, material: materialIndex }],
  });
  return builder.meshes.length - 1;
}

const Q_Z90 = [0, 0, 0.7071067811865476, 0.7071067811865476];
const Q_X90 = [0.7071067811865476, 0, 0, 0.7071067811865476];

function crc32(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let i = 0; i < 8; i += 1) {
      crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
    }
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBytes = Buffer.from(type, 'ascii');
  const body = Buffer.concat([typeBytes, data]);
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  typeBytes.copy(out, 4);
  data.copy(out, 8);
  out.writeUInt32BE(crc32(body), 8 + data.length);
  return out;
}

function encodePng(width, height, rgb) {
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (width * 3 + 1)] = 0; // filter: None
    rgb.copy(raw, y * (width * 3 + 1) + 1, y * width * 3, (y + 1) * width * 3);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', zlib.deflateSync(raw)),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

/** A small original telemetry-screen graphic (no external images/textures). */
function telemetryScreenPng() {
  const width = 128;
  const height = 128;
  const rgb = Buffer.alloc(width * height * 3);
  const set = (x, y, r, g, b) => {
    if (x < 0 || y < 0 || x >= width || y >= height) return;
    const i = (y * width + x) * 3;
    rgb[i] = r;
    rgb[i + 1] = g;
    rgb[i + 2] = b;
  };
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const grid = x % 16 === 0 || y % 16 === 0;
      const border = x < 3 || y < 3 || x >= width - 3 || y >= height - 3;
      if (border) set(x, y, 32, 190, 185);
      else if (grid) set(x, y, 10, 45, 50);
      else set(x, y, 4, 16, 22);
    }
  }
  // Header bars.
  for (let x = 12; x < 72; x += 1) for (let y = 9; y < 16; y += 1) set(x, y, 60, 240, 225);
  for (let x = 82; x < 116; x += 1) for (let y = 9; y < 16; y += 1) set(x, y, 240, 170, 50);
  // A cyan trend line across the lower two-thirds.
  for (let x = 10; x < 118; x += 1) {
    const t = (x - 10) / 108;
    const y = Math.round(92 - 42 * (0.5 + 0.5 * Math.sin(t * Math.PI * 5.2)) - 10 * Math.sin(t * 3.7));
    for (let dy = -1; dy <= 1; dy += 1) set(x, y + dy, 40, 245, 225);
  }
  // Dataset bars.
  for (let i = 0; i < 6; i += 1) {
    const h = 8 + ((i * 13) % 19);
    for (let x = 12 + i * 18; x < 23 + i * 18; x += 1) {
      for (let y = 118 - h; y < 118; y += 1) set(x, y, 55 + i * 18, 165, 155);
    }
  }
  return encodePng(width, height, rgb);
}

function deckNoise(x, y) {
  let n = (Math.imul(x, 374761393) + Math.imul(y, 668265263)) >>> 0;
  n = Math.imul(n ^ (n >>> 13), 1274126177) >>> 0;
  return ((n ^ (n >>> 16)) >>> 0) / 4294967295;
}

function deckHeight(x, y) {
  const border = y < 18 || y >= 270;
  const seam = x % 128 < 2 || y % 96 < 2 || (x < 2 || x >= 510 || y < 2 || y >= 286);
  let h = 0.5 + 0.018 * deckNoise(x, y) + (border ? 0.08 : 0);
  if (seam) h = 0.22;
  for (let j = 0; j < 3; j += 1) {
    for (let i = 0; i < 4; i += 1) {
      const dx = x - (64 + i * 128);
      const dy = y - (48 + j * 96);
      if (dx * dx + dy * dy <= 28) h = Math.max(h, 0.86);
    }
  }
  return h;
}

/** Original 512x288 service-deck textures: albedo, normal, metal/rough, AO. */
function deckTextures() {
  const width = 512;
  const height = 288;
  const albedo = Buffer.alloc(width * height * 3);
  const normal = Buffer.alloc(width * height * 3);
  const metalRough = Buffer.alloc(width * height * 3);
  const occlusion = Buffer.alloc(width * height * 3);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const i = (y * width + x) * 3;
      const n = deckNoise(x, y);
      const border = y < 18 || y >= 270;
      const seam = x % 128 < 2 || y % 96 < 2 || x < 2 || x >= 510 || y < 2 || y >= 286;
      let rivet = false;
      for (let j = 0; j < 3; j += 1) {
        for (let k = 0; k < 4; k += 1) {
          const dx = x - (64 + k * 128);
          const dy = y - (48 + j * 96);
          if (dx * dx + dy * dy <= 28) rivet = true;
        }
      }
      let r;
      let g;
      let b;
      if (border) {
        const stripe = Math.floor((x + y) / 18) % 2 === 0;
        [r, g, b] = stripe ? [225, 168, 28] : [35, 40, 48];
      } else if (seam) {
        [r, g, b] = [10, 15, 22];
      } else if (rivet) {
        [r, g, b] = [170, 184, 198];
      } else {
        const shade = 0.86 + 0.16 * n + 0.03 * Math.sin(y * 0.9 + x * 0.19);
        r = Math.round(38 * shade);
        g = Math.round(48 * shade);
        b = Math.round(62 * shade);
      }
      albedo[i] = Math.max(0, Math.min(255, r));
      albedo[i + 1] = Math.max(0, Math.min(255, g));
      albedo[i + 2] = Math.max(0, Math.min(255, b));

      const hC = deckHeight(x, y);
      const hL = deckHeight(x - 1, y);
      const hR = deckHeight(x + 1, y);
      const hU = deckHeight(x, y - 1);
      const hD = deckHeight(x, y + 1);
      const nx = -(hR - hL) * 5.0;
      const ny = (hD - hU) * 5.0;
      const nz = 1.0;
      const inv = 1.0 / Math.hypot(nx, ny, nz);
      normal[i] = Math.round((nx * inv * 0.5 + 0.5) * 255);
      normal[i + 1] = Math.round((ny * inv * 0.5 + 0.5) * 255);
      normal[i + 2] = Math.round((nz * inv * 0.5 + 0.5) * 255);

      const rough = border ? 0.62 : seam ? 0.86 : rivet ? 0.32 : 0.48 + 0.1 * n;
      const metal = border ? 0.25 : seam ? 0.12 : rivet ? 0.86 : 0.56;
      metalRough[i] = 255; // unused R channel (Bevy reads G=roughness, B=metallic for RGBA)
      metalRough[i + 1] = Math.round(rough * 255);
      metalRough[i + 2] = Math.round(metal * 255);

      const ao = Math.max(0, Math.min(255, Math.round(160 + hC * 95)));
      occlusion[i] = ao;
      occlusion[i + 1] = ao;
      occlusion[i + 2] = ao;
    }
  }
  return {
    art: encodePng(width, height, albedo),
    normal: encodePng(width, height, normal),
    metalRough: encodePng(width, height, metalRough),
    occlusion: encodePng(width, height, occlusion),
  };
}

// Reusable geometry + material combinations.
const mesh = {
  base: addMesh('BaseSkid', box(4.8, 0.24, 2.6), 0),
  trimFront: addMesh('SafetyTrimFront', box(4.8, 0.08, 0.2), 4),
  trimBack: addMesh('SafetyTrimBack', box(4.8, 0.08, 0.2), 4),
  pumpVolute: addMesh('PumpVolute', cylinder(0.56, 0.6, 28), 1),
  pumpHub: addMesh('PumpHub', cylinder(0.26, 0.72, 24), 3),
  motor: addMesh('PumpMotor', cylinder(0.42, 0.98, 28), 2),
  coupling: addMesh('PumpCoupling', cylinder(0.16, 0.5, 20), 3),
  motorTerminal: addMesh('MotorTerminalBox', box(0.34, 0.22, 0.34), 2),
  suction: addMesh('SuctionPipe', cylinder(0.14, 1.4, 20), 3),
  topPipe: addMesh('TopPipe', cylinder(0.14, 1.2, 20), 3),
  tank: addMesh('TankBody', cylinder(0.44, 1.65, 28), 1),
  band: addMesh('TankSafetyBand', cylinder(0.455, 0.12, 28), 4),
  tankBridge: addMesh('TankBridgePipe', cylinder(0.12, 1.7, 20), 3),
  cabinet: addMesh('ControlCabinet', box(0.64, 1.5, 0.38), 7),
  screen: addMesh('StatusScreen', box(0.42, 0.52, 0.04), 5),
  screenBar: addMesh('StatusScreenBar', box(0.42, 0.06, 0.04), 5),
  buttonA: addMesh('ButtonA', box(0.1, 0.1, 0.04), 4),
  buttonB: addMesh('ButtonB', box(0.1, 0.1, 0.04), 2),
  beacon: addMesh('StatusBeacon', cylinder(0.075, 0.16, 16), 6),
  cabinetFoot: addMesh('CabinetFoot', box(0.72, 0.06, 0.46), 7),
};

const pumpParts = [];
const tankParts = [];
const cabinetParts = [];
const rootParts = [];

function addPart(target, name, meshIndex, translation, rotation) {
  const node = { name, mesh: meshIndex, translation };
  if (rotation) node.rotation = rotation;
  target.push(builder.nodes.length);
  builder.nodes.push(node);
}

builder.nodes = [];
// Root-level base parts.
addPart(rootParts, 'BaseSkid', mesh.base, [0, 0.12, 0]);
addPart(rootParts, 'SafetyTrimFront', mesh.trimFront, [0, 0.24, 1.34]);
addPart(rootParts, 'SafetyTrimBack', mesh.trimBack, [0, 0.24, -1.34]);

// Pump + motor assembly (a nested node group).
addPart(pumpParts, 'PumpVolute', mesh.pumpVolute, [-1.25, 1.0, 0], Q_X90);
addPart(pumpParts, 'PumpHub', mesh.pumpHub, [-1.25, 1.0, 0], Q_X90);
addPart(pumpParts, 'PumpMotor', mesh.motor, [-0.15, 0.98, 0], Q_Z90);
addPart(pumpParts, 'PumpCoupling', mesh.coupling, [-0.79, 0.98, 0], Q_Z90);
addPart(pumpParts, 'MotorTerminalBox', mesh.motorTerminal, [-0.15, 1.51, 0]);
addPart(pumpParts, 'SuctionPipe', mesh.suction, [-2.1, 1.0, 0]);
addPart(pumpParts, 'TopPipe', mesh.topPipe, [-1.68, 1.88, 0], Q_Z90);
const pumpGroup = builder.nodes.length;
builder.nodes.push({ name: 'PumpAssembly', children: pumpParts });

// Twin tanks + bridge pipe (another nested group).
addPart(tankParts, 'TankA', mesh.tank, [1.35, 1.065, -0.68]);
addPart(tankParts, 'TankB', mesh.tank, [1.35, 1.065, 0.68]);
addPart(tankParts, 'TankBandA', mesh.band, [1.35, 1.36, -0.68]);
addPart(tankParts, 'TankBandB', mesh.band, [1.35, 1.36, 0.68]);
addPart(tankParts, 'TankBridgePipe', mesh.tankBridge, [1.35, 1.97, 0], Q_X90);
const tankGroup = builder.nodes.length;
builder.nodes.push({ name: 'TankAssembly', children: tankParts });

// Control cabinet + status screen.
addPart(cabinetParts, 'CabinetFoot', mesh.cabinetFoot, [1.85, 0.27, 0.98]);
addPart(cabinetParts, 'ControlCabinet', mesh.cabinet, [1.85, 1.04, 0.98]);
addPart(cabinetParts, 'StatusScreen', mesh.screen, [1.85, 1.33, 1.185]);
addPart(cabinetParts, 'StatusScreenBar', mesh.screenBar, [1.85, 1.0, 1.185]);
addPart(cabinetParts, 'ButtonA', mesh.buttonA, [1.68, 0.78, 1.185]);
addPart(cabinetParts, 'ButtonB', mesh.buttonB, [1.97, 0.78, 1.185]);
addPart(cabinetParts, 'StatusBeacon', mesh.beacon, [1.85, 1.9, 0.98]);
const cabinetGroup = builder.nodes.length;
builder.nodes.push({ name: 'ControlCabinet', children: cabinetParts });

const rootNode = builder.nodes.length;
builder.nodes.push({
  name: 'TwinPumpStation',
  children: [pumpGroup, tankGroup, cabinetGroup, ...rootParts],
});

// P2-2 texture increment: embed an original 128x128 telemetry-screen PNG in the
// GLB and wire it as both baseColor and emissive map on the status screen
// material (glTF image -> bufferView -> texture index 0).
const screenPng = telemetryScreenPng();
const screenImageView = addBufferView(Uint8Array.from(screenPng), undefined);
materials[5] = {
  ...materials[5],
  pbrMetallicRoughness: {
    ...materials[5].pbrMetallicRoughness,
    baseColorFactor: [1, 1, 1, 1],
    baseColorTexture: { index: 0, texCoord: 0 },
  },
  emissiveFactor: [1, 1, 1],
  emissiveTexture: { index: 0, texCoord: 0 },
};

align4();
const bin = Buffer.concat(builder.bytes);
const gltf = {
  asset: { version: '2.0', generator: 'nx engine tools/generate-twin-model.mjs' },
  scene: 0,
  scenes: [{ name: 'TwinPumpStationScene', nodes: [rootNode] }],
  nodes: builder.nodes,
  meshes: builder.meshes,
  materials,
  images: [{ bufferView: screenImageView, mimeType: 'image/png', name: 'TwinTelemetryScreen' }],
  textures: [{ source: 0, sampler: 0, name: 'TwinTelemetryScreenTex' }],
  samplers: [{ magFilter: 9729, minFilter: 9729, wrapS: 10497, wrapT: 10497 }],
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
out.writeUInt32LE(0x46546c67, 0); // "glTF"
out.writeUInt32LE(2, 4);
out.writeUInt32LE(total, 8);
out.writeUInt32LE(jsonChunk.length, 12);
out.writeUInt32LE(0x4e4f534a, 16); // JSON
jsonChunk.copy(out, 20);
const binHeader = 20 + jsonChunk.length;
out.writeUInt32LE(binChunk.length, binHeader);
out.writeUInt32LE(0x004e4942, binHeader + 4); // BIN
binChunk.copy(out, binHeader + 8);

fs.mkdirSync(path.dirname(OUT), { recursive: true });
fs.writeFileSync(OUT, out);

// Standalone scene-material textures (RFC-0011): the telemetry screen is the
// same original PNG embedded in the GLB above; the deck maps exercise all PBR
// texture slots on a normal primitive material.
const TEX_DIR = path.join(ROOT, 'assets', 'textures', 'nx');
const deck = deckTextures();
fs.mkdirSync(TEX_DIR, { recursive: true });
const textureFiles = {
  'twin_telemetry_screen.png': screenPng,
  'twin_deck_albedo.png': deck.art,
  'twin_deck_normal.png': deck.normal,
  'twin_deck_mr.png': deck.metalRough,
  'twin_deck_ao.png': deck.occlusion,
};
for (const [name, bytes] of Object.entries(textureFiles)) {
  fs.writeFileSync(path.join(TEX_DIR, name), bytes);
}
console.log(
  JSON.stringify({
    out: path.relative(ROOT, OUT),
    bytes: out.length,
    nodes: builder.nodes.length,
    meshes: builder.meshes.length,
    materials: materials.length,
    textures: Object.keys(textureFiles).map((name) => `assets/textures/nx/${name}`),
  }),
);
