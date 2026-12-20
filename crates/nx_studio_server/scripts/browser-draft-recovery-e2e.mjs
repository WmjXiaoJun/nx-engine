#!/usr/bin/env node
/**
 * browser-draft-recovery-e2e.mjs — real-Chrome E2E for P2-30:
 * localStorage draft/crash recovery. Every revision change writes
 * `nx.studio.draft.v1`; on load a differing draft for the same scene shows
 * `#draft-banner` with 恢复草稿 (whole-scene apply) / 丢弃草稿. An equal draft
 * (server still has the edit) is silently cleared with no banner.
 *
 * Flow: Save As A → open A (rev0) → edit (rev1, draft rev1) → reload (server
 * still rev1: no banner, draft cleared) → edit (rev2, draft rev2) → reopen A
 * via API + reload (simulated crash: server back at rev0) → banner → restore
 * (rev1, entities/materials/settings equal draft, draft cleared) → edit (rev2)
 * → reopen A → banner → discard (scene rev0 original, draft cleared).
 *
 * Run against a fresh nx-studio-server with `demos/scenes/orbit-showcase.json`:
 *   node crates/nx_studio_server/scripts/browser-draft-recovery-e2e.mjs http://127.0.0.1:4167
 *
 * Env: CHROME_PATH, CDP_PORT (default 9363), E2E_OUT_DIR.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const BASE = (process.argv[2] ?? 'http://127.0.0.1:4167').replace(/\/$/, '');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9363);
const OUT_DIR = path.resolve(process.env.E2E_OUT_DIR ?? 'out/studio/verify/draft-recovery-e2e');
const PROFILE_DIR = path.join(OUT_DIR, 'chrome-profile');
const ENGINE_ROOT = process.cwd();
const PROJECTS_DIR = path.join(ENGINE_ROOT, 'projects');
const PROJECTS_DIR_EXISTED = fs.existsSync(PROJECTS_DIR);
fs.mkdirSync(OUT_DIR, { recursive: true });
const A = `e2e-draft-${process.pid}`;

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
        // The existing Ctrl+S dirty guard (`beforeunload`) asks before leaving a
        // dirty project; a real crash skips it. Accept the dialog so reloads in
        // this E2E behave like a crash/restart while keeping the draft.
        if (message.method === 'Page.javascriptDialogOpening') {
          this.send('Page.handleJavaScriptDialog', { accept: true }).catch(() => {});
        }
      }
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
  await sleep(160);
}
async function waitIdle(cdp, timeoutMs = 40000) {
  await waitFor(cdp, 'idle after apply', `document.querySelector('#scene-lock-note')?.hidden === true`, timeoutMs);
}
async function settleBeforeReload(cdp) {
  // Let runtime preview queries / quiet refreshes finish so a reload doesn't
  // cancel an in-flight request at the server socket.
  await sleep(2600);
  await waitFor(cdp, 'runtime preview settled', `!document.querySelector('#runtime-msg') || ['ready', 'dirty', 'idle', 'error'].includes(document.querySelector('#runtime-msg').dataset.tone)`, 15000).catch(() => {});
  await sleep(700);
}
async function reloadPage(cdp) {
  await cdp.send('Page.reload');
  await sleep(700);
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
function projectFile(name) { return path.join(PROJECTS_DIR, `${name}.json`); }
function titleFromName(name) {
  return name.split(/[_\-\s]+/).filter(Boolean).map((word) => word[0].toUpperCase() + word.slice(1)).join(' ');
}
async function fillName(cdp, selector, value) {
  await cdp.evaluate(`(() => { const node = document.querySelector(${JSON.stringify(selector)}); node.value = ${JSON.stringify(value)}; node.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(80);
}
async function readDraft(cdp) {
  return cdp.evaluate(`(() => { try { return JSON.parse(localStorage.getItem('nx.studio.draft.v1') || 'null'); } catch { return null; } })()`);
}
async function waitForDraft(cdp, predicate, label) {
  const started = Date.now();
  while (Date.now() - started < 12000) {
    const draft = await readDraft(cdp);
    if (draft && predicate(draft)) return draft;
    await sleep(120);
  }
  throw new Error(`timed out waiting for draft: ${label}`);
}
async function dragHero(cdp, dx = 44) {
  const axis = await cdp.evaluate(`(() => { const l = document.querySelector('#gizmo-axis-x'); const ir = document.querySelector('#viewport-interact').getBoundingClientRect(); return { x1: ir.left + Number(l.getAttribute('x1')), y1: ir.top + Number(l.getAttribute('y1')), x2: ir.left + Number(l.getAttribute('x2')), y2: ir.top + Number(l.getAttribute('y2')) }; })()`);
  const ax = axis.x1 + (axis.x2 - axis.x1) * 0.42;
  const ay = axis.y1 + (axis.y2 - axis.y1) * 0.42;
  await cdp.mouseDrag(ax, ay, ax + dx, ay + 2, 10);
}
async function dragHeroUntilRevision(cdp, fromRev, dx = 44) {
  await sleep(250);
  await waitFor(cdp, 'gizmo axis ready', `!!document.querySelector('#gizmo-axis-x') && document.querySelector('#gizmo-axis-x').getBoundingClientRect().width > 0`, 12000).catch(() => {});
  for (let attempt = 0; attempt < 4; attempt += 1) {
    try { await dragHero(cdp, dx); } catch { await sleep(400); continue; }
    const started = Date.now();
    while (Date.now() - started < 9000) {
      const scene = await readScene();
      if (scene.revision > fromRev) return scene;
      await sleep(150);
    }
    await sleep(400);
  }
  throw new Error(`drag did not advance scene beyond revision ${fromRev}`);
}
async function reopenViaApi(cdp, name) {
  const response = await fetch(`${BASE}/api/open-project`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name }) });
  if (!response.ok) throw new Error(`open-project failed: ${response.status} ${await response.text()}`);
  await reloadPage(cdp);
}
async function waitProjectLoaded(cdp, title) {
  await waitFor(cdp, `project ${title} loaded`, `document.querySelector('#conn-label')?.textContent.trim() === '服务在线' && document.querySelector('#scene-name')?.textContent.trim() === ${JSON.stringify(title)} && !!document.querySelector('#gizmo-selection-marker')`, 40000);
  await sleep(450);
}
async function logs(cdp) {
  return cdp.evaluate(`Array.from(document.querySelectorAll('#transcript .msg-system')).slice(-16).map((n) => n.textContent.trim()).join(' | ')`);
}
function scenePortionEqual(a, b) {
  return JSON.stringify(a.entities ?? {}) === JSON.stringify(b.entities ?? {})
    && JSON.stringify(a.materials ?? {}) === JSON.stringify(b.materials ?? {})
    && JSON.stringify(a.settings ?? {}) === JSON.stringify(b.settings ?? {});
}

let cdp = null;
fs.rmSync(PROFILE_DIR, { recursive: true, force: true });
try { fs.rmSync(projectFile(A), { force: true }); } catch {}
const screenshots = {};
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`, '--window-size=1440,900', '--force-device-scale-factor=1',
  '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
  '--disable-background-networking', '--disable-component-update', '--hide-scrollbars', `${BASE}/`,
], { stdio: 'ignore' });

try {
  console.log(`== draft recovery E2E @ ${BASE} (${A})`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await waitFor(cdp, 'studio online', `document.querySelector('#conn-label')?.textContent.trim() === '服务在线'`, 25000);
  await waitFor(cdp, 'orbit scene ready', `document.querySelector('#scene-name')?.textContent.trim() === 'Orbit Showcase' && document.querySelector('#scene-body')?.textContent.includes('Hero Cube') && !!document.querySelector('#gizmo-selection-marker')`, 25000);
  await sleep(450);
  const base = await readScene();
  const originalHero = base.scene.entities.hero_cube.transform.translation.slice();
  const titleA = titleFromName(A);

  // ── Save As A → open A (reload, rev0) ─────────────────────────────────────
  await click(cdp, '#toolbar-project-btn');
  await waitFor(cdp, 'project modal open', `document.querySelector('#project-modal')?.hidden === false && !!document.querySelector('#project-list .project-card, #project-list .project-list-empty')`, 12000);
  await fillName(cdp, '#project-name-input', A);
  await click(cdp, '#project-save-btn');
  await waitFor(cdp, 'project A saved', `document.querySelector('#project-save-status')?.textContent.includes('已保存 projects/${A}.json')`, 15000);
  await click(cdp, `.project-card[data-project-name="${A}"]`);
  await sleep(600);
  await waitProjectLoaded(cdp, titleA);
  check('project A opened at rev0 with no draft banner (fresh)', (await readScene()).revision === 0 && await cdp.evaluate(`document.querySelector('#draft-banner')?.hidden === true && localStorage.getItem('nx.studio.draft.v1') === null`));

  // ── edit → rev1 + draft rev1 with moved hero ──────────────────────────────
  const edited1 = await dragHeroUntilRevision(cdp, 0, 44);
  await waitIdle(cdp);
  const moved1 = edited1.scene.entities.hero_cube.transform.translation.slice();
  const draft1 = await waitForDraft(cdp, (d) => d && d.revision === 1 && Math.abs(d.scene.entities.hero_cube.transform.translation[0] - moved1[0]) < 0.001 && d.sceneId === `projects/${A}.json`, 'draft rev1');
  check('edit (apply) writes nx.studio.draft.v1: sceneId projects/A.json, revision 1, moved hero, savedAt', draft1.sceneId === `projects/${A}.json` && draft1.revision === 1 && typeof draft1.savedAt === 'string' && Math.abs(draft1.scene.entities.hero_cube.transform.translation[0] - moved1[0]) < 0.001, JSON.stringify({ sceneId: draft1.sceneId, revision: draft1.revision }));
  await settleBeforeReload(cdp);

  // ── reload with server still at rev1: equal draft → no banner, cleared ────
  await reloadPage(cdp);
  await waitProjectLoaded(cdp, titleA);
  await waitFor(cdp, 'equal draft cleared + no banner', `localStorage.getItem('nx.studio.draft.v1') === null && document.querySelector('#draft-banner')?.hidden === true`, 10000);
  check('reload when server still has the same rev1: draft cleared silently, no banner', (await readScene()).revision === 1 && (await logs(cdp)).includes('发现未保存草稿') === false, await logs(cdp));

  // ── edit again → rev2 + draft rev2 ────────────────────────────────────────
  const edited2 = await dragHeroUntilRevision(cdp, 1, 44);
  await waitIdle(cdp);
  const moved2 = edited2.scene.entities.hero_cube.transform.translation.slice();
  const draft2 = await waitForDraft(cdp, (d) => d && d.revision === 2 && Math.abs(d.scene.entities.hero_cube.transform.translation[0] - moved2[0]) < 0.001, 'draft rev2');
  check('second edit writes draft revision 2 with the newer hero pose', draft2.revision === 2 && Math.abs(draft2.scene.entities.hero_cube.transform.translation[0] - moved2[0]) < 0.001);
  await settleBeforeReload(cdp);

  // ── simulate crash/restart: server back to file rev0, draft rev2 remains ──
  await reopenViaApi(cdp, A);
  await waitProjectLoaded(cdp, titleA);
  await waitFor(cdp, 'draft banner visible after reopen', `document.querySelector('#draft-banner')?.hidden === false && document.querySelector('#draft-banner-text')?.textContent.includes('草稿 revision 2')`, 12000);
  const bannerText = await cdp.evaluate(`document.querySelector('#draft-banner-text')?.textContent.trim()`);
  check('reopen at rev0 with draft rev2: banner shows 草稿 revision 2 / 当前 revision 0 + savedAt, transcript 发现未保存草稿', bannerText.includes('草稿 revision 2') && bannerText.includes('当前 revision 0') && bannerText.includes('保存于') && (await readScene()).revision === 0 && (await logs(cdp)).includes('发现未保存草稿'), bannerText);
  screenshots.banner = await cdp.screenshot('draft-recovery-banner.png');

  // ── restore draft: whole-scene apply, scene equals draft, draft cleared ───
  const liveDraft = await readDraft(cdp);
  await click(cdp, '#draft-restore-btn');
  const restored = await waitScene((scene) => scene.revision >= 1 && scenePortionEqual(scene.scene, liveDraft.scene), 'draft restore apply', 90000);
  await waitIdle(cdp);
  await waitFor(cdp, 'banner hidden + draft cleared after restore', `document.querySelector('#draft-banner')?.hidden === true && localStorage.getItem('nx.studio.draft.v1') === null`, 10000);
  const restoredLog = await logs(cdp);
  check('恢复草稿 restores the whole draft scene in one apply (entities/materials/settings equal; revision 1)', restored.revision === 1 && scenePortionEqual(restored.scene, liveDraft.scene) && Math.abs(restored.scene.entities.hero_cube.transform.translation[0] - moved2[0]) < 0.001, JSON.stringify({ rev: restored.revision }));
  check('restore clears the draft, hides the banner, and logs 已恢复未保存草稿', restoredLog.includes('已恢复未保存草稿') && restoredLog.includes('草稿已清除'), restoredLog);
  const savedFileAfterRestore = JSON.parse(fs.readFileSync(projectFile(A), 'utf8'));
  check('restore does not write the project file (autosave off): file still holds original hero', Math.abs(savedFileAfterRestore.entities.hero_cube.transform.translation[0] - originalHero[0]) < 1e-6);
  screenshots.restored = await cdp.screenshot('draft-recovery-restored.png');

  // ── edit again (rev2) → reopen → banner → discard ────────────────────────
  const edited3 = await dragHeroUntilRevision(cdp, 1, 44);
  await waitIdle(cdp);
  const moved3 = edited3.scene.entities.hero_cube.transform.translation.slice();
  await waitForDraft(cdp, (d) => d && d.revision === 2 && Math.abs(d.scene.entities.hero_cube.transform.translation[0] - moved3[0]) < 0.001, 'draft rev2 again');
  await settleBeforeReload(cdp);
  await reopenViaApi(cdp, A);
  await waitProjectLoaded(cdp, titleA);
  await waitFor(cdp, 'draft banner visible again', `document.querySelector('#draft-banner')?.hidden === false`, 12000);
  await click(cdp, '#draft-discard-btn');
  await waitFor(cdp, 'banner hidden + draft cleared after discard', `document.querySelector('#draft-banner')?.hidden === true && localStorage.getItem('nx.studio.draft.v1') === null`, 8000);
  const afterDiscard = await readScene();
  const discardLog = await logs(cdp);
  check('丢弃草稿 keeps current rev0/original hero, clears draft+banner, logs 已丢弃未保存草稿', afterDiscard.revision === 0 && Math.abs(afterDiscard.scene.entities.hero_cube.transform.translation[0] - originalHero[0]) < 1e-6 && discardLog.includes('已丢弃未保存草稿'), discardLog);

  // ── reload after discard: no draft, no banner ─────────────────────────────
  await reloadPage(cdp);
  await waitProjectLoaded(cdp, titleA);
  await sleep(500);
  check('after discard + reload: no draft, no banner, scene stays rev0 original', (await readScene()).revision === 0 && await cdp.evaluate(`document.querySelector('#draft-banner')?.hidden === true && localStorage.getItem('nx.studio.draft.v1') === null`));

  const exceptions = cdp.events.filter((e) => e.method === 'Runtime.exceptionThrown');
  const consoleErrors = cdp.events.filter((e) => e.method === 'Runtime.consoleAPICalled' && e.params.type === 'error');
  check('no uncaught JS exceptions', exceptions.length === 0, JSON.stringify(exceptions.map((e) => e.params.exceptionDetails?.exception?.description)).slice(0, 400));
  check('no console errors', consoleErrors.length === 0, JSON.stringify(consoleErrors.map((e) => e.params.args?.map((a) => a.value ?? a.description))).slice(0, 400));

  fs.writeFileSync(path.join(OUT_DIR, 'draft-recovery-e2e-result.json'), `${JSON.stringify({ base: BASE, project: A, checks, screenshots }, null, 2)}\n`);
  console.log(`RESULT DRAFT RECOVERY E2E pass=${checks.length - failed} fail=${failed}`);
} catch (error) {
  failed += 1;
  console.error(`FAIL draft recovery E2E aborted: ${error?.stack ?? error}`);
  console.log(`RESULT DRAFT RECOVERY E2E pass=${checks.length - failed} fail=${failed}`);
} finally {
  try { if (cdp) await cdp.send('Browser.close'); } catch {}
  await sleep(400);
  try { chrome.kill(); } catch {}
  await sleep(300);
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try { fs.rmSync(PROFILE_DIR, { recursive: true, force: true }); break; } catch { await sleep(300); }
  }
  try { fs.rmSync(projectFile(A), { force: true }); } catch {}
  try {
    if (!PROJECTS_DIR_EXISTED && fs.existsSync(PROJECTS_DIR) && fs.readdirSync(PROJECTS_DIR).length === 0) fs.rmdirSync(PROJECTS_DIR);
  } catch {}
}
process.exit(failed === 0 ? 0 : 1);
