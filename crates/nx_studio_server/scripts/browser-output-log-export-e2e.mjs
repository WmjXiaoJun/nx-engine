#!/usr/bin/env node
/**
 * browser-output-log-export-e2e.mjs — real-Chrome E2E for P2-31:
 * Output Log export (#logs-export-txt / #logs-export-json). Exports the current
 * level/search filtered `/api/state.log` audit trail as TXT (header + lines) or
 * JSON ({export,version,exported_at,scene,filter,total,count,logs}), with a
 * `-filtered` filename suffix when level/query are active. Empty result sets
 * still export (count 0). Downloads are captured via CDP Browser.setDownloadBehavior.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-output-log-export-e2e.mjs http://127.0.0.1:4166
 *
 * Env: CHROME_PATH, CDP_PORT (default 9364), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4166').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9364);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/output-log-export-e2e');
const DOWNLOAD_DIR = path.join(OUT_DIR, 'downloads');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(DOWNLOAD_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
for (const file of fs.readdirSync(DOWNLOAD_DIR)) {
  if (file.startsWith('nx-studio-log-')) fs.rmSync(path.join(DOWNLOAD_DIR, file), { force: true });
}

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
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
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
function downloadFiles() {
  try { return fs.readdirSync(DOWNLOAD_DIR).filter((file) => /^nx-studio-log-.*\.(txt|json)$/.test(file)); } catch { return []; }
}
async function waitNewDownload(before, extension, timeoutMs = 20000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const after = downloadFiles();
    const added = after.filter((file) => !before.includes(file) && file.endsWith(`.${extension}`));
    if (added.length > 0) {
      const file = added[added.length - 1];
      const full = path.join(DOWNLOAD_DIR, file);
      await sleep(150);
      const text = fs.readFileSync(full, 'utf8');
      if (text.length > 0) return { file, full, text, size: fs.statSync(full).size };
    }
    await sleep(150);
  }
  throw new Error(`timed out waiting for new .${extension} download (before=${JSON.stringify(before)})`);
}
async function setLevel(cdp, level) {
  await cdp.evaluate(`(() => { const s = document.querySelector('#log-level'); s.value = ${JSON.stringify(level)}; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(200);
}
async function setQuery(cdp, query) {
  await cdp.evaluate(`(() => { const input = document.querySelector('#log-search'); input.value = ${JSON.stringify(query)}; input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(200);
}
async function rowState(cdp) {
  return cdp.evaluate(`({ rows: document.querySelectorAll('#log-list .log-row').length, count: document.querySelector('#log-count')?.textContent.trim() ?? '', events: Array.from(document.querySelectorAll('#log-list .log-row')).map((n) => n.getAttribute('data-log-event')) })`);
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
  console.log(`== output log export E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  try {
    await cdp.send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: DOWNLOAD_DIR, eventsEnabled: true });
  } catch {
    await cdp.send('Page.setDownloadBehavior', { behavior: 'allow', downloadPath: DOWNLOAD_DIR });
  }

  // ── open Output Log, make an apply, refresh logs ──────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="logs"]');
  await waitFor(cdp, 'Output Log with export buttons', `!!document.querySelector('#logs-export-txt') && !!document.querySelector('#logs-export-json') && !!document.querySelector('#logs-refresh') && !!document.querySelector('#log-list')`, 10000);
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  await waitFor(cdp, 'apply revision 1', `true`, 500);
  {
    const started = Date.now();
    while (Date.now() - started < 60000) { if ((await readScene()).revision >= 1) break; await sleep(150); }
  }
  await waitIdle(cdp);
  await click(cdp, '#logs-refresh');
  await waitFor(cdp, 'apply row present after refresh', `document.querySelector('#log-list .log-row')?.getAttribute('data-log-event') === 'apply'`, 10000);
  const allState = await rowState(cdp);
  check('Output Log shows both export buttons; after apply+refresh rows include apply and count text', allState.rows > 0 && allState.events.includes('apply') && allState.count.includes(String(allState.rows)), JSON.stringify(allState));

  // ── export TXT (all) ─────────────────────────────────────────────────────
  let before = downloadFiles();
  await click(cdp, '#logs-export-txt');
  const txtAll = await waitNewDownload(before, 'txt');
  const txtAllLines = txtAll.text.split('\n');
  const totalMatch = /total_logs: (\d+); exported_logs: (\d+)/.exec(txtAll.text);
  const txtLogLines = txtAll.text.split('---\n')[1]?.split('\n').filter(Boolean) ?? [];
  check('导出 TXT downloads nx-studio-log-*.txt with header, exported_at, scene, revision, filter=all, counts', /^nx-studio-log-.*\.txt$/.test(txtAll.file) && !txtAll.file.includes('-filtered') && txtAll.text.startsWith('NX Studio — Output Log export\n') && /exported_at: \d{4}-\d{2}-\d{2}T/.test(txtAll.text) && txtAll.text.includes('scene: Orbit Showcase') && txtAll.text.includes('revision: 1') && txtAll.text.includes('filter: level=all; query=""') && !!totalMatch, txtAll.file);
  check('TXT exported_logs == total_logs == all rows, line per log, includes studio.start + success apply r1', !!totalMatch && Number(totalMatch[1]) === allState.rows && Number(totalMatch[2]) === allState.rows && txtLogLines.length === allState.rows && txtAll.text.includes('studio.start') && /\[success\] \S+ apply r1 /.test(txtAll.text), JSON.stringify({ totalMatch, lines: txtLogLines.length, rows: allState.rows }));
  screenshots.txt = await cdp.screenshot('output-log-export-buttons.png');

  // ── filter success → JSON export respects filter ─────────────────────────
  await setLevel(cdp, 'success');
  const successState = await rowState(cdp);
  before = downloadFiles();
  await click(cdp, '#logs-export-json');
  const jsonSuccess = await waitNewDownload(before, 'json');
  const successExport = JSON.parse(jsonSuccess.text);
  check('导出 JSON (level=success) downloads -filtered.json with export/version/exported_at/scene/filter/total/count/logs', /^nx-studio-log-.*-filtered\.json$/.test(jsonSuccess.file) && successExport.export === 'nx-studio-output-log' && successExport.version === 1 && /T/.test(successExport.exported_at) && successExport.scene?.title === 'Orbit Showcase' && successExport.scene?.revision === 1 && successExport.filter?.level === 'success' && Array.isArray(successExport.logs));
  check('JSON filter respected: count == filtered rows == logs.length, all level success, total == all rows', successExport.count === successState.rows && successExport.logs.length === successState.rows && successExport.logs.every((entry) => entry.level === 'success') && successExport.total === allState.rows && successState.rows < allState.rows && successState.rows > 0, JSON.stringify({ count: successExport.count, rows: successState.rows, total: successExport.total }));

  // ── search query "apply" (level all) → TXT export respects query ─────────
  await setLevel(cdp, 'all');
  await setQuery(cdp, 'apply');
  const queryState = await rowState(cdp);
  before = downloadFiles();
  await click(cdp, '#logs-export-txt');
  const txtQuery = await waitNewDownload(before, 'txt');
  const queryMatch = /filter: level=all; query="apply"/.exec(txtQuery.text);
  const queryLogLines = txtQuery.text.split('---\n')[1]?.split('\n').filter(Boolean) ?? [];
  check('TXT export respects search query: filter query="apply", -filtered, exported rows == DOM rows, each line matches apply', /-filtered\.txt$/.test(txtQuery.file) && !!queryMatch && queryLogLines.length === queryState.rows && queryState.rows > 0 && queryState.rows < allState.rows && queryLogLines.every((line) => line.toLowerCase().includes('apply')), JSON.stringify({ file: txtQuery.file, queryRows: queryState.rows, allRows: allState.rows }));

  // ── zero-match filter still exports (count 0) ────────────────────────────
  await setQuery(cdp, '');
  await setLevel(cdp, 'error');
  const errorState = await rowState(cdp);
  before = downloadFiles();
  await click(cdp, '#logs-export-json');
  const jsonEmpty = await waitNewDownload(before, 'json');
  const emptyExport = JSON.parse(jsonEmpty.text);
  check('zero-match filter (level=error) still exports JSON: count 0, logs [], total == all rows, filter error', errorState.rows === 0 && emptyExport.count === 0 && Array.isArray(emptyExport.logs) && emptyExport.logs.length === 0 && emptyExport.total === allState.rows && emptyExport.filter?.level === 'error' && /-filtered\.json$/.test(jsonEmpty.file), JSON.stringify({ rows: errorState.rows, count: emptyExport.count, total: emptyExport.total }));

  await setLevel(cdp, 'all');
  await setQuery(cdp, '');
  await waitFor(cdp, 'filters reset', `document.querySelector('#log-level')?.value === 'all' && document.querySelector('#log-search')?.value === ''`, 5000);
  const logsText = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-8).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript logs 已导出 Output Log for each export', (logsText.match(/已导出 Output Log/g) ?? []).length >= 3, logsText);
  screenshots.final = await cdp.screenshot('output-log-export-final.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  const downloads = downloadFiles().sort();
  fs.writeFileSync(path.join(OUT_DIR, 'output-log-export-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, downloads, screenshots }, null, 2)}\n`);
  console.log(`RESULT OUTPUT LOG EXPORT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL output log export E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT OUTPUT LOG EXPORT E2E pass=${checks.length - failed} fail=${failed}`);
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
