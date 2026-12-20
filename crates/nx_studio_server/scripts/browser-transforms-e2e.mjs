#!/usr/bin/env node
/**
 * browser-transforms-e2e.mjs — real-Chrome E2E for P2-8 transform tools.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-transforms-e2e.mjs http://127.0.0.1:4192
 *
 * Verifies:
 *   - transform toolstrip: Move / Rotate / Scale / Select, World/Local, snap toggle
 *   - W/E/R/Q shortcuts (ignored while typing in a text field), X toggles space
 *   - Rotate ring tool: drag Y ring → snapped 10° rotation applied via CAS,
 *     undo restores exact euler angles
 *   - Scale axis tool: drag local X handle → snapped ×0.25 factor scale applied,
 *     Y/Z unchanged, undo restores exact scale
 *   - world/local axis direction visibly changes on the same selected entity
 *   - snap toggle OFF/ON text + aria state; no JS/console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9339), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4192').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9339);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/transforms-e2e');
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
  await sleep(150);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true }))`);
  await sleep(150);
}
async function getScene() {
  const response = await fetch(`${BASE}/api/scene`);
  return response.ok ? response.json() : null;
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
let beforeRotate;
let beforeScale;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== transform tools E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 25000);
  await waitFor(cdp, 'move tool active + axes', `(() => { const m = document.querySelector('#gizmo-move-btn'); return !!(m && m.classList.contains('is-active') && document.querySelector('#gizmo-axis-x') && document.querySelector('#gizmo-axis-y') && document.querySelector('#gizmo-axis-z')); })()`, 20000);
  await sleep(250);
  screenshots.move = await cdp.screenshot('transforms-move.png');
  const toolbar = await cdp.evaluate(`(() => { const t = document.querySelector('#gizmo-toolbar'); return { buttons: Array.from(t.querySelectorAll('[data-gizmo-tool]')).map((b) => b.dataset.gizmoTool), space: document.querySelector('#gizmo-space-btn')?.textContent.trim(), snap: document.querySelector('#gizmo-snap-toggle')?.textContent.trim(), snapLabel: document.querySelector('#gizmo-snap-label')?.textContent.trim() }; })()`);
  check('toolstrip exposes Select/Move/Rotate/Scale + World + snap 0.1m/10°/0.25×', toolbar.buttons.join(',') === 'select,move,rotate,scale' && toolbar.space === '世界' && toolbar.snap === '吸附 ON' && toolbar.snapLabel === '0.1 m · 10° · 0.25×', JSON.stringify(toolbar));

  // world vs local axis direction (hero_cube has rotation Y=20°, so local X differs)
  const worldAxis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); return { x1: Number(l.getAttribute('x1')), y1: Number(l.getAttribute('y1')), x2: Number(l.getAttribute('x2')), y2: Number(l.getAttribute('y2')) }; })()`);
  await click(cdp, '#gizmo-space-btn');
  await waitFor(cdp, 'local space', `document.querySelector('#gizmo-space-btn')?.textContent.trim() === '局部'`, 5000);
  const localAxis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); return { x1: Number(l.getAttribute('x1')), y1: Number(l.getAttribute('y1')), x2: Number(l.getAttribute('x2')), y2: Number(l.getAttribute('y2')) }; })()`);
  const axisDelta = Math.hypot(localAxis.x2 - worldAxis.x2, localAxis.y2 - worldAxis.y2);
  check('World → Local redraws the X axis along the entity rotation', axisDelta > 2, JSON.stringify({ worldAxis, localAxis, axisDelta }));
  await pressKey(cdp, 'x');
  await waitFor(cdp, 'X key toggles space back to World', `document.querySelector('#gizmo-space-btn')?.textContent.trim() === '世界'`, 5000);
  check('X shortcut toggles World/Local space', true);

  // W/E/R/Q shortcuts + input-field guard
  await pressKey(cdp, 'e');
  await waitFor(cdp, 'rotate tool via E + rings', `document.querySelector('#gizmo-rotate-btn')?.classList.contains('is-active') && document.querySelector('#gizmo-ring-x') && document.querySelector('#gizmo-ring-y') && document.querySelector('#gizmo-ring-z') && document.querySelector('#gizmo-ring-view')`, 8000);
  check('E selects Rotate and draws three axis rings + view ring', true);
  await cdp.evaluate(`(() => { const el = document.querySelector('#prompt-input'); el.dispatchEvent(new KeyboardEvent('keydown', { key: 'r', bubbles: true })); })()`);
  await sleep(150);
  check('W/E/R shortcuts are ignored while typing in a textarea', await cdp.evaluate(`document.querySelector('#gizmo-rotate-btn')?.classList.contains('is-active') === true`));
  await pressKey(cdp, 'q');
  await waitFor(cdp, 'select tool hides gizmo', `document.querySelector('#gizmo-select-btn')?.classList.contains('is-active') && !document.querySelector('#gizmo-axis-x') && !document.querySelector('#gizmo-ring-y') && !!document.querySelector('#gizmo-selection-marker')`, 8000);
  check('Q selects Select tool and hides gizmo axes/rings but keeps marker', true);
  await pressKey(cdp, 'e');
  await waitFor(cdp, 'rotate rings back', `document.querySelector('#gizmo-rotate-btn')?.classList.contains('is-active') && document.querySelector('#gizmo-ring-y')`, 8000);

  // Rotate around world Y by dragging the Y ring tangentially.
  beforeRotate = (await getScene()).scene.entities.hero_cube.transform.rotation_euler_deg;
  const rotateStart = await cdp.evaluate(`(() => {
    const path = document.querySelector('#gizmo-ring-y');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    const c = document.querySelector('#gizmo-selection-marker circle');
    const hx = Number(path.getAttribute('data-hit-x'));
    const hy = Number(path.getAttribute('data-hit-y'));
    const cx = Number(c.getAttribute('cx'));
    const cy = Number(c.getAttribute('cy'));
    let rx = hx - cx;
    let ry = hy - cy;
    const rl = Math.hypot(rx, ry) || 1;
    rx /= rl; ry /= rl;
    const tx = -ry; const ty = rx;
    const step = 40;
    return { x: ir.left + hx, y: ir.top + hy, x2: ir.left + hx + tx * step, y2: ir.top + hy + ty * step };
  })()`);
  screenshots.rotate = await cdp.screenshot('transforms-rotate.png');
  await cdp.mouseDrag(rotateStart.x, rotateStart.y, rotateStart.x2, rotateStart.y2, 10);
  const rotated = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.rotation_euler_deg[1] - beforeRotate[1]) >= 9, 'rotate apply', 60000);
  await waitFor(cdp, 'idle after rotate', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  const afterRotate = rotated.scene.entities.hero_cube.transform.rotation_euler_deg;
  const yDelta = afterRotate[1] - beforeRotate[1];
  check('Y-ring drag applies a rotation via CAS (world Y changes)', Math.abs(yDelta) >= 9 && rotated.revision >= 1, `before=${JSON.stringify(beforeRotate)} after=${JSON.stringify(afterRotate)} rev=${rotated.revision}`);
  check('rotation angle snaps to 10° steps and X/Z stay unchanged', Math.abs(yDelta % 10) < 1e-3 && Math.abs(afterRotate[0] - beforeRotate[0]) < 1e-3 && Math.abs(afterRotate[2] - beforeRotate[2]) < 1e-3, `before=${JSON.stringify(beforeRotate)} after=${JSON.stringify(afterRotate)}`);
  await waitFor(cdp, 'undo enabled after rotate', `document.querySelector('#undo-btn')?.disabled === false`, 15000);
  await click(cdp, '#undo-btn');
  const rotRestored = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.rotation_euler_deg) === JSON.stringify(beforeRotate), 'rotate undo', 30000);
  await waitFor(cdp, 'idle after rotate undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  check('UI undo restores exact pre-rotation Euler angles', JSON.stringify(rotRestored.scene.entities.hero_cube.transform.rotation_euler_deg) === JSON.stringify(beforeRotate));

  // Scale along local X (scale always uses the entity's own axes).
  await pressKey(cdp, 'r');
  await waitFor(cdp, 'scale tool via R + handles', `document.querySelector('#gizmo-scale-btn')?.classList.contains('is-active') && document.querySelector('#gizmo-axis-x') && !document.querySelector('#gizmo-ring-y')`, 8000);
  beforeScale = (await getScene()).scene.entities.hero_cube.transform.scale;
  const scaleStart = await cdp.evaluate(`(() => {
    const l = document.querySelector('#gizmo-axis-x');
    const ir = document.querySelector('#viewport-interact').getBoundingClientRect();
    const x1 = Number(l.getAttribute('x1')); const y1 = Number(l.getAttribute('y1'));
    const x2 = Number(l.getAttribute('x2')); const y2 = Number(l.getAttribute('y2'));
    const sx = x1 + (x2 - x1) * 0.68; const sy = y1 + (y2 - y1) * 0.68;
    const dx = x2 - x1; const dy = y2 - y1; const len = Math.hypot(dx, dy) || 1;
    const step = 36;
    return { x: ir.left + sx, y: ir.top + sy, x2: ir.left + sx + (dx / len) * step, y2: ir.top + sy + (dy / len) * step };
  })()`);
  screenshots.scale = await cdp.screenshot('transforms-scale.png');
  await cdp.mouseDrag(scaleStart.x, scaleStart.y, scaleStart.x2, scaleStart.y2, 10);
  const scaled = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.scale[0] - beforeScale[0]) > 0.15, 'scale apply', 60000);
  await waitFor(cdp, 'idle after scale', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  const afterScale = scaled.scene.entities.hero_cube.transform.scale;
  const ratio = afterScale[0] / beforeScale[0];
  check('X handle drag scales via CAS and snaps factor to 0.25× steps', ratio > 1.05 && Math.abs(ratio % 0.25) < 1e-3, `before=${JSON.stringify(beforeScale)} after=${JSON.stringify(afterScale)} ratio=${ratio}`);
  check('Y/Z scale unchanged by X-axis scale', Math.abs(afterScale[1] - beforeScale[1]) < 1e-6 && Math.abs(afterScale[2] - beforeScale[2]) < 1e-6, `before=${JSON.stringify(beforeScale)} after=${JSON.stringify(afterScale)}`);
  await waitFor(cdp, 'undo enabled after scale', `document.querySelector('#undo-btn')?.disabled === false`, 15000);
  await click(cdp, '#undo-btn');
  const scaleRestored = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.scale) === JSON.stringify(beforeScale), 'scale undo', 30000);
  await waitFor(cdp, 'idle after scale undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  check('UI undo restores exact pre-scale factors', JSON.stringify(scaleRestored.scene.entities.hero_cube.transform.scale) === JSON.stringify(beforeScale));

  // Snap master toggle text/aria.
  await click(cdp, '#gizmo-snap-toggle');
  const snapOff = await cdp.evaluate(`(() => ({ text: document.querySelector('#gizmo-snap-toggle')?.textContent.trim(), pressed: document.querySelector('#gizmo-snap-toggle')?.getAttribute('aria-pressed') }))()`);
  check('snap toggle switches to 吸附 OFF (aria-pressed=false)', snapOff.text === '吸附 OFF' && snapOff.pressed === 'false', JSON.stringify(snapOff));
  await click(cdp, '#gizmo-snap-toggle');
  await click(cdp, '#gizmo-move-btn');
  await waitFor(cdp, 'move axes return', `document.querySelector('#gizmo-axis-x') && document.querySelector('#gizmo-move-btn')?.classList.contains('is-active')`, 8000);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'transforms-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, beforeRotate, afterRotate, beforeScale, afterScale }, null, 2)}\n`);
  console.log(`RESULT TRANSFORMS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL transforms E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT TRANSFORMS E2E pass=${checks.length - failed} fail=${failed}`);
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
