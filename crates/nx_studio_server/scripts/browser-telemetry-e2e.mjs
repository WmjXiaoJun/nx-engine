#!/usr/bin/env node
/**
 * browser-telemetry-e2e.mjs - headless-Chrome E2E for RFC-0012 telemetry
 * channels + material bindings in the NX Studio frontend, against a FRESH real
 * backend running `demos/scenes/digital-twin-showcase.json`.
 *
 * Flow:
 *   load -> runtime bar 20 frames (0..19); /api/runtime available+dirty
 *   /api/scene exposes 2 telemetry channels + 3 bindings
 *   Settings runtime note shows 遥测通道：2 个 / 材质绑定：3 条
 *   scrub frame 10 (t=1.0 s peak) -> one real bake -> frame-010.png
 *   telemetry peak PNG differs from frame 0; no JS exceptions/console errors
 *
 * Run against a fresh server, for example:
 *   cd engine
 *   .\target\debug\nx-studio-server.exe --port 4192 --fresh \
 *     --scene demos/scenes/digital-twin-showcase.json \
 *     --out-dir out/studio/verify/telemetry-e2e/out \
 *     --state-file out/studio/verify/telemetry-e2e/state.json
 *   node crates/nx_studio_server/scripts/browser-telemetry-e2e.mjs http://127.0.0.1:4192
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9336),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4192').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9336);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-telemetry-profile');

fs.mkdirSync(OUT_DIR, { recursive: true });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const checks = [];
let failed = 0;

function check(name, cond, detail = '') {
  checks.push({ name, ok: Boolean(cond), detail });
  if (!cond) failed += 1;
  console.log(`${cond ? 'PASS' : 'FAIL'}  ${name}${!cond && detail ? `  ${detail}` : ''}`);
}

async function waitFor(cdp, label, expression, timeoutMs = 20000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {
      // navigation / refresh in progress
    }
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}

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
      throw new Error(
        `evaluate failed: ${JSON.stringify(result.exceptionDetails.exception?.description ?? result.exceptionDetails)}`,
      );
    }
    return result.result.value;
  }

  async text(selector, max = 4000) {
    return this.evaluate(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)}); return el ? el.textContent.trim().replace(/\\s+/g, ' ').slice(0, ${max}) : null; })()`,
    );
  }

  async screenshot(name) {
    const result = await this.send('Page.captureScreenshot', { format: 'png' });
    const file = path.join(OUT_DIR, name);
    fs.writeFileSync(file, Buffer.from(result.data, 'base64'));
    return file;
  }
}

async function click(cdp, selector) {
  const ok = await cdp.evaluate(
    `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`,
  );
  if (!ok) throw new Error(`click target missing: ${selector}`);
}

async function setInput(cdp, selector, value) {
  const ok = await cdp.evaluate(
    `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`,
  );
  if (!ok) throw new Error(`input missing: ${selector}`);
}

async function setSelect(cdp, selector, value) {
  return setInput(cdp, selector, value);
}

async function setRange(cdp, selector, value) {
  return setInput(cdp, selector, String(value));
}

async function fetchJson(pathname, options) {
  const response = await fetch(`${BASE}${pathname}`, options);
  return { status: response.status, json: await response.json().catch(() => null) };
}

async function waitForScene(label, predicate, timeoutMs = 20000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const data = await fetchJson('/api/scene');
    if (data.status === 200 && predicate(data.json)) return data.json;
    await sleep(120);
  }
  throw new Error(`timed out waiting for API scene: ${label}`);
}

async function waitForServer() {
  const started = Date.now();
  while (Date.now() - started < 120000) {
    try {
      const state = await fetch(`${BASE}/api/state`);
      if (state.ok) return;
    } catch {
      // server still starting
    }
    await sleep(300);
  }
  throw new Error(`server did not become ready at ${BASE}`);
}

async function findPageTarget() {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      const page =
        targets.find((t) => t.type === 'page' && (t.url ?? '').startsWith(BASE)) ??
        targets.find((t) => t.type === 'page');
      if (page?.webSocketDebuggerUrl) return page;
    } catch {
      // Chrome not ready yet
    }
    await sleep(250);
  }
  throw new Error('could not find a Chrome page target');
}

fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
await waitForServer();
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
const screenshots = {};
const summary = { base: BASE, checks, screenshots, actions: {} };
try {
  console.log(`== browser telemetry E2E @ ${BASE} (Chrome ${CHROME})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');

  await waitFor(cdp, 'connected', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 30000);
  await waitFor(cdp, 'digital twin scene loaded', `document.querySelector('#scene-body')?.textContent.includes('Twin Pump Station')`, 30000);
  await waitFor(cdp, 'telemetry runtime bar + 20-frame scrub slider', `!document.querySelector('#runtime-bar')?.hidden && document.querySelector('#runtime-scrub')?.max === '19'`, 30000);

  check('connected at rev 0 / gen 0', (await cdp.text('#viewport-rev-chip')) === 'rev 0' && (await cdp.text('#conn-label')) === '服务在线');
  const rt0 = await fetchJson('/api/runtime');
  check('telemetry demo runtime descriptor: available, 20 frames, dirty', rt0.json?.available === true && rt0.json?.reason === null && rt0.json?.frame_count === 20 && rt0.json?.dirty === true && rt0.json?.frames?.length === 0, JSON.stringify({ available: rt0.json?.available, reason: rt0.json?.reason, frame_count: rt0.json?.frame_count, dirty: rt0.json?.dirty }));
  check('runtime bar shows 20-frame range and initial frame 0 / 20', (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.max`)) === '19' && (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.value`)) === '0' && (await cdp.text('#runtime-info')).includes('frame 0 / 20') && (await cdp.text('#runtime-scrub-label')).includes('frame 0 / 20'), await cdp.text('#runtime-info'));

  const scene0 = await fetchJson('/api/scene');
  check('scene exposes 2 telemetry channels and 3 bindings', Object.keys(scene0.json?.scene?.telemetry ?? {}).length === 2 && Object.keys(scene0.json?.scene?.bindings ?? {}).length === 3 && scene0.json?.scene?.bindings?.board_alert?.target === 'material.emissive', JSON.stringify(Object.keys(scene0.json?.scene?.telemetry ?? {})));

  await click(cdp, '[data-scene-tab="settings"]');
  await waitFor(cdp, 'settings runtime note shows telemetry counts', `document.querySelector('#scene-tab-settings') && !document.querySelector('#scene-tab-settings').hidden && document.querySelector('#runtime-section')?.textContent.includes('遥测通道：2 个') && document.querySelector('#runtime-section')?.textContent.includes('材质绑定：3 条')`, 10000);
  check('Studio settings shows 遥测通道：2 个 / 材质绑定：3 条', (await cdp.text('#runtime-section')).includes('遥测通道：2 个') && (await cdp.text('#runtime-section')).includes('材质绑定：3 条'));
  await cdp.evaluate(`document.querySelector('#runtime-section')?.scrollIntoView({ block: 'center' })`);
  await sleep(250);
  screenshots.settings = await cdp.screenshot('telemetry-e2e-settings.png');
  await click(cdp, '[data-scene-tab="entities"]');

  // Scrub to the bearing-temperature / valve peak (t = 1.0 s, frame 10): one
  // bake, paused on frame-010.png.
  const tScrub = Date.now();
  await setRange(cdp, '#runtime-scrub', 10);
  await waitFor(
    cdp,
    'telemetry scrub bake shows frame-010.png',
    `document.querySelector('#app')?.getAttribute('data-runtime-view') === 'true' && document.querySelector('#app')?.getAttribute('data-playing') === 'false' && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('frame-010.png') && (() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden); })()`,
    90000,
  );
  await waitFor(cdp, 'frame 10 runtime info', `document.querySelector('#runtime-info')?.textContent.includes('frame 10 / 20') && document.querySelector('#runtime-scrub')?.value === '10'`, 5000);
  summary.actions.scrub_bake_ms = Date.now() - tScrub;
  const rtAfter = await fetchJson('/api/runtime');
  check('scrub bake: 20 fresh frames, paused at frame 10 / t 1.00 s', rtAfter.json?.available === true && rtAfter.json?.dirty === false && rtAfter.json?.frames?.length === 20 && rtAfter.json.frames[10].endsWith('frame-010.png') && (await cdp.text('#runtime-info')).includes('frame 10 / 20 · t 1.00 s'), JSON.stringify({ dirty: rtAfter.json?.dirty, frames: rtAfter.json?.frames?.length, info: await cdp.text('#runtime-info') }));

  const frame0 = Buffer.from(await (await fetch(`${BASE}/files/preview/frame-000.png`)).arrayBuffer());
  const frame10 = Buffer.from(await (await fetch(`${BASE}/files/preview/frame-010.png`)).arrayBuffer());
  check('telemetry peak frame differs from frame 0 (PNG bytes)', frame0.length > 100000 && frame10.length > 100000 && !frame0.equals(frame10), `${frame0.length} vs ${frame10.length} bytes`);
  screenshots.peak = await cdp.screenshot('telemetry-e2e-peak-frame10.png');

  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error');
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  summary.final = { revision: rtAfter.json?.scene_revision, frame_count: rtAfter.json?.frame_count, dirty: rtAfter.json?.dirty, frames: rtAfter.json?.frames, frame_bytes: { zero: frame0.length, peak: frame10.length } };
  console.log(`INFO  timings: scrub_bake=${summary.actions.scrub_bake_ms}ms`);
  console.log(`INFO  screenshots: ${Object.values(screenshots).join(' | ')}`);
  console.log(`RESULT telemetry E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  telemetry E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT telemetry E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  fs.writeFileSync(path.join(OUT_DIR, 'telemetry-e2e-result.json'), `${JSON.stringify(summary, null, 2)}\n`);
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
