#!/usr/bin/env node
/**
 * NX Demo Gallery acceptance check.
 *
 * Zero npm dependencies (Node >= 22: built-in fetch + WebSocket). Serves
 * demos/ with a tiny static server, drives headless Chrome over the DevTools
 * Protocol at 1440x900 and 390x844, exercises the comparisons, story tabs,
 * lightbox and copy button, records console/network problems, and writes
 * screenshots + report.json next to this file.
 *
 * Run from engine/:   node demos/verify/check.mjs
 * Env: CHROME_PATH, CDP_PORT (default 9341).
 */
import { spawn } from 'node:child_process';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEMO_DIR = path.resolve(HERE, '..');
const ENGINE_DIR = path.resolve(DEMO_DIR, '..');
const TMP_DIR = path.join(ENGINE_DIR, 'out', 'demo-site-verify');
const PROFILE_DIR = path.join(TMP_DIR, 'chrome-profile');
const CHROME = process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const CDP_PORT = Number(process.env.CDP_PORT ?? 9341);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const checks = [];
let failed = 0;

function check(name, ok, detail = '') {
  checks.push({ name, ok: Boolean(ok), detail: detail || '' });
  if (!ok) failed += 1;
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${!ok && detail ? `  :: ${detail}` : ''}`);
}

/* ------------------------------- static server ------------------------------ */

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.mp4': 'video/mp4',
  '.md': 'text/markdown; charset=utf-8',
  '.svg': 'image/svg+xml',
};

const server = http.createServer((request, response) => {
  try {
    const url = new URL(request.url ?? '/', 'http://127.0.0.1');
    let pathname = decodeURIComponent(url.pathname);
    if (pathname === '/') pathname = '/index.html';
    const file = path.resolve(DEMO_DIR, '.' + pathname);
    if (file !== DEMO_DIR && !file.startsWith(DEMO_DIR + path.sep)) {
      response.writeHead(403, { 'content-type': 'text/plain' });
      response.end('forbidden');
      return;
    }
    fs.readFile(file, (error, data) => {
      if (error) {
        response.writeHead(404, { 'content-type': 'text/plain' });
        response.end('not found: ' + pathname);
        return;
      }
      response.writeHead(200, {
        'content-type': MIME[path.extname(file).toLowerCase()] ?? 'application/octet-stream',
        'cache-control': 'no-store',
      });
      response.end(data);
    });
  } catch {
    response.writeHead(500, { 'content-type': 'text/plain' });
    response.end('server error');
  }
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const BASE = `http://127.0.0.1:${server.address().port}`;

/* ---------------------------------- CDP ------------------------------------ */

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
        resolve: (value) => { clearTimeout(timer); resolve(value); },
        reject: (error) => { clearTimeout(timer); reject(error); },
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
      throw new Error(`evaluate failed: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`);
    }
    return result.result.value;
  }

  close() {
    try { this.ws.close(); } catch { /* ignore */ }
  }
}

async function waitFor(cdp, label, expression, timeoutMs = 15000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    try {
      if (await cdp.evaluate(expression)) return true;
    } catch {
      /* page may be mid-navigation */
    }
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${label} (${timeoutMs}ms)`);
}

async function findPageTarget() {
  for (let attempt = 0; attempt < 80; attempt += 1) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
      const page = targets.find((target) => target.type === 'page' && target.webSocketDebuggerUrl);
      if (page) return page;
    } catch {
      /* chrome not ready yet */
    }
    await sleep(250);
  }
  throw new Error('could not find a Chrome page target');
}

/* ------------------------------- page helpers ------------------------------ */

const shot = async (cdp, name, full = false) => {
  const params = { format: 'png', fromSurface: true, captureBeyondViewport: full };
  if (full) {
    const metrics = await cdp.send('Page.getLayoutMetrics');
    const size = metrics.cssContentSize ?? metrics.contentSize;
    // P2-9: the gallery is now >10,000 px tall with the Digital Twin chapter;
    // a 1:1 full-page headless capture exceeds the compositor budget, so the
    // full-page evidence sheet is captured at 0.75x (chapter viewports stay 1:1).
    params.clip = { x: 0, y: 0, width: Math.ceil(size.width), height: Math.ceil(size.height), scale: 0.75 };
  }
  const result = await cdp.send('Page.captureScreenshot', params);
  fs.writeFileSync(path.join(HERE, name), Buffer.from(result.data, 'base64'));
  console.log(`shot  ${name}`);
};

async function navigate(cdp, viewport) {
  await cdp.send('Emulation.setDeviceMetricsOverride', {
    width: viewport.width,
    height: viewport.height,
    deviceScaleFactor: 1,
    mobile: viewport.mobile,
  });
  await cdp.send('Page.navigate', { url: `${BASE}/` });
  await waitFor(cdp, 'document ready', `document.readyState === 'complete' && document.querySelectorAll('[data-viewer]').length === 4`, 20000);
  await sleep(800);
}

/** Capture one viewport screenshot at the top of each chapter. */
async function captureSections(cdp, prefix) {
  for (const id of ['digital-twin', 'live', 'direct', 'scenes', 'history', 'reproduce']) {
    await cdp.evaluate(`document.querySelector('#${id}').scrollIntoView({ block: 'start', behavior: 'instant' })`);
    await sleep(500);
    await shot(cdp, `${prefix}-${id}.png`);
  }
  await cdp.evaluate('window.scrollTo(0, 0)');
  await sleep(300);
}

/** Scroll through the whole page once so lazy images load and reveals fire. */
async function settle(cdp) {
  await cdp.evaluate(`(async () => {
    const root = document.documentElement;
    const previous = root.style.scrollBehavior;
    root.style.scrollBehavior = 'auto';
    const height = () => Math.max(document.body.scrollHeight, document.documentElement.scrollHeight);
    const step = Math.max(240, Math.floor(window.innerHeight * 0.8));
    for (let y = 0; y <= height(); y += step) {
      window.scrollTo(0, y);
      await new Promise((resolve) => setTimeout(resolve, 150));
    }
    window.scrollTo(0, 0);
    root.style.scrollBehavior = previous;
    await new Promise((resolve) => setTimeout(resolve, 600));
    return height();
  })()`);
  await sleep(500);
}

function problemList(events) {
  const problems = [];
  for (const event of events) {
    if (event.method === 'Runtime.exceptionThrown') {
      problems.push({ kind: 'exception', text: event.params.exceptionDetails?.exception?.description ?? event.params.exceptionDetails?.text });
    } else if (event.method === 'Runtime.consoleAPICalled' && ['error', 'assert'].includes(event.params.type)) {
      problems.push({ kind: 'console', text: (event.params.args ?? []).map((arg) => arg.value ?? arg.description ?? '').join(' ') });
    } else if (event.method === 'Log.entryAdded' && event.params.entry.level === 'error') {
      problems.push({ kind: 'log', text: event.params.entry.text, url: event.params.entry.url });
    } else if (event.method === 'Network.loadingFailed' && event.params.errorText && event.params.errorText !== 'net::ERR_ABORTED') {
      problems.push({ kind: 'network', text: event.params.errorText, requestId: event.params.requestId });
    } else if (event.method === 'Network.responseReceived' && event.params.response.status >= 400) {
      problems.push({ kind: 'http', text: `${event.params.response.status} ${event.params.response.url}` });
    }
  }
  return problems;
}

/* ---------------------------------- run ------------------------------------ */

fs.rmSync(TMP_DIR, { recursive: true, force: true });
fs.mkdirSync(TMP_DIR, { recursive: true });
fs.mkdirSync(HERE, { recursive: true });

const chrome = spawn(CHROME, [
  '--headless=new',
  `--remote-debugging-port=${CDP_PORT}`,
  '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${PROFILE_DIR}`,
  '--window-size=1440,900',
  '--force-device-scale-factor=1',
  '--hide-scrollbars',
  '--no-first-run',
  '--no-default-browser-check',
  '--disable-extensions',
  '--disable-background-networking',
  '--disable-component-update',
  '--disable-sync',
  'about:blank',
], { stdio: 'ignore' });

let cdp = null;
let crashed = null;
try {
  console.log(`== NX demo gallery check @ ${BASE}`);
  const target = await findPageTarget();
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send('Runtime.enable');
  await cdp.send('Page.enable');
  await cdp.send('Log.enable');
  await cdp.send('Network.enable');
  await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });

  /* ------------------------------ desktop 1440 ----------------------------- */
  await navigate(cdp, { width: 1440, height: 900, mobile: false });
  check('title', (await cdp.evaluate('document.title')).includes('NX Demo Gallery'));
  await settle(cdp);

  const desktopOverflow = await cdp.evaluate('({ scrollWidth: document.documentElement.scrollWidth, innerWidth: window.innerWidth, bodyScrollWidth: document.body.scrollWidth })');
  check('desktop 1440: no horizontal overflow', desktopOverflow.scrollWidth <= desktopOverflow.innerWidth + 1, JSON.stringify(desktopOverflow));

  const imgInfo = await cdp.evaluate(`(() => {
    const hidden = (el) => el.closest('[hidden]') !== null || el.closest('dialog:not([open])') !== null;
    const visible = Array.from(document.images).filter((img) => !hidden(img) && img.offsetParent !== null);
    return {
      total: document.images.length,
      visible: visible.length,
      broken: visible.filter((img) => !(img.complete && img.naturalWidth > 0)).map((img) => img.getAttribute('src')),
      missingAlt: visible.filter((img) => !img.alt || !img.alt.trim()).map((img) => img.getAttribute('src')),
    };
  })()`);
  check('desktop 1440: all visible images loaded', imgInfo.broken.length === 0, JSON.stringify(imgInfo.broken));
  check('desktop 1440: all visible images have alt text', imgInfo.missingAlt.length === 0, JSON.stringify(imgInfo.missingAlt));
  console.log(`      images: ${imgInfo.visible} visible / ${imgInfo.total} total`);

  const counts = await cdp.evaluate(`({
    viewers: document.querySelectorAll('[data-viewer]').length,
    plates: document.querySelectorAll('.plate').length,
    storyTabs: document.querySelectorAll('[data-story] [role="tab"]').length,
    storyPanels: document.querySelectorAll('[data-story] [role="tabpanel"]').length,
    modes: Array.from(document.querySelectorAll('[data-viewer]')).map((viewer) => viewer.dataset.mode),
    segGroups: Array.from(document.querySelectorAll('.seg')).map((group) => group.getAttribute('aria-label')),
    ranges: Array.from(document.querySelectorAll('[data-range]')).map((range) => Boolean(range.labels && range.labels.length)),
  })`);
  check('4 comparison viewers, all start in split', counts.viewers === 4 && counts.modes.every((mode) => mode === 'split'), JSON.stringify(counts.modes));
  check('3 original scene plates', counts.plates === 3);
  check('5 story tabs and 5 panels', counts.storyTabs === 5 && counts.storyPanels === 5);
  check('mode groups and range inputs are labelled', counts.segGroups.every(Boolean) && counts.ranges.every(Boolean), JSON.stringify({ segGroups: counts.segGroups, ranges: counts.ranges }));

  const bodyText = await cdp.evaluate('document.body.innerText');
  check('no em dash in visible copy', !bodyText.includes('\u2014'));
  check('honesty copy present (all rendered, mock vs real)', bodyText.includes('所有画面均为引擎实际渲染') && bodyText.includes('mock planner') && bodyText.includes('不是真实 DeepSeek'));
  const numbers = ['74,263', '32.23%', '77,490', '33.63%', '84,474', '36.66%', '518,070', '99.94%'];
  check('all real metric numbers are present', numbers.every((value) => bodyText.includes(value)), numbers.filter((value) => !bodyText.includes(value)).join(','));

  const externals = await cdp.evaluate(`(() => {
    const urls = [];
    document.querySelectorAll('script[src], link[rel="stylesheet"][href], img[src]').forEach((el) => {
      const raw = el.getAttribute('src') || el.getAttribute('href');
      if (!raw || raw.startsWith('data:')) return;
      const absolute = new URL(raw, location.href);
      if (absolute.origin !== location.origin) urls.push(absolute.href);
    });
    return urls;
  })()`);
  check('zero external scripts / styles / images', externals.length === 0, JSON.stringify(externals));

  /* ------------------------- warm viewer interactions ---------------------- */
  const warmStateExpr = `(() => {
    const viewer = document.querySelector('#demo-warm [data-viewer]');
    const opacity = (selector) => { const el = viewer.querySelector(selector); return el ? getComputedStyle(el).opacity : null; };
    return {
      mode: viewer.dataset.mode,
      pressed: Array.from(viewer.querySelectorAll('[data-mode]')).filter((b) => b.getAttribute('aria-pressed') === 'true').map((b) => b.dataset.mode),
      readout: viewer.querySelector('[data-readout]').textContent,
      before: opacity('.layer-before'), after: opacity('.layer-after'), diff: opacity('.layer-diff'),
      range: viewer.querySelector('[data-range]').value,
    };
  })()`;

  await cdp.evaluate(`document.querySelector('#demo-warm').scrollIntoView({ block: 'start', behavior: 'instant' })`);
  await sleep(350);
  await cdp.evaluate(`document.querySelector('#demo-warm [data-mode="diff"]').click()`);
  await sleep(400);
  let state = await cdp.evaluate(warmStateExpr);
  check('warm: Diff button switches to the diff layer', state.mode === 'diff' && state.pressed.join() === 'diff' && state.readout === 'DIFF · 阈值 8' && state.diff === '1' && state.after === '0', JSON.stringify(state));

  await cdp.evaluate(`document.querySelector('#demo-warm [data-mode="after"]').click()`);
  await sleep(400);
  state = await cdp.evaluate(warmStateExpr);
  check('warm: After button shows only after', state.mode === 'after' && state.pressed.join() === 'after' && state.readout === 'AFTER · 改动后' && state.after === '1' && state.diff === '0', JSON.stringify(state));

  await cdp.evaluate(`(() => { const range = document.querySelector('#range-warm'); range.value = '72'; range.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(300);
  state = await cdp.evaluate(warmStateExpr);
  const clip = await cdp.evaluate(`getComputedStyle(document.querySelector('#demo-warm .layer-after')).clipPath`);
  check('warm: keyboard/slider input switches to split at 72 / 28', state.mode === 'split' && state.pressed.join() === 'split' && state.readout === 'SPLIT · 72 / 28' && state.before === '1' && state.after === '1', JSON.stringify(state));
  check('warm: after layer is clipped at 72%', clip.includes('72%'), clip);

  await cdp.evaluate(`document.querySelector('#demo-warm .stage').scrollIntoView({ block: 'center', behavior: 'instant' })`);
  await sleep(350);
  const stageRect = await cdp.evaluate(`(() => { const rect = document.querySelector('#demo-warm .stage').getBoundingClientRect(); return { x: rect.x, y: rect.y, width: rect.width, height: rect.height }; })()`);
  await cdp.evaluate(`document.querySelector('#demo-warm [data-mode="after"]').click()`);
  await sleep(250);
  const dragY = Math.round(stageRect.y + stageRect.height / 2);
  const dragX1 = Math.round(stageRect.x + stageRect.width * 0.25);
  const dragX2 = Math.round(stageRect.x + stageRect.width * 0.78);
  await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: dragX1, y: dragY, button: 'left', buttons: 1, clickCount: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: Math.round((dragX1 + dragX2) / 2), y: dragY, button: 'left', buttons: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: dragX2, y: dragY, button: 'left', buttons: 1 });
  await cdp.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: dragX2, y: dragY, button: 'left', buttons: 0, clickCount: 1 });
  await sleep(350);
  state = await cdp.evaluate(warmStateExpr);
  check('warm: dragging on the image switches After to Split near 78%', state.mode === 'split' && /^SPLIT · (7[5-9]|80) \/ (2[0-5])$/.test(state.readout), JSON.stringify(state));

  /* ----------------------------- story tabs -------------------------------- */
  for (const name of ['pending', 'accepted', 'checkpoint', 'restored', 'final']) {
    await cdp.evaluate(`document.querySelector('[data-story-tab="${name}"]').click()`);
    await cdp.evaluate(`document.querySelector('[data-story-panel="${name}"]').scrollIntoView({ block: 'center', behavior: 'instant' })`);
    await sleep(250);
    await waitFor(cdp, `story ${name} image`, `(() => {
      const panel = document.querySelector('[data-story-panel="${name}"]');
      if (!panel || panel.hidden) return false;
      const img = panel.querySelector('img');
      return Boolean(img && img.complete && img.naturalWidth > 0);
    })()`, 15000);
    const story = await cdp.evaluate(`(() => {
      const tab = document.querySelector('[data-story-tab="${name}"]');
      const panels = Array.from(document.querySelectorAll('[data-story-panel]'));
      return {
        selected: tab.getAttribute('aria-selected'),
        visible: panels.filter((panel) => !panel.hidden).map((panel) => panel.dataset.storyPanel),
        imageWidth: document.querySelector('[data-story-panel="${name}"] img').naturalWidth,
        title: document.querySelector('[data-story-panel="${name}"] h3').textContent,
      };
    })()`);
    check(`story: tab ${name} shows one panel with a 1424px screenshot`, story.selected === 'true' && story.visible.length === 1 && story.visible[0] === name && story.imageWidth === 1424, JSON.stringify(story));
    if (name === 'restored') {
      await cdp.evaluate(`document.querySelector('#history').scrollIntoView({ block: 'start', behavior: 'instant' })`);
      await sleep(500);
      await shot(cdp, 'desktop-history-restored.png');
    }
  }

  await cdp.evaluate(`document.querySelector('[data-story-tab="pending"]').focus()`);
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 39 });
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39, nativeVirtualKeyCode: 39 });
  await sleep(250);
  let keyboard = await cdp.evaluate(`(() => {
    const tabs = Array.from(document.querySelectorAll('[data-story-tab]'));
    return { selected: tabs.filter((tab) => tab.getAttribute('aria-selected') === 'true').map((tab) => tab.dataset.storyTab), focused: document.activeElement?.dataset?.storyTab ?? null };
  })()`);
  check('story: ArrowRight moves selection and focus to accepted', keyboard.selected.join() === 'accepted' && keyboard.focused === 'accepted', JSON.stringify(keyboard));

  await cdp.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'End', code: 'End', windowsVirtualKeyCode: 35, nativeVirtualKeyCode: 35 });
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'End', code: 'End', windowsVirtualKeyCode: 35, nativeVirtualKeyCode: 35 });
  await sleep(200);
  const endFocus = await cdp.evaluate(`document.activeElement?.dataset?.storyTab ?? null`);
  check('story: End jumps to final', endFocus === 'final', String(endFocus));

  /* -------------------------------- lightbox ------------------------------- */
  // P2-9: the Digital Twin section adds earlier lightbox triggers; keep this
  // acceptance story anchored to its original Amber Atelier trigger.
  const lightboxTrigger = 'a[href="scenes/amber-atelier.png"][data-lightbox]';
  await cdp.evaluate(`document.querySelector(${JSON.stringify(lightboxTrigger)}).scrollIntoView({ block: 'center', behavior: 'instant' })`);
  await sleep(400);
  await cdp.evaluate(`document.querySelector(${JSON.stringify(lightboxTrigger)}).click()`);
  await waitFor(cdp, 'lightbox open', `document.querySelector('#lightbox').open === true`, 5000);
  await waitFor(cdp, 'lightbox image loaded', `(() => { const img = document.querySelector('#lightbox-img'); return Boolean(img && img.complete && img.naturalWidth > 0); })()`, 10000);
  const lightbox = await cdp.evaluate(`({
    open: document.querySelector('#lightbox').open,
    title: document.querySelector('#lightbox-title').textContent,
    src: document.querySelector('#lightbox-img').getAttribute('src'),
    width: document.querySelector('#lightbox-img').naturalWidth,
    locked: document.documentElement.classList.contains('lightbox-open'),
    focusOnClose: document.activeElement?.hasAttribute('data-lightbox-close') ?? false,
  })`);
  check('lightbox: opens with the 960px scene, title and scroll lock', lightbox.open && lightbox.title === 'Amber Atelier · 琥珀工作室' && lightbox.src.endsWith('scenes/amber-atelier.png') && lightbox.width === 960 && lightbox.locked, JSON.stringify(lightbox));
  await sleep(350);
  await shot(cdp, 'desktop-lightbox.png');
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
  await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
  await sleep(400);
  const closed = await cdp.evaluate(`({ open: document.querySelector('#lightbox').open, locked: document.documentElement.classList.contains('lightbox-open'), focusBack: document.activeElement === document.querySelector(${JSON.stringify(lightboxTrigger)}) })`);
  check('lightbox: Escape closes and unlocks scroll', !closed.open && !closed.locked, JSON.stringify(closed));
  check('lightbox: focus returns to the trigger', closed.focusBack === true, JSON.stringify(closed));

  await cdp.evaluate(`document.querySelectorAll('[data-lightbox]')[1].click()`);
  await sleep(300);
  await cdp.evaluate(`document.querySelector('[data-lightbox-close]').click()`);
  await sleep(300);
  check('lightbox: close button closes it', (await cdp.evaluate(`document.querySelector('#lightbox').open === true`)) === false);

  /* ------------------------------- copy button ----------------------------- */
  await cdp.evaluate(`(() => { const fold = document.querySelector('#demo-warm .fold'); if (fold) fold.open = true; document.querySelector('#demo-warm [data-copy]').scrollIntoView({ block: 'center', behavior: 'instant' }); })()`);
  await sleep(250);
  await cdp.evaluate(`document.querySelector('#demo-warm [data-copy]').click()`);
  await sleep(600);
  const copyLabel = await cdp.evaluate(`document.querySelector('#demo-warm [data-copy]').textContent`);
  check('copy button gives feedback', copyLabel === '已复制' || copyLabel === '请手动选择', copyLabel);

  /* -------------------------------- nav spy -------------------------------- */
  await cdp.evaluate(`document.querySelector('#scenes').scrollIntoView({ block: 'start', behavior: 'instant' })`);
  await sleep(600);
  const currentNav = await cdp.evaluate(`Array.from(document.querySelectorAll('.topnav a.is-current')).map((link) => link.getAttribute('href'))`);
  check('nav: current section highlights Scenes', currentNav.includes('#scenes'), JSON.stringify(currentNav));

  /* ----------------------- interaction screenshot + reload ----------------- */
  await cdp.evaluate(`document.querySelector('#demo-warm [data-mode="diff"]').click()`);
  await cdp.evaluate(`document.querySelector('#demo-warm').scrollIntoView({ block: 'start', behavior: 'instant' })`);
  await sleep(450);
  await shot(cdp, 'desktop-warm-diff.png');

  await navigate(cdp, { width: 1440, height: 900, mobile: false });
  await settle(cdp);
  await cdp.evaluate(`window.scrollTo(0, 0)`);
  await sleep(500);
  await shot(cdp, 'desktop-1440x900.png');
  await shot(cdp, 'desktop-full.png', true);
  await captureSections(cdp, 'desktop-1440');

  /* ------------------------------- mobile 390 ------------------------------ */
  await navigate(cdp, { width: 390, height: 844, mobile: true });
  await settle(cdp);

  const mobileOverflow = await cdp.evaluate('({ scrollWidth: document.documentElement.scrollWidth, innerWidth: window.innerWidth, bodyScrollWidth: document.body.scrollWidth })');
  check('mobile 390: no horizontal overflow', mobileOverflow.scrollWidth <= mobileOverflow.innerWidth + 1, JSON.stringify(mobileOverflow));

  const mobileLayout = await cdp.evaluate(`(() => {
    const rect = (selector) => { const el = document.querySelector(selector); if (!el) return null; const box = el.getBoundingClientRect(); return { left: Math.round(box.left), right: Math.round(box.right), width: Math.round(box.width), height: Math.round(box.height) }; };
    const hidden = (el) => el.closest('[hidden]') !== null || el.closest('dialog:not([open])') !== null;
    const visibleImages = Array.from(document.images).filter((img) => !hidden(img) && img.offsetParent !== null);
    const grids = Array.from(document.querySelectorAll('.demo-grid')).map((grid) => getComputedStyle(grid).gridTemplateColumns.split(' ').length);
    const seg = document.querySelector('#demo-warm .seg');
    const viewer = document.querySelector('#demo-warm .viewer');
    return {
      h1: rect('.hero h1'), stage: rect('#demo-warm .stage'), topbar: rect('.topbar'), heroVisual: rect('.hero-visual'),
      grids, segFits: seg.getBoundingClientRect().right <= viewer.getBoundingClientRect().right + 1,
      navDisplay: getComputedStyle(document.querySelector('.topnav')).display,
      navScrolls: document.querySelector('.topnav').scrollWidth > document.querySelector('.topnav').clientWidth,
      navLastLinkRight: Math.round(document.querySelector('.topnav a:last-child').getBoundingClientRect().right),
      navRight: Math.round(document.querySelector('.topnav').getBoundingClientRect().right),
      broken: visibleImages.filter((img) => !(img.complete && img.naturalWidth > 0)).map((img) => img.getAttribute('src')),
      missingAlt: visibleImages.filter((img) => !img.alt.trim()).length,
      h1Size: parseFloat(getComputedStyle(document.querySelector('.hero h1')).fontSize),
    };
  })()`);
  check('mobile 390: demo grids collapse to one column', mobileLayout.grids.length === 4 && mobileLayout.grids.every((count) => count === 1), JSON.stringify(mobileLayout.grids));
  check('mobile 390: hero, stage and topbar fit inside the viewport', mobileLayout.h1 && mobileLayout.h1.right <= 390 && mobileLayout.stage.width >= 300 && mobileLayout.stage.right <= 390 && mobileLayout.heroVisual.right <= 390, JSON.stringify({ h1: mobileLayout.h1, stage: mobileLayout.stage, heroVisual: mobileLayout.heroVisual }));
  check('mobile 390: mode buttons fit the viewer', mobileLayout.segFits === true);
  check('mobile 390: nav becomes a second row that fits or scrolls horizontally', mobileLayout.navDisplay === 'flex' && mobileLayout.navRight <= 390 && (mobileLayout.navScrolls === true || mobileLayout.navLastLinkRight <= 390), JSON.stringify({ display: mobileLayout.navDisplay, scrolls: mobileLayout.navScrolls, lastLinkRight: mobileLayout.navLastLinkRight, navRight: mobileLayout.navRight }));
  check('mobile 390: all visible images loaded and have alt', mobileLayout.broken.length === 0 && mobileLayout.missingAlt === 0, JSON.stringify(mobileLayout.broken));
  console.log(`      mobile: h1 ${mobileLayout.h1Size}px, stage ${mobileLayout.stage.width}px, topbar ${mobileLayout.topbar.height}px`);

  await cdp.evaluate(`document.querySelector('#demo-warm').scrollIntoView({ block: 'start', behavior: 'instant' })`);
  await sleep(350);
  await cdp.evaluate(`document.querySelector('#demo-warm [data-mode="diff"]').click()`);
  await sleep(400);
  const mobileMode = await cdp.evaluate(`({ mode: document.querySelector('#demo-warm [data-viewer]').dataset.mode, readout: document.querySelector('#demo-warm [data-readout]').textContent })`);
  check('mobile 390: Diff toggle works', mobileMode.mode === 'diff' && mobileMode.readout === 'DIFF · 阈值 8', JSON.stringify(mobileMode));
  await cdp.evaluate(`(() => { const range = document.querySelector('#range-warm'); range.value = '30'; range.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(300);
  const mobileSplit = await cdp.evaluate(`({ mode: document.querySelector('#demo-warm [data-viewer]').dataset.mode, readout: document.querySelector('#demo-warm [data-readout]').textContent, clip: getComputedStyle(document.querySelector('#demo-warm .layer-after')).clipPath })`);
  check('mobile 390: slider returns to split at 30 / 70', mobileSplit.mode === 'split' && mobileSplit.readout === 'SPLIT · 30 / 70' && mobileSplit.clip.includes('30%'), JSON.stringify(mobileSplit));

  await cdp.evaluate(`document.querySelector('[data-story-tab="restored"]').click()`);
  await cdp.evaluate(`document.querySelector('[data-story-panel="restored"]').scrollIntoView({ block: 'center', behavior: 'instant' })`);
  await sleep(250);
  await waitFor(cdp, 'mobile restored story image', `(() => { const panel = document.querySelector('[data-story-panel="restored"]'); const img = panel?.querySelector('img'); return Boolean(panel && !panel.hidden && img && img.complete && img.naturalWidth > 0); })()`, 15000);
  const mobileStory = await cdp.evaluate(`(() => { const panel = document.querySelector('[data-story-panel="restored"]'); return { hidden: panel.hidden, visiblePanels: Array.from(document.querySelectorAll('[data-story-panel]')).filter((p) => !p.hidden).length, imageWidth: panel.querySelector('img').naturalWidth }; })()`);
  check('mobile 390: history tabs switch to restored', mobileStory.hidden === false && mobileStory.visiblePanels === 1 && mobileStory.imageWidth === 1424, JSON.stringify(mobileStory));

  await cdp.evaluate(`document.querySelector('[data-lightbox]').scrollIntoView({ block: 'center', behavior: 'instant' })`);
  await sleep(350);
  await cdp.evaluate(`document.querySelector('[data-lightbox]').click()`);
  await waitFor(cdp, 'mobile lightbox open', `document.querySelector('#lightbox').open === true`, 5000);
  await sleep(500);
  const mobileLightbox = await cdp.evaluate(`(() => { const dialog = document.querySelector('#lightbox'); const box = dialog.getBoundingClientRect(); return { open: dialog.open, left: Math.round(box.left), right: Math.round(box.right), width: Math.round(box.width), viewport: window.innerWidth }; })()`);
  check('mobile 390: lightbox fits inside the viewport', mobileLightbox.open && mobileLightbox.left >= 0 && mobileLightbox.right <= 390, JSON.stringify(mobileLightbox));
  await cdp.evaluate(`document.querySelector('[data-lightbox-close]').click()`);
  await sleep(300);

  await navigate(cdp, { width: 390, height: 844, mobile: true });
  await settle(cdp);
  await cdp.evaluate(`window.scrollTo(0, 0)`);
  await sleep(500);
  await shot(cdp, 'mobile-390x844.png');
  await shot(cdp, 'mobile-full.png', true);
  await captureSections(cdp, 'mobile-390');

  /* --------------------- file:// (double-click) smoke ---------------------- */
  await cdp.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await cdp.send('Page.navigate', { url: pathToFileURL(path.join(DEMO_DIR, 'index.html')).href });
  await waitFor(cdp, 'file:// page ready', `document.readyState === 'complete' && document.querySelectorAll('[data-viewer]').length === 4`, 20000);
  await sleep(700);
  await settle(cdp);
  const fileInfo = await cdp.evaluate(`(() => {
    const hidden = (el) => el.closest('[hidden]') !== null || el.closest('dialog:not([open])') !== null;
    const visible = Array.from(document.images).filter((img) => !hidden(img) && img.offsetParent !== null);
    const btn = document.querySelector('#demo-warm [data-mode="after"]');
    btn.click();
    return {
      title: document.title,
      protocol: location.protocol,
      viewers: document.querySelectorAll('[data-viewer]').length,
      bodyBackground: getComputedStyle(document.body).backgroundColor,
      broken: visible.filter((img) => !(img.complete && img.naturalWidth > 0)).map((img) => img.getAttribute('src')),
      visibleImages: visible.length,
      viewerWorks: document.querySelector('#demo-warm [data-viewer]').dataset.mode === 'after',
    };
  })()`);
  check('file:// double-click: CSS, JS, images and controls all work', fileInfo.protocol === 'file:' && fileInfo.viewers === 4 && fileInfo.broken.length === 0 && fileInfo.viewerWorks && fileInfo.title.includes('NX Demo Gallery'), JSON.stringify(fileInfo));

  /* ---------------------------- console / network -------------------------- */
  const problems = problemList(cdp.events);
  check('no console errors, exceptions, failed requests or 4xx/5xx', problems.length === 0, JSON.stringify(problems).slice(0, 2000));

  const report = {
    generatedAt: new Date().toISOString(),
    base: BASE,
    chrome: CHROME,
    node: process.version,
    viewports: [{ width: 1440, height: 900 }, { width: 390, height: 844 }],
    passed: checks.filter((item) => item.ok).length,
    failed,
    checks,
    desktopOverflow,
    mobileOverflow,
    images: imgInfo,
    mobileLayout,
    problems,
    screenshots: fs.readdirSync(HERE).filter((name) => name.endsWith('.png')).sort(),
  };
  fs.writeFileSync(path.join(HERE, 'report.json'), JSON.stringify(report, null, 2) + '\n');
  console.log(`\n${failed === 0 ? 'ALL PASS' : 'FAILURES'}: ${report.passed}/${checks.length} checks, ${problems.length} console/network problems`);
  if (failed > 0) process.exitCode = 1;
} catch (error) {
  crashed = error;
  console.error('CHECK CRASHED:', error?.stack ?? error);
  process.exitCode = 1;
} finally {
  try { cdp?.close(); } catch { /* ignore */ }
  try { chrome.kill(); } catch { /* ignore */ }
  try { server.close(); } catch { /* ignore */ }
  await sleep(600);
  try { fs.rmSync(TMP_DIR, { recursive: true, force: true }); } catch { /* ignore */ }
  if (crashed) process.exitCode = 1;
}
