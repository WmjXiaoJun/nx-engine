#!/usr/bin/env node
/**
 * browser-projects-e2e.mjs — real-Chrome E2E for P2-16 workspace/projects:
 * Save As → project JSON, edit current scene, open saved project (new session,
 * revision 0, history cleared), save a second copy, list, invalid-name error.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-projects-e2e.mjs http://127.0.0.1:4182
 *
 * Verifies:
 *   - toolbar 项目… opens #project-modal, lists /api/projects
 *   - Save As name1 writes projects/<name1>.json (pretty scene JSON; hero at
 *     original), updates the list/status, does NOT change revision (0) or
 *     current scene label (still orbit showcase)
 *   - edit after save (X drag → rev 1, hero x changed)
 *   - open project from its card → page reloads into project session:
 *     revision 0, history cleared (#undo-btn disabled), hero back to saved
 *     original, 7 entities, scene title shows the project name
 *   - Save As name2 from the opened project: both projects listed; rev stays 0
 *   - invalid name "bad/name" shows #project-modal-error and creates no file
 *   - no uncaught JS exceptions / console errors
 *
 * Test files are removed in finally; pre-existing user projects are untouched.
 * Env: CHROME_PATH, CDP_PORT (default 9348), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4182').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9348);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/projects-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
fs.mkdirSync(OUT_DIR, { recursive: true });

const PID = process.pid;
const NAME1 = `e2e-proj-${PID}`;
const NAME2 = `e2e-copy-${PID}`;
const TITLE1 = `E2e Proj ${PID}`;
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);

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
  await sleep(150);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
}
function projectFile(name) { return path.join(PROJECTS_DIR, `${name}.json`); }
function projectExists(name) { return fs.existsSync(projectFile(name)); }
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
async function fillName(cdp, value) {
  await cdp.evaluate(`(() => { const input = document.querySelector('#project-name-input'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}

const screenshots = {};
let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
for (const name of [NAME1, NAME2]) { try { fs.rmSync(projectFile(name), { force: true }); } catch {} }
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== projects / workspace E2E @ ${BASE} (${NAME1}, ${NAME2})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready + marker', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);
  await sleep(300);

  const base = await readScene();
  const hero0 = base.scene.entities.hero_cube.transform.translation.slice();
  const baseState = await readState();
  const baseId = baseState.scene_summary?.id ?? baseState.server?.scene_summary?.id ?? '';
  check('initial orbit session is rev 0 with 7 entities', base.revision === 0 && Object.keys(base.scene.entities).length === 7 && baseId.includes('orbit-showcase'), JSON.stringify({ revision: base.revision, baseId }));

  // ── open project modal from toolbar ────────────────────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open + list loaded', `(() => { const m = document.querySelector('#project-modal'); return !!(m && !m.hidden && (document.querySelector('#project-list .project-card') || document.querySelector('#project-list .project-list-empty'))); })()`, 12000);
  check('toolbar 项目… opens the project modal', await cdp.evaluate(`!document.querySelector('#project-modal').hidden`));

  // ── Save As name1 ──────────────────────────────────────────────────────────
  await fillName(cdp, NAME1);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'save-as status + card', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${NAME1}.json') && !!document.querySelector('#project-list .project-card[data-project-name="${NAME1}"]')`, 15000);
  const savedFile = projectFile(NAME1);
  const savedText = fs.existsSync(savedFile) ? fs.readFileSync(savedFile, 'utf8') : '';
  let savedJson = null;
  try { savedJson = JSON.parse(savedText); } catch {}
  const afterSave = await readScene();
  const afterSaveState = await readState();
  const afterSaveId = afterSaveState.scene_summary?.id ?? afterSaveState.server?.scene_summary?.id ?? '';
  check('Save As writes projects/<name>.json with the current scene (hero at original)', !!savedJson && JSON.stringify(savedJson.entities.hero_cube.transform.translation) === JSON.stringify(hero0) && Object.keys(savedJson.entities).length === 7 && savedText.endsWith('\n'), JSON.stringify({ exists: fs.existsSync(savedFile), bytes: savedText.length }));
  check('Save As does not change live revision or scene label (still orbit rev 0)', afterSave.revision === 0 && afterSaveId === baseId, JSON.stringify({ revision: afterSave.revision, afterSaveId, baseId }));
  const saveStatus = await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.trim()`);
  check('status line reports path + bytes + unchanged revision/history', saveStatus.includes(NAME1) && saveStatus.includes('B') && saveStatus.includes('revision'), saveStatus);
  screenshots.saved = await cdp.screenshot('projects-save-as.png');

  const projectsAfter1 = await (await fetch(`${BASE}/api/projects`)).json();
  const listed1 = (projectsAfter1.projects ?? []).find((item) => item.name === NAME1);
  check('GET /api/projects lists the saved project with title/counts/path', !!listed1 && listed1.path === `projects/${NAME1}.json` && listed1.title === TITLE1 && listed1.entities === 7 && listed1.materials === 5 && listed1.bytes > 1000, JSON.stringify(listed1));

  // ── close modal, edit the live scene to rev 1 ──────────────────────────────
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal').hidden === true`, 5000);
  const axisInfo = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axisInfo.x1 + (axisInfo.x2 - axisInfo.x1) * 0.62;
  const ay = axisInfo.y1 + (axisInfo.y2 - axisInfo.y1) * 0.62;
  await cdp.mouseDrag(ax, ay, ax + 46, ay + 2, 10);
  const edited = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - hero0[0]) > 0.05, 'live edit after save', 60000);
  await waitIdle(cdp);
  check('after Save As the live scene can be edited (rev 1, hero moved)', edited.revision >= 1 && JSON.stringify(edited.scene.entities.hero_cube.transform.translation) !== JSON.stringify(hero0));
  check('saved project file is an independent snapshot (still hero original after live edit)', JSON.parse(fs.readFileSync(savedFile, 'utf8')).entities.hero_cube.transform.translation[0] === hero0[0]);

  // ── open the saved project (reload) ────────────────────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal reopened with card', `!document.querySelector('#project-modal').hidden && !!document.querySelector('#project-list .project-card[data-project-name="${NAME1}"]')`, 12000);
  await click(cdp, `#project-list .project-card[data-project-name="${NAME1}"]`);
  // switching sessions reloads the page; wait for the new project session.
  await sleep(500);
  await waitFor(cdp, 'project session loaded after open', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(TITLE1)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  const opened = await waitScene((scene) => scene.revision === 0 && JSON.stringify(scene.scene.entities.hero_cube.transform.translation) === JSON.stringify(hero0) && Object.keys(scene.scene.entities).length === 7, 'opened project rev 0 hero original', 30000);
  const openedState = await readState();
  const openedId = openedState.scene_summary?.id ?? openedState.server?.scene_summary?.id ?? '';
  await waitFor(cdp, 'opened project UI idle', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  const undoDisabled = await cdp.evaluate(`document.querySelector('#undo-btn')?.disabled === true`);
  check('opening the project reloads into a new session: rev 0, hero original, 7 entities, title = project name', JSON.stringify(opened.scene.entities.hero_cube.transform.translation) === JSON.stringify(hero0) && Object.keys(opened.scene.entities).length === 7, JSON.stringify({ rev: opened.revision }));
  check('opened project label is projects/<name>.json and history is cleared (undo disabled)', openedId === `projects/${NAME1}.json` && undoDisabled, JSON.stringify({ openedId, undoDisabled }));
  screenshots.opened = await cdp.screenshot('projects-opened.png');

  // ── Save As second copy from the opened project ────────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal (opened session)', `!document.querySelector('#project-modal').hidden && !!document.querySelector('#project-list .project-card[data-project-name="${NAME1}"]')`, 12000);
  await fillName(cdp, NAME2);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'second project saved + card', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${NAME2}.json') && !!document.querySelector('#project-list .project-card[data-project-name="${NAME2}"]')`, 15000);
  const projectsAfter2 = await (await fetch(`${BASE}/api/projects`)).json();
  const names = (projectsAfter2.projects ?? []).map((item) => item.name);
  const stillRev0 = (await readScene()).revision === 0;
  check('Save As from the opened project creates a second project; both listed; revision stays 0', projectExists(NAME2) && names.includes(NAME1) && names.includes(NAME2) && stillRev0, JSON.stringify({ names, stillRev0 }));
  const currentCard = await cdp.evaluate(`document.querySelector('#project-list .project-card[data-project-name="${NAME1}"]')?.classList.contains('is-current') === true`);
  check('project list marks the currently open project as CURRENT', currentCard);

  // ── invalid name shows the strict server/client error ──────────────────────
  await fillName(cdp, 'bad/name');
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'invalid project name error', `document.querySelector('#project-modal-error')?.hidden === false`, 8000);
  const badError = await cdp.evaluate(`document.querySelector('#project-modal-error')?.textContent.trim()`);
  check('invalid name (bad/name) is rejected with a path-separator error and no file is created', badError.includes('路径分隔符') && !fs.existsSync(path.join(PROJECTS_DIR, 'bad')) && !fs.existsSync(path.join(PROJECTS_DIR, 'name.json')), badError);
  screenshots.error = await cdp.screenshot('projects-invalid-name.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'projects-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, names: [NAME1, NAME2] }, null, 2)}\n`);
  console.log(`RESULT PROJECTS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL projects E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PROJECTS E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  for (const name of [NAME1, NAME2]) { try { fs.rmSync(projectFile(name), { force: true }); } catch {} }
  try {
    if (!PROJECTS_DIR_EXISTED && fs.existsSync(PROJECTS_DIR) && fs.readdirSync(PROJECTS_DIR).length === 0) fs.rmdirSync(PROJECTS_DIR);
  } catch {}
}
process.exit(failed === 0 ? 0 : 1);
