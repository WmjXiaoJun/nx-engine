#!/usr/bin/env node
/**
 * browser-animator-curve-drag-e2e.mjs — real-Chrome E2E for P2-45:
 * editable F-curve component handles in Animator curves view. Each curve key
 * has 3 transparent `.animator-curve-handle` circles (X/Y/Z). Vertical pointer
 * drag maps pixel delta through the chart's value range (old auto-range mapping,
 * 140-unit view box / 124-unit plot height) to a 2-decimal component value,
 * then commits through `sequencerCurveValue` → one CAS `animations` apply +
 * undo (message `已拖动曲线 … <axis>: old → new（apply 可 undo）`). Click
 * without drag selects the key. Tests: bounce translation Y key #2 drag up
 * 1.95 → ~2.16 (chart max follows), undo; constant X key #3 drag down
 * 0 → ~−0.19 (new range); handle click selection; no JS/console errors.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/animation-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-animator-curve-drag-e2e.mjs http://127.0.0.1:4151
 *
 * Env: CHROME_PATH, CDP_PORT (default 9379), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4151').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9379);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/animator-curve-drag-e2e');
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
  async mouseDrag(x1, y1, x2, y2, steps = 8) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
    for (let i = 1; i <= steps; i += 1) {
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1 + ((x2 - x1) * i) / steps, y: y1 + ((y2 - y1) * i) / steps, button: 'left', buttons: 1 });
      await sleep(30);
    }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button: 'left', buttons: 0, clickCount: 1 });
  }
  async mouseClick(x, y) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1 });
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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(180);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
async function transcriptTail(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ')`);
}
async function scrollCurves(cdp) {
  await cdp.evaluate(`document.querySelector('#animator-curves .animator-curve-chart')?.scrollIntoView({ block: 'nearest' })`);
  await sleep(280);
}
async function handleGeometry(cdp, trackIndex, keyIndex, component) {
  return cdp.evaluate(`(() => {
    const h = document.querySelector('#animator-curves .animator-curve-handle[data-track-index="${trackIndex}"][data-key-index="${keyIndex}"][data-component="${component}"]');
    if (!h) return null;
    const r = h.getBoundingClientRect();
    const wrap = h.closest('.animator-curve-wrap').getBoundingClientRect();
    const line = document.querySelector('#animator-curves .animator-curve-chart[data-track-index="${trackIndex}"] .animator-curve-line[data-component="${component}"]');
    return { x: r.left + r.width / 2, y: r.top + r.height / 2, wrapH: wrap.height, min: Number(line.getAttribute('data-min')), max: Number(line.getAttribute('data-max')), cursor: getComputedStyle(h).cursor };
  })()`);
}
function expectedDraggedValue(geom, oldValue, dyPx) {
  const span = geom.max - geom.min;
  const pad = span > 1e-9 ? span * 0.12 : 1;
  const lo = geom.min - pad; const hi = geom.max + pad;
  const dyUnits = dyPx * (140 / Math.max(1, geom.wrapH));
  return Math.round((oldValue - dyUnits * ((hi - lo) / 124)) * 100) / 100;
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
  console.log(`== Animator curve value drag E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'animation scene ready', `document.querySelector('#scene-name')?.textContent.includes('Animation') && document.querySelector('#scene-body')?.textContent.includes('Bouncing Cube')`, 30000);
  await sleep(500);
  const base = await readScene();
  const clipId = 'bounce';
  const baseKeys = JSON.parse(JSON.stringify(base.scene.animations[clipId].tracks[0].keys));
  if (baseKeys.length !== 5) throw new Error('unexpected fixture');

  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="animator"]');
  await waitFor(cdp, 'animator ready', `!!document.querySelector('#animator-summary') && !!document.querySelector('#animator-view-curves')`, 12000);
  await click(cdp, '#animator-view-curves');
  await waitFor(cdp, 'bounce curves + handles', `document.querySelectorAll('#animator-curves .animator-curve-chart').length === 2 && document.querySelectorAll('#animator-curves .animator-curve-handle').length === 30`, 10000);
  const note = await cdp.evaluate(`document.querySelector('#animator-summary .field-note')?.textContent ?? ''`);
  const hint = await cdp.evaluate(`document.querySelector('#animator-key-detail-text')?.textContent ?? ''`);
  check('curves view shows 30 value handles (3 components × 5 keys × 2 tracks); note mentions curves can drag component values (CAS apply/undo) while timeline rule stays; hint mentions 上下拖动分量圆点', (await cdp.evaluate(`document.querySelectorAll('#animator-curves .animator-curve-handle').length`)) === 30 && note.includes('曲线视图可上下拖分量圆点改值') && note.includes('一次 CAS apply') && note.includes('此页不直接修改关键帧') && hint.includes('上下拖动分量圆点'), JSON.stringify({ note: note.slice(-120), hint }));

  // ── drag bounce translation Y key #2 (index 1) upward 18px: 1.95 → ~2.16 ──
  await scrollCurves(cdp);
  const gY0 = await handleGeometry(cdp, 0, 1, 'y');
  check('Y handle for bounce translation key #2 is present with ns-resize cursor; initial chart range 0.80..1.95', !!gY0 && gY0.cursor === 'ns-resize' && gY0.min === 0.8 && gY0.max === 1.95 && Math.abs(gY0.wrapH - 140) < 2, JSON.stringify(gY0));
  const expectedY = expectedDraggedValue(gY0, 1.95, -18);
  await cdp.mouseDrag(gY0.x, gY0.y, gY0.x, gY0.y - 18, 8);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.animations[clipId].tracks[0].keys[1]?.value?.[1] - 1.95) > 0.05, 'curve Y drag apply', 90000);
  await waitIdle(cdp);
  const movedKeys = moved.scene.animations[clipId].tracks[0].keys;
  check('vertical drag up on Y handle at key #2 raises only Y 1.95 → expected ~2.16: revision 1, X/Z, at and other keys unchanged', moved.revision === 1 && Math.abs(movedKeys[1].value[1] - expectedY) < 0.02 && movedKeys[1].value[1] > 2.0 && movedKeys[1].value[0] === 0 && movedKeys[1].value[2] === -0.1 && movedKeys[1].at === 0.5 && movedKeys.every((k, i) => i === 1 || JSON.stringify(k) === JSON.stringify(baseKeys[i])), JSON.stringify({ expectedY, moved: movedKeys[1] }));
  await waitFor(cdp, 'selected key + updated chart', `!!document.querySelector('#animator-curves .animator-curve-keyband.is-selected[data-key-index="1"]') && Number(document.querySelector('#animator-curves .animator-curve-line[data-component="y"]')?.getAttribute('data-max')) > 2.0`, 8000);
  const after = await cdp.evaluate(`(() => ({ detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '', band: document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') ?? '', dots: document.querySelectorAll('#animator-curves .animator-curve-point.is-selected').length, lineMax: Number(document.querySelector('#animator-curves .animator-curve-line[data-component="y"]')?.getAttribute('data-max')) }))()`);
  const tailY = await transcriptTail(cdp);
  check('after Y drag: key #2 remains selected (band+3 dots), detail shows updated Y, chart Y max follows (>2), transcript 已拖动曲线 hero_cube · translation 关键帧 #2 Y: 1.95 → … apply 可 undo', after.band === '1' && after.dots === 3 && after.detail.includes(`关键帧 #2 @ 0.50 s`) && after.detail.includes(expectedY.toFixed(2)) && after.lineMax === expectedY && tailY.includes('已拖动曲线 hero_cube') && tailY.includes('translation 关键帧 #2 Y: 1.95 →') && tailY.includes('apply 可 undo'), JSON.stringify({ after, tailY }));
  screenshots.y = await cdp.screenshot('animator-curve-y-dragged.png');

  // ── undo restores exact base keys / chart range ───────────────────────────
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.animations[clipId].tracks[0].keys) === JSON.stringify(baseKeys), 'undo curve Y drag', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'chart Y max restored', `Number(document.querySelector('#animator-curves .animator-curve-line[data-component="y"]')?.getAttribute('data-max')) === 1.95`, 8000);
  check('one undo restores the exact 5 base keys (rev 0) and its chart Y max returns to 1.95', (await readScene()).revision === 0 && JSON.stringify((await readScene()).scene.animations[clipId].tracks[0].keys) === JSON.stringify(baseKeys));

  // ── drag constant X handle at key #3 (index 2) down 12px: 0 → ~−0.19 ──────
  await click(cdp, '#animator-curve-component-x');
  await waitFor(cdp, 'X-only component handles', `document.querySelectorAll('#animator-curves .animator-curve-handle').length === 10 && Array.from(document.querySelectorAll('#animator-curves .animator-curve-handle')).every((n) => n.getAttribute('data-component') === 'x')`, 8000);
  check('component selector X limits handles to the 10 X handles so overlapping constant X/Z points can be dragged independently', (await cdp.evaluate(`document.querySelector('#animator-curve-component-x')?.getAttribute('aria-selected') === 'true' && document.querySelectorAll('#animator-curves .animator-curve-handle[data-component="x"]').length === 10`)) === true);
  await scrollCurves(cdp);
  const gX0 = await handleGeometry(cdp, 0, 2, 'x');
  const expectedX = expectedDraggedValue(gX0, 0, 12);
  await cdp.mouseDrag(gX0.x, gX0.y, gX0.x, gX0.y + 12, 8);
  const movedX = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.animations[clipId].tracks[0].keys[2]?.value?.[0]) > 0.05, 'curve X drag apply', 90000);
  await waitIdle(cdp);
  const xKeys = movedX.scene.animations[clipId].tracks[0].keys;
  check('dragging the constant X handle down changes only X 0 → expected ~−0.19: Y 0.8/Z −0.1/at 1.0 unchanged, revision 1', Math.abs(xKeys[2].value[0] - expectedX) < 0.02 && xKeys[2].value[0] < -0.1 && xKeys[2].value[1] === 0.8 && xKeys[2].value[2] === -0.1 && xKeys[2].at === 1 && xKeys.every((k, i) => i === 2 || JSON.stringify(k) === JSON.stringify(baseKeys[i])), JSON.stringify({ expectedX, moved: xKeys[2] }));
  await waitFor(cdp, 'chart X range updated', `Number(document.querySelector('#animator-curves .animator-curve-line[data-component="x"]')?.getAttribute('data-min')) < -0.1`, 8000);
  const xAfter = await cdp.evaluate(`({ min: Number(document.querySelector('#animator-curves .animator-curve-line[data-component="x"]')?.getAttribute('data-min')), max: Number(document.querySelector('#animator-curves .animator-curve-line[data-component="x"]')?.getAttribute('data-max')), detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '' })`);
  const tailX = await transcriptTail(cdp);
  check('X chart re-ranges to negative min / 0 max, key #3 detail shows new X, transcript X: 0.00 → −0.19', Math.abs(xAfter.min - expectedX) < 1e-6 && xAfter.max === 0 && xAfter.detail.includes('关键帧 #3 @ 1.00 s') && xAfter.detail.includes(expectedX.toFixed(2)) && tailX.includes('translation 关键帧 #3 X: 0.00 →') && tailX.includes(expectedX.toFixed(2)), JSON.stringify({ xAfter, tailX }));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.animations[clipId].tracks[0].keys) === JSON.stringify(baseKeys), 'undo curve X drag', 60000);
  await waitIdle(cdp);
  check('one undo restores the X value and exact base keys (rev 0)', (await readScene()).revision === 0 && JSON.stringify((await readScene()).scene.animations[clipId].tracks[0].keys) === JSON.stringify(baseKeys));

  // ── plain click on a handle selects the key without editing ───────────────
  await waitFor(cdp, 'handles after undo', `document.querySelectorAll('#animator-curves .animator-curve-handle').length === 10 && Array.from(document.querySelectorAll('#animator-curves .animator-curve-handle')).every((n) => n.getAttribute('data-component') === 'x')`, 8000);
  await click(cdp, '#animator-curve-component-y');
  await waitFor(cdp, 'Y-only component handles', `document.querySelectorAll('#animator-curves .animator-curve-handle').length === 10 && Array.from(document.querySelectorAll('#animator-curves .animator-curve-handle')).every((n) => n.getAttribute('data-component') === 'y')`, 8000);
  await scrollCurves(cdp);
  const gClick = await handleGeometry(cdp, 0, 3, 'y');
  await cdp.mouseClick(gClick.x, gClick.y);
  await waitFor(cdp, 'handle click selects key #4', `document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #4 @ 1.50 s') && document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') === '3'`, 8000);
  const clickState = await cdp.evaluate(`({ detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '', dots: document.querySelectorAll('#animator-curves .animator-curve-point.is-selected').length, band: document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') })`);
  check('plain click on handle (no movement) selects key #4 @ 1.50 s (band+3 dots) without changing revision or values', clickState.band === '3' && clickState.dots === 3 && clickState.detail.includes('关键帧 #4 @ 1.50 s') && (await readScene()).revision === 0 && JSON.stringify((await readScene()).scene.animations[clipId].tracks[0].keys) === JSON.stringify(baseKeys), JSON.stringify(clickState));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'animator-curve-drag-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ANIMATOR CURVE DRAG E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Animator curve value drag E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ANIMATOR CURVE DRAG E2E pass=${checks.length - failed} fail=${failed}`);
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
