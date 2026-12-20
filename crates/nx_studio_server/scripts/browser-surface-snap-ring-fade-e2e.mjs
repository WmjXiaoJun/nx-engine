#!/usr/bin/env node
/**
 * browser-surface-snap-ring-fade-e2e.mjs — real-Chrome E2E for P2-15:
 * SURFACE snapping (pivot snaps to the picked world hit point, selected ids
 * excluded, one apply/undo) and rotate-ring far-half dimming.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-surface-snap-ring-fade-e2e.mjs http://127.0.0.1:4183
 *
 * Verifies:
 *   - Rotate mode: base rings have stroke-opacity 0.24 and a *_front overlay
 *     path exists for all three axes (far half dimmed, near half opaque)
 *   - #gizmo-snap-surface starts off; click turns it on (aria-pressed true,
 *     is-on); master OFF/ON keeps per-type state
 *   - with SURFACE on, dragging the Move view ring to a ground point snaps
 *     hero_cube's pivot to the /api/pick hit point of that pointer position
 *     (exclude=[hero_cube], hit=ground, point y≈0.01), x/y/z match the probe;
 *     hint says 表面吸附; transcript message says 已表面吸附; one undo restores
 *     exact translation
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9347), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4183').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9347);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/surface-snap-ring-fade-e2e');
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
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(150);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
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
  console.log(`== surface snapping + rotate ring far-half fade E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes + ring', `!!document.querySelector('#gizmo-axis-x') && !!document.querySelector('#gizmo-move-view-ring')`, 10000);
  await sleep(300);

  const base = await (await fetch(`${BASE}/api/scene`)).json();
  const hero0 = base.scene.entities.hero_cube.transform.translation.slice();

  // ── Rotate rings: far half dimmed + front overlay ─────────────────────────
  await pressKey(cdp, 'e');
  await waitFor(cdp, 'rotate rings + front overlays', `!!document.querySelector('#gizmo-ring-y') && !!document.querySelector('#gizmo-ring-y-front') && !!document.querySelector('#gizmo-ring-x-front') && !!document.querySelector('#gizmo-ring-z-front')`, 8000);
  const ringStyle = await cdp.evaluate(`(() => {
    const back = document.querySelector('#gizmo-ring-y');
    const front = document.querySelector('#gizmo-ring-y-front');
    return {
      baseOpacity: Number(back?.getAttribute('stroke-opacity')),
      frontOpacityAttr: front?.getAttribute('stroke-opacity'),
      frontComputedOpacity: front ? getComputedStyle(front).strokeOpacity : null,
      frontLen: (front?.getAttribute('d') ?? '').length,
      baseLen: (back?.getAttribute('d') ?? '').length,
      frontSegments: ((front?.getAttribute('d') ?? '').match(/L/g) ?? []).length,
      baseSegments: ((back?.getAttribute('d') ?? '').match(/L/g) ?? []).length,
      fronts: document.querySelectorAll('.gizmo-ring-front').length,
    };
  })()`);
  check('rotate ring base is dimmed (opacity 0.24) and front half gets an opaque overlay path', Math.abs(ringStyle.baseOpacity - 0.24) < 1e-6 && ringStyle.frontComputedOpacity === '1' && ringStyle.frontLen > 30 && ringStyle.frontSegments >= 10 && ringStyle.frontSegments < ringStyle.baseSegments && ringStyle.fronts === 3, JSON.stringify(ringStyle));
  screenshots.rings = await cdp.screenshot('ring-far-half-fade.png');

  // ── SURFACE chip off → on; master OFF/ON preserves it ─────────────────────
  await pressKey(cdp, 'w');
  await waitFor(cdp, 'move view ring back', `!!document.querySelector('#gizmo-move-view-ring')`, 8000);
  const surfaceInit = await cdp.evaluate(`({ pressed: document.querySelector('#gizmo-snap-surface')?.getAttribute('aria-pressed'), text: document.querySelector('#gizmo-snap-surface')?.textContent.trim(), on: document.querySelector('#gizmo-snap-surface')?.classList.contains('is-on') })`);
  check('SURFACE chip starts off and is labelled SURFACE', surfaceInit.pressed === 'false' && surfaceInit.text === 'SURFACE' && !surfaceInit.on, JSON.stringify(surfaceInit));
  await click(cdp, '#gizmo-snap-surface');
  const surfaceOn = await cdp.evaluate(`({ pressed: document.querySelector('#gizmo-snap-surface')?.getAttribute('aria-pressed'), on: document.querySelector('#gizmo-snap-surface')?.classList.contains('is-on') })`);
  check('clicking SURFACE turns it on', surfaceOn.pressed === 'true' && surfaceOn.on, JSON.stringify(surfaceOn));
  await click(cdp, '#gizmo-snap-toggle');
  await click(cdp, '#gizmo-snap-toggle');
  const surfaceAfterMaster = await cdp.evaluate(`({ surface: document.querySelector('#gizmo-snap-surface')?.getAttribute('aria-pressed'), grid: document.querySelector('#gizmo-snap-grid')?.getAttribute('aria-pressed') })`);
  check('master snap OFF/ON preserves SURFACE on and GRID on', surfaceAfterMaster.surface === 'true' && surfaceAfterMaster.grid === 'true', JSON.stringify(surfaceAfterMaster));

  // ── probe ground candidates (excluding hero_cube) ─────────────────────────
  const geometry = await cdp.evaluate(`(() => { const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { left: ir.left, top: ir.top, width: ir.width, height: ir.height }; })()`);
  const candidates = [[0.32, 0.78], [0.25, 0.8], [0.4, 0.85], [0.2, 0.7], [0.45, 0.88], [0.18, 0.62]];
  let targetPoint = null;
  for (const [nx, ny] of candidates) {
    const probe = await (await fetch(`${BASE}/api/pick`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ x: nx, y: ny, exclude: ['hero_cube'] }) })).json();
    if (probe.hit === 'ground' && Array.isArray(probe.point)) {
      targetPoint = { nx, ny, point: probe.point, hit: probe.hit, distance: probe.distance };
      break;
    }
  }
  if (!targetPoint) throw new Error('no ground candidate hit for surface snapping');
  // CDP/browser mouse coordinates are integers: round the client point first,
  // then probe the picker at the exact normalized coords the UI will send.
  const endClient = { x: Math.round(geometry.left + targetPoint.nx * geometry.width), y: Math.round(geometry.top + targetPoint.ny * geometry.height) };
  targetPoint.nx = (endClient.x - geometry.left) / geometry.width;
  targetPoint.ny = (endClient.y - geometry.top) / geometry.height;
  {
    const probe = await (await fetch(`${BASE}/api/pick`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ x: targetPoint.nx, y: targetPoint.ny, exclude: ['hero_cube'] }) })).json();
    if (probe.hit !== 'ground' || !Array.isArray(probe.point)) throw new Error(`rounded end point did not hit ground: ${JSON.stringify(probe)}`);
    targetPoint.point = probe.point;
    targetPoint.hit = probe.hit;
    targetPoint.distance = probe.distance;
  }
  const ringPoint = await cdp.evaluate(`(() => { const ring = document.querySelector('#gizmo-move-view-ring'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: ir.left + Number(ring.getAttribute('data-hit-x')), y: ir.top + Number(ring.getAttribute('data-hit-y')) }; })()`);
  screenshots.surfaceBefore = await cdp.screenshot('surface-snap-before.png');

  // drag the view ring to the ground point, pause so the async surface pick lands
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ringPoint.x, y: ringPoint.y });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: ringPoint.x, y: ringPoint.y, button: 'left', buttons: 1, clickCount: 1 });
  let surfaceHint = '';
  for (let i = 1; i <= 12; i += 1) {
    const mx = i === 12 ? endClient.x : Math.round(ringPoint.x + ((endClient.x - ringPoint.x) * i) / 12);
    const my = i === 12 ? endClient.y : Math.round(ringPoint.y + ((endClient.y - ringPoint.y) * i) / 12);
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: mx, y: my, button: 'left', buttons: 1 });
    await sleep(35);
    if (i === 12) {
      await sleep(450);
      surfaceHint = await cdp.evaluate(`document.querySelector('#gizmo-hint')?.textContent.trim() ?? ''`);
    }
  }
  const hintMatch = surfaceHint.match(/表面吸附 · (\w+) \(([-\d.]+), ([-\d.]+), ([-\d.]+)\)/);
  const hintPoint = hintMatch ? [Number(hintMatch[2]), Number(hintMatch[3]), Number(hintMatch[4])] : null;
  check('surface-snap drag hint names ground and the live hit point', !!hintMatch && hintMatch[1] === 'ground' && !!hintPoint && Math.abs(hintPoint[1] - 0.01) < 0.02, JSON.stringify({ surfaceHint, targetPoint }));
  check('picked surface point is still ground near the probed end area', Math.hypot(targetPoint.point[0] - hintPoint?.[0], targetPoint.point[2] - hintPoint?.[2]) < 0.2, JSON.stringify({ hintPoint, targetPoint: targetPoint.point }));
  screenshots.surfaceDrag = await cdp.screenshot('surface-snap-drag.png');
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: endClient.x, y: endClient.y, button: 'left', buttons: 0, clickCount: 1 });
  const snapped = await waitScene((scene) => scene.revision >= 1 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) !== JSON.stringify(hero0), 'surface snap apply', 60000);
  await waitIdle(cdp);
  const snappedT = snapped.scene.entities.hero_cube.transform.translation;
  const pointErr = Math.hypot(snappedT[0] - hintPoint[0], snappedT[1] - hintPoint[1], snappedT[2] - hintPoint[2]);
  check('SURFACE move snaps hero pivot exactly to the picked ground hit point shown in the hint', pointErr < 0.005 && snappedT[1] < 0.1, JSON.stringify({ snappedT, hintPoint, pointErr }));
  const tail = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('commit message says 已表面吸附 with hit id/point', tail.includes('已表面吸附') && tail.includes('ground') && tail.includes('apply 可 undo'), tail);
  screenshots.surfaceAfter = await cdp.screenshot('surface-snap-after.png');
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) === JSON.stringify(hero0), 'surface snap undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact hero translation after surface snap', JSON.stringify(undone.scene.entities.hero_cube.transform.translation) === JSON.stringify(hero0));

  // small bonus: GET /api/pick response includes point array (probed above)
  check('pick response includes world hit point array (3 finite numbers)', Array.isArray(targetPoint.point) && targetPoint.point.length === 3 && targetPoint.point.every((v) => Number.isFinite(v)));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'surface-snap-ring-fade-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SURFACE/RING-FADE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL surface/ring-fade E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SURFACE/RING-FADE E2E pass=${checks.length - failed} fail=${failed}`);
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
