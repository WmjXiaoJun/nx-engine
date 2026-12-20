#!/usr/bin/env node
/**
 * browser-box-handles-e2e.mjs — real-Chrome E2E for P2-11:
 * Shift+drag box selection, Move XY plane handle, uniform scale centre handle.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-box-handles-e2e.mjs http://127.0.0.1:4188
 *
 * Verifies:
 *   - Shift+drag onto the rendered image draws #gizmo-box and selects the
 *     entities whose projected AABB centres are inside the box (hero_cube +
 *     ice_cube), additive with a pre-existing lantern selection
 *   - #gizmo-plane-xy drag moves hero_cube in X and Y (Z unchanged, 0.1 m snap),
 *     then one undo restores exact translation
 *   - #gizmo-scale-uniform drag scales all three axes of hero_cube by the same
 *     0.25×-stepped factor, translation unchanged, undo restores exact scale
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9344), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4188').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9344);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/box-handles-e2e');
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
  async mouseDrag(x1, y1, x2, y2, steps = 10, modifiers = 0) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1, modifiers });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1, modifiers });
    for (let i = 1; i <= steps; i += 1) {
      const x = x1 + ((x2 - x1) * i) / steps;
      const y = y1 + ((y2 - y1) * i) / steps;
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'left', buttons: 1, modifiers });
      await sleep(25);
    }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', buttons: 0, clickCount: 1, modifiers });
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
  throw new Error(`timed out waiting for ${label}`);
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(150);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true }))`);
  await sleep(150);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
async function markerNormalized(cdp) {
  return cdp.evaluate(`(() => { const c = document.querySelector('#gizmo-selection-marker circle'); const i = document.querySelector('#viewport-interact').getBoundingClientRect(); return { nx: Number(c.getAttribute('cx')) / i.width, ny: Number(c.getAttribute('cy')) / i.height }; })()`);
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
  console.log(`== box selection + plane/uniform handles E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);

  // Record normalized screen positions of hero_cube and ice_cube.
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero marker', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube'`, 8000);
  const hero = await markerNormalized(cdp);
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await waitFor(cdp, 'ice marker', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'ice_cube'`, 8000);
  const ice = await markerNormalized(cdp);
  await sleep(250);

  // Start box select with the camera selected (its origin is at the eye, so no
  // on-screen gizmo handles can intercept the marquee's start point).
  await click(cdp, '#entity-list .entity-row[data-entity-id="camera"]');
  await waitFor(cdp, 'camera selected before marquee', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'camera'`, 8000);
  const box = await cdp.evaluate(`(() => {
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    const x0 = Math.max(0, Math.min(${hero.nx}, ${ice.nx}) - 0.025);
    const x1 = Math.min(1, Math.max(${hero.nx}, ${ice.nx}) + 0.025);
    const y0 = Math.max(0, Math.min(${hero.ny}, ${ice.ny}) - 0.045);
    const y1 = Math.min(1, Math.max(${hero.ny}, ${ice.ny}) + 0.045);
    return { x: ir.left + x0 * ir.width, y: ir.top + y0 * ir.height, x2: ir.left + x1 * ir.width, y2: ir.top + y1 * ir.height, x0, y0, x1, y1 };
  })()`);
  const probe = await (await fetch(`${BASE}/api/pick-box`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ x0: box.x0, y0: box.y0, x1: box.x1, y1: box.y1 }) })).json();
  check('pick-box API returns hero_cube + ice_cube for the marquee (ground excluded by area)', probe.hits?.includes('hero_cube') && probe.hits?.includes('ice_cube') && !probe.hits?.includes('ground'), JSON.stringify(probe));

  // Shift+drag: press, move (box visible), move to end, release.
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y, modifiers: 8 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: box.x, y: box.y, button: 'left', buttons: 1, clickCount: 1, modifiers: 8 });
  for (let i = 1; i <= 7; i += 1) {
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x + ((box.x2 - box.x) * i) / 7, y: box.y + ((box.y2 - box.y) * i) / 7, button: 'left', buttons: 1, modifiers: 8 });
    await sleep(30);
  }
  const boxVisible = await cdp.evaluate(`(() => { const b = document.querySelector('#gizmo-box'); if (!b || b.hidden) return null; const r = b.getBoundingClientRect(); return { w: r.width, h: r.height, bg: getComputedStyle(b).borderColor }; })()`);
  check('Shift+drag draws the orange marquee rectangle', !!boxVisible && boxVisible.w > 10 && boxVisible.h > 10 && boxVisible.bg === 'rgb(240, 160, 48)', JSON.stringify(boxVisible));
  screenshots.box = await cdp.screenshot('box-selection-drag.png');
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: box.x2, y: box.y2, button: 'left', buttons: 0, clickCount: 1, modifiers: 8 });
  await waitFor(cdp, 'marquee adds hero+ice, keeps camera', `(() => { const ids = Array.from(document.querySelectorAll('#entity-list .entity-row.is-selected')).map((r) => r.dataset.entityId); return ids.includes('hero_cube') && ids.includes('ice_cube') && ids.includes('camera'); })()`, 12000);
  const sel = await cdp.evaluate(`(() => ({ ids: Array.from(document.querySelectorAll('#entity-list .entity-row.is-selected')).map((r) => r.dataset.entityId), boxHidden: document.querySelector('#gizmo-box').hidden, overlay: document.querySelector('#viewport-selection-label')?.textContent.trim() }))()`);
  check('marquee selection is additive with camera; box hides after release', sel.boxHidden && sel.ids.includes('hero_cube') && sel.ids.includes('ice_cube') && sel.ids.includes('camera') && sel.overlay.includes('3 selected'), JSON.stringify(sel));

  // Reset to hero only for plane/uniform handle tests.
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero single + move axes', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && !!document.querySelector('#gizmo-axis-x')`, 8000);
  await pressKey(cdp, 'w');
  await waitFor(cdp, 'plane handles drawn', `!!document.querySelector('#gizmo-plane-xy') && !!document.querySelector('#gizmo-plane-xz') && !!document.querySelector('#gizmo-plane-yz')`, 8000);
  check('Move mode draws XY/XZ/YZ plane square handles', true);

  // XY plane drag: X and Y change, Z stays.
  const beforePlane = (await (await fetch(`${BASE}/api/scene`)).json()).scene.entities.hero_cube.transform.translation;
  const planePt = await cdp.evaluate(`(() => { const p = document.querySelector('#gizmo-plane-xy'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: ir.left + Number(p.getAttribute('data-hit-x')), y: ir.top + Number(p.getAttribute('data-hit-y')) }; })()`);
  screenshots.plane = await cdp.screenshot('move-plane-handles.png');
  await cdp.mouseDrag(planePt.x, planePt.y, planePt.x + 32, planePt.y + 18, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - beforePlane[0]) > 0.04, 'XY plane move apply', 60000);
  await waitIdle(cdp);
  const afterPlane = moved.scene.entities.hero_cube.transform.translation;
  check('XY plane drag changes X and Y (both on the 0.1 m grid), Z unchanged', Math.abs(afterPlane[0] - beforePlane[0]) > 0.04 && Math.abs(afterPlane[1] - beforePlane[1]) > 0.04 && Math.abs(afterPlane[2] - beforePlane[2]) < 1e-6 && Math.abs(afterPlane[0] * 10 - Math.round(afterPlane[0] * 10)) < 1e-3 && Math.abs(afterPlane[1] * 10 - Math.round(afterPlane[1] * 10)) < 1e-3, JSON.stringify({ beforePlane, afterPlane }));
  await click(cdp, '#undo-btn');
  const planeUndone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) === JSON.stringify(beforePlane), 'XY plane undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact translation after plane move', JSON.stringify(planeUndone.scene.entities.hero_cube.transform.translation) === JSON.stringify(beforePlane));

  // Uniform scale centre handle.
  await pressKey(cdp, 'r');
  await waitFor(cdp, 'uniform handle drawn', `!!document.querySelector('#gizmo-scale-uniform')`, 8000);
  const beforeScale = (await (await fetch(`${BASE}/api/scene`)).json()).scene.entities.hero_cube.transform.scale;
  const beforeUniformT = (await (await fetch(`${BASE}/api/scene`)).json()).scene.entities.hero_cube.transform.translation;
  const uniformPt = await cdp.evaluate(`(() => { const p = document.querySelector('#gizmo-scale-uniform'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: ir.left + Number(p.getAttribute('data-hit-x')), y: ir.top + Number(p.getAttribute('data-hit-y')) }; })()`);
  screenshots.uniform = await cdp.screenshot('scale-uniform-handle.png');
  await cdp.mouseDrag(uniformPt.x, uniformPt.y, uniformPt.x + 46, uniformPt.y - 46, 10);
  const scaled = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.scale[0] - beforeScale[0]) > 0.1, 'uniform scale apply', 60000);
  await waitIdle(cdp);
  const afterUniformT = scaled.scene.entities.hero_cube.transform.translation;
  const afterScale = scaled.scene.entities.hero_cube.transform.scale;
  const ratios = afterScale.map((value, index) => value / beforeScale[index]);
  check('uniform scale changes all three axes by the same 0.25×-stepped factor', ratios[0] > 1.05 && Math.abs(ratios[0] - ratios[1]) < 1e-4 && Math.abs(ratios[0] - ratios[2]) < 1e-4 && Math.abs(ratios[0] % 0.25) < 1e-3, JSON.stringify({ beforeScale, afterScale, ratios }));
  check('uniform scale about the pivot leaves translation unchanged', JSON.stringify(afterUniformT) === JSON.stringify(beforeUniformT), JSON.stringify({ beforeUniformT, afterUniformT }));
  await click(cdp, '#undo-btn');
  const scaleUndone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.scale) === JSON.stringify(beforeScale), 'uniform scale undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact scale after uniform scale', JSON.stringify(scaleUndone.scene.entities.hero_cube.transform.scale) === JSON.stringify(beforeScale));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'box-handles-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT BOX/HANDLES E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL box/handles E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT BOX/HANDLES E2E pass=${checks.length - failed} fail=${failed}`);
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
