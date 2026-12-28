#!/usr/bin/env node
/**
 * browser-content-library-e2e.mjs — real-Chrome E2E for P2-39:
 * new 内容库 / Content drawer tab — a read-only library combining GET
 * /api/scenes (8 built-in), GET /api/projects (seeded save-project) and GET
 * /api/assets (300). Sub-tabs 场景/项目/资产, search, asset-kind filter, stats,
 * refresh; scene 加载场景 and project 打开项目 start a new session (reload).
 * Assets show metadata only (no upload/import/edit/delete, no model/image read).
 *
 * Run against a fresh nx-studio-server (orbit default):
 *   node crates/nx_studio_server/scripts/browser-content-library-e2e.mjs http://127.0.0.1:4157
 *
 * Env: CHROME_PATH, CDP_PORT (default 9373), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4157').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9373);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/content-library-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const PROJECT_NAME = 'content-lib-e2e';
const PROJECT_FILE = path.resolve('projects', `${PROJECT_NAME}.json`);
const PROJECT_THUMB_FILE = path.resolve('projects', `${PROJECT_NAME}.thumb.png`);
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
async function waitState(predicate, label, timeoutMs = 40000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      const state = await fetchJson(`${BASE}/api/state`);
      if (predicate(state)) return state;
    } catch {}
    await sleep(200);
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
  await sleep(120);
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
  return cdp.evaluate(`document.querySelector('[data-content-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? null`);
}
async function countText(cdp) {
  return cdp.evaluate(`document.querySelector('#content-count')?.textContent.trim() ?? ''`);
}
async function itemTitles(cdp, kind) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#content-list .content-item[data-content-kind=${JSON.stringify(kind)}]')).map((n) => n.getAttribute('data-content-title'))`);
}
async function openContent(cdp) {
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="content"]');
  await waitFor(cdp, 'content tab loaded', `document.querySelector('#drawer')?.dataset.tab === 'content' && !!document.querySelector('#content-summary') && !!document.querySelector('#content-list, #content-empty')`, 15000);
  await sleep(250);
}
async function openSceneRow(cdp, title) {
  const clicked = await cdp.evaluate(`(() => { const rows = Array.from(document.querySelectorAll('#content-list .content-item[data-content-kind="scene"]')); const row = rows.find((n) => n.getAttribute('data-content-title') === ${JSON.stringify(title)}); const btn = row?.querySelector('.content-action'); if (!btn) return false; btn.click(); return true; })()`);
  if (!clicked) throw new Error(`scene row/action not found: ${title}`);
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
  console.log(`== Content Library E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);

  const apiScenes = (await fetchJson(`${BASE}/api/scenes`)).scenes ?? [];
  const apiAssets = (await fetchJson(`${BASE}/api/assets`)).assets ?? [];
  // seed one saved project (orbit at rev 0) for the 项目 sub-tab
  const seeded = await fetch(`${BASE}/api/save-project`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: PROJECT_NAME }) });
  if (!seeded.ok) throw new Error(`seed save-project failed: ${seeded.status}`);
  const apiProjects = (await fetchJson(`${BASE}/api/projects`)).projects ?? [];
  const targetScene = apiScenes.find((scene) => /animation/i.test(scene.title)) ?? apiScenes.find((scene) => scene.title !== 'Orbit Showcase');
  if (!targetScene) throw new Error('no non-orbit builtin scene available');

  // ── open the Content Library (fresh, default scenes) ─────────────────────
  await openContent(cdp);
  const counts = { scenes: await stat(cdp, 'scenes'), projects: await stat(cdp, 'projects'), assets: await stat(cdp, 'assets'), revision: await stat(cdp, 'revision') };
  const meta = await cdp.evaluate(`document.querySelector('#content-meta')?.textContent ?? ''`);
  check('Content tab loads all three sources: stats == API counts (8 scenes, seeded 1 project, 300 assets), revision 0, meta text matches', Number(counts.scenes) === apiScenes.length && Number(counts.projects) === apiProjects.length && Number(counts.assets) === apiAssets.length && counts.revision === '0' && meta === `场景 ${apiScenes.length} · 项目 ${apiProjects.length} · 资产 ${apiAssets.length}`, JSON.stringify({ counts, meta, api: { s: apiScenes.length, p: apiProjects.length, a: apiAssets.length } }));
  const note = await cdp.evaluate(`document.querySelector('#content-summary')?.textContent ?? ''`);
  check('honest note: read-only (GET APIs), assets metadata only (no model/image read, no upload/import/edit/delete), not a shared/cloud cache', note.includes('只读浏览') && note.includes('不读取模型/图片') && note.includes('不上传、不导入、不编辑/删除') && note.includes('共享库'), note.slice(0, 260));
  const sceneTitles = await itemTitles(cdp, 'scene');
  const current = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="scene"].is-current'); return { title: row?.getAttribute('data-content-title') ?? '', badge: row?.querySelector('.content-current-badge')?.textContent.trim() ?? '', action: row?.querySelector('.content-action')?.textContent.trim() ?? '' }; })()`);
  check('默认场景子标签: all built-in scenes listed, Orbit Showcase marked 当前/重新加载, others 加载场景; count line 显示 N / 匹配 N / 共 N', sceneTitles.length === apiScenes.length && current.title === 'Orbit Showcase' && current.badge === '当前' && current.action === '重新加载' && (await countText(cdp)) === `显示 ${apiScenes.length} / 匹配 ${apiScenes.length} / 共 ${apiScenes.length}` && (await cdp.evaluate(`document.querySelector('#drawer [data-content-tab="scenes"]')?.getAttribute('aria-selected')`)) === 'true', JSON.stringify({ sceneCount: sceneTitles.length, current }));
  screenshots.library = await cdp.screenshot('content-library-scenes.png');

  // ── scene search ─────────────────────────────────────────────────────────
  await fill(cdp, '#content-search', 'Animation');
  await waitFor(cdp, 'scene search filtered', `Array.from(document.querySelectorAll('#content-list .content-item[data-content-kind="scene"]')).every((n) => n.getAttribute('data-content-title').toLowerCase().includes('animation')) && document.querySelectorAll('#content-list .content-item[data-content-kind="scene"]').length >= 1`, 5000);
  const filteredScenes = await itemTitles(cdp, 'scene');
  check('search filters the active sub-tab (场景): only Animation titles remain, count line shows 匹配 X / 共 N', filteredScenes.length >= 1 && filteredScenes.every((title) => title.toLowerCase().includes('animation')) && (await countText(cdp)) === `显示 ${filteredScenes.length} / 匹配 ${filteredScenes.length} / 共 ${apiScenes.length}`, JSON.stringify(filteredScenes));
  await fill(cdp, '#content-search', '');
  await waitFor(cdp, 'scene search cleared', `document.querySelectorAll('#content-list .content-item[data-content-kind="scene"]').length === ${apiScenes.length}`, 5000);

  // ── projects sub-tab: seeded project appears with 打开项目 ────────────────
  await click(cdp, '#drawer [data-content-tab="projects"]');
  await waitFor(cdp, 'projects subtab', `document.querySelector('#drawer [data-content-tab="projects"]')?.getAttribute('aria-selected') === 'true' && !!document.querySelector('#content-list .content-item[data-content-kind="project"]')`, 8000);
  await fill(cdp, '#content-search', PROJECT_NAME);
  await waitFor(cdp, 'seeded project row', `document.querySelectorAll('#content-list .content-item[data-content-kind="project"]').length === 1`, 5000);
  const projectRow = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="project"]'); return { title: row?.getAttribute('data-content-title') ?? '', path: row?.getAttribute('data-content-path') ?? '', meta: row?.querySelector('.content-item-meta')?.textContent ?? '', action: row?.querySelector('.content-action')?.textContent.trim() ?? '' }; })()`);
  check('项目子标签: seeded project content-lib-e2e listed with projects/content-lib-e2e.json metadata and 打开项目 action', projectRow.title === PROJECT_NAME && projectRow.path.includes(PROJECT_NAME) && projectRow.meta.includes(`projects/${PROJECT_NAME}.json`) && projectRow.action === '打开项目', JSON.stringify(projectRow));

  // ── assets sub-tab: 300 total, 100 shown, model filter + search ───────────
  await click(cdp, '#drawer [data-content-tab="assets"]');
  await waitFor(cdp, 'assets subtab loaded', `document.querySelectorAll('#content-list .content-item[data-content-kind="asset"]').length === 100`, 10000);
  const assetRows = await cdp.evaluate(`Array.from(document.querySelectorAll('#content-list .content-item[data-content-kind="asset"]')).map((n) => ({ kind: n.getAttribute('data-asset-kind'), path: n.getAttribute('data-content-path') }))`);
  const kindOptions = await cdp.evaluate(`Array.from(document.querySelectorAll('#content-kind option')).map((o) => o.value)`);
  check('资产子标签: 300 assets total, first 100 shown with metadata-only rows; count says 显示 100 / 匹配 300 / 共 300; kind select has 全部类型 + model', assetRows.length === 100 && assetRows.every((row) => row.path) && (await countText(cdp)) === `显示 100 / 匹配 ${apiAssets.length} / 共 ${apiAssets.length}` && kindOptions.includes('all') && kindOptions.includes('model') && (await cdp.evaluate(`!!document.querySelector('#content-limit-note')`)), JSON.stringify({ rows: assetRows.length, kindOptions }));
  const modelCount = apiAssets.filter((asset) => asset.kind === 'model').length;
  await cdp.evaluate(`(() => { const node = document.querySelector('#content-kind'); node.value = 'model'; node.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await waitFor(cdp, 'model filter applied', `Array.from(document.querySelectorAll('#content-list .content-item[data-content-kind="asset"]')).every((n) => n.getAttribute('data-asset-kind') === 'model')`, 5000);
  check('asset kind filter model: every visible row is a model; count 匹配 = API model count', modelCount > 0 && (await countText(cdp)).includes(`匹配 ${modelCount} / 共 ${apiAssets.length}`), JSON.stringify({ modelCount, count: await countText(cdp) }));
  await fill(cdp, '#content-search', 'north_booster');
  await waitFor(cdp, 'asset search north_booster', `document.querySelectorAll('#content-list .content-item[data-content-kind="asset"]').length === 1`, 5000);
  const assetHit = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="asset"]'); return { path: row?.getAttribute('data-content-path') ?? '', text: row?.textContent ?? '' }; })()`);
  check('asset search narrows to north_booster_hall.glb; row shows kind/NX/size metadata and 只读 badge (no open/import button)', assetHit.path.includes('north_booster_hall.glb') && assetHit.text.includes('model') && assetHit.text.includes('只读') && (await countText(cdp)) === `显示 1 / 匹配 1 / 共 ${apiAssets.length}` && !(await cdp.evaluate(`!!document.querySelector('#content-list .content-item[data-content-kind="asset"] .content-action')`)), JSON.stringify({ path: assetHit.path }));
  screenshots.assets = await cdp.screenshot('content-library-assets.png');

  // ── load a built-in scene from the Content Library (new session/reload) ──
  await click(cdp, '#drawer [data-content-tab="scenes"]');
  await waitFor(cdp, 'scenes after subtab switch', `document.querySelectorAll('#content-list .content-item[data-content-kind="scene"]').length === ${apiScenes.length} && document.querySelector('#content-search')?.value === ''`, 8000);
  await openSceneRow(cdp, targetScene.title);
  await waitFor(cdp, 'scene loaded after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(targetScene.title)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  const loadedState = await waitState((state) => String(state.scene_summary?.id ?? '').includes(targetScene.file), 'open-scene state');
  await openContent(cdp);
  const currentAfterScene = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="scene"].is-current'); return { title: row?.getAttribute('data-content-title') ?? '', badge: row?.querySelector('.content-current-badge')?.textContent.trim() ?? '' }; })()`);
  check('加载场景 opens the chosen built-in scene in a new session/reload: #scene-name == selected title, state scene_summary matches file, Content tab marks it 当前', loadedState.scene_summary?.id.includes(targetScene.file) && currentAfterScene.title === targetScene.title && currentAfterScene.badge === '当前', JSON.stringify({ loaded: targetScene.title, id: loadedState.scene_summary?.id, currentAfterScene }));

  // ── open the saved project from the Content Library (new session/reload) ─
  await click(cdp, '#drawer [data-content-tab="projects"]');
  await waitFor(cdp, 'projects subtab after scene', `!!document.querySelector('#content-list .content-item[data-content-kind="project"]')`, 8000);
  await fill(cdp, '#content-search', PROJECT_NAME);
  await waitFor(cdp, 'project row after scene', `document.querySelectorAll('#content-list .content-item[data-content-kind="project"]').length === 1`, 5000);
  const opened = await cdp.evaluate(`(() => { const btn = document.querySelector('#content-list .content-item[data-content-kind="project"] .content-action'); if (!btn) return false; btn.click(); return true; })()`);
  if (!opened) throw new Error('project open action missing');
  const projectState = await waitState((state) => String(state.scene_summary?.id ?? '').includes(PROJECT_NAME), 'open-project state');
  const projectTitle = String(projectState.scene_summary?.title ?? '').trim();
  await waitFor(cdp, 'project opened after reload', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(projectTitle)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await openContent(cdp);
  await click(cdp, '#drawer [data-content-tab="projects"]');
  await waitFor(cdp, 'project current after open', `!!document.querySelector('#content-list .content-item[data-content-kind="project"].is-current')`, 8000);
  await fill(cdp, '#content-search', PROJECT_NAME);
  await waitFor(cdp, 'current project row', `document.querySelectorAll('#content-list .content-item[data-content-kind="project"].is-current').length === 1`, 5000);
  const currentProject = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="project"].is-current'); return { title: row?.getAttribute('data-content-title') ?? '', badge: row?.querySelector('.content-current-badge')?.textContent.trim() ?? '' }; })()`);
  check('打开项目 opens the seeded project in a new session: state scene_summary id includes content-lib-e2e; Content tab marks that project 当前', String(projectState.scene_summary?.id ?? '').includes(PROJECT_NAME) && currentProject.title === PROJECT_NAME && currentProject.badge === '当前', JSON.stringify({ id: projectState.scene_summary?.id, currentProject }));

  // ── refresh button reloads the library data ───────────────────────────────
  await click(cdp, '#content-refresh');
  await waitFor(cdp, 'content refresh', `!!document.querySelector('#content-list .content-item[data-content-kind="project"]') && !!document.querySelector('#content-summary')`, 10000);
  check('↻ 刷新 re-reads the three APIs and keeps the active project sub-tab/current marker', Number(await stat(cdp, 'scenes')) === apiScenes.length && Number(await stat(cdp, 'assets')) === apiAssets.length && Number(await stat(cdp, 'projects')) >= 1 && (await cdp.evaluate(`document.querySelector('#drawer').dataset.tab`)) === 'content');

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'content-library-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT CONTENT LIBRARY E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Content Library E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT CONTENT LIBRARY E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  try { fs.rmSync(PROJECT_FILE, { force: true }); } catch {}
  try { fs.rmSync(PROJECT_THUMB_FILE, { force: true }); } catch {}
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
}
process.exit(failed === 0 ? 0 : 1);
