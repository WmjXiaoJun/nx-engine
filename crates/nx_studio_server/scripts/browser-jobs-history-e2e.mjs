#!/usr/bin/env node
/**
 * browser-jobs-history-e2e.mjs — real-Chrome E2E for P2-34:
 * new 作业历史 / Jobs drawer tab — a persistent client-side operation journal
 * (`localStorage['nx.studio.jobs.v1']`, max 100) fed by the api() wrapper for
 * apply/undo/redo/restore/checkpoint/save-project. Rows show time, kind,
 * status, ms, revision (`r0→r1` / `r1→r0`), detail; filters by status/kind;
 * clear; reload keeps records. This is NOT a server background queue.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-jobs-history-e2e.mjs http://127.0.0.1:4163
 *
 * Env: CHROME_PATH, CDP_PORT (default 9367), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4163').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9367);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/jobs-history-e2e');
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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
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
async function dragHero(cdp, dx = 44) {
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + dx, ay + 2, 10);
}
async function statValue(cdp, name) {
  return cdp.evaluate(`Number(document.querySelector('[data-job-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? NaN)`);
}
async function rows(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#jobs-list .job-row')).map((row) => ({ id: row.getAttribute('data-job-id'), kind: row.getAttribute('data-kind'), status: row.getAttribute('data-status'), ms: Number(row.getAttribute('data-ms')), revision: row.getAttribute('data-revision'), detail: row.querySelector('.job-detail')?.textContent.trim() ?? '', cells: row.textContent.replace(/\\s+/g, ' ').trim() }))`);
}
async function storedJobs(cdp) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem('nx.studio.jobs.v1') || 'null'); return raw?.jobs ?? null; } catch { return null; } })()`);
}
async function selectValue(cdp, selector, value) {
  await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(200);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-10).map((n) => n.textContent.trim()).join(' | ')`);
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
  console.log(`== Jobs history E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);

  // ── open 作业历史 / Jobs on a fresh profile ───────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="jobs"]');
  await waitFor(cdp, 'jobs tab ready empty', `!!document.querySelector('#jobs-body') && !!document.querySelector('#jobs-status-filter') && !!document.querySelector('#jobs-kind-filter') && !!document.querySelector('#jobs-clear') && !!document.querySelector('#jobs-empty')`, 10000);
  const initial = { total: await statValue(cdp, 'total'), rows: (await rows(cdp)).length, stored: await storedJobs(cdp) };
  check('fresh 作业历史 / Jobs tab: empty state, total 0, no rows, no stored jobs', initial.total === 0 && initial.rows === 0 && (initial.stored === null || initial.stored.length === 0), JSON.stringify(initial));
  const note = await cdp.evaluate(`document.querySelector('#jobs-summary')?.textContent ?? ''`);
  check('Jobs tab states honestly: localStorage client operation journal, max 100, NOT server background queue (no queue/cancel/retry/progress)', note.includes('localStorage') && note.includes('最多 100 条') && note.includes('不是服务端后台任务队列') && note.includes('无排队 / 取消 / 重试 / 进度'), note.slice(0, 220));

  // ── apply → undo → redo jobs ─────────────────────────────────────────────
  await dragHero(cdp, 44);
  await waitScene((scene) => scene.revision === 1, 'apply rev1', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'apply job row', `document.querySelectorAll('#jobs-list .job-row').length === 1 && !!document.querySelector('.job-row[data-kind="apply"]')`, 10000);
  let list = await rows(cdp);
  const applyJob = list[0];
  check('apply creates job row: kind=apply, status=success, ms>0, revision 0->1, detail 1 个操作, total/success=1', applyJob.kind === 'apply' && applyJob.status === 'success' && applyJob.ms > 0 && applyJob.revision === '0->1' && applyJob.detail.includes('1 个操作') && (await statValue(cdp, 'total')) === 1 && (await statValue(cdp, 'success')) === 1 && (await statValue(cdp, 'error')) === 0, JSON.stringify(applyJob));

  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0, 'undo rev0', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'undo job row', `!!document.querySelector('.job-row[data-kind="undo"]')`, 10000);
  await click(cdp, '#redo-btn');
  await waitScene((scene) => scene.revision === 1, 'redo rev1', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'redo job row', `!!document.querySelector('.job-row[data-kind="redo"]')`, 10000);
  list = await rows(cdp);
  check('undo + redo add newest-first jobs with correct revision directions (redo 0->1, undo 1->0, apply 0->1)', list.length === 3 && list[0].kind === 'redo' && list[0].revision === '0->1' && list[1].kind === 'undo' && list[1].revision === '1->0' && list[2].kind === 'apply' && list[2].revision === '0->1' && list.every((job) => job.status === 'success' && job.ms > 0), JSON.stringify(list.map((job) => ({ kind: job.kind, rev: job.revision }))));
  check('jobs stats reflect total 3 / success 3 / error 0; latest kind 应用编辑 (redo)', (await statValue(cdp, 'total')) === 3 && (await statValue(cdp, 'success')) === 3 && (await statValue(cdp, 'error')) === 0 && (await cdp.evaluate(`document.querySelector('[data-job-stat="last_kind"]')?.getAttribute('data-value')`)) === '重做', JSON.stringify({ total: await statValue(cdp, 'total'), last: await cdp.evaluate(`document.querySelector('[data-job-stat="last_kind"]')?.getAttribute('data-value')`) }));
  screenshots.jobs = await cdp.screenshot('jobs-history-tab.png');

  // ── reload: journal persists in localStorage ──────────────────────────────
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="jobs"]');
  await waitFor(cdp, 'jobs persisted after reload', `document.querySelectorAll('#jobs-list .job-row').length === 3`, 10000);
  const stored = await storedJobs(cdp);
  list = await rows(cdp);
  check('after reload: 3 jobs persist (localStorage nx.studio.jobs.v1, kinds redo/undo/apply, meta 3 条)', Array.isArray(stored) && stored.length === 3 && JSON.stringify(list.map((job) => job.kind)) === JSON.stringify(['redo', 'undo', 'apply']) && (await cdp.evaluate(`document.querySelector('#jobs-meta')?.textContent.includes('3 条')`)) && (await cdp.evaluate(`localStorage.getItem('nx.studio.jobs.v1') !== null`)), JSON.stringify({ stored: stored?.length, kinds: list.map((job) => job.kind) }));

  // ── filters ───────────────────────────────────────────────────────────────
  await selectValue(cdp, '#jobs-status-filter', 'error');
  await waitFor(cdp, 'error filter empty', `!!document.querySelector('#jobs-empty') && document.querySelectorAll('#jobs-list .job-row').length === 0`, 6000);
  const emptyText = await cdp.evaluate(`document.querySelector('#jobs-empty')?.textContent.trim() ?? ''`);
  check('status=error filter: no rows, 没有匹配当前筛选的作业 empty message (journal has only successes)', emptyText.includes('没有匹配当前筛选') && (await cdp.evaluate(`document.querySelector('#jobs-count')?.textContent.includes('显示 0 / 共 3 条')`)), emptyText);
  await selectValue(cdp, '#jobs-status-filter', 'all');
  await selectValue(cdp, '#jobs-kind-filter', 'apply');
  await waitFor(cdp, 'kind=apply filter', `document.querySelectorAll('#jobs-list .job-row').length === 1`, 6000);
  list = await rows(cdp);
  check('kind=apply filter: exactly the apply job remains, count text 显示 1 / 共 3 条', list.length === 1 && list[0].kind === 'apply' && (await cdp.evaluate(`document.querySelector('#jobs-count')?.textContent.includes('显示 1 / 共 3 条')`)));
  await selectValue(cdp, '#jobs-kind-filter', 'all');
  await waitFor(cdp, 'filters reset', `document.querySelectorAll('#jobs-list .job-row').length === 3`, 6000);

  // ── clear → empty/persisted []; new undo afterwards is recorded again ────
  await click(cdp, '#jobs-clear');
  await waitFor(cdp, 'jobs cleared', `!!document.querySelector('#jobs-empty') && document.querySelectorAll('#jobs-list .job-row').length === 0 && Number(document.querySelector('[data-job-stat="total"]')?.getAttribute('data-value')) === 0`, 8000);
  const clearedStored = await storedJobs(cdp);
  check('清空作业历史: empty state, total 0, stored jobs [], transcript 已清空作业历史', Array.isArray(clearedStored) && clearedStored.length === 0 && (await logs(cdp)).includes('已清空作业历史'), JSON.stringify({ stored: clearedStored }));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0, 'post-clear undo', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'new undo job after clear', `!!document.querySelector('.job-row[data-kind="undo"]') && Number(document.querySelector('[data-job-stat="total"]')?.getAttribute('data-value')) === 1`, 10000);
  list = await rows(cdp);
  const afterClearStored = await storedJobs(cdp);
  check('after clear, a new undo is recorded again (undo 1->0, total 1, stored 1)', list.length === 1 && list[0].kind === 'undo' && list[0].revision === '1->0' && Array.isArray(afterClearStored) && afterClearStored.length === 1, JSON.stringify(list));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'jobs-history-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT JOBS HISTORY E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL jobs history E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT JOBS HISTORY E2E pass=${checks.length - failed} fail=${failed}`);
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
