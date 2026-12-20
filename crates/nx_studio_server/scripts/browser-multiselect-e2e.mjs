#!/usr/bin/env node
/**
 * browser-multiselect-e2e.mjs — real-Chrome E2E for P2-10 multi-select & group transforms.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-multiselect-e2e.mjs http://127.0.0.1:4189
 *
 * Verifies:
 *   - Shift-click in the Outliner adds to selection; primary = last selected;
 *     selected rows get is-selected/is-primary; overlay "N selected · pivot id";
 *     secondary selection markers drawn; Ctrl+click in the viewport toggles an entity
 *   - group Move: both ice_cube and steel_sphere translation x change by the same
 *     snapped delta (pivot steel_sphere); Y/Z and a non-selected entity unchanged;
 *     one batch apply -> one undo restores both
 *   - group Rotate around pivot steel_sphere (Y ring): both orientations rotate by
 *     the same 10° step; hero position orbits the pivot (distance preserved, y same);
 *     pivot translation unchanged; undo restores both
 *   - group Scale about local X (pivot steel_sphere): both scale x multiply by the
 *     same 0.25×-stepped factor; hero x spreads from the pivot; Y/Z untouched; undo
 *   - Ctrl+A selects all visible entities; a normal row click collapses to one
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9342), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4189').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9342);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/multiselect-e2e');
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
      const x = x1 + ((x2 - x1) * i) / steps;
      const y = y1 + ((y2 - y1) * i) / steps;
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'left', buttons: 1 });
      await sleep(25);
    }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', buttons: 0, clickCount: 1 });
  }
  async modifierClick(x, y, modifiers) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, modifiers });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1, modifiers });
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1, modifiers });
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
async function shiftRowClick(cdp, id) {
  await cdp.evaluate(`(() => { const row = document.querySelector('#entity-list .entity-row[data-entity-id=${JSON.stringify(id)}]'); row?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey: true })); })()`);
  await sleep(150);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true }))`);
  await sleep(150);
}
async function selection(cdp) {
  return cdp.evaluate(`(() => {
    const rows = Array.from(document.querySelectorAll('#entity-list .entity-row.is-selected'));
    return {
      ids: rows.map((r) => r.dataset.entityId),
      primary: document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId ?? null,
      overlay: document.querySelector('#viewport-selection-label')?.textContent.trim() ?? '',
      secondary: Array.from(document.querySelectorAll('#viewport-gizmo-svg .multi-selection-marker')).map((g) => g.dataset.entityId),
    };
  })()`);
}
// Select ice_cube (single), then Shift-click steel → [ice, steel], pivot = steel.
async function ensureGroup(cdp) {
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await shiftRowClick(cdp, 'steel_sphere');
  await waitFor(cdp, 'group [ice, steel] pivot steel', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row[data-entity-id="ice_cube"]')?.classList.contains('is-selected')`, 8000);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
async function markerPoint(cdp, id) {
  return cdp.evaluate(`(() => {
    const m = document.querySelector('#gizmo-selection-marker[data-entity-id=${JSON.stringify(id)}] circle');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    if (!m) return null;
    return { x: ir.left + Number(m.getAttribute('cx')), y: ir.top + Number(m.getAttribute('cy')) };
  })()`);
}
function deltaModulo(a, b, step) {
  let d = a - b;
  while (d > 180) d -= 360;
  while (d <= -180) d += 360;
  return d;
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
let beforeGroup = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== multi-select + group transforms E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move tool axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);

  // Record normalized screen points while single-selecting ice_cube, then restore hero.
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await waitFor(cdp, 'ice marker', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'ice_cube'`, 8000);
  const ice = await cdp.evaluate(`(() => { const c = document.querySelector('#gizmo-selection-marker circle'); const i = document.querySelector('#viewport-interact').getBoundingClientRect(); return { nx: Number(c.getAttribute('cx')) / i.width, ny: Number(c.getAttribute('cy')) / i.height }; })()`);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero single selected', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'hero_cube'`, 8000);
  const hero = await cdp.evaluate(`(() => { const c = document.querySelector('#gizmo-selection-marker circle'); const i = document.querySelector('#viewport-interact').getBoundingClientRect(); return { nx: Number(c.getAttribute('cx')) / i.width, ny: Number(c.getAttribute('cy')) / i.height }; })()`);
  const single = await selection(cdp);
  check('single selection: 1 row, primary hero, overlay selected · hero_cube', single.ids.length === 1 && single.primary === 'hero_cube' && single.overlay === 'selected · hero_cube', JSON.stringify(single));

  await shiftRowClick(cdp, 'ice_cube');
  await shiftRowClick(cdp, 'steel_sphere');
  await waitFor(cdp, '3 selected pivot steel', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 3 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere'`, 8000);
  const three = await selection(cdp);
  check('Shift-click adds to selection; primary = last selected', three.ids.includes('hero_cube') && three.ids.includes('ice_cube') && three.ids.includes('steel_sphere') && three.primary === 'steel_sphere', JSON.stringify(three));
  check('overlay reports count/pivot + secondary orange markers drawn', three.overlay === '3 selected · pivot steel_sphere' && three.secondary.length === 2 && three.secondary.includes('hero_cube') && three.secondary.includes('ice_cube'), JSON.stringify(three));
  screenshots.group = await cdp.screenshot('multiselect-group.png');

  // Ctrl+click the visible hero_cube point toggles hero off (additive pick).
  // (ice_cube is occluded by hero from this camera, so its origin marker is not
  // a usable pick point; picking correctly returns the nearest hero cube.)
  const heroClient = await cdp.evaluate(`(() => { const i = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: i.left + ${hero.nx} * i.width, y: i.top + ${hero.ny} * i.height }; })()`);
  await cdp.modifierClick(heroClient.x, heroClient.y, 2);
  await waitFor(cdp, 'Ctrl+click toggles hero off → [ice, steel]', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere'`, 12000);
  const two = await selection(cdp);
  check('Ctrl+click in the viewport toggles hero out of the multi-selection', two.ids.length === 2 && two.ids.includes('ice_cube') && two.ids.includes('steel_sphere') && !two.ids.includes('hero_cube') && two.secondary.length === 1, JSON.stringify(two));

  beforeGroup = (await (await fetch(`${BASE}/api/scene`)).json()).scene;

  // ── group Move: both translations shift by the same snapped delta ────────
  const axisInfo = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const mx = axisInfo.x1 + (axisInfo.x2 - axisInfo.x1) * 0.62;
  const my = axisInfo.y1 + (axisInfo.y2 - axisInfo.y1) * 0.62;
  await cdp.mouseDrag(mx, my, mx + 48, my + 2, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.ice_cube.transform.translation[0] - beforeGroup.entities.ice_cube.transform.translation[0]) > 0.05, 'group move apply', 60000);
  await waitIdle(cdp);
  const mvIce = moved.scene.entities.ice_cube.transform.translation;
  const mvSteel = moved.scene.entities.steel_sphere.transform.translation;
  const bIce = beforeGroup.entities.ice_cube.transform.translation;
  const bSteel = beforeGroup.entities.steel_sphere.transform.translation;
  const dIce = mvIce[0] - bIce[0];
  const dSteel = mvSteel[0] - bSteel[0];
  check('group Move shifts both selected entities by the same X delta', Math.abs(dIce) >= 0.09 && Math.abs(dIce - dSteel) < 1e-6, JSON.stringify({ dIce, dSteel }));
  check('group Move: pivot lands on 0.1 m grid; Y/Z and unselected hero_cube unchanged', Math.abs(mvSteel[0] * 10 - Math.round(mvSteel[0] * 10)) < 1e-3 && Math.abs(mvIce[1] - bIce[1]) < 1e-6 && Math.abs(mvIce[2] - bIce[2]) < 1e-6 && JSON.stringify(moved.scene.entities.hero_cube.transform.translation) === JSON.stringify(beforeGroup.entities.hero_cube.transform.translation), JSON.stringify({ mvIce, mvSteel }));
  await click(cdp, '#undo-btn');
  const moveUndone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.ice_cube.transform.translation) === JSON.stringify(bIce) && JSON.stringify(scene.scene.entities.steel_sphere.transform.translation) === JSON.stringify(bSteel), 'group move undo', 30000);
  await waitIdle(cdp);
  check('one UI undo restores both moved entities', JSON.stringify(moveUndone.scene.entities.ice_cube.transform.translation) === JSON.stringify(bIce) && JSON.stringify(moveUndone.scene.entities.steel_sphere.transform.translation) === JSON.stringify(bSteel));

  // ── group Rotate about pivot steel_sphere ────────────────────────────────
  await ensureGroup(cdp);
  await pressKey(cdp, 'e');
  await waitFor(cdp, 'rotate rings on group', `!!document.querySelector('#gizmo-rotate-btn.is-active') && !!document.querySelector('#gizmo-ring-y')`, 8000);
  const rotateStart = await cdp.evaluate(`(() => {
    const p = document.querySelector('#gizmo-ring-y');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    const c = document.querySelector('#gizmo-selection-marker circle');
    const hx = Number(p.getAttribute('data-hit-x')); const hy = Number(p.getAttribute('data-hit-y'));
    const cx = Number(c.getAttribute('cx')); const cy = Number(c.getAttribute('cy'));
    let rx = hx - cx; let ry = hy - cy; const rl = Math.hypot(rx, ry) || 1; rx /= rl; ry /= rl;
    const tx = -ry; const ty = rx; const step = 40;
    return { x: ir.left + hx, y: ir.top + hy, x2: ir.left + hx + tx * step, y2: ir.top + hy + ty * step };
  })()`);
  await cdp.mouseDrag(rotateStart.x, rotateStart.y, rotateStart.x2, rotateStart.y2, 10);
  const rotated = await waitScene((scene) => scene.revision >= 1 && Math.abs(deltaModulo(scene.scene.entities.steel_sphere.transform.rotation_euler_deg[1], 0)) >= 9, 'group rotate apply', 60000);
  await waitIdle(cdp);
  const rIce = rotated.scene.entities.ice_cube.transform;
  const rSteel = rotated.scene.entities.steel_sphere.transform;
  const dSteelRot = deltaModulo(rSteel.rotation_euler_deg[1], 0);
  const dIceRot = deltaModulo(rIce.rotation_euler_deg[1], -20);
  const distBefore = Math.hypot(bIce[0] - bSteel[0], bIce[2] - bSteel[2]);
  const distAfter = Math.hypot(rIce.translation[0] - bSteel[0], rIce.translation[2] - bSteel[2]);
  check('group Rotate rotates both orientations by the same 10°-snapped delta', Math.abs(dSteelRot) >= 9 && Math.abs(dSteelRot - dIceRot) < 1e-3 && Math.abs(dSteelRot % 10) < 1e-3, JSON.stringify({ dSteelRot, dIceRot }));
  check('group Rotate orbits ice_cube around pivot (distance preserved, Y same), pivot fixed', Math.abs(distAfter - distBefore) < 1e-3 && Math.abs(rIce.translation[1] - bIce[1]) < 1e-6 && JSON.stringify(rSteel.translation) === JSON.stringify(bSteel) && Math.hypot(rIce.translation[0] - bIce[0], rIce.translation[2] - bIce[2]) > 0.05, JSON.stringify({ distBefore, distAfter, ice: rIce.translation, steel: rSteel.translation }));
  await click(cdp, '#undo-btn');
  const rotUndone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.ice_cube.transform) === JSON.stringify(beforeGroup.entities.ice_cube.transform) && JSON.stringify(scene.scene.entities.steel_sphere.transform) === JSON.stringify(beforeGroup.entities.steel_sphere.transform), 'group rotate undo', 30000);
  await waitIdle(cdp);
  check('one undo restores both rotated orientations and ice_cube position', JSON.stringify(rotUndone.scene.entities.ice_cube.transform) === JSON.stringify(beforeGroup.entities.ice_cube.transform));

  // ── group Scale about pivot steel_sphere local X ─────────────────────────
  await ensureGroup(cdp);
  await pressKey(cdp, 'r');
  await waitFor(cdp, 'scale handles on group', `!!document.querySelector('#gizmo-scale-btn.is-active') && !!document.querySelector('#gizmo-axis-x')`, 8000);
  const sAxis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); const x1 = Number(l.getAttribute('x1')); const y1 = Number(l.getAttribute('y1')); const x2 = Number(l.getAttribute('x2')); const y2 = Number(l.getAttribute('y2')); const sx = x1 + (x2 - x1) * 0.68; const sy = y1 + (y2 - y1) * 0.68; const dx = x2 - x1; const dy = y2 - y1; const len = Math.hypot(dx, dy) || 1; return { x: ir.left + sx, y: ir.top + sy, x2: ir.left + sx + (dx / len) * 36, y2: ir.top + sy + (dy / len) * 36 }; })()`);
  await cdp.mouseDrag(sAxis.x, sAxis.y, sAxis.x2, sAxis.y2, 10);
  const scaled = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.steel_sphere.transform.scale[0] - 1) > 0.1, 'group scale apply', 60000);
  await waitIdle(cdp);
  const sIce = scaled.scene.entities.ice_cube.transform;
  const sSteel = scaled.scene.entities.steel_sphere.transform;
  const ratioSteel = sSteel.scale[0] / beforeGroup.entities.steel_sphere.transform.scale[0];
  const ratioIce = sIce.scale[0] / beforeGroup.entities.ice_cube.transform.scale[0];
  const spacingBefore = beforeGroup.entities.ice_cube.transform.translation[0] - beforeGroup.entities.steel_sphere.transform.translation[0];
  const spacingAfter = sIce.translation[0] - sSteel.translation[0];
  check('group Scale multiplies both local scale X by the same 0.25×-stepped factor', ratioSteel > 1.05 && Math.abs(ratioSteel - ratioIce) < 1e-4 && Math.abs(ratioSteel % 0.25) < 1e-3, JSON.stringify({ ratioSteel, ratioIce, sSteel: sSteel.scale, sIce: sIce.scale }));
  check('group Scale spreads ice_cube from the pivot along X; pivot fixed, Y/Z untouched', Math.abs(spacingAfter / spacingBefore - ratioSteel) < 1e-3 && JSON.stringify(sSteel.translation) === JSON.stringify(bSteel) && Math.abs(sIce.scale[1] - beforeGroup.entities.ice_cube.transform.scale[1]) < 1e-6 && Math.abs(sIce.scale[2] - beforeGroup.entities.ice_cube.transform.scale[2]) < 1e-6, JSON.stringify({ spacingBefore, spacingAfter, ratioSteel }));
  screenshots.scaled = await cdp.screenshot('multiselect-group-scale.png');
  await click(cdp, '#undo-btn');
  const scaleUndone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.ice_cube.transform) === JSON.stringify(beforeGroup.entities.ice_cube.transform) && JSON.stringify(scene.scene.entities.steel_sphere.transform) === JSON.stringify(beforeGroup.entities.steel_sphere.transform), 'group scale undo', 30000);
  await waitIdle(cdp);
  check('one undo restores both scales and ice_cube spread position', JSON.stringify(scaleUndone.scene.entities.ice_cube.transform) === JSON.stringify(beforeGroup.entities.ice_cube.transform));

  // ── Ctrl+A selects all visible; a normal click collapses to single ───────
  await pressKey(cdp, 'w');
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true }))`);
  await waitFor(cdp, 'Ctrl+A selects all 7', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 7`, 8000);
  const all = await selection(cdp);
  check('Ctrl+A selects all 7 orbit entities (meshes + lights + camera)', all.ids.length === 7 && all.overlay.includes('7 selected · pivot'), JSON.stringify(all));
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'normal click collapses to 1', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1`, 8000);
  const collapsed = await selection(cdp);
  check('normal Outliner click collapses the multi-selection to one', collapsed.ids.length === 1 && collapsed.ids[0] === 'hero_cube' && collapsed.overlay === 'selected · hero_cube', JSON.stringify(collapsed));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'multiselect-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT MULTISELECT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL multiselect E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT MULTISELECT E2E pass=${checks.length - failed} fail=${failed}`);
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
