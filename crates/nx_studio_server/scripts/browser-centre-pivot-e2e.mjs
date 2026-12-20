#!/usr/bin/env node
/**
 * browser-centre-pivot-e2e.mjs — real-Chrome E2E for P2-22 centre pivot:
 * gizmo pivot toggle (#gizmo-pivot-btn 枢轴: 选择 ⇄ 枢轴: 中心). With a 2-entity
 * selection [ice_cube, steel_sphere] (primary steel), centre mode must place the
 * gizmo/marker at the average of the unlocked selected origins, rotate both
 * entities + positions around that centre (average invariant, primary moves),
 * keep the 10° snap and undo exactly; toggling back puts the gizmo at primary.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-centre-pivot-e2e.mjs http://127.0.0.1:4176
 *
 * Env: CHROME_PATH, CDP_PORT (default 9354), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4176').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9354);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/centre-pivot-e2e');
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
  async mouseDrag(x1, y1, x2, y2, steps = 10) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
    for (let i = 1; i <= steps; i += 1) {
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1 + ((x2 - x1) * i) / steps, y: y1 + ((y2 - y1) * i) / steps, button: 'left', buttons: 1 });
      await sleep(28);
    }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', buttons: 0, clickCount: 1 });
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
async function waitScene(predicate, label, timeoutMs = 60000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const response = await fetch(`${BASE}/api/scene`);
    if (response.ok) {
      const scene = await response.json();
      if (predicate(scene)) return scene;
    }
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function getScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(170);
}
async function shiftRowClick(cdp, id) {
  await cdp.evaluate(`(() => { const row = document.querySelector('#entity-list .entity-row[data-entity-id=${JSON.stringify(id)}]'); row?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey: true })); })()`);
  await sleep(170);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
function entityState(scene, id) {
  const tf = scene.scene.entities[id].transform ?? {};
  return { t: (tf.translation ?? [0, 0, 0]).slice(0, 3), r: (tf.rotation_euler_deg ?? [0, 0, 0]).slice(0, 3), s: (tf.scale ?? [1, 1, 1]).slice(0, 3) };
}
function avg(a, b) { return a.map((v, i) => (v + b[i]) / 2); }
function dist(a, b) { return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]); }
function sameVec(a, b, eps = 1e-4) { return a.every((v, i) => Math.abs(v - b[i]) < eps); }
async function gizmoGeometry(cdp) {
  return cdp.evaluate(`(() => {
    const c = document.querySelector('#gizmo-selection-marker circle');
    const ax = document.querySelector('#gizmo-axis-x');
    return {
      marker: c ? { x: Number(c.getAttribute('cx')), y: Number(c.getAttribute('cy')) } : null,
      axis: ax ? { x: Number(ax.getAttribute('x1')), y: Number(ax.getAttribute('y1')) } : null,
      pivotText: document.querySelector('#gizmo-pivot-btn')?.textContent.trim() ?? '',
      pivotPressed: document.querySelector('#gizmo-pivot-btn')?.getAttribute('aria-pressed') ?? '',
      pivotMode: document.querySelector('#gizmo-pivot-btn')?.dataset.pivotMode ?? '',
      selected: document.querySelectorAll('#entity-list .entity-row.is-selected').length,
      primary: document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId ?? null,
    };
  })()`);
}

let cdp = null;
const screenshots = {};
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== centre pivot E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);

  // select ice_cube then Shift-click steel_sphere → [ice, steel], primary steel
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await shiftRowClick(cdp, 'steel_sphere');
  await waitFor(cdp, 'group [ice, steel] pivot steel', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere' && !!document.querySelector('#gizmo-axis-x')`, 10000);
  await sleep(350);
  const base = await getScene();
  const baseIce = entityState(base, 'ice_cube');
  const baseSteel = entityState(base, 'steel_sphere');
  const centreBefore = avg(baseIce.t, baseSteel.t);
  const beforeToggle = await gizmoGeometry(cdp);
  check('two entities selected, primary steel_sphere; pivot toggle starts at 枢轴: 选择', beforeToggle.selected === 2 && beforeToggle.primary === 'steel_sphere' && beforeToggle.pivotText === '枢轴: 选择' && beforeToggle.pivotPressed === 'false' && beforeToggle.pivotMode === 'selection', JSON.stringify(beforeToggle));
  check('selection-mode gizmo axes start at the primary entity origin (marker)', !!beforeToggle.axis && !!beforeToggle.marker && Math.abs(beforeToggle.axis.x - beforeToggle.marker.x) < 1.2 && Math.abs(beforeToggle.axis.y - beforeToggle.marker.y) < 1.2, JSON.stringify(beforeToggle));

  // ── toggle centre pivot: marker/axes move to average of the two origins ───
  await click(cdp, '#gizmo-pivot-btn');
  await waitFor(cdp, 'centre pivot active', `document.querySelector('#gizmo-pivot-btn')?.textContent.trim() === '枢轴: 中心' && document.querySelector('#gizmo-pivot-btn')?.getAttribute('aria-pressed') === 'true' && document.querySelector('#gizmo-pivot-btn')?.dataset.pivotMode === 'center'`, 5000);
  await sleep(250);
  const afterToggle = await gizmoGeometry(cdp);
  check('toggling centre pivot moves marker+axes to the selection centre (not primary origin)', !!afterToggle.axis && !!afterToggle.marker && Math.abs(afterToggle.axis.x - afterToggle.marker.x) < 1.2 && Math.abs(afterToggle.axis.y - afterToggle.marker.y) < 1.2 && Math.hypot(afterToggle.marker.x - beforeToggle.marker.x, afterToggle.marker.y - beforeToggle.marker.y) > 5, JSON.stringify({ beforeToggle, afterToggle }));
  check('pivot toggle does not change scene revision', (await getScene()).revision === base.revision);
  const overlayCentre = await cdp.evaluate(`document.querySelector('#viewport-selection-label')?.textContent.trim() ?? ''`);
  check('viewport overlay reports the centre pivot mode', overlayCentre === '2 selected · pivot 中心 (primary steel_sphere)', overlayCentre);
  const tailPivot = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript logs 枢轴模式：选择中心', tailPivot.includes('枢轴模式：选择中心'), tailPivot);
  screenshots.center = await cdp.screenshot('centre-pivot-enabled.png');

  // ── rotate both around centre via world Y ring ─────────────────────────────
  await click(cdp, '#gizmo-rotate-btn');
  await waitFor(cdp, 'rotate tool with Y ring', `document.querySelector('#gizmo-rotate-btn')?.classList.contains('is-active') && !!document.querySelector('#gizmo-ring-y')`, 8000);
  await sleep(250);
  const rotateStart = await cdp.evaluate(`(() => {
    const path = document.querySelector('#gizmo-ring-y');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    const c = document.querySelector('#gizmo-selection-marker circle');
    const hx = Number(path.getAttribute('data-hit-x'));
    const hy = Number(path.getAttribute('data-hit-y'));
    const cx = Number(c.getAttribute('cx'));
    const cy = Number(c.getAttribute('cy'));
    let rx = hx - cx; let ry = hy - cy;
    const rl = Math.hypot(rx, ry) || 1;
    rx /= rl; ry /= rl;
    const tx = -ry; const ty = rx;
    return { x: ir.left + hx, y: ir.top + hy, x2: ir.left + hx + tx * 40, y2: ir.top + hy + ty * 40 };
  })()`);
  await cdp.mouseDrag(rotateStart.x, rotateStart.y, rotateStart.x2, rotateStart.y2, 10);
  const rotated = await waitScene((scene) => scene.revision >= 1 && Math.abs(entityState(scene, 'steel_sphere').r[1] - baseSteel.r[1]) >= 9, 'centre pivot rotate apply', 90000);
  await waitIdle(cdp);
  const afterIce = entityState(rotated, 'ice_cube');
  const afterSteel = entityState(rotated, 'steel_sphere');
  const centreAfter = avg(afterIce.t, afterSteel.t);
  const dSteel = afterSteel.r[1] - baseSteel.r[1];
  const dIce = afterIce.r[1] - baseIce.r[1];
  const centreShift = dist(centreAfter, centreBefore);
  const primaryShift = dist(afterSteel.t, baseSteel.t);
  const pairBefore = dist(baseIce.t, baseSteel.t);
  const pairAfter = dist(afterIce.t, afterSteel.t);
  check('Y-ring drag rotates BOTH entities by the same snapped ~10° delta (X/Z rotations unchanged)', Math.abs(dSteel) >= 9 && Math.abs(dIce - dSteel) < 0.05 && Math.abs(dSteel % 10) < 1e-3 && sameVec([afterIce.r[0], afterIce.r[2]], [baseIce.r[0], baseIce.r[2]], 1e-3) && sameVec([afterSteel.r[0], afterSteel.r[2]], [baseSteel.r[0], baseSteel.r[2]], 1e-3), JSON.stringify({ dSteel, dIce }));
  check('centre pivot keeps the selection average fixed while the primary entity moves', centreShift < 0.03 && primaryShift > 0.05 && Math.abs(pairAfter - pairBefore) < 0.03, JSON.stringify({ centreBefore, centreAfter, centreShift, primaryShift, pairBefore, pairAfter }));
  screenshots.rotated = await cdp.screenshot('centre-pivot-rotated.png');

  // ── undo restores exact transforms ─────────────────────────────────────────
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && sameVec(entityState(scene, 'ice_cube').t, baseIce.t) && sameVec(entityState(scene, 'steel_sphere').t, baseSteel.t) && sameVec(entityState(scene, 'steel_sphere').r, baseSteel.r) && sameVec(entityState(scene, 'ice_cube').r, baseIce.r), 'undo centre-pivot rotation', 60000);
  await waitIdle(cdp);
  check('one undo restores both entities positions/rotations exactly', sameVec(entityState(undone, 'ice_cube').t, baseIce.t) && sameVec(entityState(undone, 'steel_sphere').t, baseSteel.t) && sameVec(entityState(undone, 'steel_sphere').r, baseSteel.r));

  // ── toggle back to primary pivot: marker/axes return to steel origin ──────
  await waitFor(cdp, 'rotate tool still active after undo', `document.querySelector('#gizmo-rotate-btn')?.classList.contains('is-active')`, 5000);
  await click(cdp, '#gizmo-pivot-btn');
  await waitFor(cdp, 'selection pivot active again', `document.querySelector('#gizmo-pivot-btn')?.textContent.trim() === '枢轴: 选择' && document.querySelector('#gizmo-pivot-btn')?.getAttribute('aria-pressed') === 'false'`, 5000);
  await sleep(250);
  const afterBack = await gizmoGeometry(cdp);
  check('toggling back to 选择 returns marker+axes to the primary entity origin', !!afterBack.marker && Math.hypot(afterBack.marker.x - beforeToggle.marker.x, afterBack.marker.y - beforeToggle.marker.y) < 1.2, JSON.stringify({ beforeToggle, afterBack }));
  const tailBack = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript logs 枢轴模式：选择 when toggled back', tailBack.includes('枢轴模式：选择'), tailBack);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'centre-pivot-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CENTRE PIVOT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL centre pivot E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CENTRE PIVOT E2E pass=${checks.length - failed} fail=${failed}`);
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
