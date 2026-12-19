#!/usr/bin/env node
// Real-backend smoke for the NX MCP bridge.
//
//   node crates/nx_mcp/scripts/mcp-smoke.mjs --url http://127.0.0.1:4199 [--full]
//
// Start nx-studio-server first (fresh scene), build nx-mcp, then run this.
// It speaks MCP stdio to target/debug/nx-mcp(.exe), applies a rename through
// the CAS transaction, verifies it, checks a stale-CAS rejection, undoes it,
// checkpoints/restores, reads the PNG as MCP image content and (with --full)
// bakes a runtime preview and reads a preview frame too.
import { spawn } from 'node:child_process';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
const args = process.argv.slice(2);
const urlIndex = args.indexOf('--url');
const url = urlIndex >= 0 ? args[urlIndex + 1] : 'http://127.0.0.1:4199';
const full = args.includes('--full');
const exe = path.join(ROOT, 'target', 'debug', process.platform === 'win32' ? 'nx-mcp.exe' : 'nx-mcp');

const child = spawn(exe, ['--url', url], { stdio: ['pipe', 'pipe', 'pipe'] });
child.stderr.setEncoding('utf8');
child.stderr.on('data', (chunk) => process.stderr.write(chunk));
const pending = new Map();
let nextId = 1;
let failed = false;
const failures = [];
function fail(message) {
  failed = true;
  failures.push(message);
  console.error('FAIL', message);
}
function ok(message) {
  console.log('ok  ', message);
}
const lines = readline.createInterface({ input: child.stdout });
lines.on('line', (line) => {
  if (!line.trim()) return;
  let message;
  try {
    message = JSON.parse(line);
  } catch (error) {
    fail(`non-JSON stdout: ${line.slice(0, 200)}`);
    return;
  }
  const entry = pending.get(message.id);
  if (entry) {
    pending.delete(message.id);
    clearTimeout(entry.timer);
    entry.resolve(message);
  }
});
child.on('error', (error) => fail(`spawn ${exe}: ${error.message}`));

function rpc(method, params, timeoutMs = 30000) {
  const id = nextId++;
  const request = { jsonrpc: '2.0', id, method };
  if (params !== undefined) request.params = params;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`timeout waiting for ${method}`));
    }, timeoutMs);
    pending.set(id, { resolve, timer });
    child.stdin.write(`${JSON.stringify(request)}\n`);
  });
}
async function callTool(name, toolArgs = {}, timeoutMs = 30000) {
  const reply = await rpc('tools/call', { name, arguments: toolArgs }, timeoutMs);
  if (reply.error) throw new Error(`tools/call ${name}: ${JSON.stringify(reply.error)}`);
  return reply.result;
}
function toolJson(result, label) {
  if (result.isError) throw new Error(`${label} isError: ${result.content?.[0]?.text}`);
  const text = result.content?.find((item) => item.type === 'text')?.text ?? '{}';
  return JSON.parse(text);
}
function assert(condition, message) {
  if (condition) ok(message);
  else fail(message);
}

try {
  const init = await rpc('initialize', {
    protocolVersion: '2025-06-18',
    capabilities: {},
    clientInfo: { name: 'nx-mcp-smoke', version: '1.0.0' },
  });
  assert(init.result?.serverInfo?.name === 'nx-studio-mcp', 'initialize: serverInfo');
  assert(init.result?.protocolVersion === '2025-06-18', 'initialize: protocolVersion echoed');
  child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);

  const list = await rpc('tools/list');
  const names = (list.result?.tools ?? []).map((tool) => tool.name);
  for (const required of ['nx_get_scene', 'nx_apply', 'nx_undo', 'nx_redo', 'nx_checkpoint', 'nx_restore', 'nx_runtime_preview', 'nx_get_screenshot', 'nx_list_models']) {
    assert(names.includes(required), `tools/list has ${required}`);
  }

  const sceneResult = toolJson(await callTool('nx_get_scene'), 'nx_get_scene');
  const entityIds = Object.keys(sceneResult.scene?.entities ?? {});
  const targetId = entityIds.includes('hero_cube') ? 'hero_cube' : entityIds[0];
  const originalName = sceneResult.scene.entities[targetId]?.name;
  const revision = sceneResult.revision;
  const generation = sceneResult.generation;
  assert(typeof revision === 'number' && typeof generation === 'number', `scene CAS revision=${revision} generation=${generation}`);
  assert(typeof originalName === 'string', `target entity ${targetId} has name "${originalName}"`);

  const stale = await callTool('nx_apply', {
    ops: [{ op: 'rename', id: targetId, name: 'stale' }],
    expected_revision: revision - 1 < 0 ? 99 : revision - 1,
    expected_generation: generation,
  });
  assert(stale.isError === true, 'stale expected_revision is rejected as a tool error');
  assert((stale.content?.[0]?.text ?? '').includes('C_REVISION') || (stale.content?.[0]?.text ?? '').includes('409'), 'stale rejection carries C_REVISION/409');

  const newName = `MCP smoke ${Date.now()}`;
  const applied = await callTool('nx_apply', {
    ops: [{ op: 'rename', id: targetId, name: newName }],
    expected_revision: revision,
    expected_generation: generation,
  });
  assert(!applied.isError, 'nx_apply rename succeeds');
  const appliedJson = toolJson(applied, 'nx_apply');
  assert(JSON.stringify(appliedJson).includes('revision'), 'apply response includes revision/data');

  let after = toolJson(await callTool('nx_get_scene'), 'nx_get_scene after apply');
  assert(after.scene.entities[targetId].name === newName, 'scene reflects renamed entity');
  assert(after.revision > revision, `revision advanced to ${after.revision}`);

  const undone = await callTool('nx_undo');
  assert(!undone.isError, 'nx_undo succeeds');
  after = toolJson(await callTool('nx_get_scene'), 'nx_get_scene after undo');
  assert(after.scene.entities[targetId].name === originalName, 'undo restores original name');

  const checkpoint = await callTool('nx_checkpoint', { label: 'mcp smoke checkpoint' });
  assert(!checkpoint.isError, 'nx_checkpoint succeeds');
  after = toolJson(await callTool('nx_get_scene'), 'nx_get_scene after checkpoint');
  const checkpoints = after.checkpoints ?? [];
  const checkpointId = checkpoints[checkpoints.length - 1]?.id;
  assert(typeof checkpointId === 'string' && checkpointId.length > 0, `checkpoint id ${checkpointId}`);
  if (checkpointId) {
    const restored = await callTool('nx_restore', { id: checkpointId });
    assert(!restored.isError, `nx_restore ${checkpointId} succeeds`);
    after = toolJson(await callTool('nx_get_scene'), 'nx_get_scene after restore');
    assert(after.scene.entities[targetId].name === originalName, 'restore keeps/returns original name');
  }

  const shot = await callTool('nx_get_screenshot', { which: 'after' });
  const image = shot.content?.find((item) => item.type === 'image');
  assert(!shot.isError && image && image.mimeType === 'image/png', 'nx_get_screenshot returns MCP image/png content');
  assert(image && image.data && image.data.length > 1000, `screenshot base64 size ${image?.data?.length}`);
  assert((shot.content?.find((item) => item.type === 'text')?.text ?? '').includes('/files/after.png'), 'screenshot includes Studio path');

  const models = toolJson(await callTool('nx_list_models'), 'nx_list_models');
  assert(Array.isArray(models.models), `nx_list_models returned ${models.models?.length} entries`);
  const diagnostics = await callTool('nx_get_diagnostics');
  assert(!diagnostics.isError, 'nx_get_diagnostics succeeds');

  if (full) {
    const preview = await callTool('nx_runtime_preview', {}, 240000);
    assert(!preview.isError, 'nx_runtime_preview succeeds');
    const previewJson = toolJson(preview, 'nx_runtime_preview');
    assert(Array.isArray(previewJson.frames) && previewJson.frames.length > 0, `preview frames ${previewJson.frames?.length}`);
    const frameShot = await callTool('nx_get_screenshot', { which: 'preview', frame: 0 });
    const frameImage = frameShot.content?.find((item) => item.type === 'image');
    assert(!frameShot.isError && frameImage && frameImage.mimeType === 'image/png', 'nx_get_screenshot preview frame-000.png');
  }

  console.log(failed ? `\nMCP SMOKE FAILED (${failures.length} failures)` : '\nMCP SMOKE PASSED');
} catch (error) {
  failed = true;
  console.error('\nMCP SMOKE ERROR:', error.stack || error.message);
} finally {
  try {
    child.stdin.end();
  } catch {}
  await new Promise((resolve) => {
    const timer = setTimeout(() => {
      child.kill();
      resolve();
    }, 3000);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
  process.exit(failed ? 1 : 0);
}
