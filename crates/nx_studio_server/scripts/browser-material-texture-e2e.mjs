#!/usr/bin/env node
/**
 * browser-material-texture-e2e.mjs - headless-Chrome E2E for standalone
 * scene-material image textures (RFC-0011) in NX Studio, against a FRESH real
 * backend running `demos/scenes/digital-twin-showcase.json`.
 *
 * Flow:
 *   load -> Materials tab -> plinth/telemetry_board texture inputs prefilled
 *   grid_floor (pattern) + base_color_texture -> E008 conflict rollback
 *   reset -> uncheck pattern + set deck baseColor -> rev 1 -> render visibly changes
 *   telemetry_board: clear emissive_texture -> rev 2 -> render changes, base kept
 *   rod_dark invalid '../evil.png' -> E013 rollback (rev still 2)
 *
 * Run against a fresh server:
 *   cd engine
 *   .\target\debug\nx-studio-server.exe --port 4187 --fresh \
 *     --scene demos/scenes/digital-twin-showcase.json \
 *     --out-dir out/studio/verify/material-texture-e2e/out \
 *     --state-file out/studio/verify/material-texture-e2e/state.json
 *   node crates/nx_studio_server/scripts/browser-material-texture-e2e.mjs http://127.0.0.1:4187
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9338),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4187').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9338);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-material-profile');
const DECK_ALBEDO = 'assets/textures/nx/twin_deck_albedo.png';
const TELEMETRY_PNG = 'assets/textures/nx/twin_telemetry_screen.png';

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
  console.log(`== browser material texture E2E @ ${BASE} (Chrome ${CHROME})`);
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
  screenshots.initial = await cdp.screenshot('material-e2e-initial.png');

  // Materials tab: select plinth and verify all four external map fields.
  await click(cdp, '[data-scene-tab="materials"]');
  await waitFor(cdp, 'materials tab visible', `!document.querySelector('#scene-tab-materials')?.hidden && document.querySelectorAll('.material-row').length === 7`, 10000);
  await click(cdp, '.material-row[data-material-id="plinth"]');
  await waitFor(cdp, 'plinth material editor selected', `document.querySelector('#material-editor')?.dataset.materialId === 'plinth'`, 10000);
  await waitFor(cdp, 'plinth texture fields present', `!!document.querySelector('#material-base-color-texture') && !!document.querySelector('#material-metallic-roughness-texture') && !!document.querySelector('#material-normal-texture') && !!document.querySelector('#material-occlusion-texture') && !!document.querySelector('#material-emissive-texture')`, 5000);
  const plinthFields = await cdp.evaluate(`({ base: document.querySelector('#material-base-color-texture')?.value, mr: document.querySelector('#material-metallic-roughness-texture')?.value, normal: document.querySelector('#material-normal-texture')?.value, occlusion: document.querySelector('#material-occlusion-texture')?.value, emissive: document.querySelector('#material-emissive-texture')?.value, count: document.querySelectorAll('#material-textures-section input[type="text"]').length })`);
  check('plinth base_color_texture prefilled', plinthFields.base === DECK_ALBEDO, JSON.stringify(plinthFields));
  check('plinth metallic_roughness/normal/occlusion prefilled', plinthFields.mr === 'assets/textures/nx/twin_deck_mr.png' && plinthFields.normal === 'assets/textures/nx/twin_deck_normal.png' && plinthFields.occlusion === 'assets/textures/nx/twin_deck_ao.png', JSON.stringify(plinthFields));
  check('material editor has five texture inputs', plinthFields.count === 5, String(plinthFields.count));

  await click(cdp, '.material-row[data-material-id="telemetry_board"]');
  await waitFor(cdp, 'telemetry_board material editor selected', `document.querySelector('#material-editor')?.dataset.materialId === 'telemetry_board'`, 10000);
  const boardFields = await cdp.evaluate(`({ base: document.querySelector('#material-base-color-texture')?.value, emissive: document.querySelector('#material-emissive-texture')?.value, normal: document.querySelector('#material-normal-texture')?.value })`);
  check('telemetry_board base_color_texture prefilled', boardFields.base === TELEMETRY_PNG, JSON.stringify(boardFields));
  check('telemetry_board emissive_texture prefilled', boardFields.emissive === TELEMETRY_PNG, JSON.stringify(boardFields));
  await cdp.evaluate(`document.querySelector('#material-textures-section')?.scrollIntoView({ block: 'center' })`);
  await sleep(250);
  screenshots.board = await cdp.screenshot('material-e2e-board-selected.png');

  // Conflict: grid_floor already has a procedural pattern; adding base_color_texture
  // must fail E008 and leave the stored scene/revision untouched.
  await click(cdp, '.material-row[data-material-id="grid_floor"]');
  await waitFor(cdp, 'grid_floor material editor selected', `document.querySelector('#material-editor')?.dataset.materialId === 'grid_floor'`, 10000);
  check('grid_floor pattern starts enabled', (await cdp.evaluate(`document.querySelector('#mat-pattern-enabled')?.checked`)) === true);
  await setInput(cdp, '#material-base-color-texture', DECK_ALBEDO);
  await waitFor(cdp, 'apply enabled after texture on patterned material', `document.querySelector('#material-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#material-apply-btn');
  await waitFor(cdp, 'E008 conflict error visible', `(() => { const el = document.querySelector('#scene-error'); return !!el && !el.hidden && (el.textContent.includes('E008') || el.textContent.includes('grid_floor.base_color_texture')); })()`, 30000);
  const conflictText = await cdp.text('#scene-error', 1200);
  check('pattern + base_color_texture shows E008 / material basis error', conflictText.includes('E008') || conflictText.includes('grid_floor.base_color_texture'), conflictText);
  check('E008 rollback: revision still 0', (await cdp.text('#viewport-rev-chip')) === 'rev 0');
  const afterConflict = await waitForScene('scene still rev 0 after E008', (data) => data.revision === 0 && data.scene?.materials?.grid_floor?.base_color_texture === undefined && data.scene?.materials?.grid_floor?.pattern?.kind === 'grid');
  check('E008 leaves stored pattern-only material untouched', afterConflict.scene.materials.grid_floor.base_color_texture === undefined, JSON.stringify(afterConflict.scene.materials.grid_floor));
  screenshots.error = await cdp.screenshot('material-e2e-error-e008.png');

  // Reset the form, then switch pattern off and add the deck baseColor texture.
  await click(cdp, '#material-reset-btn');
  await waitFor(cdp, 'reset restores pattern checkbox and texture', `document.querySelector('#mat-pattern-enabled')?.checked === true && document.querySelector('#material-base-color-texture')?.value === ''`, 10000);
  await setCheckbox(cdp, '#mat-pattern-enabled', false);
  await setInput(cdp, '#material-base-color-texture', DECK_ALBEDO);
  await waitFor(cdp, 'apply enabled after pattern removal + texture', `document.querySelector('#material-apply-btn')?.disabled === false`, 5000);
  const tTexture = Date.now();
  await click(cdp, '#material-apply-btn');
  await waitFor(cdp, 'rev 1 after texture apply', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1'`, 90000);
  const scene1 = await waitForScene('grid_floor textured at rev 1', (data) => data.revision === 1 && data.scene?.materials?.grid_floor?.base_color_texture === DECK_ALBEDO);
  await waitFor(cdp, 'after render loaded (texture)', `${viewportLoaded} && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('after.png')`, 20000);
  await sleep(300);
  const after1 = await fileHash('/files/after.png');
  const before1 = await fileHash('/files/before.png');
  summary.actions.texture_ms = Date.now() - tTexture;
  check('texture apply rev 1 / gen 1, pattern cleared, texture stored', scene1.generation === 1 && scene1.scene.materials.grid_floor.pattern === undefined && scene1.scene.materials.grid_floor.base_color_texture === DECK_ALBEDO, JSON.stringify(scene1.scene.materials.grid_floor));
  check('grid_floor texture render exists and is non-empty', after1.bytes > 200000, JSON.stringify(after1));
  check('texture render visibly differs from before (SHA-256)', before1.sha256 !== after1.sha256, `${before1.sha256.slice(0, 12)} vs ${after1.sha256.slice(0, 12)}`);
  screenshots.textured = await cdp.screenshot('material-e2e-textured.png');

  // Clear telemetry_board.emissive_texture only; base_color texture must remain.
  await click(cdp, '.material-row[data-material-id="telemetry_board"]');
  await waitFor(cdp, 'telemetry_board reselected', `document.querySelector('#material-editor')?.dataset.materialId === 'telemetry_board'`, 10000);
  check('telemetry_board prefilled again', (await cdp.evaluate(`document.querySelector('#material-base-color-texture')?.value`)) === TELEMETRY_PNG && (await cdp.evaluate(`document.querySelector('#material-emissive-texture')?.value`)) === TELEMETRY_PNG);
  await setInput(cdp, '#material-emissive-texture', '');
  await waitFor(cdp, 'apply enabled after clearing emissive map', `document.querySelector('#material-apply-btn')?.disabled === false`, 5000);
  const tEmissive = Date.now();
  await click(cdp, '#material-apply-btn');
  await waitFor(cdp, 'rev 2 after emissive clear', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 2'`, 90000);
  const scene2 = await waitForScene('telemetry_board emissive cleared at rev 2', (data) => data.revision === 2 && data.scene?.materials?.telemetry_board?.emissive_texture === undefined);
  await waitFor(cdp, 'after render loaded (emissive clear)', `${viewportLoaded} && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('after.png')`, 20000);
  await sleep(300);
  const after2 = await fileHash('/files/after.png');
  summary.actions.emissive_ms = Date.now() - tEmissive;
  check('emissive_texture cleared via null; base_color_texture kept', scene2.scene.materials.telemetry_board.base_color_texture === TELEMETRY_PNG && scene2.scene.materials.telemetry_board.emissive_texture === undefined, JSON.stringify(scene2.scene.materials.telemetry_board));
  check('clearing emissive_texture visibly changes the render', after1.sha256 !== after2.sha256, `${after1.sha256.slice(0, 12)} vs ${after2.sha256.slice(0, 12)}`);
  check('emissive clear leaves input empty', (await cdp.evaluate(`document.querySelector('#material-emissive-texture')?.value`)) === '');
  screenshots.emissiveCleared = await cdp.screenshot('material-e2e-emissive-cleared.png');

  // Invalid image path -> E013 rollback, rev stays 2.
  await click(cdp, '.material-row[data-material-id="rod_dark"]');
  await waitFor(cdp, 'rod_dark material editor selected', `document.querySelector('#material-editor')?.dataset.materialId === 'rod_dark'`, 10000);
  await setInput(cdp, '#material-base-color-texture', '../evil.png');
  await waitFor(cdp, 'apply enabled after invalid texture path', `document.querySelector('#material-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#material-apply-btn');
  await waitFor(cdp, 'E013 invalid texture path error visible', `(() => { const el = document.querySelector('#scene-error'); return !!el && !el.hidden && (el.textContent.includes('E013') || el.textContent.includes('rod_dark.base_color_texture')); })()`, 30000);
  const pathErrorText = await cdp.text('#scene-error', 1200);
  check('invalid texture path shows E013 / material field error', pathErrorText.includes('E013') || pathErrorText.includes('rod_dark.base_color_texture'), pathErrorText);
  check('E013 rollback: revision still 2', (await cdp.text('#viewport-rev-chip')) === 'rev 2');
  const afterPathError = await waitForScene('scene still rev 2 after E013', (data) => data.revision === 2 && data.scene?.materials?.rod_dark?.base_color_texture === undefined);
  check('E013 leaves stored rod_dark material untouched', afterPathError.scene.materials.rod_dark.base_color_texture === undefined, JSON.stringify(afterPathError.scene.materials.rod_dark));
  screenshots.error2 = await cdp.screenshot('material-e2e-error-e013.png');

  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error');
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  summary.final = { revision: scene2.revision, generation: scene2.generation, grid_floor: scene2.scene.materials.grid_floor, telemetry_board: scene2.scene.materials.telemetry_board, hashes: { before1, after1, after2 } };
  console.log(`INFO  timings: texture=${summary.actions.texture_ms}ms emissive_clear=${summary.actions.emissive_ms}ms`);
  console.log(`INFO  screenshots: ${Object.values(screenshots).join(' | ')}`);
  console.log(`RESULT material texture E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  material texture E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT material texture E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  fs.writeFileSync(path.join(OUT_DIR, 'material-texture-e2e-result.json'), `${JSON.stringify(summary, null, 2)}\n`);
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
