#!/usr/bin/env node
/**
 * browser-assets-e2e.mjs — real Chrome CDP check of the Studio asset browser
 * against a fresh nx-studio-server (orbit-showcase, mock provider).
 *
 * Verifies:
 *   - the new 资产 tab opens, GET /api/assets renders NX-first cards + count
 *   - a texture thumbnail loads via /api/asset-file
 *   - search narrows to hud_unit_a.png
 *   - applying it to the selected material (base_color_texture) goes through
 *     POST /api/apply and render/After; then UI undo removes the texture
 *   - searching north_booster_hall.glb and applying it to hero_cube writes
 *     entities.hero_cube.model through the same CAS path; undo restores it
 *   - no uncaught JS exceptions / console errors
 *
 * Run: node crates/nx_studio_server/scripts/browser-assets-e2e.mjs http://127.0.0.1:4180
 * Env: CHROME_PATH, CDP_PORT (default 9339), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4180').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9339);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/assets-e2e');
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
  async text(selector, max = 3000) {
    return this.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); return el ? el.textContent.trim().replace(/\\s+/g, ' ').slice(0, ${max}) : null; })()`);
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
    await sleep(120);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(120);
}
async function setInput(cdp, selector, value) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  if (!ok) throw new Error(`input missing: ${selector}`);
  await sleep(120);
}
async function getScene() {
  const response = await fetch(`${BASE}/api/scene`);
  if (!response.ok) return null;
  return response.json();
}
async function waitRevision(cdp, minRevision, label, timeoutMs = 60000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const scene = await getScene();
    if (scene && scene.revision >= minRevision) return scene;
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${label} revision >= ${minRevision}`);
}
async function waitScene(predicate, label, timeoutMs = 60000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const scene = await getScene();
    if (scene && predicate(scene)) return scene;
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${label}`);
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

const screenshots = {};
let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== asset browser E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 20000);

  await click(cdp, '[data-scene-tab="assets"]');
  await waitFor(cdp, 'asset cards', `document.querySelectorAll('#asset-list .asset-card').length >= 20`, 20000);
  const countText = await cdp.text('#asset-count');
  check('asset tab: count line shows NX model/texture totals', /模型\s*\d+/.test(countText) && /贴图\s*\d+/.test(countText), countText);
  const totalCards = await cdp.evaluate(`document.querySelectorAll('#asset-list .asset-card').length`);
  check('asset tab: NX-only default lists about 30 assets', totalCards >= 24 && totalCards <= 40, `cards=${totalCards}`);
  const firstPath = await cdp.evaluate(`document.querySelector('#asset-list .asset-card')?.dataset.assetPath`);
  check('asset tab: NX assets sorted first (north_booster_hall.glb)', firstPath === 'assets/models/nx/facility/north_booster_hall.glb', firstPath);
  check('asset tab: model card has nodes/meshes metadata', (await cdp.text('#asset-list .asset-card')).includes('592 nodes'), await cdp.text('#asset-list .asset-card'));

  // Lazy thumbnails: scroll the first texture into view and wait for decode.
  await cdp.evaluate(`(() => { const img = document.querySelector('#asset-list img.asset-thumb'); if (img) img.scrollIntoView({block:'center'}); return true; })()`);
  await sleep(1500);
  await waitFor(cdp, 'texture thumbnail decoded', `(() => { const img = document.querySelector('#asset-list img.asset-thumb'); return !!(img && img.complete && img.naturalWidth > 0); })()`, 20000);
  check('asset tab: texture thumbnail loaded through /api/asset-file', true);
  screenshots.assets = await cdp.screenshot('assets-tab.png');

  // 1) Texture -> selected material base_color_texture.
  await setInput(cdp, '#asset-search', 'hud_unit_a');
  await waitFor(cdp, 'filtered texture', `document.querySelectorAll('#asset-list .asset-card').length === 1 && document.querySelector('#asset-list .asset-card')?.dataset.assetPath === 'assets/textures/nx/facility/hud_unit_a.png'`, 8000);
  check('search filters to hud_unit_a.png', true);
  const applyLabel = await cdp.text('#asset-list .asset-apply-btn');
  const materialId = applyLabel.replace(/^应用到\s*/, '').trim();
  check('texture action names current selected material', materialId.length > 0 && !materialId.includes('未选材质'), applyLabel);
  await click(cdp, '#asset-list .asset-apply-btn');
  let scene = await waitRevision(cdp, 1, 'texture apply');
  check('texture apply writes materials.<id>.base_color_texture', scene.scene.materials?.[materialId]?.base_color_texture === 'assets/textures/nx/facility/hud_unit_a.png', JSON.stringify(scene.scene.materials?.[materialId] ?? {}).slice(0, 240));
  await waitFor(cdp, 'after.png after texture apply', `document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/after.png'`, 30000);
  await waitFor(cdp, 'idle after texture apply', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
  await waitFor(cdp, 'undo enabled after texture apply', `document.querySelector('#undo-btn')?.disabled === false`, 10000);
  screenshots.assetsApplied = await cdp.screenshot('assets-texture-applied.png');
  await click(cdp, '#undo-btn');
  scene = await waitScene((value) => value.revision === 0 && value.scene.materials?.[materialId]?.base_color_texture === undefined, 'texture undo');
  check('undo clears base_color_texture', scene.scene.materials?.[materialId]?.base_color_texture === undefined, JSON.stringify(scene.scene.materials?.[materialId] ?? {}).slice(0, 160));
  await waitFor(cdp, 'undo button disabled again', `document.querySelector('#undo-btn')?.disabled === true`, 15000);
  await waitFor(cdp, 'idle after texture undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);

  // 2) Model -> selected entity hero_cube.
  await waitFor(cdp, 'assets tab restored after undo', `document.querySelector('#scene-tab-assets') !== null`, 10000);
  await setInput(cdp, '#asset-search', 'north_booster_hall');
  await waitFor(cdp, 'filtered model', `document.querySelectorAll('#asset-list .asset-card').length === 1 && document.querySelector('#asset-list .asset-card')?.dataset.assetKind === 'model'`, 8000);
  const modelLabel = await cdp.text('#asset-list .asset-apply-btn');
  check('model action names selected entity', modelLabel.includes('hero_cube'), modelLabel);
  await click(cdp, '#asset-list .asset-apply-btn');
  scene = await waitScene((value) => value.scene.entities?.hero_cube?.model?.path === 'assets/models/nx/facility/north_booster_hall.glb', 'model apply', 90000);
  check('model apply writes entities.hero_cube.model.path', scene.scene.entities?.hero_cube?.model?.path === 'assets/models/nx/facility/north_booster_hall.glb', JSON.stringify(scene.scene.entities?.hero_cube?.model ?? {}));
  await waitFor(cdp, 'after.png after model apply', `document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/after.png'`, 60000);
  await waitFor(cdp, 'idle after model apply', `document.querySelector('#scene-lock-note')?.hidden === true`, 60000);
  await waitFor(cdp, 'undo enabled after model apply', `document.querySelector('#undo-btn')?.disabled === false`, 10000);
  await click(cdp, '#undo-btn');
  scene = await waitScene((value) => value.revision === 0 && value.scene.entities?.hero_cube?.model === undefined, 'model undo');
  check('undo removes hero_cube model field', scene.scene.entities?.hero_cube?.model === undefined, JSON.stringify(scene.scene.entities?.hero_cube?.model ?? {}));
  await waitFor(cdp, 'idle after model undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);

  // 3) P2-5 fixed-step simulation bar (orbit scene has runtime/motion).
  await waitFor(cdp, 'sim bar visible', `(() => { const bar = document.querySelector('#sim-bar'); return !!(bar && !bar.hidden && (document.querySelector('#sim-info')?.textContent || '').includes('60 Hz')); })()`, 15000);
  check('fixed-step sim bar shows 60 Hz clock and channels', (await cdp.text('#sim-info')).includes('60 Hz'), await cdp.text('#sim-info'));
  await click(cdp, '#sim-step-btn');
  await waitFor(cdp, 'sim step one tick', `(() => { const t = document.querySelector('#sim-info')?.textContent || ''; const m = t.match(/tick (\\d+)/); return t.includes('PAUSE') && m && Number(m[1]) === 1 && t.includes('scanner_ring') === false; })()`, 5000);
  check('SIM +1 tick advances the clock to tick 1', (await cdp.text('#sim-info')).includes('tick 1'), await cdp.text('#sim-info'));
  await click(cdp, '#sim-play-btn');
  await waitFor(cdp, 'sim plays on wall time', `(() => { const t = document.querySelector('#sim-info')?.textContent || ''; const m = t.match(/tick (\\d+)/); return t.includes('PLAY') && m && Number(m[1]) >= 2; })()`, 8000);
  await click(cdp, '#sim-pause-btn');
  await waitFor(cdp, 'sim paused', `(document.querySelector('#sim-info')?.textContent || '').includes('PAUSE')`, 5000);
  check('SIM play advances whole ticks and pause stops', true);
  await click(cdp, '#sim-reset-btn');
  await waitFor(cdp, 'sim reset', `(document.querySelector('#sim-info')?.textContent || '').includes('tick 0')`, 5000);
  check('SIM reset returns tick 0', (await cdp.text('#sim-info')).includes('tick 0'));
  screenshots.sim = await cdp.screenshot('sim-bar.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'assets-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, finalRevision: scene.revision }, null, 2)}\n`);
  console.log(`RESULT ASSETS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL assets E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ASSETS E2E pass=${checks.length - failed} fail=${failed}`);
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
