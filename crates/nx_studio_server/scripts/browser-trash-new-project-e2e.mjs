#!/usr/bin/env node
/**
 * browser-trash-new-project-e2e.mjs — real-Chrome E2E for P2-24:
 * new blank project (template camera+sun+ground, rev 0, opens), project delete
 * moves file to projects/.trash (recoverable), trash list + restore, restore
 * never overwrites an existing project, new-project refuses existing names.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-trash-new-project-e2e.mjs http://127.0.0.1:4174
 *
 * Verifies:
 *   - Save As A/B; new blank project N via #project-new-btn → reload, title N,
 *     rev 0, exactly camera/sun/ground + material ground, 3 Outliner rows,
 *     undo disabled, summary id projects/N.json, file exists
 *   - new blank with existing name B → #project-modal-error 项目已存在, no reload
 *   - two-step delete A → A card/file gone from projects/, projects/.trash/A.json
 *     exists, trash list shows A + 恢复, status 已移入回收站; screenshot
 *   - restore A → card + top file back, trash empty, status 已从回收站恢复
 *   - delete A again (trash A old orbit snapshot 7 entities); new blank A →
 *     reload (new A blank 3 entities); restore A → error 目标项目已存在, trash
 *     item still there with old 7-entity snapshot, current new A unaffected
 *   - no uncaught JS exceptions / console errors; test files cleaned in finally
 *
 * Env: CHROME_PATH, CDP_PORT (default 9356), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4174').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9356);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/trash-new-project-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
const TRASH_DIR = path.join(PROJECTS_DIR, '.trash');
const TRASH_DIR_EXISTED = fs.existsSync(TRASH_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });

const PID = process.pid;
const A = `e2e-trash-a-${PID}`;
const B = `e2e-trash-b-${PID}`;
const N = `e2e-blank-${PID}`;
const TEST_NAMES = [A, B, N];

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
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function getProjects() { return (await (await fetch(`${BASE}/api/projects`)).json()).projects ?? []; }
async function getTrash() { return (await (await fetch(`${BASE}/api/trash-projects`)).json()).projects ?? []; }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(180);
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
async function fillName(cdp, value) {
  await cdp.evaluate(`(() => { const input = document.querySelector('#project-name-input'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function openModal(cdp) {
  if (await cdp.evaluate(`document.querySelector('#project-modal')?.hidden === false`)) return;
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open with lists', `document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty') && !!document.querySelector('#trash-list .project-trash-item, #trash-list .project-list-empty')`, 15000);
  await sleep(150);
}
async function saveAs(cdp, name) {
  await fillName(cdp, name);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, `saved ${name}`, `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${name}.json') && !!document.querySelector('#project-list .project-card[data-project-name="${name}"]')`, 15000);
}
async function deleteTwoStep(cdp, name) {
  await click(cdp, `[data-project-action="delete"][data-project-name="${name}"]`);
  await waitFor(cdp, `delete armed ${name}`, `document.querySelector('[data-project-action="delete"][data-project-name="${name}"]')?.textContent.trim() === '确认删除'`, 6000);
  await click(cdp, `[data-project-action="delete"][data-project-name="${name}"]`);
  await waitFor(cdp, `deleted ${name} from list`, `!document.querySelector('.project-card[data-project-name="${name}"]')`, 12000);
}
async function waitStudio(cdp) {
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 30000);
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
  console.log(`== trash + new blank project E2E @ ${BASE} (${A}, ${B}, ${N})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitStudio(cdp);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);

  // ── save A/B, empty trash ─────────────────────────────────────────────────
  await openModal(cdp);
  await saveAs(cdp, A);
  await saveAs(cdp, B);
  const trash0 = await getTrash();
  check('Save As A/B; trash starts empty (list shows trash-empty)', fs.existsSync(projectFile(A)) && fs.existsSync(projectFile(B)) && trash0.length === 0 && await cdp.evaluate(`!!document.querySelector('#trash-empty')`), JSON.stringify(trash0));

  // ── new blank project N → reload, rev 0, camera/sun/ground ────────────────
  await fillName(cdp, N);
  await click(cdp, '#project-new-btn');
  await sleep(600);
  const titleN = titleFromName(N);
  await waitFor(cdp, 'blank project N opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleN)} && document.querySelectorAll('#entity-list .entity-row').length === 3`, 40000);
  const sceneN = await readScene();
  const stateN = await readState();
  const idN = stateN.scene_summary?.id ?? stateN.server?.scene_summary?.id ?? '';
  const keysN = Object.keys(sceneN.scene.entities).sort();
  check('new blank project N: rev 0, entities camera/ground/sun, material ground, summary id projects/N.json, file exists', sceneN.revision === 0 && JSON.stringify(keysN) === JSON.stringify(['camera', 'ground', 'sun']) && Object.keys(sceneN.scene.materials ?? {}).join(',') === 'ground' && idN === `projects/${N}.json` && fs.existsSync(projectFile(N)), JSON.stringify({ rev: sceneN.revision, keysN, idN }));
  check('blank project UI: 3 Outliner rows, undo disabled, hero_cube absent', await cdp.evaluate(`document.querySelectorAll('#entity-list .entity-row').length === 3 && document.querySelector('#undo-btn')?.disabled === true && !document.querySelector('#entity-list .entity-row[data-entity-id="hero_cube"]')`));
  screenshots.blank = await cdp.screenshot('blank-project-opened.png');

  // ── modal: N current; existing-name new project refused ───────────────────
  await openModal(cdp);
  await waitFor(cdp, 'N current card + trash empty', `document.querySelector('.project-card[data-project-name="${N}"]')?.classList.contains('is-current') === true && !!document.querySelector('#trash-empty')`, 12000);
  await fillName(cdp, B);
  await click(cdp, '#project-new-btn');
  await waitFor(cdp, 'new-project existing B error', `document.querySelector('#project-modal-error')?.hidden === false && document.querySelector('#project-modal-error')?.textContent.includes('项目已存在')`, 8000);
  check('new blank with existing name B shows 项目已存在 error and does not reload (still N, modal open)', await cdp.evaluate(`document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleN)} && document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('.project-card[data-project-name="${N}"]')`));

  // ── delete A → trash (two-step) ────────────────────────────────────────────
  await deleteTwoStep(cdp, A);
  await waitFor(cdp, 'A appears in trash list', `!!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"] .trash-restore')`, 10000);
  const trash1 = await getTrash();
  check('two-step delete A moves projects/A.json → projects/.trash/A.json (A gone from list/API, trash has A 7 entities)', !fs.existsSync(projectFile(A)) && fs.existsSync(trashFile(A)) && trash1.some((item) => item.name === A) && !(await getProjects()).some((item) => item.name === A) && trash1.find((item) => item.name === A)?.entities === 7, JSON.stringify(trash1));
  check('status says 已移入回收站 and trash list shows A with 恢复', await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.includes('已移入回收站') && !!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"] .trash-restore')`));
  screenshots.trash = await cdp.screenshot('trash-with-project.png');

  // ── restore A ─────────────────────────────────────────────────────────────
  await click(cdp, `.trash-restore[data-project-name="${A}"]`);
  await waitFor(cdp, 'A restored', `!!document.querySelector('.project-card[data-project-name="${A}"]') && !document.querySelector('#trash-list .project-trash-item') && !!document.querySelector('#trash-empty')`, 12000);
  const trash2 = await getTrash();
  check('restore A brings back projects/A.json + card, removes trash entry, status 已从回收站恢复', fs.existsSync(projectFile(A)) && !fs.existsSync(trashFile(A)) && trash2.length === 0 && await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.includes('已从回收站恢复 ${A}') && !!document.querySelector('.project-card[data-project-name="${A}"]')`), JSON.stringify(trash2));

  // ── delete A again → trash old 7-entity orbit; new blank A shadows it ─────
  await deleteTwoStep(cdp, A);
  await waitFor(cdp, 'A in trash again', `!!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"] .trash-restore')`, 10000);
  await fillName(cdp, A);
  await click(cdp, '#project-new-btn');
  await sleep(600);
  const titleA = titleFromName(A);
  await waitFor(cdp, 'new blank A opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(titleA)} && document.querySelectorAll('#entity-list .entity-row').length === 3`, 40000);
  const newA = await readScene();
  check('new blank A (with same-name trash entry present) opens as 3-entity rev0 project', newA.revision === 0 && Object.keys(newA.scene.entities).length === 3 && fs.existsSync(projectFile(A)), JSON.stringify({ keys: Object.keys(newA.scene.entities), rev: newA.revision }));

  await openModal(cdp);
  await waitFor(cdp, 'A current + trash A old', `document.querySelector('.project-card[data-project-name="${A}"]')?.classList.contains('is-current') === true && !!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"] .trash-restore')`, 12000);
  await click(cdp, `.trash-restore[data-project-name="${A}"]`);
  await waitFor(cdp, 'restore collision error', `document.querySelector('#project-modal-error')?.hidden === false && document.querySelector('#project-modal-error')?.textContent.includes('目标项目已存在')`, 10000);
  const trash3 = await getTrash();
  const stillA = await readScene();
  check('restore A is refused when live projects/A.json exists (目标项目已存在); trash keeps old 7-entity snapshot; current new A untouched', trash3.some((item) => item.name === A && item.entities === 7) && fs.existsSync(trashFile(A)) && Object.keys(stillA.scene.entities).length === 3 && await cdp.evaluate(`document.querySelector('#project-modal-error')?.textContent.includes('目标项目已存在') && document.querySelector('.project-card[data-project-name="${A}"]')?.classList.contains('is-current') === true`), JSON.stringify(trash3));
  screenshots.collision = await cdp.screenshot('trash-restore-collision.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'trash-new-project-e2e-result.json'), `${JSON.stringify({ base: BASE, names: [A, B, N], checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT TRASH/NEW PROJECT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL trash/new project E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT TRASH/NEW PROJECT E2E pass=${checks.length - failed} fail=${failed}`);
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
