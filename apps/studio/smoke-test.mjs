#!/usr/bin/env node
/**
 * NX Studio v2 — mock server smoke test.
 *
 * Zero dependencies (Node >= 18: built-in fetch + child_process). Starts its own
 * mock server on a free loopback port, exercises the v2 contract (state/scene,
 * direct-edit apply with expected_revision + expected_generation, undo/redo,
 * checkpoint/restore, models/model, usage, prompt/apply, media, errors), then
 * stops the child process. Safe to run next to a Studio instance on 4173.
 *
 *   node smoke-test.mjs
 */

import { spawn } from 'node:child_process';
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let pass = 0;
let fail = 0;
const failures = [];

function check(name, condition, detail = '') {
  if (condition) {
    pass += 1;
    console.log(`  ok    ${name}${detail ? `  [${detail}]` : ''}`);
  } else {
    fail += 1;
    failures.push(name);
    console.log(`  FAIL  ${name}${detail ? `  [${detail}]` : ''}`);
  }
}

function freePort() {
  return new Promise((resolve, reject) => {
    const probe = net.createServer();
    probe.once('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
}

async function main() {
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  const child = spawn(process.execPath, ['server.mjs'], {
    cwd: DIR,
    env: { ...process.env, PORT: String(port), HOST: '127.0.0.1' },
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
  let serverOut = '';
  let serverErr = '';
  let exited = false;
  child.stdout.on('data', (chunk) => {
    serverOut += chunk.toString('utf8');
  });
  child.stderr.on('data', (chunk) => {
    serverErr += chunk.toString('utf8');
  });
  child.on('exit', () => {
    exited = true;
  });

  const request = async (method, pathname, body, extraHeaders = {}) => {
    const headers = { Accept: 'application/json', ...extraHeaders };
    let payload;
    if (body !== undefined) {
      headers['Content-Type'] = 'application/json';
      payload = JSON.stringify(body);
    }
    const response = await fetch(base + pathname, { method, headers, body: payload });
    const text = await response.text();
    let json = null;
    try {
      json = JSON.parse(text);
    } catch {
      // non-JSON body (images / HTML)
    }
    return { status: response.status, headers: response.headers, text, json };
  };

  const getJson = async (pathname) => (await request('GET', pathname)).json;

  const waitForServer = async () => {
    const deadline = Date.now() + 10000;
    let lastError = null;
    while (Date.now() < deadline) {
      if (exited) throw new Error(`server exited before becoming ready\n${serverOut}\n${serverErr}`);
      try {
        const response = await fetch(`${base}/api/state`);
        if (response.ok) return;
      } catch (error) {
        lastError = error;
      }
      await sleep(120);
    }
    throw new Error(`server did not become ready: ${lastError?.message ?? 'timeout'}`);
  };

  try {
    await waitForServer();
    console.log(`\nNX Studio v2 mock smoke test — http://127.0.0.1:${port}\n`);

    // ── A. static assets, media, state/scene contract ───────────────────────
    let r = await request('GET', '/');
    check('GET / serves the four-zone Studio page', r.status === 200 && ['zone-viewport', 'zone-prompt', 'zone-review', 'zone-status'].every((id) => r.text.includes(id)), `status=${r.status}`);
    r = await request('GET', '/style.css');
    check('GET /style.css', r.status === 200 && r.text.includes('--accent') && (r.headers.get('content-type') ?? '').startsWith('text/css'), `status=${r.status}`);
    r = await request('GET', '/app.js');
    check('GET /app.js', r.status === 200 && r.text.includes('sendPrompt') && (r.headers.get('content-type') ?? '').startsWith('text/javascript'), `status=${r.status}`);
    r = await request('GET', '/files/before.png');
    const mediaType = r.headers.get('content-type') ?? '';
    check('GET /files/before.png serves png or placeholder svg', r.status === 200 && (mediaType.startsWith('image/png') || mediaType.startsWith('image/svg+xml')) && r.text.length > 100, `type=${mediaType}; source=${r.headers.get('x-studio-media-source')}`);

    let state = await getJson('/api/state');
    check('GET /api/state -> 200 with revision/generation 0', state?.revision === 0 && state?.generation === 0, `rev=${state?.revision} gen=${state?.generation}`);
    check('state has contract fields', Boolean(state?.scene_summary && state?.files?.before && state?.files?.after && state?.files?.diff && Array.isArray(state?.log) && state?.model), `files=${state?.files?.before},${state?.files?.after},${state?.files?.diff}`);
    check('state scene summary mirrors minimal_scene', state.scene_summary.entities === 5 && state.scene_summary.materials === 3 && state.scene_summary.light?.id === 'sun', `entities=${state.scene_summary.entities} materials=${state.scene_summary.materials}`);
    check('state model is mock/nx-studio-mock', state.model.provider === 'mock' && state.model.model === 'nx-studio-mock' && state.model.mode === 'mock', `${state.model.provider}/${state.model.model}`);
    check('state history flags false at start', state.can_undo === false && state.can_redo === false && state.undo_depth === 0, `undo=${state.undo_depth} redo=${state.redo_depth}`);
    check('state server declares mock + studio-v2 contract', state.server?.mode === 'mock' && state.server?.contract === 'studio-v2', `${state.server?.mode}/${state.server?.contract}`);
    check('state exposes v2 parity fields: usage + checkpoints', state.usage?.requests === 0 && state.usage?.attempts === 0 && Array.isArray(state.checkpoints) && state.checkpoints.length === 0, `usage=${JSON.stringify(state.usage)} cps=${state.checkpoints?.length}`);
    const persistence = state.persistence;
    const persistenceSavedAt = typeof persistence?.saved_at === 'string' ? Date.parse(persistence.saved_at) : NaN;
    check('state.persistence exposes P2-1 auto-save shape (mock)', persistence?.enabled === true && persistence?.path === 'out/studio/project_state.json' && persistence?.resumed_on_start === false && Number.isFinite(persistenceSavedAt) && typeof persistence?.note === 'string' && persistence.note.length > 0, `path=${persistence?.path} saved_at=${persistence?.saved_at}`);
    check('state.persistence.saved_at is a fresh ISO timestamp', Number.isFinite(persistenceSavedAt) && Math.abs(Date.now() - persistenceSavedAt) < 60000, `saved_at=${persistence?.saved_at}`);
    const logCount0 = state.log.length;

    let scene = await getJson('/api/scene');
    check('GET /api/scene -> revision/generation/scene/history/checkpoints', scene?.revision === 0 && scene?.generation === 0 && scene?.scene?.version === 1 && Array.isArray(scene?.checkpoints) && scene?.history?.can_undo === false && scene?.history?.can_redo === false && scene?.history?.undo_depth === 0, `rev=${scene?.revision} gen=${scene?.generation}`);
    check('scene payload contains full nx_scene JSON', scene.scene.entities?.hero_cube?.mesh?.material === 'red_metal' && scene.scene.materials?.ground?.base_color?.length === 4 && scene.scene.settings?.width === 640, `hero=${scene.scene.entities?.hero_cube?.name}`);
    check('scene has 5 entities / 3 materials', Object.keys(scene.scene.entities).length === 5 && Object.keys(scene.scene.materials).length === 3, `entities=${Object.keys(scene.scene.entities).length} materials=${Object.keys(scene.scene.materials).length}`);

    // ── A2. runtime preview (Node mock: available:false shape, preview 422) ──
    let runtime = await getJson('/api/runtime');
    check(
      'GET /api/runtime -> 200 available:false descriptor shape (mock, default scene)',
      runtime?.available === false &&
        typeof runtime?.reason === 'string' &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime?.scene_revision === 0 &&
        runtime?.scene_generation === 0 &&
        runtime?.fps === 8 &&
        runtime?.duration_s === 2 &&
        runtime?.loop === true &&
        runtime?.frame_count === 16 &&
        Array.isArray(runtime?.frames) &&
        runtime.frames.length === 0 &&
        runtime?.rendered === false &&
        runtime?.dirty === false &&
        runtime?.rendered_revision === null &&
        runtime?.rendered_generation === null &&
        runtime?.rendered_at === null &&
        runtime?.preview_ms === null,
      `available=${runtime?.available} reason=${runtime?.reason} frames=${runtime?.frames?.length}`,
    );
    const beforePreviewReject = await getJson('/api/state');
    r = await request('POST', '/api/runtime/preview', {});
    check(
      'POST /api/runtime/preview -> 422 E_NO_RUNTIME (mock has no frame renderer)',
      r.status === 422 && r.json?.code === 'E_NO_RUNTIME' && r.json?.available === false && typeof r.json?.hint === 'string',
      `status=${r.status} code=${r.json?.code}`,
    );
    const afterPreviewReject = await getJson('/api/state');
    check(
      'POST /api/runtime/preview rejected without touching scene/revision/generation/log/undo',
      afterPreviewReject.revision === beforePreviewReject.revision &&
        afterPreviewReject.generation === beforePreviewReject.generation &&
        afterPreviewReject.log.length === beforePreviewReject.log.length &&
        afterPreviewReject.undo_depth === beforePreviewReject.undo_depth,
      `rev=${afterPreviewReject.revision} gen=${afterPreviewReject.generation}`,
    );
    r = await request('GET', '/files/preview/frame-000.png');
    check('GET /files/preview/frame-000.png -> 404 on Node mock (no baked frames)', r.status === 404 && r.json?.code === 'E_NOT_FOUND', `status=${r.status}`);

    // ── B. model catalog & /api/model (only ready models selectable) ───────
    let models = await getJson('/api/models');
    const byId = (id) => (models.models ?? []).find((m) => m.id === id);
    check('GET /api/models -> current mock (ready)', models?.current?.id === 'mock' && models.current.provider === 'mock' && models.current.status === 'ready', `current=${models?.current?.id}/${models?.current?.status}`);
    check('models includes mock + deepseek + local entries', models.models.length >= 5 && ['mock', 'deepseek/deepseek-flash', 'deepseek/deepseek-v4-pro', 'local/qwen2.5-0.5b-instruct', 'local/deepseek-r1-distill-qwen-1.5b'].every((id) => Boolean(byId(id))), `ids=${models.models.map((m) => m.id).join(', ')}`);
    check('deepseek models are not_configured with reason', byId('deepseek/deepseek-flash')?.status === 'not_configured' && typeof byId('deepseek/deepseek-flash')?.reason === 'string' && byId('deepseek/deepseek-v4-pro')?.status === 'not_configured', `flash=${byId('deepseek/deepseek-flash')?.status}`);
    check('local models are interface_only with reason + capabilities', byId('local/qwen2.5-0.5b-instruct')?.status === 'interface_only' && typeof byId('local/qwen2.5-0.5b-instruct')?.reason === 'string' && byId('local/qwen2.5-0.5b-instruct')?.provider === 'local-wgpu' && isObj(byId('local/qwen2.5-0.5b-instruct')?.capabilities), `local=${byId('local/qwen2.5-0.5b-instruct')?.status}`);
    check('model capabilities carry streaming/tools flags', byId('mock')?.capabilities?.tools === true && byId('mock')?.capabilities?.streaming === true && byId('local/qwen2.5-0.5b-instruct')?.capabilities?.tools === false);

    r = await request('POST', '/api/model', { id: 'deepseek/deepseek-flash' });
    check('POST /api/model not_configured -> 409 E_MODEL_NOT_READY', r.status === 409 && r.json?.code === 'E_MODEL_NOT_READY' && r.json?.status === 'not_configured' && typeof r.json?.reason === 'string' && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);
    r = await request('POST', '/api/model', { id: 'local/qwen2.5-0.5b-instruct' });
    check('POST /api/model interface_only -> 409 E_MODEL_NOT_READY', r.status === 409 && r.json?.code === 'E_MODEL_NOT_READY' && r.json?.status === 'interface_only', `status=${r.status} code=${r.json?.code}`);
    r = await request('POST', '/api/model', { id: 'nope/nope' });
    check('POST /api/model unknown -> 404 E_MODEL_NOT_FOUND', r.status === 404 && r.json?.code === 'E_MODEL_NOT_FOUND', `status=${r.status} code=${r.json?.code}`);
    r = await request('POST', '/api/model', {});
    check('POST /api/model missing id -> 400', r.status === 400 && typeof r.json?.error === 'string', `status=${r.status}`);
    r = await request('POST', '/api/model', { id: 'mock' });
    check('POST /api/model mock -> 200 same shape as /api/models', r.status === 200 && r.json?.current?.id === 'mock' && Array.isArray(r.json?.models));
    let afterModel = await getJson('/api/state');
    let sceneAfterModel = await getJson('/api/scene');
    check('model switch failed attempts left scene/revision/generation untouched', afterModel.revision === 0 && afterModel.generation === 0 && sceneAfterModel.revision === 0 && sceneAfterModel.generation === 0, `rev=${afterModel.revision} gen=${afterModel.generation}`);

    // ── C. usage starts at zero ────────────────────────────────────────────
    let usage = await getJson('/api/usage');
    check('GET /api/usage has six contract counters at 0', ['requests', 'attempts', 'prompt_tokens', 'completion_tokens', 'reasoning_tokens', 'cached_tokens'].every((k) => usage?.[k] === 0), JSON.stringify(usage));

    // ── D. prompt: plan + tool_call, no state mutation ─────────────────────
    const promptText = '把主光调暖一点，地面也跟着偏暖；把红方块改名为 Ember Cube。';
    const logCountAtPrompt = (await getJson('/api/state')).log.length;
    r = await request('POST', '/api/prompt', { text: promptText });
    const prompt = r.json;
    check('POST /api/prompt -> 200', r.status === 200, `status=${r.status}`);
    check('prompt returns plan[] with 4 steps', Array.isArray(prompt?.plan) && prompt.plan.length === 4, `steps=${prompt?.plan?.length}`);
    check('prompt preserves UTF-8 text', prompt.plan.some((step) => step.includes('把主光调暖')), '');
    check('prompt requires_review=true', prompt.requires_review === true);
    check('tool_call is apply with 3 ops + expected_revision=0 + expected_generation=0 + dry_run=false', prompt.tool_call?.name === 'apply' && prompt.tool_call.arguments.batch.ops.length === 3 && prompt.tool_call.arguments.batch.expected_revision === 0 && prompt.tool_call.arguments.batch.expected_generation === 0 && prompt.tool_call.arguments.batch.dry_run === false, '');
    check('prompt plan mentions revision+generation guards and dry-run 预检', prompt.plan.some((step) => step.includes('dry-run 预检通过')) && prompt.plan.some((step) => step.includes('expected_revision=0')) && prompt.plan.some((step) => step.includes('expected_generation=0')), '');
    check('prompt preview diff present', prompt.preview?.diff?.changed_entities?.includes('sun') && prompt.preview.diff.changed_entities.includes('hero_cube') && prompt.preview.diff.changed_materials.includes('ground'), `changed=${prompt.preview?.diff?.changed_entities?.join(',')}`);
    state = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check('prompt did NOT mutate state (revision/generation/log/undo)', state.revision === 0 && state.generation === 0 && state.log.length === logCountAtPrompt && state.can_undo === false && scene.revision === 0 && scene.generation === 0, `rev=${state.revision} gen=${state.generation} logs=${state.log.length}/${logCountAtPrompt}`);
    usage = await getJson('/api/usage');
    check('prompt increments usage requests/attempts, tokens stay 0', usage.requests === 1 && usage.attempts === 1 && usage.prompt_tokens === 0 && usage.completion_tokens === 0, JSON.stringify(usage));
    state = await getJson('/api/state');
    check('state.usage mirrors /api/usage after prompt', JSON.stringify(state.usage) === JSON.stringify(usage), JSON.stringify(state.usage));

    // ── E. apply prompt batch (batch form, no expected_generation) ─────────
    r = await request('POST', '/api/apply', { batch: prompt.tool_call.arguments.batch, prompt: promptText });
    let applied = r.json;
    check('POST /api/apply (batch) -> 200, rev 0 -> 1, gen 0 -> 1', r.status === 200 && applied.revision === 1 && applied.generation === 1 && applied.outcome?.revision_before === 0 && applied.outcome?.revision_after === 1 && applied.outcome?.generation_before === 0 && applied.outcome?.generation_after === 1, `rev=${applied?.revision} gen=${applied?.generation}`);
    check('apply outcome has image_diff key (null in mock) + diff + applied_ops', 'image_diff' in (applied.outcome ?? {}) && applied.outcome.image_diff === null && applied.outcome.applied_ops === 3 && applied.outcome.diff.changed_entities.includes('hero_cube') && applied.outcome.diff.changed_materials.includes('ground'), `image_diff=${JSON.stringify(applied.outcome?.image_diff)}`);
    check('apply mutates scene (light color/intensity)', applied.scene_summary.light.color[1] === 0.62 && applied.scene_summary.light.intensity === 12000, `light=${applied.scene_summary.light.color.join(',')}@${applied.scene_summary.light.intensity}`);
    check('apply records audit log + can_undo, can_redo false', applied.can_undo === true && applied.can_redo === false && applied.undo_depth === 1 && applied.log.at(-1)?.event === 'apply' && applied.log.at(-1)?.revision === 1 && applied.log.at(-1)?.generation === 1);
    scene = await getJson('/api/scene');
    check('GET /api/scene reflects applied edit (name/light/history)', scene.revision === 1 && scene.generation === 1 && scene.scene.entities.hero_cube.name === 'Ember Cube' && scene.scene.entities.sun.light.intensity === 12000 && scene.history.can_undo === true && scene.history.can_redo === false, `rev=${scene.revision} gen=${scene.generation}`);

    // stale CAS: revision first, then generation
    r = await request('POST', '/api/apply', { ops: [{ op: 'rename', id: 'hero_cube', name: 'Nope' }], expected_revision: 0, expected_generation: 1 });
    check('stale expected_revision -> 409 C_REVISION (+ current_*)', r.status === 409 && r.json?.code === 'C_REVISION' && r.json?.current_revision === 1 && r.json?.current_generation === 1 && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);
    r = await request('POST', '/api/apply', { ops: [{ op: 'rename', id: 'hero_cube', name: 'Nope' }], expected_revision: 1, expected_generation: 0 });
    check('stale expected_generation -> 409 C_GENERATION (+ current_*)', r.status === 409 && r.json?.code === 'C_GENERATION' && r.json?.current_revision === 1 && r.json?.current_generation === 1, `status=${r.status} code=${r.json?.code}`);
    state = await getJson('/api/state');
    check('CAS failures leave state untouched (rev 1 / gen 1 / log unchanged)', state.revision === 1 && state.generation === 1 && state.log.at(-1)?.event === 'apply', `rev=${state.revision} gen=${state.generation}`);

    // ── F. direct edits with expected_revision + expected_generation ───────
    let rev = 1;
    let gen = 1;
    const track = (payload) => {
      if (payload && Number.isSafeInteger(payload.revision)) rev = payload.revision;
      if (payload && Number.isSafeInteger(payload.generation)) gen = payload.generation;
    };
    const applyOk = async (ops, extra = {}) => {
      const res = await request('POST', '/api/apply', {
        ops,
        expected_revision: rev,
        expected_generation: gen,
        ...extra,
      });
      if (res.status === 200) track(res.json);
      return res;
    };

    r = await applyOk([{ op: 'set_transform', id: 'hero_cube', translation: [0.5, 0.75, 0] }]);
    check('direct edit: set_transform commits rev 2 / gen 2', r.status === 200 && rev === 2 && gen === 2 && r.json.outcome.diff.changed_entities.includes('hero_cube'), `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('direct edit visible in scene JSON', deepEq(scene.scene.entities.hero_cube.transform.translation, [0.5, 0.75, 0]), `translation=${JSON.stringify(scene.scene.entities.hero_cube.transform.translation)}`);

    r = await applyOk([{ op: 'set', path: 'settings.width', value: 800 }, { op: 'set', path: 'settings.height', value: 450 }]);
    check('resolution edit accepted: 800x450, rev 3 / gen 3', r.status === 200 && rev === 3 && gen === 3 && r.json.outcome.diff.settings_changed === true && r.json.scene_summary.resolution.width === 800 && r.json.scene_summary.resolution.height === 450, `rev=${rev} gen=${gen} res=${r.json?.scene_summary?.resolution?.width}x${r.json?.scene_summary?.resolution?.height}`);

    // whole-materials set (new material) + spawn + rename in one atomic batch
    const materials = scene.scene.materials ?? {};
    const nextMaterials = { ...materials, amber_metal: { base_color: [0.85, 0.55, 0.2, 1], metallic: 0.6, roughness: 0.35, emissive: [0, 0, 0] } };
    r = await applyOk([
      { op: 'set', path: 'materials', value: nextMaterials },
      {
        op: 'spawn',
        id: 'studio_cube',
        entity: {
          name: 'Studio Cube',
          tags: ['studio'],
          mesh: { primitive: 'cube', material: 'amber_metal', cast_shadow: true },
          transform: { translation: [1.2, 0.8, 0] },
        },
      },
      { op: 'rename', id: 'hero_cube', name: 'Ember Cube' },
    ]);
    check('new material + spawn + rename batch accepted: rev 4 / gen 4', r.status === 200 && rev === 4 && gen === 4 && r.json.outcome.diff.added_entities.includes('studio_cube') && r.json.outcome.diff.added_materials.includes('amber_metal'), `rev=${rev} gen=${gen} status=${r.status}`);
    scene = await getJson('/api/scene');
    check('scene contains spawned entity + new material + material ref', scene.scene.entities.studio_cube?.mesh?.material === 'amber_metal' && scene.scene.materials.amber_metal?.metallic === 0.6 && scene.scene.entities.hero_cube.name === 'Ember Cube', `cube=${scene.scene.entities.studio_cube?.name}`);

    // camera fov via set + active_camera null
    r = await applyOk([
      { op: 'set', path: 'entities.camera.camera.fov_deg', value: 60 },
      { op: 'set', path: 'settings.active_camera', value: null },
    ]);
    check('camera fov + active_camera=null accepted: rev 5 / gen 5', r.status === 200 && rev === 5 && gen === 5 && r.json.outcome.diff.changed_entities.includes('camera') && r.json.outcome.diff.settings_changed === true && r.json.scene_summary.active_camera === null, `rev=${rev} gen=${gen} active=${r.json?.scene_summary?.active_camera}`);
    scene = await getJson('/api/scene');
    check('camera fov + active_camera reflected in scene', scene.scene.entities.camera.camera.fov_deg === 60 && (scene.scene.settings.active_camera === null || scene.scene.settings.active_camera === undefined), `fov=${scene.scene.entities.camera.camera.fov_deg} active=${JSON.stringify(scene.scene.settings.active_camera)}`);

    r = await applyOk([{ op: 'set', path: 'settings.active_camera', value: 'camera' }]);
    check('active_camera set back to camera: rev 6 / gen 6', r.status === 200 && rev === 6 && gen === 6 && r.json.scene_summary.active_camera === 'camera', `active=${r.json?.scene_summary?.active_camera}`);

    // batch form carrying expected_generation
    r = await request('POST', '/api/apply', {
      batch: { expected_revision: 6, expected_generation: 6, dry_run: false, ops: [{ op: 'rename', id: 'studio_cube', name: 'Studio Cube 2' }] },
    });
    if (r.status === 200) track(r.json);
    check('batch form accepts expected_generation: rev 7 / gen 7', r.status === 200 && rev === 7 && gen === 7 && r.json.scene_summary.entities === 6, `rev=${rev} gen=${gen}`);

    // nested array path
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.transform.translation.1', value: 1.25 }]);
    check('set nested array path works: rev 8 / gen 8', r.status === 200 && rev === 8 && gen === 8);
    scene = await getJson('/api/scene');
    check('nested set updated translation[1] only', scene.scene.entities.hero_cube.transform.translation[1] === 1.25 && scene.scene.entities.hero_cube.transform.translation[0] === 0.5, `translation=${JSON.stringify(scene.scene.entities.hero_cube.transform.translation)}`);

    // ── G. undo / redo ──────────────────────────────────────────────────────
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('undo after direct edit: rev 7 / gen 9, can_redo true', r.status === 200 && rev === 7 && gen === 9 && r.json.can_redo === true && r.json.outcome?.kind === 'undo' && r.json.outcome.revision_after === 7 && r.json.log.at(-1)?.event === 'undo', `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('undo restored scene + history flags', scene.scene.entities.hero_cube.transform.translation[1] === 0.75 && scene.history.can_undo === true && scene.history.can_redo === true, `t1=${scene.scene.entities.hero_cube.transform.translation[1]}`);

    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    check('redo: rev 8 / gen 10, can_redo false, outcome.kind redo', r.status === 200 && rev === 8 && gen === 10 && r.json.can_redo === false && r.json.outcome?.kind === 'redo' && r.json.outcome.revision_after === 8 && r.json.log.at(-1)?.event === 'redo', `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('redo re-applied nested set', scene.scene.entities.hero_cube.transform.translation[1] === 1.25, `t1=${scene.scene.entities.hero_cube.transform.translation[1]}`);

    r = await request('POST', '/api/redo', {});
    check('redo with empty redo stack -> 409 C_NO_REDO', r.status === 409 && r.json?.code === 'C_NO_REDO', `status=${r.status} code=${r.json?.code}`);

    // undo then apply clears redo branch
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('undo #2: rev 7 / gen 11', r.status === 200 && rev === 7 && gen === 11, `rev=${rev} gen=${gen}`);
    r = await applyOk([{ op: 'rename', id: 'studio_cube', name: 'AfterUndo' }]);
    check('apply after undo clears redo: rev 8 / gen 12, can_redo false', r.status === 200 && rev === 8 && gen === 12 && r.json.can_redo === false && r.json.redo_depth === 0, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/redo', {});
    check('redo after new apply -> 409 C_NO_REDO', r.status === 409 && r.json?.code === 'C_NO_REDO');

    // multi-level undo/redo
    r = await applyOk([{ op: 'rename', id: 'studio_cube', name: 'M1' }]);
    check('multi-apply #1: rev 9 / gen 13', r.status === 200 && rev === 9 && gen === 13, `rev=${rev} gen=${gen}`);
    r = await applyOk([{ op: 'rename', id: 'studio_cube', name: 'M2' }]);
    check('multi-apply #2: rev 10 / gen 14', r.status === 200 && rev === 10 && gen === 14, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('multi-undo #1: rev 9 / gen 15', r.status === 200 && rev === 9 && gen === 15, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('multi-undo #2: rev 8 / gen 16', r.status === 200 && rev === 8 && gen === 16, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    check('multi-redo #1: rev 9 / gen 17', r.status === 200 && rev === 9 && gen === 17, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    check('multi-redo #2: rev 10 / gen 18, can_redo false', r.status === 200 && rev === 10 && gen === 18 && r.json.can_redo === false, `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('multi undo/redo ends at M2', scene.scene.entities.studio_cube.name === 'M2', `name=${scene.scene.entities.studio_cube.name}`);

    // ── H. checkpoints & restore ───────────────────────────────────────────
    const preCpState = await getJson('/api/state');
    r = await request('POST', '/api/checkpoint', { label: 'baseline' });
    const cp1 = r.json?.checkpoint;
    check('POST /api/checkpoint {label} -> checkpoint cp-1 at rev 10 / gen 18', r.status === 200 && cp1?.id === 'cp-1' && cp1?.label === 'baseline' && cp1?.revision === 10 && cp1?.generation === 18 && r.json?.state?.revision === 10 && r.json?.state?.generation === 18, `cp=${cp1?.id} label=${cp1?.label}`);
    check('checkpoint does not change revision/generation/undo stacks', r.json.state.revision === preCpState.revision && r.json.state.generation === preCpState.generation && r.json.state.undo_depth === preCpState.undo_depth && r.json.state.redo_depth === preCpState.redo_depth, `undo=${r.json.state.undo_depth}/${preCpState.undo_depth} redo=${r.json.state.redo_depth}/${preCpState.redo_depth}`);

    r = await request('POST', '/api/checkpoint', {});
    const cp2 = r.json?.checkpoint;
    check('POST /api/checkpoint (no label) -> cp-2 with default label', r.status === 200 && cp2?.id === 'cp-2' && typeof cp2?.label === 'string' && cp2.label.length > 0 && cp2.revision === 10 && cp2.generation === 18, `label=${cp2?.label}`);
    scene = await getJson('/api/scene');
    check('GET /api/scene lists checkpoints metadata only', Array.isArray(scene.checkpoints) && scene.checkpoints.length === 2 && scene.checkpoints[0].id === 'cp-1' && scene.checkpoints[0].label === 'baseline' && !('scene' in scene.checkpoints[0]), `checkpoints=${scene.checkpoints.map((c) => c.id).join(',')}`);

    r = await applyOk([{ op: 'rename', id: 'studio_cube', name: 'Changed' }]);
    check('edit after checkpoint: rev 11 / gen 19', r.status === 200 && rev === 11 && gen === 19, `rev=${rev} gen=${gen}`);
    r = await applyOk([{ op: 'set_transform', id: 'hero_cube', translation: [9, 9, 9] }]);
    check('second edit after checkpoint: rev 12 / gen 20', r.status === 200 && rev === 12 && gen === 20, `rev=${rev} gen=${gen}`);

    r = await request('POST', '/api/restore', { id: cp1.id });
    const restored = r.json;
    if (r.status === 200) track(restored.state);
    check('POST /api/restore {id} -> 200 {state, outcome}; revision advances 12 -> 13 (never rewinds/reuses)', r.status === 200 && restored?.state?.revision === 13 && restored?.outcome?.revision_before === 12 && restored?.outcome?.revision_after === 13, `status=${r.status} rev=${restored?.state?.revision}`);
    check('restore advances generation 20 -> 21 + outcome.kind=restore + checkpoint_id', restored?.state?.generation === 21 && restored?.outcome?.kind === 'restore' && restored?.outcome?.generation_before === 20 && restored?.outcome?.generation_after === 21 && restored?.outcome?.checkpoint_id === 'cp-1', `gen=${restored?.state?.generation}`);
    check('restore diff reverts both edits + restores snapshot content', restored?.outcome?.diff?.changed_entities?.includes('studio_cube') && restored?.outcome.diff.changed_entities.includes('hero_cube') && restored?.state?.scene_summary?.entities === 6, `changed=${restored?.outcome?.diff?.changed_entities?.join(',')}`);
    scene = await getJson('/api/scene');
    check('restored scene content equals checkpoint snapshot', scene.scene.entities.studio_cube.name === 'M2' && deepEq(scene.scene.entities.hero_cube.transform.translation, [0.5, 0.75, 0]) && scene.revision === 13 && scene.generation === 21, `name=${scene.scene.entities.studio_cube.name} rev=${scene.revision} gen=${scene.generation}`);
    check('restore is undoable and clears redo branch', scene.history.can_undo === true && scene.history.can_redo === false && restored.state.redo_depth === 0 && scene.checkpoints.length === 2, `canUndo=${scene.history.can_undo} canRedo=${scene.history.can_redo}`);
    check('restore appends audit log entry', restored.state.log.at(-1)?.event === 'restore' && restored.state.log.at(-1)?.checkpoint_id === 'cp-1' && restored.state.log.at(-1)?.revision === 13, `log=${restored.state.log.at(-1)?.event}`);

    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('undo after restore returns to pre-restore content: rev 12 / gen 22, can_redo true', r.status === 200 && rev === 12 && gen === 22 && r.json.can_redo === true && r.json.scene_summary.entities === 6, `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('undo after restore restored pre-restore edits', scene.scene.entities.studio_cube.name === 'Changed' && deepEq(scene.scene.entities.hero_cube.transform.translation, [9, 9, 9]), `name=${scene.scene.entities.studio_cube.name}`);
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    check('redo after undo-restore re-applies checkpoint: rev 13 / gen 23', r.status === 200 && rev === 13 && gen === 23 && r.json.can_redo === false, `rev=${rev} gen=${gen}`);
    scene = await getJson('/api/scene');
    check('redo restored checkpoint content again (M2 / translation .75)', scene.scene.entities.studio_cube.name === 'M2' && scene.scene.entities.hero_cube.transform.translation[1] === 0.75, `name=${scene.scene.entities.studio_cube.name}`);

    const beforeUnknownRestore = await getJson('/api/state');
    r = await request('POST', '/api/restore', { id: 'cp-999' });
    check('restore unknown id -> 404 E_CHECKPOINT_NOT_FOUND, state unchanged', r.status === 404 && r.json?.code === 'E_CHECKPOINT_NOT_FOUND' && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);
    state = await getJson('/api/state');
    check('unknown checkpoint restore left state untouched', state.revision === beforeUnknownRestore.revision && state.generation === beforeUnknownRestore.generation && state.log.length === beforeUnknownRestore.log.length, `rev=${state.revision}/${beforeUnknownRestore.revision} gen=${state.generation}/${beforeUnknownRestore.generation} logs=${state.log.length}/${beforeUnknownRestore.log.length}`);

    r = await request('POST', '/api/restore', {});
    check('restore missing id -> 400', r.status === 400 && typeof r.json?.error === 'string', `status=${r.status}`);
    r = await request('POST', '/api/restore', { id: 7 });
    check('restore non-string id -> 400', r.status === 400, `status=${r.status}`);
    r = await request('POST', '/api/restore', { id: 'cp-1', extra: 1 });
    check('restore unknown field -> 400', r.status === 400, `status=${r.status}`);
    r = await request('POST', '/api/checkpoint', { label: 123 });
    check('checkpoint non-string label -> 400', r.status === 400, `status=${r.status}`);
    r = await request('POST', '/api/checkpoint', { label: 'x'.repeat(81) });
    check('checkpoint label > 80 chars -> 400', r.status === 400, `status=${r.status}`);
    r = await request('POST', '/api/checkpoint', { nope: 1 });
    check('checkpoint unknown field -> 400', r.status === 400, `status=${r.status}`);

    // FIFO capacity 64
    for (let i = 0; i < 63; i += 1) {
      const bulk = await request('POST', '/api/checkpoint', { label: `bulk ${i + 1}` });
      if (bulk.status !== 200) {
        check('bulk checkpoint creation failed', false, `i=${i} status=${bulk.status}`);
        break;
      }
    }
    scene = await getJson('/api/scene');
    const cpIds = scene.checkpoints.map((c) => c.id);
    check('checkpoint capacity is 64 FIFO (oldest dropped, newest kept)', scene.checkpoints.length === 64 && cpIds[0] === 'cp-2' && cpIds[63] === 'cp-65' && !cpIds.includes('cp-1'), `len=${scene.checkpoints.length} first=${cpIds[0]} last=${cpIds[63]}`);
    state = await getJson('/api/state');
    check('bulk checkpoints did not advance revision/generation', state.revision === 13 && state.generation === 23, `rev=${state.revision} gen=${state.generation}`);

    // ── I. atomic rollback & validation on direct edits ────────────────────
    const beforeAtomic = await getJson('/api/state');
    const beforeScene = await request('GET', '/api/scene');
    r = await request('POST', '/api/apply', {
      expected_revision: 13,
      expected_generation: 23,
      ops: [
        { op: 'rename', id: 'studio_cube', name: 'ShouldNotStick' },
        { op: 'set_light', id: 'ghost', color: [1, 1, 1] },
      ],
    });
    const afterAtomic = await getJson('/api/state');
    const afterAtomicScene = await request('GET', '/api/scene');
    check('mid-batch failure -> 422 op_index=1 + atomic rollback (rev/gen/log/undo/scene unchanged)', r.status === 422 && r.json?.op_index === 1 && afterAtomic.revision === beforeAtomic.revision && afterAtomic.generation === beforeAtomic.generation && afterAtomic.log.length === beforeAtomic.log.length && afterAtomic.undo_depth === beforeAtomic.undo_depth && afterAtomicScene.json.scene.entities.studio_cube.name === 'M2', `status=${r.status} op=${r.json?.op_index} rev=${afterAtomic.revision} gen=${afterAtomic.generation}`);
    r = await request('POST', '/api/apply', { expected_revision: 13, expected_generation: 23, ops: [{ op: 'set_material', material: 'ground', base_color: [2, 0, 0, 1] }] });
    check('scene validation failure on direct edit -> 422 C_VALIDATION + details', r.status === 422 && r.json?.code === 'C_VALIDATION' && Array.isArray(r.json?.details) && r.json.details.length >= 1, `status=${r.status} code=${r.json?.code}`);
    state = await getJson('/api/state');
    check('validation failure left state unchanged', state.revision === 13 && state.generation === 23, `rev=${state.revision} gen=${state.generation}`);

    // empty ops batch mirrors nx_commands: revision +1, empty diff, undoable
    r = await request('POST', '/api/apply', { ops: [], expected_revision: 13, expected_generation: 23 });
    if (r.status === 200) track(r.json);
    const emptyDiff = r.json?.outcome?.diff ?? {};
    check('empty ops batch allowed: rev 14 / gen 24, empty diff', r.status === 200 && rev === 14 && gen === 24 && r.json.outcome.applied_ops === 0 && ['added_entities', 'removed_entities', 'changed_entities', 'added_materials', 'removed_materials', 'changed_materials'].every((k) => (emptyDiff[k] ?? []).length === 0), `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    check('undo empty batch: rev 13 / gen 25, can_redo true', r.status === 200 && rev === 13 && gen === 25 && r.json.can_redo === true, `rev=${rev} gen=${gen}`);
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    check('redo empty batch: rev 14 / gen 26', r.status === 200 && rev === 14 && gen === 26, `rev=${rev} gen=${gen}`);

    // ── J. usage (prompt counts), model switch isolation ───────────────────
    usage = await getJson('/api/usage');
    check('usage reflects 1 prompt request / 1 attempt so far', usage.requests === 1 && usage.attempts === 1 && usage.prompt_tokens === 0 && usage.reasoning_tokens === 0, JSON.stringify(usage));
    r = await request('POST', '/api/prompt', { text: 'second prompt' });
    check('second prompt -> 200', r.status === 200);
    usage = await getJson('/api/usage');
    check('second prompt increments requests/attempts to 2', usage.requests === 2 && usage.attempts === 2, JSON.stringify(usage));
    r = await request('POST', '/api/prompt', { text: '   ' });
    check('blank prompt -> 400 (does not increment usage)', r.status === 400);
    usage = await getJson('/api/usage');
    check('failed prompt left usage at 2/2', usage.requests === 2 && usage.attempts === 2, JSON.stringify(usage));

    const beforeSwitch = await getJson('/api/state');
    const beforeSwitchScene = await getJson('/api/scene');
    r = await request('POST', '/api/model', { id: 'mock' });
    const afterSwitch = await getJson('/api/state');
    const afterSwitchScene = await getJson('/api/scene');
    check('switching to ready mock does not touch scene/revision/generation/history', r.status === 200 && afterSwitch.revision === beforeSwitch.revision && afterSwitch.generation === beforeSwitch.generation && afterSwitchScene.revision === beforeSwitchScene.revision && afterSwitchScene.generation === beforeSwitchScene.generation && afterSwitchScene.history.undo_depth === beforeSwitchScene.history.undo_depth, `rev=${afterSwitch.revision} gen=${afterSwitch.generation}`);
    check('model switch appends audit log event model', afterSwitch.log.at(-1)?.event === 'model' && afterSwitch.log.at(-1)?.model === 'mock', `log=${afterSwitch.log.at(-1)?.event}`);
    r = await request('POST', '/api/model', { id: 'deepseek/deepseek-v4-pro' });
    check('switching to not_configured deepseek rejected with structured error', r.status === 409 && r.json?.code === 'E_MODEL_NOT_READY' && r.json?.model?.id === 'deepseek/deepseek-v4-pro', `status=${r.status} code=${r.json?.code}`);
    const afterFailedSwitch = await getJson('/api/state');
    check('failed model switch left state unchanged', afterFailedSwitch.model.provider === 'mock' && afterFailedSwitch.revision === afterSwitch.revision && afterFailedSwitch.generation === afterSwitch.generation, `model=${afterFailedSwitch.model.provider}`);

    // ── K. error / routing / safety (unchanged contract) ───────────────────
    const errorCases = [
      ['prompt unknown field', 'POST', '/api/prompt', { text: 'x', extra: 1 }, 400, 'E_BAD_REQUEST'],
      ['apply ops not array', 'POST', '/api/apply', { ops: 'nope' }, 400, 'C_PARSE'],
      ['apply unknown op', 'POST', '/api/apply', { ops: [{ op: 'bogus' }] }, 400, 'C_PARSE'],
      ['apply unknown op field', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'sun', color: [1, 1, 1], nope: 1 }] }, 400, 'C_PARSE'],
      ['apply bad expected_generation type', 'POST', '/api/apply', { ops: [], expected_generation: 'x' }, 400, 'C_PARSE'],
      ['apply dry_run=true rejected', 'POST', '/api/apply', { ops: [{ op: 'rename', id: 'hero_cube', name: 'X' }], dry_run: true }, 400, 'E_DRY_RUN'],
      ['apply no-op set_light', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'sun' }] }, 422, 'C_NO_CHANGES'],
      ['apply missing entity', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'ghost', color: [1, 1, 1] }] }, 422, 'C_MISSING'],
      ['spawn invalid id', 'POST', '/api/apply', { ops: [{ op: 'spawn', id: 'bad id', entity: {} }] }, 422, 'C_ID'],
      ['set revision forbidden', 'POST', '/api/apply', { ops: [{ op: 'set', path: 'revision', value: 99 }] }, 422, 'C_FORBIDDEN_PATH'],
    ];
    for (const [name, method, pathname, body, expectedStatus, expectedCode] of errorCases) {
      r = await request(method, pathname, body);
      check(`${name} -> ${expectedStatus} ${expectedCode}`, r.status === expectedStatus && r.json?.code === expectedCode && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);
    }
    r = await request('POST', '/api/apply', { batch: { ops: [] }, ops: [], expected_revision: 0 });
    check('mixing batch + ops -> 400 E_BAD_REQUEST', r.status === 400 && r.json?.code === 'E_BAD_REQUEST', `status=${r.status} code=${r.json?.code}`);
    r = await request('POST', '/api/apply', undefined, { 'Content-Type': 'application/json' });
    check('apply empty body -> 400 C_PARSE', r.status === 400 && r.json?.code === 'C_PARSE', `status=${r.status} code=${r.json?.code}`);
    const rawBad = await fetch(`${base}/api/prompt`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"text":' });
    const rawBadJson = await rawBad.json();
    check('malformed JSON -> 400 E_BAD_JSON', rawBad.status === 400 && rawBadJson.code === 'E_BAD_JSON', `status=${rawBad.status} code=${rawBadJson.code}`);

    r = await request('GET', '/api/apply');
    check('GET /api/apply -> 405 with Allow', r.status === 405 && r.json?.code === 'E_METHOD_NOT_ALLOWED' && (r.headers.get('allow') ?? '').includes('POST'), `status=${r.status}`);
    r = await request('POST', '/api/scene', {});
    check('POST /api/scene -> 405', r.status === 405 && r.json?.code === 'E_METHOD_NOT_ALLOWED', `status=${r.status}`);
    r = await request('POST', '/api/models', {});
    check('POST /api/models -> 405', r.status === 405, `status=${r.status}`);
    r = await request('GET', '/api/model');
    check('GET /api/model -> 405', r.status === 405, `status=${r.status}`);
    r = await request('GET', '/api/checkpoint');
    check('GET /api/checkpoint -> 405', r.status === 405, `status=${r.status}`);
    r = await request('GET', '/api/restore');
    check('GET /api/restore -> 405', r.status === 405, `status=${r.status}`);
    r = await request('GET', '/api/redo');
    check('GET /api/redo -> 405', r.status === 405, `status=${r.status}`);
    r = await request('POST', '/api/runtime', {});
    check('POST /api/runtime -> 405 with Allow GET', r.status === 405 && (r.headers.get('allow') ?? '').includes('GET'), `status=${r.status}`);
    r = await request('GET', '/api/runtime/preview');
    check('GET /api/runtime/preview -> 405 with Allow POST', r.status === 405 && (r.headers.get('allow') ?? '').includes('POST'), `status=${r.status}`);
    r = await request('GET', '/api/usage');
    check('GET /api/usage -> 200 with six counters', r.status === 200 && ['requests', 'attempts', 'prompt_tokens', 'completion_tokens', 'reasoning_tokens', 'cached_tokens'].every((k) => typeof r.json?.[k] === 'number'));
    r = await request('GET', '/api/nope');
    check('unknown API -> 404 JSON', r.status === 404 && r.json?.code === 'E_NOT_FOUND', `status=${r.status}`);
    r = await request('GET', '/server.mjs');
    check('server.mjs is not served', r.status === 404, `status=${r.status}`);
    r = await request('GET', '/files/../server.mjs');
    check('path traversal is not served', r.status === 404, `status=${r.status}`);
    r = await request('GET', '/nope.txt');
    check('unknown static -> 404 JSON', r.status === 404 && typeof r.json?.error === 'string', `status=${r.status}`);

    // ── L. runtime/motion edits (P2-1): whole-object set / null + validation ─
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'runtime', value: { fps: 6, duration_s: 1.5, loop: false } },
        {
          op: 'set',
          path: 'entities.hero_cube.motion',
          value: { spin_deg_per_s: [0, 45, 0], orbit: { center: [0, 0, 0], speed_deg_per_s: 30 } },
        },
      ],
    });
    if (r.status === 200) track(r.json);
    check(
      'set runtime + entities.<id>.motion (whole objects) accepted: rev/gen+1, runtime_changed, changed hero_cube',
      r.status === 200 &&
        rev === 15 &&
        gen === 27 &&
        r.json.outcome.diff.runtime_changed === true &&
        r.json.outcome.diff.changed_entities.includes('hero_cube'),
      `status=${r.status} rev=${rev} gen=${gen} runtime_changed=${r.json?.outcome?.diff?.runtime_changed}`,
    );
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    runtime = await getJson('/api/runtime');
    check(
      'scene JSON keeps runtime + entity motion blocks after set',
      scene.scene.runtime?.fps === 6 &&
        scene.scene.runtime?.duration_s === 1.5 &&
        scene.scene.runtime?.loop === false &&
        scene.scene.entities.hero_cube.motion?.spin_deg_per_s?.[1] === 45 &&
        scene.scene.entities.hero_cube.motion?.orbit?.speed_deg_per_s === 30,
      `runtime=${JSON.stringify(scene.scene.runtime)} motion=${JSON.stringify(scene.scene.entities.hero_cube.motion)}`,
    );
    check(
      'mock /api/runtime reflects scene runtime settings but stays unavailable (no renderer)',
      runtime.available === false &&
        /Node mock/.test(runtime.reason) &&
        runtime.fps === 6 &&
        runtime.duration_s === 1.5 &&
        runtime.loop === false &&
        runtime.frame_count === 9 &&
        runtime.scene_revision === rev &&
        runtime.scene_generation === gen &&
        runtime.frames.length === 0 &&
        runtime.rendered === false &&
        runtime.dirty === false,
      `fps=${runtime.fps} dur=${runtime.duration_s} loop=${runtime.loop} frames=${runtime.frame_count} reason=${runtime.reason}`,
    );
    r = await request('POST', '/api/runtime/preview', {});
    check(
      'POST /api/runtime/preview stays 422 E_NO_RUNTIME on Node mock even with runtime+motion',
      r.status === 422 && r.json?.code === 'E_NO_RUNTIME',
      `status=${r.status} code=${r.json?.code}`,
    );
    const beforeBadRuntime = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'runtime', value: { fps: 13, duration_s: 2, loop: true } }],
    });
    check(
      'invalid runtime fps=13 -> 422 C_VALIDATION (op rollback)',
      r.status === 422 && r.json?.code === 'C_VALIDATION' && Array.isArray(r.json?.details) && r.json.details.some((d) => d.path === 'runtime.fps'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.slice(0, 1))}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.motion', value: { spin_deg_per_s: [0, 4000, 0] } }],
    });
    check(
      'invalid motion spin=4000 -> 422 C_VALIDATION (op rollback)',
      r.status === 422 && r.json?.code === 'C_VALIDATION' && Array.isArray(r.json?.details) && r.json.details.some((d) => d.path === 'entities.hero_cube.motion.spin_deg_per_s'),
      `status=${r.status} code=${r.json?.code}`,
    );
    state = await getJson('/api/state');
    check(
      'failed runtime/motion validation leaves rev/gen/log/undo untouched',
      state.revision === beforeBadRuntime.revision &&
        state.generation === beforeBadRuntime.generation &&
        state.log.length === beforeBadRuntime.log.length &&
        state.undo_depth === beforeBadRuntime.undo_depth,
      `rev=${state.revision} gen=${state.generation}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'runtime', value: null },
        { op: 'set', path: 'entities.hero_cube.motion', value: null },
      ],
    });
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'set runtime null + motion null removes both blocks (rev/gen+1) and runtime reports no runtime/motion',
      r.status === 200 &&
        rev === 16 &&
        gen === 28 &&
        !Object.hasOwn(scene.scene, 'runtime') &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'motion') &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime.fps === 8 &&
        runtime.frame_count === 16,
      `status=${r.status} rev=${rev} gen=${gen} reason=${runtime.reason}`,
    );

    // ── M. P2-2: new primitives + material pattern / unlit ───────────────────
    const newPrims = ['cylinder', 'cone', 'torus', 'capsule'];
    r = await applyOk(
      newPrims.map((prim, index) => ({
        op: 'spawn',
        id: `p2_${prim}`,
        entity: {
          name: `P2 ${prim}`,
          tags: ['studio', prim],
          mesh: { primitive: prim, material: 'steel', cast_shadow: true },
          transform: { translation: [2.2 + index * 0.6, 0.6, 0.2] },
        },
      })),
    );
    check(
      'P2-2 spawn cylinder/cone/torus/capsule accepted by mock (added_entities)',
      r.status === 200 && newPrims.every((prim) => r.json?.outcome?.diff?.added_entities?.includes(`p2_${prim}`)),
      `status=${r.status} added=${r.json?.outcome?.diff?.added_entities?.join(',')}`,
    );
    scene = await getJson('/api/scene');
    check(
      'P2-2 new primitive values stored in scene JSON',
      newPrims.every((prim) => scene.scene.entities[`p2_${prim}`]?.mesh?.primitive === prim && scene.scene.entities[`p2_${prim}`]?.mesh?.material === 'steel'),
      newPrims.map((prim) => scene.scene.entities[`p2_${prim}`]?.mesh?.primitive).join(','),
    );
    r = await applyOk([
      { op: 'set', path: 'entities.p2_capsule.mesh.primitive', value: 'torus' },
      { op: 'set', path: 'entities.p2_cone.mesh.primitive', value: 'cylinder' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 mesh.primitive switch via set accepted (capsule→torus, cone→cylinder)',
      r.status === 200 &&
        scene.scene.entities.p2_capsule.mesh.primitive === 'torus' &&
        scene.scene.entities.p2_cone.mesh.primitive === 'cylinder' &&
        r.json.outcome.diff.changed_entities.includes('p2_capsule'),
      `capsule=${scene.scene.entities.p2_capsule.mesh.primitive}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.p2_torus.mesh.primitive', value: 'pyramid' }],
    });
    check(
      'P2-2 invalid mesh.primitive "pyramid" -> 422 C_VALIDATION with path',
      r.status === 422 && r.json?.code === 'C_VALIDATION' && r.json.details?.some((d) => d.path === 'entities.p2_torus.mesh.primitive'),
      `status=${r.status} code=${r.json?.code}`,
    );
    r = await applyOk([
      {
        op: 'set',
        path: 'materials.steel.pattern',
        value: { kind: 'dots', color_a: [0.2, 0.3, 0.4, 1], color_b: [0.9, 0.8, 0.2, 1], scale: 6 },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set materials.<id>.pattern whole object accepted (dots; changed_materials steel)',
      r.status === 200 &&
        deepEq(scene.scene.materials.steel.pattern, {
          kind: 'dots',
          color_a: [0.2, 0.3, 0.4, 1],
          color_b: [0.9, 0.8, 0.2, 1],
          scale: 6,
        }) &&
        r.json.outcome.diff.changed_materials.includes('steel'),
      JSON.stringify(scene.scene.materials.steel.pattern),
    );
    r = await applyOk([
      { op: 'set', path: 'materials.steel.pattern.kind', value: 'stripes' },
      { op: 'set', path: 'materials.steel.pattern.scale', value: 7 },
      { op: 'set', path: 'materials.steel.pattern.color_a.0', value: 0.25 },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 pattern sub-paths (kind/scale/color_a.0) accepted',
      r.status === 200 &&
        scene.scene.materials.steel.pattern.kind === 'stripes' &&
        scene.scene.materials.steel.pattern.scale === 7 &&
        scene.scene.materials.steel.pattern.color_a[0] === 0.25 &&
        scene.scene.materials.steel.pattern.color_b[1] === 0.8,
      JSON.stringify(scene.scene.materials.steel.pattern),
    );
    r = await applyOk([
      {
        op: 'set_material',
        material: 'ground',
        base_color: [0.2, 0.22, 0.25, 1],
        pattern: { kind: 'grid', color_a: [0.1, 0.3, 0.32, 1], color_b: [0.7, 0.9, 0.8, 1], scale: 4 },
        unlit: true,
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set_material optional pattern + unlit accepted',
      r.status === 200 &&
        scene.scene.materials.ground.unlit === true &&
        deepEq(scene.scene.materials.ground.pattern, {
          kind: 'grid',
          color_a: [0.1, 0.3, 0.32, 1],
          color_b: [0.7, 0.9, 0.8, 1],
          scale: 4,
        }) &&
        scene.scene.materials.ground.base_color[0] === 0.2 &&
        r.json.outcome.diff.changed_materials.includes('ground'),
      JSON.stringify({ unlit: scene.scene.materials.ground.unlit, pattern: scene.scene.materials.ground.pattern }),
    );
    r = await applyOk([{ op: 'set', path: 'materials.ground.unlit', value: false }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set materials.<id>.unlit false accepted',
      r.status === 200 && scene.scene.materials.ground.unlit === false && scene.scene.materials.ground.pattern?.kind === 'grid',
      `unlit=${scene.scene.materials.ground.unlit}`,
    );
    r = await applyOk([{ op: 'set', path: 'materials.steel.pattern', value: null }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set materials.<id>.pattern null removes pattern',
      r.status === 200 && !Object.hasOwn(scene.scene.materials.steel, 'pattern'),
      JSON.stringify(scene.scene.materials.steel),
    );
    r = await applyOk([{ op: 'set', path: 'materials.steel.pattern.kind', value: 'checker' }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 pattern sub-path on absent pattern materializes defaults (checker / 8 / default colors)',
      r.status === 200 &&
        deepEq(scene.scene.materials.steel.pattern, {
          kind: 'checker',
          color_a: [0.92, 0.9, 0.82, 1],
          color_b: [0.08, 0.09, 0.12, 1],
          scale: 8,
        }),
      JSON.stringify(scene.scene.materials.steel.pattern),
    );
    r = await applyOk([{ op: 'set_material', material: 'steel', unlit: true }]);
    scene = await getJson('/api/scene');
    const unlitOnOk = r.status === 200 && scene.scene.materials.steel.unlit === true && scene.scene.materials.steel.pattern?.kind === 'checker';
    r = await applyOk([{ op: 'set_material', material: 'steel', pattern: null, unlit: false }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set_material unlit true then pattern:null/unlit:false',
      unlitOnOk && r.status === 200 && !Object.hasOwn(scene.scene.materials.steel, 'pattern') && scene.scene.materials.steel.unlit === false,
      `unlit=${scene.scene.materials.steel.unlit}`,
    );

    const beforeBadPattern = await getJson('/api/state');
    const badPatternCases = [
      ['scale 1', { op: 'set', path: 'materials.steel.pattern', value: { kind: 'checker', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 1 } }, 'materials.steel.pattern.scale'],
      ['scale 65.5', { op: 'set', path: 'materials.steel.pattern', value: { kind: 'checker', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 65.5 } }, 'materials.steel.pattern.scale'],
      ['kind zigzag', { op: 'set', path: 'materials.steel.pattern', value: { kind: 'zigzag', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 4 } }, 'materials.steel.pattern.kind'],
      ['color_a out of range', { op: 'set', path: 'materials.steel.pattern', value: { kind: 'dots', color_a: [1.2, 0, 0, 1], color_b: [0, 0, 0, 1], scale: 4 } }, 'materials.steel.pattern.color_a'],
      ['color_b short', { op: 'set', path: 'materials.steel.pattern', value: { kind: 'dots', color_a: [0, 0, 0, 1], color_b: [0, 0, 0], scale: 4 } }, 'materials.steel.pattern.color_b'],
      ['unlit not bool', { op: 'set', path: 'materials.steel.unlit', value: 'yes' }, 'materials.steel.unlit'],
      ['set_material pattern missing kind', { op: 'set_material', material: 'steel', pattern: { scale: 4 } }, 'materials.steel.pattern.kind'],
    ];
    let badPatternOk = true;
    const badPatternInfo = [];
    for (const [name, op, path] of badPatternCases) {
      const br = await request('POST', '/api/apply', { expected_revision: rev, expected_generation: gen, ops: [op] });
      const ok =
        br.status === 422 &&
        br.json?.code === 'C_VALIDATION' &&
        Array.isArray(br.json?.details) &&
        br.json.details.some((d) => d.code === 'E008' && d.path === path);
      if (!ok) {
        badPatternOk = false;
        badPatternInfo.push(`${name}:${br.status}/${br.json?.code}/${JSON.stringify(br.json?.details?.map((d) => d.path))}`);
      }
    }
    const afterBadPattern = await getJson('/api/state');
    check('P2-2 invalid pattern/unlit cases -> 422 C_VALIDATION E008 with paths (scale/kind/colors/unlit)', badPatternOk, badPatternInfo.join(' | '));
    check(
      'P2-2 failed pattern/unlit validation leaves rev/gen/log/undo untouched',
      afterBadPattern.revision === beforeBadPattern.revision &&
        afterBadPattern.generation === beforeBadPattern.generation &&
        afterBadPattern.log.length === beforeBadPattern.log.length &&
        afterBadPattern.undo_depth === beforeBadPattern.undo_depth,
      `rev=${afterBadPattern.revision} gen=${afterBadPattern.generation}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'materials.steel.unlit', value: true },
        { op: 'set', path: 'materials.steel.pattern', value: { kind: 'dots', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 99 } },
      ],
    });
    scene = await getJson('/api/scene');
    check(
      'P2-2 atomic rollback: valid unlit + invalid pattern batch → 422, no partial unlit change',
      r.status === 422 && scene.scene.materials.steel.unlit === false && !Object.hasOwn(scene.scene.materials.steel, 'pattern'),
      `unlit=${scene.scene.materials.steel.unlit} pattern=${JSON.stringify(scene.scene.materials.steel.pattern)}`,
    );

    // ── N. P2-2 property animation: animations map / animator / E012 ────────
    const waveClipInput = {
      duration_s: 2,
      tracks: [
        {
          target: 'hero_cube',
          property: 'transform.translation',
          keys: [
            { at: 0, value: [0, 1, 0], easing: 'step' },
            { at: 1, value: [0, 2, 0], easing: 'smooth' },
            { at: 2, value: [0, 1, 0], easing: 'linear' },
          ],
        },
      ],
    };
    const expectedWaveAfterWhole = {
      duration_s: 2,
      loop: true,
      tracks: [
        {
          target: 'hero_cube',
          property: 'transform.translation',
          keys: [
            { at: 0, value: [0, 1, 0], easing: 'step' },
            { at: 1, value: [0, 2, 0], easing: 'smooth' },
            { at: 2, value: [0, 1, 0] },
          ],
        },
      ],
    };
    const beforeAnimation = await getJson('/api/state');
    const beforeAnimationScene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'P2-2 pre-animation: scene has no animations/animator, runtime reports no runtime/motion/animation',
      !Object.hasOwn(beforeAnimationScene.scene, 'animations') &&
        Object.values(beforeAnimationScene.scene.entities).every((entity) => !Object.hasOwn(entity, 'animator')) &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry'),
      `animations=${JSON.stringify(beforeAnimationScene.scene.animations)} reason=${runtime.reason}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'animations.wave', value: { duration_s: 1, tracks: [] } }],
    });
    check(
      'P2-2 set animations.<new_clip> -> 422 C_PATH_NOT_FOUND (must replace whole animations map)',
      r.status === 422 &&
        r.json?.code === 'C_PATH_NOT_FOUND' &&
        r.json?.path === 'animations.wave' &&
        typeof r.json?.hint === 'string' &&
        r.json.hint.includes('animations'),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );

    // whole animations map (adds clips; `{}` clears; works when the scene had none)
    r = await applyOk([
      { op: 'set', path: 'animations', value: { wave: waveClipInput, alt: { duration_s: 1, tracks: [] } } },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 set animations whole map accepted: animations_changed, clips sorted, defaults normalized',
      r.status === 200 &&
        r.json.outcome.diff.animations_changed === true &&
        !r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        deepEq(scene.scene.animations.wave, expectedWaveAfterWhole) &&
        deepEq(scene.scene.animations.alt, { duration_s: 1, loop: true, tracks: [] }) &&
        deepEq(Object.keys(scene.scene.animations), ['alt', 'wave']) &&
        state.scene_summary.animations === 2 &&
        deepEq(state.scene_summary.animation_ids, ['alt', 'wave']) &&
        deepEq(state.scene_summary.animated_entities, []),
      `clip=${JSON.stringify(scene.scene.animations?.wave)} summary=${JSON.stringify({ animations: state.scene_summary.animations, ids: state.scene_summary.animation_ids })}`,
    );
    runtime = await getJson('/api/runtime');
    check(
      'P2-2 clips without any animator do NOT enable runtime preview (reason still missing runtime/motion/animation)',
      runtime.available === false && runtime.reason.includes('scene has no runtime, motion, animation or telemetry'),
      `reason=${runtime.reason}`,
    );

    // whole existing clip object
    r = await applyOk([
      {
        op: 'set',
        path: 'animations.wave',
        value: {
          duration_s: 3,
          loop: false,
          tracks: [
            {
              target: 'hero_cube',
              property: 'transform.scale',
              keys: [
                { at: 0, value: [1, 1, 1] },
                { at: 3, value: [2, 2, 2] },
              ],
            },
          ],
        },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set animations.<clip> whole object replaces an existing clip (animations_changed, entities untouched)',
      r.status === 200 &&
        r.json.outcome.diff.animations_changed === true &&
        r.json.outcome.diff.changed_entities.length === 0 &&
        scene.scene.animations.wave.duration_s === 3 &&
        scene.scene.animations.wave.loop === false &&
        scene.scene.animations.wave.tracks.length === 1 &&
        scene.scene.animations.wave.tracks[0].property === 'transform.scale' &&
        scene.scene.animations.wave.tracks[0].keys[1].at === 3 &&
        deepEq(scene.scene.animations.alt, { duration_s: 1, loop: true, tracks: [] }),
      JSON.stringify(scene.scene.animations?.wave),
    );

    // clip scalar + track/key sub-paths (optional easing materialized/deleted)
    r = await applyOk([
      { op: 'set', path: 'animations.wave.duration_s', value: 2.5 },
      { op: 'set', path: 'animations.wave.loop', value: true },
      { op: 'set', path: 'animations.wave.tracks.0.property', value: 'transform.rotation_euler_deg' },
      { op: 'set', path: 'animations.wave.tracks.0.keys.0.easing', value: 'smooth' },
      { op: 'set', path: 'animations.wave.tracks.0.keys.1.at', value: 2.5 },
      { op: 'set', path: 'animations.wave.tracks.0.keys.1.value.1', value: 90 },
      { op: 'set', path: 'animations.wave.tracks.0.keys.0.value', value: [0, 0, 10] },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 clip/track/key sub-paths accepted (duration_s/loop/property/keys.0.easing/keys.1.at/value/value.1)',
      r.status === 200 &&
        r.json.outcome.diff.animations_changed === true &&
        deepEq(scene.scene.animations.wave, {
          duration_s: 2.5,
          loop: true,
          tracks: [
            {
              target: 'hero_cube',
              property: 'transform.rotation_euler_deg',
              keys: [
                { at: 0, value: [0, 0, 10], easing: 'smooth' },
                { at: 2.5, value: [2, 90, 2] },
              ],
            },
          ],
        }),
      JSON.stringify(scene.scene.animations?.wave),
    );

    // whole key object (at default/easing normalized) then keys array + target
    r = await applyOk([
      { op: 'set', path: 'animations.wave.tracks.0.keys.1', value: { at: 2, value: [0, 180, 0], easing: 'step' } },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set animations.<clip>.tracks.0.keys.1 whole object accepted',
      r.status === 200 && deepEq(scene.scene.animations.wave.tracks[0].keys[1], { at: 2, value: [0, 180, 0], easing: 'step' }),
      JSON.stringify(scene.scene.animations.wave.tracks[0].keys[1]),
    );
    r = await applyOk([
      {
        op: 'set',
        path: 'animations.wave.tracks.0.keys',
        value: [
          { at: 0, value: [0, 0, 0], easing: 'linear' },
          { at: 1, value: [0, 45, 0], easing: 'step' },
          { at: 2.5, value: [0, 0, 0] },
        ],
      },
      { op: 'set', path: 'animations.wave.tracks.0.target', value: 'p2_cylinder' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set animations.wave.tracks.0.keys (whole array) + tracks.0.target accepted (linear easing omitted)',
      r.status === 200 &&
        scene.scene.animations.wave.tracks[0].target === 'p2_cylinder' &&
        deepEq(scene.scene.animations.wave.tracks[0].keys, [
          { at: 0, value: [0, 0, 0] },
          { at: 1, value: [0, 45, 0], easing: 'step' },
          { at: 2.5, value: [0, 0, 0] },
        ]),
      JSON.stringify(scene.scene.animations.wave.tracks[0]),
    );

    // whole track object then whole tracks array (two tracks on hero_cube)
    r = await applyOk([
      {
        op: 'set',
        path: 'animations.wave.tracks.0',
        value: {
          target: 'hero_cube',
          property: 'transform.translation',
          keys: [
            { at: 0, value: [0, 1, 0], easing: 'smooth' },
            { at: 2.5, value: [0, 2, 0] },
          ],
        },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set animations.wave.tracks.0 whole track object accepted',
      r.status === 200 &&
        scene.scene.animations.wave.tracks[0].target === 'hero_cube' &&
        scene.scene.animations.wave.tracks[0].property === 'transform.translation' &&
        scene.scene.animations.wave.tracks[0].keys[0].easing === 'smooth' &&
        !Object.hasOwn(scene.scene.animations.wave.tracks[0].keys[1], 'easing'),
      JSON.stringify(scene.scene.animations.wave.tracks[0]),
    );
    r = await applyOk([
      {
        op: 'set',
        path: 'animations.wave.tracks',
        value: [
          {
            target: 'hero_cube',
            property: 'transform.translation',
            keys: [
              { at: 0, value: [0, 1, 0] },
              { at: 2.5, value: [0, 2, 0] },
            ],
          },
          {
            target: 'hero_cube',
            property: 'transform.scale',
            keys: [
              { at: 0, value: [1, 1, 1] },
              { at: 2.5, value: [1.5, 1.5, 1.5] },
            ],
          },
        ],
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set animations.wave.tracks (whole array) replaces tracks; two different properties coexist',
      r.status === 200 &&
        scene.scene.animations.wave.tracks.length === 2 &&
        deepEq(
          scene.scene.animations.wave.tracks.map((track) => track.property),
          ['transform.translation', 'transform.scale'],
        ) &&
        r.json.outcome.diff.animations_changed === true,
      JSON.stringify(scene.scene.animations.wave.tracks.map((track) => track.property)),
    );

    // strict type / unknown-field errors are C_DESERIALIZE (or C_PATH_NOT_FOUND), all atomic
    const beforeAnimationTypes = await getJson('/api/state');
    const animationTypeCases = [
      ['animations = []', { op: 'set', path: 'animations', value: [] }, 'C_DESERIALIZE', 'animations'],
      ['clip = []', { op: 'set', path: 'animations', value: { wave: [] } }, 'C_DESERIALIZE', 'animations'],
      ['track = array', { op: 'set', path: 'animations', value: { wave: { duration_s: 1, tracks: [[]] } } }, 'C_DESERIALIZE', 'animations'],
      [
        'key = array',
        {
          op: 'set',
          path: 'animations',
          value: {
            wave: {
              duration_s: 1,
              tracks: [{ target: 'hero_cube', property: 'transform.translation', keys: [[]] }],
            },
          },
        },
        'C_DESERIALIZE',
        'animations',
      ],
      ['whole clip = []', { op: 'set', path: 'animations.wave', value: [] }, 'C_DESERIALIZE', 'animations.wave'],
      [
        'clip unknown field',
        { op: 'set', path: 'animations.wave', value: { duration_s: 1, tracks: [], nope: 1 } },
        'C_DESERIALIZE',
        'animations.wave',
      ],
      [
        'clip missing duration_s',
        { op: 'set', path: 'animations.wave', value: { tracks: [] } },
        'C_DESERIALIZE',
        'animations.wave',
      ],
      ['clip.loop string', { op: 'set', path: 'animations.wave.loop', value: 'yes' }, 'C_DESERIALIZE', 'animations.wave.loop'],
      [
        'unknown property string',
        { op: 'set', path: 'animations.wave.tracks.0.property', value: 'transform.color' },
        'C_DESERIALIZE',
        'animations.wave.tracks.0.property',
      ],
      [
        'unknown easing string',
        { op: 'set', path: 'animations.wave.tracks.0.keys.0.easing', value: 'bounce' },
        'C_DESERIALIZE',
        'animations.wave.tracks.0.keys.0.easing',
      ],
      [
        'keys.0.at string',
        { op: 'set', path: 'animations.wave.tracks.0.keys.0.at', value: 'x' },
        'C_DESERIALIZE',
        'animations.wave.tracks.0.keys.0.at',
      ],
      [
        'keys.0.value short',
        { op: 'set', path: 'animations.wave.tracks.0.keys.0.value', value: [1, 2] },
        'C_DESERIALIZE',
        'animations.wave.tracks.0.keys.0.value',
      ],
      [
        'keys.0.value.1 string',
        { op: 'set', path: 'animations.wave.tracks.0.keys.0.value.1', value: 'x' },
        'C_DESERIALIZE',
        'animations.wave.tracks.0.keys.0.value.1',
      ],
      ['clip unknown sub-path', { op: 'set', path: 'animations.wave.nope', value: 1 }, 'C_PATH_NOT_FOUND', 'animations.wave.nope'],
      ['animator = []', { op: 'set', path: 'entities.hero_cube.animator', value: [] }, 'C_DESERIALIZE', 'entities.hero_cube.animator'],
      [
        'animator unknown field',
        { op: 'set', path: 'entities.hero_cube.animator', value: { clip: 'wave', extra: 1 } },
        'C_DESERIALIZE',
        'entities.hero_cube.animator',
      ],
      [
        'animator missing clip',
        { op: 'set', path: 'entities.hero_cube.animator', value: { speed: 2 } },
        'C_DESERIALIZE',
        'entities.hero_cube.animator',
      ],
      [
        'animator.speed string',
        { op: 'set', path: 'entities.hero_cube.animator.speed', value: 'fast' },
        'C_DESERIALIZE',
        'entities.hero_cube.animator.speed',
      ],
      [
        'animator.loop number',
        { op: 'set', path: 'entities.hero_cube.animator.loop', value: 1 },
        'C_DESERIALIZE',
        'entities.hero_cube.animator.loop',
      ],
      [
        'animator unknown sub-path',
        { op: 'set', path: 'entities.hero_cube.animator.bogus', value: 1 },
        'C_PATH_NOT_FOUND',
        'entities.hero_cube.animator.bogus',
      ],
    ];
    let animationTypesOk = true;
    const animationTypeInfo = [];
    for (const [name, op, expectedCode, expectedPath] of animationTypeCases) {
      const tr = await request('POST', '/api/apply', { expected_revision: rev, expected_generation: gen, ops: [op] });
      const ok =
        tr.status === 422 &&
        tr.json?.code === expectedCode &&
        tr.json?.path === expectedPath &&
        tr.json?.op_index === 0;
      if (!ok) {
        animationTypesOk = false;
        animationTypeInfo.push(`${name}:${tr.status}/${tr.json?.code}/${tr.json?.path}`);
      }
    }
    const afterAnimationTypes = await getJson('/api/state');
    check(
      'P2-2 strict animation types -> 422 C_DESERIALIZE/C_PATH_NOT_FOUND with the set path (arrays, unknown fields/property/easing, wrong scalar types)',
      animationTypesOk,
      animationTypeInfo.join(' | '),
    );
    check(
      'P2-2 failed animation type validation leaves rev/gen/log/undo/scene untouched',
      afterAnimationTypes.revision === beforeAnimationTypes.revision &&
        afterAnimationTypes.generation === beforeAnimationTypes.generation &&
        afterAnimationTypes.log.length === beforeAnimationTypes.log.length &&
        afterAnimationTypes.undo_depth === beforeAnimationTypes.undo_depth &&
        (await getJson('/api/scene')).scene.animations.wave.tracks.length === 2,
      `rev=${afterAnimationTypes.revision} gen=${afterAnimationTypes.generation}`,
    );

    // E012 validation cases (deserializable, semantically invalid) all roll back
    const animationBase = () => ({
      wave: {
        duration_s: 2,
        tracks: [
          {
            target: 'hero_cube',
            property: 'transform.translation',
            keys: [
              { at: 0, value: [0, 1, 0] },
              { at: 2, value: [0, 2, 0] },
            ],
          },
        ],
      },
    });
    const animationValidationCases = [
      ['duration_s = 0', { op: 'set', path: 'animations', value: { wave: { duration_s: 0, tracks: [] } } }, 'animations.wave.duration_s'],
      [
        'duration_s = 600.5',
        { op: 'set', path: 'animations', value: { wave: { duration_s: 600.5, tracks: [] } } },
        'animations.wave.duration_s',
      ],
      [
        'invalid clip id',
        { op: 'set', path: 'animations', value: { 'bad id': { duration_s: 1, tracks: [] } } },
        'animations.bad id',
      ],
      [
        'unknown track target',
        (() => {
          const value = animationBase();
          value.wave.tracks[0].target = 'ghost';
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[0].target',
      ],
      [
        'empty keys',
        (() => {
          const value = animationBase();
          value.wave.tracks[0].keys = [];
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[0].keys',
      ],
      [
        'key.at > duration_s',
        (() => {
          const value = animationBase();
          value.wave.tracks[0].keys[1].at = 3;
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[0].keys[1].at',
      ],
      [
        'key.at not strictly increasing',
        (() => {
          const value = animationBase();
          value.wave.tracks[0].keys = [
            { at: 0, value: [0, 1, 0] },
            { at: 2, value: [0, 2, 0] },
            { at: 1, value: [0, 0, 0] },
          ];
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[0].keys[2].at',
      ],
      [
        'key.at negative',
        (() => {
          const value = animationBase();
          value.wave.tracks[0].keys[0].at = -1;
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[0].keys[0].at',
      ],
      [
        'duplicate (target, property) track',
        (() => {
          const value = animationBase();
          value.wave.tracks.push(JSON.parse(JSON.stringify(value.wave.tracks[0])));
          return { op: 'set', path: 'animations', value };
        })(),
        'animations.wave.tracks[1]',
      ],
      [
        'animator unknown clip',
        { op: 'set', path: 'entities.hero_cube.animator', value: { clip: 'missing' } },
        'entities.hero_cube.animator.clip',
      ],
      [
        'animator speed = 0',
        { op: 'set', path: 'entities.hero_cube.animator', value: { clip: 'wave', speed: 0 } },
        'entities.hero_cube.animator.speed',
      ],
      [
        'animator speed = 20.5',
        { op: 'set', path: 'entities.hero_cube.animator', value: { clip: 'wave', speed: 20.5 } },
        'entities.hero_cube.animator.speed',
      ],
    ];
    const beforeAnimationValidation = await getJson('/api/state');
    let animationValidationOk = true;
    const animationValidationInfo = [];
    for (const [name, op, expectedPath] of animationValidationCases) {
      const vr = await request('POST', '/api/apply', { expected_revision: rev, expected_generation: gen, ops: [op] });
      const detailOk =
        Array.isArray(vr.json?.details) &&
        vr.json.details.some((detail) => detail.code === 'E012' && detail.path === expectedPath);
      if (!(vr.status === 422 && vr.json?.code === 'C_VALIDATION' && detailOk)) {
        animationValidationOk = false;
        animationValidationInfo.push(`${name}:${vr.status}/${vr.json?.code}/${JSON.stringify(vr.json?.details?.map((d) => d.path))}`);
      }
    }
    const afterAnimationValidation = await getJson('/api/state');
    check(
      'P2-2 invalid animation data -> 422 C_VALIDATION with E012 + exact paths (duration/clip id/target/keys/at/duplicate/animator clip+speed)',
      animationValidationOk,
      animationValidationInfo.join(' | '),
    );
    check(
      'P2-2 failed E012 validation leaves rev/gen/log/undo untouched',
      afterAnimationValidation.revision === beforeAnimationValidation.revision &&
        afterAnimationValidation.generation === beforeAnimationValidation.generation &&
        afterAnimationValidation.log.length === beforeAnimationValidation.log.length &&
        afterAnimationValidation.undo_depth === beforeAnimationValidation.undo_depth,
      `rev=${afterAnimationValidation.revision} gen=${afterAnimationValidation.generation}`,
    );

    // non-finite values arrive through raw JSON (`1e999` -> Infinity) and must be E012
    const rawApply = async (rawOps) => {
      const response = await fetch(`${base}/api/apply`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
        body: `{"expected_revision":${rev},"expected_generation":${gen},"ops":${rawOps}}`,
      });
      return { status: response.status, json: await response.json() };
    };
    const nonFiniteCases = [
      [
        'duration_s = Infinity',
        '[{"op":"set","path":"animations","value":{"wave":{"duration_s":1e999,"tracks":[]}}}]',
        'animations.wave.duration_s',
      ],
      [
        'key.at = Infinity',
        '[{"op":"set","path":"animations","value":{"wave":{"duration_s":1,"tracks":[{"target":"hero_cube","property":"transform.translation","keys":[{"at":1e999,"value":[0,0,0]}]}]}}}]',
        'animations.wave.tracks[0].keys[0].at',
      ],
      [
        'key.value[1] = Infinity',
        '[{"op":"set","path":"animations","value":{"wave":{"duration_s":1,"tracks":[{"target":"hero_cube","property":"transform.translation","keys":[{"at":0,"value":[0,1e999,0]}]}]}}}]',
        'animations.wave.tracks[0].keys[0].value[1]',
      ],
      [
        'animator.speed = Infinity',
        '[{"op":"set","path":"entities.hero_cube.animator","value":{"clip":"wave","speed":1e999}}]',
        'entities.hero_cube.animator.speed',
      ],
    ];
    let nonFiniteOk = true;
    const nonFiniteInfo = [];
    for (const [name, rawOps, expectedPath] of nonFiniteCases) {
      const nr = await rawApply(rawOps);
      const ok =
        nr.status === 422 &&
        nr.json?.code === 'C_VALIDATION' &&
        Array.isArray(nr.json?.details) &&
        nr.json.details.some((detail) => detail.code === 'E012' && detail.path === expectedPath);
      if (!ok) {
        nonFiniteOk = false;
        nonFiniteInfo.push(`${name}:${nr.status}/${nr.json?.code}/${JSON.stringify(nr.json?.details?.map((d) => d.path))}`);
      }
    }
    check(
      'P2-2 non-finite animation numbers (raw JSON 1e999) -> 422 E012 on duration/key.at/key.value/animator.speed',
      nonFiniteOk,
      nonFiniteInfo.join(' | '),
    );

    // animator object -> runtime availability; sub-paths; null; default materialization
    const beforeAnimator = await getJson('/api/state');
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.animator', value: { clip: 'wave' } }]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    runtime = await getJson('/api/runtime');
    check(
      'P2-2 set entities.<id>.animator whole object accepted; defaults speed=1/loop=true; changed_entities hero_cube; animations_changed false',
      r.status === 200 &&
        deepEq(scene.scene.entities.hero_cube.animator, { clip: 'wave', speed: 1, loop: true }) &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        r.json.outcome.diff.animations_changed === false &&
        deepEq(state.scene_summary.animated_entities, ['hero_cube']) &&
        state.scene_summary.animations === 2,
      `animator=${JSON.stringify(scene.scene.entities.hero_cube.animator)} changed=${r.json?.outcome?.diff?.changed_entities}`,
    );
    check(
      'P2-2 animator-only scene makes runtime available-by-support: reason mentions runtime/motion/animation (still available:false on mock), defaults 8fps/2s/16',
      runtime.available === false &&
        /Node mock/.test(runtime.reason) &&
        /runtime\/motion\/animation/.test(runtime.reason) &&
        !/no runtime, motion, animation/.test(runtime.reason) &&
        runtime.fps === 8 &&
        runtime.duration_s === 2 &&
        runtime.loop === true &&
        runtime.frame_count === 16 &&
        runtime.scene_revision === rev &&
        runtime.scene_generation === gen &&
        runtime.frames.length === 0 &&
        runtime.rendered === false &&
        runtime.dirty === false,
      `reason=${runtime.reason} fps=${runtime.fps} frames=${runtime.frame_count} rev=${runtime.scene_revision}`,
    );
    r = await request('POST', '/api/runtime/preview', {});
    check(
      'P2-2 animator-only scene preview -> 422 E_NO_RUNTIME with renderer reason (no longer missing runtime/motion/animation)',
      r.status === 422 &&
        r.json?.code === 'E_NO_RUNTIME' &&
        r.json?.available === false &&
        r.json?.reason === 'Node mock has no runtime renderer' &&
        typeof r.json?.error === 'string' &&
        r.json.error.includes('Node mock'),
      `status=${r.status} reason=${r.json?.reason}`,
    );
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.animator.speed', value: 2 },
      { op: 'set', path: 'entities.hero_cube.animator.loop', value: false },
      { op: 'set', path: 'entities.hero_cube.animator.clip', value: 'alt' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 animator sub-paths clip/speed/loop accepted (wave→alt, speed 2, loop false)',
      r.status === 200 &&
        deepEq(scene.scene.entities.hero_cube.animator, { clip: 'alt', speed: 2, loop: false }) &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        r.json.outcome.diff.animations_changed === false,
      JSON.stringify(scene.scene.entities.hero_cube.animator),
    );
    const beforeBadAnimator = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.animator.speed', value: 0 }],
    });
    check(
      'P2-2 animator.speed sub-path 0 -> 422 C_VALIDATION E012 on entities.hero_cube.animator.speed',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E012' && detail.path === 'entities.hero_cube.animator.speed'),
      `status=${r.status} code=${r.json?.code}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.animator.clip', value: 'missing' }],
    });
    check(
      'P2-2 animator.clip sub-path unknown clip -> 422 C_VALIDATION E012 on entities.hero_cube.animator.clip',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E012' && detail.path === 'entities.hero_cube.animator.clip'),
      `status=${r.status} code=${r.json?.code}`,
    );
    state = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 invalid animator sub-paths roll back (animator unchanged, rev/gen/log/undo untouched)',
      state.revision === beforeBadAnimator.revision &&
        state.generation === beforeBadAnimator.generation &&
        state.log.length === beforeBadAnimator.log.length &&
        state.undo_depth === beforeBadAnimator.undo_depth &&
        deepEq(scene.scene.entities.hero_cube.animator, { clip: 'alt', speed: 2, loop: false }),
      `animator=${JSON.stringify(scene.scene.entities.hero_cube.animator)}`,
    );
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.animator', value: null }]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'P2-2 set entities.<id>.animator = null removes animator; changed_entities hero_cube; runtime back to missing runtime/motion/animation',
      r.status === 200 &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'animator') &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime.frame_count === 16,
      `reason=${runtime.reason}`,
    );
    // Sub-path on an absent animator materializes Animator::default() (clip "") first.
    const beforeDefaultAnimator = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.animator.speed', value: 2 }],
    });
    state = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 animator.speed sub-path on absent animator materializes default clip "" -> 422 E012 on animator.clip, no animator persists',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E012' && detail.path === 'entities.hero_cube.animator.clip') &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'animator') &&
        state.revision === beforeDefaultAnimator.revision &&
        state.generation === beforeDefaultAnimator.generation,
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => d.path))}`,
    );
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.animator.speed', value: 1.5 },
      { op: 'set', path: 'entities.hero_cube.animator.loop', value: false },
      { op: 'set', path: 'entities.hero_cube.animator.clip', value: 'wave' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 animator sub-paths materialize defaults then apply clip/speed/loop in one batch (clip:wave, speed:1.5, loop:false)',
      r.status === 200 &&
        deepEq(scene.scene.entities.hero_cube.animator, { clip: 'wave', speed: 1.5, loop: false }),
      JSON.stringify(scene.scene.entities.hero_cube.animator),
    );

    // clear animations: animator must be removed first (dangling clip fails E012)
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'animations', value: {} }],
    });
    check(
      'P2-2 clearing animations while animator still references a clip -> 422 E012 animator.clip (atomic)',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E012' && detail.path === 'entities.hero_cube.animator.clip'),
      `status=${r.status} code=${r.json?.code}`,
    );
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.animator', value: null },
      { op: 'set', path: 'animations', value: {} },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    runtime = await getJson('/api/runtime');
    check(
      'P2-2 set animations = {} clears the map after animator removal (omitted key, animations_changed, hero_cube changed)',
      r.status === 200 &&
        !Object.hasOwn(scene.scene, 'animations') &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'animator') &&
        r.json.outcome.diff.animations_changed === true &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        state.scene_summary.animations === 0 &&
        deepEq(state.scene_summary.animation_ids, []) &&
        deepEq(state.scene_summary.animated_entities, []) &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry'),
      `summary=${JSON.stringify({ animations: state.scene_summary.animations, ids: state.scene_summary.animation_ids, animated: state.scene_summary.animated_entities })} reason=${runtime.reason}`,
    );

    // ── O. P2-2 model assets: Entity.model schema / set / E013 / E004 ────────
    const modelPath = 'assets/models/nx/pump_station.glb';
    state = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 pre-model: no entity has model; summary models=0 and model_entities=[]',
      Object.values(scene.scene.entities).every((entity) => !Object.hasOwn(entity, 'model')) &&
        state.scene_summary.models === 0 &&
        deepEq(state.scene_summary.model_entities, []),
      `models=${state.scene_summary.models} ids=${JSON.stringify(state.scene_summary.model_entities)}`,
    );

    // Whole model object: material kept, cast_shadow=true omitted like serde.
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, material: 'steel', cast_shadow: true } },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 set entities.<id>.model whole object accepted: material kept, cast_shadow=true omitted; changed_entities + summary models',
      r.status === 200 &&
        deepEq(scene.scene.entities.hero_cube.model, { path: modelPath, material: 'steel' }) &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        state.scene_summary.models === 1 &&
        deepEq(state.scene_summary.model_entities, ['hero_cube']),
      `model=${JSON.stringify(scene.scene.entities.hero_cube?.model)} summary=${JSON.stringify({ models: state.scene_summary.models, ids: state.scene_summary.model_entities })}`,
    );

    // undo/redo round-trips the model field (scene diff/history already covers entities).
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 undo removes the model field and summary count',
      r.status === 200 &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'model') &&
        state.scene_summary.models === 0 &&
        deepEq(state.scene_summary.model_entities, []),
      `has=${Object.hasOwn(scene.scene.entities.hero_cube, 'model')} models=${state.scene_summary.models}`,
    );
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    check(
      'P2-2 redo restores the whole model object',
      r.status === 200 && deepEq(scene.scene.entities.hero_cube.model, { path: modelPath, material: 'steel' }),
      JSON.stringify(scene.scene.entities.hero_cube?.model),
    );

    // Sub-paths: material null clears, cast_shadow false stored / true omitted.
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.model.material', value: null },
      { op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: false },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model sub-paths: material=null clears the override, cast_shadow=false is stored',
      r.status === 200 &&
        deepEq(scene.scene.entities.hero_cube.model, { path: modelPath, cast_shadow: false }) &&
        r.json.outcome.diff.changed_entities.includes('hero_cube'),
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: true }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model sub-path cast_shadow=true returns to the omitted default',
      r.status === 200 && deepEq(scene.scene.entities.hero_cube.model, { path: modelPath }),
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model.material', value: 'amber_metal' }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model material sub-path accepts an existing scene material (amber_metal)',
      r.status === 200 && deepEq(scene.scene.entities.hero_cube.model, { path: modelPath, material: 'amber_metal' }),
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, material: null } }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 whole model object with material=null normalizes to an omitted material (Option None)',
      r.status === 200 && deepEq(scene.scene.entities.hero_cube.model, { path: modelPath }),
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );

    // Whole-object null removes the model (key omitted from JSON).
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model', value: null }]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 set entities.<id>.model = null removes the model (key omitted, changed_entities, summary models=0)',
      r.status === 200 &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'model') &&
        r.json.outcome.diff.changed_entities.includes('hero_cube') &&
        state.scene_summary.models === 0 &&
        deepEq(state.scene_summary.model_entities, []),
      `has=${Object.hasOwn(scene.scene.entities.hero_cube, 'model')} models=${state.scene_summary.models}`,
    );

    // E013 path acceptance/rejection matrix (mirrors nx_scene::is_valid_model_path).
    const invalidModelPaths = [
      ['empty', ''],
      ['missing assets/ prefix', 'models/nx/pump_station.glb'],
      ['leading slash', '/assets/models/nx/pump_station.glb'],
      ['drive/colon', 'C:/assets/models/nx/pump_station.glb'],
      ['colon in name', 'assets/models/nx/a:b.glb'],
      ['backslash', 'assets\\models\\nx\\pump_station.glb'],
      ['dot segment', 'assets/models/./pump_station.glb'],
      ['dotdot segment', 'assets/models/../pump_station.glb'],
      ['empty segment', 'assets//models/pump_station.glb'],
      ['wrong extension', 'assets/models/nx/pump_station.obj'],
      ['backup suffix extension', 'assets/models/nx/pump_station.glb.bak'],
      ['over 240 bytes (ascii)', `assets/${'a'.repeat(233)}.glb`],
      ['over 240 bytes (utf8)', `assets/${'模'.repeat(77)}.glb`],
    ];
    const beforeBadModelPaths = await getJson('/api/state');
    let badModelPathsOk = true;
    const badModelPathsInfo = [];
    for (const [name, badPath] of invalidModelPaths) {
      const br = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [{ op: 'set', path: 'entities.hero_cube.model', value: { path: badPath } }],
      });
      const ok =
        br.status === 422 &&
        br.json?.code === 'C_VALIDATION' &&
        Array.isArray(br.json?.details) &&
        br.json.details.some((detail) => detail.code === 'E013' && detail.path === 'entities.hero_cube.model.path');
      if (!ok) {
        badModelPathsOk = false;
        badModelPathsInfo.push(`${name}:${br.status}/${br.json?.code}/${JSON.stringify(br.json?.details?.map((d) => `${d.code}:${d.path}`))}`);
      }
    }
    check(
      'P2-2 invalid model.path -> 422 C_VALIDATION E013 at entities.<id>.model.path (prefix/slashes/colon/dot/empty segments/ext/240-byte limit)',
      badModelPathsOk,
      badModelPathsInfo.join(' | '),
    );
    const afterBadModelPaths = await getJson('/api/state');
    check(
      'P2-2 failed E013 validation leaves rev/gen/log/undo untouched and model absent',
      afterBadModelPaths.revision === beforeBadModelPaths.revision &&
        afterBadModelPaths.generation === beforeBadModelPaths.generation &&
        afterBadModelPaths.log.length === beforeBadModelPaths.log.length &&
        afterBadModelPaths.undo_depth === beforeBadModelPaths.undo_depth &&
        afterBadModelPaths.scene_summary.models === 0,
      `rev=${afterBadModelPaths.revision} gen=${afterBadModelPaths.generation} models=${afterBadModelPaths.scene_summary.models}`,
    );

    // 240-byte boundary accepted; extension matching is case-insensitive.
    const boundaryModelPath = `assets/${'a'.repeat(229)}.glb`; // 7 + 229 + 4 = 240 bytes
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model', value: { path: boundaryModelPath } }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model.path exactly 240 bytes accepted',
      r.status === 200 && scene.scene.entities.hero_cube.model?.path === boundaryModelPath,
      `bytes=${Buffer.byteLength(boundaryModelPath, 'utf8')} status=${r.status}`,
    );
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model.path', value: 'assets/models/nx/TWIN_PUMP.GLTF' }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model.path extension is case-insensitive (.GLTF accepted)',
      r.status === 200 && scene.scene.entities.hero_cube.model?.path === 'assets/models/nx/TWIN_PUMP.GLTF',
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );

    // E004 material reference (sub-path + whole object).
    const beforeBadModelMaterial = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model.material', value: 'ghost' }],
    });
    check(
      'P2-2 model.material unknown id -> 422 C_VALIDATION E004 at entities.<id>.model.material (sub-path)',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E004' && detail.path === 'entities.hero_cube.model.material'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, material: 'ghost' } }],
    });
    check(
      'P2-2 whole model object with unknown material -> 422 E004 at entities.<id>.model.material',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E004' && detail.path === 'entities.hero_cube.model.material'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    const afterBadModelMaterial = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed E004 validation rolls back (model/rev/gen/log/undo untouched)',
      afterBadModelMaterial.revision === beforeBadModelMaterial.revision &&
        afterBadModelMaterial.generation === beforeBadModelMaterial.generation &&
        afterBadModelMaterial.log.length === beforeBadModelMaterial.log.length &&
        afterBadModelMaterial.undo_depth === beforeBadModelMaterial.undo_depth &&
        deepEq(scene.scene.entities.hero_cube.model, { path: 'assets/models/nx/TWIN_PUMP.GLTF' }),
      `rev=${afterBadModelMaterial.revision} gen=${afterBadModelMaterial.generation} model=${JSON.stringify(scene.scene.entities.hero_cube?.model)}`,
    );

    // Strict JSON typing / unknown fields / required path -> C_DESERIALIZE via set.
    const modelDeserializeCases = [
      ['model = []', { op: 'set', path: 'entities.hero_cube.model', value: [] }, 'entities.hero_cube.model'],
      ['model = string', { op: 'set', path: 'entities.hero_cube.model', value: modelPath }, 'entities.hero_cube.model'],
      ['missing path', { op: 'set', path: 'entities.hero_cube.model', value: { material: 'steel' } }, 'entities.hero_cube.model'],
      ['unknown field', { op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, shadow: true } }, 'entities.hero_cube.model'],
      ['path wrong type', { op: 'set', path: 'entities.hero_cube.model', value: { path: 7 } }, 'entities.hero_cube.model'],
      ['material wrong type', { op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, material: 7 } }, 'entities.hero_cube.model'],
      ['cast_shadow wrong type', { op: 'set', path: 'entities.hero_cube.model', value: { path: modelPath, cast_shadow: 'yes' } }, 'entities.hero_cube.model'],
      ['sub-path path null', { op: 'set', path: 'entities.hero_cube.model.path', value: null }, 'entities.hero_cube.model.path'],
      ['sub-path material wrong type', { op: 'set', path: 'entities.hero_cube.model.material', value: 9 }, 'entities.hero_cube.model.material'],
      ['sub-path cast_shadow wrong type', { op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: 'no' }, 'entities.hero_cube.model.cast_shadow'],
    ];
    const beforeModelDeserialize = await getJson('/api/state');
    let modelDeserializeOk = true;
    const modelDeserializeInfo = [];
    for (const [name, op, expectedPath] of modelDeserializeCases) {
      const dr = await request('POST', '/api/apply', { expected_revision: rev, expected_generation: gen, ops: [op] });
      const ok = dr.status === 422 && dr.json?.code === 'C_DESERIALIZE' && dr.json?.path === expectedPath;
      if (!ok) {
        modelDeserializeOk = false;
        modelDeserializeInfo.push(`${name}:${dr.status}/${dr.json?.code}/${dr.json?.path}`);
      }
    }
    check(
      'P2-2 model strict JSON: wrong types/unknown fields/missing path -> 422 C_DESERIALIZE at the set path',
      modelDeserializeOk,
      modelDeserializeInfo.join(' | '),
    );
    const afterModelDeserialize = await getJson('/api/state');
    check(
      'P2-2 failed C_DESERIALIZE model sets leave rev/gen/log/undo/model untouched',
      afterModelDeserialize.revision === beforeModelDeserialize.revision &&
        afterModelDeserialize.generation === beforeModelDeserialize.generation &&
        afterModelDeserialize.log.length === beforeModelDeserialize.log.length &&
        afterModelDeserialize.undo_depth === beforeModelDeserialize.undo_depth,
      `rev=${afterModelDeserialize.revision} gen=${afterModelDeserialize.generation}`,
    );

    // Unknown model sub-path / unknown entity -> C_PATH_NOT_FOUND.
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model.shadow', value: true }],
    });
    check(
      'P2-2 unknown model sub-path -> 422 C_PATH_NOT_FOUND',
      r.status === 422 && r.json?.code === 'C_PATH_NOT_FOUND' && r.json?.path === 'entities.hero_cube.model.shadow',
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.no_such_entity.model', value: { path: modelPath } }],
    });
    check(
      'P2-2 set model on unknown entity -> 422 C_PATH_NOT_FOUND (set cannot create map entries)',
      r.status === 422 && r.json?.code === 'C_PATH_NOT_FOUND' && r.json?.path === 'entities.no_such_entity.model',
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );

    // Atomic rollback + op attribution for E004 / C_DESERIALIZE / E013.
    const beforeModelAtomic = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'entities.hero_cube.model.path', value: modelPath },
        { op: 'set', path: 'entities.hero_cube.model.material', value: 'ghost' },
      ],
    });
    check(
      'P2-2 model batch E004 failure at op_index=1 rolls back atomically (earlier path edit not kept)',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        r.json.details?.some((detail) => detail.code === 'E004' && detail.path === 'entities.hero_cube.model.material'),
      `status=${r.status} code=${r.json?.code} op=${r.json?.op_index}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'entities.hero_cube.model.path', value: modelPath },
        { op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: 'yes' },
      ],
    });
    check(
      'P2-2 model batch C_DESERIALIZE failure at op_index=1 rolls back atomically',
      r.status === 422 &&
        r.json?.code === 'C_DESERIALIZE' &&
        r.json?.op_index === 1 &&
        r.json?.path === 'entities.hero_cube.model.cast_shadow',
      `status=${r.status} code=${r.json?.code} op=${r.json?.op_index} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'entities.hero_cube.model.path', value: modelPath },
        { op: 'set', path: 'entities.hero_cube.model.path', value: 'assets/models/nx/bad.obj' },
      ],
    });
    check(
      'P2-2 model batch E013 failure at op_index=1 rolls back atomically',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        r.json.details?.some((detail) => detail.code === 'E013' && detail.path === 'entities.hero_cube.model.path'),
      `status=${r.status} code=${r.json?.code} op=${r.json?.op_index}`,
    );
    const afterModelAtomic = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed model batches leave rev/gen/log/undo and the existing model untouched',
      afterModelAtomic.revision === beforeModelAtomic.revision &&
        afterModelAtomic.generation === beforeModelAtomic.generation &&
        afterModelAtomic.log.length === beforeModelAtomic.log.length &&
        afterModelAtomic.undo_depth === beforeModelAtomic.undo_depth &&
        deepEq(scene.scene.entities.hero_cube.model, { path: 'assets/models/nx/TWIN_PUMP.GLTF' }),
      `rev=${afterModelAtomic.revision} gen=${afterModelAtomic.generation} model=${JSON.stringify(scene.scene.entities.hero_cube?.model)}`,
    );

    // Sub-path on an absent model materializes ModelRenderer::default() (path "", cast_shadow true) first.
    r = await applyOk([{ op: 'set', path: 'entities.hero_cube.model', value: null }]);
    const beforeMaterialize = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model.material', value: 'steel' }],
    });
    check(
      'P2-2 model sub-path on absent model materializes default -> 422 C_VALIDATION E013 at .path',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E013' && detail.path === 'entities.hero_cube.model.path'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: false }],
    });
    check(
      'P2-2 model.cast_shadow sub-path on absent model also fails E013 at .path',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E013' && detail.path === 'entities.hero_cube.model.path'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'entities.hero_cube.model.material', value: 'ghost' }],
    });
    check(
      'P2-2 materializing absent model with unknown material reports E013 (.path) and E004 (.material) together',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E013' && detail.path === 'entities.hero_cube.model.path') &&
        r.json.details?.some((detail) => detail.code === 'E004' && detail.path === 'entities.hero_cube.model.material'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    const afterMaterialize = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed default materialization leaves no model and rev/gen/log untouched',
      afterMaterialize.revision === beforeMaterialize.revision &&
        afterMaterialize.generation === beforeMaterialize.generation &&
        afterMaterialize.log.length === beforeMaterialize.log.length &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'model'),
      `rev=${afterMaterialize.revision} gen=${afterMaterialize.generation} has=${Object.hasOwn(scene.scene.entities.hero_cube, 'model')}`,
    );
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.model.path', value: modelPath },
      { op: 'set', path: 'entities.hero_cube.model.cast_shadow', value: false },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 model sub-paths materialize defaults then apply path + cast_shadow in one batch',
      r.status === 200 && deepEq(scene.scene.entities.hero_cube.model, { path: modelPath, cast_shadow: false }),
      JSON.stringify(scene.scene.entities.hero_cube.model),
    );

    // spawn accepts entity.model through the Entity schema.
    r = await applyOk([
      {
        op: 'spawn',
        id: 'model_pump',
        entity: {
          name: 'Pump',
          mesh: { primitive: 'cube', material: 'amber_metal' },
          model: { path: modelPath, material: 'steel', cast_shadow: true },
        },
      },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 spawn entity with model accepted: material kept, cast_shadow=true omitted; summary lists both models',
      r.status === 200 &&
        r.json.outcome.diff.added_entities.includes('model_pump') &&
        deepEq(scene.scene.entities.model_pump.model, { path: modelPath, material: 'steel' }) &&
        scene.scene.entities.model_pump.mesh?.primitive === 'cube' &&
        state.scene_summary.models === 2 &&
        state.scene_summary.model_entities.includes('hero_cube') &&
        state.scene_summary.model_entities.includes('model_pump') &&
        state.scene_summary.model_entities.length === 2,
      `model=${JSON.stringify(scene.scene.entities.model_pump?.model)} summary=${JSON.stringify({ models: state.scene_summary.models, ids: state.scene_summary.model_entities })}`,
    );

    const beforeSpawnModelErrors = await getJson('/api/state');
    const badSpawnModels = [
      ['array', []],
      ['missing path', {}],
      ['path wrong type', { path: 1 }],
      ['material wrong type', { path: modelPath, material: 1 }],
      ['cast_shadow wrong type', { path: modelPath, cast_shadow: 'yes' }],
      ['unknown field', { path: modelPath, extra: true }],
    ];
    let spawnParseOk = true;
    const spawnParseInfo = [];
    for (const [name, modelValue] of badSpawnModels) {
      const spr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [{ op: 'spawn', id: 'bad_model_spawn', entity: { name: 'Bad', model: modelValue } }],
      });
      const ok = spr.status === 400 && spr.json?.code === 'C_PARSE' && spr.json?.op_index === 0;
      if (!ok) {
        spawnParseOk = false;
        spawnParseInfo.push(`${name}:${spr.status}/${spr.json?.code}/op=${spr.json?.op_index}`);
      }
    }
    check(
      'P2-2 spawn with malformed entity.model -> 400 C_PARSE at parse time (arrays/missing path/wrong types/unknown fields)',
      spawnParseOk,
      spawnParseInfo.join(' | '),
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'spawn', id: 'bad_model_spawn', entity: { name: 'Bad', model: { path: 'models/bad.glb' } } }],
    });
    check(
      'P2-2 spawn with invalid model.path -> 422 C_VALIDATION E013',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E013' && detail.path === 'entities.bad_model_spawn.model.path'),
      `status=${r.status} code=${r.json?.code}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'spawn', id: 'bad_model_spawn', entity: { name: 'Bad', model: { path: modelPath, material: 'ghost' } } }],
    });
    check(
      'P2-2 spawn with unknown model material -> 422 C_VALIDATION E004',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json.details?.some((detail) => detail.code === 'E004' && detail.path === 'entities.bad_model_spawn.model.material'),
      `status=${r.status} code=${r.json?.code}`,
    );
    const afterSpawnModelErrors = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed spawn model cases leave rev/gen/log and scene entities untouched',
      afterSpawnModelErrors.revision === beforeSpawnModelErrors.revision &&
        afterSpawnModelErrors.generation === beforeSpawnModelErrors.generation &&
        afterSpawnModelErrors.log.length === beforeSpawnModelErrors.log.length &&
        !Object.hasOwn(scene.scene.entities, 'bad_model_spawn'),
      `rev=${afterSpawnModelErrors.revision} gen=${afterSpawnModelErrors.generation}`,
    );

    // Cleanup: null removal + delete the spawned model entity.
    r = await applyOk([
      { op: 'set', path: 'entities.hero_cube.model', value: null },
      { op: 'delete', id: 'model_pump' },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 model cleanup: null removal + delete model entity; summary models=0, model_entities=[]',
      r.status === 200 &&
        !Object.hasOwn(scene.scene.entities.hero_cube, 'model') &&
        !Object.hasOwn(scene.scene.entities, 'model_pump') &&
        state.scene_summary.models === 0 &&
        deepEq(state.scene_summary.model_entities, []),
      `models=${state.scene_summary.models} ids=${JSON.stringify(state.scene_summary.model_entities)}`,
    );

    // ── P. P2-2 scene-material image textures (RFC-0011): E013/E008/set/spawn ─
    const TEXTURE_FIELDS = [
      'base_color_texture',
      'metallic_roughness_texture',
      'normal_texture',
      'occlusion_texture',
      'emissive_texture',
    ];
    const textureScreen = 'assets/textures/nx/twin_telemetry_screen.png';
    const textureBrdf = 'assets/textures/nx/twin_brdf.png';
    const textureNormal = 'assets/textures/nx/twin_normal.JPG';
    const textureAo = 'assets/textures/nx/twin_ao.jpeg';
    const textureEmissive = 'assets/textures/nx/twin_emissive.PNG';
    const textureMissing = 'assets/textures/nx/not_on_disk_but_syntactically_valid.png';

    scene = await getJson('/api/scene');
    check(
      'P2-2 texture baseline: no material carries texture fields; steel/red_metal have no pattern, ground keeps grid',
      Object.values(scene.scene.materials).every((material) => TEXTURE_FIELDS.every((field) => !Object.hasOwn(material, field))) &&
        !Object.hasOwn(scene.scene.materials.steel, 'pattern') &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'pattern') &&
        scene.scene.materials.ground?.pattern?.kind === 'grid',
      `materials=${Object.keys(scene.scene.materials).join(',')}`,
    );

    // Set all five fields on `steel` (absent before). Path validation is pure
    // data validation, so a syntactically valid path need not exist on disk.
    const textureAssignments = [
      ['base_color_texture', textureMissing],
      ['metallic_roughness_texture', textureBrdf],
      ['normal_texture', textureNormal],
      ['occlusion_texture', textureAo],
      ['emissive_texture', textureEmissive],
    ];
    r = await applyOk(
      textureAssignments.map(([field, value]) => ({ op: 'set', path: `materials.steel.${field}`, value })),
    );
    scene = await getJson('/api/scene');
    check(
      'P2-2 set all five materials.<id>.<field> paths on absent fields accepted (changed_materials steel)',
      r.status === 200 &&
        textureAssignments.every(([field, value]) => scene.scene.materials.steel?.[field] === value) &&
        r.json.outcome.diff.changed_materials.includes('steel') &&
        r.json.outcome.diff.added_materials.length === 0,
      `status=${r.status} steel=${JSON.stringify(scene.scene.materials.steel)}`,
    );
    check(
      'P2-2 texture paths are pure syntax: missing file accepted; .PNG/.JPG/.JPEG extensions case-insensitive',
      r.status === 200 &&
        scene.scene.materials.steel.base_color_texture === textureMissing &&
        scene.scene.materials.steel.normal_texture === textureNormal &&
        scene.scene.materials.steel.occlusion_texture === textureAo &&
        scene.scene.materials.steel.emissive_texture === textureEmissive,
      `base_color_texture=${scene.scene.materials.steel.base_color_texture}`,
    );

    // 240 UTF-8 bytes is the inclusive boundary.
    const boundaryTexturePath = `assets/${'t'.repeat(229)}.png`;
    check(
      'P2-2 texture boundary path is exactly 240 UTF-8 bytes',
      Buffer.byteLength(boundaryTexturePath, 'utf8') === 240,
      `bytes=${Buffer.byteLength(boundaryTexturePath, 'utf8')}`,
    );
    r = await applyOk([{ op: 'set', path: 'materials.red_metal.normal_texture', value: boundaryTexturePath }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 240-byte texture path accepted at max boundary',
      r.status === 200 && scene.scene.materials.red_metal.normal_texture === boundaryTexturePath,
      `status=${r.status}`,
    );

    // null clears an Optional<String> field (omitted from JSON again).
    r = await applyOk([{ op: 'set', path: 'materials.steel.occlusion_texture', value: null }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 set materials.<id>.<field> null clears the field (omitted), other textures kept',
      r.status === 200 &&
        !Object.hasOwn(scene.scene.materials.steel, 'occlusion_texture') &&
        scene.scene.materials.steel.base_color_texture === textureMissing &&
        scene.scene.materials.steel.emissive_texture === textureEmissive,
      JSON.stringify(scene.scene.materials.steel),
    );

    // Non-base maps are allowed alongside `pattern`; only base_color_texture conflicts.
    r = await applyOk([
      { op: 'set', path: 'materials.ground.metallic_roughness_texture', value: textureBrdf },
      { op: 'set', path: 'materials.ground.normal_texture', value: textureNormal },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 non-base textures coexist with material.pattern (ground keeps grid pattern)',
      r.status === 200 &&
        scene.scene.materials.ground.pattern?.kind === 'grid' &&
        scene.scene.materials.ground.metallic_roughness_texture === textureBrdf &&
        scene.scene.materials.ground.normal_texture === textureNormal,
      JSON.stringify(scene.scene.materials.ground),
    );

    // pattern + base_color_texture conflict, pattern edited first: E008 is
    // attributed to the base_color_texture op and everything rolls back.
    const beforeConflict = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        {
          op: 'set',
          path: 'materials.red_metal.pattern',
          value: { kind: 'checker', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 4 },
        },
        { op: 'set', path: 'materials.red_metal.base_color_texture', value: textureScreen },
      ],
    });
    scene = await getJson('/api/scene');
    check(
      'P2-2 pattern + base_color_texture conflict -> 422 C_VALIDATION E008 at materials.<id>.base_color_texture (op_index=1)',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.path === 'materials.red_metal.base_color_texture' &&
        r.json?.op_index === 1 &&
        Array.isArray(r.json?.details) &&
        r.json.details.some(
          (detail) =>
            detail.code === 'E008' &&
            detail.path === 'materials.red_metal.base_color_texture' &&
            detail.op_index === 1,
        ),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path} op=${r.json?.op_index} details=${JSON.stringify(r.json?.details)}`,
    );
    const afterConflict = await getJson('/api/state');
    check(
      'P2-2 conflict rollback: rev/gen/log/undo and materials unchanged (no pattern/base_color_texture)',
      afterConflict.revision === beforeConflict.revision &&
        afterConflict.generation === beforeConflict.generation &&
        afterConflict.log.length === beforeConflict.log.length &&
        afterConflict.undo_depth === beforeConflict.undo_depth &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'pattern') &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'base_color_texture') &&
        scene.scene.materials.red_metal.normal_texture === boundaryTexturePath,
      `rev=${afterConflict.revision}/${beforeConflict.revision} gen=${afterConflict.generation}/${beforeConflict.generation}`,
    );

    // Reverse order: base_color_texture exists, pattern edited last — same E008
    // path, attributed to the pattern op, and pattern is not stored.
    r = await applyOk([{ op: 'set', path: 'materials.red_metal.base_color_texture', value: textureScreen }]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 red_metal.base_color_texture set while no pattern accepted',
      r.status === 200 &&
        scene.scene.materials.red_metal.base_color_texture === textureScreen &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'pattern'),
      JSON.stringify(scene.scene.materials.red_metal),
    );
    const beforeReverseConflict = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        {
          op: 'set',
          path: 'materials.red_metal.pattern',
          value: { kind: 'dots', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 6 },
        },
      ],
    });
    scene = await getJson('/api/scene');
    const afterReverseConflict = await getJson('/api/state');
    check(
      'P2-2 pattern edited last still reports E008 at materials.<id>.base_color_texture (op_index=0), pattern not stored',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.path === 'materials.red_metal.base_color_texture' &&
        r.json?.op_index === 0 &&
        r.json?.details?.some(
          (detail) =>
            detail.code === 'E008' &&
            detail.path === 'materials.red_metal.base_color_texture' &&
            detail.op_index === 0,
        ) &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'pattern') &&
        scene.scene.materials.red_metal.base_color_texture === textureScreen &&
        afterReverseConflict.revision === beforeReverseConflict.revision &&
        afterReverseConflict.generation === beforeReverseConflict.generation &&
        afterReverseConflict.log.length === beforeReverseConflict.log.length,
      `status=${r.status} code=${r.json?.code} path=${r.json?.path} op=${r.json?.op_index} details=${JSON.stringify(r.json?.details)}`,
    );

    // Removing either side in the same atomic batch resolves the conflict.
    r = await applyOk([
      {
        op: 'set',
        path: 'materials.red_metal.pattern',
        value: { kind: 'stripes', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 5 },
      },
      { op: 'set', path: 'materials.red_metal.base_color_texture', value: null },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 atomic conflict resolution: add pattern + clear base_color_texture in one batch accepted',
      r.status === 200 &&
        scene.scene.materials.red_metal.pattern?.kind === 'stripes' &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'base_color_texture'),
      JSON.stringify(scene.scene.materials.red_metal),
    );
    r = await applyOk([
      { op: 'set', path: 'materials.red_metal.base_color_texture', value: textureScreen },
      { op: 'set', path: 'materials.red_metal.pattern', value: null },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 atomic conflict resolution: add base_color_texture + clear pattern in one batch accepted',
      r.status === 200 &&
        scene.scene.materials.red_metal.base_color_texture === textureScreen &&
        !Object.hasOwn(scene.scene.materials.red_metal, 'pattern'),
      JSON.stringify(scene.scene.materials.red_metal),
    );

    // Invalid path matrix: one assertion over E013 + exact field paths, one over
    // the untouched state afterwards.
    const invalidTextureCases = [
      ['no assets/ prefix', 'materials.amber_metal.occlusion_texture', 'textures/nx/a.png'],
      ['empty string', 'materials.amber_metal.occlusion_texture', ''],
      ['backslash', 'materials.amber_metal.occlusion_texture', 'assets\\textures\\a.png'],
      ['colon', 'materials.amber_metal.occlusion_texture', 'assets/textures/a:b.png'],
      ['leading slash', 'materials.amber_metal.occlusion_texture', '/assets/textures/a.png'],
      ['dot-dot traversal', 'materials.amber_metal.occlusion_texture', 'assets/../textures/a.png'],
      ['dot segment', 'materials.amber_metal.occlusion_texture', 'assets/./textures/a.png'],
      ['empty segment', 'materials.amber_metal.occlusion_texture', 'assets//textures/a.png'],
      ['unsupported .webp', 'materials.amber_metal.occlusion_texture', 'assets/textures/a.webp'],
      ['unsupported .bmp', 'materials.amber_metal.occlusion_texture', 'assets/textures/a.bmp'],
      ['extension .png.txt', 'materials.amber_metal.occlusion_texture', 'assets/textures/a.png.txt'],
      ['no extension', 'materials.amber_metal.occlusion_texture', 'assets/textures/a'],
      ['241 UTF-8 bytes', 'materials.amber_metal.occlusion_texture', `assets/${'t'.repeat(230)}.png`],
      ['multi-byte >240 bytes', 'materials.amber_metal.occlusion_texture', `assets/${'图'.repeat(78)}.png`],
      ['base_color_texture invalid (no pattern, still E013)', 'materials.amber_metal.base_color_texture', 'assets/textures/a.gif'],
    ];
    const beforeInvalidPaths = await getJson('/api/state');
    let invalidPathsOk = true;
    const invalidPathsInfo = [];
    for (const [name, path, value] of invalidTextureCases) {
      const br = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [{ op: 'set', path, value }],
      });
      const ok =
        br.status === 422 &&
        br.json?.code === 'C_VALIDATION' &&
        br.json?.path === path &&
        br.json?.op_index === 0 &&
        Array.isArray(br.json?.details) &&
        br.json.details.some((detail) => detail.code === 'E013' && detail.path === path && detail.op_index === 0);
      if (!ok) {
        invalidPathsOk = false;
        invalidPathsInfo.push(
          `${name}:${br.status}/${br.json?.code}/${br.json?.path}/${JSON.stringify(br.json?.details?.map((detail) => [detail.code, detail.path]))}`,
        );
      }
    }
    const afterInvalidPaths = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 invalid texture path matrix -> 422 C_VALIDATION E013 at materials.<id>.<field> (prefix/empty/backslash/colon/slash/traversal/segments/extension/length)',
      invalidPathsOk,
      invalidPathsInfo.join(' | '),
    );
    check(
      'P2-2 invalid paths leave rev/gen/log/scene untouched and never create the texture field',
      afterInvalidPaths.revision === beforeInvalidPaths.revision &&
        afterInvalidPaths.generation === beforeInvalidPaths.generation &&
        afterInvalidPaths.log.length === beforeInvalidPaths.log.length &&
        !Object.hasOwn(scene.scene.materials.amber_metal, 'occlusion_texture') &&
        !Object.hasOwn(scene.scene.materials.amber_metal, 'base_color_texture'),
      `rev=${afterInvalidPaths.revision} gen=${afterInvalidPaths.generation}`,
    );

    // Atomic rollback: a valid op before the invalid texture must not stick.
    const beforeTextureRollback = await getJson('/api/state');
    const beforeTextureRollbackScene = await getJson('/api/scene');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'materials.amber_metal.metallic', value: 0.42 },
        { op: 'set', path: 'materials.amber_metal.occlusion_texture', value: 'assets/../escape.png' },
      ],
    });
    const afterTextureRollback = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 invalid texture after valid metallic op -> 422 op_index=1 E013; atomic rollback of metallic/rev/gen/log',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        r.json?.details?.some(
          (detail) =>
            detail.code === 'E013' &&
            detail.path === 'materials.amber_metal.occlusion_texture' &&
            detail.op_index === 1,
        ) &&
        scene.scene.materials.amber_metal.metallic === beforeTextureRollbackScene.scene.materials.amber_metal.metallic &&
        afterTextureRollback.revision === beforeTextureRollback.revision &&
        afterTextureRollback.generation === beforeTextureRollback.generation &&
        afterTextureRollback.log.length === beforeTextureRollback.log.length,
      `status=${r.status} op=${r.json?.op_index} metallic=${scene.scene.materials.amber_metal.metallic}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'materials.steel.normal_texture', value: 'assets/textures/nx/replacement.png' },
        { op: 'set', path: 'materials.steel.base_color_texture', value: 'bad.png' },
      ],
    });
    scene = await getJson('/api/scene');
    check(
      'P2-2 valid texture + later invalid texture in one batch -> 422; earlier valid texture write rolled back',
      r.status === 422 &&
        r.json?.op_index === 1 &&
        scene.scene.materials.steel.normal_texture === textureNormal &&
        scene.scene.materials.steel.base_color_texture === textureMissing,
      `status=${r.status} normal=${scene.scene.materials.steel.normal_texture}`,
    );

    // Strict JSON typing: only string/null are valid texture values.
    const textureTypeCases = [
      ['number', { op: 'set', path: 'materials.amber_metal.normal_texture', value: 42 }, 'materials.amber_metal.normal_texture'],
      ['boolean', { op: 'set', path: 'materials.amber_metal.normal_texture', value: true }, 'materials.amber_metal.normal_texture'],
      ['array', { op: 'set', path: 'materials.amber_metal.normal_texture', value: ['assets/a.png'] }, 'materials.amber_metal.normal_texture'],
      ['object', { op: 'set', path: 'materials.amber_metal.normal_texture', value: { path: 'assets/a.png' } }, 'materials.amber_metal.normal_texture'],
      ['whole material = string', { op: 'set', path: 'materials.amber_metal', value: 'not-an-object' }, 'materials.amber_metal'],
      ['whole material = null', { op: 'set', path: 'materials.amber_metal', value: null }, 'materials.amber_metal'],
      ['whole materials = array', { op: 'set', path: 'materials', value: [] }, 'materials'],
      ['whole materials = null', { op: 'set', path: 'materials', value: null }, 'materials'],
    ];
    const beforeTextureTypes = await getJson('/api/state');
    let textureTypesOk = true;
    const textureTypesInfo = [];
    for (const [name, op, path] of textureTypeCases) {
      const br = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [op],
      });
      const ok = br.status === 422 && br.json?.code === 'C_DESERIALIZE' && br.json?.path === path && br.json?.op_index === 0;
      if (!ok) {
        textureTypesOk = false;
        textureTypesInfo.push(`${name}:${br.status}/${br.json?.code}/${br.json?.path}`);
      }
    }
    const afterTextureTypes = await getJson('/api/state');
    check(
      'P2-2 strict texture/material types -> 422 C_DESERIALIZE with exact set path',
      textureTypesOk,
      textureTypesInfo.join(' | '),
    );
    check(
      'P2-2 failed deserializations leave rev/gen/log/undo untouched',
      afterTextureTypes.revision === beforeTextureTypes.revision &&
        afterTextureTypes.generation === beforeTextureTypes.generation &&
        afterTextureTypes.log.length === beforeTextureTypes.log.length &&
        afterTextureTypes.undo_depth === beforeTextureTypes.undo_depth,
      `rev=${afterTextureTypes.revision} gen=${afterTextureTypes.generation}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        {
          op: 'set',
          path: 'materials',
          value: {
            ...scene.scene.materials,
            amber_metal: { ...scene.scene.materials.amber_metal, normal_texture: 7 },
          },
        },
      ],
    });
    check(
      'P2-2 whole materials map with non-string texture -> 422 C_DESERIALIZE at materials',
      r.status === 422 && r.json?.code === 'C_DESERIALIZE' && r.json?.path === 'materials' && r.json?.op_index === 0,
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );

    // Schema-aware path errors + set_material does not accept texture fields.
    const beforeTexturePaths = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials.ghost_texture.base_color_texture', value: textureScreen }],
    });
    check(
      'P2-2 set texture on unknown material -> 422 C_PATH_NOT_FOUND (set cannot create map entries)',
      r.status === 422 &&
        r.json?.code === 'C_PATH_NOT_FOUND' &&
        r.json?.path === 'materials.ghost_texture.base_color_texture' &&
        r.json?.op_index === 0,
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials.steel.normal_texture.deeper', value: 'x' }],
    });
    check(
      'P2-2 texture scalar deeper sub-path -> 422 C_PATH_NOT_FOUND',
      r.status === 422 && r.json?.code === 'C_PATH_NOT_FOUND' && r.json?.path === 'materials.steel.normal_texture.deeper',
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set_material', material: 'steel', base_color_texture: textureScreen }],
    });
    check(
      'P2-2 set_material does not accept texture fields -> 400 C_PARSE (textures use set)',
      r.status === 400 && r.json?.code === 'C_PARSE',
      `status=${r.status} code=${r.json?.code}`,
    );
    const afterTexturePaths = await getJson('/api/state');
    check(
      'P2-2 failed texture path operations leave rev/gen/log untouched',
      afterTexturePaths.revision === beforeTexturePaths.revision &&
        afterTexturePaths.generation === beforeTexturePaths.generation &&
        afterTexturePaths.log.length === beforeTexturePaths.log.length,
      `rev=${afterTexturePaths.revision} gen=${afterTexturePaths.generation}`,
    );

    // Whole material set: string textures kept, null texture omitted.
    scene = await getJson('/api/scene');
    r = await applyOk([
      {
        op: 'set',
        path: 'materials.amber_metal',
        value: {
          base_color: [0.85, 0.55, 0.2, 1],
          metallic: 0.6,
          roughness: 0.35,
          emissive: [0, 0, 0],
          base_color_texture: textureScreen,
          normal_texture: null,
          emissive_texture: textureEmissive,
        },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'P2-2 whole material set normalizes textures: strings kept, null omitted (base_color_texture/emissive_texture; no normal_texture key)',
      r.status === 200 &&
        scene.scene.materials.amber_metal.base_color_texture === textureScreen &&
        scene.scene.materials.amber_metal.emissive_texture === textureEmissive &&
        !Object.hasOwn(scene.scene.materials.amber_metal, 'normal_texture') &&
        r.json.outcome.diff.changed_materials.includes('amber_metal'),
      JSON.stringify(scene.scene.materials.amber_metal),
    );

    // Whole material set failure modes: E013, E008, C_DESERIALIZE — all atomic.
    const amberGood = JSON.parse(JSON.stringify(scene.scene.materials.amber_metal));
    const beforeWholeMaterialErrors = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials.amber_metal', value: { ...amberGood, base_color_texture: 'assets/../bad.png' } }],
    });
    check(
      'P2-2 whole material set with invalid texture path -> 422 E013 at materials.<id>.<field>',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.path === 'materials.amber_metal.base_color_texture' &&
        r.json?.details?.some(
          (detail) => detail.code === 'E013' && detail.path === 'materials.amber_metal.base_color_texture',
        ),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        {
          op: 'set',
          path: 'materials.amber_metal',
          value: {
            ...amberGood,
            pattern: { kind: 'checker', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 4 },
          },
        },
      ],
    });
    check(
      'P2-2 whole material set with pattern + base_color_texture -> 422 E008 at materials.<id>.base_color_texture',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.path === 'materials.amber_metal.base_color_texture' &&
        r.json?.details?.some(
          (detail) => detail.code === 'E008' && detail.path === 'materials.amber_metal.base_color_texture',
        ),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials.amber_metal', value: { ...amberGood, normal_texture: 5 } }],
    });
    check(
      'P2-2 whole material set with non-string texture -> 422 C_DESERIALIZE at materials.<id>',
      r.status === 422 && r.json?.code === 'C_DESERIALIZE' && r.json?.path === 'materials.amber_metal',
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    const afterWholeMaterialErrors = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed whole-material sets leave rev/gen/log and material untouched',
      afterWholeMaterialErrors.revision === beforeWholeMaterialErrors.revision &&
        afterWholeMaterialErrors.generation === beforeWholeMaterialErrors.generation &&
        afterWholeMaterialErrors.log.length === beforeWholeMaterialErrors.log.length &&
        deepEq(scene.scene.materials.amber_metal, amberGood) &&
        !Object.hasOwn(scene.scene.materials.amber_metal, 'pattern'),
      `rev=${afterWholeMaterialErrors.revision} gen=${afterWholeMaterialErrors.generation}`,
    );

    // Whole materials map + spawn: the new material keeps both textures, null is
    // omitted, and both mesh-material and model-material spawns validate.
    const materialsMap = { ...scene.scene.materials };
    materialsMap.sign_textured = {
      base_color: [1, 1, 1, 1],
      metallic: 0,
      roughness: 0.45,
      emissive: [1, 1, 1],
      base_color_texture: textureScreen,
      emissive_texture: textureScreen,
      occlusion_texture: null,
    };
    r = await applyOk([
      { op: 'set', path: 'materials', value: materialsMap },
      {
        op: 'spawn',
        id: 'sign_textured',
        entity: {
          name: 'Textured Sign',
          tags: ['texture'],
          mesh: { primitive: 'plane', material: 'sign_textured', cast_shadow: false },
          transform: { translation: [0, 1.2, 0] },
        },
      },
      {
        op: 'spawn',
        id: 'sign_model',
        entity: {
          name: 'Textured Model',
          model: { path: modelPath, material: 'sign_textured' },
          transform: { translation: [1.8, 0.5, 0] },
        },
      },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 whole materials map + spawn with textured material accepted (mesh + model override; new material + entities)',
      r.status === 200 &&
        r.json.outcome.diff.added_materials.includes('sign_textured') &&
        r.json.outcome.diff.added_entities.includes('sign_textured') &&
        r.json.outcome.diff.added_entities.includes('sign_model') &&
        scene.scene.materials.sign_textured.base_color_texture === textureScreen &&
        scene.scene.materials.sign_textured.emissive_texture === textureScreen &&
        !Object.hasOwn(scene.scene.materials.sign_textured, 'occlusion_texture') &&
        scene.scene.entities.sign_textured.mesh.material === 'sign_textured' &&
        scene.scene.entities.sign_model.model.material === 'sign_textured',
      `status=${r.status} material=${JSON.stringify(scene.scene.materials.sign_textured)}`,
    );
    check(
      'P2-2 spawn with textured material: summary lists new material/entity; existing textured materials preserved',
      state.scene_summary.material_ids?.includes('sign_textured') === true &&
        state.scene_summary.entity_ids?.includes('sign_textured') === true &&
        state.scene_summary.entity_ids?.includes('sign_model') === true &&
        state.scene_summary.models === 1 &&
        deepEq(state.scene_summary.model_entities, ['sign_model']) &&
        scene.scene.materials.steel.base_color_texture === textureMissing &&
        scene.scene.materials.ground.normal_texture === textureNormal,
      `summary=${JSON.stringify({ materials: state.scene_summary.material_ids, entities: state.scene_summary.entity_ids, models: state.scene_summary.model_entities })}`,
    );

    // Whole map failure modes: E013 / E008 roll back the entire map replace.
    const beforeWholeMapErrors = await getJson('/api/state');
    const beforeWholeMapScene = await getJson('/api/scene');
    const mapWithBadTexture = {
      ...beforeWholeMapScene.scene.materials,
      sign_textured: { ...beforeWholeMapScene.scene.materials.sign_textured, base_color_texture: 'assets/../bad.png' },
    };
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials', value: mapWithBadTexture }],
    });
    check(
      'P2-2 whole materials map with invalid texture -> 422 E013 at materials.sign_textured.base_color_texture',
      r.status === 422 &&
        r.json?.path === 'materials.sign_textured.base_color_texture' &&
        r.json?.details?.some(
          (detail) =>
            detail.code === 'E013' && detail.path === 'materials.sign_textured.base_color_texture',
        ),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    const mapWithConflict = {
      ...beforeWholeMapScene.scene.materials,
      sign_textured: {
        ...beforeWholeMapScene.scene.materials.sign_textured,
        pattern: { kind: 'dots', color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], scale: 8 },
      },
    };
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'materials', value: mapWithConflict }],
    });
    check(
      'P2-2 whole materials map with pattern + base_color_texture -> 422 E008 at materials.sign_textured.base_color_texture',
      r.status === 422 &&
        r.json?.path === 'materials.sign_textured.base_color_texture' &&
        r.json?.details?.some(
          (detail) =>
            detail.code === 'E008' && detail.path === 'materials.sign_textured.base_color_texture',
        ),
      `status=${r.status} code=${r.json?.code} path=${r.json?.path}`,
    );
    const afterWholeMapErrors = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'P2-2 failed whole-map sets leave rev/gen/log and textures untouched',
      afterWholeMapErrors.revision === beforeWholeMapErrors.revision &&
        afterWholeMapErrors.generation === beforeWholeMapErrors.generation &&
        afterWholeMapErrors.log.length === beforeWholeMapErrors.log.length &&
        scene.scene.materials.sign_textured.base_color_texture === textureScreen &&
        !Object.hasOwn(scene.scene.materials.sign_textured, 'pattern'),
      `rev=${afterWholeMapErrors.revision} gen=${afterWholeMapErrors.generation}`,
    );

    // Texture fields participate in undo/redo like other scene state.
    r = await applyOk([{ op: 'set', path: 'materials.sign_textured.normal_texture', value: textureNormal }]);
    scene = await getJson('/api/scene');
    const normalSetOk = r.status === 200 && scene.scene.materials.sign_textured.normal_texture === textureNormal;
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    check(
      'P2-2 undo removes a newly-set texture field (normal_texture back to absent)',
      normalSetOk &&
        r.status === 200 &&
        !Object.hasOwn(scene.scene.materials.sign_textured, 'normal_texture') &&
        r.json.outcome?.kind === 'undo',
      `status=${r.status} material=${JSON.stringify(scene.scene.materials.sign_textured)}`,
    );
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    check(
      'P2-2 redo restores the texture field after undo',
      r.status === 200 &&
        r.json.outcome?.kind === 'redo' &&
        scene.scene.materials.sign_textured.normal_texture === textureNormal,
      `status=${r.status} normal=${scene.scene.materials.sign_textured.normal_texture}`,
    );

    // Cleanup: clear every texture via null (and drop the spawned model entity);
    // patterns / other material fields stay intact for the final consistency checks.
    const textureCleanupOps = [{ op: 'delete', id: 'sign_model' }];
    for (const [id, material] of Object.entries(scene.scene.materials)) {
      for (const field of TEXTURE_FIELDS) {
        if (Object.hasOwn(material, field)) {
          textureCleanupOps.push({ op: 'set', path: `materials.${id}.${field}`, value: null });
        }
      }
    }
    r = await applyOk(textureCleanupOps);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    check(
      'P2-2 cleanup: every texture field cleared via null; ground keeps its grid pattern; sign_model removed',
      r.status === 200 &&
        Object.values(scene.scene.materials).every((material) =>
          TEXTURE_FIELDS.every((field) => !Object.hasOwn(material, field)),
        ) &&
        scene.scene.materials.ground.pattern?.kind === 'grid' &&
        !Object.hasOwn(scene.scene.entities, 'sign_model') &&
        state.scene_summary.models === 0,
      `materials=${JSON.stringify(Object.fromEntries(Object.entries(scene.scene.materials).map(([id, material]) => [id, Object.keys(material)])))}`,
    );

    // ── Q. RFC-0012 telemetry channels + material bindings (E014) ───────────
    const telemetrySamples = [
      { t: 0, v: 40 },
      { t: 0.9, v: 86 },
      { t: 1, v: 94 },
      { t: 2, v: 40 },
    ];
    const valveSamples = [
      { t: 0, v: 0 },
      { t: 0.85, v: 1 },
      { t: 1.55, v: 0 },
    ];
    const telemetryWhole = {
      bearing_temp: { unit: 'C', interpolation: 'linear', samples: telemetrySamples },
      valve_state: { unit: 'bool', interpolation: 'step', samples: valveSamples },
    };
    const bindingsWhole = {
      bearing_sensor: {
        channel: 'bearing_temp',
        target: 'material.base_color',
        material: 'red_metal',
        input: [40, 90],
        from: [0.75, 0.12, 0.08, 1],
        to: [1, 0.18, 0.06, 1],
      },
      board_alert: {
        channel: 'bearing_temp',
        target: 'material.emissive',
        material: 'ground',
        input: [40, 90],
        from: [1, 1, 1],
        to: [1, 0.15, 0.08],
      },
      valve_alert: {
        channel: 'valve_state',
        target: 'material.metallic',
        material: 'red_metal',
        input: [0, 1],
        from: [0.55],
        to: [0.95],
      },
      rough_alert: {
        channel: 'bearing_temp',
        target: 'material.roughness',
        material: 'steel',
        input: [40, 90],
        from: [0.25],
        to: [0.35],
      },
    };
    const sortedBindings = Object.fromEntries(
      Object.keys(bindingsWhole)
        .sort()
        .map((id) => [id, bindingsWhole[id]]),
    );
    const expectedTelemetryWhole = {
      bearing_temp: { unit: 'C', samples: telemetrySamples },
      valve_state: { unit: 'bool', interpolation: 'step', samples: valveSamples },
    };
    const cloneQ = (value) => JSON.parse(JSON.stringify(value));

    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 telemetry baseline: scene has no telemetry/bindings keys; runtime reason mentions telemetry',
      !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings') &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime.reason.includes('telemetry'),
      `reason=${runtime.reason}`,
    );

    // whole telemetry map on an absent top-level field
    let qRev = rev;
    let qGen = gen;
    r = await applyOk([{ op: 'set', path: 'telemetry', value: telemetryWhole }]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 set telemetry whole map accepted: telemetry_changed, bindings_changed=false, entities/materials untouched',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === false &&
        r.json.outcome.diff.changed_entities.length === 0 &&
        r.json.outcome.diff.changed_materials.length === 0,
      `status=${r.status} rev=${rev} gen=${gen} telemetry_changed=${r.json?.outcome?.diff?.telemetry_changed}`,
    );
    check(
      'RFC-0012 telemetry normalization: sorted keys, unit kept, linear interpolation omitted, step kept, samples preserved',
      deepEq(scene.scene.telemetry, expectedTelemetryWhole) &&
        !Object.hasOwn(scene.scene.telemetry.bearing_temp, 'interpolation') &&
        scene.scene.telemetry.valve_state.interpolation === 'step' &&
        deepEq(Object.keys(scene.scene.telemetry), ['bearing_temp', 'valve_state']),
      JSON.stringify(scene.scene.telemetry),
    );
    check(
      'RFC-0012 telemetry-only scene supports runtime: mock reason mentions runtime/motion/animation/telemetry (available still false)',
      runtime.available === false &&
        /Node mock/.test(runtime.reason) &&
        /runtime\/motion\/animation\/telemetry/.test(runtime.reason) &&
        !/no runtime, motion, animation/.test(runtime.reason) &&
        runtime.scene_revision === rev &&
        runtime.scene_generation === gen &&
        runtime.fps === 8 &&
        runtime.duration_s === 2 &&
        runtime.loop === true &&
        runtime.frame_count === 16 &&
        runtime.frames.length === 0 &&
        runtime.rendered === false,
      `reason=${runtime.reason}`,
    );
    r = await request('POST', '/api/runtime/preview', {});
    check(
      'RFC-0012 telemetry-only scene preview -> 422 E_NO_RUNTIME with renderer reason (not missing runtime)',
      r.status === 422 &&
        r.json?.code === 'E_NO_RUNTIME' &&
        r.json?.available === false &&
        r.json?.reason === 'Node mock has no runtime renderer',
      `status=${r.status} reason=${r.json?.reason}`,
    );

    // whole bindings map on an absent top-level field
    qRev = rev;
    qGen = gen;
    r = await applyOk([{ op: 'set', path: 'bindings', value: bindingsWhole }]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 set bindings whole map accepted: bindings_changed, telemetry_changed=false, all four targets normalized',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.bindings_changed === true &&
        r.json.outcome.diff.telemetry_changed === false &&
        deepEq(scene.scene.bindings, sortedBindings) &&
        deepEq(Object.keys(scene.scene.bindings), ['bearing_sensor', 'board_alert', 'rough_alert', 'valve_alert']) &&
        deepEq(Object.keys(scene.scene.telemetry), ['bearing_temp', 'valve_state']),
      `status=${r.status} bindings=${Object.keys(scene.scene.bindings ?? {})}`,
    );
    check(
      'RFC-0012 telemetry+bindings scene still supports runtime on mock (reason mentions telemetry)',
      runtime.available === false &&
        /runtime\/motion\/animation\/telemetry/.test(runtime.reason) &&
        runtime.scene_revision === rev,
      `reason=${runtime.reason}`,
    );

    // existing telemetry channel: whole object + all sub-paths
    qRev = rev;
    r = await applyOk([
      { op: 'set', path: 'telemetry.bearing_temp', value: { unit: 'degC', samples: [{ t: 0.25, v: 41 }, { t: 1.25, v: 95 }] } },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 set telemetry.<existing> whole channel object accepted (normalized, other channels kept)',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(scene.scene.telemetry.bearing_temp, { unit: 'degC', samples: [{ t: 0.25, v: 41 }, { t: 1.25, v: 95 }] }) &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === false &&
        Object.hasOwn(scene.scene.telemetry, 'valve_state'),
      JSON.stringify(scene.scene.telemetry.bearing_temp),
    );
    qRev = rev;
    r = await applyOk([
      { op: 'set', path: 'telemetry.bearing_temp.unit', value: 'K' },
      { op: 'set', path: 'telemetry.bearing_temp.interpolation', value: 'step' },
      { op: 'set', path: 'telemetry.bearing_temp.samples.0.t', value: 0 },
      { op: 'set', path: 'telemetry.bearing_temp.samples.0.v', value: 42 },
      { op: 'set', path: 'telemetry.bearing_temp.samples.1', value: { t: 1.5, v: 96 } },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 telemetry sub-paths .unit/.interpolation/.samples.N.t/.samples.N.v/.samples.N accepted',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(scene.scene.telemetry.bearing_temp, {
          unit: 'K',
          interpolation: 'step',
          samples: [
            { t: 0, v: 42 },
            { t: 1.5, v: 96 },
          ],
        }),
      JSON.stringify(scene.scene.telemetry.bearing_temp),
    );
    r = await applyOk([
      { op: 'set', path: 'telemetry.bearing_temp.interpolation', value: 'linear' },
      { op: 'set', path: 'telemetry.bearing_temp.unit', value: null },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 telemetry sub-paths: interpolation=linear omits the default, unit=null clears (samples kept)',
      r.status === 200 &&
        deepEq(scene.scene.telemetry.bearing_temp, {
          samples: [
            { t: 0, v: 42 },
            { t: 1.5, v: 96 },
          ],
        }) &&
        deepEq(Object.keys(scene.scene.telemetry.bearing_temp), ['samples']),
      JSON.stringify(scene.scene.telemetry.bearing_temp),
    );
    r = await applyOk([{ op: 'set', path: 'telemetry.bearing_temp.samples', value: telemetrySamples }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 set telemetry.<id>.samples whole array replaces samples',
      r.status === 200 &&
        deepEq(scene.scene.telemetry.bearing_temp.samples, telemetrySamples) &&
        r.json.outcome.diff.telemetry_changed === true,
      JSON.stringify(scene.scene.telemetry.bearing_temp.samples),
    );
    r = await applyOk([{ op: 'set', path: 'telemetry.bearing_temp.samples.2', value: { t: 1.1, v: 94 } }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 set telemetry.<id>.samples.N whole sample object accepted',
      r.status === 200 &&
        deepEq(scene.scene.telemetry.bearing_temp.samples[2], { t: 1.1, v: 94 }) &&
        scene.scene.telemetry.bearing_temp.samples[3].t === 2,
      JSON.stringify(scene.scene.telemetry.bearing_temp.samples),
    );
    r = await applyOk([{ op: 'set', path: 'telemetry', value: telemetryWhole }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 whole telemetry map restores normalized channels (unit/interpolation/samples)',
      r.status === 200 && deepEq(scene.scene.telemetry, expectedTelemetryWhole),
      JSON.stringify(scene.scene.telemetry),
    );

    // whole-map replacement adds and removes channels
    qRev = rev;
    r = await applyOk([
      {
        op: 'set',
        path: 'telemetry',
        value: { ...telemetryWhole, spare_temp: { unit: 'X', samples: [{ t: 0, v: 1 }] } },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 whole telemetry map replace adds a channel (spare_temp, keys sorted)',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(Object.keys(scene.scene.telemetry), ['bearing_temp', 'spare_temp', 'valve_state']) &&
        deepEq(scene.scene.telemetry.spare_temp, { unit: 'X', samples: [{ t: 0, v: 1 }] }) &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === false,
      JSON.stringify(Object.keys(scene.scene.telemetry)),
    );
    qRev = rev;
    r = await applyOk([{ op: 'set', path: 'telemetry', value: telemetryWhole }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 whole telemetry map replace removes a channel (spare_temp dropped, existing kept)',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(Object.keys(scene.scene.telemetry), ['bearing_temp', 'valve_state']) &&
        !Object.hasOwn(scene.scene.telemetry, 'spare_temp') &&
        deepEq(scene.scene.telemetry, expectedTelemetryWhole),
      JSON.stringify(Object.keys(scene.scene.telemetry)),
    );

    // telemetry boundary values
    r = await applyOk([{ op: 'set', path: 'telemetry.bearing_temp.unit', value: 'x'.repeat(32) }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 telemetry unit exactly 32 ASCII bytes accepted',
      r.status === 200 && scene.scene.telemetry.bearing_temp.unit === 'x'.repeat(32),
      `unit=${scene.scene.telemetry.bearing_temp?.unit}`,
    );
    r = await applyOk([{ op: 'set', path: 'telemetry.bearing_temp.unit', value: '温'.repeat(10) }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 telemetry unit 30 UTF-8 bytes accepted (multibyte counted as bytes)',
      r.status === 200 && scene.scene.telemetry.bearing_temp.unit === '温'.repeat(10),
      `unit=${scene.scene.telemetry.bearing_temp?.unit}`,
    );
    r = await applyOk([{ op: 'set', path: 'telemetry.bearing_temp.samples', value: [{ t: 2.5, v: 10 }] }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 single sample with t later than 0 accepted',
      r.status === 200 && deepEq(scene.scene.telemetry.bearing_temp.samples, [{ t: 2.5, v: 10 }]),
      JSON.stringify(scene.scene.telemetry.bearing_temp.samples),
    );
    r = await applyOk([{ op: 'set', path: 'telemetry.valve_state.unit', value: '' }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 empty telemetry unit string accepted (only the 32-byte cap applies)',
      r.status === 200 &&
        scene.scene.telemetry.valve_state.unit === '' &&
        scene.scene.telemetry.valve_state.interpolation === 'step',
      JSON.stringify(scene.scene.telemetry.valve_state),
    );
    r = await applyOk([{ op: 'set', path: 'telemetry', value: telemetryWhole }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 whole telemetry map resets boundary edits back to normalized baseline',
      r.status === 200 && deepEq(scene.scene.telemetry, expectedTelemetryWhole),
      JSON.stringify(scene.scene.telemetry),
    );

    // binding sub-paths
    qRev = rev;
    r = await applyOk([
      { op: 'set', path: 'bindings.bearing_sensor.input.0', value: 35 },
      { op: 'set', path: 'bindings.bearing_sensor.input.1', value: 95 },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .input.0/.input.1 sub-paths accepted (bindings_changed only)',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(scene.scene.bindings.bearing_sensor.input, [35, 95]) &&
        r.json.outcome.diff.bindings_changed === true &&
        r.json.outcome.diff.telemetry_changed === false,
      JSON.stringify(scene.scene.bindings.bearing_sensor.input),
    );
    r = await applyOk([{ op: 'set', path: 'bindings.bearing_sensor.input', value: [40, 90] }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .input whole array accepted',
      r.status === 200 && deepEq(scene.scene.bindings.bearing_sensor.input, [40, 90]),
      JSON.stringify(scene.scene.bindings.bearing_sensor.input),
    );
    r = await applyOk([
      { op: 'set', path: 'bindings.bearing_sensor.from.3', value: 0.75 },
      { op: 'set', path: 'bindings.bearing_sensor.to.2', value: 0.1 },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .from.N/.to.N component sub-paths accepted (other components untouched)',
      r.status === 200 &&
        scene.scene.bindings.bearing_sensor.from[3] === 0.75 &&
        scene.scene.bindings.bearing_sensor.to[2] === 0.1 &&
        scene.scene.bindings.bearing_sensor.from[0] === 0.75 &&
        scene.scene.bindings.bearing_sensor.from.length === 4,
      JSON.stringify({
        from: scene.scene.bindings.bearing_sensor.from,
        to: scene.scene.bindings.bearing_sensor.to,
      }),
    );
    r = await applyOk([
      { op: 'set', path: 'bindings.bearing_sensor.from', value: [0.75, 0.12, 0.08, 1] },
      { op: 'set', path: 'bindings.bearing_sensor.to', value: [1, 0.18, 0.06, 1] },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .from/.to whole arrays accepted',
      r.status === 200 &&
        deepEq(scene.scene.bindings.bearing_sensor.from, [0.75, 0.12, 0.08, 1]) &&
        deepEq(scene.scene.bindings.bearing_sensor.to, [1, 0.18, 0.06, 1]),
      JSON.stringify(scene.scene.bindings.bearing_sensor),
    );
    r = await applyOk([
      { op: 'set', path: 'bindings.bearing_sensor.channel', value: 'valve_state' },
      { op: 'set', path: 'bindings.bearing_sensor.material', value: 'steel' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .channel/.material sub-paths accepted (valve_state/steel)',
      r.status === 200 &&
        scene.scene.bindings.bearing_sensor.channel === 'valve_state' &&
        scene.scene.bindings.bearing_sensor.material === 'steel' &&
        r.json.outcome.diff.bindings_changed === true &&
        r.json.outcome.diff.telemetry_changed === false,
      JSON.stringify(scene.scene.bindings.bearing_sensor),
    );
    r = await applyOk([
      { op: 'set', path: 'bindings.bearing_sensor.channel', value: 'bearing_temp' },
      { op: 'set', path: 'bindings.bearing_sensor.material', value: 'red_metal' },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .channel/.material restored to bearing_temp/red_metal',
      r.status === 200 &&
        scene.scene.bindings.bearing_sensor.channel === 'bearing_temp' &&
        scene.scene.bindings.bearing_sensor.material === 'red_metal',
      JSON.stringify(scene.scene.bindings.bearing_sensor),
    );
    r = await applyOk([{ op: 'set', path: 'bindings.valve_alert.target', value: 'material.roughness' }]);
    scene = await getJson('/api/scene');
    const valveTargetSwitchOk =
      r.status === 200 &&
      scene.scene.bindings.valve_alert.target === 'material.roughness' &&
      deepEq(scene.scene.bindings.valve_alert.from, [0.55]);
    r = await applyOk([{ op: 'set', path: 'bindings.valve_alert.target', value: 'material.metallic' }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding .target sub-path switches metallic<->roughness (arity 1 compatible) and back',
      valveTargetSwitchOk &&
        r.status === 200 &&
        scene.scene.bindings.valve_alert.target === 'material.metallic',
      JSON.stringify(scene.scene.bindings.valve_alert),
    );
    qRev = rev;
    r = await applyOk([
      {
        op: 'set',
        path: 'bindings.valve_alert',
        value: {
          channel: 'valve_state',
          target: 'material.metallic',
          material: 'red_metal',
          input: [0, 1],
          from: [0.2],
          to: [0.9],
        },
      },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 set bindings.<existing> whole object replaces a binding (bindings_changed only)',
      r.status === 200 &&
        rev === qRev + 1 &&
        deepEq(scene.scene.bindings.valve_alert, {
          channel: 'valve_state',
          target: 'material.metallic',
          material: 'red_metal',
          input: [0, 1],
          from: [0.2],
          to: [0.9],
        }) &&
        r.json.outcome.diff.bindings_changed === true &&
        r.json.outcome.diff.telemetry_changed === false,
      JSON.stringify(scene.scene.bindings.valve_alert),
    );
    r = await applyOk([{ op: 'set', path: 'bindings', value: bindingsWhole }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 whole bindings map restores the baseline binding set',
      r.status === 200 && deepEq(scene.scene.bindings, sortedBindings),
      JSON.stringify(scene.scene.bindings),
    );

    // new map entries / bad sub-paths -> C_PATH_NOT_FOUND (set never creates entries)
    const beforePathErrors = await getJson('/api/state');
    const qPathErrorCases = [
      ['telemetry whole new channel via id', { op: 'set', path: 'telemetry.new_channel', value: { samples: [{ t: 0, v: 1 }] } }, 'telemetry.new_channel'],
      ['telemetry new channel sub-path', { op: 'set', path: 'telemetry.new_channel.unit', value: 'C' }, 'telemetry.new_channel.unit'],
      ['binding new id', { op: 'set', path: 'bindings.new_binding', value: {} }, 'bindings.new_binding'],
      ['binding new id sub-path', { op: 'set', path: 'bindings.new_binding.channel', value: 'bearing_temp' }, 'bindings.new_binding.channel'],
      ['unknown telemetry sub-path', { op: 'set', path: 'telemetry.bearing_temp.nope', value: 1 }, 'telemetry.bearing_temp.nope'],
      ['unknown binding sub-path', { op: 'set', path: 'bindings.bearing_sensor.nope', value: 1 }, 'bindings.bearing_sensor.nope'],
      ['sample index out of range', { op: 'set', path: 'telemetry.bearing_temp.samples.9.t', value: 1 }, 'telemetry.bearing_temp.samples.9.t'],
      ['sample unknown sub-path', { op: 'set', path: 'telemetry.bearing_temp.samples.0.nope', value: 1 }, 'telemetry.bearing_temp.samples.0.nope'],
      ['binding input index out of range', { op: 'set', path: 'bindings.bearing_sensor.input.2', value: 1 }, 'bindings.bearing_sensor.input.2'],
      ['binding from index out of range', { op: 'set', path: 'bindings.bearing_sensor.from.9', value: 1 }, 'bindings.bearing_sensor.from.9'],
      ['binding to non-numeric index', { op: 'set', path: 'bindings.valve_alert.to.x', value: 1 }, 'bindings.valve_alert.to.x'],
    ];
    let qPathOk = true;
    const qPathInfo = [];
    for (const [name, op, expectedPath] of qPathErrorCases) {
      const pr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [op],
      });
      const ok =
        pr.status === 422 &&
        pr.json?.code === 'C_PATH_NOT_FOUND' &&
        pr.json?.path === expectedPath &&
        pr.json?.op_index === 0;
      if (!ok) {
        qPathOk = false;
        qPathInfo.push(`${name}:${pr.status}/${pr.json?.code}/${pr.json?.path}`);
      }
    }
    const afterPathErrors = await getJson('/api/state');
    check(
      'RFC-0012 new map entries / unknown or out-of-range sub-paths -> 422 C_PATH_NOT_FOUND with exact set path',
      qPathOk,
      qPathInfo.join(' | '),
    );
    check(
      'RFC-0012 C_PATH_NOT_FOUND cases leave rev/gen/log/undo untouched',
      afterPathErrors.revision === beforePathErrors.revision &&
        afterPathErrors.generation === beforePathErrors.generation &&
        afterPathErrors.log.length === beforePathErrors.log.length &&
        afterPathErrors.undo_depth === beforePathErrors.undo_depth,
      `rev=${afterPathErrors.revision} gen=${afterPathErrors.generation}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'telemetry.new_channel', value: { samples: [{ t: 0, v: 1 }] } }],
    });
    check(
      'RFC-0012 new telemetry channel C_PATH_NOT_FOUND hint points at whole-map set',
      r.status === 422 && r.json?.code === 'C_PATH_NOT_FOUND' && (r.json?.hint ?? '').includes("set path 'telemetry'"),
      `hint=${r.json?.hint}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'bindings.new_binding.channel', value: 'bearing_temp' }],
    });
    check(
      'RFC-0012 new binding C_PATH_NOT_FOUND hint points at whole-map set',
      r.status === 422 && r.json?.code === 'C_PATH_NOT_FOUND' && (r.json?.hint ?? '').includes("set path 'bindings'"),
      `hint=${r.json?.hint}`,
    );

    // E014 validation via binding sub-paths (atomic, exact paths)
    const beforeBindingSubErrors = await getJson('/api/state');
    const qBindingSubErrorCases = [
      ['base_color from > 1', { op: 'set', path: 'bindings.bearing_sensor.from.0', value: 1.5 }, ['bindings.bearing_sensor.from']],
      ['base_color to < 0', { op: 'set', path: 'bindings.bearing_sensor.to.1', value: -0.1 }, ['bindings.bearing_sensor.to']],
      ['base_color from arity 3', { op: 'set', path: 'bindings.bearing_sensor.from', value: [0.1, 0.2, 0.3] }, ['bindings.bearing_sensor.from']],
      ['emissive to arity 2', { op: 'set', path: 'bindings.board_alert.to', value: [1, 0.15] }, ['bindings.board_alert.to']],
      ['emissive from negative', { op: 'set', path: 'bindings.board_alert.from.0', value: -1 }, ['bindings.board_alert.from']],
      ['metallic from > 1', { op: 'set', path: 'bindings.valve_alert.from.0', value: 1.5 }, ['bindings.valve_alert.from']],
      ['metallic to < 0', { op: 'set', path: 'bindings.valve_alert.to.0', value: -0.1 }, ['bindings.valve_alert.to']],
      ['roughness from 0', { op: 'set', path: 'bindings.rough_alert.from.0', value: 0 }, ['bindings.rough_alert.from']],
      ['roughness to > 1', { op: 'set', path: 'bindings.rough_alert.to.0', value: 1.1 }, ['bindings.rough_alert.to']],
      ['input min == max', { op: 'set', path: 'bindings.bearing_sensor.input.0', value: 90 }, ['bindings.bearing_sensor.input']],
      ['input reversed', { op: 'set', path: 'bindings.bearing_sensor.input.1', value: 10 }, ['bindings.bearing_sensor.input']],
      ['channel missing', { op: 'set', path: 'bindings.bearing_sensor.channel', value: 'ghost_channel' }, ['bindings.bearing_sensor.channel']],
      ['material missing', { op: 'set', path: 'bindings.bearing_sensor.material', value: 'ghost_material' }, ['bindings.bearing_sensor.material']],
      [
        'target arity mismatch',
        { op: 'set', path: 'bindings.valve_alert.target', value: 'material.base_color' },
        ['bindings.valve_alert.from', 'bindings.valve_alert.to'],
      ],
    ];
    let qBindingSubErrorsOk = true;
    const qBindingSubErrorsInfo = [];
    for (const [name, op, expectedPaths] of qBindingSubErrorCases) {
      const vr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [op],
      });
      const detailsOk =
        Array.isArray(vr.json?.details) &&
        expectedPaths.every((expectedPath) =>
          vr.json.details.some((detail) => detail.code === 'E014' && detail.path === expectedPath),
        );
      if (!(vr.status === 422 && vr.json?.code === 'C_VALIDATION' && detailsOk)) {
        qBindingSubErrorsOk = false;
        qBindingSubErrorsInfo.push(
          `${name}:${vr.status}/${vr.json?.code}/${JSON.stringify(vr.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
        );
      }
    }
    const afterBindingSubErrors = await getJson('/api/state');
    check(
      'RFC-0012 invalid binding sub-paths -> 422 C_VALIDATION E014 with exact paths (channel/material/input/arity/from/to ranges)',
      qBindingSubErrorsOk,
      qBindingSubErrorsInfo.join(' | '),
    );
    check(
      'RFC-0012 failed binding sub-path validation leaves rev/gen/log/undo and bindings untouched (atomic)',
      afterBindingSubErrors.revision === beforeBindingSubErrors.revision &&
        afterBindingSubErrors.generation === beforeBindingSubErrors.generation &&
        afterBindingSubErrors.log.length === beforeBindingSubErrors.log.length &&
        afterBindingSubErrors.undo_depth === beforeBindingSubErrors.undo_depth &&
        deepEq((await getJson('/api/scene')).scene.bindings, sortedBindings),
      `rev=${afterBindingSubErrors.revision} gen=${afterBindingSubErrors.generation}`,
    );

    // E014 attribution across a batch: valid op then invalid op rolls back everything
    const beforeQAtomic = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'bindings.bearing_sensor.material', value: 'steel' },
        { op: 'set', path: 'bindings.bearing_sensor.from.0', value: 9 },
      ],
    });
    const afterQAtomic = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 batch E014 at op_index=1: valid material edit rolled back, details attribute bindings.bearing_sensor.from',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        Array.isArray(r.json?.details) &&
        r.json.details.some(
          (detail) => detail.code === 'E014' && detail.path === 'bindings.bearing_sensor.from' && detail.op_index === 1,
        ) &&
        scene.scene.bindings.bearing_sensor.material === 'red_metal' &&
        afterQAtomic.revision === beforeQAtomic.revision &&
        afterQAtomic.generation === beforeQAtomic.generation &&
        afterQAtomic.log.length === beforeQAtomic.log.length &&
        afterQAtomic.undo_depth === beforeQAtomic.undo_depth,
      `status=${r.status} op=${r.json?.op_index} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}@${d.op_index}`))}`,
    );

    // E014 validation via whole telemetry map
    const beforeTelemetryMapErrors = await getJson('/api/state');
    const qTelemetryMapErrorCases = [
      ['empty samples', (t) => { t.bearing_temp.samples = []; }, ['telemetry.bearing_temp.samples']],
      ['unit 33 ascii bytes', (t) => { t.bearing_temp.unit = 'x'.repeat(33); }, ['telemetry.bearing_temp.unit']],
      ['unit 33 multibyte bytes', (t) => { t.bearing_temp.unit = '温'.repeat(11); }, ['telemetry.bearing_temp.unit']],
      ['negative t', (t) => { t.bearing_temp.samples[1].t = -1; }, ['telemetry.bearing_temp.samples[1].t']],
      ['equal t not strictly increasing', (t) => { t.bearing_temp.samples[2].t = 0.9; }, ['telemetry.bearing_temp.samples[2].t']],
      ['decreasing t', (t) => { t.bearing_temp.samples[3].t = 0.5; }, ['telemetry.bearing_temp.samples[3].t']],
      ['remove channel referenced by binding', (t) => { delete t.valve_state; }, ['bindings.valve_alert.channel']],
    ];
    let qTelemetryMapErrorsOk = true;
    const qTelemetryMapErrorsInfo = [];
    for (const [name, mutate, expectedPaths] of qTelemetryMapErrorCases) {
      const value = cloneQ(expectedTelemetryWhole);
      mutate(value);
      const vr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [{ op: 'set', path: 'telemetry', value }],
      });
      const detailsOk =
        Array.isArray(vr.json?.details) &&
        expectedPaths.every((expectedPath) =>
          vr.json.details.some((detail) => detail.code === 'E014' && detail.path === expectedPath),
        );
      if (!(vr.status === 422 && vr.json?.code === 'C_VALIDATION' && detailsOk)) {
        qTelemetryMapErrorsOk = false;
        qTelemetryMapErrorsInfo.push(
          `${name}:${vr.status}/${vr.json?.code}/${JSON.stringify(vr.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
        );
      }
    }
    const afterTelemetryMapErrors = await getJson('/api/state');
    check(
      'RFC-0012 invalid whole telemetry map -> 422 C_VALIDATION E014 (samples count/unit bytes/t ordering/v/channel reference)',
      qTelemetryMapErrorsOk,
      qTelemetryMapErrorsInfo.join(' | '),
    );
    check(
      'RFC-0012 failed whole telemetry map leaves rev/gen/log/undo and telemetry/bindings untouched',
      afterTelemetryMapErrors.revision === beforeTelemetryMapErrors.revision &&
        afterTelemetryMapErrors.generation === beforeTelemetryMapErrors.generation &&
        afterTelemetryMapErrors.log.length === beforeTelemetryMapErrors.log.length &&
        afterTelemetryMapErrors.undo_depth === beforeTelemetryMapErrors.undo_depth &&
        deepEq((await getJson('/api/scene')).scene.telemetry, expectedTelemetryWhole),
      `rev=${afterTelemetryMapErrors.revision} gen=${afterTelemetryMapErrors.generation}`,
    );

    // E014 validation via whole bindings map
    const beforeBindingsMapErrors = await getJson('/api/state');
    const qBindingsMapErrorCases = [
      ['channel missing', (b) => { b.bearing_sensor.channel = 'ghost_channel'; }, ['bindings.bearing_sensor.channel']],
      ['material missing', (b) => { b.bearing_sensor.material = 'ghost_material'; }, ['bindings.bearing_sensor.material']],
      ['input equal', (b) => { b.bearing_sensor.input = [50, 50]; }, ['bindings.bearing_sensor.input']],
      ['input reversed', (b) => { b.bearing_sensor.input = [90, 40]; }, ['bindings.bearing_sensor.input']],
      ['base_color from len 3', (b) => { b.bearing_sensor.from = [0.5, 0.5, 0.5]; }, ['bindings.bearing_sensor.from']],
      ['base_color to len 5', (b) => { b.bearing_sensor.to = [1, 1, 1, 1, 1]; }, ['bindings.bearing_sensor.to']],
      ['base_color from 1.5', (b) => { b.bearing_sensor.from[1] = 1.5; }, ['bindings.bearing_sensor.from']],
      ['base_color to -0.1', (b) => { b.bearing_sensor.to[3] = -0.1; }, ['bindings.bearing_sensor.to']],
      ['emissive from negative', (b) => { b.board_alert.from[2] = -0.01; }, ['bindings.board_alert.from']],
      ['metallic to 1.5', (b) => { b.valve_alert.to = [1.5]; }, ['bindings.valve_alert.to']],
      ['roughness from 0', (b) => { b.rough_alert.from = [0]; }, ['bindings.rough_alert.from']],
      ['roughness to 1.01', (b) => { b.rough_alert.to = [1.01]; }, ['bindings.rough_alert.to']],
    ];
    let qBindingsMapErrorsOk = true;
    const qBindingsMapErrorsInfo = [];
    for (const [name, mutate, expectedPaths] of qBindingsMapErrorCases) {
      const value = cloneQ(bindingsWhole);
      mutate(value);
      const vr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [{ op: 'set', path: 'bindings', value }],
      });
      const detailsOk =
        Array.isArray(vr.json?.details) &&
        expectedPaths.every((expectedPath) =>
          vr.json.details.some((detail) => detail.code === 'E014' && detail.path === expectedPath),
        );
      if (!(vr.status === 422 && vr.json?.code === 'C_VALIDATION' && detailsOk)) {
        qBindingsMapErrorsOk = false;
        qBindingsMapErrorsInfo.push(
          `${name}:${vr.status}/${vr.json?.code}/${JSON.stringify(vr.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
        );
      }
    }
    const afterBindingsMapErrors = await getJson('/api/state');
    check(
      'RFC-0012 invalid whole bindings map -> 422 C_VALIDATION E014 (channel/material/input/arity/from/to target ranges)',
      qBindingsMapErrorsOk,
      qBindingsMapErrorsInfo.join(' | '),
    );
    check(
      'RFC-0012 failed whole bindings map leaves rev/gen/log/undo and telemetry/bindings untouched',
      afterBindingsMapErrors.revision === beforeBindingsMapErrors.revision &&
        afterBindingsMapErrors.generation === beforeBindingsMapErrors.generation &&
        afterBindingsMapErrors.log.length === beforeBindingsMapErrors.log.length &&
        afterBindingsMapErrors.undo_depth === beforeBindingsMapErrors.undo_depth &&
        deepEq((await getJson('/api/scene')).scene.bindings, sortedBindings),
      `rev=${afterBindingsMapErrors.revision} gen=${afterBindingsMapErrors.generation}`,
    );

    // non-finite numbers arrive through raw JSON (1e999 -> Infinity) and must be E014
    const qNonFiniteCases = [
      [
        'telemetry sample t = Infinity',
        '[{"op":"set","path":"telemetry.bearing_temp.samples.0.t","value":1e999}]',
        'telemetry.bearing_temp.samples[0].t',
      ],
      [
        'telemetry sample v = Infinity',
        '[{"op":"set","path":"telemetry.bearing_temp.samples.1.v","value":1e999}]',
        'telemetry.bearing_temp.samples[1].v',
      ],
      [
        'binding input = Infinity',
        '[{"op":"set","path":"bindings.bearing_sensor.input.1","value":1e999}]',
        'bindings.bearing_sensor.input',
      ],
      [
        'binding from = Infinity',
        '[{"op":"set","path":"bindings.bearing_sensor.from.2","value":1e999}]',
        'bindings.bearing_sensor.from',
      ],
      [
        'binding to = Infinity',
        '[{"op":"set","path":"bindings.board_alert.to.1","value":1e999}]',
        'bindings.board_alert.to',
      ],
    ];
    const beforeQNonFinite = await getJson('/api/state');
    let qNonFiniteOk = true;
    const qNonFiniteInfo = [];
    for (const [name, rawOps, expectedPath] of qNonFiniteCases) {
      const nr = await rawApply(rawOps);
      const ok =
        nr.status === 422 &&
        nr.json?.code === 'C_VALIDATION' &&
        Array.isArray(nr.json?.details) &&
        nr.json.details.some((detail) => detail.code === 'E014' && detail.path === expectedPath);
      if (!ok) {
        qNonFiniteOk = false;
        qNonFiniteInfo.push(
          `${name}:${nr.status}/${nr.json?.code}/${JSON.stringify(nr.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
        );
      }
    }
    const afterQNonFinite = await getJson('/api/state');
    check(
      'RFC-0012 non-finite telemetry/bindings numbers (raw JSON 1e999) -> 422 E014 on sample.t/sample.v/input/from/to',
      qNonFiniteOk,
      qNonFiniteInfo.join(' | '),
    );
    check(
      'RFC-0012 non-finite E014 validation leaves rev/gen/log/undo and scene untouched',
      afterQNonFinite.revision === beforeQNonFinite.revision &&
        afterQNonFinite.generation === beforeQNonFinite.generation &&
        afterQNonFinite.log.length === beforeQNonFinite.log.length &&
        afterQNonFinite.undo_depth === beforeQNonFinite.undo_depth,
      `rev=${afterQNonFinite.revision} gen=${afterQNonFinite.generation}`,
    );

    // C_DESERIALIZE: strict JSON types / unknown fields / invalid enum strings
    const beforeQDeserialize = await getJson('/api/state');
    const qDispatchGood = {
      channel: 'valve_state',
      target: 'material.metallic',
      material: 'red_metal',
      input: [0, 1],
      from: [0.55],
      to: [0.95],
    };
    const qDeserializeCases = [
      ['telemetry = []', { op: 'set', path: 'telemetry', value: [] }, 'telemetry'],
      ['telemetry = string', { op: 'set', path: 'telemetry', value: 'x' }, 'telemetry'],
      ['bindings = []', { op: 'set', path: 'bindings', value: [] }, 'bindings'],
      ['bindings = number', { op: 'set', path: 'bindings', value: 7 }, 'bindings'],
      ['channel = []', { op: 'set', path: 'telemetry.bearing_temp', value: [] }, 'telemetry.bearing_temp'],
      [
        'channel unknown field',
        { op: 'set', path: 'telemetry.bearing_temp', value: { samples: [{ t: 0, v: 1 }], extra: 1 } },
        'telemetry.bearing_temp',
      ],
      ['channel missing samples', { op: 'set', path: 'telemetry.bearing_temp', value: { unit: 'C' } }, 'telemetry.bearing_temp'],
      ['channel samples object', { op: 'set', path: 'telemetry.bearing_temp', value: { samples: {} } }, 'telemetry.bearing_temp'],
      ['sample = []', { op: 'set', path: 'telemetry.bearing_temp.samples', value: [[]] }, 'telemetry.bearing_temp.samples'],
      ['sample missing v', { op: 'set', path: 'telemetry.bearing_temp.samples.0', value: { t: 0 } }, 'telemetry.bearing_temp.samples.0'],
      ['sample t string', { op: 'set', path: 'telemetry.bearing_temp.samples.0.t', value: '0' }, 'telemetry.bearing_temp.samples.0.t'],
      [
        'sample unknown field',
        { op: 'set', path: 'telemetry.bearing_temp.samples.0', value: { t: 0, v: 1, x: 1 } },
        'telemetry.bearing_temp.samples.0',
      ],
      ['interpolation unknown', { op: 'set', path: 'telemetry.bearing_temp.interpolation', value: 'cubic' }, 'telemetry.bearing_temp.interpolation'],
      ['interpolation null', { op: 'set', path: 'telemetry.bearing_temp.interpolation', value: null }, 'telemetry.bearing_temp.interpolation'],
      ['unit wrong type', { op: 'set', path: 'telemetry.bearing_temp.unit', value: 7 }, 'telemetry.bearing_temp.unit'],
      [
        'whole channel unknown interpolation',
        { op: 'set', path: 'telemetry.bearing_temp', value: { samples: [{ t: 0, v: 1 }], interpolation: 'cubic' } },
        'telemetry.bearing_temp',
      ],
      [
        'whole channel unit wrong type',
        { op: 'set', path: 'telemetry.bearing_temp', value: { samples: [{ t: 0, v: 1 }], unit: 7 } },
        'telemetry.bearing_temp',
      ],
      ['whole telemetry map channel array', { op: 'set', path: 'telemetry', value: { bearing_temp: [] } }, 'telemetry'],
      ['binding = []', { op: 'set', path: 'bindings.valve_alert', value: [] }, 'bindings.valve_alert'],
      ['binding = null', { op: 'set', path: 'bindings.valve_alert', value: null }, 'bindings.valve_alert'],
      [
        'binding unknown field',
        { op: 'set', path: 'bindings.valve_alert', value: { ...qDispatchGood, nope: 1 } },
        'bindings.valve_alert',
      ],
      [
        'binding missing to',
        {
          op: 'set',
          path: 'bindings.valve_alert',
          value: { channel: 'valve_state', target: 'material.metallic', material: 'red_metal', input: [0, 1], from: [0.2] },
        },
        'bindings.valve_alert',
      ],
      ['binding target unknown', { op: 'set', path: 'bindings.valve_alert.target', value: 'material.nope' }, 'bindings.valve_alert.target'],
      ['binding target non-string', { op: 'set', path: 'bindings.valve_alert.target', value: 3 }, 'bindings.valve_alert.target'],
      ['binding channel non-string', { op: 'set', path: 'bindings.bearing_sensor.channel', value: 3 }, 'bindings.bearing_sensor.channel'],
      ['binding material null', { op: 'set', path: 'bindings.bearing_sensor.material', value: null }, 'bindings.bearing_sensor.material'],
      ['binding input short', { op: 'set', path: 'bindings.bearing_sensor.input', value: [1] }, 'bindings.bearing_sensor.input'],
      ['binding input long', { op: 'set', path: 'bindings.bearing_sensor.input', value: [1, 2, 3] }, 'bindings.bearing_sensor.input'],
      ['binding input element non-number', { op: 'set', path: 'bindings.bearing_sensor.input.0', value: 'x' }, 'bindings.bearing_sensor.input.0'],
      ['binding from not array', { op: 'set', path: 'bindings.bearing_sensor.from', value: 'x' }, 'bindings.bearing_sensor.from'],
      [
        'binding from non-number element',
        { op: 'set', path: 'bindings.bearing_sensor.from', value: [0, 0, 0, 'x'] },
        'bindings.bearing_sensor.from',
      ],
      ['binding from.0 string', { op: 'set', path: 'bindings.bearing_sensor.from.0', value: 'x' }, 'bindings.bearing_sensor.from.0'],
      [
        'whole binding from non-number',
        { op: 'set', path: 'bindings.bearing_sensor', value: { ...bindingsWhole.bearing_sensor, from: [0, 0, 0, 'x'] } },
        'bindings.bearing_sensor',
      ],
      ['whole bindings target unknown', { op: 'set', path: 'bindings', value: { ...bindingsWhole, valve_alert: { ...qDispatchGood, target: 'material.nope' } } }, 'bindings'],
    ];
    let qDeserializeOk = true;
    const qDeserializeInfo = [];
    for (const [name, op, expectedPath] of qDeserializeCases) {
      const dr = await request('POST', '/api/apply', {
        expected_revision: rev,
        expected_generation: gen,
        ops: [op],
      });
      const ok =
        dr.status === 422 &&
        dr.json?.code === 'C_DESERIALIZE' &&
        dr.json?.path === expectedPath &&
        dr.json?.op_index === 0;
      if (!ok) {
        qDeserializeOk = false;
        qDeserializeInfo.push(`${name}:${dr.status}/${dr.json?.code}/${dr.json?.path}`);
      }
    }
    const afterQDeserialize = await getJson('/api/state');
    check(
      'RFC-0012 strict JSON types/unknown fields/enum strings -> 422 C_DESERIALIZE with exact set path (telemetry + bindings)',
      qDeserializeOk,
      qDeserializeInfo.join(' | '),
    );
    check(
      'RFC-0012 failed C_DESERIALIZE telemetry/bindings sets leave rev/gen/log/undo and scene untouched',
      afterQDeserialize.revision === beforeQDeserialize.revision &&
        afterQDeserialize.generation === beforeQDeserialize.generation &&
        afterQDeserialize.log.length === beforeQDeserialize.log.length &&
        afterQDeserialize.undo_depth === beforeQDeserialize.undo_depth,
      `rev=${afterQDeserialize.revision} gen=${afterQDeserialize.generation}`,
    );

    // range boundary acceptance (base_color 0..1, emissive >= 0 no cap, metallic 0..1, roughness (0,1])
    const qBoundsBindings = {
      bearing_sensor: bindingsWhole.bearing_sensor,
      board_alert: bindingsWhole.board_alert,
      valve_alert: { channel: 'valve_state', target: 'material.metallic', material: 'red_metal', input: [0, 1], from: [0], to: [1] },
      rough_alert: { channel: 'bearing_temp', target: 'material.roughness', material: 'steel', input: [40, 90], from: [1], to: [1] },
      bounds_ok: { channel: 'bearing_temp', target: 'material.emissive', material: 'steel', input: [40, 90], from: [0, 0, 0], to: [2, 3, 4] },
    };
    r = await applyOk([{ op: 'set', path: 'bindings', value: qBoundsBindings }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 binding range boundaries accepted: base_color 0..1, emissive 0 and >1, metallic 0/1, roughness 1',
      r.status === 200 &&
        deepEq(scene.scene.bindings.valve_alert.from, [0]) &&
        deepEq(scene.scene.bindings.valve_alert.to, [1]) &&
        deepEq(scene.scene.bindings.rough_alert.from, [1]) &&
        deepEq(scene.scene.bindings.bounds_ok.from, [0, 0, 0]) &&
        deepEq(scene.scene.bindings.bounds_ok.to, [2, 3, 4]),
      JSON.stringify(scene.scene.bindings),
    );
    r = await applyOk([{ op: 'set', path: 'bindings', value: bindingsWhole }]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 bindings restored to baseline after boundary checks',
      r.status === 200 && deepEq(scene.scene.bindings, sortedBindings),
      JSON.stringify(scene.scene.bindings),
    );

    // clearing telemetry while bindings reference channels -> E014 rollback (whole map {} and null)
    const beforeClearReject = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'telemetry', value: {} }],
    });
    check(
      'RFC-0012 set telemetry={} while bindings reference channels -> 422 C_VALIDATION E014 bindings.bearing_sensor.channel',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.details?.some((d) => d.code === 'E014' && d.path === 'bindings.bearing_sensor.channel'),
      `status=${r.status} code=${r.json?.code} details=${JSON.stringify(r.json?.details?.map((d) => `${d.code}:${d.path}`))}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [{ op: 'set', path: 'telemetry', value: null }],
    });
    check(
      'RFC-0012 set telemetry=null also clears the whole map -> same E014 rollback while bindings reference it',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.details?.some((d) => d.code === 'E014' && d.path === 'bindings.bearing_sensor.channel'),
      `status=${r.status} code=${r.json?.code}`,
    );
    const afterClearReject = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 failed telemetry clears leave telemetry/bindings content, rev/gen/log/undo untouched',
      afterClearReject.revision === beforeClearReject.revision &&
        afterClearReject.generation === beforeClearReject.generation &&
        afterClearReject.log.length === beforeClearReject.log.length &&
        afterClearReject.undo_depth === beforeClearReject.undo_depth &&
        deepEq(scene.scene.telemetry, expectedTelemetryWhole) &&
        deepEq(scene.scene.bindings, sortedBindings),
      `rev=${afterClearReject.revision} gen=${afterClearReject.generation}`,
    );

    // clear bindings first ({}) -> telemetry-only scene still supports runtime
    qRev = rev;
    qGen = gen;
    r = await applyOk([{ op: 'set', path: 'bindings', value: {} }]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 set bindings={} clears map (key omitted, bindings_changed) while telemetry stays',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.bindings_changed === true &&
        r.json.outcome.diff.telemetry_changed === false &&
        !Object.hasOwn(scene.scene, 'bindings') &&
        deepEq(scene.scene.telemetry, expectedTelemetryWhole),
      `keys=${Object.keys(scene.scene).join(',')}`,
    );
    check(
      'RFC-0012 telemetry-only (bindings cleared) still supports runtime on mock (reason mentions telemetry)',
      runtime.available === false &&
        /runtime\/motion\/animation\/telemetry/.test(runtime.reason) &&
        !/no runtime, motion, animation/.test(runtime.reason) &&
        runtime.scene_revision === rev,
      `reason=${runtime.reason}`,
    );
    qRev = rev;
    qGen = gen;
    r = await applyOk([{ op: 'set', path: 'telemetry', value: {} }]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 set telemetry={} clears map (key omitted, telemetry_changed) with bindings already gone',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === false &&
        !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings'),
      `keys=${Object.keys(scene.scene).join(',')}`,
    );
    check(
      'RFC-0012 runtime returns to unavailable reason after telemetry+bindings cleared (defaults 8fps/2s/16)',
      runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime.fps === 8 &&
        runtime.duration_s === 2 &&
        runtime.frame_count === 16 &&
        runtime.scene_revision === rev,
      `reason=${runtime.reason} fps=${runtime.fps} frames=${runtime.frame_count}`,
    );

    // batch attribution while maps are absent: valid telemetry set + invalid binding / invalid sample
    const beforeAbsentBatch = await getJson('/api/state');
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'telemetry', value: telemetryWhole },
        {
          op: 'set',
          path: 'bindings',
          value: { ...bindingsWhole, bearing_sensor: { ...bindingsWhole.bearing_sensor, channel: 'ghost_channel' } },
        },
      ],
    });
    check(
      'RFC-0012 batch: valid telemetry set + invalid binding -> 422 E014 bindings.bearing_sensor.channel at op_index=1',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        r.json?.details?.some(
          (d) => d.code === 'E014' && d.path === 'bindings.bearing_sensor.channel' && d.op_index === 1,
        ),
      `status=${r.status} op=${r.json?.op_index} code=${r.json?.code}`,
    );
    r = await request('POST', '/api/apply', {
      expected_revision: rev,
      expected_generation: gen,
      ops: [
        { op: 'set', path: 'telemetry', value: telemetryWhole },
        { op: 'set', path: 'telemetry.bearing_temp.samples.0.t', value: -1 },
      ],
    });
    check(
      'RFC-0012 batch: valid telemetry set + invalid sample t -> 422 E014 telemetry.bearing_temp.samples[0].t at op_index=1',
      r.status === 422 &&
        r.json?.code === 'C_VALIDATION' &&
        r.json?.op_index === 1 &&
        r.json?.details?.some(
          (d) => d.code === 'E014' && d.path === 'telemetry.bearing_temp.samples[0].t' && d.op_index === 1,
        ),
      `status=${r.status} op=${r.json?.op_index} code=${r.json?.code}`,
    );
    const afterAbsentBatch = await getJson('/api/state');
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 failed batches roll back both ops: maps stay absent, rev/gen/log/undo unchanged',
      afterAbsentBatch.revision === beforeAbsentBatch.revision &&
        afterAbsentBatch.generation === beforeAbsentBatch.generation &&
        afterAbsentBatch.log.length === beforeAbsentBatch.log.length &&
        afterAbsentBatch.undo_depth === beforeAbsentBatch.undo_depth &&
        !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings'),
      `rev=${afterAbsentBatch.revision} gen=${afterAbsentBatch.generation}`,
    );

    // null clears whole maps even when already absent; {} then materialize on whole-map set
    qRev = rev;
    qGen = gen;
    r = await applyOk([
      { op: 'set', path: 'telemetry', value: null },
      { op: 'set', path: 'bindings', value: null },
    ]);
    scene = await getJson('/api/scene');
    check(
      'RFC-0012 set telemetry=null/bindings=null on absent maps accepted as clear (no keys created, diff flags false)',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.telemetry_changed === false &&
        r.json.outcome.diff.bindings_changed === false &&
        !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings'),
      `keys=${Object.keys(scene.scene).join(',')}`,
    );

    // whole-map sets on absent top-level maps materialize both maps in one batch
    qRev = rev;
    qGen = gen;
    r = await applyOk([
      { op: 'set', path: 'telemetry', value: telemetryWhole },
      { op: 'set', path: 'bindings', value: bindingsWhole },
    ]);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 absent top-level maps materialize for whole-map sets in one batch (both diff flags true, content equal)',
      r.status === 200 &&
        rev === qRev + 1 &&
        gen === qGen + 1 &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === true &&
        deepEq(scene.scene.telemetry, expectedTelemetryWhole) &&
        deepEq(scene.scene.bindings, sortedBindings) &&
        /runtime\/motion\/animation\/telemetry/.test(runtime.reason),
      `rev=${rev} gen=${gen} reason=${runtime.reason}`,
    );

    // undo/redo round-trips telemetry + bindings and reports both diff flags
    const qBeforeUndoRev = rev;
    const qBeforeUndoGen = gen;
    r = await request('POST', '/api/undo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 undo removes telemetry+bindings (diff flags telemetry_changed+bindings_changed, runtime unavailable again)',
      r.status === 200 &&
        rev === qBeforeUndoRev - 1 &&
        gen === qBeforeUndoGen + 1 &&
        r.json.outcome?.kind === 'undo' &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === true &&
        !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings') &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry'),
      `rev=${rev} gen=${gen} reason=${runtime.reason}`,
    );
    r = await request('POST', '/api/redo', {});
    if (r.status === 200) track(r.json);
    scene = await getJson('/api/scene');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 redo restores telemetry+bindings (diff flags true, content equal, runtime supported again)',
      r.status === 200 &&
        rev === qBeforeUndoRev &&
        gen === qBeforeUndoGen + 2 &&
        r.json.outcome?.kind === 'redo' &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === true &&
        deepEq(scene.scene.telemetry, expectedTelemetryWhole) &&
        deepEq(scene.scene.bindings, sortedBindings) &&
        runtime.available === false &&
        /runtime\/motion\/animation\/telemetry/.test(runtime.reason),
      `rev=${rev} gen=${gen}`,
    );

    // cleanup: clear bindings then telemetry in one atomic batch, leaving the scene clean
    qRev = rev;
    r = await applyOk([
      { op: 'set', path: 'bindings', value: {} },
      { op: 'set', path: 'telemetry', value: {} },
    ]);
    scene = await getJson('/api/scene');
    state = await getJson('/api/state');
    runtime = await getJson('/api/runtime');
    check(
      'RFC-0012 cleanup: clear bindings+telemetry in one batch; keys omitted, both diff flags true, runtime unavailable again',
      r.status === 200 &&
        rev === qRev + 1 &&
        r.json.outcome.diff.telemetry_changed === true &&
        r.json.outcome.diff.bindings_changed === true &&
        !Object.hasOwn(scene.scene, 'telemetry') &&
        !Object.hasOwn(scene.scene, 'bindings') &&
        state.revision === rev &&
        state.generation === gen &&
        runtime.available === false &&
        runtime.reason.includes('scene has no runtime, motion, animation or telemetry') &&
        runtime.fps === 8 &&
        runtime.duration_s === 2 &&
        runtime.frame_count === 16,
      `rev=${rev} gen=${gen} reason=${runtime.reason}`,
    );

    // final consistency: state <-> scene <-> models <-> usage
    state = await getJson('/api/state');
    scene = await getJson('/api/scene');
    models = await getJson('/api/models');
    usage = await getJson('/api/usage');
    check('final: state.revision/generation match /api/scene', state.revision === scene.revision && state.generation === scene.generation && state.revision === scene.scene.revision, `rev=${state.revision} gen=${state.generation}`);
    check('final: state history flags match /api/scene.history', state.can_undo === scene.history.can_undo && state.can_redo === scene.history.can_redo && state.undo_depth === scene.history.undo_depth, `undo=${state.can_undo} redo=${state.can_redo}`);
    check('final: models.current matches state.model provider/model', models.current.provider === state.model.provider && models.current.model === state.model.model && models.current.id === 'mock', `${models.current.provider}/${models.current.model}`);
    check('final: usage has requests=2 attempts=2 and numeric token counters', usage.requests === 2 && usage.attempts === 2 && ['prompt_tokens', 'completion_tokens', 'reasoning_tokens', 'cached_tokens'].every((k) => usage[k] === 0), JSON.stringify(usage));
    check('final: audit log recorded apply/undo/redo/checkpoint/restore/model events', ['apply', 'undo', 'redo', 'checkpoint', 'restore', 'model'].every((event) => state.log.some((entry) => entry.event === event)), `events=${[...new Set(state.log.map((e) => e.event))].join(',')}`);
    const finalPersistence = state.persistence;
    check('final: state.persistence still enabled / not resumed on mock', finalPersistence?.enabled === true && finalPersistence?.path === 'out/studio/project_state.json' && finalPersistence?.resumed_on_start === false && Number.isFinite(Date.parse(finalPersistence?.saved_at ?? '')), `enabled=${finalPersistence?.enabled} resumed=${finalPersistence?.resumed_on_start}`);
  } finally {
    if (!exited) {
      child.kill();
      const stopBy = Date.now() + 3000;
      while (!exited && Date.now() < stopBy) await sleep(80);
      if (!exited) {
        try {
          child.kill('SIGKILL');
        } catch {
          // ignore
        }
      }
    }
    await sleep(120);
  }

  console.log(`\nRESULT  pass=${pass}  fail=${fail}`);
  if (fail > 0) {
    console.log(`\nFailures:\n- ${failures.join('\n- ')}`);
    if (serverErr.trim()) console.log(`\nserver stderr:\n${serverErr.trim()}`);
    const tail = serverOut.trim().split(/\r?\n/).slice(-8).join('\n');
    if (tail) console.log(`\nserver output (tail):\n${tail}`);
    process.exitCode = 1;
  } else {
    console.log(`\nServer stopped. (started on http://127.0.0.1:${port})`);
  }
}

function isObj(value) {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function deepEq(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

main().catch((error) => {
  console.error('\nSMOKE TEST ERROR:', error?.stack ?? error);
  process.exitCode = 1;
});
