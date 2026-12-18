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
        /no runtime or motion/.test(runtime.reason) &&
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
        /no runtime or motion/.test(runtime.reason) &&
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
