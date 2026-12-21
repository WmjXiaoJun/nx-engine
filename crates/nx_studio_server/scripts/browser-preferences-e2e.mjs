#!/usr/bin/env node
/**
 * browser-preferences-e2e.mjs — real-Chrome E2E for P2-17 editor preferences:
 * snap defaults + per-type enable, remappable tool/space/frame shortcuts,
 * localStorage persistence across reload, duplicate-key validation, reset.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-preferences-e2e.mjs http://127.0.0.1:4181
 *
 * Verifies:
 *   - Ctrl+, opens #prefs-modal; defaults: grid/angle/scale on, surface off,
 *     0.1 m / 10° / 0.25×, keymap W/E/R/Q/X/F
 *   - change grid 0.5, angle 15, scale 0.5, angle off, surface on, move=g,
 *     select=h, frame=j → Save: chips update (GRID 0.5m / ANGLE 15° off /
 *     SCALE 0.5× / SURFACE on), localStorage prefs match, modal closes
 *   - new keymap works: H selects Select, W (old) does nothing, G selects Move,
 *     J frames the selected entity (camera apply → undo)
 *   - reload: prefs persist (chips + keymap + modal values)
 *   - duplicate key (move=e) → #prefs-error, modal stays open, storage unchanged
 *   - reset form + Save → chips/values/keymap back to defaults in localStorage
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9349), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4181').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9349);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/preferences-e2e');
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
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function waitScene(predicate, label, timeoutMs = 60000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const response = await fetch(`${BASE}/api/scene`);
    if (response.ok) {
      const scene = await response.json();
      if (predicate(scene)) return scene;
    }
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(150);
}
async function pressKey(cdp, key, modifiers = {}) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', Object.assign({ key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }, ${JSON.stringify(modifiers)})))`);
  await sleep(180);
}
async function waitIdle(cdp) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, 30000);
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
async function readPrefs(cdp) {
  return cdp.evaluate(`(() => { try { return JSON.parse(localStorage.getItem('nx.studio.prefs.v1') || 'null'); } catch { return null; } })()`);
}
async function openPrefs(cdp) {
  await pressKey(cdp, ',', { ctrlKey: true });
  // P2-42 expanded remappable actions from 6 to 11.
  await waitFor(cdp, 'preferences modal open', `(() => { const m = document.querySelector('#prefs-modal'); return !!(m && !m.hidden && document.querySelectorAll('#prefs-keymap select').length === 11); })()`, 8000);
  await sleep(120);
}
async function readChips(cdp) {
  return cdp.evaluate(`(() => ({ grid: document.querySelector('#gizmo-snap-grid')?.textContent.trim(), angle: document.querySelector('#gizmo-snap-angle')?.textContent.trim(), scale: document.querySelector('#gizmo-snap-scale')?.textContent.trim(), gridOn: document.querySelector('#gizmo-snap-grid')?.getAttribute('aria-pressed'), angleOn: document.querySelector('#gizmo-snap-angle')?.getAttribute('aria-pressed'), scaleOn: document.querySelector('#gizmo-snap-scale')?.getAttribute('aria-pressed'), surfaceOn: document.querySelector('#gizmo-snap-surface')?.getAttribute('aria-pressed') }))()`);
}

let cdp = null;
const screenshots = {};
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== editor preferences + remappable shortcuts E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await waitFor(cdp, 'move axes', `!!document.querySelector('#gizmo-axis-x')`, 10000);
  await sleep(300);

  const base = await readScene();
  const baseCamera = base.scene.entities.camera.transform;
  const baseCamKey = JSON.stringify({ t: baseCamera.translation, r: baseCamera.rotation_euler_deg });

  // ── open + defaults ────────────────────────────────────────────────────────
  await openPrefs(cdp);
  const defaults = await cdp.evaluate(`(() => ({ gridOn: document.querySelector('#prefs-snap-grid').checked, angleOn: document.querySelector('#prefs-snap-angle').checked, scaleOn: document.querySelector('#prefs-snap-scale').checked, surfaceOn: document.querySelector('#prefs-snap-surface').checked, grid: document.querySelector('#prefs-snap-grid-value').value, angle: document.querySelector('#prefs-snap-angle-value').value, scale: document.querySelector('#prefs-snap-scale-value').value, keys: Object.fromEntries(Array.from(document.querySelectorAll('#prefs-keymap select')).map((s) => [s.dataset.prefsKey, s.value])) }))()`);
  check('Ctrl+, opens prefs with default snap toggles and steps (grid/angle/scale on, surface off, 0.1/10/0.25)', defaults.gridOn && defaults.angleOn && defaults.scaleOn && !defaults.surfaceOn && defaults.grid === '0.1' && defaults.angle === '10' && defaults.scale === '0.25', JSON.stringify(defaults));
  check('default keymap is move=w, rotate=e, scale=r, select=q, space=x, frame=f', defaults.keys.move === 'w' && defaults.keys.rotate === 'e' && defaults.keys.scale === 'r' && defaults.keys.select === 'q' && defaults.keys.space === 'x' && defaults.keys.frame === 'f', JSON.stringify(defaults.keys));
  screenshots.defaults = await cdp.screenshot('prefs-defaults.png');

  // ── edit prefs: snap defaults + keymap ─────────────────────────────────────
  await cdp.evaluate(`(() => {
    const set = (id, value) => { document.querySelector(id).value = String(value); };
    set('#prefs-snap-grid-value', '0.5');
    set('#prefs-snap-angle-value', '15');
    set('#prefs-snap-scale-value', '0.5');
    document.querySelector('#prefs-snap-angle').checked = false;
    document.querySelector('#prefs-snap-surface').checked = true;
    set('#prefs-key-move', 'g');
    set('#prefs-key-select', 'h');
    set('#prefs-key-frame', 'j');
  })()`);
  screenshots.edited = await cdp.screenshot('prefs-edited.png');
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'prefs modal closed after save', `document.querySelector('#prefs-modal').hidden === true`, 8000);
  const chips1 = await readChips(cdp);
  check('Save applies chips: GRID 0.5m, ANGLE 15° (off), SCALE 0.5×, SURFACE on', chips1.grid === 'GRID 0.5m' && chips1.angle === 'ANGLE 15°' && chips1.scale === 'SCALE 0.5×' && chips1.gridOn === 'true' && chips1.angleOn === 'false' && chips1.scaleOn === 'true' && chips1.surfaceOn === 'true', JSON.stringify(chips1));
  const prefs1 = await readPrefs(cdp);
  check('preferences persisted to localStorage nx.studio.prefs.v1 (values, modes, keymap)', !!prefs1 && prefs1.grid === 0.5 && prefs1.angle === 15 && prefs1.scale === 0.5 && prefs1.snapModes?.angle === false && prefs1.snapModes?.surface === true && prefs1.snapModes?.grid === true && prefs1.keymap?.move === 'g' && prefs1.keymap?.select === 'h' && prefs1.keymap?.frame === 'j' && prefs1.keymap?.rotate === 'e', JSON.stringify(prefs1 && prefs1.keymap));

  // ── new keymap works (old key unbound) ─────────────────────────────────────
  await pressKey(cdp, 'h');
  await waitFor(cdp, 'H selects Select tool', `document.querySelector('#gizmo-select-btn')?.classList.contains('is-active') === true`, 5000);
  await pressKey(cdp, 'w');
  check('old W key no longer switches tool after remap (stays Select)', await cdp.evaluate(`document.querySelector('#gizmo-select-btn')?.classList.contains('is-active') === true && document.querySelector('#gizmo-move-btn')?.classList.contains('is-active') === false`));
  await pressKey(cdp, 'g');
  await waitFor(cdp, 'G selects Move tool', `document.querySelector('#gizmo-move-btn')?.classList.contains('is-active') === true`, 5000);
  check('remapped G selects Move and H selected Select', true);

  // ── remapped J frames selected entity (camera apply → undo) ───────────────
  await pressKey(cdp, 'j');
  const framed = await waitScene((scene) => scene.revision >= 1 && JSON.stringify({ t: scene.scene.entities.camera.transform.translation, r: scene.scene.entities.camera.transform.rotation_euler_deg }) !== baseCamKey, 'J frame selected apply', 60000);
  await waitIdle(cdp);
  const tail = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('remapped J runs Frame Selected (camera moved, transcript 已聚焦)', tail.includes('已聚焦') && JSON.stringify({ t: framed.scene.entities.camera.transform.translation, r: framed.scene.entities.camera.transform.rotation_euler_deg }) !== baseCamKey, tail);
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify({ t: scene.scene.entities.camera.transform.translation, r: scene.scene.entities.camera.transform.rotation_euler_deg }) === baseCamKey, 'J frame undo', 30000);
  await waitIdle(cdp);
  check('one undo restores camera after remapped J frame-selected', true);

  // ── reload: persisted prefs + keymap still active ──────────────────────────
  await cdp.evaluate(`window.__nxBeforeReload = 1; window.location.reload();`);
  await sleep(500);
  await waitFor(cdp, 'reloaded with persisted prefs', `!window.__nxBeforeReload && document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await sleep(400);
  const chips2 = await readChips(cdp);
  check('after reload chips retain GRID 0.5m / ANGLE 15° off / SCALE 0.5× / SURFACE on', chips2.grid === 'GRID 0.5m' && chips2.angle === 'ANGLE 15°' && chips2.scale === 'SCALE 0.5×' && chips2.angleOn === 'false' && chips2.surfaceOn === 'true', JSON.stringify(chips2));
  await pressKey(cdp, 'h');
  await waitFor(cdp, 'H still selects Select after reload', `document.querySelector('#gizmo-select-btn')?.classList.contains('is-active') === true`, 5000);
  check('remapped H key persisted across reload', true);

  // ── duplicate-key validation ───────────────────────────────────────────────
  await openPrefs(cdp);
  const reopened = await cdp.evaluate(`({ grid: document.querySelector('#prefs-snap-grid-value').value, angle: document.querySelector('#prefs-snap-angle-value').value, scale: document.querySelector('#prefs-snap-scale-value').value, angleOn: document.querySelector('#prefs-snap-angle').checked, surfaceOn: document.querySelector('#prefs-snap-surface').checked, keys: Object.fromEntries(Array.from(document.querySelectorAll('#prefs-keymap select')).map((s) => [s.dataset.prefsKey, s.value])) })`);
  check('reopened prefs form shows the persisted values and remapped keys', reopened.grid === '0.5' && reopened.angle === '15' && reopened.scale === '0.5' && !reopened.angleOn && reopened.surfaceOn && reopened.keys.move === 'g' && reopened.keys.select === 'h' && reopened.keys.frame === 'j', JSON.stringify(reopened));
  await cdp.evaluate(`document.querySelector('#prefs-key-move').value = 'e'`);
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'duplicate key error', `document.querySelector('#prefs-error')?.hidden === false`, 6000);
  const dupError = await cdp.evaluate(`({ error: document.querySelector('#prefs-error')?.textContent.trim(), open: !document.querySelector('#prefs-modal').hidden })`);
  const prefsAfterDup = await readPrefs(cdp);
  check('duplicate key (move=e) is rejected with an error; modal stays open; storage unchanged', dupError.open && dupError.error.includes('快捷键不能重复') && prefsAfterDup?.keymap?.move === 'g' && prefsAfterDup?.keymap?.rotate === 'e', JSON.stringify(dupError));
  screenshots.dup = await cdp.screenshot('prefs-duplicate-error.png');

  // ── reset form + save → defaults ───────────────────────────────────────────
  await click(cdp, '#prefs-reset');
  const resetForm = await cdp.evaluate(`({ grid: document.querySelector('#prefs-snap-grid-value').value, angle: document.querySelector('#prefs-snap-angle-value').value, scale: document.querySelector('#prefs-snap-scale-value').value, angleOn: document.querySelector('#prefs-snap-angle').checked, surfaceOn: document.querySelector('#prefs-snap-surface').checked, keys: Object.fromEntries(Array.from(document.querySelectorAll('#prefs-keymap select')).map((s) => [s.dataset.prefsKey, s.value])) })`);
  check('表单恢复默认 resets the form to 0.1/10/0.25, angle on, surface off, W/E/R/Q/X/F', resetForm.grid === '0.1' && resetForm.angle === '10' && resetForm.scale === '0.25' && resetForm.angleOn && !resetForm.surfaceOn && resetForm.keys.move === 'w' && resetForm.keys.select === 'q' && resetForm.keys.frame === 'f', JSON.stringify(resetForm));
  await click(cdp, '#prefs-save');
  await waitFor(cdp, 'prefs modal closed after reset save', `document.querySelector('#prefs-modal').hidden === true`, 8000);
  const chips3 = await readChips(cdp);
  const prefs2 = await readPrefs(cdp);
  check('reset + Save restores default chips and default localStorage', chips3.grid === 'GRID 0.1m' && chips3.angle === 'ANGLE 10°' && chips3.scale === 'SCALE 0.25×' && chips3.angleOn === 'true' && chips3.surfaceOn === 'false' && prefs2?.grid === 0.1 && prefs2?.keymap?.move === 'w' && prefs2?.keymap?.frame === 'f' && prefs2?.snapModes?.surface === false, JSON.stringify({ chips3, prefs2: prefs2 && { grid: prefs2.grid, surface: prefs2.snapModes?.surface, keymap: prefs2.keymap } }));
  await pressKey(cdp, 'w');
  await waitFor(cdp, 'default W works again after reset', `document.querySelector('#gizmo-move-btn')?.classList.contains('is-active') === true`, 5000);
  check('default W shortcut works again after reset', true);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'preferences-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT PREFERENCES E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL preferences E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PREFERENCES E2E pass=${checks.length - failed} fail=${failed}`);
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
