#!/usr/bin/env node
/**
 * browser-shot-autosync-e2e.mjs — real-Chrome E2E for P2-33:
 * opt-in camera-shot auto-sync + sync-status indicator. `#shot-autosync-toggle`
 * (localStorage nx.studio.shots.autosync.v1, default off). Off: local edits
 * stay localStorage-only and `#shot-sync-note` shows 本地与场景不一致 (N 处差异).
 * Turning it on (or any shot mutation while on) debounces ~150 ms and sends one
 * `set shots` apply; note returns to ✓ 与场景 shots 一致. Covers record, rename,
 * reorder, delete, reload persistence, off stays dirty, re-enable syncs pending
 * local changes, and deleting the last shot clears scene.shots (auto-sync []).
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-shot-autosync-e2e.mjs http://127.0.0.1:4164
 *
 * Env: CHROME_PATH, CDP_PORT (default 9366), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4164').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9366);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/shot-autosync-e2e');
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
function sceneShots(scene) { return Array.isArray(scene?.scene?.shots) ? scene.scene.shots : []; }
function schemaPayload(shot) {
  return {
    id: shot.id,
    name: shot.name,
    camera_id: shot.cameraId ?? shot.camera_id,
    translation: shot.translation,
    rotation_euler_deg: shot.rotation ?? shot.rotation_euler_deg,
    duration_s: shot.duration_s,
  };
}
function payloadKey(shot) {
  const p = schemaPayload(shot);
  return JSON.stringify({ id: p.id, name: p.name, camera_id: p.camera_id, t: p.translation, r: p.rotation_euler_deg, d: p.duration_s });
}
async function shotStore(cdp, key) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem('nx.studio.shots.v1') || 'null'); return raw?.scenes?.[${JSON.stringify(key)}] ?? null; } catch { return null; } })()`);
}
async function fillName(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function namesInDom(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#sequencer-body .shot-jump strong')).map((n) => n.textContent.trim())`);
}
async function syncNote(cdp) {
  return cdp.evaluate(`document.querySelector('#shot-sync-note')?.textContent.trim() ?? ''`);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-14).map((n) => n.textContent.trim()).join(' | ')`);
}
async function toggle(cdp) {
  await click(cdp, '#shot-autosync-toggle');
  await sleep(200);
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
  console.log(`== camera shot auto-sync E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const key = await cdp.evaluate(`String(document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' ? 'demos/scenes/orbit-showcase.json' : '')`);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot auto-sync UI ready', `!!document.querySelector('#shot-autosync-toggle') && !!document.querySelector('#shot-sync-note') && !!document.querySelector('#shot-record')`, 10000);

  // ── default off ───────────────────────────────────────────────────────────
  const init = {
    checked: await cdp.evaluate(`document.querySelector('#shot-autosync-toggle')?.checked`),
    pref: await cdp.evaluate(`localStorage.getItem('nx.studio.shots.autosync.v1')`),
    note: await syncNote(cdp),
    rev: (await readScene()).revision,
  };
  check('auto-sync toggle defaults to off (unchecked, no pref) and note says 与场景 shots 一致 on fresh orbit', init.checked === false && init.pref === null && init.note.includes('与场景 shots 一致') && init.rev === 0, JSON.stringify(init));

  // ── record with auto-sync OFF → local only, dirty note ───────────────────
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'local shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  await sleep(500);
  let localShots = await shotStore(cdp, key);
  const id1 = localShots[0].id;
  const afterOffRecord = { rev: (await readScene()).revision, sceneCount: sceneShots(await readScene()).length, note: await syncNote(cdp) };
  check('auto-sync off: record adds 1 local shot but no scene shots/revision; note shows 本地与场景不一致（1 处差异）', localShots.length === 1 && afterOffRecord.rev === 0 && afterOffRecord.sceneCount === 0 && afterOffRecord.note.includes('本地与场景不一致') && afterOffRecord.note.includes('1 处差异'), JSON.stringify(afterOffRecord));

  // ── enable auto-sync → pending local shot is written (apply) ─────────────
  await toggle(cdp);
  const onScene = await waitScene((scene) => scene.revision === 1 && sceneShots(scene).length === 1, 'auto-sync on writes pending shot', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'note synced after enabling', `document.querySelector('#shot-sync-note')?.textContent.includes('与场景 shots 一致')`, 8000);
  localShots = await shotStore(cdp, key);
  check('turning auto-sync on stores pref 1 and writes the pending local shot (rev 1; scene.shots matches local; note synced)', (await cdp.evaluate(`localStorage.getItem('nx.studio.shots.autosync.v1')`)) === '1' && payloadKey(localShots[0]) === payloadKey(onScene.scene.shots[0]) && (await logs(cdp)).includes('已自动同步 1 个镜头到场景 shots') && (await cdp.evaluate(`document.querySelector('#shot-autosync-toggle')?.checked`)) === true, JSON.stringify({ local: localShots[0].name, scene: onScene.scene.shots[0].name }));

  // ── record a second shot while on → auto apply ───────────────────────────
  let beforeRev = (await readScene()).revision;
  await fillName(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, '2 local shots', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  let scene = await waitScene((s) => s.revision > beforeRev && sceneShots(s).length === 2, 'auto-sync after record 2', 60000);
  await waitIdle(cdp);
  localShots = await shotStore(cdp, key);
  const id2 = localShots[1].id;
  check('record with auto-sync on applies one `set shots` (rev+1, scene.shots 2 = local both, log 已自动同步 2 个镜头)', scene.revision === beforeRev + 1 && payloadKey(localShots[0]) === payloadKey(scene.scene.shots[0]) && payloadKey(localShots[1]) === payloadKey(scene.scene.shots[1]) && localShots[1].name === '近景' && (await logs(cdp)).includes('已自动同步 2 个镜头到场景 shots')); 
  screenshots.synced = await cdp.screenshot('shot-autosync-synced.png');

  // ── rename → auto apply; reorder → auto apply; delete → auto apply ────────
  beforeRev = (await readScene()).revision;
  await click(cdp, `.shot-rename[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'rename form', `!!document.querySelector('#shot-rename-input')`, 6000);
  await fillName(cdp, '#shot-rename-input', '广角');
  await click(cdp, '#shot-rename-save');
  scene = await waitScene((s) => s.revision > beforeRev && sceneShots(s)[0]?.name === '广角', 'auto-sync rename', 60000);
  await waitIdle(cdp);
  check('rename with auto-sync on writes scene.shots[0].name=广角 (rev+1)', scene.revision === beforeRev + 1 && sceneShots(scene)[0].name === '广角' && (await readScene()).revision === scene.revision);

  beforeRev = (await readScene()).revision;
  await click(cdp, `.shot-move[data-shot-id="${id2}"][data-direction="up"]`);
  scene = await waitScene((s) => s.revision > beforeRev && sceneShots(s)[0]?.name === '近景', 'auto-sync reorder', 60000);
  await waitIdle(cdp);
  let names = await namesInDom(cdp);
  check('reorder with auto-sync on applies new order [近景, 广角] to scene.shots and DOM', JSON.stringify(sceneShots(scene).map((s) => s.name)) === JSON.stringify(['近景', '广角']) && JSON.stringify(names) === JSON.stringify(['1. 近景', '2. 广角']) && (await syncNote(cdp)).includes('一致'), JSON.stringify({ names, scene: sceneShots(scene).map((s) => s.name) }));

  beforeRev = (await readScene()).revision;
  await click(cdp, `.shot-delete[data-shot-id="${id2}"]`);
  scene = await waitScene((s) => s.revision > beforeRev && sceneShots(s).length === 1 && sceneShots(s)[0]?.name === '广角', 'auto-sync delete', 60000);
  await waitIdle(cdp);
  localShots = await shotStore(cdp, key);
  check('delete with auto-sync on removes the shot from scene.shots (1 left: 广角) and local matches', localShots.length === 1 && localShots[0].name === '广角' && sceneShots(scene).length === 1 && shotPayloadMatches(localShots[0], sceneShots(scene)[0]) && (await syncNote(cdp)).includes('一致'));

  // ── reload: toggle pref + synced shots persist ───────────────────────────
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'autosync state persisted after reload', `document.querySelector('#shot-autosync-toggle')?.checked === true && document.querySelectorAll('.shot-item').length === 1 && document.querySelector('#shot-sync-note')?.textContent.includes('与场景 shots 一致')`, 10000);
  localShots = await shotStore(cdp, key);
  check('after reload: auto-sync toggle stays checked (pref), 1 local shot (广角) and scene.shots still match', localShots.length === 1 && localShots[0].name === '广角' && sceneShots(await readScene()).length === 1 && (await cdp.evaluate(`localStorage.getItem('nx.studio.shots.autosync.v1')`)) === '1');

  // ── turn off: new shot stays local/dirty, no auto apply ───────────────────
  await toggle(cdp);
  await waitFor(cdp, 'pref off', `localStorage.getItem('nx.studio.shots.autosync.v1') === '0' && document.querySelector('#shot-autosync-toggle')?.checked === false`, 5000);
  const revBeforeOffRecord = (await readScene()).revision;
  await fillName(cdp, '#shot-name-input', '关闭后');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'third local shot after off', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  await sleep(700);
  const offState = { rev: (await readScene()).revision, sceneCount: sceneShots(await readScene()).length, note: await syncNote(cdp) };
  localShots = await shotStore(cdp, key);
  check('auto-sync off again: new record stays local (2 local, scene still 1, rev unchanged, note 不一致 1 处差异)', localShots.length === 2 && offState.rev === revBeforeOffRecord && offState.sceneCount === 1 && offState.note.includes('本地与场景不一致') && offState.note.includes('1 处差异'), JSON.stringify(offState));

  // ── re-enable → pending mismatch auto-synced ─────────────────────────────
  await toggle(cdp);
  scene = await waitScene((s) => s.revision > revBeforeOffRecord && sceneShots(s).length === 2, 're-enable syncs pending', 60000);
  await waitIdle(cdp);
  localShots = await shotStore(cdp, key);
  check('re-enabling auto-sync writes the pending mismatch (scene.shots 2 = local; rev+1; note synced; log 已自动同步 2 个镜头)', sceneShots(scene).length === 2 && shotPayloadMatches(localShots[0], sceneShots(scene)[0]) && shotPayloadMatches(localShots[1], sceneShots(scene)[1]) && (await syncNote(cdp)).includes('一致') && (await logs(cdp)).includes('已自动同步 2 个镜头到场景 shots'));

  // ── delete all with auto-sync on → clears scene.shots (set shots=[]) ─────
  for (const id of localShots.map((shot) => shot.id)) {
    beforeRev = (await readScene()).revision;
    await click(cdp, `.shot-delete[data-shot-id="${id}"]`);
    scene = await waitScene((s) => s.revision > beforeRev, 'auto-sync delete all', 60000);
    await waitIdle(cdp);
  }
  localShots = await shotStore(cdp, key);
  const clearedScene = await readScene();
  check('deleting the last shots with auto-sync on clears scene.shots (0) + local empty, note synced, log 已自动同步 0 个镜头/清空', (localShots === null || localShots.length === 0) && sceneShots(clearedScene).length === 0 && (await syncNote(cdp)).includes('一致') && (await logs(cdp)).includes('已自动同步 0 个镜头到场景 shots'), JSON.stringify({ localShots: localShots?.length ?? 0, scene: sceneShots(clearedScene).length }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'shot-autosync-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT SHOT AUTOSYNC E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL shot auto-sync E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SHOT AUTOSYNC E2E pass=${checks.length - failed} fail=${failed}`);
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

function shotPayloadMatches(localShot, sceneShot) {
  return !!localShot && !!sceneShot && payloadKey(localShot) === payloadKey(sceneShot);
}
