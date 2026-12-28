#!/usr/bin/env node
/**
 * browser-entity-lock-persistence-e2e.mjs — real-Chrome E2E for P2-50:
 * entity locks persisted per scene/project + single-entity delete protection.
 *
 * Outliner locks are now stored in localStorage `nx.studio.locks.v1`
 * (`{version:1, scenes:{<scene key>:[entityId...]}}`, same per-scene key as
 * camera shots), restored when the scene loads (reload/open project) and pruned
 * to existing entities. A locked entity cannot be transformed (existing) and
 * can no longer be deleted from the DETAILS delete button or the Delete key;
 * unlock first. Scene undo/redo never writes locks; deleting an entity prunes
 * its lock record; renaming the current project migrates the lock key.
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-entity-lock-persistence-e2e.mjs http://127.0.0.1:4146
 *
 * Verifies:
 *   - fresh orbit: no lock key, lock buttons aria-pressed=false, hero has handles
 *   - lock hero → storage [hero_cube], aria=true, handles removed, hint
 *     已锁定/不可变换/删除, title mentions 本机持久化, revision unchanged,
 *     transcript 已锁定 … 本机持久化
 *   - lock ice → storage [hero_cube, ice_cube]; two locked rows; hero still primary
 *   - reload → both locks restored (aria, is-locked, no hero handles, hint),
 *     storage unchanged
 *   - Delete key on locked hero and the DETAILS 删除 button are refused with
 *     `删除：hero_cube 已锁定，请先解锁（Outliner 锁图标）`; no arm/no apply,
 *     rev 0, hero still exists
 *   - unlock hero → storage [ice_cube], handles return, transcript 已解锁
 *   - delete unlocked hero (two-step) → rev 1, hero gone, storage [ice_cube],
 *     ice stays locked; undo restores hero unlocked + handles, locks not undoable
 *   - Save As project lock-e2e: project JSON has no lock data (locks are
 *     local-only); opening the project is a new session with no locks while
 *     the orbit lock entry remains in localStorage
 *   - lock hero inside the project → storage key projects/lock-e2e.json
 *   - rename current project → projects/lock-e2e-r.json: lock key migrated
 *     (old key gone, new key [hero_cube]), UI still locked, rev/history intact
 *   - cleanup project files; no uncaught JS exceptions / console errors
 *
 * Env: CHROME_PATH, CDP_PORT (default 9384), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4146').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9384);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/entity-lock-persistence-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
fs.mkdirSync(OUT_DIR, { recursive: true });

const LOCKS_KEY = 'nx.studio.locks.v1';
const PROJECT = 'lock-e2e';
const PROJECT_R = 'lock-e2e-r';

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
async function waitState(predicate, label, timeoutMs = 40000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    const state = await readState();
    if (predicate(state)) return state;
    await sleep(150);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}
async function readScene() { return (await (await fetch(`${BASE}/api/scene`)).json()); }
async function readState() { return (await (await fetch(`${BASE}/api/state`)).json()); }
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(160);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); if (!node) throw new Error('missing ${selector}'); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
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
async function lockStore(cdp) {
  return cdp.evaluate(`(() => { try { const raw = JSON.parse(localStorage.getItem(${JSON.stringify(LOCKS_KEY)}) || 'null'); return raw?.scenes && typeof raw.scenes === 'object' ? raw.scenes : {}; } catch { return {}; } })()`);
}
async function lockRows(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#entity-list .entity-li')).map((li) => ({ id: li.querySelector('.entity-row')?.dataset.entityId ?? '', locked: li.querySelector('.entity-lock-btn')?.getAttribute('aria-pressed') === 'true' })).filter((row) => row.locked).map((row) => row.id)`);
}
async function lockAria(cdp, id) {
  return cdp.evaluate(`document.querySelector('#entity-lock-${id}')?.getAttribute('aria-pressed')`);
}
async function transcript(cdp, n = 8) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-${n}).map((node) => node.textContent.trim()).join(' | ')`);
}
function projectFile(name) { return path.resolve('projects', `${name}.json`); }
function cleanupProjectFiles() {
  for (const file of [
    projectFile(PROJECT), path.resolve('projects', `${PROJECT}.thumb.png`),
    projectFile(PROJECT_R), path.resolve('projects', `${PROJECT_R}.thumb.png`),
  ]) {
    try { fs.rmSync(file, { force: true }); } catch {}
  }
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
cleanupProjectFiles();
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== entity lock persistence E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(400);

  const state0 = await readState();
  const orbitKey = String(state0.scene_summary?.id ?? state0.server?.scene_summary?.id ?? '');
  const baseScene = await readScene();
  const baseHeroX = baseScene.scene.entities.hero_cube.transform.translation[0];
  const initial = {
    orbitKey,
    locks: await lockStore(cdp),
    heroAria: await lockAria(cdp, 'hero_cube'),
    iceAria: await lockAria(cdp, 'ice_cube'),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    rows: await lockRows(cdp),
  };
  check('fresh orbit: no nx.studio.locks.v1 entry, hero/ice lock buttons aria-pressed=false, hero selected with gizmo handles', orbitKey.includes('orbit-showcase') && Object.keys(initial.locks).length === 0 && initial.heroAria === 'false' && initial.iceAria === 'false' && initial.handles === true && initial.rows.length === 0 && baseScene.revision === 0, JSON.stringify(initial));

  // ── lock hero: persisted + blocks transforms ───────────────────────────────
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero locked', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'true' && !document.querySelector('#gizmo-axis-x')`, 8000);
  await sleep(150);
  const afterLockHero = {
    locks: await lockStore(cdp),
    aria: await lockAria(cdp, 'hero_cube'),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    hint: await cdp.evaluate(`document.querySelector('#gizmo-hint')?.textContent.trim() ?? ''`),
    title: await cdp.evaluate(`document.querySelector('#entity-lock-hero_cube')?.title ?? ''`),
    rev: (await readScene()).revision,
    rows: await lockRows(cdp),
    tail: await transcript(cdp, 4),
  };
  check('lock hero: localStorage locks.scenes[orbitKey]=[hero_cube], aria=true, handles removed, hint says 已锁定 + 不可变换/删除, title mentions 本机持久化 + 解锁实体, revision unchanged, transcript 已锁定…本机持久化', JSON.stringify(afterLockHero.locks[orbitKey]) === JSON.stringify(['hero_cube']) && afterLockHero.aria === 'true' && afterLockHero.handles === false && afterLockHero.hint.includes('已锁定') && afterLockHero.hint.includes('不可变换/删除') && afterLockHero.title.includes('本机持久化') && afterLockHero.title.includes('解锁实体 hero_cube') && afterLockHero.rev === 0 && JSON.stringify(afterLockHero.rows) === JSON.stringify(['hero_cube']) && afterLockHero.tail.includes('已锁定 hero_cube') && afterLockHero.tail.includes('本机持久化'), JSON.stringify(afterLockHero));

  // ── lock ice (non-primary) ─────────────────────────────────────────────────
  await click(cdp, '#entity-lock-ice_cube');
  await waitFor(cdp, 'ice locked', `document.querySelector('#entity-lock-ice_cube')?.getAttribute('aria-pressed') === 'true'`, 8000);
  await sleep(150);
  const afterLockIce = {
    locks: await lockStore(cdp),
    rows: await lockRows(cdp),
    primary: await cdp.evaluate(`document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId ?? ''`),
    heroHandles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
  };
  check('lock ice_cube (non-primary): storage [hero_cube, ice_cube], two locked rows, hero stays primary and locked (no handles)', JSON.stringify(afterLockIce.locks[orbitKey]) === JSON.stringify(['hero_cube', 'ice_cube']) && JSON.stringify(afterLockIce.rows.slice().sort()) === JSON.stringify(['hero_cube', 'ice_cube']) && afterLockIce.primary === 'hero_cube' && afterLockIce.heroHandles === false, JSON.stringify(afterLockIce));
  await cdp.screenshot('lock-locked.png');

  // ── reload: locks restored from localStorage ───────────────────────────────
  await cdp.evaluate(`window.__beforeReload = true`);
  await cdp.send('Page.reload');
  await sleep(700);
  await waitFor(cdp, 'reloaded orbit (new page)', `window.__beforeReload === undefined && document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await waitFor(cdp, 'locks restored after reload', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'true' && document.querySelector('#entity-lock-ice_cube')?.getAttribute('aria-pressed') === 'true'`, 12000);
  await waitFor(cdp, 'orbit outliner restored', `!!document.querySelector('#entity-list .entity-row[data-entity-id="hero_cube"]')`, 12000);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero primary after reload', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube'`, 8000);
  await sleep(300);
  const afterReload = {
    locks: await lockStore(cdp),
    rows: await lockRows(cdp),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    hint: await cdp.evaluate(`document.querySelector('#gizmo-hint')?.textContent.trim() ?? ''`),
    heroAria: await lockAria(cdp, 'hero_cube'),
    iceAria: await lockAria(cdp, 'ice_cube'),
    rev: (await readScene()).revision,
  };
  check('reload restores both locks (aria true, rows locked, hero handles absent, hint 已锁定) from localStorage; storage/revision unchanged', afterReload.heroAria === 'true' && afterReload.iceAria === 'true' && JSON.stringify(afterReload.rows.slice().sort()) === JSON.stringify(['hero_cube', 'ice_cube']) && afterReload.handles === false && afterReload.hint.includes('已锁定') && JSON.stringify(afterReload.locks[orbitKey]) === JSON.stringify(['hero_cube', 'ice_cube']) && afterReload.rev === 0, JSON.stringify(afterReload));
  await cdp.screenshot('lock-restored-after-reload.png');

  // ── single-entity delete protection: Delete key + DETAILS delete button ────
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero single selected', `document.querySelectorAll('#entity-list .entity-row.is-selected').length === 1 && document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube'`, 6000);
  await pressKey(cdp, 'Delete');
  await waitFor(cdp, 'Delete key refused (locked)', `Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-3).some((n) => n.textContent.includes('删除：hero_cube 已锁定，请先解锁'))`, 6000);
  const afterKey = {
    rev: (await readScene()).revision,
    heroExists: !!(await readScene()).scene.entities.hero_cube,
    deleteText: await cdp.evaluate(`document.querySelector('#entity-delete-btn')?.textContent.trim() ?? ''`),
    tail: await transcript(cdp, 4),
  };
  check('Delete key on locked hero is refused: 删除：hero_cube 已锁定，请先解锁; no confirm arm, no apply, rev 0, hero still exists', afterKey.rev === 0 && afterKey.heroExists === true && afterKey.deleteText === '删除' && afterKey.tail.includes('删除：hero_cube 已锁定，请先解锁'), JSON.stringify(afterKey));

  await click(cdp, '#entity-delete-btn');
  await sleep(250);
  const afterBtn = {
    rev: (await readScene()).revision,
    heroExists: !!(await readScene()).scene.entities.hero_cube,
    deleteText: await cdp.evaluate(`document.querySelector('#entity-delete-btn')?.textContent.trim() ?? ''`),
    deleteClasses: await cdp.evaluate(`document.querySelector('#entity-delete-btn')?.className ?? ''`),
    tail: await transcript(cdp, 4),
    locks: await lockStore(cdp),
  };
  check('DETAILS 删除 button on locked hero is refused too: button stays 删除 (not 确认删除, no btn-danger), no apply, hero exists, lock record intact', afterBtn.rev === 0 && afterBtn.heroExists === true && afterBtn.deleteText === '删除' && !afterBtn.deleteClasses.split(/\s+/).includes('btn-danger') && afterBtn.tail.includes('删除：hero_cube 已锁定，请先解锁') && JSON.stringify(afterBtn.locks[orbitKey]) === JSON.stringify(['hero_cube', 'ice_cube']), JSON.stringify(afterBtn));
  await cdp.screenshot('lock-delete-blocked.png');

  // ── DETAILS numeric transform form is refused for a locked entity ─────────
  await fill(cdp, '#entity-editor input[name="translation-0"]', '5');
  await click(cdp, '#entity-apply-btn');
  await waitFor(cdp, 'numeric transform refused (locked)', `(() => { const n = document.querySelector('#entity-form-error'); return !!n && n.hidden === false && n.textContent.includes('已锁定'); })()`, 6000);
  const afterForm = {
    error: await cdp.evaluate(`document.querySelector('#entity-form-error')?.textContent.trim() ?? ''`),
    rev: (await readScene()).revision,
    heroX: (await readScene()).scene.entities.hero_cube.transform.translation[0],
    tail: await transcript(cdp, 4),
  };
  check('DETAILS numeric transform (set_transform) is refused for locked hero: form error 变换：hero_cube 已锁定…非变换字段仍可编辑, no apply, rev 0, hero x unchanged', afterForm.error.includes('变换：hero_cube 已锁定') && afterForm.error.includes('非变换字段仍可编辑') && afterForm.rev === 0 && Math.abs(afterForm.heroX - baseHeroX) < 1e-6 && afterForm.tail.includes('变换：hero_cube 已锁定'), JSON.stringify(afterForm));
  await click(cdp, '#entity-reset-btn');
  await sleep(150);

  // ── unlock hero → handles return; delete works; undo does not restore lock ─
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero unlocked', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'false' && !!document.querySelector('#gizmo-axis-x')`, 8000);
  await sleep(150);
  const afterUnlock = {
    locks: await lockStore(cdp),
    aria: await lockAria(cdp, 'hero_cube'),
    iceAria: await lockAria(cdp, 'ice_cube'),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    tail: await transcript(cdp, 4),
  };
  check('unlock hero: storage [ice_cube], hero handles return, ice stays locked, transcript 已解锁 … 恢复变换与删除', JSON.stringify(afterUnlock.locks[orbitKey]) === JSON.stringify(['ice_cube']) && afterUnlock.aria === 'false' && afterUnlock.iceAria === 'true' && afterUnlock.handles === true && afterUnlock.tail.includes('已解锁 hero_cube') && afterUnlock.tail.includes('恢复变换与删除'), JSON.stringify(afterUnlock));

  await click(cdp, '#entity-delete-btn');
  await waitFor(cdp, 'delete armed after unlock', `document.querySelector('#entity-delete-btn')?.textContent.trim() === '确认删除'`, 5000);
  await click(cdp, '#entity-delete-btn');
  const deletedScene = await waitScene((scene) => scene.revision >= 1 && !scene.scene.entities.hero_cube, 'hero deleted (rev 1)', 90000);
  await waitIdle(cdp);
  await sleep(250);
  const afterDelete = {
    rev: deletedScene.revision,
    heroExists: !!deletedScene.scene.entities.hero_cube,
    locks: await lockStore(cdp),
    rows: await lockRows(cdp),
    tail: await transcript(cdp, 5),
  };
  check('delete unlocked hero (two-step) works: rev 1, hero gone, lock storage stays [ice_cube], ice still locked, transcript 已删除实体 hero_cube', afterDelete.rev === 1 && afterDelete.heroExists === false && JSON.stringify(afterDelete.locks[orbitKey]) === JSON.stringify(['ice_cube']) && JSON.stringify(afterDelete.rows) === JSON.stringify(['ice_cube']) && afterDelete.tail.includes('已删除实体 hero_cube'), JSON.stringify(afterDelete));

  await click(cdp, '#undo-btn');
  const undone = await waitScene((scene) => scene.revision === 0 && !!scene.scene.entities.hero_cube, 'undo restores hero rev 0', 90000);
  await waitIdle(cdp);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero selected after undo', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube'`, 6000);
  await sleep(300);
  const afterUndo = {
    rev: undone.revision,
    heroExists: !!undone.scene.entities.hero_cube,
    locks: await lockStore(cdp),
    rows: await lockRows(cdp),
    heroAria: await lockAria(cdp, 'hero_cube'),
    iceAria: await lockAria(cdp, 'ice_cube'),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
  };
  check('scene undo restores hero but locks are not undoable: hero unlocked with handles, ice still locked, storage [ice_cube], rev 0', afterUndo.rev === 0 && afterUndo.heroExists === true && JSON.stringify(afterUndo.locks[orbitKey]) === JSON.stringify(['ice_cube']) && afterUndo.heroAria === 'false' && afterUndo.iceAria === 'true' && afterUndo.handles === true, JSON.stringify(afterUndo));

  // ── Save As project: locks are local-only (not in project JSON) ────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `!document.querySelector('#project-modal').hidden && !!document.querySelector('#project-save-btn')`, 12000);
  await fill(cdp, '#project-name-input', PROJECT);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'save-as project', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${PROJECT}.json') && !!document.querySelector('#project-list .project-card[data-project-name="${PROJECT}"]')`, 15000);
  const saved = JSON.parse(fs.readFileSync(projectFile(PROJECT), 'utf8'));
  const afterSave = { rev: (await readScene()).revision, key: String((await readState()).scene_summary?.id ?? ''), locks: await lockStore(cdp), hasLockData: 'locks' in saved || 'locked' in (saved.entities?.hero_cube ?? {}), entityCount: Object.keys(saved.entities ?? {}).length };
  check('Save As writes projects/lock-e2e.json with 7 entities but no lock data (locks are browser-local); live session stays orbit rev 0 and lock storage keeps [ice_cube]', fs.existsSync(projectFile(PROJECT)) && afterSave.entityCount === 7 && afterSave.hasLockData === false && afterSave.rev === 0 && afterSave.key === orbitKey && JSON.stringify(afterSave.locks[orbitKey]) === JSON.stringify(['ice_cube']), JSON.stringify(afterSave));
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal').hidden === true`, 5000);

  // ── open the project: new session, locks keyed per project (initially empty) ─
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal reopened with card', `!document.querySelector('#project-modal').hidden && !!document.querySelector('#project-list .project-card[data-project-name="${PROJECT}"]')`, 12000);
  await cdp.evaluate(`window.__beforeOpen = true`);
  await click(cdp, `#project-list .project-card[data-project-name="${PROJECT}"]`);
  await sleep(500);
  await waitFor(cdp, 'reloaded into project page', `window.__beforeOpen === undefined && document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 40000);
  await waitFor(cdp, 'project UI ready', `!!document.querySelector('#gizmo-selection-marker') && !!document.querySelector('#entity-list .entity-row[data-entity-id="hero_cube"]') && document.querySelector('#scene-lock-note')?.hidden === true`, 40000);
  const openedState = await waitState((state) => String(state.scene_summary?.id ?? '') === `projects/${PROJECT}.json`, 'opened project key', 30000);
  await click(cdp, '#entity-list .entity-row[data-entity-id="hero_cube"]');
  await waitFor(cdp, 'hero selected in project', `document.querySelector('#entity-list .entity-row.is-primary')?.dataset.entityId === 'hero_cube'`, 8000);
  await waitFor(cdp, 'opened project hero unlocked', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'false'`, 10000);
  const projectKey = `projects/${PROJECT}.json`;
  const afterOpen = {
    key: projectKey,
    rev: openedState.revision,
    heroAria: await lockAria(cdp, 'hero_cube'),
    rows: await lockRows(cdp),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    locks: await lockStore(cdp),
  };
  check('opening the project starts a new rev-0 session with no locks (hero unlocked, handles present, empty project lock key); orbit lock entry [ice_cube] remains in localStorage', afterOpen.rev === 0 && afterOpen.heroAria === 'false' && afterOpen.rows.length === 0 && afterOpen.handles === true && !(projectKey in afterOpen.locks) && JSON.stringify(afterOpen.locks[orbitKey]) === JSON.stringify(['ice_cube']), JSON.stringify(afterOpen));

  // ── lock hero inside the project, then rename the current project ──────────
  await click(cdp, '#entity-lock-hero_cube');
  await waitFor(cdp, 'hero locked in project', `document.querySelector('#entity-lock-hero_cube')?.getAttribute('aria-pressed') === 'true' && !document.querySelector('#gizmo-axis-x')`, 8000);
  await sleep(150);
  const projectLocked = { locks: await lockStore(cdp), rev: (await readScene()).revision };
  check('lock hero inside the opened project stores it under projects/lock-e2e.json (only hero_cube), rev unchanged', JSON.stringify(projectLocked.locks[projectKey]) === JSON.stringify(['hero_cube']) && projectLocked.rev === 0, JSON.stringify(projectLocked));

  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal with current project card', `!document.querySelector('#project-modal').hidden && !!document.querySelector('[data-project-action="rename"][data-project-name="${PROJECT}"]')`, 12000);
  await click(cdp, `[data-project-action="rename"][data-project-name="${PROJECT}"]`);
  await waitFor(cdp, 'rename form open', `document.querySelector('#project-rename-form') && !document.querySelector('#project-rename-form').hidden && document.querySelector('#project-rename-input')?.value === ${JSON.stringify(PROJECT)}`, 6000);
  await fill(cdp, '#project-rename-input', PROJECT_R);
  await click(cdp, '#project-rename-confirm');
  await waitFor(cdp, 'current project renamed in UI', `!!document.querySelector('.project-card[data-project-name="${PROJECT_R}"]') && !document.querySelector('.project-card[data-project-name="${PROJECT}"]')`, 15000);
  const renamedState = await waitState((state) => String(state.scene_summary?.id ?? '') === `projects/${PROJECT_R}.json`, 'renamed project key', 30000);
  await sleep(300);
  const renamedKey = `projects/${PROJECT_R}.json`;
  const afterRename = {
    key: `projects/${PROJECT_R}.json`,
    rev: renamedState.revision,
    heroAria: await lockAria(cdp, 'hero_cube'),
    handles: await cdp.evaluate(`!!document.querySelector('#gizmo-axis-x')`),
    locks: await lockStore(cdp),
    tail: await transcript(cdp, 6),
    fileOld: fs.existsSync(projectFile(PROJECT)),
    fileNew: fs.existsSync(projectFile(PROJECT_R)),
  };
  check('renaming the current project migrates the lock key: old projects/lock-e2e.json entry gone, new projects/lock-e2e-r.json=[hero_cube], UI still locked (no handles), revision 0, files renamed', !(projectKey in afterRename.locks) && JSON.stringify(afterRename.locks[renamedKey]) === JSON.stringify(['hero_cube']) && afterRename.heroAria === 'true' && afterRename.handles === false && afterRename.rev === 0 && afterRename.fileOld === false && afterRename.fileNew === true && afterRename.tail.includes('已重命名项目'), JSON.stringify(afterRename));
  await cdp.screenshot('lock-project-renamed.png');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'entity-lock-persistence-e2e-result.json'), `${JSON.stringify({ base: BASE, orbitKey, projectKey, renamedKey, checks }, null, 2)}\n`);
  console.log(`RESULT ENTITY LOCK PERSISTENCE E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL entity lock persistence E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT ENTITY LOCK PERSISTENCE E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  cleanupProjectFiles();
}
process.exit(failed === 0 ? 0 : 1);
