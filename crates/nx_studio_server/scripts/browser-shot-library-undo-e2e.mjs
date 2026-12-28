#!/usr/bin/env node
/**
 * browser-shot-library-undo-e2e.mjs — real-Chrome E2E for P2-51:
 * local camera-shot library undo/redo (in-memory, per scene key, max 50).
 *
 * Every local shot-library mutation (record, delete, rename, update pose,
 * duplicate, reorder, duration, fade override, load from scene) records the
 * previous list on an in-memory undo stack; `#shot-undo` / `#shot-redo` in the
 * shot scene row restore/reapply it. Scene applies (写入场景 / auto-sync /
 * 跳转镜头) stay on the server SceneStore undo stack. The local history is
 * cleared on reload and when the scene key changes (e.g. current project
 * rename); a new local mutation clears the redo stack.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-shot-library-undo-e2e.mjs http://127.0.0.1:4145
 *
 * Verifies:
 *   - fresh: #shot-undo/#shot-redo exist, both disabled, titles mention 仅本机
 *     镜头库 / 最多 50 步; 0 shots
 *   - record shot 1 → undo enabled, redo disabled, 1 in localStorage, rev 0
 *   - F frame-selected moves camera (rev 1); record 近景 → 2 shots, rev stays 1
 *   - undo record → 1 shot (镜头 1), redo enabled, transcript 已撤销镜头库操作
 *     「记录镜头」：恢复 1 个镜头, camera/rev unchanged; redo → 2 shots,
 *     redo disabled, transcript 已重做镜头库操作「记录镜头」：2 个镜头
 *   - rename 近景→特写 undo/redo; duration 1.5→1.2 undo/redo; fade 0.8 / none
 *     undo/redo; update view (shot 1 pose → current camera) undo/redo;
 *     duplicate undo/redo; move down undo/redo; delete copy undo/redo
 *   - each step logs 已撤销/已重做镜头库操作「<label>」; scene revision stays 1
 *     and camera/scene entities are untouched by local undo/redo
 *   - reload: local shots persist (2, names 镜头 1 + 特写), history cleared
 *     (both buttons disabled), revision still 1
 *   - new mutation after undo clears redo: record → 3, undo → 2 (redo enabled),
 *     record again → 3 (redo disabled, undo enabled)
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9385), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4145').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9385);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/shot-library-undo-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });

const STORE_KEY = 'nx.studio.shots.v1';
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
  await sleep(170);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); if (!node) throw new Error('missing input'); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function change(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); if (!node) throw new Error('missing control'); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await sleep(120);
}
async function pressKey(cdp, key) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }))`);
  await sleep(200);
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
async function shotStore(cdp, key) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); return raw?.scenes?.[${JSON.stringify(key)}] ?? null; } catch { return null; } })()`);
}
async function shotNames(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('.shot-item .shot-jump strong')).map((n) => n.textContent.trim())`);
}
async function tail(cdp, n = 4) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-${n}).map((n) => n.textContent.trim()).join(' | ')`);
}
async function buttonState(cdp) {
  return cdp.evaluate(`({ undoDisabled: document.querySelector('#shot-undo')?.disabled, redoDisabled: document.querySelector('#shot-redo')?.disabled, undoTitle: document.querySelector('#shot-undo')?.title ?? '', redoTitle: document.querySelector('#shot-redo')?.title ?? '' })`);
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== shot library undo/redo E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);
  const state0 = await readState();
  const key = String(state0.scene_summary?.id ?? state0.server?.scene_summary?.id ?? '');
  const base = await readScene();
  const cam0 = camOf(base);
  const entities0 = JSON.stringify(base.scene.entities);

  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'shot section + undo/redo buttons', `!!document.querySelector('#shot-record') && !!document.querySelector('#shot-undo') && !!document.querySelector('#shot-redo')`, 10000);
  const fresh = await buttonState(cdp);
  check('fresh: #shot-undo/#shot-redo exist and are disabled; titles mention 仅本机镜头库 and 最多 50 步; 0 shots', fresh.undoDisabled === true && fresh.redoDisabled === true && fresh.undoTitle.includes('仅本机镜头库') && fresh.undoTitle.includes('最多 50 步') && fresh.redoTitle.includes('仅本机镜头库') && (await shotNames(cdp)).length === 0, JSON.stringify(fresh));

  // ── record shot 1 → undo enabled ───────────────────────────────────────────
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 1 recorded', `document.querySelectorAll('.shot-item').length === 1`, 6000);
  let shots = await shotStore(cdp, key);
  const id1 = shots[0].id;
  const afterRecord1 = await buttonState(cdp);
  check('record shot 1: 1 shot (镜头 1), undo enabled, redo disabled, title says 可撤销 1 步; localStorage 1; revision 0', shots.length === 1 && id1 && afterRecord1.undoDisabled === false && afterRecord1.redoDisabled === true && afterRecord1.undoTitle.includes('当前可撤销 1 步') && (await readScene()).revision === 0 && (await tail(cdp, 3)).includes('已记录镜头「镜头 1」'), JSON.stringify({ afterRecord1, tail: await tail(cdp, 3) }));

  // ── F changes camera (rev 1); record 近景 → 2 shots ────────────────────────
  await pressKey(cdp, 'f');
  const framed = await waitScene((scene) => scene.revision >= 1 && !camEqual(camOf(scene), cam0), 'F frame-selected moves camera', 90000);
  await waitIdle(cdp);
  const cam1 = camOf(framed);
  const entitiesAfterF = JSON.stringify(framed.scene.entities);
  const baseRev = framed.revision;
  await fill(cdp, '#shot-name-input', '近景');
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'shot 2 recorded', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  shots = await shotStore(cdp, key);
  const id2 = shots[1].id;
  check('record 近景 after F: 2 shots (镜头 1 + 近景), localStorage 2, scene revision stays at F rev 1', shots.length === 2 && shots[0].name === '镜头 1' && shots[1].name === '近景' && id2 && (await readScene()).revision === baseRev, JSON.stringify({ names: shots.map((s) => s.name), baseRev }));

  // ── undo / redo record ─────────────────────────────────────────────────────
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo record → 1 shot', `document.querySelectorAll('.shot-item').length === 1 && (() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).length === 1; } catch { return false; } })()`, 8000);
  const undoRecord = { state: await buttonState(cdp), names: await shotNames(cdp), tail: await tail(cdp, 4), rev: (await readScene()).revision, cam: camOf(await readScene()) };
  check('undo 「记录镜头」: 1 shot (镜头 1), localStorage 1, redo enabled, transcript 已撤销镜头库操作「记录镜头」：恢复 1 个镜头…可重做, rev 1 and camera still cam1', JSON.stringify(undoRecord.names) === JSON.stringify(['1. 镜头 1']) && undoRecord.state.undoDisabled === false && undoRecord.state.redoDisabled === false && undoRecord.state.redoTitle.includes('当前可重做 1 步') && undoRecord.tail.includes('已撤销镜头库操作「记录镜头」：恢复 1 个镜头') && undoRecord.rev === baseRev && camEqual(undoRecord.cam, cam1), JSON.stringify(undoRecord));
  await cdp.screenshot('shot-library-undo.png');
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo record → 2 shots', `document.querySelectorAll('.shot-item').length === 2 && (() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).length === 2; } catch { return false; } })()`, 8000);
  const redoRecord = { state: await buttonState(cdp), names: await shotNames(cdp), tail: await tail(cdp, 4), rev: (await readScene()).revision };
  check('redo 「记录镜头」: 2 shots (镜头 1 + 近景), localStorage 2, redo disabled, transcript 已重做镜头库操作「记录镜头」：2 个镜头, rev 1', JSON.stringify(redoRecord.names) === JSON.stringify(['1. 镜头 1', '2. 近景']) && redoRecord.state.redoDisabled === true && redoRecord.state.undoDisabled === false && redoRecord.tail.includes('已重做镜头库操作「记录镜头」：2 个镜头') && redoRecord.rev === baseRev, JSON.stringify(redoRecord));
  await cdp.screenshot('shot-library-redo.png');

  // ── rename undo/redo ───────────────────────────────────────────────────────
  await click(cdp, `.shot-rename[data-shot-id="${id2}"]`);
  await waitFor(cdp, 'rename form', `document.querySelector('#shot-rename-input')?.value === '近景'`, 6000);
  await fill(cdp, '#shot-rename-input', '特写');
  await click(cdp, '#shot-rename-save');
  await waitFor(cdp, 'renamed 特写', `document.querySelector('.shot-item[data-shot-id="${id2}"] .shot-jump strong')?.textContent.trim() === '2. 特写'`, 6000);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo rename → 近景', `document.querySelector('.shot-item[data-shot-id="${id2}"] .shot-jump strong')?.textContent.trim() === '2. 近景'`, 6000);
  const undoRename = { storage: (await shotStore(cdp, key))[1]?.name, tail: await tail(cdp, 3) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo rename → 特写', `document.querySelector('.shot-item[data-shot-id="${id2}"] .shot-jump strong')?.textContent.trim() === '2. 特写'`, 6000);
  const redoRename = { storage: (await shotStore(cdp, key))[1]?.name, tail: await tail(cdp, 3) };
  check('rename 近景→特写 undo/redo: 近景 then 特写 in UI + localStorage; transcripts 撤销/重做「重命名镜头」', undoRename.storage === '近景' && undoRename.tail.includes('已撤销镜头库操作「重命名镜头」') && redoRename.storage === '特写' && redoRename.tail.includes('已重做镜头库操作「重命名镜头」'), JSON.stringify({ undoRename, redoRename }));

  // ── duration undo/redo ─────────────────────────────────────────────────────
  await change(cdp, `.shot-duration[data-shot-id="${id2}"]`, '1.2');
  await waitFor(cdp, 'duration 1.2', `(() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)})?.duration_s) === 1.2; } catch { return false; } })()`, 6000);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo duration → 1.5', `(() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)})?.duration_s) === 1.5; } catch { return false; } })()`, 6000);
  const undoDuration = { value: (await shotStore(cdp, key))[1]?.duration_s, tail: await tail(cdp, 3) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo duration → 1.2', `(() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)})?.duration_s) === 1.2; } catch { return false; } })()`, 6000);
  const redoDuration = { value: (await shotStore(cdp, key))[1]?.duration_s, tail: await tail(cdp, 3), input: await cdp.evaluate(`document.querySelector('.shot-duration[data-shot-id="${id2}"]')?.value`) };
  check('duration 1.5→1.2 undo/redo: 1.5 then 1.2 in localStorage + input; transcripts 撤销/重做「修改时长」', undoDuration.value === 1.5 && undoDuration.tail.includes('已撤销镜头库操作「修改时长」') && redoDuration.value === 1.2 && redoDuration.input === '1.2' && redoDuration.tail.includes('已重做镜头库操作「修改时长」'), JSON.stringify({ undoDuration, redoDuration }));

  // ── fade override undo/redo ────────────────────────────────────────────────
  await change(cdp, `.shot-fade-override[data-shot-id="${id2}"]`, '0.8');
  await waitFor(cdp, 'fade 0.8', `(() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)})?.fade_s) === 0.8; } catch { return false; } })()`, 6000);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo fade → absent', `(() => { try { return !('fade_s' in (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)}) ?? {})); } catch { return false; } })()`, 6000);
  const undoFade = { has: 'fade_s' in ((await shotStore(cdp, key))[1] ?? {}), tail: await tail(cdp, 3), select: await cdp.evaluate(`document.querySelector('.shot-fade-override[data-shot-id="${id2}"]')?.value`) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo fade → 0.8', `(() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id2)})?.fade_s) === 0.8; } catch { return false; } })()`, 6000);
  const redoFade = { value: (await shotStore(cdp, key))[1]?.fade_s, tail: await tail(cdp, 3), select: await cdp.evaluate(`document.querySelector('.shot-fade-override[data-shot-id="${id2}"]')?.value`) };
  check('fade override → 0.8 undo/redo: key removed (select 跟随全局) then 0.8 restored; transcripts 撤销/重做「修改跨淡覆盖」', undoFade.has === false && undoFade.select === '' && undoFade.tail.includes('已撤销镜头库操作「修改跨淡覆盖」') && redoFade.value === 0.8 && redoFade.select === '0.8' && redoFade.tail.includes('已重做镜头库操作「修改跨淡覆盖」'), JSON.stringify({ undoFade, redoFade }));

  // ── update view undo/redo ──────────────────────────────────────────────────
  await click(cdp, `.shot-update[data-shot-id="${id1}"]`);
  await waitFor(cdp, 'shot 1 updated to cam1', `(() => { try { const s = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id1)}); return !!s && JSON.stringify(s.translation) === ${JSON.stringify(JSON.stringify(cam1.translation))} && JSON.stringify(s.rotation) === ${JSON.stringify(JSON.stringify(cam1.rotation))}; } catch { return false; } })()`, 6000);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo update view → cam0', `(() => { try { const s = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id1)}); return !!s && JSON.stringify(s.translation) === ${JSON.stringify(JSON.stringify(cam0.translation))} && JSON.stringify(s.rotation) === ${JSON.stringify(JSON.stringify(cam0.rotation))}; } catch { return false; } })()`, 6000);
  const undoUpdate = { tail: await tail(cdp, 3), rev: (await readScene()).revision };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo update view → cam1', `(() => { try { const s = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}]?.find((s) => s.id === ${JSON.stringify(id1)}); return !!s && JSON.stringify(s.translation) === ${JSON.stringify(JSON.stringify(cam1.translation))} && JSON.stringify(s.rotation) === ${JSON.stringify(JSON.stringify(cam1.rotation))}; } catch { return false; } })()`, 6000);
  const redoUpdate = { tail: await tail(cdp, 3), rev: (await readScene()).revision };
  check('更新视角 (shot 1 pose cam0→cam1) undo/redo: cam0 then cam1 in localStorage; transcripts 撤销/重做「更新视角」; scene rev stays 1', undoUpdate.rev === baseRev && redoUpdate.rev === baseRev && camEqual((await shotStore(cdp, key))[0], cam1) && undoUpdate.tail.includes('已撤销镜头库操作「更新视角」') && redoUpdate.tail.includes('已重做镜头库操作「更新视角」'), JSON.stringify({ undoUpdate, redoUpdate }));

  // ── duplicate undo/redo ────────────────────────────────────────────────────
  await click(cdp, `.shot-duplicate[data-shot-id="${id2}"]`);
  await waitFor(cdp, 'duplicate → 3 shots', `document.querySelectorAll('.shot-item').length === 3`, 6000);
  shots = await shotStore(cdp, key);
  const copyId = shots[2]?.id;
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo duplicate → 2 shots', `document.querySelectorAll('.shot-item').length === 2 && (() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).length === 2; } catch { return false; } })()`, 6000);
  const undoDup = { names: await shotNames(cdp), tail: await tail(cdp, 3) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo duplicate → 3 shots', `document.querySelectorAll('.shot-item').length === 3`, 6000);
  const redoDup = { names: await shotNames(cdp), storage: (await shotStore(cdp, key)).map((s) => s.id), tail: await tail(cdp, 3) };
  check('duplicate shot 2 undo/redo: 3→2→3 shots; copy id restored on redo; transcripts 撤销/重做「复制镜头」', !!copyId && undoDup.names.length === 2 && undoDup.tail.includes('已撤销镜头库操作「复制镜头」') && redoDup.names.length === 3 && redoDup.storage.includes(copyId) && redoDup.tail.includes('已重做镜头库操作「复制镜头」'), JSON.stringify({ copyId, undoDup, redoDup }));

  // ── move undo/redo ─────────────────────────────────────────────────────────
  const orderBeforeMove = (await shotStore(cdp, key)).map((s) => s.id);
  await click(cdp, `.shot-move[data-shot-id="${id2}"][data-direction="down"]`);
  await waitFor(cdp, 'move shot 2 down', `document.querySelectorAll('.shot-item').length === 3 && (() => { try { const ids = (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).map((s) => s.id); return ids[0] === ${JSON.stringify(id1)} && ids[1] === ${JSON.stringify(copyId)} && ids[2] === ${JSON.stringify(id2)}; } catch { return false; } })()`, 6000);
  const afterMove = (await shotStore(cdp, key)).map((s) => s.id);
  const afterMoveNames = await shotNames(cdp);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo move → original order', `(() => { try { const ids = (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).map((s) => s.id); return JSON.stringify(ids) === ${JSON.stringify(JSON.stringify(orderBeforeMove))}; } catch { return false; } })()`, 6000);
  const undoMove = { order: (await shotStore(cdp, key)).map((s) => s.id), tail: await tail(cdp, 3) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo move → moved order', `(() => { try { const ids = (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).map((s) => s.id); return JSON.stringify(ids) === ${JSON.stringify(JSON.stringify(afterMove))}; } catch { return false; } })()`, 6000);
  const redoMove = { order: (await shotStore(cdp, key)).map((s) => s.id), tail: await tail(cdp, 3) };
  check('move shot 2 down undo/redo: order [id1,id2,copy]→[id1,copy,id2]→original→moved; list names follow; transcripts 撤销/重做「移动镜头」', JSON.stringify(orderBeforeMove) === JSON.stringify([id1, id2, copyId]) && JSON.stringify(afterMove) === JSON.stringify([id1, copyId, id2]) && JSON.stringify(afterMoveNames) === JSON.stringify(['1. 镜头 1', '2. 特写 副本', '3. 特写']) && JSON.stringify(undoMove.order) === JSON.stringify([id1, id2, copyId]) && undoMove.tail.includes('已撤销镜头库操作「移动镜头」') && JSON.stringify(redoMove.order) === JSON.stringify([id1, copyId, id2]) && redoMove.tail.includes('已重做镜头库操作「移动镜头」'), JSON.stringify({ orderBeforeMove, afterMove, afterMoveNames, undoMove, redoMove }));

  // ── delete undo/redo ───────────────────────────────────────────────────────
  await click(cdp, `.shot-delete[data-shot-id="${copyId}"]`);
  await waitFor(cdp, 'delete copy → 2 shots', `document.querySelectorAll('.shot-item').length === 2`, 6000);
  const afterDelete = { order: (await shotStore(cdp, key)).map((s) => s.id), names: await shotNames(cdp) };
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo delete → 3 shots', `document.querySelectorAll('.shot-item').length === 3 && (() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).some((s) => s.id === ${JSON.stringify(copyId)}); } catch { return false; } })()`, 6000);
  const undoDelete = { order: (await shotStore(cdp, key)).map((s) => s.id), tail: await tail(cdp, 3) };
  await click(cdp, '#shot-redo');
  await waitFor(cdp, 'redo delete → 2 shots', `document.querySelectorAll('.shot-item').length === 2 && (() => { try { return (JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null')?.scenes?.[${JSON.stringify(key)}] ?? []).length === 2; } catch { return false; } })()`, 6000);
  const redoDelete = { order: (await shotStore(cdp, key)).map((s) => s.id), names: await shotNames(cdp), tail: await tail(cdp, 3) };
  check('delete copy undo/redo: 3→2→3→2; copy vanishes and is restored then removed; transcripts 撤销/重做「删除镜头」; final order [id1,id2]', JSON.stringify(afterDelete.order) === JSON.stringify([id1, id2]) && JSON.stringify(undoDelete.order) === JSON.stringify([id1, copyId, id2]) && undoDelete.tail.includes('已撤销镜头库操作「删除镜头」') && JSON.stringify(redoDelete.order) === JSON.stringify([id1, id2]) && redoDelete.tail.includes('已重做镜头库操作「删除镜头」'), JSON.stringify({ afterDelete, undoDelete, redoDelete }));

  const afterAll = { rev: (await readScene()).revision, cam: camOf(await readScene()), entities: JSON.stringify((await readScene()).scene.entities), syncNote: await cdp.evaluate(`document.querySelector('#shot-sync-note')?.textContent.trim() ?? ''`), state: await buttonState(cdp) };
  check('local undo/redo never touched the scene: revision still 1, camera cam1, entities identical to post-F scene, sync note still shows mismatch; undo enabled, redo disabled', afterAll.rev === baseRev && camEqual(afterAll.cam, cam1) && afterAll.entities === entitiesAfterF && afterAll.syncNote.includes('不一致') && afterAll.state.undoDisabled === false && afterAll.state.redoDisabled === true, JSON.stringify({ rev: afterAll.rev, cam: afterAll.cam, syncNote: afterAll.syncNote, undoDisabled: afterAll.state.undoDisabled, redoDisabled: afterAll.state.redoDisabled }));
  await cdp.evaluate(`document.querySelector('.shot-scene-row')?.scrollIntoView({ block: 'start' })`);
  await sleep(250);
  await cdp.screenshot('shot-library-final.png');

  // ── reload: local shots persist, history cleared ───────────────────────────
  await cdp.evaluate(`window.__beforeReload = true`);
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit (new page)', `window.__beforeReload === undefined && document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, '2 persisted shots after reload', `document.querySelectorAll('.shot-item').length === 2 && !!document.querySelector('#shot-undo') && !!document.querySelector('#shot-redo')`, 12000);
  const reloaded = { names: await shotNames(cdp), store: await shotStore(cdp, key), state: await buttonState(cdp), rev: (await readScene()).revision };
  check('reload: 2 local shots persist (镜头 1 with cam1 pose + 特写 1.2 s / fade 0.8); local history cleared (undo/redo disabled); revision still 1', JSON.stringify(reloaded.names) === JSON.stringify(['1. 镜头 1', '2. 特写']) && reloaded.store.length === 2 && reloaded.store[1].duration_s === 1.2 && reloaded.store[1].fade_s === 0.8 && camEqual(reloaded.store[0], cam1) && reloaded.state.undoDisabled === true && reloaded.state.redoDisabled === true && reloaded.rev === baseRev, JSON.stringify({ names: reloaded.names, state: reloaded.state, rev: reloaded.rev, durations: reloaded.store.map((s) => s.duration_s), fades: reloaded.store.map((s) => s.fade_s) }));

  // ── new mutation after undo clears the redo stack ──────────────────────────
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'record third shot → 3', `document.querySelectorAll('.shot-item').length === 3`, 6000);
  await click(cdp, '#shot-undo');
  await waitFor(cdp, 'undo record → 2 + redo enabled', `document.querySelectorAll('.shot-item').length === 2 && document.querySelector('#shot-redo')?.disabled === false`, 6000);
  const beforeNew = { state: await buttonState(cdp), names: await shotNames(cdp), tail: await tail(cdp, 3) };
  await click(cdp, '#shot-record');
  await waitFor(cdp, 'new record → 3', `document.querySelectorAll('.shot-item').length === 3`, 6000);
  const afterNew = { state: await buttonState(cdp), names: await shotNames(cdp), store: await shotStore(cdp, key), rev: (await readScene()).revision };
  check('a new local mutation after undo clears the redo stack: 3→2 (undo now disabled, redo enabled)→record → 3, redo disabled, undo enabled, localStorage 3, rev still 1', beforeNew.state.redoDisabled === false && beforeNew.state.undoDisabled === true && JSON.stringify(beforeNew.names) === JSON.stringify(['1. 镜头 1', '2. 特写']) && beforeNew.tail.includes('已撤销镜头库操作「记录镜头」') && afterNew.state.redoDisabled === true && afterNew.state.undoDisabled === false && JSON.stringify(afterNew.names) === JSON.stringify(['1. 镜头 1', '2. 特写', '3. 镜头 3']) && afterNew.store.length === 3 && afterNew.rev === baseRev, JSON.stringify({ beforeNew, afterNew: { state: afterNew.state, names: afterNew.names, count: afterNew.store.length, rev: afterNew.rev } }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'shot-library-undo-e2e-result.json'), `${JSON.stringify({ base: BASE, key, id1, id2, copyId, checks }, null, 2)}\n`);
  console.log(`RESULT SHOT LIBRARY UNDO E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL shot library undo E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT SHOT LIBRARY UNDO E2E pass=${checks.length - failed} fail=${failed}`);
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
