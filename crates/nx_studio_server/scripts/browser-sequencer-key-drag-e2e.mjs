#!/usr/bin/env node
/**
 * browser-sequencer-key-drag-e2e.mjs — real-Chrome E2E for P2-43:
 * drag a Sequencer keyframe diamond horizontally to retime it (`at`).
 * Uses real mouse pointer events on `animation-showcase` bounce track 0
 * (hero_cube translation: keys at 0, 0.5, 1.0, 1.5, 2.0). Verifies:
 *  - drag key #2 from 0.50 s → ~0.70 s: revision 1, strictly increasing keys,
 *    other keys unchanged, form at/value + selected key follow, transcript
 *    `已拖动 ... apply 可 undo`, drag hint note present;
 *  - one undo restores all 5 keys;
 *  - dragging past the next key clamps to next-0.01 (0.99 s), not crossing;
 *  - dragging the first key left below 0 is a no-op (clamps to 0, no apply);
 *  - a plain click still selects without retiming; no JS/console errors.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/animation-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-sequencer-key-drag-e2e.mjs http://127.0.0.1:4153
 *
 * Env: CHROME_PATH, CDP_PORT (default 9377), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4153').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9377);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/sequencer-key-drag-e2e');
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
      await sleep(30);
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
function keysOf(scene, clipId, trackIndex = 0) {
  return scene.scene.animations?.[clipId]?.tracks?.[trackIndex]?.keys ?? [];
}
async function keyCenter(cdp, trackIndex, keyIndex) {
  return cdp.evaluate(`(() => { const el = document.querySelector('#sequencer-body .sequencer-key[data-track-index="${trackIndex}"][data-key-index="${keyIndex}"]'); const r = el.getBoundingClientRect(); const lane = el.closest('.sequencer-lane-track').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, laneLeft: lane.left, laneWidth: lane.width }; })()`);
}
async function transcriptTail(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ')`);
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
  console.log(`== Sequencer keyframe drag E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'animation scene ready', `document.querySelector('#scene-name')?.textContent.includes('Animation') && document.querySelector('#scene-body')?.textContent.includes('Bouncing Cube')`, 30000);
  await sleep(500);
  const base = await readScene();
  const clipId = Object.keys(base.scene.animations ?? {})[0];
  const baseKeys = JSON.parse(JSON.stringify(keysOf(base, clipId, 0)));
  if (baseKeys.length !== 5 || Math.abs(baseKeys[1].at - 0.5) > 1e-6) throw new Error(`unexpected fixture keys: ${JSON.stringify(baseKeys.map((k) => k.at))}`);

  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'sequencer timeline rendered', `document.querySelectorAll('#sequencer-body .sequencer-lane-track').length >= 2 && document.querySelectorAll('#sequencer-body .sequencer-key').length >= 10`, 10000);
  const note = await cdp.evaluate(`document.querySelector('#sequencer-drag-note')?.textContent ?? ''`);
  check('Sequencer shows the drag hint note (左右拖动菱形改 at，夹在相邻关键帧/时长内，apply 可 undo)', note.includes('左右拖动菱形') && note.includes('相邻关键帧') && note.includes('apply 可 undo'), note);
  check('fixture bounce track 0 has 5 keys at 0/0.5/1/1.5/2 s and 10 diamonds in 2 lanes', baseKeys.length === 5 && baseKeys.every((k, i) => Math.abs(k.at - [0, 0.5, 1, 1.5, 2][i]) < 1e-6) && (await cdp.evaluate(`document.querySelectorAll('#sequencer-body .sequencer-key').length`)) === 10, JSON.stringify(baseKeys.map((k) => k.at)));

  // plain click selects key #2 without retiming (no revision)
  await click(cdp, '#sequencer-body .sequencer-key[data-track-index="0"][data-key-index="1"]');
  await waitFor(cdp, 'key #2 form', `!!document.querySelector('#sequencer-key-form') && Math.abs(Number(document.querySelector('#sequencer-key-at')?.value) - 0.5) < 1e-6`, 6000);
  check('plain click still selects key #2 (at 0.50), opens the form and does not change the scene revision', (await readScene()).revision === 0 && Math.abs(Number(await cdp.evaluate(`document.querySelector('#sequencer-key-at')?.value`)) - 0.5) < 1e-6);

  // drag key #2 from 0.50 s to ~0.70 s (35% of the lane)
  let c = await keyCenter(cdp, 0, 1);
  const targetX = c.laneLeft + c.laneWidth * 0.35;
  await cdp.mouseDrag(c.x, c.y, targetX, c.y, 10);
  const moved = await waitScene((scene) => scene.revision >= 1 && Math.abs(keysOf(scene, clipId, 0)[1]?.at - 0.5) > 0.05, 'drag retime apply', 90000);
  await waitIdle(cdp);
  const movedKeys = keysOf(moved, clipId, 0);
  const newAt = movedKeys[1].at;
  const targetAt = 0.35 * 2;
  check('dragging key #2 to ~35% retimes 0.50 → ~0.70 s: revision 1, key strictly between neighbours, other 4 keys and values unchanged', movedKeys.length === 5 && Math.abs(newAt - targetAt) < 0.08 && newAt > 0.5 && newAt < 1 && movedKeys.every((k, i) => i === 1 || Math.abs(k.at - baseKeys[i].at) < 1e-6) && JSON.stringify(movedKeys[1].value) === JSON.stringify(baseKeys[1].value), JSON.stringify(movedKeys.map((k) => k.at)));
  const formAfter = await cdp.evaluate(`({ at: Number(document.querySelector('#sequencer-key-at')?.value), selected: document.querySelectorAll('#sequencer-body .sequencer-key.is-selected').length, selectedIdx: document.querySelector('#sequencer-body .sequencer-key.is-selected')?.getAttribute('data-key-index') ?? '', y: document.querySelector('#sequencer-key-y')?.value ?? '' })`);
  const tailDrag = await transcriptTail(cdp);
  check('after drag, key #2 stays selected and the form shows the new at (~0.70, value Y unchanged); transcript logs 已拖动 hero_cube … apply 可 undo', formAfter.selected === 1 && formAfter.selectedIdx === '1' && Math.abs(formAfter.at - newAt) < 1e-6 && Math.abs(Number(formAfter.y) - 1.95) < 0.01 && tailDrag.includes('已拖动 hero_cube') && tailDrag.includes('apply 可 undo'), JSON.stringify({ formAfter, tailDrag }));
  screenshots.dragged = await cdp.screenshot('sequencer-key-dragged.png');

  // undo restores all keys
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(keysOf(scene, clipId, 0)) === JSON.stringify(baseKeys), 'undo drag', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'form back at 0.50', `!!document.querySelector('#sequencer-key-form') && Math.abs(Number(document.querySelector('#sequencer-key-at')?.value) - 0.5) < 1e-6`, 8000);
  check('one undo restores all 5 original keys exactly (rev 0); selected key form is back at 0.50', (await readScene()).revision === 0 && JSON.stringify(keysOf(await readScene(), clipId, 0)) === JSON.stringify(baseKeys));

  // drag key #2 past the next key (1.0 s) → clamp to 0.99 s, no crossing
  c = await keyCenter(cdp, 0, 1);
  await cdp.mouseDrag(c.x, c.y, c.laneLeft + c.laneWidth * 0.9, c.y, 10);
  const clamped = await waitScene((scene) => scene.revision >= 1 && keysOf(scene, clipId, 0)[1]?.at > 0.9, 'clamp drag apply', 90000);
  await waitIdle(cdp);
  const clampedKeys = keysOf(clamped, clipId, 0);
  check('dragging far past the next key clamps at next-0.01 = 0.99 s (strictly increasing, never crosses 1.00 s)', Math.abs(clampedKeys[1].at - 0.99) < 1e-6 && clampedKeys[2].at === 1 && clampedKeys.every((k, i) => i === 0 || k.at > clampedKeys[i - 1].at), JSON.stringify(clampedKeys.map((k) => k.at)));
  const tailClamp = await transcriptTail(cdp);
  check('clamped drag still goes through one CAS apply with message showing 0.50 → 0.99', tailClamp.includes('已拖动 hero_cube') && tailClamp.includes('0.50 → 0.99'), tailClamp);
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0 && JSON.stringify(keysOf(scene, clipId, 0)) === JSON.stringify(baseKeys), 'undo clamped drag', 60000);
  await waitIdle(cdp);

  // drag the first key (at 0) left below 0 → no-op, no revision
  await waitFor(cdp, 'timeline after undo', `document.querySelectorAll('#sequencer-body .sequencer-key').length === 10`, 8000);
  c = await keyCenter(cdp, 0, 0);
  await cdp.mouseDrag(c.x, c.y, c.x - 80, c.y, 8);
  await sleep(900);
  const afterNoop = await readScene();
  check('dragging the first key left below 0 clamps to 0 and is a no-op: revision stays 0, keys unchanged', afterNoop.revision === 0 && JSON.stringify(keysOf(afterNoop, clipId, 0)) === JSON.stringify(baseKeys), JSON.stringify({ rev: afterNoop.revision }));

  // a plain click after drags still selects normally
  await click(cdp, '#sequencer-body .sequencer-key[data-track-index="0"][data-key-index="3"]');
  await waitFor(cdp, 'key #4 selected', `document.querySelector('#sequencer-body .sequencer-key.is-selected')?.getAttribute('data-key-index') === '3' && Math.abs(Number(document.querySelector('#sequencer-key-at')?.value) - 1.5) < 1e-6`, 6000);
  check('a plain click on key #4 after dragging still selects it (at 1.50) without retiming', (await readScene()).revision === 0 && Math.abs(Number(await cdp.evaluate(`document.querySelector('#sequencer-key-at')?.value`)) - 1.5) < 1e-6);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'sequencer-key-drag-e2e-result.json'), `${JSON.stringify({ base: BASE, clipId, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SEQUENCER KEY DRAG E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Sequencer keyframe drag E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SEQUENCER KEY DRAG E2E pass=${checks.length - failed} fail=${failed}`);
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
