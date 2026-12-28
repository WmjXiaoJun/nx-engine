#!/usr/bin/env node
/**
 * browser-project-thumbnails-e2e.mjs — real-Chrome E2E for P2-46:
 * project thumbnails. Save As copies the current after.png to
 * `projects/<name>.thumb.png`, `/api/projects` exposes `thumbnail` +
 * `has_thumbnail`, `GET /api/project-thumb?name=` serves PNG. Project modal
 * cards and Content Library project rows show a real loaded thumbnail. Rename
 * moves the thumb (old URL 404, new loads), trash hides it (404), restore
 * brings it back (API + UI), purge removes it; placeholder path is code-only.
 *
 * Run against a fresh nx-studio-server (orbit default):
 *   node crates/nx_studio_server/scripts/browser-project-thumbnails-e2e.mjs http://127.0.0.1:4150
 *
 * Env: CHROME_PATH, CDP_PORT (default 9380), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4150').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9380);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/project-thumbnails-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const NAME = 'thumb-e2e';
const NAME2 = 'thumb-e2e-r';
fs.mkdirSync(OUT_DIR, { recursive: true });
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
function cleanupFiles() {
  for (const file of [
    `projects/${NAME}.json`, `projects/${NAME}.thumb.png`,
    `projects/${NAME2}.json`, `projects/${NAME2}.thumb.png`,
    `projects/.trash/${NAME}.json`, `projects/.trash/${NAME}.thumb.png`,
    `projects/.trash/${NAME2}.json`, `projects/.trash/${NAME2}.thumb.png`,
  ]) {
    try { fs.rmSync(path.resolve(file), { force: true }); } catch {}
  }
}
cleanupFiles();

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
async function api(method, route, body) {
  const response = await fetch(`${BASE}${route}`, {
    method,
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let parsed = null;
  try { parsed = JSON.parse(text); } catch {}
  return { status: response.status, json: parsed, text };
}
async function projects() { return (await api('GET', '/api/projects')).json?.projects ?? []; }
async function thumbStatus(name) { return (await fetch(`${BASE}/api/project-thumb?name=${encodeURIComponent(name)}`)).status; }
async function pressCtrlS(cdp) {
  await cdp.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', ctrlKey: true, bubbles: true, cancelable: true }))`);
  await sleep(180);
}
async function fill(cdp, selector, value) {
  await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(100);
}
async function click(cdp, selector) {
  const ok = await cdp.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  if (!ok) throw new Error(`click target missing: ${selector}`);
  await sleep(200);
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
  console.log(`== Project thumbnails E2E @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(500);
  const afterResp = await fetch(`${BASE}/files/after.png`);
  check('fixture: /files/after.png exists (200, PNG, non-empty) before Save As', afterResp.status === 200 && (afterResp.headers.get('content-type') ?? '').includes('image/png') && (await afterResp.arrayBuffer()).byteLength > 0);

  // ── Save As via project modal → thumbnail file + list fields + card image ──
  await pressCtrlS(cdp);
  await waitFor(cdp, 'project modal open', `document.querySelector('#project-modal')?.hidden === false`, 8000);
  await fill(cdp, '#project-name-input', NAME);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'project saved and card rendered', `!!document.querySelector('.project-card[data-project-name="${NAME}"]') && !document.querySelector('#project-save-btn')?.disabled`, 15000);
  const listAfterSave = await projects();
  const item1 = listAfterSave.find((item) => item.name === NAME);
  const thumb1 = item1 ? await api('GET', `/api/project-thumb?name=${NAME}`) : null;
  check('save-project / /api/projects expose has_thumbnail=true + thumbnail URL; GET thumbnail returns 200 image/png non-empty', !!item1 && item1.has_thumbnail === true && typeof item1.thumbnail === 'string' && item1.thumbnail === `/api/project-thumb?name=${NAME}` && thumb1?.status === 200 && (thumb1.text.length > 0) && (await thumbStatus(NAME)) === 200, JSON.stringify({ item1 }));
  await waitFor(cdp, 'modal project thumbnail decoded', `(() => { const img = document.querySelector('.project-card[data-project-name="${NAME}"] .project-thumb'); return !!img && img.tagName === 'IMG' && img.complete && img.naturalWidth > 0; })()`, 15000);
  const modalThumb = await cdp.evaluate(`(() => { const card = document.querySelector('.project-card[data-project-name="${NAME}"]'); const img = card?.querySelector('img.project-thumb'); return { src: img?.getAttribute('src') ?? '', w: img?.naturalWidth ?? 0, h: img?.naturalHeight ?? 0, alt: img?.getAttribute('alt') ?? '', count: document.querySelectorAll('#project-list .project-card img.project-thumb').length }; })()`);
  check('project modal card shows a real decoded thumbnail image (src has thumb URL + cache-bust v=modified_unix, naturalWidth>0)', modalThumb.src.startsWith(`/api/project-thumb?name=${NAME}&v=`) && modalThumb.w > 0 && modalThumb.h > 0 && modalThumb.alt.includes('缩略图') && modalThumb.count >= 1, JSON.stringify(modalThumb));
  screenshots.modal = await cdp.screenshot('project-thumbnail-modal.png');
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed', `document.querySelector('#project-modal')?.hidden === true`, 5000);

  // ── Content Library projects sub-tab also shows thumbnail ─────────────────
  await click(cdp, '#drawer .drawer-tab[data-drawer-tab="content"]');
  await waitFor(cdp, 'content library loaded', `!!document.querySelector('#content-summary') && !!document.querySelector('#drawer [data-content-tab="projects"]')`, 12000);
  await click(cdp, '#drawer [data-content-tab="projects"]');
  await fill(cdp, '#content-search', NAME);
  await waitFor(cdp, 'content project thumb', `(() => { const img = document.querySelector('#content-list .content-item[data-content-kind="project"] img.content-project-thumb'); return !!img && img.complete && img.naturalWidth > 0; })()`, 12000);
  const contentThumb = await cdp.evaluate(`(() => { const row = document.querySelector('#content-list .content-item[data-content-kind="project"]'); const img = row?.querySelector('img.content-project-thumb'); return { title: row?.getAttribute('data-content-title') ?? '', src: img?.getAttribute('src') ?? '', w: img?.naturalWidth ?? 0 }; })()`);
  check('Content Library project row shows the same decoded thumbnail (content-project-thumb, src thumb URL + v=)', contentThumb.title === NAME && contentThumb.src.startsWith(`/api/project-thumb?name=${NAME}&v=`) && contentThumb.w > 0, JSON.stringify(contentThumb));
  screenshots.content = await cdp.screenshot('project-thumbnail-content.png');

  // ── rename via API moves thumb: old URL 404, new URL 200; modal card loads new ─
  const renamed = await api('POST', '/api/rename-project', { name: NAME, newName: NAME2 });
  const listRenamed = await projects();
  const item2 = listRenamed.find((item) => item.name === NAME2);
  check('rename-project moves the thumbnail: new item has_thumbnail/thumbnail, GET new thumb 200, old thumb URL 404', renamed.status === 200 && !!item2 && item2.has_thumbnail === true && (await thumbStatus(NAME2)) === 200 && (await thumbStatus(NAME)) === 404 && !listRenamed.some((item) => item.name === NAME), JSON.stringify({ renamed: renamed.status, item2, old: await thumbStatus(NAME), new: await thumbStatus(NAME2) }));
  await pressCtrlS(cdp);
  await waitFor(cdp, 'project modal reopened', `document.querySelector('#project-modal')?.hidden === false`, 8000);
  await waitFor(cdp, 'renamed card + decoded thumb', `(() => { const img = document.querySelector('.project-card[data-project-name="${NAME2}"] .project-thumb'); return !!img && img.tagName === 'IMG' && img.complete && img.naturalWidth > 0; })()`, 12000);
  const renamedCard = await cdp.evaluate(`(() => { const card = document.querySelector('.project-card[data-project-name="${NAME2}"]'); const img = card?.querySelector('img.project-thumb'); return { src: img?.getAttribute('src') ?? '', w: img?.naturalWidth ?? 0, oldExists: !!document.querySelector('.project-card[data-project-name="${NAME}"]') }; })()`);
  check('modal refresh after rename shows only the renamed card with its decoded thumbnail', renamedCard.src.startsWith(`/api/project-thumb?name=${NAME2}&v=`) && renamedCard.w > 0 && renamedCard.oldExists === false, JSON.stringify(renamedCard));
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed (rename)', `document.querySelector('#project-modal')?.hidden === true`, 5000);

  // ── trash → thumb 404; restore → thumb 200; UI modal card thumb again ─────
  const trashed = await api('POST', '/api/delete-project', { name: NAME2 });
  const listTrash = await projects();
  const trashList = (await api('GET', '/api/trash-projects')).json?.projects ?? [];
  check('delete-project moves JSON+thumb into trash: not in /api/projects, thumb URL 404, listed in trash', trashed.status === 200 && !listTrash.some((item) => item.name === NAME2) && (await thumbStatus(NAME2)) === 404 && trashList.some((item) => item.name === NAME2), JSON.stringify({ trashed: trashed.status, trashNames: trashList.map((p) => p.name) }));
  const restored = await api('POST', '/api/restore-project', { name: NAME2 });
  const listRestored = await projects();
  const item3 = listRestored.find((item) => item.name === NAME2);
  check('restore-project restores JSON+thumb: item has thumbnail, GET thumb 200 again, not in trash', restored.status === 200 && !!item3 && item3.has_thumbnail === true && (await thumbStatus(NAME2)) === 200 && !((await api('GET', '/api/trash-projects')).json?.projects ?? []).some((item) => item.name === NAME2), JSON.stringify({ item3 }));
  await pressCtrlS(cdp);
  await waitFor(cdp, 'project modal reopened (restore)', `document.querySelector('#project-modal')?.hidden === false`, 8000);
  await waitFor(cdp, 'restored card + decoded thumb', `(() => { const img = document.querySelector('.project-card[data-project-name="${NAME2}"] .project-thumb'); return !!img && img.tagName === 'IMG' && img.complete && img.naturalWidth > 0; })()`, 12000);
  check('after restore the refreshed modal card decodes the thumbnail again', await cdp.evaluate(`(() => { const img = document.querySelector('.project-card[data-project-name="${NAME2}"] .project-thumb'); return !!img && img.naturalWidth > 0; })()`));
  await click(cdp, '#project-modal-close');
  await waitFor(cdp, 'project modal closed (restore)', `document.querySelector('#project-modal')?.hidden === true`, 5000);

  // ── trash again → purge: JSON+thumb removed from trash; no files left ─────
  await api('POST', '/api/delete-project', { name: NAME2 });
  const purged = await api('POST', '/api/purge-project', { name: NAME2 });
  const strayFiles = [
    `projects/${NAME2}.json`, `projects/${NAME2}.thumb.png`,
    `projects/.trash/${NAME2}.json`, `projects/.trash/${NAME2}.thumb.png`,
  ].filter((file) => fs.existsSync(path.resolve(file)));
  check('purge-project removes the trashed project and its thumbnail (live+trash files gone, thumb URL 404)', purged.status === 200 && strayFiles.length === 0 && (await thumbStatus(NAME2)) === 404, JSON.stringify({ purged: purged.status, strayFiles }));

  // cleanup the first (renamed) project's old live name if anything left
  check('no leftover live project files for thumb-e2e / thumb-e2e-r names', !fs.existsSync(path.resolve(`projects/${NAME}.json`)) && !fs.existsSync(path.resolve(`projects/${NAME}.thumb.png`)));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'project-thumbnails-e2e-result.json'), `${JSON.stringify({ base: BASE, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT PROJECT THUMBNAILS E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL Project thumbnails E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT PROJECT THUMBNAILS E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  cleanupFiles();
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
}
process.exit(failed === 0 ? 0 : 1);
