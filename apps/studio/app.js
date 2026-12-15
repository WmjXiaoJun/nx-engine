/* ==========================================================================
   NX Studio v0 — four-zone thin control surface (vanilla JS, no build step)
   Zones: 01 Viewport · 02 Prompt/Console · 03 Change Review · 04 Status
   Data comes from the mock server (see server.mjs / README.md). All dynamic
   text is inserted with textContent — never innerHTML — except fixed icon SVG.
   ========================================================================== */

(() => {
  'use strict';

  const PROMPT_MAX = 2000;
  const EXAMPLE_PROMPT = '把主光调暖一点，地面也跟着偏暖；把红方块改名为 Ember Cube。';
  const VIEW_KEYS = ['before', 'after', 'diff'];

  const ICONS = {
    play: '<svg viewBox="0 0 24 24" width="13" height="13" fill="currentColor" aria-hidden="true"><path d="M8 5.2v13.6L19 12 8 5.2z"/></svg>',
    pause: '<svg viewBox="0 0 24 24" width="13" height="13" fill="currentColor" aria-hidden="true"><rect x="7" y="5" width="3.4" height="14" rx="1"/><rect x="13.6" y="5" width="3.4" height="14" rx="1"/></svg>',
    send: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 19V5"/><path d="M5.5 11.5L12 5l6.5 6.5"/></svg>',
    spark: '<svg viewBox="0 0 24 24" width="11" height="11" fill="currentColor" aria-hidden="true"><path d="M12 2.4l2.15 6.55L20.7 11.1l-6.55 2.15L12 19.8l-2.15-6.55L3.3 11.1l6.55-2.15L12 2.4z"/></svg>',
    check: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 12.5l5 5L19.5 6.5"/></svg>',
    x: '<svg viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>',
    undo: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 14L4 9l5-5"/><path d="M4 9h10a6 6 0 0 1 0 12h-3"/></svg>',
    image: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.6"/><path d="M4.5 17l4.6-4.4 3.3 3 2.6-2.2 4.5 4"/></svg>',
    arrowRight: '<svg viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12h13"/><path d="M12 5l7 7-7 7"/></svg>',
  };

  const prefersReducedMotion =
    typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  // ── DOM refs ───────────────────────────────────────────────────────────────

  const $ = (selector) => document.querySelector(selector);
  const $$ = (selector) => Array.from(document.querySelectorAll(selector));

  const els = {
    app: $('#app'),
    sceneName: $('#scene-name'),
    scenePath: $('#scene-path'),
    connStatus: $('#conn-status'),
    connLabel: $('#conn-label'),
    refreshBtn: $('#refresh-btn'),
    refreshLabel: $('#refresh-label'),

    viewportRevChip: $('#viewport-rev-chip'),
    viewportMediaChip: $('#viewport-media-chip'),
    viewportImage: $('#viewport-image'),
    viewportFallback: $('#viewport-fallback'),
    viewportFallbackTitle: $('#viewport-fallback-title'),
    viewportFallbackText: $('#viewport-fallback-text'),
    viewportModeText: $('#viewport-mode-text'),
    viewportSourceLabel: $('#viewport-source-label'),
    playingChip: $('#playing-chip'),
    viewButtons: $$('.segmented [data-view]'),
    playBtn: $('#play-btn'),
    playIcon: $('#play-icon'),
    playLabel: $('#play-label'),
    resetViewBtn: $('#reset-view-btn'),
    transportNote: $('#transport-note'),
    sceneMeta: $('#scene-meta'),
    mediaNote: $('#media-note'),

    transcript: $('#transcript'),
    promptInput: $('#prompt-input'),
    composerBox: $('.composer-box'),
    exampleBtn: $('#example-btn'),
    charCount: $('#char-count'),
    inputHint: $('#input-hint'),
    sendBtn: $('#send-btn'),
    sendIcon: $('#send-icon'),
    sendLabel: $('#send-label'),

    reviewBody: $('#review-body'),
    reviewStatusChip: $('#review-status-chip'),
    acceptBtn: $('#accept-btn'),
    acceptLabel: $('#accept-label'),
    rejectBtn: $('#reject-btn'),
    undoBtn: $('#undo-btn'),
    undoLabel: $('#undo-label'),

    statusBody: $('#status-body'),
    statusModeChip: $('#status-mode-chip'),
  };

  // ── local state ────────────────────────────────────────────────────────────

  const state = {
    server: null,
    connected: false,
    loading: true,
    busy: null, // null | 'prompt' | 'apply' | 'undo' | 'refresh'
    pending: null, // { promptText, plan, toolCall, batch, preview, receivedAt }
    pendingAssistant: null, // { statusEl, toolWaitEl }
    appliedAssistant: null,
    viewMode: 'before',
    playing: false,
    lastError: null, // { source, message, code, hint, status, at }
    lastResolution: null, // { kind, revision, at, meta }
    mediaNonce: 0,
    imageFailed: false,
    replayToken: 0,
    session: { prompts: 0, lastPlanMs: null },
  };

  // ── tiny DOM helpers (text-safe) ───────────────────────────────────────────

  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    if (attrs) {
      for (const [key, value] of Object.entries(attrs)) {
        if (value === undefined || value === null || value === false) continue;
        if (key === 'class') node.className = value;
        else if (key === 'text') node.textContent = value;
        else if (key === 'html') node.innerHTML = value; // only constant icon SVG
        else if (key === 'dataset') Object.assign(node.dataset, value);
        else if (key === 'style' && isPlainObject(value)) Object.assign(node.style, value);
        else if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2).toLowerCase(), value);
        else if (value === true) node.setAttribute(key, '');
        else node.setAttribute(key, String(value));
      }
    }
    appendChildren(node, children);
    return node;
  }

  function appendChildren(node, children) {
    for (const child of children.flat(Infinity)) {
      if (child === undefined || child === null || child === false) continue;
      node.append(child.nodeType ? child : document.createTextNode(String(child)));
    }
  }

  function icon(name) {
    return el('span', { class: 'icon', 'aria-hidden': 'true', html: ICONS[name] ?? '' });
  }

  // ── small utilities ────────────────────────────────────────────────────────

  function isPlainObject(value) {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
  }

  function truncate(text, max) {
    const value = String(text ?? '');
    return value.length <= max ? value : `${value.slice(0, max - 1)}…`;
  }

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  function fmtClock(value) {
    const date = value instanceof Date ? value : new Date(value);
    if (Number.isNaN(date.getTime())) return '--:--:--';
    return [date.getHours(), date.getMinutes(), date.getSeconds()]
      .map((n) => String(n).padStart(2, '0'))
      .join(':');
  }

  function formatVec(vec) {
    return `[${vec.map((n) => String(n)).join(', ')}]`;
  }

  function compactJson(value, max = 140) {
    return truncate(JSON.stringify(value), max);
  }

  /** Human-readable fallback when the mock preview is unavailable. */
  function describeOp(op) {
    if (!isPlainObject(op)) return String(op);
    switch (op.op) {
      case 'set_light': {
        const parts = [];
        if (op.color !== undefined) parts.push(`color ${formatVec(op.color)}`);
        if (op.intensity !== undefined) parts.push(`intensity ${op.intensity}`);
        return `${op.id} · ${parts.join(' · ')}`;
      }
      case 'set_material': {
        const parts = [];
        if (op.base_color !== undefined) parts.push(`base_color ${formatVec(op.base_color)}`);
        if (op.metallic !== undefined) parts.push(`metallic ${op.metallic}`);
        if (op.roughness !== undefined) parts.push(`roughness ${op.roughness}`);
        if (op.emissive !== undefined) parts.push(`emissive ${formatVec(op.emissive)}`);
        return `${op.material} · ${parts.join(' · ')}`;
      }
      case 'rename':
        return `${op.id} · name → "${op.name}"`;
      case 'set_transform': {
        const parts = [];
        if (op.translation !== undefined) parts.push(`translation ${formatVec(op.translation)}`);
        if (op.rotation_euler_deg !== undefined) parts.push(`rotation ${formatVec(op.rotation_euler_deg)}`);
        if (op.scale !== undefined) parts.push(`scale ${formatVec(op.scale)}`);
        return `${op.id} · ${parts.join(' · ')}`;
      }
      case 'set':
        return `${op.path} = ${compactJson(op.value)}`;
      case 'spawn':
        return `new entity '${op.id}'`;
      case 'delete':
        return `delete '${op.id}'`;
      default:
        return compactJson(op);
    }
  }

  // ── API layer ──────────────────────────────────────────────────────────────

  class ApiError extends Error {
    constructor(message, { status = 0, code = 'E_NETWORK', hint = '', payload = null } = {}) {
      super(message);
      this.name = 'ApiError';
      this.status = status;
      this.code = code;
      this.hint = hint;
      this.payload = payload;
    }
  }

  async function api(method, url, body) {
    let response;
    try {
      response = await fetch(url, {
        method,
        headers:
          body === undefined
            ? { Accept: 'application/json' }
            : { Accept: 'application/json', 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
        cache: 'no-store',
      });
    } catch (error) {
      throw new ApiError(`无法连接 Studio mock 服务（${error?.message || '网络错误'}）`, {
        status: 0,
        code: 'E_NETWORK',
        hint: '确认 node server.mjs 正在运行，然后点击右上角「刷新」重试。',
      });
    }

    let payload = null;
    let parseFailed = false;
    try {
      payload = await response.json();
    } catch {
      parseFailed = true;
    }

    if (!response.ok) {
      const message = payload && typeof payload.error === 'string' ? payload.error : `请求失败（HTTP ${response.status}）`;
      throw new ApiError(message, {
        status: response.status,
        code: isPlainObject(payload) && typeof payload.code === 'string' ? payload.code : `E_HTTP_${response.status}`,
        hint: isPlainObject(payload) && typeof payload.hint === 'string' ? payload.hint : '',
        payload,
      });
    }
    if (parseFailed || !isPlainObject(payload)) {
      throw new ApiError('服务返回的不是合法 JSON 对象', {
        status: response.status,
        code: 'E_BAD_RESPONSE',
        hint: '检查 /api/* 端点实现是否与 README.md 的契约一致。',
      });
    }
    return payload;
  }

  // ── payload normalization ──────────────────────────────────────────────────

  function normalizeState(payload) {
    if (!isPlainObject(payload)) throw new ApiError('state 响应不是 JSON 对象', { code: 'E_BAD_RESPONSE' });
    if (!Number.isSafeInteger(payload.revision) || payload.revision < 0) {
      throw new ApiError('state 响应缺少合法的 revision 字段', { code: 'E_BAD_RESPONSE' });
    }
    if (!isPlainObject(payload.files)) {
      throw new ApiError('state 响应缺少 files:{before,after,diff}', { code: 'E_BAD_RESPONSE' });
    }
    return {
      revision: payload.revision,
      scene_summary: isPlainObject(payload.scene_summary) ? payload.scene_summary : {},
      files: payload.files,
      media: isPlainObject(payload.media) ? payload.media : {},
      log: Array.isArray(payload.log) ? payload.log : [],
      model: isPlainObject(payload.model) ? payload.model : {},
      can_undo: Boolean(payload.can_undo),
      undo_depth: Number.isSafeInteger(payload.undo_depth) ? payload.undo_depth : 0,
      undo_limit: Number.isSafeInteger(payload.undo_limit) ? payload.undo_limit : null,
      metrics: isPlainObject(payload.metrics) ? payload.metrics : {},
      server: isPlainObject(payload.server) ? payload.server : {},
      fixtures: isPlainObject(payload.fixtures) ? payload.fixtures : {},
    };
  }

  function normalizePromptResponse(payload) {
    if (!isPlainObject(payload)) throw new ApiError('prompt 响应不是 JSON 对象', { code: 'E_BAD_RESPONSE' });
    const tool = payload.tool_call;
    if (!isPlainObject(tool) || typeof tool.name !== 'string') {
      throw new ApiError('prompt 响应缺少 tool_call', { code: 'E_BAD_RESPONSE' });
    }
    if (tool.name !== 'apply') {
      throw new ApiError(`Studio v0 只支持 apply 工具调用，收到 '${tool.name}'`, { code: 'E_BAD_RESPONSE' });
    }
    if (!isPlainObject(tool.arguments) || !isPlainObject(tool.arguments.batch)) {
      throw new ApiError('tool_call.arguments.batch 缺失', { code: 'E_BAD_RESPONSE' });
    }
    const batch = tool.arguments.batch;
    if (!Array.isArray(batch.ops)) {
      throw new ApiError('tool_call.arguments.batch.ops 必须是数组', { code: 'E_BAD_RESPONSE' });
    }
    if (payload.requires_review === false) {
      throw new ApiError('该响应要求自动执行（requires_review=false）；Studio v0 只支持人工审核流。', {
        code: 'E_BAD_RESPONSE',
        hint: '真实引擎的自动权限档需另行接入确认控制。',
      });
    }
    return {
      plan: Array.isArray(payload.plan) ? payload.plan.filter((step) => typeof step === 'string') : [],
      tool_call: tool,
      batch,
      preview: isPlainObject(payload.preview) ? payload.preview : null,
      assistant_message: typeof payload.assistant_message === 'string' ? payload.assistant_message : '',
      note: typeof payload.note === 'string' ? payload.note : '',
      timing: isPlainObject(payload.timing) ? payload.timing : {},
      model: isPlainObject(payload.model) ? payload.model : {},
      requires_review: payload.requires_review === true,
    };
  }

  // ── media helpers ──────────────────────────────────────────────────────────

  function hasMediaMeta() {
    return isPlainObject(state.server?.media?.before) && typeof state.server.media.before.source === 'string';
  }

  function safeFileUrl(key, value) {
    if (typeof value === 'string' && value.startsWith('/') && !value.startsWith('//')) return value;
    return `/files/${key}.png`;
  }

  function mediaUrl(key) {
    const files = state.server?.files ?? {};
    const base = safeFileUrl(key, files[key]);
    const meta = state.server?.media?.[key];
    const signature = meta ? `${meta.source}:${meta.file ?? 'placeholder'}` : 'file';
    const sep = base.includes('?') ? '&' : '?';
    return `${base}${sep}v=${state.mediaNonce}-${encodeURIComponent(signature)}`;
  }

  function sourceShort(key) {
    if (!hasMediaMeta()) return 'file';
    const source = state.server.media[key]?.source;
    if (source === 'demo') return 'demo';
    if (source === 'out-fallback') return 'out';
    if (source === 'placeholder') return '占位';
    return '—';
  }

  function mediaPathLabel(key) {
    const meta = state.server?.media?.[key];
    if (meta && typeof meta.file === 'string') return meta.file;
    if (meta && meta.source === 'placeholder') return 'placeholder svg';
    if (!hasMediaMeta()) {
      const base = state.server?.files?.[key];
      return typeof base === 'string' ? base.replace(/^\//, '') : '—';
    }
    return '—';
  }

  /** One-line description of the render assets actually being served. */
  function mediaSummary() {
    if (!hasMediaMeta()) {
      return { text: '渲染资产：/files/*（由服务提供，无来源元数据）', short: 'files', tone: 'ok' };
    }
    const sources = VIEW_KEYS.map((key) => state.server.media[key]?.source ?? 'placeholder');
    if (sources.every((s) => s === 'demo')) {
      return { text: '渲染资产：engine/out/demo（nx_demo 真实渲染）', short: 'demo', tone: 'ok' };
    }
    if (sources.includes('placeholder')) {
      return {
        text: '渲染资产：缺少 out/demo 与 out 回退 → 占位 SVG；运行 nx_demo 后刷新',
        short: '占位 SVG',
        tone: 'warn',
      };
    }
    if (sources.every((s) => s === 'out-fallback')) {
      return { text: '渲染资产：engine/out 回退（out/demo 尚未生成）', short: 'out 回退', tone: 'warn' };
    }
    return { text: '渲染资产：混合来源（部分回退 / 占位）', short: '混合来源', tone: 'warn' };
  }

  // ── error / state transitions ──────────────────────────────────────────────

  function handleError(error, source) {
    const info = {
      source,
      message: error instanceof ApiError ? error.message : String(error?.message ?? '未知错误'),
      code: error instanceof ApiError ? error.code : 'E_UNKNOWN',
      hint: error instanceof ApiError ? error.hint : '',
      status: error instanceof ApiError ? error.status : 0,
      at: new Date().toISOString(),
    };
    state.lastError = info;
    // Network failures mean we can no longer claim the mock server is reachable.
    if (!(error instanceof ApiError) || error.status === 0) state.connected = false;
    return info;
  }

  function applyServerState(payload) {
    state.server = normalizeState(payload);
    state.connected = true;
    state.loading = false;
  }

  function markAssistantStatus(kind) {
    const target = kind === 'applied' || kind === 'rejected' ? state.pendingAssistant : state.appliedAssistant;
    if (!target) return;
    if (kind === 'applied') {
      target.statusEl.textContent = '已接受';
      target.statusEl.dataset.tone = 'ok';
      target.toolWaitEl.textContent = '已应用';
      target.toolWaitEl.dataset.tone = 'ok';
      state.appliedAssistant = target;
      state.pendingAssistant = null;
    } else if (kind === 'rejected') {
      target.statusEl.textContent = '已拒绝';
      target.statusEl.dataset.tone = 'muted';
      target.toolWaitEl.textContent = '已丢弃';
      target.toolWaitEl.dataset.tone = 'muted';
      state.pendingAssistant = null;
    } else if (kind === 'undone') {
      target.statusEl.textContent = '已撤销';
      target.statusEl.dataset.tone = 'info';
      target.toolWaitEl.textContent = '已撤销';
      target.toolWaitEl.dataset.tone = 'info';
      state.appliedAssistant = null;
    }
  }

  // ── transcript ─────────────────────────────────────────────────────────────

  function scrollTranscript() {
    const node = els.transcript;
    if (!node) return;
    requestAnimationFrame(() => {
      node.scrollTop = node.scrollHeight;
    });
  }

  function buildIntroCard() {
    return el(
      'article',
      { class: 'intro-card' },
      el(
        'div',
        { class: 'intro-head' },
        el('span', { class: 'intro-spark', 'aria-hidden': 'true', html: ICONS.spark }),
        el('span', { class: 'intro-title', text: 'Studio v0 · mock 原型' }),
        el('span', { class: 'chip chip-soft', text: '四区薄壳' }),
      ),
      el(
        'p',
        { class: 'intro-text' },
        '提交提示 → mock 规划器返回计划与 ',
        el('code', { text: 'apply' }),
        ' 工具调用 → 在「变更审核」核对 diff 与画面后接受 / 拒绝；接受后可撤销。',
      ),
      el('p', {
        class: 'intro-note',
        text: '提示不会真正驱动 LLM：无论输入什么，都会返回同一组暖光演示批（examples/nx/warm_light_batch.json）。',
      }),
    );
  }

  function initTranscript() {
    els.transcript.replaceChildren(buildIntroCard());
  }

  function appendUserMessage(text) {
    const now = new Date();
    const node = el(
      'div',
      { class: 'msg msg-user' },
      el('div', { class: 'msg-meta' }, el('span', { text: '你' }), el('span', { text: fmtClock(now) })),
      el('div', { class: 'msg-user-bubble', text }),
    );
    els.transcript.append(node);
    scrollTranscript();
    return node;
  }

  function appendTyping() {
    const node = el(
      'div',
      { class: 'msg msg-typing', role: 'status' },
      el('span', { class: 'spinner', 'aria-hidden': 'true' }),
      el('span', { class: 'typing-text', text: 'mock 规划器正在生成计划' }),
      el('span', { class: 'typing-dots', 'aria-hidden': 'true' }, el('span'), el('span'), el('span')),
    );
    els.transcript.append(node);
    scrollTranscript();
    return node;
  }

  function appendSystem(level, text, { code = '' } = {}) {
    const node = el(
      'div',
      { class: `msg msg-system level-${level}` },
      el('span', { class: 'sys-dot', 'aria-hidden': 'true' }),
      el('span', { class: 'sys-text' }, text, code ? el('span', { class: 'sys-code mono', text: code }) : null),
    );
    els.transcript.append(node);
    scrollTranscript();
    return node;
  }

  function createAssistantMessage() {
    const statusEl = el('span', { class: 'msg-status', dataset: { tone: 'wait' }, text: '规划中' });
    const textEl = el('p', { class: 'msg-text', hidden: true });
    const planEl = el('ol', { class: 'plan-list', hidden: true });
    const toolSlot = el('div');
    const noteEl = el('p', { class: 'msg-note', hidden: true });
    const timeEl = el('span', { class: 'msg-time mono', text: fmtClock(new Date()) });
    const node = el(
      'article',
      { class: 'msg msg-assistant' },
      el(
        'div',
        { class: 'msg-head' },
        el('span', { class: 'msg-avatar', 'aria-hidden': 'true', html: ICONS.spark }),
        el('span', { class: 'msg-role', text: 'mock planner' }),
        el('span', { class: 'msg-model mono', text: 'mock / nx-mock-planner' }),
        el('span', { class: 'msg-head-spacer' }),
        statusEl,
        timeEl,
      ),
      textEl,
      planEl,
      toolSlot,
      noteEl,
    );
    return { node, statusEl, textEl, planEl, toolSlot, noteEl };
  }

  function buildToolCall(tool, batch) {
    const ops = Array.isArray(batch?.ops) ? batch.ops : [];
    const expected = batch?.expected_revision;
    const dryRun = batch?.dry_run === true;
    const waitEl = el('span', { class: 'tool-wait', text: '等待审核' });
    const line = el(
      'div',
      { class: 'tool-line' },
      el('span', { class: 'tok-fn', text: String(tool?.name ?? 'apply') }),
      el('span', { class: 'tok-punct', text: '({' }),
      el('span', { class: 'tok-key', text: 'expected_revision' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: expected === undefined ? 'undefined' : String(expected) }),
      el('span', { class: 'tok-punct', text: ', ' }),
      el('span', { class: 'tok-key', text: 'dry_run' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: String(dryRun) }),
      el('span', { class: 'tok-punct', text: ', ' }),
      el('span', { class: 'tok-key', text: 'ops' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: String(ops.length) }),
      el('span', { class: 'tok-punct', text: ' })' }),
    );
    const node = el(
      'div',
      { class: 'tool-call' },
      el(
        'div',
        { class: 'tool-head' },
        el('span', { class: 'tool-dot', 'aria-hidden': 'true' }),
        el('span', { class: 'tool-name mono', text: String(tool?.name ?? 'apply') }),
        el('span', { class: 'tool-kind mono', text: 'tool_call' }),
        waitEl,
      ),
      line,
      el(
        'details',
        { class: 'tool-raw' },
        el('summary', { text: '查看 tool_call 参数' }),
        el('pre', { class: 'json', text: JSON.stringify(tool, null, 2) }),
      ),
    );
    return { node, waitEl };
  }

  /** Append the assistant message and reveal plan → tool call step by step. */
  async function presentAssistant(response, token) {
    const message = createAssistantMessage();
    const modelLabel = [response.model?.provider, response.model?.model].filter(Boolean).join(' / ');
    if (modelLabel) message.node.querySelector('.msg-model').textContent = modelLabel;
    if (response.assistant_message) {
      message.textEl.hidden = false;
      message.textEl.textContent = response.assistant_message;
    }
    els.transcript.append(message.node);
    scrollTranscript();

    const delay = prefersReducedMotion ? 0 : 150;
    const plan = response.plan ?? [];
    for (const step of plan) {
      if (token !== state.replayToken) return message;
      message.planEl.hidden = false;
      message.planEl.append(el('li', { class: 'plan-item', text: step }));
      scrollTranscript();
      if (delay > 0) await sleep(delay);
    }
    if (token !== state.replayToken) return message;

    const tool = buildToolCall(response.tool_call, response.batch);
    message.toolWaitEl = tool.waitEl;
    message.toolSlot.append(tool.node);
    message.statusEl.textContent = '等待审核';
    message.statusEl.dataset.tone = 'wait';
    if (response.note) {
      message.noteEl.hidden = false;
      message.noteEl.textContent = response.note;
    }
    scrollTranscript();
    return message;
  }

  // ── rendering: top bar ─────────────────────────────────────────────────────

  function renderTopbar() {
    const summary = state.server?.scene_summary ?? {};
    els.sceneName.textContent = summary.title || '—';
    els.scenePath.textContent = typeof summary.id === 'string' ? summary.id.split('/').pop() : 'minimal_scene.json';

    const connState = state.loading && !state.server ? 'connecting' : state.connected && state.server ? 'online' : 'offline';
    els.connStatus.dataset.state = connState;
    els.connLabel.textContent = connState === 'connecting' ? '连接中…' : connState === 'online' ? '服务在线' : '服务离线';
    els.connStatus.title =
      connState === 'online'
        ? 'mock server 在线（本地）'
        : connState === 'connecting'
          ? '正在读取 /api/state…'
          : '无法连接 /api/state；点击刷新重试';

    const refreshBusy = state.busy === 'refresh';
    els.refreshBtn.dataset.busy = refreshBusy ? 'true' : 'false';
    els.refreshBtn.disabled = state.busy !== null;
    els.refreshLabel.textContent = refreshBusy ? (state.server ? '刷新中…' : '连接中…') : '刷新';
    els.statusModeChip.textContent = state.server?.model?.mode ?? 'mock';
  }

  // ── rendering: viewport ────────────────────────────────────────────────────

  const VIEW_LABELS = {
    before: { chip: 'BEFORE', alt: '变更前场景渲染（Before）' },
    after: { chip: 'AFTER', alt: '变更后场景渲染（After）' },
    diff: { chip: 'DIFF', alt: '画面差异高亮（Diff）' },
  };

  /** Switch the viewport image without rebuilding the review (keeps its scroll position). */
  function setViewMode(mode) {
    if (!VIEW_KEYS.includes(mode)) return;
    state.viewMode = mode;
    state.imageFailed = false;
    els.app.dataset.view = mode;
    renderViewport();
    for (const shot of $$('.shot')) {
      shot.setAttribute('aria-pressed', String(shot.dataset.shot === mode));
    }
  }

  function renderViewport() {
    const mode = VIEW_KEYS.includes(state.viewMode) ? state.viewMode : 'before';
    const summary = state.server?.scene_summary ?? {};
    const online = state.connected && !!state.server;
    const loading = state.loading && !state.server;
    const image = els.viewportImage;

    els.app.dataset.view = mode;
    for (const btn of els.viewButtons) btn.setAttribute('aria-pressed', String(btn.dataset.view === mode));

    els.viewportModeText.textContent = VIEW_LABELS[mode].chip;
    els.viewportRevChip.textContent = state.server ? `rev ${state.server.revision}` : 'rev —';
    const summaryInfo = mediaSummary();
    els.viewportMediaChip.textContent = online ? `渲染: ${summaryInfo.short}` : loading ? '渲染: 读取中…' : '渲染: 离线';

    if (!online && !loading) {
      els.viewportSourceLabel.textContent = 'offline';
      els.viewportSourceLabel.title = '';
      image.hidden = true;
      els.viewportFallback.hidden = false;
      els.viewportFallbackTitle.textContent = '无法连接 Studio 服务';
      els.viewportFallbackText.textContent = '请启动 node server.mjs（默认 127.0.0.1:4173），然后点击右上角「刷新」重试。';
    } else if (state.imageFailed) {
      els.viewportSourceLabel.textContent = mediaPathLabel(mode);
      image.hidden = true;
      els.viewportFallback.hidden = false;
      els.viewportFallbackTitle.textContent = '图像加载失败';
      els.viewportFallbackText.textContent = '无法读取渲染图（/files/…）。确认 mock server 仍在运行，或点击「刷新」重试。';
    } else {
      els.viewportSourceLabel.textContent = mediaPathLabel(mode);
      els.viewportSourceLabel.title = hasMediaMeta()
        ? `来源：${sourceShort(mode)} · ${mediaPathLabel(mode)}`
        : '由 /api/state 的 files 字段提供';
      const url = mediaUrl(mode);
      if (image.getAttribute('src') !== url) {
        state.imageFailed = false;
        image.hidden = true; // wait for load to avoid showing a broken frame
        image.setAttribute('src', url);
      } else if (image.complete && image.naturalWidth > 0) {
        image.hidden = false;
        els.viewportFallback.hidden = true;
      }
      image.setAttribute('alt', VIEW_LABELS[mode].alt);
    }

    // scene facts
    const bits = [];
    if (Number.isInteger(summary.entities)) bits.push(`${summary.entities} 实体`);
    if (Number.isInteger(summary.materials)) bits.push(`${summary.materials} 材质`);
    const resolution = isPlainObject(summary.resolution) ? summary.resolution : {};
    if (Number.isInteger(resolution.width) && Number.isInteger(resolution.height)) {
      bits.push(`${resolution.width}×${resolution.height}`);
    }
    if (summary.light?.id) bits.push(`主光 ${summary.light.id}`);
    if (summary.hero) bits.push(`主角 ${summary.hero}`);
    els.sceneMeta.textContent = bits.length > 0 ? bits.join(' · ') : '—';

    // media note
    let note;
    if (loading) note = { text: '渲染资产：读取中…', tone: 'ok' };
    else if (!online) note = { text: '渲染资产：服务离线（等待连接）', tone: 'bad' };
    else note = summaryInfo;
    els.mediaNote.textContent = note.text;
    els.mediaNote.className = `media-note ${note.tone === 'ok' ? 'is-ok' : note.tone === 'bad' ? 'is-bad' : 'is-warn'}`;

    // placeholder transport
    const playing = state.playing && online;
    els.playBtn.setAttribute('aria-pressed', String(playing));
    els.playIcon.innerHTML = playing ? ICONS.pause : ICONS.play;
    els.playLabel.textContent = playing ? '暂停' : '播放';
    els.playBtn.disabled = !online;
    els.playingChip.hidden = !playing;
    els.transportNote.textContent = playing ? '运行中 · 演示占位（未连接运行时）' : '演示占位 · 未连接运行时';
    els.app.dataset.playing = String(playing);
  }

  // ── rendering: review ──────────────────────────────────────────────────────

  function buildAlert({ tone = 'error', title, text, hint, code, dismissible = false }) {
    return el(
      'div',
      { class: `alert alert-${tone}`, role: tone === 'error' ? 'alert' : 'status' },
      el('span', { class: 'alert-icon', 'aria-hidden': 'true', text: '!' }),
      el(
        'div',
        { class: 'alert-main' },
        el(
          'p',
          { class: 'alert-title' },
          title,
          code ? el('span', { class: 'alert-code mono', text: code }) : null,
        ),
        text ? el('p', { class: 'alert-text', text }) : null,
        hint ? el('p', { class: 'alert-hint', text: `提示：${hint}` }) : null,
      ),
      dismissible
        ? el('button', {
            class: 'alert-dismiss',
            type: 'button',
            'aria-label': '关闭错误提示',
            title: '关闭',
            html: ICONS.x,
            onclick: () => {
              state.lastError = null;
              renderAll();
            },
          })
        : null,
    );
  }

  function buildDiffBlock(diff) {
    if (!diff) {
      return el('p', { class: 'empty-hint', text: '该响应未包含 diff 预览；接受后可在状态与日志中查看结果。' });
    }
    const chips = (list, cls, sign) => list.map((id) => el('span', { class: `dchip ${cls}`, text: `${sign} ${id}` }));
    const entities = [
      ...chips(diff.added_entities ?? [], 'dchip-added', '+'),
      ...chips(diff.removed_entities ?? [], 'dchip-removed', '−'),
      ...chips(diff.changed_entities ?? [], 'dchip-changed', '~'),
    ];
    const materials = [
      ...chips(diff.added_materials ?? [], 'dchip-added', '+'),
      ...chips(diff.removed_materials ?? [], 'dchip-removed', '−'),
      ...chips(diff.changed_materials ?? [], 'dchip-changed', '~'),
    ];
    return el(
      'div',
      { class: 'diff-block' },
      el(
        'div',
        { class: 'diff-row' },
        el('span', { class: 'diff-key mono', text: 'entities' }),
        el('div', { class: 'diff-chips' }, entities.length > 0 ? entities : el('span', { class: 'dchip dchip-none', text: '无变化' })),
      ),
      el(
        'div',
        { class: 'diff-row' },
        el('span', { class: 'diff-key mono', text: 'materials' }),
        el('div', { class: 'diff-chips' }, materials.length > 0 ? materials : el('span', { class: 'dchip dchip-none', text: '无变化' })),
      ),
      el(
        'div',
        { class: 'diff-row' },
        el('span', { class: 'diff-key mono', text: 'settings' }),
        el(
          'div',
          { class: 'diff-chips' },
          el('span', {
            class: `dchip ${diff.settings_changed ? 'dchip-changed' : 'dchip-none'}`,
            text: diff.settings_changed ? '~ 有变化' : '无变化',
          }),
        ),
      ),
    );
  }

  function buildShot(key, label) {
    const mediaMeta = state.server?.media?.[key];
    const sourceText = sourceShort(key);
    const image = el('img', {
      src: mediaUrl(key),
      alt: `${label} 渲染`,
      draggable: 'false',
      loading: 'lazy',
      decoding: 'async',
    });
    const button = el(
      'button',
      {
        type: 'button',
        class: 'shot',
        'data-shot': key,
        'aria-pressed': String(state.viewMode === key),
        'aria-label': `在 Viewport 中查看 ${label}`,
        title: `在 Viewport 中查看 ${label}${mediaMeta?.file ? `（${mediaMeta.file}）` : ''}`,
      },
      image,
      el('span', { class: 'shot-fallback' }, icon('image'), el('span', { text: '不可用' })),
      el('span', { class: 'shot-label', text: label }),
      el('span', { class: 'shot-src', text: sourceText }),
    );
    image.addEventListener('error', () => {
      button.classList.add('is-missing');
      image.style.display = 'none';
    });
    image.addEventListener('load', () => {
      button.classList.remove('is-missing');
      image.style.display = '';
    });
    button.addEventListener('click', () => {
      setViewMode(key);
      if (window.matchMedia('(max-width: 1180px)').matches) {
        document.querySelector('.zone-viewport')?.scrollIntoView({
          behavior: prefersReducedMotion ? 'auto' : 'smooth',
          block: 'start',
        });
      }
    });
    return button;
  }

  function buildReviewEmpty() {
    const wrapper = el('div', { class: 'empty' });
    wrapper.append(el('span', { class: 'empty-icon', 'aria-hidden': 'true', html: ICONS.image }));

    if (state.loading && !state.server) {
      wrapper.append(
        el('p', { class: 'empty-title', text: '正在读取 Studio 状态…' }),
        el('p', { class: 'empty-text', text: '等待 mock server 返回 /api/state。' }),
      );
      return wrapper;
    }

    if (!state.connected) {
      wrapper.append(
        el('p', { class: 'empty-title', text: '无法连接 Studio 服务' }),
        el('p', { class: 'empty-text', text: '当前没有待审核变更。请先启动 mock server（node server.mjs），然后重试。' }),
        el(
          'div',
          { class: 'empty-actions' },
          el('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '重试连接', onclick: () => manualRefresh() }),
        ),
      );
      return wrapper;
    }

    wrapper.append(
      el('p', { class: 'empty-title', text: '当前没有待审核变更' }),
      el('p', {
        class: 'empty-text',
        text: '在「提示 / 控制台」提交一条提示；mock 规划器会返回计划与 apply 工具调用，diff 摘要与 before / after / diff 画面会显示在这里。',
      }),
    );

    if (state.lastResolution) {
      const resolution = state.lastResolution;
      const kind = resolution.kind;
      const iconName = kind === 'applied' ? 'check' : kind === 'undone' ? 'undo' : 'x';
      const title =
        kind === 'applied'
          ? `已接受并应用 · revision ${resolution.revision}`
          : kind === 'undone'
            ? `已撤销 · 当前 revision ${resolution.revision}`
            : '已拒绝待审核变更';
      wrapper.append(
        el(
          'div',
          { class: 'last-resolution', dataset: { kind } },
          el('span', { class: 'res-icon', 'aria-hidden': 'true', html: ICONS[iconName] ?? '' }),
          el(
            'div',
            {},
            el('p', { class: 'res-title', text: title }),
            el('p', { class: 'res-meta', text: resolution.meta ?? '' }),
          ),
        ),
      );
    }

    wrapper.append(el('p', { class: 'empty-hint', text: '流程：提示 → 计划与工具调用 → 审核 diff → 接受 / 拒绝；接受后可撤销。' }));
    return wrapper;
  }

  function renderReviewChip() {
    const chip = els.reviewStatusChip;
    let text = '空闲';
    let tone = 'idle';
    if (state.busy === 'apply') {
      text = '应用中…';
      tone = 'warn';
    } else if (state.busy === 'undo') {
      text = '撤销中…';
      tone = 'warn';
    } else if (state.pending) {
      text = '待审核';
      tone = 'warn';
    } else if (state.loading && !state.server) {
      text = '读取中…';
      tone = 'idle';
    } else if (!state.connected) {
      text = '离线';
      tone = 'bad';
    } else if (state.lastResolution) {
      if (state.lastResolution.kind === 'applied') {
        text = '已接受';
        tone = 'ok';
      } else if (state.lastResolution.kind === 'undone') {
        text = '已撤销';
        tone = 'info';
      } else {
        text = '已拒绝';
        tone = 'idle';
      }
    }
    chip.textContent = text;
    chip.dataset.tone = tone;
  }

  function renderReview() {
    const body = els.reviewBody;
    const pending = state.pending;
    const revision = state.server?.revision ?? null;
    const expected = pending?.batch?.expected_revision;
    const stale =
      !!pending && Number.isSafeInteger(expected) && revision !== null && expected !== revision;

    body.replaceChildren();

    // Inline error from an apply / undo attempt (prompt errors live in the console).
    if (state.lastError && (state.lastError.source === 'apply' || state.lastError.source === 'undo')) {
      body.append(
        buildAlert({
          tone: 'error',
          title: state.lastError.source === 'apply' ? '应用失败' : '撤销失败',
          text: state.lastError.message,
          hint: state.lastError.hint,
          code: state.lastError.code,
          dismissible: true,
        }),
      );
    }

    if (!pending) {
      body.append(buildReviewEmpty());
      renderReviewChip();
      renderActions();
      return;
    }

    const ops = Array.isArray(pending.batch?.ops) ? pending.batch.ops : [];
    const preview = isPlainObject(pending.preview) ? pending.preview : {};
    const diff = isPlainObject(preview.diff) ? preview.diff : null;
    const summaries =
      Array.isArray(preview.ops) && preview.ops.length === ops.length
        ? preview.ops
        : ops.map((op, index) => ({ index, op: op.op, summary: describeOp(op) }));

    const fromRev = Number.isSafeInteger(expected) ? expected : revision;
    const toRev = Number.isSafeInteger(preview.revision_after)
      ? preview.revision_after
      : Number.isSafeInteger(fromRev)
        ? fromRev + 1
        : null;

    // Pending header card
    body.append(
      el(
        'div',
        { class: 'pending-card' },
        el(
          'div',
          { class: 'pending-head' },
          el(
            'div',
            { class: 'pending-left' },
            el('span', { class: 'pill pill-warn' }, el('span', { class: 'pill-dot', 'aria-hidden': 'true' }), '待审核'),
            el(
              'span',
              { class: 'rev-flow mono' },
              el('span', { text: `rev ${fromRev ?? '—'}` }),
              icon('arrowRight'),
              el('b', { text: toRev !== null ? `rev ${toRev}` : 'rev +1' }),
            ),
          ),
          el('span', { class: 'rev-flow mono', text: `${ops.length} ops · apply` }),
        ),
        el('p', { class: 'pending-summary', text: preview.summary || '待审核变更批' }),
        el(
          'p',
          { class: 'pending-prompt' },
          '来自提示：',
          el('span', { class: 'q', text: `“${truncate(pending.promptText, 120)}”` }),
        ),
      ),
    );

    if (stale) {
      body.append(
        buildAlert({
          tone: 'warn',
          title: 'revision 已变化',
          text: `当前场景为 rev ${revision}，而待审核批期望 rev ${expected}；现在接受会被引擎以 C_REVISION 拒绝。`,
          hint: '请先拒绝该批，再重新提交提示；或刷新状态确认最新 revision。',
        }),
      );
    }

    // Diff summary
    body.append(
      el(
        'div',
        { class: 'rsec' },
        el(
          'div',
          { class: 'rsec-head' },
          el('span', { class: 'rsec-title', text: 'DIFF 摘要' }),
          el('span', {
            class: 'rsec-count mono',
            text: diff ? `rev ${diff.revision_before} → ${diff.revision_after}` : 'preview',
          }),
        ),
        buildDiffBlock(diff),
      ),
    );

    // Shots: keep the before/after/diff pair above the fold for review.
    body.append(
      el(
        'div',
        { class: 'rsec' },
        el(
          'div',
          { class: 'rsec-head' },
          el('span', { class: 'rsec-title', text: 'BEFORE / AFTER / DIFF' }),
          el('span', { class: 'rsec-count mono', text: '点击在 Viewport 查看' }),
        ),
        el(
          'div',
          { class: 'shots' },
          buildShot('before', 'Before'),
          buildShot('after', 'After'),
          buildShot('diff', 'Diff'),
        ),
        el('p', {
          class: 'shots-note',
          text: '演示渲染对：before = rev 0，after = rev 1；mock 不按每次 revision 重新渲染。',
        }),
      ),
    );

    // Ops
    body.append(
      el(
        'div',
        { class: 'rsec' },
        el(
          'div',
          { class: 'rsec-head' },
          el('span', { class: 'rsec-title', text: 'PLAN OPS' }),
          el('span', { class: 'rsec-count mono', text: `${ops.length} 个操作` }),
        ),
        el(
          'ol',
          { class: 'ops-list' },
          ops.map((op, index) =>
            el(
              'li',
              { class: 'op-item' },
              el('span', { class: 'op-num mono', text: String(index + 1).padStart(2, '0') }),
              el('span', { class: 'op-tag mono', text: String(op.op ?? 'op') }),
              el('span', { class: 'op-desc', text: summaries[index]?.summary ?? describeOp(op) }),
            ),
          ),
        ),
        el(
          'details',
          { class: 'raw-details' },
          el('summary', { text: '查看原始 batch JSON（将提交给 /api/apply）' }),
          el('pre', { class: 'json', text: JSON.stringify(pending.batch, null, 2) }),
        ),
      ),
    );

    renderReviewChip();
    renderActions();
  }

  function renderActions() {
    const connected = state.connected && !!state.server;
    const busy = state.busy !== null;
    const pending = state.pending;
    const expected = pending?.batch?.expected_revision;
    const stale =
      !!pending && Number.isSafeInteger(expected) && !!state.server && expected !== state.server.revision;

    els.acceptBtn.disabled = !connected || !pending || busy || stale;
    els.acceptBtn.dataset.busy = state.busy === 'apply' ? 'true' : 'false';
    els.acceptLabel.textContent = state.busy === 'apply' ? '应用中…' : '接受并应用';
    els.acceptBtn.title = stale
      ? 'revision 已变化：请拒绝后重新提交提示'
      : !pending
        ? '当前没有待审核批次'
        : '将待审核批次提交到 /api/apply（revision +1）';

    els.rejectBtn.disabled = !pending || busy;
    els.rejectBtn.title = pending ? '丢弃待审核批次，不修改场景' : '当前没有待审核批次';

    const canUndo = connected && !!state.server?.can_undo && !pending && !busy;
    els.undoBtn.disabled = !canUndo;
    els.undoBtn.dataset.busy = state.busy === 'undo' ? 'true' : 'false';
    els.undoLabel.textContent = state.busy === 'undo' ? '撤销中…' : '撤销上一变更';
    els.undoBtn.title = pending
      ? '有待审核变更时不可撤销；请先接受或拒绝'
      : !connected
        ? '服务离线，无法撤销'
        : state.server?.can_undo
          ? '撤销上一次已应用的变更（POST /api/undo）'
          : '暂无可撤销的快照';
  }

  // ── rendering: status ──────────────────────────────────────────────────────

  function checkItem(label, value, tone = 'idle') {
    return el(
      'span',
      { class: 'check', title: `${label}：${value}` },
      el('span', { class: `check-dot ${tone === 'idle' ? '' : tone}`.trim(), 'aria-hidden': 'true' }),
      el('span', { class: 'check-k', text: label }),
      el('span', { class: 'check-v', text: value }),
    );
  }

  function metricItem(label, value, hint = '') {
    return el(
      'div',
      { class: 'metric', title: hint || `${label}: ${value}` },
      el('span', { class: 'metric-k', text: label }),
      el('span', { class: 'metric-v', text: value }),
    );
  }

  function buildLogItem(entry) {
    const level = ['info', 'success', 'warn', 'error'].includes(entry.level) ? entry.level : 'info';
    const tags = [];
    if (Number.isInteger(entry.revision)) tags.push(`rev ${entry.revision}`);
    if (Number.isInteger(entry.ops)) tags.push(`${entry.ops} ops`);
    if (typeof entry.apply_ms === 'number') tags.push(`${entry.apply_ms} ms`);
    if (typeof entry.undo_ms === 'number') tags.push(`${entry.undo_ms} ms`);
    return el(
      'li',
      { class: `log-item log-${level}` },
      el('span', { class: 'log-dot', 'aria-hidden': 'true' }),
      el(
        'div',
        { class: 'log-body' },
        el(
          'div',
          { class: 'log-top' },
          el('span', { class: 'log-time', text: fmtClock(entry.at) }),
          el('span', { class: 'log-event', text: String(entry.event ?? 'log') }),
          ...tags.map((tag) => el('span', { class: 'log-tag', text: tag })),
        ),
        el('p', { class: 'log-msg', text: String(entry.message ?? '') }),
      ),
    );
  }

  function renderStatus() {
    const body = els.statusBody;
    body.replaceChildren();

    if (state.loading && !state.server) {
      body.append(
        el(
          'div',
          { class: 'status-loading' },
          el('span', { class: 'spinner', 'aria-hidden': 'true' }),
          el('span', { text: '正在读取 /api/state…' }),
        ),
      );
      return;
    }

    if (!state.server) {
      const error = state.lastError;
      body.append(
        buildAlert({
          tone: 'error',
          title: '无法连接 Studio 服务',
          text: error?.message ?? '尚未读取到 /api/state。',
          hint: error?.hint || '运行 node server.mjs 后点击重试。',
          code: error?.code,
        }),
      );
      body.append(
        el(
          'div',
          { class: 'empty-actions', style: { justifyContent: 'flex-start', marginTop: '0' } },
          el('button', { type: 'button', class: 'btn btn-sm btn-primary', text: '重试连接', onclick: () => manualRefresh() }),
        ),
      );
      return;
    }

    const server = state.server;
    const model = server.model ?? {};
    const metrics = server.metrics ?? {};
    const undoDepth = Number.isInteger(server.undo_depth) ? server.undo_depth : 0;
    const undoLimit = Number.isInteger(server.undo_limit) ? server.undo_limit : null;
    const log = Array.isArray(server.log) ? server.log : [];
    const connected = state.connected;
    const rendering = connected
      ? mediaSummary()
      : { text: '渲染资产：服务离线（等待连接）', short: '离线', tone: 'bad' };
    const lastPlan = state.session.lastPlanMs;

    // Latest error first, so it is visible without scrolling.
    if (state.lastError) {
      body.append(
        buildAlert({
          tone: 'error',
          title: '最近错误',
          text: state.lastError.message,
          hint: state.lastError.hint,
          code: state.lastError.code,
          dismissible: true,
        }),
      );
    }

    // Revision hero
    body.append(
      el(
        'div',
        { class: 'status-hero' },
        el(
          'div',
          { class: 'rev-block' },
          el('span', { class: 'eyebrow', text: 'CURRENT REVISION' }),
          el(
            'div',
            { class: 'rev-line' },
            el('span', { class: 'rev-num', text: String(server.revision) }),
            el('span', { class: 'rev-sub', text: undoDepth > 0 ? `${undoDepth} 个快照可撤销` : '无快照可撤销' }),
          ),
        ),
        el(
          'div',
          { class: 'status-side' },
          el('span', { class: 'chip', dataset: { tone: state.pending ? 'warn' : 'idle' } }, state.pending ? '待审核 1 批' : '待审核 无'),
          el(
            'span',
            { class: 'chip', dataset: { tone: undoDepth > 0 ? 'info' : 'idle' } },
            `撤销栈 ${undoDepth}${undoLimit ? ` / ${undoLimit}` : ''}`,
          ),
        ),
      ),
    );

    // Self-check + mock metrics
    body.append(
      el(
        'div',
        { class: 'check-grid' },
        checkItem('API', connected ? '在线' : '离线', connected ? 'ok' : 'bad'),
        checkItem('渲染', rendering.short, rendering.tone === 'ok' ? 'ok' : rendering.tone === 'bad' ? 'bad' : 'warn'),
        checkItem('校验', '形状校验', 'mock'),
        checkItem('引擎测试', '未接入', 'idle'),
      ),
    );

    body.append(
      el(
        'div',
        { class: 'metric-grid' },
        metricItem('applies', String(metrics.applies ?? 0), '已应用的命令批数量（自 mock server 启动）'),
        metricItem('undos', String(metrics.undos ?? 0), '已执行的撤销次数'),
        metricItem(
          'apply ms',
          typeof metrics.last_apply_ms === 'number' ? `${metrics.last_apply_ms} ms` : '—',
          '最近一次 apply 的耗时（mock，仅含内存事务）',
        ),
        metricItem('plan ms', typeof lastPlan === 'number' ? `${lastPlan} ms` : '—', '最近一次 /api/prompt 的 mock 规划耗时'),
      ),
    );

    // Model / provider
    body.append(
      el(
        'div',
        { class: 'status-block' },
        el(
          'div',
          { class: 'block-head' },
          el('span', { class: 'eyebrow', text: 'MODEL / PROVIDER' }),
          el(
            'span',
            { class: 'model-line' },
            el('span', { class: 'model-provider', text: model.provider ?? '—' }),
            el('span', { class: 'model-sep', text: '/' }),
            el('span', { class: 'model-name', text: model.model ?? '—' }),
          ),
        ),
        model.note ? el('p', { class: 'model-note', text: model.note }) : null,
      ),
    );

    // Log / audit
    body.append(
      el(
        'div',
        { class: 'status-block logs-block' },
        el(
          'div',
          { class: 'block-head' },
          el('span', { class: 'eyebrow', text: 'LOG / AUDIT' }),
          el('span', { class: 'log-event mono', text: `${log.length} 条 · 最新在上` }),
        ),
        log.length > 0
          ? el('ol', { class: 'log-list' }, log.slice().reverse().map(buildLogItem))
          : el('p', { class: 'log-empty', text: '暂无日志' }),
      ),
    );
  }

  // ── rendering: composer + actions ──────────────────────────────────────────

  function syncComposer() {
    const connected = state.connected && !!state.server;
    const pending = !!state.pending;
    const busy = state.busy !== null;
    const disabled = !connected || busy || pending;

    els.promptInput.disabled = disabled;
    els.exampleBtn.disabled = disabled;
    els.sendBtn.disabled = disabled || els.promptInput.value.trim().length === 0;
    els.sendBtn.dataset.busy = state.busy === 'prompt' ? 'true' : 'false';
    els.sendLabel.textContent = state.busy === 'prompt' ? '规划中…' : '发送';
    els.composerBox.classList.toggle('is-disabled', disabled);

    let hint;
    if (!connected) hint = '服务离线 · 启动 server.mjs 后刷新';
    else if (pending) hint = '待审核 · 接受或拒绝后可继续';
    else if (state.busy === 'prompt') hint = 'mock 规划器正在生成计划…';
    else hint = 'Enter 发送 · Shift+Enter 换行';
    els.inputHint.textContent = hint;

    let placeholder;
    if (!connected) placeholder = '服务离线：启动 mock server 后点击「刷新」重试';
    else if (pending) placeholder = '有待审核变更：请先在「变更审核」接受或拒绝，再提交下一条提示';
    else placeholder = '描述你想改的场景，例如：把主光调暖一点，地面也跟着偏暖，红方块改名为 Ember Cube。';
    if (els.promptInput.placeholder !== placeholder) els.promptInput.placeholder = placeholder;
  }

  function renderAll() {
    if (!els.app) return;
    els.app.dataset.connected = String(state.connected && !!state.server);
    els.app.dataset.playing = String(state.playing && state.connected && !!state.server);
    els.app.dataset.view = state.viewMode;
    renderTopbar();
    renderViewport();
    renderReview();
    renderStatus();
    syncComposer();
    renderActions();
  }

  // ── actions ────────────────────────────────────────────────────────────────

  async function refreshStateQuiet() {
    try {
      const payload = await api('GET', '/api/state');
      applyServerState(payload);
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 0) state.connected = false;
      return false;
    }
  }

  async function loadInitial() {
    state.busy = 'refresh';
    state.loading = true;
    renderAll();
    try {
      const payload = await api('GET', '/api/state');
      applyServerState(payload);
      state.lastError = null;
    } catch (error) {
      handleError(error, 'state');
      state.connected = false;
      state.loading = false;
      appendSystem('error', `无法连接 Studio 服务：${state.lastError.message}`, { code: state.lastError.code });
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  async function manualRefresh() {
    if (state.busy) return;
    state.busy = 'refresh';
    state.mediaNonce = Date.now();
    state.imageFailed = false;
    if (!state.server) state.loading = true;
    renderAll();
    try {
      const payload = await api('GET', '/api/state');
      applyServerState(payload);
      if (state.lastError && (state.lastError.source === 'state' || state.lastError.source === 'refresh')) {
        state.lastError = null;
      }
      appendSystem('info', `已刷新状态：revision ${state.server.revision}，${mediaSummary().text.replace('渲染资产：', '渲染资产 ')}。`);
    } catch (error) {
      handleError(error, state.server ? 'refresh' : 'state');
      state.loading = false;
      appendSystem('error', `刷新失败：${state.lastError.message}`, { code: state.lastError.code });
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  async function sendPrompt() {
    if (state.busy || state.pending) return;
    const input = els.promptInput;
    const text = input.value.trim();
    if (text.length === 0) {
      input.focus();
      return;
    }
    if (!(state.connected && state.server)) {
      appendSystem('error', '服务离线，无法发送提示；请先启动 mock server 并点击「刷新」。', { code: 'E_OFFLINE' });
      return;
    }

    state.busy = 'prompt';
    state.lastError = null;
    state.replayToken += 1;
    const token = state.replayToken;
    // The onboarding card has done its job once the user starts a conversation.
    els.transcript.querySelector('.intro-card')?.remove();
    appendUserMessage(text);
    const typing = appendTyping();
    renderAll();

    try {
      const payload = await api('POST', '/api/prompt', { text });
      const response = normalizePromptResponse(payload);
      state.session.prompts += 1;
      state.session.lastPlanMs =
        typeof response.timing?.plan_ms === 'number' && Number.isFinite(response.timing.plan_ms)
          ? response.timing.plan_ms
          : null;
      typing.remove();
      const message = await presentAssistant(response, token);
      if (token !== state.replayToken) return;

      const expectedRevision = response.batch.expected_revision;
      state.pending = {
        promptText: text,
        plan: response.plan,
        toolCall: response.tool_call,
        batch: response.batch,
        preview: response.preview,
        receivedAt: new Date().toISOString(),
      };
      state.pendingAssistant = { statusEl: message.statusEl, toolWaitEl: message.toolWaitEl };
      state.lastResolution = null;
      const opsCount = response.batch.ops.length;
      appendSystem(
        'info',
        `已进入待审核：${opsCount} 个操作${Number.isSafeInteger(expectedRevision) ? `，期望 revision ${expectedRevision} → ${expectedRevision + 1}` : ''}；请核对右侧「变更审核」。`,
      );
      input.value = '';
      autoGrow();
      updateCharCount();
    } catch (error) {
      typing.remove();
      if (token === state.replayToken) {
        const info = handleError(error, 'prompt');
        appendSystem('error', `规划失败：${info.message}`, { code: info.code });
      }
    } finally {
      if (token === state.replayToken) {
        state.busy = null;
        renderAll();
        focusComposer();
      }
    }
  }

  async function acceptPending() {
    const pending = state.pending;
    if (!pending || state.busy) return;
    if (!(state.connected && state.server)) {
      appendSystem('error', '服务离线，无法应用变更；请点击「刷新」重连后重试。', { code: 'E_OFFLINE' });
      return;
    }
    const expected = pending.batch?.expected_revision;
    if (Number.isSafeInteger(expected) && expected !== state.server.revision) {
      state.lastError = {
        source: 'apply',
        message: `revision 已过期：批次期望 rev ${expected}，当前 rev ${state.server.revision}。`,
        code: 'C_REVISION',
        hint: '请拒绝该批后重新提交提示。',
        status: 409,
        at: new Date().toISOString(),
      };
      renderAll();
      return;
    }

    state.busy = 'apply';
    state.lastError = null;
    renderAll();
    try {
      const payload = await api('POST', '/api/apply', { batch: pending.batch, prompt: pending.promptText });
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      const newRevision = state.server.revision;
      const opsCount = pending.batch.ops.length;
      state.pending = null;
      state.lastResolution = {
        kind: 'applied',
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `${opsCount} 个操作 · ${typeof outcome.apply_ms === 'number' ? `apply ${outcome.apply_ms} ms · ` : ''}可撤销`,
      };
      markAssistantStatus('applied');
      state.viewMode = 'after';
      state.imageFailed = false;
      appendSystem(
        'success',
        `已接受并应用：${opsCount} 个操作，revision ${outcome.revision_before ?? '?'} → ${newRevision}。`,
      );
    } catch (error) {
      const info = handleError(error, 'apply');
      appendSystem('error', `应用失败：${info.message}`, { code: info.code });
      if (info.status === 409) await refreshStateQuiet();
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  function rejectPending() {
    const pending = state.pending;
    if (!pending || state.busy) return;
    state.pending = null;
    state.lastError = null;
    state.lastResolution = {
      kind: 'rejected',
      revision: state.server?.revision ?? null,
      at: new Date().toISOString(),
      meta: `${pending.batch.ops.length} 个操作已丢弃 · 未修改场景`,
    };
    markAssistantStatus('rejected');
    appendSystem(
      'info',
      `已拒绝待审核变更：${pending.batch.ops.length} 个操作已丢弃，revision 保持 ${state.server?.revision ?? '—'}。`,
    );
    renderAll();
    focusComposer();
  }

  async function undoLast() {
    if (state.busy || state.pending) return;
    if (!(state.connected && state.server?.can_undo)) return;
    state.busy = 'undo';
    state.lastError = null;
    renderAll();
    try {
      const payload = await api('POST', '/api/undo', {});
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      const newRevision = state.server.revision;
      state.lastResolution = {
        kind: 'undone',
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `revision ${outcome.revision_before ?? '?'} → ${newRevision} · 剩余快照 ${state.server.undo_depth ?? 0}`,
      };
      markAssistantStatus('undone');
      state.viewMode = newRevision === 0 ? 'before' : 'after';
      state.imageFailed = false;
      appendSystem('warn', `已撤销上一变更：revision ${outcome.revision_before ?? '?'} → ${newRevision}。`);
    } catch (error) {
      const info = handleError(error, 'undo');
      appendSystem('error', `撤销失败：${info.message}`, { code: info.code });
      if (info.status === 409) await refreshStateQuiet();
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  // ── composer helpers ───────────────────────────────────────────────────────

  function autoGrow() {
    const ta = els.promptInput;
    if (!ta) return;
    ta.style.height = 'auto';
    const next = Math.min(Math.max(ta.scrollHeight, 40), 118);
    ta.style.height = `${next}px`;
  }

  function updateCharCount() {
    els.charCount.textContent = `${els.promptInput.value.length} / ${PROMPT_MAX}`;
  }

  function focusComposer() {
    if (!els.promptInput.disabled) {
      try {
        els.promptInput.focus({ preventScroll: true });
      } catch {
        // older browsers: ignore
      }
    }
  }

  // ── events / init ──────────────────────────────────────────────────────────

  function bindEvents() {
    els.sendBtn.addEventListener('click', () => sendPrompt());

    els.promptInput.addEventListener('keydown', (event) => {
      // Do not submit while an IME composition is active (e.g. Chinese input).
      if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !event.defaultPrevented) {
        event.preventDefault();
        if (els.sendBtn.disabled) return;
        sendPrompt();
      }
    });
    els.promptInput.addEventListener('input', () => {
      autoGrow();
      updateCharCount();
      syncComposer();
    });

    els.exampleBtn.addEventListener('click', () => {
      if (els.promptInput.disabled) return;
      els.promptInput.value = EXAMPLE_PROMPT;
      autoGrow();
      updateCharCount();
      syncComposer();
      els.promptInput.focus({ preventScroll: true });
      els.promptInput.setSelectionRange(EXAMPLE_PROMPT.length, EXAMPLE_PROMPT.length);
    });

    els.acceptBtn.addEventListener('click', () => acceptPending());
    els.rejectBtn.addEventListener('click', () => rejectPending());
    els.undoBtn.addEventListener('click', () => undoLast());
    els.refreshBtn.addEventListener('click', () => manualRefresh());

    els.playBtn.addEventListener('click', () => {
      if (!(state.connected && state.server)) return;
      state.playing = !state.playing;
      renderViewport();
    });
    els.resetViewBtn.addEventListener('click', () => {
      state.playing = false;
      setViewMode('before');
    });

    for (const btn of els.viewButtons) {
      btn.addEventListener('click', () => {
        const mode = btn.dataset.view;
        if (!VIEW_KEYS.includes(mode)) return;
        setViewMode(mode);
      });
    }

    els.viewportImage.addEventListener('load', () => {
      state.imageFailed = false;
      els.viewportImage.hidden = false;
      els.viewportFallback.hidden = true;
    });
    els.viewportImage.addEventListener('error', () => {
      state.imageFailed = true;
      renderViewport();
    });
  }

  function init() {
    if (!els.app) return;
    els.sendIcon.innerHTML = ICONS.send;
    bindEvents();
    initTranscript();
    autoGrow();
    updateCharCount();
    renderAll();
    loadInitial();
  }

  init();
})();
