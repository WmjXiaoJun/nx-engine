#!/usr/bin/env node
/**
 * browser-activity-tab-e2e.mjs — real-Chrome E2E for P2-38:
 * new 活动 / Activity drawer tab — a session-scoped feed of user prompts,
 * assistant replies and system events (including apply/undo feedback), with
 * stats, kind filters (all/prompt/assistant/system/error), clear-feed, and
 * links to Jobs / Output Log. Not persisted; clearing does not touch the
 * conversation, Jobs journal or scene.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-activity-tab-e2e.mjs http://127.0.0.1:4158
 *
 * Env: CHROME_PATH, CDP_PORT (default 9372), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4158').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9372);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/activity-tab-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
const PROMPT = 'warm the key light and the ground, rename the red cube to Ember Cube';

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
      await sleep(28);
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
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(170);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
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
async function stat(cdp, name) {
  return cdp.evaluate(`document.querySelector('[data-activity-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? null`);
}
async function allStats(cdp) {
  return cdp.evaluate(`Object.fromEntries(Array.from(document.querySelectorAll('[data-activity-stat]')).map((n) => [n.getAttribute('data-activity-stat'), n.getAttribute('data-value')]))`);
}
async function rows(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#activity-list .activity-row')).map((row) => ({ id: Number(row.getAttribute('data-activity-id')), kind: row.getAttribute('data-kind'), level: row.getAttribute('data-level'), text: row.querySelector('.activity-text')?.textContent.trim() ?? '' }))`);
}
async function openActivity(cdp) {
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="activity"]');
  await waitFor(cdp, 'activity tab ready', `document.querySelector('#drawer')?.dataset.tab === 'activity' && !!document.querySelector('#activity-body') && !!document.querySelector('#activity-summary')`, 8000);
  await sleep(250);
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
  console.log(`== Activity tab E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);

  // ── fresh Activity tab ────────────────────────────────────────────────────
  await openActivity(cdp);
  const s0 = await allStats(cdp);
  const note = await cdp.evaluate(`document.querySelector('#activity-summary')?.textContent ?? ''`);
  check('fresh Activity tab: six stat tiles total/prompts/assistants/systems/errors/revision all 0; clear disabled; five filters; empty state', s0.total === '0' && s0.prompts === '0' && s0.assistants === '0' && s0.systems === '0' && s0.errors === '0' && s0.revision === '0' && (await cdp.evaluate(`document.querySelector('#activity-clear-btn')?.disabled`)) === true && (await cdp.evaluate(`document.querySelectorAll('[data-activity-filter]').length`)) === 5 && await cdp.evaluate(`!!document.querySelector('#activity-empty')`), JSON.stringify(s0));
  check('Activity note is honest: session-only (refresh clears), not Jobs/server audit; clearing does not affect conversation/Jobs/scene; links to Jobs + 输出日志', note.includes('不持久化') && note.includes('刷新页面即清空') && note.includes('作业历史 / Jobs') && note.includes('服务端审计日志') && note.includes('清空本活动流不影响对话、Jobs 或场景') && await cdp.evaluate(`!!document.querySelector('#activity-open-jobs') && !!document.querySelector('#activity-open-logs')`), note.slice(0, 260));
  screenshots.empty = await cdp.screenshot('activity-empty.png');

  // ── prompt → assistant → pending → accept: feed records all three kinds ──
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="prompt"]');
  await waitFor(cdp, 'prompt tab open', `document.querySelector('#drawer')?.dataset.tab === 'prompt' && document.querySelector('[data-drawer-panel="prompt"]')?.hidden === false`, 6000);
  await fill(cdp, '#prompt-input', PROMPT);
  await waitFor(cdp, 'send enabled', `document.querySelector('#send-btn')?.disabled === false`, 5000);
  await click(cdp, '#send-btn');
  await waitFor(cdp, 'pending review', `document.querySelector('#review-status-chip')?.textContent.trim() === '待审核' && document.querySelector('#accept-btn')?.disabled === false`, 20000);
  await waitFor(cdp, 'assistant + tool call in transcript', `document.querySelector('#transcript')?.textContent.includes('tool_call') && !!document.querySelector('#transcript .msg-assistant .msg-text')`, 12000);
  await sleep(700);
  await click(cdp, '#accept-btn');
  await waitScene((scene) => scene.revision >= 1, 'accept rev1', 60000);
  await waitFor(cdp, 'accepted chip + Ember Cube', `document.querySelector('#review-status-chip')?.textContent.trim() === '已接受' && document.querySelector('#scene-body')?.textContent.includes('Ember Cube')`, 30000);
  await waitIdle(cdp);
  await openActivity(cdp);

  await waitFor(cdp, 'activity has prompt/assistant/system rows', `!!document.querySelector('#activity-list .activity-row[data-kind="prompt"]') && !!document.querySelector('#activity-list .activity-row[data-kind="assistant"]') && !!document.querySelector('#activity-list .activity-row[data-kind="system"]')`, 10000);
  const s1 = await allStats(cdp);
  const list1 = await rows(cdp);
  const promptRow = list1.find((row) => row.kind === 'prompt');
  const assistantRow = list1.find((row) => row.kind === 'assistant');
  const systemRows = list1.filter((row) => row.kind === 'system');
  check('prompt → assistant → accept: feed has prompt row (full prompt text), ≥1 assistant reply text, ≥1 system event; newest first (ids descending)', !!promptRow && promptRow.text.includes('warm the key light') && !!assistantRow && assistantRow.text.length > 5 && systemRows.length >= 2 && list1.every((row, index) => index === 0 || list1[index - 1].id > row.id), JSON.stringify({ prompt: promptRow?.text.slice(0, 80), assistant: assistantRow?.text.slice(0, 80), systems: systemRows.length }));
  check('stats/meta after prompt+accept: prompts 1, assistants ≥1, systems ≥2, errors 0, revision 1; total = prompts+assistants+systems; meta text matches', s1.prompts === '1' && Number(s1.assistants) >= 1 && Number(s1.systems) >= 2 && s1.errors === '0' && s1.revision === '1' && Number(s1.total) === Number(s1.prompts) + Number(s1.assistants) + Number(s1.systems) && (await cdp.evaluate(`document.querySelector('#activity-meta')?.textContent ?? ''`)).includes(`活动 ${s1.total} · 提示 1`), JSON.stringify(s1));
  screenshots.feed = await cdp.screenshot('activity-feed.png');

  // ── filters ───────────────────────────────────────────────────────────────
  await click(cdp, '[data-activity-filter="prompt"]');
  await waitFor(cdp, 'prompt filter', `document.querySelectorAll('#activity-list .activity-row').length === 1 && !!document.querySelector('#activity-list .activity-row[data-kind="prompt"]')`, 5000);
  const fp = await rows(cdp);
  check('filter 提示: only the single prompt row remains; stats unchanged', fp.length === 1 && fp[0].kind === 'prompt' && fp[0].text.includes('warm the key light') && (await stat(cdp, 'total')) === s1.total);
  await click(cdp, '[data-activity-filter="assistant"]');
  await waitFor(cdp, 'assistant filter', `document.querySelectorAll('#activity-list .activity-row').length >= 1 && Array.from(document.querySelectorAll('#activity-list .activity-row')).every((r) => r.getAttribute('data-kind') === 'assistant')`, 5000);
  const fa = await rows(cdp);
  check('filter 助手: only assistant rows (≥1, text non-empty); stats unchanged', fa.length >= 1 && fa.every((row) => row.kind === 'assistant' && row.text.length > 5) && (await stat(cdp, 'total')) === s1.total);
  await click(cdp, '[data-activity-filter="system"]');
  await waitFor(cdp, 'system filter', `document.querySelectorAll('#activity-list .activity-row').length >= 2 && Array.from(document.querySelectorAll('#activity-list .activity-row')).every((r) => r.getAttribute('data-kind') === 'system')`, 5000);
  const fsRows = await rows(cdp);
  check('filter 系统: only system event rows (apply/review feedback), count matches stat', fsRows.length === Number(s1.systems) && fsRows.every((row) => row.kind === 'system') && (await stat(cdp, 'total')) === s1.total, JSON.stringify({ systems: fsRows.length }));
  await click(cdp, '[data-activity-filter="error"]');
  await waitFor(cdp, 'error filter empty', `document.querySelectorAll('#activity-list .activity-row').length === 0 && !!document.querySelector('#activity-empty')`, 5000);
  const emptyError = await cdp.evaluate(`document.querySelector('#activity-empty')?.textContent ?? ''`);
  check('filter 错误 with no errors: 0 rows, empty hint names 错误, stats still show 0 errors + unchanged total', emptyError.includes('错误') && (await stat(cdp, 'errors')) === '0' && (await stat(cdp, 'total')) === s1.total, emptyError);
  await click(cdp, '[data-activity-filter="all"]');
  await waitFor(cdp, 'all filter restored', `document.querySelectorAll('#activity-list .activity-row').length === ${Math.min(100, Number(s1.total))}`, 5000);

  // ── undo adds a system activity ───────────────────────────────────────────
  await click(cdp, '#undo-btn');
  await waitScene((scene) => scene.revision === 0, 'undo rev0', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'undo adds system row', `Number(document.querySelector('[data-activity-stat="systems"]')?.getAttribute('data-value')) > ${Number(s1.systems)} && (document.querySelector('#activity-list .activity-row .activity-text')?.textContent ?? '').includes('已撤销')`, 10000);
  const s2 = await allStats(cdp);
  const list2 = await rows(cdp);
  check('undo adds a newest-first system row containing 已撤销; systems count increases, revision back to 0', list2[0].kind === 'system' && list2[0].text.includes('已撤销') && Number(s2.systems) > Number(s1.systems) && s2.revision === '0' && Number(s2.total) === Number(s1.total) + Number(s2.systems) - Number(s1.systems), JSON.stringify({ total: s2.total, systems: s2.systems, rev: s2.revision }));

  // ── reload: activity feed is session-only and empties ────────────────────
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await openActivity(cdp);
  await sleep(400);
  const s3 = await allStats(cdp);
  check('after reload the Activity feed is empty (session-only): total 0, all kinds 0, empty hint present (unlike persisted Jobs)', s3.total === '0' && s3.prompts === '0' && s3.assistants === '0' && s3.systems === '0' && await cdp.evaluate(`!!document.querySelector('#activity-empty')`), JSON.stringify(s3));

  // ── a later viewport apply records a system event; clear affects feed only ─
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + 44, ay + 2, 10);
  await waitScene((scene) => scene.revision >= 1, 'post-reload apply', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'apply system activity', `!!document.querySelector('#activity-list .activity-row[data-kind="system"]')`, 10000);
  const s4 = await allStats(cdp);
  const transcriptBefore = await cdp.evaluate(`document.querySelectorAll('#transcript .msg-system').length`);
  const jobsBefore = await cdp.evaluate(`(JSON.parse(localStorage.getItem('nx.studio.jobs.v1') || '{}').jobs ?? []).length`);
  check('after reload an X drag adds a system activity row again (total ≥1) while the transcript and Jobs journal already exist', Number(s4.total) >= 1 && Number(s4.systems) >= 1 && transcriptBefore >= 1 && jobsBefore >= 2, JSON.stringify({ s4, transcriptBefore, jobsBefore }));

  await click(cdp, '#activity-clear-btn');
  await waitFor(cdp, 'feed cleared', `document.querySelector('[data-activity-stat="total"]')?.getAttribute('data-value') === '0' && !!document.querySelector('#activity-empty') && document.querySelectorAll('#activity-list .activity-row').length === 0`, 5000);
  const s5 = await allStats(cdp);
  const transcriptAfter = await cdp.evaluate(`document.querySelectorAll('#transcript .msg-system').length`);
  const jobsAfter = await cdp.evaluate(`(JSON.parse(localStorage.getItem('nx.studio.jobs.v1') || '{}').jobs ?? []).length`);
  check('清空活动 empties the feed/stats and disables itself, but leaves the transcript system messages and Jobs journal untouched', s5.total === '0' && s5.systems === '0' && (await cdp.evaluate(`document.querySelector('#activity-clear-btn')?.disabled`)) === true && transcriptAfter === transcriptBefore && jobsAfter === jobsBefore, JSON.stringify({ s5, transcriptBefore, transcriptAfter, jobsBefore, jobsAfter }));

  // link to Jobs works from Activity
  await click(cdp, '#activity-open-jobs');
  await waitFor(cdp, 'Jobs opened from Activity', `document.querySelector('#drawer')?.dataset.tab === 'jobs' && document.querySelector('[data-drawer-panel="jobs"]')?.hidden === false`, 6000);
  check('作业历史 link opens the Jobs tab while the Activity feed stays cleared', (await cdp.evaluate(`document.querySelector('#drawer')?.dataset.tab`)) === 'jobs' && s5.total === '0');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'activity-tab-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT ACTIVITY TAB E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Activity tab E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ACTIVITY TAB E2E pass=${checks.length - failed} fail=${failed}`);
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
