#!/usr/bin/env node
/**
 * browser-animator-curves-e2e.mjs — real-Chrome E2E for P2-44:
 * Animator F-curve view (`#animator-view-curves`) on animation-showcase.
 * Renders one SVG chart per track with X/Y/Z component curves sampled from
 * keys using the server's easing semantics (linear; step holds start; smooth =
 * smoothstep 3u²−2u³), key point dots + clickable key bands, selected-key
 * line/dots + detail, playhead overlay. Verifies geometry/ranges match scene
 * data, easing sampling differs from linear, selection sync between curves and
 * timeline, clip switching, and the shared 在 Sequencer 编辑 bridge.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/animation-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-animator-curves-e2e.mjs http://127.0.0.1:4152
 *
 * Env: CHROME_PATH, CDP_PORT (default 9378), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4152').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9378);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/animator-curves-e2e');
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
  await sleep(180);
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
function smoothSample(keys, component, time) {
  const first = keys[0];
  if (time <= first.at) return first.value[component];
  for (let i = 0; i < keys.length - 1; i += 1) {
    const a = keys[i]; const b = keys[i + 1];
    if (time <= b.at) {
      const raw = (time - a.at) / Math.max(1e-6, b.at - a.at);
      const u = a.easing === 'step' ? 0 : a.easing === 'smooth' ? raw * raw * (3 - 2 * raw) : raw;
      return a.value[component] + (b.value[component] - a.value[component]) * u;
    }
  }
  return keys[keys.length - 1].value[component];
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
  console.log(`== Animator F-curve E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'animation scene ready', `document.querySelector('#scene-name')?.textContent.includes('Animation') && document.querySelector('#scene-body')?.textContent.includes('Bouncing Cube')`, 30000);
  await sleep(500);
  const base = await fetchJson(`${BASE}/api/scene`);
  const bounceTrans = base.scene.animations.bounce.tracks[0].keys;
  const pulseTrans = base.scene.animations.pulse.tracks[0].keys;
  const pulseScale = base.scene.animations.pulse.tracks[1].keys;

  await openAnimator(cdp);
  check('Animator defaults to timeline view with a 时间线/曲线 F-Curve toggle; no curve charts yet', (await cdp.evaluate(`!!document.querySelector('#animator-ruler') && !!document.querySelector('#animator-view-timeline') && !!document.querySelector('#animator-view-curves') && document.querySelector('#animator-view-timeline')?.getAttribute('aria-selected') === 'true' && document.querySelectorAll('.animator-curve-chart').length === 0`)) === true);

  // ── switch to curves view ─────────────────────────────────────────────────
  await click(cdp, '#animator-view-curves');
  await waitFor(cdp, 'bounce curves rendered', `document.querySelector('#animator-view-curves')?.getAttribute('aria-selected') === 'true' && document.querySelectorAll('#animator-curves .animator-curve-chart').length === 2 && document.querySelectorAll('#animator-curves .animator-curve-line').length === 6`, 8000);
  const bounce = await cdp.evaluate(`(() => ({
    charts: Array.from(document.querySelectorAll('#animator-curves .animator-curve-chart')).map((chart) => ({
      track: chart.getAttribute('data-track-index'),
      target: chart.getAttribute('data-curve-target'),
      title: chart.querySelector('.animator-curve-title')?.textContent ?? '',
      legend: chart.querySelector('.animator-curve-legend')?.textContent ?? '',
      lines: Array.from(chart.querySelectorAll('.animator-curve-line')).map((line) => ({ component: line.getAttribute('data-component'), min: line.getAttribute('data-min'), max: line.getAttribute('data-max'), samples: line.getAttribute('data-samples'), d: line.getAttribute('d').slice(0, 60), dLen: line.getAttribute('d').split('L').length, stroke: line.getAttribute('stroke') })) ,
      points: chart.querySelectorAll('.animator-curve-point').length,
      bands: chart.querySelectorAll('.animator-curve-keyband').length,
      playheads: chart.querySelectorAll('[data-animator-playhead]').length,
    })),
    timelineGone: !document.querySelector('#animator-ruler'),
    note: document.querySelector('#animator-summary .field-note')?.textContent ?? '',
    detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '',
    revision: 0,
  }))()`);
  const bt = bounce.charts[0];
  const br = bounce.charts[1];
  check('curves view: 2 bounce charts (hero_cube translation + rotation_euler_deg), 3 X/Y/Z paths each (6 total), 65 samples per path, 3 component legend ranges', bounce.charts.length === 2 && bt.title.includes('hero_cube') && bt.title.includes('translation') && br.title.includes('rotation_euler_deg') && bt.lines.length === 3 && br.lines.length === 3 && [...bt.lines, ...br.lines].every((line) => ['x', 'y', 'z'].includes(line.component) && line.samples === '65' && line.dLen === 65 && line.d.startsWith('M ')) && bt.legend.includes('X 0.00..0.00') && bt.legend.includes('Y 0.80..1.95') && bt.legend.includes('Z -0.10..-0.10'), JSON.stringify({ bt, brTitle: br.title, brLegend: br.legend }));
  check('translation Y curve uses data min 0.80 max 1.95 (and X/Z constant), points 15 (3×5 keys), bands 5, playhead overlay present; timeline ruler gone', (() => { const y = bt.lines.find((l) => l.component === 'y'); return y && y.min === '0.8' && y.max === '1.95' && bt.points === 15 && bt.bands === 5 && bt.playheads === 1 && bounce.timelineGone === true; })() && br.points === 15 && br.bands === 5, JSON.stringify({ y: bt.lines.find((l) => l.component === 'y'), points: bt.points, bands: bt.bands }));
  check('summary note mentions F-Curve/曲线 view and still says Sequencer editing + not realtime 60 fps; curves detail hints clicking curve keys', bounce.note.includes('曲线（F-Curve）') && bounce.note.includes('在 Sequencer 编辑') && bounce.note.includes('不是实时 60 fps') && bounce.detail.includes('点击曲线上的关键帧'), JSON.stringify({ note: bounce.note.slice(0, 80), detail: bounce.detail }));
  check('curves view does not change the scene revision (read-only)', (await fetchJson(`${BASE}/api/scene`)).revision === 0);

  // ── verify smoothstep sampling in path geometry vs linear ────────────────
  const yPath = await cdp.evaluate(`document.querySelector('#animator-curves .animator-curve-chart[data-track-index="0"] .animator-curve-line[data-component="y"]').getAttribute('d')`);
  const yPts = Array.from(yPath.matchAll(/([ML]) ([0-9.]+) ([0-9.]+)/g)).map((m) => ({ x: Number(m[2]), y: Number(m[3]) }));
  // sample index 4 = t=0.125 s: linear u=.25 would be v=1.0875; smoothstep .15625 -> v≈0.97969
  const sampleIndex = 4;
  const time = (sampleIndex / 64) * 2;
  const smoothValue = smoothSample(bounceTrans, 1, time);
  const linearValue = bounceTrans[0].value[1] + (bounceTrans[1].value[1] - bounceTrans[0].value[1]) * (time / 0.5);
  const lo = 0.8 - (1.95 - 0.8) * 0.12; const hi = 1.95 + (1.95 - 0.8) * 0.12;
  const expectedY = 8 + (1 - (smoothValue - lo) / (hi - lo)) * 124;
  const linearY = 8 + (1 - (linearValue - lo) / (hi - lo)) * 124;
  check('curve samples use server easings: bounce translation Y at t=0.125 s matches smoothstep (≈0.980) not linear (1.0875) in SVG y coordinates', yPts.length === 65 && Math.abs(yPts[sampleIndex].y - expectedY) < 0.25 && Math.abs(yPts[sampleIndex].y - linearY) > 4, JSON.stringify({ y: yPts[sampleIndex].y, expectedY, linearY, smoothValue }));

  // ── click a curve key band: selected dots/line + detail; shared selection ─
  const bandClicked = await cdp.evaluate(`(() => { const band = document.querySelector('#animator-curves .animator-curve-keyband[data-track-index="0"][data-key-index="2"]'); if (!band) return false; band.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })); return true; })()`);
  if (!bandClicked) throw new Error('curve key band missing');
  await sleep(300);
  await waitFor(cdp, 'curve key #3 selected', `!!document.querySelector('#animator-curve-keyband.is-selected[data-key-index="2"]') || document.querySelectorAll('#animator-curves .animator-curve-keyband.is-selected').length === 1`, 6000);
  const sel = await cdp.evaluate(`(() => ({
    selectedBands: document.querySelectorAll('#animator-curves .animator-curve-keyband.is-selected').length,
    selectedBandIdx: document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') ?? '',
    selectedPoints: document.querySelectorAll('#animator-curves .animator-curve-point.is-selected').length,
    selectedPointIdx: Array.from(document.querySelectorAll('#animator-curves .animator-curve-point.is-selected')).map((n) => n.getAttribute('data-key-index')),
    keyline: document.querySelectorAll('#animator-curves .animator-curve-keyline').length,
    detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '',
  }))()`);
  check('clicking bounce translation curve key #3 (band index 2) selects it: 1 band, 3 component dots, key line, detail 关键帧 #3 @ 1.00 s', sel.selectedBands === 1 && sel.selectedBandIdx === '2' && sel.selectedPoints === 3 && sel.selectedPointIdx.every((v) => v === '2') && sel.keyline === 1 && sel.detail.includes('关键帧 #3 @ 1.00 s') && sel.detail.includes('hero_cube') && sel.detail.includes('translation'), JSON.stringify(sel));
  await cdp.evaluate(`document.querySelector('#animator-curves .animator-curve-chart')?.scrollIntoView({ block: 'nearest' })`);
  await sleep(250);
  screenshots.curves = await cdp.screenshot('animator-curves-bounce.png');

  // ── toggle timeline: selection retained; toggle back: curves selection retained ─
  await click(cdp, '#animator-view-timeline');
  await waitFor(cdp, 'timeline selected key retained', `!!document.querySelector('#animator-ruler') && document.querySelector('#animator-body .animator-key.is-selected')?.getAttribute('data-key-index') === '2' && document.querySelectorAll('.animator-curve-chart').length === 0`, 6000);
  check('toggle 时间线 keeps the selected key (#3) in the lane view; curve charts hidden', (await cdp.evaluate(`document.querySelector('#animator-body .animator-key.is-selected')?.getAttribute('data-key-index')`)) === '2' && (await cdp.evaluate(`!document.querySelector('.animator-curve-chart')`)) === true);
  await click(cdp, '#animator-view-curves');
  await waitFor(cdp, 'curves selection retained', `document.querySelectorAll('#animator-curves .animator-curve-chart').length === 2 && document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') === '2'`, 6000);
  check('toggle back to 曲线 keeps key #3 selected (band + 3 dots + detail)', (await cdp.evaluate(`document.querySelectorAll('#animator-curves .animator-curve-point.is-selected').length === 3 && document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #3')`)) === true);

  // ── switch clip pulse: different tracks/ranges ─────────────────────────────
  await click(cdp, '#animator-clips .animator-clip[data-clip-id="pulse"]');
  await waitFor(cdp, 'pulse curves rendered', `document.querySelector('#animator-clips .animator-clip.is-selected')?.getAttribute('data-clip-id') === 'pulse' && document.querySelectorAll('#animator-curves .animator-curve-chart').length === 2 && document.querySelectorAll('#animator-curves .animator-curve-keyband').length === 10`, 8000);
  const pulse = await cdp.evaluate(`(() => ({
    charts: Array.from(document.querySelectorAll('#animator-curves .animator-curve-chart')).map((c) => ({ title: c.querySelector('.animator-curve-title')?.textContent ?? '', legend: c.querySelector('.animator-curve-legend')?.textContent ?? '', bands: c.querySelectorAll('.animator-curve-keyband').length })),
    detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '',
  }))()`);
  check('switching to pulse in curves view: capsule translation + scale charts, 5 key bands each, Y ranges 1.05..1.28 and 1.35..1.70, selection cleared', pulse.charts.length === 2 && pulse.charts[0].title.includes('capsule') && pulse.charts[0].title.includes('translation') && pulse.charts[1].title.includes('scale') && pulse.charts[0].bands === 5 && pulse.charts[1].bands === 5 && pulse.charts[0].legend.includes('Y 1.05..1.28') && pulse.charts[1].legend.includes('Y 1.35..1.70') && pulse.detail.includes('点击曲线上的关键帧'), JSON.stringify(pulse));
  // click pulse scale key #1 (track 1, index 0)
  await cdp.evaluate(`document.querySelector('#animator-curves .animator-curve-keyband[data-track-index="1"][data-key-index="0"]')?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))`);
  await sleep(300);
  await waitFor(cdp, 'pulse scale key #1 selected', `document.querySelector('#animator-key-detail-text')?.textContent.includes('pulse') && document.querySelector('#animator-key-detail-text')?.textContent.includes('scale') && document.querySelector('#animator-key-detail-text')?.textContent.includes('关键帧 #1 @ 0.00 s')`, 6000);
  const psel = await cdp.evaluate(`({ detail: document.querySelector('#animator-key-detail-text')?.textContent ?? '', selected: document.querySelectorAll('#animator-curves .animator-curve-point.is-selected').length, band: document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-track-index') + ':' + document.querySelector('#animator-curves .animator-curve-keyband.is-selected')?.getAttribute('data-key-index') })`);
  check('clicking pulse scale curve key #1 selects capsule·scale·关键帧 #1 @ 0.00 s (3 dots, selected band track1:0)', psel.detail.includes('capsule') && psel.detail.includes('scale') && psel.detail.includes('关键帧 #1 @ 0.00 s') && psel.selected === 3 && psel.band === '1:0', JSON.stringify(psel));
  await cdp.evaluate(`document.querySelector('#animator-curves .animator-curve-chart')?.scrollIntoView({ block: 'nearest' })`);
  await sleep(250);
  screenshots.pulse = await cdp.screenshot('animator-curves-pulse.png');

  // ── 在 Sequencer 编辑 bridge from curves selection ──────────────────────────
  await click(cdp, '#animator-edit-key');
  await waitFor(cdp, 'Sequencer selected pulse scale key form', `document.querySelector('#drawer')?.dataset.tab === 'sequencer' && !!document.querySelector('#sequencer-key-form') && document.querySelector('#sequencer-clip')?.value === 'pulse'`, 10000);
  const seq = await cdp.evaluate(`({ clip: document.querySelector('#sequencer-clip')?.value ?? '', at: document.querySelector('#sequencer-key-at')?.value ?? '', title: document.querySelector('.sequencer-editor-title strong')?.textContent ?? '', keys: document.querySelectorAll('#sequencer-body .sequencer-key.is-selected').length })`);
  check('在 Sequencer 编辑 from a curve key opens Sequencer with pulse + capsule scale key #1 form (at 0.00), exactly one selected key', seq.clip === 'pulse' && Math.abs(Number(seq.at)) < 1e-6 && seq.title.includes('capsule') && seq.title.includes('scale') && seq.keys === 1, JSON.stringify(seq));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'animator-curves-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ANIMATOR CURVES E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Animator F-curve E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ANIMATOR CURVES E2E pass=${checks.length - failed} fail=${failed}`);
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
