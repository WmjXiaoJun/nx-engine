#!/usr/bin/env node
/**
 * browser-camera-shot-timeline-e2e.mjs — real-Chrome E2E for P2-25 camera shot
 * timeline: per-shot duration (default 1.5 s, editable 0.2–20, clamped),
 * ▶ 播放镜头序列 (ordered jump per shot, waits the shot's duration between
 * jumps, disables editing controls, status/PLAYING, 完成 log) and ⏹ 停止
 * (cancels the sequence; no next jump).
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-shot-timeline-e2e.mjs http://127.0.0.1:4172
 *
 * Verifies:
 *   - record 2 shots (default duration 1.5 s in localStorage + inputs + strip)
 *   - edit durations to 0.2 (inputs rerender; localStorage; transcript)
 *   - play: status 播放中, edit/jump controls disabled, stop enabled; camera goes
 *     shot 2 → shot 1 → shot 2 with rev +2; playback ends (buttons reset, no
 *     state, PLAYING gone), log 镜头序列播放完成 + 计划等待 0.4 s
 *   - durations 2.0 → play; after first jump to shot 1, click stop; log 已停止;
 *     rev/camera unchanged after the remaining wait (no second jump)
 *   - duration clamp: 999 → 20.0 in input + localStorage
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9358), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4172').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9358);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-shot-timeline-e2e');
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
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(120);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(160);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
function camOf(scene) {
  const entities = scene.scene.entities;
  const active = Object.entries(entities).filter(([, e]) => e?.camera).find(([, e]) => e.camera.active === true) ?? Object.entries(entities).find(([, e]) => e?.camera);
  if (!active) return null;
  const tf = active[1].transform;
  return { id: active[0], translation: tf.translation.slice(0, 3), rotation: tf.rotation_euler_deg.slice(0, 3) };
}
function camEqual(a, b, eps = 1e-3) {
  return !!a && !!b && a.translation.every((v, i) => Math.abs(v - b.translation[i]) < eps) && a.rotation.every((v, i) => Math.abs(v - b.rotation[i]) < eps);
}
async function sceneKey(cdp) {
  const state = await readState();
  return String(state.scene_summary?.id ?? state.server?.scene_summary?.id ?? '');
}
async function shotStore(cdp, key) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem('nx.studio.shots.v1') || 'null'); return raw?.scenes?.[${JSON.stringify(key)}] ?? null; } catch { return null; } })()`);
}
async function fillInput(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function setDuration(cdp, id, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector('.shot-duration[data-shot-id=${JSON.stringify(id)}]'); if (!node) throw new Error('duration input missing'); node.value = ${JSON.stringify(String(value))}; node.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(200);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-14).map((n) => n.textContent.trim()).join(' | ')`);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== camera shot timeline E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const key = await sceneKey(cdp);
  const base = await readScene();
  const cam0 = camOf(base);

  // ── record two shots (default duration 1.5) ────────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot section ready', `!!document.querySelector('#shot-record') && !!document.querySelector('#shot-play') && !!document.querySelector('#shot-stop')`, 10000);
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  let shots = await shotStore(cdp, key);
  const id1 = shots[0].id;
  check('recorded shot 1 defaults to duration_s=1.5 in localStorage/input/strip', shots[0].duration_s === 1.5 && await cdp.evaluate(`document.querySelector('.shot-duration[data-shot-id="${id1}"]')?.value === '1.5' && document.querySelector('.shot-strip-duration')?.textContent.trim() === '1.5 s'`), JSON.stringify(shots[0]));

  await pressKey(cdp, 'f');
  const framed = await waitScene((scene) => scene.revision >= 1 && !camEqual(camOf(scene), cam0), 'F frame-selected moves camera', 90000);
  await waitIdle(cdp);
  const cam1 = camOf(framed);
  await fillInput(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 2 recorded', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  shots = await shotStore(cdp, key);
  const id2 = shots[1].id;
  check('recorded shot 2 (近景) also defaults to 1.5 s', shots[1].name === '近景' && shots[1].duration_s === 1.5 && camEqual(shots[1], cam1), JSON.stringify(shots[1]));

  // ── edit durations to 0.2 ──────────────────────────────────────────────────
  await setDuration(cdp, id1, '0.2');
  await setDuration(cdp, id2, '0.2');
  shots = await shotStore(cdp, key);
  const durUi = await cdp.evaluate(`({ v1: document.querySelector('.shot-duration[data-shot-id="${id1}"]')?.value, v2: document.querySelector('.shot-duration[data-shot-id="${id2}"]')?.value, s1: document.querySelectorAll('.shot-strip-duration')[0]?.textContent.trim(), s2: document.querySelectorAll('.shot-strip-duration')[1]?.textContent.trim() })`);
  check('editing durations persists 0.2 s in localStorage and rerenders inputs/strip', shots[0].duration_s === 0.2 && shots[1].duration_s === 0.2 && durUi.v1 === '0.2' && durUi.v2 === '0.2' && durUi.s1 === '0.2 s' && durUi.s2 === '0.2 s', JSON.stringify({ durUi, d: shots.map((s) => s.duration_s) }));
  const durLog = await logs(cdp);
  check('duration edits log 时长 → 0.2 s', durLog.includes('时长 → 0.2 s'), durLog);

  // ── play sequence: shot 2 → shot 1 → shot 2, waits 0.2 s ──────────────────
  const beforePlay = (await readScene()).revision;
  await click(cdp, '#shot-play');
  await waitFor(cdp, 'playback state visible', `!!document.querySelector('#shot-play-state') && document.querySelector('#shot-play-state')?.textContent.includes('播放中') && document.querySelector('#shot-stop')?.disabled === false && document.querySelector('#shot-play')?.disabled === true && document.querySelector('#shot-next')?.disabled === true`, 5000);
  const playUi = await cdp.evaluate(`({ state: document.querySelector('#shot-play-state')?.textContent.trim(), markerPlaying: document.querySelectorAll('.shot-marker.is-playing').length, itemPlaying: document.querySelectorAll('.shot-item.is-playing').length, recordDisabled: document.querySelector('#shot-record')?.disabled === true })`);
  check('playing shows 播放中 status, PLAYING markers and disables record/jump/edit controls', playUi.state.includes('播放中：镜头 1/2') && playUi.markerPlaying === 1 && playUi.itemPlaying === 1 && playUi.recordDisabled, JSON.stringify(playUi));
  screenshots.playing = await cdp.screenshot('shot-sequence-playing.png');
  await waitScene((scene) => scene.revision > beforePlay && camEqual(camOf(scene), cam0), 'sequence first jump to shot 1', 90000);
  const afterSequence = await waitScene((scene) => scene.revision >= beforePlay + 2 && camEqual(camOf(scene), cam1), 'sequence second jump to shot 2', 90000);
  await waitFor(cdp, 'sequence finished UI reset', `!document.querySelector('#shot-play-state') && document.querySelector('#shot-play')?.disabled === false && document.querySelector('#shot-stop')?.disabled === true && document.querySelectorAll('.shot-marker.is-playing').length === 0`, 10000);
  await waitIdle(cdp);
  const seqRev = afterSequence.revision;
  const seqLog = await logs(cdp);
  check('▶ 播放镜头序列 jumps shot 1 then shot 2 automatically (rev +2) and finishes', seqRev === beforePlay + 2 && camEqual(camOf(await readScene()), cam1) && seqLog.includes('镜头序列播放完成') && seqLog.includes('计划等待 0.4 s') && seqLog.includes('开始播放镜头序列：2 个镜头'), JSON.stringify({ beforePlay, seqRev }));
  check('after completion shot 2 is CURRENT and play is enabled / stop disabled', await cdp.evaluate(`document.querySelector('.shot-item.is-current')?.dataset.shotId === ${JSON.stringify(id2)} && document.querySelector('#shot-play')?.disabled === false && document.querySelector('#shot-stop')?.disabled === true`));
  screenshots.complete = await cdp.screenshot('shot-sequence-complete.png');

  // ── stop: durations 2.0; after first jump stop → no second jump ───────────
  await setDuration(cdp, id1, '2.0');
  await setDuration(cdp, id2, '2.0');
  const beforeStop = (await readScene()).revision;
  await click(cdp, '#shot-play');
  await waitFor(cdp, 'stop-test playback active', `!!document.querySelector('#shot-play-state') && document.querySelector('#shot-stop')?.disabled === false`, 5000);
  const firstJump = await waitScene((scene) => scene.revision > beforeStop && camEqual(camOf(scene), cam0), 'stop-test first jump', 90000);
  await waitIdle(cdp);
  await click(cdp, '#shot-stop');
  await waitFor(cdp, 'stopped UI reset', `!document.querySelector('#shot-play-state') && document.querySelector('#shot-play')?.disabled === false && document.querySelector('#shot-stop')?.disabled === true`, 6000);
  const stopLog = await logs(cdp);
  const revAtStop = (await readScene()).revision;
  await sleep(900);
  const midStop = await readScene();
  await sleep(1700);
  const afterWait = await readScene();
  check('⏹ 停止 cancels the sequence: 已停止 log, buttons reset, no second jump after the 2 s wait', stopLog.includes('已停止镜头序列播放') && firstJump.revision === beforeStop + 1 && revAtStop === firstJump.revision && midStop.revision === firstJump.revision && afterWait.revision === firstJump.revision && camEqual(camOf(afterWait), cam0), JSON.stringify({ beforeStop, firstJump: firstJump.revision, revAtStop, mid: midStop.revision, after: afterWait.revision }));

  // ── duration clamp ────────────────────────────────────────────────────────
  await setDuration(cdp, id1, '999');
  shots = await shotStore(cdp, key);
  const clampValue = await cdp.evaluate(`document.querySelector('.shot-duration[data-shot-id="${id1}"]')?.value`);
  check('duration input is clamped to 20 s in localStorage and rerendered input', shots[0].duration_s === 20 && clampValue === '20.0', JSON.stringify({ duration: shots[0].duration_s, clampValue }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-shot-timeline-e2e-result.json'), `${JSON.stringify({ base: BASE, key, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CAMERA SHOT TIMELINE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera shot timeline E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA SHOT TIMELINE E2E pass=${checks.length - failed} fail=${failed}`);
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
