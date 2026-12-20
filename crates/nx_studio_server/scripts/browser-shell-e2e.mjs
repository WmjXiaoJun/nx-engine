#!/usr/bin/env node
/**
 * browser-shell-e2e.mjs — real-Chrome E2E for P2-7 Talos-style editor shell.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-shell-e2e.mjs http://127.0.0.1:4193
 *
 * Verifies:
 *   - menubar (文件/编辑/视图/窗口/帮助) + one-row toolbar with centred transport
 *   - Talos reference palette (window #1a1a1a, panel #242424, menu #1c1c1c,
 *     border #383838, accent #2c7fe8, selection orange)
 *   - right column = OUTLINER · DETAILS full height, beside the drawer; drawer
 *     spans only the viewport column; status bar spans the window
 *   - tabs switch drawer panels; statusbar tab buttons; Window menu → Status;
 *     Escape closes menus; start card close/reopen via menu
 *   - toolbar Settings/Assets switch scene tabs; drawer collapse/expand and
 *     pointer-drag resize; pending prompt auto-switches to Review, Reject returns
 *     to Prompt
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9338), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4193').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9338);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/shell-e2e');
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
  async mouseDrag(x1, y1, x2, y2, steps = 8) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x1, y: y1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: x1, y: y1, button: 'left', buttons: 1, clickCount: 1 });
    for (let i = 1; i <= steps; i += 1) {
      const x = x1 + ((x2 - x1) * i) / steps;
      const y = y1 + ((y2 - y1) * i) / steps;
      await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y, button: 'left', buttons: 1 });
      await sleep(25);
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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(120);
}
const rectExpr = (selector) => `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null; const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height, right: r.right, bottom: r.bottom }; })()`;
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
let beforeRects = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== Talos-style editor shell E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'scene ready', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 25000);
  await waitFor(cdp, 'start card visible', `(() => { const c = document.querySelector('#start-card'); return !!(c && !c.hidden); })()`, 10000);
  await sleep(350);
  screenshots.overview = await cdp.screenshot('shell-overview.png');

  // 1) menubar + toolbar structure
  const menus = await cdp.evaluate(`Array.from(document.querySelectorAll('.menu-btn')).map((b) => b.textContent.trim())`);
  check('menubar exposes 文件/编辑/视图/窗口/帮助', JSON.stringify(menus) === JSON.stringify(['文件', '编辑', '视图', '窗口', '帮助']), JSON.stringify(menus));
  const toolbar = await cdp.evaluate(`(() => {
    const bar = document.querySelector('.editor-toolbar');
    const undo = document.querySelector('#undo-btn');
    const play = document.querySelector('#play-btn');
    return { h: bar?.getBoundingClientRect().height ?? 0, undoInBar: !!undo && bar.contains(undo), playInBar: !!play && bar.contains(play), project: document.querySelector('#toolbar-project-name')?.textContent.trim(), mode: document.querySelector('#toolbar-mode')?.textContent.trim() };
  })()`);
  check('one-row toolbar holds Undo/Redo + centred transport + project name', toolbar.h > 20 && toolbar.h <= 42 && toolbar.undoInBar && toolbar.playInBar && toolbar.project === 'Orbit Showcase', JSON.stringify(toolbar));

  // 2) layout geometry (right column full height; drawer only under the viewport)
  beforeRects = await cdp.evaluate(`(() => {
    const r = (s) => { const el = document.querySelector(s); if (!el) return null; const b = el.getBoundingClientRect(); return { x: b.x, y: b.y, width: b.width, height: b.height, right: b.right, bottom: b.bottom }; };
    return { viewport: r('.zone-viewport'), drawer: r('#drawer'), right: r('.right-column'), status: r('.statusbar'), stage: r('#viewport-stage'), toolbar: r('.editor-toolbar') };
  })()`);
  const g = beforeRects;
  check('right column sits beside viewport and runs full height to statusbar', !!g.right && g.right.x >= g.viewport.right - 2 && g.right.bottom >= g.drawer.bottom - 2 && g.right.bottom <= g.status.y + 2, JSON.stringify(g));
  check('drawer spans only the viewport column (not under right column)', g.drawer.x <= g.viewport.x + 1 && g.drawer.right <= g.right.x + 1 && g.drawer.y >= g.viewport.bottom - 2 && g.drawer.bottom <= g.status.y + 1, JSON.stringify({ viewport: g.viewport, drawer: g.drawer, right: g.right, status: g.status }));
  check('status bar spans the window width', g.status.x <= 2 && g.status.right >= 1420, JSON.stringify(g.status));
  check('viewport is the widest area and right column ~336 px', g.viewport.width > g.right.width * 2 && Math.abs(g.right.width - 336) <= 6, JSON.stringify({ viewportW: g.viewport.width, rightW: g.right.width }));

  // 3) Talos reference theme values (computed)
  const theme = await cdp.evaluate(`(() => {
    const cs = (s, p) => { const el = document.querySelector(s); return el ? getComputedStyle(el)[p] : null; };
    return { appBg: cs('.app', 'backgroundColor'), menubarBg: cs('.topbar.menubar', 'backgroundColor'), menubarBorder: cs('.topbar.menubar', 'borderBottomColor'), panelBg: cs('.zone-viewport', 'backgroundColor'), toolbarBg: cs('.editor-toolbar', 'backgroundColor'), accent: cs('.scene-tabs button[aria-selected="true"]', 'backgroundColor'), text: cs('.app', 'color'), bodyFont: cs('body', 'fontSize') };
  })()`);
  check('theme: window #1a1a1a / panel #242424 / menu #1c1c1c / border #383838', theme.appBg === 'rgb(26, 26, 26)' && theme.panelBg === 'rgb(36, 36, 36)' && theme.menubarBg === 'rgb(28, 28, 28)' && theme.menubarBorder === 'rgb(56, 56, 56)', JSON.stringify(theme));
  check('theme: blue accent #2c7fe8 + #dcdcdc text + 12.5px body', theme.accent === 'rgb(44, 127, 232)' && theme.text === 'rgb(220, 220, 220)' && theme.bodyFont === '12.5px', JSON.stringify(theme));

  // 4) right column = OUTLINER · DETAILS (entities split), tabs 4, selected row
  const right = await cdp.evaluate(`(() => ({
    eyebrow: document.querySelector('.scene-panel .eyebrow')?.textContent.trim(),
    strips: Array.from(document.querySelectorAll('.outliner-strip .panel-strip-title, .details-strip .panel-strip-title')).map((e) => e.textContent.trim()),
    tabs: Array.from(document.querySelectorAll('#scene-panel [role=tab]')).map((b) => b.textContent.trim()),
    selected: document.querySelector('#entity-list .entity-row.is-selected')?.dataset.entityId,
    inRight: !!document.querySelector('.right-column')?.contains(document.querySelector('#entity-list')),
  }))()`);
  check('right column = OUTLINER · DETAILS with 4 tabs and selected entity', right.inRight && right.strips.join(',') === 'OUTLINER,DETAILS' && right.tabs.join(',') === '实体,材质,设置,资产' && right.selected === 'hero_cube', JSON.stringify(right));

  // 5) viewport overlay: scene title + orange selected id
  const overlay = await cdp.evaluate(`(() => { const el = document.querySelector('#viewport-selection-label'); return { title: document.querySelector('#viewport-scene-title')?.textContent.trim(), selected: el?.textContent.trim(), hidden: el?.hidden, color: el ? getComputedStyle(el).color : null }; })()`);
  check('viewport top-left names scene + orange selected id', overlay.title === 'Orbit Showcase' && overlay.selected === 'selected · hero_cube' && overlay.hidden === false && overlay.color === 'rgb(240, 160, 48)', JSON.stringify(overlay));

  // 6) drawer tabs + statusbar tab buttons
  await click(cdp, '.drawer-tabs [data-drawer-tab="review"]');
  const reviewTab = await cdp.evaluate(`(() => ({ visible: !document.querySelector('[data-drawer-panel="review"]').hidden, promptHidden: document.querySelector('[data-drawer-panel="prompt"]').hidden, tab: document.querySelector('#drawer').dataset.tab }))()`);
  check('drawer tab click switches to Review and hides Prompt', reviewTab.visible && reviewTab.promptHidden && reviewTab.tab === 'review', JSON.stringify(reviewTab));
  await click(cdp, '.statusbar [data-drawer-tab="status"]');
  const statusTab = await cdp.evaluate(`(() => ({ visible: !document.querySelector('[data-drawer-panel="status"]').hidden, tab: document.querySelector('#drawer').dataset.tab }))()`);
  check('statusbar 状态 button opens the Status drawer panel', statusTab.visible && statusTab.tab === 'status', JSON.stringify(statusTab));
  screenshots.status = await cdp.screenshot('shell-status.png');
  await click(cdp, '.drawer-tabs [data-drawer-tab="prompt"]');

  // 7) menus: Window → 状态; Escape closes menus
  await click(cdp, '[data-menu="window"]');
  const menuOpen = await cdp.evaluate(`(() => ({ open: !document.querySelector('#menu-popover').hidden, items: Array.from(document.querySelectorAll('#menu-popover .menu-item')).map((e) => e.textContent.trim()) }))()`);
  check('Window menu opens with drawer/start-card actions', menuOpen.open && menuOpen.items.some((t) => t.includes('状态')) && menuOpen.items.some((t) => t.includes('快速上手')), JSON.stringify(menuOpen));
  await cdp.evaluate(`(() => { const item = Array.from(document.querySelectorAll('#menu-popover .menu-item')).find((e) => e.textContent.trim().startsWith('状态')); item?.click(); })()`);
  await sleep(120);
  const menuStatus = await cdp.evaluate(`(() => ({ open: !document.querySelector('#menu-popover').hidden, tab: document.querySelector('#drawer').dataset.tab, visible: !document.querySelector('[data-drawer-panel="status"]').hidden }))()`);
  check('Window → 状态 switches drawer to Status and closes menu', !menuStatus.open && menuStatus.tab === 'status' && menuStatus.visible, JSON.stringify(menuStatus));
  await click(cdp, '[data-menu="file"]');
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
  await sleep(100);
  check('Escape closes an open menubar menu', await cdp.evaluate(`document.querySelector('#menu-popover').hidden`));

  // 8) start card close + reopen through Window menu
  await click(cdp, '#start-card-close');
  check('Getting started card closes', await cdp.evaluate(`document.querySelector('#start-card').hidden`));
  await click(cdp, '[data-menu="window"]');
  await cdp.evaluate(`(() => { const item = Array.from(document.querySelectorAll('#menu-popover .menu-item')).find((e) => e.textContent.trim().includes('快速上手')); item?.click(); })()`);
  await sleep(100);
  check('Window menu reopens the Getting started card', await cdp.evaluate(`!document.querySelector('#start-card').hidden`));
  await click(cdp, '#start-card-close');

  // 9) toolbar settings/assets buttons switch Details tabs
  await click(cdp, '#toolbar-settings-btn');
  await sleep(120);
  const settingsTab = await cdp.evaluate(`document.querySelector('.scene-tabs [data-scene-tab="settings"]')?.getAttribute('aria-selected')`);
  await click(cdp, '#toolbar-assets-btn');
  await waitFor(cdp, 'assets tab ready', `document.querySelector('.scene-tabs [data-scene-tab="assets"]')?.getAttribute('aria-selected') === 'true'`, 10000);
  const assetsTab = await cdp.evaluate(`document.querySelector('.scene-tabs [data-scene-tab="assets"]')?.getAttribute('aria-selected')`);
  check('toolbar Settings → Details Settings; Assets → Details Assets', settingsTab === 'true' && assetsTab === 'true', JSON.stringify({ settingsTab, assetsTab }));
  screenshots.assets = await cdp.screenshot('shell-assets.png');
  await click(cdp, '.scene-tabs [data-scene-tab="entities"]');
  await sleep(200);

  // 10) drawer collapse / expand and pointer-drag resize
  const drawerH0 = (await cdp.evaluate(rectExpr('#drawer'))).height;
  await click(cdp, '#drawer-toggle');
  const collapsed = await cdp.evaluate(`(() => { const d = document.querySelector('#drawer'); return { h: d.getBoundingClientRect().height, bodyHidden: document.querySelector('.drawer-body').offsetParent === null, expanded: document.querySelector('#drawer-toggle').getAttribute('aria-expanded') }; })()`);
  check('drawer collapse hides body and shrinks to its bar', collapsed.h < 60 && collapsed.bodyHidden && collapsed.expanded === 'false', JSON.stringify(collapsed));
  await click(cdp, '#drawer-toggle');
  await waitFor(cdp, 'drawer expanded again', `document.querySelector('#drawer-toggle').getAttribute('aria-expanded') === 'true'`, 5000);
  const drawerH1 = (await cdp.evaluate(rectExpr('#drawer'))).height;
  check('drawer expands back to its previous height', Math.abs(drawerH1 - drawerH0) <= 3, JSON.stringify({ drawerH0, drawerH1 }));
  const resizer = await cdp.evaluate(rectExpr('#drawer-resizer'));
  const rx = resizer.x + resizer.width / 2;
  const ry = resizer.y + resizer.height / 2;
  await cdp.mouseDrag(rx, ry, rx, ry - 45, 8);
  await sleep(250);
  const drawerH2 = (await cdp.evaluate(rectExpr('#drawer'))).height;
  check('dragging the drawer splitter grows the drawer', drawerH2 >= drawerH1 + 20, JSON.stringify({ drawerH1, drawerH2 }));

  // 11) pending prompt auto-switches the drawer to Review; Reject returns to Prompt
  await click(cdp, '.drawer-tabs [data-drawer-tab="prompt"]');
  await cdp.evaluate(`(() => { const el = document.querySelector('#prompt-input'); el.value = 'shell e2e: warm the key light'; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await waitFor(cdp, 'send enabled', `document.querySelector('#send-btn')?.disabled === false`, 5000);
  await click(cdp, '#send-btn');
  await waitFor(cdp, 'pending review visible', `document.querySelector('#review-status-chip')?.textContent.trim() === '待审核' && document.querySelector('#drawer').dataset.tab === 'review' && !document.querySelector('[data-drawer-panel="review"]').hidden`, 30000);
  check('pending prompt auto-switches Drawer to visible Review tab', await cdp.evaluate(`document.querySelector('#drawer').dataset.tab === 'review' && !document.querySelector('[data-drawer-panel="review"]').hidden && document.querySelector('[data-drawer-panel="prompt"]').hidden`));
  screenshots.review = await cdp.screenshot('shell-review.png');
  await click(cdp, '#reject-btn');
  await waitFor(cdp, 'review rejected back to prompt', `document.querySelector('#drawer').dataset.tab === 'prompt' && !document.querySelector('[data-drawer-panel="prompt"]').hidden && document.querySelector('#accept-btn').disabled`, 10000);
  check('Reject returns the drawer to Prompt and clears pending', await cdp.evaluate(`document.querySelector('#drawer').dataset.tab === 'prompt' && !document.querySelector('[data-drawer-panel="prompt"]').hidden && document.querySelector('#review-status-chip').textContent.trim() !== '待审核'`));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'shell-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots, beforeRects }, null, 2)}\n`);
  console.log(`RESULT SHELL E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL shell E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SHELL E2E pass=${checks.length - failed} fail=${failed}`);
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
