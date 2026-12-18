/* NX Demo Gallery: progressive enhancement only.
   All content, images and numbers are already in the HTML; this file adds
   before/after/diff interactions, the history tabs, the lightbox, copy
   buttons, current-section highlighting and a gentle reveal. No dependencies. */

(() => {
  'use strict';

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));
  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

  /* ---------- before / after / diff viewers ---------- */

  const MODE_READOUT = {
    before: 'BEFORE · 原始',
    after: 'AFTER · 改动后',
    diff: 'DIFF · 阈值 8',
  };

  function initViewer(viewer) {
    const stage = $('[data-stage]', viewer);
    const range = $('[data-range]', viewer);
    const readout = $('[data-readout]', viewer);
    const buttons = $$('[data-mode]', viewer);
    if (!stage || !range) return;

    let mode = viewer.dataset.mode || 'split';
    let position = Number(range.value);
    if (!Number.isFinite(position)) position = 50;
    let dragging = false;

    const setMode = (next) => {
      mode = next;
      render();
    };

    const setPosition = (next) => {
      position = clamp(Math.round(next), 0, 100);
      render();
    };

    function render() {
      viewer.dataset.mode = mode;
      stage.style.setProperty('--pos', String(position));
      range.value = String(position);
      range.style.setProperty('--fill', position + '%');
      if (readout) {
        readout.textContent = mode === 'split'
          ? 'SPLIT · ' + position + ' / ' + (100 - position)
          : MODE_READOUT[mode] || mode;
      }
      buttons.forEach((button) => {
        const active = button.dataset.mode === mode;
        button.classList.toggle('is-active', active);
        button.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
    }

    buttons.forEach((button) => {
      button.addEventListener('click', () => setMode(button.dataset.mode));
    });

    range.addEventListener('input', () => {
      mode = 'split';
      setPosition(Number(range.value));
    });

    const positionFromEvent = (event) => {
      const box = stage.getBoundingClientRect();
      if (box.width === 0) return position;
      return ((event.clientX - box.left) / box.width) * 100;
    };

    stage.addEventListener('pointerdown', (event) => {
      if (event.pointerType === 'mouse' && event.button !== 0) return;
      dragging = true;
      mode = 'split';
      setPosition(positionFromEvent(event));
      if (stage.setPointerCapture) {
        try { stage.setPointerCapture(event.pointerId); } catch (_) { /* ignore */ }
      }
    });

    stage.addEventListener('pointermove', (event) => {
      if (!dragging) return;
      setPosition(positionFromEvent(event));
    });

    const stopDragging = (event) => {
      if (!dragging) return;
      dragging = false;
      if (stage.releasePointerCapture) {
        try {
          if (stage.hasPointerCapture && stage.hasPointerCapture(event.pointerId)) {
            stage.releasePointerCapture(event.pointerId);
          }
        } catch (_) { /* ignore */ }
      }
    };

    stage.addEventListener('pointerup', stopDragging);
    stage.addEventListener('pointercancel', stopDragging);
    stage.addEventListener('lostpointercapture', () => { dragging = false; });

    render();
  }

  $$('[data-viewer]').forEach(initViewer);

  /* ---------- history story tabs ---------- */

  function initStory(root) {
    const tabs = $$('[role="tab"]', root);
    const panels = $$('[role="tabpanel"]', root);
    if (!tabs.length || !panels.length) return;

    const select = (name, moveFocus) => {
      tabs.forEach((tab) => {
        const active = tab.dataset.storyTab === name;
        tab.setAttribute('aria-selected', active ? 'true' : 'false');
        tab.tabIndex = active ? 0 : -1;
        if (active && moveFocus) tab.focus();
      });
      panels.forEach((panel) => {
        if (panel.dataset.storyPanel === name) panel.removeAttribute('hidden');
        else panel.setAttribute('hidden', '');
      });
    };

    tabs.forEach((tab, index) => {
      tab.addEventListener('click', () => select(tab.dataset.storyTab, false));
      tab.addEventListener('keydown', (event) => {
        let next = -1;
        if (event.key === 'ArrowRight' || event.key === 'ArrowDown') next = (index + 1) % tabs.length;
        else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') next = (index - 1 + tabs.length) % tabs.length;
        else if (event.key === 'Home') next = 0;
        else if (event.key === 'End') next = tabs.length - 1;
        if (next >= 0) {
          event.preventDefault();
          select(tabs[next].dataset.storyTab, true);
        }
      });
    });

    const initial = tabs.find((tab) => tab.getAttribute('aria-selected') === 'true') || tabs[0];
    select(initial.dataset.storyTab, false);
  }

  const storyRoot = $('[data-story]');
  if (storyRoot) initStory(storyRoot);

  /* ---------- scene lightbox ---------- */

  const lightbox = $('#lightbox');
  if (lightbox) {
    const lightboxImg = $('#lightbox-img', lightbox);
    const lightboxTitle = $('#lightbox-title', lightbox);
    const lightboxDesc = $('#lightbox-desc', lightbox);
    const lightboxMeta = $('#lightbox-meta', lightbox);
    const closeButton = $('[data-lightbox-close]', lightbox);
    let lastTrigger = null;

    const openLightbox = (trigger) => {
      const img = $('img', trigger);
      lightboxImg.removeAttribute('width');
      lightboxImg.removeAttribute('height');
      lightboxImg.src = trigger.getAttribute('href');
      lightboxImg.alt = img ? img.alt : (trigger.dataset.title || '');
      lightboxTitle.textContent = [trigger.dataset.title, trigger.dataset.cn].filter(Boolean).join(' · ');
      lightboxDesc.textContent = trigger.dataset.desc || '';
      lightboxMeta.textContent = trigger.dataset.meta || '';
      lastTrigger = trigger;
      if (typeof lightbox.showModal === 'function') {
        lightbox.showModal();
        document.documentElement.classList.add('lightbox-open');
      }
    };

    const closeLightbox = () => {
      if (typeof lightbox.close === 'function' && lightbox.open) lightbox.close();
    };

    $$('[data-lightbox]').forEach((trigger) => {
      trigger.addEventListener('click', (event) => {
        if (typeof lightbox.showModal !== 'function') return; /* plain link fallback */
        event.preventDefault();
        openLightbox(trigger);
      });
    });

    if (closeButton) closeButton.addEventListener('click', closeLightbox);
    lightbox.addEventListener('click', (event) => {
      if (event.target === lightbox) closeLightbox();
    });
    lightbox.addEventListener('close', () => {
      document.documentElement.classList.remove('lightbox-open');
      if (lastTrigger && typeof lastTrigger.focus === 'function') lastTrigger.focus();
    });
  }

  /* ---------- copy buttons ---------- */

  $$('[data-copy]').forEach((button) => {
    const original = button.textContent;
    let resetTimer = 0;
    button.addEventListener('click', async () => {
      const host = button.closest('.code-wrap');
      const code = host ? $('pre code', host) : null;
      if (!code) return;
      const text = code.innerText;
      let ok = false;
      try {
        if (navigator.clipboard && navigator.clipboard.writeText) {
          await navigator.clipboard.writeText(text);
          ok = true;
        }
      } catch (_) { ok = false; }
      if (!ok) {
        const scratch = document.createElement('textarea');
        scratch.value = text;
        scratch.setAttribute('readonly', '');
        scratch.style.position = 'fixed';
        scratch.style.top = '0';
        scratch.style.left = '0';
        scratch.style.opacity = '0';
        document.body.appendChild(scratch);
        scratch.select();
        try { ok = document.execCommand('copy'); } catch (_) { ok = false; }
        scratch.remove();
      }
      button.textContent = ok ? '已复制' : '请手动选择';
      button.classList.toggle('is-done', ok);
      window.clearTimeout(resetTimer);
      resetTimer = window.setTimeout(() => {
        button.textContent = original;
        button.classList.remove('is-done');
      }, 1800);
    });
  });

  /* ---------- current section in the top nav ---------- */

  const navLinks = $$('.topnav a');
  if (navLinks.length && 'IntersectionObserver' in window) {
    const linkFor = new Map();
    navLinks.forEach((link) => {
      const href = link.getAttribute('href') || '';
      if (href.startsWith('#')) linkFor.set(href.slice(1), link);
    });
    const sections = $$('main section[id]').filter((section) => linkFor.has(section.id));
    const setCurrent = (id) => {
      navLinks.forEach((link) => {
        const active = id !== null && link === linkFor.get(id);
        link.classList.toggle('is-current', active);
        if (active) link.setAttribute('aria-current', 'location');
        else link.removeAttribute('aria-current');
      });
    };
    const order = sections.map((section) => section.id);
    const inBand = new Set();
    const spy = new IntersectionObserver((entries) => {
      entries.forEach((entry) => {
        if (entry.isIntersecting) inBand.add(entry.target.id);
        else inBand.delete(entry.target.id);
      });
      /* At the hero (or anywhere between chapters) no section is in the
         reading band, so the highlight must clear instead of sticking to the
         last section that happened to pass through it. */
      setCurrent(order.find((id) => inBand.has(id)) || null);
    }, { rootMargin: '-38% 0px -58% 0px', threshold: 0 });
    sections.forEach((section) => spy.observe(section));
  }

  /* ---------- gentle reveal (skipped entirely for reduced motion) ---------- */

  const reduceMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const revealTargets = $$('[data-reveal]');
  if (!reduceMotion && revealTargets.length && 'IntersectionObserver' in window) {
    revealTargets.forEach((element) => element.classList.add('reveal'));
    const revealObserver = new IntersectionObserver((entries, observer) => {
      entries.forEach((entry) => {
        if (!entry.isIntersecting) return;
        entry.target.classList.add('is-visible');
        observer.unobserve(entry.target);
      });
    }, { rootMargin: '0px 0px -5% 0px', threshold: 0.03 });
    revealTargets.forEach((element) => revealObserver.observe(element));
  }
})();
