#!/usr/bin/env node
/**
 * browser-viewport-layout-e2e.mjs — real-Chrome E2E for P2-37:
 * large-viewport layout. Default: bottom drawer collapsed (tab bar visible,
 * click a tab to expand) so the 3D stage grows from ~443×249 to ~908×511 at
 * 1440×900. New 铺满 (`#viewport-maximize-btn`) mode hides the right column +
 * drawer and overlays the control bars on the stage, so the 16:9 render fills
 * most of the window (~1200×677); it is persisted in localStorage and restored
 * after reload. Verifies drawer expand/collapse, geometry/aspect, max-mode
 * interaction (X drag + undo), and preference persistence.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-viewport-layout-e2e.mjs http://127.0.0.1:4159
 *
 * Env: CHROME_PATH, CDP_PORT (default 9371), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4159').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9371);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/viewport-layout-e2e');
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
  await sleep(170);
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
async function geom(cdp) {
  return cdp.evaluate(`(() => {
    const r = (s) => { const el = document.querySelector(s); if (!el) return null; const b = el.getBoundingClientRect(); return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) }; };
    const btn = document.querySelector('#viewport-maximize-btn');
    const cs = (s) => { const el = document.querySelector(s); return el ? getComputedStyle(el).display : null; };
    return {
      inner: { w: innerWidth, h: innerHeight },
      appMax: document.querySelector('#app')?.dataset.viewportMax ?? '',
      drawer: r('#drawer'), drawerDisplay: cs('#drawer'), drawerClass: document.querySelector('#drawer')?.className ?? '',
      expanded: document.querySelector('#drawer-toggle')?.getAttribute('aria-expanded') ?? '',
      drawerBodyVisible: document.querySelector('.drawer-body')?.offsetParent !== null,
      zone: r('.zone-viewport'), stage: r('#viewport-stage'), interact: r('#viewport-interact'), image: r('#viewport-image'),
      right: r('.right-column'), rightDisplay: cs('.right-column'),
      maxBtn: { text: btn?.textContent.trim() ?? '', pressed: btn?.getAttribute('aria-pressed') ?? '', cls: btn?.className ?? '' },
      startCardHidden: document.querySelector('#start-card')?.hidden ?? null,
      logsVisible: !document.querySelector('[data-drawer-panel="logs"]')?.hidden,
      tab: document.querySelector('#drawer')?.dataset.tab ?? '',
      prefs: { drawer: localStorage.getItem('nx.studio.layout.drawer-collapsed.v1'), max: localStorage.getItem('nx.studio.layout.viewport-max.v1') },
    };
  })()`);
}
function aspectOk(g) {
  return !!g.interact && g.interact.h > 0 && Math.abs(g.interact.w / g.interact.h - 16 / 9) < 0.035;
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
  console.log(`== viewport layout E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(600);
  const base = await readScene();
  const originalX = base.scene.entities.hero_cube.transform.translation[0];

  // ── default large layout: drawer collapsed, stage/image large ────────────
  const g0 = await geom(cdp);
  check('default layout: bottom drawer starts collapsed (tab bar visible, body hidden, 抽屉 26px), right column stays 336px', g0.expanded === 'false' && g0.drawerClass.includes('is-collapsed') && g0.drawerBodyVisible === false && g0.drawer.h < 60 && Math.abs(g0.right.w - 336) <= 8 && g0.rightDisplay !== 'none', JSON.stringify({ drawer: g0.drawer, right: g0.right, expanded: g0.expanded }));
  check('default 3D stage is now large: zone ≥640px high, stage ≥480px high & ≥1000px wide (was stage 249px high)', g0.zone.h >= 640 && g0.stage.h >= 480 && g0.stage.w >= 1000, JSON.stringify({ zone: g0.zone, stage: g0.stage }));
  check('default rendered 16:9 viewport (interact) is large: ≥850×480 and aspect ≈16:9 (was 443×249)', g0.interact.w >= 850 && g0.interact.h >= 480 && aspectOk(g0) && g0.interact.w * g0.interact.h > 400000, JSON.stringify(g0.interact));
  check('铺满 button is present in the viewport header (idle 铺满, aria-pressed false); start card still available in standard layout', g0.maxBtn.text.includes('铺满') && g0.maxBtn.pressed === 'false' && g0.startCardHidden === false, JSON.stringify(g0.maxBtn));
  screenshots.large = await cdp.screenshot('viewport-default-large.png');

  // ── drawer tab expands (logs) and shrinks the stage; toggle restores ──────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="logs"]');
  await waitFor(cdp, 'drawer expands on tab click', `document.querySelector('#drawer-toggle')?.getAttribute('aria-expanded') === 'true' && document.querySelector('.drawer-body')?.offsetParent !== null && document.querySelector('#drawer')?.dataset.tab === 'logs'`, 8000);
  await sleep(300);
  const g1 = await geom(cdp);
  check('clicking a drawer tab expands the drawer (logs panel visible, height ≥120) and shrinks the stage accordingly', g1.expanded === 'true' && g1.drawerBodyVisible && g1.logsVisible && g1.drawer.h >= 120 && g1.stage.h < g0.stage.h - 60, JSON.stringify({ drawer: g1.drawer, stage: g1.stage, logsVisible: g1.logsVisible }));
  await click(cdp, '#drawer-toggle');
  await waitFor(cdp, 'drawer collapses again', `document.querySelector('#drawer-toggle')?.getAttribute('aria-expanded') === 'false' && document.querySelector('.drawer-body')?.offsetParent === null`, 6000);
  await sleep(300);
  const g2 = await geom(cdp);
  check('collapsing the drawer restores the large stage (height within 4px of default) and keeps the tab bar', Math.abs(g2.stage.h - g0.stage.h) <= 4 && g2.drawer.h < 60 && g2.expanded === 'false', JSON.stringify({ stage0: g0.stage.h, stage2: g2.stage.h, drawer: g2.drawer }));

  // ── 铺满 mode: hide right column + drawer, overlay bars, image fills window ─
  await click(cdp, '#viewport-maximize-btn');
  await waitFor(cdp, '铺满 mode active', `document.querySelector('#app')?.dataset.viewportMax === 'true' && document.querySelector('#viewport-maximize-btn')?.getAttribute('aria-pressed') === 'true'`, 6000);
  await sleep(450);
  const g3 = await geom(cdp);
  check('铺满 hides right column + drawer (display none) and gives the viewport the full window width)', g3.rightDisplay === 'none' && g3.drawerDisplay === 'none' && g3.zone.w >= 1380 && g3.stage.w >= 1380 && g3.maxBtn.text.includes('还原'), JSON.stringify({ rightDisplay: g3.rightDisplay, drawerDisplay: g3.drawerDisplay, zone: g3.zone, stage: g3.stage, btn: g3.maxBtn }));
  check('铺满 3D image fills the window: interact ≥1050×600, aspect ≈16:9, area > 700000 (vs default ~908×511)', g3.interact.w >= 1050 && g3.interact.h >= 600 && aspectOk(g3) && g3.interact.w * g3.interact.h > 700000 && g3.stage.h >= 620, JSON.stringify(g3.interact));
  check('铺满 hides the getting-started card; control bars are overlaid (absolute) instead of consuming stage height', g3.startCardHidden === true && await cdp.evaluate(`getComputedStyle(document.querySelector('.viewport-controls')).position === 'absolute' && getComputedStyle(document.querySelector('#runtime-bar')).position === 'absolute'`), JSON.stringify({ startCardHidden: g3.startCardHidden }));
  screenshots.max = await cdp.screenshot('viewport-maximized.png');

  // ── interaction still works in 铺满: X drag + undo ────────────────────────
  await sleep(250);
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalX) > 0.05, '铺满 X drag apply', 60000);
  await waitIdle(cdp);
  check('X-axis drag works in 铺满 mode: scene revision 1 and hero_cube moved', moved.revision === 1 && Math.abs(moved.scene.entities.hero_cube.transform.translation[0] - originalX) > 0.05);
  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalX) < 1e-6, '铺满 undo', 60000);
  await waitIdle(cdp);
  check('undo in 铺满 restores the original transform and rev 0', undone.revision === 0 && Math.abs(undone.scene.entities.hero_cube.transform.translation[0] - originalX) < 1e-6);

  // ── restore standard layout ──────────────────────────────────────────────
  await click(cdp, '#viewport-maximize-btn');
  await waitFor(cdp, 'restored standard layout', `document.querySelector('#app')?.dataset.viewportMax === 'false' && document.querySelector('#viewport-maximize-btn')?.getAttribute('aria-pressed') === 'false'`, 6000);
  await sleep(400);
  const g4 = await geom(cdp);
  check('还原 restores right column (336px) + collapsed drawer tab bar and the default-large stage footprint', g4.rightDisplay !== 'none' && Math.abs(g4.right.w - 336) <= 8 && g4.drawerDisplay !== 'none' && g4.expanded === 'false' && Math.abs(g4.zone.w - g0.zone.w) <= 3 && Math.abs(g4.stage.h - g0.stage.h) <= 4, JSON.stringify({ right: g4.right, zone: g4.zone, stage: g4.stage, expanded: g4.expanded }));

  // ── 铺满 preference persists across reload ───────────────────────────────
  await click(cdp, '#viewport-maximize-btn');
  await waitFor(cdp, '铺满 active before reload', `document.querySelector('#app')?.dataset.viewportMax === 'true'`, 6000);
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded in 铺满 mode', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#app')?.dataset.viewportMax === 'true' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await sleep(450);
  const g5 = await geom(cdp);
  check('after reload, 铺满 preference persists (dataset true, right hidden, large stage ≥620px, button 还原, pref max=1)', g5.rightDisplay === 'none' && g5.stage.h >= 620 && g5.maxBtn.pressed === 'true' && g5.maxBtn.text.includes('还原') && g5.prefs.max === '1', JSON.stringify({ rightDisplay: g5.rightDisplay, stage: g5.stage, prefs: g5.prefs }));
  await click(cdp, '#viewport-maximize-btn');
  await waitFor(cdp, 'restored after reload', `document.querySelector('#app')?.dataset.viewportMax === 'false' && document.querySelector('#viewport-toggle') === null && document.querySelector('#drawer-toggle')?.getAttribute('aria-expanded') === 'false'`, 6000);
  const g6 = await geom(cdp);
  check('restoring after reload returns to standard large layout with drawer still collapsed; pref max=0, drawer=1 persisted', g6.rightDisplay !== 'none' && g6.expanded === 'false' && g6.prefs.max === '0' && g6.prefs.drawer === '1' && Math.abs(g6.stage.h - g0.stage.h) <= 6, JSON.stringify({ prefs: g6.prefs, stage: g6.stage }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'viewport-layout-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT VIEWPORT LAYOUT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL viewport layout E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT VIEWPORT LAYOUT E2E pass=${checks.length - failed} fail=${failed}`);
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
