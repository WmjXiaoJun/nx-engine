#!/usr/bin/env node
/**
 * browser-animator-tab-e2e.mjs — real-Chrome E2E for P2-41:
 * new 动画 / Animator drawer tab on `animation-showcase` (5 clips: bounce,
 * orbit, pulse, wobble, float). Overview with clip cards, per-track keyframe
 * lanes, playhead/time, click-key detail, clip switching, 在 Sequencer 编辑
 * (shared selection + selected key form), real ruler scrub + first-frame after
 * runtime preview bake. Not a keyframe editor itself (Sequencer does edits) and
 * not a live 60 fps renderer.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/animation-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-animator-tab-e2e.mjs http://127.0.0.1:4155
 *
 * Env: CHROME_PATH, CDP_PORT (default 9375), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4155').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9375);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/animator-tab-e2e');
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
async function fetchJson(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`HTTP ${response.status} ${url}`);
  return response.json();
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(170);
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
async function openAnimator(cdp) {
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="animator"]');
  await waitFor(cdp, 'animator tab loaded', `document.querySelector('#drawer')?.dataset.tab === 'animator' && !!document.querySelector('#animator-summary') && !!document.querySelector('#animator-clips .animator-clip')`, 12000);
  await sleep(250);
}
async function stat(cdp, name) {
  return cdp.evaluate(`document.querySelector('[data-animator-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? null`);
}
async function timeValue(cdp) {
  return cdp.evaluate(`(() => { const text = document.querySelector('#animator-time-readout')?.textContent ?? ''; const m = text.match(/播放头 ([0-9.]+) s/); return m ? Number(m[1]) : null; })()`);
}
async function laneInfo(cdp) {
  return cdp.evaluate(`(() => ({
    clips: Array.from(document.querySelectorAll('#animator-clips .animator-clip')).map((n) => n.getAttribute('data-clip-id')),
    selectedClip: document.querySelector('#animator-clips .animator-clip.is-selected')?.getAttribute('data-clip-id') ?? '',
    lanes: Array.from(document.querySelectorAll('#animator-body .animator-lane[data-animator-track-row]')).map((n) => ({ target: n.querySelector('.animator-lane-label strong')?.textContent ?? '', prop: n.querySelector('.animator-lane-label .mono')?.textContent ?? '', keys: n.querySelectorAll('.animator-key').length })),
    keys: document.querySelectorAll('#animator-body .animator-key').length,
    meta: document.querySelector('#animator-meta')?.textContent?.trim() ?? '',
    detail: document.querySelector('#animator-key-detail-text')?.textContent?.trim() ?? '',
  }))()`);
}
async function clickRulerRatio(cdp, ratio) {
  const rect = await cdp.evaluate(`(() => { const r = document.querySelector('#animator-ruler').getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2, w: r.width }; })()`);
  const x = rect.x + rect.w * ratio;
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: rect.y });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y: rect.y, button: 'left', buttons: 1, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y: rect.y, button: 'left', buttons: 0, clickCount: 1 });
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
  console.log(`== Animator tab E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'animation scene ready', `document.querySelector('#scene-name')?.textContent.includes('Animation') && document.querySelector('#scene-body')?.textContent.includes('Bouncing Cube')`, 30000);
  await sleep(600);
  const base = await fetchJson(`${BASE}/api/scene`);
  const clipIds = Object.keys(base.scene.animations ?? {});
  const clipCounts = Object.fromEntries(Object.entries(base.scene.animations ?? {}).map(([id, clip]) => {
    const tracks = clip.tracks ?? [];
    return [id, { tracks: tracks.length, keys: tracks.reduce((sum, track) => sum + (track.keys?.length ?? 0), 0), targets: tracks.map((track) => track.target) }];
  }));

  // ── initial overview: 5 clips, bounce selected, 2 lanes / 10 keys ──────────
  await openAnimator(cdp);
  const view0 = await laneInfo(cdp);
  const s0 = { clips: await stat(cdp, 'clips'), tracks: await stat(cdp, 'tracks'), keys: await stat(cdp, 'keys'), duration: await stat(cdp, 'duration'), fps: await stat(cdp, 'fps') };
  const note = await cdp.evaluate(`document.querySelector('#animator-summary')?.textContent ?? ''`);
  check('Animator opens on animation-showcase: 5 clip cards (scene order), bounce selected; stats clips 5 / tracks 2 / keys 10 / duration 2.00 / fps > 0; meta includes bounce+轨道+关键帧', clipIds.length === 5 && JSON.stringify(view0.clips) === JSON.stringify(clipIds) && view0.selectedClip === 'bounce' && s0.clips === '5' && s0.tracks === '2' && s0.keys === '10' && s0.duration === '2.00' && Number(s0.fps) > 0 && view0.meta.includes('5 片段') && view0.meta.includes('bounce') && view0.meta.includes('2 轨道') && view0.meta.includes('10 关键帧'), JSON.stringify({ view0, s0 }));
  check('bounce lanes: hero_cube translation + rotation_euler_deg, 5 key diamonds each (10 total); ruler has 5 ticks and playhead markers', view0.lanes.length === 2 && view0.lanes[0].target === 'hero_cube' && view0.lanes[0].prop === 'translation' && view0.lanes[0].keys === 5 && view0.lanes[1].prop === 'rotation_euler_deg' && view0.lanes[1].keys === 5 && view0.keys === 10 && (await cdp.evaluate(`document.querySelectorAll('#animator-ruler .animator-tick').length`)) === 5 && (await cdp.evaluate(`document.querySelectorAll('#animator-body [data-animator-playhead]').length`)) >= 3, JSON.stringify(view0.lanes));
  check('honest note: overview only (editing in Sequencer via link), scrubbing bakes runtime preview, not realtime 60 fps; detail initially hints clicking keys', note.includes('动画总览') && note.includes('在 Sequencer 编辑') && note.includes('不是实时 60 fps') && note.includes('此页不直接修改关键帧') && view0.detail.includes('点击时间线上的关键帧'), note.slice(0, 240));
  screenshots.bounce = await cdp.screenshot('animator-bounce-overview.png');

  // ── select pulse clip: capsule translation + scale, 10 keys ───────────────
  await click(cdp, '#animator-clips .animator-clip[data-clip-id="pulse"]');
  await waitFor(cdp, 'pulse clip selected', `document.querySelector('#animator-clips .animator-clip.is-selected')?.getAttribute('data-clip-id') === 'pulse' && document.querySelectorAll('#animator-body .animator-key').length === 10`, 6000);
  const view1 = await laneInfo(cdp);
  check('selecting pulse updates stats/lanes: 2 tracks (capsule translation + scale), 10 keys; bounce card no longer selected; meta shows 当前 pulse', view1.selectedClip === 'pulse' && view1.lanes.length === 2 && view1.lanes[0].target === 'capsule' && view1.lanes[0].prop === 'translation' && view1.lanes[0].keys === 5 && view1.lanes[1].prop === 'scale' && view1.lanes[1].keys === 5 && (await stat(cdp, 'tracks')) === '2' && (await stat(cdp, 'keys')) === '10' && view1.meta.includes('当前 pulse'), JSON.stringify(view1));

  // ── click key #3 (index 2) of pulse track 0: detail + seek (bakes runtime) ─
  await click(cdp, '#animator-body .animator-key[data-track-index="0"][data-key-index="2"]');
  await waitFor(cdp, 'key detail selected', `document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #3') && document.querySelector('#animator-key-detail-text')?.textContent.includes('@ 1.00 s')`, 5000);
  const detail = await cdp.evaluate(`document.querySelector('#animator-key-detail-text')?.textContent.trim() ?? ''`);
  const sel = await cdp.evaluate(`(() => { const n = document.querySelector('#animator-body .animator-key.is-selected'); return { track: n?.getAttribute('data-track-index') ?? '', key: n?.getAttribute('data-key-index') ?? '', edit: !!document.querySelector('#animator-edit-key'), seqBtn: !!document.querySelector('#animator-open-sequencer') }; })()`);
  check('clicking pulse capsule translation key #3 selects it and shows value/easing detail (pulse · capsule · translation · 关键帧 #3 @ 1.00 s); edit + Sequencer buttons exist', detail.includes('pulse') && detail.includes('capsule') && detail.includes('translation') && detail.includes('关键帧 #3 @ 1.00 s') && detail.includes('[') && sel.track === '0' && sel.key === '2' && sel.edit && sel.seqBtn, JSON.stringify({ detail, sel }));
  await waitFor(cdp, 'playhead moved to key time (runtime bake if needed)', `(() => { const t = document.querySelector('#animator-time-readout')?.textContent ?? ''; const m = t.match(/播放头 ([0-9.]+) s/); return !!m && Number(m[1]) > 0.9; })()`, 180000);
  const keyTime = await timeValue(cdp);
  const ph0 = await cdp.evaluate(`parseFloat(document.querySelector('#animator-ruler [data-animator-playhead]')?.style.left || '0')`);
  check('clicking the key also seeks the playhead to ~1.00 s (runtime preview baked on demand) across ruler/lane playheads', keyTime !== null && Math.abs(keyTime - 1) < 0.12 && Math.abs(ph0 - 50) < 4, JSON.stringify({ keyTime, ph0 }));
  screenshots.pulse = await cdp.screenshot('animator-pulse-key.png');

  // ── 在 Sequencer 编辑: shared selection opens the selected key form ────────
  await click(cdp, '#animator-edit-key');
  await waitFor(cdp, 'Sequencer opened with selected key form', `document.querySelector('#drawer')?.dataset.tab === 'sequencer' && !!document.querySelector('#sequencer-key-form') && document.querySelector('#sequencer-clip')?.value === 'pulse'`, 10000);
  const seq = await cdp.evaluate(`(() => ({ tab: document.querySelector('#drawer')?.dataset.tab ?? '', clip: document.querySelector('#sequencer-clip')?.value ?? '', at: document.querySelector('#sequencer-key-at')?.value ?? '', title: document.querySelector('.sequencer-editor-title strong')?.textContent ?? '', keys: document.querySelectorAll('#sequencer-body .sequencer-key.is-selected').length }))()`);
  check('在 Sequencer 编辑 opens Sequencer with the shared pulse selection and the selected key form prefilled at ~1.00 s', seq.tab === 'sequencer' && seq.clip === 'pulse' && Math.abs(Number(seq.at) - 1) < 0.05 && seq.title.includes('capsule') && seq.keys === 1, JSON.stringify(seq));
  await openAnimator(cdp);
  await waitFor(cdp, 'Animator retains selected key', `document.querySelector('#animator-body .animator-key.is-selected')?.getAttribute('data-key-index') === '2' && document.querySelector('#animator-selected') === null && document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #3')`, 6000);
  check('returning to Animator keeps the selected key/detail (shared state; nothing was edited, revision still 0)', (await stat(cdp, 'tracks')) === '2' && (await cdp.evaluate(`document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #3')`)) === true && (await fetchJson(`${BASE}/api/scene`)).revision === 0);

  // ── ruler scrub at 25% (0.50 s), then first frame ─────────────────────────
  await clickRulerRatio(cdp, 0.25);
  await waitFor(cdp, 'ruler scrub to 0.50 s', `(() => { const t = document.querySelector('#animator-time-readout')?.textContent ?? ''; const m = t.match(/播放头 ([0-9.]+) s/); return !!m && Math.abs(Number(m[1]) - 0.5) < 0.12; })()`, 30000);
  const scrub = { time: await timeValue(cdp), left: await cdp.evaluate(`parseFloat(document.querySelector('#animator-ruler [data-animator-playhead]')?.style.left || '0')`) };
  check('real ruler click at 25% moves playhead to ~0.50 s and sets playhead left to ~25%', scrub.time !== null && Math.abs(scrub.time - 0.5) < 0.12 && Math.abs(scrub.left - 25) < 4, JSON.stringify(scrub));
  await click(cdp, '#animator-first');
  await waitFor(cdp, 'first frame', `(() => { const t = document.querySelector('#animator-time-readout')?.textContent ?? ''; const m = t.match(/播放头 ([0-9.]+) s/); return !!m && Number(m[1]) < 0.01; })()`, 15000);
  const first = { time: await timeValue(cdp), left: await cdp.evaluate(`parseFloat(document.querySelector('#animator-ruler [data-animator-playhead]')?.style.left || '0')`) };
  check('⏮ 首帧 returns playhead to 0.00 s / 0%', first.time !== null && first.time < 0.01 && first.left < 1, JSON.stringify(first));

  // ── clip switch again: orbit is 1 track / 9 keys, then back to bounce ────
  await click(cdp, '#animator-clips .animator-clip[data-clip-id="orbit"]');
  await waitFor(cdp, 'orbit clip selected', `document.querySelector('#animator-clips .animator-clip.is-selected')?.getAttribute('data-clip-id') === 'orbit' && document.querySelectorAll('#animator-body .animator-key').length === 9`, 6000);
  const viewOrbit = await laneInfo(cdp);
  check('switching to orbit shows its 1 lane / 9 keys and clears the key detail (no selected key)', viewOrbit.lanes.length === 1 && viewOrbit.lanes[0].target === 'steel_sphere' && viewOrbit.lanes[0].keys === 9 && viewOrbit.keys === 9 && (await stat(cdp, 'tracks')) === '1' && (await stat(cdp, 'keys')) === '9' && viewOrbit.detail.includes('点击时间线上的关键帧'), JSON.stringify(viewOrbit.lanes));
  await click(cdp, '#animator-clips .animator-clip[data-clip-id="bounce"]');
  await waitFor(cdp, 'bounce restored', `document.querySelectorAll('#animator-body .animator-key').length === 10 && document.querySelector('#animator-clips .animator-clip.is-selected')?.getAttribute('data-clip-id') === 'bounce'`, 6000);
  check('switching back to bounce restores 2 lanes / 10 keys; playback controls 播放/暂停 exist', (await stat(cdp, 'tracks')) === '2' && (await stat(cdp, 'keys')) === '10' && (await cdp.evaluate(`!!document.querySelector('#animator-play') && !!document.querySelector('#animator-pause') && !!document.querySelector('#animator-open-sequencer')`)) === true);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'animator-tab-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ANIMATOR TAB E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Animator tab E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ANIMATOR TAB E2E pass=${checks.length - failed} fail=${failed}`);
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
