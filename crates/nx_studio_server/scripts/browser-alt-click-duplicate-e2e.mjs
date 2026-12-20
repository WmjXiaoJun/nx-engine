#!/usr/bin/env node
/**
 * browser-alt-click-duplicate-e2e.mjs — real-Chrome E2E for P2-23 Alt+click duplicate:
 * Alt+click an entity in the viewport duplicates just the clicked entity in place
 * (spawn copy via apply, select the copy) without moving originals; Alt+click a
 * locked entity or empty space is ignored with a log; Alt+drag handle duplication
 * still works; undo restores exactly.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-alt-click-duplicate-e2e.mjs http://127.0.0.1:4175
 *
 * Verifies:
 *   - hero marker normalized point captured; select camera (far; no gizmo at hero)
 *   - lock hero_cube → Alt+click at hero point: no copy, rev unchanged, log 已锁定
 *   - unlock + reselect camera → Alt+click hero: rev 1, hero_cube_copy spawned
 *     (name Hero Cube Copy, tags copy not hero), transforms equal original,
 *     original tags/name/transform unchanged; copy selected (only row, marker);
 *     transcript Alt+点击复制实体 … apply 可 undo
 *   - Alt+click empty sky point (pre-verified /api/pick no hit): no spawn/rev,
 *     log 未命中实体
 *   - multi-select [ice, steel] + Alt+click hero → only ONE copy added (clicked
 *     entity, not whole selection), copy selected; undo → 7 entities, no copy
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9355), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4175').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9355);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/alt-click-duplicate-e2e');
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
  async mouseClickAlt(x, y) {
    await this.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await this.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1, modifiers: 1 });
    await this.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', buttons: 0, clickCount: 1, modifiers: 1 });
    await sleep(220);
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
async function getScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(170);
}
async function shiftRowClick(cdp, id) {
  await cdp.evaluate(`(() => { const row = document.querySelector('#entity-list .entity-row[data-entity-id=${JSON.stringify(id)}]'); row?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey: true })); })()`);
  await sleep(170);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply/undo', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
async function tailLog(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).map((n) => n.textContent.trim()).join(' | ')`);
}
async function pickAt(nx, ny) {
  const r = await fetch(`${BASE}/api/pick`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ x: nx, y: ny }) });
  return r.json();
}
async function pointFromNormalized(cdp, nx, ny) {
  return cdp.evaluate(`(() => { const i = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x: i.left + ${nx} * i.width, y: i.top + ${ny} * i.height }; })()`);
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
  console.log(`== Alt+click duplicate E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube'`, 25000);
  await sleep(450);

  const heroPoint = await cdp.evaluate(`(() => { const i = document.querySelector('#viewport-interact').getBoundingClientRect(); const c = document.querySelector('#gizmo-selection-marker circle'); return { nx: Number(c.getAttribute('cx')) / i.width, ny: Number(c.getAttribute('cy')) / i.height }; })()`);
  const prePick = await pickAt(heroPoint.nx, heroPoint.ny);
  check('hero marker point resolves to hero_cube via /api/pick', prePick.hit === 'hero_cube', JSON.stringify({ heroPoint, prePick }));

  // select camera (far from hero) so hero has no gizmo handles at its screen point
  await click(cdp, '#entity-list .entity-row[data-entity-id="camera"]');
  await waitFor(cdp, 'camera selected (offscreen; no gizmo at hero)', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'camera' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && !document.querySelector('#gizmo-axis-x')`, 8000);
  const base = await getScene();
  const hero0 = base.scene.entities.hero_cube;

  // ── locked entity: Alt+click must not duplicate ────────────────────────────
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero locked', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'true'`, 6000);
  const pt = await pointFromNormalized(cdp, heroPoint.nx, heroPoint.ny);
  await cdp.mouseClickAlt(pt.x, pt.y);
  await waitFor(cdp, 'locked Alt+click log', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('hero_cube 已锁定，未复制'))`, 8000);
  const afterLocked = await getScene();
  check('Alt+click on locked hero_cube is ignored (no copy, revision unchanged, log 已锁定)', Object.keys(afterLocked.scene.entities).length === 7 && !afterLocked.scene.entities.hero_cube_copy && afterLocked.revision === base.revision, JSON.stringify({ count: Object.keys(afterLocked.scene.entities).length, rev: afterLocked.revision }));
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero unlocked', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'false'`, 6000);
  await click(cdp, '#entity-list .entity-row[data-entity-id="camera"]');
  await waitFor(cdp, 'camera primary again (hero has no handles)', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'camera' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && !document.querySelector('#gizmo-axis-x')`, 8000);

  // ── Alt+click hero → copy in place + selected ──────────────────────────────
  await cdp.mouseClickAlt(pt.x, pt.y);
  const copied = await waitScene((scene) => scene.revision >= 1 && !!scene.scene.entities.hero_cube_copy, 'Alt+click duplicate apply', 60000);
  await waitIdle(cdp);
  const copy = copied.scene.entities.hero_cube_copy;
  const heroAfter = copied.scene.entities.hero_cube;
  check('Alt+click hero spawns exactly one hero_cube_copy (8 entities) via one revision', Object.keys(copied.scene.entities).length === 8 && copied.revision === 1 && !!copy, JSON.stringify({ count: Object.keys(copied.scene.entities).length, rev: copied.revision }));
  check('copy has name Hero Cube Copy, tag copy (not hero), and identical transform; original unchanged', copy.name === 'Hero Cube Copy' && Array.isArray(copy.tags) && copy.tags.includes('copy') && !copy.tags.includes('hero') && JSON.stringify(copy.transform) === JSON.stringify(hero0.transform) && JSON.stringify(heroAfter.transform) === JSON.stringify(hero0.transform) && heroAfter.name === 'Hero Cube' && Array.isArray(heroAfter.tags) && heroAfter.tags.includes('hero'), JSON.stringify({ copyName: copy.name, copyTags: copy.tags, originalName: heroAfter.name }));
  await waitFor(cdp, 'copy is the sole selection + marker follows', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube_copy' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube_copy'`, 8000);
  const tail1 = await tailLog(cdp);
  check('transcript logs Alt+点击复制实体 hero_cube → hero_cube_copy with apply undo hint', tail1.includes('Alt+点击复制实体：hero_cube → hero_cube_copy') && tail1.includes('apply 可 undo'), tail1);
  screenshots.copied = await cdp.screenshot('alt-click-copied.png');

  // ── Alt+click empty sky (pre-verified no pick) → no copy/no revision ───────
  let emptyN = null;
  for (const [nx, ny] of [[0.04, 0.06], [0.5, 0.02], [0.96, 0.06], [0.04, 0.5], [0.5, 0.98]]) {
    const p = await pickAt(nx, ny);
    if (!p.hit) { emptyN = { nx, ny }; break; }
  }
  if (emptyN) {
    const ep = await pointFromNormalized(cdp, emptyN.nx, emptyN.ny);
    await cdp.mouseClickAlt(ep.x, ep.y);
    await waitFor(cdp, 'empty Alt+click log', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('未命中实体，未复制'))`, 8000);
    const afterEmpty = await getScene();
    check('Alt+click on empty sky is ignored (no spawn, revision unchanged, log 未命中实体)', Object.keys(afterEmpty.scene.entities).length === 8 && afterEmpty.revision === copied.revision, JSON.stringify({ emptyN, count: Object.keys(afterEmpty.scene.entities).length, rev: afterEmpty.revision }));
  } else {
    check('Alt+click on empty sky is ignored (no spawn, revision unchanged, log 未命中实体)', false, 'could not find a no-hit normalized point');
  }

  // ── undo restores 7 entities; multi-select Alt+click duplicates only hit ───
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && !scene.scene.entities.hero_cube_copy && Object.keys(scene.scene.entities).length === 7, 'undo Alt+click copy', 60000);
  await waitIdle(cdp);
  check('one undo removes hero_cube_copy and restores 7 entities', true);

  await click(cdp, '#entity-list .entity-row[data-entity-id="ice_cube"]');
  await shiftRowClick(cdp, 'camera');
  await waitFor(cdp, 'multi-select [ice, camera] primary camera (gizmo offscreen)', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 2 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'camera' && !document.querySelector('#gizmo-axis-x')`, 8000);
  const heroPoint2 = await pointFromNormalized(cdp, heroPoint.nx, heroPoint.ny);
  await cdp.mouseClickAlt(heroPoint2.x, heroPoint2.y);
  const multi = await waitScene((scene) => scene.revision >= 1 && !!scene.scene.entities.hero_cube_copy, 'multi-select Alt+click hero', 60000);
  await waitIdle(cdp);
  const multiIds = Object.keys(multi.scene.entities);
  check('with 2 selected entities [ice, camera], Alt+click duplicates only the clicked hero_cube (8 entities, no ice/camera copies)', multiIds.length === 8 && !!multi.scene.entities.hero_cube_copy && !multiIds.some((id) => id.startsWith('camera_copy') || id.startsWith('ice_cube_copy')), JSON.stringify(multiIds));
  check('after multi-select Alt+click the copy is the sole selection', await cdp.evaluate(`document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube_copy' && document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1`));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && !scene.scene.entities.hero_cube_copy && Object.keys(scene.scene.entities).length === 7, 'undo multi-select copy', 60000);
  await waitIdle(cdp);

  // ── Alt+drag handle duplication still works (regression guard, same session) ─
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero selected + X axis', `document.querySelector('#gizmo-selection-marker')?.dataset.entityId === 'hero_cube' && !!document.querySelector('#gizmo-axis-x')`, 8000);
  await sleep(300);
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ax, y: ay });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: ax, y: ay, button: 'left', buttons: 1, clickCount: 1, modifiers: 1 });
  for (let i = 1; i <= 10; i += 1) {
    await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: ax + 4.2 * i, y: ay + 0.2 * i, button: 'left', buttons: 1, modifiers: 1 });
    await sleep(28);
  }
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: ax + 42, y: ay + 2, button: 'left', buttons: 0, clickCount: 1, modifiers: 1 });
  const altDrag = await waitScene((scene) => scene.revision >= 1 && Object.keys(scene.scene.entities).length === 8 && !!scene.scene.entities.hero_cube_copy, 'Alt+drag handle duplicate still works', 60000);
  await waitIdle(cdp);
  check('Alt+drag on the X handle still spawns/drags a copy (8 entities) rather than Alt+click path', Object.keys(altDrag.scene.entities).length === 8 && !!altDrag.scene.entities.hero_cube_copy, JSON.stringify({ rev: altDrag.revision }));
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && Object.keys(scene.scene.entities).length === 7, 'undo alt-drag duplicate', 60000);
  await waitIdle(cdp);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'alt-click-duplicate-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ALT+CLICK DUPLICATE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Alt+click duplicate E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ALT+CLICK DUPLICATE E2E pass=${checks.length - failed} fail=${failed}`);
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
