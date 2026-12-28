#!/usr/bin/env node
/**
 * browser-checkpoint-management-e2e.mjs — real-Chrome E2E for P2-49:
 * checkpoint rename + two-step delete in the History / Undo History tab.
 *
 * Backend: POST /api/checkpoint-rename {id,label} and POST
 * /api/checkpoint-delete {id} change only the in-memory checkpoint list (label /
 * removal) and persist the state file; they never touch the scene, revision,
 * generation or undo/redo stacks. Deleting a checkpoint makes it unrestorable.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-checkpoint-management-e2e.mjs http://127.0.0.1:4147
 *
 * Verifies:
 *   - seed 3 checkpoints (甲/乙/丙) → History lists cp-1..cp-3; Status tab lists
 *     them and points to the History tab for rename/delete
 *   - rename opens an inline form (prefilled, focused, aria label, save/cancel)
 *     and marks the row is-renaming; whitespace-only label is rejected locally
 *     with an inline error and no change
 *   - rename cp-2 → 乙 · 重命名 and cp-3 → 丙 · 重命名: labels update in UI and
 *     GET /api/scene, order stays, revision/generation/undo untouched,
 *     transcript logs 已重命名检查点; cancel on cp-1 leaves 甲 unchanged
 *   - delete is two-step: first click arms 确认删除 + btn-danger, second click
 *     removes cp-2; arming times out after ~4 s back to 删除; transcript logs
 *     已删除检查点; remaining order [cp-1,cp-3]; revision 0, no undo pushed
 *   - the deleted cp-2 can no longer be restored (API 404 E_CHECKPOINT_NOT_FOUND)
 *   - restoring cp-1 still works (rev 1, remaining checkpoints intact)
 *   - reload: rename cp-3 + delete cp-2 persist; History shows 2 rows with the
 *     renamed labels; checkpoint stat 2; revision 1
 *   - stale row: API deletes cp-3 behind the UI; renaming the stale cp-3 row
 *     gets 404, logs a rename error, refreshes the list to cp-1 only
 *   - API validation: overlong rename label 400 (label unchanged), unknown
 *     delete 404; server log has checkpoint.rename + checkpoint.delete events
 *   - no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9383), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4147').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9383);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/checkpoint-management-e2e');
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
async function api(method, route, body) {
  const response = await fetch(`${BASE}${route}`, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: response.status, json, text };
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); if (!node) throw new Error('missing ${selector}'); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after checkpoint op', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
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
async function cpRows(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('.history-checkpoint')).map((row) => ({ id: row.getAttribute('data-checkpoint-id'), label: row.querySelector('.history-checkpoint-label')?.textContent.trim() ?? '', actions: Array.from(row.querySelectorAll('.history-checkpoint-actions button')).map((b) => b.textContent.trim()) }))`);
}
async function cpIds(scene) {
  const list = Array.isArray(scene?.checkpoints) ? scene.checkpoints : (Array.isArray(scene?.scene?.checkpoints) ? scene.scene.checkpoints : []);
  return list.map((cp) => cp.id);
}
async function cpLabels(scene) {
  const list = Array.isArray(scene?.checkpoints) ? scene.checkpoints : (Array.isArray(scene?.scene?.checkpoints) ? scene.scene.checkpoints : []);
  return list.map((cp) => cp.label);
}
async function tailLog(cdp, n = 4) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-${n}).map((n) => n.textContent.trim()).join(' | ')`);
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
  console.log(`== checkpoint management E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);

  // ── seed 3 checkpoints via API (create UI is covered by the History E2E) ───
  const seedBase = await readScene();
  for (const label of ['甲', '乙', '丙']) {
    const res = await api('POST', '/api/checkpoint', { label });
    if (res.status !== 201) throw new Error(`seed checkpoint failed: ${res.status} ${res.text}`);
  }
  await cdp.evaluate(`window.location.reload()`);
  await sleep(500);
  await waitFor(cdp, 'studio reloaded with checkpoints', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="history"]');
  await waitFor(cdp, 'history 3 checkpoint rows', `document.querySelectorAll('.history-checkpoint').length === 3 && !!document.querySelector('.history-checkpoint-rename[data-checkpoint-id="cp-2"]') && !!document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-2"]')`, 12000);
  const rows0 = await cpRows(cdp);
  check('History lists 3 seeded checkpoints in order (cp-1/甲, cp-2/乙, cp-3/丙), each with 恢复/重命名/删除 actions', JSON.stringify(rows0.map((row) => [row.id, row.label])) === JSON.stringify([['cp-1', '甲'], ['cp-2', '乙'], ['cp-3', '丙']]) && rows0.every((row) => JSON.stringify(row.actions) === JSON.stringify(['恢复', '重命名', '删除'])), JSON.stringify(rows0));

  // ── Status tab still lists them and points to History for management ─────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="status"]');
  await waitFor(cdp, 'status checkpoint list + manage note', `document.querySelectorAll('#checkpoint-list .checkpoint-row').length === 3 && !!document.querySelector('#checkpoint-manage-note')`, 10000);
  const statusInfo = await cdp.evaluate(`({ note: document.querySelector('#checkpoint-manage-note')?.textContent.trim() ?? '', labels: Array.from(document.querySelectorAll('#checkpoint-list .checkpoint-label')).map((n) => n.textContent.trim()) })`);
  check('Status tab lists the same 3 checkpoints (newest first) and its note points to 历史 / Undo History for rename/delete', JSON.stringify(statusInfo.labels) === JSON.stringify(['丙', '乙', '甲']) && statusInfo.note.includes('历史 / Undo History') && statusInfo.note.includes('两步确认') && statusInfo.note.includes('不改场景'), JSON.stringify(statusInfo));
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="history"]');
  await waitFor(cdp, 'history tab again', `document.querySelectorAll('.history-checkpoint').length === 3`, 10000);

  // ── rename form: open, prefilled/focused, whitespace rejected locally ─────
  await click(cdp, '.history-checkpoint-rename[data-checkpoint-id="cp-2"]');
  await waitFor(cdp, 'cp-2 rename form', `!!document.querySelector('#history-checkpoint-rename-input') && document.querySelector('#history-checkpoint-rename-input')?.value === '乙' && !!document.querySelector('#history-checkpoint-rename-save') && !!document.querySelector('#history-checkpoint-rename-cancel')`, 6000);
  await sleep(180);
  const form0 = await cdp.evaluate(`({
    focused: document.activeElement?.id ?? '',
    aria: document.querySelector('#history-checkpoint-rename-input')?.getAttribute('aria-label') ?? '',
    renaming: document.querySelector('.history-checkpoint[data-checkpoint-id="cp-2"]')?.classList.contains('is-renaming'),
    renameDisabled: document.querySelector('.history-checkpoint-rename[data-checkpoint-id="cp-2"]')?.disabled,
    rowLabels: Array.from(document.querySelectorAll('.history-checkpoint-label')).map((n) => n.textContent.trim()),
  })`);
  check('重命名 opens an inline form: prefilled 乙, input focused, aria label, row marked is-renaming, row rename button disabled', form0.focused === 'history-checkpoint-rename-input' && form0.aria === '检查点 cp-2 新标签' && form0.renaming === true && form0.renameDisabled === true && JSON.stringify(form0.rowLabels) === JSON.stringify(['甲', '乙', '丙']), JSON.stringify(form0));

  await fill(cdp, '#history-checkpoint-rename-input', '   ');
  await click(cdp, '#history-checkpoint-rename-save');
  await waitFor(cdp, 'empty-label inline error', `(() => { const n = document.querySelector('#history-checkpoint-error'); return !!n && n.hidden === false && n.textContent.includes('不能为空'); })()`, 4000);
  const emptyReject = await cdp.evaluate(`({ error: document.querySelector('#history-checkpoint-error')?.textContent.trim() ?? '', form: !!document.querySelector('#history-checkpoint-rename-form'), label: document.querySelector('.history-checkpoint[data-checkpoint-id="cp-2"] .history-checkpoint-label')?.textContent.trim() ?? '', busy: document.querySelector('#scene-lock-note')?.hidden })`);
  check('whitespace-only label is rejected inline (不能为空), form stays open, cp-2 label remains 乙, no busy lock', emptyReject.error.includes('不能为空') && emptyReject.form === true && emptyReject.label === '乙' && emptyReject.busy === true, JSON.stringify(emptyReject));

  // ── valid rename cp-2 → 乙 · 重命名 ─────────────────────────────────────────
  await fill(cdp, '#history-checkpoint-rename-input', '乙 · 重命名');
  await click(cdp, '#history-checkpoint-rename-save');
  await waitFor(cdp, 'cp-2 renamed in UI', `document.querySelector('.history-checkpoint[data-checkpoint-id="cp-2"] .history-checkpoint-label')?.textContent.trim() === '乙 · 重命名' && !document.querySelector('#history-checkpoint-rename-form')`, 12000);
  await waitIdle(cdp);
  const sceneAfterRename = await readScene();
  const afterRename = {
    labels: await cpLabels(sceneAfterRename),
    ids: await cpIds(sceneAfterRename),
    revision: sceneAfterRename.revision,
    generation: sceneAfterRename.generation,
    undo: sceneAfterRename.history,
    rows: await cpRows(cdp),
    errorHidden: await cdp.evaluate(`document.querySelector('#history-checkpoint-error')?.hidden === true`),
    tail: await tailLog(cdp, 4),
  };
  check('rename cp-2 saves: UI + GET /api/scene label 乙 · 重命名, order/ids unchanged, revision/generation/undo untouched, error hidden, transcript 已重命名检查点 cp-2', afterRename.labels[1] === '乙 · 重命名' && JSON.stringify(afterRename.ids) === JSON.stringify(['cp-1', 'cp-2', 'cp-3']) && JSON.stringify(afterRename.labels) === JSON.stringify(['甲', '乙 · 重命名', '丙']) && afterRename.revision === seedBase.revision && afterRename.generation === seedBase.generation && afterRename.undo.undo_depth === 0 && afterRename.undo.can_undo === false && afterRename.errorHidden === true && afterRename.tail.includes('已重命名检查点 cp-2') && afterRename.rows[1].label === '乙 · 重命名', JSON.stringify(afterRename));

  // ── rename cp-3 → 丙 · 重命名 (screenshot inline form) ─────────────────────
  await click(cdp, '.history-checkpoint-rename[data-checkpoint-id="cp-3"]');
  await waitFor(cdp, 'cp-3 rename form', `document.querySelector('#history-checkpoint-rename-input')?.value === '丙'`, 6000);
  await cdp.screenshot('checkpoint-rename-inline.png');
  await fill(cdp, '#history-checkpoint-rename-input', '丙 · 重命名');
  await click(cdp, '#history-checkpoint-rename-save');
  await waitFor(cdp, 'cp-3 renamed in UI', `document.querySelector('.history-checkpoint[data-checkpoint-id="cp-3"] .history-checkpoint-label')?.textContent.trim() === '丙 · 重命名' && !document.querySelector('#history-checkpoint-rename-form')`, 12000);
  await waitIdle(cdp);
  const sceneAfterRename3 = await readScene();
  check('rename cp-3 saves: label 丙 · 重命名 in UI + API, transcript 已重命名检查点 cp-3, order still cp-1..cp-3', (await cpLabels(sceneAfterRename3))[2] === '丙 · 重命名' && (await cpIds(sceneAfterRename3)).join(',') === 'cp-1,cp-2,cp-3' && (await tailLog(cdp, 4)).includes('已重命名检查点 cp-3'), JSON.stringify({ labels: await cpLabels(sceneAfterRename3), tail: await tailLog(cdp, 4) }));

  // ── cancel rename on cp-1 leaves 甲 unchanged ──────────────────────────────
  await click(cdp, '.history-checkpoint-rename[data-checkpoint-id="cp-1"]');
  await waitFor(cdp, 'cp-1 rename form', `document.querySelector('#history-checkpoint-rename-input')?.value === '甲'`, 6000);
  await fill(cdp, '#history-checkpoint-rename-input', '不应保存');
  await click(cdp, '#history-checkpoint-rename-cancel');
  await waitFor(cdp, 'cp-1 rename cancelled', `!document.querySelector('#history-checkpoint-rename-form')`, 6000);
  await sleep(150);
  const afterCancel = await cpRows(cdp);
  check('取消 closes the form without changing the label (cp-1 remains 甲) or bumping the revision', afterCancel[0].label === '甲' && (await readScene()).revision === seedBase.revision, JSON.stringify(afterCancel));
  await cdp.screenshot('checkpoint-management-rows.png');

  // ── two-step delete: arm → timeout → still there ───────────────────────────
  await click(cdp, '.history-checkpoint-delete[data-checkpoint-id="cp-1"]');
  await waitFor(cdp, 'cp-1 delete armed', `document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-1"]')?.textContent.trim() === '确认删除' && document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-1"]')?.classList.contains('btn-danger')`, 5000);
  const armed = await cdp.evaluate(`({ armedText: document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-1"]')?.textContent.trim(), title: document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-1"]')?.title ?? '', count: document.querySelectorAll('.history-checkpoint').length })`);
  check('first 删除 click arms two-step confirm (确认删除 + btn-danger + 再次点击 title) and does not delete', armed.armedText === '确认删除' && armed.title.includes('再次点击确认删除') && armed.count === 3 && (await readScene()).revision === seedBase.revision && (await cpIds(await readScene())).length === 3, JSON.stringify(armed));
  await waitFor(cdp, 'arm auto-clears after ~4 s', `document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-1"]')?.textContent.trim() === '删除'`, 7000);
  check('unconfirmed arm expires after ~4 s back to 删除; all 3 checkpoints remain', (await cpRows(cdp)).length === 3 && (await readScene()).revision === seedBase.revision, JSON.stringify(await cpRows(cdp)));

  // ── confirm delete cp-2 ────────────────────────────────────────────────────
  await click(cdp, '.history-checkpoint-delete[data-checkpoint-id="cp-2"]');
  await waitFor(cdp, 'cp-2 delete armed', `document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-2"]')?.textContent.trim() === '确认删除'`, 5000);
  await cdp.screenshot('checkpoint-delete-armed.png');
  await click(cdp, '.history-checkpoint-delete[data-checkpoint-id="cp-2"]');
  await waitFor(cdp, 'cp-2 deleted', `!document.querySelector('.history-checkpoint[data-checkpoint-id="cp-2"]') && document.querySelectorAll('.history-checkpoint').length === 2`, 12000);
  await waitIdle(cdp);
  const sceneAfterDelete = await readScene();
  const stateAfterDelete = await readState();
  const afterDelete = {
    ids: await cpIds(sceneAfterDelete),
    labels: await cpLabels(sceneAfterDelete),
    rows: await cpRows(cdp),
    revision: sceneAfterDelete.revision,
    generation: sceneAfterDelete.generation,
    undo: sceneAfterDelete.history,
    stateRevision: stateAfterDelete.revision,
    stateGeneration: stateAfterDelete.generation,
    tail: await tailLog(cdp, 4),
  };
  check('second 删除 click removes cp-2 (乙 · 重命名): 2 rows left cp-1/cp-3, API checkpoints [cp-1,cp-3], revision/generation 0, no undo pushed, transcript 已删除检查点 cp-2', JSON.stringify(afterDelete.ids) === JSON.stringify(['cp-1', 'cp-3']) && JSON.stringify(afterDelete.labels) === JSON.stringify(['甲', '丙 · 重命名']) && JSON.stringify(afterDelete.rows.map((row) => [row.id, row.label])) === JSON.stringify([['cp-1', '甲'], ['cp-3', '丙 · 重命名']]) && afterDelete.revision === seedBase.revision && afterDelete.generation === seedBase.generation && afterDelete.stateRevision === seedBase.revision && afterDelete.stateGeneration === seedBase.generation && afterDelete.undo.undo_depth === 0 && afterDelete.undo.can_undo === false && afterDelete.tail.includes('已删除检查点 cp-2'), JSON.stringify(afterDelete));

  // ── deleted checkpoint can no longer be restored ───────────────────────────
  const restoreDeleted = await api('POST', '/api/restore', { id: 'cp-2' });
  check('deleted cp-2 can no longer be restored: POST /api/restore → 404 E_CHECKPOINT_NOT_FOUND, state unchanged', restoreDeleted.status === 404 && restoreDeleted.json?.code === 'E_CHECKPOINT_NOT_FOUND' && restoreDeleted.json?.checkpoint === 'cp-2' && (await readScene()).revision === seedBase.revision, JSON.stringify(restoreDeleted));

  // ── restore cp-1 still works after management ─────────────────────────────
  await click(cdp, '.history-checkpoint-restore[data-checkpoint-id="cp-1"]');
  const restored = await waitScene((scene) => scene.revision >= 1, 'restore cp-1 rev1', 90000);
  await waitIdle(cdp);
  await waitFor(cdp, 'restored rows intact', `document.querySelectorAll('.history-checkpoint').length === 2 && !!document.querySelector('.history-checkpoint[data-checkpoint-id="cp-1"]')`, 12000);
  const afterRestore = { ids: await cpIds(restored), labels: await cpLabels(restored), revision: restored.revision, rows: await cpRows(cdp), tail: await tailLog(cdp, 5) };
  check('恢复 cp-1 still works: revision → 1, remaining checkpoints [cp-1,cp-3] with renamed labels, transcript 已恢复到检查点 甲（cp-1）', afterRestore.revision === 1 && JSON.stringify(afterRestore.ids) === JSON.stringify(['cp-1', 'cp-3']) && JSON.stringify(afterRestore.labels) === JSON.stringify(['甲', '丙 · 重命名']) && JSON.stringify(afterRestore.rows.map((row) => row.id)) === JSON.stringify(['cp-1', 'cp-3']) && afterRestore.tail.includes('已恢复到检查点 甲（cp-1）'), JSON.stringify(afterRestore));

  // ── reload: rename/delete persist; UI reflects the server state ────────────
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="history"]');
  await waitFor(cdp, 'history after reload', `document.querySelectorAll('.history-checkpoint').length === 2 && document.querySelector('.history-checkpoint-delete[data-checkpoint-id="cp-3"]')`, 12000);
  const sceneAfterReload = await readScene();
  const afterReload = {
    ids: await cpIds(sceneAfterReload),
    labels: await cpLabels(sceneAfterReload),
    rows: await cpRows(cdp),
    revision: sceneAfterReload.revision,
    cpsStat: await cdp.evaluate(`document.querySelector('[data-history-stat="checkpoints"]')?.getAttribute('data-value')`),
    revStat: await cdp.evaluate(`document.querySelector('[data-history-stat="revision"]')?.getAttribute('data-value')`),
  };
  check('after reload: 2 checkpoints persist with the renamed labels (丙 · 重命名) and cp-2 gone; checkpoint stat 2, revision 1', JSON.stringify(afterReload.labels) === JSON.stringify(['甲', '丙 · 重命名']) && JSON.stringify(afterReload.rows.map((row) => [row.id, row.label])) === JSON.stringify([['cp-1', '甲'], ['cp-3', '丙 · 重命名']]) && afterReload.cpsStat === '2' && afterReload.revStat === '1' && afterReload.revision === 1, JSON.stringify(afterReload));
  await cdp.screenshot('checkpoint-management-done.png');

  // ── stale row: API deletes cp-3; renaming the stale row 404s + refreshes ───
  const hiddenDelete = await api('POST', '/api/checkpoint-delete', { id: 'cp-3' });
  if (hiddenDelete.status !== 200) throw new Error(`hidden delete failed: ${hiddenDelete.status} ${hiddenDelete.text}`);
  const staleUiCount = await cdp.evaluate(`document.querySelectorAll('.history-checkpoint').length`);
  await click(cdp, '.history-checkpoint-rename[data-checkpoint-id="cp-3"]');
  await waitFor(cdp, 'stale cp-3 rename form', `document.querySelector('#history-checkpoint-rename-input')?.value === '丙 · 重命名'`, 6000);
  await fill(cdp, '#history-checkpoint-rename-input', 'stale');
  await click(cdp, '#history-checkpoint-rename-save');
  await waitFor(cdp, 'stale rename error transcript', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-4).some((n) => n.textContent.includes('重命名检查点失败'))`, 12000);
  await waitFor(cdp, 'stale row refreshed away', `document.querySelectorAll('.history-checkpoint').length === 1 && !document.querySelector('.history-checkpoint[data-checkpoint-id="cp-3"]')`, 12000);
  await waitIdle(cdp);
  const staleScene = await readScene();
  const stale = { staleUiCount, ids: await cpIds(staleScene), rows: await cpRows(cdp), revision: staleScene.revision, busy: await cdp.evaluate(`document.querySelector('#scene-lock-note')?.hidden === true`), tail: await tailLog(cdp, 6) };
  check('stale row: API deleted cp-3 behind the UI (stale UI had 2 rows); renaming cp-3 gets 404, logs 重命名检查点失败, refreshes to cp-1 only, clears busy, revision stays 1', stale.staleUiCount === 2 && JSON.stringify(stale.ids) === JSON.stringify(['cp-1']) && stale.rows.length === 1 && stale.rows[0].id === 'cp-1' && stale.revision === 1 && stale.busy === true && stale.tail.includes('重命名检查点失败') && stale.tail.includes('E_CHECKPOINT_NOT_FOUND'), JSON.stringify(stale));

  // ── API validation + audit log evidence ────────────────────────────────────
  const longRename = await api('POST', '/api/checkpoint-rename', { id: 'cp-1', label: 'a'.repeat(121) });
  const unknownDelete = await api('POST', '/api/checkpoint-delete', { id: 'cp-999' });
  const stateFinal = await readState();
  const logEvents = (Array.isArray(stateFinal.log) ? stateFinal.log : []).map((entry) => `${entry.event}:${entry.checkpoint ?? ''}`);
  check('API validation: overlong rename label → 400 (cp-1 label unchanged), unknown delete → 404 E_CHECKPOINT_NOT_FOUND; server log has checkpoint.rename + checkpoint.delete events', longRename.status === 400 && unknownDelete.status === 404 && unknownDelete.json?.code === 'E_CHECKPOINT_NOT_FOUND' && (await cpLabels(await readScene()))[0] === '甲' && logEvents.includes('checkpoint.rename:cp-2') && logEvents.includes('checkpoint.rename:cp-3') && logEvents.includes('checkpoint.delete:cp-2') && logEvents.includes('checkpoint.delete:cp-3'), JSON.stringify({ longRename: longRename.status, unknownDelete: unknownDelete.status, logEvents: logEvents.filter((e) => e.startsWith('checkpoint.')) }));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'checkpoint-management-e2e-result.json'), `${JSON.stringify({ base: BASE, checks }, null, 2)}\n`);
  console.log(`RESULT CHECKPOINT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL checkpoint management E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CHECKPOINT MANAGEMENT E2E pass=${checks.length - failed} fail=${failed}`);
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
