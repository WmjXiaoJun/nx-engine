#!/usr/bin/env node
/**
 * NX Studio v0 — mock server.
 *
 * Zero npm dependencies (Node >= 18 built-ins only). This is a *mock* of the
 * future `nx` engine API so the four-zone Studio shell can be built and
 * reviewed before the engine server exists. Endpoint names, request bodies and
 * state fields are the contract the real engine server is expected to keep —
 * see README.md ("真实引擎对接契约 / 缺口").
 *
 * Routes
 *   GET  /                 static Studio page (index.html / style.css / app.js)
 *   GET  /files/{before,after,diff}.png   real renders if present, else placeholder SVG
 *   GET  /api/state        {revision, scene_summary, files, log, model, ...}
 *   POST /api/prompt       {text} -> {plan, tool_call, requires_review, preview}  (no state change)
 *   POST /api/apply        {batch} | {ops} -> updated state (revision + 1)
 *   POST /api/undo         -> restore previous in-memory snapshot, return state
 *
 * State is in-memory only; restarting the server resets it to the example
 * scene. No files outside engine/apps/studio are written.
 */

import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

const STUDIO_DIR = path.dirname(fileURLToPath(import.meta.url));
const ENGINE_DIR = path.resolve(STUDIO_DIR, '..', '..');
const HOST = (process.env.HOST ?? '').trim() || '127.0.0.1';
const PORT = parsePort(process.env.PORT);

const SCENE_VERSION = 1;
const BODY_LIMIT = 64 * 1024;
const MAX_PROMPT_CHARS = 2000;
const MAX_OPS = 256;
const UNDO_LIMIT = 128;
const CHECKPOINT_LIMIT = 64;
const MAX_CHECKPOINT_LABEL = 80;
const LOG_LIMIT = 200;
const SERVER_VERSION = '0.2.0';

const SCENE_LABEL = 'examples/nx/minimal_scene.json';
const SCENE_FILE = path.join(ENGINE_DIR, 'examples', 'nx', 'minimal_scene.json');
const BATCH_LABEL = 'examples/nx/warm_light_batch.json';
const BATCH_FILE = path.join(ENGINE_DIR, 'examples', 'nx', 'warm_light_batch.json');

/**
 * Render artifacts, in priority order. `demo` is produced by the real demo
 * loop (`nx_demo` -> engine/out/demo/{before,after,diff}.png). The `out` sets
 * are fallbacks from earlier manual renders; a set is used only when all three
 * files exist so before/after/diff always belong to the same render pair.
 */
const MEDIA_SETS = [
  {
    source: 'demo',
    label: 'engine/out/demo',
    files: { before: 'out/demo/before.png', after: 'out/demo/after.png', diff: 'out/demo/diff.png' },
  },
  {
    source: 'out-fallback',
    label: 'engine/out',
    files: { before: 'out/before.png', after: 'out/after.png', diff: 'out/warm_diff.png' },
  },
  {
    source: 'out-fallback',
    label: 'engine/out',
    files: { before: 'out/before.png', after: 'out/after.png', diff: 'out/diff.png' },
  },
];

const MOCK_MODEL_NOTE = '离线 mock 规划器：不调用真实 LLM，固定返回 warm_light 演示批。';
const DEEPSEEK_REASON = 'mock server 不调用真实 provider；真实 nx-studio-server 在配置 DEEPSEEK_API_KEY 后可用';
const LOCAL_REASON = '本地推理运行时仅接口占位，尚未实现 / 未测试';

/**
 * v2 model catalog (same ids/shapes as the real nx-studio-server).
 * The mock server never performs network inference: only `mock` is ready here.
 * DeepSeek / local entries exist so the UI can show status/reason and disable
 * non-ready options; the real backend reports `ready` / `not_configured` based
 * on its own environment.
 */
const MODEL_CATALOG = [
  {
    id: 'mock',
    provider: 'mock',
    model: 'nx-studio-mock',
    display_name: 'Offline Mock Planner',
    status: 'ready',
    capabilities: { streaming: true, tools: true, structured_output: false, reasoning: false },
  },
  {
    id: 'deepseek/deepseek-flash',
    provider: 'deepseek',
    model: 'deepseek-flash',
    display_name: 'DeepSeek Flash',
    status: 'not_configured',
    reason: DEEPSEEK_REASON,
    capabilities: { streaming: true, tools: true, structured_output: false, reasoning: false },
  },
  {
    id: 'deepseek/deepseek-v4-pro',
    provider: 'deepseek',
    model: 'deepseek-v4-pro',
    display_name: 'DeepSeek V4 Pro',
    status: 'not_configured',
    reason: DEEPSEEK_REASON,
    capabilities: { streaming: true, tools: true, structured_output: false, reasoning: true },
  },
  {
    id: 'local/qwen2.5-0.5b-instruct',
    provider: 'local-wgpu',
    model: 'qwen2.5-0.5b-instruct',
    display_name: 'Qwen2.5 0.5B Instruct (local)',
    status: 'interface_only',
    reason: LOCAL_REASON,
    capabilities: { streaming: false, tools: false, structured_output: false, reasoning: false },
  },
  {
    id: 'local/deepseek-r1-distill-qwen-1.5b',
    provider: 'local-wgpu',
    model: 'deepseek-r1-distill-qwen-1.5b',
    display_name: 'DeepSeek-R1 Distill Qwen 1.5B (local)',
    status: 'interface_only',
    reason: LOCAL_REASON,
    capabilities: { streaming: false, tools: false, structured_output: false, reasoning: true },
  },
];

const DEFAULT_MODEL_ID = 'mock';

const STATIC_ROUTES = new Map([
  ['/', { file: 'index.html', type: 'text/html; charset=utf-8' }],
  ['/index.html', { file: 'index.html', type: 'text/html; charset=utf-8' }],
  ['/style.css', { file: 'style.css', type: 'text/css; charset=utf-8' }],
  ['/app.js', { file: 'app.js', type: 'text/javascript; charset=utf-8' }],
]);

const API_ENDPOINTS = [
  'GET /api/state',
  'GET /api/scene',
  'POST /api/prompt',
  'POST /api/apply',
  'POST /api/undo',
  'POST /api/redo',
  'POST /api/checkpoint',
  'POST /api/restore',
  'GET /api/models',
  'POST /api/model',
  'GET /api/usage',
  'GET /api/runtime',
  'POST /api/runtime/preview',
];

// ---------------------------------------------------------------------------
// Embedded fallbacks (used when engine/examples/nx is unavailable)
// ---------------------------------------------------------------------------

const FALLBACK_SCENE = {
  version: 1,
  revision: 0,
  settings: {
    width: 640,
    height: 360,
    clear_color: [0.04, 0.05, 0.08],
    active_camera: 'camera',
  },
  materials: {
    ground: { base_color: [0.22, 0.24, 0.22, 1.0], metallic: 0.0, roughness: 0.95 },
    red_metal: { base_color: [0.75, 0.12, 0.08, 1.0], metallic: 0.55, roughness: 0.35 },
    steel: { base_color: [0.65, 0.7, 0.75, 1.0], metallic: 0.9, roughness: 0.25 },
  },
  entities: {
    sun: {
      description: 'warm key light',
      light: { type: 'directional', color: [1.0, 0.93, 0.84], intensity: 10000.0 },
      transform: { rotation_euler_deg: [-50.0, 35.0, 0.0] },
    },
    camera: {
      description: 'main camera looking down the -Z axis',
      camera: { fov_deg: 50.0, near: 0.1, far: 200.0, active: true },
      transform: { translation: [0.0, 1.6, 5.2] },
    },
    ground: {
      mesh: { primitive: 'plane', material: 'ground', cast_shadow: false },
      transform: { translation: [0.0, 0.0, 0.0], scale: [12.0, 1.0, 12.0] },
    },
    hero_cube: {
      name: 'Hero Cube',
      description: 'red metal cube; the main subject',
      tags: ['hero', 'editable'],
      mesh: { primitive: 'cube', material: 'red_metal', cast_shadow: true },
      transform: {
        translation: [0.0, 0.75, 0.0],
        rotation_euler_deg: [0.0, 25.0, 0.0],
        scale: [1.2, 1.2, 1.2],
      },
    },
    steel_sphere: {
      name: 'Steel Sphere',
      description: 'reflective sphere beside the cube',
      mesh: { primitive: 'sphere', material: 'steel', cast_shadow: true },
      transform: { translation: [1.9, 0.5, 0.2] },
    },
  },
};

const FALLBACK_BATCH = {
  expected_revision: 0,
  dry_run: false,
  ops: [
    { op: 'set_light', id: 'sun', color: [1.0, 0.62, 0.3], intensity: 12000.0 },
    { op: 'set_material', material: 'ground', base_color: [0.3, 0.22, 0.12, 1.0] },
    { op: 'rename', id: 'hero_cube', name: 'Ember Cube' },
  ],
};

// ---------------------------------------------------------------------------
// Small utilities
// ---------------------------------------------------------------------------

function parsePort(raw) {
  if (raw === undefined || String(raw).trim() === '') return 4173;
  const port = Number(raw);
  if (!Number.isSafeInteger(port) || port < 1 || port > 65535) {
    console.error(`[studio] 无效的 PORT=${JSON.stringify(raw)}；应为 1–65535 的整数（默认 4173）。`);
    process.exit(1);
  }
  return port;
}

function isPlainObject(value) {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isFiniteNumber(value) {
  return typeof value === 'number' && Number.isFinite(value);
}

function isVec(value, length) {
  return Array.isArray(value) && value.length === length && value.every(isFiniteNumber);
}

function clone(value) {
  return structuredClone(value);
}

function roundMs(ms) {
  return Math.round(ms * 100) / 100;
}

function nowIso() {
  return new Date().toISOString();
}

function truncate(text, max) {
  const value = String(text);
  return value.length <= max ? value : `${value.slice(0, max - 1)}…`;
}

function canonical(value) {
  if (Array.isArray(value)) return value.map(canonical);
  if (isPlainObject(value)) {
    const out = {};
    for (const key of Object.keys(value).sort()) out[key] = canonical(value[key]);
    return out;
  }
  return value;
}

function deepEqual(a, b) {
  return JSON.stringify(canonical(a)) === JSON.stringify(canonical(b));
}

function compactJson(value, max = 140) {
  return truncate(JSON.stringify(value), max);
}

function formatVec(vec) {
  return `[${vec.map((n) => String(n)).join(', ')}]`;
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

class StudioError extends Error {
  constructor(status, code, message, extra = {}, headers = {}) {
    super(message);
    this.name = 'StudioError';
    this.status = status;
    this.code = code;
    this.extra = extra;
    this.headers = headers;
  }

  toBody() {
    const body = { error: this.message, code: this.code };
    for (const [key, value] of Object.entries(this.extra)) {
      if (value !== undefined) body[key] = value;
    }
    return body;
  }
}

function badRequest(message, hint) {
  return new StudioError(400, 'E_BAD_REQUEST', message, hint ? { hint } : {});
}

// ---------------------------------------------------------------------------
// Scene validation (mirrors the subset of nx_scene rules the demo touches)
// ---------------------------------------------------------------------------

const SCENE_CODE = {
  PARSE: 'E000',
  SCHEMA_VERSION: 'E001',
  ID: 'E002',
  ENTITY: 'E003',
  MATERIAL_REF: 'E004',
  VALUE: 'E005',
  CAMERA: 'E006',
  SETTINGS: 'E007',
  MATERIAL: 'E008',
  LIGHT: 'E009',
  RUNTIME: 'E010',
  MOTION: 'E011',
  ANIMATION: 'E012',
  ASSET: 'E013',
  TELEMETRY: 'E014',
};

const ID_PATTERN = /^[A-Za-z_][A-Za-z0-9_-]{0,63}$/;
const PRIMITIVE_VALUES = ['cube', 'sphere', 'plane', 'cylinder', 'cone', 'torus', 'capsule'];
const PATTERN_KINDS = ['checker', 'stripes', 'grid', 'dots'];
const ANIMATION_PROPERTIES = ['transform.translation', 'transform.rotation_euler_deg', 'transform.scale'];
const ANIMATION_EASINGS = ['linear', 'step', 'smooth'];
const ANIMATION_MIN_DURATION_S = 0.1;
const ANIMATION_MAX_DURATION_S = 600;
const ANIMATION_MIN_SPEED = 0.01;
const ANIMATION_MAX_SPEED = 20;

// P2 telemetry channels + material bindings (RFC-0012, mirror nx_scene).
const TELEMETRY_MAX_SAMPLES = 4096;
const TELEMETRY_UNIT_MAX_BYTES = 32;
const TELEMETRY_INTERPOLATIONS = ['linear', 'step'];
const TELEMETRY_TARGETS = ['material.base_color', 'material.emissive', 'material.metallic', 'material.roughness'];
const TELEMETRY_TARGET_ARITY = {
  'material.base_color': 4,
  'material.emissive': 3,
  'material.metallic': 1,
  'material.roughness': 1,
};

function defaultPattern() {
  return {
    kind: 'checker',
    color_a: [0.92, 0.9, 0.82, 1.0],
    color_b: [0.08, 0.09, 0.12, 1.0],
    scale: 8,
  };
}

function defaultAnimator() {
  return { clip: '', speed: 1.0, loop: true };
}

// ---------------------------------------------------------------------------
// P2-2 animation schema helpers (mirror nx_scene serde defaults + strict JSON)
// ---------------------------------------------------------------------------

function animationDeserializeError(pathValue, message) {
  return new StudioError(422, 'C_DESERIALIZE', `路径 '${pathValue}' 的值不符合场景 schema：${message}`, {
    path: pathValue,
    hint: 'check the JSON type/shape of the value（animations/clip/track/key/animator 字段严格校验类型、枚举与未知字段）',
  });
}

function animationNumber(value, pathValue, label) {
  if (typeof value !== 'number') throw animationDeserializeError(pathValue, `${label} 必须是数字`);
  return value;
}

function animationBoolean(value, pathValue, label) {
  if (typeof value !== 'boolean') throw animationDeserializeError(pathValue, `${label} 必须是布尔值`);
  return value;
}

function animationString(value, pathValue, label) {
  if (typeof value !== 'string') throw animationDeserializeError(pathValue, `${label} 必须是字符串`);
  return value;
}

function animationVec3(value, pathValue, label) {
  if (!Array.isArray(value) || value.length !== 3 || !value.every((component) => typeof component === 'number')) {
    throw animationDeserializeError(pathValue, `${label} 必须是 3 个数字的数组`);
  }
  return value.slice();
}

function animationEasing(value, pathValue) {
  const easing = animationString(value, pathValue, 'key.easing');
  if (!ANIMATION_EASINGS.includes(easing)) {
    throw animationDeserializeError(pathValue, `key.easing 必须是 ${ANIMATION_EASINGS.join('/')} 之一，实际为 ${JSON.stringify(easing)}`);
  }
  return easing;
}

function animationProperty(value, pathValue) {
  const property = animationString(value, pathValue, 'track.property');
  if (!ANIMATION_PROPERTIES.includes(property)) {
    throw animationDeserializeError(pathValue, `track.property 必须是 ${ANIMATION_PROPERTIES.join('/')} 之一，实际为 ${JSON.stringify(property)}`);
  }
  return property;
}

/** Normalize one `AnimKey` the way serde re-serializes `nx_scene::AnimKey`. */
function normalizeAnimKey(value, pathValue) {
  if (!isPlainObject(value)) throw animationDeserializeError(pathValue, 'anim key 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['at', 'value', 'easing'].includes(key)) throw animationDeserializeError(pathValue, `anim key 包含未知字段 '${key}'`);
  }
  if (!Object.hasOwn(value, 'value')) throw animationDeserializeError(pathValue, "anim key 缺少必填字段 'value'");
  const out = {
    at: value.at === undefined ? 0 : animationNumber(value.at, pathValue, 'key.at'),
    value: animationVec3(value.value, pathValue, 'key.value'),
  };
  if (value.easing !== undefined && animationEasing(value.easing, pathValue) !== 'linear') out.easing = value.easing;
  return out;
}

/** Normalize one `AnimationTrack` (serde defaults: none besides nested keys). */
function normalizeAnimTrack(value, pathValue) {
  if (!isPlainObject(value)) throw animationDeserializeError(pathValue, 'anim track 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['target', 'property', 'keys'].includes(key)) throw animationDeserializeError(pathValue, `anim track 包含未知字段 '${key}'`);
  }
  for (const key of ['target', 'property', 'keys']) {
    if (!Object.hasOwn(value, key)) throw animationDeserializeError(pathValue, `anim track 缺少必填字段 '${key}'`);
  }
  if (!Array.isArray(value.keys)) throw animationDeserializeError(pathValue, 'track.keys 必须是数组');
  return {
    target: animationString(value.target, pathValue, 'track.target'),
    property: animationProperty(value.property, pathValue),
    keys: value.keys.map((key) => normalizeAnimKey(key, pathValue)),
  };
}

function normalizeAnimKeys(value, pathValue) {
  if (!Array.isArray(value)) throw animationDeserializeError(pathValue, 'keys 必须是数组');
  return value.map((key) => normalizeAnimKey(key, pathValue));
}

function normalizeAnimTracks(value, pathValue) {
  if (!Array.isArray(value)) throw animationDeserializeError(pathValue, 'tracks 必须是数组');
  return value.map((track) => normalizeAnimTrack(track, pathValue));
}

/** Normalize one `AnimationClip` (loop defaults true, tracks default []). */
function normalizeAnimationClip(value, pathValue) {
  if (!isPlainObject(value)) throw animationDeserializeError(pathValue, 'animation clip 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['duration_s', 'loop', 'tracks'].includes(key)) throw animationDeserializeError(pathValue, `animation clip 包含未知字段 '${key}'`);
  }
  if (!Object.hasOwn(value, 'duration_s')) throw animationDeserializeError(pathValue, "animation clip 缺少必填字段 'duration_s'");
  return {
    duration_s: animationNumber(value.duration_s, pathValue, 'clip.duration_s'),
    loop: value.loop === undefined ? true : animationBoolean(value.loop, pathValue, 'clip.loop'),
    tracks: value.tracks === undefined ? [] : normalizeAnimTracks(value.tracks, pathValue),
  };
}

/** Normalize the whole `animations` map (keys sorted like `BTreeMap`). */
function normalizeAnimationsMap(value, pathValue) {
  if (!isPlainObject(value)) throw animationDeserializeError(pathValue, 'animations 必须是 clip_id → AnimationClip 的 JSON 对象');
  const out = {};
  for (const clipId of Object.keys(value).sort()) out[clipId] = normalizeAnimationClip(value[clipId], pathValue);
  return out;
}

/** Normalize `Animator` (speed default 1.0, loop default true; `clip` required). */
function normalizeAnimator(value, pathValue) {
  if (!isPlainObject(value)) throw animationDeserializeError(pathValue, 'animator 必须是 JSON 对象或 null');
  for (const key of Object.keys(value)) {
    if (!['clip', 'speed', 'loop'].includes(key)) throw animationDeserializeError(pathValue, `animator 包含未知字段 '${key}'`);
  }
  if (!Object.hasOwn(value, 'clip')) throw animationDeserializeError(pathValue, "animator 缺少必填字段 'clip'");
  return {
    clip: animationString(value.clip, pathValue, 'animator.clip'),
    speed: value.speed === undefined ? 1.0 : animationNumber(value.speed, pathValue, 'animator.speed'),
    loop: value.loop === undefined ? true : animationBoolean(value.loop, pathValue, 'animator.loop'),
  };
}

// ---------------------------------------------------------------------------
// P2-2 model assets (mirror nx_scene ModelRenderer defaults + strict JSON)
// ---------------------------------------------------------------------------

const MODEL_PATH_MAX_BYTES = 240;
const MODEL_PATH_HINT =
  "use a path like assets/models/nx/name.glb: forward slashes only, no leading slash, no ':' or '..' segments, no empty segments, at most 240 bytes, and a .glb/.gltf extension";

function modelDeserializeError(pathValue, message) {
  return new StudioError(422, 'C_DESERIALIZE', `路径 '${pathValue}' 的值不符合场景 schema：${message}`, {
    path: pathValue,
    hint: 'check the JSON type/shape of the value（model 仅接受 path/material/cast_shadow，类型严格校验、未知字段拒绝）',
  });
}

function modelString(value, pathValue, label) {
  if (typeof value !== 'string') throw modelDeserializeError(pathValue, `${label} 必须是字符串`);
  return value;
}

function modelBoolean(value, pathValue, label) {
  if (typeof value !== 'boolean') throw modelDeserializeError(pathValue, `${label} 必须是布尔值`);
  return value;
}

/**
 * `nx_scene::is_valid_model_path` (RFC-0009): project-relative asset path,
 * forward slashes only, under `assets/`, no empty/`.`/`..` segments, at most
 * 240 UTF-8 bytes, ends with `.glb`/`.gltf` (case-insensitive).
 */
function isValidModelPath(value) {
  if (typeof value !== 'string' || value.length === 0) return false;
  if (Buffer.byteLength(value, 'utf8') > MODEL_PATH_MAX_BYTES) return false;
  if (value.includes('\\') || value.includes(':') || value.startsWith('/')) return false;
  if (!value.startsWith('assets/')) return false;
  if (value.split('/').some((segment) => segment.length === 0 || segment === '.' || segment === '..')) return false;
  const lower = value.toLowerCase();
  return lower.endsWith('.glb') || lower.endsWith('.gltf');
}

/**
 * Normalize one `ModelRenderer` to the serde wire shape: `path` required;
 * `material` omitted while None (null clears); `cast_shadow` omitted while
 * true (default) and serialized only when false.
 */
function normalizeModel(value, pathValue) {
  if (!isPlainObject(value)) throw modelDeserializeError(pathValue, 'model 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['path', 'material', 'cast_shadow'].includes(key)) throw modelDeserializeError(pathValue, `model 包含未知字段 '${key}'`);
  }
  if (!Object.hasOwn(value, 'path')) throw modelDeserializeError(pathValue, "model 缺少必填字段 'path'");
  const out = { path: modelString(value.path, pathValue, 'model.path') };
  if (value.material !== undefined && value.material !== null) {
    out.material = modelString(value.material, pathValue, 'model.material');
  }
  if (value.cast_shadow !== undefined && !modelBoolean(value.cast_shadow, pathValue, 'model.cast_shadow')) {
    out.cast_shadow = false;
  }
  return out;
}

/** `ModelRenderer::default()` as serialized: `{path: "", cast_shadow: true}` (true omitted). */
function defaultModel() {
  return { path: '' };
}

// ---------------------------------------------------------------------------
// P2-2 material image textures (RFC-0011: mirror nx_scene path rules + serde)
// ---------------------------------------------------------------------------

const MATERIAL_TEXTURE_FIELDS = [
  'base_color_texture',
  'metallic_roughness_texture',
  'normal_texture',
  'occlusion_texture',
  'emissive_texture',
];
const TEXTURE_PATH_MAX_BYTES = 240;
const TEXTURE_PATH_HINT =
  "use a path like assets/textures/nx/name.png: forward slashes only, no leading slash, no ':' or '..' segments, no empty segments, at most 240 bytes, and a .png/.jpg/.jpeg extension";

function materialDeserializeError(pathValue, message) {
  return new StudioError(422, 'C_DESERIALIZE', `路径 '${pathValue}' 的值不符合场景 schema：${message}`, {
    path: pathValue,
    hint: 'material 的贴图字段只接受 assets/... 图片路径字符串，或 null 清除；其余类型不符合场景 schema',
  });
}

/**
 * `nx_scene::is_valid_texture_path` (RFC-0011): project-relative asset path,
 * forward slashes only, under `assets/`, no empty/`.`/`..` segments, at most
 * 240 UTF-8 bytes, ends with `.png`/`.jpg`/`.jpeg` (case-insensitive).
 * File existence/decoding is renderer preflight, not scene data validation.
 */
function isValidTexturePath(value) {
  if (typeof value !== 'string' || value.length === 0) return false;
  if (Buffer.byteLength(value, 'utf8') > TEXTURE_PATH_MAX_BYTES) return false;
  if (value.includes('\\') || value.includes(':') || value.startsWith('/')) return false;
  if (!value.startsWith('assets/')) return false;
  if (value.split('/').some((segment) => segment.length === 0 || segment === '.' || segment === '..')) return false;
  const lower = value.toLowerCase();
  return lower.endsWith('.png') || lower.endsWith('.jpg') || lower.endsWith('.jpeg');
}

/**
 * `Material.base_color_texture` / `.metallic_roughness_texture` /
 * `.normal_texture` / `.occlusion_texture` / `.emissive_texture` are
 * `Option<String>` with `skip_serializing_if = "Option::is_none"`: absent/null
 * stay omitted and only strings survive. Strict JSON typing mirrors serde:
 * any other value is `C_DESERIALIZE` at the `set` path.
 */
function normalizeMaterialTextures(value, pathValue) {
  const out = {};
  for (const field of MATERIAL_TEXTURE_FIELDS) {
    const fieldValue = value[field];
    if (fieldValue === undefined || fieldValue === null) continue;
    if (typeof fieldValue !== 'string') {
      throw materialDeserializeError(pathValue, `material.${field} 必须是字符串或 null`);
    }
    out[field] = fieldValue;
  }
  return out;
}

/**
 * Normalize a whole `Material` object for `set materials.<id>` / `set materials`:
 * keep the existing (lenient) mock storage for scalar fields, but apply the
 * Option<String> wire rules to the five texture fields (drop null, type-check
 * strings) so whole-object/map writes behave like serde round-trips.
 */
function normalizeMaterial(value, pathValue) {
  if (!isPlainObject(value)) throw materialDeserializeError(pathValue, 'material 必须是 JSON 对象');
  const out = clone(value);
  for (const field of MATERIAL_TEXTURE_FIELDS) delete out[field];
  Object.assign(out, normalizeMaterialTextures(value, pathValue));
  return out;
}

/** Normalize a whole `materials` map (`material_id -> Material`) like serde. */
function normalizeMaterialsMap(value, pathValue) {
  if (!isPlainObject(value)) throw materialDeserializeError(pathValue, 'materials 必须是 material id → Material 的 JSON 对象');
  const out = {};
  for (const id of Object.keys(value)) out[id] = normalizeMaterial(value[id], pathValue);
  return out;
}

// ---------------------------------------------------------------------------
// P2 telemetry channels + material bindings (RFC-0012, mirror nx_scene serde)
// ---------------------------------------------------------------------------

function telemetryDeserializeError(pathValue, message) {
  return new StudioError(422, 'C_DESERIALIZE', `路径 '${pathValue}' 的值不符合场景 schema：${message}`, {
    path: pathValue,
    hint: 'check the JSON type/shape of the value（telemetry/bindings 字段严格校验类型、枚举与未知字段）',
  });
}

function telemetryString(value, pathValue, label) {
  if (typeof value !== 'string') throw telemetryDeserializeError(pathValue, `${label} 必须是字符串`);
  return value;
}

function telemetryNumber(value, pathValue, label) {
  if (typeof value !== 'number') throw telemetryDeserializeError(pathValue, `${label} 必须是数字`);
  return value;
}

function telemetryInterpolation(value, pathValue) {
  const interpolation = telemetryString(value, pathValue, 'channel.interpolation');
  if (!TELEMETRY_INTERPOLATIONS.includes(interpolation)) {
    throw telemetryDeserializeError(
      pathValue,
      `channel.interpolation 必须是 ${TELEMETRY_INTERPOLATIONS.join('/')} 之一，实际为 ${JSON.stringify(interpolation)}`,
    );
  }
  return interpolation;
}

function telemetryTarget(value, pathValue) {
  const target = telemetryString(value, pathValue, 'binding.target');
  if (!TELEMETRY_TARGETS.includes(target)) {
    throw telemetryDeserializeError(
      pathValue,
      `binding.target 必须是 ${TELEMETRY_TARGETS.join('/')} 之一，实际为 ${JSON.stringify(target)}`,
    );
  }
  return target;
}

function telemetryNumberArray(value, pathValue, label) {
  if (!Array.isArray(value) || value.some((component) => typeof component !== 'number')) {
    throw telemetryDeserializeError(pathValue, `${label} 必须是数字数组`);
  }
  return value.slice();
}

function normalizeTelemetrySample(value, pathValue) {
  if (!isPlainObject(value)) throw telemetryDeserializeError(pathValue, 'telemetry sample 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['t', 'v'].includes(key)) throw telemetryDeserializeError(pathValue, `telemetry sample 包含未知字段 '${key}'`);
  }
  for (const key of ['t', 'v']) {
    if (!Object.hasOwn(value, key)) throw telemetryDeserializeError(pathValue, `telemetry sample 缺少必填字段 '${key}'`);
  }
  return { t: telemetryNumber(value.t, pathValue, 'sample.t'), v: telemetryNumber(value.v, pathValue, 'sample.v') };
}

function normalizeTelemetrySamples(value, pathValue) {
  if (!Array.isArray(value)) throw telemetryDeserializeError(pathValue, 'samples 必须是数组');
  return value.map((sample) => normalizeTelemetrySample(sample, pathValue));
}

/**
 * Normalize one `TelemetryChannel`: `unit` is omitted while None,
 * `interpolation` is omitted while `linear` (the serde default), `samples` is
 * required. Non-finite numbers survive to validation (E014), like serde f32.
 */
function normalizeTelemetryChannel(value, pathValue) {
  if (!isPlainObject(value)) throw telemetryDeserializeError(pathValue, 'telemetry channel 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['unit', 'interpolation', 'samples'].includes(key)) {
      throw telemetryDeserializeError(pathValue, `telemetry channel 包含未知字段 '${key}'`);
    }
  }
  if (!Object.hasOwn(value, 'samples')) throw telemetryDeserializeError(pathValue, "telemetry channel 缺少必填字段 'samples'");
  const out = {};
  if (value.unit !== undefined && value.unit !== null) out.unit = telemetryString(value.unit, pathValue, 'channel.unit');
  if (value.interpolation !== undefined) {
    const interpolation = telemetryInterpolation(value.interpolation, pathValue);
    if (interpolation !== 'linear') out.interpolation = interpolation;
  }
  out.samples = normalizeTelemetrySamples(value.samples, pathValue);
  return out;
}

/** Normalize the whole `telemetry` map (keys sorted like `BTreeMap`). */
function normalizeTelemetryMap(value, pathValue) {
  if (!isPlainObject(value)) throw telemetryDeserializeError(pathValue, 'telemetry 必须是 channel_id → TelemetryChannel 的 JSON 对象');
  const out = {};
  for (const channelId of Object.keys(value).sort()) {
    out[channelId] = normalizeTelemetryChannel(value[channelId], pathValue);
  }
  return out;
}

/** Normalize one `TelemetryBinding`: all six fields required; strict types. */
function normalizeBinding(value, pathValue) {
  if (!isPlainObject(value)) throw telemetryDeserializeError(pathValue, 'telemetry binding 必须是 JSON 对象');
  for (const key of Object.keys(value)) {
    if (!['channel', 'target', 'material', 'input', 'from', 'to'].includes(key)) {
      throw telemetryDeserializeError(pathValue, `telemetry binding 包含未知字段 '${key}'`);
    }
  }
  for (const key of ['channel', 'target', 'material', 'input', 'from', 'to']) {
    if (!Object.hasOwn(value, key)) throw telemetryDeserializeError(pathValue, `telemetry binding 缺少必填字段 '${key}'`);
  }
  if (
    !Array.isArray(value.input) ||
    value.input.length !== 2 ||
    value.input.some((component) => typeof component !== 'number')
  ) {
    throw telemetryDeserializeError(pathValue, 'binding.input 必须是 2 个数字的数组');
  }
  return {
    channel: telemetryString(value.channel, pathValue, 'binding.channel'),
    target: telemetryTarget(value.target, pathValue),
    material: telemetryString(value.material, pathValue, 'binding.material'),
    input: value.input.slice(),
    from: telemetryNumberArray(value.from, pathValue, 'binding.from'),
    to: telemetryNumberArray(value.to, pathValue, 'binding.to'),
  };
}

/** Normalize the whole `bindings` map (keys sorted like `BTreeMap`). */
function normalizeBindingsMap(value, pathValue) {
  if (!isPlainObject(value)) {
    throw telemetryDeserializeError(pathValue, 'bindings 必须是 binding_id → TelemetryBinding 的 JSON 对象');
  }
  const out = {};
  for (const bindingId of Object.keys(value).sort()) {
    out[bindingId] = normalizeBinding(value[bindingId], pathValue);
  }
  return out;
}

function telemetryChannelNotFound(pathValue, channelId) {
  return new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
    path: pathValue,
    hint: `telemetry channel '${channelId}' 不存在；set 不能创建新的 map 条目，请用 set path 'telemetry' 替换整个通道 map`,
  });
}

function bindingNotFound(pathValue, bindingId) {
  return new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
    path: pathValue,
    hint: `telemetry binding '${bindingId}' 不存在；set 不能创建新的 map 条目，请用 set path 'bindings' 替换整个 binding map`,
  });
}

function validateScene(scene) {
  const errors = [];
  const push = (code, message, at = null, hint = null) => {
    const issue = { code, message };
    if (at) issue.path = at;
    if (hint) issue.hint = hint;
    errors.push(issue);
  };

  if (!isPlainObject(scene)) {
    push(SCENE_CODE.PARSE, 'scene 必须是 JSON 对象');
    return errors;
  }
  if (scene.version !== SCENE_VERSION) {
    push(SCENE_CODE.SCHEMA_VERSION, `scene version 必须为 ${SCENE_VERSION}，实际为 ${JSON.stringify(scene.version)}`, 'version');
  }
  if (!Number.isSafeInteger(scene.revision) || scene.revision < 0) {
    push(SCENE_CODE.VALUE, 'revision 必须是非负整数', 'revision');
  }

  const settings = scene.settings;
  if (!isPlainObject(settings)) {
    push(SCENE_CODE.SETTINGS, 'settings 必须是 JSON 对象', 'settings');
  } else {
    for (const key of ['width', 'height']) {
      const value = settings[key];
      if (!Number.isInteger(value) || value < 1 || value > 8192) {
        push(SCENE_CODE.SETTINGS, `settings.${key} 必须在 1..=8192 之间，实际为 ${JSON.stringify(value)}`, `settings.${key}`);
      }
    }
  if (!Array.isArray(settings.clear_color) || settings.clear_color.length !== 3 || !settings.clear_color.every((c) => isFiniteNumber(c) && c >= 0)) {
      push(SCENE_CODE.SETTINGS, 'settings.clear_color 必须是 3 个有限非负数字', 'settings.clear_color');
    }
  }

  // P2-1 runtime/motion (mirrors nx_scene::validate for the fields the UI edits).
  if (scene.runtime !== undefined && scene.runtime !== null) {
    if (!isPlainObject(scene.runtime)) {
      push(SCENE_CODE.RUNTIME, 'runtime 必须是 JSON 对象或 null', 'runtime');
    } else {
      const runtime = scene.runtime;
      for (const key of Object.keys(runtime)) {
        if (!['fps', 'duration_s', 'loop'].includes(key)) {
          push(SCENE_CODE.RUNTIME, `runtime 包含未知字段 '${key}'`, `runtime.${key}`);
        }
      }
      if (runtime.fps !== undefined && (!Number.isInteger(runtime.fps) || runtime.fps < 1 || runtime.fps > 12)) {
        push(SCENE_CODE.RUNTIME, 'runtime.fps 必须是 1..=12 的整数', 'runtime.fps');
      }
      if (runtime.duration_s !== undefined && (!isFiniteNumber(runtime.duration_s) || runtime.duration_s < 1 || runtime.duration_s > 4)) {
        push(SCENE_CODE.RUNTIME, 'runtime.duration_s 必须是 1..=4 的有限数', 'runtime.duration_s');
      }
      if (runtime.loop !== undefined && typeof runtime.loop !== 'boolean') {
        push(SCENE_CODE.RUNTIME, 'runtime.loop 必须是布尔值', 'runtime.loop');
      }
    }
  }

  const entities = scene.entities;
  const materials = scene.materials;
  if (!isPlainObject(materials)) {
    push(SCENE_CODE.MATERIAL, 'materials 必须是 JSON 对象', 'materials');
  } else {
    for (const [id, material] of Object.entries(materials)) {
      if (!isPlainObject(material)) {
        push(SCENE_CODE.MATERIAL, `material '${id}' 必须是 JSON 对象`, `materials.${id}`);
        continue;
      }
      if (material.base_color !== undefined) {
        if (!Array.isArray(material.base_color) || material.base_color.length !== 4 || !material.base_color.every((c) => isFiniteNumber(c) && c >= 0 && c <= 1)) {
          push(SCENE_CODE.MATERIAL, 'base_color 的 4 个分量必须是 [0, 1] 内的有限数字', `materials.${id}.base_color`);
        }
      }
      if (material.metallic !== undefined && (!isFiniteNumber(material.metallic) || material.metallic < 0 || material.metallic > 1)) {
        push(SCENE_CODE.MATERIAL, 'metallic 必须是 [0, 1] 内的有限数字', `materials.${id}.metallic`);
      }
      if (material.roughness !== undefined && (!isFiniteNumber(material.roughness) || material.roughness <= 0 || material.roughness > 1)) {
        push(SCENE_CODE.MATERIAL, 'roughness 必须是 (0, 1] 内的有限数字', `materials.${id}.roughness`);
      }
      if (material.emissive !== undefined && !isVec(material.emissive, 3)) {
        push(SCENE_CODE.MATERIAL, 'emissive 必须是 3 个有限数字', `materials.${id}.emissive`);
      }
      if (material.unlit !== undefined && typeof material.unlit !== 'boolean') {
        push(SCENE_CODE.MATERIAL, 'unlit 必须是布尔值', `materials.${id}.unlit`);
      }
      if (material.pattern !== undefined && material.pattern !== null) {
        if (!isPlainObject(material.pattern)) {
          push(SCENE_CODE.MATERIAL, 'pattern 必须是 JSON 对象或 null', `materials.${id}.pattern`);
        } else {
          const pattern = material.pattern;
          for (const key of Object.keys(pattern)) {
            if (!['kind', 'color_a', 'color_b', 'scale'].includes(key)) {
              push(SCENE_CODE.MATERIAL, `pattern 包含未知字段 '${key}'`, `materials.${id}.pattern.${key}`);
            }
          }
          if (!PATTERN_KINDS.includes(pattern.kind)) {
            push(
              SCENE_CODE.MATERIAL,
              `pattern.kind 必须是 checker/stripes/grid/dots 之一，实际为 ${JSON.stringify(pattern.kind)}`,
              `materials.${id}.pattern.kind`,
            );
          }
          for (const [name, color] of [
            ['color_a', pattern.color_a],
            ['color_b', pattern.color_b],
          ]) {
            if (color === undefined) continue; // serde default
            if (!Array.isArray(color) || color.length !== 4 || !color.every((c) => isFiniteNumber(c) && c >= 0 && c <= 1)) {
              push(
                SCENE_CODE.MATERIAL,
                `pattern.${name} 的 4 个分量必须是 [0, 1] 内的有限数字`,
                `materials.${id}.pattern.${name}`,
              );
            }
          }
          if (pattern.scale !== undefined && (!Number.isInteger(pattern.scale) || pattern.scale < 2 || pattern.scale > 64)) {
            push(
              SCENE_CODE.MATERIAL,
              `pattern.scale 必须是 2..=64 的整数，实际为 ${JSON.stringify(pattern.scale)}`,
              `materials.${id}.pattern.scale`,
            );
          }
        }
      }
      // P2-2 material image textures (RFC-0011): E013 at materials.<id>.<field>.
      for (const field of MATERIAL_TEXTURE_FIELDS) {
        const texturePath = material[field];
        if (texturePath === undefined || texturePath === null) continue;
        if (typeof texturePath !== 'string') {
          push(SCENE_CODE.PARSE, `material '${id}' 的 ${field} 必须是字符串或 null`, `materials.${id}.${field}`);
        } else if (!isValidTexturePath(texturePath)) {
          push(
            SCENE_CODE.ASSET,
            `material '${id}' has invalid ${field} '${texturePath}': expected a project-relative asset path under assets/ ending in .png, .jpg or .jpeg`,
            `materials.${id}.${field}`,
            TEXTURE_PATH_HINT,
          );
        }
      }
      // `pattern` + `base_color_texture` both fill the base-colour texture
      // slot: E008 at materials.<id>.base_color_texture regardless of order.
      if (
        material.pattern !== undefined &&
        material.pattern !== null &&
        material.base_color_texture !== undefined &&
        material.base_color_texture !== null
      ) {
        push(
          SCENE_CODE.MATERIAL,
          `material '${id}' sets both pattern and base_color_texture; they are mutually exclusive because both fill the base-colour texture slot`,
          `materials.${id}.base_color_texture`,
          'remove either `pattern` or `base_color_texture`; set one of them to null to clear it',
        );
      }
    }
  }

  if (!isPlainObject(entities)) {
    push(SCENE_CODE.ENTITY, 'entities 必须是 JSON 对象', 'entities');
    return errors;
  }

  for (const [id, entity] of Object.entries(entities)) {
    if (!ID_PATTERN.test(id)) {
      push(SCENE_CODE.ID, `非法实体 id '${id}'`, `entities.${id}`, 'id 需匹配 [A-Za-z_][A-Za-z0-9_-]{0,63}');
    }
    if (!isPlainObject(entity)) {
      push(SCENE_CODE.ENTITY, `entity '${id}' 必须是 JSON 对象`, `entities.${id}`);
      continue;
    }
    if (entity.name !== undefined && (typeof entity.name !== 'string' || entity.name.length === 0)) {
      push(SCENE_CODE.ENTITY, 'entity name 不能为空', `entities.${id}.name`);
    }
    if (entity.tags !== undefined && (!Array.isArray(entity.tags) || entity.tags.some((t) => typeof t !== 'string' || t.length === 0))) {
      push(SCENE_CODE.ENTITY, 'entity tags 必须是非空字符串数组', `entities.${id}.tags`);
    }
    if (entity.transform !== undefined) {
      if (!isPlainObject(entity.transform)) {
        push(SCENE_CODE.ENTITY, 'transform 必须是 JSON 对象', `entities.${id}.transform`);
      } else {
        for (const key of ['translation', 'rotation_euler_deg', 'scale']) {
          const value = entity.transform[key];
          if (value !== undefined && !isVec(value, 3)) {
            push(SCENE_CODE.VALUE, `transform.${key} 必须是 3 个有限数字`, `entities.${id}.transform.${key}`);
          }
        }
      }
    }
    if (entity.mesh !== undefined) {
      if (!isPlainObject(entity.mesh)) {
        push(SCENE_CODE.ENTITY, 'mesh 必须是 JSON 对象', `entities.${id}.mesh`);
      } else {
        if (entity.mesh.primitive !== undefined && !PRIMITIVE_VALUES.includes(entity.mesh.primitive)) {
          push(
            SCENE_CODE.VALUE,
            `mesh.primitive 必须是 ${PRIMITIVE_VALUES.join('/')} 之一，实际为 ${JSON.stringify(entity.mesh.primitive)}`,
            `entities.${id}.mesh.primitive`,
          );
        }
        if (entity.mesh.material !== undefined && entity.mesh.material !== null) {
          if (typeof entity.mesh.material !== 'string' || !isPlainObject(materials) || !Object.hasOwn(materials, entity.mesh.material)) {
            push(
              SCENE_CODE.MATERIAL_REF,
              `entity '${id}' 引用了不存在的材质 '${entity.mesh.material}'`,
              `entities.${id}.mesh.material`,
              '添加该材质或修正引用',
            );
          }
        }
      }
    }
    if (entity.camera !== undefined) {
      if (!isPlainObject(entity.camera)) {
        push(SCENE_CODE.CAMERA, 'camera 必须是 JSON 对象', `entities.${id}.camera`);
      } else {
        const cam = entity.camera;
        if (cam.fov_deg !== undefined && (!isFiniteNumber(cam.fov_deg) || cam.fov_deg <= 0 || cam.fov_deg >= 180)) {
          push(SCENE_CODE.CAMERA, `camera.fov_deg 必须在 (0, 180) 内，实际为 ${JSON.stringify(cam.fov_deg)}`, `entities.${id}.camera.fov_deg`);
        }
        if (cam.near !== undefined && (!isFiniteNumber(cam.near) || cam.near <= 0)) {
          push(SCENE_CODE.CAMERA, 'camera.near 必须是有限正数', `entities.${id}.camera.near`);
        }
        if (cam.far !== undefined && (!isFiniteNumber(cam.far) || (isFiniteNumber(cam.near) && cam.far <= cam.near))) {
          push(SCENE_CODE.CAMERA, 'camera.far 必须是有限数且大于 near', `entities.${id}.camera.far`);
        }
      }
    }
    if (entity.light !== undefined) {
      if (!isPlainObject(entity.light)) {
        push(SCENE_CODE.LIGHT, 'light 必须是 JSON 对象', `entities.${id}.light`);
      } else {
        const light = entity.light;
        if (light.type !== 'directional' && light.type !== 'point') {
          push(SCENE_CODE.LIGHT, `light.type 必须是 'directional' 或 'point'`, `entities.${id}.light.type`);
        }
        if (light.color !== undefined && !isVec(light.color, 3)) {
          push(SCENE_CODE.LIGHT, 'light.color 必须是 3 个有限数字', `entities.${id}.light.color`);
        }
        if (light.intensity !== undefined && (!isFiniteNumber(light.intensity) || light.intensity < 0)) {
          push(SCENE_CODE.LIGHT, 'light.intensity 必须是有限且 >= 0 的数字', `entities.${id}.light.intensity`);
        }
      }
    }
    if (entity.motion !== undefined && entity.motion !== null) {
      if (!isPlainObject(entity.motion)) {
        push(SCENE_CODE.MOTION, 'motion 必须是 JSON 对象或 null', `entities.${id}.motion`);
      } else {
        const motion = entity.motion;
        for (const key of Object.keys(motion)) {
          if (!['spin_deg_per_s', 'orbit'].includes(key)) {
            push(SCENE_CODE.MOTION, `motion 包含未知字段 '${key}'`, `entities.${id}.motion.${key}`);
          }
        }
        if (
          motion.spin_deg_per_s !== undefined &&
          (!isVec(motion.spin_deg_per_s, 3) || motion.spin_deg_per_s.some((value) => Math.abs(value) > 3600))
        ) {
          push(
            SCENE_CODE.MOTION,
            'motion.spin_deg_per_s 必须是 3 个有限数且 |v| ≤ 3600 (deg/s)',
            `entities.${id}.motion.spin_deg_per_s`,
          );
        }
        if (motion.orbit !== undefined && motion.orbit !== null) {
          if (!isPlainObject(motion.orbit)) {
            push(SCENE_CODE.MOTION, 'motion.orbit 必须是 JSON 对象或 null', `entities.${id}.motion.orbit`);
          } else {
            const orbit = motion.orbit;
            for (const key of Object.keys(orbit)) {
              if (!['center', 'speed_deg_per_s'].includes(key)) {
                push(SCENE_CODE.MOTION, `motion.orbit 包含未知字段 '${key}'`, `entities.${id}.motion.orbit.${key}`);
              }
            }
            if (orbit.center !== undefined && !isVec(orbit.center, 3)) {
              push(SCENE_CODE.MOTION, 'motion.orbit.center 必须是 3 个有限数字', `entities.${id}.motion.orbit.center`);
            }
            if (
              orbit.speed_deg_per_s !== undefined &&
              (!isFiniteNumber(orbit.speed_deg_per_s) || Math.abs(orbit.speed_deg_per_s) > 3600)
            ) {
              push(
                SCENE_CODE.MOTION,
                'motion.orbit.speed_deg_per_s 必须是有限数且 |v| ≤ 3600 (deg/s)',
                `entities.${id}.motion.orbit.speed_deg_per_s`,
              );
            }
          }
        }
      }
    }
    // P2-2 model assets: glTF/GLB path rules (E013), material override (E004)
    // and strict JSON typing/unknown fields (E000 on import).
    if (entity.model !== undefined && entity.model !== null) {
      const modelPath = `entities.${id}.model`;
      if (!isPlainObject(entity.model)) {
        push(
          SCENE_CODE.PARSE,
          'model 必须是 JSON 对象或 null',
          modelPath,
          'model 形如 {"path":"assets/models/nx/name.glb","material":"<existing material id>","cast_shadow":true}',
        );
      } else {
        const model = entity.model;
        for (const key of Object.keys(model)) {
          if (!['path', 'material', 'cast_shadow'].includes(key)) {
            push(SCENE_CODE.PARSE, `model 包含未知字段 '${key}'`, `${modelPath}.${key}`);
          }
        }
        if (!Object.hasOwn(model, 'path')) {
          push(SCENE_CODE.PARSE, "model 缺少必填字段 'path'", `${modelPath}.path`);
        } else if (typeof model.path !== 'string') {
          push(SCENE_CODE.PARSE, 'model.path 必须是字符串', `${modelPath}.path`);
        } else if (!isValidModelPath(model.path)) {
          push(
            SCENE_CODE.ASSET,
            `entity '${id}' has invalid model.path '${model.path}': expected a project-relative asset path under assets/ ending in .glb or .gltf`,
            `${modelPath}.path`,
            MODEL_PATH_HINT,
          );
        }
        if (model.material !== undefined && model.material !== null) {
          if (typeof model.material !== 'string') {
            push(SCENE_CODE.PARSE, 'model.material 必须是字符串或 null', `${modelPath}.material`);
          } else if (!isPlainObject(materials) || !Object.hasOwn(materials, model.material)) {
            push(
              SCENE_CODE.MATERIAL_REF,
              `entity '${id}' model references unknown material '${model.material}'`,
              `${modelPath}.material`,
              `add materials.${model.material} or point model.material at an existing material`,
            );
          }
        }
        if (model.cast_shadow !== undefined && typeof model.cast_shadow !== 'boolean') {
          push(SCENE_CODE.PARSE, 'model.cast_shadow 必须是布尔值', `${modelPath}.cast_shadow`);
        }
      }
    }
    // P2-2 animation binding: clip must reference an existing clip; speed in bounds.
    if (entity.animator !== undefined && entity.animator !== null) {
      const animatorPath = `entities.${id}.animator`;
      if (!isPlainObject(entity.animator)) {
        push(SCENE_CODE.ANIMATION, 'animator 必须是 JSON 对象或 null', animatorPath);
      } else {
        const animator = entity.animator;
        for (const key of Object.keys(animator)) {
          if (!['clip', 'speed', 'loop'].includes(key)) {
            push(SCENE_CODE.ANIMATION, `animator 包含未知字段 '${key}'`, `${animatorPath}.${key}`);
          }
        }
        if (typeof animator.clip !== 'string') {
          push(SCENE_CODE.ANIMATION, 'animator.clip 必须是字符串', `${animatorPath}.clip`);
        } else if (!isPlainObject(scene.animations) || !Object.hasOwn(scene.animations, animator.clip)) {
          push(
            SCENE_CODE.ANIMATION,
            `entity '${id}' animator 引用了不存在的动画 clip '${animator.clip}'`,
            `${animatorPath}.clip`,
            '添加该动画 clip 或修正 animator.clip',
          );
        }
        const speed = animator.speed === undefined ? 1.0 : animator.speed;
        if (!isFiniteNumber(speed) || speed < ANIMATION_MIN_SPEED || speed > ANIMATION_MAX_SPEED) {
          push(
            SCENE_CODE.ANIMATION,
            `animator.speed 必须是有限数且在 ${ANIMATION_MIN_SPEED}..=${ANIMATION_MAX_SPEED} 内，实际为 ${String(speed)}`,
            `${animatorPath}.speed`,
          );
        }
        if (animator.loop !== undefined && typeof animator.loop !== 'boolean') {
          push(SCENE_CODE.ANIMATION, 'animator.loop 必须是布尔值', `${animatorPath}.loop`);
        }
      }
    }
  }

  // P2-2 animation clips (mirrors nx_scene::validate error_code::ANIMATION / E012).
  if (scene.animations !== undefined) {
    if (!isPlainObject(scene.animations)) {
      push(SCENE_CODE.ANIMATION, 'animations 必须是 clip_id → AnimationClip 的 JSON 对象', 'animations');
    } else {
      for (const clipId of Object.keys(scene.animations).sort()) {
        const clipPath = `animations.${clipId}`;
        if (!ID_PATTERN.test(clipId)) {
          push(
            SCENE_CODE.ANIMATION,
            `非法动画 clip id '${clipId}'：id 需匹配 [A-Za-z_][A-Za-z0-9_-]{0,63}`,
            clipPath,
          );
        }
        const clip = scene.animations[clipId];
        if (!isPlainObject(clip)) {
          push(SCENE_CODE.ANIMATION, `animation '${clipId}' 必须是 JSON 对象`, clipPath);
          continue;
        }
        const duration = clip.duration_s;
        if (
          !isFiniteNumber(duration) ||
          duration < ANIMATION_MIN_DURATION_S ||
          duration > ANIMATION_MAX_DURATION_S
        ) {
          push(
            SCENE_CODE.ANIMATION,
            `animation duration_s 必须是有限数且在 ${ANIMATION_MIN_DURATION_S}..=${ANIMATION_MAX_DURATION_S} 内，实际为 ${String(duration)}`,
            `${clipPath}.duration_s`,
          );
        }
        if (clip.loop !== undefined && typeof clip.loop !== 'boolean') {
          push(SCENE_CODE.ANIMATION, 'animation loop 必须是布尔值', `${clipPath}.loop`);
        }
        if (clip.tracks !== undefined && !Array.isArray(clip.tracks)) {
          push(SCENE_CODE.ANIMATION, 'animation tracks 必须是数组', `${clipPath}.tracks`);
          continue;
        }
        const tracks = Array.isArray(clip.tracks) ? clip.tracks : [];
        const seenTracks = new Set();
        for (let trackIndex = 0; trackIndex < tracks.length; trackIndex += 1) {
          const track = tracks[trackIndex];
          const trackPath = `${clipPath}.tracks[${trackIndex}]`;
          if (!isPlainObject(track)) {
            push(SCENE_CODE.ANIMATION, `animation '${clipId}' track 必须是 JSON 对象`, trackPath);
            continue;
          }
          if (
            typeof track.target !== 'string' ||
            !isPlainObject(entities) ||
            !Object.hasOwn(entities, track.target)
          ) {
            push(
              SCENE_CODE.ANIMATION,
              `animation '${clipId}' track 引用了不存在的实体 '${track.target}'`,
              `${trackPath}.target`,
            );
          }
          if (!ANIMATION_PROPERTIES.includes(track.property)) {
            push(
              SCENE_CODE.ANIMATION,
              `animation '${clipId}' track property 必须是 ${ANIMATION_PROPERTIES.join('/')} 之一，实际为 ${JSON.stringify(track.property)}`,
              `${trackPath}.property`,
            );
          }
          if (typeof track.target === 'string' && ANIMATION_PROPERTIES.includes(track.property)) {
            const trackKey = `${track.target}\u0000${track.property}`;
            if (seenTracks.has(trackKey)) {
              push(
                SCENE_CODE.ANIMATION,
                `animation '${clipId}' 存在重复的 track '${track.target}' / ${track.property}`,
                trackPath,
              );
            } else {
              seenTracks.add(trackKey);
            }
          }
          if (!Array.isArray(track.keys)) {
            push(
              SCENE_CODE.ANIMATION,
              `animation '${clipId}' track for '${track.target}' keys 必须是数组`,
              `${trackPath}.keys`,
            );
            continue;
          }
          if (track.keys.length === 0) {
            push(
              SCENE_CODE.ANIMATION,
              `animation '${clipId}' track for '${track.target}' 至少需要一个 key`,
              `${trackPath}.keys`,
            );
            continue;
          }
          let previousAt = null;
          for (let keyIndex = 0; keyIndex < track.keys.length; keyIndex += 1) {
            const key = track.keys[keyIndex];
            const keyPath = `${trackPath}.keys[${keyIndex}]`;
            if (!isPlainObject(key)) {
              push(SCENE_CODE.ANIMATION, `animation '${clipId}' key 必须是 JSON 对象`, keyPath);
              continue;
            }
            const at = key.at === undefined ? 0 : key.at;
            const atOk = isFiniteNumber(at) && at >= 0 && at <= duration;
            if (!atOk) {
              push(
                SCENE_CODE.ANIMATION,
                `key.at 必须是有限数且在 0..=duration_s (${String(duration)}) 内，实际为 ${String(at)}`,
                `${keyPath}.at`,
              );
            }
            if (previousAt !== null && isFiniteNumber(at) && at <= previousAt) {
              push(
                SCENE_CODE.ANIMATION,
                `key.at 必须严格递增（前一个 key 在 ${String(previousAt)}，当前 ${String(at)}）`,
                `${keyPath}.at`,
              );
            }
            previousAt = at;
            if (!Array.isArray(key.value) || key.value.length !== 3) {
              push(SCENE_CODE.ANIMATION, 'key.value 必须是 3 个数字', `${keyPath}.value`);
            } else {
              for (let componentIndex = 0; componentIndex < key.value.length; componentIndex += 1) {
                if (!isFiniteNumber(key.value[componentIndex])) {
                  push(
                    SCENE_CODE.ANIMATION,
                    'key.value 分量必须是有限数',
                    `${keyPath}.value[${componentIndex}]`,
                  );
                }
              }
            }
            if (key.easing !== undefined && !ANIMATION_EASINGS.includes(key.easing)) {
              push(
                SCENE_CODE.ANIMATION,
                `key.easing 必须是 ${ANIMATION_EASINGS.join('/')} 之一，实际为 ${JSON.stringify(key.easing)}`,
                `${keyPath}.easing`,
              );
            }
          }
        }
      }
    }
  }

  // P2 telemetry channels (RFC-0012: mirrors nx_scene error_code::TELEMETRY / E014).
  if (scene.telemetry !== undefined) {
    if (!isPlainObject(scene.telemetry)) {
      push(SCENE_CODE.TELEMETRY, 'telemetry 必须是 channel_id → TelemetryChannel 的 JSON 对象', 'telemetry');
    } else {
      for (const channelId of Object.keys(scene.telemetry).sort()) {
        const channelPath = `telemetry.${channelId}`;
        const channel = scene.telemetry[channelId];
        if (!isPlainObject(channel)) {
          push(SCENE_CODE.TELEMETRY, `telemetry channel '${channelId}' 必须是 JSON 对象`, channelPath);
          continue;
        }
        if (channel.unit !== undefined && channel.unit !== null) {
          if (typeof channel.unit !== 'string') {
            push(SCENE_CODE.TELEMETRY, `telemetry channel '${channelId}' unit 必须是字符串`, `${channelPath}.unit`);
          } else {
            const unitBytes = Buffer.byteLength(channel.unit, 'utf8');
            if (unitBytes > TELEMETRY_UNIT_MAX_BYTES) {
              push(
                SCENE_CODE.TELEMETRY,
                `telemetry channel '${channelId}' unit 超过 ${TELEMETRY_UNIT_MAX_BYTES} 字节上限（${unitBytes} 字节）`,
                `${channelPath}.unit`,
              );
            }
          }
        }
        if (channel.interpolation !== undefined && !TELEMETRY_INTERPOLATIONS.includes(channel.interpolation)) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry channel '${channelId}' interpolation 必须是 ${TELEMETRY_INTERPOLATIONS.join('/')} 之一，实际为 ${JSON.stringify(channel.interpolation)}`,
            `${channelPath}.interpolation`,
          );
        }
        if (!Array.isArray(channel.samples)) {
          push(SCENE_CODE.TELEMETRY, `telemetry channel '${channelId}' samples 必须是数组`, `${channelPath}.samples`);
          continue;
        }
        if (channel.samples.length === 0) {
          push(SCENE_CODE.TELEMETRY, `telemetry channel '${channelId}' 至少需要 1 个 sample`, `${channelPath}.samples`);
        }
        if (channel.samples.length > TELEMETRY_MAX_SAMPLES) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry channel '${channelId}' samples 数量 ${channel.samples.length} 超过上限 ${TELEMETRY_MAX_SAMPLES}`,
            `${channelPath}.samples`,
          );
        }
        let previousT = null;
        for (let sampleIndex = 0; sampleIndex < channel.samples.length; sampleIndex += 1) {
          const sample = channel.samples[sampleIndex];
          const samplePath = `${channelPath}.samples[${sampleIndex}]`;
          if (!isPlainObject(sample)) {
            push(SCENE_CODE.TELEMETRY, `telemetry channel '${channelId}' sample 必须是 JSON 对象`, samplePath);
            continue;
          }
          const t = sample.t;
          if (!isFiniteNumber(t) || t < 0) {
            push(
              SCENE_CODE.TELEMETRY,
              `telemetry sample.t 必须是有限数且 >= 0，实际为 ${String(t)}`,
              `${samplePath}.t`,
            );
          }
          if (previousT !== null && isFiniteNumber(t) && t <= previousT) {
            push(
              SCENE_CODE.TELEMETRY,
              `telemetry sample.t 必须严格递增（前一个 sample 在 ${String(previousT)}，当前 ${String(t)}）`,
              `${samplePath}.t`,
            );
          }
          previousT = t;
          if (!isFiniteNumber(sample.v)) {
            push(SCENE_CODE.TELEMETRY, `telemetry sample.v 必须是有限数，实际为 ${String(sample.v)}`, `${samplePath}.v`);
          }
        }
      }
    }
  }

  // P2 telemetry material bindings (E014).
  if (scene.bindings !== undefined) {
    if (!isPlainObject(scene.bindings)) {
      push(SCENE_CODE.TELEMETRY, 'bindings 必须是 binding_id → TelemetryBinding 的 JSON 对象', 'bindings');
    } else {
      for (const bindingId of Object.keys(scene.bindings).sort()) {
        const bindingPath = `bindings.${bindingId}`;
        const binding = scene.bindings[bindingId];
        if (!isPlainObject(binding)) {
          push(SCENE_CODE.TELEMETRY, `telemetry binding '${bindingId}' 必须是 JSON 对象`, bindingPath);
          continue;
        }
        if (
          typeof binding.channel !== 'string' ||
          !isPlainObject(scene.telemetry) ||
          !Object.hasOwn(scene.telemetry, binding.channel)
        ) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry binding '${bindingId}' 引用了不存在的 channel '${String(binding.channel)}'`,
            `${bindingPath}.channel`,
            '添加该 telemetry channel 或修正 binding.channel',
          );
        }
        if (
          typeof binding.material !== 'string' ||
          !isPlainObject(scene.materials) ||
          !Object.hasOwn(scene.materials, binding.material)
        ) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry binding '${bindingId}' 引用了不存在的材质 '${String(binding.material)}'`,
            `${bindingPath}.material`,
            '添加该材质或修正 binding.material',
          );
        }
        const target = binding.target;
        if (!TELEMETRY_TARGETS.includes(target)) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry binding target 必须是 ${TELEMETRY_TARGETS.join('/')} 之一，实际为 ${JSON.stringify(target)}`,
            `${bindingPath}.target`,
          );
          continue;
        }
        const arity = TELEMETRY_TARGET_ARITY[target];
        const inRange = (component) => {
          if (!isFiniteNumber(component)) return false;
          if (target === 'material.base_color' || target === 'material.metallic') return component >= 0 && component <= 1;
          if (target === 'material.emissive') return component >= 0;
          return component > 0 && component <= 1; // material.roughness: (0, 1]
        };
        for (const field of ['from', 'to']) {
          const values = binding[field];
          const fieldPath = `${bindingPath}.${field}`;
          if (!Array.isArray(values)) {
            push(SCENE_CODE.TELEMETRY, `telemetry binding '${bindingId}' ${field} 必须是数字数组`, fieldPath);
            continue;
          }
          if (values.length !== arity) {
            push(
              SCENE_CODE.TELEMETRY,
              `telemetry binding '${bindingId}' ${field} 长度必须为 ${arity}（target ${target}），实际为 ${values.length}`,
              fieldPath,
            );
            continue;
          }
          if (!values.every(isFiniteNumber)) {
            push(SCENE_CODE.TELEMETRY, `telemetry binding '${bindingId}' ${field} 的分量必须是有限数`, fieldPath);
            continue;
          }
          if (!values.every(inRange)) {
            push(
              SCENE_CODE.TELEMETRY,
              `telemetry binding '${bindingId}' ${field} 的分量超出 target ${target} 的取值范围（base_color 0..=1, emissive >= 0, metallic 0..=1, roughness (0, 1]）`,
              fieldPath,
            );
          }
        }
        const input = binding.input;
        if (
          !Array.isArray(input) ||
          input.length !== 2 ||
          !isFiniteNumber(input[0]) ||
          !isFiniteNumber(input[1]) ||
          !(input[0] < input[1])
        ) {
          push(
            SCENE_CODE.TELEMETRY,
            `telemetry binding '${bindingId}' input 必须是 [min, max] 两个有限数且 min < max`,
            `${bindingPath}.input`,
          );
        }
      }
    }
  }

  if (isPlainObject(settings) && settings.active_camera !== undefined && settings.active_camera !== null) {
    const camId = settings.active_camera;
    const camEntity = isPlainObject(entities) ? entities[camId] : undefined;
    if (!camEntity) {
      push(SCENE_CODE.CAMERA, `settings.active_camera 引用了不存在的实体 '${camId}'`, 'settings.active_camera');
    } else if (!isPlainObject(camEntity.camera)) {
      push(SCENE_CODE.CAMERA, `settings.active_camera 引用的实体 '${camId}' 没有 camera 组件`, 'settings.active_camera');
    }
  }

  return errors;
}

// ---------------------------------------------------------------------------
// Scene diff (same shape as nx_scene::SceneDiff)
// ---------------------------------------------------------------------------

function diffScenes(before, after) {
  const diff = {
    revision_before: Number.isSafeInteger(before.revision) ? before.revision : 0,
    revision_after: Number.isSafeInteger(after.revision) ? after.revision : 0,
    version_changed: !deepEqual(before.version ?? SCENE_VERSION, after.version ?? SCENE_VERSION),
    settings_changed: !deepEqual(before.settings ?? {}, after.settings ?? {}),
    runtime_changed: !deepEqual(before.runtime ?? null, after.runtime ?? null),
    animations_changed: !deepEqual(before.animations ?? {}, after.animations ?? {}),
    telemetry_changed: !deepEqual(before.telemetry ?? {}, after.telemetry ?? {}),
    bindings_changed: !deepEqual(before.bindings ?? {}, after.bindings ?? {}),
    added_entities: [],
    removed_entities: [],
    changed_entities: [],
    added_materials: [],
    removed_materials: [],
    changed_materials: [],
  };
  const beforeEntities = isPlainObject(before.entities) ? before.entities : {};
  const afterEntities = isPlainObject(after.entities) ? after.entities : {};
  for (const id of Object.keys(afterEntities).sort()) {
    if (!Object.hasOwn(beforeEntities, id)) diff.added_entities.push(id);
    else if (!deepEqual(beforeEntities[id], afterEntities[id])) diff.changed_entities.push(id);
  }
  for (const id of Object.keys(beforeEntities).sort()) {
    if (!Object.hasOwn(afterEntities, id)) diff.removed_entities.push(id);
  }
  const beforeMaterials = isPlainObject(before.materials) ? before.materials : {};
  const afterMaterials = isPlainObject(after.materials) ? after.materials : {};
  for (const id of Object.keys(afterMaterials).sort()) {
    if (!Object.hasOwn(beforeMaterials, id)) diff.added_materials.push(id);
    else if (!deepEqual(beforeMaterials[id], afterMaterials[id])) diff.changed_materials.push(id);
  }
  for (const id of Object.keys(beforeMaterials).sort()) {
    if (!Object.hasOwn(afterMaterials, id)) diff.removed_materials.push(id);
  }
  return diff;
}

// ---------------------------------------------------------------------------
// op shape validation (parse-time; mirrors nx_commands' serde + deny_unknown_fields)
// ---------------------------------------------------------------------------

const OP_SHAPES = {
  spawn: { required: ['id', 'entity'], optional: [] },
  delete: { required: ['id'], optional: [] },
  set: { required: ['path', 'value'], optional: [] },
  set_transform: { required: ['id'], optional: ['translation', 'rotation_euler_deg', 'scale'] },
  set_light: { required: ['id'], optional: ['color', 'intensity'] },
  set_material: { required: ['material'], optional: ['base_color', 'metallic', 'roughness', 'emissive', 'pattern', 'unlit'] },
  rename: { required: ['id', 'name'], optional: [] },
};

const OP_NAMES = Object.keys(OP_SHAPES);

function opParseError(index, message, extra = {}) {
  return new StudioError(400, 'C_PARSE', message, { op_index: index, ...extra });
}

function normalizeOp(raw, index) {
  if (!isPlainObject(raw)) throw opParseError(index, `ops[${index}] 必须是 JSON 对象`);
  const kind = raw.op;
  if (typeof kind !== 'string') throw opParseError(index, `ops[${index}].op 必须是字符串`);
  const shape = OP_SHAPES[kind];
  if (!shape) {
    throw opParseError(index, `未知操作 '${kind}'`, { hint: `可用的 op：${OP_NAMES.join(', ')}` });
  }
  const allowed = new Set(['op', ...shape.required, ...shape.optional]);
  for (const key of Object.keys(raw)) {
    if (!allowed.has(key)) {
      throw opParseError(index, `操作 '${kind}' 包含未知字段 '${key}'`, { hint: `允许的字段：${[...allowed].join(', ')}` });
    }
  }
  for (const key of shape.required) {
    if (!Object.hasOwn(raw, key)) throw opParseError(index, `操作 '${kind}' 缺少必填字段 '${key}'`);
  }

  const requireString = (key) => {
    if (typeof raw[key] !== 'string') throw opParseError(index, `ops[${index}].${key} 必须是字符串`);
  };
  const optionalVec = (key, length) => {
    if (raw[key] !== undefined && !isVec(raw[key], length)) {
      throw opParseError(index, `ops[${index}].${key} 必须是 ${length} 个有限数字的数组`);
    }
  };
  const optionalNumber = (key) => {
    if (raw[key] !== undefined && !isFiniteNumber(raw[key])) {
      throw opParseError(index, `ops[${index}].${key} 必须是有限数字`);
    }
  };

  switch (kind) {
    case 'spawn':
      requireString('id');
      if (!isPlainObject(raw.entity)) throw opParseError(index, `ops[${index}].entity 必须是 JSON 对象`);
      // `spawn` embeds the Entity schema: a malformed `entity.model` is a
      // parse-time C_PARSE (like serde in nx_commands), before any op runs.
      if (raw.entity.model !== undefined && raw.entity.model !== null) {
        try {
          normalizeModel(raw.entity.model, `ops[${index}].entity.model`);
        } catch (error) {
          if (error instanceof StudioError && error.code === 'C_DESERIALIZE') {
            throw opParseError(index, `ops[${index}].entity.model 不符合 Entity schema：${error.message.split('：').pop()}`, {
              path: 'entity.model',
            });
          }
          throw error;
        }
      }
      break;
    case 'delete':
      requireString('id');
      break;
    case 'set':
      requireString('path');
      if (raw.path.length === 0) throw opParseError(index, `ops[${index}].path 必须是非空字符串`);
      break;
    case 'rename':
      requireString('id');
      requireString('name');
      break;
    case 'set_transform':
      requireString('id');
      optionalVec('translation', 3);
      optionalVec('rotation_euler_deg', 3);
      optionalVec('scale', 3);
      break;
    case 'set_light':
      requireString('id');
      optionalVec('color', 3);
      optionalNumber('intensity');
      break;
    case 'set_material':
      requireString('material');
      optionalVec('base_color', 4);
      optionalNumber('metallic');
      optionalNumber('roughness');
      optionalVec('emissive', 3);
      if (raw.pattern !== undefined && raw.pattern !== null && !isPlainObject(raw.pattern)) {
        throw opParseError(index, `ops[${index}].pattern 必须是 JSON 对象或 null`);
      }
      if (raw.unlit !== undefined && typeof raw.unlit !== 'boolean') {
        throw opParseError(index, `ops[${index}].unlit 必须是布尔值`);
      }
      break;
    default:
      break;
  }
  return clone(raw);
}

/**
 * Validate an apply/tool batch body. Returns `{expected_revision, dry_run, ops}`
 * or throws a StudioError (400 for shape/parse errors).
 */
function validateBatchShape(rawBatch) {
  if (!isPlainObject(rawBatch)) throw new StudioError(400, 'C_PARSE', 'batch 必须是 JSON 对象', { hint: 'expected {"expected_revision": <n?>, "expected_generation": <n?>, "dry_run": <bool?>, "ops": [{"op": "..."}]}' });
  const allowed = new Set(['expected_revision', 'expected_generation', 'dry_run', 'ops']);
  for (const key of Object.keys(rawBatch)) {
    if (!allowed.has(key)) {
      throw new StudioError(400, 'C_PARSE', `批次包含未知字段 '${key}'`, { hint: '批次字段：expected_revision / expected_generation / dry_run / ops' });
    }
  }
  if (!Array.isArray(rawBatch.ops)) {
    throw new StudioError(400, 'C_PARSE', 'ops 必须是数组', { hint: 'expected {"expected_revision": <n?>, "expected_generation": <n?>, "dry_run": <bool?>, "ops": [{"op": "..."}]}' });
  }
  if (rawBatch.ops.length > MAX_OPS) {
    throw new StudioError(400, 'C_PARSE', `ops 数量 ${rawBatch.ops.length} 超过上限 ${MAX_OPS}`);
  }
  let expectedRevision;
  if (rawBatch.expected_revision !== undefined && rawBatch.expected_revision !== null) {
    if (!Number.isSafeInteger(rawBatch.expected_revision) || rawBatch.expected_revision < 0) {
      throw new StudioError(400, 'C_PARSE', 'expected_revision 必须是非负整数', { path: 'expected_revision' });
    }
    expectedRevision = rawBatch.expected_revision;
  }
  let expectedGeneration;
  if (rawBatch.expected_generation !== undefined && rawBatch.expected_generation !== null) {
    if (!Number.isSafeInteger(rawBatch.expected_generation) || rawBatch.expected_generation < 0) {
      throw new StudioError(400, 'C_PARSE', 'expected_generation 必须是非负整数', { path: 'expected_generation' });
    }
    expectedGeneration = rawBatch.expected_generation;
  }
  let dryRun = false;
  if (rawBatch.dry_run !== undefined) {
    if (typeof rawBatch.dry_run !== 'boolean') {
      throw new StudioError(400, 'C_PARSE', 'dry_run 必须是布尔值', { path: 'dry_run' });
    }
    dryRun = rawBatch.dry_run;
  }
  const ops = rawBatch.ops.map((op, index) => normalizeOp(op, index));
  return { expected_revision: expectedRevision, expected_generation: expectedGeneration, dry_run: dryRun, ops };
}

// ---------------------------------------------------------------------------
// op execution (mirrors nx_commands semantics)
// ---------------------------------------------------------------------------

function missingEntity(id) {
  return new StudioError(422, 'C_MISSING', `entity '${id}' 不存在`, { path: `entities.${id}` });
}

function pathNotFound(pathValue) {
  return new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
    path: pathValue,
    hint: 'set 只能修改已存在的字段，例如 entities.hero_cube.transform.translation.1；新增实体/材质请用 spawn 或对应命令',
  });
}

function parseIndex(segment, pathValue) {
  if (!/^(0|[1-9][0-9]*)$/.test(segment)) {
    throw new StudioError(422, 'C_PATH_NOT_FOUND', `path 段 '${segment}' 不是合法的数组下标`, { path: pathValue });
  }
  return Number(segment);
}

function animationArrayIndex(segment, length, pathValue) {
  const index = parseIndex(segment, pathValue);
  if (index >= length) throw pathNotFound(pathValue);
  return index;
}

function animationClipNotFound(pathValue, clipId) {
  return new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
    path: pathValue,
    hint: `animation clip '${clipId}' 不存在；set 不能创建新的 map 条目，请用 set path 'animations' 替换整个 clip map`,
  });
}

/**
 * P2-2 `set animations...`: whole map is the only way to add clips; existing
 * clips/sub-paths are editable and re-normalized like serde round-trips.
 */
function applyAnimationsSet(scene, pathValue, segments, value) {
  if (segments.length === 1) {
    const animations = normalizeAnimationsMap(value, pathValue);
    if (Object.keys(animations).length === 0) delete scene.animations;
    else scene.animations = animations;
    return;
  }
  const clipId = segments[1];
  const animations = isPlainObject(scene.animations) ? scene.animations : {};
  if (!Object.hasOwn(animations, clipId)) throw animationClipNotFound(pathValue, clipId);
  const clip = animations[clipId];
  if (segments.length === 2) {
    animations[clipId] = normalizeAnimationClip(value, pathValue);
    return;
  }
  const field = segments[2];
  if (field === 'duration_s' || field === 'loop') {
    if (segments.length !== 3) throw pathNotFound(pathValue);
    if (field === 'duration_s') clip.duration_s = animationNumber(value, pathValue, 'clip.duration_s');
    else clip.loop = animationBoolean(value, pathValue, 'clip.loop');
    return;
  }
  if (field !== 'tracks') throw pathNotFound(pathValue);
  if (segments.length === 3) {
    clip.tracks = normalizeAnimTracks(value, pathValue);
    return;
  }
  if (!Array.isArray(clip.tracks)) clip.tracks = [];
  const trackIndex = animationArrayIndex(segments[3], clip.tracks.length, pathValue);
  if (segments.length === 4) {
    clip.tracks[trackIndex] = normalizeAnimTrack(value, pathValue);
    return;
  }
  const track = clip.tracks[trackIndex];
  const trackField = segments[4];
  if (trackField === 'target' || trackField === 'property') {
    if (segments.length !== 5) throw pathNotFound(pathValue);
    if (trackField === 'target') track.target = animationString(value, pathValue, 'track.target');
    else track.property = animationProperty(value, pathValue);
    return;
  }
  if (trackField !== 'keys') throw pathNotFound(pathValue);
  if (segments.length === 5) {
    track.keys = normalizeAnimKeys(value, pathValue);
    return;
  }
  if (!Array.isArray(track.keys)) track.keys = [];
  const keyIndex = animationArrayIndex(segments[5], track.keys.length, pathValue);
  if (segments.length === 6) {
    track.keys[keyIndex] = normalizeAnimKey(value, pathValue);
    return;
  }
  const key = track.keys[keyIndex];
  const keyField = segments[6];
  if (keyField === 'at') {
    if (segments.length !== 7) throw pathNotFound(pathValue);
    key.at = animationNumber(value, pathValue, 'key.at');
    return;
  }
  if (keyField === 'easing') {
    if (segments.length !== 7) throw pathNotFound(pathValue);
    const easing = animationEasing(value, pathValue);
    // `easing` is an OptionalScalar (omitted while linear): materialize/delete.
    if (easing === 'linear') delete key.easing;
    else key.easing = easing;
    return;
  }
  if (keyField === 'value') {
    if (segments.length === 7) {
      key.value = animationVec3(value, pathValue, 'key.value');
      return;
    }
    if (segments.length === 8) {
      const component = animationArrayIndex(segments[7], 3, pathValue);
      key.value[component] = animationNumber(value, pathValue, `key.value[${component}]`);
      return;
    }
    throw pathNotFound(pathValue);
  }
  throw pathNotFound(pathValue);
}

/**
 * P2-2 `set entities.<id>.animator...`: whole object / null; sub-paths
 * materialize `Animator::default()` (clip "", speed 1.0, loop true).
 */
function applyAnimatorSet(scene, pathValue, segments, value) {
  const entityId = segments[1];
  const entities = scene.entities;
  if (!isPlainObject(entities) || !Object.hasOwn(entities, entityId)) {
    throw new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
      path: pathValue,
      hint: `entity '${entityId}' 不存在；set 不能创建新的 map 条目`,
    });
  }
  const entity = entities[entityId];
  if (!isPlainObject(entity)) throw pathNotFound(pathValue);
  if (segments.length === 3) {
    if (value === null) delete entity.animator;
    else entity.animator = normalizeAnimator(value, pathValue);
    return;
  }
  const field = segments[3];
  if (segments.length !== 4 || !['clip', 'speed', 'loop'].includes(field)) throw pathNotFound(pathValue);
  if (isPlainObject(entity.animator)) {
    entity.animator = normalizeAnimator(entity.animator, pathValue);
  } else {
    entity.animator = defaultAnimator();
  }
  if (field === 'clip') entity.animator.clip = animationString(value, pathValue, 'animator.clip');
  else if (field === 'speed') entity.animator.speed = animationNumber(value, pathValue, 'animator.speed');
  else entity.animator.loop = animationBoolean(value, pathValue, 'animator.loop');
}

/**
 * P2-2 `set entities.<id>.model...`: whole object / null; sub-paths materialize
 * `ModelRenderer::default()` first (`path: ""`, `cast_shadow: true`, with the
 * true default omitted from serialized JSON as serde does).
 */
function applyModelSet(scene, pathValue, segments, value) {
  const entityId = segments[1];
  const entities = scene.entities;
  if (!isPlainObject(entities) || !Object.hasOwn(entities, entityId)) {
    throw new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
      path: pathValue,
      hint: `entity '${entityId}' 不存在；set 不能创建新的 map 条目`,
    });
  }
  const entity = entities[entityId];
  if (!isPlainObject(entity)) throw pathNotFound(pathValue);
  if (segments.length === 3) {
    if (value === null) delete entity.model;
    else entity.model = normalizeModel(value, pathValue);
    return;
  }
  const field = segments[3];
  if (segments.length !== 4 || !['path', 'material', 'cast_shadow'].includes(field)) throw pathNotFound(pathValue);
  if (isPlainObject(entity.model)) {
    entity.model = normalizeModel(entity.model, pathValue);
  } else {
    entity.model = defaultModel();
  }
  if (field === 'path') {
    entity.model.path = modelString(value, pathValue, 'model.path');
  } else if (field === 'material') {
    // `material` is Option<String>: null clears it (absent from serialized JSON).
    if (value === null) delete entity.model.material;
    else entity.model.material = modelString(value, pathValue, 'model.material');
  } else if (modelBoolean(value, pathValue, 'model.cast_shadow')) {
    // `cast_shadow` is omitted from the wire format while true (the default).
    delete entity.model.cast_shadow;
  } else {
    entity.model.cast_shadow = false;
  }
}

function arrayIndexAt(segment, length, pathValue) {
  const index = parseIndex(segment, pathValue);
  if (index >= length) throw pathNotFound(pathValue);
  return index;
}

/**
 * RFC-0012 `set telemetry...`: whole map / null / `{}` clear; existing channels
 * only (new ids need the whole-map replacement), whole channel objects and the
 * sub-paths `.unit`, `.interpolation`, `.samples`, `.samples[N]`,
 * `.samples[N].t`, `.samples[N].v`.
 */
function applyTelemetrySetInner(scene, pathValue, segments, value) {
  if (segments.length === 1) {
    if (value === null) {
      delete scene.telemetry;
      return;
    }
    const telemetry = normalizeTelemetryMap(value, pathValue);
    if (Object.keys(telemetry).length === 0) delete scene.telemetry;
    else scene.telemetry = telemetry;
    return;
  }
  const channelId = segments[1];
  const telemetry = isPlainObject(scene.telemetry) ? scene.telemetry : {};
  if (!Object.hasOwn(telemetry, channelId)) throw telemetryChannelNotFound(pathValue, channelId);
  const channel = telemetry[channelId];
  if (segments.length === 2) {
    telemetry[channelId] = normalizeTelemetryChannel(value, pathValue);
    return;
  }
  if (!isPlainObject(channel)) throw pathNotFound(pathValue);
  const field = segments[2];
  if (field === 'unit') {
    if (segments.length !== 3) throw pathNotFound(pathValue);
    if (value === null) delete channel.unit;
    else channel.unit = telemetryString(value, pathValue, 'channel.unit');
    return;
  }
  if (field === 'interpolation') {
    if (segments.length !== 3) throw pathNotFound(pathValue);
    const interpolation = telemetryInterpolation(value, pathValue);
    // `interpolation` is optional (omitted while linear): materialize/delete.
    if (interpolation === 'linear') delete channel.interpolation;
    else channel.interpolation = interpolation;
    return;
  }
  if (field !== 'samples') throw pathNotFound(pathValue);
  if (segments.length === 3) {
    channel.samples = normalizeTelemetrySamples(value, pathValue);
    return;
  }
  if (!Array.isArray(channel.samples)) throw pathNotFound(pathValue);
  const sampleIndex = arrayIndexAt(segments[3], channel.samples.length, pathValue);
  if (segments.length === 4) {
    channel.samples[sampleIndex] = normalizeTelemetrySample(value, pathValue);
    return;
  }
  const sampleField = segments[4];
  if (segments.length !== 5 || !['t', 'v'].includes(sampleField)) throw pathNotFound(pathValue);
  channel.samples[sampleIndex][sampleField] = telemetryNumber(value, pathValue, `sample.${sampleField}`);
}

function applyTelemetrySet(scene, pathValue, segments, value) {
  applyTelemetrySetInner(scene, pathValue, segments, value);
  // Sub-path edits mutate an existing channel in place; re-serialize the map
  // through the normalizer so JSON keeps nx_scene's struct field order
  // (unit, interpolation, samples) and optional-key omission.
  if (segments.length > 1 && isPlainObject(scene.telemetry)) {
    for (const channelId of Object.keys(scene.telemetry)) {
      const channel = scene.telemetry[channelId];
      if (isPlainObject(channel) && Array.isArray(channel.samples)) {
        scene.telemetry[channelId] = normalizeTelemetryChannel(channel, pathValue);
      }
    }
  }
}

/**
 * RFC-0012 `set bindings...`: whole map / null / `{}` clear; existing bindings
 * only, whole binding objects and sub-paths `.channel`, `.target`, `.material`,
 * `.input`, `.input[N]`, `.from`, `.from[N]`, `.to`, `.to[N]`.
 */
function applyBindingsSet(scene, pathValue, segments, value) {
  if (segments.length === 1) {
    if (value === null) {
      delete scene.bindings;
      return;
    }
    const bindings = normalizeBindingsMap(value, pathValue);
    if (Object.keys(bindings).length === 0) delete scene.bindings;
    else scene.bindings = bindings;
    return;
  }
  const bindingId = segments[1];
  const bindings = isPlainObject(scene.bindings) ? scene.bindings : {};
  if (!Object.hasOwn(bindings, bindingId)) throw bindingNotFound(pathValue, bindingId);
  const binding = bindings[bindingId];
  if (segments.length === 2) {
    bindings[bindingId] = normalizeBinding(value, pathValue);
    return;
  }
  if (!isPlainObject(binding)) throw pathNotFound(pathValue);
  const field = segments[2];
  if (field === 'channel' || field === 'material') {
    if (segments.length !== 3) throw pathNotFound(pathValue);
    binding[field] = telemetryString(value, pathValue, `binding.${field}`);
    return;
  }
  if (field === 'target') {
    if (segments.length !== 3) throw pathNotFound(pathValue);
    binding.target = telemetryTarget(value, pathValue);
    return;
  }
  if (field === 'input') {
    if (segments.length === 3) {
      if (!Array.isArray(value) || value.length !== 2 || value.some((component) => typeof component !== 'number')) {
        throw telemetryDeserializeError(pathValue, 'binding.input 必须是 2 个数字的数组');
      }
      binding.input = value.slice();
      return;
    }
    if (segments.length === 4) {
      if (!Array.isArray(binding.input)) throw pathNotFound(pathValue);
      const index = arrayIndexAt(segments[3], 2, pathValue);
      binding.input[index] = telemetryNumber(value, pathValue, `binding.input[${index}]`);
      return;
    }
    throw pathNotFound(pathValue);
  }
  if (field === 'from' || field === 'to') {
    if (segments.length === 3) {
      binding[field] = telemetryNumberArray(value, pathValue, `binding.${field}`);
      return;
    }
    if (segments.length === 4) {
      if (!Array.isArray(binding[field])) throw pathNotFound(pathValue);
      const index = arrayIndexAt(segments[3], binding[field].length, pathValue);
      binding[field][index] = telemetryNumber(value, pathValue, `binding.${field}[${index}]`);
      return;
    }
    throw pathNotFound(pathValue);
  }
  throw pathNotFound(pathValue);
}

function applySet(scene, pathValue, value) {
  if (pathValue.length === 0) throw pathNotFound(pathValue);
  const segments = pathValue.split('.');
  if (segments[0] === 'revision' || segments[0] === 'version') {
    throw new StudioError(422, 'C_FORBIDDEN_PATH', `path '${pathValue}' 由事务系统管理`, {
      path: pathValue,
      hint: '用批次的 expected_revision 做并发保护；revision 在 apply 时自动递增',
    });
  }
  // P2-1: optional scene blocks may be created or removed with a whole-object set.
  if (pathValue === 'runtime') {
    if (value === null) delete scene.runtime;
    else scene.runtime = clone(value);
    return;
  }
  // P2-2: animations map / existing clip sub-paths, and entity animator.
  if (segments[0] === 'animations') {
    applyAnimationsSet(scene, pathValue, segments, value);
    return;
  }
  // RFC-0012: telemetry channels + telemetry material bindings.
  if (segments[0] === 'telemetry') {
    applyTelemetrySet(scene, pathValue, segments, value);
    return;
  }
  if (segments[0] === 'bindings') {
    applyBindingsSet(scene, pathValue, segments, value);
    return;
  }
  if (segments.length >= 3 && segments[0] === 'entities' && segments[2] === 'animator') {
    applyAnimatorSet(scene, pathValue, segments, value);
    return;
  }
  if (segments.length >= 3 && segments[0] === 'entities' && segments[2] === 'model') {
    applyModelSet(scene, pathValue, segments, value);
    return;
  }
  if (segments.length === 3 && segments[0] === 'entities' && segments[2] === 'motion') {
    const entityId = segments[1];
    const entity = isPlainObject(scene.entities) ? scene.entities[entityId] : undefined;
    if (!entity || !Object.hasOwn(scene.entities, entityId)) {
      throw new StudioError(422, 'C_MISSING', `entity '${entityId}' 不存在`, { path: `entities.${entityId}` });
    }
    if (value === null) delete entity.motion;
    else entity.motion = clone(value);
    return;
  }
  // P2-2 material image textures (RFC-0011): whole material/map replacements
  // are deserialized like serde (Option<String> nulls omitted, strict types).
  if (segments[0] === 'materials') {
    if (segments.length === 1) {
      scene.materials = normalizeMaterialsMap(value, pathValue);
      return;
    }
    if (segments.length === 2) {
      const materialId = segments[1];
      if (!isPlainObject(scene.materials) || !Object.hasOwn(scene.materials, materialId)) {
        throw new StudioError(422, 'C_PATH_NOT_FOUND', `path '${pathValue}' 在场景中不存在`, {
          path: pathValue,
          hint: `material '${materialId}' 不存在；set 不能创建新的 map 条目，请用 set materials 替换整个映射，或引用已有材质`,
        });
      }
      scene.materials[materialId] = normalizeMaterial(value, pathValue);
      return;
    }
  }
  // P2-2: optional material `pattern` / `unlit` / texture fields (whole-object, null, or sub-path).
  if (
    segments.length >= 3 &&
    segments[0] === 'materials' &&
    isPlainObject(scene.materials) &&
    Object.hasOwn(scene.materials, segments[1])
  ) {
    const material = scene.materials[segments[1]];
    if (isPlainObject(material)) {
      const rest = segments.slice(2);
      if (rest.length === 1 && rest[0] === 'pattern') {
        if (value === null) delete material.pattern;
        else material.pattern = clone(value);
        return;
      }
      if (rest.length === 1 && rest[0] === 'unlit') {
        material.unlit = clone(value);
        return;
      }
      if (rest.length === 1 && MATERIAL_TEXTURE_FIELDS.includes(rest[0])) {
        const field = rest[0];
        if (value === null) delete material[field];
        else if (typeof value === 'string') material[field] = value;
        else throw materialDeserializeError(pathValue, `material.${field} 必须是 assets/... 路径字符串或 null`);
        return;
      }
      if (rest[0] === 'pattern' && !isPlainObject(material.pattern)) {
        material.pattern = defaultPattern();
      }
      // pattern sub-paths now exist; the generic traversal below checks them.
    }
  }
  let current = scene;
  for (let i = 0; i < segments.length - 1; i += 1) {
    const segment = segments[i];
    if (Array.isArray(current)) {
      const index = parseIndex(segment, pathValue);
      if (index >= current.length) throw pathNotFound(pathValue);
      current = current[index];
    } else if (isPlainObject(current)) {
      if (!Object.hasOwn(current, segment)) throw pathNotFound(pathValue);
      current = current[segment];
    } else {
      throw pathNotFound(pathValue);
    }
  }
  const last = segments[segments.length - 1];
  if (Array.isArray(current)) {
    const index = parseIndex(last, pathValue);
    if (index >= current.length) throw pathNotFound(pathValue);
    current[index] = clone(value);
  } else if (isPlainObject(current)) {
    if (!Object.hasOwn(current, last)) throw pathNotFound(pathValue);
    current[last] = clone(value);
  } else {
    throw pathNotFound(pathValue);
  }
}

function executeOp(scene, op) {
  const entities = scene.entities;
  const materials = scene.materials;

  switch (op.op) {
    case 'spawn': {
      if (!ID_PATTERN.test(op.id)) {
        throw new StudioError(422, 'C_ID', `非法实体 id '${op.id}'`, { path: 'id', hint: 'id 需匹配 [A-Za-z_][A-Za-z0-9_-]{0,63}' });
      }
      if (Object.hasOwn(entities, op.id)) {
        throw new StudioError(422, 'C_EXISTS', `entity '${op.id}' 已存在`, {
          path: `entities.${op.id}`,
          hint: '换一个 id，或用已有修改命令更新该实体',
        });
      }
      entities[op.id] = clone(op.entity);
      // `spawn` accepts `entity.model` through the Entity schema: apply the
      // ModelRenderer serde defaults/omissions (and strict type checks) here.
      if (isPlainObject(entities[op.id]) && Object.hasOwn(entities[op.id], 'model')) {
        if (entities[op.id].model === null) delete entities[op.id].model;
        else entities[op.id].model = normalizeModel(entities[op.id].model, `entities.${op.id}.model`);
      }
      return;
    }
    case 'delete': {
      if (!Object.hasOwn(entities, op.id)) throw missingEntity(op.id);
      delete entities[op.id];
      return;
    }
    case 'set':
      applySet(scene, op.path, op.value);
      return;
    case 'set_transform': {
      if (op.translation === undefined && op.rotation_euler_deg === undefined && op.scale === undefined) {
        throw new StudioError(422, 'C_NO_CHANGES', 'set_transform 至少需要 translation、rotation_euler_deg、scale 之一', {
          path: `entities.${op.id}.transform`,
        });
      }
      if (!Object.hasOwn(entities, op.id)) throw missingEntity(op.id);
      const entity = entities[op.id];
      if (!isPlainObject(entity.transform)) entity.transform = {};
      for (const key of ['translation', 'rotation_euler_deg', 'scale']) {
        if (op[key] !== undefined) entity.transform[key] = [...op[key]];
      }
      return;
    }
    case 'set_light': {
      if (op.color === undefined && op.intensity === undefined) {
        throw new StudioError(422, 'C_NO_CHANGES', 'set_light 至少需要 color、intensity 之一', { path: `entities.${op.id}.light` });
      }
      if (!Object.hasOwn(entities, op.id)) throw missingEntity(op.id);
      const entity = entities[op.id];
      if (!isPlainObject(entity.light)) {
        throw new StudioError(422, 'C_NO_COMPONENT', `entity '${op.id}' 没有 light 组件`, {
          path: `entities.${op.id}.light`,
          hint: 'spawn 一个 light 实体，或用 set 修改已有字段',
        });
      }
      if (op.color !== undefined) entity.light.color = [...op.color];
      if (op.intensity !== undefined) entity.light.intensity = op.intensity;
      return;
    }
    case 'set_material': {
      if (
        op.base_color === undefined &&
        op.metallic === undefined &&
        op.roughness === undefined &&
        op.emissive === undefined &&
        op.pattern === undefined &&
        op.unlit === undefined
      ) {
        throw new StudioError(422, 'C_NO_CHANGES', 'set_material 至少需要 base_color、metallic、roughness、emissive、pattern、unlit 之一', {
          path: `materials.${op.material}`,
        });
      }
      if (!Object.hasOwn(materials, op.material)) {
        throw new StudioError(422, 'C_MISSING', `material '${op.material}' 不存在`, { path: `materials.${op.material}` });
      }
      const material = materials[op.material];
      if (op.base_color !== undefined) material.base_color = [...op.base_color];
      if (op.metallic !== undefined) material.metallic = op.metallic;
      if (op.roughness !== undefined) material.roughness = op.roughness;
      if (op.emissive !== undefined) material.emissive = [...op.emissive];
      if (op.pattern !== undefined) {
        if (op.pattern === null) delete material.pattern;
        else material.pattern = clone(op.pattern);
      }
      if (op.unlit !== undefined) material.unlit = op.unlit;
      return;
    }
    case 'rename': {
      if (!Object.hasOwn(entities, op.id)) throw missingEntity(op.id);
      entities[op.id].name = op.name;
      return;
    }
    default:
      throw new StudioError(400, 'C_PARSE', `未知操作 '${String(op.op)}'`);
  }
}

// ---------------------------------------------------------------------------
// Human-readable op descriptions (plans / logs / UI fallback)
// ---------------------------------------------------------------------------

function shortOpLabel(op) {
  switch (op.op) {
    case 'set_light':
    case 'set_transform':
    case 'rename':
    case 'delete':
      return `${op.op} ${op.id}`;
    case 'set_material':
      return `set_material ${op.material}`;
    case 'set':
      return `set ${op.path}`;
    case 'spawn':
      return `spawn ${op.id}`;
    default:
      return String(op.op ?? 'op');
  }
}

function describeOp(op) {
  switch (op.op) {
    case 'set_light': {
      const parts = [];
      if (op.color !== undefined) parts.push(`color ${formatVec(op.color)}`);
      if (op.intensity !== undefined) parts.push(`intensity ${op.intensity}`);
      return `${op.id} · ${parts.join(' · ')}`;
    }
    case 'set_material': {
      const parts = [];
      if (op.base_color !== undefined) parts.push(`base_color ${formatVec(op.base_color)}`);
      if (op.metallic !== undefined) parts.push(`metallic ${op.metallic}`);
      if (op.roughness !== undefined) parts.push(`roughness ${op.roughness}`);
      if (op.emissive !== undefined) parts.push(`emissive ${formatVec(op.emissive)}`);
      if (op.pattern !== undefined) parts.push(op.pattern === null ? 'pattern null' : `pattern ${op.pattern.kind ?? '?'}`);
      if (op.unlit !== undefined) parts.push(`unlit ${op.unlit}`);
      return `${op.material} · ${parts.join(' · ')}`;
    }
    case 'rename':
      return `${op.id} · name → "${op.name}"`;
    case 'set_transform': {
      const parts = [];
      if (op.translation !== undefined) parts.push(`translation ${formatVec(op.translation)}`);
      if (op.rotation_euler_deg !== undefined) parts.push(`rotation ${formatVec(op.rotation_euler_deg)}`);
      if (op.scale !== undefined) parts.push(`scale ${formatVec(op.scale)}`);
      return `${op.id} · ${parts.join(' · ')}`;
    }
    case 'set':
      return `${op.path} = ${compactJson(op.value)}`;
    case 'spawn':
      return `new entity '${op.id}'`;
    case 'delete':
      return `delete '${op.id}'`;
    default:
      return compactJson(op);
  }
}

function diffBrief(diff) {
  const parts = [];
  const entityCount = diff.added_entities.length + diff.removed_entities.length + diff.changed_entities.length;
  const materialCount = diff.added_materials.length + diff.removed_materials.length + diff.changed_materials.length;
  if (entityCount > 0) {
    parts.push(`实体 +${diff.added_entities.length}/-${diff.removed_entities.length}/~${diff.changed_entities.length}`);
  }
  if (materialCount > 0) {
    parts.push(`材质 +${diff.added_materials.length}/-${diff.removed_materials.length}/~${diff.changed_materials.length}`);
  }
  if (diff.settings_changed) parts.push('settings 变化');
  if (diff.runtime_changed) parts.push('runtime 变化');
  if (diff.animations_changed) parts.push('动画变化');
  if (diff.telemetry_changed) parts.push('遥测通道变化');
  if (diff.bindings_changed) parts.push('材质绑定变化');
  return parts.length > 0 ? parts.join('，') : '无字段变化';
}

// ---------------------------------------------------------------------------
// Media resolution (real renders if present, otherwise explicit placeholder)
// ---------------------------------------------------------------------------

function statMedia(relPath) {
  const abs = path.join(ENGINE_DIR, relPath);
  try {
    const stat = fs.statSync(abs);
    if (stat.isFile() && stat.size > 0) return { exists: true, abs, bytes: stat.size };
  } catch {
    // missing: fall through
  }
  return { exists: false, abs: null, bytes: 0 };
}

function resolveMediaSet() {
  for (const set of MEDIA_SETS) {
    const entries = Object.entries(set.files).map(([key, rel]) => [key, { rel, ...statMedia(rel) }]);
    if (entries.every(([, media]) => media.exists)) {
      const out = {};
      for (const [key, media] of entries) {
        out[key] = { url: `/files/${key}.png`, source: set.source, label: set.label, file: media.rel, abs: media.abs, exists: true, bytes: media.bytes };
      }
      return out;
    }
  }
  // No complete set: per-file best effort with placeholders for the rest.
  const out = {};
  for (const key of ['before', 'after', 'diff']) {
    let found = null;
    for (const set of MEDIA_SETS) {
      const rel = set.files[key];
      const media = statMedia(rel);
      if (media.exists) {
        found = { url: `/files/${key}.png`, source: set.source, label: set.label, file: rel, abs: media.abs, exists: true, bytes: media.bytes };
        break;
      }
    }
    out[key] = found ?? { url: `/files/${key}.png`, source: 'placeholder', label: 'placeholder', file: null, abs: null, exists: false, bytes: 0 };
  }
  return out;
}

function mediaInfo() {
  const resolved = resolveMediaSet();
  const out = {};
  for (const key of ['before', 'after', 'diff']) {
    const media = resolved[key];
    out[key] = { source: media.source, label: media.label, file: media.file, exists: media.exists, bytes: media.bytes };
  }
  out.expected = 'engine/out/demo/{before,after,diff}.png';
  out.fallback = 'engine/out/{before,after}.png + warm_diff.png';
  return out;
}

function filesInfo() {
  return { before: '/files/before.png', after: '/files/after.png', diff: '/files/diff.png' };
}

function escapeXml(text) {
  return String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function placeholderSvg(key) {
  const safeKey = ['before', 'after', 'diff'].includes(key) ? key : 'image';
  return Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360" role="img" aria-label="Render asset missing">
  <defs>
    <pattern id="grid" width="32" height="32" patternUnits="userSpaceOnUse">
      <path d="M32 0H0V32" fill="none" stroke="#1a2129" stroke-width="1"/>
    </pattern>
    <radialGradient id="glow" cx="50%" cy="36%" r="62%">
      <stop offset="0%" stop-color="#ffb25e" stop-opacity="0.13"/>
      <stop offset="100%" stop-color="#ffb25e" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect width="640" height="360" fill="#0a0d10"/>
  <rect width="640" height="360" fill="url(#grid)"/>
  <rect width="640" height="360" fill="url(#glow)"/>
  <rect x="24" y="24" width="592" height="312" rx="12" fill="none" stroke="#28313c" stroke-width="1" stroke-dasharray="5 6"/>
  <g transform="translate(320, 136)" text-anchor="middle" font-family="Consolas, 'Cascadia Mono', monospace">
    <text y="-22" fill="#ffb25e" font-size="11" letter-spacing="3">RENDER ASSET MISSING</text>
    <text y="16" fill="#e9ecf0" font-size="28" font-weight="600">${escapeXml(safeKey.toUpperCase())}</text>
    <text y="48" fill="#8a94a1" font-size="12">engine/out/demo/${escapeXml(safeKey)}.png</text>
    <text y="74" fill="#636d7a" font-size="11">运行 nx_demo 生成演示渲染后，点击「刷新」</text>
  </g>
  <text x="24" y="344" fill="#4e5763" font-size="10" font-family="Consolas, monospace">NX Studio · placeholder (mock)</text>
</svg>
`,
    'utf8',
  );
}

// ---------------------------------------------------------------------------
// Mock store
// ---------------------------------------------------------------------------

let store = null;

function loadSceneFixture() {
  const fallback = { scene: clone(FALLBACK_SCENE), source: '内嵌场景（embedded fallback）', warning: null };
  let raw;
  try {
    raw = fs.readFileSync(SCENE_FILE, 'utf8');
  } catch (error) {
    return { ...fallback, warning: `读取 ${SCENE_LABEL} 失败（${error.code ?? error.message}），使用内嵌场景。` };
  }
  try {
    const parsed = JSON.parse(raw);
    const errors = validateScene(parsed);
    if (errors.length > 0) {
      return { ...fallback, warning: `${SCENE_LABEL} 校验失败（${errors[0].message}），使用内嵌场景。` };
    }
    parsed.version = SCENE_VERSION;
    if (!Number.isSafeInteger(parsed.revision)) parsed.revision = 0;
    return { scene: parsed, source: SCENE_LABEL, warning: null };
  } catch (error) {
    return { ...fallback, warning: `${SCENE_LABEL} 不是合法 JSON（${error.message}），使用内嵌场景。` };
  }
}

function loadBatchFixture() {
  const fallback = { batch: clone(FALLBACK_BATCH), source: '内嵌 warm_light 演示批', warning: null };
  let raw;
  try {
    raw = fs.readFileSync(BATCH_FILE, 'utf8');
  } catch (error) {
    return { ...fallback, warning: `读取 ${BATCH_LABEL} 失败（${error.code ?? error.message}），使用内嵌演示批。` };
  }
  try {
    const parsed = JSON.parse(raw);
    const normalized = validateBatchShape(parsed);
    normalized.dry_run = false;
    return { batch: normalized, source: BATCH_LABEL, warning: null };
  } catch (error) {
    return { ...fallback, warning: `${BATCH_LABEL} 不可用（${error.message}），使用内嵌演示批。` };
  }
}

function initStore() {
  const sceneFixture = loadSceneFixture();
  const batchFixture = loadBatchFixture();
  store = {
    scene: sceneFixture.scene,
    revision: Number.isSafeInteger(sceneFixture.scene.revision) ? sceneFixture.scene.revision : 0,
    generation: 0,
    undoStack: [],
    redoStack: [],
    checkpoints: [],
    checkpointSeq: 0,
    log: [],
    logSeq: 0,
    startedAt: Date.now(),
    counters: { applies: 0, undos: 0, redos: 0, restores: 0, checkpoints: 0 },
    lastApplyMs: null,
    lastUndoMs: null,
    lastRedoMs: null,
    lastRestoreMs: null,
    currentModelId: DEFAULT_MODEL_ID,
    usage: { requests: 0, attempts: 0, prompt_tokens: 0, completion_tokens: 0, reasoning_tokens: 0, cached_tokens: 0 },
    demoBatch: batchFixture.batch,
    fixtures: { scene: sceneFixture.source, batch: batchFixture.source, provider: 'mock' },
  };
  const entityCount = Object.keys(store.scene.entities ?? {}).length;
  const materialCount = Object.keys(store.scene.materials ?? {}).length;
  addLog('info', 'studio.start', `NX Studio mock server 启动：已加载 ${sceneFixture.source}（revision ${store.revision}，${entityCount} 实体 / ${materialCount} 材质）。`, {
    revision: store.revision,
    generation: 0,
    fixture: sceneFixture.source,
  });
  addLog('info', 'studio.mode', '运行模式：mock v2 — 直接编辑 / 历史 / 检查点 / 模型 / 用量均在内存模拟；真实引擎对接契约见 README.md。', {
    revision: store.revision,
    generation: 0,
    mock: true,
  });
  if (sceneFixture.warning) addLog('warn', 'fixture.fallback', sceneFixture.warning, {});
  if (batchFixture.warning) addLog('warn', 'fixture.fallback', batchFixture.warning, {});
}

function addLog(level, event, message, extra = {}) {
  const entry = { seq: store.logSeq + 1, at: nowIso(), level, event, message, ...extra };
  store.logSeq += 1;
  store.log.push(entry);
  if (store.log.length > LOG_LIMIT) store.log.splice(0, store.log.length - LOG_LIMIT);
  return entry;
}

function summarizeScene(scene, revision) {
  const entities = isPlainObject(scene.entities) ? scene.entities : {};
  const materials = isPlainObject(scene.materials) ? scene.materials : {};
  const settings = isPlainObject(scene.settings) ? scene.settings : {};
  const entityIds = Object.keys(entities).sort();
  const materialIds = Object.keys(materials).sort();
  const animations = isPlainObject(scene.animations) ? scene.animations : {};
  const animationIds = Object.keys(animations).sort();
  const animatedEntities = entityIds.filter((id) => isPlainObject(entities[id]?.animator));
  const modelEntities = entityIds.filter((id) => isPlainObject(entities[id]?.model));
  const hero =
    entityIds.find((id) => Array.isArray(entities[id]?.tags) && entities[id].tags.includes('hero')) ??
    entityIds.find((id) => id === 'hero_cube') ??
    null;
  const light = entityIds.find((id) => isPlainObject(entities[id]?.light) && entities[id].light !== null) ?? null;
  const lightInfo = light
    ? {
        id: light,
        type: entities[light].light.type ?? null,
        color: entities[light].light.color ?? null,
        intensity: entities[light].light.intensity ?? null,
      }
    : null;
  return {
    id: SCENE_LABEL,
    title: 'Minimal Scene · Warm Light Demo',
    revision,
    entities: entityIds.length,
    materials: materialIds.length,
    entity_ids: entityIds,
    material_ids: materialIds,
    animations: animationIds.length,
    animation_ids: animationIds,
    animated_entities: animatedEntities,
    models: modelEntities.length,
    model_entities: modelEntities,
    hero,
    light: lightInfo,
    active_camera: settings.active_camera ?? null,
    resolution: { width: settings.width ?? null, height: settings.height ?? null },
  };
}

function modelEntry(id) {
  return MODEL_CATALOG.find((model) => model.id === id) ?? MODEL_CATALOG[0];
}

function currentModel() {
  return clone(modelEntry(store.currentModelId));
}

function modelInfo() {
  const model = currentModel();
  return {
    id: model.id,
    provider: model.provider,
    model: model.model,
    mode: model.provider === 'mock' ? 'mock' : 'live',
    label: model.display_name,
    note: model.provider === 'mock' ? MOCK_MODEL_NOTE : (model.reason ?? ''),
    model_id: model.id,
    status: model.status,
  };
}

function modelsPayload() {
  return { current: currentModel(), models: MODEL_CATALOG.map((model) => clone(model)) };
}

function usagePayload() {
  return clone(store.usage);
}

function scenePayload() {
  return {
    revision: store.revision,
    generation: store.generation,
    scene: clone(store.scene),
    history: {
      can_undo: store.undoStack.length > 0,
      can_redo: store.redoStack.length > 0,
      undo_depth: store.undoStack.length,
    },
    checkpoints: store.checkpoints.map((cp) => ({
      id: cp.id,
      label: cp.label,
      revision: cp.revision,
      generation: cp.generation,
    })),
  };
}

/**
 * P2-1 persistence (mock): shape mirrors the real backend's state.persistence,
 * but nothing is written to disk — the scene/checkpoints/usage stay in memory
 * and a restart returns to the fixture scene with resumed_on_start = false.
 */
function mockPersistence() {
  return {
    enabled: true,
    path: 'out/studio/project_state.json',
    resumed_on_start: false,
    saved_at: new Date().toISOString(),
    note: 'Node mock：模拟自动保存（场景/检查点/用量仅在内存中，不落盘；重启会回到示例场景）。真实后端会把它们写入状态文件并在下次启动时恢复。',
  };
}

// P2-1 runtime preview (mock): the Node mock has no renderer, so it never
// reports a preview as available and never bakes frames. The response shape
// mirrors the real nx-studio-server descriptor so the UI can degrade exactly
// like it does against a scene without runtime/motion.
function runtimeSettingsOf(scene) {
  const runtime = isPlainObject(scene?.runtime) ? scene.runtime : {};
  const fps = Number.isInteger(runtime.fps) && runtime.fps >= 1 && runtime.fps <= 12 ? runtime.fps : 8;
  const duration = isFiniteNumber(runtime.duration_s) ? runtime.duration_s : 2;
  const loop = runtime.loop !== false;
  return { fps, duration_s: duration, loop, frame_count: Math.max(2, Math.ceil(duration * fps)) };
}

function sceneHasTelemetry(scene) {
  const telemetry = isPlainObject(scene?.telemetry) ? scene.telemetry : {};
  const bindings = isPlainObject(scene?.bindings) ? scene.bindings : {};
  return Object.keys(telemetry).length > 0 || Object.keys(bindings).length > 0;
}

function sceneSupportsRuntime(scene) {
  if (isPlainObject(scene?.runtime)) return true;
  if (sceneHasTelemetry(scene)) return true;
  const entities = isPlainObject(scene?.entities) ? scene.entities : {};
  return Object.values(entities).some((entity) => isPlainObject(entity?.motion) || isPlainObject(entity?.animator));
}

function runtimeDescriptor() {
  const settings = runtimeSettingsOf(store.scene);
  const supports = sceneSupportsRuntime(store.scene);
  return {
    available: false,
    reason: supports
      ? 'Node mock has no runtime renderer (scene has runtime/motion/animation/telemetry, but no frames can be baked)'
      : 'scene has no runtime, motion, animation or telemetry (Node mock has no runtime renderer)',
    scene_revision: store.revision,
    scene_generation: store.generation,
    fps: settings.fps,
    duration_s: settings.duration_s,
    loop: settings.loop,
    frame_count: settings.frame_count,
    frames: [],
    rendered: false,
    dirty: false,
    rendered_revision: null,
    rendered_generation: null,
    rendered_at: null,
    preview_ms: null,
  };
}

function runtimePreviewUnavailable() {
  const supports = sceneSupportsRuntime(store.scene);
  throw new StudioError(
    422,
    'E_NO_RUNTIME',
    supports
      ? 'Node mock 不渲染运行时预览帧（没有帧渲染器）'
      : 'scene has no runtime, motion, animation or telemetry（Node mock 也没有帧渲染器）',
    {
      hint: 'Node mock 只返回 available:false 的形状；请用真实 nx-studio-server + demos/scenes/orbit-showcase.json 播放烘焙帧。',
      available: false,
      reason: supports ? 'Node mock has no runtime renderer' : 'scene has no runtime, motion, animation or telemetry',
    },
  );
}

function publicState() {
  return {
    revision: store.revision,
    generation: store.generation,
    scene_summary: summarizeScene(store.scene, store.revision),
    files: filesInfo(),
    media: mediaInfo(),
    log: clone(store.log),
    model: modelInfo(),
    can_undo: store.undoStack.length > 0,
    can_redo: store.redoStack.length > 0,
    undo_depth: store.undoStack.length,
    redo_depth: store.redoStack.length,
    undo_limit: UNDO_LIMIT,
    metrics: {
      applies: store.counters.applies,
      undos: store.counters.undos,
      redos: store.counters.redos,
      restores: store.counters.restores,
      checkpoints: store.counters.checkpoints,
      last_apply_ms: store.lastApplyMs,
      last_undo_ms: store.lastUndoMs,
      last_redo_ms: store.lastRedoMs,
      last_restore_ms: store.lastRestoreMs,
      undo_depth: store.undoStack.length,
      redo_depth: store.redoStack.length,
      uptime_s: Math.round((Date.now() - store.startedAt) / 1000),
      started_at: new Date(store.startedAt).toISOString(),
    },
    // v2 state parity with nx-studio-server: checkpoint metadata + usage snapshot.
    checkpoints: store.checkpoints.map((cp) => ({
      id: cp.id,
      label: cp.label,
      revision: cp.revision,
      generation: cp.generation,
    })),
    usage: usagePayload(),
    // P2-1: automatic-save status (mock simulation; see mockPersistence()).
    persistence: mockPersistence(),
    fixtures: clone(store.fixtures),
    server: {
      mode: 'mock',
      version: SERVER_VERSION,
      contract: 'studio-v2',
      host: HOST,
      port: PORT,
      engine_root: 'engine/',
      render: 'demo/out renders (read-only; mock 不因编辑重渲染)',
      out_dir: 'out/demo（只读）',
    },
  };
}

// ---------------------------------------------------------------------------
// Transaction semantics (mock of nx_commands: CAS, atomic, validate, undo)
// ---------------------------------------------------------------------------

/**
 * Attribute each final validation error to the op that most recently
 * introduced it, by replaying op prefixes (mirrors nx_commands). Intermediate
 * states are never rejected; this only explains a final-state failure. An
 * error already present before the batch yields null, so attribution never
 * guesses.
 */
function attributeValidationErrors(ops, finalErrors) {
  if (ops.length === 0 || finalErrors.length === 0) return finalErrors.map(() => null);
  const prefixErrors = [];
  const prefix = clone(store.scene);
  prefixErrors.push(validateScene(prefix));
  for (const op of ops) {
    try {
      executeOp(prefix, op);
    } catch {
      // The same ops already succeeded on the working copy; if replay somehow
      // fails, attribution is unavailable rather than misleading.
      return finalErrors.map(() => null);
    }
    prefixErrors.push(validateScene(prefix));
  }
  const sameIssue = (a, b) => a.code === b.code && a.path === b.path && a.message === b.message;
  return finalErrors.map((error) => {
    for (let index = ops.length; index >= 1; index -= 1) {
      if (!prefixErrors[index].some((issue) => sameIssue(issue, error))) continue;
      const introduced = !prefixErrors[index - 1].some((issue) => sameIssue(issue, error));
      if (introduced) return index - 1;
    }
    return null;
  });
}

/** Apply ops to a working copy, bump revision, validate. Never mutates the store. */
function runBatch(ops) {
  const working = clone(store.scene);
  for (let index = 0; index < ops.length; index += 1) {
    try {
      executeOp(working, ops[index]);
    } catch (error) {
      if (error instanceof StudioError) {
        if (error.extra.op_index === undefined) error.extra.op_index = index;
        throw error;
      }
      throw error;
    }
  }
  working.version = SCENE_VERSION;
  working.revision = store.revision + 1;
  const errors = validateScene(working);
  if (errors.length > 0) {
    const first = errors[0];
    const attribution = attributeValidationErrors(ops, errors);
    const details = errors.map((issue, index) =>
      attribution[index] === null ? issue : { ...issue, op_index: attribution[index] },
    );
    throw new StudioError(422, 'C_VALIDATION', first.message, {
      path: first.path,
      hint: first.hint,
      details,
      op_index: attribution[0] === null ? undefined : attribution[0],
    });
  }
  return working;
}

function buildDemoBatch() {
  return {
    expected_revision: store.revision,
    expected_generation: store.generation,
    dry_run: false,
    ops: store.demoBatch.ops.map((op) => clone(op)),
  };
}

function buildPromptResponse(text) {
  const startedAt = performance.now();
  const batch = buildDemoBatch();
  const working = runBatch(batch.ops);
  const diff = diffScenes(store.scene, working);
  const sceneSummary = summarizeScene(store.scene, store.revision);
  const model = currentModel();
  const planner = model.provider === 'mock' ? 'mock 规划器' : model.display_name;
  const planMs = roundMs(performance.now() - startedAt);
  const opSummaries = batch.ops.map((op, index) => ({ index, op: op.op, summary: describeOp(op) }));
  const opsLabel = batch.ops.map(shortOpLabel).join('、');

  const plan = [
    `读取场景 ${SCENE_LABEL}：revision ${store.revision}，${sceneSummary.entities} 实体 / ${sceneSummary.materials} 材质。`,
    `${planner}收到提示「${truncate(text, 48)}」→ 映射到内置 warm_light 演示批（${batch.ops.length} 个操作：${opsLabel}）。`,
    `dry-run 预检通过：${diffBrief(diff)}；目标 revision ${store.revision} → ${store.revision + 1}，generation ${store.generation} → ${store.generation + 1}。`,
    `调用 apply 工具（expected_revision=${store.revision}，expected_generation=${store.generation}，dry_run=false）并等待人工审核；接受后提交，可随时撤销。`,
  ];

  return {
    plan,
    tool_call: {
      name: 'apply',
      arguments: { batch },
    },
    requires_review: true,
    assistant_message: `已生成 ${batch.ops.length} 个操作的变更批：调暖主光、调暖地面、重命名主角。请核对 diff 与画面后接受或拒绝。`,
    preview: {
      revision_before: store.revision,
      revision_after: store.revision + 1,
      diff,
      ops: opSummaries,
      summary: '暖色主光 + 暖色地面 + 主角重命名',
      files: filesInfo(),
      media: mediaInfo(),
    },
    model: modelInfo(),
    note:
      model.provider === 'mock'
        ? 'mock：提示不会真正驱动 LLM；无论输入什么，都返回同一组暖光演示批（examples/nx/warm_light_batch.json）。'
        : `模型 ${model.id}：由真实 provider 生成计划与工具调用；提交前仍需人工审核。`,
    timing: { plan_ms: planMs },
  };
}

function applyBatch(body) {
  const startedAt = performance.now();
  const parsed = parseApplyBody(body);
  const { batch, prompt } = parsed;

  // Compare-and-swap: revision first, then the monotonic generation.
  if (batch.expected_revision !== undefined && batch.expected_revision !== store.revision) {
    throw new StudioError(409, 'C_REVISION', `expected revision ${batch.expected_revision}, but the scene is at revision ${store.revision}`, {
      path: 'expected_revision',
      hint: '重新读取场景、重新规划变更，并用当前 revision 重试',
      current_revision: store.revision,
      current_generation: store.generation,
    });
  }
  if (batch.expected_generation !== undefined && batch.expected_generation !== store.generation) {
    throw new StudioError(409, 'C_GENERATION', `expected generation ${batch.expected_generation}, but the store is at generation ${store.generation}`, {
      path: 'expected_generation',
      hint: '重新读取 /api/scene 并用当前 generation 重试（undo / redo / restore 也会推进 generation）',
      current_revision: store.revision,
      current_generation: store.generation,
    });
  }

  const working = runBatch(batch.ops);
  const revisionBefore = store.revision;
  const generationBefore = store.generation;
  const diff = diffScenes(store.scene, working);

  // Commit: snapshot the previous state for undo, clear the redo branch, swap atomically.
  store.undoStack.push({ scene: clone(store.scene), revision: store.revision });
  while (store.undoStack.length > UNDO_LIMIT) store.undoStack.shift();
  store.redoStack = [];
  store.scene = working;
  store.revision = working.revision;
  store.generation = generationBefore + 1;
  store.counters.applies += 1;
  const applyMs = roundMs(performance.now() - startedAt);
  store.lastApplyMs = applyMs;

  const labels = batch.ops.map(shortOpLabel);
  const opsPart = labels.length > 0 ? `（${labels.join(' · ')}）` : '';
  addLog('success', 'apply', `已应用 ${batch.ops.length} 个操作${opsPart}；revision ${revisionBefore} → ${store.revision}。`, {
    revision: store.revision,
    generation: store.generation,
    ops: batch.ops.length,
    revision_before: revisionBefore,
    revision_after: store.revision,
    generation_before: generationBefore,
    generation_after: store.generation,
    apply_ms: applyMs,
    ...(prompt ? { prompt: truncate(prompt, 160) } : {}),
  });

  return {
    ...publicState(),
    outcome: {
      kind: 'apply',
      dry_run: false,
      applied_ops: batch.ops.length,
      revision_before: revisionBefore,
      revision_after: store.revision,
      generation_before: generationBefore,
      generation_after: store.generation,
      diff,
      apply_ms: applyMs,
      // The Node mock keeps the demo render pair read-only and does not run
      // nx_image_diff; the real backend fills this with ImageDiff metrics.
      image_diff: null,
    },
  };
}

function undoLast() {
  const startedAt = performance.now();
  if (store.undoStack.length === 0) {
    throw new StudioError(409, 'C_NO_UNDO', 'nothing to undo', { hint: '先接受一个变更批或执行一次直接编辑，再执行撤销。' });
  }
  const snapshot = store.undoStack.pop();
  const previousScene = store.scene;
  const previousRevision = store.revision;
  const generationBefore = store.generation;
  store.redoStack.push({ scene: clone(store.scene), revision: store.revision });
  store.scene = snapshot.scene;
  store.revision = snapshot.revision;
  store.generation = generationBefore + 1;
  store.counters.undos += 1;
  const undoMs = roundMs(performance.now() - startedAt);
  store.lastUndoMs = undoMs;
  const diff = diffScenes(previousScene, store.scene);
  addLog('warn', 'undo', `已撤销上一变更：revision ${previousRevision} → ${store.revision}；剩余撤销快照 ${store.undoStack.length}。`, {
    revision: store.revision,
    generation: store.generation,
    revision_before: previousRevision,
    revision_after: store.revision,
    generation_before: generationBefore,
    generation_after: store.generation,
    undo_ms: undoMs,
    undo_depth: store.undoStack.length,
  });
  return {
    ...publicState(),
    outcome: {
      kind: 'undo',
      revision_before: previousRevision,
      revision_after: store.revision,
      generation_before: generationBefore,
      generation_after: store.generation,
      diff,
      undo_ms: undoMs,
      image_diff: null,
    },
  };
}

function redoLast() {
  const startedAt = performance.now();
  if (store.redoStack.length === 0) {
    throw new StudioError(409, 'C_NO_REDO', 'nothing to redo', { hint: '先撤销一个变更，再执行重做。' });
  }
  const snapshot = store.redoStack.pop();
  const previousScene = store.scene;
  const previousRevision = store.revision;
  const generationBefore = store.generation;
  store.undoStack.push({ scene: clone(store.scene), revision: store.revision });
  while (store.undoStack.length > UNDO_LIMIT) store.undoStack.shift();
  store.scene = snapshot.scene;
  store.revision = snapshot.revision;
  store.generation = generationBefore + 1;
  store.counters.redos += 1;
  const redoMs = roundMs(performance.now() - startedAt);
  store.lastRedoMs = redoMs;
  const diff = diffScenes(previousScene, store.scene);
  addLog('info', 'redo', `已重做上一变更：revision ${previousRevision} → ${store.revision}；剩余重做快照 ${store.redoStack.length}。`, {
    revision: store.revision,
    generation: store.generation,
    revision_before: previousRevision,
    revision_after: store.revision,
    generation_before: generationBefore,
    generation_after: store.generation,
    redo_ms: redoMs,
    undo_depth: store.undoStack.length,
  });
  return {
    ...publicState(),
    outcome: {
      kind: 'redo',
      revision_before: previousRevision,
      revision_after: store.revision,
      generation_before: generationBefore,
      generation_after: store.generation,
      diff,
      redo_ms: redoMs,
      image_diff: null,
    },
  };
}

function parseCheckpointBody(body) {
  if (body === null || body === undefined) return { label: undefined };
  if (!isPlainObject(body)) {
    throw new StudioError(400, 'E_BAD_REQUEST', '请求体必须是 JSON 对象（可为空）', { hint: '{"label": "可选标签"}' });
  }
  for (const key of Object.keys(body)) {
    if (key !== 'label') throw new StudioError(400, 'E_BAD_REQUEST', `未知字段 '${key}'`, { hint: '只接受 {"label": "可选标签"} 或空对象' });
  }
  let label;
  if (body.label !== undefined && body.label !== null) {
    if (typeof body.label !== 'string') throw new StudioError(400, 'E_BAD_REQUEST', 'label 必须是字符串');
    label = body.label.trim();
    if (label.length > MAX_CHECKPOINT_LABEL) {
      throw new StudioError(400, 'E_BAD_REQUEST', `label 过长：${label.length} > ${MAX_CHECKPOINT_LABEL} 字符`);
    }
  }
  return { label: label && label.length > 0 ? label : undefined };
}

function createCheckpoint(body) {
  const startedAt = performance.now();
  const { label } = parseCheckpointBody(body);
  const seq = store.checkpointSeq + 1;
  store.checkpointSeq = seq;
  const checkpoint = {
    id: `cp-${seq}`,
    label: label ?? `检查点 rev ${store.revision}`,
    revision: store.revision,
    generation: store.generation,
    at: nowIso(),
    scene: clone(store.scene),
  };
  store.checkpoints.push(checkpoint);
  while (store.checkpoints.length > CHECKPOINT_LIMIT) store.checkpoints.shift();
  store.counters.checkpoints += 1;
  const elapsed = roundMs(performance.now() - startedAt);
  addLog('info', 'checkpoint', `已创建检查点 ${checkpoint.label}（${checkpoint.id}；rev ${checkpoint.revision} / gen ${checkpoint.generation}）。`, {
    revision: store.revision,
    generation: store.generation,
    checkpoint_id: checkpoint.id,
    checkpoint_label: checkpoint.label,
    checkpoint_ms: elapsed,
  });
  return {
    state: publicState(),
    checkpoint: {
      id: checkpoint.id,
      label: checkpoint.label,
      revision: checkpoint.revision,
      generation: checkpoint.generation,
    },
  };
}

function parseRestoreBody(body) {
  if (!isPlainObject(body)) {
    throw new StudioError(400, 'E_BAD_REQUEST', '请求体必须是 JSON 对象', { hint: '{"id": "cp-1"}' });
  }
  for (const key of Object.keys(body)) {
    if (key !== 'id') throw new StudioError(400, 'E_BAD_REQUEST', `未知字段 '${key}'`, { hint: '只接受 {"id": "cp-1"}' });
  }
  if (typeof body.id !== 'string' || body.id.trim().length === 0) {
    throw new StudioError(400, 'E_BAD_REQUEST', 'id 必须是非空字符串', { hint: '{"id": "cp-1"}' });
  }
  return body.id.trim();
}

function restoreCheckpoint(body) {
  const startedAt = performance.now();
  const id = parseRestoreBody(body);
  const checkpoint = store.checkpoints.find((cp) => cp.id === id);
  if (!checkpoint) {
    throw new StudioError(404, 'E_CHECKPOINT_NOT_FOUND', `checkpoint '${id}' does not exist`, {
      hint: store.checkpoints.length > 0 ? `可用检查点：${store.checkpoints.map((cp) => cp.id).join(', ')}` : '当前没有检查点；先用 POST /api/checkpoint 创建。',
      checkpoint_id: id,
    });
  }

  // Restore adopts the snapshot content but never rewinds/reuses the revision:
  // the restored scene becomes current.revision + 1 (nx_commands::SceneStore::restore).
  const previousScene = store.scene;
  const previousRevision = store.revision;
  const generationBefore = store.generation;
  const working = clone(checkpoint.scene);
  working.version = SCENE_VERSION;
  working.revision = previousRevision + 1;
  const errors = validateScene(working);
  if (errors.length > 0) {
    const first = errors[0];
    throw new StudioError(422, 'C_VALIDATION', first.message, { path: first.path, hint: first.hint, details: errors });
  }

  store.undoStack.push({ scene: clone(store.scene), revision: store.revision });
  while (store.undoStack.length > UNDO_LIMIT) store.undoStack.shift();
  store.redoStack = [];
  store.scene = working;
  store.revision = working.revision;
  store.generation = generationBefore + 1;
  store.counters.restores += 1;
  const restoreMs = roundMs(performance.now() - startedAt);
  store.lastRestoreMs = restoreMs;
  const diff = diffScenes(previousScene, store.scene);
  addLog('success', 'restore', `已恢复到检查点 ${checkpoint.label}（${checkpoint.id}）：revision ${previousRevision} → ${store.revision}。`, {
    revision: store.revision,
    generation: store.generation,
    revision_before: previousRevision,
    revision_after: store.revision,
    generation_before: generationBefore,
    generation_after: store.generation,
    checkpoint_id: checkpoint.id,
    checkpoint_label: checkpoint.label,
    restore_ms: restoreMs,
  });
  return {
    state: publicState(),
    outcome: {
      kind: 'restore',
      checkpoint_id: checkpoint.id,
      checkpoint_label: checkpoint.label,
      revision_before: previousRevision,
      revision_after: store.revision,
      generation_before: generationBefore,
      generation_after: store.generation,
      diff,
      restore_ms: restoreMs,
      image_diff: null,
    },
  };
}

function parseModelBody(body) {
  if (!isPlainObject(body)) {
    throw new StudioError(400, 'E_BAD_REQUEST', '请求体必须是 JSON 对象', { hint: '{"id": "mock"}' });
  }
  for (const key of Object.keys(body)) {
    if (key !== 'id') throw new StudioError(400, 'E_BAD_REQUEST', `未知字段 '${key}'`, { hint: '只接受 {"id": "<model id>"}' });
  }
  if (typeof body.id !== 'string' || body.id.trim().length === 0) {
    throw new StudioError(400, 'E_BAD_REQUEST', 'id 必须是非空字符串', { hint: '{"id": "mock"}' });
  }
  return body.id.trim();
}

function setModel(body) {
  const id = parseModelBody(body);
  const model = MODEL_CATALOG.find((entry) => entry.id === id);
  if (!model) {
    throw new StudioError(404, 'E_MODEL_NOT_FOUND', `model '${id}' does not exist`, {
      hint: `可用模型：${MODEL_CATALOG.map((entry) => entry.id).join(' · ')}`,
      model_id: id,
    });
  }
  if (model.status !== 'ready') {
    throw new StudioError(409, 'E_MODEL_NOT_READY', `model '${id}' is not ready (status: ${model.status})`, {
      hint: model.reason ?? '该模型当前不可用；请选择 status=ready 的模型',
      model: clone(model),
      model_id: model.id,
      status: model.status,
      reason: model.reason,
    });
  }
  store.currentModelId = model.id;
  // Switching the model never touches scene / revision / generation / history.
  addLog('info', 'model', `已切换模型：${model.display_name}（${model.id}）。`, {
    revision: store.revision,
    generation: store.generation,
    model: model.id,
    provider: model.provider,
    model_name: model.model,
  });
  return modelsPayload();
}

// ---------------------------------------------------------------------------
// Request body parsing / validation
// ---------------------------------------------------------------------------

const APPLY_KEYS = new Set(['batch', 'ops', 'expected_revision', 'expected_generation', 'dry_run', 'prompt']);

function parseApplyBody(body) {
  if (!isPlainObject(body)) {
    throw new StudioError(400, 'E_BAD_REQUEST', '请求体必须是 JSON 对象', { hint: '{"ops": [...], "expected_revision": 0, "expected_generation": 0} 或 {"batch": {...}}' });
  }
  for (const key of Object.keys(body)) {
    if (!APPLY_KEYS.has(key)) {
      throw new StudioError(400, 'C_PARSE', `未知字段 '${key}'`, { hint: '允许的顶层字段：batch / ops / expected_revision / expected_generation / dry_run / prompt' });
    }
  }
  let rawBatch;
  if (Object.hasOwn(body, 'batch')) {
    if (Object.hasOwn(body, 'ops') || Object.hasOwn(body, 'expected_revision') || Object.hasOwn(body, 'expected_generation') || Object.hasOwn(body, 'dry_run')) {
      throw new StudioError(400, 'E_BAD_REQUEST', '不能同时提供 batch 与 ops / expected_revision / expected_generation / dry_run', {
        hint: '二选一：{"batch": {...}} 或 {"ops": [...], "expected_revision": 0, "expected_generation": 0}',
      });
    }
    rawBatch = body.batch;
  } else {
    rawBatch = {};
    if (Object.hasOwn(body, 'ops')) rawBatch.ops = body.ops;
    if (Object.hasOwn(body, 'expected_revision')) rawBatch.expected_revision = body.expected_revision;
    if (Object.hasOwn(body, 'expected_generation')) rawBatch.expected_generation = body.expected_generation;
    if (Object.hasOwn(body, 'dry_run')) rawBatch.dry_run = body.dry_run;
  }
  const batch = validateBatchShape(rawBatch);
  if (batch.dry_run === true) {
    throw new StudioError(400, 'E_DRY_RUN', '/api/apply 只接受已审核的提交批（dry_run 必须为 false）', {
      hint: '预览由 POST /api/prompt 的 preview 给出；真实引擎可在 /api/apply 支持 dry_run 无副作用预检。',
    });
  }
  let prompt;
  if (Object.hasOwn(body, 'prompt') && body.prompt !== undefined && body.prompt !== null) {
    if (typeof body.prompt !== 'string') throw new StudioError(400, 'E_BAD_REQUEST', 'prompt 必须是字符串');
    if (body.prompt.length > MAX_PROMPT_CHARS) throw new StudioError(400, 'E_BAD_REQUEST', `prompt 超过 ${MAX_PROMPT_CHARS} 字符上限`);
    prompt = body.prompt;
  }
  return { batch, prompt };
}

function parsePromptBody(body) {
  if (!isPlainObject(body)) throw new StudioError(400, 'E_BAD_REQUEST', '请求体必须是 JSON 对象', { hint: '{"text": "把主光调暖一点"}' });
  for (const key of Object.keys(body)) {
    if (key !== 'text') throw new StudioError(400, 'E_BAD_REQUEST', `未知字段 '${key}'`, { hint: '只接受 {"text": "..."}' });
  }
  if (typeof body.text !== 'string') throw new StudioError(400, 'E_BAD_REQUEST', 'text 必须是字符串', { hint: '{"text": "把主光调暖一点"}' });
  const text = body.text.trim();
  if (text.length === 0) throw new StudioError(400, 'E_BAD_REQUEST', '提示文本不能为空');
  if (text.length > MAX_PROMPT_CHARS) throw new StudioError(400, 'E_BAD_REQUEST', `提示过长：${text.length} > ${MAX_PROMPT_CHARS} 字符`);
  return text;
}

function readBody(req, limit = BODY_LIMIT) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const chunks = [];
    let size = 0;
    let overflow = false;
    const finish = (fn, value) => {
      if (settled) return;
      settled = true;
      fn(value);
    };
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > limit) {
        overflow = true;
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      if (overflow) {
        finish(reject, new StudioError(413, 'E_BODY_TOO_LARGE', `请求体超过 ${limit} 字节上限`, { hint: '请缩小提示或命令批。' }));
        return;
      }
      finish(resolve, Buffer.concat(chunks).toString('utf8'));
    });
    req.on('error', (error) => finish(reject, new StudioError(400, 'E_BAD_REQUEST', `读取请求体失败：${error.message}`)));
    req.on('aborted', () => finish(reject, new StudioError(400, 'E_BAD_REQUEST', '客户端中断了请求')));
  });
}

async function readJsonBody(req) {
  const raw = await readBody(req);
  if (raw.trim() === '') return { empty: true, value: null };
  try {
    return { empty: false, value: JSON.parse(raw) };
  } catch (error) {
    throw new StudioError(400, 'E_BAD_JSON', `请求体不是合法 JSON：${error.message}`, { hint: '发送 Content-Type: application/json 的 JSON 对象。' });
  }
}

// ---------------------------------------------------------------------------
// HTTP helpers
// ---------------------------------------------------------------------------

const BASE_HEADERS = {
  'Cache-Control': 'no-store',
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
};

function sendBuffer(res, status, body, contentType, headers = {}) {
  if (res.writableEnded) return;
  res.writeHead(status, {
    ...BASE_HEADERS,
    'Content-Type': contentType,
    'Content-Length': body.length,
    ...headers,
  });
  res.end(body);
}

function sendJson(res, status, payload, headers = {}) {
  const body = Buffer.from(`${JSON.stringify(payload, null, 2)}\n`, 'utf8');
  sendBuffer(res, status, body, 'application/json; charset=utf-8', headers);
}

function methodNotAllowed(res, allowed) {
  const allow = allowed.join(', ');
  sendJson(
    res,
    405,
    { error: `方法不允许；该路由只支持 ${allow}`, code: 'E_METHOD_NOT_ALLOWED', hint: `Allow: ${allow}` },
    { Allow: allow },
  );
}

function logRequest(req, res, startedAt) {
  res.on('finish', () => {
    const elapsed = roundMs(performance.now() - startedAt);
    const pathname = String(req.url ?? '').split('?')[0];
    console.log(`[studio] ${req.method} ${pathname} → ${res.statusCode} (${elapsed}ms)`);
  });
}

// ---------------------------------------------------------------------------
// Route handlers
// ---------------------------------------------------------------------------

async function handleApi(req, res, method, pathname) {
  if (pathname === '/api/state') {
    if (method !== 'GET') return methodNotAllowed(res, ['GET']);
    return sendJson(res, 200, publicState());
  }
  if (pathname === '/api/scene') {
    if (method !== 'GET') return methodNotAllowed(res, ['GET']);
    return sendJson(res, 200, scenePayload());
  }
  if (pathname === '/api/prompt') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    const { empty, value } = await readJsonBody(req);
    if (empty) throw new StudioError(400, 'E_BAD_REQUEST', '缺少请求体；期望 {"text": "..."}', { hint: '{"text": "把主光调暖一点"}' });
    const text = parsePromptBody(value);
    store.usage.attempts += 1;
    const response = buildPromptResponse(text);
    store.usage.requests += 1;
    return sendJson(res, 200, response);
  }
  if (pathname === '/api/apply') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    const { empty, value } = await readJsonBody(req);
    if (empty) throw new StudioError(400, 'C_PARSE', '缺少请求体；期望 {"batch": {...}} 或 {"ops": [...]}', { hint: '从 /api/prompt 的 tool_call.arguments.batch 取得批次。' });
    return sendJson(res, 200, applyBatch(value));
  }
  if (pathname === '/api/undo') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    await readBody(req); // body is optional and ignored
    return sendJson(res, 200, undoLast());
  }
  if (pathname === '/api/redo') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    await readBody(req); // body is optional and ignored
    return sendJson(res, 200, redoLast());
  }
  if (pathname === '/api/checkpoint') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    const { empty, value } = await readJsonBody(req);
    return sendJson(res, 200, createCheckpoint(empty ? null : value));
  }
  if (pathname === '/api/restore') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    const { empty, value } = await readJsonBody(req);
    if (empty) throw new StudioError(400, 'E_BAD_REQUEST', '缺少请求体；期望 {"id": "cp-1"}', { hint: '{"id": "cp-1"}' });
    return sendJson(res, 200, restoreCheckpoint(value));
  }
  if (pathname === '/api/models') {
    if (method !== 'GET') return methodNotAllowed(res, ['GET']);
    return sendJson(res, 200, modelsPayload());
  }
  if (pathname === '/api/runtime') {
    if (method !== 'GET') return methodNotAllowed(res, ['GET']);
    return sendJson(res, 200, runtimeDescriptor());
  }
  if (pathname === '/api/runtime/preview') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    await readBody(req); // empty body or {} — both accepted and ignored
    return runtimePreviewUnavailable();
  }
  if (pathname === '/api/model') {
    if (method !== 'POST') return methodNotAllowed(res, ['POST']);
    const { empty, value } = await readJsonBody(req);
    if (empty) throw new StudioError(400, 'E_BAD_REQUEST', '缺少请求体；期望 {"id": "mock"}', { hint: '{"id": "mock"}' });
    return sendJson(res, 200, setModel(value));
  }
  if (pathname === '/api/usage') {
    if (method !== 'GET') return methodNotAllowed(res, ['GET']);
    return sendJson(res, 200, usagePayload());
  }
  throw new StudioError(404, 'E_NOT_FOUND', `未知 API 路由：${method} ${pathname}`, {
    hint: `可用端点：${API_ENDPOINTS.join(' · ')}`,
  });
}

function handleMedia(req, res, method, pathname) {
  if (method !== 'GET') return methodNotAllowed(res, ['GET']);
  const match = /^\/files\/(before|after|diff)\.png$/.exec(pathname);
  if (!match) {
    throw new StudioError(404, 'E_NOT_FOUND', `未知图像资源：${pathname}`, {
      hint: '可用：/files/before.png · /files/after.png · /files/diff.png（缺失时返回占位 SVG）',
    });
  }
  const key = match[1];
  const media = resolveMediaSet()[key];
  const baseHeaders = {
    'X-Studio-Media-Key': key,
    'X-Studio-Media-Source': media.source,
    'X-Studio-Media-File': media.file ?? 'placeholder-svg',
  };
  if (media.exists) {
    try {
      const data = fs.readFileSync(media.abs);
      return sendBuffer(res, 200, data, 'image/png', baseHeaders);
    } catch (error) {
      console.warn(`[studio] 读取渲染图失败 ${media.file}: ${error.message}；回退占位 SVG。`);
    }
  }
  const placeholder = placeholderSvg(key);
  return sendBuffer(res, 200, placeholder, 'image/svg+xml; charset=utf-8', {
    ...baseHeaders,
    'X-Studio-Media-Source': 'placeholder',
    'X-Studio-Media-File': 'placeholder-svg',
    'X-Studio-Media-Missing': 'true',
  });
}

function handleStatic(req, res, method, pathname) {
  if (method !== 'GET') return methodNotAllowed(res, ['GET']);
  const route = STATIC_ROUTES.get(pathname);
  if (!route) {
    throw new StudioError(404, 'E_NOT_FOUND', `未找到资源：${pathname}`, { hint: 'Studio 页面位于 /；API 见 README.md。' });
  }
  let data;
  try {
    data = fs.readFileSync(path.join(STUDIO_DIR, route.file));
  } catch (error) {
    throw new StudioError(500, 'E_ASSET_MISSING', `静态资源缺失：${route.file}（${error.code ?? error.message}）`, {
      hint: '确认 engine/apps/studio/ 下有 index.html / style.css / app.js。',
    });
  }
  return sendBuffer(res, 200, data, route.type);
}

async function route(req, res) {
  const method = (req.method ?? 'GET').toUpperCase();
  let pathname;
  try {
    pathname = new URL(req.url ?? '/', 'http://studio.local').pathname;
  } catch {
    throw new StudioError(400, 'E_BAD_REQUEST', '请求 URL 格式非法', {});
  }
  if (pathname === '/api' || pathname.startsWith('/api/')) return handleApi(req, res, method, pathname);
  if (pathname.startsWith('/files/')) return handleMedia(req, res, method, pathname);
  return handleStatic(req, res, method, pathname);
}

async function handleConnection(req, res) {
  const startedAt = performance.now();
  logRequest(req, res, startedAt);
  try {
    await route(req, res);
  } catch (error) {
    if (res.headersSent) {
      try {
        res.end();
      } catch {
        // connection already gone
      }
      return;
    }
    if (error instanceof StudioError) {
      sendJson(res, error.status, error.toBody(), error.headers);
      return;
    }
    console.error('[studio] 未处理错误：', error);
    sendJson(res, 500, {
      error: '服务器内部错误（mock）',
      code: 'E_INTERNAL',
      hint: process.env.STUDIO_DEBUG ? String(error?.stack ?? error) : '查看 server 控制台日志。',
    });
  }
}

// ---------------------------------------------------------------------------
// Startup / shutdown
// ---------------------------------------------------------------------------

function printBanner(media) {
  const mediaLine = `demo=${media.before.source === 'demo' ? 'out/demo' : media.before.source === 'out-fallback' ? 'out/ 回退' : '占位 SVG'} · fallback=engine/out · placeholder=内置 SVG`;
  console.log('');
  console.log('  NX Studio · mock server (v2 contract)');
  console.log('  ────────────────────────────────────────────────────────────');
  console.log(`  URL      http://${HOST}:${PORT}`);
  console.log(`  Mode     mock v2（直接编辑/历史/检查点/模型/用量均内存模拟；不调用真实 LLM / 渲染）`);
  console.log(`  State    ${SCENE_LABEL}（revision ${store.revision} · generation ${store.generation}）`);
  console.log(`  Fixtures scene=${store.fixtures.scene} · batch=${store.fixtures.batch}`);
  console.log(`  Media    ${mediaLine}`);
  console.log('  Routes   GET  /            Studio 四区页面');
  console.log('           GET  /api/state   当前状态（revision/generation/scene_summary/files/log/model）');
  console.log('           GET  /api/scene   完整场景 + history(can_undo/can_redo) + checkpoints');
  console.log('           POST /api/prompt  生成 mock 计划 + apply batch（不改场景）');
  console.log('           POST /api/apply   校验并应用 ops/batch（expected_revision + expected_generation CAS）');
  console.log('           POST /api/undo    /api/redo   撤销 / 重做（回退 revision，推进 generation）');
  console.log('           POST /api/checkpoint {label?} · /api/restore {id}   检查点快照与恢复');
console.log('           GET  /api/models  · POST /api/model {id}            模型列表与切换（仅 ready）');
console.log('           GET  /api/usage   requests / attempts / tokens 计数');
console.log('           GET  /api/runtime · POST /api/runtime/preview    运行时预览（mock：available:false / 422 E_NO_RUNTIME）');
  console.log('  Stop     Ctrl+C');
  console.log('');
}

function start() {
  initStore();
  const server = http.createServer(handleConnection);
  server.on('error', (error) => {
    if (error.code === 'EADDRINUSE') {
      console.error(`[studio] 无法监听 http://${HOST}:${PORT}：端口已被占用（EADDRINUSE）。`);
      console.error(`[studio] 请换一个端口，例如：PORT=${PORT + 1} node server.mjs`);
    } else {
      console.error(`[studio] server error: ${error.message}`);
    }
    process.exit(1);
  });
  server.listen(PORT, HOST, () => {
    printBanner(mediaInfo());
  });

  let closing = false;
  const shutdown = (signal) => {
    if (closing) return;
    closing = true;
    console.log(`\n[studio] 收到 ${signal}，正在关闭 mock server…`);
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 1500).unref();
  };
  process.on('SIGINT', () => shutdown('SIGINT'));
  process.on('SIGTERM', () => shutdown('SIGTERM'));
}

start();
