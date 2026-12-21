#!/usr/bin/env node
/**
 * browser-aabb-pivot-e2e.mjs — real-Chrome E2E for P2-35:
 * AABB-centre pivot mode (`#gizmo-aabb-pivot-btn`), backed by the new read-only
 * `GET /api/bounds` (world-space AABB per drawable mesh/model, from the same
 * primitive/model bounds used by picking). Single selection = its box centre;
 * multi-select = union AABB centre of unlocked selected entities. Coexists with
 * the existing 选择 / 中心(origin-average) pivot. Verifies the marker moves to the
 * union AABB centre (≠ origin average), the overlay/tooltip coordinates, and
 * that a Y-ring rotation of the multi-selection rotates both entities around
 * the displayed AABB centre.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-aabb-pivot-e2e.mjs http://127.0.0.1:4162
 *
 * Env: CHROME_PATH, CDP_PORT (default 9368), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4162').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9368);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/aabb-pivot-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });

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
async function getScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function getBounds() { return (await (await fetch(`${BASE}/api/bounds`)).json()); }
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
function unionCentre(a, b) {
  const min = [Math.min(a.min[0], b.min[0]), Math.min(a.min[1], b.min[1]), Math.min(a.min[2], b.min[2])];
  const max = [Math.max(a.max[0], b.max[0]), Math.max(a.max[1], b.max[1]), Math.max(a.max[2], b.max[2])];
  return avg(min, max);
}
async function gizmoGeometry(cdp) {
  return cdp.evaluate(`(() => {
    const c = document.querySelector('#gizmo-selection-marker circle');
    const ax = document.querySelector('#gizmo-axis-x');
    const btn = document.querySelector('#gizmo-aabb-pivot-btn');
    return {
      marker: c ? { x: Number(c.getAttribute('cx')), y: Number(c.getAttribute('cy')) } : null,
      axis: ax ? { x: Number(ax.getAttribute('x1')), y: Number(ax.getAttribute('y1')) } : null,
      pivotWorld: btn?.dataset.pivotWorld || '',
      aabbText: btn?.textContent.trim() ?? '',
      aabbPressed: btn?.getAttribute('aria-pressed') ?? '',
      aabbMode: btn?.dataset.pivotMode ?? '',
      centreText: document.querySelector('#gizmo-pivot-btn')?.textContent.trim() ?? '',
      overlay: document.querySelector('#viewport-selection-label')?.textContent.trim() ?? '',
      selected: document.querySelectorAll('#entity-list .entity-row.is-selected').length,
      primary: document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId ?? null,
    };
  })()`);
}

let cdp = null;
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== AABB pivot E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);

  // select ice_cube then Shift-click hero_cube → [ice, hero], primary hero
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await shiftRowClick(cdp, 'hero_cube');
  await waitFor(cdp, 'group [ice, hero] selected', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube' && !!document.querySelector('#gizmo-axis-x')`, 10000);
  await sleep(350);

  const baseScene = await getScene();
  const base = { ice: entityState(baseScene, 'ice_cube'), hero: entityState(baseScene, 'hero_cube') };
  const originAvg = avg(base.ice.t, base.hero.t);
  const bounds = await getBounds();
  const boundsMap = Object.fromEntries((bounds.bounds ?? []).map((item) => [item.id, item]));
  const aabbCentre = unionCentre(boundsMap.ice_cube, boundsMap.hero_cube);
  check('GET /api/bounds returns world AABB min/max/center for ice_cube + hero_cube (5 drawable), centre is not the origin average', bounds.count === 5 && Array.isArray(bounds.bounds) && !!boundsMap.ice_cube && !!boundsMap.hero_cube && boundsMap.ice_cube.min.every(Number.isFinite) && boundsMap.hero_cube.max.every(Number.isFinite) && dist(aabbCentre, originAvg) > 0.05, JSON.stringify({ count: bounds.count, aabbCentre, originAvg }));
  const singleCentre = boundsMap.ice_cube.center.slice(0, 3);
  check('ice_cube single AABB center equals (min+max)/2 and matches the server center field', sameVec(singleCentre, avg(boundsMap.ice_cube.min, boundsMap.ice_cube.max), 1e-3), JSON.stringify(singleCentre));

  // ── existing 中心 (origin average) still works ────────────────────────────
  const beforeToggle = await gizmoGeometry(cdp);
  await click(cdp, '#gizmo-pivot-btn');
  await waitFor(cdp, 'centre (origin average) mode active', `document.querySelector('#gizmo-pivot-btn')?.textContent.trim() === '枢轴: 中心' && document.querySelector('#gizmo-pivot-btn')?.getAttribute('aria-pressed') === 'true'`, 5000);
  await sleep(300);
  const centreGeo = await gizmoGeometry(cdp);
  check('existing 中心 mode still active with overlay pivot 中心; marker moved from selection origin', centreGeo.overlay.includes('pivot 中心') && centreGeo.centreText === '枢轴: 中心' && centreGeo.selected === 2 && centreGeo.primary === 'hero_cube' && !!centreGeo.marker && Math.hypot(centreGeo.marker.x - beforeToggle.marker.x, centreGeo.marker.y - beforeToggle.marker.y) > 5, JSON.stringify({ overlay: centreGeo.overlay, marker: centreGeo.marker }));

  // ── AABB pivot mode ──────────────────────────────────────────────────────
  await click(cdp, '#gizmo-aabb-pivot-btn');
  await waitFor(cdp, 'AABB mode active with bounds', `document.querySelector('#gizmo-aabb-pivot-btn')?.getAttribute('aria-pressed') === 'true' && document.querySelector('#gizmo-aabb-pivot-btn')?.textContent.trim() === '枢轴: AABB' && (document.querySelector('#gizmo-aabb-pivot-btn')?.dataset.pivotWorld || '').length > 2`, 10000);
  await sleep(350);
  const aabbGeo = await gizmoGeometry(cdp);
  const shownPivot = JSON.parse(aabbGeo.pivotWorld);
  check('AABB pivot button active (枢轴: AABB); tooltip coords == union AABB centre of unlocked selected entities (ice+hero)', aabbGeo.aabbPressed === 'true' && aabbGeo.aabbMode === 'aabb' && Array.isArray(shownPivot) && shownPivot.length === 3 && sameVec(shownPivot, aabbCentre, 0.002), JSON.stringify({ shownPivot, aabbCentre }));
  check('overlay reports pivot AABB 中心 with coords and primary hero_cube', aabbGeo.overlay.includes('2 selected · pivot AABB 中心 [') && aabbGeo.overlay.includes('(primary hero_cube)'), aabbGeo.overlay);
  check('AABB marker+axes at the union AABB centre (axis aligns with marker) and differs from the origin-average centre marker', !!aabbGeo.marker && !!aabbGeo.axis && Math.abs(aabbGeo.axis.x - aabbGeo.marker.x) < 1.2 && Math.abs(aabbGeo.axis.y - aabbGeo.marker.y) < 1.2 && Math.hypot(aabbGeo.marker.x - centreGeo.marker.x, aabbGeo.marker.y - centreGeo.marker.y) > 1.5, JSON.stringify({ aabbMarker: aabbGeo.marker, centreMarker: centreGeo.marker, axis: aabbGeo.axis }));
  check('AABB pivot selection does not change scene revision / selection', (await getScene()).revision === 0 && aabbGeo.selected === 2 && aabbGeo.primary === 'hero_cube');
  screenshots.aabb = await cdp.screenshot('aabb-pivot-enabled.png');

  // ── rotate the multi-selection around the AABB centre ────────────────────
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
  const rotated = await waitScene((scene) => scene.revision >= 1 && Math.abs(entityState(scene, 'hero_cube').r[1] - base.hero.r[1]) >= 9, 'AABB pivot rotate apply', 90000);
  await waitIdle(cdp);
  const afterIce = entityState(rotated, 'ice_cube');
  const afterHero = entityState(rotated, 'hero_cube');
  const deltaDeg = afterHero.r[1] - base.hero.r[1];
  const deltaIce = afterIce.r[1] - base.ice.r[1];
  check('Y-ring drag rotates both entities by the same snapped delta (both ~ same, X/Z unchanged)', Math.abs(deltaDeg) >= 9 && Math.abs(deltaIce - deltaDeg) < 0.05 && Math.abs(deltaDeg % 10) < 1e-3 && sameVec([afterIce.r[0], afterIce.r[2]], [base.ice.r[0], base.ice.r[2]], 1e-3) && sameVec([afterHero.r[0], afterHero.r[2]], [base.hero.r[0], base.hero.r[2]], 1e-3), JSON.stringify({ deltaDeg, deltaIce }));
  const radians = (deltaDeg * Math.PI) / 180;
  const rotateYAbout = (point, pivot) => {
    const dx = point[0] - pivot[0];
    const dz = point[2] - pivot[2];
    return [pivot[0] + dx * Math.cos(radians) + dz * Math.sin(radians), point[1], pivot[2] - dx * Math.sin(radians) + dz * Math.cos(radians)];
  };
  const predictedIce = rotateYAbout(base.ice.t, aabbCentre);
  const predictedHero = rotateYAbout(base.hero.t, aabbCentre);
  const errIce = dist(afterIce.t, predictedIce);
  const errHero = dist(afterHero.t, predictedHero);
  check('both entity translations match a Y rotation about the displayed AABB centre (not origin average): predicted err < 0.06', errIce < 0.06 && errHero < 0.06, JSON.stringify({ errIce, errHero, aabbCentre, originAvg, afterIce: afterIce.t, predictedIce, afterHero: afterHero.t, predictedHero }));
  screenshots.rotated = await cdp.screenshot('aabb-pivot-rotated.png');

  // undo restores the original transforms
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && sameVec(entityState(scene, 'ice_cube').t, base.ice.t, 1e-4) && sameVec(entityState(scene, 'hero_cube').t, base.hero.t, 1e-4), 'undo AABB rotation', 60000);
  await waitIdle(cdp);
  check('undo restores both original transforms (rev 0)', undone.revision === 0 && sameVec(entityState(undone, 'ice_cube').t, base.ice.t, 1e-4) && sameVec(entityState(undone, 'hero_cube').t, base.hero.t, 1e-4));

  // ── toggle back to selection mode: marker returns to primary origin ──────
  await sleep(500);
  await click(cdp, '#gizmo-aabb-pivot-btn');
  await waitFor(cdp, 'back to selection mode', `document.querySelector('#gizmo-aabb-pivot-btn')?.getAttribute('aria-pressed') === 'false' && document.querySelector('#gizmo-aabb-pivot-btn')?.textContent.trim() === 'AABB 枢轴'`, 5000);
  await sleep(350);
  const backGeo = await gizmoGeometry(cdp);
  check('clicking AABB button again returns to 选择 mode: marker back at primary origin, overlay shows pivot hero_cube', backGeo.aabbPressed === 'false' && backGeo.aabbMode === 'selection' && backGeo.overlay === '2 selected · pivot hero_cube' && !!backGeo.marker && Math.hypot(backGeo.marker.x - beforeToggle.marker.x, backGeo.marker.y - beforeToggle.marker.y) < 1.2, JSON.stringify({ overlay: backGeo.overlay, marker: backGeo.marker }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'aabb-pivot-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT AABB PIVOT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL AABB pivot E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT AABB PIVOT E2E pass=${checks.length - failed} fail=${failed}`);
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
