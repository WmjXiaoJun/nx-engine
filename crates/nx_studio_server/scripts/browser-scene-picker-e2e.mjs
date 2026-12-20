#!/usr/bin/env node
/**
 * browser-scene-picker-e2e.mjs — real-Chrome E2E for P2-9 built-in scene picker.
 *
 * Starts from a fresh nx-studio-server on the default minimal scene:
 *   node crates/nx_studio_server/scripts/browser-scene-picker-e2e.mjs http://127.0.0.1:4191
 *
 * Verifies:
 *   - toolbar 场景… / File → 打开场景… modal lists GET /api/scenes (8 scenes,
 *     Digital Twin Pump Hall first with FLAGSHIP badge); Escape closes it
 *   - opening Digital Twin Pump Hall renders the initial before/after/diff
 *     (~11 s real subprocess), reloads the Studio into the new session:
 *     title Digital Twin Pump Hall, 25 entities, before.png 1440×810, default
 *     selection pump_hall (not the camera), Getting-started card auto-hidden
 *     for the dense flagship, orange selected id text
 *   - Window menu still reopens the Getting-started card on the flagship
 *   - switching to Digital Twin Showcase works too: 14 entities, 640×360,
 *     default selection pump_station
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9340), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4191').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9340);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/scene-picker-e2e');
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
}
async function waitFor(cdp, label, expression, timeoutMs = 20000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {}
    await sleep(150);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(150);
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
  console.log(`== built-in scene picker E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'minimal scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Minimal Scene' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 25000);

  await click(cdp, '#toolbar-scene-btn');
  await waitFor(cdp, 'scene modal with 8 cards', `(() => { const m = document.querySelector('#scene-modal'); return !!(m && !m.hidden && document.querySelectorAll('#scene-list .scene-card').length === 8); })()`, 15000);
  const modal = await cdp.evaluate(`(() => { const cards = Array.from(document.querySelectorAll('#scene-list .scene-card')); const first = cards[0]; return { top: first?.querySelector('.scene-card-badge')?.textContent.trim(), title: first?.querySelector('.scene-card-title')?.textContent.trim(), paths: cards.map((c) => c.dataset.scenePath), flagship: first?.classList.contains('is-current') }; })()`);
  check('scene modal lists 8 built-in scenes, Digital Twin Pump Hall first + FLAGSHIP', modal.top === 'FLAGSHIP' && modal.title === 'Digital Twin Pump Hall' && modal.paths[0] === 'demos/scenes/digital-twin-pump-hall.json' && modal.paths[1] === 'demos/scenes/digital-twin-showcase.json', JSON.stringify(modal));
  screenshots.modal = await cdp.screenshot('scene-picker-modal.png');
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await sleep(150);
  check('Escape closes the scene picker modal', await cdp.evaluate(`document.querySelector('#scene-modal').hidden`));

  await click(cdp, '#toolbar-scene-btn');
  await waitFor(cdp, 'scene modal reopened', `document.querySelectorAll('#scene-list .scene-card').length === 8 && !document.querySelector('#scene-modal').hidden`, 8000);
  const openStarted = Date.now();
  await click(cdp, '#scene-list .scene-card[data-scene-path="demos/scenes/digital-twin-pump-hall.json"]');
  await waitFor(cdp, 'scene modal shows opening state', `document.querySelector('#scene-list .scene-card.is-opening .scene-card-state')?.textContent.includes('正在打开')`, 8000);
  await waitFor(cdp, 'pump hall scene loaded after open', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Digital Twin Pump Hall' && document.querySelector('#scene-body')?.textContent.includes('pump_hall')`, 120000);
  const openMs = Date.now() - openStarted;
  await waitFor(cdp, 'pump hall before.png rendered', `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth === 1440 && img.naturalHeight === 810 && !img.hidden && document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/before.png'); })()`, 60000);
  await waitFor(cdp, 'pump_hall default selected', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'pump_hall'`, 15000);
  const state = await (await fetch(`${BASE}/api/state`)).json();
  check('open-scene reloads into Digital Twin Pump Hall (25 entities, rev 0)', state.scene_summary?.title === 'Digital Twin Pump Hall' && state.scene_summary?.entities === 25 && state.revision === 0 && state.generation === 0, JSON.stringify({ title: state.scene_summary?.title, entities: state.scene_summary?.entities, rev: state.revision, gen: state.generation, ms: openMs }));
  check('digital twin renders a 1440×810 before.png and displays it', true, `open+render ${openMs} ms`);
  check('default selection prefers pump_hall over the camera', await cdp.evaluate(`document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'pump_hall'`));
  check('viewport overlay shows scene title + orange selected pump_hall', await cdp.evaluate(`document.querySelector('#viewport-scene-title')?.textContent.trim() === 'Digital Twin Pump Hall' && document.querySelector('#viewport-selection-label')?.textContent.trim() === 'selected · pump_hall'`));
  check('Getting-started card auto-hidden on dense flagship scene', await cdp.evaluate(`document.querySelector('#start-card').hidden === true`));
  screenshots.pumpHall = await cdp.screenshot('digital-twin-pump-hall-studio.png');

  await click(cdp, '[data-menu="window"]');
  await cdp.evaluate(`(() => { const item = Array.from(document.querySelectorAll('#menu-popover .menu-item')).find((e) => e.textContent.trim().includes('快速上手')); item?.click(); })()`);
  await sleep(200);
  check('Window menu can still show Getting started on the flagship', await cdp.evaluate(`document.querySelector('#start-card').hidden === false`));
  await click(cdp, '#start-card-close');

  // Switch again to the older digital-twin showcase.
  await click(cdp, '#toolbar-scene-btn');
  await waitFor(cdp, 'scene modal on pump hall', `(() => { const cards = Array.from(document.querySelectorAll('#scene-list .scene-card')); return !!(document.querySelector('#scene-modal') && !document.querySelector('#scene-modal').hidden && cards.length === 8 && cards.some((c) => c.classList.contains('is-current') && c.dataset.scenePath === 'demos/scenes/digital-twin-pump-hall.json')); })()`, 10000);
  await click(cdp, '#scene-list .scene-card[data-scene-path="demos/scenes/digital-twin-showcase.json"]');
  await waitFor(cdp, 'old digital twin showcase loaded', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Digital Twin Showcase' && document.querySelector('#scene-body')?.textContent.includes('pump_station')`, 120000);
  await waitFor(cdp, 'showcase 960×540 before.png displayed', `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth === 960 && img.naturalHeight === 540 && !img.hidden && document.querySelector('#viewport-source-label')?.textContent.trim() === 'files/before.png'); })()`, 60000);
  await waitFor(cdp, 'pump_station default selected', `document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'pump_station'`, 15000);
  const state2 = await (await fetch(`${BASE}/api/state`)).json();
  check('switching to Digital Twin Showcase works (14 entities, 960×540, pump_station)', state2.scene_summary?.title === 'Digital Twin Showcase' && state2.scene_summary?.entities === 14 && (await cdp.evaluate(`document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId === 'pump_station'`)) === true, JSON.stringify({ title: state2.scene_summary?.title, entities: state2.scene_summary?.entities, rev: state2.revision }));
  screenshots.showcase = await cdp.screenshot('digital-twin-showcase-studio.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'scene-picker-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, openMs }, null, 2)}\n`);
  console.log(`RESULT SCENE PICKER E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL scene picker E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SCENE PICKER E2E pass=${checks.length - failed} fail=${failed}`);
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
