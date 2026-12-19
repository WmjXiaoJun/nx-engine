#!/usr/bin/env node
/**
 * browser-animation-e2e.mjs - headless-Chrome E2E for RFC-0008 property
 * animation in the NX Studio frontend, against a FRESH real backend running
 * `demos/scenes/animation-showcase.json`.
 *
 * Flow:
 *   load -> animator editor shows bounce/speed 1/loop + runtime scrub 0..23
 *   scrub 12 before bake -> one bake, paused on frame-012.png
 *   play / pause -> speed 2 -> apply (rev 1) -> preview dirty
 *   scrub 10 while dirty -> one re-bake, paused on frame-010.png
 *   remove animator -> apply (rev 2), runtime block keeps preview available
 *
 * Run against a fresh server, for example:
 *   cd engine
 *   .\target\debug\nx-studio-server.exe --port 4190 --fresh \
 *     --scene demos/scenes/animation-showcase.json \
 *     --out-dir out/studio/verify/animation-e2e-out \
 *     --state-file out/studio/verify/animation-e2e-state.json
 *   node crates/nx_studio_server/scripts/browser-animation-e2e.mjs http://127.0.0.1:4190
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9335),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4190').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9335);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-animation-profile');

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
  console.log(`== browser animation E2E @ ${BASE} (Chrome ${CHROME})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');

  await waitFor(cdp, 'connected', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 30000);
  await waitFor(
    cdp,
    'animation scene loaded',
    `document.querySelector('#scene-body')?.textContent.includes('Bouncing Cube')`,
    30000,
  );
  await waitFor(
    cdp,
    'runtime descriptor + scrub slider',
    `!document.querySelector('#runtime-bar').hidden && document.querySelector('#runtime-scrub')?.max === '23'`,
    30000,
  );
  await waitFor(cdp, 'animator editor loaded', `document.querySelector('#entity-animator-section') !== null`, 10000);

  check('connected at revision 0', (await cdp.text('#conn-label')) === '服务在线' && (await cdp.text('#viewport-rev-chip')) === 'rev 0');
  check(
    'animator editor: clip=bounce, speed=1, loop=true',
    (await cdp.evaluate(`document.querySelector('#animator-clip')?.value`)) === 'bounce' &&
      (await cdp.evaluate(`Number(document.querySelector('#animator-speed')?.value)`)) === 1 &&
      (await cdp.evaluate(`document.querySelector('#animator-loop')?.checked`)) === true,
  );
  check(
    'runtime bar exposes a 24-frame scrub slider (0..23) and initial frame 0 label',
      (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.max`)) === '23' &&
      (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.value`)) === '0' &&
      (await cdp.text('#runtime-info')).includes('frame 0 / 24') &&
      (await cdp.text('#runtime-scrub-label')).includes('frame 0 / 24'),
    await cdp.text('#runtime-info'),
  );
  check(
    'scrub slider enabled before first bake (dirty preview)',
    (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.disabled`)) === false,
  );

  // Scrub to frame 12 before any bake: it must bake once and land paused on
  // the requested frame, not reset to frame 0.
  const tScrub1 = Date.now();
  await setRange(cdp, '#runtime-scrub', 12);
  await waitFor(
    cdp,
    'scrub bake shows frame-012.png',
    `document.querySelector('#app')?.getAttribute('data-runtime-view') === 'true' && document.querySelector('#app')?.getAttribute('data-playing') === 'false' && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('frame-012.png') && (() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden); })()`,
    45000,
  );
  await waitFor(
    cdp,
    'frame 12 runtime info',
    `document.querySelector('#runtime-info')?.textContent.includes('frame 12 / 24') && document.querySelector('#runtime-scrub')?.value === '12'`,
    5000,
  );
  summary.actions.scrub_bake_ms = Date.now() - tScrub1;
  const rtAfterScrub = await fetchJson('/api/runtime');
  check(
    'dirty -> scrub bake: 24 fresh frames, paused at frame 12 with time 1.00 s',
    rtAfterScrub.json?.available === true &&
      rtAfterScrub.json?.dirty === false &&
      rtAfterScrub.json?.frames?.length === 24 &&
      rtAfterScrub.json.frames[12].endsWith('frame-012.png') &&
      (await cdp.text('#runtime-info')).includes('frame 12 / 24 · t 1.00 s'),
    JSON.stringify({ dirty: rtAfterScrub.json?.dirty, frames: rtAfterScrub.json?.frames?.length, info: await cdp.text('#runtime-info') }),
  );
  screenshots.scrub = await cdp.screenshot('animation-e2e-scrub.png');

  // Play / pause still works with the scrubbed state.
  await click(cdp, '#play-btn');
  await waitFor(cdp, 'runtime playing', `document.querySelector('#app')?.getAttribute('data-playing') === 'true'`, 5000);
  await sleep(350);
  await click(cdp, '#play-btn');
  await waitFor(cdp, 'runtime paused', `document.querySelector('#app')?.getAttribute('data-playing') === 'false'`, 5000);
  check('play / pause after scrub stays in runtime view', (await cdp.evaluate(`document.querySelector('#app')?.getAttribute('data-runtime-view')`)) === 'true');

  // Change animator.speed to 2 and apply: one whole-object set op, rev 1,
  // preview becomes dirty; scrub 10 on the dirty preview must re-bake once.
  await setInput(cdp, '#animator-speed', '2');
  await waitFor(cdp, 'animator apply enabled', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'revision 1 after animator speed edit', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1'`, 30000);
  const scene1 = await waitForScene(
    'animator speed=2 at revision 1',
    (data) => data.revision === 1 && data.scene?.entities?.hero_cube?.animator?.speed === 2,
  );
  await waitFor(
    cdp,
    'runtime dirty after apply leaves runtime view',
    `document.querySelector('#app')?.getAttribute('data-runtime-view') === 'false' && document.querySelector('#runtime-scrub')?.max === '23'`,
    15000,
  );
  const rtDirty = await fetchJson('/api/runtime');
  check(
    'speed 2 applied (rev 1 / gen 1) as whole animator {clip:bounce,speed:2,loop:true}',
    scene1.generation === 1 &&
      scene1.scene.entities.hero_cube.animator?.clip === 'bounce' &&
      scene1.scene.entities.hero_cube.animator?.speed === 2 &&
      scene1.scene.entities.hero_cube.animator?.loop === true,
    JSON.stringify(scene1.scene?.entities?.hero_cube?.animator),
  );
  check('apply invalidates the baked runtime preview (dirty=true)', rtDirty.json?.available === true && rtDirty.json?.dirty === true, JSON.stringify(rtDirty.json));

  const tScrub2 = Date.now();
  await setRange(cdp, '#runtime-scrub', 10);
  await waitFor(
    cdp,
    'scrub while dirty re-bakes on commit and shows frame 10',
    `document.querySelector('#app')?.getAttribute('data-runtime-view') === 'true' && document.querySelector('#app')?.getAttribute('data-playing') === 'false' && document.querySelector('#viewport-source-label')?.textContent.trim().endsWith('frame-010.png') && (() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden); })()`,
    45000,
  );
  await waitFor(cdp, 'frame 10 runtime info', `document.querySelector('#runtime-info')?.textContent.includes('frame 10 / 24')`, 5000);
  summary.actions.scrub_rebake_ms = Date.now() - tScrub2;
  const rtAfterReBake = await fetchJson('/api/runtime');
  check(
    'dirty -> scrub 10: re-baked, paused at frame 10 (not frame 0)',
    rtAfterReBake.json?.available === true &&
      rtAfterReBake.json?.dirty === false &&
      rtAfterReBake.json?.frames?.length === 24 &&
      rtAfterReBake.json.frames[10].endsWith('frame-010.png') &&
      (await cdp.text('#runtime-info')).includes('frame 10 / 24'),
    await cdp.text('#runtime-info'),
  );
  await cdp.evaluate(`document.querySelector('#entity-animator-section')?.scrollIntoView({block:'center'})`);
  await sleep(300);
  screenshots.animator = await cdp.screenshot('animation-e2e-animator-speed2.png');

  // Remove the animator (None -> null) and apply. The scene still has its
  // explicit runtime block, so the preview stays available but dirty.
  await setSelect(cdp, '#animator-clip', '');
  await waitFor(cdp, 'animator removal apply enabled', `document.querySelector('#entity-apply-btn')?.disabled === false`, 5000);
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'revision 2 after animator removal', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 2'`, 30000);
  const scene2 = await waitForScene(
    'animator removed at revision 2',
    (data) => data.revision === 2 && data.scene?.entities?.hero_cube?.animator === undefined,
  );
  const rtAfterRemove = await fetchJson('/api/runtime');
  check(
    'animator removed (rev 2 / gen 2): hero_cube.animator absent, clip selection None',
    scene2.generation === 2 &&
      scene2.scene.entities.hero_cube.animator === undefined &&
      (await cdp.evaluate(`document.querySelector('#animator-clip')?.value`)) === '',
  );
  check(
    'after removal runtime block keeps preview available + dirty, 24-frame scrub intact',
    rtAfterRemove.json?.available === true &&
      rtAfterRemove.json?.dirty === true &&
      rtAfterRemove.json?.frame_count === 24 &&
      (await cdp.evaluate(`document.querySelector('#runtime-scrub')?.max`)) === '23',
    JSON.stringify(rtAfterRemove.json),
  );

  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter(
    (event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error',
  );
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));
  summary.final = { revision: scene2.revision, generation: scene2.generation, runtime: rtAfterRemove.json };
  console.log(`INFO  timings: scrub_bake=${summary.actions.scrub_bake_ms}ms scrub_rebake=${summary.actions.scrub_rebake_ms}ms`);
  console.log(`INFO  screenshots: ${Object.values(screenshots).join(' | ')}`);
  console.log(`RESULT animation E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  animation E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT animation E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  fs.writeFileSync(path.join(OUT_DIR, 'animation-e2e-result.json'), `${JSON.stringify(summary, null, 2)}\n`);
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
