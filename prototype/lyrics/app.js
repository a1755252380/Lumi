(() => {
  'use strict';

  const DATA = window.LUMI_LYRICS_DATA;
  const { TRACKS, STYLES, WALLPAPERS, WIDGET_LAYOUTS, WIDGET_SURFACES } = DATA;
  const ALIGN_ORDER = ['left', 'center', 'right'];
  const ALIGN_LABEL = { left: '左', center: '中', right: '右' };
  const RING_CIRCUMFERENCE = 2 * Math.PI * 14;

  const state = {
    trackIdx: 0,
    isPlaying: true,
    currentTime: 0,
    offsetSec: 0,
    lastFrameTime: performance.now(),

    carrier: 'bar',            // 'bar' | 'widget' | 'compare'
    styleId: 'fluid',          // 'dual' | 'focus' | 'fluid' | 'kinetic' | 'editorial' | 'vinyl_ribbon' | 'cinema'

    // Carrier A (mirrors Desktop Spectrum)
    barLayer: 'floating',      // 'floating' | 'background'
    barAnchor: 'center',       // 'floating' | 'above_taskbar' | 'screen_bottom' | 'center'
    barWidth: 'standard',      // 'standard' | 'half' | 'full'
    barDragUnlocked: false,
    barCustomPos: null,        // { x, y }
    barCustomSize: null,       // { w, h }

    // Carrier B (Desktop Widget)
    widgetLayout: 'card',      // 'card' | 'split' | 'vinyl' | 'borderless'
    widgetSurface: 'glass',    // 'glass' | 'liquid' | 'borderless'
    widgetShowControls: false,
    widgetCustomPos: null,
    widgetCustomSize: null,

    // Shared effects & anti-disturbance
    renderMode: 'yrc',         // 'yrc' | 'lrc'
    showSub: true,
    align: 'left',
    fontSize: 23,
    locked: false,
    dodgeMode: false,
    altHeld: false,
    mouseX: -9999,
    mouseY: -9999,

    // Demo environment
    wallpaper: 'starlight',
    showWorkWindow: false,
    showSpectrum: true,

    activeLineIdx: -1
  };

  // Per-host runtime state (DOM refs & AMLL springs)
  const hosts = {
    bar:    { springs: [], lastStyle: null, lastTrack: -1, lastLine: -1, topText: '', bottomText: '' },
    widget: { springs: [], lastStyle: null, lastTrack: -1, lastLine: -1, topText: '', bottomText: '' }
  };

  const els = {
    html: document.documentElement,
    wpStarlight: document.getElementById('wp-starlight'),
    wpMidnight: document.getElementById('wp-midnight'),
    wpTwilight: document.getElementById('wp-twilight'),
    wpMist: document.getElementById('wp-mist'),
    spectrumCanvas: document.getElementById('spectrum-canvas'),

    islandArt: document.getElementById('island-art'),
    islandTitle: document.getElementById('island-title'),
    islandArtist: document.getElementById('island-artist'),
    islandTime: document.getElementById('island-time'),
    islandProgressWrap: document.getElementById('island-progress-wrap'),
    islandProgressFill: document.getElementById('island-progress-fill'),
    islandWaveBars: document.querySelectorAll('.island-wave-bar'),
    btnPrev: document.getElementById('btn-prev'),
    btnPlay: document.getElementById('btn-play'),
    btnNext: document.getElementById('btn-next'),
    iconPlay: document.getElementById('icon-play'),
    iconPause: document.getElementById('icon-pause'),
    statusToast: document.getElementById('status-toast'),

    workWindow: document.getElementById('work-window'),
    workWindowBar: document.getElementById('work-window-bar'),
    workWindowClose: document.getElementById('work-window-close'),

    // Carrier A
    barWrapper: document.getElementById('lyrics-bar-wrapper'),
    barSurface: document.getElementById('lyrics-bar-surface'),
    barStage: document.getElementById('bar-lyric-stage'),
    barResize: document.getElementById('bar-resize'),
    btbStyle: document.getElementById('btb-style'),
    btbLayer: document.getElementById('btb-layer'),
    btbUnlock: document.getElementById('btb-unlock'),
    btbLock: document.getElementById('btb-lock'),
    btbDodge: document.getElementById('btb-dodge'),
    btbAlign: document.getElementById('btb-align'),
    btbFontMinus: document.getElementById('btb-font-minus'),
    btbFontPlus: document.getElementById('btb-font-plus'),
    btbOffsetMinus: document.getElementById('btb-offset-minus'),
    btbOffsetPlus: document.getElementById('btb-offset-plus'),

    // Carrier B
    widgetWrapper: document.getElementById('lyrics-widget-wrapper'),
    widgetCard: document.getElementById('lyrics-widget-card'),
    widgetAmbientGlow: document.getElementById('widget-ambient-glow'),
    widgetSidebar: document.getElementById('widget-sidebar'),
    widgetCoverBox: document.getElementById('widget-cover-box'),
    widgetTurntableBox: document.getElementById('widget-turntable-box'),
    widgetTurntableDisc: document.getElementById('widget-turntable-disc'),
    widgetTurntableLabel: document.getElementById('widget-turntable-label'),
    widgetTurntableArm: document.getElementById('widget-turntable-arm'),
    widgetSideTitle: document.getElementById('widget-side-title'),
    widgetSideArtist: document.getElementById('widget-side-artist'),
    widgetHeader: document.getElementById('widget-header'),
    widgetMiniArt: document.getElementById('widget-mini-art'),
    widgetHeaderTitle: document.getElementById('widget-header-title'),
    widgetHeaderArtist: document.getElementById('widget-header-artist'),
    widgetTimeBadge: document.getElementById('widget-time-badge'),
    widgetStage: document.getElementById('widget-lyric-stage'),
    widgetBottomDeck: document.getElementById('widget-bottom-deck'),
    widgetProgressRail: document.getElementById('widget-progress-rail'),
    widgetProgressFill: document.getElementById('widget-progress-fill'),
    widgetResize: document.getElementById('widget-resize'),
    wsScrub: document.getElementById('ws-scrub'),
    wsScrubFill: document.getElementById('ws-scrub-fill'),
    wsCurTime: document.getElementById('ws-cur-time'),
    wsDurTime: document.getElementById('ws-dur-time'),
    wsPrev: document.getElementById('ws-prev'),
    wsPlay: document.getElementById('ws-play'),
    wsNext: document.getElementById('ws-next'),
    widgetSideControls: document.getElementById('widget-side-controls'),
    wbScrub: document.getElementById('wb-scrub'),
    wbScrubFill: document.getElementById('wb-scrub-fill'),
    wbCurTime: document.getElementById('wb-cur-time'),
    wbDurTime: document.getElementById('wb-dur-time'),
    wbPrev: document.getElementById('wb-prev'),
    wbPlay: document.getElementById('wb-play'),
    wbNext: document.getElementById('wb-next'),
    wtbLayout: document.getElementById('wtb-layout'),
    wtbSurface: document.getElementById('wtb-surface'),
    wtbControls: document.getElementById('wtb-controls'),
    wtbLock: document.getElementById('wtb-lock'),
    wtbDodge: document.getElementById('wtb-dodge'),
    wtbOffsetMinus: document.getElementById('wtb-offset-minus'),
    wtbOffsetPlus: document.getElementById('wtb-offset-plus'),

    tbClock: document.getElementById('tb-clock'),

    // Dock
    dockPanel: document.getElementById('dock-panel'),
    dockCollapseBtn: document.getElementById('dock-collapse-btn'),
    dockExpandBtn: document.getElementById('dock-expand-btn'),
    offsetBadge: document.getElementById('offset-badge'),
    styleGridCore: document.getElementById('style-grid-core'),
    styleGridCreative: document.getElementById('style-grid-creative'),
    styleDesc: document.getElementById('style-desc'),
    sectionBarOpts: document.getElementById('section-bar-opts'),
    sectionWidgetOpts: document.getElementById('section-widget-opts'),
    widgetLayoutGrid: document.getElementById('widget-layout-grid'),
    widgetSurfaceGrid: document.getElementById('widget-surface-grid'),
    wpGrid: document.getElementById('wp-grid'),

    optUnlockBtn: document.getElementById('opt-unlock-btn'),
    optWidgetControlsBtn: document.getElementById('opt-widget-controls-btn'),
    optLockBtn: document.getElementById('opt-lock-btn'),
    optDodgeBtn: document.getElementById('opt-dodge-btn'),
    optSubBtn: document.getElementById('opt-sub-btn'),
    optAlignBtn: document.getElementById('opt-align-btn'),
    optFontSlider: document.getElementById('opt-font-slider'),
    optFontVal: document.getElementById('opt-font-val'),
    envWindowBtn: document.getElementById('env-window-btn'),
    envSpectrumBtn: document.getElementById('env-spectrum-btn'),
    lockBanner: document.getElementById('lock-banner'),
    lockBannerText: document.getElementById('lock-banner-text'),
    lockBannerClear: document.getElementById('lock-banner-clear')
  };

  let toastTimer = null;
  function showToast(msg) {
    els.statusToast.textContent = msg;
    els.statusToast.classList.add('is-visible');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      els.statusToast.classList.remove('is-visible');
    }, 2000);
  }

  function getTrack() { return TRACKS[state.trackIdx]; }
  function getStyleMeta() { return STYLES.find(s => s.id === state.styleId) || STYLES[0]; }

  function formatTime(sec) {
    const s = Math.max(0, Math.floor(sec));
    return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
  }

  function updateClock() {
    const now = new Date();
    els.tbClock.textContent = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
  }

  function getActiveLineInfo(effectiveTime) {
    const track = getTrack();
    const lines = track.lines;
    let idx = 0;
    for (let i = 0; i < lines.length; i++) {
      if (effectiveTime >= lines[i].t) idx = i;
      else break;
    }
    const curStart = lines[idx].t;
    const nextStart = idx < lines.length - 1 ? lines[idx + 1].t : track.duration;
    const span = Math.max(0.2, nextStart - curStart);
    const lineProgress = Math.max(0, Math.min(1, (effectiveTime - curStart) / span));
    return { idx, lineProgress, line: lines[idx], nextLine: lines[idx + 1] || null, prevLine: lines[idx - 1] || null };
  }

  /* ---------------------------------------------------------
     Tokenizer (CJK / Japanese / English) & Word Sweep
     --------------------------------------------------------- */
  function tokenizeLine(text, longWords = []) {
    const isCJK = /[\u3040-\u30ff\u4e00-\u9faf]/.test(text);
    const tokens = [];
    if (isCJK) {
      let i = 0;
      while (i < text.length) {
        let matched = null;
        for (const lw of longWords) {
          if (text.startsWith(lw, i)) { matched = lw; break; }
        }
        if (matched) {
          tokens.push({ text: matched, isLong: true, weight: matched.length * 1.45 });
          i += matched.length;
        } else {
          tokens.push({ text: text[i], isLong: false, weight: 1 });
          i += 1;
        }
      }
    } else {
      const parts = text.split(/(\s+)/);
      parts.forEach(part => {
        if (!part) return;
        const clean = part.trim().toLowerCase().replace(/[^a-z]/g, '');
        const isLong = longWords.some(lw => lw.toLowerCase() === clean);
        tokens.push({
          text: part,
          isLong,
          weight: /^\s+$/.test(part) ? 0.15 : (isLong ? part.length * 1.4 : part.length)
        });
      });
    }
    const total = tokens.reduce((sum, t) => sum + t.weight, 0) || 1;
    let acc = 0;
    return tokens.map(tk => {
      const start = acc / total;
      acc += tk.weight;
      return { ...tk, start, end: acc / total };
    });
  }

  function escapeHtml(str) {
    return String(str).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  }

  function renderTokensHTML(line, cls = 'yrc-word') {
    if (line.type === 'interlude') {
      return `<div class="interlude-dots" aria-label="间奏">
        <span class="interlude-dot"></span>
        <span class="interlude-dot"></span>
        <span class="interlude-dot"></span>
      </div>`;
    }
    return tokenizeLine(line.main, line.longWords || []).map(tk =>
      `<span class="${cls}" data-start="${tk.start.toFixed(4)}" data-end="${tk.end.toFixed(4)}" data-long="${tk.isLong ? '1' : '0'}">${escapeHtml(tk.text)}</span>`
    ).join('');
  }

  function updateInterludeDots(containerEl, progress, isActive) {
    const dots = containerEl.querySelectorAll('.interlude-dot');
    if (dots.length !== 3) return false;
    const nowPulse = performance.now() * 0.004;
    dots.forEach((dot, i) => {
      const threshold = (i + 1) / 3;
      const segStart = i / 3;
      const segProg = Math.max(0, Math.min(1, (progress - segStart) / (1 / 3)));
      if (!isActive || progress >= threshold) {
        dot.style.opacity = isActive ? '0.18' : '0.22';
        dot.style.transform = 'scale(0.72)';
        dot.style.boxShadow = 'none';
      } else if (progress >= segStart) {
        const breath = 0.88 + Math.sin(nowPulse + i) * 0.14;
        dot.style.opacity = String((1 - segProg * 0.5).toFixed(2));
        dot.style.transform = `scale(${(1.08 * breath).toFixed(2)})`;
        dot.style.boxShadow = '0 0 12px var(--accent)';
      } else {
        dot.style.opacity = '0.68';
        dot.style.transform = 'scale(0.96)';
        dot.style.boxShadow = '0 0 6px rgba(255,255,255,0.22)';
      }
    });
    return true;
  }

  function updateWordSweep(containerEl, progress, isActive, cls = 'yrc-word') {
    if (!containerEl) return;
    if (updateInterludeDots(containerEl, progress, isActive)) return;
    const words = containerEl.querySelectorAll(`.${cls}`);
    words.forEach(w => {
      if (!isActive || state.renderMode !== 'yrc') {
        w.style.setProperty('--w-prog', isActive ? '100%' : '0%');
        w.classList.remove('is-long-glow');
        return;
      }
      const s = parseFloat(w.dataset.start);
      const e = parseFloat(w.dataset.end);
      const wp = Math.max(0, Math.min(1, (progress - s) / Math.max(0.01, e - s)));
      w.style.setProperty('--w-prog', `${(wp * 100).toFixed(1)}%`);
      const isLong = w.dataset.long === '1';
      w.classList.toggle('is-long-glow', isLong && wp > 0.08 && wp < 0.96);
    });
  }

  function applyLineSweep(el, progress) {
    if (!el) return;
    if (state.renderMode === 'yrc') {
      el.classList.add('yrc-active-text');
      el.style.setProperty('--yrc-progress', `${(progress * 100).toFixed(1)}%`);
    } else {
      el.classList.remove('yrc-active-text');
      el.style.removeProperty('--yrc-progress');
    }
  }

  function softSwap(el, applyFn, cls, instant = false) {
    if (!el) return;
    clearTimeout(el._swapTimer);
    if (instant || !el.dataset.inited) {
      el.dataset.inited = '1';
      applyFn();
      el.classList.remove(cls);
      return;
    }
    el.classList.add(cls);
    el._swapTimer = setTimeout(() => {
      applyFn();
      el.classList.remove(cls);
    }, 135);
  }

  /* ---------------------------------------------------------
     Build Dynamic Control Dock Options
     --------------------------------------------------------- */
  function buildDockControls() {
    const makeStyleBtn = (s) => {
      const btn = document.createElement('button');
      btn.className = 'style-card-btn';
      btn.dataset.style = s.id;
      btn.innerHTML = `<span>${s.short}</span><span class="style-badge">${s.badge}</span>`;
      btn.addEventListener('click', () => setStyle(s.id));
      return btn;
    };
    STYLES.forEach(s => {
      if (s.group === 'core') els.styleGridCore.appendChild(makeStyleBtn(s));
      else els.styleGridCreative.appendChild(makeStyleBtn(s));
    });

    WIDGET_LAYOUTS.forEach(l => {
      const btn = document.createElement('button');
      btn.className = 'ctrl-btn wlayout-btn';
      btn.dataset.wlayout = l.id;
      btn.textContent = l.name;
      btn.addEventListener('click', () => setWidgetLayout(l.id));
      els.widgetLayoutGrid.appendChild(btn);
    });

    WIDGET_SURFACES.forEach(s => {
      const btn = document.createElement('button');
      btn.className = 'ctrl-btn wsurface-btn';
      btn.dataset.wsurface = s.id;
      btn.textContent = s.name;
      btn.addEventListener('click', () => setWidgetSurface(s.id));
      els.widgetSurfaceGrid.appendChild(btn);
    });

    WALLPAPERS.forEach(wp => {
      const btn = document.createElement('button');
      btn.className = 'ctrl-btn wp-btn';
      btn.dataset.wp = wp.id;
      btn.textContent = wp.name;
      btn.addEventListener('click', () => setWallpaper(wp.id));
      els.wpGrid.appendChild(btn);
    });
  }

  /* ---------------------------------------------------------
     Host DOM Builders (All 7 Styles Supported on Both Hosts)
     --------------------------------------------------------- */
  function buildHostDOM(hostKey) {
    const stageEl = hostKey === 'bar' ? els.barStage : els.widgetStage;
    const host = hosts[hostKey];
    const track = getTrack();
    const style = state.styleId;

    host.lastStyle = style;
    host.lastTrack = state.trackIdx;
    host.lastLine = -1;
    host.topText = '';
    host.bottomText = '';
    host.springs = track.lines.map(() => ({ y: 0, vy: 0, targetY: 0, delayUntil: 0, scale: 0.96 }));

    const alignCls = `align-${state.align}`;
    const plainCls = state.renderMode === 'lrc' ? 'lrc-plain' : '';

    if (style === 'dual') {
      stageEl.innerHTML = `<div class="style-dual ${plainCls}">
        <div class="dual-slot top text-shadow truncate" data-role="dual-top"></div>
        <div class="dual-slot bottom text-shadow truncate" data-role="dual-bottom"></div>
      </div>`;
    } else if (style === 'focus') {
      stageEl.innerHTML = `<div class="style-focus ${alignCls} ${plainCls}">
        <div class="focus-box ${alignCls}" data-role="focus-box">
          <div class="focus-main text-shadow" data-role="focus-main"></div>
          <div class="focus-sub text-shadow" data-role="focus-sub"></div>
        </div>
      </div>`;
    } else if (style === 'fluid') {
      const linesHtml = track.lines.map((line, i) => `
        <div class="fluid-line ${line.duet ? 'is-duet' : ''}" data-idx="${i}">
          <div class="fluid-main text-shadow">${renderTokensHTML(line)}</div>
          ${line.bg ? `<div class="bg-vocal-text text-shadow">${escapeHtml(line.bg)}</div>` : ''}
          <div class="fluid-sub text-shadow ${state.showSub ? '' : 'hidden'}">${escapeHtml(line.sub || '')}</div>
        </div>
      `).join('');
      stageEl.innerHTML = `<div class="style-fluid ${plainCls}">
        <div class="fluid-track ${alignCls}" data-role="fluid-track">${linesHtml}</div>
      </div>`;
      stageEl.querySelectorAll('.fluid-line').forEach(item => {
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          const idx = Number(item.dataset.idx);
          seekTo(track.lines[idx].t + 0.02);
        });
      });
    } else if (style === 'kinetic') {
      stageEl.innerHTML = `<div class="style-kinetic ${alignCls} ${plainCls}">
        <div class="kinetic-prev text-shadow truncate" data-role="kinetic-prev"></div>
        <div class="kinetic-active text-shadow" data-role="kinetic-active"></div>
        <div class="kinetic-sub text-shadow" data-role="kinetic-sub"></div>
      </div>`;
    } else if (style === 'editorial') {
      const colsHtml = track.lines.map((line, i) => `
        <div class="editorial-col" data-idx="${i}">
          <div class="editorial-main text-shadow">${renderTokensHTML(line, 'editorial-word')}</div>
          ${state.showSub && line.sub ? `<div class="editorial-sub">${escapeHtml(line.sub)}</div>` : ''}
        </div>
      `).join('');
      stageEl.innerHTML = `<div class="style-editorial ${plainCls}">
        <div class="editorial-track" data-role="editorial-track">
          <div class="editorial-seal">${escapeHtml(track.seal || track.title.slice(0, 2))}</div>
          ${colsHtml}
        </div>
      </div>`;
      stageEl.querySelectorAll('.editorial-col').forEach(item => {
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          const idx = Number(item.dataset.idx);
          seekTo(track.lines[idx].t + 0.02);
        });
      });
    } else if (style === 'vinyl_ribbon') {
      const showRibbonPlay = hostKey === 'widget' && state.widgetShowControls;
      stageEl.innerHTML = `<div class="style-vinyl-ribbon ${plainCls}">
        <div class="ribbon-disc-wrap">
          <div class="ribbon-pulse ${state.isPlaying ? '' : 'is-paused'}" data-role="ribbon-pulse"></div>
          <div class="ribbon-disc ${state.isPlaying ? '' : 'is-paused'}" data-role="ribbon-disc">
            <div class="ribbon-disc-core" style="background:${track.artGradient};">
              <div class="ribbon-disc-hole"></div>
            </div>
          </div>
        </div>
        <div class="ribbon-center">
          <div class="ribbon-main text-shadow truncate" data-role="ribbon-main"></div>
          <div class="ribbon-sub text-shadow truncate" data-role="ribbon-sub"></div>
        </div>
        <div class="ribbon-right">
          <div class="ribbon-ring">
            <svg viewBox="0 0 34 34">
              <circle class="ribbon-ring-bg" cx="17" cy="17" r="14"></circle>
              <circle class="ribbon-ring-fg" data-role="ribbon-ring" cx="17" cy="17" r="14"
                stroke-dasharray="${RING_CIRCUMFERENCE.toFixed(2)}" stroke-dashoffset="${RING_CIRCUMFERENCE.toFixed(2)}"></circle>
            </svg>
            <span class="ribbon-ring-time font-mono" data-role="ribbon-time">00</span>
          </div>
          ${showRibbonPlay ? `<button class="ctrl-btn active ribbon-play" data-role="ribbon-play" title="播放 / 暂停">
            <svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor"><path d="${state.isPlaying ? 'M6 19h4V5H6v14zm8-14v14h4V5h-4z' : 'M8 5v14l11-7z'}"/></svg>
          </button>` : ''}
        </div>
      </div>`;
      const playBtn = stageEl.querySelector('[data-role="ribbon-play"]');
      if (playBtn) {
        playBtn.addEventListener('click', (e) => {
          e.stopPropagation();
          setPlayState(!state.isPlaying);
        });
      }
    } else if (style === 'cinema') {
      stageEl.innerHTML = `<div class="style-cinema ${plainCls}">
        <div class="cinema-main truncate" data-role="cinema-main" style="max-width:100%;"></div>
        <div class="cinema-sub truncate" data-role="cinema-sub" style="max-width:100%;"></div>
        <div class="cinema-horizon">
          <div class="cinema-horizon-fill" data-role="cinema-fill"></div>
        </div>
      </div>`;
    }

    applyHostFontSize(hostKey);
  }

  function applyHostFontSize(hostKey) {
    const stageEl = hostKey === 'bar' ? els.barStage : els.widgetStage;
    const isBg = hostKey === 'bar' && state.barLayer === 'background';
    const base = hostKey === 'widget' ? Math.max(16, state.fontSize - 3) : (isBg ? state.fontSize + 6 : state.fontSize);

    const setSize = (sel, px) => {
      stageEl.querySelectorAll(sel).forEach(el => { el.style.fontSize = `${px}px`; });
    };
    setSize('.dual-slot', base);
    setSize('.focus-main', base + 2);
    setSize('.fluid-main', Math.max(16, base - (hostKey === 'widget' ? 2 : 0)));
    setSize('.kinetic-active', base + 2);
    setSize('.editorial-main', Math.max(18, base - 1));
    setSize('.ribbon-main', Math.max(15, base - 4));
    setSize('.cinema-main', base + 2);
  }

  /* ---------------------------------------------------------
     Update Host Visuals (60fps friendly)
     --------------------------------------------------------- */
  function updateHost(hostKey, info, forceRecenter) {
    const host = hosts[hostKey];
    const stageEl = hostKey === 'bar' ? els.barStage : els.widgetStage;
    if (host.lastStyle !== state.styleId || host.lastTrack !== state.trackIdx) {
      buildHostDOM(hostKey);
    }

    const { idx, lineProgress, line, nextLine, prevLine } = info;
    const track = getTrack();
    const lineChanged = idx !== host.lastLine || forceRecenter;
    host.lastLine = idx;

    const style = state.styleId;
    const curText = line.type === 'interlude' ? '··· 间奏 ···' : line.main;
    const nextText = nextLine ? (nextLine.type === 'interlude' ? '··· 间奏 ···' : nextLine.main) : '···';
    const hasSub = state.showSub && Boolean(line.sub);
    const pct = track.duration > 0 ? state.currentTime / track.duration : 0;

    if (style === 'dual') {
      const topEl = stageEl.querySelector('[data-role="dual-top"]');
      const botEl = stageEl.querySelector('[data-role="dual-bottom"]');
      const isEven = idx % 2 === 0;
      const desiredTop = isEven ? curText : nextText;
      const desiredBot = isEven ? nextText : curText;
      if (desiredTop !== host.topText || forceRecenter) {
        host.topText = desiredTop;
        softSwap(topEl, () => { topEl.textContent = desiredTop; }, 'is-swap', forceRecenter);
      }
      if (desiredBot !== host.bottomText || forceRecenter) {
        host.bottomText = desiredBot;
        softSwap(botEl, () => { botEl.textContent = desiredBot; }, 'is-swap', forceRecenter);
      }
      const activeEl = isEven ? topEl : botEl;
      const idleEl = isEven ? botEl : topEl;
      if (activeEl && idleEl) {
        activeEl.style.opacity = '1';
        idleEl.style.opacity = '0.38';
        idleEl.classList.remove('yrc-active-text');
        applyLineSweep(activeEl, lineProgress);
      }
    } else if (style === 'focus') {
      const box = stageEl.querySelector('[data-role="focus-box"]');
      const mainEl = stageEl.querySelector('[data-role="focus-main"]');
      const subEl = stageEl.querySelector('[data-role="focus-sub"]');
      if (lineChanged) {
        softSwap(box, () => {
          mainEl.innerHTML = renderTokensHTML(line);
          subEl.textContent = hasSub ? line.sub : `Next · ${nextText}`;
          subEl.style.opacity = hasSub ? '1' : '0.62';
        }, 'is-swap', forceRecenter);
      }
      updateWordSweep(mainEl, lineProgress, true);
    } else if (style === 'fluid') {
      const trackEl = stageEl.querySelector('[data-role="fluid-track"]');
      const viewportEl = stageEl.querySelector('.style-fluid');
      if (!trackEl || !viewportEl) return;
      const items = trackEl.children;
      const now = performance.now();

      let targetY = null;
      if (lineChanged && items[idx] && viewportEl.clientHeight > 0) {
        const anchorY = viewportEl.clientHeight * 0.40;
        targetY = anchorY - (items[idx].offsetTop + items[idx].offsetHeight / 2);
      }
      for (let i = 0; i < items.length; i++) {
        const item = items[i];
        const mainEl = item.querySelector('.fluid-main');
        const dist = Math.abs(i - idx);
        const sp = host.springs[i];
        if (i === idx) {
          item.classList.add('is-active');
          item.style.opacity = '1';
          item.style.filter = 'blur(0px)';
          mainEl.style.textShadow = 'var(--active-glow), var(--lyric-shadow)';
          if (sp) sp.scale = 1.04;
          updateWordSweep(mainEl, lineProgress, true);
        } else {
          item.classList.remove('is-active');
          mainEl.style.textShadow = 'var(--lyric-shadow)';
          item.style.opacity = String(dist === 1 ? 0.44 : dist === 2 ? 0.22 : 0.10);
          item.style.filter = `blur(${dist === 1 ? 0.7 : dist === 2 ? 1.5 : 2.3}px)`;
          if (sp) sp.scale = 0.96;
          updateWordSweep(mainEl, 0, false);
        }
        if (sp && targetY !== null) {
          sp.targetY = targetY;
          if (forceRecenter) {
            sp.y = targetY; sp.vy = 0; sp.delayUntil = 0;
          } else {
            sp.delayUntil = now + Math.min(260, dist * 42);
          }
        }
      }
    } else if (style === 'kinetic') {
      const prevEl = stageEl.querySelector('[data-role="kinetic-prev"]');
      const activeEl = stageEl.querySelector('[data-role="kinetic-active"]');
      const subEl = stageEl.querySelector('[data-role="kinetic-sub"]');
      if (lineChanged) {
        prevEl.textContent = prevLine ? (prevLine.type === 'interlude' ? '···' : prevLine.main) : '';
        if (line.type === 'interlude') {
          activeEl.innerHTML = renderTokensHTML(line);
        } else {
          const tokens = tokenizeLine(line.main, line.longWords || []);
          activeEl.innerHTML = tokens.map(tk =>
            `<span class="kinetic-word ${tk.isLong ? 'is-long' : ''}" data-start="${tk.start.toFixed(4)}" data-end="${tk.end.toFixed(4)}">${escapeHtml(tk.text)}</span>`
          ).join('');
        }
        subEl.textContent = hasSub ? line.sub : '';
        subEl.classList.toggle('hidden', !hasSub);
      }
      if (!updateInterludeDots(activeEl, lineProgress, true)) {
        activeEl.querySelectorAll('.kinetic-word').forEach(w => {
          const s = parseFloat(w.dataset.start);
          const e = parseFloat(w.dataset.end);
          const isCurrent = lineProgress >= s && lineProgress <= e;
          const isSung = lineProgress > e;
          w.classList.toggle('is-current', state.renderMode === 'yrc' ? isCurrent : lineProgress > 0.05);
          w.classList.toggle('is-sung', state.renderMode === 'yrc' ? isSung : true);
        });
      }
    } else if (style === 'editorial') {
      const cols = stageEl.querySelectorAll('.editorial-col');
      cols.forEach((col, i) => {
        const dist = Math.abs(i - idx);
        const visible = dist <= 1;
        col.classList.toggle('hidden', !visible);
        col.classList.toggle('is-active', i === idx);
        col.classList.toggle('is-near', dist === 1);
        col.classList.toggle('is-far', dist > 1);
        const mainEl = col.querySelector('.editorial-main');
        updateWordSweep(mainEl, i === idx ? lineProgress : 0, i === idx, 'editorial-word');
      });
    } else if (style === 'vinyl_ribbon') {
      const mainEl = stageEl.querySelector('[data-role="ribbon-main"]');
      const subEl = stageEl.querySelector('[data-role="ribbon-sub"]');
      const ringEl = stageEl.querySelector('[data-role="ribbon-ring"]');
      const timeEl = stageEl.querySelector('[data-role="ribbon-time"]');
      if (lineChanged) {
        mainEl.innerHTML = renderTokensHTML(line);
        subEl.textContent = hasSub ? line.sub : `${track.title} · ${track.artist}`;
      }
      updateWordSweep(mainEl, lineProgress, true);
      if (ringEl) ringEl.style.strokeDashoffset = (RING_CIRCUMFERENCE * (1 - pct)).toFixed(2);
      if (timeEl) timeEl.textContent = String(Math.floor(state.currentTime)).padStart(2, '0');
    } else if (style === 'cinema') {
      const mainEl = stageEl.querySelector('[data-role="cinema-main"]');
      const subEl = stageEl.querySelector('[data-role="cinema-sub"]');
      const fillEl = stageEl.querySelector('[data-role="cinema-fill"]');
      if (lineChanged) {
        mainEl.textContent = curText;
        subEl.textContent = hasSub ? line.sub : `${track.title} — ${track.artist}`;
      }
      applyLineSweep(mainEl, lineProgress);
      if (fillEl) fillEl.style.width = `${(pct * 100).toFixed(2)}%`;
    }
  }

  function stepSprings(hostKey, dt, now) {
    if (state.styleId !== 'fluid') return;
    const stageEl = hostKey === 'bar' ? els.barStage : els.widgetStage;
    const trackEl = stageEl.querySelector('[data-role="fluid-track"]');
    if (!trackEl) return;
    const items = trackEl.children;
    const list = hosts[hostKey].springs;
    const stiffness = 138;
    const damping = 18.8;
    for (let i = 0; i < items.length; i++) {
      const sp = list[i];
      if (!sp) continue;
      if (now >= sp.delayUntil) {
        const force = (sp.targetY - sp.y) * stiffness;
        const accel = force - sp.vy * damping;
        sp.vy += accel * dt;
        sp.y += sp.vy * dt;
        if (Math.abs(sp.targetY - sp.y) < 0.08 && Math.abs(sp.vy) < 0.08) {
          sp.y = sp.targetY;
          sp.vy = 0;
        }
      }
      items[i].style.transform = `translate3d(0, ${sp.y.toFixed(2)}px, 0) scale(${sp.scale})`;
    }
  }

  /* ---------------------------------------------------------
     Layout Geometry (Carrier A mimics Desktop Spectrum)
     --------------------------------------------------------- */
  function applyBarLayout() {
    const meta = getStyleMeta();
    const isBg = state.barLayer === 'background';
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const taskbarH = 44;

    els.barWrapper.classList.toggle('layer-floating', !isBg);
    els.barWrapper.classList.toggle('layer-background', isBg);
    els.barWrapper.classList.toggle('is-drag-unlocked', state.barDragUnlocked);

    const presets = isBg ? meta.bg : meta.bar;
    let w = presets.standard[0];
    let h = presets.standard[1];
    if (state.barWidth === 'half') {
      w = Math.round(Math.max(presets.half[0], vw * 0.48));
      h = presets.half[1];
    } else if (state.barWidth === 'full') {
      w = Math.max(360, vw - 48);
      h = state.styleId === 'editorial' ? Math.min(460, vh - 180) : presets.standard[1];
    }
    if (state.barCustomSize && state.barAnchor === 'floating') {
      w = state.barCustomSize.w;
      h = state.barCustomSize.h;
    }

    let left = Math.round((vw - w) / 2);
    let top = Math.round((vh - taskbarH - h) / 2);

    if (state.styleId === 'editorial' && state.barAnchor !== 'floating') {
      left = 44;
      top = Math.round((vh - taskbarH - h) / 2);
    } else if (state.barAnchor === 'above_taskbar') {
      top = vh - taskbarH - h - 18;
    } else if (state.barAnchor === 'screen_bottom') {
      top = vh - taskbarH - h - 2;
    } else if (state.barAnchor === 'floating' && state.barCustomPos) {
      left = Math.max(8, Math.min(vw - w - 8, state.barCustomPos.x));
      top = Math.max(76, Math.min(vh - taskbarH - h - 8, state.barCustomPos.y));
    } else if (state.carrier === 'compare') {
      top = 112;
      left = Math.max(24, Math.round((vw - w - 300) / 2));
    }

    els.barWrapper.style.width = `${w}px`;
    els.barWrapper.style.height = `${h}px`;
    els.barWrapper.style.left = `${left}px`;
    els.barWrapper.style.top = `${top}px`;

    applyHostFontSize('bar');
    updateAllVisuals(true);
  }

  function applyWidgetLayout() {
    const meta = getStyleMeta();
    const layout = state.widgetLayout;
    const isSplit = layout === 'split';
    const isVinyl = layout === 'vinyl';
    const hasSidebar = isSplit || isVinyl;

    els.widgetSidebar.classList.toggle('hidden', !hasSidebar);
    els.widgetHeader.classList.toggle('hidden', hasSidebar);
    els.widgetCoverBox.classList.toggle('hidden', !isSplit);
    els.widgetTurntableBox.classList.toggle('hidden', !isVinyl);
    els.widgetSideControls.classList.toggle('hidden', !(hasSidebar && state.widgetShowControls));
    els.widgetBottomDeck.classList.toggle('hidden', !(!hasSidebar && state.widgetShowControls));
    els.widgetProgressRail.classList.toggle('hidden', state.widgetShowControls);

    els.widgetCard.classList.remove('surface-glass', 'surface-liquid', 'surface-borderless');
    const surface = layout === 'borderless' ? 'borderless' : state.widgetSurface;
    els.widgetCard.classList.add(`surface-${surface}`);

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const taskbarH = 44;
    let [w, h] = meta.widget[layout] || meta.widget.card;
    if (state.widgetShowControls && !state.widgetCustomSize) {
      h += hasSidebar ? 36 : 64;
    }
    if (state.widgetCustomSize) {
      w = state.widgetCustomSize.w;
      h = state.widgetCustomSize.h;
    }
    let left = state.carrier === 'compare' ? Math.max(24, Math.round((vw - w - 310) / 2)) : Math.round((vw - w - 260) / 2);
    let top = state.carrier === 'compare' ? Math.max(280, vh - taskbarH - h - 26) : Math.round((vh - taskbarH - h) / 2);
    if (state.widgetCustomPos) {
      left = Math.max(8, Math.min(vw - w - 8, state.widgetCustomPos.x));
      top = Math.max(76, Math.min(vh - taskbarH - h - 8, state.widgetCustomPos.y));
    }

    els.widgetWrapper.style.width = `${w}px`;
    els.widgetWrapper.style.height = `${h}px`;
    els.widgetWrapper.style.left = `${left}px`;
    els.widgetWrapper.style.top = `${top}px`;

    const layoutObj = WIDGET_LAYOUTS.find(l => l.id === layout);
    const surfObj = WIDGET_SURFACES.find(s => s.id === surface);
    els.wtbLayout.textContent = layoutObj ? layoutObj.name : layout;
    els.wtbSurface.textContent = surfObj ? surfObj.name : surface;

    applyHostFontSize('widget');
    updateAllVisuals(true);
  }

  /* ---------------------------------------------------------
     Track Metadata & Shared UI Sync
     --------------------------------------------------------- */
  function syncTrackMeta() {
    const track = getTrack();
    document.documentElement.style.setProperty('--accent', track.accent);
    document.documentElement.style.setProperty('--accent-2', track.glowColors[1]);

    els.islandTitle.textContent = track.title;
    els.islandArtist.textContent = track.artist;
    els.islandArt.style.background = track.artGradient;

    els.widgetMiniArt.style.background = track.artGradient;
    els.widgetHeaderTitle.textContent = track.title;
    els.widgetHeaderArtist.textContent = track.artist;
    els.widgetCoverBox.style.background = track.artGradient;
    els.widgetTurntableLabel.style.background = track.artGradient;
    els.widgetSideTitle.textContent = track.title;
    els.widgetSideArtist.textContent = track.artist;
    els.widgetAmbientGlow.style.background =
      `radial-gradient(circle at 20% 20%, ${track.glowColors[0]}, transparent 58%), radial-gradient(circle at 80% 80%, ${track.glowColors[1]}, transparent 58%)`;
  }

  function updateAllVisuals(forceRecenter = false) {
    const track = getTrack();
    const effective = Math.max(0, Math.min(track.duration, state.currentTime + state.offsetSec));
    const info = getActiveLineInfo(effective);

    const curStr = formatTime(state.currentTime);
    const durStr = formatTime(track.duration);
    const pct = `${(state.currentTime / track.duration) * 100}%`;
    els.islandTime.textContent = `${curStr} / ${durStr}`;
    els.islandProgressFill.style.width = pct;
    els.widgetTimeBadge.textContent = curStr;
    els.widgetProgressFill.style.width = pct;
    els.wsScrubFill.style.width = pct;
    els.wbScrubFill.style.width = pct;
    els.wsCurTime.textContent = curStr;
    els.wsDurTime.textContent = durStr;
    els.wbCurTime.textContent = curStr;
    els.wbDurTime.textContent = durStr;

    if (!els.barWrapper.classList.contains('hidden')) updateHost('bar', info, forceRecenter);
    if (!els.widgetWrapper.classList.contains('hidden')) updateHost('widget', info, forceRecenter);
  }

  /* ---------------------------------------------------------
     Simulated Aurora Curtain Desktop Spectrum Canvas
     --------------------------------------------------------- */
  const specCtx = els.spectrumCanvas.getContext('2d');
  const specBars = new Array(64).fill(0.08);

  function resizeSpectrumCanvas() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    els.spectrumCanvas.width = Math.floor(window.innerWidth * dpr);
    els.spectrumCanvas.height = Math.floor(180 * dpr);
    specCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  function drawSpectrum(now) {
    const w = window.innerWidth;
    const h = 180;
    specCtx.clearRect(0, 0, w, h);
    if (!state.showSpectrum) return;

    const track = getTrack();
    const t = now * 0.0022;
    const n = specBars.length;
    for (let i = 0; i < n; i++) {
      const centerDist = Math.abs(i / (n - 1) - 0.5) * 2;
      const env = Math.max(0.18, 1 - centerDist * centerDist * 0.72);
      const target = state.isPlaying
        ? (0.14 + 0.34 * Math.abs(Math.sin(t + i * 0.31)) + 0.24 * Math.abs(Math.cos(t * 1.45 - i * 0.17))) * env
        : 0.05 * env;
      specBars[i] += (target - specBars[i]) * (state.isPlaying ? 0.16 : 0.06);
    }

    const grad = specCtx.createLinearGradient(0, h * 0.22, 0, h);
    grad.addColorStop(0, `${track.glowColors[0]}77`);
    grad.addColorStop(0.55, `${track.glowColors[1]}44`);
    grad.addColorStop(1, 'transparent');

    specCtx.beginPath();
    specCtx.moveTo(0, h);
    for (let i = 0; i < n; i++) {
      const x = (i / (n - 1)) * w;
      const y = h - specBars[i] * (h * 0.78);
      if (i === 0) specCtx.lineTo(x, y);
      else {
        const px = ((i - 1) / (n - 1)) * w;
        const py = h - specBars[i - 1] * (h * 0.78);
        const mx = (px + x) / 2;
        specCtx.quadraticCurveTo(px, py, mx, (py + y) / 2);
      }
    }
    specCtx.lineTo(w, h);
    specCtx.closePath();
    specCtx.fillStyle = grad;
    specCtx.fill();

    // Soft top crest glow line
    specCtx.beginPath();
    for (let i = 0; i < n; i++) {
      const x = (i / (n - 1)) * w;
      const y = h - specBars[i] * (h * 0.78);
      if (i === 0) specCtx.moveTo(x, y);
      else specCtx.lineTo(x, y);
    }
    specCtx.strokeStyle = `${track.glowColors[0]}aa`;
    specCtx.lineWidth = 1.6;
    specCtx.stroke();
  }

  /* ---------------------------------------------------------
     60fps Loop
     --------------------------------------------------------- */
  function tick(now) {
    const dt = Math.min(0.05, (now - state.lastFrameTime) / 1000);
    state.lastFrameTime = now;

    if (state.isPlaying) {
      const track = getTrack();
      state.currentTime += dt;
      if (state.currentTime >= track.duration) state.currentTime = 0;
      updateAllVisuals(false);
      els.islandWaveBars.forEach((bar, i) => {
        bar.style.height = `${(4 + Math.abs(Math.sin(now * 0.008 + i * 1.4)) * 8.5).toFixed(1)}px`;
      });
    } else {
      els.islandWaveBars.forEach(bar => { bar.style.height = '3px'; });
    }

    if (!els.barWrapper.classList.contains('hidden')) stepSprings('bar', dt, now);
    if (!els.widgetWrapper.classList.contains('hidden')) stepSprings('widget', dt, now);
    drawSpectrum(now);

    requestAnimationFrame(tick);
  }

  /* ---------------------------------------------------------
     Setters
     --------------------------------------------------------- */
  function setPlayState(playing) {
    state.isPlaying = playing;
    els.iconPause.classList.toggle('hidden', !playing);
    els.iconPlay.classList.toggle('hidden', playing);
    els.islandArt.classList.toggle('is-paused', !playing);
    els.widgetTurntableDisc.classList.toggle('is-paused', !playing);
    els.widgetTurntableArm.classList.toggle('is-paused', !playing);
    document.querySelectorAll('[data-role="ribbon-disc"], [data-role="ribbon-pulse"]').forEach(el => {
      el.classList.toggle('is-paused', !playing);
    });
    const iconPath = playing ? 'M6 19h4V5H6v14zm8-14v14h4V5h-4z' : 'M8 5v14l11-7z';
    document.querySelectorAll('[data-role="ribbon-play"] path, #ws-play path, #wb-play path').forEach(p => {
      p.setAttribute('d', iconPath);
    });
  }

  function setCarrier(carrier) {
    state.carrier = carrier;
    document.querySelectorAll('.carrier-btn').forEach(b => b.classList.toggle('active', b.dataset.carrier === carrier));
    const showBar = carrier === 'bar' || carrier === 'compare';
    const showWidget = carrier === 'widget' || carrier === 'compare';
    els.barWrapper.classList.toggle('hidden', !showBar);
    els.widgetWrapper.classList.toggle('hidden', !showWidget);
    els.sectionBarOpts.classList.toggle('hidden', !showBar);
    els.sectionWidgetOpts.classList.toggle('hidden', !showWidget);
    state.barCustomPos = null;
    state.widgetCustomPos = null;
    applyBarLayout();
    applyWidgetLayout();
  }

  function setStyle(styleId) {
    state.styleId = styleId;
    state.barCustomSize = null;
    state.widgetCustomSize = null;
    const meta = getStyleMeta();
    document.querySelectorAll('.style-card-btn').forEach(b => b.classList.toggle('active', b.dataset.style === styleId));
    els.styleDesc.textContent = `${meta.name}：${meta.desc}`;
    els.btbStyle.textContent = meta.short;
    hosts.bar.lastStyle = null;
    hosts.widget.lastStyle = null;
    applyBarLayout();
    applyWidgetLayout();
    showToast(`已切换为「${meta.name}」`);
  }

  function setBarLayer(layer) {
    state.barLayer = layer;
    document.querySelectorAll('.layer-btn').forEach(b => b.classList.toggle('active', b.dataset.layer === layer));
    els.btbLayer.textContent = layer === 'floating' ? '悬浮置顶' : '桌面背景层';
    els.btbLayer.classList.toggle('active', layer === 'background');
    applyBarLayout();
    showToast(layer === 'floating' ? '歌词栏：悬浮置顶（位于工作窗口上方）' : '歌词栏：桌面背景层（被工作窗口遮挡）');
  }

  function setBarAnchor(anchor) {
    state.barAnchor = anchor;
    if (anchor !== 'floating') state.barCustomPos = null;
    document.querySelectorAll('.anchor-btn').forEach(b => b.classList.toggle('active', b.dataset.anchor === anchor));
    applyBarLayout();
  }

  function setBarWidth(width) {
    state.barWidth = width;
    state.barCustomSize = null;
    document.querySelectorAll('.width-btn').forEach(b => b.classList.toggle('active', b.dataset.width === width));
    applyBarLayout();
  }

  function setBarDragUnlocked(unlocked) {
    state.barDragUnlocked = unlocked;
    els.optUnlockBtn.classList.toggle('active', unlocked);
    els.btbUnlock.classList.toggle('active', unlocked);
    els.optUnlockBtn.textContent = unlocked ? '锁定布局' : '解锁布局';
    els.btbUnlock.textContent = unlocked ? '已解锁' : '解锁';
    els.barWrapper.classList.toggle('is-drag-unlocked', unlocked);
    if (unlocked) setBarAnchor('floating');
    showToast(unlocked ? '已解锁歌词栏布局 · 拖动移动 / 拖拽右下角缩放' : '已锁定歌词栏布局');
  }

  function setWidgetLayout(layout) {
    state.widgetLayout = layout;
    state.widgetCustomSize = null;
    document.querySelectorAll('.wlayout-btn').forEach(b => b.classList.toggle('active', b.dataset.wlayout === layout));
    applyWidgetLayout();
  }

  function setWidgetSurface(surface) {
    state.widgetSurface = surface;
    document.querySelectorAll('.wsurface-btn').forEach(b => b.classList.toggle('active', b.dataset.wsurface === surface));
    applyWidgetLayout();
  }

  function setWidgetShowControls(enabled) {
    state.widgetShowControls = enabled;
    const label = `音乐控件：${enabled ? '开' : '关'}`;
    els.optWidgetControlsBtn.classList.toggle('active', enabled);
    els.optWidgetControlsBtn.textContent = label;
    els.wtbControls.classList.toggle('active', enabled);
    els.wtbControls.textContent = label;
    hosts.widget.lastStyle = null;
    applyWidgetLayout();
    showToast(enabled ? '已显示桌面组件音乐控件' : '已隐藏桌面组件音乐控件（纯歌词模式）');
  }

  function setWallpaper(wpId) {
    state.wallpaper = wpId;
    document.querySelectorAll('.wp-btn').forEach(b => b.classList.toggle('active', b.dataset.wp === wpId));
    els.wpStarlight.classList.toggle('is-active', wpId === 'starlight');
    els.wpMidnight.classList.toggle('is-active', wpId === 'midnight');
    els.wpTwilight.classList.toggle('is-active', wpId === 'twilight');
    els.wpMist.classList.toggle('is-active', wpId === 'mist');
    els.html.setAttribute('data-theme', wpId === 'mist' ? 'light' : 'dark');
  }

  function setLocked(locked) {
    state.locked = locked;
    els.barWrapper.classList.toggle('is-locked', locked);
    els.widgetWrapper.classList.toggle('is-locked', locked);
    els.optLockBtn.classList.toggle('active', locked);
    els.btbLock.classList.toggle('active', locked);
    els.wtbLock.classList.toggle('active', locked);
    els.optLockBtn.textContent = locked ? '穿透：开' : '穿透：关';
    syncLockBanner();
    showToast(locked ? '已锁定鼠标穿透 · 按住 Alt 临时解锁' : '已解除鼠标穿透');
  }

  function setDodgeMode(enabled) {
    state.dodgeMode = enabled;
    els.optDodgeBtn.classList.toggle('active', enabled);
    els.btbDodge.classList.toggle('active', enabled);
    els.wtbDodge.classList.toggle('active', enabled);
    els.optDodgeBtn.textContent = enabled ? '避让：开' : '避让：关';
    updateDodge();
    syncLockBanner();
    showToast(enabled ? '已开启鼠标避让（按住 Alt 暂停）' : '已关闭鼠标避让');
  }

  function syncLockBanner() {
    const show = state.locked || state.dodgeMode;
    els.lockBanner.classList.toggle('hidden', !show);
    if (state.locked && state.dodgeMode) {
      els.lockBannerText.innerHTML = '穿透 + 避让已开 · 按住 <b>Alt</b> 暂停';
    } else if (state.locked) {
      els.lockBannerText.innerHTML = '已锁定穿透 · 按住 <b>Alt</b> 临时解锁';
    } else if (state.dodgeMode) {
      els.lockBannerText.innerHTML = '鼠标经过自动避让 · 按住 <b>Alt</b> 暂停';
    }
  }

  function updateDodge() {
    const check = (el) => {
      if (!state.dodgeMode || state.altHeld || el.classList.contains('hidden')) {
        el.classList.remove('is-dodged');
        return;
      }
      const r = el.getBoundingClientRect();
      const pad = 12;
      const hit = state.mouseX >= r.left - pad && state.mouseX <= r.right + pad &&
                  state.mouseY >= r.top - pad && state.mouseY <= r.bottom + pad;
      el.classList.toggle('is-dodged', hit);
    };
    check(els.barWrapper);
    check(els.widgetWrapper);
  }

  function adjustOffset(delta) {
    state.offsetSec = Math.round((state.offsetSec + delta) * 10) / 10;
    const sign = state.offsetSec > 0 ? '+' : '';
    els.offsetBadge.textContent = `偏移 ${sign}${state.offsetSec.toFixed(1)}s`;
    showToast(`歌词偏移：${sign}${state.offsetSec.toFixed(1)}s`);
    updateAllVisuals(true);
  }

  function seekTo(sec) {
    const track = getTrack();
    state.currentTime = Math.max(0, Math.min(track.duration - 0.1, sec));
    updateAllVisuals(true);
  }

  function switchTrack(dir) {
    state.trackIdx = (state.trackIdx + dir + TRACKS.length) % TRACKS.length;
    state.currentTime = 0;
    syncTrackMeta();
    buildHostDOM('bar');
    buildHostDOM('widget');
    updateAllVisuals(true);
  }

  function cycleAlign() {
    state.align = ALIGN_ORDER[(ALIGN_ORDER.indexOf(state.align) + 1) % ALIGN_ORDER.length];
    const lbl = ALIGN_LABEL[state.align];
    els.optAlignBtn.textContent = `对齐：${lbl}`;
    els.btbAlign.textContent = `${lbl}对齐`;
    buildHostDOM('bar');
    buildHostDOM('widget');
    updateAllVisuals(true);
  }

  function setFontSize(px) {
    state.fontSize = Math.max(16, Math.min(38, px));
    els.optFontSlider.value = String(state.fontSize);
    els.optFontVal.textContent = `${state.fontSize}px`;
    applyHostFontSize('bar');
    applyHostFontSize('widget');
    updateAllVisuals(true);
  }

  function setWorkWindowVisible(visible) {
    state.showWorkWindow = visible;
    els.workWindow.classList.toggle('hidden', !visible);
    els.envWindowBtn.classList.toggle('active', visible);
    if (visible) showToast('拖动模拟工作窗口，对比「悬浮置顶」与「背景歌词/桌面组件」');
  }

  /* ---------------------------------------------------------
     Drag & Resize with 8px Grid Snap + Esc Cancel
     --------------------------------------------------------- */
  let activeDragCancel = null;

  function makeDraggable(targetEl, handleEl, opts = {}) {
    let dragging = false;
    let startX = 0, startY = 0, origLeft = 0, origTop = 0;

    handleEl.addEventListener('mousedown', (e) => {
      if (opts.guard && !opts.guard()) return;
      if (e.target.closest('button') || e.target.closest('.resize-handle') || e.target.closest('.scrub-wrap') || e.target.closest('.fluid-line') || e.target.closest('.editorial-col')) return;
      dragging = true;
      const r = targetEl.getBoundingClientRect();
      origLeft = r.left; origTop = r.top;
      startX = e.clientX; startY = e.clientY;
      activeDragCancel = () => {
        dragging = false;
        targetEl.style.left = `${origLeft}px`;
        targetEl.style.top = `${origTop}px`;
        showToast('已取消拖动');
      };
      e.preventDefault();
    });

    window.addEventListener('mousemove', (e) => {
      if (!dragging) return;
      const nx = Math.round((origLeft + (e.clientX - startX)) / 8) * 8;
      const ny = Math.round((origTop + (e.clientY - startY)) / 8) * 8;
      const left = Math.max(8, Math.min(window.innerWidth - targetEl.offsetWidth - 8, nx));
      const top = Math.max(60, Math.min(window.innerHeight - targetEl.offsetHeight - 48, ny));
      targetEl.style.left = `${left}px`;
      targetEl.style.top = `${top}px`;
      if (opts.onMove) opts.onMove(left, top);
    });

    window.addEventListener('mouseup', () => {
      if (dragging) {
        dragging = false;
        activeDragCancel = null;
      }
    });
  }

  function makeResizable(targetEl, handleEl, minW, minH, onResize) {
    let resizing = false;
    let startX = 0, startY = 0, origW = 0, origH = 0;

    handleEl.addEventListener('mousedown', (e) => {
      resizing = true;
      const r = targetEl.getBoundingClientRect();
      origW = r.width; origH = r.height;
      startX = e.clientX; startY = e.clientY;
      activeDragCancel = () => {
        resizing = false;
        targetEl.style.width = `${origW}px`;
        targetEl.style.height = `${origH}px`;
        onResize(origW, origH);
        showToast('已取消缩放');
      };
      e.stopPropagation();
      e.preventDefault();
    });

    window.addEventListener('mousemove', (e) => {
      if (!resizing) return;
      const w = Math.max(minW, Math.min(window.innerWidth - 40, Math.round((origW + (e.clientX - startX)) / 8) * 8));
      const h = Math.max(minH, Math.min(window.innerHeight - 120, Math.round((origH + (e.clientY - startY)) / 8) * 8));
      targetEl.style.width = `${w}px`;
      targetEl.style.height = `${h}px`;
      onResize(w, h);
    });

    window.addEventListener('mouseup', () => {
      if (resizing) {
        resizing = false;
        activeDragCancel = null;
      }
    });
  }

  /* ---------------------------------------------------------
     Bind Events
     --------------------------------------------------------- */
  function bindEvents() {
    els.btnPlay.addEventListener('click', () => setPlayState(!state.isPlaying));
    els.btnPrev.addEventListener('click', () => switchTrack(-1));
    els.btnNext.addEventListener('click', () => switchTrack(1));
    els.wsPlay.addEventListener('click', () => setPlayState(!state.isPlaying));
    els.wsPrev.addEventListener('click', () => switchTrack(-1));
    els.wsNext.addEventListener('click', () => switchTrack(1));
    els.wbPlay.addEventListener('click', () => setPlayState(!state.isPlaying));
    els.wbPrev.addEventListener('click', () => switchTrack(-1));
    els.wbNext.addEventListener('click', () => switchTrack(1));

    const bindScrubber = (scrubEl) => {
      let scrubbing = false;
      const seekFromEvent = (e) => {
        const r = scrubEl.getBoundingClientRect();
        if (r.width <= 0) return;
        const ratio = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
        seekTo(ratio * getTrack().duration);
      };
      scrubEl.addEventListener('mousedown', (e) => {
        scrubbing = true;
        scrubEl.classList.add('is-scrubbing');
        e.stopPropagation();
        e.preventDefault();
        seekFromEvent(e);
      });
      window.addEventListener('mousemove', (e) => {
        if (!scrubbing) return;
        seekFromEvent(e);
      });
      window.addEventListener('mouseup', () => {
        if (!scrubbing) return;
        scrubbing = false;
        scrubEl.classList.remove('is-scrubbing');
      });
    };
    bindScrubber(els.wsScrub);
    bindScrubber(els.wbScrub);

    els.islandProgressWrap.addEventListener('click', (e) => {
      const r = els.islandProgressWrap.getBoundingClientRect();
      seekTo(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * getTrack().duration);
    });

    document.querySelectorAll('.carrier-btn').forEach(b => b.addEventListener('click', () => setCarrier(b.dataset.carrier)));
    document.querySelectorAll('.layer-btn').forEach(b => b.addEventListener('click', () => setBarLayer(b.dataset.layer)));
    document.querySelectorAll('.anchor-btn').forEach(b => b.addEventListener('click', () => setBarAnchor(b.dataset.anchor)));
    document.querySelectorAll('.width-btn').forEach(b => b.addEventListener('click', () => setBarWidth(b.dataset.width)));
    document.querySelectorAll('.render-btn').forEach(b => {
      b.addEventListener('click', () => {
        state.renderMode = b.dataset.render;
        document.querySelectorAll('.render-btn').forEach(x => x.classList.toggle('active', x.dataset.render === state.renderMode));
        buildHostDOM('bar');
        buildHostDOM('widget');
        updateAllVisuals(true);
      });
    });

    els.optUnlockBtn.addEventListener('click', () => setBarDragUnlocked(!state.barDragUnlocked));
    els.btbUnlock.addEventListener('click', () => setBarDragUnlocked(!state.barDragUnlocked));
    els.optLockBtn.addEventListener('click', () => setLocked(!state.locked));
    els.btbLock.addEventListener('click', () => setLocked(!state.locked));
    els.wtbLock.addEventListener('click', () => setLocked(!state.locked));
    els.optDodgeBtn.addEventListener('click', () => setDodgeMode(!state.dodgeMode));
    els.btbDodge.addEventListener('click', () => setDodgeMode(!state.dodgeMode));
    els.wtbDodge.addEventListener('click', () => setDodgeMode(!state.dodgeMode));

    els.btbStyle.addEventListener('click', () => {
      const next = STYLES[(STYLES.findIndex(s => s.id === state.styleId) + 1) % STYLES.length];
      setStyle(next.id);
    });
    els.btbLayer.addEventListener('click', () => setBarLayer(state.barLayer === 'floating' ? 'background' : 'floating'));
    els.btbAlign.addEventListener('click', cycleAlign);
    els.optAlignBtn.addEventListener('click', cycleAlign);
    els.btbFontMinus.addEventListener('click', () => setFontSize(state.fontSize - 2));
    els.btbFontPlus.addEventListener('click', () => setFontSize(state.fontSize + 2));
    els.optFontSlider.addEventListener('input', () => setFontSize(Number(els.optFontSlider.value)));

    els.btbOffsetMinus.addEventListener('click', () => adjustOffset(-0.5));
    els.btbOffsetPlus.addEventListener('click', () => adjustOffset(0.5));
    els.wtbOffsetMinus.addEventListener('click', () => adjustOffset(-0.5));
    els.wtbOffsetPlus.addEventListener('click', () => adjustOffset(0.5));

    els.wtbLayout.addEventListener('click', () => {
      const next = WIDGET_LAYOUTS[(WIDGET_LAYOUTS.findIndex(l => l.id === state.widgetLayout) + 1) % WIDGET_LAYOUTS.length];
      setWidgetLayout(next.id);
    });
    els.wtbSurface.addEventListener('click', () => {
      const next = WIDGET_SURFACES[(WIDGET_SURFACES.findIndex(s => s.id === state.widgetSurface) + 1) % WIDGET_SURFACES.length];
      setWidgetSurface(next.id);
    });
    els.wtbControls.addEventListener('click', () => setWidgetShowControls(!state.widgetShowControls));
    els.optWidgetControlsBtn.addEventListener('click', () => setWidgetShowControls(!state.widgetShowControls));

    els.optSubBtn.addEventListener('click', () => {
      state.showSub = !state.showSub;
      els.optSubBtn.classList.toggle('active', state.showSub);
      els.optSubBtn.textContent = `双语译文：${state.showSub ? '开' : '关'}`;
      buildHostDOM('bar');
      buildHostDOM('widget');
      updateAllVisuals(true);
    });

    els.envWindowBtn.addEventListener('click', () => setWorkWindowVisible(!state.showWorkWindow));
    els.workWindowClose.addEventListener('click', () => setWorkWindowVisible(false));
    els.envSpectrumBtn.addEventListener('click', () => {
      state.showSpectrum = !state.showSpectrum;
      els.envSpectrumBtn.classList.toggle('active', state.showSpectrum);
      els.spectrumCanvas.classList.toggle('is-hidden', !state.showSpectrum);
    });

    els.lockBannerClear.addEventListener('click', () => {
      if (state.locked) setLocked(false);
      if (state.dodgeMode) setDodgeMode(false);
    });

    els.dockCollapseBtn.addEventListener('click', () => {
      els.dockPanel.classList.add('hidden');
      els.dockExpandBtn.classList.remove('hidden');
    });
    els.dockExpandBtn.addEventListener('click', () => {
      els.dockExpandBtn.classList.add('hidden');
      els.dockPanel.classList.remove('hidden');
    });

    window.addEventListener('mousemove', (e) => {
      state.mouseX = e.clientX;
      state.mouseY = e.clientY;
      if (state.dodgeMode) updateDodge();
    });

    window.addEventListener('keydown', (e) => {
      if (e.code === 'Space' && e.target.tagName !== 'INPUT') {
        e.preventDefault();
        setPlayState(!state.isPlaying);
      } else if (e.key === 'Escape' && activeDragCancel) {
        activeDragCancel();
        activeDragCancel = null;
      } else if (e.key === 'Alt' && (state.locked || state.dodgeMode) && !state.altHeld) {
        state.altHeld = true;
        els.barWrapper.classList.add('alt-override');
        els.widgetWrapper.classList.add('alt-override');
        updateDodge();
      }
    });
    window.addEventListener('keyup', (e) => {
      if (e.key === 'Alt' && state.altHeld) {
        state.altHeld = false;
        els.barWrapper.classList.remove('alt-override');
        els.widgetWrapper.classList.remove('alt-override');
        updateDodge();
      }
    });

    makeDraggable(els.barWrapper, els.barSurface, {
      guard: () => state.barDragUnlocked,
      onMove: (x, y) => { state.barCustomPos = { x, y }; }
    });
    makeResizable(els.barWrapper, els.barResize, 190, 68, (w, h) => {
      state.barCustomSize = { w, h };
      updateAllVisuals(true);
    });

    makeDraggable(els.widgetWrapper, els.widgetCard, {
      onMove: (x, y) => { state.widgetCustomPos = { x, y }; }
    });
    makeResizable(els.widgetWrapper, els.widgetResize, 220, 118, (w, h) => {
      state.widgetCustomSize = { w, h };
      updateAllVisuals(true);
    });

    makeDraggable(els.workWindow, els.workWindowBar, {});

    window.addEventListener('resize', () => {
      resizeSpectrumCanvas();
      applyBarLayout();
      applyWidgetLayout();
    });
  }

  /* ---------------------------------------------------------
     Init
     --------------------------------------------------------- */
  buildDockControls();
  syncTrackMeta();
  updateClock();
  setInterval(updateClock, 30000);
  resizeSpectrumCanvas();
  bindEvents();

  // Initial defaults
  document.querySelectorAll('.style-card-btn').forEach(b => b.classList.toggle('active', b.dataset.style === state.styleId));
  document.querySelectorAll('.wlayout-btn').forEach(b => b.classList.toggle('active', b.dataset.wlayout === state.widgetLayout));
  document.querySelectorAll('.wsurface-btn').forEach(b => b.classList.toggle('active', b.dataset.wsurface === state.widgetSurface));
  document.querySelectorAll('.wp-btn').forEach(b => b.classList.toggle('active', b.dataset.wp === state.wallpaper));
  els.styleDesc.textContent = `${getStyleMeta().name}：${getStyleMeta().desc}`;
  els.btbStyle.textContent = getStyleMeta().short;

  buildHostDOM('bar');
  buildHostDOM('widget');
  applyBarLayout();
  applyWidgetLayout();
  requestAnimationFrame(tick);
})();
