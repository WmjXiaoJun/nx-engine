/* ==========================================================================
   NX Studio v2 — operable four-zone control surface (vanilla JS, no build)
   Zones: 01 Viewport + Scene ops · 02 Prompt/Model · 03 Review & History · 04 Status
   Works against both the Node mock server (server.mjs) and the real
   nx-studio-server v2 API (same contract, see README.md). All dynamic text is
   inserted with textContent — never innerHTML — except fixed icon SVG.
   ========================================================================== */

(() => {
  'use strict';

  const PROMPT_MAX = 2000;
  const EXAMPLE_PROMPT = '把主光调暖一点，地面也跟着偏暖；把红方块改名为 Ember Cube。';
  const VIEW_KEYS = ['before', 'after', 'diff'];
const SCENE_TABS = ['entities', 'materials', 'settings', 'assets'];
  const ENTITY_TYPES = ['mesh', 'light', 'camera'];
  const PRIMITIVES = ['cube', 'sphere', 'plane', 'cylinder', 'cone', 'torus', 'capsule'];
  const ID_RE = /^[A-Za-z_][A-Za-z0-9_-]{0,63}$/;
  const MATERIAL_ID_RE = /^[A-Za-z_][A-Za-z0-9_-]{0,63}$/;
  const RESUME_NOTICE =
    '已从上次会话恢复：场景/检查点/用量保留；撤销/重做栈与 generation 已重置。';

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
    modelBadge: $('#model-badge'),
    menuButtons: $$('.menu-btn'),
    menuPopover: $('#menu-popover'),
    toolbarProjectName: $('#toolbar-project-name'),
    toolbarSaveState: $('#toolbar-save-state'),
    toolbarMode: $('#toolbar-mode'),
    toolbarAssetsBtn: $('#toolbar-assets-btn'),
    toolbarImportBtn: $('#toolbar-import-btn'),
    toolbarSettingsBtn: $('#toolbar-settings-btn'),
    toolbarSceneBtn: $('#toolbar-scene-btn'),
    toolbarProjectBtn: $('#toolbar-project-btn'),
    sceneModal: $('#scene-modal'),
    sceneModalClose: $('#scene-modal-close'),
    sceneModalError: $('#scene-modal-error'),
    sceneList: $('#scene-list'),
    projectModal: $('#project-modal'),
    projectModalClose: $('#project-modal-close'),
    projectModalError: $('#project-modal-error'),
    projectList: $('#project-list'),
    projectSaveForm: $('#project-save-form'),
    projectNameInput: $('#project-name-input'),
    projectSaveBtn: $('#project-save-btn'),
    projectSaveStatus: $('#project-save-status'),
    projectRenameForm: $('#project-rename-form'),
    projectRenameFrom: $('#project-rename-from'),
    projectRenameInput: $('#project-rename-input'),
    projectRenameConfirm: $('#project-rename-confirm'),
    projectRenameCancel: $('#project-rename-cancel'),
    projectNewBtn: $('#project-new-btn'),
    trashList: $('#trash-list'),
    trashEmptyBtn: $('#trash-empty-btn'),
    projectAutosaveToggle: $('#project-autosave-toggle'),
    draftBanner: $('#draft-banner'),
    draftBannerText: $('#draft-banner-text'),
    draftRestoreBtn: $('#draft-restore-btn'),
    draftDiscardBtn: $('#draft-discard-btn'),
    profilerBody: $('#profiler-body'),
    jobsBody: $('#jobs-body'),
    jobsMeta: $('#jobs-meta'),
    historyBody: $('#history-body'),
    historyMeta: $('#history-meta'),
    activityBody: $('#activity-body'),
    activityMeta: $('#activity-meta'),
    contentBody: $('#content-body'),
    contentMeta: $('#content-meta'),
    libraryBody: $('#library-body'),
    libraryMeta: $('#library-meta'),
    animatorBody: $('#animator-body'),
    animatorMeta: $('#animator-meta'),
    prefsModal: $('#prefs-modal'),
    prefsModalClose: $('#prefs-modal-close'),
    prefsError: $('#prefs-error'),
    prefsForm: $('#prefs-form'),
    prefsKeymap: $('#prefs-keymap'),
    prefsResetBtn: $('#prefs-reset'),
    prefsCancelBtn: $('#prefs-cancel'),
    prefsSaveBtn: $('#prefs-save'),
    drawer: $('#drawer'),
    drawerToggle: $('#drawer-toggle'),
    drawerResizer: $('#drawer-resizer'),
    drawerTabs: $$('[data-drawer-tab]'),
    drawerPanels: $$('[data-drawer-panel]'),
    rightColumn: $('.right-column'),
    statusbarPlayline: $('#statusbar-playline'),
    statusbarRev: $('#statusbar-rev'),
    statusbarBuild: $('#statusbar-build'),
    statusbarService: $('#statusbar-service'),
    statusbarSaved: $('#statusbar-saved'),
    viewportSceneTitle: $('#viewport-scene-title'),
    viewportSelectionLabel: $('#viewport-selection-label'),
    startCard: $('#start-card'),
    startCardClose: $('#start-card-close'),
    resumeBanner: $('#resume-banner'),
    resumeBannerText: $('#resume-banner-text'),
    resumeBannerDismiss: $('#resume-banner-dismiss'),

    viewportRevChip: $('#viewport-rev-chip'),
    viewportMediaChip: $('#viewport-media-chip'),
    viewportModelChip: $('#viewport-model-chip'),
    viewportStage: $('#viewport-stage'),
    viewportInteract: $('#viewport-interact'),
    viewportGizmoSvg: $('#viewport-gizmo-svg'),
    gizmoBox: $('#gizmo-box'),
    gizmoHint: $('#gizmo-hint'),
    viewportImage: $('#viewport-image'),
    viewportMaximizeBtn: $('#viewport-maximize-btn'),
    viewportFallback: $('#viewport-fallback'),
    viewportFallbackTitle: $('#viewport-fallback-title'),
    viewportFallbackText: $('#viewport-fallback-text'),
    viewportModeText: $('#viewport-mode-text'),
    viewportSourceLabel: $('#viewport-source-label'),
    playingChip: $('#playing-chip'),
    playingChipText: $('#playing-chip-text'),
    viewButtons: $$('.segmented [data-view]'),
    gizmoToolbar: $('#gizmo-toolbar'),
    gizmoToolButtons: $$('[data-gizmo-tool]'),
    gizmoSpaceBtn: $('#gizmo-space-btn'),
    gizmoPivotBtn: $('#gizmo-pivot-btn'),
    gizmoAabbPivotBtn: $('#gizmo-aabb-pivot-btn'),
    gizmoSnapToggle: $('#gizmo-snap-toggle'),
    gizmoSnapLabel: $('#gizmo-snap-label'),
    gizmoSnapChips: $$('[data-snap-type]'),
    gizmoSnapSurface: $('#gizmo-snap-surface'),
    playBtn: $('#play-btn'),
    playIcon: $('#play-icon'),
    playLabel: $('#play-label'),
    resetViewBtn: $('#reset-view-btn'),
    transportNote: $('#transport-note'),
    runtimeBar: $('#runtime-bar'),
    runtimeTag: $('#runtime-tag'),
    runtimeInfo: $('#runtime-info'),
    runtimeScrub: $('#runtime-scrub'),
    runtimeScrubLabel: $('#runtime-scrub-label'),
    runtimeMsg: $('#runtime-msg'),
    runtimeStepBtn: $('#runtime-step-btn'),
    simBar: $('#sim-bar'),
    simInfo: $('#sim-info'),
    simMsg: $('#sim-msg'),
    simPlayBtn: $('#sim-play-btn'),
    simPauseBtn: $('#sim-pause-btn'),
    simStepBtn: $('#sim-step-btn'),
    simResetBtn: $('#sim-reset-btn'),
    sceneMeta: $('#scene-meta'),
    mediaNote: $('#media-note'),
    scenePanel: $('#scene-panel'),
    sceneBody: $('#scene-body'),
    sceneLockNote: $('#scene-lock-note'),
    sceneTabs: $$('.scene-tabs [data-scene-tab]'),

    transcript: $('#transcript'),
    promptInput: $('#prompt-input'),
    composerBox: $('.composer-box'),
    exampleBtn: $('#example-btn'),
    charCount: $('#char-count'),
    inputHint: $('#input-hint'),
    sendBtn: $('#send-btn'),
    sendIcon: $('#send-icon'),
    sendLabel: $('#send-label'),
    modelSelect: $('#model-select'),
    promptModelChip: $('#prompt-model-chip'),

    reviewBody: $('#review-body'),
    reviewStatusChip: $('#review-status-chip'),
    acceptBtn: $('#accept-btn'),
    acceptLabel: $('#accept-label'),
    rejectBtn: $('#reject-btn'),
    undoBtn: $('#undo-btn'),
    undoLabel: $('#undo-label'),
    redoBtn: $('#redo-btn'),
    redoLabel: $('#redo-label'),

    statusBody: $('#status-body'),
    sequencerBody: $('#sequencer-body'),
    sequencerMeta: $('#sequencer-meta'),
    logsBody: $('#logs-body'),
    logsMeta: $('#logs-meta'),
    statusModeChip: $('#status-mode-chip'),
  };

  // ── local state ────────────────────────────────────────────────────────────

  const state = {
    server: null,
    connected: false,
    loading: true,
    resumeBannerDismissed: false,
    resumeNoticeShown: false,
    drawerTab: 'prompt', // 'prompt' | 'review' | 'status'
    drawerCollapsed: true,
    viewportMaximized: false,
    menuOpen: null,
    startCardDismissed: false,
    startCardForced: false,
    scenesCache: null,
    projectsCache: null,
    trashCache: null,
    trashPurgeArmed: null,
    trashEmptyArmed: false,
    checkpointRenameId: null,
    checkpointDeleteArmed: null,
    checkpointDeleteTimer: null,
    projectSavedRevision: null,
    projectRenameTarget: null,
    projectDeleteArmed: null,
    autoSaveProject: false,
    autoSaveTimer: null,
    autoSaveInFlight: false,
    draftChecked: false,
    draftNotice: null,
    draftSavedRevision: null,
    draftSavedSceneId: null,
    perfSamples: [],
    perfTotalCount: 0,
    perfRenderTimer: null,
    perfSessionStart: Date.now(),
    jobs: [],
    jobsFilterStatus: 'all',
    jobsFilterKind: 'all',
    jobsRenderTimer: null,
    jobSeq: 0,
    activity: [],
    activityFilter: 'all',
    activitySeq: 0,
    contentTab: 'scenes',
    contentQuery: '',
    contentAssetKind: 'all',
    contentScenes: [],
    contentProjects: [],
    contentAssets: [],
    contentAttempted: false,
    contentLoading: false,
    contentError: null,
    contentLoaded: false,
    libraryAssets: [],
    libraryAttempted: false,
    libraryLoading: false,
    libraryError: null,
    libraryLoaded: false,
    libraryKind: 'texture',
    libraryQuery: '',
    libraryPage: 0,
    librarySelected: null,
    animatorView: 'timeline',
    animatorCurveComponent: 'all',
    keymap: { move: 'w', rotate: 'e', scale: 'r', select: 'q', space: 'x', frame: 'f' },
    sequencer: { clipId: null, trackIndex: 0, keyIndex: null },
    shotPlayback: null,
    shotPlayToken: 0,
    shotRenameId: null,
    shotAutoSync: false,
    shotCrossfade: 0.35,
    shotUndo: [],
    shotRedo: [],
    shotHistoryKey: '',
    shotAutoSyncTimer: null,
    logLevel: 'all',
    logQuery: '',
    sceneOpening: null,
    busy: null, // null | 'prompt' | 'apply' | 'edit' | 'undo' | 'redo' | 'restore' | 'checkpoint' | 'model' | 'refresh'
    pending: null, // { promptText, batch, preview, receivedAt, ... }
    pendingAssistant: null, // { statusEl, toolWaitEl }
    appliedAssistant: null,
    viewMode: 'before',
    playing: false,
    lastError: null, // { source, message, code, hint, status, at }
    lastResolution: null, // { kind, revision, at, meta }
    lastOutcome: null, // { kind, revision_before, revision_after, generation_before, generation_after, diff, image_diff, at }
    mediaNonce: 0,
    imageFailed: false,
    replayToken: 0,
    session: { prompts: 0, lastPlanMs: null },
    // v2 data
    sceneInfo: null, // { revision, generation, scene, history, checkpoints }
    modelsData: null, // { current, models }
    usage: null, // { requests, attempts, prompt_tokens, ... }
    aux: { scene: 'pending', models: 'pending', usage: 'pending' }, // pending | ready | unavailable
    // P2-1 runtime preview (GET /api/runtime + POST /api/runtime/preview)
    runtime: null, // normalized descriptor | null
    runtimeAux: 'pending', // pending | ready | unavailable
    runtimeError: null, // { message, code, hint } | null
    runtimeBusy: false, // POST preview / preloading frames in flight
    runtimeActionPending: false,
    runtimeNeedRebake: false, // frame preload/load failed → next Play/Step re-POSTs preview
    runtimeToken: 0, // race guard for async GET/POST runtime responses
    runtimeNonce: 0, // cache-busts frame URLs after a new bake
    runtimePreloadNonce: -1,
    runtimeView: false, // viewport currently shows a runtime frame
    runtimeFrame: 0, // 0-based current frame index
    runtimePlaying: false,
    runtimeTimer: null,
    // P2-5 fixed-step 60 Hz simulation clock (GET /api/runtime/query, POST /api/runtime/control)
    simData: null,
    simBusy: false,
    simError: null,
    // P2-6 CPU viewport picking + world-axis move gizmo over the rendered image
    viewportGizmo: {
      handles: [],
      marker: null,
      dragging: null,
      busy: false,
      lastPick: null,
      lastPickError: null,
      lastHint: '',
      boxDrag: null,
      hoverKey: null,
      cameraDrag: null,
      surfaceSeq: 0,
    },
    // P2-8 transform tools (W move, E rotate, R scale, Q select/none) + space/snap
    gizmoTool: 'move',
    gizmoSpace: 'world',
    gizmoPivotMode: 'selection',
    aabbBounds: {},
    aabbBoundsRevision: -1,
    aabbBoundsLoading: false,
    aabbBoundsError: null,
    gizmoSnap: true,
    gizmoSnapModes: { grid: true, angle: true, scale: true, surface: false },
    lockedEntities: new Set(),
    sceneTab: 'entities',
    sceneSelection: { entityId: null, materialId: null },
    // P2-10 multi-selection (ordered ids; the last one is the primary / pivot
    // and equals sceneSelection.entityId). Empty until ensureSceneSelection.
    selectedEntityIds: [],
    sceneFilter: { query: '', type: 'all' },
    sceneFormDirty: false,
    sceneError: null, // { message, code, hint } | null
    sceneConfirmDelete: null,
    sceneConfirmGroupDelete: null,
    // P2-4 asset browser: lazy GET /api/assets; filters are client-side.
    assetsData: null,
    assetsAux: 'pending', // pending | ready | unavailable
    assetsBusy: false,
    assetsFilter: { query: '', kind: 'all', nxOnly: true },
    assetsTextureSlot: 'base_color_texture',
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
    const perfStarted = performance.now();
    let perfOk = false;
    const jobRevisionBefore = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    try {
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
    perfOk = true;
    return payload;
    } finally {
      // P2-32 Profiler: every API round-trip is sampled (capped ring buffer).
      const perfElapsed = performance.now() - perfStarted;
      recordApiTiming(method, url, perfElapsed, perfOk);
      // P2-34: mutation calls also become a persistent local Jobs-history entry.
      try { recordJobFromApi(method, url, body, perfElapsed, perfOk, jobRevisionBefore); } catch {}
    }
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
      generation: Number.isSafeInteger(payload.generation) ? payload.generation : 0,
      scene_summary: isPlainObject(payload.scene_summary) ? payload.scene_summary : {},
      files: payload.files,
      media: isPlainObject(payload.media) ? payload.media : {},
      log: Array.isArray(payload.log) ? payload.log : [],
      model: isPlainObject(payload.model) ? payload.model : {},
      can_undo: Boolean(payload.can_undo),
      can_redo: Boolean(payload.can_redo),
      undo_depth: Number.isSafeInteger(payload.undo_depth) ? payload.undo_depth : 0,
      redo_depth: Number.isSafeInteger(payload.redo_depth) ? payload.redo_depth : 0,
      undo_limit: Number.isSafeInteger(payload.undo_limit) ? payload.undo_limit : null,
      metrics: isPlainObject(payload.metrics) ? payload.metrics : {},
      server: isPlainObject(payload.server) ? payload.server : {},
      fixtures: isPlainObject(payload.fixtures) ? payload.fixtures : {},
      // P2-1: optional — old backends omit it; the UI degrades gracefully.
      persistence: isPlainObject(payload.persistence) ? payload.persistence : null,
    };
  }

  function normalizeScenePayload(payload) {
    if (!isPlainObject(payload) || !isPlainObject(payload.scene)) {
      throw new ApiError('/api/scene 响应缺少 scene', { code: 'E_BAD_RESPONSE' });
    }
    if (!Number.isSafeInteger(payload.revision) || !Number.isSafeInteger(payload.generation)) {
      throw new ApiError('/api/scene 响应缺少 revision/generation', { code: 'E_BAD_RESPONSE' });
    }
    const history = isPlainObject(payload.history) ? payload.history : {};
    return {
      revision: payload.revision,
      generation: payload.generation,
      scene: payload.scene,
      history: {
        can_undo: Boolean(history.can_undo),
        can_redo: Boolean(history.can_redo),
        undo_depth: Number.isSafeInteger(history.undo_depth) ? history.undo_depth : 0,
      },
      checkpoints: Array.isArray(payload.checkpoints)
        ? payload.checkpoints.filter((cp) => isPlainObject(cp) && typeof cp.id === 'string')
        : [],
    };
  }

  function normalizeModelsPayload(payload) {
    if (!isPlainObject(payload) || !Array.isArray(payload.models) || !isPlainObject(payload.current)) {
      throw new ApiError('/api/models 响应缺少 current/models', { code: 'E_BAD_RESPONSE' });
    }
    return {
      current: payload.current,
      models: payload.models.filter((model) => isPlainObject(model) && typeof model.id === 'string'),
    };
  }

  function normalizeUsagePayload(payload) {
    const keys = ['requests', 'attempts', 'prompt_tokens', 'completion_tokens', 'reasoning_tokens', 'cached_tokens'];
    if (!isPlainObject(payload)) throw new ApiError('/api/usage 响应不是对象', { code: 'E_BAD_RESPONSE' });
    const out = {};
    for (const key of keys) out[key] = Number.isFinite(payload[key]) ? payload[key] : 0;
    return out;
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
    const payload = error instanceof ApiError ? error.payload : null;
    const details = Array.isArray(payload?.details) ? payload.details : [];
    let message = error instanceof ApiError ? error.message : String(error?.message ?? '未知错误');
    if (details.length > 0) {
      const detailText = details
        .slice(0, 3)
        .map((d) => {
          const code = typeof d?.code === 'string' ? d.code : 'E';
          const pathText = typeof d?.path === 'string' && d.path ? `${d.path} — ` : '';
          const detailMessage = typeof d?.message === 'string' ? d.message : '';
          return `[${code}] ${pathText}${detailMessage}`;
        })
        .join('；');
      if (detailText) message = `${message}（${detailText}）`;
    }
    const info = {
      source,
      message,
      code: error instanceof ApiError ? error.code : 'E_UNKNOWN',
      hint: error instanceof ApiError ? error.hint : '',
      status: error instanceof ApiError ? error.status : 0,
      at: new Date().toISOString(),
      details,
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
    // P2-1: resume notice goes to the console once per page session; the
    // top banner and status block are rendered from the same persisted flag.
    const persistence = persistenceInfo(state.server);
    if (persistence.available && persistence.resumed && !state.resumeNoticeShown) {
      state.resumeNoticeShown = true;
      appendSystem('warn', RESUME_NOTICE, { code: 'persistence.resumed' });
    }
  }

  // ── persistence info (P2-1; optional state.persistence) ────────────────────

  function persistenceInfo(server = state.server) {
    const raw = server?.persistence;
    if (!isPlainObject(raw)) {
      return { available: false, enabled: null, path: '', resumed: false, saved_at: null, note: '' };
    }
    return {
      available: true,
      enabled: raw.enabled === true ? true : raw.enabled === false ? false : null,
      path: typeof raw.path === 'string' ? raw.path.trim() : '',
      resumed: raw.resumed_on_start === true,
      saved_at:
        typeof raw.saved_at === 'string' && raw.saved_at.trim().length > 0 ? raw.saved_at.trim() : null,
      note: typeof raw.note === 'string' ? raw.note.trim() : '',
    };
  }

  function shortPersistencePath(value) {
    const path = String(value ?? '').replace(/\\/g, '/');
    if (!path) return '—';
    if (path.length <= 52) return path;
    const parts = path.split('/').filter(Boolean);
    const tail = parts.slice(-3).join('/');
    return tail ? `…/${tail}` : path;
  }

  function formatSavedAt(value) {
    if (!value) return '尚未保存';
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    const pad = (number) => String(number).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  }

  // ── v2 helpers: current model, scene, history ──────────────────────────────

  function currentModel() {
    if (isPlainObject(state.modelsData?.current)) return state.modelsData.current;
    const m = state.server?.model ?? {};
    const provider = m.provider ?? '—';
    return {
      id: m.model_id ?? m.model ?? provider,
      provider,
      model: m.model ?? '—',
      display_name: m.label ?? m.model ?? provider,
      status: m.status ?? (provider === 'mock' ? 'ready' : 'unknown'),
      reason: m.note ?? '',
    };
  }

  function modelShort() {
    const m = currentModel();
    return `${m.provider ?? '—'}/${m.model ?? '—'}`;
  }

  function modelStatusTone(status) {
    if (status === 'ready') return 'ok';
    if (status === 'not_configured') return 'warn';
    if (status === 'interface_only') return 'info';
    return 'idle';
  }

  function modelBadgeInfo() {
    const m = currentModel();
    const status = m.status ?? 'unknown';
    const title = `${m.display_name ?? m.id ?? 'model'} · ${m.provider}/${m.model} · ${status}${m.reason ? ` — ${m.reason}` : ''}`;
    if (status === 'ready') {
      return { text: m.provider === 'mock' ? 'MOCK' : 'LIVE', tone: m.provider === 'mock' ? 'warn' : 'ok', title };
    }
    if (status === 'not_configured') return { text: 'NOT CONFIGURED', tone: 'bad', title };
    if (status === 'interface_only') return { text: 'INTERFACE ONLY', tone: 'info', title };
    return { text: String(status).toUpperCase(), tone: 'idle', title };
  }

  function sceneData() {
    return state.sceneInfo?.scene ?? null;
  }

  function sceneHistory() {
    if (state.sceneInfo?.history) return state.sceneInfo.history;
    return {
      can_undo: Boolean(state.server?.can_undo),
      can_redo: Boolean(state.server?.can_redo),
      undo_depth: state.server?.undo_depth ?? 0,
    };
  }

  function sceneReady() {
    return Boolean(state.connected && state.server && state.sceneInfo?.scene && state.aux.scene === 'ready');
  }

  /** Direct scene edits are locked while offline, busy or while a prompt batch awaits review. */
  function sceneLocked() {
    return !(state.connected && state.server) || state.busy !== null || !!state.pending;
  }

  function entityType(entity) {
    if (!isPlainObject(entity)) return 'empty';
    if (isPlainObject(entity.light)) return 'light';
    if (isPlainObject(entity.camera)) return 'camera';
    if (isPlainObject(entity.mesh) || isPlainObject(entity.model)) return 'mesh';
    return 'empty';
  }

  function entityTypeLabel(entity) {
    const type = entityType(entity);
    if (type === 'light') return entity.light?.type === 'point' ? 'point' : 'light';
    if (type === 'camera') return 'camera';
    if (type === 'mesh') return entity.mesh?.primitive ?? (entity.model ? 'model' : 'mesh');
    return 'entity';
  }

  function recordOutcome(kind, outcome, previous = null) {
    const o = isPlainObject(outcome) ? outcome : {};
    // The real backend reports generation_before/after in outcome; older/mock
    // variants may not, so fall back to the state captured before the request.
    const revisionBefore = Number.isSafeInteger(o.revision_before)
      ? o.revision_before
      : (Number.isSafeInteger(previous?.revision) ? previous.revision : null);
    const generationBefore = Number.isSafeInteger(o.generation_before)
      ? o.generation_before
      : (Number.isSafeInteger(previous?.generation) ? previous.generation : null);
    const revisionAfter = Number.isSafeInteger(o.revision_after)
      ? o.revision_after
      : (Number.isSafeInteger(state.server?.revision) ? state.server.revision : null);
    const generationAfter = Number.isSafeInteger(o.generation_after)
      ? o.generation_after
      : (Number.isSafeInteger(state.server?.generation) ? state.server.generation : null);
    state.lastOutcome = {
      // Direct edits are "apply" transactions too; keep the UI label as edited.
      kind: kind === 'edited' ? 'edited' : (typeof o.kind === 'string' ? o.kind : kind),
      revision_before: revisionBefore,
      revision_after: revisionAfter,
      generation_before: generationBefore,
      generation_after: generationAfter,
      diff: isPlainObject(o.diff) ? o.diff : null,
      image_diff: isPlainObject(o.image_diff) ? o.image_diff : null,
      apply_ms: typeof o.apply_ms === 'number' ? o.apply_ms : null,
      render_ms: typeof o.render_ms === 'number' ? o.render_ms : null,
      restore_ms: typeof o.restore_ms === 'number' ? o.restore_ms : null,
      at: new Date().toISOString(),
    };
  }

  function outcomeKindLabel(kind) {
    switch (kind) {
      case 'apply':
        return '已应用变更批';
      case 'edited':
        return '已应用场景编辑';
      case 'undo':
        return '已撤销';
      case 'redo':
        return '已重做';
      case 'restore':
        return '已恢复检查点';
      default:
        return '最近变更';
    }
  }

  function diffCounts(diff) {
    if (!isPlainObject(diff)) return { entities: 0, materials: 0, settings: false, runtime: false, animations: false };
    return {
      entities:
        (diff.added_entities?.length ?? 0) + (diff.removed_entities?.length ?? 0) + (diff.changed_entities?.length ?? 0),
      materials:
        (diff.added_materials?.length ?? 0) + (diff.removed_materials?.length ?? 0) + (diff.changed_materials?.length ?? 0),
      settings: Boolean(diff.settings_changed),
      runtime: Boolean(diff.runtime_changed),
      animations: Boolean(diff.animations_changed),
    };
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
        el('span', { class: 'intro-title', text: 'Studio v2 · 可操作控制台' }),
        el('span', { class: 'chip chip-soft', text: '直接编辑 + 提示 + 审核' }),
      ),
      el(
        'p',
        { class: 'intro-text' },
        '两种改法：在 Viewport 右侧「Scene」直接编辑实体 / 材质 / 设置并应用；或提交提示，由当前模型返回计划与 ',
        el('code', { text: 'apply' }),
        ' 工具调用，在「变更审核」核对 diff 与画面后接受 / 拒绝。每次提交都带 expected_revision + expected_generation。',
      ),
      el(
        'p',
        { class: 'intro-note' },
        '当前模型：',
        el('span', { class: 'mono', dataset: { introModel: '' }, text: modelShort() }),
        '。计划与工具调用由当前模型生成；mock 模型返回固定演示批，真实后端可切换 DeepSeek（需配置 provider key），local 模型目前仅接口占位。',
      ),
    );
  }

  function initTranscript() {
    els.transcript.replaceChildren(buildIntroCard());
  }

  function appendUserMessage(text) {
    recordActivity('prompt', 'info', text);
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
      el('span', { class: 'typing-text', text: '正在生成计划与工具调用' }),
      el('span', { class: 'typing-dots', 'aria-hidden': 'true' }, el('span'), el('span'), el('span')),
    );
    els.transcript.append(node);
    scrollTranscript();
    return node;
  }

  function appendSystem(level, text, { code = '' } = {}) {
    recordActivity('system', level, text, { code });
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
        el('span', { class: 'msg-role', text: currentModel().display_name || 'planner' }),
        el('span', { class: 'msg-model mono', text: modelShort() }),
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
    const expectedGen = batch?.expected_generation;
    const dryRun = batch?.dry_run === true;
    const waitEl = el('span', { class: 'tool-wait', text: '等待审核' });
    const lineParts = [
      el('span', { class: 'tok-fn', text: String(tool?.name ?? 'apply') }),
      el('span', { class: 'tok-punct', text: '({ ' }),
      el('span', { class: 'tok-key', text: 'expected_revision' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: expected === undefined ? 'undefined' : String(expected) }),
      el('span', { class: 'tok-punct', text: ', ' }),
    ];
    if (expectedGen !== undefined) {
      lineParts.push(
        el('span', { class: 'tok-key', text: 'expected_generation' }),
        el('span', { class: 'tok-punct', text: ': ' }),
        el('span', { class: 'tok-num', text: String(expectedGen) }),
        el('span', { class: 'tok-punct', text: ', ' }),
      );
    }
    lineParts.push(
      el('span', { class: 'tok-key', text: 'dry_run' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: String(dryRun) }),
      el('span', { class: 'tok-punct', text: ', ' }),
      el('span', { class: 'tok-key', text: 'ops' }),
      el('span', { class: 'tok-punct', text: ': ' }),
      el('span', { class: 'tok-num', text: String(ops.length) }),
      el('span', { class: 'tok-punct', text: ' })' }),
    );
    const line = el('div', { class: 'tool-line' }, lineParts);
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
    const respModel = isPlainObject(response.model) ? response.model : null;
    if (respModel) {
      const roleLabel = respModel.label ?? respModel.display_name;
      if (typeof roleLabel === 'string' && roleLabel.length > 0) {
        message.node.querySelector('.msg-role').textContent = roleLabel;
      }
      const modelLabel = [respModel.provider, respModel.model].filter(Boolean).join(' / ');
      if (modelLabel) message.node.querySelector('.msg-model').textContent = modelLabel;
    }
    if (response.assistant_message) {
      message.textEl.hidden = false;
      message.textEl.textContent = response.assistant_message;
    }
    els.transcript.append(message.node);
    scrollTranscript();
    recordActivity('assistant', 'info', response.assistant_message || (Array.isArray(response.plan) && response.plan.length
      ? `计划 ${response.plan.length} 步：${response.plan.join(' · ')}`
      : '（助手无文本回复）'));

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

  // ── P2-7 Talos-style editor shell: menubar, toolbar, drawer, statusbar ────

  function applyDrawerState() {
    const drawer = els.drawer;
    if (!drawer) return;
    drawer.classList.toggle('is-collapsed', state.drawerCollapsed);
    drawer.dataset.tab = state.drawerTab;
    if (els.app) els.app.dataset.drawer = state.drawerTab;
    if (els.drawerToggle) {
      els.drawerToggle.setAttribute('aria-expanded', String(!state.drawerCollapsed));
      els.drawerToggle.textContent = state.drawerCollapsed ? '▸ 展开' : '▾ 收起';
    }
    for (const tab of els.drawerTabs) {
      const selected = tab.dataset.drawerTab === state.drawerTab;
      tab.setAttribute('aria-selected', String(selected));
      tab.setAttribute('aria-pressed', String(selected));
      tab.classList.toggle('is-active', selected);
    }
    if (!state.drawerCollapsed) {
      const activeTab = Array.from(els.drawerTabs).find((tab) => tab.dataset.drawerTab === state.drawerTab);
      if (activeTab) {
        try { activeTab.scrollIntoView({ block: 'nearest', inline: 'nearest' }); } catch {}
      }
    }
    for (const panel of els.drawerPanels) {
      const visible = panel.dataset.drawerPanel === state.drawerTab && !state.drawerCollapsed;
      panel.hidden = !visible;
    }
  }

  function setDrawerTab(tab, { expand = true } = {}) {
    if (!['prompt', 'review', 'status', 'sequencer', 'logs', 'jobs', 'history', 'activity', 'content', 'library', 'animator', 'profiler'].includes(tab)) return;
    if (expand && state.viewportMaximized) {
      state.viewportMaximized = false;
      applyViewportMaximizeState();
    }
    state.drawerTab = tab;
    if (expand) state.drawerCollapsed = false;
    saveLayoutPrefs();
    applyDrawerState();
    if (tab === 'sequencer') renderSequencer();
    if (tab === 'logs') renderLogs();
    if (tab === 'jobs') renderJobs();
    if (tab === 'history') renderHistory();
    if (tab === 'activity') renderActivity();
    if (tab === 'content') renderContent();
    if (tab === 'library') renderLibrary();
    if (tab === 'animator') renderAnimator();
    if (tab === 'profiler') renderProfiler();
  }

  function toggleDrawer(force) {
    state.drawerCollapsed = typeof force === 'boolean' ? force : !state.drawerCollapsed;
    if (!state.drawerCollapsed && state.viewportMaximized) {
      state.viewportMaximized = false;
      applyViewportMaximizeState();
    }
    saveLayoutPrefs();
    applyDrawerState();
  }

  // P2-37 large-viewport layout: default-collapsed drawer + 铺满 (maximize) mode.
  function saveLayoutPrefs() {
    try {
      window.localStorage?.setItem(LAYOUT_DRAWER_STORAGE_KEY, state.drawerCollapsed ? '1' : '0');
      window.localStorage?.setItem(LAYOUT_MAX_STORAGE_KEY, state.viewportMaximized ? '1' : '0');
    } catch {}
  }

  function applyViewportMaximizeState() {
    if (els.app) els.app.dataset.viewportMax = String(Boolean(state.viewportMaximized));
    const button = els.viewportMaximizeBtn;
    if (!button) return;
    button.textContent = state.viewportMaximized ? '⤡ 还原' : '⤢ 铺满';
    button.setAttribute('aria-pressed', String(Boolean(state.viewportMaximized)));
    button.classList.toggle('is-on', Boolean(state.viewportMaximized));
    button.title = state.viewportMaximized
      ? '还原标准布局（恢复右侧面板与底部抽屉标签；底部抽屉默认收起）'
      : '铺满视口：隐藏右侧面板与底部抽屉，整窗给 3D 视口；再次点击或点底部/状态栏标签还原';
  }

  function loadLayoutPrefs() {
    try {
      const drawer = window.localStorage?.getItem(LAYOUT_DRAWER_STORAGE_KEY);
      if (drawer === '0' || drawer === '1') state.drawerCollapsed = drawer === '1';
      state.viewportMaximized = window.localStorage?.getItem(LAYOUT_MAX_STORAGE_KEY) === '1';
    } catch {}
    applyViewportMaximizeState();
  }

  function toggleViewportMaximized(force) {
    state.viewportMaximized = typeof force === 'boolean' ? force : !state.viewportMaximized;
    if (state.viewportMaximized) state.drawerCollapsed = true;
    saveLayoutPrefs();
    applyViewportMaximizeState();
    appendSystem('info', state.viewportMaximized
      ? '视图：铺满（隐藏右侧面板与底部抽屉，整窗给 3D 视口；点「⤡ 还原」或底部/状态栏标签恢复）'
      : '视图：标准布局（右侧面板与底部抽屉标签恢复；底部抽屉默认收起，可点标签展开）');
    renderAll();
    updateViewportInteraction();
  }

  function syncStartCardShortcuts() {
    const setLine = (selector, parts) => {
      const node = document.querySelector(selector);
      if (!node) return;
      node.replaceChildren(...parts.map((part) => (typeof part === 'string' ? document.createTextNode(part) : el('kbd', { text: part }))));
    };
    setLine('#start-card-line-1', ['单击模型选择 · ', keyHint('select'), ' 选择 · ', keyHint('move'), ' 移动 · ', keyHint('rotate'), ' 旋转 · ', keyHint('scale'), ' 缩放']);
    setLine('#start-card-line-2', [keyHint('space'), ' 世界/局部 · ', keyHint('frame'), ' 聚焦选中 · ', keyHint('maximize'), ' 铺满视口 · 网格 0.1 m · 角度 10° · 缩放 0.25×']);
    setLine('#start-card-line-4', [keyHint('duplicate'), ' 复制选中 · ', keyHint('undo'), ' 撤销 / ', keyHint('redo'), ' 重做 · ', keyHint('save'), ' 保存项目 · Ctrl+Z/Y/D/S 仍可用']);
  }

  function updateStartCard() {
    if (!els.startCard) return;
    syncStartCardShortcuts();
    const entityCount = Object.keys(state.sceneInfo?.scene?.entities ?? {}).length;
    // Flagship digital-twin scenes are dense: don't cover their HUD with the
    // getting-started card by default (Window menu can still show it).
    const denseSceneHidden = entityCount >= 20 && !state.startCardForced;
    els.startCard.hidden = state.startCardDismissed || !state.connected || denseSceneHidden || state.viewportMaximized;
  }

  function syncGizmoToolbar() {
    const toolTitles = { select: '选择工具', move: '移动工具', rotate: '旋转工具', scale: '缩放工具' };
    for (const button of els.gizmoToolButtons) {
      const active = button.dataset.gizmoTool === state.gizmoTool;
      button.classList.toggle('is-active', active);
      button.setAttribute('aria-pressed', String(active));
      const action = button.dataset.gizmoTool;
      button.title = `${toolTitles[action] ?? action}（${keyHint(action)}）`;
    }
    if (els.gizmoSpaceBtn) {
      els.gizmoSpaceBtn.textContent = state.gizmoSpace === 'world' ? '世界' : '局部';
      els.gizmoSpaceBtn.dataset.space = state.gizmoSpace;
      els.gizmoSpaceBtn.classList.toggle('is-on', state.gizmoSpace === 'local');
      els.gizmoSpaceBtn.title = state.gizmoSpace === 'world'
        ? '当前：世界空间；点击切到局部（X）；缩放始终用局部轴'
        : '当前：局部空间；点击切到世界（X）；缩放始终用局部轴';
      els.gizmoSpaceBtn.title = els.gizmoSpaceBtn.title.replace(/[（(]X[）)]/g, `（${keyHint('space')}）`);
    }
  if (els.gizmoPivotBtn) {
    const centre = state.gizmoPivotMode === 'center';
    els.gizmoPivotBtn.textContent = centre ? '枢轴: 中心' : '枢轴: 选择';
    els.gizmoPivotBtn.dataset.pivotMode = centre ? 'center' : 'selection';
    els.gizmoPivotBtn.classList.toggle('is-on', centre);
    els.gizmoPivotBtn.setAttribute('aria-pressed', String(centre));
    els.gizmoPivotBtn.title = centre
      ? '当前：选择中心（未锁定选中实体原点平均）；点击切回主选实体原点'
      : '当前：主选实体原点；点击切到选择中心（多选时绕未锁定选中实体原点平均旋转/缩放）';
  }
  if (els.gizmoAabbPivotBtn) {
    const aabb = state.gizmoPivotMode === 'aabb';
    els.gizmoAabbPivotBtn.textContent = aabb ? '枢轴: AABB' : 'AABB 枢轴';
    els.gizmoAabbPivotBtn.dataset.pivotMode = aabb ? 'aabb' : 'selection';
    els.gizmoAabbPivotBtn.classList.toggle('is-on', aabb);
    els.gizmoAabbPivotBtn.setAttribute('aria-pressed', String(aabb));
    const pivot = aabb ? selectionAabbPivot(sceneData(), state.sceneSelection.entityId) : null;
    els.gizmoAabbPivotBtn.dataset.pivotWorld = pivot ? JSON.stringify(pivot) : '';
    els.gizmoAabbPivotBtn.title = aabb
      ? `当前：AABB 中心（未锁定选中实体世界 AABB 并集中心${pivot ? ` · [${pivot.map((value) => Number(value).toFixed(2)).join(', ')}]` : ' · 等待 bounds…'}）；点击切回主选实体原点`
      : '当前：非 AABB 枢轴；点击切到 AABB 中心（单选 = 实体包围盒中心；多选 = 未锁定选中实体 AABB 并集中心）';
  }
  if (els.gizmoSnapToggle) {
    els.gizmoSnapToggle.textContent = state.gizmoSnap ? '吸附 ON' : '吸附 OFF';
    els.gizmoSnapToggle.setAttribute('aria-pressed', String(state.gizmoSnap));
    els.gizmoSnapToggle.classList.toggle('is-on', state.gizmoSnap);
  }
  for (const chip of els.gizmoSnapChips ?? []) {
    const type = chip.dataset.snapType;
    const on = state.gizmoSnap !== false && state.gizmoSnapModes?.[type] !== false;
    chip.classList.toggle('is-on', on);
    chip.setAttribute('aria-pressed', String(on));
    if (type === 'grid') chip.textContent = `GRID ${GIZMO_SNAP_M}m`;
    else if (type === 'angle') chip.textContent = `ANGLE ${GIZMO_ANGLE_SNAP_DEG}°`;
    else if (type === 'scale') chip.textContent = `SCALE ${GIZMO_SCALE_SNAP}×`;
  }
  if (els.gizmoSnapSurface) {
    const on = state.gizmoSnap !== false && state.gizmoSnapModes?.surface === true;
    els.gizmoSnapSurface.classList.toggle('is-on', on);
    els.gizmoSnapSurface.setAttribute('aria-pressed', String(on));
  }
  if (els.gizmoSnapLabel) {
    els.gizmoSnapLabel.textContent = `${GIZMO_SNAP_M} m · ${GIZMO_ANGLE_SNAP_DEG}° · ${GIZMO_SCALE_SNAP}×`;
  }
}

  function setGizmoTool(tool) {
    if (!['select', 'move', 'rotate', 'scale'].includes(tool)) return;
    if (state.viewportGizmo.dragging) return;
    state.gizmoTool = tool;
    syncGizmoToolbar();
    updateViewportInteraction();
  }

  function toggleGizmoSpace() {
    state.gizmoSpace = state.gizmoSpace === 'world' ? 'local' : 'world';
    syncGizmoToolbar();
    updateViewportInteraction();
  }

  function toggleGizmoPivotMode() {
    if (state.viewportGizmo.dragging) return;
    state.gizmoPivotMode = state.gizmoPivotMode === 'center' ? 'selection' : 'center';
    syncGizmoToolbar();
    renderEditorChrome();
    updateViewportInteraction();
    appendSystem('info', state.gizmoPivotMode === 'center'
      ? '枢轴模式：选择中心（多选时使用未锁定选中实体原点平均；单选用实体原点）'
      : '枢轴模式：选择（主选实体原点）');
  }

  function toggleGizmoAabbPivotMode() {
    if (state.viewportGizmo.dragging) return;
    state.gizmoPivotMode = state.gizmoPivotMode === 'aabb' ? 'selection' : 'aabb';
    if (state.gizmoPivotMode === 'aabb') {
      appendSystem('info', '枢轴模式：AABB 中心（单选 = 实体世界包围盒中心；多选 = 未锁定选中实体 AABB 并集中心；bounds 由 GET /api/bounds 计算）');
      void loadBoundsQuiet({ force: true });
    } else {
      appendSystem('info', '枢轴模式：选择（主选实体原点）');
    }
    syncGizmoToolbar();
    renderEditorChrome();
    updateViewportInteraction();
  }

  function toggleGizmoSnap() {
    state.gizmoSnap = !state.gizmoSnap;
    savePrefs();
    syncGizmoToolbar();
    updateViewportInteraction();
  }

  function toggleSnapMode(type) {
    if (!['grid', 'angle', 'scale', 'surface'].includes(type)) return;
    state.gizmoSnapModes[type] = state.gizmoSnapModes?.[type] === false;
    savePrefs();
    syncGizmoToolbar();
    updateViewportInteraction();
  }

  function cycleSnapValue(type) {
    if (type === 'grid') {
      const index = GIZMO_SNAP_GRID_STEPS.indexOf(GIZMO_SNAP_M);
      GIZMO_SNAP_M = GIZMO_SNAP_GRID_STEPS[(index + 1) % GIZMO_SNAP_GRID_STEPS.length] ?? 0.1;
    } else if (type === 'angle') {
      const index = GIZMO_SNAP_ANGLE_STEPS.indexOf(GIZMO_ANGLE_SNAP_DEG);
      GIZMO_ANGLE_SNAP_DEG = GIZMO_SNAP_ANGLE_STEPS[(index + 1) % GIZMO_SNAP_ANGLE_STEPS.length] ?? 10;
    } else if (type === 'scale') {
      const index = GIZMO_SNAP_SCALE_STEPS.indexOf(GIZMO_SCALE_SNAP);
      GIZMO_SCALE_SNAP = GIZMO_SNAP_SCALE_STEPS[(index + 1) % GIZMO_SNAP_SCALE_STEPS.length] ?? 0.25;
    }
    savePrefs();
    syncGizmoToolbar();
    updateViewportInteraction();
  }

  function bindGizmoToolbar() {
    for (const button of els.gizmoToolButtons) {
      button.addEventListener('click', () => setGizmoTool(button.dataset.gizmoTool));
    }
    els.gizmoSpaceBtn?.addEventListener('click', toggleGizmoSpace);
    els.gizmoPivotBtn?.addEventListener('click', toggleGizmoPivotMode);
    els.gizmoAabbPivotBtn?.addEventListener('click', toggleGizmoAabbPivotMode);
    els.viewportMaximizeBtn?.addEventListener('click', () => toggleViewportMaximized());
    els.gizmoSnapToggle?.addEventListener('click', toggleGizmoSnap);
    for (const chip of els.gizmoSnapChips ?? []) {
      chip.addEventListener('click', (event) => {
        const type = chip.dataset.snapType;
        if (event.shiftKey) cycleSnapValue(type);
        else toggleSnapMode(type);
      });
    }
    els.gizmoSnapSurface?.addEventListener('click', () => toggleSnapMode('surface'));
    window.addEventListener('keydown', (event) => {
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target;
      const tag = target?.tagName?.toLowerCase?.() ?? '';
      if (tag === 'input' || tag === 'textarea' || tag === 'select' || target?.isContentEditable) return;
      const key = String(event.key || '').toLowerCase();
      const action = KEYMAP_ACTIONS.find((entry) => state.keymap?.[entry.key] === key)?.key ?? null;
      if (action === 'move') setGizmoTool('move');
      else if (action === 'rotate') setGizmoTool('rotate');
      else if (action === 'scale') setGizmoTool('scale');
      else if (action === 'select') setGizmoTool('select');
      else if (action === 'space') toggleGizmoSpace();
      else if (action === 'frame') {
        event.preventDefault();
        frameSelectedEntity();
      } else if (action === 'maximize') {
        event.preventDefault();
        toggleViewportMaximized();
      } else if (action === 'duplicate') {
        event.preventDefault();
        duplicateSelectedEntities();
      } else if (action === 'undo') {
        event.preventDefault();
        void undoLast();
      } else if (action === 'redo') {
        event.preventDefault();
        void redoLast();
      } else if (action === 'save') {
        event.preventDefault();
        void saveCurrentProjectFile();
      }
    });
  }

  function renderEditorChrome() {
    const summary = state.server?.scene_summary ?? {};
    const title = summary.title || '—';
    if (els.toolbarProjectName) els.toolbarProjectName.textContent = title;
    if (els.viewportSceneTitle) els.viewportSceneTitle.textContent = title;
    const persistence = persistenceInfo(state.server);
    let savedLabel = persistence.available
      ? persistence.enabled === false
        ? '不持久化'
        : persistence.saved_at
          ? `已保存 · ${formatSavedAt(persistence.saved_at)}`
          : '自动保存'
      : 'AUTOSAVE';
    if (isProjectDirty()) savedLabel = `● 项目未保存 · ${savedLabel}`;
    if (els.toolbarSaveState) {
      els.toolbarSaveState.textContent = savedLabel;
      els.toolbarSaveState.title = persistence.available
        ? `state.persistence: ${persistence.path || 'state-file'}${persistence.saved_at ? ` · saved_at ${persistence.saved_at}` : ''}`
        : 'NX 自动持久化会话状态（state-file）';
    }
    if (els.statusbarSaved) {
      els.statusbarSaved.textContent = savedLabel;
      els.statusbarSaved.title = els.toolbarSaveState?.title ?? '';
    }
    if (els.statusbarService) {
      els.statusbarService.textContent = state.connected
        ? 'Service · 本地'
        : state.loading
          ? 'Starting…'
          : 'No service';
    }
    if (els.statusbarRev) {
      els.statusbarRev.textContent = state.server
        ? `rev ${state.server.revision} · gen ${state.server.generation}`
        : 'rev —';
    }
    if (els.statusbarPlayline) {
      els.statusbarPlayline.textContent = state.busy
        ? `处理中：${state.busy}`
        : state.pending
          ? '待审核变更'
          : state.playing || state.runtimePlaying
            ? '播放中'
            : 'Authoring · 未运行';
    }
    if (els.toolbarMode) {
      els.toolbarMode.textContent = state.runtimeView ? 'RUNTIME' : state.playing ? 'PLAYING' : 'AUTHORING';
    }
    if (els.viewportSelectionLabel) {
      const selectedId = state.sceneSelection?.entityId;
      if (selectedId && state.sceneInfo?.scene?.entities?.[selectedId]) {
        const count = selectedEntityIds().length;
        const aabbPivot = state.gizmoPivotMode === 'aabb' ? selectionAabbPivot(sceneData(), selectedId) : null;
        const pivotLabel = state.gizmoPivotMode === 'center'
          ? '中心'
          : state.gizmoPivotMode === 'aabb'
            ? `AABB 中心${aabbPivot ? ` [${aabbPivot.map((value) => Number(value).toFixed(2)).join(', ')}]` : ' (等待 bounds…)'}`
            : selectedId;
        els.viewportSelectionLabel.hidden = false;
        els.viewportSelectionLabel.textContent = count > 1
          ? (state.gizmoPivotMode === 'selection'
            ? `${count} selected · pivot ${selectedId}`
            : `${count} selected · pivot ${pivotLabel} (primary ${selectedId})`)
          : `selected · ${selectedId}`;
      } else {
        els.viewportSelectionLabel.hidden = true;
        els.viewportSelectionLabel.textContent = '';
      }
    }
    updateStartCard();
    syncGizmoToolbar();
    applyDrawerState();
  }

  function closeMenus() {
    state.menuOpen = null;
    if (els.menuPopover) {
      els.menuPopover.hidden = true;
      els.menuPopover.replaceChildren();
    }
    for (const button of els.menuButtons) button.setAttribute('aria-expanded', 'false');
  }

  function openMenu(name) {
    if (state.menuOpen === name) {
      closeMenus();
      return;
    }
    closeMenus();
    const popover = els.menuPopover;
    const anchor = els.menuButtons.find((button) => button.dataset.menu === name);
    if (!popover || !anchor) return;
    const defs = {
      file: [
        { label: '打开场景…', hint: 'Ctrl+O', action: 'openScene' },
        { label: '项目 / 工作区…', action: 'projects' },
        { label: '保存当前项目', hint: 'Ctrl+S', action: 'saveProject' },
        { label: '刷新状态', hint: 'F5', action: 'refresh' },
        { label: '打开资产浏览器', action: 'assets' },
        { label: '聚焦提示输入', action: 'focusPrompt' },
      ],
      edit: [
        { label: '撤销', hint: 'Ctrl+Z', action: 'undo', disabled: els.undoBtn?.disabled },
        { label: '重做', hint: 'Ctrl+Y', action: 'redo', disabled: els.redoBtn?.disabled },
        { label: '全选可见实体', hint: 'Ctrl+A', action: 'selectAll' },
        { label: '复制选中实体', hint: 'Ctrl+D', action: 'duplicate' },
        { label: '删除选中实体', action: 'delete' },
        { label: '编辑器偏好设置…', hint: 'Ctrl+,', action: 'prefs' },
      ],
      view: [
        { label: '聚焦选中实体', hint: 'F', action: 'frameSelected' },
        { label: 'Before', action: 'view:before' },
        { label: 'After', action: 'view:after' },
        { label: 'Diff', action: 'view:diff' },
        { label: '收起 / 展开 Drawer', action: 'toggleDrawer' },
        { label: '重置视口播放', action: 'resetView' },
      ],
      window: [
        { label: '输出 / 作业（日志）', action: 'drawer:logs' },
        { label: 'Sequencer · 时间线', action: 'drawer:sequencer' },
        { label: '提示 / 控制台', action: 'drawer:prompt' },
        { label: '变更审核', action: 'drawer:review' },
        { label: '状态', action: 'drawer:status' },
        { label: '显示快速上手卡片', action: 'startCard' },
      ],
      help: [
        { label: '快速上手', action: 'startCard' },
        { label: 'Talos 0.8 编辑器指南 ↗', href: 'https://docs.talosengine.ai/0.8/guides/editor.md' },
        { label: 'NX GitHub ↗', href: 'https://github.com/WmjXiaoJun/nx-engine' },
      ],
    };
    const items = defs[name] ?? [];
    const list = el('div', { class: 'menu-list', role: 'none' });
    for (const item of items) {
      if (item.href) {
        list.append(
          el('a', {
            class: 'menu-item menu-link',
            href: item.href,
            target: '_blank',
            rel: 'noopener',
            role: 'menuitem',
            text: item.label,
          }),
        );
      } else {
        const button = el(
          'button',
          {
            type: 'button',
            class: 'menu-item',
            role: 'menuitem',
            disabled: Boolean(item.disabled),
            onclick: () => {
              closeMenus();
              runMenuAction(item.action);
            },
          },
          el('span', { text: item.label }),
          item.hint ? el('span', { class: 'menu-hint mono', text: item.hint }) : null,
        );
        list.append(button);
      }
    }
    popover.replaceChildren(list);
    popover.hidden = false;
    const rect = anchor.getBoundingClientRect();
    popover.style.left = `${Math.max(4, rect.left)}px`;
    popover.style.top = `${rect.bottom + 2}px`;
    state.menuOpen = name;
    anchor.setAttribute('aria-expanded', 'true');
  }

  function runMenuAction(action) {
    if (!action) return;
    if (action === 'openScene') void openSceneModal();
    else if (action === 'projects') void openProjectModal();
    else if (action === 'saveProject') void saveCurrentProjectFile();
    else if (action === 'refresh') els.refreshBtn?.click();
    else if (action === 'undo') els.undoBtn?.click();
    else if (action === 'redo') els.redoBtn?.click();
    else if (action === 'assets') setSceneTab('assets');
    else if (action === 'selectAll') selectAllEntities();
    else if (action === 'frameSelected') frameSelectedEntity();
    else if (action === 'prefs') void openPrefsModal();
    else if (action === 'focusPrompt') {
      setDrawerTab('prompt');
      els.promptInput?.focus();
    } else if (action === 'duplicate') {
      duplicateSelectedEntities();
    } else if (action === 'delete') {
      triggerDeleteSelection();
    } else if (action.startsWith('view:')) setViewMode(action.slice(5));
    else if (action === 'toggleDrawer') toggleDrawer();
    else if (action === 'resetView') els.resetViewBtn?.click();
    else if (action.startsWith('drawer:')) setDrawerTab(action.slice(7));
    else if (action === 'startCard') {
      state.startCardDismissed = false;
      state.startCardForced = true;
      updateStartCard();
    }
  }

  const BUILTIN_SCENE_META = {
    'digital-twin-pump-hall.json': {
      badge: 'FLAGSHIP',
      desc: '室内泵房数字孪生 · 三泵组 · 592 节点 GLB · 22 贴图 · 遥测 HUD · 20 帧 · 1440×810',
    },
    'digital-twin-showcase.json': {
      badge: 'DIGITAL TWIN',
      desc: '旧数字孪生 showcase · 泵站模型 + 遥测绑定 + 贴图 · 20 帧 · 960×540',
    },
    'orbit-showcase.json': {
      badge: 'EDITOR',
      desc: '编辑器预览场 · 拾取 / Move / Rotate / Scale / 运行时预览 · 20 帧',
    },
    'animation-showcase.json': {
      badge: 'ANIMATION',
      desc: '属性动画 · 弹跳 / 环绕 / 缩放 / 旋转 / 漂浮 · 24 帧',
    },
    'daylight-study.json': { badge: 'SCENE', desc: 'Daylight Study 高调棚拍' },
    'neon-tidal.json': { badge: 'SCENE', desc: 'Neon Tidal 霓虹潮汐' },
    'amber-atelier.json': { badge: 'SCENE', desc: 'Amber Atelier 琥珀工作室' },
    'pattern-gallery.json': { badge: 'PATTERN', desc: '程序化图案与材质画廊' },
  };

  function sceneModalError(message) {
    if (!els.sceneModalError) return;
    els.sceneModalError.hidden = !message;
    els.sceneModalError.textContent = message || '';
  }

  function renderSceneList(scenes) {
    if (!els.sceneList) return;
    els.sceneList.replaceChildren();
    const currentFile = String(state.server?.scene_summary?.id ?? '').split('/').pop();
    for (const item of scenes) {
      const meta = BUILTIN_SCENE_META[item.file] ?? { badge: 'SCENE', desc: '内置场景' };
      const isCurrent = item.file === currentFile;
      const card = el(
        'button',
        {
          type: 'button',
          class: `scene-card${isCurrent ? ' is-current' : ''}`,
          'data-scene-path': item.path,
          title: `打开 ${item.title}（新会话，revision 0）`,
          onclick: (event) => void openBuiltinScene(item.path, event.currentTarget),
        },
        el(
          'div',
          { class: 'scene-card-top' },
          el('span', { class: `scene-card-badge mono${meta.badge === 'FLAGSHIP' ? ' is-flagship' : ''}`, text: meta.badge }),
          isCurrent ? el('span', { class: 'scene-card-current mono', text: '当前' }) : null,
        ),
        el('strong', { class: 'scene-card-title', text: item.title }),
        el('span', { class: 'scene-card-desc', text: meta.desc }),
        el(
          'span',
          { class: 'scene-card-meta mono' },
          `${item.entities} entities · ${item.materials} materials · ${(Number(item.bytes || 0) / 1024).toFixed(1)} KB`,
        ),
        el('span', { class: 'scene-card-state mono', text: isCurrent ? '当前场景 · 点击重新打开' : '点击打开 →' }),
      );
      els.sceneList.append(card);
    }
  }

  async function openSceneModal() {
    if (!els.sceneModal) return;
    closeMenus();
    els.sceneModal.hidden = false;
    document.body.classList.add('modal-open');
    sceneModalError('');
    if (!els.sceneList) return;
    if (!state.scenesCache) els.sceneList.replaceChildren(el('p', { class: 'scene-modal-loading', text: '正在读取 /api/scenes…' }));
    try {
      const data = await api('GET', '/api/scenes');
      state.scenesCache = Array.isArray(data?.scenes) ? data.scenes : [];
      renderSceneList(state.scenesCache);
    } catch (error) {
      sceneModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      els.sceneList.replaceChildren(el('p', { class: 'scene-modal-loading', text: '无法读取内置场景列表。' }));
    }
  }

  function closeSceneModal() {
    if (!els.sceneModal || state.sceneOpening) return;
    els.sceneModal.hidden = true;
    document.body.classList.remove('modal-open');
  }

  async function openBuiltinScene(path, button) {
    if (state.sceneOpening) return;
    state.sceneOpening = path;
    sceneModalError('');
    const cards = Array.from(els.sceneList?.querySelectorAll('.scene-card') ?? []);
    for (const card of cards) card.disabled = true;
    const stateNode = button?.querySelector?.('.scene-card-state');
    if (button) button.classList.add('is-opening');
    if (stateNode) stateNode.textContent = '正在打开并渲染初始 before/after…（数秒）';
    try {
      await api('POST', '/api/open-scene', { path });
      // A new scene is a new Studio session; reload to reset all client state,
      // history UI, runtime frames and badges from the server's new state.
      window.location.reload();
    } catch (error) {
      state.sceneOpening = null;
      for (const card of cards) card.disabled = false;
      if (button) button.classList.remove('is-opening');
      if (stateNode) stateNode.textContent = '点击打开 →';
      sceneModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
    }
  }

  function bindSceneModal() {
    els.toolbarSceneBtn?.addEventListener('click', () => void openSceneModal());
    els.sceneModalClose?.addEventListener('click', closeSceneModal);
    els.sceneModal?.addEventListener('click', (event) => {
      if (event.target === els.sceneModal) closeSceneModal();
    });
    window.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && els.sceneModal && !els.sceneModal.hidden) {
        event.preventDefault();
        closeSceneModal();
      }
      if ((event.ctrlKey || event.metaKey) && String(event.key || '').toLowerCase() === 'o') {
        event.preventDefault();
        if (els.sceneModal?.hidden !== false) void openSceneModal();
      }
    });
  }

  // ── P2-16 workspace / projects modal ──────────────────────────────────────

  function projectModalError(message) {
    if (!els.projectModalError) return;
    els.projectModalError.hidden = !message;
    els.projectModalError.textContent = message || '';
  }

  function projectSaveStatus(message) {
    if (els.projectSaveStatus) els.projectSaveStatus.textContent = message || '';
  }

  function renderProjectList(projects) {
    if (!els.projectList) return;
    els.projectList.replaceChildren();
    if (!Array.isArray(projects) || projects.length === 0) {
      els.projectList.append(el('p', {
        class: 'project-list-empty',
        text: '还没有保存的项目。在上方输入项目名并点击「另存为项目」，场景会写入 projects/<name>.json。',
      }));
      return;
    }
    const currentId = String(state.server?.scene_summary?.id ?? '');
    for (const item of projects) {
      const isCurrent = currentId === item.path || currentId === `projects/${item.file}`;
      const card = el(
        'button',
        {
          type: 'button',
          class: `scene-card project-card${isCurrent ? ' is-current' : ''}`,
          'data-project-name': item.name,
          'data-project-path': item.path,
          title: `打开项目 ${item.name}（新会话，revision 0）`,
          onclick: (event) => void openSavedProject(item.name, event.currentTarget),
        },
        item.thumbnail
          ? el('img', {
            class: 'project-thumb', alt: `${item.name} 缩略图`, loading: 'lazy', decoding: 'async',
            src: `${item.thumbnail}&v=${Number(item.modified_unix ?? 0)}`,
          })
          : el('span', { class: 'project-thumb project-thumb-empty mono', text: '无缩略图' }),
        el(
          'div',
          { class: 'scene-card-top' },
          el('span', { class: 'scene-card-badge mono', text: 'PROJECT' }),
          isCurrent ? el('span', { class: 'scene-card-badge mono is-flagship', text: 'CURRENT' }) : null,
        ),
        el('strong', { class: 'scene-card-title', text: item.name }),
        el('span', { class: 'scene-card-desc', text: `${item.title} · projects/${item.file}` }),
        el(
          'span',
          { class: 'scene-card-meta mono' },
          `${item.entities} entities · ${item.materials} materials · ${(Number(item.bytes || 0) / 1024).toFixed(1)} KB`,
        ),
        el('span', { class: 'scene-card-state mono', text: isCurrent ? '当前项目 · 点击重新打开' : '打开项目（新会话，revision 0）→' }),
      );
      const armed = state.projectDeleteArmed === item.name;
      const actions = el(
        'div',
        { class: 'project-actions' },
        el('button', {
          type: 'button', class: 'btn btn-xs btn-ghost', 'data-project-action': 'rename', 'data-project-name': item.name,
          title: `重命名 ${item.name}`,
          onclick: () => startProjectRename(item.name),
        }, '重命名'),
        el('button', {
          type: 'button', class: `btn btn-xs ${armed ? 'btn-danger' : 'btn-ghost'}`, 'data-project-action': 'delete', 'data-project-name': item.name,
          disabled: isCurrent,
          title: isCurrent ? '当前打开的项目不能删除（先打开其他场景/项目）' : `删除 ${item.name}（两步确认）`,
          onclick: () => requestDeleteProject(item.name),
        }, armed ? '确认删除' : '删除'),
      );
      els.projectList.append(el('div', { class: `project-item${isCurrent ? ' is-current' : ''}` }, card, actions));
    }
  }

  async function refreshProjectList() {
    if (!els.projectList) return;
    try {
      const [data, trash] = await Promise.all([
        api('GET', '/api/projects'),
        api('GET', '/api/trash-projects').catch(() => ({ projects: [] })),
      ]);
      state.projectsCache = Array.isArray(data?.projects) ? data.projects : [];
      state.trashCache = Array.isArray(trash?.projects) ? trash.projects : [];
      renderProjectList(state.projectsCache);
      renderTrashList(state.trashCache);
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      els.projectList.replaceChildren(el('p', { class: 'scene-modal-loading', text: '无法读取项目列表。' }));
    }
  }

  function renderTrashList(items) {
    if (!els.trashList) return;
    const hasItems = Array.isArray(items) && items.length > 0;
    if (els.trashEmptyBtn) {
      els.trashEmptyBtn.disabled = !hasItems;
      els.trashEmptyBtn.textContent = state.trashEmptyArmed ? '确认清空回收站' : '清空回收站';
      els.trashEmptyBtn.classList.toggle('btn-danger', state.trashEmptyArmed);
      els.trashEmptyBtn.classList.toggle('btn-danger-ghost', !state.trashEmptyArmed);
      els.trashEmptyBtn.title = state.trashEmptyArmed
        ? '再次点击：永久删除回收站内全部项目（不可恢复）'
        : '永久删除回收站内全部项目（两步确认，不可恢复）';
    }
    els.trashList.replaceChildren();
    if (!hasItems) {
      els.trashList.append(el('p', {
        class: 'project-list-empty', id: 'trash-empty',
        text: '回收站为空。删除的项目会先来这里（当前项目除外），可恢复到 projects/<name>.json。',
      }));
      return;
    }
    for (const item of items) {
      const armed = state.trashPurgeArmed === item.name;
      els.trashList.append(el(
        'div',
        { class: 'project-trash-item', 'data-trash-name': item.name, title: `${item.path} · 删除于 ${item.deleted_unix ?? '?'}` },
        el(
          'div',
          { class: 'project-trash-info' },
          el('strong', { text: item.name }),
          el('span', { class: 'mono', text: `${item.entities ?? '?'} entities · ${item.materials ?? '?'} materials · ${(Number(item.bytes || 0) / 1024).toFixed(1)} KB · ${item.title ?? ''}` }),
        ),
        el('button', {
          type: 'button', class: 'btn btn-xs btn-primary trash-restore', 'data-project-action': 'restore', 'data-project-name': item.name,
          title: `恢复 ${item.name} → projects/${item.name}.json（不覆盖现有同名项目）`,
          onclick: () => void restoreTrashedProject(item.name),
        }, '恢复'),
        el('button', {
          type: 'button', class: `btn btn-xs ${armed ? 'btn-danger' : 'btn-danger-ghost'} trash-purge`, 'data-project-action': 'purge', 'data-project-name': item.name,
          title: armed ? '再次点击：永久删除，不可恢复' : '永久删除回收站项目（两步确认，不可恢复）',
          onclick: () => requestPurgeTrashedProject(item.name),
        }, armed ? '确认彻底删除' : '彻底删除'),
      ));
    }
  }

  function requestPurgeTrashedProject(name) {
    if (!name) return;
    if (state.trashPurgeArmed !== name) {
      state.trashPurgeArmed = name;
      state.trashEmptyArmed = false;
      projectModalError('');
      projectSaveStatus(`再次点击「确认彻底删除」以永久删除回收站项目 ${name}（4 秒内有效，不可恢复）`);
      renderTrashList(state.trashCache ?? []);
      setTimeout(() => {
        if (state.trashPurgeArmed === name) {
          state.trashPurgeArmed = null;
          if (els.projectModal && !els.projectModal.hidden) renderTrashList(state.trashCache ?? []);
        }
      }, 4000);
      return;
    }
    state.trashPurgeArmed = null;
    void purgeTrashedProject(name);
  }

  async function purgeTrashedProject(name) {
    projectModalError('');
    try {
      const payload = await api('POST', '/api/purge-project', { name });
      projectSaveStatus(`已彻底删除回收站项目 ${name}（${payload?.trashPath ?? `projects/.trash/${name}.json`}，不可恢复）`);
      appendSystem('success', `已彻底删除回收站项目 ${name}（不可恢复；不影响当前会话）`);
      await refreshProjectList();
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      await refreshProjectList();
    }
  }

  function requestEmptyTrash() {
    const count = Array.isArray(state.trashCache) ? state.trashCache.length : 0;
    if (count === 0) return;
    if (!state.trashEmptyArmed) {
      state.trashEmptyArmed = true;
      state.trashPurgeArmed = null;
      projectModalError('');
      projectSaveStatus(`再次点击「确认清空回收站」以永久删除 ${count} 个项目（4 秒内有效，不可恢复）`);
      renderTrashList(state.trashCache ?? []);
      setTimeout(() => {
        if (state.trashEmptyArmed) {
          state.trashEmptyArmed = false;
          if (els.projectModal && !els.projectModal.hidden) renderTrashList(state.trashCache ?? []);
        }
      }, 4000);
      return;
    }
    state.trashEmptyArmed = false;
    void emptyTrashNow();
  }

  async function emptyTrashNow() {
    projectModalError('');
    try {
      const payload = await api('POST', '/api/empty-trash', {});
      const removed = Array.isArray(payload?.removed) ? payload.removed : [];
      projectSaveStatus(`已清空回收站（${removed.length} 个项目：${removed.join(', ') || '—'}；不可恢复）`);
      appendSystem('success', `已清空回收站：永久删除 ${removed.length} 个项目（${removed.join(', ') || '—'}；不可恢复）`);
      await refreshProjectList();
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      await refreshProjectList();
    }
  }

  async function restoreTrashedProject(name) {
    if (!name || state.busy) return;
    projectModalError('');
    try {
      const payload = await api('POST', '/api/restore-project', { name });
      projectSaveStatus(`已从回收站恢复 ${name} · ${payload?.path ?? `projects/${name}.json`}`);
      appendSystem('success', `已从回收站恢复项目 ${name} → ${payload?.path ?? `projects/${name}.json`}`);
      await refreshProjectList();
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      await refreshProjectList();
    }
  }

  async function createBlankProject() {
    if (state.sceneOpening) return;
    const raw = String(els.projectNameInput?.value ?? '').trim();
    if (!raw) {
      projectModalError('请输入新项目名（1–48 字符），再点击「＋ 新建空白项目」。');
      els.projectNameInput?.focus();
      return;
    }
    projectModalError('');
    projectSaveStatus('');
    try {
      const payload = await api('POST', '/api/new-project', { name: raw });
      appendSystem('success', `已新建空白项目 ${payload?.path ?? `projects/${raw}.json`}（camera + sun + ground，revision 0）；正在打开…`);
      await openSavedProject(String(payload?.name ?? raw));
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
    }
  }

  async function openProjectModal() {
    if (!els.projectModal || state.sceneOpening) return;
    closeMenus();
    if (els.sceneModal && !els.sceneModal.hidden) els.sceneModal.hidden = true;
    els.projectModal.hidden = false;
    document.body.classList.add('modal-open');
    projectModalError('');
    projectSaveStatus('');
    state.projectDeleteArmed = null;
    state.trashPurgeArmed = null;
    state.trashEmptyArmed = false;
    syncAutoSaveToggle();
    closeProjectRename();
    if (!state.projectsCache) {
      els.projectList?.replaceChildren(el('p', { class: 'scene-modal-loading', text: '正在读取 /api/projects…' }));
    } else {
      renderProjectList(state.projectsCache);
    }
    if (!state.trashCache) {
      els.trashList?.replaceChildren(el('p', { class: 'scene-modal-loading', text: '正在读取回收站…' }));
    } else {
      renderTrashList(state.trashCache);
    }
    await refreshProjectList();
    els.projectNameInput?.focus();
  }

  function closeProjectModal() {
    if (!els.projectModal || state.sceneOpening) return;
    els.projectModal.hidden = true;
    document.body.classList.remove('modal-open');
    projectModalError('');
  }

  async function saveCurrentProject() {
    if (state.sceneOpening) return;
    if (state.busy) {
      projectModalError('正在处理上一个请求，请稍候再另存为项目。');
      return;
    }
    const raw = String(els.projectNameInput?.value ?? '').trim();
    if (!raw) {
      projectModalError('请输入项目名（1–48 字符）。');
      els.projectNameInput?.focus();
      return;
    }
    projectModalError('');
    projectSaveStatus('正在另存为项目…');
    if (els.projectSaveBtn) els.projectSaveBtn.disabled = true;
    try {
      const payload = await api('POST', '/api/save-project', { name: raw });
      const savedName = String(payload?.name ?? raw);
      if (currentProjectName() === savedName) {
        state.projectSavedRevision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
      }
      projectSaveStatus(`已保存 ${payload?.path ?? `projects/${savedName}.json`} · ${payload?.bytes ?? '?'} B · 当前 revision/历史未变`);
      if (els.projectNameInput) els.projectNameInput.value = savedName;
      appendSystem('success', `已另存为项目 ${payload?.path ?? savedName}：${payload?.entities ?? '?'} 实体 / ${payload?.materials ?? '?'} 材质；当前场景 revision 未变 · 可在「项目…」中打开。`);
      await refreshProjectList();
      renderEditorChrome();
    } catch (error) {
      projectSaveStatus('');
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
    } finally {
      if (els.projectSaveBtn) els.projectSaveBtn.disabled = false;
    }
  }

  function currentProjectName() {
    const id = String(state.server?.scene_summary?.id ?? '');
    const match = /^projects\/(.+)\.json$/.exec(id);
    return match ? match[1] : null;
  }

  function isProjectDirty() {
    if (!currentProjectName() || state.projectSavedRevision === null) return false;
    const revision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    return revision !== Number(state.projectSavedRevision);
  }

  function loadAutoSavePref() {
    try {
      state.autoSaveProject = window.localStorage?.getItem(AUTOSAVE_STORAGE_KEY) === '1';
    } catch {
      state.autoSaveProject = false;
    }
    syncAutoSaveToggle();
  }

  function syncAutoSaveToggle() {
    if (!els.projectAutosaveToggle) return;
    els.projectAutosaveToggle.checked = Boolean(state.autoSaveProject);
  }

  function setAutoSaveProject(enabled) {
    state.autoSaveProject = Boolean(enabled);
    try {
      window.localStorage?.setItem(AUTOSAVE_STORAGE_KEY, state.autoSaveProject ? '1' : '0');
    } catch {}
    syncAutoSaveToggle();
    projectSaveStatus(state.autoSaveProject
      ? '已开启自动保存：apply / undo / redo 后约 300 ms 写入当前项目（若当前是内置场景，需先另存为项目）'
      : '已关闭自动保存：仍可用 Ctrl+S 手动保存当前项目');
    if (state.autoSaveProject) maybeScheduleAutoSave();
  }

  function maybeScheduleAutoSave() {
    if (!state.autoSaveProject || state.busy || state.sceneOpening) return;
    if (!currentProjectName() || !isProjectDirty()) return;
    if (state.autoSaveTimer !== null || state.autoSaveInFlight) return;
    state.autoSaveTimer = setTimeout(() => {
      state.autoSaveTimer = null;
      void runAutoSave();
    }, 300);
  }

  async function runAutoSave() {
    if (!state.autoSaveProject || state.busy || state.sceneOpening || !isProjectDirty()) return;
    const name = currentProjectName();
    if (!name || state.autoSaveInFlight) return;
    state.autoSaveInFlight = true;
    try {
      const payload = await api('POST', '/api/save-project', { name });
      state.projectSavedRevision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
      appendSystem('success', `自动保存当前项目 ${payload?.path ?? `projects/${name}.json`} · revision ${state.projectSavedRevision}${payload?.bytes !== undefined ? ` · ${payload.bytes} B` : ''} · 已清除未保存标记（自动保存开启）`);
      renderEditorChrome();
    } catch (error) {
      const message = error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error);
      appendSystem('error', `自动保存失败：${message}`);
    } finally {
      state.autoSaveInFlight = false;
      if (state.autoSaveProject && isProjectDirty() && !state.busy) maybeScheduleAutoSave();
    }
  }

  // P2-30 draft/crash recovery: keep a localStorage snapshot of the latest
  // scene revision (authoritative after each renderAll revision change). On
  // load, a differing draft for the same scene is offered via the banner.
  function readDraft() {
    try {
      const draft = JSON.parse(window.localStorage?.getItem(DRAFT_STORAGE_KEY) || 'null');
      if (!draft || draft.version !== 1 || typeof draft.sceneId !== 'string' || typeof draft.revision !== 'number' || !draft.scene || typeof draft.scene !== 'object') return null;
      return draft;
    } catch {
      return null;
    }
  }

  function clearDraftStorage() {
    try { window.localStorage?.removeItem(DRAFT_STORAGE_KEY); } catch {}
  }

  function writeDraftNow() {
    if (!state.draftChecked || state.draftNotice) return false;
    const scene = state.sceneInfo?.scene;
    if (!scene) return false;
    const key = sceneShotKey();
    const revision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    if (state.draftSavedRevision === revision && state.draftSavedSceneId === key) return false;
    try {
      window.localStorage?.setItem(DRAFT_STORAGE_KEY, JSON.stringify({
        version: 1,
        sceneId: key,
        title: state.server?.scene_summary?.title ?? '',
        revision,
        savedAt: new Date().toISOString(),
        scene,
      }));
      state.draftSavedRevision = revision;
      state.draftSavedSceneId = key;
      return true;
    } catch {
      return false;
    }
  }

  function renderDraftBanner() {
    if (!els.draftBanner) return;
    const notice = state.draftNotice;
    els.draftBanner.hidden = !notice;
    if (!notice) return;
    if (els.draftBannerText) {
      els.draftBannerText.textContent = `发现未保存的编辑草稿：${notice.title || '当前场景'} · 草稿 revision ${notice.revision} · 当前 revision ${notice.currentRevision} · 保存于 ${notice.savedAt || '—'}。恢复会用草稿覆盖当前场景（整场景一次 apply，可 undo）；丢弃则保留当前场景。`;
    }
  }

  function checkDraftForRecovery() {
    if (state.draftChecked) return;
    state.draftChecked = true;
    const scene = state.sceneInfo?.scene;
    if (!scene) return;
    const key = sceneShotKey();
    const revision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    state.draftSavedSceneId = key;
    state.draftSavedRevision = revision;
    const draft = readDraft();
    if (!draft) return;
    if (draft.sceneId !== key || JSON.stringify(draft.scene) === JSON.stringify(scene)) {
      clearDraftStorage();
      return;
    }
    state.draftNotice = {
      sceneId: draft.sceneId,
      title: draft.title || state.server?.scene_summary?.title || '',
      revision: draft.revision,
      currentRevision: revision,
      savedAt: draft.savedAt || '',
      scene: draft.scene,
    };
    renderDraftBanner();
    appendSystem('info', `发现未保存草稿：revision ${draft.revision}（当前 revision ${revision}）；可点「恢复草稿」或「丢弃草稿」。`);
  }

  function draftRestoreOps(scene) {
    const ops = [
      { op: 'set', path: 'settings', value: scene.settings ?? {} },
      { op: 'set', path: 'runtime', value: scene.runtime ?? null },
      { op: 'set', path: 'animations', value: scene.animations ?? {} },
      { op: 'set', path: 'telemetry', value: scene.telemetry ?? {} },
      { op: 'set', path: 'bindings', value: scene.bindings ?? {} },
      { op: 'set', path: 'shots', value: scene.shots ?? [] },
      { op: 'set', path: 'entities', value: scene.entities ?? {} },
      { op: 'set', path: 'materials', value: scene.materials ?? {} },
    ];
    return ops;
  }

  async function restoreDraft() {
    const notice = state.draftNotice;
    if (!notice) return;
    if (state.busy) return;
    const draft = readDraft();
    if (!draft || draft.sceneId !== sceneShotKey()) {
      state.draftNotice = null;
      renderDraftBanner();
      appendSystem('error', '恢复草稿失败：草稿不存在或不属于当前场景。');
      return;
    }
    const overlaysDiffer = JSON.stringify(state.sceneInfo?.scene?.overlays ?? {}) !== JSON.stringify(draft.scene.overlays ?? {});
    const ok = await applySceneOps(draftRestoreOps(draft.scene), {
      source: 'edit',
      successMessage: `已恢复未保存草稿：revision ${draft.revision} 的快照已覆盖当前场景（整场景一次 apply，可 undo；apply schema 不含 overlays）`,
      viewAfter: true,
    });
    if (!ok) {
      appendSystem('error', '恢复草稿失败：草稿仍保留，可重试或丢弃。');
      return;
    }
    clearDraftStorage();
    state.draftNotice = null;
    state.draftSavedRevision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    state.draftSavedSceneId = sceneShotKey();
    renderDraftBanner();
    appendSystem('success', `已恢复未保存草稿（草稿 revision ${draft.revision} → 当前 revision ${state.draftSavedRevision}）；草稿已清除，记得保存项目${overlaysDiffer ? '。注意：overlays 不在 apply schema 中，未随草稿恢复' : ''}。`);
    renderAll();
  }

  function discardDraft() {
    if (!state.draftNotice) return;
    const revision = state.draftNotice.revision;
    clearDraftStorage();
    state.draftNotice = null;
    state.draftSavedRevision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    state.draftSavedSceneId = sceneShotKey();
    renderDraftBanner();
    appendSystem('info', `已丢弃未保存草稿（revision ${revision}），保留当前场景。`);
    renderAll();
  }

  async function saveCurrentProjectFile() {
    const name = currentProjectName();
    if (!name) {
      await openProjectModal();
      projectSaveStatus('当前是内置场景：先输入项目名「另存为项目」，之后 Ctrl+S 才会保存到当前项目。');
      return false;
    }
    if (state.busy) {
      projectModalError('正在处理上一个请求，请稍候再保存项目。');
      return false;
    }
    try {
      const payload = await api('POST', '/api/save-project', { name });
      state.projectSavedRevision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
      appendSystem('success', `已保存当前项目 ${payload?.path ?? `projects/${name}.json`}：${payload?.entities ?? '?'} 实体 / ${payload?.materials ?? '?'} 材质 · ${payload?.bytes ?? '?'} B · revision ${state.projectSavedRevision} 已落盘（不改变历史）`);
      renderAll();
      return true;
    } catch (error) {
      const message = error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error);
      appendSystem('error', `保存当前项目失败：${message}`);
      return false;
    }
  }

  function closeProjectRename() {
    state.projectRenameTarget = null;
    if (els.projectRenameForm) els.projectRenameForm.hidden = true;
  }

  function startProjectRename(name) {
    state.projectRenameTarget = name;
    state.projectDeleteArmed = null;
    projectModalError('');
    projectSaveStatus('');
    if (els.projectRenameForm) els.projectRenameForm.hidden = false;
    if (els.projectRenameFrom) els.projectRenameFrom.textContent = name;
    if (els.projectRenameInput) {
      els.projectRenameInput.value = name;
      els.projectRenameInput.focus();
      els.projectRenameInput.select?.();
    }
    if (els.projectNameInput) els.projectNameInput.value = '';
  }

  async function submitProjectRename() {
    const name = state.projectRenameTarget;
    if (!name) return;
    const oldShotKey = sceneShotKey();
    const newName = String(els.projectRenameInput?.value ?? '').trim();
    if (!newName) {
      projectModalError('请输入新项目名（1–48 字符）。');
      els.projectRenameInput?.focus();
      return;
    }
    projectModalError('');
    try {
      const payload = await api('POST', '/api/rename-project', { name, newName });
      closeProjectRename();
      state.projectDeleteArmed = null;
      if (payload?.current) {
        await refreshStateQuiet();
        migrateSceneShots(oldShotKey, sceneShotKey());
        migrateSceneLocks(oldShotKey, sceneShotKey());
        renderAll();
      }
      projectSaveStatus(`已重命名 ${name} → ${payload?.newName ?? newName} · ${payload?.path ?? `projects/${newName}.json`}${payload?.current ? ' · 当前项目标题/路径已更新（revision/历史不变）' : ''}`);
      appendSystem('success', `已重命名项目：${name} → ${payload?.newName ?? newName}${payload?.current ? '（当前项目，标题/路径已更新）' : ''}`);
      await refreshProjectList();
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
    }
  }

  function requestDeleteProject(name) {
    if (!name) return;
    if (state.projectDeleteArmed !== name) {
      state.projectDeleteArmed = name;
      projectModalError('');
      projectSaveStatus(`再次点击「确认删除」以删除项目 ${name}（4 秒内有效；当前项目不可删除）`);
      renderProjectList(state.projectsCache ?? []);
      setTimeout(() => {
        if (state.projectDeleteArmed === name) {
          state.projectDeleteArmed = null;
          if (els.projectModal && !els.projectModal.hidden) renderProjectList(state.projectsCache ?? []);
        }
      }, 4000);
      return;
    }
    state.projectDeleteArmed = null;
    void deleteSavedProject(name);
  }

  async function deleteSavedProject(name) {
    try {
      const payload = await api('POST', '/api/delete-project', { name });
      projectSaveStatus(`已删除项目 ${name} · 已移入回收站 ${payload?.trashPath ?? `projects/.trash/${name}.json`}（可恢复）`);
      appendSystem('success', `已删除项目 ${name} → 回收站（可恢复；不影响当前会话）`);
      await refreshProjectList();
    } catch (error) {
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
      await refreshProjectList();
    }
  }

  async function openSavedProject(name, button) {
    if (state.sceneOpening) return;
    state.sceneOpening = `project:${name}`;
    projectModalError('');
    const cards = Array.from(els.projectList?.querySelectorAll('.project-card') ?? []);
    for (const card of cards) card.disabled = true;
    const stateNode = button?.querySelector?.('.scene-card-state');
    if (button) button.classList.add('is-opening');
    if (stateNode) stateNode.textContent = '正在打开项目并渲染初始 before/after…（数秒）';
    try {
      await api('POST', '/api/open-project', { name });
      // A project is a new Studio session: reload resets client state/history/
      // checkpoints/runtime frames from the server's new state.
      window.location.reload();
    } catch (error) {
      state.sceneOpening = null;
      for (const card of cards) card.disabled = false;
      if (button) button.classList.remove('is-opening');
      if (stateNode) stateNode.textContent = '打开项目（新会话，revision 0）→';
      projectModalError(error instanceof ApiError ? `${error.message}${error.hint ? `（${error.hint}）` : ''}` : String(error?.message || error));
    }
  }

  function bindProjectModal() {
    els.toolbarProjectBtn?.addEventListener('click', () => void openProjectModal());
    els.projectModalClose?.addEventListener('click', closeProjectModal);
    els.projectModal?.addEventListener('click', (event) => {
      if (event.target === els.projectModal) closeProjectModal();
    });
    els.projectSaveForm?.addEventListener('submit', (event) => {
      event.preventDefault();
      void saveCurrentProject();
    });
    els.projectNewBtn?.addEventListener('click', () => void createBlankProject());
    els.trashEmptyBtn?.addEventListener('click', requestEmptyTrash);
    els.projectAutosaveToggle?.addEventListener('change', (event) => setAutoSaveProject(Boolean(event.currentTarget.checked)));
    els.draftRestoreBtn?.addEventListener('click', () => void restoreDraft());
    els.draftDiscardBtn?.addEventListener('click', discardDraft);
    // Drafts are written synchronously on every revision change in renderAll;
    // no beforeunload/pagehide listener (avoids blocking reload dialogs in
    // browsers that treat any unload listener as a prompt candidate).
    els.projectNameInput?.addEventListener('input', () => {
      projectSaveStatus('');
      projectModalError('');
    });
    els.projectRenameForm?.addEventListener('submit', (event) => {
      event.preventDefault();
      void submitProjectRename();
    });
    els.projectRenameCancel?.addEventListener('click', closeProjectRename);
    els.projectRenameInput?.addEventListener('input', () => projectModalError(''));
    window.addEventListener('beforeunload', (event) => {
      if (!isProjectDirty()) return;
      event.preventDefault();
      event.returnValue = '';
    });
    window.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && els.projectModal && !els.projectModal.hidden) {
        event.preventDefault();
        closeProjectModal();
      }
    });
  }

  // ── P2-17 editor preferences (localStorage; keymap + snap defaults) ────────

  function defaultKeymap() {
    return { ...DEFAULT_KEYMAP };
  }

  function loadPrefs() {
    let raw = null;
    try {
      raw = JSON.parse(window.localStorage?.getItem(PREFS_STORAGE_KEY) || 'null');
    } catch {
      raw = null;
    }
    if (!isPlainObject(raw)) {
      state.keymap = defaultKeymap();
      return;
    }
    const modes = isPlainObject(raw.snapModes) ? raw.snapModes : {};
    state.gizmoSnapModes = {
      grid: modes.grid !== false,
      angle: modes.angle !== false,
      scale: modes.scale !== false,
      surface: modes.surface === true,
    };
    if (GIZMO_SNAP_GRID_STEPS.includes(Number(raw.grid))) GIZMO_SNAP_M = Number(raw.grid);
    if (GIZMO_SNAP_ANGLE_STEPS.includes(Number(raw.angle))) GIZMO_ANGLE_SNAP_DEG = Number(raw.angle);
    if (GIZMO_SNAP_SCALE_STEPS.includes(Number(raw.scale))) GIZMO_SCALE_SNAP = Number(raw.scale);
    const source = isPlainObject(raw.keymap) ? raw.keymap : {};
    const candidate = {};
    const used = new Set();
    let valid = true;
    for (const { key } of KEYMAP_ACTIONS) {
      // P2-42: old saved prefs may only contain the original 6 actions — fill
      // any missing action from DEFAULT_KEYMAP (still reject invalid/duplicate).
      const raw = source[key];
      const letter = raw === undefined || raw === null || raw === '' ? DEFAULT_KEYMAP[key] : String(raw).toLowerCase();
      if (!/^[a-z]$/.test(letter) || used.has(letter)) {
        valid = false;
        break;
      }
      candidate[key] = letter;
      used.add(letter);
    }
    state.keymap = valid ? candidate : defaultKeymap();
  }

  function savePrefs() {
    try {
      window.localStorage?.setItem(PREFS_STORAGE_KEY, JSON.stringify({
        version: 1,
        snapModes: { ...state.gizmoSnapModes },
        grid: GIZMO_SNAP_M,
        angle: GIZMO_ANGLE_SNAP_DEG,
        scale: GIZMO_SCALE_SNAP,
        keymap: { ...state.keymap },
      }));
      return true;
    } catch {
      return false;
    }
  }

  function keyHint(action) {
    return String(state.keymap?.[action] ?? DEFAULT_KEYMAP[action] ?? '').toUpperCase();
  }

  function prefsError(message) {
    if (!els.prefsError) return;
    els.prefsError.hidden = !message;
    els.prefsError.textContent = message || '';
  }

  function fillPrefsValueSelect(select, steps, value, suffix) {
    if (!select) return;
    select.replaceChildren();
    for (const step of steps) {
      select.append(el('option', { value: String(step), text: `${step}${suffix}` }));
    }
    select.value = String(value);
  }

  function fillPrefsForm() {
    const check = (id, checked) => {
      const node = document.querySelector(id);
      if (node) node.checked = checked;
    };
    check('#prefs-snap-grid', state.gizmoSnapModes?.grid !== false);
    check('#prefs-snap-angle', state.gizmoSnapModes?.angle !== false);
    check('#prefs-snap-scale', state.gizmoSnapModes?.scale !== false);
    check('#prefs-snap-surface', state.gizmoSnapModes?.surface === true);
    fillPrefsValueSelect(document.querySelector('#prefs-snap-grid-value'), GIZMO_SNAP_GRID_STEPS, GIZMO_SNAP_M, ' m');
    fillPrefsValueSelect(document.querySelector('#prefs-snap-angle-value'), GIZMO_SNAP_ANGLE_STEPS, GIZMO_ANGLE_SNAP_DEG, '°');
    fillPrefsValueSelect(document.querySelector('#prefs-snap-scale-value'), GIZMO_SNAP_SCALE_STEPS, GIZMO_SCALE_SNAP, '×');
    if (els.prefsKeymap) {
      els.prefsKeymap.replaceChildren();
      for (const action of KEYMAP_ACTIONS) {
        const select = el('select', { id: `prefs-key-${action.key}`, 'data-prefs-key': action.key, 'aria-label': action.label });
        for (const letter of KEYMAP_ALPHABET) {
          select.append(el('option', { value: letter, text: letter.toUpperCase() }));
        }
        select.value = state.keymap?.[action.key] ?? DEFAULT_KEYMAP[action.key];
        els.prefsKeymap.append(el('label', {}, el('span', { text: action.label }), select));
      }
    }
  }

  function collectPrefsForm() {
    const snapModes = {
      grid: Boolean(document.querySelector('#prefs-snap-grid')?.checked),
      angle: Boolean(document.querySelector('#prefs-snap-angle')?.checked),
      scale: Boolean(document.querySelector('#prefs-snap-scale')?.checked),
      surface: Boolean(document.querySelector('#prefs-snap-surface')?.checked),
    };
    const grid = Number(document.querySelector('#prefs-snap-grid-value')?.value);
    const angle = Number(document.querySelector('#prefs-snap-angle-value')?.value);
    const scale = Number(document.querySelector('#prefs-snap-scale-value')?.value);
    if (!GIZMO_SNAP_GRID_STEPS.includes(grid)) throw new Error('网格步长不在允许值内');
    if (!GIZMO_SNAP_ANGLE_STEPS.includes(angle)) throw new Error('角度步长不在允许值内');
    if (!GIZMO_SNAP_SCALE_STEPS.includes(scale)) throw new Error('缩放步长不在允许值内');
    const keymap = {};
    const used = new Map();
    for (const action of KEYMAP_ACTIONS) {
      const node = document.querySelector(`#prefs-key-${action.key}`);
      const letter = String(node?.value ?? '').toLowerCase();
      if (!/^[a-z]$/.test(letter)) throw new Error(`「${action.label}」的快捷键必须是单个字母 a–z`);
      if (used.has(letter)) throw new Error(`快捷键不能重复：「${action.label}」与「${used.get(letter)}」都用了 ${letter.toUpperCase()}`);
      keymap[action.key] = letter;
      used.set(letter, action.label);
    }
    return { snapModes, grid, angle, scale, keymap };
  }

  async function openPrefsModal() {
    if (!els.prefsModal || state.sceneOpening) return;
    closeMenus();
    if (els.sceneModal && !els.sceneModal.hidden) els.sceneModal.hidden = true;
    if (els.projectModal && !els.projectModal.hidden) els.projectModal.hidden = true;
    prefsError('');
    fillPrefsForm();
    els.prefsModal.hidden = false;
    document.body.classList.add('modal-open');
  }

  function closePrefsModal() {
    if (!els.prefsModal || state.sceneOpening) return;
    els.prefsModal.hidden = true;
    prefsError('');
    if (els.sceneModal?.hidden !== false && els.projectModal?.hidden !== false) {
      document.body.classList.remove('modal-open');
    }
  }

  function resetPrefsForm() {
    for (const [id, checked] of [['#prefs-snap-grid', true], ['#prefs-snap-angle', true], ['#prefs-snap-scale', true], ['#prefs-snap-surface', false]]) {
      const node = document.querySelector(id);
      if (node) node.checked = checked;
    }
    const setValue = (id, value) => { const node = document.querySelector(id); if (node) node.value = String(value); };
    setValue('#prefs-snap-grid-value', 0.1);
    setValue('#prefs-snap-angle-value', 10);
    setValue('#prefs-snap-scale-value', 0.25);
    for (const action of KEYMAP_ACTIONS) {
      const node = document.querySelector(`#prefs-key-${action.key}`);
      if (node) node.value = DEFAULT_KEYMAP[action.key];
    }
    prefsError('');
  }

  function savePrefsFromForm() {
    let prefs;
    try {
      prefs = collectPrefsForm();
    } catch (error) {
      prefsError(String(error?.message || error));
      return;
    }
    state.gizmoSnapModes = { ...prefs.snapModes };
    GIZMO_SNAP_M = prefs.grid;
    GIZMO_ANGLE_SNAP_DEG = prefs.angle;
    GIZMO_SCALE_SNAP = prefs.scale;
    state.keymap = { ...prefs.keymap };
    syncStartCardShortcuts();
    const persisted = savePrefs();
    closePrefsModal();
    syncGizmoToolbar();
    updateViewportInteraction();
    appendSystem(
      'success',
      `已保存编辑器偏好：GRID ${GIZMO_SNAP_M}m · ANGLE ${GIZMO_ANGLE_SNAP_DEG}° · SCALE ${GIZMO_SCALE_SNAP}× · SURFACE ${prefs.snapModes.surface ? 'ON' : 'OFF'} · 快捷键 ${keyHint('move')}/${keyHint('rotate')}/${keyHint('scale')}/${keyHint('select')} · ${persisted ? '已写入 localStorage（不写场景）' : '⚠ localStorage 写入失败（仅本次会话）'}`,
    );
  }

  function bindPrefsModal() {
    els.prefsModalClose?.addEventListener('click', closePrefsModal);
    els.prefsModal?.addEventListener('click', (event) => {
      if (event.target === els.prefsModal) closePrefsModal();
    });
    els.prefsForm?.addEventListener('submit', (event) => {
      event.preventDefault();
      savePrefsFromForm();
    });
    els.prefsResetBtn?.addEventListener('click', resetPrefsForm);
    els.prefsCancelBtn?.addEventListener('click', closePrefsModal);
    window.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && els.prefsModal && !els.prefsModal.hidden) {
        event.preventDefault();
        closePrefsModal();
      }
      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key === ',') {
        event.preventDefault();
        if (els.prefsModal?.hidden !== false) void openPrefsModal();
      }
    });
  }

  // ── P2-18 Sequencer-lite: animation clips, tracks, keyframe editing ────────

  function sequencerFps() {
    const raw = Number(state.runtime?.fps ?? sceneData()?.runtime?.fps ?? 12);
    return Number.isFinite(raw) && raw > 0 ? Math.min(Math.max(raw, 1), 30) : 12;
  }

  function sequencerTime() {
    const frame = Math.max(0, Math.round(Number(state.runtimeFrame ?? 0)));
    return frame / sequencerFps();
  }

  function sequencerContext() {
    const scene = sceneData();
    const animations = isPlainObject(scene?.animations) ? scene.animations : {};
    const ids = Object.keys(animations);
    if (ids.length === 0) return null;
    if (!state.sequencer.clipId || !animations[state.sequencer.clipId]) {
      state.sequencer.clipId = ids[0];
    }
    const clipId = state.sequencer.clipId;
    const clip = animations[clipId];
    const tracks = Array.isArray(clip?.tracks) ? clip.tracks : [];
    if (tracks.length === 0) {
      state.sequencer.trackIndex = null;
      state.sequencer.keyIndex = null;
      return { clipId, clip, tracks, track: null, trackIndex: null, keyIndex: null };
    }
    if (!Number.isInteger(state.sequencer.trackIndex) || state.sequencer.trackIndex < 0 || state.sequencer.trackIndex >= tracks.length) {
      state.sequencer.trackIndex = 0;
    }
    const trackIndex = state.sequencer.trackIndex;
    const track = tracks[trackIndex];
    const keys = Array.isArray(track?.keys) ? track.keys : [];
    if (state.sequencer.keyIndex !== null && (!Number.isInteger(state.sequencer.keyIndex) || state.sequencer.keyIndex < 0 || state.sequencer.keyIndex >= keys.length)) {
      state.sequencer.keyIndex = null;
    }
    return { clipId, clip, tracks, track, trackIndex, keyIndex: state.sequencer.keyIndex };
  }

  function sequencerError(message) {
    const node = els.sequencerBody?.querySelector('#sequencer-error');
    if (!node) return;
    node.hidden = !message;
    node.textContent = message || '';
  }

  function syncSequencerPlayhead() {
    if (!els.sequencerBody) return;
    const ctx = sequencerContext();
    if (!ctx) return;
    const duration = Math.max(Number(ctx.clip?.duration_s ?? 0), 0.001);
    const pct = Math.min(1, Math.max(0, sequencerTime() / duration)) * 100;
    for (const node of els.sequencerBody.querySelectorAll('[data-sequencer-playhead]')) {
      node.style.left = `${pct}%`;
    }
    const readout = els.sequencerBody.querySelector('#sequencer-time-readout');
    if (readout) {
      const frames = state.runtime?.frames?.length ?? state.runtime?.frame_count ?? 0;
      readout.textContent = `播放头 ${sequencerTime().toFixed(2)} s · 帧 ${Math.max(0, Math.round(Number(state.runtimeFrame ?? 0)))}/${Math.max(0, Number(frames) - 1)}`;
    }
    syncAnimatorPlayhead();
  }

  function sequencerAuthoredValue(track) {
    const entity = sceneData()?.entities?.[track?.target];
    if (!entity) return null;
    const tf = entity.transform ?? {};
    const raw = track.property === 'transform.rotation_euler_deg'
      ? tf.rotation_euler_deg
      : track.property === 'transform.scale'
        ? tf.scale
        : tf.translation;
    if (!Array.isArray(raw) || raw.length < 3) return null;
    const value = raw.slice(0, 3).map(Number);
    return value.every((item) => Number.isFinite(item)) ? value : null;
  }

  async function sequencerCommitKeys(newKeys, nextKeyIndex, message) {
    const ctx = sequencerContext();
    const scene = sceneData();
    if (!ctx || !scene || !Number.isInteger(ctx.trackIndex)) return false;
    const animations = deepClone(scene.animations ?? {});
    const track = animations?.[ctx.clipId]?.tracks?.[ctx.trackIndex];
    if (!track) return false;
    const previousIndex = state.sequencer.keyIndex;
    track.keys = newKeys;
    state.sequencer.keyIndex = nextKeyIndex;
    const ok = await applySceneOps(
      [{ op: 'set', path: 'animations', value: animations }],
      { source: 'edit', successMessage: message },
    );
    if (!ok) {
      state.sequencer.keyIndex = previousIndex;
      renderSequencer();
    }
    return ok;
  }

  async function seekSequencerTo(time) {
    const ctx = sequencerContext();
    if (!ctx) return;
    const duration = Math.max(Number(ctx.clip?.duration_s ?? 0), 0.001);
    const clamped = Math.min(Math.max(Number(time) || 0, 0), duration);
    const usable = runtimeUsable();
    const fps = sequencerFps();
    if (usable) {
      stopRuntimePlayback();
      const frame = Math.min(Math.max(Math.round(clamped * fps), 0), usable.frames.length - 1);
      state.runtimeView = true;
      state.runtimeFrame = frame;
      state.imageFailed = false;
      state.runtimeError = null;
      renderViewport();
      syncSequencerPlayhead();
      return;
    }
    if (!runtimeAvailable()) return;
    await requestRuntimePreview('scrub', Math.max(0, Math.round(clamped * fps)));
  }

  async function seekAnimatorTo(time) {
    await seekSequencerTo(time);
    if (state.drawerTab === 'animator') syncAnimatorPlayhead();
  }

  // ── P2-20 camera shot bookmarks (localStorage, per scene) ───────────────────

  function sceneShotKey() {
    return String(state.server?.scene_summary?.id ?? state.server?.scene_summary?.title ?? 'scene');
  }

  function loadShotsStore() {
    try {
      const raw = JSON.parse(window.localStorage?.getItem(SHOTS_STORAGE_KEY) || 'null');
      if (isPlainObject(raw) && isPlainObject(raw.scenes)) {
        return { version: 1, scenes: raw.scenes };
      }
    } catch {}
    return { version: 1, scenes: {} };
  }

  function saveShotsStore(store) {
    try {
      window.localStorage?.setItem(SHOTS_STORAGE_KEY, JSON.stringify(store));
      return true;
    } catch {
      return false;
    }
  }

  function isValidCameraShot(shot) {
    if (!isPlainObject(shot)) return false;
    const vector = (value) => Array.isArray(value) && value.length === 3 && value.every((item) => Number.isFinite(Number(item)));
    return typeof shot.id === 'string' && shot.id.length > 0
      && typeof shot.name === 'string' && shot.name.length > 0
      && typeof shot.cameraId === 'string' && shot.cameraId.length > 0
      && vector(shot.translation) && vector(shot.rotation);
  }

  function shotDuration(shot) {
    const raw = Number(shot?.duration_s);
    if (!Number.isFinite(raw)) return CAMERA_SHOT_DEFAULT_DURATION;
    return Math.min(CAMERA_SHOT_MAX_DURATION, Math.max(CAMERA_SHOT_MIN_DURATION, Math.round(raw * 10) / 10));
  }

  // P2-48: per-shot crossfade override (`fade_s`, 0..2 s). null = follow the
  // global #shot-fade preference; 0 = hard cut for the transition into this
  // shot. Only scene-valid values are forwarded to the scene payload.
  function shotFadeOverride(shot) {
    if (shot?.fade_s === undefined || shot?.fade_s === null || shot?.fade_s === '') return null;
    const raw = Number(shot.fade_s);
    if (!Number.isFinite(raw) || raw < 0 || raw > 2) return null;
    return Math.round(raw * 100) / 100;
  }

  function loadSceneShots() {
    const store = loadShotsStore();
    const list = store.scenes[sceneShotKey()];
    return Array.isArray(list) ? list.filter(isValidCameraShot) : [];
  }

  function saveSceneShots(shots) {
    const store = loadShotsStore();
    if (Array.isArray(shots) && shots.length > 0) store.scenes[sceneShotKey()] = shots;
    else delete store.scenes[sceneShotKey()];
    return saveShotsStore(store);
  }

  // P2-51: local shot-library undo/redo (in-memory, per scene key, max 50).
  // Only local library edits go on this stack; scene applies (写入场景 /
  // auto-sync / 跳转镜头) use the server SceneStore undo stack instead.
  function ensureShotHistoryKey() {
    const key = sceneShotKey();
    if (state.shotHistoryKey === key) return;
    state.shotHistoryKey = key;
    state.shotUndo = [];
    state.shotRedo = [];
  }

  function recordShotHistory(previous, label) {
    ensureShotHistoryKey();
    if (!Array.isArray(previous)) return;
    state.shotUndo.push({ shots: previous, label });
    while (state.shotUndo.length > SHOT_HISTORY_LIMIT) state.shotUndo.shift();
    state.shotRedo = [];
  }

  function undoShotLibrary() {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再撤销镜头库。');
      return;
    }
    ensureShotHistoryKey();
    if (state.shotUndo.length === 0) return;
    const entry = state.shotUndo.pop();
    const current = deepClone(loadSceneShots());
    state.shotRedo.push({ shots: current, label: entry.label });
    while (state.shotRedo.length > SHOT_HISTORY_LIMIT) state.shotRedo.shift();
    if (!saveSceneShots(entry.shots)) {
      state.shotUndo.push(entry);
      state.shotRedo.pop();
      shotError('无法写入 localStorage（撤销镜头库失败）。');
      return;
    }
    state.shotRenameId = null;
    shotError('');
    appendSystem('info', `已撤销镜头库操作「${entry.label}」：恢复 ${entry.shots.length} 个镜头（仅本机；可重做）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function redoShotLibrary() {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再重做镜头库。');
      return;
    }
    ensureShotHistoryKey();
    if (state.shotRedo.length === 0) return;
    const entry = state.shotRedo.pop();
    const current = deepClone(loadSceneShots());
    state.shotUndo.push({ shots: current, label: entry.label });
    while (state.shotUndo.length > SHOT_HISTORY_LIMIT) state.shotUndo.shift();
    if (!saveSceneShots(entry.shots)) {
      state.shotRedo.push(entry);
      state.shotUndo.pop();
      shotError('无法写入 localStorage（重做镜头库失败）。');
      return;
    }
    state.shotRenameId = null;
    shotError('');
    appendSystem('info', `已重做镜头库操作「${entry.label}」：${entry.shots.length} 个镜头`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function sceneStoredShots() {
    const raw = sceneData()?.shots;
    if (!Array.isArray(raw)) return [];
    return raw.map((shot) => {
      const mapped = {
        id: shot?.id,
        name: shot?.name,
        cameraId: shot?.camera_id,
        translation: shot?.translation,
        rotation: shot?.rotation_euler_deg,
        duration_s: shot?.duration_s ?? CAMERA_SHOT_DEFAULT_DURATION,
        createdAt: '',
      };
      if (shot?.fade_s !== undefined && shot?.fade_s !== null) mapped.fade_s = Number(shot.fade_s);
      return mapped;
    }).filter(isValidCameraShot);
  }

  function localShotsPayload(shots) {
    return shots.map((shot) => {
      const payload = {
        id: shot.id,
        name: shot.name,
        camera_id: shot.cameraId,
        translation: shot.translation.slice(0, 3).map(Number),
        rotation_euler_deg: shot.rotation.slice(0, 3).map(Number),
        duration_s: shotDuration(shot),
      };
      const fade = shotFadeOverride(shot);
      if (fade !== null) payload.fade_s = fade;
      return payload;
    });
  }

  function shotsMatchScene(shots = loadSceneShots()) {
    return JSON.stringify(localShotsPayload(shots)) === JSON.stringify(localShotsPayload(sceneStoredShots()));
  }

  function shotDirtyCount(shots = loadSceneShots()) {
    const local = localShotsPayload(shots);
    const stored = localShotsPayload(sceneStoredShots());
    let diff = Math.abs(local.length - stored.length);
    const shared = Math.min(local.length, stored.length);
    for (let index = 0; index < shared; index += 1) {
      if (JSON.stringify(local[index]) !== JSON.stringify(stored[index])) diff += 1;
    }
    return diff;
  }

  function loadShotAutoSyncPref() {
    try {
      state.shotAutoSync = window.localStorage?.getItem(SHOT_AUTOSYNC_STORAGE_KEY) === '1';
    } catch {
      state.shotAutoSync = false;
    }
  }

  function loadShotCrossfadePref() {
    try {
      const stored = window.localStorage?.getItem(SHOT_CROSSFADE_STORAGE_KEY);
      const raw = stored === null || stored === undefined || stored.trim() === '' ? NaN : Number(stored);
      state.shotCrossfade = Number.isFinite(raw) && raw >= 0 && raw <= 2 ? raw : 0.35;
    } catch {
      state.shotCrossfade = 0.35;
    }
  }

  function saveShotCrossfadePref() {
    try {
      window.localStorage?.setItem(SHOT_CROSSFADE_STORAGE_KEY, String(state.shotCrossfade));
    } catch {}
  }

  function setShotAutoSync(enabled) {
    state.shotAutoSync = Boolean(enabled);
    try {
      window.localStorage?.setItem(SHOT_AUTOSYNC_STORAGE_KEY, state.shotAutoSync ? '1' : '0');
    } catch {}
    shotError('');
    appendSystem('info', state.shotAutoSync
      ? '已开启镜头自动同步：镜头库变更后约 150 ms 防抖自动写入场景 shots（一次 apply/渲染，可 undo）'
      : '已关闭镜头自动同步：镜头库仍仅写 localStorage，需「写入场景」');
    if (state.shotAutoSync) scheduleShotAutoSync();
    renderSequencer();
  }

  function scheduleShotAutoSync() {
    if (!state.shotAutoSync || state.shotPlayback) return;
    if (state.shotAutoSyncTimer !== null) return;
    state.shotAutoSyncTimer = setTimeout(() => {
      state.shotAutoSyncTimer = null;
      void autoSyncShotsNow();
    }, 150);
  }

  async function autoSyncShotsNow() {
    if (!state.shotAutoSync || state.shotPlayback || !state.connected) return;
    if (state.busy || state.pending) {
      // Another request is in flight; retry shortly without losing the pending sync.
      if (state.shotAutoSyncTimer === null) {
        state.shotAutoSyncTimer = setTimeout(() => {
          state.shotAutoSyncTimer = null;
          void autoSyncShotsNow();
        }, 250);
      }
      return;
    }
    if (shotsMatchScene()) return;
    await writeShotsToScene({ auto: true });
  }

  async function writeShotsToScene(options = {}) {
    const auto = options?.auto === true;
    if (state.busy || state.shotPlayback) return;
    const shots = loadSceneShots();
    if (shots.length === 0 && !auto) {
      shotError('本机镜头库为空，无法写入场景。');
      return;
    }
    const payload = localShotsPayload(shots);
    shotError('');
    const ok = await applySceneOps(
      [{ op: 'set', path: 'shots', value: payload }],
      {
        source: 'edit',
        successMessage: auto
          ? `已自动同步 ${payload.length} 个镜头到场景 shots（自动同步开启；apply 可 undo）`
          : `已写入 ${payload.length} 个镜头到场景 shots（随保存项目 / Ctrl+S 落盘；apply 可 undo）`,
      },
    );
    if (!ok) {
      shotError(auto ? '自动同步镜头失败（本地镜头库保留；见提示 / 控制台）。' : '写入场景失败（见提示 / 控制台）。');
      return;
    }
    if (!auto) {
      appendSystem('success', `已将 ${payload.length} 个镜头写入场景 shots：保存项目后随 projects/<name>.json 持久化；其他浏览器打开项目后可「从场景载入」。`);
    } else if (payload.length === 0) {
      appendSystem('info', '已自动同步：本地镜头库为空，清空场景 shots（apply 可 undo）');
    }
    renderSequencer();
    if (auto && !shotsMatchScene()) scheduleShotAutoSync();
  }

  function loadShotsFromScene() {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止。');
      return;
    }
    const sceneShots = sceneStoredShots();
    if (sceneShots.length === 0) {
      shotError('场景里没有 shots（先写入场景并保存/打开项目）。');
      return;
    }
    const previous = deepClone(loadSceneShots());
    if (!saveSceneShots(sceneShots)) {
      shotError('无法写入 localStorage（未载入场景镜头）。');
      return;
    }
    if (JSON.stringify(previous) !== JSON.stringify(sceneShots)) recordShotHistory(previous, '从场景载入');
    state.shotRenameId = null;
    shotError('');
    appendSystem('success', `已从场景 shots 载入 ${sceneShots.length} 个镜头到本机镜头库（覆盖当前场景的本地镜头；不改场景 revision）`);
    renderSequencer();
  }

  function migrateSceneShots(oldKey, newKey) {
    if (!oldKey || !newKey || oldKey === newKey) return;
    const store = loadShotsStore();
    if (!store.scenes[oldKey]) return;
    if (!store.scenes[newKey]) {
      store.scenes[newKey] = store.scenes[oldKey];
      delete store.scenes[oldKey];
      saveShotsStore(store);
    }
  }

  function activeCameraEntity() {
    const entities = sceneData()?.entities ?? {};
    const cameras = Object.entries(entities).filter(([, entity]) => isPlainObject(entity?.camera));
    return cameras.find(([, entity]) => entity.camera.active === true) ?? cameras[0] ?? null;
  }

  function cameraTransformOf(entity) {
    const tf = entity?.transform ?? {};
    const take = (value) => {
      if (!Array.isArray(value) || value.length < 3) return null;
      const numbers = value.slice(0, 3).map(Number);
      return numbers.every((item) => Number.isFinite(item)) ? numbers : null;
    };
    const translation = take(tf.translation);
    const rotation = take(tf.rotation_euler_deg);
    return translation && rotation ? { translation, rotation } : null;
  }

  function cameraShotMatchesCurrent(shot, active, activeTransform) {
    if (!shot || !active || !activeTransform || shot.cameraId !== active[0]) return false;
    return shot.translation.every((value, index) => Math.abs(Number(value) - activeTransform.translation[index]) < 0.001)
      && shot.rotation.every((value, index) => Math.abs(Number(value) - activeTransform.rotation[index]) < 0.001);
  }

  function shotError(message) {
    const node = els.sequencerBody?.querySelector('#shot-error');
    if (!node) return;
    node.hidden = !message;
    node.textContent = message || '';
  }

  function recordCameraShot(rawName) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再记录新镜头。');
      return;
    }
    const active = activeCameraEntity();
    if (!active) {
      shotError('当前场景没有相机实体，无法记录镜头。');
      return;
    }
    const tf = cameraTransformOf(active[1]);
    if (!tf) {
      shotError(`相机 ${active[0]} 缺少 translation / rotation_euler_deg。`);
      return;
    }
    const shots = loadSceneShots();
    if (shots.length >= CAMERA_SHOT_LIMIT) {
      shotError(`镜头数量已达上限 ${CAMERA_SHOT_LIMIT}；先删除不再需要的镜头。`);
      return;
    }
    let name = String(rawName ?? '').trim().slice(0, 32);
    if (!name) {
      let index = shots.length + 1;
      while (shots.some((shot) => shot.name === `镜头 ${index}`)) index += 1;
      name = `镜头 ${index}`;
    }
    const previous = deepClone(shots);
    const shot = {
      id: `shot-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      name,
      cameraId: active[0],
      translation: tf.translation,
      rotation: tf.rotation,
      duration_s: CAMERA_SHOT_DEFAULT_DURATION,
      createdAt: new Date().toISOString(),
    };
    shots.push(shot);
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头库未变更）。');
      return;
    }
    recordShotHistory(previous, '记录镜头');
    appendSystem('success', `已记录镜头「${name}」：${active[0]} · pos [${tf.translation.map((value) => Number(value).toFixed(2)).join(', ')}] · 本机镜头库（不写场景、不增加 revision）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function deleteCameraShot(id) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再删除镜头。');
      return;
    }
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) return;
    const previous = deepClone(shots);
    const remaining = shots.filter((item) => item.id !== id);
    if (!saveSceneShots(remaining)) {
      shotError('无法写入 localStorage（镜头未删除）。');
      return;
    }
    recordShotHistory(previous, '删除镜头');
    appendSystem('info', `已删除镜头「${shot.name}」（本机镜头库；不影响场景）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  async function jumpCameraShot(id, { fromPlayback = false } = {}) {
    if (state.busy) {
      shotError('正在处理上一个请求，请稍候再跳转镜头。');
      return false;
    }
    if (state.shotPlayback && !fromPlayback) {
      shotError('镜头序列播放中；请先停止或等待完成。');
      return false;
    }
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) {
      shotError('镜头不存在（可能已被删除）。');
      return false;
    }
    const entities = sceneData()?.entities ?? {};
    const target = entities[shot.cameraId];
    if (!isPlainObject(target?.camera)) {
      shotError(`镜头「${shot.name}」引用的相机 ${shot.cameraId} 已不存在。`);
      return false;
    }
    const ops = [
      { op: 'set', path: `entities.${shot.cameraId}.transform.translation`, value: shot.translation.slice(0, 3) },
      { op: 'set', path: `entities.${shot.cameraId}.transform.rotation_euler_deg`, value: shot.rotation.slice(0, 3) },
    ];
    const activeIds = Object.entries(entities)
      .filter(([, entity]) => isPlainObject(entity?.camera) && entity.camera.active === true)
      .map(([entityId]) => entityId);
    if (!(activeIds.length === 1 && activeIds[0] === shot.cameraId)) {
      for (const [entityId, entity] of Object.entries(entities)) {
        if (isPlainObject(entity?.camera)) {
          ops.push({ op: 'set', path: `entities.${entityId}.camera.active`, value: entityId === shot.cameraId });
        }
      }
    }
    const ok = await applySceneOps(ops, {
      source: 'edit',
      successMessage: `已跳转镜头「${shot.name}」：${shot.cameraId} · pos [${shot.translation.map((value) => Number(value).toFixed(2)).join(', ')}] · apply 可 undo`,
    });
    if (!ok) shotError('镜头跳转失败（详情见提示 / 控制台）。');
    return ok;
  }

  async function stepCameraShot(delta) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止。');
      return;
    }
    const shots = loadSceneShots();
    if (shots.length === 0) {
      shotError('还没有镜头；先点击「记录当前视角」。');
      return;
    }
    if (shots.length === 1) {
      shotError('只有一个镜头，无法切换。');
      return;
    }
    const active = activeCameraEntity();
    const tf = active ? cameraTransformOf(active[1]) : null;
    let current = shots.findIndex((shot) => cameraShotMatchesCurrent(shot, active, tf));
    const next = current >= 0 ? (current + delta + shots.length) % shots.length : (delta > 0 ? 0 : shots.length - 1);
    await jumpCameraShot(shots[next].id);
  }

  function updateCameraShotDuration(id, value) {
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) return;
    const previous = deepClone(shots);
    let duration = Number(value);
    if (!Number.isFinite(duration)) duration = CAMERA_SHOT_DEFAULT_DURATION;
    duration = Math.min(CAMERA_SHOT_MAX_DURATION, Math.max(CAMERA_SHOT_MIN_DURATION, Math.round(duration * 10) / 10));
    shot.duration_s = duration;
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头时长未更新）。');
      return;
    }
    recordShotHistory(previous, '修改时长');
    appendSystem('info', `镜头「${shot.name}」时长 → ${duration.toFixed(1)} s（仅本机镜头库）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function updateCameraShotFade(id, rawValue) {
    if (state.shotPlayback) return;
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) return;
    const previous = deepClone(shots);
    const raw = String(rawValue ?? '').trim();
    if (raw === '') {
      delete shot.fade_s;
    } else {
      const value = Number(raw);
      if (!Number.isFinite(value)) {
        shotError('跨淡覆盖必须是 0–2 秒的数字，或选择「跟随全局」。');
        return;
      }
      shot.fade_s = Math.min(2, Math.max(0, Math.round(value * 100) / 100));
    }
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头跨淡未更新）。');
      return;
    }
    recordShotHistory(previous, '修改跨淡覆盖');
    shotError('');
    const override = shotFadeOverride(shot);
    const globalFade = Math.max(0, Math.min(2, Number(state.shotCrossfade) || 0));
    appendSystem('info', override === null
      ? `镜头「${shot.name}」跨淡覆盖：跟随全局（当前 ${globalFade.toFixed(2)} s）`
      : override === 0
        ? `镜头「${shot.name}」进入时跨淡：硬切（0 s；仅该镜头；其他镜头跟随全局 ${globalFade.toFixed(2)} s）`
        : `镜头「${shot.name}」进入时跨淡：${override.toFixed(2)} s（覆盖全局 ${globalFade.toFixed(2)} s；仅序列播放入场）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function captureShotFadeSnapshot() {
    const img = els.viewportImage;
    if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight) return null;
    try {
      const canvas = document.createElement('canvas');
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const context = canvas.getContext('2d');
      if (!context) return null;
      context.drawImage(img, 0, 0);
      return canvas.toDataURL('image/png');
    } catch {
      return null;
    }
  }

  function showShotFadeOverlay(dataUrl) {
    clearShotFadeOverlay();
    const stage = document.querySelector('#viewport-stage');
    if (!stage || !dataUrl) return null;
    const overlay = el(
      'div',
      { class: 'shot-fade-overlay', id: 'shot-fade-overlay', 'aria-hidden': 'true' },
      el('img', { src: dataUrl, alt: '上一镜头画面（跨淡）', draggable: 'false' }),
    );
    stage.append(overlay);
    return overlay;
  }

  function clearShotFadeOverlay() {
    for (const node of document.querySelectorAll('#shot-fade-overlay')) node.remove();
  }

  async function waitForShotImageSwap(oldSrc, token, timeoutMs = 20000) {
    const started = Date.now();
    while (Date.now() - started < timeoutMs) {
      if (state.shotPlayToken !== token) return false;
      const img = els.viewportImage;
      const current = img?.currentSrc || img?.src || '';
      if (img && current && current !== oldSrc && img.complete && img.naturalWidth > 0) return true;
      await new Promise((resolve) => setTimeout(resolve, 40));
    }
    return false;
  }

  async function fadeShotOverlay(overlay, ms) {
    if (!overlay) return;
    try {
      if (typeof overlay.animate === 'function') {
        const animation = overlay.animate([{ opacity: 1 }, { opacity: 0 }], { duration: ms, easing: 'linear', fill: 'forwards' });
        await Promise.race([
          animation.finished.catch(() => {}),
          new Promise((resolve) => setTimeout(resolve, ms + 200)),
        ]);
      } else {
        await new Promise((resolve) => setTimeout(resolve, ms));
      }
    } catch {}
    overlay.remove();
  }

  function stopCameraShotPlayback() {
    if (!state.shotPlayback) return;
    state.shotPlayToken += 1;
    state.shotPlayback = null;
    clearShotFadeOverlay();
    appendSystem('info', '已停止镜头序列播放');
    renderSequencer();
  }

  async function playCameraShotSequence() {
    if (state.shotPlayback) return;
    const initial = loadSceneShots();
    if (initial.length === 0) {
      shotError('还没有镜头；先点击「＋ 记录当前视角」。');
      return;
    }
    const totalDuration = initial.reduce((sum, shot) => sum + shotDuration(shot), 0);
    const token = ++state.shotPlayToken;
    state.shotPlayback = { token, index: 0, total: initial.length, currentId: null };
    shotError('');
    appendSystem('info', `开始播放镜头序列：${initial.length} 个镜头 · 计划等待 ${totalDuration.toFixed(1)} s（每镜头一次 apply + 渲染，非线性实时）`);
    renderSequencer();
    let ok = true;
    try {
      for (let index = 0; index < initial.length; index += 1) {
        if (token !== state.shotPlayToken) break;
        const shots = loadSceneShots();
        const shot = shots[index];
        if (!shot) break;
        state.shotPlayback = { token, index, total: shots.length, currentId: shot.id };
        renderSequencer();
        // P2-48: the entering shot may override the global crossfade duration
        // (0 = hard cut for this transition; null = follow #shot-fade).
        const fadeOverride = shotFadeOverride(shot);
        const fadeSeconds = fadeOverride === null ? Math.max(0, Number(state.shotCrossfade) || 0) : fadeOverride;
        const fadeMs = Math.min(2000, Math.max(0, fadeSeconds) * 1000);
        let overlay = null;
        let oldSrc = '';
        if (index > 0 && fadeMs >= 30) {
          const snapshot = captureShotFadeSnapshot();
          if (snapshot) {
            oldSrc = els.viewportImage?.currentSrc || els.viewportImage?.src || '';
            overlay = showShotFadeOverlay(snapshot);
          }
        }
        const jumped = await jumpCameraShot(shot.id, { fromPlayback: true });
        if (!jumped) {
          if (overlay) overlay.remove();
          ok = false;
          break;
        }
        if (token !== state.shotPlayToken) {
          if (overlay) overlay.remove();
          break;
        }
        if (overlay) {
          await waitForShotImageSwap(oldSrc, token, 20000);
          if (token !== state.shotPlayToken) {
            overlay.remove();
            break;
          }
          await fadeShotOverlay(overlay, fadeMs);
        }
        if (token !== state.shotPlayToken) break;
        if (index < shots.length - 1) {
          await new Promise((resolve) => setTimeout(resolve, Math.round(shotDuration(shot) * 1000)));
        }
      }
    } finally {
      if (token === state.shotPlayToken) {
        state.shotPlayback = null;
        clearShotFadeOverlay();
        appendSystem(ok ? 'success' : 'error', ok ? '镜头序列播放完成' : '镜头序列播放中止');
        renderSequencer();
      }
    }
  }

  function beginCameraShotRename(id) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再重命名。');
      return;
    }
    const shots = loadSceneShots();
    if (!shots.some((shot) => shot.id === id)) return;
    state.shotRenameId = id;
    shotError('');
    renderSequencer();
    const input = els.sequencerBody?.querySelector('#shot-rename-input');
    input?.focus();
    input?.select?.();
  }

  function renameCameraShot(id, rawName) {
    if (state.shotPlayback) return;
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) return;
    const name = String(rawName ?? '').trim().slice(0, 32);
    if (!name) {
      shotError('镜头名不能为空（1–32 字符）。');
      return;
    }
    const previousLibrary = deepClone(shots);
    const previous = shot.name;
    shot.name = name;
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头名未更新）。');
      return;
    }
    recordShotHistory(previousLibrary, '重命名镜头');
    state.shotRenameId = null;
    appendSystem('info', `已重命名镜头「${previous}」→「${name}」（仅本机镜头库）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function updateCameraShotFromCurrent(id) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再更新镜头。');
      return;
    }
    const active = activeCameraEntity();
    const tf = active ? cameraTransformOf(active[1]) : null;
    if (!active || !tf) {
      shotError('当前场景没有可用的活动相机，无法用当前视角更新镜头。');
      return;
    }
    const shots = loadSceneShots();
    const shot = shots.find((item) => item.id === id);
    if (!shot) return;
    const previous = deepClone(shots);
    shot.cameraId = active[0];
    shot.translation = tf.translation;
    shot.rotation = tf.rotation;
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头视角未更新）。');
      return;
    }
    recordShotHistory(previous, '更新视角');
    appendSystem('info', `已用当前视角更新镜头「${shot.name}」：${active[0]} · pos [${tf.translation.map((value) => Number(value).toFixed(2)).join(', ')}]（仅本机镜头库）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function duplicateCameraShot(id) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再复制镜头。');
      return;
    }
    const shots = loadSceneShots();
    const index = shots.findIndex((item) => item.id === id);
    if (index < 0) return;
    if (shots.length >= CAMERA_SHOT_LIMIT) {
      shotError(`镜头数量已达上限 ${CAMERA_SHOT_LIMIT}；先删除不再需要的镜头。`);
      return;
    }
    const previous = deepClone(shots);
    const source = shots[index];
    let copyId = `shot-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    while (shots.some((shot) => shot.id === copyId)) {
      copyId = `shot-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
    }
    const copy = {
      ...deepClone(source),
      id: copyId,
      name: `${source.name} 副本`.slice(0, 32),
      createdAt: new Date().toISOString(),
    };
    shots.splice(index + 1, 0, copy);
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头未复制）。');
      return;
    }
    recordShotHistory(previous, '复制镜头');
    appendSystem('info', `已复制镜头「${source.name}」→「${copy.name}」（紧跟其后；仅本机镜头库）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function moveCameraShot(id, delta) {
    if (state.shotPlayback) {
      shotError('镜头序列播放中；请先停止再调整顺序。');
      return;
    }
    const shots = loadSceneShots();
    const index = shots.findIndex((item) => item.id === id);
    const next = index + Number(delta);
    if (index < 0 || next < 0 || next >= shots.length) return;
    const previous = deepClone(shots);
    [shots[index], shots[next]] = [shots[next], shots[index]];
    if (!saveSceneShots(shots)) {
      shotError('无法写入 localStorage（镜头顺序未更新）。');
      return;
    }
    recordShotHistory(previous, '移动镜头');
    appendSystem('info', `镜头「${shots[next].name}」已${delta < 0 ? '上移' : '下移'}：第 ${index + 1} → ${next + 1} 位（仅本机镜头库；播放序列顺序随之改变）`);
    renderSequencer();
    scheduleShotAutoSync();
  }

  function renderCameraShotsSection() {
    ensureShotHistoryKey();
    const section = el('section', { class: 'shot-section', 'aria-label': '相机镜头' });
    const shots = loadSceneShots();
    const active = activeCameraEntity();
    const currentTransform = active ? cameraTransformOf(active[1]) : null;
    const playing = Boolean(state.shotPlayback);
    if (state.shotRenameId && (!shots.some((shot) => shot.id === state.shotRenameId) || playing)) {
      state.shotRenameId = null;
    }
    const playingId = state.shotPlayback?.currentId ?? null;
    const playbackShot = playingId ? shots.find((shot) => shot.id === playingId) : null;
    const playbackIndex = Number.isInteger(state.shotPlayback?.index) ? state.shotPlayback.index : 0;
    section.append(el(
      'div',
      { class: 'shot-head' },
      el('strong', { text: '相机镜头' }),
      el('span', { class: 'field-note', text: '记录当前活动相机的 translation / rotation 与时长；点击镜头或标尺跳转（一次 apply，可 undo）；▶ 按顺序播放镜头序列（每镜头 apply+渲染，按各自时长等待，非线性实时）。先保存在本机 localStorage；用「写入场景」或「自动同步」写入场景 shots（保存项目后随 JSON 落盘）。' }),
    ));
    const nameInput = el('input', {
      type: 'text', id: 'shot-name-input', maxlength: '32', autocomplete: 'off', spellcheck: 'false',
      placeholder: `镜头名（可选，默认 镜头 ${shots.length + 1}）`, 'aria-label': '镜头名称',
    });
    const recordButton = el('button', {
      type: 'button', class: 'btn btn-sm btn-primary', id: 'shot-record',
      title: '把当前活动相机的 translation / rotation 记为镜头（仅 localStorage）',
      disabled: playing,
      onclick: () => recordCameraShot(nameInput.value),
    }, '＋ 记录当前视角');
    nameInput.disabled = playing;
    nameInput.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        recordCameraShot(nameInput.value);
      }
    });
    const fadeSelect = el('select', {
      id: 'shot-fade', 'aria-label': '镜头跨淡时长',
      title: '镜头序列播放时旧画面→新镜头的跨淡时长（0=硬切；单步/跳转不受影响）',
    });
    for (const [value, label] of [['0', '跨淡: 关'], ['0.2', '跨淡 0.2s'], ['0.35', '跨淡 0.35s'], ['0.8', '跨淡 0.8s'], ['1.2', '跨淡 1.2s']]) {
      fadeSelect.append(el('option', { value, text: label }));
    }
    fadeSelect.value = String(state.shotCrossfade ?? 0.35);
    fadeSelect.disabled = playing;
    fadeSelect.addEventListener('change', () => {
      state.shotCrossfade = Math.max(0, Math.min(2, Number(fadeSelect.value) || 0));
      saveShotCrossfadePref();
      appendSystem('info', state.shotCrossfade > 0
        ? `镜头序列跨淡：${state.shotCrossfade.toFixed(2)} s（仅播放序列；每镜头仍 1 次 apply/渲染）`
        : '镜头序列跨淡：关（硬切）');
    });
    section.append(el(
      'div',
      { class: 'shot-toolbar' },
      nameInput,
      recordButton,
      fadeSelect,
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'shot-prev', title: '跳到上一个镜头',
        disabled: playing,
        onclick: () => void stepCameraShot(-1),
      }, '⏮ 上一镜头'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'shot-next', title: '跳到下一个镜头',
        disabled: playing,
        onclick: () => void stepCameraShot(1),
      }, '下一镜头 ⏭'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'shot-play',
        title: '按顺序播放全部镜头：每个镜头一次 apply+渲染，再等待该镜头时长',
        disabled: playing,
        onclick: () => void playCameraShotSequence(),
      }, '▶ 播放镜头序列'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'shot-stop',
        title: '停止镜头序列播放（当前已发起的 apply 不会被取消）',
        disabled: !playing,
        onclick: () => stopCameraShotPlayback(),
      }, '⏹ 停止'),
    ));
    section.append(el('p', { class: 'scene-error', id: 'shot-error', hidden: true }));
    if (playing) {
      const label = playbackShot ? `「${playbackShot.name}」` : '';
      section.append(el('p', {
        class: 'field-note shot-play-state', id: 'shot-play-state', role: 'status',
        text: `● 播放中：镜头 ${playbackIndex + 1}/${state.shotPlayback.total} ${label} · 下一个镜头前等待 ${playbackShot ? shotDuration(playbackShot).toFixed(1) : '—'} s（每镜头 apply+渲染，非线性实时）`,
      }));
    }
    const sceneShots = sceneStoredShots();
    const syncMatches = shotsMatchScene(shots);
    const syncDiff = shotDirtyCount(shots);
    const autoSyncInput = el('input', { type: 'checkbox', id: 'shot-autosync-toggle', 'aria-label': '自动同步镜头到场景' });
    autoSyncInput.checked = Boolean(state.shotAutoSync);
    autoSyncInput.addEventListener('change', () => setShotAutoSync(autoSyncInput.checked));
    section.append(el(
      'div',
      { class: 'shot-scene-row' },
      el('span', {
        class: 'field-note', id: 'shot-scene-count',
        text: `场景 shots：${sceneShots.length} 个 · 本机镜头库：${shots.length} 个（先「写入场景」再保存项目 / Ctrl+S 才随项目落盘；其他浏览器打开项目后用「从场景载入」）`,
      }),
      el('span', {
        class: `field-note shot-sync-note ${syncMatches ? 'is-synced' : 'is-dirty'}`,
        id: 'shot-sync-note',
        text: syncMatches ? '✓ 与场景 shots 一致' : `● 本地与场景不一致（${syncDiff} 处差异）`,
      }),
      el('label', {
        class: 'shot-autosync-label',
        title: '开启后：镜头增删改 / 改名 / 更新 / 复制 / 排序 / 时长变更约 150 ms 防抖自动写入场景 shots（一次 apply/渲染，可 undo）；开关按浏览器本地保存',
      }, autoSyncInput, el('span', { text: '自动同步' })),
      el('button', {
        type: 'button', class: 'btn btn-xs btn-ghost', id: 'shot-undo',
        disabled: playing || (state.shotUndo?.length ?? 0) === 0,
        title: `撤销上一次镜头库操作（仅本机镜头库，最多 ${SHOT_HISTORY_LIMIT} 步；不撤销场景 apply / 自动同步结果${state.shotUndo?.length ? `；当前可撤销 ${state.shotUndo.length} 步` : ''}）`,
        onclick: () => undoShotLibrary(),
      }, '↶ 撤销'),
      el('button', {
        type: 'button', class: 'btn btn-xs btn-ghost', id: 'shot-redo',
        disabled: playing || (state.shotRedo?.length ?? 0) === 0,
        title: `重做上一次撤销的镜头库操作（仅本机镜头库${state.shotRedo?.length ? `；当前可重做 ${state.shotRedo.length} 步` : ''}）`,
        onclick: () => redoShotLibrary(),
      }, '↷ 重做'),
      el('button', {
        type: 'button', class: 'btn btn-xs btn-ghost', id: 'shot-write-scene',
        disabled: playing || shots.length === 0,
        title: '把本机镜头库写入场景 shots（一次 apply，可 undo；随保存项目/Ctrl+S 落盘）',
        onclick: () => void writeShotsToScene(),
      }, '写入场景'),
      el('button', {
        type: 'button', class: 'btn btn-xs btn-ghost', id: 'shot-load-scene',
        disabled: playing || sceneShots.length === 0,
        title: '用场景 shots 覆盖本机镜头库（仅 localStorage，不改场景 revision）',
        onclick: () => loadShotsFromScene(),
      }, '从场景载入'),
    ));
    if (shots.length === 0) {
      section.append(el('p', { class: 'field-note', id: 'shot-empty', text: '还没有镜头。调整好相机视角后点击「记录当前视角」；镜头先存在本机浏览器 localStorage（nx.studio.shots.v1）；可「写入场景」/开启自动同步后随项目保存。' }));
      return section;
    }
    const strip = el('div', { class: 'shot-strip', 'aria-label': '镜头时间线' });
    shots.forEach((shot, index) => {
      const isCurrent = cameraShotMatchesCurrent(shot, active, currentTransform);
      const isPlaying = playing && playingId === shot.id;
      strip.append(el(
        'div',
        { class: 'shot-strip-cell' },
        el('button', {
          type: 'button', class: `shot-marker${isCurrent ? ' is-current' : ''}${isPlaying ? ' is-playing' : ''}`, 'data-shot-id': shot.id,
          disabled: playing,
          title: `镜头 ${index + 1}：${shot.name} · ${shot.cameraId} · ${shotDuration(shot).toFixed(1)} s · pos [${shot.translation.map((value) => Number(value).toFixed(2)).join(', ')}] · 点击跳转`,
          'aria-label': `镜头 ${index + 1} ${shot.name}`,
          onclick: () => void jumpCameraShot(shot.id),
        }, el('span', { class: 'mono', text: String(index + 1) })),
        el('span', { class: 'shot-strip-name', text: shot.name }),
        el('span', { class: 'shot-strip-duration mono', text: `${shotDuration(shot).toFixed(1)} s` }),
      ));
    });
    section.append(strip);
    if (state.shotRenameId) {
      const target = shots.find((shot) => shot.id === state.shotRenameId);
      if (target) {
        const renameInput = el('input', {
          type: 'text', id: 'shot-rename-input', maxlength: '32', autocomplete: 'off', spellcheck: 'false',
          value: target.name, 'aria-label': '新镜头名', placeholder: '镜头名（1–32 字符）',
        });
        const renameForm = el(
          'form',
          { class: 'shot-rename-form', id: 'shot-rename-form' },
          el('span', { class: 'field-note', text: `重命名镜头「${target.name}」：` }),
          renameInput,
          el('button', { type: 'submit', class: 'btn btn-sm btn-primary', id: 'shot-rename-save' }, '保存名称'),
          el('button', {
            type: 'button', class: 'btn btn-sm btn-ghost', id: 'shot-rename-cancel',
            onclick: () => { state.shotRenameId = null; shotError(''); renderSequencer(); },
          }, '取消'),
        );
        renameForm.addEventListener('submit', (event) => {
          event.preventDefault();
          renameCameraShot(target.id, renameInput.value);
        });
        section.append(renameForm);
      }
    }
    const list = el('div', { class: 'shot-list' });
    shots.forEach((shot, index) => {
      const isCurrent = cameraShotMatchesCurrent(shot, active, currentTransform);
      const isPlaying = playing && playingId === shot.id;
      list.append(el(
        'div',
        { class: `shot-item${isCurrent ? ' is-current' : ''}${isPlaying ? ' is-playing' : ''}`, 'data-shot-id': shot.id },
        el('button', {
          type: 'button', class: 'shot-jump', 'data-shot-id': shot.id,
          disabled: playing,
          title: `跳转到镜头「${shot.name}」（${shot.cameraId}）`,
          onclick: () => void jumpCameraShot(shot.id),
        },
          el('strong', { text: `${index + 1}. ${shot.name}` }),
          el('span', { class: 'mono', text: `${shot.cameraId} · pos [${shot.translation.map((value) => Number(value).toFixed(2)).join(', ')}] · rot [${shot.rotation.map((value) => Number(value).toFixed(1)).join(', ')}]` }),
        ),
        isCurrent ? el('span', { class: 'chip chip-soft mono', text: 'CURRENT' }) : null,
        isPlaying ? el('span', { class: 'chip chip-soft mono', text: 'PLAYING' }) : null,
        el(
          'div',
          { class: 'shot-actions' },
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost shot-update', 'data-shot-id': shot.id,
            disabled: playing,
            title: '用当前活动相机视角覆盖该镜头（保留名称/时长；仅本机镜头库）',
            onclick: () => updateCameraShotFromCurrent(shot.id),
          }, '更新视角'),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost shot-rename', 'data-shot-id': shot.id,
            disabled: playing,
            title: '重命名该镜头（仅本机镜头库）',
            onclick: () => beginCameraShotRename(shot.id),
          }, '重命名'),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost shot-duplicate', 'data-shot-id': shot.id,
            disabled: playing,
            title: '复制该镜头到其后（同视角/时长，新 id；仅本机镜头库）',
            onclick: () => duplicateCameraShot(shot.id),
          }, '复制'),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost shot-move', 'data-shot-id': shot.id, 'data-direction': 'up',
            disabled: playing || index === 0,
            title: '上移镜头（影响播放序列顺序）',
            onclick: () => moveCameraShot(shot.id, -1),
          }, '↑'),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost shot-move', 'data-shot-id': shot.id, 'data-direction': 'down',
            disabled: playing || index === shots.length - 1,
            title: '下移镜头（影响播放序列顺序）',
            onclick: () => moveCameraShot(shot.id, 1),
          }, '↓'),
        ),
        el(
          'label',
          { class: 'shot-duration-wrap', title: '播放镜头序列时，该镜头渲染完成后等待的秒数（0.2–20）' },
          el('span', { class: 'field-note', text: '时长' }),
          el('input', {
            type: 'number', class: 'shot-duration', 'data-shot-id': shot.id,
            min: String(CAMERA_SHOT_MIN_DURATION), max: String(CAMERA_SHOT_MAX_DURATION), step: '0.1',
            value: shotDuration(shot).toFixed(1), disabled: playing,
            'aria-label': `镜头 ${index + 1} 时长（秒）`,
            onchange: (event) => updateCameraShotDuration(shot.id, Number(event.currentTarget.value)),
          }),
          el('span', { class: 'field-note', text: 's' }),
        ),
        el(
          'label',
          { class: 'shot-fade-wrap', title: '进入该镜头时的跨淡覆盖（仅播放序列；0=硬切；跟随全局使用上方跨淡选择；0–2 s）' },
          el('span', { class: 'field-note', text: '跨淡' }),
          (() => {
            const override = shotFadeOverride(shot);
            const select = el('select', {
              class: 'shot-fade-override', 'data-shot-id': shot.id, disabled: playing,
              'aria-label': `镜头 ${index + 1} 跨淡覆盖`,
              onchange: (event) => updateCameraShotFade(shot.id, event.currentTarget.value),
            });
            const options = [['', '跟随全局'], ['0', '硬切 0 s'], ['0.2', '0.2 s'], ['0.35', '0.35 s'], ['0.8', '0.8 s'], ['1.2', '1.2 s']];
            if (override !== null && !options.some(([value]) => value === String(override))) options.push([String(override), `${override} s`]);
            for (const [value, label] of options) select.append(el('option', { value, text: label }));
            select.value = override === null ? '' : String(override);
            return select;
          })(),
        ),
        el('button', {
          type: 'button', class: 'btn btn-xs btn-ghost shot-delete', 'data-shot-id': shot.id,
          disabled: playing,
          title: `删除镜头「${shot.name}」（仅本机镜头库，不动场景）`,
          onclick: () => deleteCameraShot(shot.id),
        }, '删除'),
      ));
    });
    section.append(list);
    return section;
  }

  function renderSequencer() {
    const body = els.sequencerBody;
    if (!body) return;
    const scene = sceneData();
    const animations = isPlainObject(scene?.animations) ? scene.animations : {};
    const ids = Object.keys(animations);
    body.replaceChildren();
    if (!scene) {
      if (els.sequencerMeta) els.sequencerMeta.textContent = '无场景';
      body.append(el('p', { class: 'scene-hint', text: '正在读取场景…' }));
      return;
    }
    if (ids.length === 0) {
      const shots = loadSceneShots();
      if (els.sequencerMeta) els.sequencerMeta.textContent = `0 片段 · ${shots.length} 镜头`;
      const root = el('div', { class: 'sequencer-root' });
      root.append(el('p', {
        class: 'scene-hint',
        text: '当前场景没有 animations 片段。打开 Animation Showcase（场景…）可查看/编辑关键帧时间线；下方「相机镜头」仍可记录/跳转本机镜头。',
      }));
      root.append(renderCameraShotsSection());
      body.append(root);
      return;
    }
    const ctx = sequencerContext();
    if (!ctx) return;
    const duration = Math.max(Number(ctx.clip?.duration_s ?? 0), 0.001);
    const fps = sequencerFps();
    const frameCount = state.runtime?.frames?.length ?? state.runtime?.frame_count ?? 0;
    if (els.sequencerMeta) {
      els.sequencerMeta.textContent = `${ctx.clipId} · ${duration.toFixed(2)} s · ${fps} fps · ${ctx.tracks.length} 轨道`;
    }
    const root = el('div', { class: 'sequencer-root' });

    const clipSelect = el('select', { id: 'sequencer-clip', 'aria-label': '动画片段' });
    for (const id of ids) {
      const clip = animations[id];
      clipSelect.append(el('option', { value: id, text: `${id} · ${Number(clip?.duration_s ?? 0).toFixed(2)} s` }));
    }
    clipSelect.value = ctx.clipId;
    clipSelect.addEventListener('change', () => {
      state.sequencer = { clipId: clipSelect.value, trackIndex: 0, keyIndex: null };
      renderSequencer();
    });
    const toolbar = el(
      'div',
      { class: 'sequencer-toolbar' },
      el('label', { class: 'sequencer-clip-label' }, el('span', { text: '片段' }), clipSelect),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'sequencer-play', title: '播放/烘焙运行时预览',
        onclick: () => { void onRuntimePlayClick(); },
      }, '▶ 播放'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'sequencer-pause', title: '暂停',
        onclick: () => { pauseRuntimePlayback(); syncSequencerPlayhead(); },
      }, '⏸ 暂停'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'sequencer-step', title: '前进一帧',
        onclick: () => { void onRuntimeStepClick(); },
      }, '+1 帧'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'sequencer-first', title: '回到首帧',
        onclick: () => { void seekSequencerTo(0); },
      }, '⏮ 首帧'),
      el('span', { class: 'sequencer-time mono', id: 'sequencer-time-readout' }),
    );
    root.append(toolbar);
    if (!runtimeAvailable()) {
      root.append(el('p', { class: 'field-note', text: '当前场景没有 runtime 预览：关键帧仍可编辑；播放 / 时间线点击不可用。' }));
    } else if (!runtimeUsable()) {
      root.append(el('p', { class: 'field-note', text: '运行时预览尚未烘焙：点击播放或时间线会请求 /api/runtime/preview（数秒）；编辑关键帧后需要重新烘焙。' }));
    }
    root.append(el('p', { class: 'scene-error', id: 'sequencer-error', hidden: true }));
    root.append(el('p', {
      class: 'field-note', id: 'sequencer-drag-note',
      text: '提示：左右拖动菱形可改关键帧时间 at（自动夹在相邻关键帧与时长内，严格递增；apply 可 undo）；点击菱形选择并编辑值/easing；点击轨道空白定位播放头。',
    }));

    const tick = (ratio) => el('span', { class: 'sequencer-tick mono', style: { left: `${ratio * 100}%` }, text: `${(duration * ratio).toFixed(2)}s` });
    const ruler = el(
      'div',
      { class: 'sequencer-ruler' },
      ...([0, 0.25, 0.5, 0.75, 1].map(tick)),
      el('span', { class: 'sequencer-playhead', 'data-sequencer-playhead': true }),
    );
    ruler.addEventListener('click', (event) => {
      const rect = ruler.getBoundingClientRect();
      const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / Math.max(1, rect.width)));
      void seekSequencerTo(ratio * duration);
    });
    root.append(el('div', { class: 'sequencer-lane sequencer-ruler-row' }, el('div', { class: 'sequencer-lane-label mono', text: '时间 / 轨道' }), ruler));

    if (ctx.tracks.length === 0) {
      root.append(el('p', { class: 'scene-hint', text: '该片段没有轨道。' }));
    }
    ctx.tracks.forEach((track, tIdx) => {
      const keys = Array.isArray(track?.keys) ? track.keys : [];
      const laneTrack = el('div', {
        class: `sequencer-lane-track${tIdx === ctx.trackIndex ? ' is-track-selected' : ''}`,
        'data-track-index': String(tIdx),
      });
      keys.forEach((key, kIdx) => {
        const at = Number(key?.at ?? 0);
        const pct = Math.min(100, Math.max(0, (at / duration) * 100));
        const selected = ctx.trackIndex === tIdx && ctx.keyIndex === kIdx;
        const keyButton = el('button', {
          type: 'button',
          class: `sequencer-key${selected ? ' is-selected' : ''}`,
          'data-track-index': String(tIdx),
          'data-key-index': String(kIdx),
          'aria-label': `关键帧 ${kIdx + 1} @ ${at.toFixed(2)} s`,
          title: `${at.toFixed(2)} s · [${(key?.value ?? []).map((value) => Number(value).toFixed(2)).join(', ')}]`,
          style: { left: `${pct}%` },
        });
        keyButton.addEventListener('click', (event) => {
          event.stopPropagation();
          if (keyDragMoved) {
            keyDragMoved = false;
            event.preventDefault();
            return;
          }
          state.sequencer.trackIndex = tIdx;
          state.sequencer.keyIndex = kIdx;
          renderSequencer();
        });
        let keyDragMoved = false;
        keyButton.addEventListener('pointerdown', (event) => {
          if (event.button !== 0 || state.busy) return;
          const startX = event.clientX;
          const rect = laneTrack.getBoundingClientRect();
          let active = false;
          let lastAt = at;
          let tip = null;
          const onMove = (moveEvent) => {
            const dx = moveEvent.clientX - startX;
            if (!active && Math.abs(dx) < 4) return;
            if (!active) {
              active = true;
              keyButton.classList.add('is-dragging');
              tip = el('span', { class: 'sequencer-drag-tip mono' });
              laneTrack.append(tip);
            }
            if (moveEvent.cancelable) moveEvent.preventDefault();
            const ratio = Math.min(1, Math.max(0, (moveEvent.clientX - rect.left) / Math.max(1, rect.width)));
            const rawAt = Math.round(ratio * duration * 100) / 100;
            const minAt = kIdx > 0 ? Math.round((Number(keys[kIdx - 1]?.at ?? 0) + 0.01) * 100) / 100 : 0;
            const maxAt = kIdx < keys.length - 1 ? Math.round((Number(keys[kIdx + 1]?.at ?? duration) - 0.01) * 100) / 100 : duration;
            lastAt = Math.min(maxAt, Math.max(minAt, rawAt));
            const pctDrag = `${(lastAt / duration) * 100}%`;
            keyButton.style.left = pctDrag;
            if (tip) {
              tip.style.left = pctDrag;
              tip.textContent = `拖动 at ${lastAt.toFixed(2)} s`;
            }
          };
          const cleanup = () => {
            window.removeEventListener('pointermove', onMove);
            window.removeEventListener('pointerup', onUp);
            window.removeEventListener('pointercancel', onUp);
            keyButton.classList.remove('is-dragging');
            if (tip) tip.remove();
          };
          const onUp = () => {
            cleanup();
            if (!active) return;
            keyDragMoved = true;
            setTimeout(() => { keyDragMoved = false; }, 0);
            if (Math.abs(lastAt - at) < 0.005) {
              renderSequencer();
              return;
            }
            void sequencerDragKey(tIdx, kIdx, lastAt);
          };
          window.addEventListener('pointermove', onMove);
          window.addEventListener('pointerup', onUp);
          window.addEventListener('pointercancel', onUp);
        });
        laneTrack.append(keyButton);
      });
      laneTrack.append(el('span', { class: 'sequencer-playhead', 'data-sequencer-playhead': true }));
      laneTrack.addEventListener('click', (event) => {
        if (event.target?.closest?.('.sequencer-key')) return;
        const rect = laneTrack.getBoundingClientRect();
        const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / Math.max(1, rect.width)));
        state.sequencer.trackIndex = tIdx;
        state.sequencer.keyIndex = null;
        renderSequencer();
        void seekSequencerTo(ratio * duration);
      });
      root.append(el(
        'div',
        { class: 'sequencer-lane' },
        el(
          'div',
          { class: 'sequencer-lane-label' },
          el('strong', { text: track?.target ?? '?' }),
          el('span', { class: 'mono', text: String(track?.property ?? '').replace('transform.', '') }),
          el('span', { class: 'sequencer-lane-count mono', text: `${keys.length} keys` }),
        ),
        laneTrack,
      ));
    });

    const addKeyButton = (track) => el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'sequencer-add-key',
      title: '在当前播放头时间，用实体当前（作者态）属性值添加关键帧',
      onclick: () => { void sequencerAddKey(track); },
    }, '＋ 当前时间添加关键帧');

    if (ctx.track && ctx.keyIndex !== null && ctx.track.keys?.[ctx.keyIndex]) {
      const key = ctx.track.keys[ctx.keyIndex];
      const value = (Array.isArray(key.value) ? key.value : [0, 0, 0]).slice(0, 3);
      while (value.length < 3) value.push(0);
      const atInput = el('input', { type: 'number', id: 'sequencer-key-at', step: '0.01', min: '0', max: String(duration), value: String(Number(key.at ?? 0)) });
      const valInputs = ['x', 'y', 'z'].map((name, index) => el('input', {
        type: 'number', id: `sequencer-key-${name}`, step: '0.01', value: String(Number(value[index] ?? 0)), 'aria-label': `关键帧值 ${name.toUpperCase()}`,
      }));
      const easingSelect = el('select', { id: 'sequencer-key-easing', 'aria-label': '缓动' });
      for (const easing of ['linear', 'step', 'smooth']) {
        easingSelect.append(el('option', { value: easing, text: easing }));
      }
      easingSelect.value = key.easing && ['linear', 'step', 'smooth'].includes(key.easing) ? key.easing : 'linear';
      const form = el(
        'form',
        { class: 'sequencer-key-form', id: 'sequencer-key-form' },
        el('div', { class: 'sequencer-editor-title' },
          el('strong', { text: `关键帧 #${ctx.keyIndex + 1} · ${ctx.track.target} · ${String(ctx.track.property).replace('transform.', '')}` }),
          el('span', { class: 'field-note', text: 'at 必须严格递增且在 0..duration 内；easing 作用于到下一个关键帧的区段。' }),
        ),
        el('label', { class: 'sequencer-field' }, el('span', { text: 'at (s)' }), atInput),
        el('label', { class: 'sequencer-field' }, el('span', { text: 'X' }), valInputs[0]),
        el('label', { class: 'sequencer-field' }, el('span', { text: 'Y' }), valInputs[1]),
        el('label', { class: 'sequencer-field' }, el('span', { text: 'Z' }), valInputs[2]),
        el('label', { class: 'sequencer-field' }, el('span', { text: 'easing' }), easingSelect),
        el('button', { type: 'submit', class: 'btn btn-sm btn-primary', id: 'sequencer-key-apply' }, '应用关键帧'),
        el('button', {
          type: 'button', class: 'btn btn-sm btn-danger-ghost', id: 'sequencer-key-delete',
          onclick: () => { void sequencerDeleteKey(); },
        }, '删除关键帧'),
        addKeyButton(ctx.track),
      );
      form.addEventListener('submit', (event) => {
        event.preventDefault();
        const at = Number(atInput.value);
        const nextValue = [Number(valInputs[0].value), Number(valInputs[1].value), Number(valInputs[2].value)];
        const easing = easingSelect.value;
        void sequencerApplyEdit(at, nextValue, easing);
      });
      root.append(el('div', { class: 'sequencer-editor' }, form));
    } else if (ctx.track && Number.isInteger(ctx.trackIndex)) {
      root.append(el(
        'div',
        { class: 'sequencer-editor' },
        el('div', { class: 'sequencer-editor-title' },
          el('strong', { text: `轨道：${ctx.track.target} · ${String(ctx.track.property).replace('transform.', '')}` }),
          el('span', { class: 'field-note', text: `${ctx.track.keys?.length ?? 0} 个关键帧。点击菱形选择并编辑；点击轨道空白处把播放头定位到该时间。` }),
        ),
        addKeyButton(ctx.track),
      ));
    } else {
      root.append(el('p', { class: 'field-note', text: '点击轨道空白处定位播放头，点击菱形选择关键帧。' }));
    }
    root.append(renderCameraShotsSection());
    body.append(root);
    syncSequencerPlayhead();
  }

  async function sequencerDragKey(trackIndex, keyIndex, newAt) {
    const ctx = sequencerContext();
    if (!ctx?.clip) return;
    const duration = Math.max(Number(ctx.clip.duration_s ?? 0), 0.001);
    const track = ctx.tracks[trackIndex];
    const keys = Array.isArray(track?.keys) ? track.keys : [];
    if (!track || !keys[keyIndex]) return;
    const oldAt = Number(keys[keyIndex]?.at ?? 0);
    const prevAt = keyIndex > 0 ? Number(keys[keyIndex - 1]?.at ?? 0) : -Infinity;
    const nextAt = keyIndex < keys.length - 1 ? Number(keys[keyIndex + 1]?.at ?? duration) : Infinity;
    const at = Math.round(Number(newAt) * 100) / 100;
    if (!Number.isFinite(at) || Math.abs(at - oldAt) < 0.005 || at < 0 || at > duration || at <= prevAt + 1e-6 || at >= nextAt - 1e-6) {
      renderSequencer();
      return;
    }
    const newKeys = deepClone(keys);
    newKeys[keyIndex] = { ...newKeys[keyIndex], at };
    state.sequencer.trackIndex = trackIndex;
    state.sequencer.keyIndex = keyIndex;
    const prop = String(track.property ?? '').replace('transform.', '');
    await sequencerCommitKeys(
      newKeys,
      keyIndex,
      `已拖动 ${track.target} · ${prop} 关键帧 #${keyIndex + 1}：at ${oldAt.toFixed(2)} → ${at.toFixed(2)} s（保持递增；apply 可 undo）`,
    );
  }

  async function sequencerApplyEdit(at, value, easing) {
    const ctx = sequencerContext();
    if (!ctx?.track || ctx.keyIndex === null) return;
    const duration = Number(ctx.clip.duration_s);
    const keys = ctx.track.keys ?? [];
    if (!Number.isFinite(at) || at < 0 || at > duration) {
      sequencerError(`at 必须在 0..${duration} 秒内`);
      return;
    }
    if (!value.every((item) => Number.isFinite(item))) {
      sequencerError('关键帧 X/Y/Z 必须是有限数字');
      return;
    }
    const prev = ctx.keyIndex > 0 ? Number(keys[ctx.keyIndex - 1]?.at ?? -1) : -Infinity;
    const next = ctx.keyIndex < keys.length - 1 ? Number(keys[ctx.keyIndex + 1]?.at ?? Infinity) : Infinity;
    if (!(at > prev + 1e-6 && at < next - 1e-6)) {
      sequencerError(`at 必须严格递增：需大于 ${Number.isFinite(prev) ? prev.toFixed(2) : '0'} 且小于 ${Number.isFinite(next) ? next.toFixed(2) : duration.toFixed(2)}`);
      return;
    }
    sequencerError('');
    const newKeys = deepClone(keys);
    newKeys[ctx.keyIndex] = { ...newKeys[ctx.keyIndex], at, value, easing };
    if (easing === 'linear') delete newKeys[ctx.keyIndex].easing;
    await sequencerCommitKeys(newKeys, ctx.keyIndex, `已更新 ${ctx.track.target} · ${String(ctx.track.property).replace('transform.', '')} 关键帧 #${ctx.keyIndex + 1}：at ${at.toFixed(2)} s · [${value.map((item) => Number(item).toFixed(2)).join(', ')}] · ${easing} · apply 可 undo`);
  }

  async function sequencerDeleteKey() {
    const ctx = sequencerContext();
    if (!ctx?.track || ctx.keyIndex === null) return;
    const keys = ctx.track.keys ?? [];
    if (keys.length <= 1) {
      sequencerError('至少保留 1 个关键帧');
      return;
    }
    sequencerError('');
    const newKeys = deepClone(keys);
    const removed = newKeys.splice(ctx.keyIndex, 1)[0];
    const nextIndex = newKeys.length === 0 ? null : Math.min(ctx.keyIndex, newKeys.length - 1);
    await sequencerCommitKeys(newKeys, nextIndex, `已删除 ${ctx.track.target} · ${String(ctx.track.property).replace('transform.', '')} 关键帧 @ ${Number(removed?.at ?? 0).toFixed(2)} s · apply 可 undo`);
  }

  async function sequencerAddKey(track) {
    const ctx = sequencerContext();
    if (!ctx || !track) return;
    const duration = Number(ctx.clip.duration_s);
    const at = Math.min(Math.max(Math.round(sequencerTime() * 100) / 100, 0), duration);
    const value = sequencerAuthoredValue(track);
    if (!value) {
      sequencerError(`无法读取 ${track.target} 的当前作者态属性值；请先检查实体/属性`);
      return;
    }
    const keys = Array.isArray(track.keys) ? track.keys : [];
    if (keys.some((key) => Math.abs(Number(key?.at ?? 0) - at) < 0.005)) {
      sequencerError(`当前播放头 ${at.toFixed(2)} s 已有或过于接近已有 key（at 必须严格递增）`);
      return;
    }
    sequencerError('');
    const newKeys = deepClone(keys);
    newKeys.push({ at, value });
    newKeys.sort((a, b) => Number(a.at) - Number(b.at));
    const newIndex = newKeys.findIndex((key) => Number(key.at) === at && key.value === value);
    const index = newIndex >= 0 ? newIndex : newKeys.findIndex((key) => Math.abs(Number(key.at) - at) < 1e-9);
    await sequencerCommitKeys(newKeys, index, `已在 ${at.toFixed(2)} s 添加 ${track.target} · ${String(track.property).replace('transform.', '')} 关键帧（当前作者值 [${value.map((item) => Number(item).toFixed(2)).join(', ')}]）· apply 可 undo`);
  }

  // ── P2-21 Output Log / Jobs (server log + runtime counters) ────────────────

  function logTimeLabel(at) {
    const date = new Date(String(at ?? ''));
    if (Number.isNaN(date.getTime())) return String(at ?? '—');
    return date.toLocaleTimeString('zh-CN', { hour12: false });
  }

  function filteredLogs() {
    const logs = Array.isArray(state.server?.log) ? state.server.log : [];
    const level = String(state.logLevel ?? 'all');
    const query = String(state.logQuery ?? '').trim().toLowerCase();
    const list = logs.filter((entry) => {
      if (!isPlainObject(entry)) return false;
      if (level !== 'all' && String(entry.level ?? 'info') !== level) return false;
      if (!query) return true;
      return [entry.seq, entry.event, entry.message, entry.level, entry.revision]
        .some((value) => String(value ?? '').toLowerCase().includes(query));
    });
    return { all: logs, list };
  }

  function renderLogRows() {
    const listNode = els.logsBody?.querySelector('#log-list');
    if (!listNode) return;
    const { all, list } = filteredLogs();
    const newest = list.slice().reverse().slice(0, 200);
    listNode.replaceChildren();
    if (newest.length === 0) {
      listNode.append(el('p', {
        class: 'field-note', id: 'log-empty',
        text: all.length === 0 ? '服务端暂无日志。' : '没有匹配当前级别 / 搜索的日志。',
      }));
    }
    for (const entry of newest) {
      const level = String(entry.level ?? 'info');
      listNode.append(el(
        'div',
        {
          class: `log-row is-${level}`,
          'data-log-seq': String(entry.seq ?? ''),
          'data-log-event': String(entry.event ?? 'log'),
          title: `#${entry.seq ?? '?'} · ${entry.at ?? '?'}${entry.revision !== undefined && entry.revision !== null ? ` · revision ${entry.revision}` : ''}`,
        },
        el('span', { class: 'log-seq mono', text: `#${entry.seq ?? '?'}` }),
        el('span', { class: `log-level log-level-${level} mono`, text: level }),
        el('span', { class: 'log-time mono', text: logTimeLabel(entry.at) }),
        el('span', { class: 'log-event mono', text: String(entry.event ?? 'log') }),
        el('span', { class: 'log-msg', text: String(entry.message ?? '') }),
        entry.revision !== undefined && entry.revision !== null ? el('span', { class: 'log-rev mono', text: `r${entry.revision}` }) : null,
      ));
    }
    const count = els.logsBody?.querySelector('#log-count');
    if (count) count.textContent = `显示 ${newest.length} / 共 ${all.length} 条`;
    if (els.logsMeta) {
      els.logsMeta.textContent = `${all.length} 条 · apply ${Number(state.server?.metrics?.applies ?? 0)} · undo ${Number(state.server?.metrics?.undos ?? 0)}`;
    }
  }

  // P2-31: download the Output Log (current level/search filter) as TXT/JSON.
  function exportLogs(format = 'txt') {
    const { all, list } = filteredLogs();
    const level = String(state.logLevel ?? 'all');
    const query = String(state.logQuery ?? '').trim();
    const sceneTitle = state.server?.scene_summary?.title ?? '';
    const sceneId = state.server?.scene_summary?.id ?? '';
    const revision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    const exportedAt = new Date().toISOString();
    const stamp = exportedAt.replace(/[:.]/g, '-');
    let content = '';
    let extension = 'txt';
    let mime = 'text/plain;charset=utf-8';
    if (format === 'json') {
      extension = 'json';
      mime = 'application/json;charset=utf-8';
      content = `${JSON.stringify({
        export: 'nx-studio-output-log',
        version: 1,
        exported_at: exportedAt,
        scene: { id: sceneId, title: sceneTitle, revision },
        filter: { level, query },
        total: all.length,
        count: list.length,
        logs: list,
      }, null, 2)}\n`;
    } else {
      const lines = [
        'NX Studio — Output Log export',
        `exported_at: ${exportedAt}`,
        `scene: ${sceneTitle}${sceneId ? ` (${sceneId})` : ''}`,
        `revision: ${revision}`,
        `filter: level=${level}; query="${query.replace(/"/g, '\\"')}"`,
        `total_logs: ${all.length}; exported_logs: ${list.length}`,
        '---',
      ];
      for (const entry of list) {
        const seq = entry.seq ?? '?';
        const lvl = String(entry.level ?? 'info');
        const at = String(entry.at ?? '');
        const event = String(entry.event ?? 'log');
        const rev = entry.revision !== undefined && entry.revision !== null ? ` r${entry.revision}` : '';
        const msg = String(entry.message ?? '').replace(/\r?\n/g, ' \\n ');
        lines.push(`#${seq} [${lvl}] ${at} ${event}${rev} ${msg}`);
      }
      content = `${lines.join('\n')}\n`;
    }
    const filtered = level !== 'all' || query !== '';
    const filename = `nx-studio-log-${stamp}${filtered ? '-filtered' : ''}.${extension}`;
    try {
      const blob = new Blob([content], { type: mime });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = filename;
      anchor.style.display = 'none';
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 2000);
      state.lastLogExport = { filename, count: list.length, format, at: exportedAt };
      appendSystem('success', `已导出 Output Log：${filename} · ${list.length}/${all.length} 条（level=${level}${query ? ` · query="${query}"` : ''}；${format.toUpperCase()}）`);
    } catch (error) {
      appendSystem('error', `导出 Output Log 失败：${String(error?.message || error)}`);
    }
  }

  function renderLogs() {
    const body = els.logsBody;
    if (!body) return;
    const logs = Array.isArray(state.server?.log) ? state.server.log : [];
    body.replaceChildren();
    const metrics = state.server?.metrics ?? {};
    const runtime = state.runtime;
    const frames = runtime?.frames?.length ?? runtime?.frame_count ?? 0;
    const runtimeLabel = !runtime
      ? '未获取'
      : runtime.available
        ? (frames > 0
          ? `${frames} 帧${runtime.preview_ms !== null && runtime.preview_ms !== undefined ? ` · ${Math.round(Number(runtime.preview_ms))} ms` : ''}${runtime.dirty ? ' · 需重烘焙' : ''}`
          : '不可用')
        : '未烘焙';
    const stat = (name, label, value, note = '') => el(
      'div',
      { class: 'log-stat', 'data-stat': name, 'data-value': String(value), title: note },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    const summary = el(
      'div',
      { class: 'log-summary', id: 'log-summary' },
      el(
        'div',
        { class: 'log-stats' },
        stat('applies', 'applies', Number(metrics.applies ?? 0), '已应用命令批次数（自服务启动）'),
        stat('undos', 'undos', Number(metrics.undos ?? 0), '已执行撤销次数'),
        stat('redos', 'redos', Number(metrics.redos ?? 0), '已执行重做次数'),
        stat('restores', 'restores', Number(metrics.restores ?? 0), '已执行检查点恢复次数'),
        stat('last_apply', '最近 apply', typeof metrics.last_apply_ms === 'number' ? `${metrics.last_apply_ms} ms` : '—', '最近一次 apply 耗时'),
        stat('runtime', '运行时预览', runtimeLabel, '当前运行时预览帧烘焙状态（非实时循环）'),
        stat('logs', '日志条数', logs.length, '服务端审计日志总条数'),
      ),
      el('p', {
        class: 'field-note',
        text: 'Jobs = 服务端运行计数（apply / undo / redo / restore、最近 apply 耗时、运行时预览烘焙状态）。Output Log = /api/state.log 服务端审计日志；可按当前级别/搜索过滤导出 TXT / JSON，但不是持久化作业队列。',
      }),
    );
    body.append(summary);
    const levelSelect = el('select', { id: 'log-level', 'aria-label': '日志级别' });
    for (const [value, label] of [['all', '全部级别'], ['info', 'info'], ['success', 'success'], ['warn', 'warn'], ['error', 'error']]) {
      levelSelect.append(el('option', { value, text: label }));
    }
    levelSelect.value = String(state.logLevel ?? 'all');
    levelSelect.addEventListener('change', () => {
      state.logLevel = levelSelect.value;
      renderLogRows();
    });
    const searchInput = el('input', {
      type: 'search', id: 'log-search', placeholder: '搜索 event / message / revision…',
      'aria-label': '搜索日志', autocomplete: 'off', spellcheck: 'false',
    });
    searchInput.value = String(state.logQuery ?? '');
    searchInput.addEventListener('input', () => {
      state.logQuery = searchInput.value;
      renderLogRows();
    });
    const refreshButton = el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'logs-refresh',
      title: '重新读取 /api/state（含日志与运行计数）',
      onclick: async () => { if (state.busy) return; await refreshStateQuiet(); renderLogs(); },
    }, '↻ 刷新日志');
    const exportTxtButton = el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'logs-export-txt',
      title: '导出当前级别/搜索过滤后的日志为文本文件（.txt；含标题/时间/条数/过滤条件）',
      onclick: () => exportLogs('txt'),
    }, '导出 TXT');
    const exportJsonButton = el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'logs-export-json',
      title: '导出当前级别/搜索过滤后的日志为 JSON（export/version/exported_at/scene/filter/total/count/logs）',
      onclick: () => exportLogs('json'),
    }, '导出 JSON');
    body.append(el(
      'div',
      { class: 'log-filters' },
      levelSelect, searchInput, refreshButton, exportTxtButton, exportJsonButton,
      el('span', { class: 'log-count mono', id: 'log-count' }),
    ));
    body.append(el('div', { class: 'log-list', id: 'log-list' }));
    renderLogRows();
  }

  // ── P2-32 Profiler: client API round-trip sampler + server metrics ─────────

  function recordApiTiming(method, url, ms, ok) {
    if (!state || !Array.isArray(state.perfSamples)) return;
    const route = String(url ?? '').split('?')[0] || '(unknown)';
    state.perfSamples.push({
      at: Date.now(),
      method: String(method ?? 'GET').toUpperCase(),
      route,
      ms: Math.max(0, Math.round(Number(ms || 0) * 100) / 100),
      ok: Boolean(ok),
      revision: Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0),
    });
    if (state.perfSamples.length > 300) state.perfSamples.splice(0, state.perfSamples.length - 300);
    state.perfTotalCount = Number(state.perfTotalCount ?? 0) + 1;
    if (state.drawerTab === 'profiler' && state.perfRenderTimer === null) {
      state.perfRenderTimer = setTimeout(() => {
        state.perfRenderTimer = null;
        if (state.drawerTab === 'profiler') renderProfiler();
      }, 200);
    }
  }

  function percentile(values, fraction) {
    if (!Array.isArray(values) || values.length === 0) return 0;
    const sorted = values.slice().sort((a, b) => a - b);
    const index = Math.max(0, Math.min(sorted.length - 1, Math.ceil(sorted.length * fraction) - 1));
    return sorted[index];
  }

  function perfMs(value) {
    const number = Number(value || 0);
    if (!Number.isFinite(number)) return '—';
    return number >= 100 ? `${Math.round(number)} ms` : `${Math.round(number * 100) / 100} ms`;
  }

  function clearProfilerSamples() {
    state.perfSamples = [];
    state.perfTotalCount = 0;
    state.perfSessionStart = Date.now();
    appendSystem('info', '已清空 Profiler 采样（客户端请求耗时窗口与累计计数重置；服务端 metrics 不清零）。');
    renderProfiler();
  }

  function renderProfiler() {
    const body = els.profilerBody;
    if (!body) return;
    const samples = Array.isArray(state.perfSamples) ? state.perfSamples : [];
    const values = samples.map((sample) => sample.ms);
    const failures = samples.filter((sample) => !sample.ok).length;
    const total = Number(state.perfTotalCount ?? 0);
    const elapsed = Math.max(0, Math.round((Date.now() - state.perfSessionStart) / 1000));
    const metrics = state.server?.metrics ?? {};
    const runtime = state.runtime;
    const history = state.sceneInfo?.history ?? {};
    const scene = sceneData();
    const entities = Object.keys(scene?.entities ?? {}).length;
    const materials = Object.keys(scene?.materials ?? {}).length;
    const checkpoints = Array.isArray(state.sceneInfo?.checkpoints) ? state.sceneInfo.checkpoints.length : 0;
    const logs = Array.isArray(state.server?.log) ? state.server.log.length : 0;
    const avg = samples.length ? values.reduce((sum, value) => sum + value, 0) / samples.length : 0;
    const p95 = percentile(values, 0.95);
    const max = samples.length ? Math.max(...values) : 0;
    const runtimeLabel = !runtime
      ? '未获取'
      : runtime.available
        ? (runtime.preview_ms !== null && runtime.preview_ms !== undefined ? `${Math.round(Number(runtime.preview_ms))} ms` : '已烘焙')
        : '未烘焙';
    if (els.profilerMeta) els.profilerMeta.textContent = `采样 ${samples.length} · 累计 ${total} · 会话 ${elapsed}s`;
    body.replaceChildren();
    const stat = (name, label, value, note = '', rawValue = value) => el(
      'div',
      { class: 'log-stat profiler-stat', 'data-perf-stat': name, 'data-value': String(rawValue), title: note },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    const state_data = {
      applies: Number(metrics.applies ?? 0),
      undos: Number(metrics.undos ?? 0),
      redos: Number(metrics.redos ?? 0),
      restores: Number(metrics.restores ?? 0),
      last_apply: typeof metrics.last_apply_ms === 'number' ? metrics.last_apply_ms : null,
      runtime_preview: runtime?.preview_ms ?? null,
      runtime_frames: runtime?.frames?.length ?? runtime?.frame_count ?? 0,
      undo_depth: Number(history.undo_depth ?? 0),
      checkpoints,
      entities,
      materials,
      logs,
    };
    body.append(el(
      'div',
      { class: 'profiler-summary', id: 'profiler-summary' },
      el(
        'div',
        { class: 'log-stats profiler-stats' },
        stat('samples', '采样窗口', samples.length, '最近最多 300 次 api() 请求往返'),
        stat('total', '累计采样', total, '自页面加载或上次清空以来的 api() 请求数'),
        stat('avg', '平均耗时', perfMs(avg), '采样窗口内 api() 往返平均耗时（客户端 performance.now）', Math.round(avg * 100) / 100),
        stat('p95', 'P95 耗时', perfMs(p95), '采样窗口 P95', Math.round(p95 * 100) / 100),
        stat('max', '最大耗时', perfMs(max), '采样窗口最大', Math.round(max * 100) / 100),
        stat('failures', '失败请求', failures, '采样窗口内非 2xx / 网络错误'),
        stat('applies', '服务端 applies', state_data.applies, '自服务启动以来的 apply 批次数'),
        stat('last_apply', '最近 apply', state_data.last_apply === null ? '—' : perfMs(state_data.last_apply), '服务端 metrics.last_apply_ms', state_data.last_apply ?? ''),
        stat('runtime', '运行预览', runtimeLabel, '最近一次烘焙耗时（PNG 帧，非实时 60 fps GPU profiler）', runtime?.preview_ms ?? ''),
        stat('undo_depth', '可撤销深度', state_data.undo_depth, '可撤销深度（history.undo_depth）'),
        stat('checkpoints', '检查点', checkpoints, '检查点数量'),
        stat('scene', '实体 / 材质', entities, `实体 ${entities} / 材质 ${materials}`),
        stat('logs', '日志条数', logs, '服务端审计日志'),
      ),
      el('p', {
        class: 'field-note',
        text: 'Profiler 采样客户端 api() 请求往返耗时（performance.now；窗口最多 300 条）并展示服务端 metrics 与 runtime preview 耗时。视口仍是 PNG 烘焙帧，不是实时 60 fps GPU/帧流 profiler；不记录逐帧 GPU draw call。',
      }),
    ));
    body.append(el(
      'div',
      { class: 'log-filters profiler-toolbar' },
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'profiler-refresh',
        title: '仅重新渲染 Profiler 面板（不发送请求）',
        onclick: () => renderProfiler(),
      }, '↻ 刷新采样'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'profiler-clear',
        title: '清空客户端采样窗口与累计计数（服务端 metrics 不清零）',
        onclick: () => clearProfilerSamples(),
      }, '清空采样'),
      el('span', { class: 'field-note profiler-session-note', text: `会话开始 ${new Date(state.perfSessionStart).toLocaleTimeString('zh-CN', { hour12: false })} · 累计采样 ${total} 次` }),
    ));
    const groups = new Map();
    for (const sample of samples) {
      const key = `${sample.method} ${sample.route}`;
      if (!groups.has(key)) groups.set(key, { method: sample.method, route: sample.route, ms: [], errors: 0 });
      const group = groups.get(key);
      group.ms.push(sample.ms);
      if (!sample.ok) group.errors += 1;
    }
    const routes = Array.from(groups.values()).map((group) => ({
      ...group,
      count: group.ms.length,
      totalMs: group.ms.reduce((sum, value) => sum + value, 0),
      avg: group.ms.reduce((sum, value) => sum + value, 0) / group.ms.length,
      p95: percentile(group.ms, 0.95),
      max: Math.max(...group.ms),
    })).sort((a, b) => b.totalMs - a.totalMs);
    if (routes.length === 0) {
      body.append(el('p', { class: 'field-note', id: 'profiler-empty', text: '暂无客户端请求样本。切换其他标签或编辑场景后回来查看；点击「刷新采样」只重绘，不发起请求。' }));
    } else {
      const table = el('table', { class: 'profiler-route-table', id: 'profiler-route-table' });
      table.append(el(
        'thead', {},
        el('tr', {},
          el('th', { text: '路由' }),
          el('th', { text: 'method' }),
          el('th', { text: '次数' }),
          el('th', { text: '平均' }),
          el('th', { text: 'P95' }),
          el('th', { text: '最大' }),
          el('th', { text: '失败' }),
        ),
      ));
      const tbody = el('tbody');
      for (const route of routes) {
        tbody.append(el(
          'tr',
          {
            class: 'profiler-route-row',
            'data-route': route.route,
            'data-method': route.method,
            'data-count': String(route.count),
            'data-avg': String(Math.round(route.avg * 100) / 100),
            'data-p95': String(Math.round(route.p95 * 100) / 100),
            'data-max': String(Math.round(route.max * 100) / 100),
            'data-errors': String(route.errors),
          },
          el('td', { class: 'mono', text: route.route }),
          el('td', { class: 'mono', text: route.method }),
          el('td', { class: 'mono', text: String(route.count) }),
          el('td', { class: 'mono', text: perfMs(route.avg) }),
          el('td', { class: 'mono', text: perfMs(route.p95) }),
          el('td', { class: 'mono', text: perfMs(route.max) }),
          el('td', { class: 'mono', text: String(route.errors) }),
        ));
      }
      table.append(tbody);
      body.append(el('div', { class: 'profiler-table-wrap' }, table));
    }
    if (samples.length > 0) {
      const recent = samples.slice(-15).reverse();
      const list = el('div', { class: 'profiler-samples', id: 'profiler-samples' });
      for (const sample of recent) {
        list.append(el(
          'div',
          { class: `profiler-sample ${sample.ok ? 'is-ok' : 'is-error'}`, 'data-route': sample.route },
          el('span', { class: 'mono', text: new Date(sample.at).toLocaleTimeString('zh-CN', { hour12: false }) }),
          el('span', { class: 'mono', text: `${sample.method} ${sample.route}` }),
          el('span', { class: 'mono', text: perfMs(sample.ms) }),
          el('span', { class: 'mono', text: sample.ok ? 'OK' : 'ERR' }),
          el('span', { class: 'mono', text: `r${sample.revision}` }),
        ));
      }
      body.append(el('h3', { class: 'profiler-subhead', text: '最近采样（最新 15 条）' }));
      body.append(list);
    }
  }

  // ── P2-34 Jobs history: persistent client-side operation journal ───────────

  function loadJobsJournal() {
    try {
      const raw = JSON.parse(window.localStorage?.getItem(JOBS_STORAGE_KEY) || 'null');
      const list = Array.isArray(raw?.jobs) ? raw.jobs : [];
      state.jobs = list
        .filter((job) => job && typeof job.id === 'string' && typeof job.kind === 'string' && (job.status === 'success' || job.status === 'error'))
        .slice(0, 100);
    } catch {
      state.jobs = [];
    }
  }

  function saveJobsJournal() {
    try {
      window.localStorage?.setItem(JOBS_STORAGE_KEY, JSON.stringify({ version: 1, jobs: state.jobs.slice(0, 100) }));
    } catch {}
  }

  function recordJob(job) {
    const entry = {
      id: `job-${Date.now().toString(36)}-${++state.jobSeq}`,
      at: Date.now(),
      kind: String(job.kind ?? 'apply'),
      route: String(job.route ?? ''),
      method: String(job.method ?? 'POST'),
      status: job.status === 'error' ? 'error' : 'success',
      ms: Math.max(0, Math.round(Number(job.ms || 0) * 100) / 100),
      detail: String(job.detail ?? ''),
      revision_before: Number(job.revision_before ?? 0),
      revision_after: Number(job.revision_after ?? job.revision_before ?? 0),
    };
    state.jobs.unshift(entry);
    if (state.jobs.length > 100) state.jobs.length = 100;
    saveJobsJournal();
    if (state.drawerTab === 'jobs' && state.jobsRenderTimer === null) {
      state.jobsRenderTimer = setTimeout(() => {
        state.jobsRenderTimer = null;
        if (state.drawerTab === 'jobs') renderJobs();
      }, 150);
    }
  }

  function recordJobFromApi(method, url, body, ms, ok, revisionBefore) {
    const route = String(url ?? '').split('?')[0];
    const kind = JOB_ROUTE_KINDS[route];
    if (!kind) return;
    const before = Number(revisionBefore ?? 0);
    let detail = '';
    if (kind === 'apply' && Array.isArray(body?.ops)) detail = `${body.ops.length} 个操作`;
    else if (kind === 'checkpoint' && body?.label) detail = String(body.label);
    else if (kind === 'restore' && body?.id) detail = String(body.id);
    else if (kind === 'save-project' && body?.name) detail = `projects/${body.name}.json`;
    const after = ok && ['apply', 'undo', 'redo', 'restore'].includes(kind)
      ? (kind === 'undo' ? Math.max(0, before - 1) : before + 1)
      : before;
    recordJob({
      kind,
      route,
      method: String(method ?? 'POST').toUpperCase(),
      status: ok ? 'success' : 'error',
      ms,
      detail,
      revision_before: before,
      revision_after: after,
    });
  }

  function filteredJobs() {
    const status = String(state.jobsFilterStatus ?? 'all');
    const kind = String(state.jobsFilterKind ?? 'all');
    const list = state.jobs.filter((job) => {
      if (status !== 'all' && job.status !== status) return false;
      if (kind !== 'all' && job.kind !== kind) return false;
      return true;
    });
    return { all: state.jobs, list };
  }

  function clearJobsHistory() {
    state.jobs = [];
    saveJobsJournal();
    appendSystem('info', '已清空作业历史（本机 localStorage；服务端 metrics 不清零）。');
    renderJobs();
  }

  function renderJobs() {
    const body = els.jobsBody;
    if (!body) return;
    const jobs = state.jobs;
    const { list } = filteredJobs();
    const success = jobs.filter((job) => job.status === 'success').length;
    const errors = jobs.filter((job) => job.status === 'error').length;
    const latest = jobs[0] ?? null;
    if (els.jobsMeta) els.jobsMeta.textContent = `${jobs.length} 条 · 成功 ${success} · 失败 ${errors}`;
    body.replaceChildren();
    const stat = (name, label, value, note = '') => el(
      'div',
      { class: 'log-stat job-stat', 'data-job-stat': name, 'data-value': String(value), title: note },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'jobs-summary', id: 'jobs-summary' },
      el(
        'div',
        { class: 'log-stats jobs-stats' },
        stat('total', '作业总数', jobs.length, '本机持久化的操作作业记录（最多 100 条）'),
        stat('success', '成功', success),
        stat('error', '失败', errors),
        stat('last_ms', '最近耗时', latest ? `${Math.round(Number(latest.ms))} ms` : '—', latest ? `${latest.kind} · ${latest.route}` : '还没有作业'),
        stat('last_kind', '最近作业', latest ? (JOB_KIND_LABELS[latest.kind] ?? latest.kind) : '—', latest?.route ?? ''),
      ),
      el('p', {
        class: 'field-note',
        text: '作业历史 = 本机 localStorage 持久化的客户端操作作业日志（apply / undo / redo / restore / checkpoint / save-project；最多 100 条，刷新后保留）。不是服务端后台任务队列：无排队 / 取消 / 重试 / 进度；服务端 metrics 仍在「输出 / 作业」页。',
      }),
    ));
    const statusSelect = el('select', { id: 'jobs-status-filter', 'aria-label': '作业状态筛选' });
    for (const [value, label] of [['all', '全部状态'], ['success', '成功'], ['error', '失败']]) statusSelect.append(el('option', { value, text: label }));
    statusSelect.value = String(state.jobsFilterStatus ?? 'all');
    statusSelect.addEventListener('change', () => { state.jobsFilterStatus = statusSelect.value; renderJobs(); });
    const kindSelect = el('select', { id: 'jobs-kind-filter', 'aria-label': '作业类型筛选' });
    kindSelect.append(el('option', { value: 'all', text: '全部类型' }));
    for (const [value, label] of Object.entries(JOB_KIND_LABELS)) kindSelect.append(el('option', { value, text: `${label} (${value})` }));
    kindSelect.value = String(state.jobsFilterKind ?? 'all');
    kindSelect.addEventListener('change', () => { state.jobsFilterKind = kindSelect.value; renderJobs(); });
    body.append(el(
      'div',
      { class: 'log-filters jobs-toolbar' },
      statusSelect,
      kindSelect,
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'jobs-refresh',
        title: '仅重新渲染作业历史（不发送请求）',
        onclick: () => renderJobs(),
      }, '↻ 刷新'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'jobs-clear',
        title: '清空本机持久化的作业历史（服务端 metrics 不清零）',
        onclick: () => clearJobsHistory(),
      }, '清空作业历史'),
      el('span', { class: 'log-count mono', id: 'jobs-count', text: `显示 ${list.length} / 共 ${jobs.length} 条` }),
    ));
    if (list.length === 0) {
      body.append(el('p', {
        class: 'field-note', id: 'jobs-empty',
        text: jobs.length === 0
          ? '暂无作业记录。执行 apply / undo / redo / restore / checkpoint / save-project 后会自动记录，并保存在本机 localStorage。'
          : '没有匹配当前筛选的作业。',
      }));
      return;
    }
    const listNode = el('div', { class: 'jobs-list', id: 'jobs-list' });
    for (const job of list) {
      const kindLabel = JOB_KIND_LABELS[job.kind] ?? job.kind;
      const rev = job.revision_before === job.revision_after
        ? `r${job.revision_before}`
        : `r${job.revision_before}→r${job.revision_after}`;
      listNode.append(el(
        'div',
        {
          class: `job-row is-${job.status}`,
          'data-job-id': job.id,
          'data-kind': job.kind,
          'data-status': job.status,
          'data-ms': String(job.ms),
          'data-revision': `${job.revision_before}->${job.revision_after}`,
          title: `${job.method} ${job.route} · ${new Date(job.at).toLocaleString('zh-CN', { hour12: false })}`,
        },
        el('span', { class: 'job-time mono', text: new Date(job.at).toLocaleTimeString('zh-CN', { hour12: false }) }),
        el('span', { class: `job-kind mono is-${job.kind}`, text: `${kindLabel} · ${job.kind}` }),
        el('span', { class: `job-status mono is-${job.status}`, text: job.status === 'success' ? '成功' : '失败' }),
        el('span', { class: 'job-ms mono', text: `${Math.round(Number(job.ms))} ms` }),
        el('span', { class: 'job-rev mono', text: rev }),
        el('span', { class: 'job-detail', text: job.detail || job.route }),
      ));
    }
    body.append(listNode);
  }

  // ── P2-36 History tab: undo/redo state + checkpoints + job timeline ───────

  function renderHistory() {
    const body = els.historyBody;
    if (!body) return;
    const history = sceneHistory();
    const checkpoints = Array.isArray(state.sceneInfo?.checkpoints) ? state.sceneInfo.checkpoints : [];
    const timeline = state.jobs.filter((job) => ['apply', 'undo', 'redo', 'restore', 'checkpoint'].includes(job.kind)).slice(0, 30);
    const revision = Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0);
    const busy = Boolean(state.busy);
    if (state.checkpointRenameId && !checkpoints.some((cp) => cp.id === state.checkpointRenameId)) state.checkpointRenameId = null;
    if (state.checkpointDeleteArmed && !checkpoints.some((cp) => cp.id === state.checkpointDeleteArmed)) state.checkpointDeleteArmed = null;
    if (els.historyMeta) {
      els.historyMeta.textContent = `撤销深度 ${history.undo_depth ?? 0} · 可重做 ${history.can_redo ? '是' : '否'} · 检查点 ${checkpoints.length}`;
    }
    body.replaceChildren();
    const stat = (name, label, value, note = '') => el(
      'div',
      { class: 'log-stat history-stat', 'data-history-stat': name, 'data-value': String(value), title: note },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'history-summary', id: 'history-summary' },
      el(
        'div',
        { class: 'log-stats history-stats' },
        stat('undo_depth', '可撤销深度', Number(history.undo_depth ?? 0), '服务端 SceneStore.undo_stack 长度'),
        stat('can_undo', '可撤销', history.can_undo ? '是' : '否'),
        stat('can_redo', '可重做', history.can_redo ? '是' : '否'),
        stat('checkpoints', '检查点', checkpoints.length, '当前会话保存的快照'),
        stat('revision', '当前 revision', revision),
      ),
      el('p', {
        class: 'field-note',
        text: '撤销/重做由服务端 SceneStore 维护（仅快照栈 + can_undo/can_redo/undo_depth，无逐条标签）；检查点保存在当前服务端会话（打开新场景/加载项目会清空）。下方「操作时间线」来自本机 Jobs 日志（localStorage，最多 100 条，刷新保留），不是可跳到任意 revision 的服务端历史。',
      }),
    ));
    const undoBtn = el('button', {
      type: 'button', class: 'btn btn-sm btn-primary', id: 'history-undo-btn',
      disabled: busy || !history.can_undo,
      title: '撤销上一次变更（同顶部撤销 / Ctrl+Z）',
      onclick: () => void undoLast(),
    }, '↶ 撤销');
    const redoBtn = el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'history-redo-btn',
      disabled: busy || !history.can_redo,
      title: '重做上一次撤销（同顶部重做 / Ctrl+Y）',
      onclick: () => void redoLast(),
    }, '↷ 重做');
    const labelInput = el('input', {
      type: 'text', id: 'history-checkpoint-label', maxlength: '64', autocomplete: 'off', spellcheck: 'false',
      placeholder: '检查点标签（可选）', 'aria-label': '检查点标签',
    });
    const checkpointBtn = el('button', {
      type: 'button', class: 'btn btn-sm btn-ghost', id: 'history-checkpoint-btn',
      disabled: busy || !state.connected || !state.sceneInfo,
      title: '创建检查点（保存当前快照；可恢复）',
      onclick: () => void createCheckpoint(labelInput.value),
    }, '＋ 创建检查点');
    labelInput.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        event.preventDefault();
        if (!checkpointBtn.disabled) void createCheckpoint(labelInput.value);
      }
    });
    body.append(el(
      'div',
      { class: 'log-filters history-toolbar' },
      undoBtn, redoBtn, labelInput, checkpointBtn,
      el('span', { class: 'field-note', text: '撤销 / 重做 / 检查点恢复都会写服务端审计日志与 Jobs 时间线' }),
    ));
    body.append(el('h3', { class: 'history-subhead', text: '检查点（Checkpoints）' }));
    if (checkpoints.length === 0) {
      body.append(el('p', { class: 'field-note', id: 'history-checkpoint-empty', text: '暂无检查点。在上方输入标签并点击「＋ 创建检查点」，保存当前场景快照。' }));
    } else {
      const cpList = el('div', { class: 'history-checkpoint-list', id: 'history-checkpoint-list' });
      for (const cp of checkpoints) {
        const cpId = String(cp.id ?? '');
        const armed = state.checkpointDeleteArmed === cpId;
        const row = el(
          'div',
          { class: `history-checkpoint${state.checkpointRenameId === cpId ? ' is-renaming' : ''}`, 'data-checkpoint-id': cpId },
          el(
            'div',
            { class: 'history-checkpoint-main' },
            el('strong', { class: 'history-checkpoint-label', text: String(cp.label || cp.id || 'checkpoint') }),
            el('span', {
              class: 'history-checkpoint-meta mono',
              text: `${cp.id ?? '?'} · revision ${cp.revision ?? '?'} · generation ${cp.generation ?? '?'}${cp.created_at ? ` · ${cp.created_at}` : ''}`,
            }),
          ),
          el(
            'div',
            { class: 'history-checkpoint-actions' },
            el('button', {
              type: 'button', class: 'btn btn-xs btn-ghost history-checkpoint-restore', 'data-checkpoint-id': cpId,
              disabled: busy,
              title: '恢复该检查点快照（revision 前进，可 undo）',
              onclick: () => void restoreCheckpoint(cp.id),
            }, '恢复'),
            el('button', {
              type: 'button', class: 'btn btn-xs btn-ghost history-checkpoint-rename', 'data-checkpoint-id': cpId,
              disabled: busy || state.checkpointRenameId === cpId,
              title: '重命名该检查点标签（仅 label；不改快照/顺序/revision/generation/undo）',
              onclick: () => beginCheckpointRename(cpId),
            }, '重命名'),
            el('button', {
              type: 'button', class: `btn btn-xs ${armed ? 'btn-danger' : 'btn-ghost'} history-checkpoint-delete`, 'data-checkpoint-id': cpId,
              disabled: busy,
              title: armed
                ? '再次点击确认删除该检查点（不可恢复；不改场景/revision/generation/undo）'
                : '删除该检查点快照（两步确认；不可恢复；不改场景/revision/generation/undo）',
              onclick: () => requestDeleteCheckpoint(cpId),
            }, armed ? '确认删除' : '删除'),
          ),
        );
        if (state.checkpointRenameId === cpId) {
          const input = el('input', {
            type: 'text', id: 'history-checkpoint-rename-input', class: 'history-checkpoint-rename-input',
            maxlength: '120', autocomplete: 'off', spellcheck: 'false',
            value: String(cp.label || ''), 'aria-label': `检查点 ${cpId} 新标签`,
            placeholder: '新标签（1–120 字符）',
            onkeydown: (event) => {
              if (event.key === 'Escape') {
                event.preventDefault();
                cancelCheckpointRename();
              }
            },
          });
          const form = el(
            'form',
            { class: 'history-checkpoint-rename-form', id: 'history-checkpoint-rename-form' },
            input,
            el('button', { type: 'submit', class: 'btn btn-xs btn-primary', id: 'history-checkpoint-rename-save' }, '保存'),
            el('button', { type: 'button', class: 'btn btn-xs btn-ghost', id: 'history-checkpoint-rename-cancel', onclick: () => cancelCheckpointRename() }, '取消'),
          );
          form.addEventListener('submit', (event) => {
            event.preventDefault();
            void renameCheckpoint(cpId, input.value);
          });
          row.append(form);
        }
        cpList.append(row);
      }
      body.append(cpList);
      if (state.checkpointRenameId) {
        setTimeout(() => {
          const input = document.querySelector('#history-checkpoint-rename-input');
          input?.focus?.();
          input?.select?.();
        }, 0);
      }
    }
    body.append(el('p', { class: 'scene-error', id: 'history-checkpoint-error', hidden: true }));
    body.append(el('h3', { class: 'history-subhead', text: '操作时间线（最近 30 条；来自 Jobs 日志）' }));
    if (timeline.length === 0) {
      body.append(el('p', { class: 'field-note', id: 'history-empty', text: '暂无历史操作记录。执行 apply / undo / redo / restore / checkpoint 后会出现（来自本机 Jobs 日志）。' }));
    } else {
      const list = el('div', { class: 'history-list', id: 'history-list' });
      for (const job of timeline) {
        const kindLabel = JOB_KIND_LABELS[job.kind] ?? job.kind;
        const rev = job.revision_before === job.revision_after ? `r${job.revision_before}` : `r${job.revision_before}→r${job.revision_after}`;
        list.append(el(
          'div',
          {
            class: `history-row is-${job.status}`,
            'data-kind': job.kind,
            'data-status': job.status,
            'data-revision': `${job.revision_before}->${job.revision_after}`,
          },
          el('span', { class: 'mono', text: new Date(job.at).toLocaleTimeString('zh-CN', { hour12: false }) }),
          el('span', { class: `mono history-kind is-${job.kind}`, text: `${kindLabel} · ${job.kind}` }),
          el('span', { class: 'mono', text: job.status === 'success' ? '成功' : '失败' }),
          el('span', { class: 'mono history-rev', text: rev }),
          el('span', { class: 'history-detail', text: job.detail || job.route }),
        ));
      }
      body.append(list);
    }
  }

  // ── P2-38 Activity tab: session feed of prompts / assistant / system ─────

  function recordActivity(kind, level, text, { code = '' } = {}) {
    const value = String(text ?? '').trim();
    if (!value) return;
    state.activity.push({ id: ++state.activitySeq, at: Date.now(), kind, level, text: value, code: code ? String(code) : '' });
    if (state.activity.length > 200) state.activity.splice(0, state.activity.length - 200);
    if (state.drawerTab === 'activity') renderActivity();
  }

  function renderActivity() {
    const body = els.activityBody;
    if (!body) return;
    const all = Array.isArray(state.activity) ? state.activity : [];
    const count = (predicate) => all.filter(predicate).length;
    const stats = {
      total: all.length,
      prompts: count((entry) => entry.kind === 'prompt'),
      assistants: count((entry) => entry.kind === 'assistant'),
      systems: count((entry) => entry.kind === 'system'),
      errors: count((entry) => entry.level === 'error'),
      revision: Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0),
    };
    const filterDefs = [['all', '全部'], ['prompt', '提示'], ['assistant', '助手'], ['system', '系统'], ['error', '错误']];
    const filter = filterDefs.some(([value]) => value === state.activityFilter) ? state.activityFilter : 'all';
    if (els.activityMeta) {
      els.activityMeta.textContent = `活动 ${stats.total} · 提示 ${stats.prompts} · 助手 ${stats.assistants} · 系统 ${stats.systems} · 错误 ${stats.errors}`;
    }
    body.replaceChildren();
    const stat = (name, label, value, note = '') => el(
      'div',
      { class: 'log-stat activity-stat', 'data-activity-stat': name, 'data-value': String(value), title: note },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'activity-summary', id: 'activity-summary' },
      el(
        'div',
        { class: 'log-stats activity-stats' },
        stat('total', '活动', stats.total, '本会话活动条数（最多保留 200 条）'),
        stat('prompts', '提示', stats.prompts),
        stat('assistants', '助手', stats.assistants),
        stat('systems', '系统', stats.systems),
        stat('errors', '错误', stats.errors),
        stat('revision', '当前 revision', stats.revision),
      ),
      el('p', {
        class: 'field-note',
        text: '本会话活动流：用户提示 / 助手回复 / 系统事件（含 apply、undo、检查点等反馈）。不持久化——刷新页面即清空；操作级持久记录见作业历史 / Jobs（本机 localStorage），服务端审计日志见输出 / 作业。清空本活动流不影响对话、Jobs 或场景。',
      }),
    ));
    const toolbar = el('div', { class: 'log-filters activity-toolbar' });
    for (const [value, label] of filterDefs) {
      const button = el('button', {
        type: 'button', class: `btn btn-sm btn-ghost activity-filter${filter === value ? ' is-on' : ''}`,
        'data-activity-filter': value, 'aria-pressed': String(filter === value),
      }, label);
      button.addEventListener('click', () => {
        state.activityFilter = value;
        renderActivity();
      });
      toolbar.append(button);
    }
    toolbar.append(
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'activity-clear-btn', disabled: all.length === 0,
        title: '仅清空本会话活动流；不影响对话、Jobs 或场景',
        onclick: () => { state.activity = []; renderActivity(); },
      }, '清空活动'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'activity-open-jobs',
        title: '打开作业历史 / Jobs（本机持久操作日志）',
        onclick: () => setDrawerTab('jobs'),
      }, '作业历史'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'activity-open-logs',
        title: '打开输出 / 作业（服务端审计日志）',
        onclick: () => setDrawerTab('logs'),
      }, '输出日志'),
      el('span', { class: 'field-note', text: '最新在前 · 最多显示最近 100 条' }),
    );
    body.append(toolbar);
    const filtered = all.filter((entry) => {
      if (filter === 'all') return true;
      if (filter === 'error') return entry.level === 'error';
      return entry.kind === filter;
    });
    const shown = filtered.slice(-100).reverse();
    if (shown.length === 0) {
      body.append(el('p', {
        class: 'field-note', id: 'activity-empty',
        text: all.length === 0
          ? '暂无活动。发送提示或在视口操作后会出现用户 / 助手 / 系统事件（本会话，刷新清空）。'
          : `没有匹配的活动（筛选：${filterDefs.find(([value]) => value === filter)?.[1] ?? filter}）。`,
      }));
      return;
    }
    const kindLabels = { prompt: '用户提示', assistant: '助手回复', system: '系统' };
    const list = el('div', { class: 'activity-list', id: 'activity-list' });
    for (const entry of shown) {
      list.append(el(
        'div',
        {
          class: `activity-row is-${entry.kind} level-${entry.level}`,
          'data-activity-id': String(entry.id), 'data-kind': entry.kind, 'data-level': entry.level,
        },
        el('span', { class: 'mono activity-time', text: new Date(entry.at).toLocaleTimeString('zh-CN', { hour12: false }) }),
        el('span', { class: `activity-kind is-${entry.kind}`, text: kindLabels[entry.kind] ?? entry.kind }),
        el('span', { class: 'activity-text' }, entry.text, entry.code ? el('span', { class: 'sys-code mono', text: entry.code }) : null),
      ));
    }
    body.append(list);
  }

  // ── P2-39 Content Library: read-only scenes / projects / assets ──────────

  async function loadContent(force = false) {
    if (state.contentLoading) return;
    if (!force && state.contentLoaded) return;
    state.contentLoading = true;
    state.contentAttempted = true;
    state.contentError = null;
    state.contentLoaded = false;
    if (state.drawerTab === 'content') renderContent();
    try {
      const [scenesPayload, projectsPayload, assetsPayload] = await Promise.all([
        api('GET', '/api/scenes'),
        api('GET', '/api/projects'),
        api('GET', '/api/assets'),
      ]);
      state.contentScenes = Array.isArray(scenesPayload?.scenes) ? scenesPayload.scenes : [];
      state.contentProjects = Array.isArray(projectsPayload?.projects) ? projectsPayload.projects : [];
      state.contentAssets = Array.isArray(assetsPayload?.assets) ? assetsPayload.assets : [];
      state.contentLoaded = true;
    } catch (error) {
      state.contentError = error instanceof ApiError ? error.message : String(error?.message || error);
    } finally {
      state.contentLoading = false;
      if (state.drawerTab === 'content') renderContent();
    }
  }

  function renderContent() {
    const body = els.contentBody;
    if (!body) return;
    const tabDefs = [['scenes', '场景'], ['projects', '项目'], ['assets', '资产']];
    const tab = tabDefs.some(([value]) => value === state.contentTab) ? state.contentTab : 'scenes';
    const totals = {
      scenes: state.contentScenes.length,
      projects: state.contentProjects.length,
      assets: state.contentAssets.length,
    };
    if (els.contentMeta) {
      els.contentMeta.textContent = state.contentLoaded
        ? `场景 ${totals.scenes} · 项目 ${totals.projects} · 资产 ${totals.assets}`
        : (state.contentLoading ? '读取中…' : '—');
    }
    if (!state.contentLoaded) {
      body.replaceChildren();
      if (state.contentLoading || !state.contentAttempted) {
        body.append(el('p', { class: 'scene-hint', id: 'content-loading', text: '正在读取 /api/scenes · /api/projects · /api/assets…' }));
        if (!state.contentLoading && !state.contentAttempted) void loadContent();
      } else {
        body.append(el('p', { class: 'scene-hint warn', id: 'content-error', text: `内容库不可用：${state.contentError ?? '未知错误'}` }));
        body.append(el('button', { type: 'button', class: 'btn btn-sm', id: 'content-retry', onclick: () => void loadContent(true) }, '重试读取'));
      }
      return;
    }
    body.replaceChildren();
    const stat = (name, label, value) => el(
      'div',
      { class: 'log-stat content-stat', 'data-content-stat': name, 'data-value': String(value) },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'content-summary', id: 'content-summary' },
      el(
        'div',
        { class: 'log-stats content-stats' },
        stat('scenes', '内置场景', totals.scenes),
        stat('projects', '保存项目', totals.projects),
        stat('assets', '资产', totals.assets),
        stat('revision', '当前 revision', Number(state.sceneInfo?.revision ?? state.server?.revision ?? 0)),
      ),
      el('p', {
        class: 'field-note',
        text: '内容库为只读浏览（GET /api/scenes · /api/projects · /api/assets）：场景可「加载场景」、项目可「打开项目」（都会开启新会话并刷新页面）；资产只显示元数据，不读取模型/图片、不上传、不导入、不编辑/删除。不是 Talos 的共享库 / 云 cache / 缩略图浏览。',
      }),
    ));
    const tabs = el('div', { class: 'content-tabs', role: 'tablist', 'aria-label': '内容库类型' });
    for (const [value, label] of tabDefs) {
      const button = el('button', {
        type: 'button', role: 'tab', class: `content-tab${tab === value ? ' is-on' : ''}`,
        'data-content-tab': value, 'aria-selected': String(tab === value),
      }, `${label} ${totals[value]}`);
      button.addEventListener('click', () => {
        state.contentTab = value;
        state.contentQuery = '';
        renderContent();
      });
      tabs.append(button);
    }
    const searchInput = el('input', {
      type: 'search', id: 'content-search', placeholder: '搜索标题 / 文件名 / 路径…',
      'aria-label': '搜索内容库', autocomplete: 'off', spellcheck: 'false',
    });
    searchInput.value = String(state.contentQuery ?? '');
    searchInput.addEventListener('input', () => {
      state.contentQuery = searchInput.value;
      renderContent();
      const next = document.querySelector('#content-search');
      if (next) {
        next.focus();
        try { next.setSelectionRange(next.value.length, next.value.length); } catch {}
      }
    });
    const toolbar = el('div', { class: 'log-filters content-toolbar' }, tabs, searchInput);
    if (tab === 'assets') {
      const kinds = Array.from(new Set(state.contentAssets.map((item) => String(item.kind ?? 'other')))).sort();
      if (state.contentAssetKind !== 'all' && !kinds.includes(state.contentAssetKind)) state.contentAssetKind = 'all';
      const kindSelect = el('select', { id: 'content-kind', 'aria-label': '资产类型' });
      kindSelect.append(el('option', { value: 'all', text: '全部类型' }));
      for (const kind of kinds) kindSelect.append(el('option', { value: kind, text: kind }));
      kindSelect.value = state.contentAssetKind;
      kindSelect.addEventListener('change', () => {
        state.contentAssetKind = kindSelect.value;
        renderContent();
      });
      toolbar.append(kindSelect);
    }
    toolbar.append(
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'content-refresh',
        title: '重新读取 /api/scenes、/api/projects、/api/assets',
        disabled: state.contentLoading,
        onclick: () => void loadContent(true),
      }, '↻ 刷新'),
      el('span', { class: 'log-count mono', id: 'content-count' }),
    );
    body.append(toolbar);
    const query = String(state.contentQuery ?? '').trim().toLowerCase();
    const includes = (values) => values.some((value) => String(value ?? '').toLowerCase().includes(query));
    let allItems = [];
    let filtered = [];
    if (tab === 'scenes') {
      allItems = state.contentScenes;
      filtered = allItems.filter((item) => !query || includes([item.title, item.file, item.path]));
    } else if (tab === 'projects') {
      allItems = state.contentProjects;
      filtered = allItems.filter((item) => !query || includes([item.name, item.title, item.file, item.path]));
    } else {
      allItems = state.contentAssets;
      filtered = allItems.filter((item) => (state.contentAssetKind === 'all' || String(item.kind ?? 'other') === state.contentAssetKind)
        && (!query || includes([item.file_name, item.path, item.kind])));
    }
    const limit = tab === 'assets' ? 100 : 500;
    const shown = filtered.slice(0, limit);
    const countEl = body.querySelector('#content-count');
    if (countEl) countEl.textContent = `显示 ${shown.length} / 匹配 ${filtered.length} / 共 ${allItems.length}`;
    if (shown.length === 0) {
      body.append(el('p', {
        class: 'field-note', id: 'content-empty',
        text: filtered.length === 0 && allItems.length > 0
          ? '没有匹配的内容；清空搜索或切换类型后再试。'
          : (tab === 'projects' ? '还没有保存的项目。可在顶部「项目…」或「另存为项目」创建，然后回到这里打开。' : '暂无内容。'),
      }));
      return;
    }
    const list = el('div', { class: 'content-list', id: 'content-list' });
    const kb = (bytes) => `${(Number(bytes || 0) / 1024).toFixed(1)} KB`;
    if (tab === 'scenes') {
      const currentFile = String(state.server?.scene_summary?.id ?? '').split('/').pop();
      for (const item of shown) {
        const isCurrent = item.file === currentFile;
        list.append(el(
          'div',
          {
            class: `content-item${isCurrent ? ' is-current' : ''}`,
            'data-content-kind': 'scene', 'data-content-path': item.path,
            'data-content-title': item.title,
          },
          el(
            'div',
            { class: 'content-item-main' },
            el('strong', { class: 'content-item-title' }, item.title, isCurrent ? el('span', { class: 'content-current-badge mono', text: '当前' }) : null),
            el('span', { class: 'content-item-meta mono', text: `${item.file} · ${item.entities} entities · ${item.materials} materials · ${kb(item.bytes)}` }),
          ),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost content-action', 'data-content-action': 'open-scene',
            disabled: Boolean(state.sceneOpening),
            title: `加载场景 ${item.title}（新会话，revision 0）`,
            onclick: (event) => void openBuiltinScene(item.path, event.currentTarget),
          }, isCurrent ? '重新加载' : '加载场景'),
        ));
      }
    } else if (tab === 'projects') {
      const currentId = String(state.server?.scene_summary?.id ?? '');
      for (const item of shown) {
        const isCurrent = currentId === item.path || currentId === `projects/${item.file}` || currentId === `projects/${item.name}.json`;
        list.append(el(
          'div',
          {
            class: `content-item${isCurrent ? ' is-current' : ''}`,
            'data-content-kind': 'project', 'data-content-path': item.path, 'data-content-title': item.name,
          },
          item.thumbnail
            ? el('img', {
              class: 'content-project-thumb', alt: `${item.name} 缩略图`, loading: 'lazy', decoding: 'async',
              src: `${item.thumbnail}&v=${Number(item.modified_unix ?? 0)}`,
            })
            : el('span', { class: 'content-project-thumb content-project-thumb-empty mono', text: 'NO THUMB' }),
          el(
            'div',
            { class: 'content-item-main' },
            el('strong', { class: 'content-item-title' }, item.name, isCurrent ? el('span', { class: 'content-current-badge mono', text: '当前' }) : null),
            el('span', { class: 'content-item-meta mono', text: `${item.title ?? ''} · projects/${item.file} · ${item.entities} entities · ${item.materials} materials · ${kb(item.bytes)}` }),
          ),
          el('button', {
            type: 'button', class: 'btn btn-xs btn-ghost content-action', 'data-content-action': 'open-project',
            disabled: Boolean(state.sceneOpening),
            title: `打开项目 ${item.name}（新会话，revision 0）`,
            onclick: (event) => void openSavedProject(item.name, event.currentTarget),
          }, '打开项目'),
        ));
      }
    } else {
      for (const item of shown) {
        const details = [item.kind ?? 'other', item.is_nx ? 'NX' : 'built-in', kb(item.bytes)];
        if (Number.isFinite(Number(item.meshes))) details.push(`${item.meshes} meshes`);
        if (Number.isFinite(Number(item.nodes))) details.push(`${item.nodes} nodes`);
        if (Number.isFinite(Number(item.materials))) details.push(`${item.materials} materials`);
        list.append(el(
          'div',
          {
            class: 'content-item content-asset',
            'data-content-kind': 'asset', 'data-content-path': item.path, 'data-asset-kind': String(item.kind ?? 'other'),
            'data-content-title': item.file_name ?? item.path,
          },
          el(
            'div',
            { class: 'content-item-main' },
            el('strong', { class: 'content-item-title', text: item.file_name ?? item.path }),
            el('span', { class: 'content-item-meta mono', text: details.join(' · ') }),
            el('span', { class: 'content-item-path mono', text: item.path }),
          ),
          el('span', { class: 'content-item-badge mono', text: '只读' }),
        ));
      }
    }
    body.append(list);
    if (tab === 'assets' && filtered.length > shown.length) {
      body.append(el('p', { class: 'field-note', id: 'content-limit-note', text: `仅显示前 ${shown.length} 条（匹配 ${filtered.length} 条）；输入搜索或选择类型可缩小范围。` }));
    }
  }

  // ── P2-40 Library: visual texture previews + model metadata ───────────────

  async function loadLibrary(force = false) {
    if (state.libraryLoading) return;
    if (!force && state.libraryLoaded) return;
    state.libraryLoading = true;
    state.libraryAttempted = true;
    state.libraryError = null;
    state.libraryLoaded = false;
    if (state.drawerTab === 'library') renderLibrary();
    try {
      const payload = await api('GET', '/api/assets');
      state.libraryAssets = Array.isArray(payload?.assets) ? payload.assets : [];
      state.libraryLoaded = true;
      if (state.librarySelected && !state.libraryAssets.some((item) => item.path === state.librarySelected)) state.librarySelected = null;
    } catch (error) {
      state.libraryError = error instanceof ApiError ? error.message : String(error?.message || error);
    } finally {
      state.libraryLoading = false;
      if (state.drawerTab === 'library') renderLibrary();
    }
  }

  function renderLibrary() {
    const body = els.libraryBody;
    if (!body) return;
    const assets = Array.isArray(state.libraryAssets) ? state.libraryAssets : [];
    const textures = assets.filter((item) => item.kind === 'texture').length;
    const models = assets.filter((item) => item.kind === 'model').length;
    if (els.libraryMeta) {
      els.libraryMeta.textContent = state.libraryLoaded
        ? `贴图 ${textures} · 模型 ${models} · 素材 ${assets.length}`
        : (state.libraryLoading ? '读取中…' : '—');
    }
    if (!state.libraryLoaded) {
      body.replaceChildren();
      if (state.libraryLoading || !state.libraryAttempted) {
        body.append(el('p', { class: 'scene-hint', id: 'library-loading', text: '正在读取 /api/assets…' }));
        if (!state.libraryLoading && !state.libraryAttempted) void loadLibrary();
      } else {
        body.append(el('p', { class: 'scene-hint warn', id: 'library-error', text: `资源库不可用：${state.libraryError ?? '未知错误'}` }));
        body.append(el('button', { type: 'button', class: 'btn btn-sm', id: 'library-retry', onclick: () => void loadLibrary(true) }, '重试读取'));
      }
      return;
    }
    body.replaceChildren();
    const stat = (name, label, value) => el(
      'div',
      { class: 'log-stat library-stat', 'data-library-stat': name, 'data-value': String(value) },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'library-summary', id: 'library-summary' },
      el(
        'div',
        { class: 'log-stats library-stats' },
        stat('textures', '贴图', textures),
        stat('models', '模型', models),
        stat('total', '素材合计', assets.length),
      ),
      el('p', {
        class: 'field-note',
        text: '资源库是本地 /api/assets 的只读可视化浏览：贴图用 /api/asset-file 显示缩略图与大图预览；模型只有元数据卡片（无 GLB 缩略图 / 3D 预览）；不上传、不导入、不编辑、不删除；不是 Talos 的共享库 / 云 cache；客户端分页每页 24。',
      }),
    ));
    const kindDefs = [['all', `全部 ${assets.length}`], ['texture', `贴图 ${textures}`], ['model', `模型 ${models}`]];
    const kind = kindDefs.some(([value]) => value === state.libraryKind) ? state.libraryKind : 'all';
    if (state.libraryKind !== kind) state.libraryKind = kind;
    const kindBar = el('div', { class: 'content-tabs library-kinds', role: 'tablist', 'aria-label': '资源类型' });
    for (const [value, label] of kindDefs) {
      const button = el('button', {
        type: 'button', role: 'tab', class: `content-tab library-kind${kind === value ? ' is-on' : ''}`,
        'data-library-kind': value, 'aria-selected': String(kind === value),
      }, label);
      button.addEventListener('click', () => {
        state.libraryKind = value;
        state.libraryPage = 0;
        renderLibrary();
      });
      kindBar.append(button);
    }
    const searchInput = el('input', {
      type: 'search', id: 'library-search', placeholder: '搜索文件名 / 路径…',
      'aria-label': '搜索资源库', autocomplete: 'off', spellcheck: 'false',
    });
    searchInput.value = String(state.libraryQuery ?? '');
    searchInput.addEventListener('input', () => {
      state.libraryQuery = searchInput.value;
      state.libraryPage = 0;
      renderLibrary();
      const next = document.querySelector('#library-search');
      if (next) {
        next.focus();
        try { next.setSelectionRange(next.value.length, next.value.length); } catch {}
      }
    });
    const toolbar = el(
      'div',
      { class: 'log-filters library-toolbar' },
      kindBar, searchInput,
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'library-refresh',
        title: '重新读取 /api/assets', disabled: state.libraryLoading,
        onclick: () => void loadLibrary(true),
      }, '↻ 刷新'),
      el('span', { class: 'log-count mono', id: 'library-count' }),
    );
    body.append(toolbar);
    const query = String(state.libraryQuery ?? '').trim().toLowerCase();
    const filtered = assets.filter((item) => {
      if (kind !== 'all' && String(item.kind ?? 'other') !== kind) return false;
      if (!query) return true;
      return [item.file_name, item.path].some((value) => String(value ?? '').toLowerCase().includes(query));
    });
    const pageSize = 24;
    const pages = Math.max(1, Math.ceil(filtered.length / pageSize));
    const page = Math.max(0, Math.min(pages - 1, Number(state.libraryPage) || 0));
    state.libraryPage = page;
    const shown = filtered.slice(page * pageSize, (page + 1) * pageSize);
    const countEl = body.querySelector('#library-count');
    if (countEl) countEl.textContent = `显示 ${shown.length} / 匹配 ${filtered.length} / 共 ${assets.length}`;
    const prevBtn = el('button', {
      type: 'button', class: 'btn btn-xs btn-ghost', id: 'library-prev', disabled: page <= 0,
      title: '上一页', onclick: () => { state.libraryPage = Math.max(0, page - 1); renderLibrary(); },
    }, '‹ 上一页');
    const nextBtn = el('button', {
      type: 'button', class: 'btn btn-xs btn-ghost', id: 'library-next', disabled: page >= pages - 1,
      title: '下一页', onclick: () => { state.libraryPage = Math.min(pages - 1, page + 1); renderLibrary(); },
    }, '下一页 ›');
    body.append(el(
      'div',
      { class: 'library-pager' },
      prevBtn,
      el('span', { class: 'mono', id: 'library-page', text: `第 ${page + 1} / ${pages} 页 · 每页 ${pageSize}` }),
      nextBtn,
      el('span', { class: 'field-note', text: '贴图卡片使用 /api/asset-file 仅读取图片；点击卡片在右侧预览' }),
    ));
    if (shown.length === 0) {
      body.append(el('p', { class: 'field-note', id: 'library-empty', text: '没有匹配的资源；清空搜索或切换类型后再试。' }));
      return;
    }
    const kb = (bytes) => `${(Number(bytes || 0) / 1024).toFixed(1)} KB`;
    const grid = el('div', { class: 'library-grid', id: 'library-grid' });
    for (const item of shown) {
      const isTexture = item.kind === 'texture';
      const selected = state.librarySelected === item.path;
      const card = el('button', {
        type: 'button',
        class: `library-card${isTexture ? ' is-texture' : ' is-model'}${selected ? ' is-selected' : ''}`,
        'data-library-kind': String(item.kind ?? 'other'), 'data-library-path': item.path,
        'data-library-title': item.file_name ?? item.path,
        'aria-pressed': String(selected), title: item.path,
        onclick: () => { state.librarySelected = item.path; renderLibrary(); },
      });
      if (isTexture) {
        const img = el('img', {
          class: 'library-thumb', alt: item.file_name ?? item.path,
          loading: 'lazy', decoding: 'async',
          src: `/api/asset-file?path=${encodeURIComponent(item.path)}`,
        });
        img.addEventListener('error', () => img.classList.add('is-broken'));
        card.append(el('span', { class: 'library-thumb-wrap' }, img));
      } else {
        card.append(el('span', { class: 'library-thumb-wrap library-model-icon mono', text: '◈' }));
      }
      card.append(
        el('span', { class: 'library-card-name', text: item.file_name ?? item.path }),
        el('span', { class: 'library-card-meta mono', text: `${isTexture ? 'TEXTURE' : 'MODEL'} · ${kb(item.bytes)}` }),
      );
      grid.append(card);
    }
    const selected = assets.find((item) => item.path === state.librarySelected) ?? null;
    const preview = el('aside', { class: 'library-preview', id: 'library-preview' });
    if (!selected) {
      preview.append(el('p', { class: 'field-note', id: 'library-preview-empty', text: '点击贴图或模型卡片查看预览。贴图显示大图；模型只显示元数据（无 GLB 缩略图 / 3D 预览）。' }));
    } else {
      preview.append(el(
        'div',
        { class: 'library-preview-head' },
        el('strong', { class: 'library-preview-title', id: 'library-preview-title', text: selected.file_name ?? selected.path }),
        el('span', { class: 'chip chip-soft mono', id: 'library-preview-kind', text: String(selected.kind ?? 'other') }),
      ));
      if (selected.kind === 'texture') {
        preview.append(el('img', {
          class: 'library-preview-image', id: 'library-preview-image',
          alt: selected.file_name ?? selected.path,
          src: `/api/asset-file?path=${encodeURIComponent(selected.path)}`,
        }));
      } else {
        preview.append(el(
          'div',
          { class: 'library-preview-model', id: 'library-preview-model' },
          el('span', { class: 'library-model-icon big mono', text: '◈' }),
          el('span', { text: '模型不在此预览（无 GLB 缩略图 / 3D 预览）' }),
        ));
      }
      const details = [`kind ${selected.kind ?? 'other'}`, selected.is_nx ? 'NX' : 'built-in', kb(selected.bytes)];
      if (Number.isFinite(Number(selected.meshes))) details.push(`${selected.meshes} meshes`);
      if (Number.isFinite(Number(selected.nodes))) details.push(`${selected.nodes} nodes`);
      if (Number.isFinite(Number(selected.materials))) details.push(`${selected.materials} materials`);
      preview.append(
        el('p', { class: 'library-preview-meta mono', id: 'library-preview-meta', text: details.join(' · ') }),
        el('p', { class: 'library-preview-path mono', id: 'library-preview-path', text: selected.path }),
      );
    }
    body.append(el('div', { class: 'library-main' }, grid, preview));
  }

  // ── P2-41 Animator tab: clip overview + keyframe lanes + playhead ────────

  function syncAnimatorPlayhead() {
    if (!els.animatorBody) return;
    const ctx = sequencerContext();
    if (!ctx) return;
    const duration = Math.max(Number(ctx.clip?.duration_s ?? 0), 0.001);
    const pct = Math.min(1, Math.max(0, sequencerTime() / duration)) * 100;
    for (const node of els.animatorBody.querySelectorAll('[data-animator-playhead]')) {
      node.style.left = `${pct}%`;
    }
    const readout = els.animatorBody.querySelector('#animator-time-readout');
    if (readout) {
      const frames = state.runtime?.frames?.length ?? state.runtime?.frame_count ?? 0;
      readout.textContent = `播放头 ${sequencerTime().toFixed(2)} s · 帧 ${Math.max(0, Math.round(Number(state.runtimeFrame ?? 0)))}/${Math.max(0, Number(frames) - 1)}`;
    }
  }

  function animatorCurveValue(keys, component, time) {
    if (!Array.isArray(keys) || keys.length === 0) return 0;
    const first = Number(keys[0]?.at ?? 0);
    if (time <= first) return Number(keys[0]?.value?.[component] ?? 0);
    for (let index = 0; index < keys.length - 1; index += 1) {
      const a = keys[index];
      const b = keys[index + 1];
      const aAt = Number(a?.at ?? 0);
      const bAt = Number(b?.at ?? aAt);
      if (time <= bAt) {
        const raw = Math.min(1, Math.max(0, (time - aAt) / Math.max(1e-6, bAt - aAt)));
        let u = raw;
        if (a?.easing === 'step') u = 0;
        else if (a?.easing === 'smooth') u = raw * raw * (3 - 2 * raw);
        const av = Number(a?.value?.[component] ?? 0);
        const bv = Number(b?.value?.[component] ?? av);
        return av + (bv - av) * u;
      }
    }
    const last = keys[keys.length - 1];
    return Number(last?.value?.[component] ?? 0);
  }

  function buildAnimatorCurves(ctx, duration) {
    const root = el('div', { class: 'animator-curves', id: 'animator-curves' });
    const names = ['x', 'y', 'z'];
    const colors = [GIZMO_COLORS.x, GIZMO_COLORS.y, GIZMO_COLORS.z];
    const W = 1000;
    const H = 140;
    const PAD = 8;
    const plotW = W - PAD * 2;
    const plotH = H - PAD * 2;
    if (ctx.tracks.length === 0) {
      root.append(el('p', { class: 'field-note', id: 'animator-curve-empty', text: '该片段没有轨道，无法绘制 F 曲线。' }));
      return root;
    }
    const componentDefs = [['all', '全部'], ['x', 'X'], ['y', 'Y'], ['z', 'Z']];
    if (!componentDefs.some(([value]) => value === state.animatorCurveComponent)) state.animatorCurveComponent = 'all';
    const componentRow = el(
      'div',
      { class: 'animator-curve-component-row' },
      el('span', { class: 'field-note', text: '编辑分量：' }),
      el('span', { class: 'field-note', text: '曲线重叠时先选具体分量再拖圆点' }),
    );
    for (const [value, label] of componentDefs) {
      const activeComponent = state.animatorCurveComponent === value;
      const button = el('button', {
        type: 'button', role: 'tab',
        class: `content-tab animator-curve-component-btn${activeComponent ? ' is-on' : ''}`,
        'data-animator-curve-component': value, 'aria-selected': String(activeComponent),
        id: `animator-curve-component-${value}`,
      }, label);
      button.addEventListener('click', () => {
        state.animatorCurveComponent = value;
        renderAnimator();
      });
      componentRow.insertBefore(button, componentRow.lastChild);
    }
    root.append(componentRow);
    ctx.tracks.forEach((track, tIdx) => {
      const keys = Array.isArray(track?.keys) ? track.keys : [];
      const selected = ctx.trackIndex === tIdx ? ctx.keyIndex : null;
      const header = el('div', { class: 'animator-curve-head' });
      const legend = el('div', { class: 'animator-curve-legend' });
      const stats = [];
      for (let component = 0; component < 3; component += 1) {
        const values = keys.map((key) => Number(key?.value?.[component] ?? 0)).filter(Number.isFinite);
        const min = values.length ? Math.min(...values) : 0;
        const max = values.length ? Math.max(...values) : 0;
        const span = max - min;
        const pad = span > 1e-9 ? span * 0.12 : 1;
        stats.push({ min, max, lo: min - pad, hi: max + pad });
        legend.append(el(
          'span',
          { class: 'animator-curve-legend-item' },
          el('i', { class: 'animator-curve-swatch', style: { background: colors[component] } }),
          `${names[component].toUpperCase()} ${min.toFixed(2)}..${max.toFixed(2)}`,
        ));
      }
      header.append(
        el('strong', { class: 'animator-curve-title', text: `${track?.target ?? '?'} · ${String(track?.property ?? '').replace('transform.', '')}` }),
        legend,
      );
      const svg = svgNode('svg', {
        class: 'animator-curve-svg', viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: 'none',
        role: 'img', 'aria-label': `${track?.target ?? '?'} ${String(track?.property ?? '').replace('transform.', '')} F 曲线`,
      });
      for (const ratio of [0, 0.25, 0.5, 0.75, 1]) {
        const x = PAD + ratio * plotW;
        svg.append(svgNode('line', {
          class: 'animator-curve-grid', x1: x, x2: x, y1: PAD, y2: H - PAD,
          stroke: '#2a3542', 'stroke-width': 1, 'vector-effect': 'non-scaling-stroke',
        }));
      }
      for (const ratio of [0, 0.5, 1]) {
        const y = PAD + ratio * plotH;
        svg.append(svgNode('line', {
          class: 'animator-curve-grid', x1: PAD, x2: W - PAD, y1: y, y2: y,
          stroke: '#2a3542', 'stroke-width': 1, 'vector-effect': 'non-scaling-stroke',
        }));
      }
      const samples = 64;
      for (let component = 0; component < 3; component += 1) {
        const { min, max, lo, hi } = stats[component];
        const range = Math.max(1e-9, hi - lo);
        const points = [];
        for (let index = 0; index <= samples; index += 1) {
          const time = (index / samples) * duration;
          const value = animatorCurveValue(keys, component, time);
          const x = PAD + (time / duration) * plotW;
          const y = PAD + (1 - (value - lo) / range) * plotH;
          points.push(`${index === 0 ? 'M' : 'L'} ${x.toFixed(2)} ${y.toFixed(2)}`);
        }
        svg.append(svgNode('path', {
          class: 'animator-curve-line', 'data-track-index': String(tIdx), 'data-component': names[component],
          'data-min': min, 'data-max': max, 'data-samples': String(samples + 1),
          d: points.join(' '), fill: 'none', stroke: colors[component], 'stroke-width': 1.8,
          'stroke-linejoin': 'round', 'stroke-linecap': 'round', 'vector-effect': 'non-scaling-stroke',
        }));
      }
      keys.forEach((key, kIdx) => {
        const at = Number(key?.at ?? 0);
        const keyX = PAD + (Math.min(1, Math.max(0, at / duration))) * plotW;
        const isSelected = selected === kIdx;
        for (let component = 0; component < 3; component += 1) {
          const { lo, hi } = stats[component];
          const range = Math.max(1e-9, hi - lo);
          const value = Number(key?.value?.[component] ?? 0);
          const y = PAD + (1 - (value - lo) / range) * plotH;
          svg.append(svgNode('circle', {
            class: `animator-curve-point${isSelected ? ' is-selected' : ''}`,
            'data-track-index': String(tIdx), 'data-key-index': String(kIdx), 'data-component': names[component],
            cx: keyX.toFixed(2), cy: y.toFixed(2), r: isSelected ? 4.5 : 2.8,
            fill: colors[component], stroke: '#0f151c', 'stroke-width': 1,
          }));
        }
      });
      if (selected !== null) {
        const key = keys[selected];
        const at = Number(key?.at ?? 0);
        const keyX = PAD + (Math.min(1, Math.max(0, at / duration))) * plotW;
        svg.append(svgNode('line', {
          class: 'animator-curve-keyline', x1: keyX.toFixed(2), x2: keyX.toFixed(2), y1: PAD, y2: H - PAD,
          stroke: '#ffcc66', 'stroke-width': 1, 'stroke-dasharray': '4 3', 'vector-effect': 'non-scaling-stroke',
        }));
      }
      keys.forEach((key, kIdx) => {
        const at = Number(key?.at ?? 0);
        const keyX = PAD + (Math.min(1, Math.max(0, at / duration))) * plotW;
        const isSelected = selected === kIdx;
        const band = svgNode('rect', {
          class: `animator-curve-keyband${isSelected ? ' is-selected' : ''}`,
          'data-track-index': String(tIdx), 'data-key-index': String(kIdx),
          x: (keyX - 16).toFixed(2), y: 0, width: 32, height: H,
          fill: 'transparent', style: 'cursor:pointer;pointer-events:all;',
        });
        band.addEventListener('click', () => {
          state.sequencer.trackIndex = tIdx;
          state.sequencer.keyIndex = kIdx;
          renderAnimator();
          void seekAnimatorTo(at);
        });
        svg.append(band);
      });
      keys.forEach((key, kIdx) => {
        const at = Number(key?.at ?? 0);
        const keyX = PAD + (Math.min(1, Math.max(0, at / duration))) * plotW;
        for (let component = 0; component < 3; component += 1) {
          if (state.animatorCurveComponent !== 'all' && names[component] !== state.animatorCurveComponent) continue;
          const { min, max, lo, hi } = stats[component];
          const range = Math.max(1e-9, hi - lo);
          const value = Number(key?.value?.[component] ?? 0);
          const y = PAD + (1 - (value - lo) / range) * plotH;
          const handle = svgNode('circle', {
            class: 'animator-curve-handle',
            'data-track-index': String(tIdx), 'data-key-index': String(kIdx), 'data-component': names[component],
            cx: keyX.toFixed(2), cy: y.toFixed(2), r: 9,
            fill: 'rgba(0,0,0,0)', stroke: 'none',
            style: 'cursor:ns-resize;pointer-events:all;',
          });
          attachAnimatorCurveHandleDrag(handle, {
            svg, wrapEl: null, trackIndex: tIdx, keyIndex: kIdx, component, at, value, min, max, lo, hi, duration,
          });
          svg.append(handle);
        }
      });
      const wrap = el(
        'div',
        { class: 'animator-curve-wrap' },
        svg,
        el('span', { class: 'animator-curve-playhead', 'data-animator-playhead': true }),
      );
      const axis = el(
        'div',
        { class: 'animator-curve-axis mono' },
        el('span', { text: '0.00s' }),
        el('span', { text: `${(duration / 2).toFixed(2)}s` }),
        el('span', { text: `${duration.toFixed(2)}s` }),
      );
      root.append(el(
        'div',
        { class: 'animator-curve-chart', 'data-track-index': String(tIdx), 'data-curve-target': String(track?.target ?? '') },
        header, wrap, axis,
      ));
    });
    return root;
  }

  function attachAnimatorCurveHandleDrag(handle, opts) {
    handle.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || state.busy) return;
      const { svg, trackIndex, keyIndex, component, at, value, lo, hi, duration } = opts;
      const wrap = svg.parentElement;
      if (!wrap) return;
      const rect = wrap.getBoundingClientRect();
      const startY = event.clientY;
      const startValue = Number(value);
      const range = Math.max(1e-9, hi - lo);
      const names = ['x', 'y', 'z'];
      const dot = svg.querySelector(`.animator-curve-point[data-track-index="${trackIndex}"][data-key-index="${keyIndex}"][data-component="${names[component]}"]`);
      let active = false;
      let lastValue = startValue;
      let tip = null;
      const setVisual = (nextValue) => {
        const y = 8 + (1 - (nextValue - lo) / range) * 124;
        handle.setAttribute('cy', y.toFixed(2));
        if (dot) dot.setAttribute('cy', y.toFixed(2));
      };
      const onMove = (moveEvent) => {
        const dy = moveEvent.clientY - startY;
        if (!active && Math.abs(dy) < 3) return;
        if (!active) {
          active = true;
          handle.classList.add('is-dragging');
          tip = el('span', { class: 'animator-curve-drag-tip mono' });
          wrap.append(tip);
        }
        if (moveEvent.cancelable) moveEvent.preventDefault();
        const dyUnits = dy * (140 / Math.max(1, rect.height));
        let nextValue = startValue - dyUnits * (range / 124);
        nextValue = Math.round(nextValue * 100) / 100;
        lastValue = nextValue;
        setVisual(nextValue);
        if (tip) {
          const keyX = 8 + Math.min(1, Math.max(0, at / duration)) * 984;
          tip.style.left = `${(keyX / 1000) * 100}%`;
          tip.style.top = `${((8 + (1 - (nextValue - lo) / range) * 124) / 140) * 100}%`;
          tip.textContent = `${['X', 'Y', 'Z'][component]} ${startValue.toFixed(2)} → ${nextValue.toFixed(2)}`;
        }
      };
      const cleanup = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        window.removeEventListener('pointercancel', onUp);
        handle.classList.remove('is-dragging');
        if (tip) tip.remove();
      };
      const onUp = () => {
        cleanup();
        if (!active) {
          state.sequencer.trackIndex = trackIndex;
          state.sequencer.keyIndex = keyIndex;
          renderAnimator();
          void seekAnimatorTo(at);
          return;
        }
        if (Math.abs(lastValue - startValue) < 0.005) {
          state.sequencer.trackIndex = trackIndex;
          state.sequencer.keyIndex = keyIndex;
          renderAnimator();
          return;
        }
        void sequencerCurveValue(trackIndex, keyIndex, component, lastValue);
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
      window.addEventListener('pointercancel', onUp);
    });
  }

  async function sequencerCurveValue(trackIndex, keyIndex, component, newValue) {
    const ctx = sequencerContext();
    if (!ctx?.clip) return;
    const track = ctx.tracks[trackIndex];
    const keys = Array.isArray(track?.keys) ? track.keys : [];
    if (!track || !keys[keyIndex] || ![0, 1, 2].includes(component)) return;
    const oldValues = Array.isArray(keys[keyIndex].value) ? keys[keyIndex].value.slice(0, 3).map(Number) : [0, 0, 0];
    const nextValues = oldValues.map((item, index) => (index === component ? Math.round(Number(newValue) * 100) / 100 : item));
    if (!nextValues.every(Number.isFinite) || Math.abs(nextValues[component] - oldValues[component]) < 0.005) {
      renderAnimator();
      return;
    }
    const newKeys = deepClone(keys);
    newKeys[keyIndex] = { ...newKeys[keyIndex], value: nextValues };
    state.sequencer.trackIndex = trackIndex;
    state.sequencer.keyIndex = keyIndex;
    const prop = String(track.property ?? '').replace('transform.', '');
    await sequencerCommitKeys(
      newKeys,
      keyIndex,
      `已拖动曲线 ${track.target} · ${prop} 关键帧 #${keyIndex + 1} ${['X', 'Y', 'Z'][component]}: ${oldValues[component].toFixed(2)} → ${nextValues[component].toFixed(2)}（apply 可 undo）`,
    );
  }

  function renderAnimator() {
    const body = els.animatorBody;
    if (!body) return;
    const scene = sceneData();
    const animations = isPlainObject(scene?.animations) ? scene.animations : {};
    const ids = Object.keys(animations);
    if (!scene) {
      if (els.animatorMeta) els.animatorMeta.textContent = '无场景';
      body.replaceChildren(el('p', { class: 'scene-hint', text: '正在读取场景…' }));
      return;
    }
    if (ids.length === 0) {
      if (els.animatorMeta) els.animatorMeta.textContent = '0 片段';
      body.replaceChildren();
      body.append(el('p', {
        class: 'scene-hint', id: 'animator-empty',
        text: '当前场景没有 animations 片段。打开 Animation Showcase 可查看 5 个片段的动画总览；关键帧编辑在 Sequencer。',
      }));
      body.append(el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'animator-open-scenes',
        onclick: () => setDrawerTab('content'),
      }, '打开内容库 / 场景'));
      return;
    }
    const ctx = sequencerContext();
    if (!ctx) return;
    const duration = Math.max(Number(ctx.clip?.duration_s ?? 0), 0.001);
    const fps = sequencerFps();
    const allKeys = ctx.tracks.reduce((sum, track) => sum + (Array.isArray(track?.keys) ? track.keys.length : 0), 0);
    const frames = state.runtime?.frames?.length ?? state.runtime?.frame_count ?? 0;
    if (els.animatorMeta) {
      els.animatorMeta.textContent = `${ids.length} 片段 · 当前 ${ctx.clipId} · ${duration.toFixed(2)} s · ${ctx.tracks.length} 轨道 · ${allKeys} 关键帧`;
    }
    body.replaceChildren();
    const stat = (name, label, value) => el(
      'div',
      { class: 'log-stat animator-stat', 'data-animator-stat': name, 'data-value': String(value) },
      el('span', { class: 'log-stat-label mono', text: label }),
      el('strong', { class: 'log-stat-value', text: String(value) }),
    );
    body.append(el(
      'div',
      { class: 'animator-summary', id: 'animator-summary' },
      el(
        'div',
        { class: 'log-stats animator-stats' },
        stat('clips', '片段', ids.length),
        stat('tracks', '轨道', ctx.tracks.length),
        stat('keys', '关键帧', allKeys),
        stat('duration', '时长 s', duration.toFixed(2)),
        stat('fps', 'fps', fps),
        stat('runtime_frames', 'runtime 帧', frames),
      ),
      el('p', {
        class: 'field-note',
        text: '动画总览：片段卡片 + 轨道/关键帧时间线或曲线（F-Curve）视图 + 播放头。点击关键帧查看值并把播放头定位到该时间；「在 Sequencer 编辑」打开完整关键帧编辑器（添加/删除/修改 at/值/easing）。播放/拖动会按需烘焙 runtime 预览帧（不是实时 60 fps）；此页不直接修改关键帧的规则仅适用于时间线视图；曲线视图可上下拖分量圆点改值（一次 CAS apply，可 undo），at/easing/增删键仍在 Sequencer。',
      }),
    ));
    const clipRow = el('div', { class: 'animator-clips', id: 'animator-clips', role: 'tablist', 'aria-label': '动画片段' });
    for (const id of ids) {
      const clip = animations[id];
      const tracks = Array.isArray(clip?.tracks) ? clip.tracks : [];
      const keys = tracks.reduce((sum, track) => sum + (Array.isArray(track?.keys) ? track.keys.length : 0), 0);
      const active = ctx.clipId === id;
      const button = el(
        'button',
        {
          type: 'button', role: 'tab', class: `animator-clip${active ? ' is-selected' : ''}`,
          'data-clip-id': id, 'aria-selected': String(active),
        },
        el('strong', { class: 'animator-clip-name', text: id }),
        el('span', { class: 'animator-clip-meta mono', text: `${Number(clip?.duration_s ?? 0).toFixed(2)} s · ${tracks.length} 轨道 · ${keys} 关键帧` }),
      );
      button.addEventListener('click', () => {
        state.sequencer = { clipId: id, trackIndex: 0, keyIndex: null };
        renderAnimator();
      });
      clipRow.append(button);
    }
    body.append(clipRow);
    const viewDefs = [['timeline', '时间线'], ['curves', '曲线 F-Curve']];
    const viewRow = el('div', { class: 'animator-view-row' }, el('span', { class: 'field-note', text: '视图：' }));
    for (const [value, label] of viewDefs) {
      const activeView = state.animatorView === value;
      const button = el('button', {
        type: 'button', role: 'tab', class: `content-tab animator-view-btn${activeView ? ' is-on' : ''}`,
        'data-animator-view': value, 'aria-selected': String(activeView), id: `animator-view-${value}`,
      }, label);
      button.addEventListener('click', () => {
        state.animatorView = value;
        renderAnimator();
      });
      viewRow.append(button);
    }
    body.append(viewRow);
    body.append(el(
      'div',
      { class: 'animator-toolbar' },
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'animator-play',
        title: '播放 / 烘焙 runtime 预览', onclick: () => { void onRuntimePlayClick(); },
      }, '▶ 播放'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'animator-pause', title: '暂停',
        onclick: () => { pauseRuntimePlayback(); syncAnimatorPlayhead(); },
      }, '⏸ 暂停'),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'animator-first', title: '回到首帧',
        onclick: () => { void seekAnimatorTo(0); },
      }, '⏮ 首帧'),
      el('span', { class: 'sequencer-time mono', id: 'animator-time-readout', text: '' }),
      el('button', {
        type: 'button', class: 'btn btn-sm btn-ghost', id: 'animator-open-sequencer',
        title: '打开 Sequencer 编辑当前片段/轨道/关键帧', onclick: () => setDrawerTab('sequencer'),
      }, '在 Sequencer 编辑 →'),
    ));
    if (!runtimeAvailable()) {
      body.append(el('p', { class: 'field-note', id: 'animator-runtime-note', text: '当前场景没有 runtime 预览：时间线仍可查看与定位选择；播放/拖动不可用。' }));
    }
    if (state.animatorView === 'curves') {
      body.append(buildAnimatorCurves(ctx, duration));
    } else {
    const ruler = el('div', { class: 'animator-ruler', id: 'animator-ruler' });
    for (const ratio of [0, 0.25, 0.5, 0.75, 1]) {
      ruler.append(el('span', { class: 'animator-tick mono', style: { left: `${ratio * 100}%` }, text: `${(duration * ratio).toFixed(2)}s` }));
    }
    ruler.append(el('span', { class: 'animator-playhead', 'data-animator-playhead': true }));
    ruler.addEventListener('click', (event) => {
      const rect = ruler.getBoundingClientRect();
      const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / Math.max(1, rect.width)));
      void seekAnimatorTo(ratio * duration);
    });
    body.append(el('div', { class: 'animator-lane animator-ruler-row' }, el('div', { class: 'animator-lane-label mono', text: '时间 / 轨道' }), ruler));
    ctx.tracks.forEach((track, tIdx) => {
      const keys = Array.isArray(track?.keys) ? track.keys : [];
      const lane = el('div', { class: 'animator-track', 'data-track-index': String(tIdx) });
      keys.forEach((key, kIdx) => {
        const at = Number(key?.at ?? 0);
        const pct = Math.min(100, Math.max(0, (at / duration) * 100));
        const selected = ctx.trackIndex === tIdx && ctx.keyIndex === kIdx;
        const keyButton = el('button', {
          type: 'button', class: `animator-key${selected ? ' is-selected' : ''}`,
          'data-track-index': String(tIdx), 'data-key-index': String(kIdx),
          'aria-label': `关键帧 ${kIdx + 1} @ ${at.toFixed(2)} s`,
          title: `${at.toFixed(2)} s · [${(key?.value ?? []).map((value) => Number(value).toFixed(2)).join(', ')}] · ${key?.easing ?? 'linear'}`,
          style: { left: `${pct}%` },
        });
        keyButton.addEventListener('click', (event) => {
          event.stopPropagation();
          state.sequencer.trackIndex = tIdx;
          state.sequencer.keyIndex = kIdx;
          renderAnimator();
          void seekAnimatorTo(at);
        });
        lane.append(keyButton);
      });
      lane.append(el('span', { class: 'animator-playhead', 'data-animator-playhead': true }));
      lane.addEventListener('click', (event) => {
        if (event.target?.closest?.('.animator-key')) return;
        const rect = lane.getBoundingClientRect();
        const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / Math.max(1, rect.width)));
        state.sequencer.trackIndex = tIdx;
        state.sequencer.keyIndex = null;
        renderAnimator();
        void seekAnimatorTo(ratio * duration);
      });
      body.append(el(
        'div',
        { class: 'animator-lane', 'data-animator-track-row': String(tIdx) },
        el(
          'div',
          { class: 'animator-lane-label' },
          el('strong', { text: track?.target ?? '?' }),
          el('span', { class: 'mono', text: String(track?.property ?? '').replace('transform.', '') }),
        ),
        lane,
      ));
    });
    }
    const key = ctx.keyIndex !== null && ctx.track ? ctx.track.keys?.[ctx.keyIndex] : null;
    const detail = el('div', { class: 'animator-key-detail', id: 'animator-key-detail' });
    if (key) {
      const at = Number(key.at ?? 0);
      const values = (Array.isArray(key.value) ? key.value : []).map((value) => Number(value).toFixed(2)).join(', ');
      const easing = key.easing ?? 'linear';
      detail.append(
        el('span', {
          id: 'animator-key-detail-text',
          text: `已选：${ctx.clipId} · ${ctx.track.target} · ${String(ctx.track.property).replace('transform.', '')} · 关键帧 #${ctx.keyIndex + 1} @ ${at.toFixed(2)} s · [${values}] · ${easing}`,
        }),
        el('button', {
          type: 'button', class: 'btn btn-xs btn-ghost', id: 'animator-edit-key',
          title: '在 Sequencer 中编辑选中的关键帧', onclick: () => setDrawerTab('sequencer'),
        }, '在 Sequencer 编辑 →'),
      );
    } else {
      detail.append(el('span', {
        id: 'animator-key-detail-text',
        text: state.animatorView === 'curves'
          ? '点击曲线上的关键帧标记查看值并定位选择；上下拖动分量圆点可改该分量值（曲线重叠时先选编辑分量；apply 可 undo）；在 Sequencer 中可改 at/easing/增删关键帧。'
          : '点击时间线上的关键帧查看值并定位播放头；在 Sequencer 中可添加/删除/修改关键帧。',
      }));
    }
    body.append(detail);
    syncAnimatorPlayhead();
  }

  function bindMenus() {
    for (const button of els.menuButtons) {
      button.addEventListener('click', (event) => {
        event.stopPropagation();
        openMenu(button.dataset.menu);
      });
    }
    document.addEventListener('click', (event) => {
      if (!state.menuOpen) return;
      if (els.menuPopover?.contains(event.target)) return;
      if (event.target.closest?.('.menu-btn')) return;
      closeMenus();
    });
    window.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && state.menuOpen) closeMenus();
      if ((event.ctrlKey || event.metaKey) && !event.altKey && String(event.key || '').toLowerCase() === 'a') {
        const target = event.target;
        const tag = target?.tagName?.toLowerCase?.() ?? '';
        if (tag !== 'input' && tag !== 'textarea' && tag !== 'select' && !target?.isContentEditable) {
          event.preventDefault();
          selectAllEntities();
        }
      }
      {
        const target = event.target;
        const tag = target?.tagName?.toLowerCase?.() ?? '';
        const typing = tag === 'input' || tag === 'textarea' || tag === 'select' || target?.isContentEditable;
        if (!typing && (event.ctrlKey || event.metaKey) && !event.altKey && String(event.key || '').toLowerCase() === 's') {
          event.preventDefault();
          void saveCurrentProjectFile();
        } else if (!typing && (event.ctrlKey || event.metaKey) && !event.altKey && String(event.key || '').toLowerCase() === 'd') {
          event.preventDefault();
          duplicateSelectedEntities();
        } else if (!typing && event.key === 'Delete') {
          event.preventDefault();
          triggerDeleteSelection();
        }
      }
    });
  }

  function bindDrawer() {
    for (const tab of els.drawerTabs) {
      tab.addEventListener('click', () => setDrawerTab(tab.dataset.drawerTab));
    }
    els.drawerToggle?.addEventListener('click', () => toggleDrawer());
    let drag = null;
    els.drawerResizer?.addEventListener('pointerdown', (event) => {
      if (event.button !== 0) return;
      const rect = els.drawer.getBoundingClientRect();
      drag = { startY: event.clientY, startHeight: rect.height, pointerId: event.pointerId };
      try { els.drawerResizer.setPointerCapture(event.pointerId); } catch {}
      els.drawer.classList.add('is-resizing');
      event.preventDefault();
    });
    els.drawerResizer?.addEventListener('pointermove', (event) => {
      if (!drag) return;
      const height = Math.max(120, Math.min(window.innerHeight * 0.62, drag.startHeight + (drag.startY - event.clientY)));
      els.drawer.style.height = `${Math.round(height)}px`;
      els.drawer.style.flex = '0 0 auto';
    });
    const endDrag = () => {
      if (!drag) return;
      try { els.drawerResizer?.releasePointerCapture(drag.pointerId); } catch {}
      drag = null;
      els.drawer.classList.remove('is-resizing');
    };
    els.drawerResizer?.addEventListener('pointerup', endDrag);
    els.drawerResizer?.addEventListener('pointercancel', endDrag);
    els.startCardClose?.addEventListener('click', () => {
      state.startCardDismissed = true;
      state.startCardForced = false;
      updateStartCard();
    });
    els.toolbarAssetsBtn?.addEventListener('click', () => setSceneTab('assets'));
    els.toolbarImportBtn?.addEventListener('click', () => setSceneTab('assets'));
    els.toolbarSettingsBtn?.addEventListener('click', () => setSceneTab('settings'));
  }

  function renderTopbar() {
    const summary = state.server?.scene_summary ?? {};
    els.sceneName.textContent = summary.title || '—';
    els.scenePath.textContent = typeof summary.id === 'string' ? summary.id.split('/').pop() : 'minimal_scene.json';

    const connState = state.loading && !state.server ? 'connecting' : state.connected && state.server ? 'online' : 'offline';
    els.connStatus.dataset.state = connState;
    els.connLabel.textContent = connState === 'connecting' ? '连接中…' : connState === 'online' ? '服务在线' : '服务离线';
    els.connStatus.title =
      connState === 'online'
        ? 'Studio 服务在线（本地）'
        : connState === 'connecting'
          ? '正在读取 /api/state…'
          : '无法连接 /api/state；点击刷新重试';

    const refreshBusy = state.busy === 'refresh';
    els.refreshBtn.dataset.busy = refreshBusy ? 'true' : 'false';
    els.refreshBtn.disabled = state.busy !== null;
    els.refreshLabel.textContent = refreshBusy ? (state.server ? '刷新中…' : '连接中…') : '刷新';

    const model = currentModel();
    const modelMode = model.provider === 'mock' ? 'mock' : (state.server?.model?.mode ?? model.provider ?? '—');
    els.statusModeChip.textContent = modelMode;
    els.statusModeChip.title = `${model.provider ?? '—'}/${model.model ?? '—'} · ${model.status ?? 'unknown'}`;
    els.viewportModelChip.textContent = `模型: ${model.provider === 'mock' ? 'mock' : `${model.provider}/${model.model}`}`;
    els.viewportModelChip.title = `${model.display_name ?? model.id} · ${model.status ?? 'unknown'}`;

    const badge = modelBadgeInfo();
    els.modelBadge.textContent = badge.text;
    els.modelBadge.dataset.tone = badge.tone;
    els.modelBadge.title = badge.title;

    const introModel = els.transcript.querySelector('[data-intro-model]');
    if (introModel) introModel.textContent = modelShort();

    // P2-1: persistent-session resume banner (only when the backend says so).
    const persistence = persistenceInfo(state.server);
    const showResume =
      !!state.server && persistence.available && persistence.resumed && !state.resumeBannerDismissed;
    if (els.resumeBanner) {
      if (els.resumeBannerText) els.resumeBannerText.textContent = RESUME_NOTICE;
      els.resumeBanner.hidden = !showResume;
    }
    els.app.dataset.resumed = String(showResume);
    renderEditorChrome();
  }

  function renderModelSelector() {
    const select = els.modelSelect;
    if (!select) return;
    const data = state.modelsData;
    const current = currentModel();
    const models = Array.isArray(data?.models) && data.models.length > 0 ? data.models : [current];
    const available = state.aux.models === 'ready';
    const signature = `${current.id}|${models.map((model) => `${model.id}:${model.status ?? 'unknown'}`).join(',')}|${available}`;
    if (select.dataset.sig !== signature) {
      select.dataset.sig = signature;
      select.replaceChildren();
      for (const model of models) {
        const ready = model.status === 'ready';
        const status = model.status ?? 'unknown';
        const name = model.display_name || model.id;
        const suffix = ready ? '' : ` · ${status}${model.reason ? `（${truncate(model.reason, 24)}）` : ''}`;
        const option = el('option', {
          value: String(model.id),
          text: `${name}${suffix}`,
          disabled: !ready,
          title: `${model.id} · ${model.provider}/${model.model} · ${status}${model.reason ? ` — ${model.reason}` : ''}`,
        });
        if (model.id === current.id) option.selected = true;
        select.append(option);
      }
    }
    const onlyCurrentFallback = !available && models.length <= 1;
    select.value = String(current.id);
    select.disabled = !state.connected || state.busy !== null || onlyCurrentFallback;
    select.title = available
      ? '切换模型（仅 status=ready 可选；非 ready 显示 status/reason 且禁用）'
      : '当前后端未提供 /api/models；显示 state.model（只读）';

    const chip = els.promptModelChip;
    if (chip) {
      const status = current.status ?? 'unknown';
      chip.textContent = status;
      chip.dataset.tone = modelStatusTone(status);
      chip.title = `${current.display_name ?? current.id} · ${current.provider}/${current.model} · ${status}${current.reason ? ` — ${current.reason}` : ''}`;
    }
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
    if (state.runtimeView || state.runtimePlaying) {
      stopRuntimePlayback();
      state.runtimeView = false;
      state.imageFailed = false;
    }
    state.viewMode = mode;
    state.imageFailed = false;
    els.app.dataset.view = mode;
    renderViewport();
    for (const shot of $$('.shot')) {
      shot.setAttribute('aria-pressed', String(shot.dataset.shot === mode));
    }
  }

  // ── P2-5 fixed-step simulation clock (separate from baked preview frames) ─

  function simEnabled() {
    return (
      state.connected &&
      !!state.server &&
      state.server.server?.mode !== 'mock' &&
      state.runtime?.available === true
    );
  }

  function updateSimUi() {
    const bar = els.simBar;
    if (!bar) return;
    const q = state.simData;
    const show = simEnabled() && !!q;
    bar.hidden = !show;
    if (!show) return;
    const channels = Object.entries(q.channels ?? {})
      .slice(0, 2)
      .map(([name, entry]) => {
        const value = Number(entry?.value ?? 0);
        return `${name} ${Number.isInteger(value) ? value : value.toFixed(1)}${entry?.unit ? ` ${entry.unit}` : ''}`;
      })
      .join(' · ');
    if (els.simInfo) {
      els.simInfo.textContent = `${q.playing ? 'PLAY' : 'PAUSE'} · tick ${q.tick} · t ${Number(q.time_s).toFixed(2)}s · ${q.tick_rate_hz} Hz${channels ? ` · ${channels}` : ''}${q.frame_url ? ` · preview frame ${q.frame}` : ''}`;
    }
    if (els.simMsg) {
      els.simMsg.textContent = state.simBusy
        ? '控制中…'
        : state.simError
          ? state.simError.message
          : '模拟时钟独立于烘焙帧';
    }
    if (els.simPlayBtn) els.simPlayBtn.disabled = state.simBusy || q.playing === true;
    if (els.simPauseBtn) els.simPauseBtn.disabled = state.simBusy || q.playing !== true;
    if (els.simStepBtn) els.simStepBtn.disabled = state.simBusy;
    if (els.simResetBtn) els.simResetBtn.disabled = state.simBusy;
  }

  async function refreshSimQuiet() {
    if (!simEnabled()) {
      if (state.simData) {
        state.simData = null;
        updateSimUi();
      }
      return;
    }
    try {
      const q = await api('GET', '/api/runtime/query');
      state.simData = q;
      state.simError = null;
    } catch (error) {
      state.simData = null;
      state.simError = error instanceof ApiError ? { message: error.message } : { message: String(error?.message || error) };
    }
    updateSimUi();
  }

  async function simControl(body) {
    if (state.simBusy) return;
    state.simBusy = true;
    updateSimUi();
    try {
      state.simData = await api('POST', '/api/runtime/control', body);
      state.simError = null;
    } catch (error) {
      state.simError = error instanceof ApiError ? { message: error.message } : { message: String(error?.message || error) };
    } finally {
      state.simBusy = false;
      updateSimUi();
    }
  }

  // ── P2-6 viewport picking + world-axis move gizmo ─────────────────────────
  // The editor viewport is a rendered PNG (no WebGL canvas yet). Picking is a
  // CPU raycast through the scene camera (`POST /api/pick`); the gizmo is an
  // SVG drawn over the image and axis dragging is computed client-side from
  // the same camera projection, then committed as one undoable `set` apply.

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const GIZMO_LENGTH_PX = 78;
  // P2-12: per-type snap values are mutable via the GRID / ANGLE / SCALE chips
  // (Shift+click cycles the step; plain click toggles the type).
  let GIZMO_SNAP_M = 0.1;
  let GIZMO_ANGLE_SNAP_DEG = 10;
  let GIZMO_SCALE_SNAP = 0.25;
  const GIZMO_SNAP_GRID_STEPS = [0.01, 0.05, 0.1, 0.5, 1, 5, 10, 50, 100];
  const GIZMO_SNAP_ANGLE_STEPS = [1, 5, 10, 15, 30, 45, 90];
  const GIZMO_SNAP_SCALE_STEPS = [0.05, 0.1, 0.25, 0.5, 1];
  // P2-17 preferences (localStorage only; never written to the scene/project).
  const PREFS_STORAGE_KEY = 'nx.studio.prefs.v1';
  // P2-20 camera shot bookmarks: per-scene, browser-profile localStorage only.
  const SHOTS_STORAGE_KEY = 'nx.studio.shots.v1';
  const CAMERA_SHOT_LIMIT = 24;
  const CAMERA_SHOT_DEFAULT_DURATION = 1.5;
  const CAMERA_SHOT_MIN_DURATION = 0.2;
  const CAMERA_SHOT_MAX_DURATION = 20;
  const SHOT_HISTORY_LIMIT = 50;
  const AUTOSAVE_STORAGE_KEY = 'nx.studio.autosave.v1';
  const SHOT_AUTOSYNC_STORAGE_KEY = 'nx.studio.shots.autosync.v1';
  const SHOT_CROSSFADE_STORAGE_KEY = 'nx.studio.shots.crossfade.v1';
  // P2-50 entity locks: per-scene, browser-profile localStorage only.
  const LOCKS_STORAGE_KEY = 'nx.studio.locks.v1';
  const LAYOUT_DRAWER_STORAGE_KEY = 'nx.studio.layout.drawer-collapsed.v1';
  const LAYOUT_MAX_STORAGE_KEY = 'nx.studio.layout.viewport-max.v1';
  const JOBS_STORAGE_KEY = 'nx.studio.jobs.v1';
  const JOB_ROUTE_KINDS = {
    '/api/apply': 'apply',
    '/api/undo': 'undo',
    '/api/redo': 'redo',
    '/api/restore': 'restore',
    '/api/checkpoint': 'checkpoint',
    '/api/save-project': 'save-project',
  };
  const JOB_KIND_LABELS = {
    apply: '应用编辑',
    undo: '撤销',
    redo: '重做',
    restore: '恢复检查点',
    checkpoint: '创建检查点',
    'save-project': '保存项目',
  };
  const DRAFT_STORAGE_KEY = 'nx.studio.draft.v1';
  const DEFAULT_KEYMAP = Object.freeze({ move: 'w', rotate: 'e', scale: 'r', select: 'q', space: 'x', frame: 'f', maximize: 'm', duplicate: 'd', undo: 'z', redo: 'y', save: 's' });
  const KEYMAP_ACTIONS = [
    { key: 'move', label: '移动工具' },
    { key: 'rotate', label: '旋转工具' },
    { key: 'scale', label: '缩放工具' },
    { key: 'select', label: '选择工具' },
    { key: 'space', label: '世界 ⇄ 局部空间' },
    { key: 'frame', label: '聚焦选中实体' },
    { key: 'maximize', label: '铺满视口' },
    { key: 'duplicate', label: '复制选中实体' },
    { key: 'undo', label: '撤销' },
    { key: 'redo', label: '重做' },
    { key: 'save', label: '保存项目' },
  ];
  const KEYMAP_ALPHABET = 'abcdefghijklmnopqrstuvwxyz'.split('');
  const GIZMO_COLORS = { x: '#ff6f6f', y: '#86e894', z: '#72aeff' };
  const GIZMO_AXES = { x: [1, 0, 0], y: [0, 1, 0], z: [0, 0, 1] };
  const GIZMO_AXIS_INDEX = { x: 0, y: 1, z: 2 };

  function v3sub(a, b) { return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]; }
  function v3add(a, b) { return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]; }
  function v3scale(a, s) { return [a[0] * s, a[1] * s, a[2] * s]; }
  function v3dot(a, b) { return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]; }
  function v3cross(a, b) {
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  }
  function v3len(a) { return Math.hypot(a[0], a[1], a[2]); }
  function v3norm(a) { const l = v3len(a); return l > 1e-9 ? [a[0] / l, a[1] / l, a[2] / l] : [0, 0, 0]; }
  function qMul(a, b) {
    const [ax, ay, az, aw] = a;
    const [bx, by, bz, bw] = b;
    return [
      aw * bx + ax * bw + ay * bz - az * by,
      aw * by - ax * bz + ay * bw + az * bx,
      aw * bz + ax * by - ay * bx + az * bw,
      aw * bw - ax * bx - ay * by - az * bz,
    ];
  }
  function qFromEulerYXZ(degrees) {
    const rx = (Number(degrees?.[0] ?? 0) * Math.PI) / 360;
    const ry = (Number(degrees?.[1] ?? 0) * Math.PI) / 360;
    const rz = (Number(degrees?.[2] ?? 0) * Math.PI) / 360;
    const qy = [0, Math.sin(ry), 0, Math.cos(ry)];
    const qx = [Math.sin(rx), 0, 0, Math.cos(rx)];
    const qz = [0, 0, Math.sin(rz), Math.cos(rz)];
    return qMul(qMul(qy, qx), qz);
  }
  function qConj(q) { return [-q[0], -q[1], -q[2], q[3]]; }
  function qRotate(q, v) {
    const [qx, qy, qz, qw] = q;
    const u = [qx, qy, qz];
    const t = v3scale(v3cross(u, v), 2);
    return v3add(v3add(v, v3scale(t, qw)), v3cross(u, t));
  }
  function qFromAxisAngle(axis, angleRad) {
    const s = Math.sin(angleRad / 2);
    return [axis[0] * s, axis[1] * s, axis[2] * s, Math.cos(angleRad / 2)];
  }
  function eulerYXZFromQuat(q) {
    const [x, y, z, w] = q;
    const m02 = 2 * (x * z + w * y);
    const m10 = 2 * (x * y + w * z);
    const m11 = 1 - 2 * (x * x + z * z);
    const m12 = 2 * (y * z - w * x);
    const m20 = 2 * (x * z - w * y);
    const m22 = 1 - 2 * (x * x + y * y);
    const sx = Math.max(-1, Math.min(1, -m12));
    const rx = Math.asin(sx);
    let ry;
    let rz;
    if (Math.abs(Math.cos(rx)) > 1e-6) {
      ry = Math.atan2(m02, m22);
      rz = Math.atan2(m10, m11);
    } else {
      ry = Math.atan2(-m20, 1 - 2 * (x * x + z * z));
      rz = 0;
    }
    const deg = (value) => value * 180 / Math.PI;
    return [deg(rx), deg(ry), deg(rz)];
  }
  function normalizeDeg(value) {
    let v = value;
    while (v > 180) v -= 360;
    while (v <= -180) v += 360;
    return Math.round(v * 1e4) / 1e4;
  }
  function angleNormalize(rad) {
    let v = rad;
    while (v > Math.PI) v -= Math.PI * 2;
    while (v <= -Math.PI) v += Math.PI * 2;
    return v;
  }
  function ringBasis(axis) {
    const helper = Math.abs(axis[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
    const b1 = v3norm(v3cross(axis, helper));
    const b2 = v3norm(v3cross(axis, b1));
    return [b1, b2];
  }
  function gizmoSnapActive(event, type = 'grid') {
    const enabled = state.gizmoSnap !== false && state.gizmoSnapModes?.[type] !== false;
    return enabled !== Boolean(event?.ctrlKey);
  }

  function gizmoHoverKey(handle) {
    if (!handle) return null;
    if (handle.kind === 'axis') return `axis:${handle.axis}`;
    if (handle.kind === 'ring') return `ring:${handle.axis}`;
    if (handle.kind === 'plane') return `plane:${handle.plane}`;
    if (handle.kind === 'uniform') return 'uniform';
    if (handle.kind === 'move-ring') return 'move-ring';
    return null;
  }

  function viewportCamera(scene) {
    if (!scene) return null;
    const w = Number(scene.settings?.width ?? 640);
    const h = Number(scene.settings?.height ?? 360);
    let id = scene.settings?.active_camera;
    let entity = id ? scene.entities?.[id] : null;
    if (!entity?.camera) {
      entity = null;
      for (const [key, candidate] of Object.entries(scene.entities ?? {})) {
        if (candidate?.camera && candidate.camera.active !== false) {
          id = key;
          entity = candidate;
          break;
        }
      }
    }
    if (!entity?.camera) return null;
    const transform = entity.transform ?? {};
    return {
      id,
      position: Array.isArray(transform.translation) ? transform.translation : [0, 0, 0],
      rotation: qFromEulerYXZ(transform.rotation_euler_deg ?? [0, 0, 0]),
      fovDeg: Number(entity.camera.fov_deg ?? 45),
      fovRad: (Number(entity.camera.fov_deg ?? 45) * Math.PI) / 180,
      aspect: Number(entity.camera.aspect ?? (w / Math.max(1, h))) || (w / Math.max(1, h)),
    };
  }

  function projectWorld(cam, world) {
    const view = qRotate(qConj(cam.rotation), v3sub(world, cam.position));
    if (view[2] >= -0.05) return null;
    const tan = Math.tan(cam.fovRad * 0.5);
    const ndcX = view[0] / (-view[2]) / (tan * cam.aspect);
    const ndcY = view[1] / (-view[2]) / tan;
    return { x: ndcX * 0.5 + 0.5, y: 0.5 - ndcY * 0.5 };
  }

  function screenRay(cam, nx, ny) {
    const tan = Math.tan(cam.fovRad * 0.5);
    const ndcX = nx * 2 - 1;
    const ndcY = 1 - ny * 2;
    const dir = qRotate(cam.rotation, v3norm([ndcX * tan * cam.aspect, ndcY * tan, -1]));
    return { origin: cam.position, dir };
  }

  function viewportImageRect() {
    const img = els.viewportImage;
    const stage = els.viewportStage;
    if (!img || !stage || img.hidden || !img.complete || !img.naturalWidth) return null;
    const sr = stage.getBoundingClientRect();
    if (sr.width < 20 || sr.height < 20) return null;
    const nw = img.naturalWidth;
    const nh = img.naturalHeight;
    const scale = Math.min(sr.width / nw, sr.height / nh);
    const width = nw * scale;
    const height = nh * scale;
    return {
      left: sr.left + (sr.width - width) / 2,
      top: sr.top + (sr.height - height) / 2,
      width,
      height,
      stageLeft: sr.left,
      stageTop: sr.top,
    };
  }

  function viewportInteractionEnabled() {
    if (!state.connected || !state.server) return false;
    if (state.server.server?.mode === 'mock') return false;
    if (state.runtimeView || state.playing || state.runtimePlaying) return false;
    if (['edit', 'prompt', 'runtime', 'undo', 'redo', 'restore', 'refresh'].includes(state.busy)) return false;
    return !!sceneData();
  }

  function svgNode(tag, attrs = {}) {
    const node = document.createElementNS(SVG_NS, tag);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, String(value));
    return node;
  }

  function updateViewportInteraction() {
    const interact = els.viewportInteract;
    const svg = els.viewportGizmoSvg;
    const hint = els.gizmoHint;
    if (!interact || !svg || !hint) return;
    const vg = state.viewportGizmo;
    const rect = viewportImageRect();
    const enabled = !!rect && viewportInteractionEnabled();
    if (!enabled) {
      interact.hidden = true;
      vg.handles = [];
      vg.marker = null;
      if (!vg.dragging) {
        svg.replaceChildren();
        hint.textContent = '';
      }
      return;
    }
    interact.style.left = `${rect.left - rect.stageLeft}px`;
    interact.style.top = `${rect.top - rect.stageTop}px`;
    interact.style.width = `${rect.width}px`;
    interact.style.height = `${rect.height}px`;
    interact.hidden = false;
    svg.setAttribute('viewBox', `0 0 ${rect.width} ${rect.height}`);
    svg.classList.toggle('is-dragging', !!vg.dragging);
    const scene = sceneData();
    const cam = viewportCamera(scene);
    vg.handles = [];
    vg.marker = null;
    svg.replaceChildren();
    if (!scene || !cam) {
      hint.textContent = '';
      return;
    }
    const id = state.sceneSelection.entityId;
    const entity = id && scene.entities?.[id]?.hidden !== true ? scene.entities[id] : null;
    const tool = state.gizmoTool;
    let originWorld = null;
    let displayRotation = [0, 0, 0];
    let displayScale = [1, 1, 1];
    if (entity) {
      const tf = entity.transform ?? {};
      originWorld = Array.isArray(tf.translation) ? tf.translation.slice(0, 3) : [0, 0, 0];
      displayRotation = Array.isArray(tf.rotation_euler_deg) ? tf.rotation_euler_deg.slice(0, 3) : [0, 0, 0];
      displayScale = Array.isArray(tf.scale) ? tf.scale.slice(0, 3) : [1, 1, 1];
      while (originWorld.length < 3) originWorld.push(0);
      while (displayRotation.length < 3) displayRotation.push(0);
      while (displayScale.length < 3) displayScale.push(1);
    }
    if (entity) {
      const customPivot = gizmoCustomPivot(scene, id);
      if (customPivot) originWorld = customPivot;
    }
    if (vg.dragging && entity) {
      if (vg.dragging.kind === 'move' || vg.dragging.kind === 'move-plane' || vg.dragging.kind === 'move-view') originWorld = vg.dragging.ghost.slice();
      else if (vg.dragging.kind === 'rotate') displayRotation = vg.dragging.ghost.slice();
      else if (vg.dragging.kind === 'scale' || vg.dragging.kind === 'scale-uniform') displayScale = vg.dragging.ghost.slice();
    }
    if (entity && originWorld) {
      const center = projectWorld(cam, originWorld);
      if (center && center.x > -0.2 && center.x < 1.2 && center.y > -0.2 && center.y < 1.2) {
        const cx = center.x * rect.width;
        const cy = center.y * rect.height;
        const marker = svgNode('g', { id: 'gizmo-selection-marker', 'data-entity-id': id });
        marker.append(
          svgNode('circle', { class: 'selection-marker', cx, cy, r: 9 }),
          svgNode('line', { class: 'selection-marker', x1: cx - 13, y1: cy, x2: cx - 5, y2: cy }),
          svgNode('line', { class: 'selection-marker', x1: cx + 5, y1: cy, x2: cx + 13, y2: cy }),
          svgNode('line', { class: 'selection-marker', x1: cx, y1: cy - 13, x2: cx, y2: cy - 5 }),
          svgNode('line', { class: 'selection-marker', x1: cx, y1: cy + 5, x2: cx, y2: cy + 13 }),
        );
        const label = svgNode('text', {
          x: cx + 14,
          y: cy - 11,
          fill: '#ffe0a8',
          'font-size': 12,
        });
        label.textContent = id;
        marker.append(label);
        svg.append(marker);
        vg.marker = { entityId: id, cx, cy };

        // P2-12: a locked primary keeps its marker/label but no gizmo handles and
        // cannot start a transform; unlocked non-primary members still move.
        const primaryLocked = isEntityLocked(id);
        if (!primaryLocked) {
        const rotQ = qFromEulerYXZ(displayRotation);
        const axes = ['x', 'y', 'z'].map((name) => {
          const unit = GIZMO_AXES[name];
          const axisVec = tool === 'scale' || state.gizmoSpace === 'local' ? qRotate(rotQ, unit) : unit;
          return { name, unit, axisVec };
        });

        if (tool === 'move' || tool === 'scale') {
          const worldLengths = {};
          for (const { name, axisVec } of axes) {
            const along = projectWorld(cam, v3add(originWorld, axisVec));
            if (!along) continue;
            const pxPerWorld = Math.hypot((along.x - center.x) * rect.width, (along.y - center.y) * rect.height);
            if (pxPerWorld < 0.2) continue;
            const worldLength = GIZMO_LENGTH_PX / pxPerWorld;
            worldLengths[name] = worldLength;
            const tip = projectWorld(cam, v3add(originWorld, v3scale(axisVec, worldLength)));
            if (!tip) continue;
            const x1 = center.x * rect.width;
            const y1 = center.y * rect.height;
            const x2 = tip.x * rect.width;
            const y2 = tip.y * rect.height;
            const dx = x2 - x1;
            const dy = y2 - y1;
            const len = Math.hypot(dx, dy) || 1;
            const ux = dx / len;
            const uy = dy / len;
            const px = -uy;
            const py = ux;
            const dragging = vg.dragging?.axis === name;
            const hovering = vg.hoverKey === `axis:${name}`;
            const color = dragging || hovering ? '#ffe066' : GIZMO_COLORS[name];
            const lineEndX = x2 - ux * 8;
            const lineEndY = y2 - uy * 8;
            const line = svgNode('line', {
              id: `gizmo-axis-${name}`,
              'data-axis': name,
              class: 'gizmo-axis-line',
              x1,
              y1,
              x2: tool === 'move' ? lineEndX : x2,
              y2: tool === 'move' ? lineEndY : y2,
              stroke: color,
            });
            svg.append(line);
            if (tool === 'move') {
              svg.append(svgNode('polygon', {
                points: `${x2},${y2} ${x2 - ux * 11 + px * 5},${y2 - uy * 11 + py * 5} ${x2 - ux * 11 - px * 5},${y2 - uy * 11 - py * 5}`,
                fill: color,
                'pointer-events': 'none',
              }));
            } else {
              const size = 4.2;
              svg.append(svgNode('rect', {
                x: x2 - size,
                y: y2 - size,
                width: size * 2,
                height: size * 2,
                fill: color,
                stroke: '#111',
                'stroke-width': 0.8,
                'pointer-events': 'none',
              }));
            }
            const text = svgNode('text', {
              x: x2 + ux * 11 + px * 9,
              y: y2 + uy * 11 + py * 9 + 4,
              fill: color,
              'font-size': 12,
              'text-anchor': 'middle',
            });
            text.textContent = name.toUpperCase();
            svg.append(text);
            vg.handles.push({
              kind: 'axis',
              axis: name,
              x1,
              y1,
              x2,
              y2,
              len,
              worldLen: worldLength,
              axisVec,
            });
          }
          if (tool === 'move') {
            // P2-11: three plane squares (XY / XZ / YZ) offset from the axes.
            const planes = [
              ['xy', 'x', 'y', 'z', '#d6c05a'],
              ['xz', 'x', 'z', 'y', '#c58be6'],
              ['yz', 'y', 'z', 'x', '#5cc6c9'],
            ];
            for (const [planeName, aName, bName, nName, color] of planes) {
              const aVec = axes.find((item) => item.name === aName)?.axisVec;
              const bVec = axes.find((item) => item.name === bName)?.axisVec;
              const nVec = axes.find((item) => item.name === nName)?.axisVec;
              if (!aVec || !bVec || !nVec) continue;
              const offset = v3add(
                v3scale(aVec, (worldLengths[aName] ?? 1) * 0.3),
                v3scale(bVec, (worldLengths[bName] ?? 1) * 0.3),
              );
              const projected = projectWorld(cam, v3add(originWorld, offset));
              if (!projected) continue;
              const sx = projected.x * rect.width;
              const sy = projected.y * rect.height;
              const dragging = vg.dragging?.kind === 'move-plane' && vg.dragging.plane === planeName;
              const hovering = vg.hoverKey === `plane:${planeName}`;
              const col = dragging || hovering ? '#ffe066' : color;
              svg.append(svgNode('rect', {
                id: `gizmo-plane-${planeName}`,
                'data-plane': planeName,
                'data-hit-x': sx.toFixed(2),
                'data-hit-y': sy.toFixed(2),
                class: 'gizmo-plane-handle',
                x: sx - 6,
                y: sy - 6,
                width: 12,
                height: 12,
                fill: col,
                'fill-opacity': 0.38,
                stroke: col,
                'stroke-width': 2,
                'pointer-events': 'none',
              }));
              vg.handles.push({
                kind: 'plane',
                plane: planeName,
                axes: [aName, bName],
                axisVecs: [aVec, bVec],
                normal: nVec,
                x: sx,
                y: sy,
                sizeHalf: 9,
              });
            }
            // P2-14: screen-facing move ring (drag in the camera plane, free move).
            const moveRingDragging = vg.dragging?.kind === 'move-view';
            const moveRingHover = vg.hoverKey === 'move-ring';
            const moveRingColor = moveRingDragging || moveRingHover ? '#ffe066' : '#c9c9c9';
            const moveRingRadius = 60;
            const moveRingPoints = [];
            for (let i = 0; i < 48; i += 1) {
              const theta = (Math.PI * 2 * i) / 48;
              moveRingPoints.push({ x: cx + Math.cos(theta) * moveRingRadius, y: cy + Math.sin(theta) * moveRingRadius });
            }
            const moveRingD = moveRingPoints.map((p, index) => `${index === 0 ? 'M' : 'L'}${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(' ') + ' Z';
            svg.append(svgNode('path', {
              id: 'gizmo-move-view-ring',
              'data-axis': 'view',
              'data-hit-x': (cx + moveRingRadius).toFixed(2),
              'data-hit-y': cy.toFixed(2),
              class: 'gizmo-move-view-ring',
              d: moveRingD,
              fill: 'none',
              stroke: moveRingColor,
              'stroke-width': moveRingDragging ? 2.4 : 1.7,
              'stroke-dasharray': '3 3',
              'pointer-events': 'none',
            }));
            vg.handles.push({
              kind: 'move-ring',
              axis: 'view',
              x: cx,
              y: cy,
              radius: moveRingRadius,
              normal: qRotate(cam.rotation, [0, 0, -1]),
              axisVecs: [qRotate(cam.rotation, [1, 0, 0]), qRotate(cam.rotation, [0, 1, 0])],
            });
          } else if (tool === 'scale') {
            // P2-11: uniform scale centre box.
            const dragging = vg.dragging?.kind === 'scale-uniform';
            const hovering = vg.hoverKey === 'uniform';
            const col = dragging || hovering ? '#ffe066' : '#d8d8d8';
            svg.append(svgNode('rect', {
              id: 'gizmo-scale-uniform',
              'data-hit-x': cx.toFixed(2),
              'data-hit-y': cy.toFixed(2),
              class: 'gizmo-uniform-handle',
              x: cx - 6,
              y: cy - 6,
              width: 12,
              height: 12,
              fill: col,
              'fill-opacity': 0.42,
              stroke: col,
              'stroke-width': 2,
              'pointer-events': 'none',
            }));
            vg.handles.push({ kind: 'uniform', axis: 'xyz', x: cx, y: cy, sizeHalf: 9 });
          }
        } else if (tool === 'rotate') {
          for (const { name, axisVec } of axes) {
            const [b1, b2] = ringBasis(axisVec);
            const pUnit = projectWorld(cam, v3add(originWorld, b1));
            if (!pUnit) continue;
            const pxPerWorld = Math.hypot((pUnit.x - center.x) * rect.width, (pUnit.y - center.y) * rect.height);
            if (pxPerWorld < 0.2) continue;
            const worldRadius = 64 / pxPerWorld;
            const points = [];
            const pivotDepth = qRotate(qConj(cam.rotation), v3sub(originWorld, cam.position))[2];
            let ok = true;
            for (let i = 0; i < 48; i += 1) {
              const theta = (Math.PI * 2 * i) / 48;
              const world = v3add(originWorld, v3add(v3scale(b1, Math.cos(theta) * worldRadius), v3scale(b2, Math.sin(theta) * worldRadius)));
              const projected = projectWorld(cam, world);
              if (!projected) { ok = false; break; }
              const depth = qRotate(qConj(cam.rotation), v3sub(world, cam.position))[2];
              points.push({ x: projected.x * rect.width, y: projected.y * rect.height, depth });
            }
            if (!ok || points.length < 24) continue;
            const dragging = vg.dragging?.axis === name;
            const hovering = vg.hoverKey === `ring:${name}`;
            const color = dragging || hovering ? '#ffe066' : GIZMO_COLORS[name];
            const d = points.map((p, index) => `${index === 0 ? 'M' : 'L'}${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(' ') + ' Z';
            // P2-15: the far half of the ring is dimmed; the near half is
            // redrawn opaque on top (Talos far-half fade/occlusion).
            let frontD = '';
            for (let i = 0; i < points.length; i += 1) {
              const a = points[i];
              const b = points[(i + 1) % points.length];
              if ((a.depth + b.depth) * 0.5 <= pivotDepth) {
                frontD += `M${a.x.toFixed(2)},${a.y.toFixed(2)} L${b.x.toFixed(2)},${b.y.toFixed(2)} `;
              }
            }
            const path = svgNode('path', {
              id: `gizmo-ring-${name}`,
              'data-axis': name,
              'data-hit-x': points[6].x.toFixed(2),
              'data-hit-y': points[6].y.toFixed(2),
              class: 'gizmo-ring-line',
              d,
              fill: 'none',
              stroke: color,
              'stroke-width': dragging ? 3.4 : 2.4,
              'stroke-opacity': 0.24,
              'pointer-events': 'none',
            });
            svg.append(path);
            if (frontD.trim().length > 0) {
              svg.append(svgNode('path', {
                id: `gizmo-ring-${name}-front`,
                'data-axis': name,
                class: 'gizmo-ring-line gizmo-ring-front',
                d: frontD,
                fill: 'none',
                stroke: color,
                'stroke-width': dragging ? 3.4 : 2.4,
                'pointer-events': 'none',
              }));
            }
            const text = svgNode('text', {
              x: points[0].x + 8,
              y: points[0].y - 7,
              fill: color,
              'font-size': 12,
            });
            text.textContent = name.toUpperCase();
            svg.append(text);
            vg.handles.push({ kind: 'ring', axis: name, points, axisVec });
          }
          // Screen ring around the axis rings: rotates about the view direction.
          const viewRadius = Math.max(52, Math.min(92, Math.min(rect.width, rect.height) * 0.3));
          const viewPoints = [];
          for (let i = 0; i < 48; i += 1) {
            const theta = (Math.PI * 2 * i) / 48;
            viewPoints.push({ x: cx + Math.cos(theta) * viewRadius, y: cy + Math.sin(theta) * viewRadius });
          }
          const viewDrag = vg.dragging?.axis === 'view';
          const viewHover = vg.hoverKey === 'ring:view';
          const viewColor = viewDrag || viewHover ? '#ffe066' : '#c9c9c9';
          const viewD = viewPoints.map((p, index) => `${index === 0 ? 'M' : 'L'}${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(' ') + ' Z';
          svg.append(svgNode('path', {
            id: 'gizmo-ring-view',
            'data-axis': 'view',
            'data-hit-x': viewPoints[12].x.toFixed(2),
            'data-hit-y': viewPoints[12].y.toFixed(2),
            class: 'gizmo-ring-line gizmo-ring-view',
            d: viewD,
            fill: 'none',
            stroke: viewColor,
            'stroke-width': viewDrag ? 3.2 : 1.8,
            'stroke-dasharray': '3 3',
            'pointer-events': 'none',
          }));
          vg.handles.push({ kind: 'ring', axis: 'view', points: viewPoints, axisVec: qRotate(cam.rotation, [0, 0, -1]) });
        }
        }
      }
    }
    // P2-10: secondary selected entities get small orange rings (ghost positions
    // while a group drag is active). The primary entity keeps the full gizmo.
    const selectedForMarkers = selectedEntityIds();
    if (selectedForMarkers.length > 1 && cam) {
      for (const sid of selectedForMarkers) {
        if (sid === id) continue;
        const markerEntity = scene.entities?.[sid];
        if (!markerEntity || markerEntity.hidden === true) continue;
        let tr = Array.isArray(markerEntity.transform?.translation) ? markerEntity.transform.translation : [0, 0, 0];
        if (vg.dragging?.targets) {
          const target = vg.dragging.targets.find((item) => item.id === sid || item.sourceId === sid);
          if (target) tr = target.ghostT;
        }
        const projected = projectWorld(cam, tr);
        if (!projected) continue;
        const sx = projected.x * rect.width;
        const sy = projected.y * rect.height;
        const group = svgNode('g', { class: 'multi-selection-marker', 'data-entity-id': sid });
        group.append(svgNode('circle', { class: 'secondary-selection-marker', cx: sx, cy: sy, r: 6 }));
        const text = svgNode('text', { x: sx + 9, y: sy + 14, fill: '#f0b25a', 'font-size': 10 });
        text.textContent = sid;
        group.append(text);
        svg.append(group);
      }
    }
    if (vg.dragging) {
      const drag = vg.dragging;
      const idx = GIZMO_AXIS_INDEX[drag.axis] ?? 0;
      const snapState = state.gizmoSnap ? '' : 'Ctrl 临时开启';
      if (drag.kind === 'move') {
        const delta = drag.ghost[idx] - drag.origin[idx];
        hint.textContent = `移动 ${drag.axis.toUpperCase()} · Δ${drag.axis.toUpperCase()} ${delta >= 0 ? '+' : ''}${delta.toFixed(2)} m · 0.1 m 吸附${snapState ? `（${snapState}）` : '（Ctrl 关闭）'} · Esc 取消`;
      } else if (drag.kind === 'move-view') {
        const delta = v3sub(drag.ghost, drag.origin);
        hint.textContent = `移动 视图平面 · ΔX ${delta[0] >= 0 ? '+' : ''}${delta[0].toFixed(2)} / ΔY ${delta[1] >= 0 ? '+' : ''}${delta[1].toFixed(2)} / ΔZ ${delta[2] >= 0 ? '+' : ''}${delta[2].toFixed(2)} m · 自由移动（不吸附） · Esc 取消`;
      } else if (drag.kind === 'move-plane') {
        const aIdx = GIZMO_AXIS_INDEX[drag.axes[0]];
        const bIdx = GIZMO_AXIS_INDEX[drag.axes[1]];
        const dA = drag.ghost[aIdx] - drag.origin[aIdx];
        const dB = drag.ghost[bIdx] - drag.origin[bIdx];
        hint.textContent = `移动 ${drag.plane.toUpperCase()} 平面 · Δ${drag.axes[0].toUpperCase()} ${dA >= 0 ? '+' : ''}${dA.toFixed(2)} / Δ${drag.axes[1].toUpperCase()} ${dB >= 0 ? '+' : ''}${dB.toFixed(2)} m · 0.1 m 吸附${snapState ? `（${snapState}）` : '（Ctrl 关闭）'} · Esc 取消`;
      } else if (drag.kind === 'rotate') {
        const label = drag.axis === 'view' ? 'VIEW' : drag.axis.toUpperCase();
        hint.textContent = `旋转 ${label} · Δ ${Number(drag.deltaDeg ?? 0) >= 0 ? '+' : ''}${Number(drag.deltaDeg ?? 0).toFixed(0)}° · ${GIZMO_ANGLE_SNAP_DEG}° 吸附${snapState ? `（${snapState}）` : '（Ctrl 关闭）'} · Esc 取消`;
      } else if (drag.kind === 'scale-uniform') {
        hint.textContent = `等比缩放 · ×${Number(drag.factor ?? 1).toFixed(2)} → ${Number(drag.ghost[0]).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附${snapState ? `（${snapState}）` : '（Ctrl 关闭）'} · Esc 取消`;
      } else {
        hint.textContent = `缩放 ${drag.axis.toUpperCase()} · ×${Number(drag.factor ?? 1).toFixed(2)} → ${Number(drag.ghost[idx]).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附${snapState ? `（${snapState}）` : '（Ctrl 关闭）'} · Esc 取消`;
      }
    } else if (entity) {
      if (isEntityLocked(id)) {
        hint.textContent = `🔒 已锁定 ${id} · 点击 Outliner 锁图标解锁 · 不可变换/删除`;
      } else if (tool === 'select') {
        hint.textContent = `选择工具（${keyHint('select')}）· ${keyHint('move')}/${keyHint('rotate')}/${keyHint('scale')} 变换 · MMB 环绕 / Shift+MMB 平移 / 滚轮推拉 · ${keyHint('frame')} 聚焦`;
      } else if (tool === 'move') {
        hint.textContent = `移动 · ${state.gizmoSpace === 'world' ? '世界' : '局部'}轴 · 0.1 m 吸附 · Shift/Ctrl 多选 · Esc 取消`;
      } else if (tool === 'rotate') {
        hint.textContent = `旋转 · ${state.gizmoSpace === 'world' ? '世界' : '局部'}轴 / 视图环 · ${GIZMO_ANGLE_SNAP_DEG}° 吸附 · Shift/Ctrl 多选 · Esc 取消`;
      } else {
        hint.textContent = `缩放 · 局部轴（始终）· ${GIZMO_SCALE_SNAP}× 吸附 · 拖动方柄 · Esc 取消`;
      }
    } else {
      hint.textContent = `单击模型选择实体 · Shift/Ctrl 多选 · ${keyHint('move')} 移动 · ${keyHint('rotate')} 旋转 · ${keyHint('scale')} 缩放`;
    }
    if (state.viewportGizmo.cameraDrag) {
      hint.textContent = state.viewportGizmo.cameraDrag.hint || '相机导航 · 松手后重渲染（PNG 视口，非实时）';
    }
    if (vg.dragging?.surfaceWanted) {
      const hit = vg.dragging.surfaceHit;
      hint.textContent = hit
      ? `表面吸附 · ${hit.id} (${hit.point.map((value) => value.toFixed(3)).join(', ')}) · 枢轴贴到命中点 · Esc 取消`
        : '表面吸附 · 正在拾取光标下的表面… · Esc 取消';
    }
  }

  function gizmoHandleAt(clientX, clientY) {
    const interact = els.viewportInteract;
    if (!interact || interact.hidden) return null;
    const ir = interact.getBoundingClientRect();
    const px = clientX - ir.left;
    const py = clientY - ir.top;
    const pointSegDist = (x, y, x1, y1, x2, y2) => {
      const dx = x2 - x1;
      const dy = y2 - y1;
      const lengthSq = dx * dx + dy * dy || 1;
      const t = Math.max(0, Math.min(1, ((x - x1) * dx + (y - y1) * dy) / lengthSq));
      return Math.hypot(x - (x1 + t * dx), y - (y1 + t * dy));
    };
    // P2-11: the uniform scale centre box wins inside its small square so it
    // does not get shadowed by the three scale axes that meet at the origin.
    for (const handle of state.viewportGizmo.handles) {
      if (handle.kind === 'uniform') {
        const dist = Math.max(Math.abs(px - handle.x), Math.abs(py - handle.y));
        if (dist <= (handle.sizeHalf ?? 9)) return { ...handle, dist };
      }
    }
    // P2-14: the Move view-plane ring wins over the axis lines that cross it.
    for (const handle of state.viewportGizmo.handles) {
      if (handle.kind === 'move-ring') {
        const ringDist = Math.hypot(px - handle.x, py - handle.y);
        if (Math.abs(ringDist - handle.radius) <= 8) return { ...handle, dist: Math.abs(ringDist - handle.radius) };
      }
    }
    let best = null;
    for (const handle of state.viewportGizmo.handles) {
      let dist = Infinity;
      if (handle.kind === 'ring') {
        const points = handle.points;
        for (let i = 0; i < points.length; i += 1) {
          const a = points[i];
          const b = points[(i + 1) % points.length];
          dist = Math.min(dist, pointSegDist(px, py, a.x, a.y, b.x, b.y));
        }
        if (dist <= 11 && (!best || dist < best.dist)) best = { ...handle, dist };
      } else if (handle.kind === 'plane') {
        dist = Math.max(Math.abs(px - handle.x), Math.abs(py - handle.y));
        if (dist <= (handle.sizeHalf ?? 9) && (!best || dist < best.dist)) best = { ...handle, dist };
      } else if (handle.kind === 'axis') {
        dist = pointSegDist(px, py, handle.x1, handle.y1, handle.x2, handle.y2);
        if (dist <= 12 && (!best || dist < best.dist)) best = { ...handle, dist };
      }
    }
    return best;
  }

  function selectionCentrePivot(scene, primaryId) {
    if (!scene || !primaryId) return null;
    const ids = selectedEntityIds().filter((id) => !isEntityLocked(id));
    if (!ids.includes(primaryId)) ids.push(primaryId);
    if (ids.length < 2) return null;
    const sum = [0, 0, 0];
    let count = 0;
    for (const id of ids) {
      const translation = scene.entities?.[id]?.transform?.translation;
      if (!Array.isArray(translation) || translation.length < 3) continue;
      let valid = true;
      for (let index = 0; index < 3; index += 1) {
        const value = Number(translation[index]);
        if (!Number.isFinite(value)) { valid = false; break; }
        sum[index] += value;
      }
      if (valid) count += 1;
    }
    if (count === 0) return null;
    return sum.map((value) => Number((value / count).toFixed(4)));
  }

  function gizmoCustomPivot(scene, primaryId) {
    if (state.gizmoPivotMode === 'center') return selectionCentrePivot(scene, primaryId);
    if (state.gizmoPivotMode === 'aabb') return selectionAabbPivot(scene, primaryId);
    return null;
  }

  function selectionAabbPivot(scene, primaryId) {
    if (!scene || !primaryId) return null;
    const ids = selectedEntityIds().filter((id) => !isEntityLocked(id));
    if (!ids.includes(primaryId)) ids.push(primaryId);
    const bounds = state.aabbBounds ?? {};
    let min = [Infinity, Infinity, Infinity];
    let max = [-Infinity, -Infinity, -Infinity];
    let count = 0;
    for (const id of ids) {
      const box = bounds[id];
      if (!box || !Array.isArray(box.min) || !Array.isArray(box.max)) continue;
      for (let index = 0; index < 3; index += 1) {
        min[index] = Math.min(min[index], Number(box.min[index]));
        max[index] = Math.max(max[index], Number(box.max[index]));
      }
      count += 1;
    }
    if (count === 0 || !min.every(Number.isFinite) || !max.every(Number.isFinite)) return null;
    return min.map((value, index) => Number(((value + max[index]) / 2).toFixed(4)));
  }

  async function loadBoundsQuiet({ force = false } = {}) {
    if (!state.sceneInfo) return;
    const revision = Number(state.sceneInfo.revision ?? -1);
    if (revision < 0) return;
    if (!force && state.aabbBoundsRevision === revision) return;
    if (state.aabbBoundsLoading) return;
    state.aabbBoundsLoading = true;
    try {
      const payload = await api('GET', '/api/bounds');
      const map = {};
      for (const item of Array.isArray(payload?.bounds) ? payload.bounds : []) {
        if (!isPlainObject(item) || typeof item.id !== 'string') continue;
        if (!Array.isArray(item.min) || item.min.length !== 3 || !Array.isArray(item.max) || item.max.length !== 3) continue;
        const min = item.min.slice(0, 3).map(Number);
        const max = item.max.slice(0, 3).map(Number);
        if (!min.every(Number.isFinite) || !max.every(Number.isFinite)) continue;
        map[item.id] = { min, max, kind: typeof item.kind === 'string' ? item.kind : '' };
      }
      state.aabbBounds = map;
      state.aabbBoundsRevision = revision;
      state.aabbBoundsError = null;
    } catch (error) {
      state.aabbBoundsError = error instanceof ApiError ? error.message : String(error?.message || error);
    } finally {
      state.aabbBoundsLoading = false;
      if (state.gizmoPivotMode === 'aabb') {
        renderAll();
      }
    }
  }

  function maybeRefreshAabbBounds() {
    if (state.gizmoPivotMode !== 'aabb' || !state.sceneInfo || state.aabbBoundsLoading) return;
    const revision = Number(state.sceneInfo.revision ?? -1);
    if (revision >= 0 && state.aabbBoundsRevision !== revision) void loadBoundsQuiet();
  }

  function beginGizmoDrag(handle, event) {
    const scene = sceneData();
    const cam = viewportCamera(scene);
    const rect = viewportImageRect();
    const primaryId = state.sceneSelection.entityId;
    const primaryEntity = primaryId ? scene?.entities?.[primaryId] : null;
    if (!scene || !primaryEntity || !cam || !rect) return;
    const tool = state.gizmoTool;
    if (tool === 'select') return;
    if (isEntityLocked(primaryId)) return;
    // P2-12: locked entities are skipped from a group drag; the unlocked
    // primary remains the pivot. Locking the primary disables the gizmo entirely.
    const selected = selectedEntityIds().filter((id) => !isEntityLocked(id));
    if (!selected.includes(primaryId)) selected.push(primaryId);
    const ordered = [...selected.filter((id) => id !== primaryId), primaryId];
    const toArr3 = (value, fallback) => {
      const arr = Array.isArray(value) ? value.slice(0, 3) : fallback.slice();
      while (arr.length < 3) arr.push(fallback[arr.length]);
      return arr.map(Number);
    };
    // P2-14: Alt + handle drag duplicates the selected (unlocked) entities and
    // drags the copies; the originals stay put. Copies are spawned only on drop.
    const altDuplicate = Boolean(event.altKey);
    const reservedIds = new Set();
    const targets = ordered.map((id) => {
      const tf = scene.entities[id]?.transform ?? {};
      const originT = toArr3(tf.translation, [0, 0, 0]);
      const originR = toArr3(tf.rotation_euler_deg, [0, 0, 0]);
      const originS = toArr3(tf.scale, [1, 1, 1]);
      let targetId = id;
      let dupEntity = null;
      if (altDuplicate) {
        const made = makeEntityCopy(id, reservedIds);
        if (!made) return null;
        targetId = made.id;
        dupEntity = made.entity;
      }
      return {
        id: targetId,
        sourceId: id,
        ...(dupEntity ? { dupEntity } : {}),
        originT,
        originR,
        originS,
        ghostT: originT.slice(),
        ghostR: originR.slice(),
        ghostS: originS.slice(),
      };
    }).filter(Boolean);
    const primary = targets[targets.length - 1];
    const customPivot = gizmoCustomPivot(scene, primaryId);
    const origin = customPivot ?? primary.originT;
    const originRotation = primary.originR;
    const originScale = primary.originS;
    const cameraForward = qRotate(cam.rotation, [0, 0, -1]);
    const ray = screenRay(cam, (event.clientX - rect.left) / rect.width, (event.clientY - rect.top) / rect.height);
    const base = {
      entityId: primaryId,
      kind: tool,
      axis: handle.axis,
      origin,
      originRotation,
      originScale,
      pointerId: event.pointerId,
      targets,
      pivot: origin.slice(),
      altDuplicate,
      sourcePrimaryId: primaryId,
    };
    let drag;
    if (tool === 'move' && handle.kind === 'move-ring') {
      const [u, v] = handle.axisVecs;
      const normal = handle.normal;
      const denom = v3dot(normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(normal, v3sub(origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      drag = {
        ...base,
        kind: 'move-view',
        axisVecs: [u, v],
        normal,
        startU: v3dot(v3sub(hit, origin), u),
        startV: v3dot(v3sub(hit, origin), v),
        ghost: origin.slice(),
      };
    } else if (tool === 'move' && handle.kind === 'plane') {
      const [u, v] = handle.axisVecs;
      const normal = handle.normal;
      const denom = v3dot(normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(normal, v3sub(origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      drag = {
        ...base,
        kind: 'move-plane',
        plane: handle.plane,
        axes: handle.axes,
        axisVecs: [u, v],
        normal,
        startU: v3dot(v3sub(hit, origin), u),
        startV: v3dot(v3sub(hit, origin), v),
        ghost: origin.slice(),
      };
    } else if (tool === 'scale' && handle.kind === 'uniform') {
      const projected = projectWorld(cam, origin);
      if (!projected) return;
      const screenCenter = {
        x: rect.left + projected.x * rect.width,
        y: rect.top + projected.y * rect.height,
      };
      const screenDir = [Math.SQRT1_2, -Math.SQRT1_2];
      const startProj = (event.clientX - screenCenter.x) * screenDir[0] + (event.clientY - screenCenter.y) * screenDir[1];
      drag = {
        ...base,
        kind: 'scale-uniform',
        screenDir,
        screenCenter,
        startProj,
        ghost: originScale.slice(),
        factor: 1,
      };
    } else if (tool === 'move') {
      const unit = GIZMO_AXES[handle.axis];
      const rotQ = qFromEulerYXZ(originRotation);
      const axisVec = state.gizmoSpace === 'local' ? qRotate(rotQ, unit) : unit;
      let normal = v3norm(v3cross(axisVec, cameraForward));
      if (v3len(normal) < 0.1) normal = v3norm(v3cross(axisVec, [0, 1, 0]));
      const denom = v3dot(normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(normal, v3sub(origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      drag = {
        ...base,
        axisVec,
        normal,
        startAxis: v3dot(v3sub(hit, origin), axisVec),
        ghost: origin.slice(),
      };
    } else if (tool === 'rotate') {
      let axisVec;
      if (handle.axis === 'view') axisVec = cameraForward;
      else {
        const unit = GIZMO_AXES[handle.axis];
        const rotQ = qFromEulerYXZ(originRotation);
        axisVec = state.gizmoSpace === 'local' ? qRotate(rotQ, unit) : unit;
      }
      const [b1, b2] = ringBasis(axisVec);
      const denom = v3dot(axisVec, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(axisVec, v3sub(origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const v = v3sub(hit, origin);
      drag = {
        ...base,
        axisVec,
        basis1: b1,
        basis2: b2,
        startAngle: Math.atan2(v3dot(v, b2), v3dot(v, b1)),
        ghost: originRotation.slice(),
        deltaDeg: 0,
      };
    } else {
      const unit = GIZMO_AXES[handle.axis];
      const rotQ = qFromEulerYXZ(originRotation);
      const axisVec = qRotate(rotQ, unit);
      let normal = v3norm(v3cross(axisVec, cameraForward));
      if (v3len(normal) < 0.1) normal = v3norm(v3cross(axisVec, [0, 1, 0]));
      const denom = v3dot(normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(normal, v3sub(origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      drag = {
        ...base,
        axisVec,
        normal,
        startAlong: v3dot(v3sub(hit, origin), axisVec),
        worldLen: Math.max(handle.worldLen ?? 1, 0.05),
        ghost: originScale.slice(),
        factor: 1,
      };
    }
    state.viewportGizmo.dragging = drag;
    state.viewportGizmo.hoverKey = null;
    try { els.viewportInteract.setPointerCapture(event.pointerId); } catch {}
    els.viewportGizmoSvg.classList.add('is-dragging');
    event.preventDefault();
    event.stopPropagation();
    updateViewportInteraction();
  }

  // P2-15 surface snapping: while moving, asynchronously pick the surface under
  // the pointer (excluding the selected ids) and place the pivot at its world
  // hit point. The last request wins; stale responses are ignored.
  function scheduleSurfacePick(drag, event) {
    const rect = viewportImageRect();
    if (!rect || rect.width < 1 || rect.height < 1) return;
    const nx = (event.clientX - rect.left) / rect.width;
    const ny = (event.clientY - rect.top) / rect.height;
    if (nx < 0 || nx > 1 || ny < 0 || ny > 1) return;
    const seq = ++state.viewportGizmo.surfaceSeq;
    drag.surfaceSeq = seq;
    const exclude = selectedEntityIds();
    void api('POST', '/api/pick', { x: nx, y: ny, exclude }).then((payload) => {
      if (state.viewportGizmo.dragging !== drag || drag.surfaceSeq !== seq) return;
      if (!payload?.hit || !Array.isArray(payload.point) || payload.point.length < 3) {
        drag.surfaceHit = null;
        updateViewportInteraction();
        return;
      }
      const point = payload.point.slice(0, 3).map(Number);
      if (point.some((value) => !Number.isFinite(value))) return;
      drag.surfaceHit = { id: payload.hit, point, distance: Number(payload.distance ?? 0) };
      const delta = v3sub(point, drag.origin);
      drag.ghost = v3add(drag.origin, delta).map((n) => Number(n.toFixed(4)));
      for (const target of drag.targets) {
        target.ghostT = v3add(target.originT, delta).map((n) => Number(n.toFixed(4)));
      }
      updateViewportInteraction();
    }).catch(() => {});
  }

  function updateGizmoDrag(event) {
    const drag = state.viewportGizmo.dragging;
    if (!drag) return;
    const cam = viewportCamera(sceneData());
    const rect = viewportImageRect();
    if (!cam || !rect) return;
    const ray = screenRay(cam, (event.clientX - rect.left) / rect.width, (event.clientY - rect.top) / rect.height);
    if (['move', 'move-plane', 'move-view'].includes(drag.kind) && gizmoSnapActive(event, 'surface')) {
      drag.surfaceWanted = true;
      scheduleSurfacePick(drag, event);
      event.preventDefault();
      return;
    }
    if (drag.surfaceWanted) {
      drag.surfaceWanted = false;
      drag.surfaceHit = null;
    }
    if (drag.kind === 'move') {
      const snap = gizmoSnapActive(event, 'grid');
      const denom = v3dot(drag.normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(drag.normal, v3sub(drag.origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const along = v3dot(v3sub(hit, drag.origin), drag.axisVec);
      const delta = along - drag.startAxis;
      if (!Number.isFinite(delta)) return;
      const idx = GIZMO_AXIS_INDEX[drag.axis];
      let applied = delta;
      if (snap) {
        if (state.gizmoSpace === 'world') {
          const snapped = Math.round((drag.origin[idx] + delta) / GIZMO_SNAP_M) * GIZMO_SNAP_M;
          applied = snapped - drag.origin[idx];
        } else {
          applied = Math.round(delta / GIZMO_SNAP_M) * GIZMO_SNAP_M;
        }
      }
      const ghost = drag.origin.slice();
      ghost[idx] = Number((drag.origin[idx] + applied).toFixed(4));
      drag.ghost = ghost;
      drag.appliedDelta = applied;
      for (const target of drag.targets) {
        const next = target.originT.slice();
        next[idx] = Number((target.originT[idx] + applied).toFixed(4));
        target.ghostT = next;
      }
    } else if (drag.kind === 'move-view') {
      const denom = v3dot(drag.normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(drag.normal, v3sub(drag.origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const du = v3dot(v3sub(hit, drag.origin), drag.axisVecs[0]) - drag.startU;
      const dv = v3dot(v3sub(hit, drag.origin), drag.axisVecs[1]) - drag.startV;
      if (!Number.isFinite(du) || !Number.isFinite(dv)) return;
      const delta = v3add(v3scale(drag.axisVecs[0], du), v3scale(drag.axisVecs[1], dv));
      drag.ghost = v3add(drag.origin, delta).map((n) => Number(n.toFixed(4)));
      drag.deltaU = du;
      drag.deltaV = dv;
      for (const target of drag.targets) {
        target.ghostT = v3add(target.originT, delta).map((n) => Number(n.toFixed(4)));
      }
    } else if (drag.kind === 'move-plane') {
      const snap = gizmoSnapActive(event, 'grid');
      const denom = v3dot(drag.normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(drag.normal, v3sub(drag.origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const du = v3dot(v3sub(hit, drag.origin), drag.axisVecs[0]) - drag.startU;
      const dv = v3dot(v3sub(hit, drag.origin), drag.axisVecs[1]) - drag.startV;
      if (!Number.isFinite(du) || !Number.isFinite(dv)) return;
      const aIdx = GIZMO_AXIS_INDEX[drag.axes[0]];
      const bIdx = GIZMO_AXIS_INDEX[drag.axes[1]];
      let appliedU = du;
      let appliedV = dv;
      if (snap) {
        if (state.gizmoSpace === 'world') {
          appliedU = Math.round((drag.origin[aIdx] + du) / GIZMO_SNAP_M) * GIZMO_SNAP_M - drag.origin[aIdx];
          appliedV = Math.round((drag.origin[bIdx] + dv) / GIZMO_SNAP_M) * GIZMO_SNAP_M - drag.origin[bIdx];
        } else {
          appliedU = Math.round(du / GIZMO_SNAP_M) * GIZMO_SNAP_M;
          appliedV = Math.round(dv / GIZMO_SNAP_M) * GIZMO_SNAP_M;
        }
      }
      const ghost = drag.origin.slice();
      ghost[aIdx] = Number((drag.origin[aIdx] + appliedU).toFixed(4));
      ghost[bIdx] = Number((drag.origin[bIdx] + appliedV).toFixed(4));
      drag.ghost = ghost;
      drag.appliedU = appliedU;
      drag.appliedV = appliedV;
      for (const target of drag.targets) {
        const next = target.originT.slice();
        next[aIdx] = Number((target.originT[aIdx] + appliedU).toFixed(4));
        next[bIdx] = Number((target.originT[bIdx] + appliedV).toFixed(4));
        target.ghostT = next;
      }
    } else if (drag.kind === 'rotate') {
      const snap = gizmoSnapActive(event, 'angle');
      const denom = v3dot(drag.axisVec, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(drag.axisVec, v3sub(drag.origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const v = v3sub(hit, drag.origin);
      const angle = Math.atan2(v3dot(v, drag.basis2), v3dot(v, drag.basis1));
      let deltaDeg = (angleNormalize(angle - drag.startAngle) * 180) / Math.PI;
      if (snap) deltaDeg = Math.round(deltaDeg / GIZMO_ANGLE_SNAP_DEG) * GIZMO_ANGLE_SNAP_DEG;
      const qDelta = qFromAxisAngle(drag.axisVec, (deltaDeg * Math.PI) / 180);
      for (const target of drag.targets) {
        const q0 = qFromEulerYXZ(target.originR);
        target.ghostR = eulerYXZFromQuat(qMul(qDelta, q0)).map(normalizeDeg);
        // Rotate positions around the pivot (primary entity origin).
        const r = v3sub(target.originT, drag.pivot);
        target.ghostT = v3add(drag.pivot, qRotate(qDelta, r)).map((n) => Number(n.toFixed(4)));
        target.ghostS = target.originS.slice();
      }
      drag.ghost = drag.targets[drag.targets.length - 1].ghostR;
      drag.deltaDeg = deltaDeg;
    } else if (drag.kind === 'scale-uniform') {
      const snap = gizmoSnapActive(event, 'scale');
      const dx = event.clientX - drag.screenCenter.x;
      const dy = event.clientY - drag.screenCenter.y;
      const curProj = dx * drag.screenDir[0] + dy * drag.screenDir[1];
      let factor = 1 + (curProj - drag.startProj) / 90;
      if (!Number.isFinite(factor)) return;
      if (snap) factor = Math.max(GIZMO_SCALE_SNAP, Math.round(factor / GIZMO_SCALE_SNAP) * GIZMO_SCALE_SNAP);
      else factor = Math.max(0.01, factor);
      for (const target of drag.targets) {
        target.ghostS = target.originS.map((value) => Number((value * factor).toFixed(4)));
        const r = v3sub(target.originT, drag.pivot);
        target.ghostT = v3add(drag.pivot, v3scale(r, factor)).map((n) => Number(n.toFixed(4)));
        target.ghostR = target.originR.slice();
      }
      drag.ghost = drag.targets[drag.targets.length - 1].ghostS;
      drag.factor = factor;
    } else if (drag.kind === 'scale') {
      const snap = gizmoSnapActive(event, 'scale');
      const denom = v3dot(drag.normal, ray.dir);
      if (Math.abs(denom) < 1e-5) return;
      const t = v3dot(drag.normal, v3sub(drag.origin, ray.origin)) / denom;
      const hit = v3add(ray.origin, v3scale(ray.dir, t));
      const along = v3dot(v3sub(hit, drag.origin), drag.axisVec);
      let factor = 1 + (along - drag.startAlong) / Math.max(drag.worldLen, 0.05);
      if (!Number.isFinite(factor)) return;
      if (snap) factor = Math.max(GIZMO_SCALE_SNAP, Math.round(factor / GIZMO_SCALE_SNAP) * GIZMO_SCALE_SNAP);
      else factor = Math.max(0.01, factor);
      const idx = GIZMO_AXIS_INDEX[drag.axis];
      for (const target of drag.targets) {
        const s = target.originS.slice();
        s[idx] = Number((target.originS[idx] * factor).toFixed(4));
        target.ghostS = s;
        // Spread positions from the pivot along the local gizmo axis.
        const r = v3sub(target.originT, drag.pivot);
        const alongAxis = v3dot(r, drag.axisVec);
        target.ghostT = v3add(target.originT, v3scale(drag.axisVec, alongAxis * (factor - 1))).map((n) => Number(n.toFixed(4)));
        target.ghostR = target.originR.slice();
      }
      drag.ghost = drag.targets[drag.targets.length - 1].ghostS;
      drag.factor = factor;
    }
    updateViewportInteraction();
    event.preventDefault();
  }

  function finishGizmoDrag(cancelled = false) {
    const drag = state.viewportGizmo.dragging;
    if (!drag) return;
    state.viewportGizmo.dragging = null;
    try { els.viewportInteract.releasePointerCapture(drag.pointerId); } catch {}
    els.viewportGizmoSvg.classList.remove('is-dragging');
    if (cancelled) {
      updateViewportInteraction();
      return;
    }
    const scene = sceneData();
    if (!scene) {
      updateViewportInteraction();
      return;
    }
    const changed = (current, next) => {
      const length = Math.max(current?.length ?? 0, next?.length ?? 0, 3);
      for (let i = 0; i < length; i += 1) {
        if (Math.abs(Number(current?.[i] ?? 0) - Number(next?.[i] ?? 0)) > 1e-6) return true;
      }
      return false;
    };
    if (drag.altDuplicate) {
      // Alt-drag: spawn the drag targets (copies) at their ghost transforms in
      // one apply; originals are untouched. No movement = no duplicate.
      const moved = drag.targets.some((target) => (
        changed(target.originT, target.ghostT) || changed(target.originR, target.ghostR) || changed(target.originS, target.ghostS)
      ));
      if (!moved) {
        updateViewportInteraction();
        return;
      }
      const spawnOps = drag.targets.map((target) => {
        const copy = deepClone(target.dupEntity);
        copy.transform = {
          ...(copy.transform ?? {}),
          translation: target.ghostT,
          rotation_euler_deg: target.ghostR,
          scale: target.ghostS,
        };
        return { op: 'spawn', id: target.id, entity: copy };
      });
      const copyIds = drag.targets.map((target) => target.id);
      updateViewportInteraction();
      void applySceneOps(spawnOps, {
        source: 'edit',
        selectTab: 'entities',
        selectEntityIds: copyIds,
        successMessage: `已 Alt 拖拽复制 ${copyIds.length} 个实体（源 ${drag.sourcePrimaryId}）· spawn + 位移 · apply 可 undo`,
      });
      return;
    }
    const ops = [];
    let changedCount = 0;
    for (const target of drag.targets) {
      const entity = scene.entities?.[target.id];
      if (!entity) continue;
      const tf = entity.transform ?? {};
      const tChanged = changed(tf.translation, target.ghostT);
      const rChanged = changed(tf.rotation_euler_deg, target.ghostR);
      const sChanged = changed(tf.scale, target.ghostS);
      if (drag.kind === 'move' || drag.kind === 'move-plane' || drag.kind === 'move-view') {
        if (tChanged) ops.push({ op: 'set', path: `entities.${target.id}.transform.translation`, value: target.ghostT });
      } else if (drag.kind === 'rotate') {
        if (tChanged) ops.push({ op: 'set', path: `entities.${target.id}.transform.translation`, value: target.ghostT });
        if (rChanged) ops.push({ op: 'set', path: `entities.${target.id}.transform.rotation_euler_deg`, value: target.ghostR });
      } else {
        if (tChanged) ops.push({ op: 'set', path: `entities.${target.id}.transform.translation`, value: target.ghostT });
        if (sChanged) ops.push({ op: 'set', path: `entities.${target.id}.transform.scale`, value: target.ghostS });
      }
      if (tChanged || rChanged || sChanged) changedCount += 1;
    }
    if (ops.length === 0 || changedCount === 0) {
      updateViewportInteraction();
      return;
    }
    const n = changedCount;
    const idx = GIZMO_AXIS_INDEX[drag.axis] ?? 0;
    let message;
    if (drag.kind === 'move') {
      const delta = drag.ghost[idx] - drag.origin[idx];
      message = n === 1
        ? `已移动 ${drag.entityId}：${drag.axis.toUpperCase()} ${delta >= 0 ? '+' : ''}${delta.toFixed(2)} m · 0.1 m 吸附${state.gizmoSnap ? '（Ctrl 关闭）' : ''} · apply 可 undo`
        : `已移动 ${n} 个实体（枢轴 ${drag.entityId}）：${drag.axis.toUpperCase()} ${delta >= 0 ? '+' : ''}${delta.toFixed(2)} m · 0.1 m 吸附 · apply 可 undo`;
    } else if (drag.kind === 'move-view') {
      const delta = v3sub(drag.ghost, drag.origin);
      const deltaText = `ΔX ${delta[0] >= 0 ? '+' : ''}${delta[0].toFixed(2)} / ΔY ${delta[1] >= 0 ? '+' : ''}${delta[1].toFixed(2)} / ΔZ ${delta[2] >= 0 ? '+' : ''}${delta[2].toFixed(2)} m`;
      message = n === 1
        ? `已移动 ${drag.entityId}：视图平面 ${deltaText} · 自由移动（不吸附）· apply 可 undo`
        : `已移动 ${n} 个实体（枢轴 ${drag.entityId}）：视图平面 ${deltaText} · 自由移动（不吸附）· apply 可 undo`;
    } else if (drag.kind === 'move-plane') {
      const aIdx = GIZMO_AXIS_INDEX[drag.axes[0]];
      const bIdx = GIZMO_AXIS_INDEX[drag.axes[1]];
      const dA = drag.ghost[aIdx] - drag.origin[aIdx];
      const dB = drag.ghost[bIdx] - drag.origin[bIdx];
      const deltaText = `Δ${drag.axes[0].toUpperCase()} ${dA >= 0 ? '+' : ''}${dA.toFixed(2)} / Δ${drag.axes[1].toUpperCase()} ${dB >= 0 ? '+' : ''}${dB.toFixed(2)} m`;
      message = n === 1
        ? `已移动 ${drag.entityId}：${drag.plane.toUpperCase()} 平面 ${deltaText} · 0.1 m 吸附${state.gizmoSnap ? '（Ctrl 关闭）' : ''} · apply 可 undo`
        : `已移动 ${n} 个实体（枢轴 ${drag.entityId}）：${drag.plane.toUpperCase()} 平面 ${deltaText} · 0.1 m 吸附 · apply 可 undo`;
    } else if (drag.kind === 'rotate') {
      const label = drag.axis === 'view' ? 'VIEW' : drag.axis.toUpperCase();
      const deg = Number(drag.deltaDeg ?? 0);
      message = n === 1
        ? `已旋转 ${drag.entityId}：绕 ${label} ${deg >= 0 ? '+' : ''}${deg.toFixed(0)}° · ${GIZMO_ANGLE_SNAP_DEG}° 吸附${state.gizmoSnap ? '（Ctrl 关闭）' : ''} · apply 可 undo`
        : `已旋转 ${n} 个实体（绕枢轴 ${drag.entityId}）：${label} ${deg >= 0 ? '+' : ''}${deg.toFixed(0)}° · ${GIZMO_ANGLE_SNAP_DEG}° 吸附 · apply 可 undo`;
    } else if (drag.kind === 'scale-uniform') {
      message = n === 1
        ? `已等比缩放 ${drag.entityId}：×${Number(drag.factor ?? 1).toFixed(2)} → ${Number(drag.ghost[0]).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附 · apply 可 undo`
        : `已等比缩放 ${n} 个实体（枢轴 ${drag.entityId}）：×${Number(drag.factor ?? 1).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附 · apply 可 undo`;
    } else {
      message = n === 1
        ? `已缩放 ${drag.entityId}：${drag.axis.toUpperCase()} ×${Number(drag.factor ?? 1).toFixed(2)} → ${Number(drag.ghost[idx]).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附 · apply 可 undo`
        : `已缩放 ${n} 个实体（枢轴 ${drag.entityId}）：${drag.axis.toUpperCase()} ×${Number(drag.factor ?? 1).toFixed(2)} · ${GIZMO_SCALE_SNAP}× 吸附 · apply 可 undo`;
    }
    if (drag.surfaceHit && ['move', 'move-plane', 'move-view'].includes(drag.kind)) {
      const targetText = n === 1 ? drag.entityId : `${n} 个实体（枢轴 ${drag.entityId}）`;
      message = `已表面吸附 ${targetText} → ${drag.surfaceHit.id} (${drag.surfaceHit.point.map((value) => value.toFixed(2)).join(', ')}) · 自由表面移动（覆盖轴/网格约束） · apply 可 undo`;
    }
    updateViewportInteraction();
    void applySceneOps(ops, {
      source: 'edit',
      selectTab: 'entities',
      selectEntityIds: drag.targets.map((target) => target.id),
      successMessage: message,
    });
  }

  async function viewportPickAt(clientX, clientY, sourceEvent = null) {
    const rect = viewportImageRect();
    if (!rect || state.viewportGizmo.busy) return;
    const x = (clientX - rect.left) / rect.width;
    const y = (clientY - rect.top) / rect.height;
    if (x < 0 || x > 1 || y < 0 || y > 1) return;
    state.viewportGizmo.busy = true;
    try {
      const payload = await api('POST', '/api/pick', { x, y });
      state.viewportGizmo.lastPick = payload;
      state.viewportGizmo.lastPickError = null;
      if (els.viewportInteract) {
        els.viewportInteract.dataset.lastPick = payload?.hit ?? '';
        els.viewportInteract.dataset.lastPickError = '';
      }
      if (payload?.hit && sceneData()?.entities?.[payload.hit]) {
        const additive = Boolean(sourceEvent?.shiftKey || sourceEvent?.ctrlKey || sourceEvent?.metaKey);
        selectEntity(payload.hit, { additive });
        appendSystem('info', `视口拾取：${payload.hit}（${payload.kind ?? 'entity'} · ${Number(payload.distance ?? 0).toFixed(2)} m）`);
      }
    } catch (error) {
      state.viewportGizmo.lastPickError = error instanceof ApiError ? error.message : String(error?.message || error);
      if (els.viewportInteract) els.viewportInteract.dataset.lastPickError = state.viewportGizmo.lastPickError;
      appendSystem('error', `视口拾取失败：${state.viewportGizmo.lastPickError}`);
    } finally {
      state.viewportGizmo.busy = false;
      updateViewportInteraction();
    }
  }

  // ── P2-13 camera navigation (PNG viewport: commits + re-renders on release) ──

  function cameraNavPivot(scene, cameraId) {
    const selectedId = state.sceneSelection?.entityId;
    if (selectedId && selectedId !== cameraId) {
      const translation = scene?.entities?.[selectedId]?.transform?.translation;
      if (Array.isArray(translation)) return translation.slice(0, 3).map(Number);
    }
    return [0, 0, 0];
  }

  function cameraNavContext() {
    const scene = sceneData();
    const cam = viewportCamera(scene);
    const rect = viewportImageRect();
    if (!scene || !cam || !rect) return null;
    const entity = scene.entities?.[cam.id];
    const tf = entity?.transform ?? {};
    return {
      cameraId: cam.id,
      originT: (Array.isArray(tf.translation) ? tf.translation : [0, 0, 0]).slice(0, 3).map(Number),
      originR: (Array.isArray(tf.rotation_euler_deg) ? tf.rotation_euler_deg : [0, 0, 0]).slice(0, 3).map(Number),
      pivot: cameraNavPivot(scene, cam.id),
      fovDeg: Number(cam.fovDeg ?? 45),
      cam,
      rect,
    };
  }

  function startCameraDrag(event, mode) {
    const ctx = cameraNavContext();
    if (!ctx) return;
    state.viewportGizmo.cameraDrag = {
      mode,
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      ...ctx,
      newT: ctx.originT.slice(),
      newR: ctx.originR.slice(),
      hint: '',
    };
    state.viewportGizmo.hoverKey = null;
    try { els.viewportInteract.setPointerCapture(event.pointerId); } catch {}
    els.viewportInteract.classList.add('is-camera-nav');
    event.preventDefault();
    event.stopPropagation();
    updateViewportInteraction();
  }

  function updateCameraDrag(event) {
    const drag = state.viewportGizmo.cameraDrag;
    if (!drag) return;
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    const q0 = qFromEulerYXZ(drag.originR);
    if (drag.mode === 'orbit') {
      const yaw = -dx * 0.008;
      const pitch = -dy * 0.006;
      const qYaw = qFromAxisAngle([0, 1, 0], yaw);
      const right0 = qRotate(q0, [1, 0, 0]);
      const qPitch = qFromAxisAngle(right0, pitch);
      const qDelta = qMul(qPitch, qYaw);
      drag.newT = v3add(drag.pivot, qRotate(qDelta, v3sub(drag.originT, drag.pivot))).map((n) => Number(n.toFixed(4)));
      drag.newR = eulerYXZFromQuat(qMul(qDelta, q0)).map(normalizeDeg);
      drag.yawDeg = (yaw * 180) / Math.PI;
      drag.pitchDeg = (pitch * 180) / Math.PI;
      drag.hint = `环绕相机 · Δyaw ${drag.yawDeg >= 0 ? '+' : ''}${drag.yawDeg.toFixed(0)}° / Δpitch ${drag.pitchDeg >= 0 ? '+' : ''}${drag.pitchDeg.toFixed(0)}° · 松手后重渲染（PNG 视口，非实时）`;
    } else if (drag.mode === 'pan') {
      const right = qRotate(q0, [1, 0, 0]);
      const up = qRotate(q0, [0, 1, 0]);
      const distance = Math.max(0.25, v3len(v3sub(drag.originT, drag.pivot)));
      const worldPerPx = (2 * distance * Math.tan(((drag.fovDeg * Math.PI) / 180) / 2)) / Math.max(1, drag.rect.height);
      const shift = v3add(v3scale(right, -dx * worldPerPx), v3scale(up, dy * worldPerPx));
      drag.newT = v3add(drag.originT, shift).map((n) => Number(n.toFixed(4)));
      drag.newR = drag.originR.slice();
      drag.hint = `平移相机 · Δ ${shift[0] >= 0 ? '+' : ''}${shift[0].toFixed(2)} / ${shift[1] >= 0 ? '+' : ''}${shift[1].toFixed(2)} / ${shift[2] >= 0 ? '+' : ''}${shift[2].toFixed(2)} m · 松手后重渲染（PNG 视口，非实时）`;
    } else {
      const factor = Math.min(5, Math.max(0.2, Math.exp(dy * 0.008)));
      drag.newT = v3add(drag.pivot, v3scale(v3sub(drag.originT, drag.pivot), factor)).map((n) => Number(n.toFixed(4)));
      drag.newR = drag.originR.slice();
      drag.factor = factor;
      drag.hint = `推拉相机 · ×${factor.toFixed(2)} · 松手后重渲染（PNG 视口，非实时）`;
    }
    updateViewportInteraction();
    event.preventDefault();
  }

  function finishCameraDrag(cancelled = false) {
    const drag = state.viewportGizmo.cameraDrag;
    if (!drag) return;
    state.viewportGizmo.cameraDrag = null;
    try { els.viewportInteract?.releasePointerCapture(drag.pointerId); } catch {}
    els.viewportInteract?.classList.remove('is-camera-nav');
    if (cancelled) {
      updateViewportInteraction();
      return;
    }
    const changed = (a, b) => a.some((value, index) => Math.abs(Number(value) - Number(b?.[index] ?? 0)) > 1e-4);
    const tChanged = changed(drag.newT, drag.originT);
    const rChanged = changed(drag.newR, drag.originR);
    if (!tChanged && !rChanged) {
      updateViewportInteraction();
      return;
    }
    const ops = [];
    if (tChanged) ops.push({ op: 'set', path: `entities.${drag.cameraId}.transform.translation`, value: drag.newT });
    if (rChanged) ops.push({ op: 'set', path: `entities.${drag.cameraId}.transform.rotation_euler_deg`, value: drag.newR });
    const label = drag.mode === 'orbit' ? '环绕' : drag.mode === 'pan' ? '平移' : '推拉';
    const detail = drag.mode === 'orbit'
      ? `Δyaw ${drag.yawDeg >= 0 ? '+' : ''}${Number(drag.yawDeg ?? 0).toFixed(0)}° / Δpitch ${drag.pitchDeg >= 0 ? '+' : ''}${Number(drag.pitchDeg ?? 0).toFixed(0)}°`
      : drag.mode === 'pan'
        ? '视口平移'
        : `×${Number(drag.factor ?? 1).toFixed(2)}`;
    updateViewportInteraction();
    void applySceneOps(ops, {
      source: 'edit',
      successMessage: `相机${label} ${detail} · 松手后重渲染（PNG 视口，非实时）· apply 可 undo`,
    });
  }

  function cameraDollyAt(clientX, clientY, deltaY) {
    if (!viewportInteractionEnabled() || state.busy || state.viewportGizmo.dragging || state.viewportGizmo.boxDrag || state.viewportGizmo.cameraDrag) return;
    const ctx = cameraNavContext();
    if (!ctx) return;
    const factor = Math.min(5, Math.max(0.2, Math.exp(Number(deltaY || 0) * 0.0015)));
    if (!Number.isFinite(factor) || Math.abs(factor - 1) < 1e-4) return;
    const newT = v3add(ctx.pivot, v3scale(v3sub(ctx.originT, ctx.pivot), factor)).map((n) => Number(n.toFixed(4)));
    if (newT.every((value, index) => Math.abs(value - ctx.originT[index]) < 1e-4)) return;
    void applySceneOps(
      [{ op: 'set', path: `entities.${ctx.cameraId}.transform.translation`, value: newT }],
      { source: 'edit', successMessage: `相机推拉 ×${factor.toFixed(2)} · 松手后重渲染（PNG 视口，非实时）· apply 可 undo` },
    );
  }

  function entityFrameRadius(entity) {
    const scale = (Array.isArray(entity?.transform?.scale) ? entity.transform.scale : [1, 1, 1]).map((value) => Math.abs(Number(value) || 1));
    let half = [0.5, 0.5, 0.5];
    if (entity?.model) {
      // No asset AABB on the client yet; use a conservative generic model radius.
      half = [4, 3, 4];
    } else {
      const primitive = entity?.mesh?.primitive ?? 'cube';
      if (primitive === 'plane') half = [0.5, 0.01, 0.5];
      else if (primitive === 'torus') half = [0.5, 0.15, 0.5];
      else if (primitive === 'capsule') half = [0.25, 0.5, 0.25];
    }
    return Math.hypot(half[0] * scale[0], half[1] * scale[1], half[2] * scale[2]);
  }

  function frameSelectedEntity() {
    if (state.busy) return;
    const scene = sceneData();
    const ctx = cameraNavContext();
    const id = state.sceneSelection?.entityId;
    if (!scene || !ctx || !id || !scene.entities?.[id]) {
      appendSystem('info', '聚焦选中：请先选中一个实体');
      return;
    }
    const entity = scene.entities[id];
    const translation = entity.transform?.translation;
    const pivot = id === ctx.cameraId || !Array.isArray(translation) ? [0, 0, 0] : translation.slice(0, 3).map(Number);
    let direction = v3norm(v3sub(ctx.originT, pivot));
    if (v3len(direction) < 0.01) direction = v3norm([0.65, 0.55, 1]);
    const radius = entityFrameRadius(entity);
    // 4× the bounding radius keeps the framed object about a third of the view.
    // (The software render helper times out on screenshots when the camera gets
    // extremely close to the hero cube, so do not tighten this below ~3.5×.)
    const distance = Math.max(1.5, radius * 4.0);
    const newT = v3add(pivot, v3scale(direction, distance)).map((n) => Number(n.toFixed(4)));
    const forward = v3norm(v3sub(pivot, newT));
    const pitch = (Math.asin(Math.max(-1, Math.min(1, forward[1]))) * 180) / Math.PI;
    const yaw = (Math.atan2(-forward[0], -forward[2]) * 180) / Math.PI;
    const newR = [Number(pitch.toFixed(4)), Number(yaw.toFixed(4)), 0];
    const ops = [
      { op: 'set', path: `entities.${ctx.cameraId}.transform.translation`, value: newT },
      { op: 'set', path: `entities.${ctx.cameraId}.transform.rotation_euler_deg`, value: newR },
    ];
    void applySceneOps(ops, {
      source: 'edit',
      successMessage: `已聚焦 ${id}（F）：相机距离 ${distance.toFixed(2)} m · 松手后重渲染（PNG 视口）· apply 可 undo`,
    });
  }

  function startBoxDrag(event) {
    state.viewportGizmo.boxDrag = {
      startX: event.clientX,
      startY: event.clientY,
      pointerId: event.pointerId,
      moved: false,
    };
    try { els.viewportInteract.setPointerCapture(event.pointerId); } catch {}
    event.preventDefault();
  }

  function updateBoxDrag(event) {
    const box = state.viewportGizmo.boxDrag;
    if (!box || !els.gizmoBox || !els.viewportInteract) return;
    const dx = event.clientX - box.startX;
    const dy = event.clientY - box.startY;
    if (!box.moved && Math.hypot(dx, dy) < 5) return;
    box.moved = true;
    const ir = els.viewportInteract.getBoundingClientRect();
    const sx = Math.max(0, Math.min(ir.width, box.startX - ir.left));
    const sy = Math.max(0, Math.min(ir.height, box.startY - ir.top));
    const ex = Math.max(0, Math.min(ir.width, event.clientX - ir.left));
    const ey = Math.max(0, Math.min(ir.height, event.clientY - ir.top));
    els.gizmoBox.style.left = `${Math.min(sx, ex)}px`;
    els.gizmoBox.style.top = `${Math.min(sy, ey)}px`;
    els.gizmoBox.style.width = `${Math.abs(ex - sx)}px`;
    els.gizmoBox.style.height = `${Math.abs(ey - sy)}px`;
    els.gizmoBox.hidden = false;
    event.preventDefault();
  }

  function finishBoxDrag(event, cancelled = false) {
    const box = state.viewportGizmo.boxDrag;
    if (!box) return;
    state.viewportGizmo.boxDrag = null;
    try { els.viewportInteract?.releasePointerCapture(box.pointerId); } catch {}
    if (els.gizmoBox) els.gizmoBox.hidden = true;
    if (cancelled || !event) return;
    if (!box.moved) {
      // A Shift-click without dragging behaves like an additive pick.
      void viewportPickAt(box.startX, box.startY, event);
      return;
    }
    const ir = els.viewportInteract?.getBoundingClientRect();
    if (!ir || ir.width < 1 || ir.height < 1) return;
    const norm = (value, origin, length) => Math.max(0, Math.min(1, (value - origin) / length));
    const x0 = norm(Math.min(box.startX, event.clientX), ir.left, ir.width);
    const x1 = norm(Math.max(box.startX, event.clientX), ir.left, ir.width);
    const y0 = norm(Math.min(box.startY, event.clientY), ir.top, ir.height);
    const y1 = norm(Math.max(box.startY, event.clientY), ir.top, ir.height);
    if (x1 - x0 < 0.002 || y1 - y0 < 0.002) return;
    void viewportPickBox({ x0, y0, x1, y1 });
  }

  async function viewportPickBox(rect) {
    try {
      const payload = await api('POST', '/api/pick-box', rect);
      const scene = sceneData();
      const hits = (Array.isArray(payload?.hits) ? payload.hits : []).filter((id) => scene?.entities?.[id]);
      if (hits.length === 0) {
        appendSystem('info', `框选：未命中可拾取实体（tested ${payload?.tested ?? '—'}）`);
        return;
      }
      const next = selectedEntityIds();
      for (const id of hits) if (!next.includes(id)) next.push(id);
      setEntitySelection(next);
      state.sceneTab = 'entities';
      state.sceneError = null;
      state.sceneConfirmDelete = null;
      state.sceneFormDirty = false;
      renderScenePanel(true);
      updateViewportInteraction();
      renderEditorChrome();
      appendSystem('info', `框选：命中 ${hits.length} 个实体（tested ${payload?.tested ?? '—'}）· 枢轴 = ${state.sceneSelection.entityId}`);
    } catch (error) {
      const info = error instanceof ApiError ? error.message : String(error?.message || error);
      appendSystem('error', `框选失败：${info}`);
    }
  }

  function bindViewportInteraction() {
    const interact = els.viewportInteract;
    if (!interact) return;
    interact.addEventListener('pointerdown', (event) => {
      if (event.button === 2) {
        if (state.viewportGizmo.dragging) {
          event.preventDefault();
          finishGizmoDrag(true);
        }
        if (state.viewportGizmo.boxDrag) {
          event.preventDefault();
          finishBoxDrag(null, true);
        }
        if (state.viewportGizmo.cameraDrag) {
          event.preventDefault();
          finishCameraDrag(true);
        }
        return;
      }
      if (state.viewportGizmo.cameraDrag) return;
      if (event.button === 1) {
        if (!viewportInteractionEnabled() || state.viewportGizmo.cameraDrag) return;
        const mode = event.shiftKey ? 'pan' : (event.ctrlKey || event.altKey ? 'dolly' : 'orbit');
        startCameraDrag(event, mode);
        return;
      }
      if (event.button !== 0 || !viewportInteractionEnabled()) return;
      const handle = gizmoHandleAt(event.clientX, event.clientY);
      if (handle) {
        beginGizmoDrag(handle, event);
        return;
      }
      // P2-11: Shift+drag draws a marquee; Shift+click (no movement) falls back
      // to an additive pick on pointerup.
      if (event.shiftKey) {
        startBoxDrag(event);
        return;
      }
      // P2-23: Alt+click an entity (not a gizmo handle) duplicates just that
      // entity in place; locked entities / empty hits are ignored with a log.
      if (event.altKey && !event.ctrlKey && !event.metaKey) {
        event.preventDefault();
        void altClickDuplicateAt(event.clientX, event.clientY);
        return;
      }
      void viewportPickAt(event.clientX, event.clientY, event);
    });
    interact.addEventListener('pointermove', (event) => {
      if (state.viewportGizmo.cameraDrag) {
        updateCameraDrag(event);
        return;
      }
      if (state.viewportGizmo.boxDrag) {
        updateBoxDrag(event);
        return;
      }
      if (state.viewportGizmo.dragging) {
        updateGizmoDrag(event);
        return;
      }
      const handle = viewportInteractionEnabled() ? gizmoHandleAt(event.clientX, event.clientY) : null;
      const key = gizmoHoverKey(handle);
      if (state.viewportGizmo.hoverKey !== key) {
        state.viewportGizmo.hoverKey = key;
        updateViewportInteraction();
      }
    });
    interact.addEventListener('pointerleave', () => {
      if (state.viewportGizmo.dragging || state.viewportGizmo.boxDrag) return;
      if (state.viewportGizmo.hoverKey !== null) {
        state.viewportGizmo.hoverKey = null;
        updateViewportInteraction();
      }
    });
    interact.addEventListener('pointerup', (event) => {
      if (state.viewportGizmo.cameraDrag) {
        event.preventDefault();
        finishCameraDrag(false);
        return;
      }
      if (state.viewportGizmo.boxDrag) {
        event.preventDefault();
        finishBoxDrag(event, false);
        return;
      }
      if (!state.viewportGizmo.dragging) return;
      event.preventDefault();
      finishGizmoDrag(false);
    });
    interact.addEventListener('pointercancel', (event) => {
      if (state.viewportGizmo.cameraDrag) finishCameraDrag(true);
      if (state.viewportGizmo.boxDrag) finishBoxDrag(event, true);
      if (state.viewportGizmo.dragging) finishGizmoDrag(true);
    });
    interact.addEventListener('lostpointercapture', () => {
      if (state.viewportGizmo.cameraDrag) finishCameraDrag(true);
      if (state.viewportGizmo.boxDrag) finishBoxDrag(null, true);
      if (state.viewportGizmo.dragging) finishGizmoDrag(true);
    });
    // P2-12: right-click during a drag cancels the whole drag (Talos behaviour).
    interact.addEventListener('contextmenu', (event) => event.preventDefault());
    window.addEventListener('contextmenu', (event) => {
      if (!state.viewportGizmo.dragging && !state.viewportGizmo.boxDrag && !state.viewportGizmo.cameraDrag) return;
      event.preventDefault();
      if (state.viewportGizmo.boxDrag) finishBoxDrag(null, true);
      if (state.viewportGizmo.cameraDrag) finishCameraDrag(true);
      if (state.viewportGizmo.dragging) finishGizmoDrag(true);
    }, true);
    interact.addEventListener('wheel', (event) => {
      if (!viewportInteractionEnabled()) return;
      event.preventDefault();
      cameraDollyAt(event.clientX, event.clientY, event.deltaY);
    }, { passive: false });
    window.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && state.viewportGizmo.cameraDrag) {
        event.preventDefault();
        event.stopPropagation();
        finishCameraDrag(true);
        return;
      }
      if (event.key === 'Escape' && state.viewportGizmo.boxDrag) {
        event.preventDefault();
        event.stopPropagation();
        finishBoxDrag(null, true);
        return;
      }
      if (event.key === 'Escape' && state.viewportGizmo.dragging) {
        event.preventDefault();
        event.stopPropagation();
        finishGizmoDrag(true);
      }
    });
  }

  function renderViewport() {
    const mode = VIEW_KEYS.includes(state.viewMode) ? state.viewMode : 'before';
    const summary = state.server?.scene_summary ?? {};
    const online = state.connected && !!state.server;
    const loading = state.loading && !state.server;
    const image = els.viewportImage;
    const rt = state.runtime;
    const rtAvailable = online && state.runtimeAux === 'ready' && !!rt && rt.available === true;
    const rtUsable = runtimeUsable();
    if (state.runtimeView && !rtUsable) state.runtimeView = false;
    const runtimeActive = state.runtimeView && !!rtUsable;
    const frameCount = rtUsable ? rtUsable.frames.length : Math.max(0, rt?.frame_count ?? 0);
    let frameIndex = 0;
    if (frameCount > 0) {
      frameIndex = Math.min(
        Math.max(Number.isInteger(state.runtimeFrame) ? state.runtimeFrame : 0, 0),
        frameCount - 1,
      );
      if (rtUsable) state.runtimeFrame = frameIndex;
    }
    const runtimeBusy = state.busy === 'runtime' || state.runtimeBusy;
    const staticPlaying = state.playing && online;
    const playing = rtAvailable ? state.runtimePlaying : staticPlaying;

    els.app.dataset.view = runtimeActive ? 'runtime' : mode;
    els.app.dataset.runtime = rtAvailable ? 'available' : state.runtimeAux === 'ready' ? 'unavailable' : 'pending';
    els.app.dataset.runtimeView = String(runtimeActive);
    els.app.dataset.playing = String(playing);
    for (const btn of els.viewButtons) {
      btn.setAttribute('aria-pressed', String(!runtimeActive && btn.dataset.view === mode));
      btn.disabled = runtimeBusy;
    }

    els.viewportModeText.textContent = runtimeActive ? 'RUNTIME' : VIEW_LABELS[mode].chip;
    els.viewportRevChip.textContent = state.server ? `rev ${state.server.revision}` : 'rev —';
    const summaryInfo = mediaSummary();
    els.viewportMediaChip.textContent = online
      ? `渲染: ${runtimeActive ? 'runtime' : summaryInfo.short}`
      : loading
        ? '渲染: 读取中…'
        : '渲染: 离线';

    if (!online && !loading) {
      els.viewportSourceLabel.textContent = 'offline';
      els.viewportSourceLabel.title = '';
      image.hidden = true;
      els.viewportFallback.hidden = false;
      els.viewportFallbackTitle.textContent = '无法连接 Studio 服务';
      els.viewportFallbackText.textContent = '请启动 Studio 服务（Node mock: node server.mjs；真实后端: nx-studio-server），然后点击右上角「刷新」重试。';
    } else if (runtimeActive) {
      const frameUrl = rtUsable.frames[frameIndex];
      const label = runtimeFrameLabel(frameUrl);
      els.viewportSourceLabel.textContent = label;
      els.viewportSourceLabel.title = `运行时预览烘焙帧 frame ${frameIndex} / ${frameCount} · ${frameUrl}`;
      if (state.imageFailed) {
        image.hidden = true;
        els.viewportFallback.hidden = false;
        els.viewportFallbackTitle.textContent = '运行时预览帧加载失败';
        els.viewportFallbackText.textContent = `无法读取 ${label}。点「重置」回到静态视图，或再次播放 / 单步重新生成预览。`;
      } else {
        const url = runtimeFrameSrc(frameUrl, state.runtimeNonce);
        if (image.getAttribute('src') !== url) {
          // Keep the previous frame visible until the new one loads (frames are preloaded).
          image.setAttribute('src', url);
        }
        if (image.complete && image.naturalWidth > 0) {
          image.hidden = false;
          els.viewportFallback.hidden = true;
        }
        image.setAttribute('alt', `运行时预览帧 ${frameIndex} / ${frameCount}`);
      }
    } else if (state.imageFailed) {
      els.viewportSourceLabel.textContent = mediaPathLabel(mode);
      image.hidden = true;
      els.viewportFallback.hidden = false;
      els.viewportFallbackTitle.textContent = '图像加载失败';
      els.viewportFallbackText.textContent = '无法读取渲染图（/files/…）。确认 Studio 服务仍在运行，或点击「刷新」重试。';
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
    if (runtimeActive) bits.push(`运行时预览 ${frameIndex + 1}/${frameCount}`);
    else if (rtAvailable) bits.push(rtUsable ? '运行时预览就绪' : '运行时预览待生成');
    els.sceneMeta.textContent = bits.length > 0 ? bits.join(' · ') : '—';

    // media note
    let note;
    if (loading) note = { text: '渲染资产：读取中…', tone: 'ok' };
    else if (!online) note = { text: '渲染资产：服务离线（等待连接）', tone: 'bad' };
    else if (runtimeActive) {
      note = { text: `渲染资产：runtime 烘焙帧（${frameIndex}/${frameCount}，preview/frame-XXX.png）`, tone: 'ok' };
    } else note = summaryInfo;
    els.mediaNote.textContent = note.text;
    els.mediaNote.className = `media-note ${note.tone === 'ok' ? 'is-ok' : note.tone === 'bad' ? 'is-bad' : 'is-warn'}`;

    // transport: runtime preview when available; otherwise the original static toggle
    els.playBtn.setAttribute('aria-pressed', String(playing));
    els.playIcon.innerHTML = playing ? ICONS.pause : ICONS.play;
    els.playLabel.textContent = runtimeBusy ? '渲染中…' : playing ? '暂停' : '播放';
    els.playBtn.disabled = !online || state.busy !== null;
    els.playBtn.title = rtAvailable
      ? runtimeBusy
        ? '正在渲染运行时预览帧…'
        : '运行时预览：播放 / 暂停（未烘焙或场景已变更时会先 POST /api/runtime/preview）'
      : '播放 / 暂停（在 before / after 静态图对之间切换）';
    els.playingChip.hidden = !playing;
    if (els.playingChipText) {
      els.playingChipText.textContent =
        runtimeActive && state.runtimePlaying
          ? `RUNTIME PREVIEW · 烘焙帧 ${frameIndex + 1}/${frameCount}`
          : playing
            ? '播放演示中 · 静态图对'
            : '播放演示中';
    }
    if (els.runtimeStepBtn) {
      els.runtimeStepBtn.hidden = !rtAvailable;
      els.runtimeStepBtn.disabled = !online || state.busy !== null || !rtAvailable;
      els.runtimeStepBtn.title = '单步：暂停并前进一帧（没有预览 / 预览失效时先生成）';
    }
    els.resetViewBtn.title = rtAvailable
      ? '运行时预览：停止并回到 frame 0（没有可用预览时回到 Before）'
      : '回到 Before 并停止播放';
    els.resetViewBtn.disabled = runtimeBusy;

    let transportText;
    const neverBaked = rtAvailable && rt.rendered_at === null && rt.rendered_revision === null;
    if (!online) transportText = '离线 · 无法播放';
    else if (rtAvailable) {
      if (runtimeBusy) transportText = '渲染运行预览…';
      else if (state.runtimePlaying) transportText = `运行时预览播放中 · ${rt.fps} fps${rt.loop ? ' · loop' : ''}`;
      else if (state.runtimeError) transportText = `运行时预览错误：${truncate(state.runtimeError.message, 44)}`;
      else if (rtUsable) transportText = `运行时预览 · frame ${frameIndex} / ${frameCount}`;
      else if (rt.dirty) {
        transportText = neverBaked
          ? '运行时预览待烘焙 · 点击播放或单步生成'
          : '运行时预览已失效（场景已变更）· 播放 / 单步将重新烘焙';
      }
      else transportText = '运行时预览可用 · 点击播放烘焙';
    } else if (playing) transportText = '播放演示中 · before / after 静态图对';
    else transportText = '播放演示：before / after 静态图对';
    els.transportNote.textContent = transportText;

    // P2-1 runtime info bar (only when the backend reports runtime available)
    if (els.runtimeBar) {
      els.runtimeBar.hidden = !rtAvailable;
      if (rtAvailable) {
        const fps = rt.fps || 8;
        const t = (frameIndex / fps).toFixed(2);
        els.runtimeInfo.textContent = `frame ${frameIndex} / ${frameCount} · t ${t} s · ${fps} fps · ${rt.loop ? 'loop' : 'once'}`;
        if (els.runtimeScrub) {
          els.runtimeScrub.max = String(Math.max(0, frameCount - 1));
          els.runtimeScrub.value = String(frameCount > 0 ? frameIndex : 0);
          els.runtimeScrub.disabled = !online || state.busy !== null || state.runtimeActionPending || frameCount <= 1;
          els.runtimeScrub.setAttribute(
            'aria-valuetext',
            frameCount > 0 ? `frame ${frameIndex} / ${frameCount} · t ${t} s` : '没有可滚动帧',
          );
        }
        if (els.runtimeScrubLabel) {
          els.runtimeScrubLabel.textContent = frameCount > 0 ? `frame ${frameIndex} / ${frameCount} · ${t} s` : '—';
        }
        let msg = '';
        let tone = 'idle';
        if (runtimeBusy) {
          msg = '渲染运行预览…';
          tone = 'busy';
        } else if (state.runtimeError) {
          msg = `${state.runtimeError.message}${state.runtimeError.code ? ` · ${state.runtimeError.code}` : ''}`;
          tone = 'error';
        } else if (state.runtimePlaying) {
          msg = '播放中 · 烘焙帧';
          tone = 'playing';
        } else if (rtUsable) {
          msg = `已烘焙${rt.preview_ms !== null ? ` · ${Math.round(rt.preview_ms)} ms` : ''} · 暂停于 frame ${frameIndex}`;
          tone = 'ready';
        } else if (rt.dirty) {
          msg = neverBaked
            ? '尚未烘焙 — 点击播放或单步生成'
            : '预览已失效（场景已变更）— 播放 / 单步会重新烘焙';
          tone = 'dirty';
        } else {
          msg = '尚未烘焙 — 点击播放或单步生成';
          tone = 'idle';
        }
        els.runtimeMsg.textContent = msg;
        els.runtimeMsg.dataset.tone = tone;
      }
    }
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
      Object.hasOwn(diff, 'runtime_changed') || diff.runtime_changed
        ? el(
            'div',
            { class: 'diff-row' },
            el('span', { class: 'diff-key mono', text: 'runtime' }),
            el(
              'div',
              { class: 'diff-chips' },
              el('span', {
                class: `dchip ${diff.runtime_changed ? 'dchip-changed' : 'dchip-none'}`,
                text: diff.runtime_changed ? '~ 有变化' : '无变化',
              }),
            ),
          )
        : null,
      Object.hasOwn(diff, 'animations_changed') || diff.animations_changed
        ? el(
            'div',
            { class: 'diff-row' },
            el('span', { class: 'diff-key mono', text: 'animations' }),
            el(
              'div',
              { class: 'diff-chips' },
              el('span', {
                class: `dchip ${diff.animations_changed ? 'dchip-changed' : 'dchip-none'}`,
                text: diff.animations_changed ? '~ 有变化' : '无变化',
              }),
            ),
          )
        : null,
    );
  }

  function buildLastChange() {
    const outcome = state.lastOutcome;
    if (!outcome) return null;
    const bits = [];
    if (outcome.revision_before !== null && outcome.revision_after !== null) {
      bits.push(`rev ${outcome.revision_before} → ${outcome.revision_after}`);
    }
    if (outcome.generation_before !== null && outcome.generation_after !== null) {
      bits.push(`gen ${outcome.generation_before} → ${outcome.generation_after}`);
    }
    const meta = [];
    if (typeof outcome.apply_ms === 'number') meta.push(`apply ${outcome.apply_ms} ms`);
    if (typeof outcome.render_ms === 'number') meta.push(`render ${outcome.render_ms} ms`);
    if (typeof outcome.restore_ms === 'number') meta.push(`restore ${outcome.restore_ms} ms`);
    const idf = isPlainObject(outcome.image_diff) ? outcome.image_diff : null;
    if (idf) {
      if (typeof idf.changed_ratio === 'number') meta.push(`像素变化 ${(idf.changed_ratio * 100).toFixed(2)}%`);
      else meta.push('像素变化');
      if (typeof idf.changed_pixels === 'number' && typeof idf.total_pixels === 'number') {
        meta.push(`${idf.changed_pixels}/${idf.total_pixels} px`);
      }
      if (typeof idf.mean_abs_error === 'number') meta.push(`MAE ${Number(idf.mean_abs_error).toFixed(4)}`);
    }
    const iconName = outcome.kind === 'undo' ? 'undo' : 'check';
    return el(
      'div',
      { class: 'last-change', id: 'last-change' },
      el(
        'div',
        { class: 'last-change-head' },
        el('span', { class: 'last-change-title' }, icon(iconName), outcomeKindLabel(outcome.kind)),
        el('span', { class: 'rsec-count mono', text: bits.join(' · ') }),
      ),
      outcome.diff
        ? buildDiffBlock(outcome.diff)
        : el('p', { class: 'empty-hint-inline', text: '该操作没有场景 diff（例如空 ops 批）。' }),
      meta.length > 0 ? el('div', { class: 'img-diff-meta' }, meta.map((text) => el('span', { text }))) : null,
    );
  }

  function buildHistorySection() {
    const connected = state.connected && !!state.server;
    const busy = state.busy !== null;
    const pending = !!state.pending;
    const history = sceneHistory();
    const sceneAvailable = state.aux.scene === 'ready' && !!state.sceneInfo;
    const checkpoints = Array.isArray(state.sceneInfo?.checkpoints) ? state.sceneInfo.checkpoints : [];
    const lockedForRestore = !connected || busy || pending || !sceneAvailable;

    const labelInput = el('input', {
      id: 'checkpoint-label',
      type: 'text',
      maxlength: '80',
      placeholder: '检查点标签（可选，最多 80 字）',
      autocomplete: 'off',
      spellcheck: 'false',
      'aria-label': '检查点标签',
      onkeydown: (event) => {
        if (event.key === 'Enter' && !event.isComposing) {
          event.preventDefault();
          if (!event.target.disabled) createCheckpoint();
        }
      },
    });
    const createBtn = el('button', {
      type: 'button',
      class: 'btn btn-primary',
      id: 'checkpoint-create-btn',
      title: '将当前场景快照保存为检查点（不改变 revision/generation/undo）',
      text: state.busy === 'checkpoint' ? '保存中…' : '创建检查点',
      disabled: !connected || busy || !sceneAvailable,
      onclick: () => createCheckpoint(),
    });

    const list =
      checkpoints.length > 0
        ? el(
            'ul',
            { class: 'checkpoint-list', id: 'checkpoint-list' },
            checkpoints
              .slice()
              .reverse()
              .map((cp) =>
                el(
                  'li',
                  { class: 'checkpoint-row' },
                  el(
                    'div',
                    { class: 'checkpoint-main' },
                    el('span', { class: 'checkpoint-label', text: cp.label || cp.id }),
                    el('span', {
                      class: 'checkpoint-meta mono',
                      text: `${cp.id} · rev ${cp.revision} · gen ${cp.generation}`,
                    }),
                  ),
                  el('button', {
                    type: 'button',
                    class: 'btn btn-xs btn-ghost',
                    'data-restore-id': cp.id,
                    text: state.busy === 'restore' ? '恢复中…' : '恢复',
                    title: pending
                      ? '有待审核变更时不可恢复；先接受或拒绝'
                      : '恢复到该检查点（revision 前进 +1、可继续 undo；不是回退 revision）',
                    disabled: lockedForRestore,
                    onclick: () => restoreCheckpoint(cp.id),
                  }),
                ),
              ),
          )
        : el('p', {
            class: 'empty-hint-inline',
            text: sceneAvailable
              ? '暂无检查点。点击「创建检查点」保存当前场景快照（不改变 revision / 不进入 undo 栈）。'
              : '当前后端未提供 /api/scene：检查点与恢复不可用。',
          });

    const section = el(
      'div',
      { class: 'rsec history-sec', id: 'history-section' },
      el(
        'div',
        { class: 'rsec-head' },
        el('span', { class: 'rsec-title', text: 'HISTORY / 历史与检查点' }),
        el('span', {
          class: 'rsec-count mono',
          text: `undo ${history.undo_depth ?? 0} · redo ${history.can_redo ? '可重做' : '无'} · checkpoint ${checkpoints.length}`,
        }),
      ),
      buildLastChange(),
      el('div', { class: 'checkpoint-form' }, labelInput, createBtn),
      list,
      el('p', {
        class: 'field-note',
        id: 'checkpoint-manage-note',
        text: '重命名 / 删除检查点请到「历史 / Undo History」标签（删除需两步确认，不可恢复；不改场景/revision/generation/undo）。',
      }),
    );
    return section;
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
    const wrapper = el('div', { class: 'empty compact' });
    wrapper.append(el('span', { class: 'empty-icon', 'aria-hidden': 'true', html: ICONS.image }));

    if (state.loading && !state.server) {
      wrapper.append(
        el('p', { class: 'empty-title', text: '正在读取 Studio 状态…' }),
        el('p', { class: 'empty-text', text: '等待 Studio 服务返回 /api/state。' }),
      );
      return wrapper;
    }

    if (!state.connected) {
      wrapper.append(
        el('p', { class: 'empty-title', text: '无法连接 Studio 服务' }),
        el('p', { class: 'empty-text', text: '当前没有待审核变更。请先启动 Studio 服务（node server.mjs 或 nx-studio-server），然后重试。' }),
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
        text: '直接编辑：在 Viewport 右侧「Scene」面板改实体 / 材质 / 设置并应用；或提交提示，由当前模型返回计划与 apply 工具调用。待审核的 diff、画面与操作会显示在这里。',
      }),
    );

    if (state.lastResolution) {
      const resolution = state.lastResolution;
      const kind = resolution.kind;
      const iconName = kind === 'rejected' ? 'x' : kind === 'applied' || kind === 'edited' ? 'check' : 'undo';
      let title = '已拒绝待审核变更';
      if (kind === 'applied') title = `已接受并应用 · revision ${resolution.revision}`;
      else if (kind === 'edited') title = `已应用场景编辑 · revision ${resolution.revision}`;
      else if (kind === 'undone') title = `已撤销 · 当前 revision ${resolution.revision}`;
      else if (kind === 'redone') title = `已重做 · 当前 revision ${resolution.revision}`;
      else if (kind === 'restored') title = `已恢复检查点 · revision ${resolution.revision}`;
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

    wrapper.append(
      el('p', {
        class: 'empty-hint',
        text: '流程：提示 → 计划与工具调用 → 审核 diff → 接受 / 拒绝；或直接编辑场景。撤销 / 重做 / 检查点在下方历史区。',
      }),
    );
    if (state.server?.server?.mode === 'mock') {
      wrapper.append(
        el('p', {
          class: 'empty-hint',
          text: 'mock 提示：渲染图来自 nx_demo 演示对，不会因直接编辑重新渲染；真实后端会按 revision 重新渲染 before / after / diff。',
        }),
      );
    }
    return wrapper;
  }

  function renderReviewChip() {
    const chip = els.reviewStatusChip;
    let text = '空闲';
    let tone = 'idle';
    if (state.busy === 'apply') {
      text = '应用中…';
      tone = 'warn';
    } else if (state.busy === 'edit') {
      text = '编辑应用中…';
      tone = 'warn';
    } else if (state.busy === 'undo') {
      text = '撤销中…';
      tone = 'warn';
    } else if (state.busy === 'redo') {
      text = '重做中…';
      tone = 'warn';
    } else if (state.busy === 'restore') {
      text = '恢复中…';
      tone = 'warn';
    } else if (state.busy === 'checkpoint') {
      text = '保存检查点…';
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
      const kind = state.lastResolution.kind;
      if (kind === 'applied') {
        text = '已接受';
        tone = 'ok';
      } else if (kind === 'edited') {
        text = '已编辑';
        tone = 'ok';
      } else if (kind === 'undone') {
        text = '已撤销';
        tone = 'info';
      } else if (kind === 'redone') {
        text = '已重做';
        tone = 'info';
      } else if (kind === 'restored') {
        text = '已恢复';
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
    const generation = state.server?.generation ?? null;
    const expected = pending?.batch?.expected_revision;
    const expectedGen = pending?.batch?.expected_generation;
    const staleRev = !!pending && Number.isSafeInteger(expected) && revision !== null && expected !== revision;
    const staleGen = !!pending && Number.isSafeInteger(expectedGen) && generation !== null && expectedGen !== generation;
    const stale = staleRev || staleGen;

    body.replaceChildren();

    // Inline error from a review/history action (prompt/model/scene-edit errors live elsewhere).
    const reviewErrorSources = ['apply', 'undo', 'redo', 'restore', 'checkpoint'];
    if (state.lastError && reviewErrorSources.includes(state.lastError.source)) {
      const errorTitles = {
        apply: '应用失败',
        undo: '撤销失败',
        redo: '重做失败',
        restore: '恢复失败',
        checkpoint: '创建检查点失败',
      };
      body.append(
        buildAlert({
          tone: 'error',
          title: errorTitles[state.lastError.source] ?? '操作失败',
          text: state.lastError.message,
          hint: state.lastError.hint,
          code: state.lastError.code,
          dismissible: true,
        }),
      );
    }

    if (!pending) {
      body.append(buildReviewEmpty());
      body.append(buildHistorySection());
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
          title: staleRev ? 'revision 已变化' : 'generation 已变化',
          text: `当前场景为 rev ${revision} / generation ${generation}，而待审核批期望 rev ${expected ?? '—'} / generation ${expectedGen ?? '—'}；现在接受会被引擎以 ${staleRev ? 'C_REVISION' : 'C_GENERATION'} 拒绝。`,
          hint: '请先拒绝该批，再重新提交提示；或刷新状态确认最新 revision / generation。',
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
          text:
            state.server?.server?.mode === 'mock'
              ? 'mock：渲染图来自 nx_demo 演示对（before=rev 0 / after=rev 1），不随每次编辑重渲染；真实后端会按 revision 重新渲染。'
              : '真实渲染：每次 apply / undo / redo / restore 后重新渲染 before / after / diff；提交前渲染失败不会改变状态。',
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
              el(
                'span',
                { class: 'op-main' },
                el('span', { class: 'op-tag mono', text: String(op.op ?? 'op') }),
                ' ',
                el('span', { class: 'op-desc', text: summaries[index]?.summary ?? describeOp(op) }),
              ),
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

    body.append(buildHistorySection());

    renderReviewChip();
    renderActions();
  }

  function renderActions() {
    const connected = state.connected && !!state.server;
    const busy = state.busy !== null;
    const pending = state.pending;
    const history = sceneHistory();
    const expected = pending?.batch?.expected_revision;
    const expectedGen = pending?.batch?.expected_generation;
    const staleRev = !!pending && Number.isSafeInteger(expected) && !!state.server && expected !== state.server.revision;
    const staleGen = !!pending && Number.isSafeInteger(expectedGen) && !!state.server && expectedGen !== state.server.generation;
    const stale = staleRev || staleGen;

    els.acceptBtn.disabled = !connected || !pending || busy || stale;
    els.acceptBtn.dataset.busy = state.busy === 'apply' ? 'true' : 'false';
    els.acceptLabel.textContent = state.busy === 'apply' ? '应用中…' : '接受并应用';
    els.acceptBtn.title = stale
      ? (staleRev ? 'revision 已变化：请拒绝后重新提交提示' : 'generation 已变化：请拒绝后重新提交提示')
      : !pending
        ? '当前没有待审核批次'
        : '将待审核批次提交到 /api/apply（revision +1）';

    els.rejectBtn.disabled = !pending || busy;
    els.rejectBtn.title = pending ? '丢弃待审核批次，不修改场景' : '当前没有待审核批次';

    const canUndo = connected && !!history.can_undo && !pending && !busy;
    els.undoBtn.disabled = !canUndo;
    els.undoBtn.dataset.busy = state.busy === 'undo' ? 'true' : 'false';
    els.undoLabel.textContent = state.busy === 'undo' ? '撤销中…' : '撤销';
    els.undoBtn.title = pending
      ? '有待审核变更时不可撤销；请先接受或拒绝'
      : !connected
        ? '服务离线，无法撤销'
        : history.can_undo
          ? '撤销上一次已应用的变更（POST /api/undo）'
          : '暂无可撤销的快照';

    const canRedo = connected && !!history.can_redo && !pending && !busy;
    els.redoBtn.disabled = !canRedo;
    els.redoBtn.dataset.busy = state.busy === 'redo' ? 'true' : 'false';
    els.redoLabel.textContent = state.busy === 'redo' ? '重做中…' : '重做';
    els.redoBtn.title = pending
      ? '有待审核变更时不可重做；请先接受或拒绝'
      : !connected
        ? '服务离线，无法重做'
        : history.can_redo
          ? '重做上一次撤销（POST /api/redo）'
          : '暂无可重做的变更';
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
    if (Number.isInteger(entry.generation)) tags.push(`gen ${entry.generation}`);
    if (Number.isInteger(entry.ops)) tags.push(`${entry.ops} ops`);
    if (typeof entry.apply_ms === 'number') tags.push(`${entry.apply_ms} ms`);
    if (typeof entry.undo_ms === 'number') tags.push(`${entry.undo_ms} ms`);
    if (typeof entry.redo_ms === 'number') tags.push(`${entry.redo_ms} ms`);
    if (typeof entry.restore_ms === 'number') tags.push(`${entry.restore_ms} ms`);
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

  function usageCell(label, value, hint = '') {
    return el(
      'div',
      { class: 'usage-cell', title: hint || `${label}: ${value}` },
      el('span', { class: 'usage-k', text: label }),
      el('span', { class: 'usage-v', text: value }),
    );
  }

  function buildModelList(models) {
    if (!Array.isArray(models) || models.length === 0) {
      return el('p', { class: 'empty-hint-inline', text: '模型目录不可用（后端未提供 /api/models）。' });
    }
    const currentId = currentModel().id;
    return el(
      'div',
      { class: 'model-list', id: 'model-list' },
      models.map((model) => {
        const status = model.status ?? 'unknown';
        const caps = isPlainObject(model.capabilities) ? model.capabilities : {};
        const capBits = [];
        if (caps.streaming) capBits.push('streaming');
        if (caps.tools) capBits.push('tools');
        if (caps.structured_output) capBits.push('structured');
        if (caps.reasoning) capBits.push('reasoning');
        return el(
          'div',
          { class: `model-item${model.id === currentId ? ' is-current' : ''}`, 'data-model-id': model.id },
          el('span', { class: 'model-item-id', text: model.id }),
          model.id === currentId ? el('span', { class: 'model-item-current', text: 'current' }) : null,
          el('span', { class: 'model-item-status mono', dataset: { status }, text: status }),
          capBits.length > 0 ? el('span', { class: 'model-item-caps', text: capBits.join(' · ') }) : null,
          model.reason ? el('span', { class: 'model-item-reason', text: model.reason }) : null,
        );
      }),
    );
  }

  function buildPersistenceBlock(server) {
    const p = persistenceInfo(server);
    const chip = p.available
      ? el(
          'span',
          {
            class: 'chip',
            dataset: { tone: p.enabled === true ? 'ok' : p.enabled === false ? 'idle' : 'warn' },
            title:
              p.enabled === null
                ? 'state.persistence.enabled 字段缺失'
                : '来自 state.persistence.enabled',
          },
          p.enabled === true ? '自动保存：开' : p.enabled === false ? '自动保存：关' : '自动保存：未知',
        )
      : el(
          'span',
          { class: 'chip', dataset: { tone: 'idle' }, title: '当前后端未提供 state.persistence' },
          '自动保存：不可用',
        );
    const children = [
      el('div', { class: 'block-head' }, el('span', { class: 'eyebrow', text: 'PERSISTENCE / 持久化' }), chip),
    ];
    if (!p.available) {
      children.push(
        el('p', {
          class: 'empty-hint-inline',
          text: '不可用（旧后端未提供 state.persistence）；不影响其他功能。',
        }),
      );
      return el(
        'div',
        { class: 'status-block persistence-block', id: 'persistence-block', dataset: { available: 'false' } },
        children,
      );
    }
    children.push(
      el(
        'div',
        { class: 'persist-grid' },
        el(
          'div',
          { class: 'persist-cell' },
          el('span', { class: 'persist-k', text: '状态文件' }),
          el('span', {
            class: 'persist-v mono',
            title: p.path || 'persistence.path 缺失',
            text: p.path ? shortPersistencePath(p.path) : '—',
          }),
        ),
        el(
          'div',
          { class: 'persist-cell' },
          el('span', { class: 'persist-k', text: '最近保存' }),
          el('span', {
            class: 'persist-v mono',
            title: p.saved_at ? `${p.saved_at}（按本地时间显示）` : 'saved_at = null（尚未保存）',
            text: formatSavedAt(p.saved_at),
          }),
        ),
        el(
          'div',
          { class: 'persist-cell' },
          el('span', { class: 'persist-k', text: '会话恢复' }),
          el('span', { class: 'persist-v', text: p.resumed ? '已从上次会话恢复' : '未恢复（新会话）' }),
        ),
      ),
    );
    if (p.note) children.push(el('p', { class: 'persist-note', text: p.note }));
    if (p.resumed) {
      children.push(
        el(
          'p',
          { class: 'persist-resume', role: 'status' },
          el('span', { class: 'persist-resume-dot', 'aria-hidden': 'true' }),
          el('span', { text: RESUME_NOTICE }),
        ),
      );
    }
    return el(
      'div',
      {
        class: 'status-block persistence-block',
        id: 'persistence-block',
        dataset: {
          available: 'true',
          enabled: String(p.enabled),
          resumed: String(p.resumed),
        },
      },
      children,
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
          hint: error?.hint || '运行 node server.mjs 或 nx-studio-server 后点击重试。',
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
    const stateModel = server.model ?? {};
    const model = currentModel();
    const metrics = server.metrics ?? {};
    const history = sceneHistory();
    const undoDepth = Number.isInteger(server.undo_depth) ? server.undo_depth : (history.undo_depth ?? 0);
    const redoDepth = Number.isInteger(server.redo_depth) ? server.redo_depth : (history.can_redo ? 1 : 0);
    const undoLimit = Number.isInteger(server.undo_limit) ? server.undo_limit : null;
    const generation = Number.isSafeInteger(server.generation) ? server.generation : (state.sceneInfo?.generation ?? 0);
    const log = Array.isArray(server.log) ? server.log : [];
    const connected = state.connected;
    const rendering = connected
      ? mediaSummary()
      : { text: '渲染资产：服务离线（等待连接）', short: '离线', tone: 'bad' };
    const lastPlan = state.session.lastPlanMs;
    const serverMode = server.server?.mode ?? 'unknown';
    const isMockServer = serverMode === 'mock';
    const modelStatus = model.status ?? 'unknown';
    const modelReason = model.reason ?? stateModel.note ?? '';
    const provider = stateModel.provider ?? model.provider ?? '—';
    const modelName = stateModel.model ?? model.model ?? '—';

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

    // Revision + generation hero
    body.append(
      el(
        'div',
        { class: 'status-hero' },
        el(
          'div',
          { class: 'rev-block' },
          el('span', { class: 'eyebrow', text: 'REVISION / GENERATION' }),
          el(
            'div',
            { class: 'rev-line' },
            el('span', { class: 'rev-num', text: String(server.revision) }),
            el('span', {
              class: 'rev-sub',
              text: `generation ${generation} · ${undoDepth > 0 ? `${undoDepth} 个快照可撤销` : '无快照可撤销'}`,
            }),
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
          el('span', { class: 'chip', dataset: { tone: redoDepth > 0 ? 'info' : 'idle' } }, `重做栈 ${redoDepth}`),
        ),
      ),
    );

    // Dynamic self-check
    body.append(
      el(
        'div',
        { class: 'check-grid' },
        checkItem('API', connected ? '在线' : '离线', connected ? 'ok' : 'bad'),
        checkItem('渲染', rendering.short, rendering.tone === 'ok' ? 'ok' : rendering.tone === 'bad' ? 'bad' : 'warn'),
        checkItem('校验', isMockServer ? 'mock 形状校验' : 'nx_scene 校验', isMockServer ? 'mock' : 'ok'),
        checkItem('服务端', isMockServer ? 'mock · Node' : serverMode === 'engine' ? 'engine · Rust' : serverMode, isMockServer ? 'mock' : 'ok'),
      ),
    );

    // P2-1: persistence status (state.persistence; old backends degrade cleanly).
    body.append(buildPersistenceBlock(server));

    body.append(
      el(
        'div',
        { class: 'metric-grid' },
        metricItem('applies', String(metrics.applies ?? 0), '已应用的命令批数量（自服务启动）'),
        metricItem('undos', String(metrics.undos ?? 0), '已执行的撤销次数'),
        metricItem('redos', String(metrics.redos ?? 0), '已执行的重做次数'),
        metricItem('restores', String(metrics.restores ?? 0), '已执行的检查点恢复次数'),
        metricItem(
          'apply ms',
          typeof metrics.last_apply_ms === 'number' ? `${metrics.last_apply_ms} ms` : '—',
          isMockServer ? '最近一次 apply 耗时（mock：仅内存事务）' : '最近一次 apply 耗时（真实后端：事务 + 渲染 + diff）',
        ),
        metricItem('plan ms', typeof lastPlan === 'number' ? `${lastPlan} ms` : '—', '最近一次 /api/prompt 的规划耗时（来自 prompt 响应 timing.plan_ms）'),
      ),
    );

    // Usage (requests / attempts / tokens)
    if (isPlainObject(state.usage)) {
      const u = state.usage;
      body.append(
        el(
          'div',
          { class: 'status-block', id: 'usage-block' },
          el(
            'div',
            { class: 'block-head' },
            el('span', { class: 'eyebrow', text: 'USAGE / 用量' }),
            el('span', { class: 'log-event mono', text: `requests ${u.requests} · attempts ${u.attempts}` }),
          ),
          el(
            'div',
            { class: 'usage-grid' },
            usageCell('requests', String(u.requests), '已成功完成的 provider 请求数（会话累计）'),
            usageCell('attempts', String(u.attempts), 'provider 尝试次数（含重试）；mock 每次 prompt 计 1 次'),
            usageCell('prompt tokens', String(u.prompt_tokens), '输入 token 累计'),
            usageCell('completion tokens', String(u.completion_tokens), '输出 token 累计'),
            usageCell('reasoning tokens', String(u.reasoning_tokens), '推理 token 累计（若 provider 上报）'),
            usageCell('cached tokens', String(u.cached_tokens), '缓存命中 token 累计（若 provider 上报）'),
          ),
        ),
      );
    } else {
      body.append(
        el(
          'div',
          { class: 'status-block', id: 'usage-block' },
          el('div', { class: 'block-head' }, el('span', { class: 'eyebrow', text: 'USAGE / 用量' })),
          el('p', {
            class: 'empty-hint-inline',
            text: state.aux.usage === 'unavailable' ? 'usage 不可用：当前后端未提供 /api/usage。' : 'usage 读取中…',
          }),
        ),
      );
    }

    // Model / provider + catalog status/reason
    body.append(
      el(
        'div',
        { class: 'status-block', id: 'model-block' },
        el(
          'div',
          { class: 'block-head' },
          el('span', { class: 'eyebrow', text: 'MODEL / PROVIDER' }),
          el('span', { class: 'chip', dataset: { tone: modelStatusTone(modelStatus) } }, modelStatus),
        ),
        el(
          'div',
          { class: 'model-line' },
          el('span', { class: 'model-provider', text: provider }),
          el('span', { class: 'model-sep', text: '/' }),
          el('span', { class: 'model-name', text: modelName }),
          el('span', { class: 'model-sep', text: '·' }),
          el('span', { class: 'model-name', text: model.id ?? '—' }),
        ),
        modelReason ? el('p', { class: 'model-note', text: modelReason }) : null,
        buildModelList(state.modelsData?.models),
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
    if (!connected) hint = '服务离线 · 启动 Studio 服务后刷新';
    else if (pending) hint = '待审核 · 接受或拒绝后可继续';
    else if (state.busy === 'prompt') hint = `${currentModel().display_name || '模型'} 正在生成计划…`;
    else hint = 'Enter 发送 · Shift+Enter 换行';
    els.inputHint.textContent = hint;

    let placeholder;
    if (!connected) placeholder = '服务离线：启动 Studio 服务后点击「刷新」重试';
    else if (pending) placeholder = '有待审核变更：请先在「变更审核」接受或拒绝，再提交下一条提示';
    else placeholder = '描述你想改的场景，例如：把主光调暖一点，地面也跟着偏暖，红方块改名为 Ember Cube。';
    if (els.promptInput.placeholder !== placeholder) els.promptInput.placeholder = placeholder;
  }

  function renderAll() {
    if (!els.app) return;
    els.app.dataset.connected = String(state.connected && !!state.server);
    els.app.dataset.playing = String((state.playing || state.runtimePlaying) && state.connected && !!state.server);
    els.app.dataset.view = state.viewMode;
    renderTopbar();
    renderModelSelector();
  renderViewport();
  renderReview();
  renderStatus();
  renderSequencer();
  renderLogs();
  if (state.drawerTab === 'jobs') renderJobs();
  if (state.drawerTab === 'history') renderHistory();
  if (state.drawerTab === 'activity') renderActivity();
  if (state.drawerTab === 'content') renderContent();
  if (state.drawerTab === 'library') renderLibrary();
  if (state.drawerTab === 'animator') renderAnimator();
  if (state.drawerTab === 'profiler') renderProfiler();
  syncComposer();
    renderActions();
    renderScenePanel(false);
    syncSceneControls();
    maybeScheduleAutoSave();
    renderDraftBanner();
    writeDraftNow();
    maybeRefreshAabbBounds();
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

  // ── v2 auxiliary data: scene / models / usage (optional endpoints degrade) ──

  async function refreshSceneQuiet() {
    try {
      const payload = await api('GET', '/api/scene');
      state.sceneInfo = normalizeScenePayload(payload);
      state.aux.scene = 'ready';
      syncSceneLocksFromStore();
      ensureSceneSelection();
      // Runtime preview state is tied to the scene: refresh it after every
      // scene load/mutation (dirty/frames/availability may have changed).
      await refreshRuntimeQuiet();
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 0) {
        state.connected = false;
        return false;
      }
      state.sceneInfo = null;
      state.aux.scene = 'unavailable';
      return false;
    }
  }

  async function refreshModelsQuiet() {
    try {
      const payload = await api('GET', '/api/models');
      state.modelsData = normalizeModelsPayload(payload);
      state.aux.models = 'ready';
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 0) {
        state.connected = false;
        return false;
      }
      state.modelsData = null;
      state.aux.models = 'unavailable';
      return false;
    }
  }

  async function refreshUsageQuiet() {
    try {
      const payload = await api('GET', '/api/usage');
      state.usage = normalizeUsagePayload(payload);
      state.aux.usage = 'ready';
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 0) {
        state.connected = false;
        return false;
      }
      state.usage = null;
      state.aux.usage = 'unavailable';
      return false;
    }
  }

  // ── P2-1 runtime preview (optional /api/runtime endpoints) ──────────────────

  function finiteNumber(value) {
    return typeof value === 'number' && Number.isFinite(value);
  }

  function normalizeRuntimePayload(payload) {
    if (!isPlainObject(payload)) throw new ApiError('runtime 响应不是 JSON 对象', { code: 'E_BAD_RESPONSE' });
    const frames = Array.isArray(payload.frames)
      ? payload.frames.filter((url) => typeof url === 'string' && url.startsWith('/') && !url.startsWith('//'))
      : [];
    const available = payload.available === true;
    const fps = finiteNumber(payload.fps) && payload.fps > 0 ? payload.fps : 8;
    const duration = finiteNumber(payload.duration_s) && payload.duration_s > 0 ? payload.duration_s : 2;
    return {
      available,
      reason: typeof payload.reason === 'string' ? payload.reason : null,
      scene_revision: Number.isSafeInteger(payload.scene_revision) ? payload.scene_revision : null,
      scene_generation: Number.isSafeInteger(payload.scene_generation) ? payload.scene_generation : null,
      fps,
      duration_s: duration,
      loop: payload.loop === undefined ? true : payload.loop === true,
      frame_count:
        Number.isSafeInteger(payload.frame_count) && payload.frame_count >= 0 ? payload.frame_count : frames.length,
      frames,
      rendered: payload.rendered === true,
      dirty: payload.dirty === true,
      rendered_revision: Number.isSafeInteger(payload.rendered_revision) ? payload.rendered_revision : null,
      rendered_generation: Number.isSafeInteger(payload.rendered_generation) ? payload.rendered_generation : null,
      rendered_at: typeof payload.rendered_at === 'string' ? payload.rendered_at : null,
      preview_ms: finiteNumber(payload.preview_ms) ? payload.preview_ms : null,
    };
  }

  function runtimeAvailable() {
    return state.runtimeAux === 'ready' && state.connected && !!state.server && state.runtime?.available === true;
  }

  /** Usable preview = available, not dirty, and real frame URLs present. */
  function runtimeUsable() {
    const rt = state.runtime;
    if (!state.connected || !state.server) return null;
    if (!rt || !rt.available || rt.dirty) return null;
    if (!Array.isArray(rt.frames) || rt.frames.length === 0) return null;
    return rt;
  }

  function runtimeFrameSrc(url, nonce) {
    const base = String(url);
    return nonce ? `${base}${base.includes('?') ? '&' : '?'}v=${nonce}` : base;
  }

  function runtimeFrameLabel(url) {
    return String(url ?? '').split('?')[0].replace(/^\/+/, '');
  }

  function stopRuntimeTimer() {
    if (state.runtimeTimer !== null) {
      clearTimeout(state.runtimeTimer);
      state.runtimeTimer = null;
    }
  }

  function stopRuntimePlayback() {
    stopRuntimeTimer();
    state.runtimePlaying = false;
  }

  /** After a fresh descriptor: stop/exit runtime view if it is no longer usable. */
  function reconcileRuntimeState() {
    const rt = state.runtime;
    if (state.runtimeAux === 'ready' && rt?.available) state.playing = false;
    if (state.runtimeAux !== 'ready' || !rt || !rt.available) {
      stopRuntimePlayback();
      state.runtimeView = false;
      state.runtimeFrame = 0;
      state.runtimeNeedRebake = false;
      return;
    }
    const usable = runtimeUsable();
    if (!usable) {
      stopRuntimePlayback();
      state.runtimeView = false;
      state.runtimeFrame = 0;
      state.runtimeNeedRebake = false;
      return;
    }
    const count = usable.frames.length;
    if (!Number.isInteger(state.runtimeFrame) || state.runtimeFrame < 0 || state.runtimeFrame >= count) {
      state.runtimeFrame = 0;
    }
    if (state.runtimePlaying && !state.runtimeView) {
      state.runtimePlaying = false;
      stopRuntimeTimer();
    }
  }

  async function refreshRuntimeQuiet() {
    if (!(state.connected && state.server)) return false;
    const token = ++state.runtimeToken;
    try {
      const payload = await api('GET', '/api/runtime');
      if (token !== state.runtimeToken) return false;
      const descriptor = normalizeRuntimePayload(payload);
      const previousRenderedAt = state.runtime?.rendered_at ?? null;
      state.runtime = descriptor;
      state.runtimeAux = 'ready';
      state.runtimeError = null;
      if (previousRenderedAt !== descriptor.rendered_at || descriptor.dirty) state.runtimePreloadNonce = -1;
      if (!descriptor.dirty && descriptor.frames.length > 0 && state.runtimePreloadNonce !== state.runtimeNonce) {
        // Warm the frame cache in the background (best effort; preview awaits its own preload).
        void preloadRuntimeFrames(descriptor, state.runtimeNonce, token);
      }
      reconcileRuntimeState();
      return true;
    } catch (error) {
      if (token !== state.runtimeToken) return false;
      stopRuntimePlayback();
      state.runtimeView = false;
      state.runtimeFrame = 0;
      if (error instanceof ApiError && error.status === 0) {
        state.connected = false;
        return false;
      }
      // 404/405/501: older backend without the runtime endpoints → static fallback.
      state.runtime = null;
      state.runtimeAux = 'unavailable';
      state.runtimeError = null;
      state.runtimeNeedRebake = false;
      return false;
    }
  }

  async function preloadRuntimeFrames(descriptor, nonce, token) {
    const urls = descriptor.frames.map((url) => runtimeFrameSrc(url, nonce));
    let failed = 0;
    await Promise.all(
      urls.map(
        (url) =>
          new Promise((resolve) => {
            const img = new Image();
            let done = false;
            const finish = (ok) => {
              if (done) return;
              done = true;
              if (!ok) failed += 1;
              resolve();
            };
            img.onload = () => finish(true);
            img.onerror = () => finish(false);
            setTimeout(() => finish(false), 15000);
            img.src = url;
          }),
      ),
    );
    if (token !== state.runtimeToken) return { ok: false, failed, stale: true };
    if (failed === 0) state.runtimePreloadNonce = nonce;
    return { ok: failed === 0, failed };
  }

  async function requestRuntimePreview(mode = 'play', targetFrame = null) {
    if (state.busy || !(state.connected && state.server) || !runtimeAvailable()) {
      return false;
    }
    const token = ++state.runtimeToken;
    const expectedRevision = state.sceneInfo?.revision ?? state.server.revision;
    const expectedGeneration = state.sceneInfo?.generation ?? state.server.generation;
    stopRuntimePlayback();
    state.busy = 'runtime';
    state.runtimeBusy = true;
    state.runtimeError = null;
    state.imageFailed = false;
    renderAll();
    let ok = false;
    try {
      const payload = await api('POST', '/api/runtime/preview', {});
      if (token !== state.runtimeToken) return false;
      const descriptor = normalizeRuntimePayload(payload);
      state.runtime = descriptor;
      state.runtimeAux = 'ready';
      state.runtimeNonce += 1;
      state.runtimePreloadNonce = -1;
      const sceneMoved =
        (descriptor.scene_revision !== null && descriptor.scene_revision !== expectedRevision) ||
        (descriptor.scene_generation !== null && descriptor.scene_generation !== expectedGeneration);
      if (sceneMoved) {
        // The scene changed while frames were being baked: discard the stale result.
        await refreshRuntimeQuiet();
        state.runtimeError = {
          message: '场景在预览渲染期间发生了变化，已丢弃旧的运行时预览；请重新播放。',
          code: 'E_RUNTIME_STALE',
          hint: '场景已更新，播放 / 单步会按最新场景重新烘焙。',
        };
        return false;
      }
      if (!descriptor.available) {
        state.runtimeError = {
          message: '当前场景不支持运行时预览。',
          code: 'E_NO_RUNTIME',
          hint: descriptor.reason ?? '',
        };
        state.runtimeView = false;
        return false;
      }
      const preload = await preloadRuntimeFrames(descriptor, state.runtimeNonce, token);
      if (token !== state.runtimeToken) return false;
      if (!preload.ok) {
        const message = `运行时预览帧加载失败（${preload.failed}/${descriptor.frames.length}）`;
        const hint = '确认 /files/preview/* 可访问，或点「重置」回到静态视图后重试。';
        state.runtimeError = { message, code: 'E_FRAME_LOAD', hint };
        state.runtimeNeedRebake = true;
        state.lastError = {
          source: 'runtime',
          message,
          code: 'E_FRAME_LOAD',
          hint,
          status: 0,
          at: new Date().toISOString(),
        };
        appendSystem('error', message, { code: 'E_FRAME_LOAD' });
        state.runtimeView = false;
        return false;
      }
      state.runtimeView = true;
      const wantedFrame = targetFrame === null || targetFrame === undefined ? 0 : Math.trunc(Number(targetFrame));
      state.runtimeFrame =
        Number.isFinite(wantedFrame) && descriptor.frames.length > 0
          ? Math.min(Math.max(wantedFrame, 0), descriptor.frames.length - 1)
          : 0;
      state.imageFailed = false;
      state.runtimeError = null;
      state.runtimeNeedRebake = false;
      if (state.lastError?.source === 'runtime') state.lastError = null;
      ok = true;
      return true;
    } catch (error) {
      if (token === state.runtimeToken) {
        const info = handleError(error, 'runtime');
        // Re-sync the descriptor (the scene may have changed or runtime was removed).
        await refreshRuntimeQuiet();
        state.runtimeError = { message: info.message, code: info.code, hint: info.hint };
        state.runtimeView = false;
        state.imageFailed = false;
        appendSystem('error', `运行时预览失败：${info.message}`, { code: info.code });
      }
      return false;
    } finally {
      state.busy = null;
      state.runtimeBusy = false;
      renderAll();
      if (ok) {
        if (mode === 'play') {
          state.runtimePlaying = true;
          state.imageFailed = false;
          renderViewport();
          scheduleRuntimeTick();
        } else {
          state.runtimePlaying = false;
          renderViewport();
        }
      }
    }
  }

  function runtimeIntervalMs() {
    const fps = state.runtime?.fps;
    const safe = finiteNumber(fps) && fps >= 1 ? Math.min(fps, 30) : 8;
    return 1000 / safe;
  }

  function scheduleRuntimeTick() {
    stopRuntimeTimer();
    if (!state.runtimePlaying) return;
    state.runtimeTimer = setTimeout(runtimeTick, runtimeIntervalMs());
  }

  function runtimeTick() {
    state.runtimeTimer = null;
    if (!state.runtimePlaying) return;
    const rt = runtimeUsable();
    if (!rt || !state.runtimeView) {
      stopRuntimePlayback();
      state.runtimeView = false;
      renderViewport();
      return;
    }
    const last = rt.frames.length - 1;
    if (state.runtimeFrame >= last) {
      if (rt.loop) {
        state.runtimeFrame = 0;
      } else {
        state.runtimePlaying = false;
        state.runtimeFrame = last;
        state.imageFailed = false;
        renderViewport();
        syncSequencerPlayhead();
        return;
      }
    } else {
      state.runtimeFrame += 1;
    }
    state.imageFailed = false;
    renderViewport();
    syncSequencerPlayhead();
    scheduleRuntimeTick();
  }

  function startRuntimePlayback() {
    const rt = runtimeUsable();
    if (!rt) return false;
    const last = rt.frames.length - 1;
    if (state.runtimeFrame >= last && !rt.loop) state.runtimeFrame = 0;
    state.runtimeView = true;
    state.runtimePlaying = true;
    state.imageFailed = false;
    state.runtimeError = null;
    renderViewport();
    scheduleRuntimeTick();
    return true;
  }

  function pauseRuntimePlayback() {
    stopRuntimePlayback();
    state.imageFailed = false;
    renderViewport();
  }

  async function onRuntimePlayClick() {
    if (!(state.connected && state.server) || state.busy || state.runtimeActionPending) return;
    if (state.runtimePlaying) {
      pauseRuntimePlayback();
      return;
    }
    state.runtimeActionPending = true;
    try {
      if (state.runtimeAux === 'ready') {
        await refreshRuntimeQuiet();
        if (state.busy) return;
        if (!(state.connected && state.server)) return;
      }
      // Runtime unavailable (no runtime/motion, old backend, Node mock): preserve
      // the original before/after static "play" placeholder toggle.
      if (!runtimeAvailable()) {
        state.playing = !state.playing;
        renderViewport();
        return;
      }
      const rt = runtimeUsable();
      if (rt && state.runtimeNeedRebake) {
        await requestRuntimePreview('play');
        return;
      }
      if (rt && state.runtimeView) {
        if (state.runtimeFrame >= rt.frames.length - 1 && !rt.loop) state.runtimeFrame = 0;
        startRuntimePlayback();
        return;
      }
      if (rt) {
        state.runtimeView = true;
        state.runtimeFrame = 0;
        startRuntimePlayback();
        return;
      }
      await requestRuntimePreview('play');
    } finally {
      state.runtimeActionPending = false;
    }
  }

  async function onRuntimeStepClick() {
    if (!(state.connected && state.server) || state.busy || state.runtimeActionPending) return;
    if (!runtimeAvailable()) return;
    state.runtimeActionPending = true;
    try {
      if (state.runtimePlaying) {
        stopRuntimePlayback();
        state.imageFailed = false;
      }
      await refreshRuntimeQuiet();
      if (state.busy || !runtimeAvailable()) return;
      const rt = runtimeUsable();
      if (rt && state.runtimeNeedRebake) {
        await requestRuntimePreview('step');
        return;
      }
      if (!rt) {
        // No usable preview yet: bake first and show frame 0 (paused).
        await requestRuntimePreview('step');
        return;
      }
      if (!state.runtimeView) {
        state.runtimeView = true;
        state.runtimeFrame = 0;
        state.imageFailed = false;
        state.runtimeError = null;
        renderViewport();
        return;
      }
      const next = state.runtimeFrame + 1;
      if (next < rt.frames.length) state.runtimeFrame = next;
      else if (rt.loop) state.runtimeFrame = 0;
      // non-loop at the last frame: stay on the last frame (paused).
      state.imageFailed = false;
      state.runtimeError = null;
      renderViewport();
    } finally {
      state.runtimeActionPending = false;
      syncSequencerPlayhead();
    }
  }

  function onRuntimeScrubInput() {
    if (!(state.connected && state.server) || state.busy || state.runtimeActionPending || !runtimeAvailable()) return;
    const rt = state.runtime;
    const usable = runtimeUsable();
    const frameCount = usable ? usable.frames.length : Math.max(0, rt?.frame_count ?? 0);
    if (!rt || frameCount <= 0) return;
    const raw = Number(els.runtimeScrub?.value);
    const index = Math.min(Math.max(Number.isFinite(raw) ? Math.round(raw) : 0, 0), frameCount - 1);
    stopRuntimePlayback();
    state.runtimeFrame = index;
    state.imageFailed = false;
    state.runtimeError = null;
    // Scrubbing pauses playback. A usable cached frame shows immediately; a
    // dirty/unbaked preview waits for the slider commit (change) to bake once.
    if (usable && !state.runtimeNeedRebake) state.runtimeView = true;
    renderViewport();
    syncSequencerPlayhead();
  }

  async function onRuntimeScrubChange() {
    if (!(state.connected && state.server) || state.busy || state.runtimeActionPending || !runtimeAvailable()) return;
    const before = state.runtime;
    const beforeUsable = runtimeUsable();
    const beforeCount = beforeUsable ? beforeUsable.frames.length : Math.max(0, before?.frame_count ?? 0);
    if (!before || beforeCount <= 0) return;
    const raw = Number(els.runtimeScrub?.value ?? state.runtimeFrame);
    let index = Math.min(Math.max(Number.isFinite(raw) ? Math.round(raw) : 0, 0), beforeCount - 1);
    state.runtimeActionPending = true;
    try {
      await refreshRuntimeQuiet();
      if (state.busy || !runtimeAvailable()) return;
      const rt = state.runtime;
      const usable = runtimeUsable();
      const count = usable ? usable.frames.length : Math.max(0, rt?.frame_count ?? 0);
      if (!rt || count <= 0) return;
      index = Math.min(index, count - 1);
      state.runtimeFrame = index;
      if (usable && !state.runtimeNeedRebake) {
        stopRuntimePlayback();
        state.runtimeView = true;
        state.imageFailed = false;
        state.runtimeError = null;
        renderViewport();
        return;
      }
      // Dirty or never-baked preview: bake once, then show the chosen frame
      // (paused). requestRuntimePreview clamps to the freshly baked frame list.
      await requestRuntimePreview('scrub', index);
    } finally {
      state.runtimeActionPending = false;
      renderViewport();
      syncSequencerPlayhead();
    }
  }

  function onRuntimeResetClick() {
    if (state.busy === 'runtime') return;
    stopRuntimePlayback();
    state.playing = false;
    const rt = runtimeUsable();
    if (runtimeAvailable() && rt) {
      state.runtimeView = true;
      state.runtimeFrame = 0;
      state.imageFailed = false;
      state.runtimeError = null;
      renderViewport();
      return;
    }
    state.runtimeView = false;
    state.imageFailed = false;
    setViewMode('before');
  }

  async function loadAuxQuiet() {
    state.aux = { scene: 'pending', models: 'pending', usage: 'pending' };
    await Promise.all([refreshSceneQuiet(), refreshModelsQuiet(), refreshUsageQuiet()]);
    ensureSceneSelection();
  }

  /** Ordered selected entity ids that still exist; primary is always last. */
  function selectedEntityIds() {
    const scene = sceneData();
    if (!scene) return [];
    const ids = [];
    for (const id of state.selectedEntityIds ?? []) {
      if (scene.entities?.[id] && !ids.includes(id)) ids.push(id);
    }
    const primary = state.sceneSelection.entityId;
    if (primary && scene.entities?.[primary] && !ids.includes(primary)) ids.push(primary);
    return ids;
  }

  function setEntitySelection(ids) {
    const scene = sceneData();
    const valid = [];
    for (const id of ids ?? []) {
      if (scene?.entities?.[id] && !valid.includes(id)) valid.push(id);
    }
    state.selectedEntityIds = valid;
    state.sceneSelection.entityId = valid.length > 0 ? valid[valid.length - 1] : null;
  }

  function ensureSceneSelection() {
    const scene = sceneData();
    if (!scene) return;
    const entityIds = Object.keys(scene.entities ?? {}).sort();
    if (!state.sceneSelection.entityId || !entityIds.includes(state.sceneSelection.entityId)) {
      // Prefer the known hero/model entity; for digital-twin scenes this selects
      // pump_hall / pump_station instead of the camera (gizmo on the visible model).
      const preferred = ['hero_cube', 'pump_hall', 'pump_station'].find((id) => entityIds.includes(id));
      const firstDrawn = entityIds.find((id) => {
        const entity = scene.entities[id];
        return entity && (entity.model || entity.mesh) && !entity.camera;
      });
      state.sceneSelection.entityId = preferred ?? firstDrawn ?? entityIds[0] ?? null;
    }
    // Normalise the multi-selection: keep only existing ids and make the
    // primary last; a stale/absent group collapses to the primary.
    const existingSelected = (state.selectedEntityIds ?? []).filter((id) => entityIds.includes(id));
    const primary = state.sceneSelection.entityId;
    state.selectedEntityIds = primary
      ? [...existingSelected.filter((id) => id !== primary), primary]
      : existingSelected;
    const materialIds = Object.keys(scene.materials ?? {}).sort();
    if (!state.sceneSelection.materialId || !materialIds.includes(state.sceneSelection.materialId)) {
      state.sceneSelection.materialId = materialIds[0] ?? null;
    }
  }

  // ── load / refresh ─────────────────────────────────────────────────────────

  async function loadInitial() {
    state.busy = 'refresh';
    state.loading = true;
    state.aux = { scene: 'pending', models: 'pending', usage: 'pending' };
    state.runtimeAux = 'pending';
    state.runtimeError = null;
    state.runtimeNeedRebake = false;
    renderAll();
    try {
      const payload = await api('GET', '/api/state');
      applyServerState(payload);
      state.projectSavedRevision = currentProjectName() ? Number(state.server?.revision ?? payload.revision ?? 0) : null;
      state.lastError = null;
      // v2 endpoints are optional against older backends: failures degrade quietly.
      await loadAuxQuiet();
    } catch (error) {
      handleError(error, 'state');
      state.connected = false;
      state.loading = false;
      appendSystem('error', `无法连接 Studio 服务：${state.lastError.message}`, { code: state.lastError.code });
    } finally {
      state.busy = null;
      renderAll();
      checkDraftForRecovery();
      focusComposer();
    }
  }

  async function manualRefresh() {
    if (state.busy) return;
    stopRuntimePlayback();
    const previous = { revision: state.server?.revision ?? null, generation: state.server?.generation ?? null };
    state.busy = 'refresh';
    state.runtimeAux = 'pending';
    state.runtimeError = null;
    state.runtimeNeedRebake = false;
    state.mediaNonce = Date.now();
    state.imageFailed = false;
    state.sceneError = null;
    if (!state.server) state.loading = true;
    renderAll();
    try {
      const payload = await api('GET', '/api/state');
      applyServerState(payload);
      await loadAuxQuiet();
      if (state.lastError && (state.lastError.source === 'state' || state.lastError.source === 'refresh')) {
        state.lastError = null;
      }
      state.sceneFormDirty = false;
      const externalChange =
        previous.revision !== state.server.revision || previous.generation !== state.server.generation;
      // If the server state moved underneath us (e.g. external undo back to the
      // baseline), show Before again and drop stale "last action" cards.
      if (state.server.revision === 0) state.viewMode = 'before';
      if (externalChange) {
        state.lastResolution = null;
        state.lastOutcome = null;
        state.sceneConfirmDelete = null;
      }
      appendSystem(
        'info',
        `已刷新：revision ${state.server.revision} / generation ${state.server.generation}，${mediaSummary().text.replace('渲染资产：', '渲染资产 ')}。`,
      );
    } catch (error) {
      handleError(error, state.server ? 'refresh' : 'state');
      state.loading = false;
      appendSystem('error', `刷新失败：${state.lastError.message}`, { code: state.lastError.code });
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  // ── prompt flow (review gated) ─────────────────────────────────────────────

  async function sendPrompt() {
    if (state.busy || state.pending) return;
    const input = els.promptInput;
    const text = input.value.trim();
    if (text.length === 0) {
      input.focus();
      return;
    }
    if (!(state.connected && state.server)) {
      appendSystem('error', '服务离线，无法发送提示；请先启动 Studio 服务并点击「刷新」。', { code: 'E_OFFLINE' });
      return;
    }

    state.busy = 'prompt';
    state.lastError = null;
    state.replayToken += 1;
    const token = state.replayToken;
    setDrawerTab('prompt');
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
      // Talos-style drawer: when a plan enters review, bring the Review tab up.
      setDrawerTab('review');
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
        await refreshUsageQuiet();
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
    const expectedGen = pending.batch?.expected_generation;
    const staleRev = Number.isSafeInteger(expected) && expected !== state.server.revision;
    const staleGen = Number.isSafeInteger(expectedGen) && expectedGen !== state.server.generation;
    if (staleRev || staleGen) {
      state.lastError = {
        source: 'apply',
        message: staleRev
          ? `revision 已过期：批次期望 rev ${expected}，当前 rev ${state.server.revision}。`
          : `generation 已过期：批次期望 gen ${expectedGen}，当前 gen ${state.server.generation}。`,
        code: staleRev ? 'C_REVISION' : 'C_GENERATION',
        hint: '请拒绝该批后重新提交提示。',
        status: 409,
        at: new Date().toISOString(),
      };
      renderAll();
      return;
    }

    stopRuntimePlayback();
    state.busy = 'apply';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    const previous = { revision: state.server.revision, generation: state.server.generation };
    try {
      const payload = await api('POST', '/api/apply', { batch: pending.batch, prompt: pending.promptText });
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      recordOutcome('apply', outcome, previous);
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
      state.sceneFormDirty = false;
      state.sceneConfirmDelete = null;
      await refreshSceneQuiet();
      ensureSceneSelection();
      state.viewMode = 'after';
      state.imageFailed = false;
      state.mediaNonce = Date.now();
      appendSystem(
        'success',
        `已接受并应用：${opsCount} 个操作，revision ${outcome.revision_before ?? '?'} → ${newRevision}。`,
      );
    } catch (error) {
      const info = handleError(error, 'apply');
      appendSystem('error', `应用失败：${info.message}`, { code: info.code });
      if (info.status === 409) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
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
  setDrawerTab('prompt');
  renderAll();
  focusComposer();
}

  // ── history: undo / redo / checkpoint / restore ────────────────────────────

  async function undoLast() {
    if (state.busy || state.pending) return;
    if (!(state.connected && state.server)) return;
    if (!sceneHistory().can_undo) return;
    stopRuntimePlayback();
    state.busy = 'undo';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    const previous = { revision: state.server.revision, generation: state.server.generation };
    try {
      const payload = await api('POST', '/api/undo', {});
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      recordOutcome('undo', outcome, previous);
      const newRevision = state.server.revision;
      state.lastResolution = {
        kind: 'undone',
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `revision ${outcome.revision_before ?? '?'} → ${newRevision} · generation ${outcome.generation_before ?? '?'} → ${outcome.generation_after ?? state.server.generation ?? '?'} · 剩余快照 ${state.server.undo_depth ?? 0}`,
      };
      markAssistantStatus('undone');
      state.sceneFormDirty = false;
      state.sceneConfirmDelete = null;
      await refreshSceneQuiet();
      ensureSceneSelection();
      if (state.server?.server?.mode !== 'mock') {
        state.viewMode = newRevision === 0 ? 'before' : 'after';
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      } else if (newRevision === 0 && state.viewMode === 'after') {
        // The mock's before/after pair is the nx_demo warm-light pair; only
        // snap back to Before when undo really returns to the baseline.
        state.viewMode = 'before';
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
      appendSystem('warn', `已撤销上一变更：revision ${outcome.revision_before ?? '?'} → ${newRevision}。`);
    } catch (error) {
      const info = handleError(error, 'undo');
      appendSystem('error', `撤销失败：${info.message}`, { code: info.code });
      if (info.status === 409) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  async function redoLast() {
    if (state.busy || state.pending) return;
    if (!(state.connected && state.server)) return;
    if (!sceneHistory().can_redo) return;
    stopRuntimePlayback();
    state.busy = 'redo';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    const previous = { revision: state.server.revision, generation: state.server.generation };
    try {
      const payload = await api('POST', '/api/redo', {});
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      recordOutcome('redo', outcome, previous);
      const newRevision = state.server.revision;
      state.lastResolution = {
        kind: 'redone',
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `revision ${outcome.revision_before ?? '?'} → ${newRevision} · generation ${outcome.generation_before ?? '?'} → ${outcome.generation_after ?? state.server.generation ?? '?'} · 剩余撤销快照 ${state.server.undo_depth ?? 0}`,
      };
      state.sceneFormDirty = false;
      state.sceneConfirmDelete = null;
      await refreshSceneQuiet();
      ensureSceneSelection();
      if (state.server?.server?.mode !== 'mock') {
        state.viewMode = 'after';
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
      appendSystem('info', `已重做上一变更：revision ${outcome.revision_before ?? '?'} → ${newRevision}。`);
    } catch (error) {
      const info = handleError(error, 'redo');
      appendSystem('error', `重做失败：${info.message}`, { code: info.code });
      if (info.status === 409) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  function setHistoryCheckpointError(message) {
    const node = document.querySelector('#history-checkpoint-error');
    if (!node) return;
    node.hidden = !message;
    node.textContent = message || '';
  }

  function beginCheckpointRename(id) {
    if (state.busy) return;
    const cp = (state.sceneInfo?.checkpoints ?? []).find((item) => item.id === id);
    if (!cp) return;
    state.checkpointRenameId = id;
    state.checkpointDeleteArmed = null;
    if (state.checkpointDeleteTimer !== null) {
      clearTimeout(state.checkpointDeleteTimer);
      state.checkpointDeleteTimer = null;
    }
    renderHistory();
    setHistoryCheckpointError('');
    const input = document.querySelector('#history-checkpoint-rename-input');
    input?.focus?.();
    input?.select?.();
  }

  function cancelCheckpointRename() {
    if (state.checkpointRenameId === null) return;
    state.checkpointRenameId = null;
    renderHistory();
    setHistoryCheckpointError('');
  }

  function requestDeleteCheckpoint(id) {
    if (state.busy) return;
    if (state.checkpointDeleteArmed !== id) {
      state.checkpointDeleteArmed = id;
      state.checkpointRenameId = null;
      renderHistory();
      setHistoryCheckpointError('');
      if (state.checkpointDeleteTimer !== null) clearTimeout(state.checkpointDeleteTimer);
      state.checkpointDeleteTimer = setTimeout(() => {
        state.checkpointDeleteTimer = null;
        if (state.checkpointDeleteArmed === id) {
          state.checkpointDeleteArmed = null;
          if (state.drawerTab === 'history') renderHistory();
        }
      }, 4000);
      return;
    }
    state.checkpointDeleteArmed = null;
    if (state.checkpointDeleteTimer !== null) {
      clearTimeout(state.checkpointDeleteTimer);
      state.checkpointDeleteTimer = null;
    }
    void deleteCheckpoint(id);
  }

  async function renameCheckpoint(id, rawLabel) {
    if (state.busy) return;
    if (!(state.connected && state.server)) return;
    if (state.aux.scene !== 'ready' || !state.sceneInfo) return;
    const label = String(rawLabel ?? '').trim();
    if (!label) {
      setHistoryCheckpointError('检查点标签不能为空（1–120 个字符）。');
      return;
    }
    if (label.length > 120) {
      setHistoryCheckpointError('检查点标签过长（最多 120 个字符）。');
      return;
    }
    state.busy = 'checkpoint';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    try {
      const payload = await api('POST', '/api/checkpoint-rename', { id, label });
      if (isPlainObject(payload.state)) applyServerState(payload.state);
      await refreshSceneQuiet();
      state.checkpointRenameId = null;
      state.checkpointDeleteArmed = null;
      appendSystem('info', `已重命名检查点 ${id} →「${label}」（仅标签；不改快照/顺序/revision/generation/undo）`);
    } catch (error) {
      const info = handleError(error, 'checkpoint');
      appendSystem('error', `重命名检查点失败：${info.message}`, { code: info.code });
      if (info.status === 404) {
        state.checkpointRenameId = null;
        await refreshSceneQuiet();
      }
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  async function deleteCheckpoint(id) {
    if (state.busy) return;
    if (!(state.connected && state.server)) return;
    if (state.aux.scene !== 'ready' || !state.sceneInfo) return;
    const label = (state.sceneInfo.checkpoints ?? []).find((item) => item.id === id)?.label ?? id;
    state.busy = 'checkpoint';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    try {
      const payload = await api('POST', '/api/checkpoint-delete', { id });
      if (isPlainObject(payload.state)) applyServerState(payload.state);
      await refreshSceneQuiet();
      if (state.checkpointRenameId === id) state.checkpointRenameId = null;
      state.checkpointDeleteArmed = null;
      appendSystem('info', `已删除检查点 ${id}（${label}）：快照移除，不可恢复；场景/revision/generation/undo 不变`);
    } catch (error) {
      const info = handleError(error, 'checkpoint');
      appendSystem('error', `删除检查点失败：${info.message}`, { code: info.code });
      if (info.status === 404) {
        state.checkpointDeleteArmed = null;
        await refreshSceneQuiet();
      }
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  async function createCheckpoint(labelOverride) {
    if (state.busy) return;
    if (!(state.connected && state.server)) return;
    if (state.aux.scene !== 'ready' || !state.sceneInfo) return;
    const input = document.querySelector('#checkpoint-label');
    const label = typeof labelOverride === 'string' ? labelOverride.trim() : (input ? input.value.trim() : '');
    state.busy = 'checkpoint';
    state.lastError = null;
    state.sceneError = null;
    renderAll();
    try {
      const body = label.length > 0 ? { label } : {};
      const payload = await api('POST', '/api/checkpoint', body);
      const cp = isPlainObject(payload.checkpoint) ? payload.checkpoint : null;
      if (isPlainObject(payload.state)) applyServerState(payload.state);
      await refreshSceneQuiet();
      // Keep unsaved scene form edits: only the history list changes.
      appendSystem(
        'info',
        `已创建检查点 ${cp?.label ?? label}（${cp?.id ?? '?'} · rev ${cp?.revision ?? '?'} / gen ${cp?.generation ?? '?'}）。`,
      );
    } catch (error) {
      const info = handleError(error, 'checkpoint');
      appendSystem('error', `创建检查点失败：${info.message}`, { code: info.code });
      if (info.status === 409) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  async function restoreCheckpoint(id) {
    if (state.busy || state.pending) return;
    if (!(state.connected && state.server)) return;
    if (typeof id !== 'string' || id.length === 0) return;
    stopRuntimePlayback();
    state.busy = 'restore';
    state.lastError = null;
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    const previous = { revision: state.server.revision, generation: state.server.generation };
    const checkpointLabel =
      state.sceneInfo?.checkpoints?.find((cp) => cp.id === id)?.label ??
      id;
    renderAll();
    try {
      const payload = await api('POST', '/api/restore', { id });
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      const nextState = isPlainObject(payload.state) ? payload.state : payload;
      applyServerState(nextState);
      recordOutcome('restore', outcome, previous);
      const newRevision = state.server.revision;
      const resolvedLabel = outcome.checkpoint_label ?? checkpointLabel;
      state.lastResolution = {
        kind: 'restored',
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `检查点 ${resolvedLabel} · revision ${previous.revision} → ${newRevision} · generation ${previous.generation} → ${state.server.generation ?? '?'} · replay 可 undo`,
      };
      state.sceneFormDirty = false;
      await refreshSceneQuiet();
      ensureSceneSelection();
      if (state.server?.server?.mode !== 'mock') {
        state.viewMode = 'after';
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
      appendSystem(
        'warn',
        `已恢复到检查点 ${resolvedLabel}（${id}）：revision ${previous.revision} → ${newRevision}（revision 前进，不倒退）。`,
      );
    } catch (error) {
      const info = handleError(error, 'restore');
      appendSystem('error', `恢复检查点失败：${info.message}`, { code: info.code });
      if (info.status === 409) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
    } finally {
      state.busy = null;
      renderAll();
      focusComposer();
    }
  }

  // ── model switching ────────────────────────────────────────────────────────

  async function switchModel(id) {
    if (state.busy) return;
    const target = String(id ?? '').trim();
    if (!target) return;
    if (state.aux.models !== 'ready') {
      renderModelSelector();
      return;
    }
    if (currentModel().id === target) {
      renderModelSelector();
      return;
    }
    state.busy = 'model';
    state.lastError = null;
    renderAll();
    try {
      const payload = await api('POST', '/api/model', { id: target });
      state.modelsData = normalizeModelsPayload(payload);
      state.aux.models = 'ready';
      await refreshStateQuiet();
      await refreshUsageQuiet();
      const model = currentModel();
      appendSystem('info', `已切换模型：${model.display_name ?? model.id}（${model.provider}/${model.model} · ${model.status}）。`);
    } catch (error) {
      const info = handleError(error, 'model');
      appendSystem('error', `切换模型失败：${info.message}`, { code: info.code });
      await refreshModelsQuiet();
      await refreshStateQuiet();
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  // ── direct scene edits: always via POST /api/apply with revision + generation CAS ──

  async function applySceneOps(ops, options = {}) {
    const {
      source = 'edit',
      outcomeKind = 'edited',
      selectTab = undefined,
      selectEntityId = undefined,
      selectEntityIds = undefined,
      selectMaterialId = undefined,
      successMessage = '',
      viewAfter = true,
    } = options;
    if (!Array.isArray(ops) || ops.length === 0) return false;
    if (state.busy) return false;
    if (state.pending) {
      state.sceneError = { message: '有待审核变更：请先接受或拒绝，再应用直接编辑。', code: 'E_PENDING' };
      syncSceneControls();
      return false;
    }
    if (!sceneReady()) {
      state.sceneError = { message: '场景尚未就绪：/api/scene 不可用或服务离线。', code: 'E_SCENE' };
      syncSceneControls();
      return false;
    }

    stopRuntimePlayback();
    state.busy = source;
    state.lastError = null;
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    const previous = { revision: state.server.revision, generation: state.server.generation };
    renderAll();
    try {
      const payload = await api('POST', '/api/apply', {
        ops,
        expected_revision: state.sceneInfo.revision,
        expected_generation: state.sceneInfo.generation,
      });
      const outcome = isPlainObject(payload.outcome) ? payload.outcome : {};
      applyServerState(payload);
      recordOutcome('edited', outcome, previous);
      const newRevision = state.server.revision;
      state.lastResolution = {
        kind: outcomeKind,
        revision: newRevision,
        at: new Date().toISOString(),
        meta: `${ops.length} 个操作 · ${typeof outcome.apply_ms === 'number' ? `apply ${outcome.apply_ms} ms · ` : ''}revision ${outcome.revision_before ?? '?'} → ${newRevision} · generation ${outcome.generation_before ?? '?'} → ${outcome.generation_after ?? state.server.generation ?? '?'}`,
      };
      state.sceneFormDirty = false;
      await refreshSceneQuiet();
      if (selectTab && SCENE_TABS.includes(selectTab)) state.sceneTab = selectTab;
      if (selectEntityIds !== undefined) setEntitySelection(selectEntityIds);
      else if (selectEntityId !== undefined) setEntitySelection([selectEntityId]);
      if (selectMaterialId !== undefined) state.sceneSelection.materialId = selectMaterialId;
      ensureSceneSelection();
      // The Node mock only has the demo render pair (before=rev 0 / after=rev 1);
      // it must not pretend a direct edit produced the warm-light demo image.
      if (viewAfter && state.server?.server?.mode !== 'mock') {
        state.viewMode = 'after';
        state.imageFailed = false;
        state.mediaNonce = Date.now();
      }
      appendSystem(
        'success',
        successMessage ||
          `已应用场景编辑：${ops.length} 个操作，revision ${outcome.revision_before ?? '?'} → ${newRevision}。`,
      );
      return true;
    } catch (error) {
      const info = handleError(error, source);
      state.sceneError = {
        message: info.message,
        code: info.code,
        hint: info.hint,
        details: info.details,
      };
      const conflict = info.status === 409 || info.code === 'C_REVISION' || info.code === 'C_GENERATION';
      appendSystem(
        'error',
        conflict
          ? `冲突：${info.message}（已刷新最新场景 / generation，请核对后重试）`
          : `编辑失败：${info.message}`,
        { code: info.code },
      );
      if (conflict) {
        await refreshStateQuiet();
        await refreshSceneQuiet();
        state.sceneFormDirty = false;
        state.sceneConfirmDelete = null;
        state.imageFailed = false;
        state.mediaNonce = Date.now();
        ensureSceneSelection();
      }
      return false;
    } finally {
      state.busy = null;
      renderAll();
    }
  }

  // ── Scene panel helpers (entity / material / settings direct editing) ──────

  function deepClone(value) {
    return JSON.parse(JSON.stringify(value));
  }

  function numArrEqual(a, b, tolerance = 1e-9) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    return a.every((value, index) => Math.abs(Number(value) - Number(b[index])) <= tolerance);
  }

  function inputNode(attrs, value) {
    const node = el('input', attrs);
    node.value = value === undefined || value === null ? '' : String(value);
    return node;
  }

  function selectNode(attrs, options, value) {
    const node = el('select', attrs);
    for (const option of options) {
      const opt = el('option', { value: String(option.value), text: option.label, disabled: option.disabled === true });
      if (String(option.value) === String(value ?? '')) opt.selected = true;
      node.append(opt);
    }
    node.value = value === undefined || value === null ? '' : String(value);
    return node;
  }

  function vecField(label, nameBase, values, options = {}) {
    const { step = 'any', min = null, max = null, labels = ['X', 'Y', 'Z'] } = options;
    const inputs = labels.map((axis, index) => {
      const attrs = {
        type: 'number',
        step,
        name: `${nameBase}-${index}`,
        'aria-label': `${label} ${axis}`,
      };
      if (min !== null) attrs.min = min;
      if (max !== null) attrs.max = max;
      return inputNode(attrs, values?.[index] ?? 0);
    });
    return el(
      'div',
      { class: 'vec-row' },
      el('span', { class: 'field-label', text: label }),
      el('div', { class: `vec-inputs${labels.length === 4 ? ' vec4' : ''}` }, inputs),
    );
  }

  function readNumber(container, name) {
    if (!container) return NaN;
    const node = container.querySelector(`[name="${name}"]`);
    if (!node) return NaN;
    const raw = String(node.value ?? '').trim();
    if (raw === '') return NaN;
    const value = Number(raw);
    return Number.isFinite(value) ? value : NaN;
  }

  function readVec(container, nameBase, length) {
    if (!container) return null;
    const out = [];
    for (let index = 0; index < length; index += 1) {
      const value = readNumber(container, `${nameBase}-${index}`);
      if (!Number.isFinite(value)) return null;
      out.push(value);
    }
    return out;
  }

  function uniqueEntityId(base, reserved = null) {
    const scene = sceneData() ?? {};
    const existing = new Set(Object.keys(scene.entities ?? {}));
    if (reserved) for (const id of reserved) existing.add(id);
    const cleaned = String(base).replace(/[^A-Za-z0-9_-]/g, '_').replace(/^[^A-Za-z_]+/, '') || 'entity';
    const stem = cleaned.slice(0, 56);
    if (ID_RE.test(stem) && !existing.has(stem)) return stem;
    for (let index = 1; index < 10000; index += 1) {
      const candidate = `${stem}_${index}`;
      if (ID_RE.test(candidate) && !existing.has(candidate)) return candidate;
    }
    return `entity_${Date.now()}`;
  }

  function uniqueMaterialId(base) {
    const scene = sceneData() ?? {};
    const existing = new Set(Object.keys(scene.materials ?? {}));
    const cleaned = String(base).replace(/[^A-Za-z0-9_-]/g, '_').replace(/^[^A-Za-z_]+/, '') || 'material';
    const stem = cleaned.slice(0, 56);
    if (MATERIAL_ID_RE.test(stem) && !existing.has(stem)) return stem;
    for (let index = 1; index < 10000; index += 1) {
      const candidate = `${stem}_${index}`;
      if (MATERIAL_ID_RE.test(candidate) && !existing.has(candidate)) return candidate;
    }
    return `material_${Date.now()}`;
  }

  /** `set settings.active_camera` (falls back to replacing `settings` when the key is absent). */
  function activeCameraOp(scene, value) {
    const settings = isPlainObject(scene?.settings) ? scene.settings : {};
    if (Object.hasOwn(settings, 'active_camera')) {
      return [{ op: 'set', path: 'settings.active_camera', value }];
    }
    return [{ op: 'set', path: 'settings', value: { ...settings, active_camera: value } }];
  }

  function defaultMaterial(name) {
    return { base_color: [0.5, 0.55, 0.6, 1], metallic: 0.0, roughness: 0.5, emissive: [0, 0, 0] };
  }

  function materialSwatchStyle(material) {
    const rgb = (c) => `rgb(${Math.round((c?.[0] ?? 0) * 255)}, ${Math.round((c?.[1] ?? 0) * 255)}, ${Math.round((c?.[2] ?? 0) * 255)})`;
    const pattern = isPlainObject(material?.pattern) ? material.pattern : null;
    if (pattern) {
      const a = Array.isArray(pattern.color_a) ? pattern.color_a : [0.92, 0.9, 0.82, 1];
      const b = Array.isArray(pattern.color_b) ? pattern.color_b : [0.08, 0.09, 0.12, 1];
      return { background: `linear-gradient(135deg, ${rgb(a)} 0 42%, ${rgb(b)} 58% 100%)` };
    }
    return { background: rgb(Array.isArray(material?.base_color) ? material.base_color : [0.5, 0.55, 0.6, 1]) };
  }

  /** Ensure a material exists before spawning a mesh that references it. */
  function ensureMaterialOps(name) {
    const scene = sceneData() ?? {};
    const materials = isPlainObject(scene.materials) ? scene.materials : {};
    if (Object.hasOwn(materials, name)) return [];
    return [{ op: 'set', path: 'materials', value: { ...materials, [name]: defaultMaterial(name) } }];
  }

  function preferredMaterial(kind) {
    const scene = sceneData() ?? {};
    const materials = Object.keys(scene.materials ?? {});
    const prefs =
      {
        cube: ['red_metal', 'steel'],
        sphere: ['steel'],
        plane: ['ground'],
        cylinder: ['stripes_coral', 'chrome', 'steel'],
        cone: ['grid_teal', 'stripes_coral', 'steel'],
        torus: ['stripes_coral', 'dots_violet', 'red_metal'],
        capsule: ['dots_violet', 'chrome', 'steel'],
      }[kind] ?? [];
    for (const name of prefs) {
      if (materials.includes(name)) return name;
    }
    if (materials.length > 0) return materials[0];
    return 'default_material';
  }

  // ── form readers (uncontrolled inputs -> standard ops) ─────────────────────

  function readEntityForm(id) {
    const scene = sceneData();
    const container = document.querySelector('#entity-editor');
    const entity = scene?.entities?.[id];
    if (!container || !entity) return { ops: [], error: '实体不存在（场景可能已更新）' };
    const ops = [];

    // 1) name -> rename
    const name = String(container.querySelector('[name="entity-name"]')?.value ?? '').trim();
    const baseName = typeof entity.name === 'string' ? entity.name : '';
    if (name !== baseName) {
      if (name.length === 0) return { ops: [], error: '名称为空：如需移除实体请用「删除」；名称必须非空。' };
      ops.push({ op: 'rename', id, name });
    }

    // 2) transform -> set_transform (only changed vectors)
    const transform = isPlainObject(entity.transform) ? entity.transform : {};
    const baseT = Array.isArray(transform.translation) ? transform.translation : [0, 0, 0];
    const baseR = Array.isArray(transform.rotation_euler_deg) ? transform.rotation_euler_deg : [0, 0, 0];
    const baseS = Array.isArray(transform.scale) ? transform.scale : [1, 1, 1];
    const translation = readVec(container, 'translation', 3);
    const rotation = readVec(container, 'rotation', 3);
    const scale = readVec(container, 'scale', 3);
    if (!translation) return { ops: [], error: '平移必须是 3 个有限数字。' };
    if (!rotation) return { ops: [], error: '旋转必须是 3 个有限数字（度）。' };
    if (!scale) return { ops: [], error: '缩放必须是 3 个有限数字。' };
    const transformPatch = {};
    if (!numArrEqual(translation, baseT)) transformPatch.translation = translation;
    if (!numArrEqual(rotation, baseR)) transformPatch.rotation_euler_deg = rotation;
    if (!numArrEqual(scale, baseS)) transformPatch.scale = scale;
    if (Object.keys(transformPatch).length > 0) ops.push({ op: 'set_transform', id, ...transformPatch });

    // 3) light -> set_light
    if (isPlainObject(entity.light)) {
      const baseColor = Array.isArray(entity.light.color) ? entity.light.color : [1, 1, 1];
      const color = readVec(container, 'light-color', 3);
      if (!color) return { ops: [], error: '灯光颜色必须是 3 个有限数字。' };
      if (color.some((value) => value < 0)) return { ops: [], error: '灯光颜色不能为负。' };
      const intensity = readNumber(container, 'light-intensity');
      if (!Number.isFinite(intensity) || intensity < 0) return { ops: [], error: '灯光强度必须是 >= 0 的有限数字。' };
      const lightPatch = {};
      if (!numArrEqual(color, baseColor)) lightPatch.color = color;
      if (intensity !== (entity.light.intensity ?? 0)) lightPatch.intensity = intensity;
      if (Object.keys(lightPatch).length > 0) ops.push({ op: 'set_light', id, ...lightPatch });
    }

    // 4) mesh -> set existing fields (or whole mesh when a field is absent)
    if (isPlainObject(entity.mesh)) {
      const primNode = container.querySelector('[name="mesh-primitive"]');
      const matNode = container.querySelector('[name="mesh-material"]');
      const basePrim = entity.mesh.primitive;
      const baseMat = entity.mesh.material;
      const prim = primNode ? primNode.value : basePrim;
      const mat = matNode ? matNode.value : baseMat;
      if (prim !== basePrim || mat !== baseMat) {
        if (Object.hasOwn(entity.mesh, 'primitive') && Object.hasOwn(entity.mesh, 'material')) {
          if (prim !== basePrim) ops.push({ op: 'set', path: `entities.${id}.mesh.primitive`, value: prim });
          if (mat !== baseMat) ops.push({ op: 'set', path: `entities.${id}.mesh.material`, value: mat });
        } else {
          ops.push({ op: 'set', path: `entities.${id}.mesh`, value: { ...entity.mesh, primitive: prim, material: mat } });
        }
      }
    }

    // 4b) imported model -> whole-object set on entities.<id>.model (or null)
    const modelPathNode = container.querySelector('[name="model-path"]');
    if (modelPathNode) {
      const baseModel = isPlainObject(entity.model) ? entity.model : null;
      const path = String(modelPathNode.value ?? '').trim();
      if (path.length === 0) {
        if (baseModel) ops.push({ op: 'set', path: `entities.${id}.model`, value: null });
      } else {
        const materialNode = container.querySelector('[name="model-material"]');
        const material = materialNode ? String(materialNode.value ?? '') : '';
        const castBox = container.querySelector('[name="model-cast-shadow"]');
        const castShadow = castBox ? Boolean(castBox.checked) : true;
        const basePath = baseModel?.path ?? '';
        const baseMaterial = baseModel?.material ?? '';
        const baseCastShadow = baseModel ? baseModel.cast_shadow !== false : true;
        if (!baseModel || basePath !== path || baseMaterial !== material || baseCastShadow !== castShadow) {
          const value = { path, cast_shadow: castShadow };
          if (material.length > 0) value.material = material;
          ops.push({ op: 'set', path: `entities.${id}.model`, value });
        }
      }
    }

    // 5) camera -> set fov/near/far + settings.active_camera
    if (isPlainObject(entity.camera)) {
      const cam = entity.camera;
      const baseFov = cam.fov_deg ?? 50;
      const baseNear = cam.near ?? 0.1;
      const baseFar = cam.far ?? 200;
      const fov = readNumber(container, 'camera-fov');
      const near = readNumber(container, 'camera-near');
      const far = readNumber(container, 'camera-far');
      if (!Number.isFinite(fov) || fov <= 0 || fov >= 180) return { ops: [], error: 'camera.fov_deg 必须在 (0, 180) 内。' };
      if (!Number.isFinite(near) || near <= 0) return { ops: [], error: 'camera.near 必须 > 0。' };
      if (!Number.isFinite(far) || far <= near) return { ops: [], error: 'camera.far 必须 > near。' };
      const camFields = [
        ['fov_deg', fov, baseFov],
        ['near', near, baseNear],
        ['far', far, baseFar],
      ];
      for (const [field, value, baseValue] of camFields) {
        if (value !== baseValue) {
          if (Object.hasOwn(cam, field)) ops.push({ op: 'set', path: `entities.${id}.camera.${field}`, value });
          else {
            // Replace the camera object when the optional field is absent from the scene JSON.
            ops.push({ op: 'set', path: `entities.${id}.camera`, value: { ...cam, fov_deg: fov, near, far } });
            break;
          }
        }
      }
      const activeNode = container.querySelector('[name="camera-active"]');
      if (activeNode) {
        const wantActive = Boolean(activeNode.checked);
        const isActive = scene.settings?.active_camera === id;
        if (wantActive && !isActive) {
          ops.push(...activeCameraOp(scene, id));
        } else if (!wantActive && isActive) {
          const other =
            Object.keys(scene.entities ?? {})
              .filter((eid) => eid !== id && isPlainObject(scene.entities[eid]?.camera))
              .sort()[0] ?? null;
          ops.push(...activeCameraOp(scene, other));
        }
      }
    }

    // 6) motion -> whole-object set on entities.<id>.motion (or null to remove)
    const motionEnabledNode = container.querySelector('[name="motion-enabled"]');
    if (motionEnabledNode) {
      const baseMotion = isPlainObject(entity.motion) ? entity.motion : null;
      if (!motionEnabledNode.checked) {
        if (baseMotion) ops.push({ op: 'set', path: `entities.${id}.motion`, value: null });
      } else {
        const spin = readVec(container, 'motion-spin', 3);
        if (!spin) return { ops: [], error: 'motion.spin_deg_per_s 必须是 3 个有限数字（deg/s）。' };
        if (spin.some((value) => Math.abs(value) > 3600)) {
          return { ops: [], error: 'motion.spin_deg_per_s 每个分量必须在 ±3600 deg/s 内。' };
        }
        const orbitBox = container.querySelector('[name="motion-orbit-enabled"]');
        const orbitEnabled = Boolean(orbitBox && orbitBox.checked);
        let orbitCenter = null;
        let orbitSpeed = null;
        if (orbitEnabled) {
          orbitCenter = readVec(container, 'motion-orbit-center', 3);
          if (!orbitCenter) return { ops: [], error: 'motion.orbit.center 必须是 3 个有限数字。' };
          orbitSpeed = readNumber(container, 'motion-orbit-speed');
          if (!Number.isFinite(orbitSpeed) || Math.abs(orbitSpeed) > 3600) {
            return { ops: [], error: 'motion.orbit.speed_deg_per_s 必须是 ±3600 deg/s 内的有限数字。' };
          }
        }
        const desiredMotion = { spin_deg_per_s: spin };
        if (orbitEnabled) desiredMotion.orbit = { center: orbitCenter, speed_deg_per_s: orbitSpeed };
        const baseSpin = Array.isArray(baseMotion?.spin_deg_per_s) ? baseMotion.spin_deg_per_s : [0, 0, 0];
        const baseOrbit = isPlainObject(baseMotion?.orbit) ? baseMotion.orbit : null;
        const baseCenter = Array.isArray(baseOrbit?.center) ? baseOrbit.center : [0, 0, 0];
        const baseSpeed = baseOrbit ? (baseOrbit.speed_deg_per_s ?? 30) : 30;
        const motionSame =
          !!baseMotion &&
          numArrEqual(spin, baseSpin) &&
          ((orbitEnabled &&
            !!baseOrbit &&
            numArrEqual(orbitCenter, baseCenter) &&
            orbitSpeed === baseSpeed) ||
            (!orbitEnabled && !baseOrbit));
        if (!motionSame) ops.push({ op: 'set', path: `entities.${id}.motion`, value: desiredMotion });
      }
    }

    // 7) animation binding -> whole-object set on entities.<id>.animator (or null)
    const animatorClipNode = container.querySelector('[name="animator-clip"]');
    if (animatorClipNode) {
      const baseAnimator = isPlainObject(entity.animator) ? entity.animator : null;
      const clip = String(animatorClipNode.value ?? '');
      if (clip.length === 0) {
        if (baseAnimator) ops.push({ op: 'set', path: `entities.${id}.animator`, value: null });
      } else {
        const speed = readNumber(container, 'animator-speed');
        if (!Number.isFinite(speed) || speed < 0.01 || speed > 20) {
          return { ops: [], error: 'animator.speed 必须在 0.01..20 内。' };
        }
        const loopBox = container.querySelector('[name="animator-loop"]');
        const loop = loopBox ? Boolean(loopBox.checked) : true;
        const baseClip = baseAnimator?.clip ?? '';
        const baseSpeed = baseAnimator?.speed ?? 1;
        const baseLoop = baseAnimator ? baseAnimator.loop !== false : true;
        if (!baseAnimator || baseClip !== clip || baseSpeed !== speed || baseLoop !== loop) {
          ops.push({ op: 'set', path: `entities.${id}.animator`, value: { clip, speed, loop } });
        }
      }
    }

    return { ops, error: null };
  }

  function readMaterialForm(name) {
    const scene = sceneData();
    const container = document.querySelector('#material-editor');
    const material = scene?.materials?.[name];
    if (!container || !material) return { ops: [], error: '材质不存在（场景可能已更新）' };
    const base = Array.isArray(material.base_color) ? material.base_color : [1, 1, 1, 1];
    const baseMetal = material.metallic ?? 0;
    const baseRough = material.roughness ?? 0.5;
    const baseEmissive = Array.isArray(material.emissive) ? material.emissive : [0, 0, 0];
    const color = readVec(container, 'mat-base', 4);
    if (!color) return { ops: [], error: 'base_color 必须是 4 个有限数字（RGBA，0–1）。' };
    if (color.some((value) => value < 0 || value > 1)) return { ops: [], error: 'base_color 的每个分量必须在 [0, 1] 内。' };
    const metallic = readNumber(container, 'mat-metallic');
    if (!Number.isFinite(metallic) || metallic < 0 || metallic > 1) return { ops: [], error: 'metallic 必须在 [0, 1] 内。' };
    const roughness = readNumber(container, 'mat-roughness');
    if (!Number.isFinite(roughness) || roughness <= 0 || roughness > 1) return { ops: [], error: 'roughness 必须在 (0, 1] 内。' };
    const emissive = readVec(container, 'mat-emissive', 3);
    if (!emissive) return { ops: [], error: 'emissive 必须是 3 个有限数字。' };
    if (emissive.some((value) => value < 0)) return { ops: [], error: 'emissive 分量不能为负。' };
    const patch = {};
    if (!numArrEqual(color, base)) patch.base_color = color;
    if (metallic !== baseMetal) patch.metallic = metallic;
    if (roughness !== baseRough) patch.roughness = roughness;
    if (!numArrEqual(emissive, baseEmissive)) patch.emissive = emissive;
    const ops = [];
    if (Object.keys(patch).length > 0) ops.push({ op: 'set_material', material: name, ...patch });

    // P2-2 pattern: whole-object set on materials.<id>.pattern (or null to remove).
    const patternEnabledNode = container.querySelector('[name="mat-pattern-enabled"]');
    if (patternEnabledNode) {
      const basePattern = isPlainObject(material.pattern) ? material.pattern : null;
      if (!patternEnabledNode.checked) {
        if (basePattern) ops.push({ op: 'set', path: `materials.${name}.pattern`, value: null });
      } else {
        const kindNode = container.querySelector('[name="mat-pattern-kind"]');
        const kind = kindNode ? kindNode.value : 'checker';
        if (!['checker', 'stripes', 'grid', 'dots'].includes(kind)) {
          return { ops: [], error: 'pattern.kind 必须是 checker / stripes / grid / dots 之一。' };
        }
        const colorA = readVec(container, 'mat-pattern-color-a', 4);
        if (!colorA) return { ops: [], error: 'pattern.color_a 必须是 4 个有限数字（RGBA，0–1）。' };
        if (colorA.some((value) => value < 0 || value > 1)) return { ops: [], error: 'pattern.color_a 的每个分量必须在 [0, 1] 内。' };
        const colorB = readVec(container, 'mat-pattern-color-b', 4);
        if (!colorB) return { ops: [], error: 'pattern.color_b 必须是 4 个有限数字（RGBA，0–1）。' };
        if (colorB.some((value) => value < 0 || value > 1)) return { ops: [], error: 'pattern.color_b 的每个分量必须在 [0, 1] 内。' };
        const patternScale = readNumber(container, 'mat-pattern-scale');
        if (!Number.isInteger(patternScale) || patternScale < 2 || patternScale > 64) {
          return { ops: [], error: 'pattern.scale 必须是 2..64 的整数。' };
        }
        const baseKind = basePattern?.kind ?? 'checker';
        const baseA = Array.isArray(basePattern?.color_a) ? basePattern.color_a : [0.92, 0.9, 0.82, 1];
        const baseB = Array.isArray(basePattern?.color_b) ? basePattern.color_b : [0.08, 0.09, 0.12, 1];
        const baseScale = basePattern?.scale ?? 8;
        const same =
          !!basePattern &&
          baseKind === kind &&
          numArrEqual(colorA, baseA) &&
          numArrEqual(colorB, baseB) &&
          baseScale === patternScale;
        if (!same) {
          ops.push({
            op: 'set',
            path: `materials.${name}.pattern`,
            value: { kind, color_a: colorA, color_b: colorB, scale: patternScale },
          });
        }
      }
    }

    // P2-2 unlit: set materials.<id>.unlit bool.
    const unlitNode = container.querySelector('[name="mat-unlit"]');
    if (unlitNode) {
      const wantUnlit = Boolean(unlitNode.checked);
      if (wantUnlit !== (material.unlit === true)) {
        ops.push({ op: 'set', path: `materials.${name}.unlit`, value: wantUnlit });
      }
    }

    // P2-2 scene-material image textures (RFC-0011): optional scalar paths.
    // Empty input clears with null; non-empty sets the field path directly.
    for (const field of [
      'base_color_texture',
      'metallic_roughness_texture',
      'normal_texture',
      'occlusion_texture',
      'emissive_texture',
    ]) {
      const node = container.querySelector(`[name="mat-${field.replaceAll('_', '-')}"]`);
      if (!node) continue;
      const want = String(node.value ?? '').trim();
      const baseValue = typeof material[field] === 'string' ? material[field] : '';
      if (want === baseValue) continue;
      ops.push({ op: 'set', path: `materials.${name}.${field}`, value: want.length > 0 ? want : null });
    }

    return { ops, error: null };
  }

  function readSettingsForm() {
    const scene = sceneData();
    const container = document.querySelector('#settings-editor');
    if (!container || !scene) return { ops: [], error: '场景不可用。' };
    const settings = isPlainObject(scene.settings) ? scene.settings : {};
    const width = readNumber(container, 'settings-width');
    const height = readNumber(container, 'settings-height');
    if (!Number.isInteger(width) || width < 1 || width > 8192) return { ops: [], error: 'width 必须是 1..8192 的整数。' };
    if (!Number.isInteger(height) || height < 1 || height > 8192) return { ops: [], error: 'height 必须是 1..8192 的整数。' };
    const activeSelect = container.querySelector('[name="settings-active-camera"]');
    const rawActive = activeSelect ? activeSelect.value : '';
    const desiredActive = rawActive === '' ? null : rawActive;
    const baseActive = settings.active_camera ?? null;
    const bloomNode = container.querySelector('[name="settings-bloom"]');
    const desiredBloom = bloomNode ? Boolean(bloomNode.checked) : settings.bloom === true;
    const bloomChanged = desiredBloom !== (settings.bloom === true);
    const cinematicNode = container.querySelector('[name="settings-cinematic"]');
    const desiredCinematic = cinematicNode ? Boolean(cinematicNode.checked) : settings.cinematic === true;
    const cinematicChanged = desiredCinematic !== (settings.cinematic === true);
    const widthChanged = width !== (settings.width ?? 0);
    const heightChanged = height !== (settings.height ?? 0);
    const activeChanged = desiredActive !== baseActive;
    const ops = [];
    if (activeChanged && !Object.hasOwn(settings, 'active_camera')) {
      ops.push({
        op: 'set',
        path: 'settings',
        value: {
          ...settings,
          width,
          height,
          active_camera: desiredActive,
          ...(bloomNode ? { bloom: desiredBloom } : {}),
          ...(cinematicNode ? { cinematic: desiredCinematic } : {}),
        },
      });
    } else {
      if (widthChanged) ops.push({ op: 'set', path: 'settings.width', value: width });
      if (heightChanged) ops.push({ op: 'set', path: 'settings.height', value: height });
      if (activeChanged) ops.push({ op: 'set', path: 'settings.active_camera', value: desiredActive });
      if (bloomChanged) ops.push({ op: 'set', path: 'settings.bloom', value: desiredBloom });
      if (cinematicChanged) ops.push({ op: 'set', path: 'settings.cinematic', value: desiredCinematic });
    }

    // P2-1 runtime block: always submit the whole object (`set runtime`) or null
    // (remove), never nested sub-paths, so it works with every backend version.
    const runtimeBox = container.querySelector('[name="settings-runtime-enabled"]');
    if (runtimeBox) {
      const baseRuntime = isPlainObject(scene.runtime) ? scene.runtime : null;
      if (!runtimeBox.checked) {
        if (baseRuntime) ops.push({ op: 'set', path: 'runtime', value: null });
      } else {
        const fps = readNumber(container, 'settings-runtime-fps');
        const duration = readNumber(container, 'settings-runtime-duration');
        const loopBox = container.querySelector('[name="settings-runtime-loop"]');
        const loop = loopBox ? loopBox.checked : true;
        if (!Number.isInteger(fps) || fps < 1 || fps > 12) {
          return { ops: [], error: 'runtime.fps 必须是 1..12 的整数。' };
        }
        if (!Number.isFinite(duration) || duration < 1 || duration > 4) {
          return { ops: [], error: 'runtime.duration_s 必须是 1..4 的秒数（可小数）。' };
        }
        const baseFps = baseRuntime && Number.isInteger(baseRuntime.fps) ? baseRuntime.fps : 8;
        const baseDuration = baseRuntime && Number.isFinite(baseRuntime.duration_s) ? baseRuntime.duration_s : 2;
        const baseLoop = baseRuntime ? baseRuntime.loop !== false : true;
        const same =
          !!baseRuntime && baseFps === fps && Math.abs(baseDuration - duration) < 1e-9 && baseLoop === loop;
        if (!same) {
          ops.push({ op: 'set', path: 'runtime', value: { fps, duration_s: duration, loop } });
        }
      }
    }
    return { ops, error: null };
  }

  // ── scene panel builders ───────────────────────────────────────────────────

  function getFilteredEntities() {
    const scene = sceneData();
    if (!scene) return [];
    const query = state.sceneFilter.query.trim().toLowerCase();
    const typeFilter = state.sceneFilter.type;
    return Object.keys(scene.entities ?? {})
      .map((id) => ({ id, entity: scene.entities[id] }))
      .filter(({ id, entity }) => {
        const type = entityType(entity);
        if (typeFilter !== 'all' && type !== typeFilter) return false;
        if (query.length === 0) return true;
        const haystack = [id, entity.name ?? '', ...(Array.isArray(entity.tags) ? entity.tags : [])]
          .join(' ')
          .toLowerCase();
        return haystack.includes(query);
      })
      .sort((a, b) => {
        const typeOrder = { mesh: 0, light: 1, camera: 2, empty: 3 };
        const ta = typeOrder[entityType(a.entity)] ?? 9;
        const tb = typeOrder[entityType(b.entity)] ?? 9;
        if (ta !== tb) return ta - tb;
        return a.id.localeCompare(b.id);
      });
  }

  function buildEntityRows() {
    const rows = getFilteredEntities();
    if (rows.length === 0) {
      return el('p', { class: 'scene-empty', text: '没有匹配的实体（可清空搜索 / 类型筛选）。' });
    }
    const selectedIds = selectedEntityIds();
    return el(
      'ul',
      { class: 'entity-list', id: 'entity-list' },
      rows.map(({ id, entity }) => {
        const type = entityType(entity);
        const tags = Array.isArray(entity.tags) ? entity.tags : [];
        const name = entity.name || id;
        const selected = selectedIds.includes(id);
        const primary = state.sceneSelection.entityId === id;
        const hidden = entity.hidden === true;
        const locked = isEntityLocked(id);
        return el(
          'li',
          { class: `entity-li${hidden ? ' is-hidden' : ''}${locked ? ' is-locked' : ''}` },
          el(
            'button',
            {
              type: 'button',
              class: `entity-row${selected ? ' is-selected' : ''}${primary ? ' is-primary' : ''}${hidden ? ' is-hidden' : ''}${locked ? ' is-locked' : ''}`,
              'data-entity-id': id,
              'aria-pressed': String(selected),
              title: `${name} (${id}) · ${entityTypeLabel(entity)}${tags.length > 0 ? ` · tags: ${tags.join(', ')}` : ''}`,
              onclick: (event) => selectEntity(id, { additive: event.shiftKey || event.ctrlKey || event.metaKey }),
            },
            el('span', { class: 'entity-type', dataset: { type }, text: entityTypeLabel(entity) }),
            el(
              'span',
              { class: 'entity-main' },
              el('span', { class: 'entity-name', text: name }),
              el('span', { class: 'entity-id', text: id }),
            ),
            tags.length > 0
              ? el(
                  'span',
                  { class: 'entity-tags' },
                  tags.slice(0, 2).map((tag) => el('span', { class: `mini-tag${tag === 'hero' ? ' hero' : ''}`, text: tag })),
                )
              : null,
          ),
          el(
            'button',
            {
              type: 'button',
              class: `entity-vis-btn${hidden ? ' is-hidden' : ''}`,
              id: `entity-vis-${id}`,
              'data-vis-entity': id,
              'aria-pressed': String(hidden),
              title: hidden ? `显示实体 ${id}（写回 hidden=false，可 undo）` : `在视口隐藏实体 ${id}（写回 hidden=true，可 undo）`,
              onclick: (event) => {
                event.stopPropagation();
                void toggleEntityVisibility(id, entity);
              },
            },
            hidden ? '○' : '◉',
          ),
          el(
            'button',
            {
              type: 'button',
              class: `entity-lock-btn${locked ? ' is-locked' : ''}`,
              id: `entity-lock-${id}`,
              'data-lock-entity': id,
              'aria-pressed': String(locked),
              title: locked
                ? `解锁实体 ${id}（本机持久化；允许变换与删除）`
                : `锁定实体 ${id}（本机持久化，按场景/项目；阻止变换与删除；不写入场景/undo）`,
              onclick: (event) => {
                event.stopPropagation();
                toggleEntityLock(id);
              },
            },
            locked ? '🔒' : '🔓',
          ),
        );
      }),
    );
  }

  function buildEntityEditor(id) {
    const scene = sceneData();
    const entity = scene?.entities?.[id];
    if (!entity) {
      return el('div', { class: 'prop-editor' }, el('p', { class: 'scene-empty', text: '选择一个实体以编辑属性。' }));
    }
    const type = entityType(entity);
    const transform = isPlainObject(entity.transform) ? entity.transform : {};
    const canDeleteActiveCamera = scene.settings?.active_camera === id;

    const parts = [];
    parts.push(
      el(
        'div',
        { class: 'prop-head' },
        el(
          'div',
          { class: 'prop-head-main' },
          el('span', { class: 'entity-type', dataset: { type }, text: entityTypeLabel(entity) }),
          el('span', { class: 'prop-id', text: id }),
        ),
        el(
          'div',
          { class: 'prop-actions' },
          el('button', {
            type: 'button',
            class: 'btn btn-xs btn-ghost scene-action-btn',
            id: 'entity-copy-btn',
            title: '复制该实体（spawn 新 id；保留组件与材质，移除 hero 标签、相机不激活）',
            onclick: () => duplicateEntity(id),
          }, '复制'),
          el('button', {
            type: 'button',
            class: 'btn btn-xs btn-danger-ghost scene-action-btn',
            id: 'entity-delete-btn',
            title: '删除该实体（若为活动相机则同时清理 active_camera）',
            onclick: (event) => requestDeleteEntity(id, event.currentTarget),
          }, '删除'),
        ),
      ),
    );

    parts.push(
      el(
        'div',
        { class: 'field-row' },
        el('span', { class: 'field-label', text: '名称' }),
        inputNode(
          {
            type: 'text',
            name: 'entity-name',
            maxlength: '80',
            placeholder: '显示名称',
            autocomplete: 'off',
            spellcheck: 'false',
            'aria-label': '实体名称',
          },
          entity.name ?? '',
        ),
      ),
    );

    parts.push(
      el(
        'div',
        { class: 'prop-section' },
        el('span', { class: 'prop-section-title', text: 'TRANSFORM' }),
        vecField('平移 xyz', 'translation', transform.translation ?? [0, 0, 0], { step: '0.01' }),
        vecField('旋转 deg', 'rotation', transform.rotation_euler_deg ?? [0, 0, 0], { step: '1' }),
        vecField('缩放 xyz', 'scale', transform.scale ?? [1, 1, 1], { step: '0.01' }),
      ),
    );

    if (isPlainObject(entity.light)) {
      const light = entity.light;
      parts.push(
        el(
          'div',
          { class: 'prop-section' },
          el('span', { class: 'prop-section-title', text: `LIGHT · ${light.type === 'point' ? 'POINT' : 'DIRECTIONAL'}` }),
          vecField('颜色 rgb', 'light-color', light.color ?? [1, 1, 1], { step: '0.01', min: '0' }),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: '强度' }),
            inputNode({ type: 'number', step: 'any', min: '0', name: 'light-intensity', 'aria-label': '灯光强度' }, light.intensity ?? 1),
          ),
        ),
      );
    }

    if (isPlainObject(entity.mesh)) {
      const mesh = entity.mesh;
      const primitives = PRIMITIVES.includes(mesh.primitive) ? PRIMITIVES : [...PRIMITIVES, mesh.primitive];
      const materialIds = Object.keys(scene.materials ?? {}).sort();
      const materialOptions = materialIds.map((name) => ({ value: name, label: name }));
      if (!materialIds.includes(mesh.material)) {
        materialOptions.unshift({ value: mesh.material, label: `${mesh.material}（缺失材质）` });
      }
      parts.push(
        el(
          'div',
          { class: 'prop-section' },
          el('span', { class: 'prop-section-title', text: 'MESH' }),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'primitive' }),
            selectNode(
              { name: 'mesh-primitive', 'aria-label': 'mesh primitive' },
              primitives.map((value) => ({ value, label: value })),
              mesh.primitive,
            ),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'material' }),
            selectNode({ name: 'mesh-material', 'aria-label': 'mesh material' }, materialOptions, mesh.material),
          ),
        ),
      );
    }

    if (isPlainObject(entity.camera)) {
      const cam = entity.camera;
      const activeBox = el('input', { type: 'checkbox', name: 'camera-active', id: 'camera-active' });
      activeBox.checked = scene.settings?.active_camera === id;
      parts.push(
        el(
          'div',
          { class: 'prop-section' },
          el('span', { class: 'prop-section-title', text: 'CAMERA' }),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'fov deg' }),
            inputNode({ type: 'number', step: '1', min: '1', max: '179', name: 'camera-fov', 'aria-label': '相机 fov' }, cam.fov_deg ?? 50),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'near' }),
            inputNode({ type: 'number', step: '0.01', min: '0.001', name: 'camera-near', 'aria-label': '相机 near' }, cam.near ?? 0.1),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'far' }),
            inputNode({ type: 'number', step: '1', min: '1', name: 'camera-far', 'aria-label': '相机 far' }, cam.far ?? 200),
          ),
          el('label', { class: 'field-inline' }, activeBox, el('span', { text: '激活为当前相机（settings.active_camera）' })),
          el('p', { class: 'field-note', text: '相机的“激活”通过 settings.active_camera 表达；关掉时会切到另一台相机或回退为自动。' }),
        ),
      );
    }

    // P2-2 model assets: an optional glTF/GLB reference, editable as a
    // whole-object set (or null to remove). Kept separate from the primitive
    // `mesh` block; an entity can use either or both.
    const model = isPlainObject(entity.model) ? entity.model : null;
    const modelMaterialIds = Object.keys(scene.materials ?? {}).sort();
    const modelMaterialOptions = [
      { value: '', label: 'glTF 内置材质（不覆盖）' },
      ...modelMaterialIds.map((name) => ({ value: name, label: name })),
    ];
    if (model?.material && !modelMaterialIds.includes(model.material)) {
      modelMaterialOptions.push({ value: model.material, label: `${model.material}（缺失材质）` });
    }
    const modelCastShadowBox = el('input', { type: 'checkbox', name: 'model-cast-shadow', id: 'model-cast-shadow' });
    modelCastShadowBox.checked = !model || model.cast_shadow !== false;
    parts.push(
      el(
        'div',
        { class: 'prop-section', id: 'entity-model-section' },
        el('span', { class: 'prop-section-title', text: 'MODEL · glTF / GLB' }),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'path' }),
          inputNode(
            {
              type: 'text',
              name: 'model-path',
              id: 'model-path',
              placeholder: 'assets/models/nx/model.glb',
              autocomplete: 'off',
              spellcheck: 'false',
              'aria-label': 'glTF/GLB 模型路径',
            },
            model?.path ?? '',
          ),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'material' }),
          selectNode(
            { name: 'model-material', id: 'model-material', 'aria-label': '模型材质覆盖' },
            modelMaterialOptions,
            model?.material ?? '',
          ),
        ),
        el('label', { class: 'field-inline' }, modelCastShadowBox, el('span', { text: '投射阴影（cast_shadow）' })),
        el('p', {
          class: 'field-note',
          text: 'assets/ 下的相对 .glb/.gltf 路径（如 assets/models/nx/twin_pump_station.glb）；空路径 = 无模型。应用时整体 set entities.<id>.model；material 留空用 glTF 内置 PBR 系数，选中则覆盖所有 primitive。glTF 贴图/骨骼/动画暂不支持。',
        }),
      ),
    );

    // P2-1 per-entity motion: whole-object set on entities.<id>.motion (or null).
    const motion = isPlainObject(entity.motion) ? entity.motion : null;
    const motionOrbit = isPlainObject(motion?.orbit) ? motion.orbit : null;
    const motionBox = el('input', { type: 'checkbox', name: 'motion-enabled', id: 'motion-enabled' });
    motionBox.checked = Boolean(motion);
    const orbitBox = el('input', { type: 'checkbox', name: 'motion-orbit-enabled', id: 'motion-orbit-enabled' });
    orbitBox.checked = Boolean(motionOrbit);
    parts.push(
      el(
        'div',
        { class: 'prop-section' },
        el('span', { class: 'prop-section-title', text: 'MOTION' }),
        el('label', { class: 'field-inline' }, motionBox, el('span', { text: '启用 motion（spin / orbit）' })),
        vecField(
          'spin deg/s',
          'motion-spin',
          Array.isArray(motion?.spin_deg_per_s) ? motion.spin_deg_per_s : [0, 0, 0],
          { step: '1' },
        ),
        el('label', { class: 'field-inline' }, orbitBox, el('span', { text: 'orbit 环绕（世界 XZ 平面）' })),
        vecField(
          'center xyz',
          'motion-orbit-center',
          Array.isArray(motionOrbit?.center) ? motionOrbit.center : [0, 0, 0],
          { step: '0.1' },
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'orbit speed' }),
          inputNode(
            { type: 'number', step: '1', name: 'motion-orbit-speed', 'aria-label': 'orbit 角速度 deg/s' },
            motionOrbit?.speed_deg_per_s ?? 30,
          ),
        ),
        el('p', {
          class: 'field-note',
          text: 'spin 为每秒旋转角度（叠加到 rotation，±3600 deg/s）；orbit 绕 center 的 Y 轴旋转 XZ 位置（默认 30 deg/s，±3600）。应用时整体 set entities.<id>.motion；取消「启用 motion」会以 null 移除。修改后点「应用更改」，再播放 / 单步按新场景烘焙。',
        }),
      ),
    );

    // P2-2 per-entity property animation: whole-object set on
    // entities.<id>.animator (or null to remove). Missing animator fields take
    // Animator defaults: speed 1.0, loop true.
    const animations = isPlainObject(scene.animations) ? scene.animations : {};
    const animationIds = Object.keys(animations).sort();
    const animator = isPlainObject(entity.animator) ? entity.animator : null;
    const animatorClipOptions = [
      { value: '', label: 'None（无动画）' },
      ...animationIds.map((clipId) => {
        const clip = isPlainObject(animations[clipId]) ? animations[clipId] : {};
        const duration = finiteNumber(clip.duration_s) ? `${clip.duration_s}s` : '?s';
        const tracks = Array.isArray(clip.tracks) ? clip.tracks.length : 0;
        return { value: clipId, label: `${clipId} · ${duration} · ${tracks} tracks` };
      }),
    ];
    if (animator?.clip && !animationIds.includes(animator.clip)) {
      animatorClipOptions.push({ value: animator.clip, label: `${animator.clip}（缺失 clip）` });
    }
    const animatorLoopBox = el('input', { type: 'checkbox', name: 'animator-loop', id: 'animator-loop' });
    animatorLoopBox.checked = animator ? animator.loop !== false : true;
    parts.push(
      el(
        'div',
        { class: 'prop-section', id: 'entity-animator-section' },
        el('span', { class: 'prop-section-title', text: 'ANIMATION' }),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'clip' }),
          selectNode(
            { id: 'animator-clip', name: 'animator-clip', 'aria-label': '动画片段 clip' },
            animatorClipOptions,
            animator?.clip ?? '',
          ),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'speed' }),
          inputNode(
            {
              type: 'number',
              step: '0.01',
              min: '0.01',
              max: '20',
              name: 'animator-speed',
              id: 'animator-speed',
              'aria-label': '动画播放速度 0.01..20',
            },
            animator?.speed ?? 1,
          ),
        ),
        el('label', { class: 'field-inline' }, animatorLoopBox, el('span', { text: '循环播放（animator.loop）' })),
        el('p', {
          class: 'field-note',
          text:
            animationIds.length === 0
              ? '场景中还没有动画片段（animations）。可在 JSON / LLM 中用 set animations = {...} 添加 clip、tracks 与 keys；这里可绑定或移除已有 clip。'
              : `选择 clip 即启用 animator；speed 0.01..20，loop 默认 true。应用时整体 set entities.${id}.animator = {clip,speed,loop}；None → null。静态渲染仍用 authored transform，播放 / 单步 / scrub 时预览采样动画。`,
        }),
      ),
    );

    if (type === 'empty') {
      parts.push(
        el('p', {
          class: 'field-note',
          text: '该实体没有 mesh / light / camera 组件，仍可编辑名称、transform、model、motion 与 animator。',
        }),
      );
    }

    parts.push(el('p', { class: 'prop-error', id: 'entity-form-error', hidden: true }));
    parts.push(
      el(
        'div',
        { class: 'prop-footer' },
        el('button', {
          type: 'button',
          class: 'btn btn-primary',
          id: 'entity-apply-btn',
          title: '把修改组装为 ops 并通过 POST /api/apply 提交（expected_revision + expected_generation）',
          onclick: () => applyEntityEdit(id),
        }, '应用更改'),
        el('button', { type: 'button', class: 'btn', id: 'entity-reset-btn', title: '还原为服务端当前值', onclick: () => resetSceneForm() }, '重置'),
        canDeleteActiveCamera ? el('span', { class: 'field-note', text: '活动相机：删除时会自动清理 active_camera' }) : null,
      ),
    );

    return el('div', { class: 'prop-editor', id: 'entity-editor', 'data-entity-id': id }, parts);
  }

  function buildSceneEntitiesTab() {
    const scene = sceneData();
    const entityCount = Object.keys(scene?.entities ?? {}).length;
    const selectedCount = selectedEntityIds().length;
    const searchInput = inputNode(
      {
        type: 'search',
        id: 'entity-search',
        placeholder: '搜索 name / id / 标签',
        autocomplete: 'off',
        spellcheck: 'false',
        'aria-label': '搜索实体（name / id / 标签）',
      },
      state.sceneFilter.query,
    );
    const typeSelect = selectNode(
      { id: 'entity-type-filter', 'aria-label': '按类型筛选实体' },
      [
        { value: 'all', label: '全部类型' },
        { value: 'mesh', label: '网格 mesh' },
        { value: 'light', label: '灯光 light' },
        { value: 'camera', label: '相机 camera' },
      ],
      state.sceneFilter.type,
    );
    const addButtons = [
      ['cube', '+ 立方体', '添加立方体（mesh: cube）'],
      ['sphere', '+ 球', '添加球体（mesh: sphere）'],
      ['plane', '+ 平面', '添加平面（mesh: plane）'],
      ['cylinder', '+ 圆柱', '添加圆柱（mesh: cylinder）'],
      ['cone', '+ 圆锥', '添加圆锥（mesh: cone）'],
      ['torus', '+ 圆环', '添加圆环（mesh: torus）'],
      ['capsule', '+ 胶囊', '添加胶囊（mesh: capsule）'],
      ['directional', '+ 方向光', '添加方向光（directional light）'],
      ['point', '+ 点光', '添加点光（point light）'],
      ['camera', '+ 相机', '添加相机（并设为 active_camera）'],
    ].map(([kind, label, title]) =>
      el(
        'button',
        {
          type: 'button',
          class: 'add-btn scene-action-btn',
          'data-add-kind': kind,
          title: `${title} — spawn 标准 op`,
          onclick: () => addEntity(kind),
        },
        label,
      ),
    );
    return el(
      'div',
      { class: 'scene-tab-panel', id: 'scene-tab-entities' },
      el(
        'div',
        { class: 'outliner-strip' },
        el('span', { class: 'panel-strip-title', text: 'OUTLINER' }),
        el('span', { class: 'panel-strip-meta mono', text: `${entityCount} entities` }),
      ),
      el('div', { class: 'scene-toolbar' }, searchInput, typeSelect),
      el('div', { class: 'add-grid' }, addButtons),
      el('div', { class: 'outliner-list', id: 'entity-list-container' }, buildEntityRows()),
      el(
        'div',
        { class: 'details-strip' },
        el('span', { class: 'panel-strip-title', text: 'DETAILS' }),
        el('span', {
          class: 'panel-strip-meta mono',
          text: selectedCount > 1 ? `${selectedCount} selected · ${state.sceneSelection.entityId}` : (state.sceneSelection.entityId || 'no selection'),
        }),
      ),
      buildEntityEditor(state.sceneSelection.entityId),
    );
  }

  function buildMaterialEditor(name) {
    const scene = sceneData();
    const material = scene?.materials?.[name];
    if (!material) {
      return el('div', { class: 'prop-editor' }, el('p', { class: 'scene-empty', text: '选择或新建一个材质以编辑属性。' }));
    }
    const color = Array.isArray(material.base_color) ? material.base_color : [1, 1, 1, 1];
    const emissive = Array.isArray(material.emissive) ? material.emissive : [0, 0, 0];
    const used = Object.values(scene.entities ?? {}).filter((entity) => entity?.mesh?.material === name).length;
    const pattern = isPlainObject(material.pattern) ? material.pattern : null;
    const patternBox = el('input', { type: 'checkbox', name: 'mat-pattern-enabled', id: 'mat-pattern-enabled' });
    patternBox.checked = Boolean(pattern);
    const patternKindNode = selectNode(
      { name: 'mat-pattern-kind', 'aria-label': 'pattern kind' },
      [
        { value: 'checker', label: 'checker（棋盘）' },
        { value: 'stripes', label: 'stripes（条纹）' },
        { value: 'grid', label: 'grid（网格）' },
        { value: 'dots', label: 'dots（圆点）' },
      ],
      pattern?.kind ?? 'checker',
    );
    const unlitBox = el('input', { type: 'checkbox', name: 'mat-unlit', id: 'mat-unlit' });
    unlitBox.checked = material.unlit === true;
    return el(
      'div',
      { class: 'prop-editor', id: 'material-editor', 'data-material-id': name },
      el(
        'div',
        { class: 'prop-head' },
        el(
          'div',
          { class: 'prop-head-main' },
          el('span', { class: 'mat-swatch', style: materialSwatchStyle(material) }),
          el('span', { class: 'prop-id', text: name }),
        ),
        el('span', { class: 'field-note', text: `${used} 个实体引用` }),
      ),
      el(
        'div',
        { class: 'prop-section' },
        el('span', { class: 'prop-section-title', text: 'MATERIAL' }),
        vecField('base RGBA', 'mat-base', color, { step: '0.01', min: '0', max: '1', labels: ['R', 'G', 'B', 'A'] }),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'metallic' }),
          inputNode({ type: 'number', step: '0.01', min: '0', max: '1', name: 'mat-metallic', 'aria-label': '材质 metallic' }, material.metallic ?? 0),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'roughness' }),
          inputNode({ type: 'number', step: '0.01', min: '0.01', max: '1', name: 'mat-roughness', 'aria-label': '材质 roughness' }, material.roughness ?? 0.5),
        ),
        vecField('emissive', 'mat-emissive', emissive, { step: '0.01', min: '0' }),
      ),
      el(
        'div',
        { class: 'prop-section', id: 'material-pattern-section' },
        el('span', { class: 'prop-section-title', text: 'PATTERN / UNLIT' }),
        el('label', { class: 'field-inline' }, patternBox, el('span', { text: '启用 pattern（程序化纹理 checker / stripes / grid / dots）' })),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'kind' }),
          patternKindNode,
        ),
        vecField(
          'color_a RGBA',
          'mat-pattern-color-a',
          Array.isArray(pattern?.color_a) ? pattern.color_a : [0.92, 0.9, 0.82, 1],
          { step: '0.01', min: '0', max: '1', labels: ['R', 'G', 'B', 'A'] },
        ),
        vecField(
          'color_b RGBA',
          'mat-pattern-color-b',
          Array.isArray(pattern?.color_b) ? pattern.color_b : [0.08, 0.09, 0.12, 1],
          { step: '0.01', min: '0', max: '1', labels: ['R', 'G', 'B', 'A'] },
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'scale' }),
          inputNode({ type: 'number', step: '1', min: '2', max: '64', name: 'mat-pattern-scale', 'aria-label': 'pattern scale 2..64' }, pattern?.scale ?? 8),
        ),
        el('label', { class: 'field-inline' }, unlitBox, el('span', { text: 'unlit（不受光照；霓虹 / 平涂图形质感）' })),
        el('p', {
          class: 'field-note',
          text: 'pattern：color_a/b 为 RGBA 0–1；scale 2..64（UV 每轴单元数）；纹理与 base_color 相乘（精确 pattern 色请把 base_color 设为 [1,1,1,1]）。应用时整体 set materials.<id>.pattern 对象 / null 移除；unlit 用 set materials.<id>.unlit；base_color 等仍用 set_material。修改任一 pattern 字段会自动勾选「启用 pattern」。',
        }),
      ),
      el(
        'div',
        { class: 'prop-section', id: 'material-textures-section' },
        el('span', { class: 'prop-section-title', text: 'IMAGE TEXTURES · PBR' }),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'baseColor' }),
          inputNode({ type: 'text', name: 'mat-base-color-texture', id: 'material-base-color-texture', placeholder: 'assets/textures/...png', autocomplete: 'off', spellcheck: 'false', 'aria-label': '材质 base_color_texture 路径' }, material.base_color_texture ?? ''),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'metal/rough' }),
          inputNode({ type: 'text', name: 'mat-metallic-roughness-texture', id: 'material-metallic-roughness-texture', placeholder: 'assets/textures/...png', autocomplete: 'off', spellcheck: 'false', 'aria-label': '材质 metallic_roughness_texture 路径' }, material.metallic_roughness_texture ?? ''),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'normal' }),
          inputNode({ type: 'text', name: 'mat-normal-texture', id: 'material-normal-texture', placeholder: 'assets/textures/...png', autocomplete: 'off', spellcheck: 'false', 'aria-label': '材质 normal_texture 路径' }, material.normal_texture ?? ''),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'occlusion' }),
          inputNode({ type: 'text', name: 'mat-occlusion-texture', id: 'material-occlusion-texture', placeholder: 'assets/textures/...png', autocomplete: 'off', spellcheck: 'false', 'aria-label': '材质 occlusion_texture 路径' }, material.occlusion_texture ?? ''),
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'emissive' }),
          inputNode({ type: 'text', name: 'mat-emissive-texture', id: 'material-emissive-texture', placeholder: 'assets/textures/...png', autocomplete: 'off', spellcheck: 'false', 'aria-label': '材质 emissive_texture 路径' }, material.emissive_texture ?? ''),
        ),
        el('p', {
          class: 'field-note',
          text: '图片贴图（可选）：assets/ 下 .png/.jpg/.jpeg，≤240 字节；留空 = 清除（set null）。baseColor / emissive 为 sRGB，metallic-roughness / normal / occlusion 为 linear。base_color_texture 与 pattern 互斥（服务端 E008，先取消勾选 pattern 或清空贴图）。emissive_texture 与 emissive 相乘（emissive 为 0 时不发光）；缺文件会在渲染前报错。',
        }),
      ),
      el('p', { class: 'field-note', text: 'base_color 分量 0–1；metallic ∈ [0,1]；roughness ∈ (0,1]；emissive ≥ 0。修改会通过 set_material 影响所有引用该材质的实体。' }),
      el('p', { class: 'prop-error', id: 'material-form-error', hidden: true }),
      el(
        'div',
        { class: 'prop-footer' },
        el('button', {
          type: 'button',
          class: 'btn btn-primary',
          id: 'material-apply-btn',
          title: '把修改组装为 set_material 并通过 POST /api/apply 提交',
          onclick: () => applyMaterialEdit(name),
        }, '应用更改'),
        el('button', { type: 'button', class: 'btn', id: 'material-reset-btn', title: '还原为服务端当前值', onclick: () => resetSceneForm() }, '重置'),
      ),
    );
  }

  function buildSceneMaterialsTab() {
    const scene = sceneData();
    const names = Object.keys(scene.materials ?? {}).sort();
    const rows =
      names.length > 0
        ? el(
            'ul',
            { class: 'material-list', id: 'material-list' },
            names.map((name) => {
              const material = scene.materials[name] ?? {};
              const used = Object.values(scene.entities ?? {}).filter((entity) => entity?.mesh?.material === name).length;
              const tags = [];
              if (isPlainObject(material.pattern)) tags.push(`pattern:${material.pattern.kind ?? '?'}`);
              if (material.unlit === true) tags.push('unlit');
              if (typeof material.base_color_texture === 'string') tags.push('tex:base');
              if (typeof material.emissive_texture === 'string') tags.push('tex:emissive');
              if (typeof material.normal_texture === 'string') tags.push('tex:normal');
              return el(
                'li',
                {},
                el(
                  'button',
                  {
                    type: 'button',
                    class: `material-row${state.sceneSelection.materialId === name ? ' is-selected' : ''}`,
                    'data-material-id': name,
                    'aria-pressed': String(state.sceneSelection.materialId === name),
                    title: `${name} · ${used} 个实体引用`,
                    onclick: () => selectMaterial(name),
                  },
                  el('span', {
                    class: 'mat-swatch',
                    style: materialSwatchStyle(material),
                  }),
                  el(
                    'span',
                    { class: 'entity-main' },
                    el('span', { class: 'entity-name', text: name }),
                    el('span', { class: 'entity-id', text: `${used} 个实体引用${tags.length > 0 ? ` · ${tags.join(' · ')}` : ''}` }),
                  ),
                ),
              );
            }),
          )
        : el('p', { class: 'scene-empty', text: '当前场景没有材质。可在下面新建一个。' });

    const newRow = el(
      'div',
      { class: 'scene-toolbar' },
      inputNode(
        {
          type: 'text',
          id: 'new-material-name',
          placeholder: '新材质 id（可选）',
          maxlength: '64',
          autocomplete: 'off',
          spellcheck: 'false',
          'aria-label': '新材质 id',
        },
        '',
      ),
      el(
        'button',
        {
          type: 'button',
          class: 'btn btn-xs btn-primary scene-action-btn',
          id: 'material-create-btn',
          title: '通过 set 整个 materials 映射新建材质',
          onclick: () => createMaterial(),
        },
        '＋ 新建',
      ),
    );

    const newPatternKind = selectNode(
      { id: 'new-material-pattern-kind', name: 'new-material-pattern-kind', 'aria-label': '新材质 pattern kind' },
      [
        { value: 'none', label: '无 pattern' },
        { value: 'checker', label: 'checker（棋盘）' },
        { value: 'stripes', label: 'stripes（条纹）' },
        { value: 'grid', label: 'grid（网格）' },
        { value: 'dots', label: 'dots（圆点）' },
      ],
      'none',
    );
    const newUnlitBox = el('input', { type: 'checkbox', id: 'new-material-unlit', name: 'new-material-unlit' });
    newUnlitBox.checked = false;
    const newMaterialForm = el(
      'div',
      { id: 'new-material-form' },
      newRow,
      el(
        'div',
        { class: 'prop-section', id: 'new-material-options' },
        el('span', { class: 'prop-section-title', text: 'NEW MATERIAL · PATTERN / UNLIT（可选）' }),
        el('div', { class: 'field-row' }, el('span', { class: 'field-label', text: 'pattern' }), newPatternKind),
        vecField(
          'color_a RGBA',
          'new-mat-pattern-color-a',
          [0.92, 0.9, 0.82, 1],
          { step: '0.01', min: '0', max: '1', labels: ['R', 'G', 'B', 'A'] },
        ),
        vecField(
          'color_b RGBA',
          'new-mat-pattern-color-b',
          [0.08, 0.09, 0.12, 1],
          { step: '0.01', min: '0', max: '1', labels: ['R', 'G', 'B', 'A'] },
        ),
        el(
          'div',
          { class: 'field-row' },
          el('span', { class: 'field-label', text: 'scale' }),
          inputNode({ type: 'number', step: '1', min: '2', max: '64', name: 'new-mat-pattern-scale', 'aria-label': '新材质 pattern scale 2..64' }, 8),
        ),
        el('label', { class: 'field-inline' }, newUnlitBox, el('span', { text: 'unlit（新建材质即不受光照）' })),
        el('p', {
          class: 'field-note',
          text: '选择 pattern kind 后新建材质会带 pattern 对象（默认颜色；scale 2..64）；也可勾选 unlit。整块材质仍通过 set 整个 materials 映射创建。',
        }),
      ),
      el('p', { class: 'prop-error', id: 'new-material-error', hidden: true }),
    );

    return el(
      'div',
      { class: 'scene-tab-panel', id: 'scene-tab-materials' },
      rows,
      newMaterialForm,
      buildMaterialEditor(state.sceneSelection.materialId),
      el('p', { class: 'field-note', text: '新建材质使用 set 整个 materials 映射（可带 pattern / unlit）；已有材质编辑：基础字段 set_material，pattern / unlit 用整体 set materials.<id>.pattern / .unlit。' }),
    );
  }

  function buildSceneSettingsTab() {
    const scene = sceneData();
    const settings = isPlainObject(scene.settings) ? scene.settings : {};
    const cameraIds = Object.keys(scene.entities ?? {})
      .filter((id) => isPlainObject(scene.entities[id]?.camera))
      .sort();
    const active = settings.active_camera ?? '';
    const cameraOptions = [
      { value: '', label: '自动（无显式 active_camera）' },
      ...cameraIds.map((id) => ({ value: id, label: `${scene.entities[id]?.name ?? id} (${id})` })),
    ];
    const isMock = state.server?.server?.mode === 'mock';
    const baseRuntime = isPlainObject(scene.runtime) ? scene.runtime : null;
    const motionCount = Object.values(scene.entities ?? {}).filter((entity) => isPlainObject(entity?.motion)).length;
    const animatorCount = Object.values(scene.entities ?? {}).filter((entity) => isPlainObject(entity?.animator)).length;
    const animationCount = Object.keys(scene.animations ?? {}).length;
    const telemetryCount = Object.keys(scene.telemetry ?? {}).length;
    const bindingCount = Object.keys(scene.bindings ?? {}).length;
    const bloomBox = el('input', { type: 'checkbox', name: 'settings-bloom', id: 'settings-bloom' });
    bloomBox.checked = settings.bloom === true;
    const cinematicBox = el('input', { type: 'checkbox', name: 'settings-cinematic', id: 'settings-cinematic' });
    cinematicBox.checked = settings.cinematic === true;
    const runtimeEnabledBox = el('input', {
      type: 'checkbox',
      name: 'settings-runtime-enabled',
      id: 'settings-runtime-enabled',
    });
    runtimeEnabledBox.checked = Boolean(baseRuntime);
    const runtimeLoopBox = el('input', {
      type: 'checkbox',
      name: 'settings-runtime-loop',
      id: 'settings-runtime-loop',
    });
    runtimeLoopBox.checked = baseRuntime ? baseRuntime.loop !== false : true;
    return el(
      'div',
      { class: 'scene-tab-panel', id: 'scene-tab-settings' },
      el(
        'div',
        { class: 'prop-editor', id: 'settings-editor', style: { borderTop: '0', paddingTop: '0' } },
        el(
          'div',
          { class: 'prop-section' },
          el('span', { class: 'prop-section-title', text: 'RENDER SETTINGS' }),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'width' }),
            inputNode({ type: 'number', step: '1', min: '1', max: '8192', name: 'settings-width', 'aria-label': '渲染宽度' }, settings.width ?? 640),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'height' }),
            inputNode({ type: 'number', step: '1', min: '1', max: '8192', name: 'settings-height', 'aria-label': '渲染高度' }, settings.height ?? 360),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'active cam' }),
            selectNode(
              { name: 'settings-active-camera', 'aria-label': '活动相机' },
              cameraOptions,
              active,
            ),
          ),
          el('label', { class: 'field-inline' }, bloomBox, el('span', { text: 'HDR + Bloom（自发光泛光；settings.bloom）' })),
          el('label', { class: 'field-inline' }, cinematicBox, el('span', { text: 'Cinematic（SSR + SSAO + IBL + 体积雾 + FXAA；settings.cinematic）' })),
        ),
        el(
          'div',
          { class: 'prop-section', id: 'runtime-section' },
          el('span', { class: 'prop-section-title', text: 'RUNTIME PREVIEW · 烘焙帧' }),
          el('label', { class: 'field-inline' }, runtimeEnabledBox, el('span', { text: '启用 runtime（fps / duration / loop）' })),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'fps' }),
            inputNode(
              { type: 'number', step: '1', min: '1', max: '12', name: 'settings-runtime-fps', 'aria-label': '运行时预览 fps 1..12' },
              baseRuntime?.fps ?? 8,
            ),
          ),
          el(
            'div',
            { class: 'field-row' },
            el('span', { class: 'field-label', text: 'duration s' }),
            inputNode(
              { type: 'number', step: '0.1', min: '1', max: '4', name: 'settings-runtime-duration', 'aria-label': '运行时预览 duration_s 1..4' },
              baseRuntime?.duration_s ?? 2,
            ),
          ),
          el('label', { class: 'field-inline' }, runtimeLoopBox, el('span', { text: '循环播放（loop）' })),
          el('p', {
            class: 'field-note',
            text: `runtime 块以整体对象 set runtime 提交 / 取消勾选以 null 移除；fps 1..12，duration_s 1..4；帧数 = ceil(duration_s × fps)（至少 2）。当前场景 motion 实体：${motionCount} 个；animator 实体：${animatorCount} 个；动画片段：${animationCount} 个；遥测通道：${telemetryCount} 个；材质绑定：${bindingCount} 条（telemetry / bindings 由 JSON 或 LLM 的 set 编辑，播放 / scrub 时按帧采样）；${baseRuntime ? 'runtime 已启用' : 'runtime 未设置（无 runtime 但有 motion / animator / telemetry 时按默认 8 fps / 2 s / loop）'}。${isMock ? 'Node mock 无运行时渲染器：/api/runtime available=false，preview 422；请用真实后端 + demos/scenes/orbit-showcase.json 或 animation-showcase.json 播放。' : '应用后需重新播放 / 单步 / scrub 以烘焙新预览（场景变更后旧帧失效）。'}`,
          }),
        ),
        el('p', {
          class: 'field-note',
          text: isMock
            ? 'mock：宽高（1..8192）会通过 set settings.width/height 更新场景，但不会重渲染演示图；真实后端会按新分辨率重新渲染并生成 diff。'
            : '真实后端：修改 width/height 会以新分辨率重渲染 before/after（同尺寸后计算 diff）；提交前渲染失败不会改变状态。',
        }),
        el('p', { class: 'prop-error', id: 'settings-form-error', hidden: true }),
        el(
          'div',
          { class: 'prop-footer' },
          el('button', {
            type: 'button',
            class: 'btn btn-primary',
            id: 'settings-apply-btn',
            title: '通过 set settings.* 提交（expected_revision + expected_generation）',
            onclick: () => applySettingsEdit(),
          }, '应用设置'),
          el('button', { type: 'button', class: 'btn', id: 'settings-reset-btn', title: '还原为服务端当前值', onclick: () => resetSceneForm() }, '重置'),
        ),
      ),
      el('p', { class: 'field-note', text: 'active_camera 指向带 camera 组件的实体；设为“自动”时使用场景中 active 标记的相机（无显式指定）。' }),
    );
  }

  // ── P2-4 asset browser (read-only /api/assets + /api/asset-file) ──────────

  async function refreshAssetsQuiet(force = false) {
    if (state.assetsBusy) return false;
    if (!force && state.assetsAux === 'ready' && state.assetsData) return true;
    state.assetsBusy = true;
    state.lastAssetsError = null;
    if (state.sceneTab === 'assets') renderScenePanel(true);
    try {
      const payload = await api('GET', '/api/assets');
      if (!isPlainObject(payload) || !Array.isArray(payload.assets)) {
        throw new ApiError('/api/assets 响应缺少 assets 数组', {
          status: 200,
          code: 'E_BAD_RESPONSE',
          hint: '需要运行包含资产浏览器端点的 nx-studio-server。',
        });
      }
      state.assetsData = payload;
      state.assetsAux = 'ready';
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status === 0) state.connected = false;
      state.assetsData = null;
      state.assetsAux = 'unavailable';
      state.lastAssetsError =
        error instanceof ApiError
          ? { message: error.message, code: error.code, hint: error.hint }
          : { message: String(error?.message || error), code: 'E_ASSETS', hint: '' };
      return false;
    } finally {
      state.assetsBusy = false;
      if (state.sceneTab === 'assets') renderScenePanel(true);
    }
  }

  function formatBytes(bytes) {
    if (!Number.isFinite(bytes)) return '? B';
    if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
    if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${bytes} B`;
  }

  function buildSceneAssetsTab() {
    const data = state.assetsData;
    if (state.assetsAux === 'unavailable' || (!data && state.lastAssetsError)) {
      const error = state.lastAssetsError || { message: '资产列表不可用', hint: '' };
      return el(
        'div',
        { class: 'scene-tab-panel', id: 'scene-tab-assets' },
        el('p', { class: 'scene-hint warn', text: `资产浏览器不可用：${error.message}` }),
        error.hint ? el('p', { class: 'field-note', text: error.hint }) : null,
        el(
          'button',
          { type: 'button', class: 'btn btn-sm', onclick: () => refreshAssetsQuiet(true) },
          state.assetsBusy ? '正在读取…' : '重试 GET /api/assets',
        ),
      );
    }
    if (!data) {
      return el(
        'div',
        { class: 'scene-tab-panel', id: 'scene-tab-assets' },
        el('p', { class: 'scene-hint', text: '正在读取 /api/assets…' }),
      );
    }
    const counts = data.counts ?? {};
    const assets = Array.isArray(data.assets) ? data.assets : [];
    const scene = sceneData();
    const entityId = state.sceneSelection.entityId;
    const materialId = state.sceneSelection.materialId;
    const listNode = el('div', { class: 'asset-list', id: 'asset-list' });
    const countNode = el('p', { class: 'field-note', id: 'asset-count' });

    const applyFilters = () => {
      const query = state.assetsFilter.query.trim().toLowerCase();
      const kind = state.assetsFilter.kind;
      const filtered = assets.filter((asset) => {
        if (kind !== 'all' && asset.kind !== kind) return false;
        if (state.assetsFilter.nxOnly && !asset.is_nx) return false;
        if (query && !String(asset.path || '').toLowerCase().includes(query)) return false;
        return true;
      });
      countNode.textContent = `${filtered.length} / ${assets.length} 个资产 · 模型 ${counts.models ?? 0} · 贴图 ${counts.textures ?? 0} · 只读索引，写入场景仍走 apply 事务`;
      listNode.replaceChildren();
      if (filtered.length === 0) {
        listNode.append(el('p', { class: 'scene-empty', text: '没有匹配的资产；清空搜索或取消“仅 NX 资产”。' }));
        return;
      }
      const shown = filtered.slice(0, 120);
      for (const asset of shown) {
        const isTexture = asset.kind === 'texture';
        const thumb = isTexture
          ? el('img', {
              class: 'asset-thumb',
              src: `/api/asset-file?path=${encodeURIComponent(asset.path)}`,
              alt: asset.file_name || asset.path,
              loading: 'lazy',
              width: '112',
              height: '72',
            })
          : el('div', { class: 'asset-thumb asset-thumb-model' }, el('span', { text: 'GLB' }));
        const meta = [];
        if (asset.width && asset.height) meta.push(`${asset.width}×${asset.height}`);
        if (asset.kind === 'model' && Number.isFinite(asset.nodes)) meta.push(`${asset.nodes} nodes · ${asset.meshes} meshes`);
        meta.push(formatBytes(asset.bytes));
        const actions = el('div', { class: 'asset-actions' });
        if (isTexture) {
          const slotSelect = selectNode(
            { class: 'asset-slot', 'aria-label': `贴图槽（${asset.file_name}）` },
            [
              { value: 'base_color_texture', label: 'base_color' },
              { value: 'emissive_texture', label: 'emissive' },
              { value: 'normal_texture', label: 'normal' },
              { value: 'metallic_roughness_texture', label: 'metal/rough' },
              { value: 'occlusion_texture', label: 'occlusion' },
            ],
            state.assetsTextureSlot,
          );
          slotSelect.addEventListener('change', () => {
            state.assetsTextureSlot = slotSelect.value;
          });
          const applyTexture = el(
            'button',
            {
              type: 'button',
              class: 'btn btn-sm asset-apply-btn',
              disabled: !materialId || Boolean(state.busy) || Boolean(state.pending),
              title: materialId
                ? `把贴图写入 materials.${materialId}.${state.assetsTextureSlot}`
                : '先在“材质”页签选择一个材质',
              onclick: () => {
                if (!materialId) return;
                const slot = slotSelect.value;
                state.assetsTextureSlot = slot;
                void applySceneOps(
                  [{ op: 'set', path: `materials.${materialId}.${slot}`, value: asset.path }],
                  {
                    source: 'edit',
                    selectTab: 'assets',
                    selectMaterialId: materialId,
                    successMessage: `已把 ${asset.file_name} 应用到材质 ${materialId}.${slot}`,
                  },
                );
              },
            },
            `应用到 ${materialId || '（未选材质）'}`,
          );
          actions.append(slotSelect, applyTexture);
        } else {
          const applyModel = el(
            'button',
            {
              type: 'button',
              class: 'btn btn-sm asset-apply-btn',
              disabled: !entityId || Boolean(state.busy) || Boolean(state.pending),
              title: entityId ? `把模型写入 entities.${entityId}.model` : '先在“实体”页签选择一个实体',
              onclick: () => {
                if (!entityId) return;
                void applySceneOps(
                  [{ op: 'set', path: `entities.${entityId}.model`, value: { path: asset.path, cast_shadow: true } }],
                  {
                    source: 'edit',
                    selectTab: 'assets',
                    selectEntityId: entityId,
                    successMessage: `已把模型 ${asset.file_name} 应用到实体 ${entityId}`,
                  },
                );
              },
            },
            `设为 ${entityId || '（未选实体）'} 的模型`,
          );
          actions.append(applyModel);
        }
        actions.append(
          el(
            'button',
            {
              type: 'button',
              class: 'btn btn-sm btn-ghost asset-copy-btn',
              title: '复制场景引用路径',
              onclick: () => {
                if (navigator.clipboard?.writeText) {
                  void navigator.clipboard.writeText(asset.path);
                  appendSystem('info', `已复制资产路径：${asset.path}`);
                }
              },
            },
            '复制路径',
          ),
        );
        listNode.append(
          el(
            'div',
            { class: 'asset-card', 'data-asset-path': asset.path, 'data-asset-kind': asset.kind },
            thumb,
            el(
              'div',
              { class: 'asset-info' },
              el('div', { class: 'asset-name', text: asset.file_name || asset.path, title: asset.path }),
              el('div', { class: 'asset-path mono', text: asset.path, title: asset.path }),
              el('div', { class: 'asset-meta', text: meta.join(' · ') }),
              actions,
            ),
          ),
        );
      }
      if (filtered.length > shown.length) {
        listNode.append(el('p', { class: 'field-note', text: `仅显示前 ${shown.length} 个，请用搜索缩小范围。` }));
      }
    };

    const search = el('input', {
      type: 'search',
      class: 'asset-search',
      id: 'asset-search',
      placeholder: '搜索资产路径 / 文件名…',
      'aria-label': '搜索资产',
      value: state.assetsFilter.query,
    });
    search.addEventListener('input', () => {
      state.assetsFilter.query = search.value;
      applyFilters();
    });
    const kindSelect = selectNode(
      { name: 'asset-kind', id: 'asset-kind', 'aria-label': '资产种类' },
      [
        { value: 'all', label: '全部种类' },
        { value: 'model', label: '模型 GLB/glTF' },
        { value: 'texture', label: '贴图 PNG/JPEG' },
      ],
      state.assetsFilter.kind,
    );
    kindSelect.addEventListener('change', () => {
      state.assetsFilter.kind = kindSelect.value;
      applyFilters();
    });
    const nxBox = el('input', { type: 'checkbox', name: 'asset-nx-only', id: 'asset-nx-only' });
    nxBox.checked = state.assetsFilter.nxOnly;
    nxBox.addEventListener('change', () => {
      state.assetsFilter.nxOnly = nxBox.checked;
      applyFilters();
    });
    const refreshBtn = el(
      'button',
      {
        type: 'button',
        class: 'btn btn-sm',
        title: '重新读取 /api/assets',
        onclick: () => refreshAssetsQuiet(true),
      },
      state.assetsBusy ? '读取中…' : '刷新资产',
    );
    const tab = el(
      'div',
      { class: 'scene-tab-panel', id: 'scene-tab-assets' },
      el(
        'div',
        { class: 'asset-toolbar' },
        search,
        kindSelect,
        el('label', { class: 'field-inline asset-nx-toggle' }, nxBox, el('span', { text: '仅 NX 资产' })),
        refreshBtn,
      ),
      countNode,
      el('p', {
        class: 'field-note',
        text: '资产浏览器只读 listing；点击“应用”会以 set 操作走 Studio 的 revision/generation CAS（可撤销）。模型/贴图写入后自动渲染 After。',
      }),
      listNode,
    );
    applyFilters();
    return tab;
  }

  function renderScenePanel(force = false) {
    if (!els.sceneBody) return;
    if (state.sceneFormDirty && !force) {
      syncSceneControls();
      return;
    }
    for (const tab of els.sceneTabs) {
      const selected = tab.dataset.sceneTab === state.sceneTab;
      tab.setAttribute('aria-selected', String(selected));
      tab.tabIndex = selected ? 0 : -1;
    }
    const body = els.sceneBody;
    body.replaceChildren();

    if (!state.connected) {
      body.append(el('p', { class: 'scene-hint warn', text: '服务离线：无法读取 /api/scene。点击右上角「刷新」重连。' }));
      syncSceneControls();
      return;
    }
    if (!state.sceneInfo || state.aux.scene === 'pending') {
      body.append(el('p', { class: 'scene-hint', text: '正在读取 /api/scene…' }));
      syncSceneControls();
      return;
    }
    if (state.aux.scene !== 'ready') {
      body.append(
        el('p', {
          class: 'scene-hint warn',
          text: '当前后端未提供 /api/scene（v2 契约）：无法直接编辑场景 / 查看实体与材质。请使用 v2 后端（nx-studio-server）或 Node mock。',
        }),
      );
      body.append(el('p', { class: 'scene-hint', text: '提示输入与审核仍可用；直接编辑、历史检查点、模型切换需要 v2 端点。' }));
      syncSceneControls();
      return;
    }

    ensureSceneSelection();
    if (state.sceneTab === 'assets') body.append(buildSceneAssetsTab());
    else if (state.sceneTab === 'materials') body.append(buildSceneMaterialsTab());
    else if (state.sceneTab === 'settings') body.append(buildSceneSettingsTab());
    else body.append(buildSceneEntitiesTab());

    if (state.server?.server?.mode === 'mock') {
      body.append(
        el('p', {
          class: 'field-note',
          text: 'mock：编辑会更新场景 / 日志 / revision / generation，但渲染图仍是 nx_demo 演示对，不会重渲染；真实后端会按新场景重渲染 before / after / diff。',
        }),
      );
    }
    syncSceneControls();
  }

  function syncSceneControls() {
    if (!els.sceneBody) return;
    const locked = sceneLocked();
    let lockText = '';
    if (!state.connected || !state.server) lockText = '服务离线：启动 Studio 服务后刷新。';
    else if (state.pending) lockText = '有待审核变更：先接受或拒绝，再应用直接编辑。';
    else if (state.busy === 'prompt') lockText = `${currentModel().display_name || '模型'} 正在生成计划…`;
    else if (state.busy === 'runtime') lockText = '正在渲染运行时预览（POST /api/runtime/preview）…';
    else if (state.busy === 'edit') lockText = '正在提交场景编辑（POST /api/apply）…';
    else if (state.busy) lockText = `正在处理（${state.busy}）…`;
    else if (state.aux.scene !== 'ready' || !state.sceneInfo) lockText = '场景数据不可用：直接编辑已禁用。';
    if (els.sceneLockNote) {
      els.sceneLockNote.hidden = lockText.length === 0;
      els.sceneLockNote.textContent = lockText;
    }
    for (const node of els.sceneBody.querySelectorAll('.scene-action-btn')) {
      node.disabled = locked || state.aux.scene !== 'ready';
    }
    const errorNode = document.querySelector('#scene-error');
    if (errorNode) {
      if (state.sceneError) {
        errorNode.hidden = false;
        errorNode.textContent = state.sceneError.hint
          ? `${state.sceneError.message}（提示：${state.sceneError.hint}）`
          : state.sceneError.message;
      } else {
        errorNode.hidden = true;
        errorNode.textContent = '';
      }
    }
    updateSceneApplyButtons();
  }

  function updateSceneApplyButtons() {
    const locked = sceneLocked();
    const unavailable = state.aux.scene !== 'ready' || !state.sceneInfo;
    const syncBtn = (selector, result, idleLabel, busyLabel) => {
      const btn = document.querySelector(selector);
      if (!btn) return;
      const fieldError = result?.error;
      const hasOps = Boolean(result && !fieldError && Array.isArray(result.ops) && result.ops.length > 0);
      btn.disabled = locked || unavailable || !hasOps;
      btn.textContent = hasOps ? `${idleLabel} (${result.ops.length})` : idleLabel;
      btn.title = fieldError
        ? fieldError
        : hasOps
          ? `${busyLabel} · 将 ${result.ops.length} 个标准 ops 提交到 POST /api/apply（expected_revision + expected_generation）`
          : '没有改动；修改表单后启用';
    };
    if (document.querySelector('#entity-editor')) {
      syncBtn(
        '#entity-apply-btn',
        readEntityForm(state.sceneSelection.entityId),
        '应用更改',
        '提交实体编辑',
      );
    }
    if (document.querySelector('#material-editor')) {
      syncBtn('#material-apply-btn', readMaterialForm(state.sceneSelection.materialId), '应用更改', '提交材质编辑');
    }
    if (document.querySelector('#settings-editor')) {
      syncBtn('#settings-apply-btn', readSettingsForm(), '应用设置', '提交设置修改');
    }
    for (const selector of ['#entity-reset-btn', '#material-reset-btn', '#settings-reset-btn']) {
      const btn = document.querySelector(selector);
      if (btn) btn.disabled = locked || unavailable;
    }
  }

  function updateEntityListDom() {
    const container = document.querySelector('#entity-list-container');
    if (!container) return;
    container.replaceChildren(buildEntityRows());
  }

  function onSceneInput(event) {
    const target = event.target;
    if (!target || typeof target.closest !== 'function') return;
    if (target.id === 'entity-search') {
      state.sceneFilter.query = target.value;
      updateEntityListDom();
      return;
    }
    if (target.id === 'entity-type-filter') {
      state.sceneFilter.type = target.value;
      updateEntityListDom();
      return;
    }
    if (target.closest('#scene-body')) {
      // Motion / runtime editors: touching a field implies "enabled" so an edit
      // produces one whole-object set op without a separate checkbox click.
      const entityEditor = target.closest('#entity-editor');
      if (entityEditor && typeof target.name === 'string' && target.name.startsWith('motion-')) {
        const motionBox = entityEditor.querySelector('[name="motion-enabled"]');
        const orbitBox = entityEditor.querySelector('[name="motion-orbit-enabled"]');
        if (target.name === 'motion-enabled') {
          // explicit toggle — leave as the user set it
        } else if (target.name === 'motion-orbit-enabled') {
          if (motionBox && !motionBox.checked) motionBox.checked = true;
        } else if (target.name.startsWith('motion-orbit-')) {
          if (orbitBox && !orbitBox.checked) orbitBox.checked = true;
          if (motionBox && !motionBox.checked) motionBox.checked = true;
        } else if (motionBox && !motionBox.checked) {
          motionBox.checked = true;
        }
      }
      const settingsEditor = target.closest('#settings-editor');
      if (
        settingsEditor &&
        ['settings-runtime-fps', 'settings-runtime-duration', 'settings-runtime-loop'].includes(target.name)
      ) {
        const runtimeBox = settingsEditor.querySelector('[name="settings-runtime-enabled"]');
        if (runtimeBox && !runtimeBox.checked) runtimeBox.checked = true;
      }
      const materialEditor = target.closest('#material-editor');
      if (
        materialEditor &&
        typeof target.name === 'string' &&
        target.name.startsWith('mat-pattern-') &&
        target.name !== 'mat-pattern-enabled'
      ) {
        const patternBox = materialEditor.querySelector('[name="mat-pattern-enabled"]');
        if (patternBox && !patternBox.checked) patternBox.checked = true;
      }
      if (target.id !== 'new-material-name' && !target.closest('#new-material-form')) state.sceneFormDirty = true;
      updateSceneApplyButtons();
    }
  }

  function showFormError(selector, message) {
    const node = document.querySelector(selector);
    if (!node) return;
    node.hidden = !message;
    node.textContent = message || '';
  }

  // ── scene action handlers ──────────────────────────────────────────────────

  function selectEntity(id, { additive = false } = {}) {
    const scene = sceneData();
    if (!scene?.entities?.[id]) return;
    if (additive) {
      const current = selectedEntityIds();
      const index = current.indexOf(id);
      if (index >= 0) {
        if (current.length > 1) {
          current.splice(index, 1);
          setEntitySelection(current);
        }
      } else {
        setEntitySelection([...current, id]);
      }
    } else {
      setEntitySelection([id]);
    }
    state.sceneTab = 'entities';
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    state.sceneFormDirty = false;
    renderScenePanel(true);
    updateViewportInteraction();
    renderEditorChrome();
  }

  function toggleEntityVisibility(id, entity) {
    if (!sceneData()?.entities?.[id]) return;
    const hidden = entity?.hidden !== true;
    void applySceneOps(
      [{ op: 'set', path: `entities.${id}.hidden`, value: hidden }],
      {
        source: 'edit',
        selectTab: 'entities',
        selectEntityId: id,
        successMessage: `已${hidden ? '隐藏' : '显示'}实体 ${id} · apply 可 undo`,
      },
    );
  }

  function selectAllEntities() {
    const scene = sceneData();
    if (!scene) return;
    const ids = Object.keys(scene.entities ?? {}).filter((id) => scene.entities[id]?.hidden !== true);
    if (ids.length === 0) return;
    setEntitySelection(ids);
    state.sceneTab = 'entities';
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    state.sceneFormDirty = false;
    renderScenePanel(true);
    updateViewportInteraction();
    renderEditorChrome();
    appendSystem('info', `已全选 ${ids.length} 个实体 · 枢轴 = 最后选中 ${state.sceneSelection.entityId} · Shift/Ctrl 点击可增减`);
  }

  function loadLocksStore() {
    try {
      const raw = JSON.parse(window.localStorage?.getItem(LOCKS_STORAGE_KEY) || 'null');
      if (isPlainObject(raw) && isPlainObject(raw.scenes)) {
        return { version: 1, scenes: raw.scenes };
      }
    } catch {}
    return { version: 1, scenes: {} };
  }

  function saveLocksStore(store) {
    try {
      window.localStorage?.setItem(LOCKS_STORAGE_KEY, JSON.stringify(store));
      return true;
    } catch {
      return false;
    }
  }

  function persistSceneLocks() {
    const store = loadLocksStore();
    const key = sceneShotKey();
    const ids = Array.from(state.lockedEntities instanceof Set ? state.lockedEntities : [])
      .filter((id) => typeof id === 'string' && id.length > 0);
    if (ids.length > 0) store.scenes[key] = ids;
    else delete store.scenes[key];
    return saveLocksStore(store);
  }

  // P2-50: locks are persisted per scene/project key in localStorage. Restore
  // them whenever the scene is (re)loaded, intersecting with the entities that
  // still exist; prune stale ids (e.g. a locked entity was deleted + refreshed).
  function syncSceneLocksFromStore() {
    const valid = new Set(Object.keys(sceneData()?.entities ?? {}));
    const store = loadLocksStore();
    const key = sceneShotKey();
    const raw = Array.isArray(store.scenes[key]) ? store.scenes[key] : [];
    const next = new Set(raw.filter((id) => typeof id === 'string' && valid.has(id)));
    const before = state.lockedEntities instanceof Set ? state.lockedEntities : new Set();
    const same = before.size === next.size && Array.from(next).every((id) => before.has(id));
    state.lockedEntities = next;
    if (!same) persistSceneLocks();
  }

  function migrateSceneLocks(oldKey, newKey) {
    if (!oldKey || !newKey || oldKey === newKey) return;
    const store = loadLocksStore();
    const oldList = Array.isArray(store.scenes[oldKey]) ? store.scenes[oldKey] : [];
    if (oldList.length === 0) return;
    const newList = Array.isArray(store.scenes[newKey]) ? store.scenes[newKey] : [];
    store.scenes[newKey] = Array.from(new Set([...newList, ...oldList]));
    delete store.scenes[oldKey];
    saveLocksStore(store);
  }

  function isEntityLocked(id) {
    return state.lockedEntities instanceof Set && state.lockedEntities.has(id);
  }

  function toggleEntityLock(id) {
    const scene = sceneData();
    if (!scene?.entities?.[id]) return;
    if (!(state.lockedEntities instanceof Set)) state.lockedEntities = new Set();
    const locked = !state.lockedEntities.has(id);
    if (locked) state.lockedEntities.add(id);
    else state.lockedEntities.delete(id);
    state.sceneConfirmDelete = null;
    renderScenePanel(true);
    updateViewportInteraction();
    renderEditorChrome();
    const persisted = persistSceneLocks();
    appendSystem(
      'info',
      locked
        ? `已锁定 ${id}：本机持久化（按场景/项目；阻止变换与删除；不写入场景/undo；点 Outliner 锁图标解锁）${persisted ? '' : '（localStorage 写入失败：仅本会话有效）'}`
        : `已解锁 ${id}：恢复变换与删除${persisted ? '' : '（localStorage 写入失败：仅本会话有效）'}`,
    );
  }

  function selectMaterial(name) {
    const scene = sceneData();
    if (!scene?.materials?.[name]) return;
    state.sceneSelection.materialId = name;
    state.sceneTab = 'materials';
    state.sceneError = null;
    state.sceneFormDirty = false;
    renderScenePanel(true);
  }

  function setSceneTab(tab) {
    if (!SCENE_TABS.includes(tab) || state.sceneTab === tab) return;
    state.sceneTab = tab;
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    state.sceneFormDirty = false;
    if (tab === 'assets' && state.assetsAux !== 'ready' && !state.assetsBusy) {
      void refreshAssetsQuiet();
    }
    renderScenePanel(true);
  }

  function resetSceneForm() {
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    state.sceneFormDirty = false;
    showFormError('#entity-form-error', '');
    showFormError('#material-form-error', '');
    showFormError('#settings-form-error', '');
    renderScenePanel(true);
  }

  function addEntity(kind) {
    if (state.busy || state.pending) return;
    if (!sceneReady()) {
      state.sceneError = { message: '场景尚未就绪，无法添加实体。', code: 'E_SCENE' };
      syncSceneControls();
      return;
    }
    const specs = {
      cube: {
        base: 'cube',
        label: '立方体',
        make: (material) => ({
          name: 'Cube',
          tags: ['studio'],
          mesh: { primitive: 'cube', material, cast_shadow: true },
          transform: { translation: [0.8, 1.0, 0.0], scale: [1, 1, 1] },
        }),
      },
      sphere: {
        base: 'sphere',
        label: '球体',
        make: (material) => ({
          name: 'Sphere',
          tags: ['studio'],
          mesh: { primitive: 'sphere', material, cast_shadow: true },
          transform: { translation: [1.6, 0.8, 0.4], scale: [1, 1, 1] },
        }),
      },
      plane: {
        base: 'plane',
        label: '平面',
        make: (material) => ({
          name: 'Plane',
          tags: ['studio'],
          mesh: { primitive: 'plane', material, cast_shadow: false },
          transform: { translation: [0, 0, -1.5], scale: [5, 1, 5] },
        }),
      },
      cylinder: {
        base: 'cylinder',
        label: '圆柱',
        make: (material) => ({
          name: 'Cylinder',
          tags: ['studio'],
          mesh: { primitive: 'cylinder', material, cast_shadow: true },
          transform: { translation: [0.6, 0.6, 0.5], scale: [1, 1.2, 1] },
        }),
      },
      cone: {
        base: 'cone',
        label: '圆锥',
        make: (material) => ({
          name: 'Cone',
          tags: ['studio'],
          mesh: { primitive: 'cone', material, cast_shadow: true },
          transform: { translation: [1.2, 0.6, 0.5], scale: [1, 1.2, 1] },
        }),
      },
      torus: {
        base: 'torus',
        label: '圆环',
        make: (material) => ({
          name: 'Torus',
          tags: ['studio'],
          mesh: { primitive: 'torus', material, cast_shadow: true },
          transform: { translation: [0.6, 0.8, 0.3], scale: [1.2, 1.2, 1.2] },
        }),
      },
      capsule: {
        base: 'capsule',
        label: '胶囊',
        make: (material) => ({
          name: 'Capsule',
          tags: ['studio'],
          mesh: { primitive: 'capsule', material, cast_shadow: true },
          transform: { translation: [1.8, 0.7, 0.5], scale: [1, 1.4, 1] },
        }),
      },
      directional: {
        base: 'directional_light',
        label: '方向光',
        make: () => ({
          name: 'Directional Light',
          tags: ['studio', 'light'],
          light: { type: 'directional', color: [1.0, 0.94, 0.86], intensity: 10000 },
          transform: { rotation_euler_deg: [-45, 30, 0] },
        }),
      },
      point: {
        base: 'point_light',
        label: '点光',
        make: () => ({
          name: 'Point Light',
          tags: ['studio', 'light'],
          light: { type: 'point', color: [1.0, 0.86, 0.7], intensity: 1200, range: 8 },
          transform: { translation: [0, 2.5, 0] },
        }),
      },
      camera: {
        base: 'camera',
        label: '相机',
        make: () => ({
          name: 'Camera',
          tags: ['studio', 'camera'],
          camera: { fov_deg: 50, near: 0.1, far: 200, active: true },
          transform: { translation: [2.5, 1.8, 5.0] },
        }),
      },
    };
    const spec = specs[kind];
    if (!spec) return;
    const scene = sceneData();
    const newId = uniqueEntityId(spec.base);
    const isMesh = ['cube', 'sphere', 'plane', 'cylinder', 'cone', 'torus', 'capsule'].includes(kind);
    const material = isMesh ? preferredMaterial(kind) : undefined;
    const ops = [];
    if (isMesh) ops.push(...ensureMaterialOps(material));
    ops.push({ op: 'spawn', id: newId, entity: spec.make(material) });
    if (kind === 'camera') ops.push(...activeCameraOp(scene, newId));
    state.sceneError = null;
    applySceneOps(ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'entities',
      selectEntityId: newId,
      successMessage: `已添加${spec.label}实体 ${newId}（spawn${kind === 'camera' ? ' + set settings.active_camera' : isMesh ? ' + 材质引用' : ''}）。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
    });
  }

  function makeEntityCopy(id, reserved = null) {
    const scene = sceneData();
    const entity = scene?.entities?.[id];
    if (!entity) return null;
    const newId = uniqueEntityId(`${id}_copy`, reserved);
    const copy = deepClone(entity);
    const tags = (Array.isArray(copy.tags) ? copy.tags : []).filter((tag) => tag !== 'hero');
    copy.tags = [...new Set([...tags, 'copy'])];
    if (typeof copy.name === 'string' && copy.name.trim().length > 0) copy.name = `${copy.name} Copy`;
    if (isPlainObject(copy.camera)) copy.camera = { ...copy.camera, active: false };
    if (reserved) reserved.add(newId);
    return { id: newId, entity: copy };
  }

  function duplicateEntity(id) {
    if (state.busy || state.pending || !sceneReady()) return;
    if (!sceneData()?.entities?.[id]) return;
    const made = makeEntityCopy(id);
    if (!made) return;
    state.sceneError = null;
    void applySceneOps([{ op: 'spawn', id: made.id, entity: made.entity }], {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'entities',
      selectEntityId: made.id,
      successMessage: `已复制实体：${id} → ${made.id}（spawn）。`,
    }).then((ok) => { if (ok) renderScenePanel(true); });
  }

  function duplicateSelectedEntities() {
    if (state.busy || state.pending || !sceneReady()) return;
    const ids = selectedEntityIds();
    if (ids.length === 0) return;
    const reserved = new Set();
    const copies = [];
    for (const id of ids) {
      const made = makeEntityCopy(id, reserved);
      if (made) copies.push(made);
    }
    if (copies.length === 0) return;
    state.sceneError = null;
    void applySceneOps(copies.map((made) => ({ op: 'spawn', id: made.id, entity: made.entity })), {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'entities',
      selectEntityIds: copies.map((made) => made.id),
      successMessage: `已复制 ${copies.length} 个选中实体（spawn）：${copies.map((made) => made.id).join(', ')} · apply 可 undo`,
    }).then((ok) => { if (ok) renderScenePanel(true); });
  }

  async function altClickDuplicateAt(clientX, clientY) {
    if (state.busy || state.pending || !sceneReady() || state.viewportGizmo.busy) return;
    const rect = viewportImageRect();
    if (!rect) return;
    const x = (clientX - rect.left) / rect.width;
    const y = (clientY - rect.top) / rect.height;
    if (x < 0 || x > 1 || y < 0 || y > 1) return;
    state.viewportGizmo.busy = true;
    try {
      const payload = await api('POST', '/api/pick', { x, y });
      state.viewportGizmo.lastPick = payload;
      state.viewportGizmo.lastPickError = null;
      if (els.viewportInteract) {
        els.viewportInteract.dataset.lastPick = payload?.hit ?? '';
        els.viewportInteract.dataset.lastPickError = '';
      }
      const hit = payload?.hit;
      if (!hit || !sceneData()?.entities?.[hit]) {
        appendSystem('info', 'Alt+点击：未命中实体，未复制（Alt+拖拽手柄仍为复制拖拽）');
        return;
      }
      if (isEntityLocked(hit)) {
        appendSystem('info', `Alt+点击：${hit} 已锁定，未复制`);
        return;
      }
      selectEntity(hit);
      const made = makeEntityCopy(hit);
      if (!made) return;
      state.sceneError = null;
      const ok = await applySceneOps(
        [{ op: 'spawn', id: made.id, entity: made.entity }],
        {
          source: 'edit',
          outcomeKind: 'edited',
          selectTab: 'entities',
          selectEntityId: made.id,
          successMessage: `Alt+点击复制实体：${hit} → ${made.id}（spawn，仅复制被点击的实体）· apply 可 undo`,
        },
      );
      if (ok) renderScenePanel(true);
    } catch (error) {
      state.viewportGizmo.lastPickError = error instanceof ApiError ? error.message : String(error?.message || error);
      if (els.viewportInteract) els.viewportInteract.dataset.lastPickError = state.viewportGizmo.lastPickError;
      appendSystem('error', `Alt+点击复制失败：${state.viewportGizmo.lastPickError}`);
    } finally {
      state.viewportGizmo.busy = false;
      updateViewportInteraction();
    }
  }

  function requestDeleteEntity(id, btn) {
    if (state.busy || state.pending || !sceneReady()) return;
    if (isEntityLocked(id)) {
      appendSystem('info', `删除：${id} 已锁定，请先解锁（Outliner 锁图标）`);
      return;
    }
    if (state.sceneConfirmDelete === id) {
      state.sceneConfirmDelete = null;
      deleteEntity(id);
      return;
    }
    state.sceneConfirmDelete = id;
    if (btn) {
      btn.textContent = '确认删除';
      btn.classList.remove('btn-danger-ghost');
      btn.classList.add('btn-danger');
      btn.title = '再次点击确认删除（4 秒后自动取消）';
    }
    setTimeout(() => {
      if (state.sceneConfirmDelete === id && btn && btn.isConnected) {
        state.sceneConfirmDelete = null;
        btn.textContent = '删除';
        btn.classList.remove('btn-danger');
        btn.classList.add('btn-danger-ghost');
        btn.title = '删除该实体（若为活动相机则同时清理 active_camera）';
      }
    }, 4000);
  }

  function deleteEntity(id) {
    if (state.busy || state.pending || !sceneReady()) return;
    if (isEntityLocked(id)) {
      appendSystem('info', `删除：${id} 已锁定，请先解锁（Outliner 锁图标）`);
      return;
    }
    const scene = sceneData();
    const entity = scene?.entities?.[id];
    if (!entity) return;
    const wasActiveCamera = scene.settings?.active_camera === id;
    const ops = [{ op: 'delete', id }];
    if (wasActiveCamera) {
      const other =
        Object.keys(scene.entities ?? {})
          .filter((eid) => eid !== id && isPlainObject(scene.entities[eid]?.camera))
          .sort()[0] ?? null;
      ops.push(...activeCameraOp(scene, other));
    }
    const remaining = Object.keys(scene.entities ?? {})
      .filter((eid) => eid !== id)
      .sort();
    const nextId = remaining.includes('hero_cube') ? 'hero_cube' : (remaining[0] ?? null);
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    applySceneOps(ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'entities',
      selectEntityId: nextId,
      successMessage: `已删除实体 ${id}${wasActiveCamera ? '（同时更新 settings.active_camera）' : ''}。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
    });
  }

  function triggerDeleteSelection() {
    if (state.busy || state.pending || !sceneReady()) return;
    const ids = selectedEntityIds();
    if (ids.length === 0) return;
    if (ids.length === 1) {
      const target = document.querySelector('#entity-delete-btn');
      requestDeleteEntity(ids[0], target);
      return;
    }
    requestDeleteSelectedEntities();
  }

  function requestDeleteSelectedEntities() {
    if (state.busy || state.pending || !sceneReady()) return;
    const ids = selectedEntityIds().filter((id) => !isEntityLocked(id));
    if (ids.length === 0) {
      appendSystem('info', '删除：选中的实体都已锁定，请先解锁');
      return;
    }
    if (ids.length === 1) {
      requestDeleteEntity(ids[0], null);
      return;
    }
    const key = ids.join('|');
    if (state.sceneConfirmGroupDelete === key) {
      deleteSelectedEntities();
      return;
    }
    state.sceneConfirmGroupDelete = key;
    appendSystem('warn', `删除 ${ids.length} 个选中实体？4 秒内再次执行 编辑→删除选中实体 或按 Delete 确认 · 锁定的实体将跳过`);
    setTimeout(() => {
      if (state.sceneConfirmGroupDelete === key) state.sceneConfirmGroupDelete = null;
    }, 4000);
  }

  function deleteSelectedEntities() {
    if (state.busy || state.pending || !sceneReady()) return;
    const scene = sceneData();
    if (!scene) return;
    const ids = selectedEntityIds().filter((id) => !isEntityLocked(id));
    if (ids.length === 0) {
      state.sceneConfirmGroupDelete = null;
      return;
    }
    if (ids.length === 1) {
      deleteEntity(ids[0]);
      return;
    }
    const deleting = new Set(ids);
    const ops = ids.map((id) => ({ op: 'delete', id }));
    const wasActiveCamera = deleting.has(scene.settings?.active_camera);
    if (wasActiveCamera) {
      const other = Object.keys(scene.entities ?? {})
        .filter((eid) => !deleting.has(eid) && isPlainObject(scene.entities[eid]?.camera))
        .sort()[0] ?? null;
      ops.push(...activeCameraOp(scene, other));
    }
    const remaining = Object.keys(scene.entities ?? {}).filter((eid) => !deleting.has(eid)).sort();
    const nextId = remaining.includes('hero_cube') ? 'hero_cube' : (remaining[0] ?? null);
    state.sceneError = null;
    state.sceneConfirmDelete = null;
    state.sceneConfirmGroupDelete = null;
    void applySceneOps(ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'entities',
      selectEntityId: nextId,
      successMessage: `已删除 ${ids.length} 个选中实体：${ids.join(', ')}${wasActiveCamera ? '（同时更新 settings.active_camera）' : ''} · apply 可 undo`,
    }).then((ok) => { if (ok) renderScenePanel(true); });
  }

  function applyEntityEdit(id) {
    if (state.busy) return;
    if (state.pending) {
      state.sceneError = { message: '有待审核变更：请先接受或拒绝，再应用直接编辑。', code: 'E_PENDING' };
      syncSceneControls();
      return;
    }
    if (!sceneReady()) {
      state.sceneError = { message: '场景尚未就绪：/api/scene 不可用或服务离线。', code: 'E_SCENE' };
      syncSceneControls();
      return;
    }
    const result = readEntityForm(id);
    if (result.error) {
      showFormError('#entity-form-error', result.error);
      return;
    }
    showFormError('#entity-form-error', '');
    if (isEntityLocked(id) && result.ops.some((op) => op.op === 'set_transform')) {
      const message = `变换：${id} 已锁定，请先解锁（Outliner 锁图标）；非变换字段仍可编辑。`;
      appendSystem('info', `变换：${id} 已锁定，请先解锁（Outliner 锁图标）`);
      showFormError('#entity-form-error', message);
      return;
    }
    if (result.ops.length === 0) return;
    state.sceneError = null;
    applySceneOps(result.ops, {
      source: 'edit',
      outcomeKind: 'edited',
      successMessage: `已应用实体编辑：${id}（${result.ops.length} 个操作）。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
    });
  }

  function applyMaterialEdit(name) {
    if (state.busy) return;
    if (state.pending) {
      state.sceneError = { message: '有待审核变更：请先接受或拒绝，再应用直接编辑。', code: 'E_PENDING' };
      syncSceneControls();
      return;
    }
    if (!sceneReady()) {
      state.sceneError = { message: '场景尚未就绪：/api/scene 不可用或服务离线。', code: 'E_SCENE' };
      syncSceneControls();
      return;
    }
    const result = readMaterialForm(name);
    if (result.error) {
      showFormError('#material-form-error', result.error);
      return;
    }
    showFormError('#material-form-error', '');
    if (result.ops.length === 0) return;
    state.sceneError = null;
    const opKinds = [...new Set(result.ops.map((op) => (op.op === 'set_material' ? 'set_material' : op.path?.endsWith('.pattern') ? 'pattern' : op.path?.endsWith('.unlit') ? 'unlit' : 'set')))].join(' / ');
    applySceneOps(result.ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'materials',
      selectMaterialId: name,
      successMessage: `已应用材质编辑：${name}（${result.ops.length} 个操作：${opKinds}）。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
      else if (state.sceneError) showFormError('#material-form-error', state.sceneError.message);
    });
  }

  function createMaterial() {
    if (state.busy || state.pending || !sceneReady()) return;
    const scene = sceneData();
    const materials = isPlainObject(scene.materials) ? scene.materials : {};
    const input = document.querySelector('#new-material-name');
    let name = input ? input.value.trim() : '';
    if (name.length === 0) {
      let index = 1;
      while (Object.hasOwn(materials, `material_${index}`)) index += 1;
      name = `material_${index}`;
    } else if (!MATERIAL_ID_RE.test(name)) {
      state.sceneError = {
        message: `材质 id '${name}' 不合法：需匹配 [A-Za-z_][A-Za-z0-9_-]{0,63}`,
        code: 'E_ID',
      };
      syncSceneControls();
      return;
    } else if (Object.hasOwn(materials, name)) {
      state.sceneError = { message: `材质 '${name}' 已存在，请换一个 id。`, code: 'E_EXISTS' };
      syncSceneControls();
      return;
    }
    const form = document.querySelector('#new-material-form');
    showFormError('#new-material-error', '');
    const newMaterial = defaultMaterial(name);
    const patternKind = form?.querySelector('#new-material-pattern-kind')?.value ?? 'none';
    if (patternKind !== 'none') {
      if (!['checker', 'stripes', 'grid', 'dots'].includes(patternKind)) {
        showFormError('#new-material-error', 'pattern.kind 必须是 checker / stripes / grid / dots 之一。');
        return;
      }
      const colorA = readVec(form, 'new-mat-pattern-color-a', 4);
      if (!colorA) {
        showFormError('#new-material-error', 'pattern.color_a 必须是 4 个有限数字（RGBA，0–1）。');
        return;
      }
      if (colorA.some((value) => value < 0 || value > 1)) {
        showFormError('#new-material-error', 'pattern.color_a 的每个分量必须在 [0, 1] 内。');
        return;
      }
      const colorB = readVec(form, 'new-mat-pattern-color-b', 4);
      if (!colorB) {
        showFormError('#new-material-error', 'pattern.color_b 必须是 4 个有限数字（RGBA，0–1）。');
        return;
      }
      if (colorB.some((value) => value < 0 || value > 1)) {
        showFormError('#new-material-error', 'pattern.color_b 的每个分量必须在 [0, 1] 内。');
        return;
      }
      const patternScale = readNumber(form, 'new-mat-pattern-scale');
      if (!Number.isInteger(patternScale) || patternScale < 2 || patternScale > 64) {
        showFormError('#new-material-error', 'pattern.scale 必须是 2..64 的整数。');
        return;
      }
      newMaterial.pattern = { kind: patternKind, color_a: colorA, color_b: colorB, scale: patternScale };
    }
    if (form?.querySelector('#new-material-unlit')?.checked) newMaterial.unlit = true;
    const ops = [
      {
        op: 'set',
        path: 'materials',
        value: { ...materials, [name]: newMaterial },
      },
    ];
    state.sceneError = null;
    applySceneOps(ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'materials',
      selectMaterialId: name,
      successMessage: `已新建材质 ${name}（set 整个 materials 映射${newMaterial.pattern ? `；pattern:${newMaterial.pattern.kind}` : ''}${newMaterial.unlit ? '；unlit' : ''}）。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
    });
  }

  function applySettingsEdit() {
    if (state.busy) return;
    if (state.pending) {
      state.sceneError = { message: '有待审核变更：请先接受或拒绝，再应用直接编辑。', code: 'E_PENDING' };
      syncSceneControls();
      return;
    }
    if (!sceneReady()) {
      state.sceneError = { message: '场景尚未就绪：/api/scene 不可用或服务离线。', code: 'E_SCENE' };
      syncSceneControls();
      return;
    }
    const result = readSettingsForm();
    if (result.error) {
      showFormError('#settings-form-error', result.error);
      return;
    }
    showFormError('#settings-form-error', '');
    if (result.ops.length === 0) return;
    state.sceneError = null;
    applySceneOps(result.ops, {
      source: 'edit',
      outcomeKind: 'edited',
      selectTab: 'settings',
        successMessage: `已应用场景设置（${result.ops.length} 个操作：settings / runtime）。`,
    }).then((ok) => {
      if (ok) renderScenePanel(true);
    });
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
    els.redoBtn.addEventListener('click', () => redoLast());
    els.refreshBtn.addEventListener('click', () => manualRefresh());
    els.modelSelect.addEventListener('change', () => switchModel(els.modelSelect.value));
    els.resumeBannerDismiss?.addEventListener('click', () => {
      state.resumeBannerDismissed = true;
      renderTopbar();
    });

    // Scene panel: static tabs + delegated form/input events for dynamic content.
    for (const tab of els.sceneTabs) {
      tab.addEventListener('click', () => setSceneTab(tab.dataset.sceneTab));
    }
    if (els.sceneBody) {
      els.sceneBody.addEventListener('input', onSceneInput);
      els.sceneBody.addEventListener('change', onSceneInput);
    }

    els.playBtn.addEventListener('click', () => {
      void onRuntimePlayClick();
    });
    els.runtimeStepBtn?.addEventListener('click', () => {
      void onRuntimeStepClick();
    });
    els.runtimeScrub?.addEventListener('input', onRuntimeScrubInput);
    els.runtimeScrub?.addEventListener('change', () => {
      void onRuntimeScrubChange();
    });
    els.resetViewBtn.addEventListener('click', () => {
      onRuntimeResetClick();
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
      updateViewportInteraction();
    });
    els.viewportImage.addEventListener('error', () => {
      state.imageFailed = true;
      if (state.runtimeView) {
        stopRuntimePlayback();
        state.runtimeNeedRebake = true;
        const rt = state.runtime;
        const frame = Array.isArray(rt?.frames) ? rt.frames[state.runtimeFrame] : null;
        state.runtimeError = {
          message: `运行时预览帧加载失败${frame ? `（${runtimeFrameLabel(frame)}）` : ''}`,
          code: 'E_FRAME_LOAD',
          hint: '点「重置」回到静态视图，或再次播放 / 单步重新生成预览。',
        };
      }
      renderViewport();
    });
  }

  function init() {
    loadPrefs();
    loadLayoutPrefs();
    loadAutoSavePref();
    loadShotAutoSyncPref();
    loadShotCrossfadePref();
    loadJobsJournal();
    if (!els.app) return;
    els.sendIcon.innerHTML = ICONS.send;
    bindEvents();
    initTranscript();
    autoGrow();
    updateCharCount();
    if (els.simPlayBtn) els.simPlayBtn.addEventListener('click', () => void simControl({ action: 'play' }));
    if (els.simPauseBtn) els.simPauseBtn.addEventListener('click', () => void simControl({ action: 'pause' }));
    if (els.simStepBtn) els.simStepBtn.addEventListener('click', () => void simControl({ action: 'step', ticks: 1 }));
    if (els.simResetBtn) els.simResetBtn.addEventListener('click', () => void simControl({ action: 'reset' }));
    bindViewportInteraction();
    bindMenus();
    bindDrawer();
    bindSceneModal();
    bindProjectModal();
    bindPrefsModal();
    bindGizmoToolbar();
    setInterval(() => {
      if (!document.hidden) void refreshSimQuiet();
    }, 500);
    setInterval(() => {
      if (!document.hidden) updateViewportInteraction();
    }, 120);
    renderAll();
    loadInitial();
  }

  init();
})();
