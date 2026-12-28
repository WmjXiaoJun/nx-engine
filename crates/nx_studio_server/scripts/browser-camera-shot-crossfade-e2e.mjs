#!/usr/bin/env node
/**
 * browser-camera-shot-crossfade-e2e.mjs — real-Chrome E2E for P2-47: camera
 * shot sequence crossfade.
 *
 * During "播放镜头序列" the transition into each shot after the first captures
 * the old viewport frame, overlays it on #viewport-stage, applies the next shot
 * (one apply + render), waits for the new after.png to load, then fades the old
 * snapshot 0→1 opacity over the configured duration. 0 s = hard cut. The fade
 * preference (#shot-fade, default 0.35 s) persists in
 * localStorage `nx.studio.shots.crossfade.v1`. Single jumps/steps never fade.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-camera-shot-crossfade-e2e.mjs http://127.0.0.1:4149
 *
 * Verifies:
 *   - #shot-fade options [0, 0.2, 0.35, 0.8, 1.2] + labels; default 0.35 when
 *     the preference key is absent
 *   - choosing 0.8 s persists to localStorage + transcript; survives reload
 *   - single-list jumps do NOT create #shot-fade-overlay (crossfade only on
 *     sequence play), even with 0.8 s configured
 *   - sequence play at 0.8 s: overlay appears with a 640×360 PNG snapshot of
 *     the previous frame (pixel hash equals pre-play viewport hash), stays at
 *     opacity ≈1 while the next after.png loads, fades through intermediate
 *     opacities, and is removed before completion; the new viewport frame under
 *     the overlay has a different hash; camera lands on shot 2; revision +2;
 *     transcript says 镜头序列播放完成
 *   - sequence play at 0 s: no overlay ever (hard cut), revision still +2 and
 *     the camera still lands on shot 2
 *   - 停止 while a crossfade is pending clears the overlay immediately, leaves
 *     no completion message, and re-enables play
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9381), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4149').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9381);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/camera-shot-crossfade-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });

const STORE_KEY = 'nx.studio.shots.v1';
const FADE_KEY = 'nx.studio.shots.crossfade.v1';
const SHOT_A = 'shot-fade-a';
const SHOT_B = 'shot-fade-b';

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

/** In-page probe: overlay presence/opacity/snapshot + viewport frame + pixel hashes. */
const PROBE = `(() => {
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
  const overlay = document.querySelector('#shot-fade-overlay');
  const oimg = overlay ? overlay.querySelector('img') : null;
  const vimg = document.querySelector('#viewport-image');
  return {
    present: !!overlay,
    opacity: overlay ? Number(getComputedStyle(overlay).opacity) : null,
    overlaySrcPng: !!oimg && String(oimg.src || '').startsWith('data:image/png'),
    overlayW: oimg ? oimg.naturalWidth : 0,
    overlayH: oimg ? oimg.naturalHeight : 0,
    overlayHash: hash(oimg),
    viewSrc: vimg ? String(vimg.currentSrc || vimg.src || '') : '',
    viewHidden: vimg ? vimg.hidden : null,
    viewComplete: !!vimg && vimg.complete && vimg.naturalWidth > 0,
    viewHash: hash(vimg),
    playState: document.querySelector('#shot-play-state')?.textContent?.trim() ?? '',
    playDisabled: document.querySelector('#shot-play')?.disabled ?? null,
    fadeSeen: Number(window.__fadeSeen ?? 0),
    fadeValue: document.querySelector('#shot-fade')?.value ?? null,
  };
})()`;

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== camera shot crossfade E2E @ ${BASE}`);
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
  const camB = {
    id: camA.id,
    translation: [camA.translation[0] - 3.0, camA.translation[1] + 1.55, camA.translation[2] + 3.0],
    rotation: [camA.rotation[0] - 12, camA.rotation[1] - 26.8, camA.rotation[2]],
  };
  const now = new Date().toISOString();
  const seeded = {
    version: 1,
    scenes: {
      [key]: [
        { id: SHOT_A, name: '跨淡 A', cameraId: camA.id, translation: camA.translation, rotation: camA.rotation, duration_s: 0.2, createdAt: now },
        { id: SHOT_B, name: '跨淡 B', cameraId: camB.id, translation: camB.translation, rotation: camB.rotation, duration_s: 0.2, createdAt: now },
      ],
    },
  };

  // ── seed 2 shots; default fade pref absent → 0.35 ─────────────────────────
  await cdp.evaluate(`(() => { localStorage.setItem(${JSON.stringify(STORE_KEY)}, ${JSON.stringify(JSON.stringify(seeded))}); localStorage.removeItem(${JSON.stringify(FADE_KEY)}); })()`);
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'seeded shots + fade select', `document.querySelectorAll('.shot-item').length === 2 && !!document.querySelector('#shot-fade')`, 12000);
  const defaultUi = await cdp.evaluate(`(() => {
    const sel = document.querySelector('#shot-fade');
    return {
      options: Array.from(sel.options).map((o) => ({ value: o.value, text: o.textContent.trim() })),
      value: sel.value,
      label: sel.getAttribute('aria-label'),
      title: sel.getAttribute('title'),
      stored: localStorage.getItem(${JSON.stringify(FADE_KEY)}),
      items: Array.from(document.querySelectorAll('.shot-item strong')).map((n) => n.textContent.trim()),
    };
  })()`);
  check('#shot-fade offers 0/0.2/0.35/0.8/1.2 s with 关 + 跨淡 labels; default 0.35 with no stored key', JSON.stringify(defaultUi.options.map((o) => o.value)) === JSON.stringify(['0', '0.2', '0.35', '0.8', '1.2']) && defaultUi.options[0].text.includes('关') && defaultUi.options[3].text.includes('0.8') && defaultUi.value === '0.35' && defaultUi.stored === null && defaultUi.items.length === 2 && String(defaultUi.title || '').includes('0=硬切'), JSON.stringify(defaultUi));

  // ── choose 0.8 s → persisted + transcript; survives reload ────────────────
  await cdp.evaluate(`(() => { const sel = document.querySelector('#shot-fade'); sel.value = '0.8'; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, '0.8 persisted to localStorage', `localStorage.getItem(${JSON.stringify(FADE_KEY)}) === '0.8'`, 5000);
  await sleep(120);
  const afterSet = await cdp.evaluate(`({ stored: localStorage.getItem(${JSON.stringify(FADE_KEY)}), value: document.querySelector('#shot-fade')?.value, tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-1).map((n) => n.textContent.trim()).join('') })`);
  check('setting 0.8 writes localStorage + transcript note', afterSet.stored === '0.8' && afterSet.value === '0.8' && afterSet.tail.includes('跨淡：0.80') && afterSet.tail.includes('仅播放序列'), JSON.stringify(afterSet));
  await cdp.screenshot('shot-crossfade-toolbar.png');

  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded again', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="sequencer"]');
  await waitFor(cdp, 'fade 0.8 restored after reload', `document.querySelectorAll('.shot-item').length === 2 && document.querySelector('#shot-fade')?.value === '0.8'`, 12000);
  const persisted = await cdp.evaluate(`({ value: document.querySelector('#shot-fade').value, stored: localStorage.getItem(${JSON.stringify(FADE_KEY)}) })`);
  check('0.8 s preference persists across reload (#shot-fade still 0.8)', persisted.value === '0.8' && persisted.stored === '0.8', JSON.stringify(persisted));

  // ── observer: count crossfade overlay insertions ──────────────────────────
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

  // ── single list jumps must NOT crossfade even with 0.8 s set ──────────────
  const jumpStart = await readScene();
  await click(cdp, `.shot-jump[data-shot-id="${SHOT_B}"]`);
  await waitScene((scene) => scene.revision > jumpStart.revision && camEqual(camOf(scene), camB), 'jump to shot B via list', 90000);
  await waitIdle(cdp);
  await sleep(250);
  const jumpB = await cdp.evaluate(PROBE);
  check('list jump to shot B with 0.8 s configured: camera = B, no crossfade overlay appears', camEqual(camOf(await readScene()), camB) && jumpB.fadeSeen === 0 && jumpB.present === false, JSON.stringify({ fadeSeen: jumpB.fadeSeen, present: jumpB.present }));
  const jumpBackStart = await readScene();
  await click(cdp, `.shot-jump[data-shot-id="${SHOT_A}"]`);
  await waitScene((scene) => scene.revision > jumpBackStart.revision && camEqual(camOf(scene), camA), 'jump back to shot A via list', 90000);
  await waitIdle(cdp);
  await waitFor(cdp, 'viewport image loaded at shot A', `(() => { const i = document.querySelector('#viewport-image'); return !!i && i.complete && i.naturalWidth === 640 && i.hidden === false; })()`, 20000);
  await sleep(350);
  const baseProbe = await cdp.evaluate(PROBE);
  check('shot A viewport frame is loaded at full size before sequence play (no overlay)', baseProbe.present === false && baseProbe.viewComplete === true && baseProbe.overlaySrcPng === false && !baseProbe.viewHidden, JSON.stringify({ viewSrc: baseProbe.viewSrc, viewHash: baseProbe.viewHash }));

  // ── sequence play at 0.8 s: snapshot overlay + gradual fade over new frame ─
  const playStartRev = (await readScene()).revision;
  await cdp.evaluate(`window.__fadeSeen = 0`);
  await click(cdp, '#shot-play');
  const samples = [];
  let sawPlaying = false;
  let screenshotTaken = false;
  let overlayUiShot = false;
  const loopStarted = Date.now();
  let finished = false;
  while (Date.now() - loopStarted < 120000) {
    const sample = await cdp.evaluate(PROBE);
    sample.t = Date.now() - loopStarted;
    samples.push(sample);
    if (sample.present || sample.playDisabled === true || sample.playState.length > 0) sawPlaying = true;
    if (sample.present && !overlayUiShot && sample.opacity !== null && sample.opacity > 0.9) {
      await cdp.screenshot('shot-crossfade-overlay.png');
      overlayUiShot = true;
    }
    if (sample.present && sample.opacity !== null && sample.opacity > 0.35 && sample.opacity < 0.8 && !screenshotTaken) {
      await cdp.screenshot('shot-crossfade-mid.png');
      screenshotTaken = true;
    }
    if (sawPlaying && sample.playDisabled === false && sample.playState.length === 0 && !sample.present) {
      finished = true;
      break;
    }
    await sleep(28);
  }
  if (!finished) throw new Error('timed out waiting for crossfade sequence playback to finish');
  await waitFor(cdp, 'completion transcript', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('镜头序列播放完成'))`, 8000);
  await waitFor(cdp, 'final image loaded', `(() => { const i = document.querySelector('#viewport-image'); return !!i && i.complete && i.naturalWidth === 640 && i.hidden === false && !document.querySelector('#shot-fade-overlay'); })()`, 20000);
  await sleep(350);
  const finalProbe = await cdp.evaluate(PROBE);
  const finalScene = await readScene();
  await cdp.screenshot('shot-crossfade-done.png');

  const overlaySamples = samples.filter((s) => s.present);
  const midSamples = overlaySamples.filter((s) => s.opacity !== null && s.opacity > 0.05 && s.opacity < 0.95);
  const lowSamples = overlaySamples.filter((s) => s.opacity !== null && s.opacity < 0.35);
  const opacities = [...new Set(overlaySamples.map((s) => s.opacity === null ? null : Number(s.opacity.toFixed(2))))];
  const snapshotMatchingOld = overlaySamples.some((s) => s.overlayHash === baseProbe.viewHash && s.overlayHash !== null);
  const newFrameUnderFade = midSamples.some((s) => s.viewComplete && s.viewHash !== null && s.viewHash !== baseProbe.viewHash);
  const sampleSummary = {
    count: samples.length,
    overlayCount: overlaySamples.length,
    opacityRange: overlaySamples.length ? [Math.min(...overlaySamples.map((s) => s.opacity ?? 1)), Math.max(...overlaySamples.map((s) => s.opacity ?? 1))] : null,
    distinctOpacities: opacities.length,
    midCount: midSamples.length,
    lowCount: lowSamples.length,
    snapshotMatchingOld,
    newFrameUnderFade,
    overlayDims: overlaySamples[0] ? [overlaySamples[0].overlayW, overlaySamples[0].overlayH] : null,
    overlayIsPng: overlaySamples.length > 0 && overlaySamples.every((s) => s.overlaySrcPng),
    fadeSeen: finalProbe.fadeSeen,
  };

  check('sequence play shows #shot-fade-overlay with a 640×360 PNG data-URL snapshot of the pre-jump frame', overlaySamples.length > 0 && sampleSummary.overlayIsPng && sampleSummary.overlayDims[0] === 640 && sampleSummary.overlayDims[1] === 360 && sampleSummary.fadeSeen >= 1, JSON.stringify(sampleSummary));
  check('overlay snapshot pixel hash equals the shot A viewport frame captured before play (old image, not the new one)', snapshotMatchingOld, JSON.stringify(sampleSummary));
  check('overlay holds full opacity then fades gradually through intermediate values to near-zero (0.8 s crossfade)', overlaySamples.some((s) => (s.opacity ?? 0) >= 0.98) && midSamples.length >= 2 && lowSamples.length >= 1 && sampleSummary.distinctOpacities >= 3, JSON.stringify(sampleSummary));
  check('new after.png is loaded under the overlay before it fades out (visible frame hash differs from the old snapshot)', newFrameUnderFade, JSON.stringify(sampleSummary));
  check('fade completes: overlay removed, camera on shot B, revision +2, viewport shows a frame different from shot A, #shot-fade still 0.8', finalProbe.present === false && camEqual(camOf(finalScene), camB) && finalScene.revision >= playStartRev + 2 && finalProbe.viewComplete === true && finalProbe.viewHash !== baseProbe.viewHash && finalProbe.viewSrc !== baseProbe.viewSrc && finalProbe.fadeValue === '0.8', JSON.stringify({ rev: finalScene.revision, cam: camOf(finalScene), viewHash: finalProbe.viewHash, baseHash: baseProbe.viewHash, fadeValue: finalProbe.fadeValue }));
  const tailCrossfade = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).map((n) => n.textContent.trim()).join(' | ')`);
  check('transcript records starting + completing the sequence with apply/render reminder', tailCrossfade.includes('开始播放镜头序列') && tailCrossfade.includes('镜头序列播放完成'), tailCrossfade);

  // ── sequence play at 0 s: hard cut, never any overlay ─────────────────────
  await cdp.evaluate(`(() => { const sel = document.querySelector('#shot-fade'); sel.value = '0'; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, 'hard cut persisted to localStorage', `localStorage.getItem(${JSON.stringify(FADE_KEY)}) === '0'`, 5000);
  await sleep(150);
  const hardSet = await cdp.evaluate(`({ value: document.querySelector('#shot-fade')?.value, tail: Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-1).map((n) => n.textContent.trim()).join('') })`);
  check('setting 0 writes localStorage + transcript says 关（硬切）', hardSet.value === '0' && hardSet.tail.includes('跨淡：关（硬切）'), JSON.stringify(hardSet));
  const hardStartRev = (await readScene()).revision;
  await cdp.evaluate(`window.__fadeSeen = 0`);
  await click(cdp, '#shot-play');
  let hardSawPlaying = false;
  let hardFinished = false;
  const hardStarted = Date.now();
  while (Date.now() - hardStarted < 120000) {
    const p = await cdp.evaluate(PROBE);
    if (p.playDisabled === true || p.playState.length > 0) hardSawPlaying = true;
    if (hardSawPlaying && p.playDisabled === false && p.playState.length === 0 && !p.present) { hardFinished = true; break; }
    await sleep(40);
  }
  if (!hardFinished) throw new Error('timed out waiting for hard-cut sequence playback to finish');
  await waitFor(cdp, 'hard-cut completion transcript', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('镜头序列播放完成'))`, 8000);
  await waitFor(cdp, 'hard-cut final image', `(() => { const i = document.querySelector('#viewport-image'); return !!i && i.complete && i.naturalWidth === 640 && i.hidden === false; })()`, 20000);
  await waitIdle(cdp);
  await sleep(300);
  const hardProbe = await cdp.evaluate(PROBE);
  const hardScene = await readScene();
  check('0 s plays as a hard cut: no overlay ever inserted, camera on shot B, revision +2, still 0 after re-render', hardProbe.fadeSeen === 0 && hardProbe.present === false && camEqual(camOf(hardScene), camB) && hardScene.revision >= hardStartRev + 2 && hardProbe.fadeValue === '0', JSON.stringify({ fadeSeen: hardProbe.fadeSeen, rev: hardScene.revision, cam: camOf(hardScene), fadeValue: hardProbe.fadeValue }));

  // ── stop while a crossfade is pending clears the overlay ──────────────────
  await cdp.evaluate(`(() => { const sel = document.querySelector('#shot-fade'); sel.value = '0.8'; sel.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, '0.8 persisted again', `localStorage.getItem(${JSON.stringify(FADE_KEY)}) === '0.8'`, 5000);
  await sleep(150);
  await cdp.evaluate(`window.__fadeSeen = 0`);
  await click(cdp, '#shot-play');
  let stopSawOverlay = false;
  const stopStarted = Date.now();
  while (Date.now() - stopStarted < 90000) {
    const p = await cdp.evaluate(PROBE);
    if (p.present) { stopSawOverlay = true; break; }
    await sleep(25);
  }
  if (!stopSawOverlay) throw new Error('timed out waiting for crossfade overlay before stop');
  const beforeStop = await cdp.evaluate(PROBE);
  await click(cdp, '#shot-stop');
  const stopClickedAt = Date.now();
  await waitFor(cdp, 'overlay cleared by stop', `!document.querySelector('#shot-fade-overlay')`, 3000);
  await waitFor(cdp, 'play re-enabled after stop', `document.querySelector('#shot-play')?.disabled === false && !document.querySelector('#shot-play-state')`, 8000);
  await waitIdle(cdp);
  await sleep(350);
  const stopProbe = await cdp.evaluate(PROBE);
  const stopTranscript = await cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).map((n) => n.textContent.trim())`);
  const stopIndex = stopTranscript.findLastIndex((text) => text.includes('已停止镜头序列播放'));
  const completionAfterStop = stopIndex >= 0 && stopTranscript.slice(stopIndex + 1).some((text) => text.includes('镜头序列播放完成'));
  check('停止 during a pending crossfade clears the overlay, re-enables play, records 已停止 and no completion message', stopSawOverlay && beforeStop.present === true && stopProbe.present === false && stopProbe.playDisabled === false && stopProbe.fadeSeen >= 1 && stopIndex >= 0 && !completionAfterStop, JSON.stringify({ sawOverlay: stopSawOverlay, before: beforeStop, after: stopProbe, stopIndex, completionAfterStop, elapsed: Date.now() - stopClickedAt }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'camera-shot-crossfade-e2e-result.json'), `${JSON.stringify({ base: BASE, key, camA, camB, baseProbe, sampleSummary, samples: samples.filter((s) => s.present), checks }, null, 2)}\n`);
  console.log(`RESULT CAMERA SHOT CROSSFADE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL camera shot crossfade E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CAMERA SHOT CROSSFADE E2E pass=${checks.length - failed} fail=${failed}`);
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
