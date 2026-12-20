#!/usr/bin/env node
/**
 * browser-project-autosave-e2e.mjs — real-Chrome E2E for P2-29:
 * project autosave toggle (#project-autosave-toggle, localStorage
 * nx.studio.autosave.v1, default off). When on: after apply/undo the current
 * project file is written automatically (~300 ms debounce), the dirty marker
 * clears and a log is added; the toggle persists across reload. When off: edits
 * stay dirty and the file is not written (manual Ctrl+S still works).
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-project-autosave-e2e.mjs http://127.0.0.1:4168
 *
 * Env: CHROME_PATH, CDP_PORT (default 9362), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4168').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9362);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/project-autosave-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });
const A = `e2e-autosave-${process.pid}`;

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
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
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
function projectFile(name) { return path.join(PROJECTS_DIR, `${name}.json`); }
function titleFromName(name) {
  return name.split(/[_\-\s]+/).filter(Boolean).map((word) => word[0].toUpperCase() + word.slice(1)).join(' ');
}
function readFileHero(name) {
  try {
    const saved = JSON.parse(fs.readFileSync(projectFile(name), 'utf8'));
    return saved.entities?.hero_cube?.transform?.translation ?? null;
  } catch {
    return null;
  }
}
async function waitFileHero(name, predicate, label, timeoutMs = 15000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const hero = readFileHero(name);
    if (hero && predicate(hero)) return hero;
    await sleep(120);
  }
  throw new Error(`timed out waiting for project file hero: ${label} (${timeoutMs}ms)`);
}
async function autoSaveLogCount(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).filter((n) => n.textContent.includes('自动保存当前项目')).length`);
}
async function fillName(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
try { fs.rmSync(projectFile(A), { force: true }); } catch {}
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== project autosave E2E @ ${BASE} (${A})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const base = await readScene();
  const originalHero = base.scene.entities.hero_cube.transform.translation.slice();

  // ── save A, open A (reload), toggle autosave on ───────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty')`, 12000);
  await fillName(cdp, '#project-name-input', A);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'project A saved', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${A}.json')`, 15000);
  await click(cdp, `.project-card[data-project-name="${A}"]`);
  await sleep(600);
  const titleA = titleFromName(A);
  await waitFor(cdp, 'project A opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleA)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'autosave toggle present', `!!document.querySelector('#project-autosave-toggle')`, 10000);
  const initToggle = await cdp.evaluate(`({ checked: document.querySelector('#project-autosave-toggle').checked, pref: localStorage.getItem('nx.studio.autosave.v1') })`);
  check('autosave toggle defaults to off (unchecked, no stored pref)', initToggle.checked === false && initToggle.pref === null, JSON.stringify(initToggle));
  await click(cdp, '#project-autosave-toggle');
  await waitFor(cdp, 'autosave on pref + status', `localStorage.getItem('nx.studio.autosave.v1') === '1' && document.querySelector('#project-autosave-toggle')?.checked === true && document.querySelector('#project-save-status')?.textContent.includes('已开启自动保存')`, 6000);
  check('toggling autosave on stores nx.studio.autosave.v1=1 and shows 已开启自动保存 status', true);
  screenshots.modal = await cdp.screenshot('autosave-modal.png');
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal').hidden === true`, 5000);

  // ── edit → autosave writes file, clears dirty marker + log ────────────────
  await sleep(300);
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  const edited = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalHero[0]) > 0.05, 'autosave edit apply', 60000);
  await waitIdle(cdp);
  const movedHero = edited.scene.entities.hero_cube.transform.translation.slice();
  const fileHero1 = await waitFileHero(A, (hero) => Math.abs(hero[0] - movedHero[0]) < 0.001, 'autosave after apply');
  await waitFor(cdp, 'dirty cleared by autosave', `!document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`, 10000);
  const logCount1 = await autoSaveLogCount(cdp);
  check('apply → autosave writes project file + clears 项目未保存 without Ctrl+S', Math.abs(fileHero1[0] - movedHero[0]) < 0.001 && logCount1 >= 1 && (await readScene()).revision === 1, JSON.stringify({ fileHero1, logCount1 }));
  const autosaveLog = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript logs 自动保存当前项目 with revision 1', autosaveLog.includes('自动保存当前项目') && autosaveLog.includes('revision 1'), autosaveLog);
  screenshots.after = await cdp.screenshot('autosave-after-edit.png');

  // ── undo → autosave writes original pose back ────────────────────────────
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalHero[0]) < 1e-6, 'autosave undo', 60000);
  await waitIdle(cdp);
  const fileHero2 = await waitFileHero(A, (hero) => Math.abs(hero[0] - originalHero[0]) < 1e-6, 'autosave after undo');
  await waitFor(cdp, 'dirty cleared after undo autosave', `!document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`, 10000);
  const logCount2 = await autoSaveLogCount(cdp);
  check('undo → autosave writes the original pose back (revision 0) and logs again', Math.abs(fileHero2[0] - originalHero[0]) < 1e-6 && undone.revision === 0 && logCount2 > logCount1, JSON.stringify({ fileHero2, logCount2 }));

  // ── reload: toggle persists ──────────────────────────────────────────────
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'reloaded project A', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleA)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'autosave toggle persisted on', `document.querySelector('#project-autosave-toggle')?.checked === true`, 10000);
  check('autosave toggle state persists across reload (localStorage nx.studio.autosave.v1=1)', await cdp.evaluate(`localStorage.getItem('nx.studio.autosave.v1') === '1'`));
  const logCountReload = await autoSaveLogCount(cdp);

  // ── turn off → edit is dirty, file not auto-written; Ctrl+S still works ──
  await click(cdp, '#project-autosave-toggle');
  await waitFor(cdp, 'autosave off pref + status', `localStorage.getItem('nx.studio.autosave.v1') === '0' && document.querySelector('#project-autosave-toggle')?.checked === false && document.querySelector('#project-save-status')?.textContent.includes('已关闭自动保存')`, 6000);
  await click(cdp, '#project-modal-close');
  await sleep(300);
  const axis2 = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const bx = axis2.x1 + (axis2.x2 - axis2.x1) * 0.42;
  const by = axis2.y1 + (axis2.y2 - axis2.y1) * 0.42;
  await cdp.mouseDrag(bx, by, bx + 44, by + 2, 10);
  const edited2 = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalHero[0]) > 0.05, 'autosave-off edit apply', 60000);
  await waitIdle(cdp);
  const movedHero2 = edited2.scene.entities.hero_cube.transform.translation.slice();
  await waitFor(cdp, 'dirty marker when autosave off', `document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`, 8000);
  await sleep(900);
  const fileWhileOff = readFileHero(A);
  const logWhileOff = await autoSaveLogCount(cdp);
  check('autosave off: edit stays 项目未保存 and project file is NOT auto-written (no new autosave log)', Math.abs(fileWhileOff[0] - originalHero[0]) < 1e-6 && logWhileOff === logCountReload, JSON.stringify({ fileWhileOff, logWhileOff, logCountReload }));
  screenshots.off = await cdp.screenshot('autosave-off-dirty.png');

  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(cdp, 'manual Ctrl+S saves after autosave off', `!document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存') && Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('已保存当前项目'))`, 12000);
  const fileAfterManual = readFileHero(A);
  check('with autosave off, Ctrl+S still manually saves the moved hero and clears dirty', Math.abs(fileAfterManual[0] - movedHero2[0]) < 0.001);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'project-autosave-e2e-result.json'), `${JSON.stringify({ base: BASE, project: A, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT PROJECT AUTOSAVE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL project autosave E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PROJECT AUTOSAVE E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  try { fs.rmSync(projectFile(A), { force: true }); } catch {}
  try {
    if (!PROJECTS_DIR_EXISTED && fs.existsSync(PROJECTS_DIR) && fs.readdirSync(PROJECTS_DIR).length === 0) fs.rmdirSync(PROJECTS_DIR);
  } catch {}
}
process.exit(failed === 0 ? 0 : 1);
