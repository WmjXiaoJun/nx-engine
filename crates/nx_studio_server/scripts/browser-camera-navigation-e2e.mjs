#!/usr/bin/env node
/**
 * browser-camera-navigation-e2e.mjs — real-Chrome E2E for P2-13:
 * middle-drag orbit, Shift+middle pan, wheel dolly, right-click cancel,
 * and F (View → 聚焦选中实体) frame-selected.
 *
 * PNG viewport honesty: navigation commits camera ops on pointer release
 * (wheel commits per event) and the server re-renders; there is no live preview.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-navigation-e2e.mjs http://127.0.0.1:4186
 *
 * Verifies:
 *   - orbit: camera translation+rotation change, distance to selected pivot is
 *     preserved, one undo restores exact camera transform
 *   - pan: translation changes, rotation stays exactly the same, undo
 *   - wheel dolly: camera moves closer to pivot, undo
 *   - right mouse press mid-orbit cancels (revision 0, camera unchanged)
 *   - F: camera distance becomes radius(hero)*4.0 and its forward vector points
 *     at hero_cube (dot > 0.999); undo restores exact camera T/R
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9346), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4186').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9346);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-navigation-e2e');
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
  async mouseButtonDrag(x1, y1, x2, y2, button, buttons, modifiers = 0, steps = 10) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1, modifiers });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button, buttons, clickCount: 1, modifiers });
    for (let i = 1; i <= steps; i += 1) {
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1 + ((x2 - x1) * i) / steps, y: y1 + ((y2 - y1) * i) / steps, button, buttons, modifiers });
      await sleep(28);
    }
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: x2, y: y2, button, buttons: 0, clickCount: 1, modifiers });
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
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
async function readScene() {
  return (await (await fetch(`${BASE}/api/scene`)).json());
}
function cameraOf(scene) {
  const actual = scene?.scene ?? scene;
  const id = actual.settings?.active_camera ?? Object.keys(actual.entities).find((key) => actual.entities[key]?.camera);
  return { id, transform: actual.entities[id].transform };
}
function cameraSnapshot(scene) {
  const camera = cameraOf(scene);
  return JSON.stringify({ id: camera.id, t: camera.transform.translation, r: camera.transform.rotation_euler_deg });
}
function sub(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
function len(v) { return Math.hypot(v[0], v[1], v[2]); }
function norm(v) { const l = len(v) || 1; return [v[0] / l, v[1] / l, v[2] / l]; }
function dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
function mul(a, b) {
  return [
    a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
    a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
    a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
    a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
  ];
}
function qFromEulerYXZ(deg) {
  const half = (v) => (Number(v ?? 0) * Math.PI) / 360;
  const qy = [0, Math.sin(half(deg[1])), 0, Math.cos(half(deg[1]))];
  const qx = [Math.sin(half(deg[0])), 0, 0, Math.cos(half(deg[0]))];
  const qz = [0, 0, Math.sin(half(deg[2])), Math.cos(half(deg[2]))];
  return mul(mul(qy, qx), qz);
}
function qRotate(q, v) {
  const u = [q[0], q[1], q[2]];
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const t = cross(u, v).map((x) => x * 2);
  const c = cross(u, t);
  return [v[0] + t[0] * q[3] + c[0], v[1] + t[1] * q[3] + c[1], v[2] + t[2] * q[3] + c[2]];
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
  console.log(`== camera navigation + frame-selected E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready + marker', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);
  await sleep(300);

  const baseScene = await readScene();
  const baseCamera = cameraOf(baseScene);
  const baseT = baseCamera.transform.translation.slice();
  const baseR = baseCamera.transform.rotation_euler_deg.slice();
  const heroT = baseScene.scene.entities.hero_cube.transform.translation.slice();
  const heroScale = baseScene.scene.entities.hero_cube.transform.scale.slice();
  const distance = (t) => len(sub(t, heroT));
  const baseDist = distance(baseT);
  const dragPoint = await cdp.evaluate(`(() => { const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: ir.left + ir.width * 0.3, y: ir.top + ir.height * 0.72 }; })()`);

  // ── orbit: middle-drag ─────────────────────────────────────────────────────
  const orbitEnd = { x: dragPoint.x + 72, y: dragPoint.y - 18 };
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: dragPoint.x, y: dragPoint.y });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: dragPoint.x, y: dragPoint.y, button: 'middle', buttons: 4, clickCount: 1 });
  let orbitHintSeen = false;
  for (let i = 1; i <= 10; i += 1) {
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: dragPoint.x + (72 * i) / 10, y: dragPoint.y - (18 * i) / 10, button: 'middle', buttons: 4 });
    await sleep(28);
    if (i === 5) orbitHintSeen = await cdp.evaluate(`document.querySelector('#gizmo-hint')?.textContent.includes('环绕相机') ?? false`);
  }
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: orbitEnd.x, y: orbitEnd.y, button: 'middle', buttons: 0, clickCount: 1 });
  const orbited = await waitScene((scene) => scene.revision >= 1 && cameraSnapshot(scene) !== JSON.stringify({ id: baseCamera.id, t: baseT, r: baseR }), 'orbit apply', 60000);
  await waitIdle(cdp);
  const orbitCam = cameraOf(orbited.scene);
  const orbitT = orbitCam.transform.translation;
  const orbitR = orbitCam.transform.rotation_euler_deg;
  check('middle-drag orbit changes camera translation and rotation', Math.abs(orbitT[0] - baseT[0]) + Math.abs(orbitT[1] - baseT[1]) + Math.abs(orbitT[2] - baseT[2]) > 0.05 && Math.abs(orbitR[1] - baseR[1]) > 1, JSON.stringify({ baseT, orbitT, baseR, orbitR }));
  check('orbit keeps the distance to the selected pivot (hero_cube)', Math.abs(distance(orbitT) - baseDist) < 0.02, JSON.stringify({ baseDist, after: distance(orbitT) }));
  check('drag hint said 环绕相机 / 松手后重渲染（non-live PNG）', orbitHintSeen);
  screenshots.orbit = await cdp.screenshot('camera-orbit-after.png');
  await click(cdp, '#undo-btn');
  const orbitUndo = await waitScene((scene) => scene.revision === 0 && JSON.stringify(cameraOf(scene).transform.translation) === JSON.stringify(baseT) && JSON.stringify(cameraOf(scene).transform.rotation_euler_deg) === JSON.stringify(baseR), 'orbit undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact orbit camera T/R', JSON.stringify(cameraOf(orbitUndo.scene).transform.rotation_euler_deg) === JSON.stringify(baseR));

  // ── pan: Shift+middle-drag ────────────────────────────────────────────────
  await cdp.mouseButtonDrag(dragPoint.x, dragPoint.y, dragPoint.x + 46, dragPoint.y + 22, 'middle', 4, 8, 10);
  const panned = await waitScene((scene) => scene.revision >= 1 && Math.abs(cameraOf(scene).transform.translation[1] - baseT[1]) + Math.abs(cameraOf(scene).transform.translation[0] - baseT[0]) > 0.05, 'pan apply', 60000);
  await waitIdle(cdp);
  const panT = cameraOf(panned.scene).transform.translation;
  const panR = cameraOf(panned.scene).transform.rotation_euler_deg;
  check('Shift+middle pan changes translation but leaves rotation exactly unchanged', JSON.stringify(panR) === JSON.stringify(baseR) && JSON.stringify(panT) !== JSON.stringify(baseT), JSON.stringify({ panT, panR }));
  screenshots.pan = await cdp.screenshot('camera-pan-after.png');
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(cameraOf(scene).transform.translation) === JSON.stringify(baseT), 'pan undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact pan camera translation', true);

  // ── wheel dolly ────────────────────────────────────────────────────────────
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: dragPoint.x, y: dragPoint.y, deltaX: 0, deltaY: -240 });
  const wheeled = await waitScene((scene) => scene.revision >= 1 && JSON.stringify(cameraOf(scene).transform.translation) !== JSON.stringify(baseT), 'wheel dolly apply', 60000);
  await waitIdle(cdp);
  const wheelT = cameraOf(wheeled.scene).transform.translation;
  check('wheel up dollies the camera closer to the pivot, rotation unchanged', distance(wheelT) < baseDist * 0.85 && JSON.stringify(cameraOf(wheeled.scene).transform.rotation_euler_deg) === JSON.stringify(baseR), JSON.stringify({ baseDist, after: distance(wheelT), baseT, wheelT }));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(cameraOf(scene).transform.translation) === JSON.stringify(baseT), 'wheel undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact wheel-dolly camera translation', true);

  // ── right-click cancels an in-flight orbit ─────────────────────────────────
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: dragPoint.x, y: dragPoint.y });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: dragPoint.x, y: dragPoint.y, button: 'middle', buttons: 4, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: dragPoint.x + 40, y: dragPoint.y - 12, button: 'middle', buttons: 4 });
  await sleep(150);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: dragPoint.x + 40, y: dragPoint.y - 12, button: 'right', buttons: 6, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: dragPoint.x + 40, y: dragPoint.y - 12, button: 'right', buttons: 4, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: dragPoint.x + 40, y: dragPoint.y - 12, button: 'middle', buttons: 0, clickCount: 1 });
  await sleep(700);
  const afterCancel = await readScene();
  check('right-click mid-orbit cancels without writing (revision 0, camera unchanged)', afterCancel.revision === 0 && cameraSnapshot(afterCancel.scene) === cameraSnapshot(baseScene) && (await cdp.evaluate(`document.querySelector('#scene-lock-note')?.hidden === true`)));

  // ── F: frame selected ──────────────────────────────────────────────────────
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', bubbles: true, cancelable: true }))`);
  const framed = await waitScene((scene) => scene.revision >= 1 && JSON.stringify(cameraOf(scene).transform.translation) !== JSON.stringify(baseT), 'F frame selected apply', 60000);
  await waitIdle(cdp);
  const frameCam = cameraOf(framed.scene);
  const frameT = frameCam.transform.translation;
  const frameR = frameCam.transform.rotation_euler_deg;
  const heroRadius = Math.hypot(0.5 * heroScale[0], 0.5 * heroScale[1], 0.5 * heroScale[2]);
  const expectedDistance = Math.max(1.5, heroRadius * 4.0);
  const forward = qRotate(qFromEulerYXZ(frameR), [0, 0, -1]);
  const desired = norm(sub(heroT, frameT));
  check('F frames hero_cube at distance radius*4.0 from its pivot', Math.abs(distance(frameT) - expectedDistance) < 0.03 && Math.abs(expectedDistance - 4.3301) < 0.01, JSON.stringify({ distance: distance(frameT), expectedDistance, heroRadius }));
  check('F look-at rotation points camera forward at hero_cube (dot>0.999)', dot(forward, desired) > 0.999, JSON.stringify({ forward, desired, dot: dot(forward, desired) }));
  screenshots.framed = await cdp.screenshot('camera-frame-selected-after.png');
  await click(cdp, '#undo-btn');
  const frameUndo = await waitScene((scene) => scene.revision === 0 && cameraSnapshot(scene) === cameraSnapshot(baseScene), 'F undo', 30000);
  await waitIdle(cdp);
  check('one undo restores exact camera T/R after frame-selected (2 ops)', JSON.stringify(cameraOf(frameUndo.scene).transform.rotation_euler_deg) === JSON.stringify(baseR));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-navigation-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CAMERA NAVIGATION E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera navigation E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA NAVIGATION E2E pass=${checks.length - failed} fail=${failed}`);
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
