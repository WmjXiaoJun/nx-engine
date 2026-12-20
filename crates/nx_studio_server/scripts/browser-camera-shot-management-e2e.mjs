#!/usr/bin/env node
/**
 * browser-camera-shot-management-e2e.mjs — real-Chrome E2E for P2-27:
 * camera shot management (localStorage only, no scene revision): rename inline
 * (empty rejected, cancel), update pose from the current camera, duplicate
 * after source, move up/down with end buttons disabled; order persists reload.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-shot-management-e2e.mjs http://127.0.0.1:4170
 *
 * Verifies:
 *   - record shot1 + F frame + record 近景 (shot2); baseline rev 1
 *   - rename shot1 → 广角 via inline form (prefill, save, list/strip/localStorage)
 *   - rename empty rejected (镜头名不能为空, form stays, name unchanged), cancel
 *   - update shot1 from current camera (shot2 pose): name/duration preserved,
 *     localStorage pose == shot2, shot1 CURRENT, log, rev unchanged
 *   - duplicate shot1: [广角, 广角 副本, 近景], new id, same pose/duration,
 *     log; move 近景 up → [广角, 近景, 广角 副本]; up disabled on first,
 *     down disabled on last, log 上移 3 → 2, list+DATA order
 *   - rev remains 1 throughout; reload keeps order/names/poses
 *   - no JS/console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9360), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4170').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9360);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-shot-management-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });

const checks = [];
let failed = 0;
function check(name, cond, detail = '') {
  checks.push({ name, ok: Boolean(cond), detail });
  if (!cond) failed += 1;
  console.log(`${cond ? 'PASS' : 'FAIL'}  ${name}${!cond && detail ? `  ${detail}` : ''}`);
}
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class Cdp {
  constructor(wsUrl) {
    this.nextId = 1;
    this.pending = new Map();
    this.events = [];
    this.ws = new WebSocket(wsUrl);
    this.ws.addEventListener('message', (event) => {
      const message = JSON.parse(event.data);
      if (message.id && this.pending.has(message.id)) {
        const { resolve, reject } = this.pending.get(message.id);
        this.pending.delete(message.id);
        if (message.error) reject(new Error(`CDP error: ${JSON.stringify(message.error)}`));
        else resolve(message.result);
      } else if (message.method) this.events.push(message);
    });
  }
  async open() {
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', () => reject(new Error('CDP websocket failed')), { once: true });
    });
  }
  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id);
          reject(new Error(`CDP timeout: ${method}`));
        }
      }, 60000);
      this.pending.set(id, {
        resolve: (value) => { clearTimeout(timer); resolve(value); },
        reject: (error) => { clearTimeout(timer); reject(error); },
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async evaluate(expression) {
    const result = await this.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(`evaluate failed: ${JSON.stringify(result.exceptionDetails.exception?.description ?? result.exceptionDetails)}`);
    return result.result.value;
  }
  async screenshot(name) {
    const result = await this.send('Page.captureScreenshot', { format: 'png' });
    const file = path.join(OUT_DIR, name);
    fs.writeFileSync(file, Buffer.from(result.data, 'base64'));
    return file;
  }
}
async function waitFor(cdp, label, expression, timeoutMs = 20000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {}
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function waitScene(predicate, label, timeoutMs = 90000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const response = await fetch(`${BASE}/api/scene`);
    if (response.ok) {
      const scene = await response.json();
      if (predicate(scene)) return scene;
    }
    await sleep(150);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(160);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
}
async function findPageTarget() {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      const page = targets.find((t) => t.type === 'page' && (t.url ?? '').startsWith(BASE)) ?? targets.find((t) => t.type === 'page');
      if (page?.webSocketDebuggerUrl) return page;
    } catch {}
    await sleep(250);
  }
  throw new Error('could not find Chrome page target');
}
function camOf(scene) {
  const entities = scene.scene.entities;
  const active = Object.entries(entities).filter(([, e]) => e?.camera).find(([, e]) => e.camera.active === true) ?? Object.entries(entities).find(([, e]) => e?.camera);
  if (!active) return null;
  const tf = active[1].transform;
  return { id: active[0], translation: tf.translation.slice(0, 3), rotation: tf.rotation_euler_deg.slice(0, 3) };
}
function camEqual(a, b, eps = 1e-3) {
  return !!a && !!b && a.translation.every((v, i) => Math.abs(v - b.translation[i]) < eps) && a.rotation.every((v, i) => Math.abs(v - b.rotation[i]) < eps);
}
async function sceneKey(cdp) {
  const state = await readState();
  return String(state.scene_summary?.id ?? state.server?.scene_summary?.id ?? '');
}
async function shotStore(cdp, key) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem('nx.studio.shots.v1') || 'null'); return raw?.scenes?.[${JSON.stringify(key)}] ?? null; } catch { return null; } })()`);
}
async function fillInput(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function namesInDom(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#sequencer-body .shot-jump strong')).map((n) => n.textContent.trim())`);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-12).map((n) => n.textContent.trim()).join(' | ')`);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== camera shot management E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const key = await sceneKey(cdp);
  const base = await readScene();
  const cam0 = camOf(base);

  // ── two shots: 镜头 1 at initial, 近景 after F ─────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot section ready', `!!document.querySelector('#shot-record') && !!document.querySelector('.shot-section')`, 10000);
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  let shots = await shotStore(cdp, key);
  const id1 = shots[0].id;
  await pressKey(cdp, 'f');
  const framed = await waitScene((scene) => scene.revision >= 1 && !camEqual(camOf(scene), cam0), 'F frame-selected moves camera', 90000);
  await waitIdle(cdp);
  const cam1 = camOf(framed);
  const baseRev = framed.revision;
  await fillInput(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 2 recorded', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  shots = await shotStore(cdp, key);
  const id2 = shots[1].id;
  check('two shots recorded (镜头 1 + 近景), scene rev baseline kept', shots.length === 2 && shots[0].name === '镜头 1' && shots[1].name === '近景' && (await readScene()).revision === baseRev, JSON.stringify({ names: shots.map((s) => s.name), baseRev }));

  // ── rename shot 1 → 广角 (inline form) ────────────────────────────────────
  await click(cdp, `.shot-rename[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'rename form open prefilled', `!!document.querySelector('#shot-rename-form') && document.querySelector('#shot-rename-input')?.value === '镜头 1'`, 6000);
  await fillInput(cdp, '#shot-rename-input', '广角');
  await click(cdp, '#shot-rename-save');
  await waitFor(cdp, 'shot 1 renamed 广角', `document.querySelector('.shot-item[data-shot-id="${id1}"] .shot-jump strong')?.textContent.trim() === '1. 广角' && !document.querySelector('#shot-rename-form')`, 6000);
  shots = await shotStore(cdp, key);
  check('rename shot 1 镜头 1 → 广角 (list, strip, localStorage; pose/duration unchanged)', shots[0].name === '广角' && camEqual(shots[0], cam0) && shots[0].duration_s === 1.5 && await cdp.evaluate(`document.querySelector('.shot-strip-name')?.textContent === '广角'`) && (await logs(cdp)).includes('已重命名镜头「镜头 1」→「广角」'));

  // ── empty rename rejected, cancel ────────────────────────────────────────
  await click(cdp, `.shot-rename[data-shot-id="${id2}"]`);
  await waitFor(cdp, 'rename form for shot 2', `document.querySelector('#shot-rename-input')?.value === '近景'`, 6000);
  await fillInput(cdp, '#shot-rename-input', '   ');
  await click(cdp, '#shot-rename-save');
  await waitFor(cdp, 'empty rename error', `document.querySelector('#shot-error')?.hidden === false && document.querySelector('#shot-error')?.textContent.includes('镜头名不能为空')`, 6000);
  shots = await shotStore(cdp, key);
  check('empty rename is rejected (镜头名不能为空, form stays, name still 近景)', shots[1].name === '近景' && await cdp.evaluate(`!!document.querySelector('#shot-rename-form')`));
  await click(cdp, '#shot-rename-cancel');
  await waitFor(cdp, 'rename form cancelled', `!document.querySelector('#shot-rename-form')`, 5000);

  // ── update shot 1 pose from current camera (shot 2 pose) ──────────────────
  await click(cdp, `.shot-update[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'shot 1 updated to current pose', `document.querySelector('.shot-item[data-shot-id="${id1}"]')?.classList.contains('is-current') === true`, 6000);
  shots = await shotStore(cdp, key);
  check('更新视角 copies current camera pose into shot 1 (name 广角/duration kept, current view matches)', camEqual(shots[0], cam1) && shots[0].name === '广角' && shots[0].duration_s === 1.5 && camEqual(camOf(await readScene()), cam1) && (await logs(cdp)).includes('已用当前视角更新镜头「广角」'));
  check('management operations do not change scene revision', (await readScene()).revision === baseRev, `rev=${(await readScene()).revision}`);

  // ── duplicate shot 1 → 广角 副本 after source ─────────────────────────────
  await click(cdp, `.shot-duplicate[data-shot-id="${id1}"]`);
  await waitFor(cdp, '3 shots after duplicate', `document.querySelectorAll('.shot-item').length === 3`, 6000);
  shots = await shotStore(cdp, key);
  const copyId = shots[1].id;
  let domNames = await namesInDom(cdp);
  check('duplicate inserts 广角 副本 right after shot 1 with new id + same pose/duration', shots[1].name === '广角 副本' && copyId !== id1 && copyId !== id2 && camEqual(shots[1], shots[0]) && shots[1].duration_s === shots[0].duration_s && JSON.stringify(domNames) === JSON.stringify(['1. 广角', '2. 广角 副本', '3. 近景']) && (await logs(cdp)).includes('已复制镜头「广角」→「广角 副本」'), JSON.stringify({ domNames, names: shots.map((s) => s.name) }));
  screenshots.done = await cdp.screenshot('shot-management-done.png');

  // ── reorder 近景 up: [广角, 近景, 广角 副本] ──────────────────────────────
  await click(cdp, `.shot-move[data-shot-id="${id2}"][data-direction="up"]`);
  await waitFor(cdp, '近景 moved up', `JSON.stringify(Array.from(document.querySelectorAll('#sequencer-body .shot-jump strong')).map((n) => n.textContent.trim())) === JSON.stringify(['1. 广角', '2. 近景', '3. 广角 副本'])`, 6000);
  shots = await shotStore(cdp, key);
  domNames = await namesInDom(cdp);
  const stripNames = await cdp.evaluate(`Array.from(document.querySelectorAll('.shot-strip-name')).map((n) => n.textContent)`);
  check('下移/上移 reorders [广角, 近景, 广角 副本] in localStorage + list + strip; log 上移 3 → 2', JSON.stringify(shots.map((s) => s.name)) === JSON.stringify(['广角', '近景', '广角 副本']) && JSON.stringify(stripNames) === JSON.stringify(['广角', '近景', '广角 副本']) && (await logs(cdp)).includes('镜头「近景」已上移：第 3 → 2 位'));
  check('move buttons disabled at ends (first ↑ disabled, last ↓ disabled)', await cdp.evaluate(`document.querySelector('.shot-move[data-shot-id="${id1}"][data-direction="up"]')?.disabled === true && document.querySelector('.shot-move[data-shot-id="${copyId}"][data-direction="down"]')?.disabled === true && document.querySelector('.shot-move[data-shot-id="${copyId}"][data-direction="up"]')?.disabled === false`));
  check('reordering did not change revision', (await readScene()).revision === baseRev);

  // ── reload: shots/order/name/pose persist ────────────────────────────────
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'managed shots persist after reload', `document.querySelectorAll('.shot-item').length === 3`, 10000);
  const reloadedNames = await namesInDom(cdp);
  shots = await shotStore(cdp, key);
  check('after reload order remains [广角, 近景, 广角 副本] and poses/name persisted', JSON.stringify(reloadedNames) === JSON.stringify(['1. 广角', '2. 近景', '3. 广角 副本']) && camEqual(shots[0], cam1) && camEqual(shots[1], cam1) && camEqual(shots[2], cam1) && shots[0].name === '广角', JSON.stringify({ reloadedNames, names: shots.map((s) => s.name) }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-shot-management-e2e-result.json'), `${JSON.stringify({ base: BASE, key, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CAMERA SHOT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera shot management E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA SHOT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
}
process.exit(failed === 0 ? 0 : 1);
