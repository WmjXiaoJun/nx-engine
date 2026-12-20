#!/usr/bin/env node
/**
 * browser-sequencer-e2e.mjs — real-Chrome E2E for P2-18 Sequencer-lite:
 * animation clip selector, track lanes, keyframe diamonds, playhead, keyframe
 * edit (at/value/easing) via CAS apply + undo, delete key, timeline scrub
 * (runtime preview bake), add key at playhead + undo.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/animation-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-sequencer-e2e.mjs http://127.0.0.1:4180
 *
 * Verifies:
 *   - Sequencer drawer tab opens; clip select + 6 track lanes; keyframe diamonds
 *     and playhead exist; scene has animations
 *   - select hero_cube translation key #2 (at 0.5, y 1.95); edit at→0.6, y→2.2,
 *     easing→step; Apply = one revision; server animation updated; UI form shows
 *     new values; undo restores exact animation
 *   - select key #2 again → Delete key (keys 5→4); undo restores 5
 *   - click track background at ~30% → playhead moves (runtime preview baked if
 *     needed); Add key at playhead creates a 6th key sorted at ~0.58 s; undo
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9350), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4180').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9350);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/sequencer-e2e');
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
      }, 120000);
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
    await sleep(120);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function waitScene(predicate, label, timeoutMs = 120000) {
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
function keysOf(scene, clipId, trackIndex) {
  return scene.scene.animations?.[clipId]?.tracks?.[trackIndex]?.keys ?? [];
}
async function selectKey(cdp, trackIndex = 0, keyIndex = 1) {
  await click(cdp, `#sequencer-body .sequencer-key[data-track-index="${trackIndex}"][data-key-index="${keyIndex}"]`);
  await waitFor(cdp, 'keyframe editor form', `!!document.querySelector('#sequencer-key-form')`, 8000);
  await sleep(120);
}
async function setInput(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(String(value))}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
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
  console.log(`== Sequencer-lite E2E @ ${BASE}`);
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
  if (!clipId) throw new Error('animation scene has no clips');
  const baseKeys = JSON.parse(JSON.stringify(keysOf(base, clipId, 0)));
  check('animation scene has clips/tracks and base key #2 is at 0.5 with y=1.95', Array.isArray(baseKeys) && baseKeys.length === 5 && Math.abs(baseKeys[1].at - 0.5) < 1e-6 && Math.abs(baseKeys[1].value[1] - 1.95) < 1e-6, JSON.stringify({ clipId, baseKeys }));

  // ── open Sequencer drawer ──────────────────────────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'sequencer timeline rendered', `!!document.querySelector('#sequencer-body .sequencer-root') && !!document.querySelector('#sequencer-clip') && document.querySelectorAll('#sequencer-body .sequencer-lane-track').length >= 2 && document.querySelectorAll('#sequencer-body .sequencer-key').length >= 10`, 10000);
  const layout = await cdp.evaluate(`(() => ({ clip: document.querySelector('#sequencer-clip')?.value, tracks: document.querySelectorAll('#sequencer-body .sequencer-lane-track').length, keys: document.querySelectorAll('#sequencer-body .sequencer-key').length, playheads: document.querySelectorAll('#sequencer-body [data-sequencer-playhead]').length, meta: document.querySelector('#sequencer-meta')?.textContent.trim(), time: document.querySelector('#sequencer-time-readout')?.textContent.trim() }))()`);
  check('Sequencer shows clip selector, track lanes, keyframe diamonds and playheads', layout.clip === clipId && layout.tracks >= 2 && layout.keys >= 10 && layout.playheads >= 3 && layout.meta.includes('fps'), JSON.stringify(layout));
  screenshots.initial = await cdp.screenshot('sequencer-initial.png');

  // ── select key #2 + edit at/value/easing → apply ───────────────────────────
  await selectKey(cdp, 0, 1);
  const form0 = await cdp.evaluate(`({ at: document.querySelector('#sequencer-key-at')?.value, x: document.querySelector('#sequencer-key-x')?.value, y: document.querySelector('#sequencer-key-y')?.value, z: document.querySelector('#sequencer-key-z')?.value, easing: document.querySelector('#sequencer-key-easing')?.value, title: document.querySelector('.sequencer-editor-title strong')?.textContent })`);
  check('clicking a diamond opens the keyframe form prefilled with 0.5 / 0 / 1.95 / -0.1', Number(form0.at) === 0.5 && Number(form0.y) === 1.95 && Number(form0.z) === -0.1 && form0.easing === 'smooth' && form0.title.includes('hero_cube'), JSON.stringify(form0));
  await setInput(cdp, '#sequencer-key-at', '0.6');
  await setInput(cdp, '#sequencer-key-y', '2.2');
  await cdp.evaluate(`document.querySelector('#sequencer-key-easing').value = 'step'`);
  await click(cdp, '#sequencer-key-apply');
  const edited = await waitScene((scene) => scene.revision >= 1 && Math.abs((keysOf(scene, clipId, 0)[1]?.at ?? -1) - 0.6) < 1e-6, 'key edit apply', 120000);
  await waitIdle(cdp);
  const editedKeys = keysOf(edited, clipId, 0);
  check('Apply writes at=0.6, y=2.2, easing=step to the clip and increases revision', Math.abs(editedKeys[1].at - 0.6) < 1e-6 && Math.abs(editedKeys[1].value[1] - 2.2) < 1e-6 && editedKeys[1].easing === 'step' && editedKeys.length === 5, JSON.stringify(editedKeys[1]));
  const form1 = await cdp.evaluate(`({ at: document.querySelector('#sequencer-key-at')?.value, y: document.querySelector('#sequencer-key-y')?.value, easing: document.querySelector('#sequencer-key-easing')?.value, selected: document.querySelectorAll('#sequencer-body .sequencer-key.is-selected').length })`);
  check('after apply the form and selection still show the edited key (0.6 / 2.2 / step)', Math.abs(Number(form1.at) - 0.6) < 1e-6 && Math.abs(Number(form1.y) - 2.2) < 1e-6 && form1.easing === 'step' && form1.selected === 1, JSON.stringify(form1));
  const tailEdit = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-2).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript logs the updated keyframe with apply undo hint', tailEdit.includes('已更新 hero_cube') && tailEdit.includes('apply 可 undo'), tailEdit);
  screenshots.edited = await cdp.screenshot('sequencer-key-edited.png');

  // undo restores exact animation
  await click(cdp, '#undo-btn');
  const undoneEdit = await waitScene((scene) => scene.revision === 0 && JSON.stringify(keysOf(scene, clipId, 0)) === JSON.stringify(baseKeys), 'key edit undo', 60000);
  await waitIdle(cdp);
  check('one undo restores the exact 5 original keys', JSON.stringify(keysOf(undoneEdit, clipId, 0)) === JSON.stringify(baseKeys));

  // ── delete key #2 → keys 5→4; undo ─────────────────────────────────────────
  await waitFor(cdp, 'keyframe form after undo', `!!document.querySelector('#sequencer-key-form')`, 8000);
  await selectKey(cdp, 0, 1);
  await click(cdp, '#sequencer-key-delete');
  const deleted = await waitScene((scene) => scene.revision >= 1 && keysOf(scene, clipId, 0).length === 4, 'key delete apply', 120000);
  await waitIdle(cdp);
  const delKeys = keysOf(deleted, clipId, 0);
  check('deleting the selected key removes at 0.5 and keeps 4 keys in order', delKeys.length === 4 && !delKeys.some((k) => Math.abs(k.at - 0.5) < 1e-6) && delKeys[0].at < delKeys[1].at && delKeys[1].at < delKeys[2].at, JSON.stringify(delKeys.map((k) => k.at)));
  await click(cdp, '#undo-btn');
  const undoneDel = await waitScene((scene) => scene.revision === 0 && JSON.stringify(keysOf(scene, clipId, 0)) === JSON.stringify(baseKeys), 'key delete undo', 60000);
  await waitIdle(cdp);
  check('one undo restores the deleted key exactly', JSON.stringify(keysOf(undoneDel, clipId, 0)) === JSON.stringify(baseKeys));

  // ── scrub via track background → playhead, runtime preview bake; add key ───
  await waitFor(cdp, 'sequencer timeline after undo', `document.querySelectorAll('#sequencer-body .sequencer-lane-track').length >= 2`, 8000);
  const trackRect = await cdp.evaluate(`(() => { const el = document.querySelector('#sequencer-body .sequencer-lane-track[data-track-index="0"]'); const r = el.getBoundingClientRect(); return { left: r.left, top: r.top + r.height / 2, width: r.width }; })()`);
  // click at 30% of the track via a real mouse event (track click handler → seekSequencerTo)
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: trackRect.left + trackRect.width * 0.3, y: trackRect.top });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: trackRect.left + trackRect.width * 0.3, y: trackRect.top, button: 'left', buttons: 1, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: trackRect.left + trackRect.width * 0.3, y: trackRect.top, button: 'left', buttons: 0, clickCount: 1 });
  // runtime preview is baked on demand (scrub) — wait for the playhead time to move
  await waitFor(cdp, 'playhead moved after track scrub/bake', `(() => { const t = document.querySelector('#sequencer-time-readout')?.textContent ?? ''; const m = t.match(/播放头 ([0-9.]+) s/); return !!m && Number(m[1]) > 0.2; })()`, 180000);
  const scrubbed = await cdp.evaluate(`({ time: document.querySelector('#sequencer-time-readout')?.textContent.trim(), playheadLeft: document.querySelector('#sequencer-body .sequencer-lane-track[data-track-index="0"] .sequencer-playhead')?.style.left, addBtn: !!document.querySelector('#sequencer-add-key'), editorTitle: document.querySelector('.sequencer-editor-title strong')?.textContent })`);
  check('clicking the track at ~30% bakes/uses runtime preview and moves the playhead (>0.2 s)', Number((scrubbed.time.match(/播放头 ([0-9.]+)/) ?? [])[1]) > 0.2 && scrubbed.playheadLeft !== '0%' && scrubbed.addBtn, JSON.stringify(scrubbed));
  screenshots.scrubbed = await cdp.screenshot('sequencer-scrubbed.png');
  await click(cdp, '#sequencer-add-key');
  const added = await waitScene((scene) => scene.revision >= 1 && keysOf(scene, clipId, 0).length === 6, 'add key at playhead apply', 120000);
  await waitIdle(cdp);
  const addedKeys = keysOf(added, clipId, 0);
  check('Add key creates a 6th key at the playhead time, strictly sorted and within duration', addedKeys.length === 6 && addedKeys.every((k, i) => i === 0 || k.at > addedKeys[i - 1].at) && addedKeys.every((k) => k.at >= 0 && k.at <= 2.0), JSON.stringify(addedKeys.map((k) => k.at)));
  check('added key uses the current authored hero translation value', addedKeys.some((k) => Math.abs(k.at - 0.58) < 0.06 && Array.isArray(k.value) && k.value.length === 3 && k.value.every((v) => Number.isFinite(v))), JSON.stringify(addedKeys.map((k) => ({ at: k.at, value: k.value }))));
  await click(cdp, '#undo-btn');
  const undoneAdd = await waitScene((scene) => scene.revision === 0 && JSON.stringify(keysOf(scene, clipId, 0)) === JSON.stringify(baseKeys), 'add key undo', 60000);
  await waitIdle(cdp);
  check('one undo removes the added key and restores the exact 5 original keys', JSON.stringify(keysOf(undoneAdd, clipId, 0)) === JSON.stringify(baseKeys));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(path.join(OUT_DIR, 'sequencer-e2e-result.json'), `${JSON.stringify({ base: BASE, clipId, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SEQUENCER E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL sequencer E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SEQUENCER E2E pass=${checks.length - failed} fail=${failed}`);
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
