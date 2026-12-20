#!/usr/bin/env node
/**
 * browser-project-management-e2e.mjs — real-Chrome E2E for P2-19:
 * rename project, two-step delete project, open project, dirty indicator,
 * Ctrl+S save current project, rename current project (title/id updates,
 * rev/history unchanged), current-project delete guard.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-project-management-e2e.mjs http://127.0.0.1:4179
 *
 * Verifies:
 *   - Save As A and B; rename B→C (files/list both renamed); two-step Delete C
 *     (first click arms, file remains; second removes card+file)
 *   - open A → reload: rev 0, title from A, undo disabled, A marked CURRENT,
 *     its delete button disabled
 *   - X drag → rev 1, toolbar 项目未保存 marker; project A file still old hero;
 *     Ctrl+S → transcript 已保存当前项目, dirty marker cleared, A file now has
 *     moved hero, revision stays 1
 *   - rename current A→D: project card/current/title update, /api/state
 *     summary id = projects/D.json, scene name/title D, rev still 1/clean
 *   - DELETE current D via API → 400 不能删除当前打开的项目; file remains
 *   - no uncaught JS exceptions / console errors
 *
 * Test project files are removed in finally; pre-existing user projects stay.
 * Env: CHROME_PATH, CDP_PORT (default 9351), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4179').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9351);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/project-management-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
const TRASH_DIR = path.join(PROJECTS_DIR, '.trash');
const TRASH_DIR_EXISTED = fs.existsSync(TRASH_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });

const PID = process.pid;
const A = `e2e-mgmt-a-${PID}`;
const B = `e2e-mgmt-b-${PID}`;
const C = `e2e-mgmt-c-${PID}`;
const D = `e2e-mgmt-d-${PID}`;
const TEST_NAMES = [A, B, C, D];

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
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(180);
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
function trashFile(name) { return path.join(TRASH_DIR, `${name}.json`); }
function titleFromName(name) {
  return name.split(/[_\-\s]+/).filter(Boolean).map((word) => word[0].toUpperCase() + word.slice(1)).join(' ');
}
async function fillName(cdp, selector, value) {
  await cdp.evaluate(`(() => { const input = document.querySelector(${JSON.stringify(selector)}); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function saveAs(cdp, name) {
  await fillName(cdp, '#project-name-input', name);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, `saved ${name}`, `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${name}.json') && !!document.querySelector('#project-list .project-card[data-project-name="${name}"]')`, 15000);
}

let cdp = null;
const screenshots = {};
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
for (const name of TEST_NAMES) { try { fs.rmSync(projectFile(name), { force: true }); fs.rmSync(trashFile(name), { force: true }); } catch {} }
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== project management E2E @ ${BASE} (${A} → ${D})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);
  const base = await readScene();
  const hero0 = base.scene.entities.hero_cube.transform.translation.slice();

  // ── Save As A + B ──────────────────────────────────────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `!!document.querySelector('#project-modal') && !document.querySelector('#project-modal').hidden && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty')`, 12000);
  await saveAs(cdp, A);
  await saveAs(cdp, B);
  check('Save As A and B created two project files with cards', fs.existsSync(projectFile(A)) && fs.existsSync(projectFile(B)) && await cdp.evaluate(`!!document.querySelector('.project-card[data-project-name="${A}"]') && !!document.querySelector('.project-card[data-project-name="${B}"]')`));

  // ── rename non-current B → C ───────────────────────────────────────────────
  await click(cdp, `[data-project-action="rename"][data-project-name="${B}"]`);
  await waitFor(cdp, 'rename form open for B', `!document.querySelector('#project-rename-form').hidden && document.querySelector('#project-rename-input').value === ${JSON.stringify(B)}`, 6000);
  await fillName(cdp, '#project-rename-input', C);
  await click(cdp, '#project-rename-confirm');
  await waitFor(cdp, 'rename B→C done in list', `!!document.querySelector('.project-card[data-project-name="${C}"]') && !document.querySelector('.project-card[data-project-name="${B}"]') && document.querySelector('#project-rename-form').hidden`, 12000);
  const listAfterRename = (await (await fetch(`${BASE}/api/projects`)).json()).projects.map((p) => p.name);
  check('rename B→C renames file + list entry (B gone, C present)', fs.existsSync(projectFile(C)) && !fs.existsSync(projectFile(B)) && listAfterRename.includes(C) && !listAfterRename.includes(B), JSON.stringify({ listAfterRename }));
  screenshots.renamed = await cdp.screenshot('projects-renamed.png');

  // ── two-step delete non-current C ──────────────────────────────────────────
  await click(cdp, `[data-project-action="delete"][data-project-name="${C}"]`);
  await waitFor(cdp, 'delete armed for C', `document.querySelector('[data-project-action="delete"][data-project-name="${C}"]')?.textContent.trim() === '确认删除'`, 6000);
  check('first Delete click only arms (file C still exists)', fs.existsSync(projectFile(C)));
  await click(cdp, `[data-project-action="delete"][data-project-name="${C}"]`);
  await waitFor(cdp, 'delete C done', `!document.querySelector('.project-card[data-project-name="${C}"]')`, 12000);
  const listAfterDelete = (await (await fetch(`${BASE}/api/projects`)).json()).projects.map((p) => p.name);
  check('second Delete click removes file C and list entry', !fs.existsSync(projectFile(C)) && !listAfterDelete.includes(C), JSON.stringify({ listAfterDelete }));

  // ── open A → reload rev 0 / title / current ────────────────────────────────
  await click(cdp, `.project-card[data-project-name="${A}"]`);
  await sleep(500);
  const titleA = titleFromName(A);
  await waitFor(cdp, 'project A opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleA)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  const opened = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) === JSON.stringify(hero0), 'opened A rev 0', 30000);
  await waitIdle(cdp);
  check('opening A reloads into rev 0 with title A and undo disabled', opened.revision === 0 && await cdp.evaluate(`document.querySelector('#undo-btn')?.disabled === true`));
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal after A open', `!!document.querySelector('.project-card[data-project-name="${A}"]')`, 12000);
  const currentCard = await cdp.evaluate(`(() => { const card = document.querySelector('.project-card[data-project-name="${A}"]'); const del = document.querySelector('[data-project-action="delete"][data-project-name="${A}"]'); return { current: card?.classList.contains('is-current') === true, delDisabled: del?.disabled === true, title: del?.title ?? '' }; })()`);
  check('project list marks A CURRENT and disables deleting the current project', currentCard.current && currentCard.delDisabled && currentCard.title.includes('不能删除'), JSON.stringify(currentCard));
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal').hidden === true`, 5000);

  // ── edit → dirty → Ctrl+S ──────────────────────────────────────────────────
  await sleep(500);
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  const edited = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - hero0[0]) > 0.05, 'A edit after open', 60000);
  await waitIdle(cdp);
  const movedHero = edited.scene.entities.hero_cube.transform.translation;
  await waitFor(cdp, 'dirty marker visible', `document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`, 8000);
  const dirtyBeforeSave = await cdp.evaluate(`({ save: document.querySelector('#toolbar-save-state')?.textContent.trim(), status: document.querySelector('#statusbar-saved')?.textContent.trim() })`);
  check('editing opened project shows 项目未保存 marker in toolbar/statusbar', dirtyBeforeSave.save.includes('项目未保存') && dirtyBeforeSave.status.includes('项目未保存'), JSON.stringify(dirtyBeforeSave));
  const fileBeforeSave = JSON.parse(fs.readFileSync(projectFile(A), 'utf8'));
  check('project A file is still the old snapshot before Ctrl+S', JSON.stringify(fileBeforeSave.entities.hero_cube.transform.translation) === JSON.stringify(hero0));
  screenshots.dirty = await cdp.screenshot('projects-dirty-unsaved.png');

  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await waitFor(cdp, 'Ctrl+S saved current project (transcript)', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('已保存当前项目'))`, 15000);
  await waitFor(cdp, 'dirty marker cleared after Ctrl+S', `!document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`, 8000);
  const fileAfterSave = JSON.parse(fs.readFileSync(projectFile(A), 'utf8'));
  const revAfterSave = (await readScene()).revision;
  check('Ctrl+S writes moved hero to project A; revision stays 1; dirty marker cleared', JSON.stringify(fileAfterSave.entities.hero_cube.transform.translation) === JSON.stringify(movedHero) && revAfterSave === 1);
  screenshots.saved = await cdp.screenshot('projects-saved-clean.png');

  // ── rename current A → D ───────────────────────────────────────────────────
  await cdp.evaluate(`localStorage.setItem('nx.studio.shots.v1', JSON.stringify({ version: 1, scenes: { 'projects/${A}.json': [{ id: 'migrate-shot', name: '迁移镜头', cameraId: 'camera', translation: [1, 2, 3], rotation: [0, 0, 0] }] } }))`);
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal for current rename', `!!document.querySelector('.project-card[data-project-name="${A}"]')`, 12000);
  await click(cdp, `[data-project-action="rename"][data-project-name="${A}"]`);
  await waitFor(cdp, 'rename form open for current A', `!document.querySelector('#project-rename-form').hidden && document.querySelector('#project-rename-input').value === ${JSON.stringify(A)}`, 6000);
  await fillName(cdp, '#project-rename-input', D);
  await click(cdp, '#project-rename-confirm');
  await waitFor(cdp, 'current project renamed A→D in UI', `!!document.querySelector('.project-card[data-project-name="${D}"]') && !document.querySelector('.project-card[data-project-name="${A}"]') && document.querySelector('#project-rename-form').hidden`, 12000);
  const titleD = titleFromName(D);
  await waitFor(cdp, 'scene title follows current rename', `document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleD)}`, 10000);
  const stateD = await readState();
  const idD = stateD.scene_summary?.id ?? stateD.server?.scene_summary?.id ?? '';
  const afterRename = await readScene();
  const renameStatus = await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.trim()`);
  check('renaming the current project updates file, title, summary id (projects/D.json), rev stays 1 and clean', fs.existsSync(projectFile(D)) && !fs.existsSync(projectFile(A)) && idD === `projects/${D}.json` && afterRename.revision === 1 && renameStatus.includes('当前项目标题/路径已更新') && await cdp.evaluate(`!document.querySelector('#toolbar-save-state')?.textContent.includes('项目未保存')`), JSON.stringify({ idD, renameStatus, rev: afterRename.revision }));
  const migratedShots = await cdp.evaluate(`(() => { try { return JSON.parse(localStorage.getItem('nx.studio.shots.v1') || 'null'); } catch { return null; } })()`);
  check('camera shot list is migrated from projects/A.json to projects/D.json when the current project is renamed', migratedShots?.scenes?.[`projects/${D}.json`]?.[0]?.name === '迁移镜头' && !migratedShots?.scenes?.[`projects/${A}.json`], JSON.stringify(migratedShots));
  screenshots.currentRenamed = await cdp.screenshot('projects-current-renamed.png');

  // ── cannot delete current project (API + disabled button) ─────────────────
  const delDisabled = await cdp.evaluate(`document.querySelector('[data-project-action="delete"][data-project-name="${D}"]')?.disabled === true`);
  const delResp = await fetch(`${BASE}/api/delete-project`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: D }) });
  const delBody = await delResp.json();
  check('current project cannot be deleted: UI button disabled + API 400 不能删除当前打开的项目; file remains', delDisabled && delResp.status === 400 && String(delBody.error ?? '').includes('不能删除当前打开的项目') && fs.existsSync(projectFile(D)), JSON.stringify({ delDisabled, status: delResp.status, error: delBody.error }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'project-management-e2e-result.json'), `${JSON.stringify({ base: BASE, names: [A, B, C, D], checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT PROJECT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL project management E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PROJECT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  for (const name of TEST_NAMES) { try { fs.rmSync(projectFile(name), { force: true }); fs.rmSync(trashFile(name), { force: true }); } catch {} }
  try {
    if (!TRASH_DIR_EXISTED && fs.existsSync(TRASH_DIR) && fs.readdirSync(TRASH_DIR).length === 0) fs.rmdirSync(TRASH_DIR);
  } catch {}
  try {
    if (!PROJECTS_DIR_EXISTED && fs.existsSync(PROJECTS_DIR) && fs.readdirSync(PROJECTS_DIR).length === 0) fs.rmdirSync(PROJECTS_DIR);
  } catch {}
}
process.exit(failed === 0 ? 0 : 1);
