#!/usr/bin/env node
/**
 * browser-library-tab-e2e.mjs — real-Chrome E2E for P2-40:
 * new 资源库 / Library drawer tab — visual asset library from GET /api/assets:
 * 269 textures / 31 models (300 total), default texture filter, 24-per-page
 * client pagination, search, kind tabs, real texture thumbnails via
 * /api/asset-file, click-to-preview big texture image, model metadata preview
 * (no GLB thumbnail), refresh, honest read-only note. No upload/import/delete.
 *
 * Run against a fresh nx-studio-server:
 *   node crates/nx_studio_server/scripts/browser-library-tab-e2e.mjs http://127.0.0.1:4156
 *
 * Env: CHROME_PATH, CDP_PORT (default 9374), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4156').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9374);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/library-tab-e2e');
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
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(140);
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
  return cdp.evaluate(`document.querySelector('[data-library-stat=${JSON.stringify(name)}]')?.getAttribute('data-value') ?? null`);
}
async function countText(cdp) {
  return cdp.evaluate(`document.querySelector('#library-count')?.textContent.trim() ?? ''`);
}
async function pageText(cdp) {
  return cdp.evaluate(`document.querySelector('#library-page')?.textContent.trim() ?? ''`);
}
async function cards(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#library-grid .library-card')).map((n) => ({ kind: n.getAttribute('data-library-kind'), path: n.getAttribute('data-library-path'), title: n.getAttribute('data-library-title'), selected: n.getAttribute('aria-pressed') === 'true' }))`);
}
async function openLibrary(cdp) {
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="library"]');
  await waitFor(cdp, 'library tab loaded', `document.querySelector('#drawer')?.dataset.tab === 'library' && !!document.querySelector('#library-summary') && !!document.querySelector('#library-grid .library-card')`, 15000);
  await sleep(300);
}
async function thumbLoaded(cdp) {
  return cdp.evaluate(`(() => { const img = document.querySelector('#library-grid .library-card .library-thumb'); return { loaded: !!img && img.complete && img.naturalWidth > 0, src: img?.getAttribute('src') ?? '', w: img?.naturalWidth ?? 0 }; })()`);
}
async function previewLoaded(cdp) {
  return cdp.evaluate(`(() => { const img = document.querySelector('#library-preview-image'); return { exists: !!img, loaded: !!img && img.complete && img.naturalWidth > 0, src: img?.getAttribute('src') ?? '', w: img?.naturalWidth ?? 0 }; })()`);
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
  console.log(`== Library tab E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);
  const apiAssets = (await fetchJson(`${BASE}/api/assets`)).assets ?? [];
  const texAll = apiAssets.filter((item) => item.kind === 'texture');
  const modelAll = apiAssets.filter((item) => item.kind === 'model');

  // ── default texture library ──────────────────────────────────────────────
  await openLibrary(cdp);
  const s0 = { textures: await stat(cdp, 'textures'), models: await stat(cdp, 'models'), total: await stat(cdp, 'total') };
  const meta = await cdp.evaluate(`document.querySelector('#library-meta')?.textContent ?? ''`);
  const note = await cdp.evaluate(`document.querySelector('#library-summary')?.textContent ?? ''`);
  check('Library loads /api/assets: stats == API counts (269 textures / 31 models / 300 total), meta matches; default tab is 贴图', Number(s0.textures) === texAll.length && Number(s0.models) === modelAll.length && Number(s0.total) === apiAssets.length && meta === `贴图 ${texAll.length} · 模型 ${modelAll.length} · 素材 ${apiAssets.length}` && (await cdp.evaluate(`document.querySelector('[data-library-kind="texture"]')?.getAttribute('aria-selected')`)) === 'true', JSON.stringify({ s0, meta }));
  check('honest note: read-only /api/assets + /api/asset-file previews; no upload/import/edit/delete; models metadata only (no GLB thumbnail/3D); not shared/cloud; 24 per page', note.includes('只读可视化浏览') && note.includes('/api/asset-file') && note.includes('不上传、不导入、不编辑、不删除') && note.includes('无 GLB 缩略图 / 3D 预览') && note.includes('共享库 / 云 cache') && note.includes('每页 24'), note.slice(0, 260));
  const c0 = await cards(cdp);
  check('default texture page: 24 cards, all texture; count 显示 24 / 匹配 269 / 共 300; pager 第 1 / 12 页 · 每页 24; prev disabled', c0.length === 24 && c0.every((card) => card.kind === 'texture') && (await countText(cdp)) === `显示 24 / 匹配 ${texAll.length} / 共 ${apiAssets.length}` && (await pageText(cdp)) === `第 1 / ${Math.ceil(texAll.length / 24)} 页 · 每页 24` && (await cdp.evaluate(`document.querySelector('#library-prev')?.disabled`)) === true, JSON.stringify({ n: c0.length, count: await countText(cdp), page: await pageText(cdp) }));
  await waitFor(cdp, 'first texture thumbnail decoded', `(() => { const img = document.querySelector('#library-grid .library-card .library-thumb'); return !!img && img.complete && img.naturalWidth > 0; })()`, 15000);
  const thumb = await thumbLoaded(cdp);
  check('texture thumbnails use /api/asset-file and actually decode (first thumbnail naturalWidth > 0)', thumb.loaded && thumb.w > 0 && thumb.src.startsWith('/api/asset-file?path='), JSON.stringify(thumb));

  // ── click a texture → large preview ───────────────────────────────────────
  await click(cdp, '#library-grid .library-card');
  await waitFor(cdp, 'texture preview image decoded', `(() => { const img = document.querySelector('#library-preview-image'); return !!img && img.complete && img.naturalWidth > 0; })()`, 15000);
  const p1 = await previewLoaded(cdp);
  const preview1 = await cdp.evaluate(`(() => ({ title: document.querySelector('#library-preview-title')?.textContent ?? '', kind: document.querySelector('#library-preview-kind')?.textContent ?? '', path: document.querySelector('#library-preview-path')?.textContent ?? '', selected: document.querySelector('#library-grid .library-card')?.getAttribute('aria-pressed') ?? '', selectedClass: document.querySelector('#library-grid .library-card')?.classList.contains('is-selected') }))()`);
  check('clicking a texture card shows selected state + large preview image (decoded) with the same title/path and kind texture', p1.exists && p1.loaded && p1.src.startsWith('/api/asset-file?path=') && preview1.title === c0[0].title && preview1.path === c0[0].path && preview1.kind === 'texture' && preview1.selected === 'true' && preview1.selectedClass === true, JSON.stringify({ p1, preview1 }));
  screenshots.tex = await cdp.screenshot('library-texture-preview.png');

  // ── pagination: next page changes the cards; prev returns ────────────────
  await click(cdp, '#library-next');
  await waitFor(cdp, 'page 2', `document.querySelector('#library-page')?.textContent.trim() === '第 2 / 12 页 · 每页 24'`, 5000);
  const c1 = await cards(cdp);
  check('下一页 shows the second page of textures (24 cards, first path changes); count stays 显示 24 / 匹配 269; prev enabled', c1.length === 24 && c1[0].path !== c0[0].path && c1.every((card) => card.kind === 'texture') && (await countText(cdp)) === `显示 24 / 匹配 ${texAll.length} / 共 ${apiAssets.length}` && (await cdp.evaluate(`document.querySelector('#library-prev')?.disabled`)) === false, JSON.stringify({ first: c1[0].path }));
  await click(cdp, '#library-prev');
  await waitFor(cdp, 'back page 1', `document.querySelector('#library-page')?.textContent.trim() === '第 1 / 12 页 · 每页 24'`, 5000);
  const c2 = await cards(cdp);
  check('上一页 returns to page 1 with the same first texture', c2.length === 24 && c2[0].path === c0[0].path);

  // ── search narrows textures and preview follows the click ────────────────
  await fill(cdp, '#library-search', 'gauge_dial');
  await waitFor(cdp, 'gauge_dial search', `document.querySelectorAll('#library-grid .library-card').length === 1 && document.querySelector('#library-page')?.textContent.trim() === '第 1 / 1 页 · 每页 24'`, 6000);
  const searched = await cards(cdp);
  check('search gauge_dial → exactly 1 texture card, 显示 1 / 匹配 1 / 共 300, single page; prev+next disabled', searched.length === 1 && searched[0].path.includes('gauge_dial') && (await countText(cdp)) === `显示 1 / 匹配 1 / 共 ${apiAssets.length}` && (await cdp.evaluate(`document.querySelector('#library-prev')?.disabled && document.querySelector('#library-next')?.disabled`)) === true, JSON.stringify(searched));
  await click(cdp, '#library-grid .library-card');
  await waitFor(cdp, 'gauge_dial preview', `(() => { const img = document.querySelector('#library-preview-image'); return !!img && img.complete && img.naturalWidth > 0; })()`, 15000);
  const p2 = await previewLoaded(cdp);
  check('clicking the searched texture updates the large preview to gauge_dial', p2.exists && p2.loaded && p2.src.includes('gauge_dial') && p2.w > 0);

  // ── model tab: metadata-only cards/preview (no image) ────────────────────
  await fill(cdp, '#library-search', '');
  await click(cdp, '[data-library-kind="model"]');
  await waitFor(cdp, 'model filter', `document.querySelectorAll('#library-grid .library-card').length === 24 && Array.from(document.querySelectorAll('#library-grid .library-card')).every((n) => n.getAttribute('data-library-kind') === 'model')`, 8000);
  const mc = await cards(cdp);
  check('模型 tab: 24 model cards, count 显示 24 / 匹配 31 / 共 300, pager 第 1 / 2 页; cards have no thumbnail images', mc.length === 24 && mc.every((card) => card.kind === 'model') && (await countText(cdp)) === `显示 24 / 匹配 ${modelAll.length} / 共 ${apiAssets.length}` && (await pageText(cdp)) === `第 1 / 2 页 · 每页 24` && (await cdp.evaluate(`document.querySelectorAll('#library-grid .library-thumb').length`)) === 0, JSON.stringify({ n: mc.length, page: await pageText(cdp) }));
  await click(cdp, '#library-grid .library-card');
  await waitFor(cdp, 'model preview', `!!document.querySelector('#library-preview-model')`, 5000);
  const mp = await cdp.evaluate(`(() => ({ title: document.querySelector('#library-preview-title')?.textContent ?? '', model: document.querySelector('#library-preview-model')?.textContent ?? '', kind: document.querySelector('#library-preview-kind')?.textContent ?? '', meta: document.querySelector('#library-preview-meta')?.textContent ?? '', hasImage: !!document.querySelector('#library-preview-image') }))()`);
  check('clicking a model card shows metadata-only preview (title, kind model, meshes/nodes metadata, "无 GLB 缩略图 / 3D 预览", no image element)', mp.title === mc[0].title && mp.kind === 'model' && mp.model.includes('无 GLB 缩略图 / 3D 预览') && mp.meta.includes('kind model') && mp.meta.includes('meshes') && mp.hasImage === false, JSON.stringify(mp));
  screenshots.model = await cdp.screenshot('library-model-preview.png');

  // ── 全部 tab + refresh keeps state and selected preview ──────────────────
  await click(cdp, '[data-library-kind="all"]');
  await waitFor(cdp, 'all tab', `document.querySelectorAll('#library-grid .library-card').length === 24 && document.querySelector('#library-page')?.textContent.trim() === '第 1 / 13 页 · 每页 24'`, 8000);
  check('全部 tab: 24 of 300 on 第 1 / 13 页, count 显示 24 / 匹配 300 / 共 300; selected model preview retained', (await countText(cdp)) === `显示 24 / 匹配 ${apiAssets.length} / 共 ${apiAssets.length}` && (await cdp.evaluate(`document.querySelector('#library-preview-title')?.textContent ?? ''`)) === mc[0].title && (await cdp.evaluate(`document.querySelector('#library-page')?.textContent.trim()`)) === '第 1 / 13 页 · 每页 24');
  await click(cdp, '#library-refresh');
  await waitFor(cdp, 'library refreshed', `document.querySelectorAll('#library-grid .library-card').length === 24 && Number(document.querySelector('[data-library-stat="total"]')?.getAttribute('data-value')) === ${apiAssets.length}`, 10000);
  check('↻ 刷新 re-reads /api/assets and keeps 全部 tab/page 1 + the selected model preview', Number(await stat(cdp, 'total')) === apiAssets.length && Number(await stat(cdp, 'textures')) === texAll.length && (await cdp.evaluate(`document.querySelector('[data-library-kind="all"]')?.getAttribute('aria-selected')`)) === 'true' && (await cdp.evaluate(`document.querySelector('#library-preview-title')?.textContent ?? ''`)) === mc[0].title);

  // ── no-match search empty state ──────────────────────────────────────────
  await fill(cdp, '#library-search', 'zzz_no_such_asset_zzz');
  await waitFor(cdp, 'library empty state', `!!document.querySelector('#library-empty') && document.querySelectorAll('#library-grid .library-card').length === 0`, 5000);
  const empty = await cdp.evaluate(`document.querySelector('#library-empty')?.textContent ?? ''`);
  check('no-match search: empty hint, 显示 0 / 匹配 0 / 共 300, pager 第 1 / 1 页', empty.includes('没有匹配的资源') && (await countText(cdp)) === `显示 0 / 匹配 0 / 共 ${apiAssets.length}` && (await pageText(cdp)) === '第 1 / 1 页 · 每页 24', empty);
  await fill(cdp, '#library-search', '');
  await waitFor(cdp, 'library restored', `document.querySelectorAll('#library-grid .library-card').length === 24`, 5000);

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'library-tab-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT LIBRARY TAB E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Library tab E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT LIBRARY TAB E2E pass=${checks.length - failed} fail=${failed}`);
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
