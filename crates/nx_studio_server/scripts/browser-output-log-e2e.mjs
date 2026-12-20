#!/usr/bin/env node
/**
 * browser-output-log-e2e.mjs — real-Chrome E2E for P2-21 Jobs / Output Log:
 * new "输出 / 作业" drawer tab (also statusbar 输出 + Window menu), server-log
 * summary counters (applies/undos/redos/restores/last apply/runtime/log count),
 * newest-first audit rows, live update after apply/undo, level filter, search,
 * empty state, refresh button.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-output-log-e2e.mjs http://127.0.0.1:4177
 *
 * Verifies:
 *   - output tab opens; initial log rows = /api/state.log count; newest first;
 *     rows include studio.start/studio.mode with seq/level/time/event/message;
 *     log-count / logs-meta / summary logs & applies match API metrics
 *   - X drag apply: new newest row event=apply, revision 0→1, summary applies
 *     and last-apply update, log count increments; no manual refresh
 *   - undo: newest row event=undo, summary undos matches /api/state.metrics
 *   - level filter error → empty hint; success → only success rows; search
 *     apply → matches; nonsense → empty; clear → all rows; refresh button
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9353), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4177').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9353);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/output-log-e2e');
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
  await sleep(170);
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
async function statValue(cdp, name) {
  return cdp.evaluate(`document.querySelector('[data-stat="${name}"]')?.getAttribute('data-value') ?? null`);
}
async function selectValue(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(150);
}
async function search(cdp, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector('#log-search'); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(150);
}
async function rowSummary(cdp) {
  return cdp.evaluate(`({ rows: document.querySelectorAll('#log-list .log-row').length, firstEvent: document.querySelector('#log-list .log-row')?.getAttribute('data-log-event') ?? null, firstSeq: document.querySelector('#log-list .log-row')?.getAttribute('data-log-seq') ?? null, firstText: document.querySelector('#log-list .log-row .log-msg')?.textContent ?? '', empty: document.querySelector('#log-empty')?.hidden === false, count: document.querySelector('#log-count')?.textContent.trim() ?? '', meta: document.querySelector('#logs-meta')?.textContent.trim() ?? '' })`);
}

let cdp = null;
const screenshots = {};
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== Output Log / Jobs E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);
  const state0 = await readState();
  const logs0 = Array.isArray(state0.log) ? state0.log : [];
  const metrics0 = state0.metrics ?? {};

  // ── open Output / Jobs drawer ──────────────────────────────────────────────
  const entryCount = await cdp.evaluate(`document.querySelectorAll('[data-drawer-tab="logs"]').length`);
  check('Output / Jobs tab exists in drawer, statusbar and Window menu entry', entryCount >= 2 && Array.isArray(logs0) && logs0.length >= 2, JSON.stringify({ entryCount, logCount: logs0.length }));
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="logs"]');
  await waitFor(cdp, 'output log rendered', `!!document.querySelector('#logs-body .log-list') && document.querySelectorAll('#log-list .log-row').length === ${logs0.length} && !!document.querySelector('#log-summary')`, 10000);
  const s0 = await rowSummary(cdp);
  check('initial rows = /api/state.log count, newest first, with studio.start and studio.mode events', s0.rows === logs0.length && s0.firstSeq === String(logs0[logs0.length - 1].seq) && await cdp.evaluate(`Array.from(document.querySelectorAll('#log-list .log-row')).some((r) => r.getAttribute('data-log-event') === 'studio.start') && Array.from(document.querySelectorAll('#log-list .log-row')).some((r) => r.getAttribute('data-log-event') === 'studio.mode') && !!document.querySelector('#log-list .log-row .log-seq') && !!document.querySelector('#log-list .log-row .log-time') && !!document.querySelector('#log-list .log-row .log-level')`), JSON.stringify(s0));
  check('log count, meta and summary stats match /api/state metrics/log length', s0.count === `显示 ${logs0.length} / 共 ${logs0.length} 条` && s0.meta.includes(`${logs0.length} 条`) && await statValue(cdp, 'logs') === String(logs0.length) && await statValue(cdp, 'applies') === String(metrics0.applies ?? 0) && await statValue(cdp, 'undos') === String(metrics0.undos ?? 0), JSON.stringify({ count: s0.count, meta: s0.meta, applies: await statValue(cdp, 'applies'), metrics: metrics0 }));
  screenshots.initial = await cdp.screenshot('output-log-initial.png');

  // ── X drag → apply → live log + summary update ─────────────────────────────
  const base = await readScene();
  const hero0 = base.scene.entities.hero_cube.transform.translation.slice();
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - hero0[0]) > 0.05, 'apply edit', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'apply log row appears live', `document.querySelector('#log-list .log-row')?.getAttribute('data-log-event') === 'apply'`, 10000);
  const state1 = await readState();
  const logs1 = state1.log ?? [];
  const s1 = await rowSummary(cdp);
  check('apply adds a newest log row (event=apply, revision 0→1, 1 op) and increments the count', s1.rows === logs1.length && s1.firstEvent === 'apply' && s1.firstText.includes('revision 0 → 1') && s1.firstText.includes('1 个操作'), JSON.stringify(s1));
  check('summary applies / last apply update live from /api/state metrics', await statValue(cdp, 'applies') === String(state1.metrics?.applies ?? -1) && Number(state1.metrics?.applies ?? 0) === Number(metrics0.applies ?? 0) + 1 && await statValue(cdp, 'last_apply') !== '—' && s1.meta.includes(`apply ${state1.metrics?.applies}`), JSON.stringify({ applies: await statValue(cdp, 'applies'), last: await statValue(cdp, 'last_apply'), metric: state1.metrics }));
  screenshots.applied = await cdp.screenshot('output-log-after-apply.png');

  // ── undo → undo log row + summary ──────────────────────────────────────────
  await click(cdp, '#undo-btn');
  await waitFor(cdp, 'undo log row appears', `document.querySelector('#log-list .log-row')?.getAttribute('data-log-event') === 'undo'`, 20000);
  await waitIdle(cdp);
  const state2 = await readState();
  const s2 = await rowSummary(cdp);
  check('undo adds newest event=undo row and summary undos matches /api/state.metrics.undos', s2.firstEvent === 'undo' && await statValue(cdp, 'undos') === String(state2.metrics?.undos ?? -1) && Number(state2.metrics?.undos ?? 0) === Number(metrics0.undos ?? 0) + 1 && s2.meta.includes(`undo ${state2.metrics?.undos}`), JSON.stringify({ s2, metrics: state2.metrics }));

  // ── level filter ───────────────────────────────────────────────────────────
  await selectValue(cdp, '#log-level', 'error');
  await waitFor(cdp, 'error filter empty', `document.querySelectorAll('#log-list .log-row').length === 0 && document.querySelector('#log-empty')?.hidden === false`, 5000);
  const sErr = await rowSummary(cdp);
  check('level=error shows the empty hint when there are no error logs', sErr.empty && sErr.rows === 0 && await cdp.evaluate(`document.querySelector('#log-empty')?.textContent.includes('没有匹配')`), JSON.stringify(sErr));
  await selectValue(cdp, '#log-level', 'success');
  await waitFor(cdp, 'success filter rows', `document.querySelectorAll('#log-list .log-row').length >= 1`, 5000);
  const successLevels = await cdp.evaluate(`Array.from(document.querySelectorAll('#log-list .log-row .log-level')).map((n) => n.textContent.trim())`);
  check('level=success shows only success rows (apply/undo)', successLevels.length >= 1 && successLevels.every((level) => level === 'success'), JSON.stringify(successLevels));

  // ── search ─────────────────────────────────────────────────────────────────
  await selectValue(cdp, '#log-level', 'all');
  await search(cdp, 'apply');
  await waitFor(cdp, 'search apply rows', `document.querySelectorAll('#log-list .log-row').length >= 1`, 5000);
  const searchRows = await cdp.evaluate(`Array.from(document.querySelectorAll('#log-list .log-row')).map((r) => r.textContent.toLowerCase())`);
  check('search "apply" matches only rows containing apply (event/message)', searchRows.length >= 1 && searchRows.every((text) => text.includes('apply')), JSON.stringify(searchRows.slice(0, 2)));
  await search(cdp, 'zzz-no-such-log-xyz');
  await waitFor(cdp, 'search nonsense empty', `document.querySelectorAll('#log-list .log-row').length === 0 && document.querySelector('#log-empty')?.hidden === false`, 5000);
  check('search nonsense shows the no-match empty hint', (await rowSummary(cdp)).empty);
  screenshots.filtered = await cdp.screenshot('output-log-search-empty.png');
  await search(cdp, '');
  await waitFor(cdp, 'search cleared', `document.querySelectorAll('#log-list .log-row').length === ${logs1.length + 1}`, 5000);
  const cleared = await rowSummary(cdp);
  check('clearing the search restores all rows', cleared.rows === logs1.length + 1 && cleared.count === `显示 ${logs1.length + 1} / 共 ${logs1.length + 1} 条`, JSON.stringify(cleared));

  // ── refresh button ─────────────────────────────────────────────────────────
  await click(cdp, '#logs-refresh');
  await sleep(500);
  const refreshed = await rowSummary(cdp);
  check('刷新日志 keeps the log list intact', refreshed.rows === logs1.length + 1 && refreshed.firstEvent === 'undo' && !refreshed.empty, JSON.stringify(refreshed));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'output-log-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT OUTPUT LOG E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL output log E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT OUTPUT LOG E2E pass=${checks.length - failed} fail=${failed}`);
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
