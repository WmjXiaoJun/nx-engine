#!/usr/bin/env node
/**
 * browser-e2e.mjs - headless-Chrome E2E for the v2 apps/studio frontend against
 * a running nx-studio-server (v2, mock provider path).
 *
 * Zero npm dependencies (Node >= 22: built-in fetch + WebSocket); drives Chrome
 * over the DevTools Protocol. It verifies the four-zone / Scene / History UI
 * works end to end against the real engine backend:
 *
 *   load         -> 服务在线, rev 0 / gen 0, before.png, Scene panel, model
 *                   catalog (mock ready; DeepSeek not_configured; local
 *                   interface_only), usage zeros, no JS exceptions
 *   prompt       -> 待审核 review with 3 ops, expected_revision 0 +
 *                   expected_generation 0, diff summary, plan ops, raw batch
 *   accept       -> rev 1 / gen 1, After image, 已接受, undo enabled
 *   undo / redo  -> 已撤销 (rev 0 / gen 2), 已重做 (rev 1 / gen 3), then undo
 *   checkpoint   -> 创建检查点 via UI (label), cp-1 listed, rev/gen unchanged
 *   prompt #2    -> accept -> rev 1 / gen 5
 *   restore cp-1 -> 已恢复, rev 2 / gen 6, scene back to original (Hero Cube),
 *                   undoable
 *   undo / redo  -> 已撤销 (rev 1 / gen 7, Manual? no: Ember Cube warm scene),
 *                   已重做 (rev 2 / gen 8, restored original)
 *   refresh / API cleanup -> undo x2 back to rev 0 / gen 10; state, metrics,
 *                   usage, log events and checkpoints verified via HTTP
 *
 * Run against a FRESH mock-mode server. P2-1 persistence auto-resumes the state file by
 * default, so start the server with --fresh + an isolated state file (never the default
 * out/studio/project_state.json), e.g.:
 *   cd engine
 *   .\target\debug\nx-studio-server.exe --port 4180 --fresh --state-file out/studio/verify/e2e-state.json
 *   node crates/nx_studio_server/scripts/browser-e2e.mjs http://127.0.0.1:4180
 *
 * The flow checks the v2 UI and ends at rev 0 / generation 10 / 1 checkpoint / usage 2;
 * the E2E leaves the state file at out/studio/verify/e2e-state.json (rev 0, cp-1, usage 2).
 * Extra /api/state.persistence + links fields are additive and ignored by the frontend.
 *
 * Env: CHROME_PATH (default Chrome on Windows), CDP_PORT (default 9333),
 *      E2E_OUT_DIR (default out/studio/verify).
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4180').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9333);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const PROMPT_TEXT = 'warm the key light and the ground, rename the red cube to Ember Cube';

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
      } else if (message.method) {
        this.events.push(message);
      }
    });
  }

  async open() {
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', () => reject(new Error('CDP websocket failed to open')), { once: true });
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
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async evaluate(expression) {
    const result = await this.send('Runtime.evaluate', {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(`evaluate failed: ${JSON.stringify(result.exceptionDetails.exception?.description ?? result.exceptionDetails)}`);
    }
    return result.result.value;
  }

  async text(selector, max = 4000) {
    return this.evaluate(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)}); return el ? el.textContent.trim().replace(/\\s+/g, ' ').slice(0, ${max}) : null; })()`,
    );
  }

  async screenshot(name) {
    const result = await this.send('Page.captureScreenshot', { format: 'png' });
    const file = path.join(OUT_DIR, name);
    fs.writeFileSync(file, Buffer.from(result.data, 'base64'));
    return file;
  }
}

async function waitFor(cdp, label, expression, timeoutMs = 15000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {
      // page may be mid-navigation; retry
    }
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}

async function fetchJson(url, options) {
  const response = await fetch(url, options);
  return { status: response.status, json: await response.json().catch(() => null) };
}

async function findPageTarget() {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      const page = targets.find((t) => t.type === 'page' && (t.url ?? '').startsWith(BASE)) ?? targets.find((t) => t.type === 'page');
      if (page?.webSocketDebuggerUrl) return page;
    } catch {
      // chrome not ready yet
    }
    await sleep(250);
  }
  throw new Error('could not find a Chrome page target');
}

async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
}

async function setInput(cdp, selector, value) {
  const ok = await cdp.evaluate(
    `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`,
  );
  if (!ok) throw new Error(`input missing: ${selector}`);
}

const imageLoaded = (file) =>
  `(() => { const img = document.querySelector('#viewport-image'); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden && document.querySelector('#viewport-source-label')?.textContent.trim() === ${JSON.stringify(file)}); })()`;

fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const chrome = spawn(
  CHROME,
  [
    '--headless=new',
    `--remote-debugging-port=${CDP_PORT}`,
    '--remote-debugging-address=127.0.0.1',
    `--user-data-dir=${PROFILE_DIR}`,
    '--window-size=1440,900',
    '--force-device-scale-factor=1',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-extensions',
    '--disable-background-networking',
    '--disable-component-update',
    '--disable-sync',
    '--hide-scrollbars',
    `${BASE}/`,
  ],
  { stdio: 'ignore' },
);

let cdp = null;
const timings = {};
const screenshots = {};
try {
  console.log(`== browser E2E (v2 frontend) @ ${BASE} (Chrome ${CHROME})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');

  // ------------------------------------------------------------ initial load
  const t0 = Date.now();
  await waitFor(cdp, '服务在线', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 20000);
  await waitFor(cdp, 'before.png loaded', imageLoaded('files/before.png'), 20000);
  await waitFor(cdp, 'models loaded', `document.querySelectorAll('#model-select option').length === 5`, 10000);
  await waitFor(cdp, 'scene panel loaded', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube')`, 10000);
  await waitFor(cdp, 'aux usage loaded', `document.querySelector('#status-body')?.textContent.includes('USAGE / 用量')`, 10000);
  await sleep(500);
  timings.initial_load_ms = Date.now() - t0;

  check('topbar 服务在线', (await cdp.text('#conn-label')) === '服务在线');
  check('scene title Minimal Scene', (await cdp.text('#scene-name')) === 'Minimal Scene');
  check('revision chip rev 0', (await cdp.text('#viewport-rev-chip')) === 'rev 0');
  check('render source degrades to files (no media metadata)', (await cdp.text('#viewport-media-chip')) === '渲染: files');
  check('viewport source label files/before.png', (await cdp.text('#viewport-source-label')) === 'files/before.png');
  const sceneMeta = await cdp.text('#scene-meta');
  check('scene facts 5 entities / 3 materials / 640x360 / sun / hero', sceneMeta.includes('5 实体') && sceneMeta.includes('3 材质') && sceneMeta.includes('640×360') && sceneMeta.includes('主光 sun') && sceneMeta.includes('主角 hero_cube'), sceneMeta);
  check('empty review state', (await cdp.text('#review-body')).includes('当前没有待审核变更'));
  check('accept/undo/redo disabled at start', (await cdp.evaluate(`document.querySelector('#accept-btn').disabled && document.querySelector('#undo-btn').disabled && document.querySelector('#redo-btn').disabled`)) === true);

  // model catalog rendered from GET /api/models
  const modelOptions = await cdp.evaluate(`Array.from(document.querySelectorAll('#model-select option')).map((o) => ({ value: o.value, text: o.textContent.trim(), disabled: o.disabled }))`);
  const mockOption = modelOptions.find((o) => o.value === 'mock');
  const flashOption = modelOptions.find((o) => o.value === 'deepseek/deepseek-flash');
  const v4Option = modelOptions.find((o) => o.value === 'deepseek/deepseek-v4-pro');
  const localOption = modelOptions.find((o) => o.value === 'local/qwen2.5-0.5b-instruct');
  const local2Option = modelOptions.find((o) => o.value === 'local/deepseek-r1-distill-qwen-1.5b');
  check('model selector: 5 models; mock enabled, DeepSeek not_configured, local interface_only', Boolean(mockOption && !mockOption.disabled && flashOption && flashOption.disabled && flashOption.text.includes('not_configured') && v4Option && v4Option.disabled && v4Option.text.includes('not_configured') && localOption && localOption.disabled && localOption.text.includes('interface_only') && local2Option && local2Option.disabled && local2Option.text.includes('interface_only')));
  check('model badge MOCK + prompt model chip ready + model line in status', (await cdp.text('#model-badge')) === 'MOCK' && (await cdp.text('#prompt-model-chip')) === 'ready');
  const statusInitial = await cdp.text('#status-body', 3000);
  check('status: generation 0, usage zeros, mock/nx-studio-mock, nx_scene check, engine/Rust', statusInitial.includes('REVISION / GENERATION') && statusInitial.includes('generation 0') && statusInitial.includes('requests 0') && statusInitial.includes('mock/nx-studio-mock') && statusInitial.includes('nx_scene 校验') && statusInitial.includes('engine · Rust'), statusInitial.slice(0, 180));
  const sceneBody0 = await cdp.text('#scene-body', 2000);
  check('Scene panel: entities list includes Hero Cube / Steel Sphere / ground / sun', sceneBody0.includes('Hero Cube') && sceneBody0.includes('hero_cube') && sceneBody0.includes('Steel Sphere') && sceneBody0.includes('ground') && sceneBody0.includes('lightsun'), sceneBody0.slice(0, 160));
  // P2-4 adds the read-only asset browser tab; the legacy three tabs stay first.
  check('Scene tabs 实体 / 材质 / 设置 / 资产', (await cdp.evaluate(`Array.from(document.querySelectorAll('#scene-panel [role=tab]')).map((b) => b.textContent.trim())`)).join(',') === '实体,材质,设置,资产');

  // ------------------------------------------------------------ prompt #1 -> pending
  const tPrompt = Date.now();
  await setInput(cdp, '#prompt-input', PROMPT_TEXT);
  await waitFor(cdp, 'send enabled', `!document.querySelector('#send-btn').disabled`, 5000);
  await click(cdp, '#send-btn');
  await waitFor(cdp, 'pending review', `document.querySelector('#review-status-chip')?.textContent.trim() === '待审核' && !document.querySelector('#accept-btn').disabled`, 15000);
  await waitFor(cdp, 'transcript tool call', `document.querySelector('#transcript')?.textContent.includes('tool_call') && document.querySelector('#transcript')?.textContent.includes('等待审核')`, 10000);
  await sleep(900);
  timings.prompt_ms = Date.now() - tPrompt;
  const reviewPending = await cdp.text('#review-body', 6000);
  const transcriptPending = await cdp.text('#transcript', 8000);
  check('pending review chip 待审核, accept enabled, send disabled', (await cdp.text('#review-status-chip')) === '待审核' && (await cdp.evaluate(`!document.querySelector('#accept-btn').disabled && document.querySelector('#send-btn').disabled`)) === true);
  check('pending review: rev 0 -> rev 1, 3 ops, op summaries, Ember Cube', reviewPending.includes('待审核') && reviewPending.includes('rev 0') && reviewPending.includes('rev 1') && reviewPending.includes('3 ops · apply') && reviewPending.includes('set_light') && reviewPending.includes('rename') && reviewPending.includes('Ember Cube'), reviewPending.slice(0, 200));
  check('pending review: diff summary ~ hero_cube / ~ sun / ~ ground', reviewPending.includes('~ hero_cube') && reviewPending.includes('~ sun') && reviewPending.includes('~ ground'));
  check('pending review: raw batch carries expected_revision 0 + expected_generation 0 + dry_run false', reviewPending.includes('"expected_revision": 0') && reviewPending.includes('"expected_generation": 0') && reviewPending.includes('"dry_run": false'));
  check('pending review: PLAN OPS + expandable raw batch JSON', reviewPending.includes('PLAN OPS') && reviewPending.includes('查看原始 batch JSON'));
  check('transcript: plan (revision+generation) + apply tool_call with both guards', transcriptPending.includes('expected_revision=0') && transcriptPending.includes('expected_generation=0') && transcriptPending.includes('dry-run 预检通过') && transcriptPending.includes('apply') && transcriptPending.includes('等待审核'), transcriptPending.slice(-200));
  const statusPending = await cdp.text('#status-body', 2000);
  check('pending: status shows 待审核 1 批, usage requests 1 / attempts 1, applies 0', statusPending.includes('待审核 1 批') && statusPending.includes('requests1') && statusPending.includes('attempts1') && statusPending.includes('applies0'), statusPending.slice(0, 220));
  check('pending: checkpoint form available + history shows undo 0 / redo none / checkpoint 0', (await cdp.evaluate(`!document.querySelector('#checkpoint-create-btn').disabled`)) === true && (await cdp.text('#history-section', 1200)).includes('undo 0 · redo 无 · checkpoint 0'));
  screenshots.pending = await cdp.screenshot('e2e-pending.png');

  // ------------------------------------------------------------ accept -> rev 1 / gen 1
  const tApply = Date.now();
  await click(cdp, '#accept-btn');
  await waitFor(cdp, 'accepted rev 1', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1' && document.querySelector('#review-status-chip')?.textContent.trim() === '已接受'`, 40000);
  await waitFor(cdp, 'after.png loaded', imageLoaded('files/after.png'), 20000);
  await waitFor(cdp, 'scene panel refreshed', `document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(500);
  timings.apply_ui_ms = Date.now() - tApply;
  const reviewAccepted = await cdp.text('#review-body', 3000);
  const statusAccepted = await cdp.text('#status-body', 2500);
  const historyAccepted = await cdp.text('#history-section', 2000);
  const transcriptAccepted = await cdp.text('#transcript', 8000);
  check('accepted: rev 1, chip 已接受, After image loaded', (await cdp.text('#viewport-rev-chip')) === 'rev 1' && (await cdp.text('#review-status-chip')) === '已接受' && (await cdp.text('#viewport-source-label')) === 'files/after.png');
  check('accepted: review shows 已接受并应用 · revision 1 + rev 0→1 · gen 0→1 + diff + pixels', reviewAccepted.includes('已接受并应用 · revision 1') && reviewAccepted.includes('rev 0 → 1 · gen 0 → 1') && reviewAccepted.includes('~ hero_cube') && reviewAccepted.includes('像素变化') && reviewAccepted.includes('apply'), reviewAccepted.slice(0, 260));
  check('accepted: transcript marks 已应用 / 已接受', transcriptAccepted.includes('已应用') && transcriptAccepted.includes('已接受'));
  check('accepted: status generation 1, applies 1, usage requests 1, undo enabled, redo disabled', statusAccepted.includes('generation 1') && statusAccepted.includes('applies1') && statusAccepted.includes('requests1') && statusAccepted.includes('undos0') && (await cdp.evaluate(`!document.querySelector('#undo-btn').disabled && document.querySelector('#redo-btn').disabled`)) === true, statusAccepted.slice(0, 220));
  check('accepted: history 已应用变更批 + undo 1 / redo none / checkpoint 0', historyAccepted.includes('已应用变更批') && historyAccepted.includes('undo 1 · redo 无 · checkpoint 0') && historyAccepted.includes('rev 0 → 1 · gen 0 → 1'), historyAccepted.slice(0, 200));
  check('accepted: Scene panel refreshed to Ember Cube', (await cdp.text('#scene-body', 2000)).includes('Ember Cube'));
  screenshots.accepted = await cdp.screenshot('e2e-accepted.png');

  // ------------------------------------------------------------ undo -> rev 0 / gen 2
  const tUndo = Date.now();
  await click(cdp, '#undo-btn');
  await waitFor(cdp, 'undone rev 0', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 0' && document.querySelector('#review-status-chip')?.textContent.trim() === '已撤销'`, 40000);
  await waitFor(cdp, 'before.png after undo', imageLoaded('files/before.png'), 20000);
  await waitFor(cdp, 'scene panel back to Hero Cube', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(400);
  timings.undo_ui_ms = Date.now() - tUndo;
  const reviewUndone = await cdp.text('#review-body', 2500);
  const historyUndone = await cdp.text('#history-section', 2000);
  check('undo: rev 0, chip 已撤销, Before image, viewport mode before', (await cdp.text('#viewport-rev-chip')) === 'rev 0' && (await cdp.text('#review-status-chip')) === '已撤销' && (await cdp.evaluate(`document.querySelector('#app').dataset.view`)) === 'before');
  check('undo: review 已撤销 · 当前 revision 0 + rev 1→0 · gen 1→2 + image diff', reviewUndone.includes('已撤销 · 当前 revision 0') && reviewUndone.includes('rev 1 → 0 · gen 1 → 2') && reviewUndone.includes('像素变化'), reviewUndone.slice(0, 240));
  check('undo: history 已撤销 + undo 0 / redo 可重做; redo enabled, undo disabled', historyUndone.includes('已撤销') && historyUndone.includes('undo 0 · redo 可重做 · checkpoint 0') && (await cdp.evaluate(`document.querySelector('#undo-btn').disabled && !document.querySelector('#redo-btn').disabled`)) === true, historyUndone.slice(0, 160));
  check('undo: status generation 2, undos 1', (await cdp.text('#status-body', 2000)).includes('generation 2') && (await cdp.text('#status-body', 2000)).includes('undos1'));

  // ------------------------------------------------------------ redo -> rev 1 / gen 3
  const tRedo = Date.now();
  await click(cdp, '#redo-btn');
  await waitFor(cdp, 'redone rev 1', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1' && document.querySelector('#review-status-chip')?.textContent.trim() === '已重做'`, 40000);
  await waitFor(cdp, 'after.png after redo', imageLoaded('files/after.png'), 20000);
  await waitFor(cdp, 'scene panel Ember Cube after redo', `document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(400);
  timings.redo_ui_ms = Date.now() - tRedo;
  const reviewRedone = await cdp.text('#review-body', 2500);
  const historyRedone = await cdp.text('#history-section', 2000);
  check('redo: rev 1, chip 已重做, After image, viewport mode after', (await cdp.text('#viewport-rev-chip')) === 'rev 1' && (await cdp.text('#review-status-chip')) === '已重做' && (await cdp.evaluate(`document.querySelector('#app').dataset.view`)) === 'after');
  check('redo: review 已重做 · 当前 revision 1 + rev 0→1 · gen 2→3', reviewRedone.includes('已重做 · 当前 revision 1') && reviewRedone.includes('rev 0 → 1 · gen 2 → 3'), reviewRedone.slice(0, 240));
  check('redo: history 已重做 + undo 1 / redo none; redo disabled, undo enabled', historyRedone.includes('已重做') && historyRedone.includes('undo 1 · redo 无 · checkpoint 0') && (await cdp.evaluate(`document.querySelector('#redo-btn').disabled && !document.querySelector('#undo-btn').disabled`)) === true, historyRedone.slice(0, 160));

  // ------------------------------------------------------------ undo again -> rev 0 / gen 4, create checkpoint via UI
  await click(cdp, '#undo-btn');
  await waitFor(cdp, 'undone again rev 0', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 0' && document.querySelector('#review-status-chip')?.textContent.trim() === '已撤销'`, 40000);
  await waitFor(cdp, 'before.png again', imageLoaded('files/before.png'), 20000);
  await waitFor(cdp, 'history undo 0 / redo available', `document.querySelector('#history-section')?.textContent.includes('undo 0 · redo 可重做 · checkpoint 0')`, 10000);
  await sleep(300);

  await setInput(cdp, '#checkpoint-label', 'e2e-checkpoint');
  await click(cdp, '#checkpoint-create-btn');
  await waitFor(cdp, 'checkpoint row cp-1', `!!document.querySelector('#checkpoint-list') && document.querySelector('#checkpoint-list')?.textContent.includes('e2e-checkpoint') && document.querySelector('#checkpoint-list')?.textContent.includes('cp-1')`, 15000);
  await sleep(500);
  const historyCheckpoint = await cdp.text('#history-section', 2200);
  const transcriptCheckpoint = await cdp.text('#transcript', 9000);
  check('checkpoint via UI: cp-1 listed with label + rev 0 · gen 4, rev/gen unchanged', historyCheckpoint.includes('undo 0 · redo 可重做 · checkpoint 1') && historyCheckpoint.includes('e2e-checkpoint') && historyCheckpoint.includes('cp-1 · rev 0 · gen 4') && (await cdp.text('#viewport-rev-chip')) === 'rev 0', historyCheckpoint.slice(0, 260));
  check('checkpoint via UI: transcript 已创建检查点 cp-1; restore button enabled', transcriptCheckpoint.includes('已创建检查点 e2e-checkpoint（cp-1 · rev 0 / gen 4）') && (await cdp.evaluate(`!document.querySelector('[data-restore-id="cp-1"]').disabled`)) === true);
  const sceneAfterCheckpoint = await fetchJson(`${BASE}/api/scene`);
  check('checkpoint via HTTP: /api/scene lists cp-1 with revision 0 / generation 4; checkpoint did not move rev/gen', sceneAfterCheckpoint.status === 200 && sceneAfterCheckpoint.json?.revision === 0 && sceneAfterCheckpoint.json?.generation === 4 && sceneAfterCheckpoint.json?.checkpoints?.length === 1 && sceneAfterCheckpoint.json?.checkpoints?.[0]?.id === 'cp-1' && sceneAfterCheckpoint.json?.checkpoints?.[0]?.label === 'e2e-checkpoint' && sceneAfterCheckpoint.json?.checkpoints?.[0]?.revision === 0 && sceneAfterCheckpoint.json?.checkpoints?.[0]?.generation === 4);
  screenshots.checkpoint = await cdp.screenshot('e2e-checkpoint.png');

  // ------------------------------------------------------------ prompt #2 -> accept -> rev 1 / gen 5
  await setInput(cdp, '#prompt-input', 'warm again for the restore test');
  await waitFor(cdp, 'send enabled #2', `!document.querySelector('#send-btn').disabled`, 5000);
  await click(cdp, '#send-btn');
  await waitFor(cdp, 'pending review #2', `document.querySelector('#review-status-chip')?.textContent.trim() === '待审核'`, 15000);
  await sleep(700);
  const reviewPending2 = await cdp.text('#review-body', 4000);
  check('prompt #2 pending batch guards expected_revision 0 + expected_generation 4', reviewPending2.includes('"expected_revision": 0') && reviewPending2.includes('"expected_generation": 4'), reviewPending2.slice(0, 220));
  await click(cdp, '#accept-btn');
  await waitFor(cdp, 'accepted rev 1 / gen 5', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1' && document.querySelector('#review-status-chip')?.textContent.trim() === '已接受'`, 40000);
  await waitFor(cdp, 'after.png #2', imageLoaded('files/after.png'), 20000);
  await waitFor(cdp, 'checkpoint restore button enabled after accept', `!document.querySelector('[data-restore-id="cp-1"]').disabled`, 8000);
  await sleep(400);
  const historyAfterAccept2 = await cdp.text('#history-section', 1800);
  check('after prompt #2 accept: rev 1 / gen 5, undo 1 / redo none / checkpoint 1, restore enabled', (await cdp.text('#viewport-rev-chip')) === 'rev 1' && (await cdp.text('#status-body', 2500)).includes('generation 5') && historyAfterAccept2.includes('undo 1 · redo 无 · checkpoint 1') && (await cdp.evaluate(`!document.querySelector('[data-restore-id="cp-1"]').disabled`)) === true, historyAfterAccept2.slice(0, 180));

  // ------------------------------------------------------------ restore cp-1 -> rev 2 / gen 6, original scene
  const tRestore = Date.now();
  await click(cdp, '[data-restore-id="cp-1"]');
  await waitFor(cdp, 'restored rev 2', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 2' && document.querySelector('#review-status-chip')?.textContent.trim() === '已恢复'`, 45000);
  await waitFor(cdp, 'after.png after restore', imageLoaded('files/after.png'), 20000);
  await waitFor(cdp, 'scene panel back to original Hero Cube after restore', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(500);
  timings.restore_ui_ms = Date.now() - tRestore;
  const reviewRestored = await cdp.text('#review-body', 3000);
  const transcriptRestored = await cdp.text('#transcript', 10000);
  const historyRestored = await cdp.text('#history-section', 2200);
  const statusRestored = await cdp.text('#status-body', 2500);
  check('restore: rev 2, chip 已恢复, After image loaded', (await cdp.text('#viewport-rev-chip')) === 'rev 2' && (await cdp.text('#review-status-chip')) === '已恢复' && (await cdp.text('#viewport-source-label')) === 'files/after.png');
  check('restore: review 已恢复检查点 · revision 2 + checkpoint label + rev 1→2 · gen 5→6 + diff', reviewRestored.includes('已恢复检查点 · revision 2') && reviewRestored.includes('e2e-checkpoint') && reviewRestored.includes('rev 1 → 2 · gen 5 → 6') && reviewRestored.includes('~ hero_cube') && reviewRestored.includes('像素变化'), reviewRestored.slice(0, 280));
  check('restore: transcript 已恢复到检查点 cp-1（revision 前进）+ 可 undo', transcriptRestored.includes('已恢复到检查点 e2e-checkpoint（cp-1）') && transcriptRestored.includes('revision 1 → 2'), transcriptRestored.slice(-260));
  check('restore: history 已恢复检查点 + undo 2 / redo none / checkpoint 1; restore still enabled', historyRestored.includes('已恢复检查点') && historyRestored.includes('undo 2 · redo 无 · checkpoint 1') && historyRestored.includes('cp-1 · rev 0 · gen 4') && (await cdp.evaluate(`!document.querySelector('[data-restore-id="cp-1"]').disabled`)) === true, historyRestored.slice(0, 220));
  check('restore: status generation 6, undos 2, rev 2; scene back to original (Hero Cube)', statusRestored.includes('generation 6') && statusRestored.includes('undos2') && (await cdp.text('#scene-body', 2000)).includes('Hero Cube'), statusRestored.slice(0, 220));
  screenshots.restored = await cdp.screenshot('e2e-restored.png');

  // ------------------------------------------------------------ undo after restore -> rev 1 / gen 7 (warm scene), redo available
  await click(cdp, '#undo-btn');
  await waitFor(cdp, 'undo-after-restore rev 1', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 1' && document.querySelector('#review-status-chip')?.textContent.trim() === '已撤销'`, 40000);
  await waitFor(cdp, 'scene panel Ember Cube after undo-restore', `document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(400);
  const reviewUndoRestore = await cdp.text('#review-body', 2500);
  const historyUndoRestore = await cdp.text('#history-section', 2000);
  check('undo after restore: rev 1 / gen 7 (warm scene), chip 已撤销, redo enabled', (await cdp.text('#viewport-rev-chip')) === 'rev 1' && (await cdp.text('#status-body', 2500)).includes('generation 7') && reviewUndoRestore.includes('已撤销 · 当前 revision 1') && reviewUndoRestore.includes('rev 2 → 1 · gen 6 → 7') && (await cdp.evaluate(`!document.querySelector('#redo-btn').disabled`)) === true, reviewUndoRestore.slice(0, 240));
  check('undo after restore: history 已撤销 + undo 1 / redo 可重做 / checkpoint 1; Scene panel Ember Cube', historyUndoRestore.includes('undo 1 · redo 可重做 · checkpoint 1') && (await cdp.text('#scene-body', 2000)).includes('Ember Cube'), historyUndoRestore.slice(0, 160));

  // ------------------------------------------------------------ redo after undo -> rev 2 / gen 8 (restored original), redo cleared
  await click(cdp, '#redo-btn');
  await waitFor(cdp, 'redo-after-undo rev 2', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 2' && document.querySelector('#review-status-chip')?.textContent.trim() === '已重做'`, 40000);
  await waitFor(cdp, 'scene panel Hero Cube after redo-restore', `document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 10000);
  await sleep(400);
  const reviewRedoRestore = await cdp.text('#review-body', 2500);
  const historyRedoRestore = await cdp.text('#history-section', 2000);
  check('redo after undo: rev 2 / gen 8 (restored snapshot), chip 已重做, redo disabled', (await cdp.text('#viewport-rev-chip')) === 'rev 2' && (await cdp.text('#status-body', 2500)).includes('generation 8') && reviewRedoRestore.includes('已重做 · 当前 revision 2') && reviewRedoRestore.includes('rev 1 → 2 · gen 7 → 8') && (await cdp.evaluate(`document.querySelector('#redo-btn').disabled`)) === true, reviewRedoRestore.slice(0, 240));
  check('redo after undo: history 已重做 + undo 2 / redo none / checkpoint 1; Scene panel Hero Cube', historyRedoRestore.includes('undo 2 · redo 无 · checkpoint 1') && (await cdp.text('#scene-body', 2000)).includes('Hero Cube'), historyRedoRestore.slice(0, 160));

  // ------------------------------------------------------------ API cleanup: undo x2 -> rev 0 / gen 10; refresh UI
  final: {
    for (let i = 0; i < 2; i += 1) {
      const undo = await fetchJson(`${BASE}/api/undo`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
      if (undo.status !== 200) throw new Error(`cleanup undo failed: HTTP ${undo.status} ${JSON.stringify(undo.json)}`);
    }
  }
  await click(cdp, '#refresh-btn');
  await waitFor(cdp, 'refreshed to rev 0', `document.querySelector('#viewport-rev-chip')?.textContent.trim() === 'rev 0' && document.querySelector('#history-section')?.textContent.includes('undo 0 · redo 可重做 · checkpoint 1')`, 15000);
  // Refresh keeps the current viewport mode; after undo the backend's before and
  // after are both the restored rev0 scene, so either label is the current frame.
  await waitFor(
    cdp,
    'current frame in final state',
    `(() => { const img = document.querySelector('#viewport-image'); const src = document.querySelector('#viewport-source-label')?.textContent.trim(); return !!(img && img.complete && img.naturalWidth > 0 && !img.hidden && (src === 'files/before.png' || src === 'files/after.png')); })()`,
    20000,
  );
  await sleep(500);
  timings.final_refresh_ms = Date.now() - t0;
  const finalHistory = await cdp.text('#history-section', 1800);
  const finalSource = await cdp.text('#viewport-source-label');
  check('final UI after refresh: rev 0, original scene, undo 0 / redo 可重做 / checkpoint 1, redo enabled, current frame loaded', (await cdp.text('#viewport-rev-chip')) === 'rev 0' && finalHistory.includes('undo 0 · redo 可重做 · checkpoint 1') && (await cdp.evaluate(`document.querySelector('#undo-btn').disabled && !document.querySelector('#redo-btn').disabled`)) === true && (await cdp.text('#scene-body', 2000)).includes('Hero Cube') && !(await cdp.text('#scene-body', 2000)).includes('Ember Cube') && (finalSource === 'files/before.png' || finalSource === 'files/after.png'), finalHistory.slice(0, 200));

  // ------------------------------------------------------------ server-side consistency
  const state = await fetchJson(`${BASE}/api/state`);
  const usage = await fetchJson(`${BASE}/api/usage`);
  const finalState = state.json ?? {};
  check('server state: revision 0, generation 10, can_undo false, can_redo true, undo_depth 0', finalState.revision === 0 && finalState.generation === 10 && finalState.can_undo === false && finalState.can_redo === true && finalState.undo_depth === 0, JSON.stringify({ rev: finalState.revision, gen: finalState.generation, can_undo: finalState.can_undo, can_redo: finalState.can_redo }));
  check('server metrics: applies 2, undos 5, redos 2, restores 1', finalState.metrics?.applies === 2 && finalState.metrics?.undos === 5 && finalState.metrics?.redos === 2 && finalState.metrics?.restores === 1, JSON.stringify(finalState.metrics));
  const events = (finalState.log ?? []).map((entry) => entry.event);
  check('server audit log: apply, undo, redo, checkpoint, restore events all recorded', ['apply', 'undo', 'redo', 'checkpoint', 'restore'].every((event) => events.includes(event)), JSON.stringify(events));
  check('server checkpoints: 1 (cp-1, e2e-checkpoint, rev 0, gen 4)', finalState.checkpoints?.length === 1 && finalState.checkpoints[0]?.id === 'cp-1' && finalState.checkpoints[0]?.label === 'e2e-checkpoint' && finalState.checkpoints[0]?.revision === 0 && finalState.checkpoints[0]?.generation === 4);
  check('usage: 2 prompt requests / 2 attempts / mock tokens 0; state.usage matches', usage.status === 200 && usage.json?.requests === 2 && usage.json?.attempts === 2 && usage.json?.prompt_tokens === 0 && usage.json?.completion_tokens === 0 && usage.json?.reasoning_tokens === 0 && usage.json?.cached_tokens === 0 && JSON.stringify(finalState.usage) === JSON.stringify(usage.json), JSON.stringify(usage.json));
  check('final scene: rev0 original (Hero Cube, sun 0.93/10000, 640x360)', finalState.scene_summary?.hero === 'hero_cube' && finalState.scene_summary?.light?.color?.[1] === 0.93 && finalState.scene_summary?.light?.intensity === 10000 && finalState.scene_summary?.resolution?.width === 640);
  const finalScene = await fetchJson(`${BASE}/api/scene`);
  check('final /api/scene: rev 0 / gen 10, original hero name, history can_undo false / can_redo true, 1 checkpoint', finalScene.status === 200 && finalScene.json?.revision === 0 && finalScene.json?.generation === 10 && finalScene.json?.scene?.entities?.hero_cube?.name === 'Hero Cube' && finalScene.json?.history?.can_undo === false && finalScene.json?.history?.can_redo === true && finalScene.json?.checkpoints?.length === 1);
  screenshots.final = await cdp.screenshot('e2e-final.png');

  // ------------------------------------------------------------ JS health
  const exceptions = cdp.events.filter((event) => event.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((event) => event.method === 'Runtime.consoleAPICalled' && event.params.type === 'error');
  check('no uncaught JS exceptions during the run', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 300));
  check('no console errors during the run', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 300));

  fs.writeFileSync(
    path.join(OUT_DIR, 'e2e-result.json'),
    `${JSON.stringify({ base: BASE, prompt: PROMPT_TEXT, timings, checks, screenshots, state: finalState, usage: usage.json, logEvents: events }, null, 2)}\n`,
  );
  console.log(`INFO  timings: initial=${timings.initial_load_ms}ms prompt=${timings.prompt_ms}ms apply_ui=${timings.apply_ui_ms}ms undo_ui=${timings.undo_ui_ms}ms redo_ui=${timings.redo_ui_ms}ms restore_ui=${timings.restore_ui_ms}ms`);
  console.log(`INFO  screenshots: ${Object.values(screenshots).join(' | ')}`);
  console.log(`RESULT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL  browser E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try {
    if (cdp) await cdp.send('Browser.close');
  } catch {
    // ignore
  }
  await sleep(400);
  try {
    chrome.kill();
  } catch {
    // ignore
  }
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try {
      fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
      break;
    } catch {
      await sleep(300);
    }
  }
}

process.exit(failed === 0 ? 0 : 1);
