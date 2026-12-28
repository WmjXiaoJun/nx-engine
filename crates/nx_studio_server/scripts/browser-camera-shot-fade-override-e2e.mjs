#!/usr/bin/env node
/**
 * browser-camera-shot-fade-override-e2e.mjs — real-Chrome E2E for P2-48:
 * per-shot crossfade override (`CameraShot.fade_s`, 0..2 s).
 *
 * Each shot row gets a `跨淡` select: 跟随全局 / 硬切 0 s / 0.2 / 0.35 / 0.8 /
 * 1.2 s. `fade_s` is optional in localStorage and in scene `shots[]`:
 * absent/null = follow the global `#shot-fade` preference; 0 = hard cut for
 * the transition into that shot; 0.2 = 200 ms fade. The override applies only
 * when the shot sequence enters that shot (first shot never fades), and is
 * written/loaded with the scene (and so with a saved project).
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-shot-fade-override-e2e.mjs http://127.0.0.1:4148
 *
 * Verifies:
 *   - four seeded shots show per-row override selects: '', '0.2', '0', ''
 *     (follow / 0.2 s / hard cut / follow); global #shot-fade = 0.8
 *   - changing a row to 1.2 writes localStorage + transcript; back to follow
 *     removes fade_s + records 跟随全局
 *   - 写入场景: one apply, scene.shots[1].fade_s=0.2, scene.shots[2].fade_s=0
 *     (explicit zero preserved), shots[0]/[3] omit fade_s
 *   - 从场景载入 restores the overrides (local B back from 0.35 to 0.2)
 *   - sequence play with global 0.8: overlay inserted exactly twice — into
 *     shot 2 (override 0.2 → fade span < 450 ms) and shot 4 (follow global →
 *     fade span > 550 ms); no overlay for shot 1 or shot 3 (override 0 → hard
 *     cut); camera lands on shot 4, revision +4, transcript completes, select
 *     values survive the re-render
 *   - hand-crafted API apply with fade_s=2.5 is rejected 422 (C_VALIDATION,
 *     path shots[0].fade_s) without changing the scene revision
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9382), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4148').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9382);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-shot-fade-override-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });

const STORE_KEY = 'nx.studio.shots.v1';
const FADE_KEY = 'nx.studio.shots.crossfade.v1';
const AUTOSYNC_KEY = 'nx.studio.shots.autosync.v1';
const SHOT_A = 'shot-ov-a';
const SHOT_B = 'shot-ov-b';
const SHOT_C = 'shot-ov-c';
const SHOT_D = 'shot-ov-d';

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
  await sleep(150);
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
function poseOf(shot) {
  return { id: shot.cameraId, translation: shot.translation, rotation: shot.rotation };
}
function playIndex(playState) {
  const match = String(playState ?? '').match(/镜头\s+(\d+)\/(\d+)/);
  return match ? Number(match[1]) : null;
}

/** In-page probe: overlay state, play state, viewport image, observer count. */
const PROBE = `(() => {
  const overlay = document.querySelector('#shot-fade-overlay');
  const oimg = overlay ? overlay.querySelector('img') : null;
  const vimg = document.querySelector('#viewport-image');
  const hash = (img) => {
    try {
      if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight) return null;
      const canvas = document.createElement('canvas');
      canvas.width = 48;
      canvas.height = 48;
      const ctx = canvas.getContext('2d');
      ctx.drawImage(img, 0, 0, 48, 48);
      const data = ctx.getImageData(0, 0, 48, 48).data;
      let h = 2166136261;
      for (let i = 0; i < data.length; i += 4) {
        h = Math.imul(h ^ data[i], 16777619) >>> 0;
        h = Math.imul(h ^ data[i + 1], 16777619) >>> 0;
        h = Math.imul(h ^ data[i + 2], 16777619) >>> 0;
      }
      return h;
    } catch { return null; }
  };
  return {
    present: !!overlay,
    opacity: overlay ? Number(getComputedStyle(overlay).opacity) : null,
    overlaySrcPng: !!oimg && String(oimg.src || '').startsWith('data:image/png'),
    overlayW: oimg ? oimg.naturalWidth : 0,
    overlayH: oimg ? oimg.naturalHeight : 0,
    overlayHash: hash(oimg),
    viewSrc: vimg ? String(vimg.currentSrc || vimg.src || '') : '',
    viewComplete: !!vimg && vimg.complete && vimg.naturalWidth > 0,
    viewHash: hash(vimg),
    playState: document.querySelector('#shot-play-state')?.textContent?.trim() ?? '',
    playDisabled: document.querySelector('#shot-play')?.disabled ?? null,
    fadeSeen: Number(window.__fadeSeen ?? 0),
  };
})()`;

function fadeStats(samples, index) {
  const list = samples.filter((sample) => sample.present && playIndex(sample.playState) === index);
  const opacities = list.map((sample) => sample.opacity).filter((value) => typeof value === 'number');
  const fadeStart = list.find((sample) => typeof sample.opacity === 'number' && sample.opacity < 0.98);
  const last = list[list.length - 1];
  const mid = list.filter((sample) => typeof sample.opacity === 'number' && sample.opacity > 0.05 && sample.opacity < 0.95);
  const low = list.filter((sample) => typeof sample.opacity === 'number' && sample.opacity < 0.35);
  return {
    count: list.length,
    spanMs: fadeStart && last ? last.t - fadeStart.t : null,
    maxOpacity: opacities.length ? Math.max(...opacities) : null,
    midCount: mid.length,
    lowCount: low.length,
    overlayDims: list[0] ? [list[0].overlayW, list[0].overlayH] : null,
    png: list.length > 0 && list.every((sample) => sample.overlaySrcPng),
    viewChangedUnderFade: mid.some((sample) => sample.viewComplete && sample.viewHash !== null && sample.overlayHash !== null && sample.viewHash !== sample.overlayHash),
  };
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
  console.log(`== camera shot fade override E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);

  const state = await readState();
  const key = String(state.scene_summary?.id ?? state.server?.scene_summary?.id ?? '');
  const baseScene = await readScene();
  const camA = camOf(baseScene);
  if (!key || !camA) throw new Error(`missing scene key/camera: ${JSON.stringify({ key, camA })}`);
  const at = (dx, dy, dz, rx, ry) => ({
    translation: [camA.translation[0] + dx, camA.translation[1] + dy, camA.translation[2] + dz],
    rotation: [camA.rotation[0] + rx, camA.rotation[1] + ry, camA.rotation[2]],
  });
  const now = new Date().toISOString();
  const shots = [
    { id: SHOT_A, name: '覆盖 A', cameraId: camA.id, ...at(0, 0, 0, 0, 0), duration_s: 0.2, createdAt: now },
    { id: SHOT_B, name: '覆盖 B', cameraId: camA.id, ...at(-3.0, 1.55, 3.0, -12, -26.8), duration_s: 0.2, fade_s: 0.2, createdAt: now },
    { id: SHOT_C, name: '覆盖 C', cameraId: camA.id, ...at(2.5, 2.4, 5.5, -16, -40), duration_s: 0.2, fade_s: 0, createdAt: now },
    { id: SHOT_D, name: '覆盖 D', cameraId: camA.id, ...at(-1.2, 0.5, 1.8, -6, -14), duration_s: 0.2, createdAt: now },
  ];
  const camB = poseOf(shots[1]);
  const camC = poseOf(shots[2]);
  const camD = poseOf(shots[3]);
  const store = { version: 1, scenes: { [key]: shots } };

  // ── seed 4 shots (B 0.2 s, C 0 s hard cut, A/D follow) + global 0.8 ──────
  await cdp.evaluate(`(() => { localStorage.setItem(${JSON.stringify(STORE_KEY)}, ${JSON.stringify(JSON.stringify(store))}); localStorage.setItem(${JSON.stringify(FADE_KEY)}, '0.8'); localStorage.removeItem(${JSON.stringify(AUTOSYNC_KEY)}); })()`);
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, '4 shots + per-shot fade selects', `document.querySelectorAll('.shot-item').length === 4 && document.querySelectorAll('.shot-fade-override').length === 4 && !!document.querySelector('#shot-fade')`, 12000);
  await waitFor(cdp, 'shot A viewport frame loaded', `(() => { const i = document.querySelector('#viewport-image'); return !!i && i.complete && i.naturalWidth === 640 && i.hidden === false; })()`, 20000);
  await sleep(350);

  const ui0 = await cdp.evaluate(`(() => {
    const pick = (sel) => Array.from(document.querySelectorAll(sel));
    const opts = (node) => Array.from(node.options).map((o) => ({ value: o.value, text: o.textContent.trim() }));
    return {
      globalFade: document.querySelector('#shot-fade')?.value,
      rows: pick('.shot-item').map((row) => {
        const select = row.querySelector('.shot-fade-override');
        return {
          name: row.querySelector('.shot-jump strong')?.textContent.trim(),
          value: select?.value,
          options: select ? opts(select) : [],
          label: select?.getAttribute('aria-label'),
          disabled: select?.disabled,
        };
      }),
    };
  })()`);
  const rowValues0 = ui0.rows.map((row) => row.value);
  check('4 shot rows expose 跨淡 selects: 跟随全局 / 0.2 s / 硬切 0 s / 跟随全局; global #shot-fade stays 0.8', JSON.stringify(rowValues0) === JSON.stringify(['', '0.2', '0', '']) && ui0.globalFade === '0.8' && ui0.rows.every((row) => Array.isArray(row.options) && row.options.map((o) => o.value).join(',') === ',0,0.2,0.35,0.8,1.2' && row.options[0].text === '跟随全局' && row.options[1].text.includes('硬切')), JSON.stringify({ globalFade: ui0.globalFade, rows: ui0.rows.map((row) => ({ name: row.name, value: row.value, options: row.options.map((o) => o.value) })) }));
  check('per-shot selects are labelled 镜头 N 跨淡覆盖 and are enabled before play', ui0.rows.every((row, index) => String(row.label).includes(`镜头 ${index + 1} 跨淡覆盖`) && row.disabled === false && /^[1-4]\. 覆盖 [A-D]$/.test(row.name)), JSON.stringify(ui0.rows.map((row) => ({ name: row.name, label: row.label, disabled: row.disabled }))));

  // ── UI change: D → 1.2 s, then back to follow-global ─────────────────────
  await cdp.evaluate(`(() => { const sel = document.querySelector('.shot-fade-override[data-shot-id="${SHOT_D}"]'); sel.value = '1.2'; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, 'D fade_s=1.2 in localStorage', `(() => { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); return raw?.scenes?.[${JSON.stringify(key)}]?.[3]?.fade_s === 1.2; })()`, 6000);
  await sleep(120);
  const changedD = await cdp.evaluate(`({ tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-1).map((n) => n.textContent.trim()).join(''), value: document.querySelector('.shot-fade-override[data-shot-id="${SHOT_D}"]')?.value })`);
  check('choosing 1.2 on shot D writes fade_s=1.2, selects 1.2 and logs 进入时跨淡：1.20 s', changedD.value === '1.2' && changedD.tail.includes('进入时跨淡：1.20 s') && changedD.tail.includes('覆盖全局 0.80 s'), JSON.stringify(changedD));
  await cdp.evaluate(`document.querySelector('.shot-list')?.scrollIntoView({ block: 'start' })`);
  await sleep(300);
  await cdp.screenshot('shot-fade-override-ui.png');
  await cdp.evaluate(`(() => { const sel = document.querySelector('.shot-fade-override[data-shot-id="${SHOT_D}"]'); sel.value = ''; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, 'D fade_s removed again', `(() => { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); const shot = raw?.scenes?.[${JSON.stringify(key)}]?.[3]; return !!shot && !('fade_s' in shot); })()`, 6000);
  await sleep(120);
  const clearedD = await cdp.evaluate(`({ tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-1).map((n) => n.textContent.trim()).join(''), value: document.querySelector('.shot-fade-override[data-shot-id="${SHOT_D}"]')?.value })`);
  check('choosing 跟随全局 removes fade_s from localStorage and logs 跟随全局', clearedD.value === '' && clearedD.tail.includes('跟随全局（当前 0.80 s）'), JSON.stringify(clearedD));

  // ── write to scene: fade_s round-trips, explicit 0 preserved, absent omitted ─
  const revBeforeWrite = (await readScene()).revision;
  await click(cdp, '#shot-write-scene');
  const written = await waitScene((scene) => scene.revision > revBeforeWrite && Array.isArray(scene.scene.shots) && scene.scene.shots.length === 4, 'write 4 shots with fade_s to scene', 90000);
  await waitIdle(cdp);
  const sceneShots = written.scene.shots;
  check('写入场景 (one apply, rev +1): scene.shots[1].fade_s=0.2, shots[2].fade_s=0 preserved, A/D omit fade_s', sceneShots[0].name === '覆盖 A' && !('fade_s' in sceneShots[0]) && sceneShots[1].fade_s === 0.2 && sceneShots[2].fade_s === 0 && 'fade_s' in sceneShots[2] && !('fade_s' in sceneShots[3]) && sceneShots.every((shot) => typeof shot.id === 'string' && typeof shot.camera_id === 'string' && Array.isArray(shot.translation) && Array.isArray(shot.rotation_euler_deg)), JSON.stringify(sceneShots.map((shot) => ({ id: shot.id, fade_s: shot.fade_s, has: 'fade_s' in shot }))));

  // ── scene → local: edit B locally to 0.35, then 从场景载入 restores 0.2 ────
  await cdp.evaluate(`(() => { const sel = document.querySelector('.shot-fade-override[data-shot-id="${SHOT_B}"]'); sel.value = '0.35'; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, 'B fade_s=0.35 locally', `(() => { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); return raw?.scenes?.[${JSON.stringify(key)}]?.[1]?.fade_s === 0.35; })()`, 6000);
  await sleep(120);
  const localBeforeLoad = await cdp.evaluate(`(() => { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); return raw?.scenes?.[${JSON.stringify(key)}]?.[1]?.fade_s ?? null; })()`);
  await click(cdp, '#shot-load-scene');
  await waitFor(cdp, 'load from scene restores B 0.2', `(() => { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(STORE_KEY)}) || 'null'); const list = raw?.scenes?.[${JSON.stringify(key)}]; return Array.isArray(list) && list[1]?.fade_s === 0.2 && list[2]?.fade_s === 0 && !('fade_s' in list[0]) && !('fade_s' in list[3]); })()`, 8000);
  await sleep(150);
  const afterLoad = await cdp.evaluate(`({ values: Array.from(document.querySelectorAll('.shot-fade-override')).map((s) => s.value), tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-1).map((n) => n.textContent.trim()).join('') })`);
  check('从场景载入 restores per-shot overrides from scene.shots (local B 0.35 → 0.2, C 0, A/D follow)', localBeforeLoad === 0.35 && JSON.stringify(afterLoad.values) === JSON.stringify(['', '0.2', '0', '']) && afterLoad.tail.includes('已从场景 shots 载入 4 个镜头'), JSON.stringify({ localBeforeLoad, afterLoad }));

  // ── sequence play: entry transition uses the entering shot's override ──────
  await cdp.evaluate(`(() => {
    window.__fadeSeen = 0;
    window.__fadeObserver?.disconnect?.();
    window.__fadeObserver = new MutationObserver((mutations) => {
      for (const mutation of mutations) {
        for (const node of mutation.addedNodes) {
          if (node.nodeType !== 1) continue;
          if (node.id === 'shot-fade-overlay' || node.matches?.('#shot-fade-overlay') || node.querySelector?.('#shot-fade-overlay')) window.__fadeSeen += 1;
        }
      }
    });
    window.__fadeObserver.observe(document.querySelector('#viewport-stage'), { childList: true, subtree: true });
  })()`);
  const playStartRev = (await readScene()).revision;
  const startCam = camOf(await readScene());
  await click(cdp, '#shot-play');
  const samples = [];
  let sawPlaying = false;
  let finished = false;
  const loopStarted = Date.now();
  while (Date.now() - loopStarted < 180000) {
    const sample = await cdp.evaluate(PROBE);
    sample.t = Date.now() - loopStarted;
    samples.push(sample);
    if (sample.playDisabled === true || sample.playState.length > 0) sawPlaying = true;
    if (sawPlaying && sample.playDisabled === false && sample.playState.length === 0 && !sample.present) { finished = true; break; }
    await sleep(22);
  }
  if (!finished) throw new Error('timed out waiting for 4-shot sequence playback to finish');
  await waitFor(cdp, 'completion transcript', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('镜头序列播放完成'))`, 8000);
  await waitFor(cdp, 'final image loaded and overlay gone', `(() => { const i = document.querySelector('#viewport-image'); return !!i && i.complete && i.naturalWidth === 640 && i.hidden === false && !document.querySelector('#shot-fade-overlay'); })()`, 20000);
  await waitIdle(cdp);
  await sleep(350);
  const finalProbe = await cdp.evaluate(PROBE);
  const finalScene = await readScene();
  const finalUi = await cdp.evaluate(`({ globalFade: document.querySelector('#shot-fade')?.value, values: Array.from(document.querySelectorAll('.shot-fade-override')).map((s) => s.value), tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ') })`);
  await cdp.evaluate(`document.querySelector('.shot-list')?.scrollIntoView({ block: 'start' })`);
  await sleep(300);
  await cdp.screenshot('shot-fade-override-done.png');

  const statB = fadeStats(samples, 2);
  const statC = fadeStats(samples, 3);
  const statD = fadeStats(samples, 4);
  const statA = fadeStats(samples, 1);
  const overlayIndices = [...new Set(samples.filter((s) => s.present).map((s) => playIndex(s.playState)))].sort();
  const sampleSummary = {
    totalSamples: samples.length,
    overlaySamples: samples.filter((s) => s.present).length,
    overlayIndices,
    fadeSeen: finalProbe.fadeSeen,
    A: statA,
    B: statB,
    C: statC,
    D: statD,
    firstCamera: startCam,
    finalCamera: camOf(finalScene),
    revDelta: finalScene.revision - playStartRev,
  };
  check('sequence applies all 4 shots and ends on shot D with revision +4, transcript completion and 0.8 global select intact', camEqual(camOf(finalScene), camD) && finalScene.revision >= playStartRev + 4 && finalUi.globalFade === '0.8' && finalUi.tail.includes('镜头序列播放完成') && finalProbe.present === false, JSON.stringify({ finalCamera: camOf(finalScene), rev: finalScene.revision, playStartRev, globalFade: finalUi.globalFade }));
  check('overlay is inserted exactly twice (observer=2): into shot B (0.2 s override) and shot D (follow global), never for shot A or shot C (0 s hard cut)', finalProbe.fadeSeen === 2 && JSON.stringify(overlayIndices) === JSON.stringify([2, 4]) && statA.count === 0 && statC.count === 0 && statB.count > 0 && statD.count > 0, JSON.stringify(sampleSummary));
  check('shot B (override 0.2 s) shows a 640×360 PNG snapshot at full opacity and fades in under ~0.45 s, not the 0.8 s global', statB.count > 0 && statB.png && statB.overlayDims[0] === 640 && statB.overlayDims[1] === 360 && statB.maxOpacity >= 0.98 && statB.spanMs !== null && statB.spanMs >= 80 && statB.spanMs <= 450 && statB.midCount >= 1 && statB.viewChangedUnderFade === true, JSON.stringify(statB));
  check('shot C (override 0 = hard cut) creates no overlay even though global is 0.8 s', statC.count === 0, JSON.stringify({ statC, overlayIndices, sampleSummary }));
  check('shot D (no override) follows global 0.8 s: full opacity → ≥2 intermediate opacities → below 0.35 before removal, span > 0.55 s', statD.count > 0 && statD.maxOpacity >= 0.98 && statD.midCount >= 2 && statD.lowCount >= 1 && statD.spanMs !== null && statD.spanMs >= 550 && statD.spanMs <= 1200 && statD.viewChangedUnderFade === true, JSON.stringify(statD));
  check('per-shot select values survive the sequence re-render (A/D follow, B 0.2, C 0)', JSON.stringify(finalUi.values) === JSON.stringify(['', '0.2', '0', '']), JSON.stringify({ values: finalUi.values }));

  // ── hand-crafted API apply with fade_s=2.5 is rejected (server validation) ─
  const apiBefore = await readScene();
  const badShots = apiBefore.scene.shots.map((shot, index) => (index === 0 ? { ...shot, fade_s: 2.5 } : { ...shot }));
  const applyRes = await fetch(`${BASE}/api/apply`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      ops: [{ op: 'set', path: 'shots', value: badShots }],
      expected_revision: apiBefore.revision,
      expected_generation: apiBefore.generation,
    }),
  });
  const applyText = await applyRes.text();
  let applyBody = null;
  try { applyBody = JSON.parse(applyText); } catch {}
  const apiAfter = await readScene();
  check('API apply with fade_s=2.5 is rejected 422 (C_VALIDATION, path shots[0].fade_s) and commits nothing', applyRes.status === 422 && String(applyBody?.code ?? '').includes('C_VALIDATION') && String(applyBody?.path ?? '') === 'shots[0].fade_s' && String(applyBody?.error ?? applyText).includes('fade_s must be in 0..=2') && apiAfter.revision === apiBefore.revision && JSON.stringify(apiAfter.scene.shots) === JSON.stringify(apiBefore.scene.shots), JSON.stringify({ status: applyRes.status, body: applyBody, before: apiBefore.revision, after: apiAfter.revision }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-shot-fade-override-e2e-result.json'), `${JSON.stringify({ base: BASE, key, shots, sampleSummary, samples: samples.filter((s) => s.present), checks }, null, 2)}\n`);
  console.log(`RESULT CAMERA SHOT FADE OVERRIDE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera shot fade override E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA SHOT FADE OVERRIDE E2E pass=${checks.length - failed} fail=${failed}`);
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
