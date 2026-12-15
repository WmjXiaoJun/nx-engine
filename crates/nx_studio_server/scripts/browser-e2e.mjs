#!/usr/bin/env node
/**
 * browser-e2e.mjs - headless-Chrome E2E for the UNCHANGED apps/studio frontend
 * against a running nx-studio-server.
 *
 * Zero npm dependencies (Node >= 22: built-in fetch + WebSocket); drives Chrome
 * over the DevTools Protocol. It verifies the four-zone UI works against the
 * real engine backend end to end:
 *
 *   load -> 服务在线, rev 0, before.png rendered via /files/*
 *   prompt -> plan replay + tool_call -> 待审核, accept enabled
 *   accept -> rev 1, After image, 已接受, undo enabled, audit log has apply
 *   undo   -> rev 0, Before image, 已撤销, undo disabled, audit log has undo
 *   zero uncaught JS exceptions / console errors
 *
 * Usage (start the server first, mock mode is enough):
 *   node crates/nx_studio_server/scripts/browser-e2e.mjs http://127.0.0.1:4180
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9333),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4180').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9333);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const PROMPT = 'warm key light, warm ground, rename the red cube to Ember Cube';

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
      } else if (message.method) {
        this.events.push(message);
      }
    });
  }

  async open() {
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', () => reject(new Error('CDP websocket failed to open')), { once: true });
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
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async evaluate(expression) {
    const result = await this.send('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(`evaluate failed: ${JSON.stringify(result.exceptionDetails.exception?.description ?? result.exceptionDetails)}`);
    }
    return result.result.value;
  }

  async text(selector) {
    return this.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); return el ? el.textContent.trim() : null; })()`);
  }

  async screenshot(name) {
    const result = await this.send('Page.captureScreenshot', { format: 'png' });
    const file = path.join(OUT_DIR, name);
    fs.writeFileSync(file, Buffer.from(result.data, 'base64'));
    return file;
  }
}

async function waitFor(cdp, label, expression, timeoutMs = 15000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {
      // page may be mid-navigation; retry
    }
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}

async function fetchJson(url) {
  const response = await fetch(url);
  return { status: response.status, json: await response.json().catch(() => null) };
}

async function findPageTarget() {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      const response = await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`);
      const targets = await response.json();
      const page = targets.find((t) => t.type === 'page' && (t.url ?? '').startsWith(BASE)) ?? targets.find((t) => t.type === 'page');
      if (page?.webSocketDebuggerUrl) return page;
    } catch {
      // chrome not ready yet
    }
    await sleep(250);
  }
  throw new Error('could not find a Chrome page target');
}

fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(
  CHROME,
  [
    '--headless=new',
    `--remote-debugging-port=${CDP_PORT}`,
    '--remote-debugging-address=127.0.0.1',
    `--user-data-dir=${PROFILE_DIR}`,
    '--window-size=1440,900',
    '--force-device-scale-factor=1',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-extensions',
    '--disable-background-networking',
    '--disable-component-update',
    '--disable-sync',
    '--hide-scrollbars',
    `${BASE}/`,
  ],
  { stdio: 'ignore' },
);

let cdp = null;
const timings = {};
try {
  console.log(`== browser E2E @ ${BASE} (Chrome ${CHROME})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');

  // ---- initial load
  const t0 = Date.now();
  await waitFor(cdp, '服务在线', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 20000);
  await waitFor(
    cdp,
    'before.png loaded in viewport',
    `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden); })()`,
    20000,
  );
  timings.initial_load_ms = Date.now() - t0;
  check('topbar shows 服务在线', (await cdp.text('#conn-label')) === '服务在线');
  check('scene title/path come from state.scene_summary', (await cdp.text('#scene-name')) === 'Minimal Scene');
  check('revision chip shows rev 0', (await cdp.text('#viewport-rev-chip')) === 'rev 0');
  check('render source degrades to files (no media metadata)', (await cdp.text('#viewport-media-chip')) === '渲染: files');
  check('viewport source label is files/before.png', (await cdp.text('#viewport-source-label')) === 'files/before.png');
  const sceneMeta = await cdp.text('#scene-meta');
  check('scene facts: 5 entities / 3 materials / 640x360 / sun / hero', sceneMeta.includes('5 实体') && sceneMeta.includes('3 材质') && sceneMeta.includes('640×360') && sceneMeta.includes('主光 sun') && sceneMeta.includes('主角 hero_cube'), sceneMeta);
  check('empty review state', (await cdp.text('#review-body')).includes('当前没有待审核变更'));
  check('accept/undo disabled before any prompt', (await cdp.evaluate(`document.querySelector('#accept-btn').disabled && document.querySelector('#undo-btn').disabled`)) === true);
  const statusText = await cdp.text('#status-body');
  check('status shows model/provider from the server', statusText.includes('nx-studio-mock') && statusText.includes('mock'), statusText.slice(0, 120));
  check('status log shows real startup/render events', statusText.includes('studio.start') && statusText.includes('render.initial'));
  check('status mode chip shows mock', (await cdp.text('#status-mode-chip')) === 'mock');

  // ---- send prompt
  const tPrompt = Date.now();
  await cdp.evaluate(`(() => { const input = document.querySelector('#prompt-input'); input.value = ${JSON.stringify(PROMPT)}; input.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await waitFor(cdp, 'send enabled', `!document.querySelector('#send-btn').disabled`, 5000);
  await cdp.evaluate(`document.querySelector('#send-btn').click()`);
  await waitFor(cdp, 'pending review', `document.querySelector('#review-status-chip')?.textContent.trim() === '待审核' && !document.querySelector('#accept-btn').disabled`, 15000);
  await waitFor(cdp, 'plan replay finished', `document.querySelectorAll('.plan-item').length === 4 && document.querySelectorAll('.tool-call').length === 1`, 10000);
  timings.prompt_ms = Date.now() - tPrompt;
  const reviewPending = await cdp.text('#review-body');
  check('review shows rev 0 -> rev 1 + 3 ops', reviewPending.includes('rev 0') && reviewPending.includes('rev 1') && reviewPending.includes('3 ops · apply'), reviewPending.slice(0, 160));
  check('review shows changed entities/materials from preview.diff', ['hero_cube', 'sun', 'ground'].every((id) => reviewPending.includes(id)));
  check('review shows 3 op summaries', reviewPending.includes('set_light sun') && reviewPending.includes('set_material ground') && reviewPending.includes('rename hero_cube'));
  check('review shows before/after/diff thumbnails', (await cdp.evaluate(`document.querySelectorAll('#review-body .shot').length`)) === 3);
  check('review shows source prompt, accept enabled, send disabled', reviewPending.includes('warm key light') && (await cdp.evaluate(`!document.querySelector('#accept-btn').disabled && document.querySelector('#send-btn').disabled`)) === true);
  const transcript = await cdp.text('#transcript');
  check('transcript has plan + apply tool_call with expected_revision 0', transcript.includes('apply') && transcript.includes('expected_revision') && transcript.includes('等待审核'), transcript.slice(-160));
  const shotPending = await cdp.screenshot('e2e-pending.png');

  // ---- accept (real apply: transaction + render + diff)
  const tApply = Date.now();
  await cdp.evaluate(`document.querySelector('#accept-btn').click()`);
  await waitFor(cdp, 'applied rev 1', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1' && document.querySelector('#review-status-chip')?.textContent.trim() === '已接受'`, 40000);
  await waitFor(cdp, 'after.png loaded', `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden && document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/after.png'); })()`, 20000);
  timings.apply_ui_ms = Date.now() - tApply;
  check('after accept: rev 1, accepted chip, After image', (await cdp.text('#viewport-rev-chip')) === 'rev 1' && (await cdp.text('#review-status-chip')) === '已接受' && (await cdp.text('#viewport-source-label')) === 'files/after.png');
  check('after accept: viewport switched to After', (await cdp.evaluate(`document.querySelector('#app').dataset.view`)) === 'after');
  const statusAccepted = await cdp.text('#status-body');
  check('after accept: undo enabled and audit log has apply', (await cdp.evaluate(`!document.querySelector('#undo-btn').disabled`)) === true && statusAccepted.includes('apply') && statusAccepted.includes('已应用 3 个操作'), statusAccepted.slice(0, 120));
  check('after accept: review shows applied result, pending cleared', (await cdp.text('#review-body')).includes('已接受并应用'));
  const transcriptAccepted = await cdp.text('#transcript');
  check('after accept: transcript marks tool as 已应用/已接受', transcriptAccepted.includes('已应用') && transcriptAccepted.includes('已接受'));
  const shotAccepted = await cdp.screenshot('e2e-accepted.png');

  // ---- undo (real SceneStore::undo + re-render)
  const tUndo = Date.now();
  await cdp.evaluate(`document.querySelector('#undo-btn').click()`);
  await waitFor(cdp, 'undone rev 0', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 0' && document.querySelector('#review-status-chip')?.textContent.trim() === '已撤销'`, 40000);
  await waitFor(cdp, 'before.png restored', `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden && document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/before.png'); })()`, 20000);
  timings.undo_ui_ms = Date.now() - tUndo;
  check('after undo: rev 0, 已撤销, Before image, viewport mode before', (await cdp.text('#viewport-rev-chip')) === 'rev 0' && (await cdp.text('#review-status-chip')) === '已撤销' && (await cdp.evaluate(`document.querySelector('#app').dataset.view`)) === 'before');
  check('after undo: undo disabled again and audit log has undo', (await cdp.evaluate(`document.querySelector('#undo-btn').disabled`)) === true && (await cdp.text('#status-body')).includes('undo'));
  const shotUndone = await cdp.screenshot('e2e-undone.png');

  // ---- no JS exceptions / console errors
  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error');
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  // ---- server state consistency after the UI flow
  const state = await fetchJson(`${BASE}/api/state`);
  check('server state back at rev 0 after UI undo', state.status === 200 && state.json?.revision === 0 && state.json?.can_undo === false && state.json?.undo_depth === 0);
  const events = (state.json?.log ?? []).map((entry) => entry.event);
  check('server audit log recorded the UI apply and undo', events.includes('apply') && events.includes('undo'));
  check('server metrics counted 1 apply + 1 undo', state.json?.metrics?.applies === 1 && state.json?.metrics?.undos === 1, JSON.stringify(state.json?.metrics));

  fs.writeFileSync(
    path.join(OUT_DIR, 'e2e-result.json'),
    `${JSON.stringify({ base: BASE, prompt: PROMPT, timings, checks, screenshots: { pending: shotPending, accepted: shotAccepted, undone: shotUndone }, state: state.json }, null, 2)}\n`,
  );
  console.log(`INFO  timings: initial=${timings.initial_load_ms}ms prompt=${timings.prompt_ms}ms apply_ui=${timings.apply_ui_ms}ms undo_ui=${timings.undo_ui_ms}ms`);
  console.log(`INFO  screenshots: ${[shotPending, shotAccepted, shotUndone].join(' | ')}`);
  console.log(`RESULT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  browser E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try {
    if (cdp) await cdp.send('Browser.close');
  } catch {
    // ignore
  }
  await sleep(400);
  try {
    chrome.kill();
  } catch {
    // ignore
  }
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try {
      fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
      break;
    } catch {
      await sleep(300);
    }
  }
}

process.exit(failed === 0 ? 0 : 1);
