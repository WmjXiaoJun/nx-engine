#!/usr/bin/env node
/**
 * browser-trash-purge-e2e.mjs — real-Chrome E2E for P2-26:
 * trash permanent delete (single, two-step) and empty-trash (two-step), errors
 * for missing entries, disabled empty button, restore still works.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-trash-purge-e2e.mjs http://127.0.0.1:4171
 *
 * Verifies:
 *   - Save As A/B/C → delete all three (two-step) → trash 3, empty button enabled
 *   - purge A: first 彻底删除 click only arms (确认彻底删除; file stays), second
 *     removes .trash/A.json + item + API; status 已彻底删除…不可恢复 + log;
 *     direct purge of missing A → 400 回收站没有项目
 *   - empty trash: first 清空回收站 click arms (确认清空回收站; B/C files stay),
 *     second removes both files/items, shows #trash-empty, button disabled,
 *     status 已清空回收站（2 个项目…不可恢复） + log
 *   - restore still works: Save As A, delete A → trash, 恢复 → card/file back
 *   - no uncaught JS exceptions / console errors; cleanup removes test files
 *
 * Env: CHROME_PATH, CDP_PORT (default 9359), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4171').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9359);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/trash-purge-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
const TRASH_DIR = path.join(PROJECTS_DIR, '.trash');
const TRASH_DIR_EXISTED = fs.existsSync(TRASH_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });

const PID = process.pid;
const A = `e2e-purge-a-${PID}`;
const B = `e2e-purge-b-${PID}`;
const C = `e2e-purge-c-${PID}`;
const TEST_NAMES = [A, B, C];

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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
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
async function getTrash() { return (await (await fetch(`${BASE}/api/trash-projects`)).json()).projects ?? []; }
async function fillName(cdp, value) {
  await cdp.evaluate(`(() => { const input = document.querySelector('#project-name-input'); input.value = ${JSON.stringify(value)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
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
async function tailLog(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-8).map((n) => n.textContent.trim()).join(' | ')`);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
for (const name of TEST_NAMES) { try { fs.rmSync(projectFile(name), { force: true }); fs.rmSync(trashFile(name), { force: true }); } catch {} }
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== trash purge / empty E2E @ ${BASE} (${A}, ${B}, ${C})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);

  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty') && !!document.querySelector('#trash-list .project-trash-item, #trash-list .project-list-empty')`, 15000);
  await saveAs(cdp, A);
  await saveAs(cdp, B);
  await saveAs(cdp, C);
  await deleteTwoStep(cdp, A);
  await deleteTwoStep(cdp, B);
  await deleteTwoStep(cdp, C);
  await waitFor(cdp, 'trash 3 items', `document.querySelectorAll('#trash-list .project-trash-item').length === 3 && document.querySelectorAll('#trash-list .trash-purge').length === 3 && document.querySelector('#trash-empty-btn')?.disabled === false`, 12000);
  const trash0 = await getTrash();
  check('Save As A/B/C → delete all three → trash has 3 items and 清空回收站 is enabled', trash0.length === 3 && TEST_NAMES.every((name) => trash0.some((item) => item.name === name) && fs.existsSync(trashFile(name)) && !fs.existsSync(projectFile(name))) && await cdp.evaluate(`document.querySelector('#trash-empty-btn')?.textContent.trim() === '清空回收站' && document.querySelector('#trash-empty-btn')?.disabled === false`), JSON.stringify(trash0.map((item) => item.name)));

  // ── single purge A (two-step) ──────────────────────────────────────────────
  await click(cdp, `.trash-purge[data-project-name="${A}"]`);
  await waitFor(cdp, 'purge armed A', `document.querySelector('.trash-purge[data-project-name="${A}"]')?.textContent.trim() === '确认彻底删除'`, 6000);
  check('first 彻底删除 click only arms (file + trash item remain)', fs.existsSync(trashFile(A)) && (await getTrash()).length === 3);
  await click(cdp, `.trash-purge[data-project-name="${A}"]`);
  await waitFor(cdp, 'A purged', `!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"]') && document.querySelectorAll('#trash-list .project-trash-item').length === 2`, 12000);
  const trash1 = await getTrash();
  const purgeStatus = await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.trim() ?? ''`);
  const purgeLog = await tailLog(cdp);
  check('second 彻底删除 deletes .trash/A.json + item + API; status/log say 不可恢复', !fs.existsSync(trashFile(A)) && trash1.length === 2 && !trash1.some((item) => item.name === A) && purgeStatus.includes('已彻底删除回收站项目') && purgeStatus.includes('不可恢复') && purgeLog.includes('已彻底删除回收站项目'), JSON.stringify({ purgeStatus, trash1: trash1.map((i) => i.name) }));
  screenshots.purged = await cdp.screenshot('trash-single-purged.png');
  const missingResp = await fetch(`${BASE}/api/purge-project`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: A }) });
  const missingBody = await missingResp.json();
  check('purging a missing trash entry returns 400 回收站没有项目', missingResp.status === 400 && String(missingBody.error ?? '').includes('回收站没有项目'), JSON.stringify({ status: missingResp.status, error: missingBody.error }));

  // ── empty trash (two-step) ─────────────────────────────────────────────────
  await click(cdp, '#trash-empty-btn');
  await waitFor(cdp, 'empty trash armed', `document.querySelector('#trash-empty-btn')?.textContent.trim() === '确认清空回收站'`, 6000);
  check('first 清空回收站 click only arms (B/C files remain, 2 items)', fs.existsSync(trashFile(B)) && fs.existsSync(trashFile(C)) && (await getTrash()).length === 2);
  await click(cdp, '#trash-empty-btn');
  await waitFor(cdp, 'trash emptied', `!!document.querySelector('#trash-empty') && document.querySelectorAll('#trash-list .project-trash-item').length === 0 && document.querySelector('#trash-empty-btn')?.disabled === true`, 12000);
  const trash2 = await getTrash();
  const emptyStatus = await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.trim() ?? ''`);
  const emptyLog = await tailLog(cdp);
  check('second 清空回收站 removes both trash files/items, shows empty hint, disables button', trash2.length === 0 && !fs.existsSync(trashFile(B)) && !fs.existsSync(trashFile(C)) && await cdp.evaluate(`document.querySelector('#trash-empty-btn')?.textContent.trim() === '清空回收站' && document.querySelector('#trash-empty-btn')?.disabled === true`), JSON.stringify({ emptyStatus, trash2 }));
  check('empty-trash status/log report 2 removed projects (sorted B,C) + 不可恢复', emptyStatus.includes('已清空回收站（2 个项目') && emptyStatus.includes(B) && emptyStatus.includes(C) && emptyStatus.includes('不可恢复') && emptyLog.includes('已清空回收站：永久删除 2 个项目'), JSON.stringify({ emptyStatus }));
  screenshots.empty = await cdp.screenshot('trash-emptied.png');

  // ── restore still works after purge/empty ──────────────────────────────────
  await saveAs(cdp, A);
  await deleteTwoStep(cdp, A);
  await waitFor(cdp, 'A in trash again', `!!document.querySelector('#trash-list .project-trash-item[data-trash-name="${A}"] .trash-restore')`, 10000);
  await click(cdp, `.trash-restore[data-project-name="${A}"]`);
  await waitFor(cdp, 'A restored after purge/empty', `!!document.querySelector('.project-card[data-project-name="${A}"]') && !!document.querySelector('#trash-empty')`, 12000);
  check('restore still works after purge/empty (A card + file back, trash empty)', fs.existsSync(projectFile(A)) && !fs.existsSync(trashFile(A)) && (await getTrash()).length === 0 && await cdp.evaluate(`document.querySelector('#project-save-status')?.textContent.includes('已从回收站恢复 ${A}')`));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'trash-purge-e2e-result.json'), `${JSON.stringify({ base: BASE, names: TEST_NAMES, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT TRASH PURGE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL trash purge E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT TRASH PURGE E2E pass=${checks.length - failed} fail=${failed}`);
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
