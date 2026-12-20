#!/usr/bin/env node
/**
 * browser-camera-shots-e2e.mjs — real-Chrome E2E for P2-20 camera shot bookmarks:
 * Sequencer "相机镜头" section on a scene without animations; record active
 * camera view (default + named); shot strip/list; F frame-selected changes the
 * camera; jump via list and strip (apply + undo); next-shot step; delete shot;
 * localStorage persistence across reload; no JS errors.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-shots-e2e.mjs http://127.0.0.1:4178
 *
 * Verifies:
 *   - Sequencer opens on orbit (0 clips) and shows 相机镜头; empty hint
 *   - record default → 镜头 1 (camera id + translation/rotation = authored
 *     active camera), localStorage nx.studio.shots.v1.scenes[<scene id>] = 1,
 *     shot marked CURRENT
 *   - F frames selected hero → camera changes; CURRENT clears; record 近景 →
 *     2 shots in strip/list and localStorage
 *   - jump shot 1 via list: rev increases, camera returns to shot 1, CURRENT =
 *     shot 1, transcript 已跳转镜头; undo restores shot 2 camera and CURRENT
 *   - jump shot 1 via strip marker; #shot-next → shot 2; CURRENT follows
 *   - delete shot 2: 1 shot remains, localStorage 1, camera unchanged
 *   - reload: 1 shot persists (name/values), jump via marker still works
 *   - delete last shot: list empty/hint, localStorage scene entry removed
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9352), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4178').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9352);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-shots-e2e');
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
    await sleep(120);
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
  await sleep(170);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(180);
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

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== camera shots E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);
  const key = await sceneKey(cdp);
  const base = await readScene();
  const cam0 = camOf(base);
  const baseKeys = Object.keys(base.scene.animations ?? {});
  check('orbit scene has no animation clips and an active camera with authored transform', baseKeys.length === 0 && !!cam0, JSON.stringify({ baseKeys, cam0 }));

  // ── open Sequencer (no clips) → shots section ──────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot section on no-animation scene', `!!document.querySelector('#sequencer-body .shot-section') && !!document.querySelector('#shot-record') && !!document.querySelector('#shot-empty') && !!document.querySelector('#sequencer-body .sequencer-root')`, 10000);
  const emptyState = await cdp.evaluate(`({ meta: document.querySelector('#sequencer-meta')?.textContent.trim(), empty: document.querySelector('#shot-empty')?.hidden === false, items: document.querySelectorAll('.shot-item').length, markers: document.querySelectorAll('.shot-marker').length })`);
  check('Sequencer on orbit shows 0 片段 · 0 镜头 and the empty camera-shot hint', emptyState.meta.includes('0 片段') && emptyState.meta.includes('0 镜头') && emptyState.empty && emptyState.items === 0 && emptyState.markers === 0, JSON.stringify(emptyState));
  const screenshots = { empty: await cdp.screenshot('camera-shots-empty.png') };

  // ── record default shot 1 ──────────────────────────────────────────────────
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1 && document.querySelectorAll('.shot-marker').length === 1`, 6000);
  const store1 = await shotStore(cdp, key);
  const s1 = store1?.[0];
  check('record captures active camera id + translation/rotation into localStorage nx.studio.shots.v1', Array.isArray(store1) && store1.length === 1 && s1.name === '镜头 1' && s1.cameraId === cam0.id && camEqual(s1, cam0) && typeof s1.id === 'string', JSON.stringify({ s1, key }));
  check('new shot is marked CURRENT and the strip/list show it', await cdp.evaluate(`document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(s1.id)} && document.querySelector('.shot-marker.is-current')?.dataset.shotId === ${JSON.stringify(s1.id)}`));
  check('recording a shot does not change scene revision', (await readScene()).revision === base.revision);
  screenshots.recorded = await cdp.screenshot('camera-shots-recorded.png');

  // ── F frame-selected changes camera; CURRENT clears; record named shot 2 ───
  const id1 = s1.id;
  await pressKey(cdp, 'f');
  const frameScene = await waitScene((scene) => scene.revision >= 1 && !camEqual(camOf(scene), cam0), 'F frame-selected moves camera', 90000);
  await waitIdle(cdp);
  const cam1 = camOf(frameScene);
  await waitFor(cdp, 'no shot matches after camera moved', `document.querySelectorAll('.shot-item.is-current').length === 0`, 6000);
  await fillInput(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 2 recorded', `document.querySelectorAll('.shot-item').length === 2 && document.querySelectorAll('.shot-marker').length === 2`, 6000);
  const store2 = await shotStore(cdp, key);
  const shot2 = store2?.[1];
  check('named shot 2 近景 captures the framed camera view (2 shots in localStorage)', Array.isArray(store2) && store2.length === 2 && shot2.name === '近景' && shot2.cameraId === cam1.id && camEqual(shot2, cam1), JSON.stringify({ shot2, cam1 }));
  check('after recording shot 2 it is CURRENT (shot 1 is not)', await cdp.evaluate(`document.querySelectorAll('.shot-item.is-current').length === 1 && document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(shot2.id)}`));
  screenshots.two = await cdp.screenshot('camera-shots-two.png');

  // ── jump shot 1 via list: apply + undo ─────────────────────────────────────
  const beforeJumpRev = (await readScene()).revision;
  await click(cdp, `.shot-jump[data-shot-id="${id1}"]`);
  const jumped1 = await waitScene((scene) => scene.revision > beforeJumpRev && camEqual(camOf(scene), cam0), 'jump to shot 1 via list', 90000);
  await waitIdle(cdp);
  check('list jump applies shot 1 camera (rev increases, camera matches shot 1, CURRENT = shot 1)', await cdp.evaluate(`document.querySelectorAll('.shot-item.is-current').length === 1 && document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(id1)}`), JSON.stringify({ rev: jumped1.revision }));
  const tail = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('jump transcript says 已跳转镜头 with apply undo hint', tail.includes('已跳转镜头「镜头 1」') && tail.includes('apply 可 undo'), tail);
  await click(cdp, '#undo-btn');
  await waitScene((scene) => camEqual(camOf(scene), cam1), 'undo jump restores shot 2 camera', 60000);
  await waitIdle(cdp);
  check('one undo restores the shot 2 camera and CURRENT moves to shot 2', await cdp.evaluate(`document.querySelectorAll('.shot-item.is-current').length === 1 && document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(shot2.id)}`));
  screenshots.jumped = await cdp.screenshot('camera-shots-jumped.png');

  // ── jump via strip marker; then next shot step ────────────────────────────
  const revBeforeMarker = (await readScene()).revision;
  await click(cdp, `.shot-marker[data-shot-id="${id1}"]`);
  await waitScene((scene) => scene.revision > revBeforeMarker && camEqual(camOf(scene), cam0), 'jump shot 1 via strip marker', 90000);
  await waitIdle(cdp);
  check('strip marker jump goes to shot 1 and marks it CURRENT', await cdp.evaluate(`document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(id1)}`));
  const revBeforeNext = (await readScene()).revision;
  await click(cdp, '#shot-next');
  await waitScene((scene) => scene.revision > revBeforeNext && camEqual(camOf(scene), cam1), 'next-shot step to shot 2', 90000);
  await waitIdle(cdp);
  check('#shot-next steps to shot 2 and marks it CURRENT', await cdp.evaluate(`document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(shot2.id)}`));

  // ── delete shot 2 ──────────────────────────────────────────────────────────
  await click(cdp, `.shot-delete[data-shot-id="${shot2.id}"]`);
  await waitFor(cdp, 'shot 2 deleted', `document.querySelectorAll('.shot-item').length === 1 && document.querySelectorAll('.shot-marker').length === 1`, 6000);
  const storeAfterDel = await shotStore(cdp, key);
  check('delete removes shot 2 from UI + localStorage; shot 1 remains; camera stays on shot 2 view (not CURRENT)', Array.isArray(storeAfterDel) && storeAfterDel.length === 1 && storeAfterDel[0].id === id1 && camEqual(camOf(await readScene()), cam1) && await cdp.evaluate(`document.querySelectorAll('.shot-item.is-current').length === 0`));

  // ── reload: shot 1 persists; jump still works ─────────────────────────────
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded with orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, '1 shot persists after reload', `document.querySelectorAll('.shot-item').length === 1 && document.querySelectorAll('.shot-marker').length === 1 && document.querySelector('.shot-jump')?.dataset.shotId === ${JSON.stringify(id1)}`, 12000);
  check('shot 1 persists across reload (name + CURRENT not set because camera is on shot 2 view)', await cdp.evaluate(`document.querySelector('.shot-item strong')?.textContent.trim() === '1. 镜头 1' && document.querySelectorAll('.shot-item.is-current').length === 0`));
  const revAfterReload = (await readScene()).revision;
  await click(cdp, `.shot-marker[data-shot-id="${id1}"]`);
  await waitScene((scene) => camEqual(camOf(scene), cam0), 'jump persisted shot 1 after reload', 90000);
  await waitIdle(cdp);
  check('persisted shot 1 can still be jumped to after reload (camera matches, CURRENT = shot 1)', await cdp.evaluate(`document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(id1)}`), JSON.stringify({ revAfterReload }));

  // ── delete last shot ───────────────────────────────────────────────────────
  await click(cdp, `.shot-delete[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'all shots deleted', `document.querySelectorAll('.shot-item').length === 0 && !!document.querySelector('#shot-empty')`, 6000);
  const storeEmpty = await shotStore(cdp, key);
  check('deleting the last shot removes the scene entry and shows the empty hint', storeEmpty === null || (Array.isArray(storeEmpty) && storeEmpty.length === 0), JSON.stringify(storeEmpty));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-shots-e2e-result.json'), `${JSON.stringify({ base: BASE, key, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CAMERA SHOTS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera shots E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA SHOTS E2E pass=${checks.length - failed} fail=${failed}`);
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
