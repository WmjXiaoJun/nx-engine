#!/usr/bin/env node
/**
 * NX Studio v0 — mock server smoke test.
 *
 * Zero dependencies (Node >= 18: built-in fetch + child_process). Starts its own
 * mock server on a free loopback port, exercises the API contract + transaction
 * semantics + error paths, then stops the child process. Safe to run alongside
 * a Studio instance on 4173.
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
    console.log(`\nNX Studio smoke test — http://127.0.0.1:${port}\n`);

    // ── static assets & media ──────────────────────────────────────────────
    let r = await request('GET', '/');
    check('GET / serves the Studio page', r.status === 200 && r.text.includes('zone-viewport') && r.text.includes('zone-review') && r.text.includes('zone-prompt') && r.text.includes('zone-status'), `status=${r.status}`);
    check('GET / content type is html', (r.headers.get('content-type') ?? '').startsWith('text/html'));
    r = await request('GET', '/style.css');
    check('GET /style.css', r.status === 200 && r.text.includes('--accent') && (r.headers.get('content-type') ?? '').startsWith('text/css'), `status=${r.status}`);
    r = await request('GET', '/app.js');
    check('GET /app.js', r.status === 200 && r.text.includes('sendPrompt') && (r.headers.get('content-type') ?? '').startsWith('text/javascript'), `status=${r.status}`);
    r = await request('GET', '/files/before.png');
    const mediaType = r.headers.get('content-type') ?? '';
    check('GET /files/before.png serves png or placeholder svg', r.status === 200 && (mediaType.startsWith('image/png') || mediaType.startsWith('image/svg+xml')) && r.text.length > 100, `type=${mediaType}; source=${r.headers.get('x-studio-media-source')}`);

    // ── state contract ─────────────────────────────────────────────────────
    r = await request('GET', '/api/state');
    const s0 = r.json;
    check('GET /api/state -> 200 JSON', r.status === 200 && s0?.revision === 0, `revision=${s0?.revision}`);
    check('state has contract fields', Boolean(s0?.scene_summary && s0?.files?.before && s0?.files?.after && s0?.files?.diff && Array.isArray(s0?.log) && s0?.model), `files=${s0?.files?.before},${s0?.files?.after},${s0?.files?.diff}`);
    check('state scene summary mirrors minimal_scene', s0.scene_summary.entities === 5 && s0.scene_summary.materials === 3 && s0.scene_summary.light?.id === 'sun', `entities=${s0.scene_summary.entities} materials=${s0.scene_summary.materials}`);
    check('state model is mock', s0.model.provider === 'mock' && s0.model.mode === 'mock' && s0.model.model === 'nx-mock-planner', `${s0.model.provider}/${s0.model.model}`);
    check('state can_undo false at revision 0', s0.can_undo === false && s0.undo_depth === 0);
    const logCount0 = s0.log.length;

    // ── prompt: plan + tool call, no state mutation ────────────────────────
    const promptText = '把主光调暖一点，地面也跟着偏暖；把红方块改名为 Ember Cube。';
    r = await request('POST', '/api/prompt', { text: promptText });
    const prompt = r.json;
    check('POST /api/prompt -> 200', r.status === 200, `status=${r.status}`);
    check('prompt returns plan[]', Array.isArray(prompt?.plan) && prompt.plan.length >= 3, `steps=${prompt?.plan?.length}`);
    check('prompt preserves UTF-8 text', prompt.plan.some((step) => step.includes('把主光调暖')), '');
    check('prompt requires_review=true', prompt.requires_review === true);
    check('tool_call is apply with 3 ops + expected_revision=0', prompt.tool_call?.name === 'apply' && prompt.tool_call.arguments.batch.ops.length === 3 && prompt.tool_call.arguments.batch.expected_revision === 0 && prompt.tool_call.arguments.batch.dry_run === false);
    check('prompt preview diff present', prompt.preview?.diff?.changed_entities?.includes('sun') && prompt.preview.diff.changed_entities.includes('hero_cube') && prompt.preview.diff.changed_materials.includes('ground'), `changed=${prompt.preview?.diff?.changed_entities?.join(',')}`);
    r = await request('GET', '/api/state');
    const afterPrompt = r.json;
    check('prompt did NOT mutate state (revision/log/can_undo)', afterPrompt.revision === 0 && afterPrompt.log.length === logCount0 && afterPrompt.can_undo === false, `revision=${afterPrompt.revision} logs=${afterPrompt.log.length}/${logCount0}`);

    // ── apply: commit, CAS, undo ───────────────────────────────────────────
    const batch = prompt.tool_call.arguments.batch;
    r = await request('POST', '/api/apply', { batch, prompt: promptText });
    const applied = r.json;
    check('POST /api/apply -> 200', r.status === 200, `status=${r.status}`);
    check('apply increments revision 0 -> 1', applied.revision === 1 && applied.outcome?.revision_before === 0 && applied.outcome?.revision_after === 1);
    check('apply reports scene diff', applied.outcome.diff.changed_entities.includes('hero_cube') && applied.outcome.diff.changed_entities.includes('sun') && applied.outcome.diff.changed_materials.includes('ground'));
    check('apply mutates scene (light color/intensity)', applied.scene_summary.light.color[1] === 0.62 && applied.scene_summary.light.intensity === 12000, `light=${applied.scene_summary.light.color.join(',')}@${applied.scene_summary.light.intensity}`);
    check('apply records audit log + can_undo', applied.can_undo === true && applied.undo_depth === 1 && applied.log.at(-1)?.event === 'apply' && applied.log.at(-1)?.revision === 1);

    r = await request('POST', '/api/apply', { batch });
    check('stale expected_revision -> 409 C_REVISION', r.status === 409 && r.json?.code === 'C_REVISION' && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);

    r = await request('POST', '/api/undo');
    const undone = r.json;
    check('POST /api/undo -> 200', r.status === 200, `status=${r.status}`);
    check('undo restores revision 0 + scene + audit', undone.revision === 0 && undone.can_undo === false && undone.undo_depth === 0 && undone.scene_summary.light.intensity === 10000 && undone.log.at(-1)?.event === 'undo');
    r = await request('POST', '/api/undo');
    check('undo with empty stack -> 409 C_NO_UNDO', r.status === 409 && r.json?.code === 'C_NO_UNDO', `status=${r.status} code=${r.json?.code}`);

    // ops-only body form
    r = await request('POST', '/api/apply', { ops: [{ op: 'rename', id: 'hero_cube', name: 'Ember Cube' }], expected_revision: 0 });
    check('apply accepts ops-only body', r.status === 200 && r.json.revision === 1 && r.json.outcome.diff.changed_entities.includes('hero_cube'), `status=${r.status} revision=${r.json?.revision}`);
    r = await request('POST', '/api/undo');
    check('setup cleanup undo -> revision 0', r.status === 200 && r.json.revision === 0);

    // empty ops batch mirrors nx_commands: revision +1 with an empty diff
    r = await request('POST', '/api/apply', { ops: [], expected_revision: 0 });
    const emptyApply = r.json;
    check(
      'empty ops batch allowed (revision +1, empty diff)',
      r.status === 200 &&
        emptyApply.revision === 1 &&
        emptyApply.outcome.applied_ops === 0 &&
        ['added_entities', 'removed_entities', 'changed_entities', 'added_materials', 'removed_materials', 'changed_materials'].every(
          (key) => emptyApply.outcome.diff[key].length === 0,
        ),
      `status=${r.status} revision=${emptyApply?.revision}`,
    );
    r = await request('POST', '/api/undo');
    check('undo after empty ops batch -> revision 0', r.status === 200 && r.json.revision === 0, `revision=${r.json?.revision}`);

    // ── shape / command validation (4xx + {error}) ─────────────────────────
    const cases = [
      ['prompt blank text', 'POST', '/api/prompt', { text: '   ' }, 400, 'E_BAD_REQUEST'],
      ['prompt unknown field', 'POST', '/api/prompt', { text: 'x', extra: 1 }, 400, 'E_BAD_REQUEST'],
      ['apply ops not array', 'POST', '/api/apply', { ops: 'nope' }, 400, 'C_PARSE'],
      ['apply unknown op', 'POST', '/api/apply', { ops: [{ op: 'bogus' }] }, 400, 'C_PARSE'],
      ['apply unknown op field', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'sun', color: [1, 1, 1], nope: 1 }] }, 400, 'C_PARSE'],
      ['apply dry_run=true rejected', 'POST', '/api/apply', { ops: [{ op: 'rename', id: 'hero_cube', name: 'X' }], dry_run: true }, 400, 'E_DRY_RUN'],
      ['apply no-op set_light', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'sun' }] }, 422, 'C_NO_CHANGES'],
      ['apply missing entity', 'POST', '/api/apply', { ops: [{ op: 'set_light', id: 'ghost', color: [1, 1, 1] }] }, 422, 'C_MISSING'],
      ['apply validation failure', 'POST', '/api/apply', { ops: [{ op: 'set_material', material: 'ground', base_color: [2, 0, 0, 1] }] }, 422, 'C_VALIDATION'],
    ];
    for (const [name, method, pathname, body, expectedStatus, expectedCode] of cases) {
      r = await request(method, pathname, body);
      check(`${name} -> ${expectedStatus} ${expectedCode}`, r.status === expectedStatus && r.json?.code === expectedCode && typeof r.json?.error === 'string', `status=${r.status} code=${r.json?.code}`);
    }
    r = await request('POST', '/api/apply', undefined, { 'Content-Type': 'application/json' });
    check('apply empty body -> 400 C_PARSE', r.status === 400 && r.json?.code === 'C_PARSE', `status=${r.status} code=${r.json?.code}`);
    // malformed JSON body (send raw string)
    const rawBad = await fetch(`${base}/api/prompt`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"text":' });
    const rawBadJson = await rawBad.json();
    check('malformed JSON -> 400 E_BAD_JSON', rawBad.status === 400 && rawBadJson.code === 'E_BAD_JSON', `status=${rawBad.status} code=${rawBadJson.code}`);

    // atomic rollback: first op valid, second op fails -> nothing changes
    const before = (await request('GET', '/api/state')).json;
    r = await request('POST', '/api/apply', {
      expected_revision: before.revision,
      ops: [
        { op: 'rename', id: 'hero_cube', name: 'ShouldNotStick' },
        { op: 'set_light', id: 'ghost', color: [1, 1, 1] },
      ],
    });
    const after = (await request('GET', '/api/state')).json;
    check(
      'mid-batch failure rolls back atomically',
      r.status === 422 &&
        r.json?.op_index === 1 &&
        after.revision === before.revision &&
        after.log.length === before.log.length &&
        after.undo_depth === before.undo_depth &&
        after.can_undo === before.can_undo,
      `status=${r.status} op_index=${r.json?.op_index} revision=${after.revision} logs=${after.log.length}/${before.log.length}`,
    );

    // ── multi-level undo + extra ops ───────────────────────────────────────
    r = await request('POST', '/api/apply', {
      expected_revision: 0,
      ops: [
        { op: 'spawn', id: 'marker', entity: { name: 'Marker', mesh: { primitive: 'cube', material: 'steel' }, transform: { translation: [0, 2, 0] } } },
        { op: 'set_transform', id: 'hero_cube', scale: [1.5, 1.5, 1.5] },
      ],
    });
    check('spawn + set_transform accepted', r.status === 200 && r.json.revision === 1 && r.json.outcome.diff.added_entities.includes('marker') && r.json.outcome.diff.changed_entities.includes('hero_cube'), `status=${r.status}`);
    r = await request('POST', '/api/apply', { expected_revision: 1, ops: [{ op: 'rename', id: 'marker', name: 'Marker 2' }] });
    check('second apply -> revision 2, undo depth 2', r.status === 200 && r.json.revision === 2 && r.json.undo_depth === 2);
    r = await request('POST', '/api/undo');
    check('undo #1 -> revision 1, depth 1', r.status === 200 && r.json.revision === 1 && r.json.undo_depth === 1);
    r = await request('POST', '/api/undo');
    check('undo #2 -> revision 0, marker removed', r.status === 200 && r.json.revision === 0 && r.json.undo_depth === 0 && !r.json.scene_summary.entity_ids.includes('marker'), `entities=${r.json?.scene_summary?.entities}`);

    r = await request('POST', '/api/apply', { ops: [{ op: 'spawn', id: 'bad id', entity: {} }] });
    check('spawn invalid id -> 422 C_ID', r.status === 422 && r.json.code === 'C_ID');
    r = await request('POST', '/api/apply', { ops: [{ op: 'set', path: 'revision', value: 99 }] });
    check('set revision forbidden -> 422 C_FORBIDDEN_PATH', r.status === 422 && r.json.code === 'C_FORBIDDEN_PATH');
    r = await request('POST', '/api/apply', { ops: [{ op: 'set', path: 'entities.hero_cube.transform.translation.1', value: 1.25 }] });
    check('set nested path works -> revision 1', r.status === 200 && r.json.revision === 1);
    r = await request('POST', '/api/undo');
    check('final cleanup undo -> revision 0', r.status === 200 && r.json.revision === 0);

    // ── routing / method errors ────────────────────────────────────────────
    r = await request('GET', '/api/apply');
    check('GET /api/apply -> 405 with Allow', r.status === 405 && r.json?.code === 'E_METHOD_NOT_ALLOWED' && (r.headers.get('allow') ?? '').includes('POST'), `status=${r.status}`);
    r = await request('GET', '/api/nope');
    check('unknown API -> 404 JSON', r.status === 404 && r.json?.code === 'E_NOT_FOUND', `status=${r.status}`);
    r = await request('GET', '/server.mjs');
    check('server.mjs is not served', r.status === 404, `status=${r.status}`);
    r = await request('GET', '/files/../server.mjs');
    check('path traversal is not served', r.status === 404, `status=${r.status}`);
    r = await request('GET', '/nope.txt');
    check('unknown static -> 404 JSON', r.status === 404 && typeof r.json?.error === 'string', `status=${r.status}`);

    const finalState = (await request('GET', '/api/state')).json;
    check('final state back at revision 0 with audit history', finalState.revision === 0 && finalState.can_undo === false && finalState.log.some((e) => e.event === 'apply') && finalState.log.some((e) => e.event === 'undo'), `logs=${finalState.log.length}`);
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

main().catch((error) => {
  console.error('\nSMOKE TEST ERROR:', error?.stack ?? error);
  process.exitCode = 1;
});
