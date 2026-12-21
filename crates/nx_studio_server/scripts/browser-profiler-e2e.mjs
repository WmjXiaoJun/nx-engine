#!/usr/bin/env node
/**
 * browser-profiler-e2e.mjs — real-Chrome E2E for P2-32:
 * new 性能 / Profiler drawer tab (reference: Talos Profiler tab). Client
 * `api()` round-trips are sampled into a capped (300) ring buffer and shown
 * as summary stats (samples/total/avg/p95/max/failures), a per-route table
 * (count/avg/p95/max/errors) and the latest 15 samples; server metrics and
 * runtime preview timings are shown alongside. Clear resets client samples;
 * the server metrics are not cleared.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-profiler-e2e.mjs http://127.0.0.1:4165
 *
 * Env: CHROME_PATH, CDP_PORT (default 9365), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4165').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9365);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/profiler-e2e');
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
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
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
async function statValue(cdp, name) {
  return cdp.evaluate(`Number(document.querySelector('[data-perf-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? NaN)`);
}
async function routeRow(cdp, route) {
  return cdp.evaluate(`(() => { const row = document.querySelector('.profiler-route-row[data-route=${JSON.stringify(route)}]'); if (!row) return null; return { route: row.getAttribute('data-route'), method: row.getAttribute('data-method'), count: Number(row.getAttribute('data-count')), avg: Number(row.getAttribute('data-avg')), p95: Number(row.getAttribute('data-p95')), max: Number(row.getAttribute('data-max')), errors: Number(row.getAttribute('data-errors')), cells: Array.from(row.querySelectorAll('td')).map((n) => n.textContent) }; })()`);
}
async function dragHero(cdp, dx = 44) {
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + dx, ay + 2, 10);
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
  console.log(`== Profiler E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);

  // ── open the new 性能 / Profiler tab ──────────────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="profiler"]');
  await waitFor(cdp, 'profiler tab visible with data', `!!document.querySelector('#profiler-body') && !!document.querySelector('#profiler-refresh') && !!document.querySelector('#profiler-clear') && document.querySelectorAll('.profiler-route-row').length > 0`, 15000);
  const initial = {
    rows: await cdp.evaluate(`document.querySelectorAll('.profiler-route-row').length`),
    samples: await statValue(cdp, 'samples'),
    total: await statValue(cdp, 'total'),
    stateRow: await routeRow(cdp, '/api/state'),
    sceneRow: await routeRow(cdp, '/api/scene'),
  };
  check('Profiler tab opens (性能 / Profiler), initial api() samples fill route table and stats', initial.rows > 0 && initial.samples > 0 && initial.total >= initial.samples && !!initial.stateRow && !!initial.sceneRow && initial.stateRow.count >= 1 && initial.sceneRow.count >= 1, JSON.stringify(initial));
  check('route rows expose count/avg/p95/max/errors with 7 columns and p95 >= avg-epsilon', initial.stateRow.cells.length === 7 && initial.stateRow.count >= 1 && Number.isFinite(initial.stateRow.avg) && Number.isFinite(initial.stateRow.p95) && initial.stateRow.p95 >= initial.stateRow.avg - 0.01 && initial.stateRow.max >= initial.stateRow.p95 - 0.01 && initial.stateRow.errors >= 0, JSON.stringify(initial.stateRow));
  const noteText = await cdp.evaluate(`document.querySelector('#profiler-summary')?.textContent ?? ''`);
  check('Profiler states honestly: client api() round-trip timings + server metrics, PNG baked frames, not realtime 60 fps GPU profiler', noteText.includes('api()') && noteText.includes('不是实时 60 fps') && noteText.includes('PNG') && noteText.includes('metrics'), noteText.slice(0, 200));

  // ── apply → undo → redo, each API call sampled ───────────────────────────
  await dragHero(cdp, 44);
  await waitScene((scene) => scene.revision === 1, 'apply rev1', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'apply sample appears', `!!document.querySelector('.profiler-route-row[data-route="/api/apply"]')`, 10000);
  const applyRow = await routeRow(cdp, '/api/apply');
  check('apply is sampled: /api/apply row count>=1, numeric avg/p95/max, applies stat >= 1', !!applyRow && applyRow.count >= 1 && applyRow.avg > 0 && applyRow.p95 >= applyRow.avg - 0.01 && applyRow.max >= applyRow.p95 - 0.01 && (await statValue(cdp, 'applies')) >= 1, JSON.stringify(applyRow));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0, 'undo rev0', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'undo sample appears', `!!document.querySelector('.profiler-route-row[data-route="/api/undo"]')`, 10000);
  const undoRow = await routeRow(cdp, '/api/undo');
  await click(cdp, '#redo-btn');
  await waitScene((scene) => scene.revision === 1, 'redo rev1', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'redo sample appears', `!!document.querySelector('.profiler-route-row[data-route="/api/redo"]')`, 10000);
  const redoRow = await routeRow(cdp, '/api/redo');
  check('undo + redo are sampled as separate routes (/api/undo, /api/redo) with counts and timings', !!undoRow && !!redoRow && undoRow.count >= 1 && redoRow.count >= 1 && undoRow.avg >= 0 && redoRow.avg >= 0, JSON.stringify({ undoRow, redoRow }));
  const recentRoutes = await cdp.evaluate(`Array.from(document.querySelectorAll('#profiler-samples .profiler-sample')).map((n) => n.getAttribute('data-route'))`);
  check('recent samples list is capped at 15 newest-first and includes the just-issued /api/redo (plus runtime queries); apply/undo/redo route rows already verified', recentRoutes.length <= 15 && recentRoutes.includes('/api/redo') && recentRoutes.includes('/api/runtime/query'), JSON.stringify(recentRoutes));
  check('server metrics shown: last_apply populated, undo_depth/scene/logs stats present', (await statValue(cdp, 'last_apply')) >= 0 && (await statValue(cdp, 'undo_depth')) >= 0 && (await statValue(cdp, 'scene')) === 7 && (await statValue(cdp, 'logs')) >= 1, JSON.stringify({ lastApply: await statValue(cdp, 'last_apply'), logs: await statValue(cdp, 'logs') }));
  screenshots.main = await cdp.screenshot('profiler-tab.png');
  await cdp.evaluate(`document.querySelector('#profiler-route-table')?.scrollIntoView({ block: 'start' })`);
  await sleep(350);
  screenshots.routes = await cdp.screenshot('profiler-routes.png');

  // ── clear samples → empty state; refresh alone sends nothing ─────────────
  await click(cdp, '#profiler-clear');
  await waitFor(cdp, 'profiler cleared', `!!document.querySelector('#profiler-empty') && document.querySelectorAll('.profiler-route-row').length === 0 && document.querySelectorAll('.profiler-sample').length === 0 && Number(document.querySelector('[data-perf-stat="samples"]')?.getAttribute('data-value')) === 0 && Number(document.querySelector('[data-perf-stat="total"]')?.getAttribute('data-value')) === 0`, 8000);
  const clearedLog = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ')`);
  check('清空采样 clears client samples/total/route table and logs 已清空 Profiler 采样', clearedLog.includes('已清空 Profiler 采样'), clearedLog);

  // ── a fresh undo after clear is sampled again (auto re-render) ───────────
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0, 'post-clear undo rev0', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'new sample after clear', `!!document.querySelector('.profiler-route-row[data-route="/api/undo"]') && Number(document.querySelector('[data-perf-stat="samples"]')?.getAttribute('data-value')) > 0`, 10000);
  const afterClear = { samples: await statValue(cdp, 'samples'), total: await statValue(cdp, 'total'), undoRow: await routeRow(cdp, '/api/undo') };
  check('after clear, a new undo request is sampled again (auto-updating table; total>0)', afterClear.samples > 0 && afterClear.total > 0 && !!afterClear.undoRow && afterClear.undoRow.count >= 1, JSON.stringify(afterClear));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'profiler-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT PROFILER E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL profiler E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PROFILER E2E pass=${checks.length - failed} fail=${failed}`);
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
