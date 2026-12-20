#!/usr/bin/env node
/**
 * browser-editor-ergonomics-e2e.mjs — real-Chrome E2E for P2-12:
 * per-type snap chips (GRID/ANGLE/SCALE, Shift+click cycles values),
 * gizmo handle hover highlight, right-click drag cancel, session entity locks.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-editor-ergonomics-e2e.mjs http://127.0.0.1:4187
 *
 * Verifies:
 *   - initial chips GRID 0.1m / ANGLE 10° / SCALE 0.25× all on; hidden legacy
 *     #gizmo-snap-label still reads "0.1 m · 10° · 0.25×"
 *   - Shift+click GRID cycles 0.1→0.5; plain click toggles it off; master
 *     snap OFF turns all chips off and ON restores per-type modes; grid returns
 *     to 0.1m after cycling
 *   - hovering the X axis turns its stroke #ffe066; moving away restores #ff6f6f
 *   - a right mouse press mid-drag cancels the whole drag: revision stays 0,
 *     translation unchanged, no busy lock
 *   - locking hero_cube removes its gizmo handles and shows the locked hint;
 *     with hero_cube locked + steel_sphere primary, an X-axis group drag moves
 *     only steel_sphere (hero_cube unchanged), one undo restores steel;
 *     unlocking hero restores its handles
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9345), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4187').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9345);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/editor-ergonomics-e2e');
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
  async mouseMove(x, y) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  }
  async mouseDrag(x1, y1, x2, y2, steps = 8) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
    for (let i = 1; i <= steps; i += 1) {
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1 + ((x2 - x1) * i) / steps, y: y1 + ((y2 - y1) * i) / steps, button: 'left', buttons: 1 });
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
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
async function axisSegment(cdp) {
  return cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); if (!l) return null; return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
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
  console.log(`== editor ergonomics E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);

  const before = (await (await fetch(`${BASE}/api/scene`)).json()).scene;
  const heroT0 = before.entities.hero_cube.transform.translation;

  // ── per-type snap chips ────────────────────────────────────────────────────
  const chips0 = await cdp.evaluate(`(() => Object.fromEntries(['grid','angle','scale'].map((t) => { const el = document.querySelector('#gizmo-snap-' + t); return [t, { text: el.textContent.trim(), pressed: el.getAttribute('aria-pressed'), on: el.classList.contains('is-on') }]; })))()`);
  const legacyLabel = await cdp.evaluate(`document.querySelector('#gizmo-snap-label')?.textContent.trim()`);
  check('initial chips GRID 0.1m / ANGLE 10° / SCALE 0.25× all on; legacy label preserved',
    chips0.grid.text === 'GRID 0.1m' && chips0.angle.text === 'ANGLE 10°' && chips0.scale.text === 'SCALE 0.25×'
    && chips0.grid.pressed === 'true' && chips0.angle.pressed === 'true' && chips0.scale.pressed === 'true'
    && legacyLabel === '0.1 m · 10° · 0.25×', JSON.stringify({ chips0, legacyLabel }));

  await cdp.evaluate(`document.querySelector('#gizmo-snap-grid').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey: true }))`);
  await waitFor(cdp, 'grid chip cycles to 0.5m', `document.querySelector('#gizmo-snap-grid')?.textContent.trim() === 'GRID 0.5m'`, 5000);
  const gridCycle = await cdp.evaluate(`({ grid: document.querySelector('#gizmo-snap-grid').textContent.trim(), label: document.querySelector('#gizmo-snap-label').textContent.trim() })`);
  check('Shift+click GRID cycles 0.1 → 0.5 m and updates the readout', gridCycle.grid === 'GRID 0.5m' && gridCycle.label === '0.5 m · 10° · 0.25×', JSON.stringify(gridCycle));

  await click(cdp, '#gizmo-snap-grid');
  const gridOff = await cdp.evaluate(`({ pressed: document.querySelector('#gizmo-snap-grid').getAttribute('aria-pressed'), on: document.querySelector('#gizmo-snap-grid').classList.contains('is-on'), angle: document.querySelector('#gizmo-snap-angle').getAttribute('aria-pressed') })`);
  check('plain click toggles only GRID off; ANGLE stays on', gridOff.pressed === 'false' && !gridOff.on && gridOff.angle === 'true', JSON.stringify(gridOff));

  await click(cdp, '#gizmo-snap-toggle');
  const masterOff = await cdp.evaluate(`Array.from(document.querySelectorAll('[data-snap-type]')).map((el) => el.getAttribute('aria-pressed'))`);
  check('master 吸附 OFF turns every chip off', masterOff.join(',') === 'false,false,false', JSON.stringify(masterOff));
  await click(cdp, '#gizmo-snap-toggle');
  const masterOn = await cdp.evaluate(`Array.from(document.querySelectorAll('[data-snap-type]')).map((el) => el.getAttribute('aria-pressed'))`);
  check('master 吸附 ON restores per-type modes (GRID still off, ANGLE/SCALE on)', masterOn.join(',') === 'false,true,true', JSON.stringify(masterOn));
  await click(cdp, '#gizmo-snap-grid');
  for (let i = 0; i < 8; i += 1) {
    await cdp.evaluate(`document.querySelector('#gizmo-snap-grid').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey: true }))`);
    await sleep(40);
  }
  await waitFor(cdp, 'grid chip returns to 0.1m', `document.querySelector('#gizmo-snap-grid')?.textContent.trim() === 'GRID 0.1m'`, 5000);
  check('grid step cycles back to 0.1 m and chip is on again', (await cdp.evaluate(`document.querySelector('#gizmo-snap-grid').getAttribute('aria-pressed')`)) === 'true');

  // ── hover highlight on the X axis ─────────────────────────────────────────
  let axis = await axisSegment(cdp);
  const hoverX = axis.x1 + (axis.x2 - axis.x1) * 0.55;
  const hoverY = axis.y1 + (axis.y2 - axis.y1) * 0.55;
  await cdp.mouseMove(hoverX, hoverY);
  await waitFor(cdp, 'X axis hover stroke', `document.querySelector('#gizmo-axis-x')?.getAttribute('stroke') === '#ffe066'`, 6000);
  const hover = await cdp.evaluate(`({ x: document.querySelector('#gizmo-axis-x')?.getAttribute('stroke'), y: document.querySelector('#gizmo-axis-y')?.getAttribute('stroke') })`);
  check('hovering the X axis highlights only X in #ffe066', hover.x === '#ffe066' && hover.y === '#86e894', JSON.stringify(hover));
  screenshots.hover = await cdp.screenshot('gizmo-hover-highlight.png');
  await cdp.mouseMove(axis.x1 + 8, axis.y1 - 110);
  await waitFor(cdp, 'X axis hover clears', `document.querySelector('#gizmo-axis-x')?.getAttribute('stroke') === '#ff6f6f'`, 6000);
  check('moving off the handle restores the axis color', true);

  // ── right-click cancel mid-drag ───────────────────────────────────────────
  axis = await axisSegment(cdp);
  const rx = axis.x1 + (axis.x2 - axis.x1) * 0.62;
  const ry = axis.y1 + (axis.y2 - axis.y1) * 0.62;
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rx, y: ry });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rx, y: ry, button: 'left', buttons: 1, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rx + 30, y: ry + 2, button: 'left', buttons: 1 });
  await sleep(150);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rx + 30, y: ry + 2, button: 'right', buttons: 3, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rx + 30, y: ry + 2, button: 'right', buttons: 1, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rx + 30, y: ry + 2, button: 'left', buttons: 0, clickCount: 1 });
  await sleep(600);
  const afterCancel = (await (await fetch(`${BASE}/api/scene`)).json());
  const cancelState = await cdp.evaluate(`({ busy: document.querySelector('#scene-lock-note')?.hidden === false, axes: !!document.querySelector('#gizmo-axis-x'), hint: document.querySelector('#gizmo-hint')?.textContent.trim() })`);
  check('right mouse press mid-drag cancels without writing (revision 0, translation unchanged)', afterCancel.revision === 0 && JSON.stringify(afterCancel.scene.entities.hero_cube.transform.translation) === JSON.stringify(heroT0) && !cancelState.busy && cancelState.axes, JSON.stringify({ revision: afterCancel.revision, cancelState }));

  // ── session locks ─────────────────────────────────────────────────────────
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero locked: no handles + locked hint', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'true' && !document.querySelector('#gizmo-axis-x') && (document.querySelector('#gizmo-hint')?.textContent.includes('已锁定') ?? false)`, 8000);
  const lockedHint = await cdp.evaluate(`({ hint: document.querySelector('#gizmo-hint')?.textContent.trim(), handles: document.querySelectorAll('#viewport-gizmo-svg .gizmo-axis-line, #viewport-gizmo-svg .gizmo-plane-handle, #viewport-gizmo-svg .gizmo-ring-line').length, marker: !!document.querySelector('#gizmo-selection-marker') })`);
  check('locking the primary removes all gizmo handles, keeps the marker and shows the locked hint', lockedHint.handles === 0 && lockedHint.marker && lockedHint.hint.includes('已锁定'), JSON.stringify(lockedHint));
  screenshots.locked = await cdp.screenshot('editor-locked-primary.png');

  await shiftRowClick(cdp, 'steel_sphere');
  await waitFor(cdp, 'group [hero(locked), steel] pivot steel with handles', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'steel_sphere' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && !!document.querySelector('#gizmo-axis-x')`, 8000);
  const steelT0 = (await (await fetch(`${BASE}/api/scene`)).json()).scene.entities.steel_sphere.transform.translation;
  const steelAxis = await axisSegment(cdp);
  const sx = steelAxis.x1 + (steelAxis.x2 - steelAxis.x1) * 0.62;
  const sy = steelAxis.y1 + (steelAxis.y2 - steelAxis.y1) * 0.62;
  await cdp.mouseDrag(sx, sy, sx + 36, sy + 2, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.steel_sphere.transform.translation[0] - steelT0[0]) > 0.04, 'locked-group move apply', 60000);
  await waitIdle(cdp);
  check('with hero locked and steel primary, the group drag moves only steel_sphere (hero unchanged)', JSON.stringify(moved.scene.entities.hero_cube.transform.translation) === JSON.stringify(heroT0) && Math.abs(moved.scene.entities.steel_sphere.transform.translation[0] - steelT0[0]) > 0.04, JSON.stringify({ steel: moved.scene.entities.steel_sphere.transform.translation, hero: moved.scene.entities.hero_cube.transform.translation }));
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.steel_sphere.transform.translation) === JSON.stringify(steelT0), 'locked-group undo', 30000);
  await waitIdle(cdp);
  check('one undo restores steel_sphere; hero was never written', JSON.stringify(undone.scene.entities.hero_cube.transform.translation) === JSON.stringify(heroT0));

  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero lock removed', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'false'`, 6000);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero single + gizmo axes restored', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && !!document.querySelector('#gizmo-axis-x')`, 8000);
  const unlocked = await cdp.evaluate(`({ hint: document.querySelector('#gizmo-hint')?.textContent.trim(), lock: document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') })`);
  check('unlocking hero restores its handles and normal move hint', unlocked.lock === 'false' && !unlocked.hint.includes('已锁定') && unlocked.hint.includes('Shift/Ctrl'), JSON.stringify(unlocked));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'editor-ergonomics-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT EDITOR ERGONOMICS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL editor ergonomics E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT EDITOR ERGONOMICS E2E pass=${checks.length - failed} fail=${failed}`);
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
