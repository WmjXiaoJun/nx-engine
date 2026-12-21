#!/usr/bin/env node
/**
 * browser-shortcut-expansion-e2e.mjs — real-Chrome E2E for P2-42:
 * remappable keymap expanded from 6 to 11 actions — new single-key shortcuts
 * M 铺满视口, D 复制, Z 撤销, Y 重做, S 保存项目 (Ctrl+Z/Y/D/S still fixed and
 * unchanged). Verifies real keydown behavior (maximize toggle, duplicate + undo
 * + redo + undo, save = project modal on builtin), dynamic start-card mapping,
 * remap to K/U (old keys unbound), reset to defaults, backward-compatible load
 * of old 6-action prefs (custom g/h/j kept, new actions filled from defaults),
 * and the single-row scrollable drawer tab strip (14 tabs no longer wrap to 2
 * rows; active tab scrolled into view).
 *
 * Run against a fresh nx-studio-server (orbit default):
 *   node crates/nx_studio_server/scripts/browser-shortcut-expansion-e2e.mjs http://127.0.0.1:4154
 *
 * Env: CHROME_PATH, CDP_PORT (default 9376), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4154').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9376);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/shortcut-expansion-e2e');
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
async function pressKey(cdp, key, extra = {}) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }, ${JSON.stringify(extra)})))`);
  await sleep(110);
}
async function openPrefs(cdp) {
  await pressKey(cdp, ',', { ctrlKey: true });
  await waitFor(cdp, 'prefs modal open', `document.querySelector('#prefs-modal')?.hidden === false`, 8000);
  await sleep(150);
}
async function closePrefs(cdp) {
  await click(cdp, '#prefs-cancel');
  await waitFor(cdp, 'prefs modal closed', `document.querySelector('#prefs-modal')?.hidden === true`, 5000);
}
async function prefsKeys(cdp) {
  return cdp.evaluate(`Object.fromEntries(Array.from(document.querySelectorAll('#prefs-keymap select')).map((s) => [s.dataset.prefsKey, s.value]))`);
}
async function storedPrefs(cdp) {
  return cdp.evaluate(`JSON.parse(localStorage.getItem('nx.studio.prefs.v1') || 'null')`);
}
async function entityCount() {
  return (await readScene()).scene.entities ? Object.keys((await readScene()).scene.entities).length : 0;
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
  console.log(`== shortcut expansion E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);
  const base = await readScene();
  const baseEntityCount = Object.keys(base.scene.entities).length;

  // ── defaults: 11 remappable actions, old 6 unchanged + 5 new ──────────────
  await openPrefs(cdp);
  const keys0 = await prefsKeys(cdp);
  const selectCount = await cdp.evaluate(`document.querySelectorAll('#prefs-keymap select').length`);
  const labels = await cdp.evaluate(`Array.from(document.querySelectorAll('#prefs-keymap label > span')).map((n) => n.textContent.trim())`);
  check('prefs keymap now has 11 selects; old defaults stay w/e/r/q/x/f; new defaults maximize=m, duplicate=d, undo=z, redo=y, save=s', selectCount === 11 && keys0.move === 'w' && keys0.rotate === 'e' && keys0.scale === 'r' && keys0.select === 'q' && keys0.space === 'x' && keys0.frame === 'f' && keys0.maximize === 'm' && keys0.duplicate === 'd' && keys0.undo === 'z' && keys0.redo === 'y' && keys0.save === 's', JSON.stringify({ selectCount, keys0 }));
  check('new keymap labels visible: 铺满视口 / 复制选中实体 / 撤销 / 重做 / 保存项目', labels.includes('铺满视口') && labels.includes('复制选中实体') && labels.includes('撤销') && labels.includes('重做') && labels.includes('保存项目'), JSON.stringify(labels));
  screenshots.prefs = await cdp.screenshot('shortcut-prefs-11-actions.png');
  await closePrefs(cdp);

  const helpDefault = await cdp.evaluate(`({ l1: document.querySelector('#start-card-line-1')?.textContent ?? '', l2: document.querySelector('#start-card-line-2')?.textContent ?? '', l4: document.querySelector('#start-card-line-4')?.textContent ?? '' })`);
  check('getting-started card reflects current mapping: W/E/R/Q, M 铺满视口, D 复制 / Z 撤销 / Y 重做 / S 保存 (+ Ctrl combos note)', helpDefault.l1.includes('W') && helpDefault.l1.includes('Q') && helpDefault.l2.includes('M 铺满视口') && helpDefault.l4.includes('D 复制选中') && helpDefault.l4.includes('Z 撤销 / Y 重做') && helpDefault.l4.includes('S 保存项目') && helpDefault.l4.includes('Ctrl+Z/Y/D/S'), JSON.stringify(helpDefault));

  // ── M toggles 铺满 (two presses) ──────────────────────────────────────────
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'M enters 铺满', `document.querySelector('#app')?.dataset.viewportMax === 'true' && document.querySelector('#viewport-maximize-btn')?.getAttribute('aria-pressed') === 'true'`, 5000);
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'M exits 铺满', `document.querySelector('#app')?.dataset.viewportMax === 'false' && document.querySelector('#viewport-maximize-btn')?.getAttribute('aria-pressed') === 'false'`, 5000);
  check('single-key M toggles 铺满视口 on then off (same as clicking #viewport-maximize-btn)', true);

  // ── D duplicate → Z undo → Y redo → Z undo ───────────────────────────────
  await pressKey(cdp, 'd');
  const dup = await waitScene((scene) => scene.revision >= 1 && Object.keys(scene.scene.entities).length === baseEntityCount + 1, 'D duplicate apply', 90000);
  await waitIdle(cdp);
  check('D duplicates the selected entity: revision 1, entity count 7 → 8', dup.revision === 1 && Object.keys(dup.scene.entities).length === baseEntityCount + 1, JSON.stringify({ rev: dup.revision }));
  await pressKey(cdp, 'z');
  const und = await waitScene((scene) => scene.revision === 0 && Object.keys(scene.scene.entities).length === baseEntityCount, 'Z undo duplicate', 90000);
  await waitIdle(cdp);
  check('Z undoes the duplicate: revision 0, entity count back to 7', und.revision === 0 && Object.keys(und.scene.entities).length === baseEntityCount);
  await pressKey(cdp, 'y');
  const red = await waitScene((scene) => scene.revision >= 1 && Object.keys(scene.scene.entities).length === baseEntityCount + 1, 'Y redo duplicate', 90000);
  await waitIdle(cdp);
  check('Y redoes: revision 1, entity count 8 again', red.revision === 1 && Object.keys(red.scene.entities).length === baseEntityCount + 1);
  await pressKey(cdp, 'z');
  const und2 = await waitScene((scene) => scene.revision === 0 && Object.keys(scene.scene.entities).length === baseEntityCount, 'Z undo again', 90000);
  await waitIdle(cdp);
  check('second Z returns to revision 0 / 7 entities', und2.revision === 0 && Object.keys(und2.scene.entities).length === baseEntityCount);

  // ── S on a builtin scene = same as Ctrl+S: opens the project save modal ───
  await pressKey(cdp, 's');
  await waitFor(cdp, 'S opens project modal', `document.querySelector('#project-modal')?.hidden === false`, 8000);
  check('S on a built-in scene behaves like Ctrl+S: opens the 另存为项目 modal (no silent save)', (await cdp.evaluate(`document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-name-input')`)) === true);
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal')?.hidden === true`, 5000);

  // ── remap new shortcuts: maximize→K, undo→U ──────────────────────────────
  await openPrefs(cdp);
  await cdp.evaluate(`(() => { document.querySelector('#prefs-key-maximize').value = 'k'; document.querySelector('#prefs-key-undo').value = 'u'; })()`);
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'remapped prefs saved', `document.querySelector('#prefs-modal')?.hidden === true`, 8000);
  const stored1 = await storedPrefs(cdp);
  const helpRemap = await cdp.evaluate(`({ l2: document.querySelector('#start-card-line-2')?.textContent ?? '', l4: document.querySelector('#start-card-line-4')?.textContent ?? '' })`);
  check('saved remap persists maximize=k, undo=u (others default) and the help card updates to K 铺满视口 / U 撤销', stored1?.keymap?.maximize === 'k' && stored1?.keymap?.undo === 'u' && stored1?.keymap?.move === 'w' && helpRemap.l2.includes('K 铺满视口') && helpRemap.l4.includes('U 撤销'), JSON.stringify({ keymap: stored1?.keymap, helpRemap }));
  await pressKey(cdp, 'm');
  await sleep(350);
  check('after remap, old M no longer toggles 铺满', (await cdp.evaluate(`document.querySelector('#app')?.dataset.viewportMax === 'false'`)) === true);
  await pressKey(cdp, 'k');
  await waitFor(cdp, 'K enters 铺满', `document.querySelector('#app')?.dataset.viewportMax === 'true'`, 5000);
  await pressKey(cdp, 'k');
  await waitFor(cdp, 'K exits 铺满', `document.querySelector('#app')?.dataset.viewportMax === 'false'`, 5000);
  check('remapped K toggles 铺满 on then off', true);
  await pressKey(cdp, 'd');
  await waitScene((scene) => scene.revision >= 1, 'D duplicate for remap undo', 90000);
  await waitIdle(cdp);
  await pressKey(cdp, 'z');
  await sleep(450);
  check('after remap, old Z no longer undoes (revision stays 1)', (await readScene()).revision === 1);
  await pressKey(cdp, 'u');
  const undU = await waitScene((scene) => scene.revision === 0 && Object.keys(scene.scene.entities).length === baseEntityCount, 'U undo', 90000);
  await waitIdle(cdp);
  check('remapped U undoes the duplicate (revision 0 / 7 entities)', undU.revision === 0 && Object.keys(undU.scene.entities).length === baseEntityCount);

  // ── reset form + save restores all 11 defaults ───────────────────────────
  await openPrefs(cdp);
  await click(cdp, '#prefs-reset');
  const resetKeys = await prefsKeys(cdp);
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'reset prefs saved', `document.querySelector('#prefs-modal')?.hidden === true`, 8000);
  const storedReset = await storedPrefs(cdp);
  check('表单恢复默认 restores the 11 defaults (maximize m, undo z, save s…) in form + storage', resetKeys.maximize === 'm' && resetKeys.undo === 'z' && resetKeys.duplicate === 'd' && resetKeys.redo === 'y' && resetKeys.save === 's' && storedReset?.keymap?.maximize === 'm' && storedReset?.keymap?.undo === 'z', JSON.stringify(resetKeys));
  await pressKey(cdp, 'k');
  await sleep(300);
  check('after reset, K no longer toggles 铺满', (await cdp.evaluate(`document.querySelector('#app')?.dataset.viewportMax === 'false'`)) === true);
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'default M works after reset', `document.querySelector('#app')?.dataset.viewportMax === 'true'`, 5000);
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'M back to standard', `document.querySelector('#app')?.dataset.viewportMax === 'false'`, 5000);
  check('default M toggles again after reset', true);

  // ── backward-compatible old 6-action prefs (custom g/h/j) after reload ───
  await cdp.evaluate(`(() => { window.__nxBeforeReload = 1; localStorage.setItem('nx.studio.prefs.v1', JSON.stringify({ version: 1, snapModes: { grid: true, angle: true, scale: true, surface: false }, grid: 0.1, angle: 10, scale: 0.25, keymap: { move: 'g', rotate: 'e', scale: 'r', select: 'h', space: 'x', frame: 'j' } })); location.reload(); })()`);
  await sleep(600);
  await waitFor(cdp, 'reloaded with old prefs', `!window.__nxBeforeReload && document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await sleep(450);
  const oldHelp = await cdp.evaluate(`({ l1: document.querySelector('#start-card-line-1')?.textContent ?? '', l2: document.querySelector('#start-card-line-2')?.textContent ?? '' })`);
  check('old 6-action prefs load without reset: custom G/H/J kept and help card shows G/H + J + default M', oldHelp.l1.includes('G 移动') && oldHelp.l1.includes('H 选择') && oldHelp.l2.includes('J 聚焦选中') && oldHelp.l2.includes('M 铺满视口'), JSON.stringify(oldHelp));
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'new default M works from old prefs', `document.querySelector('#app')?.dataset.viewportMax === 'true'`, 5000);
  await pressKey(cdp, 'm');
  await waitFor(cdp, 'M off', `document.querySelector('#app')?.dataset.viewportMax === 'false'`, 5000);
  await pressKey(cdp, 'h');
  await waitFor(cdp, 'old H still selects Select tool', `document.querySelector('#gizmo-select-btn')?.classList.contains('is-active') === true`, 5000);
  await openPrefs(cdp);
  const keysOld = await prefsKeys(cdp);
  check('old prefs merge: custom move=g, select=h, frame=j preserved; missing new actions filled maximize=m, duplicate=d, undo=z, redo=y, save=s', keysOld.move === 'g' && keysOld.select === 'h' && keysOld.frame === 'j' && keysOld.maximize === 'm' && keysOld.duplicate === 'd' && keysOld.undo === 'z' && keysOld.redo === 'y' && keysOld.save === 's', JSON.stringify(keysOld));
  await click(cdp, '#prefs-reset');
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'reset after old prefs', `document.querySelector('#prefs-modal')?.hidden === true`, 8000);

  // ── drawer tab strip: 14 tabs in one row, scrollable, active visible ─────
  await click(cdp, '.statusbar-btn[data-drawer-tab="profiler"]');
  await waitFor(cdp, 'profiler tab open via statusbar', `document.querySelector('#drawer')?.dataset.tab === 'profiler' && document.querySelector('#drawer-toggle')?.getAttribute('aria-expanded') === 'true' && document.querySelector('[data-drawer-panel="profiler"]')?.hidden === false`, 8000);
  await sleep(350);
  const strip = await cdp.evaluate(`(() => {
    const wrap = document.querySelector('.drawer-tabs');
    const tabs = Array.from(document.querySelectorAll('#drawer .drawer-tab'));
    const active = document.querySelector('#drawer .drawer-tab.is-active');
    const wr = wrap.getBoundingClientRect(); const ar = active.getBoundingClientRect();
    return { count: tabs.length, rows: new Set(tabs.map((t) => Math.round(t.getBoundingClientRect().top))).size, offsetTopSame: new Set(tabs.map((t) => t.offsetTop)).size, whiteSpace: tabs.map((t) => getComputedStyle(t).whiteSpace), scrollWidth: wrap.scrollWidth, clientWidth: wrap.clientWidth, active: active?.getAttribute('data-drawer-tab'), activeLeft: Math.round(ar.left), activeRight: Math.round(ar.right), wrapLeft: Math.round(wr.left), wrapRight: Math.round(wr.right), barHeight: Math.round(document.querySelector('.drawer-bar').getBoundingClientRect().height) };
  })()`);
  check('12 drawer tabs now sit in a single row (1 unique offsetTop, white-space nowrap) in a scrollable strip (scrollWidth > clientWidth)', strip.count === 12 && strip.rows === 1 && strip.offsetTopSame === 1 && strip.whiteSpace.every((v) => v === 'nowrap') && strip.scrollWidth > strip.clientWidth, JSON.stringify(strip));
  check('selecting profiler scrolls its active tab into view within the strip; drawer bar stays ~25px high', strip.active === 'profiler' && strip.activeLeft >= strip.wrapLeft - 1 && strip.activeRight <= strip.wrapRight + 1 && strip.barHeight <= 30, JSON.stringify(strip));
  screenshots.tabs = await cdp.screenshot('shortcut-tabs-single-row.png');
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="animator"]');
  await waitFor(cdp, 'animator tab active', `document.querySelector('#drawer')?.dataset.tab === 'animator'`, 5000);
  await sleep(250);
  const animStrip = await cdp.evaluate(`(() => { const w = document.querySelector('.drawer-tabs').getBoundingClientRect(); const a = document.querySelector('#drawer .drawer-tab.is-active').getBoundingClientRect(); return { inside: a.left >= w.left - 1 && a.right <= w.right + 1, rows: new Set(Array.from(document.querySelectorAll('#drawer .drawer-tab')).map((t) => Math.round(t.offsetTop))).size }; })()`);
  check('switching to the far-right Animator tab scrolls it into view too; still one row', animStrip.inside === true && animStrip.rows === 1, JSON.stringify(animStrip));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'shortcut-expansion-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SHORTCUT EXPANSION E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL shortcut expansion E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SHORTCUT EXPANSION E2E pass=${checks.length - failed} fail=${failed}`);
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
