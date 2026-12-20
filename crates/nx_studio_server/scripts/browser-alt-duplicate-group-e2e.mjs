#!/usr/bin/env node
/**
 * browser-alt-duplicate-group-e2e.mjs — real-Chrome E2E for P2-14:
 * Alt+drag duplicate, Ctrl+D group duplicate, two-step Delete group delete,
 * and the Move screen-facing view-plane ring.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-alt-duplicate-group-e2e.mjs http://127.0.0.1:4184
 *
 * Verifies:
 *   - Alt + X-axis drag: original hero_cube stays unchanged, a new
 *     hero_cube_copy spawns at the ghost transform (x moved, rotation/scale
 *     copied, tags: copy, no hero), selection = copy; one undo removes the copy
 *   - Shift hero+steel → Ctrl+D: both copies spawn in one apply
 *     (hero_cube_copy, steel_sphere_copy), originals unchanged, copies selected;
 *     undo removes both
 *   - Shift ice+lantern → Delete once only arms (revision unchanged, warning in
 *     transcript); Delete again removes both in one apply; undo restores both
 *   - Move screen-facing ring (#gizmo-move-view-ring): dragging its rightmost
 *     point moves hero in the camera plane (free move, non-grid), undo exact
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9343), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4184').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9343);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/alt-duplicate-group-e2e');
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
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1 + ((x2 - x1) * i) / steps, y: y1 + ((y2 - y1) * i) / steps, button: 'left', buttons: 1, modifiers });
      await sleep(28);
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
async function readScene() {
  return (await (await fetch(`${BASE}/api/scene`)).json());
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
async function pressKey(cdp, key, modifiers = {}) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }, ${JSON.stringify(modifiers)})))`);
  await sleep(150);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
async function axisSegment(cdp) {
  return cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); if (!l) return null; return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
}
async function waitStableGeometry(cdp) {
  let previous = null;
  for (let attempt = 0; attempt < 25; attempt += 1) {
    await sleep(200);
    const current = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const r = document.querySelector('#gizmo-move-view-ring'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); if (!l || !r) return null; return { axis: [Number(l.getAttribute('x1')), Number(l.getAttribute('y1')), Number(l.getAttribute('x2')), Number(l.getAttribute('y2'))], ring: [Number(r.getAttribute('data-hit-x')), Number(r.getAttribute('data-hit-y'))], ir: [ir.left, ir.top, ir.width, ir.height] }; })()`);
    if (!current) { previous = null; continue; }
    if (previous
      && current.axis.every((value, index) => Math.abs(value - previous.axis[index]) < 0.75)
      && current.ring.every((value, index) => Math.abs(value - previous.ring[index]) < 0.75)
      && current.ir.every((value, index) => Math.abs(value - previous.ir[index]) < 0.75)) {
      return current;
    }
    previous = current;
  }
  throw new Error('gizmo geometry did not stabilise');
}
async function selectionIds(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#entity-list .entity-row.is-selected')).map((row) => row.dataset.entityId)`);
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
  console.log(`== Alt-drag duplicate + group duplicate/delete + Move view ring E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes + view ring', `!!document.querySelector('#gizmo-axis-x') && !!document.querySelector('#gizmo-move-view-ring')`, 10000);
  await sleep(300);

  const base = await readScene();
  const hero0 = base.scene.entities.hero_cube.transform;

  // ── Alt+drag duplicate on X axis ──────────────────────────────────────────
  const stable = await waitStableGeometry(cdp);
  const axis = {
    x1: stable.ir[0] + stable.axis[0],
    y1: stable.ir[1] + stable.axis[1],
    x2: stable.ir[0] + stable.axis[2],
    y2: stable.ir[1] + stable.axis[3],
  };
  // 0.42 of the (8 px shortened) 78 px arrow ≈ 29 px from the origin, safely
  // inside the r=60 view-ring annulus even if the stage has just resized.
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10, 1);
  const altDup = await waitScene((scene) => scene.revision >= 1 && !!scene.scene.entities.hero_cube_copy, 'Alt-drag duplicate apply', 60000);
  await waitIdle(cdp);
  const copy = altDup.scene.entities.hero_cube_copy;
  const orig = altDup.scene.entities.hero_cube.transform;
  const altSel = await selectionIds(cdp);
  check('Alt+drag spawns hero_cube_copy at the ghost transform; originals unchanged',
    Math.abs(copy.transform.translation[0] - hero0.translation[0]) > 0.04 && Math.abs(copy.transform.translation[1] - hero0.translation[1]) < 1e-6 && Math.abs(copy.transform.translation[2] - hero0.translation[2]) < 1e-6,
    JSON.stringify({ orig: hero0.translation, copy: copy.transform.translation }));
  check('Alt copy keeps rotation/scale, gets copy tag (no hero tag), and becomes the selection',
    JSON.stringify(copy.transform.rotation_euler_deg) === JSON.stringify(hero0.rotation_euler_deg)
    && JSON.stringify(copy.transform.scale) === JSON.stringify(hero0.scale)
    && Array.isArray(copy.tags) && copy.tags.includes('copy') && !copy.tags.includes('hero')
    && altSel.length === 1 && altSel[0] === 'hero_cube_copy'
    && JSON.stringify(orig) === JSON.stringify(hero0),
    JSON.stringify({ altSel, tags: copy.tags }));
  screenshots.altDuplicate = await cdp.screenshot('alt-drag-duplicate.png');
  await click(cdp, '#undo-btn');
  const altUndo = await waitScene((scene) => scene.revision === 0 && !scene.scene.entities.hero_cube_copy && JSON.stringify(scene.scene.entities.hero_cube.transform) === JSON.stringify(hero0), 'Alt duplicate undo', 30000);
  await waitIdle(cdp);
  check('one undo removes the Alt-dragged copy and leaves the original intact', !altUndo.scene.entities.hero_cube_copy && JSON.stringify(altUndo.scene.entities.hero_cube.transform) === JSON.stringify(hero0));

  // ── Ctrl+D group duplicate ────────────────────────────────────────────────
  await waitFor(cdp, 'move axes after undo', `!!document.querySelector('#gizmo-axis-x')`, 8000);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await shiftRowClick(cdp, 'steel_sphere');
  await waitFor(cdp, 'group [hero, steel] selected', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere'`, 8000);
  const beforeGroupDup = await readScene();
  await pressKey(cdp, 'd', { ctrlKey: true });
  const groupDup = await waitScene((scene) => scene.revision >= 1 && !!scene.scene.entities.hero_cube_copy && !!scene.scene.entities.steel_sphere_copy, 'Ctrl+D group duplicate apply', 60000);
  await waitIdle(cdp);
  const dupSel = await selectionIds(cdp);
  check('Ctrl+D duplicates both selected entities in one apply; originals unchanged',
    JSON.stringify(groupDup.scene.entities.hero_cube.transform) === JSON.stringify(beforeGroupDup.scene.entities.hero_cube.transform)
    && JSON.stringify(groupDup.scene.entities.steel_sphere.transform) === JSON.stringify(beforeGroupDup.scene.entities.steel_sphere.transform)
    && groupDup.scene.entities.hero_cube_copy.tags.includes('copy') && groupDup.scene.entities.steel_sphere_copy.tags.includes('copy'),
    JSON.stringify({ entities: Object.keys(groupDup.scene.entities) }));
  check('Ctrl+D selects both copies (2 rows, primary steel_sphere_copy)', dupSel.length === 2 && dupSel.includes('hero_cube_copy') && dupSel.includes('steel_sphere_copy') && (await cdp.evaluate(`document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId`)) === 'steel_sphere_copy', JSON.stringify(dupSel));
  screenshots.groupDuplicate = await cdp.screenshot('group-duplicate.png');
  await click(cdp, '#undo-btn');
  const dupUndo = await waitScene((scene) => scene.revision === 0 && !scene.scene.entities.hero_cube_copy && !scene.scene.entities.steel_sphere_copy, 'group duplicate undo', 30000);
  await waitIdle(cdp);
  check('one undo removes both Ctrl+D copies', !dupUndo.scene.entities.hero_cube_copy && !dupUndo.scene.entities.steel_sphere_copy);

  // ── two-step Delete group delete ──────────────────────────────────────────
  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await shiftRowClick(cdp, 'lantern');
  await waitFor(cdp, 'group [ice, lantern] selected', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'lantern'`, 8000);
  await pressKey(cdp, 'Delete');
  await sleep(350);
  const armed = await readScene();
  const armedNote = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('first Delete only arms the group delete (revision unchanged, warning shown)', armed.revision === 0 && armed.scene.entities.ice_cube && armed.scene.entities.lantern && armedNote.includes('删除 2 个选中实体？'), JSON.stringify({ revision: armed.revision, armedNote }));
  await pressKey(cdp, 'Delete');
  const deleted = await waitScene((scene) => scene.revision >= 1 && !scene.scene.entities.ice_cube && !scene.scene.entities.lantern, 'group delete apply', 60000);
  await waitIdle(cdp);
  check('second Delete removes both selected entities in one apply, others remain', deleted.scene.entities.hero_cube && deleted.scene.entities.steel_sphere && deleted.scene.entities.ground && !deleted.scene.entities.ice_cube && !deleted.scene.entities.lantern, JSON.stringify({ entities: Object.keys(deleted.scene.entities) }));
  await click(cdp, '#undo-btn');
  const delUndo = await waitScene((scene) => scene.revision === 0 && !!scene.scene.entities.ice_cube && !!scene.scene.entities.lantern, 'group delete undo', 30000);
  await waitIdle(cdp);
  check('one undo restores both deleted entities', !!delUndo.scene.entities.ice_cube && !!delUndo.scene.entities.lantern);

  // ── Move screen-facing view-plane ring ────────────────────────────────────
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero single + move view ring', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && !!document.querySelector('#gizmo-move-view-ring') && !!document.querySelector('#gizmo-axis-x')`, 8000);
  const beforeRing = (await readScene()).scene.entities.hero_cube.transform.translation;
  const ringPoint = await cdp.evaluate(`(() => { const ring = document.querySelector('#gizmo-move-view-ring'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: ir.left + Number(ring.getAttribute('data-hit-x')), y: ir.top + Number(ring.getAttribute('data-hit-y')) }; })()`);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ringPoint.x, y: ringPoint.y });
  await waitFor(cdp, 'view ring hover highlight', `document.querySelector('#gizmo-move-view-ring')?.getAttribute('stroke') === '#ffe066'`, 6000);
  screenshots.viewRing = await cdp.screenshot('move-view-ring-hover.png');
  await cdp.mouseDrag(ringPoint.x, ringPoint.y, ringPoint.x + 38, ringPoint.y - 26, 10);
  const ringMoved = await waitScene((scene) => scene.revision >= 1 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) !== JSON.stringify(beforeRing), 'Move view-ring apply', 60000);
  await waitIdle(cdp);
  const ringAfter = ringMoved.scene.entities.hero_cube.transform.translation;
  const displacement = Math.hypot(ringAfter[0] - beforeRing[0], ringAfter[1] - beforeRing[1], ringAfter[2] - beforeRing[2]);
  check('dragging the Move view ring translates hero freely in the camera plane (non-axis)', displacement > 0.08 && (Math.abs(ringAfter[0] - beforeRing[0]) > 0.02) && (Math.abs(ringAfter[1] - beforeRing[1]) > 0.02 || Math.abs(ringAfter[2] - beforeRing[2]) > 0.02), JSON.stringify({ beforeRing, ringAfter, displacement }));
  await click(cdp, '#undo-btn');
  const ringUndo = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) === JSON.stringify(beforeRing), 'Move view-ring undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact translation after view-ring move', JSON.stringify(ringUndo.scene.entities.hero_cube.transform.translation) === JSON.stringify(beforeRing));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'alt-duplicate-group-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ALT/GROUP/VIEW-RING E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Alt/group/view-ring E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ALT/GROUP/VIEW-RING E2E pass=${checks.length - failed} fail=${failed}`);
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
