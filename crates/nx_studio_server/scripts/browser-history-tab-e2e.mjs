#!/usr/bin/env node
/**
 * browser-history-tab-e2e.mjs — real-Chrome E2E for P2-36:
 * new 历史 / Undo History drawer tab — combines server undo/redo state
 * (`history.undo_depth/can_undo/can_redo`), checkpoints (create + restore) and
 * the local Jobs-journal operation timeline (apply/undo/redo/restore/checkpoint).
 * Verifies the in-tab undo/redo buttons, checkpoint create/restore, timeline
 * rows and persistence after reload. Not a per-step server history / Diff view.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-history-tab-e2e.mjs http://127.0.0.1:4161
 *
 * Env: CHROME_PATH, CDP_PORT (default 9369), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4161').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9369);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/history-tab-e2e');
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
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(170);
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
async function dragHero(cdp, dx = 44) {
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + dx, ay + 2, 10);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function statValue(cdp, name) {
  return cdp.evaluate(`document.querySelector('[data-history-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? null`);
}
async function rows(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#history-list .history-row')).map((row) => ({ kind: row.getAttribute('data-kind'), status: row.getAttribute('data-status'), revision: row.getAttribute('data-revision'), detail: row.querySelector('.history-detail')?.textContent.trim() ?? '' }))`);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-12).map((n) => n.textContent.trim()).join(' | ')`);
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
  console.log(`== History tab E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);
  const base = await readScene();
  const originalX = base.scene.entities.hero_cube.transform.translation[0];

  // ── fresh 历史 / Undo History tab ─────────────────────────────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="history"]');
  await waitFor(cdp, 'history tab ready', `!!document.querySelector('#history-body') && !!document.querySelector('#history-undo-btn') && !!document.querySelector('#history-redo-btn') && !!document.querySelector('#history-checkpoint-label') && !!document.querySelector('#history-checkpoint-btn') && !!document.querySelector('#history-checkpoint-empty') && !!document.querySelector('#history-empty')`, 10000);
  const initial = {
    depth: await statValue(cdp, 'undo_depth'), canUndo: await statValue(cdp, 'can_undo'), canRedo: await statValue(cdp, 'can_redo'),
    cps: await statValue(cdp, 'checkpoints'), rev: await statValue(cdp, 'revision'),
    undoDisabled: await cdp.evaluate(`document.querySelector('#history-undo-btn')?.disabled`), redoDisabled: await cdp.evaluate(`document.querySelector('#history-redo-btn')?.disabled`),
  };
  check('fresh History tab: undo_depth 0, can_undo 否, can_redo 否, 0 checkpoints, revision 0; undo/redo buttons disabled; empty timeline', initial.depth === '0' && initial.canUndo === '否' && initial.canRedo === '否' && initial.cps === '0' && initial.rev === '0' && initial.undoDisabled === true && initial.redoDisabled === true && (await rows(cdp)).length === 0, JSON.stringify(initial));
  const note = await cdp.evaluate(`document.querySelector('#history-summary')?.textContent ?? ''`);
  check('History note is honest: server undo stack only has snapshots/depth (no labels), checkpoints session-scoped, timeline from localStorage Jobs (not server history to jump/diff)', note.includes('仅快照栈') && note.includes('localStorage') && note.includes('检查点保存在当前服务端会话') && note.includes('不是可跳到任意 revision'), note.slice(0, 240));

  // ── apply → in-tab undo → in-tab redo ────────────────────────────────────
  await dragHero(cdp, 44);
  const applied = await waitScene((scene) => scene.revision === 1 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - originalX) > 0.05, 'apply rev1', 60000);
  await waitIdle(cdp);
  const moved1 = applied.scene.entities.hero_cube.transform.translation.slice();
  await waitFor(cdp, 'apply timeline row + undo enabled', `!!document.querySelector('#history-list .history-row[data-kind="apply"]') && document.querySelector('#history-undo-btn')?.disabled === false && Number(document.querySelector('[data-history-stat="undo_depth"]')?.getAttribute('data-value')) >= 1`, 10000);
  let list = await rows(cdp);
  check('apply → timeline row apply (0->1, 1 个操作), undo_depth ≥1, can_undo 是, in-tab 撤销 enabled', list[0]?.kind === 'apply' && list[0]?.revision === '0->1' && list[0]?.detail.includes('1 个操作') && (await statValue(cdp, 'can_undo')) === '是' && (await statValue(cdp, 'undo_depth')) !== '0', JSON.stringify(list[0]));

  await click(cdp, '#history-undo-btn');
  await waitScene((scene) => scene.revision === 0, 'in-tab undo rev0', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'undo row + redo enabled', `!!document.querySelector('#history-list .history-row[data-kind="undo"]') && document.querySelector('#history-redo-btn')?.disabled === false`, 10000);
  check('in-tab 撤销 calls /api/undo: rev0, can_undo 否, can_redo 是, undo button disabled/redo enabled, undo timeline row 1->0', (await statValue(cdp, 'can_undo')) === '否' && (await statValue(cdp, 'can_redo')) === '是' && (await cdp.evaluate(`document.querySelector('#history-undo-btn')?.disabled`)) === true && (await rows(cdp))[0]?.kind === 'undo' && (await rows(cdp))[0]?.revision === '1->0');

  await click(cdp, '#history-redo-btn');
  await waitScene((scene) => scene.revision === 1, 'in-tab redo rev1', 60000);
  await waitIdle(cdp);
  await waitFor(cdp, 'redo row', `!!document.querySelector('#history-list .history-row[data-kind="redo"]')`, 10000);
  list = await rows(cdp);
  check('in-tab 重做 calls /api/redo: rev1, newest-first rows redo 0->1, undo 1->0, apply 0->1, can_redo 否', list.length === 3 && list[0].kind === 'redo' && list[0].revision === '0->1' && list[1].kind === 'undo' && list[2].kind === 'apply' && (await statValue(cdp, 'can_redo')) === '否', JSON.stringify(list.map((row) => ({ kind: row.kind, rev: row.revision }))));

  // ── create checkpoint in History tab ─────────────────────────────────────
  await fill(cdp, '#history-checkpoint-label', '历史点');
  await click(cdp, '#history-checkpoint-btn');
  await waitFor(cdp, 'checkpoint created', `!!document.querySelector('.history-checkpoint[data-checkpoint-id]') && (document.querySelector('.history-checkpoint-label')?.textContent.includes('历史点')) && !!document.querySelector('#history-list .history-row[data-kind="checkpoint"]') && Number(document.querySelector('[data-history-stat="checkpoints"]')?.getAttribute('data-value')) >= 1`, 12000);
  const checkpointId = await cdp.evaluate(`document.querySelector('.history-checkpoint[data-checkpoint-id]')?.getAttribute('data-checkpoint-id') ?? ''`);
  check('＋ 创建检查点 with label 历史点: checkpoint row (cp id/label/revision/gen), checkpoint stat 1, checkpoint timeline row, transcript 已创建检查点', !!checkpointId && (await statValue(cdp, 'checkpoints')) === '1' && (await logs(cdp)).includes('已创建检查点') && (await rows(cdp))[0]?.kind === 'checkpoint', JSON.stringify({ checkpointId }));
  screenshots.history = await cdp.screenshot('history-tab.png');

  // ── edit again, restore the checkpoint from the History tab ──────────────
  await sleep(300);
  await dragHero(cdp, 44);
  const applied2 = await waitScene((scene) => scene.revision === 2 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - moved1[0]) > 0.05, 'apply rev2', 60000);
  await waitIdle(cdp);
  await sleep(300);
  await click(cdp, '.history-checkpoint-restore[data-checkpoint-id]');
  const restored = await waitScene((scene) => scene.revision >= 3 && Math.abs(scene.scene.entities.hero_cube.transform.translation[0] - moved1[0]) < 1e-4, 'restore checkpoint rev3', 90000);
  await waitIdle(cdp);
  await waitFor(cdp, 'restore timeline row', `!!document.querySelector('#history-list .history-row[data-kind="restore"]')`, 10000);
  check('restore button restores the 历史点 checkpoint: hero back at moved1 pose, rev advances to 3, restore timeline row, transcript 已恢复到检查点', restored.revision === 3 && Math.abs(restored.scene.entities.hero_cube.transform.translation[0] - moved1[0]) < 1e-4 && (await rows(cdp))[0]?.kind === 'restore' && (await logs(cdp)).includes('已恢复到检查点') && (await statValue(cdp, 'checkpoints')) === '1', JSON.stringify({ rev: restored.revision }));

  // ── reload: Jobs timeline + checkpoints persist; tab still works ──────────
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="history"]');
  await waitFor(cdp, 'history after reload', `!!document.querySelector('#history-list .history-row[data-kind="restore"]') && !!document.querySelector('.history-checkpoint[data-checkpoint-id]')`, 12000);
  list = await rows(cdp);
  check('after reload: restore/checkpoint/apply timeline rows persist (localStorage Jobs) and checkpoint remains in server session; revision 3', list.some((row) => row.kind === 'restore') && list.some((row) => row.kind === 'checkpoint') && list.filter((row) => row.kind === 'apply').length >= 2 && (await statValue(cdp, 'checkpoints')) === '1' && (await statValue(cdp, 'revision')) === '3', JSON.stringify(list.map((row) => row.kind)));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'history-tab-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT HISTORY TAB E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL history tab E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT HISTORY TAB E2E pass=${checks.length - failed} fail=${failed}`);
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
