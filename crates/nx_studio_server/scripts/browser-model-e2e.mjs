#!/usr/bin/env node
/**
 * browser-model-e2e.mjs - headless-Chrome E2E for Entity.model (glTF/GLB) in NX
 * Studio, against a FRESH real backend running
 * `demos/scenes/digital-twin-showcase.json`.
 *
 * Flow:
 *   load -> select pump_station -> MODEL path/material/cast_shadow displayed
 *   override material=sensor_cyan -> apply -> rev 1 -> before/after pixels differ
 *   invalid model.path -> 422 E013 rollback (rev still 1, fields revert only on reset)
 *   reset -> uncheck cast_shadow -> apply -> rev 2 -> model.cast_shadow=false
 *   clear path -> apply -> rev 3 -> pump_station.model removed, render visibly changes
 *
 * Run against a fresh server:
 *   cd engine
 *   .\target\debug\nx-studio-server.exe --port 4186 --fresh \
 *     --scene demos/scenes/digital-twin-showcase.json \
 *     --out-dir out/studio/verify/digital-twin-e2e/out \
 *     --state-file out/studio/verify/digital-twin-e2e/state.json
 *   node crates/nx_studio_server/scripts/browser-model-e2e.mjs http://127.0.0.1:4186
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9337),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4186').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9337);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-model-profile');
const MODEL_PATH = 'assets/models/nx/twin_pump_station.glb';

fs.mkdirSync(OUT_DIR, { recursive: true });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const checks = [];
let failed = 0;
function check(name, cond, detail = '') {
  checks.push({ name, ok: Boolean(cond), detail });
  if (!cond) failed += 1;
  console.log(`${cond ? 'PASS' : 'FAIL'}  ${name}${!cond && detail ? `  ${detail}` : ''}`);
}

async function waitFor(cdp, label, expression, timeoutMs = 30000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {
      // page may be mid-refresh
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
      } else if (message.method) this.events.push(message);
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
    const result = await this.send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) {
      throw new Error(`evaluate failed: ${JSON.stringify(result.exceptionDetails.exception?.description ?? result.exceptionDetails)}`);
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
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
}

async function setInput(cdp, selector, value) {
  const ok = await cdp.evaluate(
    `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`,
  );
  if (!ok) throw new Error(`input missing: ${selector}`);
}

async function setCheckbox(cdp, selector, checked) {
  const ok = await cdp.evaluate(
    `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.checked = ${JSON.stringify(checked)}; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`,
  );
  if (!ok) throw new Error(`checkbox missing: ${selector}`);
}

async function fetchJson(pathname, options) {
  const response = await fetch(`${BASE}${pathname}`, options);
  return { status: response.status, json: await response.json().catch(() => null) };
}

async function fileHash(pathname) {
  const response = await fetch(`${BASE}${pathname}`);
  if (!response.ok) throw new Error(`GET ${pathname} -> ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  return { sha256: crypto.createHash('sha256').update(bytes).digest('hex'), bytes: bytes.length };
}

async function waitForScene(label, predicate, timeoutMs = 30000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const data = await fetchJson('/api/scene');
    if (data.status === 200 && predicate(data.json)) return data.json;
    await sleep(150);
  }
  throw new Error(`timed out waiting for API scene: ${label}`);
}

async function waitForServer() {
  const started = Date.now();
  while (Date.now() - started < 120000) {
    try {
      const response = await fetch(`${BASE}/api/state`);
      if (response.ok) return;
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

const viewportLoaded = `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden) && !document.querySelector('#viewport-source-label')?.textContent.includes('offline'); })()`;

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
  console.log(`== browser model E2E @ ${BASE} (Chrome ${CHROME})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');

  await waitFor(cdp, 'connected', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 30000);
  await waitFor(cdp, 'digital twin scene loaded', `document.querySelector('#scene-body')?.textContent.includes('Twin Pump Station')`, 30000);
  await waitFor(cdp, 'before render loaded', viewportLoaded, 30000);

  check('connected at rev 0 / gen 0', (await cdp.text('#viewport-rev-chip')) === 'rev 0' && (await cdp.text('#conn-label')) === '服务在线');
  const meta = await cdp.text('#scene-meta');
  check('scene facts: 14 entities, 7 materials, 960×540', meta.includes('14 实体') && meta.includes('7 材质') && meta.includes('960×540'), meta);

  // Select the model-bearing entity from the scene list.
  await click(cdp, '.entity-row[data-entity-id="pump_station"]');
  await waitFor(cdp, 'pump_station editor selected', `document.querySelector('#entity-editor')?.dataset.entityId === 'pump_station'`, 10000);
  await waitFor(cdp, 'MODEL fields present', `!!document.querySelector('#model-path') && !!document.querySelector('#model-material') && !!document.querySelector('#model-cast-shadow')`, 5000);

  check('MODEL section shows stored path', (await cdp.evaluate(`document.querySelector('#model-path')?.value`)) === MODEL_PATH);
  check('MODEL material is glTF default (empty select value)', (await cdp.evaluate(`document.querySelector('#model-material')?.value`)) === '');
  check('MODEL cast_shadow default true (checked)', (await cdp.evaluate(`document.querySelector('#model-cast-shadow')?.checked`)) === true);
  check('entity type label for model-only entity is model', (await cdp.text('#entity-editor .entity-type')) === 'model' || (await cdp.text('#entity-editor .entity-type')) === 'mesh');
  await cdp.evaluate(`document.querySelector('#entity-model-section')?.scrollIntoView({block:'center'})`);
  await sleep(250);
  screenshots.initial = await cdp.screenshot('model-e2e-initial.png');

  // 1) Override material -> sensor_cyan (unlit cyan) and apply.
  const tOverride = Date.now();
  await setInput(cdp, '#model-material', 'sensor_cyan');
  await waitFor(cdp, 'apply enabled after material override', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'rev 1 after material override', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1'`, 90000);
  const scene1 = await waitForScene('model.material=sensor_cyan at rev 1', (data) => data.revision === 1 && data.scene?.entities?.pump_station?.model?.material === 'sensor_cyan');
  await waitFor(cdp, 'after render loaded (override)', `${viewportLoaded} && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('after.png')`, 20000);
  await sleep(250);
  const afterOverride = await fileHash('/files/after.png');
  summary.actions.override_ms = Date.now() - tOverride;
  check('material override applied as rev 1 / gen 1, path + cast_shadow retained', scene1.generation === 1 && scene1.scene.entities.pump_station.model.path === MODEL_PATH && (scene1.scene.entities.pump_station.model.cast_shadow ?? true) === true, JSON.stringify(scene1.scene?.entities?.pump_station?.model));
  check('after.png exists, 960×540 size class, non-empty', afterOverride.bytes > 200000, JSON.stringify(afterOverride));
  screenshots.override = await cdp.screenshot('model-e2e-override.png');

  // initial before.png was from rev 0. The server's before.png for rev1 is the same rev0 snapshot.
  const beforeB = await fileHash('/files/before.png');
  check('material override visibly changes the render (before != after SHA-256)', beforeB.sha256 !== afterOverride.sha256, `${beforeB.sha256.slice(0, 12)} vs ${afterOverride.sha256.slice(0, 12)}`);

  // 2) Invalid model.path -> E013 validation rollback.
  await setInput(cdp, '#model-path', '../evil.glb');
  await waitFor(cdp, 'apply enabled after invalid path', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'scene error visible for invalid model path', `(() => { const el = document.querySelector('#scene-error'); return !!el && !el.hidden && el.textContent.includes('E013') || (!!el && !el.hidden && el.textContent.includes('model.path')); })()`, 30000);
  const errorText = await cdp.text('#scene-error', 1200);
  check('invalid path shows E013 / model.path error in the UI', errorText.includes('E013') || errorText.includes('model.path'), errorText);
  check('invalid path rollback: revision still 1', (await cdp.text('#viewport-rev-chip')) === 'rev 1');
  const afterError = await waitForScene('scene still rev 1 after E013', (data) => data.revision === 1 && data.scene?.entities?.pump_station?.model?.material === 'sensor_cyan');
  check('invalid path leaves stored scene untouched', afterError.scene.entities.pump_station.model.path === MODEL_PATH, JSON.stringify(afterError.scene?.entities?.pump_station?.model));
  screenshots.error = await cdp.screenshot('model-e2e-error.png');

  // Reset the draft, then toggle cast_shadow false and apply -> rev 2.
  await click(cdp, '#entity-reset-btn');
  await waitFor(cdp, 'reset restores model fields', `document.querySelector('#model-path')?.value === ${JSON.stringify(MODEL_PATH)} && document.querySelector('#model-material')?.value === 'sensor_cyan' && document.querySelector('#model-cast-shadow')?.checked === true`, 10000);
  const tShadow = Date.now();
  await setCheckbox(cdp, '#model-cast-shadow', false);
  await waitFor(cdp, 'apply enabled after cast_shadow toggle', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'rev 2 after cast_shadow toggle', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 2'`, 90000);
  const scene2 = await waitForScene('cast_shadow=false at rev 2', (data) => data.revision === 2 && data.scene?.entities?.pump_station?.model?.cast_shadow === false);
  await sleep(300);
  summary.actions.shadow_ms = Date.now() - tShadow;
  check('cast_shadow toggle -> rev 2 / gen 2, model retained', scene2.generation === 2 && scene2.scene.entities.pump_station.model.path === MODEL_PATH && scene2.scene.entities.pump_station.model.material === 'sensor_cyan');
  screenshots.shadow = await cdp.screenshot('model-e2e-cast-shadow-false.png');

  // 3) Clear the path -> null model removal (rev 3).
  const tRemove = Date.now();
  await setInput(cdp, '#model-path', '');
  await waitFor(cdp, 'apply enabled after clearing model path', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'rev 3 after model removal', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 3'`, 90000);
  const scene3 = await waitForScene('model absent at rev 3', (data) => data.revision === 3 && data.scene?.entities?.pump_station?.model === undefined);
  await sleep(300);
  summary.actions.remove_ms = Date.now() - tRemove;
  check('clearing path removes model (rev 3 / gen 3) and keeps other components', scene3.generation === 3 && scene3.scene.entities.pump_station.model === undefined && scene3.scene.entities.pump_station.tags?.includes('twin'));
  check('clearing path leaves the MODEL path input empty', (await cdp.evaluate(`document.querySelector('#model-path')?.value`)) === '');
  const afterRemove = await fileHash('/files/after.png');
  check('removing the model visibly changes the render (override render != removed render)', afterOverride.sha256 !== afterRemove.sha256, `${afterOverride.sha256.slice(0, 12)} vs ${afterRemove.sha256.slice(0, 12)}`);
  screenshots.removed = await cdp.screenshot('model-e2e-removed.png');

  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error');
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  summary.final = { revision: scene3.revision, generation: scene3.generation, model: scene3.scene.entities.pump_station.model ?? null, hashes: { afterOverride, afterRemove } };
  console.log(`INFO  timings: override=${summary.actions.override_ms}ms cast_shadow=${summary.actions.shadow_ms}ms remove=${summary.actions.remove_ms}ms`);
  console.log(`INFO  screenshots: ${Object.values(screenshots).join(' | ')}`);
  console.log(`RESULT model E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  model E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT model E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  fs.writeFileSync(path.join(OUT_DIR, 'model-e2e-result.json'), `${JSON.stringify(summary, null, 2)}\n`);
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
