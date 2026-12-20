#!/usr/bin/env node
/**
 * browser-scene-shots-persist-e2e.mjs — real-Chrome E2E for P2-28 (RFC-0040):
 * camera shots in the scene/project schema. 写入场景 = one `set shots` apply
 * (id/name/camera_id/translation/rotation_euler_deg/duration_s), 从场景载入
 * restores the local library from scene.shots, Save As writes shots into the
 * project JSON, and after clearing localStorage + opening that project the
 * shots are loadable again and jumpable.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-scene-shots-persist-e2e.mjs http://127.0.0.1:4169
 *
 * Env: CHROME_PATH, CDP_PORT (default 9361), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4169').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9361);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/scene-shots-persist-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });
const P = `e2e-shots-${process.pid}`;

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
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(160);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
function projectFile(name) { return path.join(PROJECTS_DIR, `${name}.json`); }
function titleFromName(name) {
  return name.split(/[_\-\s]+/).filter(Boolean).map((word) => word[0].toUpperCase() + word.slice(1)).join(' ');
}
function camOf(scene) {
  const entities = scene.scene.entities;
  const active = Object.entries(entities).filter(([, e]) => e?.camera).find(([, e]) => e.camera.active === true) ?? Object.entries(entities).find(([, e]) => e?.camera);
  if (!active) return null;
  const tf = active[1].transform;
  return { id: active[0], translation: tf.translation.slice(0, 3), rotation: tf.rotation_euler_deg.slice(0, 3) };
}
function camEqual(a, b, eps = 1e-3) {
  return !!a && !!b && a.translation.every((v, i) => Math.abs(v - b.translation[i]) < eps) && a.rotation.every((v, i) => Math.abs(v - b.rotation[i]) < eps);
}
function shotMatchesScene(a, b, eps = 1e-4) {
  return !!a && !!b && a.id === b.id && a.name === b.name && a.cameraId === b.camera_id && a.duration_s === b.duration_s
    && a.translation.every((v, i) => Math.abs(v - b.translation[i]) < eps) && a.rotation.every((v, i) => Math.abs(v - b.rotation_euler_deg[i]) < eps);
}
async function sceneKey(cdp) {
  const state = await readState();
  return String(state.scene_summary?.id ?? state.server?.scene_summary?.id ?? '');
}
async function shotStore(cdp, key) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem('nx.studio.shots.v1') || 'null'); return raw?.scenes?.[${JSON.stringify(key)}] ?? null; } catch { return null; } })()`);
}
async function fillInput(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function setDuration(cdp, id, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector('.shot-duration[data-shot-id=${JSON.stringify(id)}]'); if (!node) throw new Error('duration input missing'); node.value = ${JSON.stringify(String(value))}; node.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(200);
}
async function namesInDom(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#sequencer-body .shot-jump strong')).map((n) => n.textContent.trim())`);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-12).map((n) => n.textContent.trim()).join(' | ')`);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
try { fs.rmSync(projectFile(P), { force: true }); } catch {}
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== scene shots persistence E2E @ ${BASE} (${P})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const key = await sceneKey(cdp);
  const base = await readScene();
  const cam0 = camOf(base);

  // ── two local shots, renamed/duration edited, then 写入场景 ───────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot section + scene row', `!!document.querySelector('#shot-record') && !!document.querySelector('#shot-write-scene') && !!document.querySelector('#shot-load-scene') && document.querySelector('#shot-load-scene')?.disabled === true`, 10000);
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  let local = await shotStore(cdp, key);
  const id1 = local[0].id;
  await click(cdp, `.shot-rename[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'rename form for shot 1', `!!document.querySelector('#shot-rename-input')`, 6000);
  await fillInput(cdp, '#shot-rename-input', '广角');
  await click(cdp, '#shot-rename-save');
  await waitFor(cdp, 'shot 1 renamed 广角', `document.querySelector('.shot-item[data-shot-id="${id1}"] .shot-jump strong')?.textContent.trim() === '1. 广角'`, 6000);
  await setDuration(cdp, id1, '0.2');

  await pressKey(cdp, 'f');
  const framed = await waitScene((scene) => scene.revision >= 1 && !camEqual(camOf(scene), cam0), 'F frame-selected', 90000);
  await waitIdle(cdp);
  const cam1 = camOf(framed);
  await fillInput(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 2 recorded', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  local = await shotStore(cdp, key);
  const id2 = local[1].id;
  await setDuration(cdp, id2, '0.3');
  local = await shotStore(cdp, key);
  const revBeforeWrite = (await readScene()).revision;

  await click(cdp, '#shot-write-scene');
  const written = await waitScene((scene) => scene.revision === revBeforeWrite + 1 && Array.isArray(scene.scene.shots) && scene.scene.shots.length === 2, 'write shots to scene apply', 90000);
  await waitIdle(cdp);
  const sceneShots = written.scene.shots;
  check('写入场景 is one apply (rev +1): scene.shots has 2 entries with schema fields', sceneShots[0].name === '广角' && sceneShots[1].name === '近景' && sceneShots[0].duration_s === 0.2 && sceneShots[1].duration_s === 0.3 && sceneShots.every((s) => typeof s.id === 'string' && typeof s.camera_id === 'string' && Array.isArray(s.translation) && Array.isArray(s.rotation_euler_deg)), JSON.stringify(sceneShots));
  check('scene shots match the local library (id/name/camera/pose/duration)', shotMatchesScene(local[0], sceneShots[0]) && shotMatchesScene(local[1], sceneShots[1]), JSON.stringify({ local, sceneShots }));
  const writeLog = await logs(cdp);
  check('write status/log mention 写入 … 镜头到场景 shots; scene-count shows 2', writeLog.includes('已写入 2 个镜头到场景 shots') && await cdp.evaluate(`document.querySelector('#shot-scene-count')?.textContent.includes('场景 shots：2 个') && document.querySelector('#shot-load-scene')?.disabled === false`), writeLog);
  screenshots.written = await cdp.screenshot('shots-written-to-scene.png');

  // ── delete local shot 2 → scene still 2 → 从场景载入 restores 2 ───────────
  await click(cdp, `.shot-delete[data-shot-id="${id2}"]`);
  await waitFor(cdp, 'local shot 2 deleted', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  check('deleting a local shot leaves scene.shots untouched (2)', (await readScene()).scene.shots?.length === 2 && (await shotStore(cdp, key)).length === 1);
  await click(cdp, '#shot-load-scene');
  await waitFor(cdp, 'loaded 2 shots from scene', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  local = await shotStore(cdp, key);
  const loadedNames = await namesInDom(cdp);
  check('从场景载入 restores both shots into localStorage/UI (广角 0.2, 近景 0.3), no scene rev change', JSON.stringify(loadedNames) === JSON.stringify(['1. 广角', '2. 近景']) && shotMatchesScene(local[0], sceneShots[0]) && shotMatchesScene(local[1], sceneShots[1]) && (await readScene()).revision === revBeforeWrite + 1 && (await logs(cdp)).includes('已从场景 shots 载入 2 个镜头'), JSON.stringify({ loadedNames }));

  // ── Save As project: shots land in the project JSON ───────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty')`, 12000);
  await fillInput(cdp, '#project-name-input', P);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'project saved', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${P}.json')`, 15000);
  const saved = JSON.parse(fs.readFileSync(projectFile(P), 'utf8'));
  check('Save As writes scene shots into projects/P.json (2 shots, names/durations)', Array.isArray(saved.shots) && saved.shots.length === 2 && saved.shots[0].name === '广角' && saved.shots[1].name === '近景' && saved.shots[0].duration_s === 0.2 && saved.shots[1].duration_s === 0.3, JSON.stringify(saved.shots));
  screenshots.saved = await cdp.screenshot('shots-scene-saved.png');

  // ── clear localStorage, open P (reload), load from scene, jump ───────────
  await cdp.evaluate(`localStorage.removeItem('nx.studio.shots.v1')`);
  await click(cdp, `.project-card[data-project-name="${P}"]`);
  await sleep(600);
  const titleP = titleFromName(P);
  await waitFor(cdp, 'project P opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleP)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'no local shots after clear, but scene shots available', `!!document.querySelector('#shot-empty') && document.querySelectorAll('.shot-item').length === 0 && document.querySelector('#shot-load-scene')?.disabled === false && document.querySelector('#shot-write-scene')?.disabled === true`, 10000);
  const countText = await cdp.evaluate(`document.querySelector('#shot-scene-count')?.textContent.trim() ?? ''`);
  check('fresh localStorage after opening project: local 0, scene shots 2, 从场景载入 enabled / 写入场景 disabled', countText.includes('场景 shots：2 个') && countText.includes('本机镜头库：0 个'), countText);
  await click(cdp, '#shot-load-scene');
  await waitFor(cdp, '2 shots loaded from project scene', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  const keyP = await sceneKey(cdp);
  local = await shotStore(cdp, keyP);
  const afterReloadNames = await namesInDom(cdp);
  const projectScene = await readScene();
  check('after clearing localStorage + opening project, 从场景载入 restores both shots with poses/durations', JSON.stringify(afterReloadNames) === JSON.stringify(['1. 广角', '2. 近景']) && shotMatchesScene(local[0], projectScene.scene.shots[0]) && shotMatchesScene(local[1], projectScene.scene.shots[1]) && projectScene.revision === 0, JSON.stringify({ afterReloadNames, rev: projectScene.revision }));
  const loadedCam = camOf(projectScene);
  await click(cdp, `.shot-jump[data-shot-id="${local[0].id}"]`);
  const jumped = await waitScene((scene) => scene.revision >= 1 && camEqual(camOf(scene), { id: local[0].cameraId, translation: local[0].translation, rotation: local[0].rotation }), 'jump to persisted shot 1', 90000);
  await waitIdle(cdp);
  check('persisted shot 1 can be jumped after loading from project scene (camera matches, rev 1)', jumped.revision === 1 && camEqual(camOf(jumped), { id: local[0].cameraId, translation: local[0].translation, rotation: local[0].rotation }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'scene-shots-persist-e2e-result.json'), `${JSON.stringify({ base: BASE, project: P, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SCENE SHOTS PERSIST E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL scene shots persist E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SCENE SHOTS PERSIST E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  try { fs.rmSync(projectFile(P), { force: true }); } catch {}
  try {
    if (!PROJECTS_DIR_EXISTED && fs.existsSync(PROJECTS_DIR) && fs.readdirSync(PROJECTS_DIR).length === 0) fs.rmdirSync(PROJECTS_DIR);
  } catch {}
}
process.exit(failed === 0 ? 0 : 1);
