#!/usr/bin/env node
/**
 * browser-editor-e2e.mjs — real-Chrome E2E for P2-6 viewport picking + move gizmo.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`
 * (real backend, mock model provider):
 *   node crates/nx_studio_server/scripts/browser-editor-e2e.mjs http://127.0.0.1:4195
 *
 * Checks:
 *   - real viewport overlay + selection marker for the default selected hero_cube
 *   - clicking the rendered image picks an entity via POST /api/pick
 *     (select steel_sphere in the outliner, click the old hero screen point)
 *   - world-axis move gizmo X/Y/Z appears for the selected entity
 *   - dragging the X handle commits one snapped 0.1 m translation change through
 *     POST /api/apply, renders After, and UI undo restores the exact transform
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9336), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4195').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9336);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/editor-e2e');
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
  async mouseMove(x, y, buttons = 0) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: buttons ? 'left' : 'none', buttons });
  }
  async mouseClick(x, y) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 });
  }
  async mouseDrag(x1, y1, x2, y2, steps = 10) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
    for (let i = 1; i <= steps; i += 1) {
      const x = x1 + ((x2 - x1) * i) / steps;
      const y = y1 + ((y2 - y1) * i) / steps;
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'left', buttons: 1 });
      await sleep(25);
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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(120);
}
async function getScene() {
  const response = await fetch(`${BASE}/api/scene`);
  if (!response.ok) return null;
  return response.json();
}
async function waitScene(predicate, label, timeoutMs = 60000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const scene = await getScene();
    if (scene && predicate(scene)) return scene;
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${label}`);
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

const screenshots = {};
let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== editor picking + gizmo E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 25000);
  await waitFor(cdp, 'viewport overlay + hero marker', `(() => { const i = document.querySelector('#viewport-interact'); const m = document.querySelector('#gizmo-selection-marker'); return !!(i && !i.hidden && m && m.dataset.entityId === 'hero_cube'); })()`, 20000);

  const heroMarker = await cdp.evaluate(`(() => {
    const i = document.querySelector('#viewport-interact').getBoundingClientRect();
    const m = document.querySelector('#gizmo-selection-marker');
    const circle = m?.querySelector('circle');
    if (!circle) return null;
    const cx = Number(circle.getAttribute('cx'));
    const cy = Number(circle.getAttribute('cy'));
    return { x: i.left + cx, y: i.top + cy, nx: cx / i.width, ny: cy / i.height };
  })()`);
  check('initial selection marker drawn over viewport for hero_cube', !!heroMarker && heroMarker.x > 0 && heroMarker.y > 0, JSON.stringify(heroMarker));
  screenshots.selected = await cdp.screenshot('editor-gizmo-selected.png');
  const axes = await cdp.evaluate(`['x','y','z'].map((a) => !!document.querySelector('#gizmo-axis-' + a))`);
  check('move gizmo draws X/Y/Z world-axis handles', axes.every(Boolean), JSON.stringify(axes));

  // Pick test: select another entity via outliner, then click the old hero
  // screen point in the rendered image (CPU raycast via POST /api/pick).
  await click(cdp, '#entity-list .entity-row[data-entity-id="steel_sphere"]');
  await waitFor(cdp, 'steel_sphere selected via outliner', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'steel_sphere'`, 8000);
  await waitFor(cdp, 'steel marker follows selection', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'steel_sphere'`, 8000);
  // Recompute the client point from the stored *normalized* hero position so
  // any minor layout/scroll shift after selecting another entity cannot miss.
  const clickPoint = await cdp.evaluate(`(() => {
    const i = document.querySelector('#viewport-interact').getBoundingClientRect();
    return { x: i.left + ${heroMarker.nx} * i.width, y: i.top + ${heroMarker.ny} * i.height };
  })()`);
  const under = await cdp.evaluate(`(() => { const el = document.elementFromPoint(${clickPoint.x}, ${clickPoint.y}); return el ? (el.id || el.className || el.tagName) : null; })()`);
  console.log(`INFO click point ${JSON.stringify(clickPoint)} top element=${under}`);
  await cdp.mouseClick(clickPoint.x, clickPoint.y);
  await waitFor(cdp, 'view click picks hero_cube', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'hero_cube'`, 12000);
  check('clicking rendered image selects entity through /api/pick', true);
  await waitFor(cdp, 'hero marker back', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube'`, 8000);
  await waitFor(cdp, 'gizmo X handle present', `(() => { const l = document.querySelector('#gizmo-axis-x'); return !!(l && Number(l.getAttribute('x2')) !== Number(l.getAttribute('x1'))); })()`, 8000);

  const before = (await getScene()).scene.entities.hero_cube.transform.translation;
  const axisInfo = await cdp.evaluate(`(() => {
    const line = document.querySelector('#gizmo-axis-x');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    if (!line) return null;
    return {
      x1: ir.left + Number(line.getAttribute('x1')),
      y1: ir.top + Number(line.getAttribute('y1')),
      x2: ir.left + Number(line.getAttribute('x2')),
      y2: ir.top + Number(line.getAttribute('y2')),
    };
  })()`);
  const ax = axisInfo.x1 + (axisInfo.x2 - axisInfo.x1) * 0.62;
  const ay = axisInfo.y1 + (axisInfo.y2 - axisInfo.y1) * 0.62;
  await cdp.mouseDrag(ax, ay, ax + 52, ay + 3, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - before[0]) > 0.04, 'gizmo X drag apply', 60000);
  await waitFor(cdp, 'idle after gizmo drag', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  const after = moved.scene.entities.hero_cube.transform.translation;
  check('gizmo X drag writes translation via CAS apply', Math.abs(after[0] - before[0]) >= 0.09 && moved.revision >= 1, `before=${JSON.stringify(before)} after=${JSON.stringify(after)} rev=${moved.revision}`);
  check('X drag snaps to the 0.1 m grid', Math.abs(after[0] * 10 - Math.round(after[0] * 10)) < 1e-4, `x=${after[0]}`);
  check('Y/Z translation unchanged by X-axis drag', Math.abs(after[1] - before[1]) < 1e-6 && Math.abs(after[2] - before[2]) < 1e-6, `before=${JSON.stringify(before)} after=${JSON.stringify(after)}`);
  check('After image is shown after gizmo apply', (await cdp.evaluate(`document.querySelector('#viewport-source-label')?.textContent.trim()`)) === 'files/after.png');
  screenshots.moved = await cdp.screenshot('editor-gizmo-moved.png');

  await waitFor(cdp, 'undo enabled after gizmo apply', `document.querySelector('#undo-btn')?.disabled === false`, 15000);
  await click(cdp, '#undo-btn');
  const restored = await waitScene((scene) => scene.revision === 0 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - before[0]) < 1e-6, 'gizmo undo restore', 30000);
  await waitFor(cdp, 'idle after gizmo undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  check('UI undo restores the exact pre-drag translation', Math.abs(restored.scene.entities.hero_cube.transform.translation[0] - before[0]) < 1e-6);
  await waitFor(cdp, 'gizmo visible again after undo', `(() => { const i = document.querySelector('#viewport-interact'); return !!(i && !i.hidden && document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube'); })()`, 15000);

  // P2-6 outliner visibility toggle: applies entities.hero_cube.hidden=true;
  // the renderer + CPU picker both honor it; undo restores visibility.
  const heroPickRequest = JSON.stringify({ x: heroMarker.nx, y: heroMarker.ny });
  await click(cdp, '#entity-vis-hero_cube');
  const hiddenScene = await waitScene((scene) => scene.revision >= 1 && scene.scene.entities.hero_cube.hidden === true, 'visibility hide apply', 60000);
  await waitFor(cdp, 'idle after visibility hide', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  check('outliner eye toggle writes entities.hero_cube.hidden=true', hiddenScene.scene.entities.hero_cube.hidden === true, `rev=${hiddenScene.revision}`);
  const hiddenPick = await (await fetch(`${BASE}/api/pick`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: heroPickRequest })).json();
  check('hidden entity is excluded from viewport picking', hiddenPick.hit !== 'hero_cube', JSON.stringify(hiddenPick).slice(0, 240));
  await waitFor(cdp, 'undo enabled after hide', `document.querySelector('#undo-btn')?.disabled === false`, 15000);
  await click(cdp, '#undo-btn');
  const shownScene = await waitScene((scene) => scene.revision === 0 && !scene.scene.entities.hero_cube.hidden, 'visibility undo', 30000);
  await waitFor(cdp, 'idle after visibility undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  const shownPick = await (await fetch(`${BASE}/api/pick`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: heroPickRequest })).json();
  check('undo restores visibility and pickability', shownScene.scene.entities.hero_cube.hidden !== true && shownPick.hit === 'hero_cube', JSON.stringify(shownPick).slice(0, 200));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'editor-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, before, after, revision: moved.revision }, null, 2)}\n`);
  console.log(`RESULT EDITOR E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL editor E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT EDITOR E2E pass=${checks.length - failed} fail=${failed}`);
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
