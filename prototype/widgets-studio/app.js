(function () {
  'use strict';

  const M = window.LumiMaterials;
  const P = window.LumiPresets;
  const I = window.LumiIcons;
  const W = window.LumiWidgets;
  const D = window.LumiDock;

  let state = P.createInitialState();
  let selectedCard = null;
  let showCatalogDrawer = false;
  let toastTimer = null;
  let dragCtx = null;
  let particleRafId = null;

  const $ = (id) => document.getElementById(id);
  const stage = $('stage');
  const wpCanvas = $('wallpaper-canvas');
  const ptCanvas = $('particles-canvas');
  const widgetsLayer = $('widgets-layer');
  const dockLayer = $('dock-layer');
  const taskbarPreview = $('taskbar-preview');
  const desktopIcons = $('desktop-icons');
  const inspector = $('inspector');
  const toastEl = $('toast');

  function showToast(msg) {
    toastEl.textContent = msg;
    toastEl.classList.add('is-show');
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastEl.classList.remove('is-show');
      toastTimer = null;
    }, 2400);
  }

  function populateSelects() {
    $('sel-wallpaper').innerHTML = M.WALLPAPERS.map(
      (w) => `<option value="${w.id}">${w.name}</option>`
    ).join('');

    $('sel-preset').innerHTML = P.OFFICIAL_PRESETS.map(
      (p) => `<option value="${p.id}">[${p.badge}] ${p.name}</option>`
    ).join('');

    $('sel-material').innerHTML = M.MATERIAL_IDS.map(
      (id) => `<option value="${id}">${M.MATERIAL_LABELS[id]}</option>`
    ).join('');

    $('sel-dock-mat').innerHTML = [
      '<option value="follow">Dock：跟随全局材质</option>',
      ...M.MATERIAL_IDS.map((id) => `<option value="${id}">Dock 独立：${M.MATERIAL_LABELS[id]}</option>`),
    ].join('');
  }

  function syncTopbar() {
    $('sel-wallpaper').value = state.wallpaper;
    $('sel-preset').value = state.activePresetId;
    $('sel-material').value = state.unifiedMaterial;
    $('rng-glass-intensity').value = state.glassIntensity;
    $('lbl-glass-intensity').textContent = `${state.glassIntensity}%`;
    $('sel-dock-mat').value = state.dock.material;
    $('sel-dock-edge').value = state.dock.edge;
    $('chk-reduced-motion').checked = Boolean(state.reducedMotion);

    document.querySelectorAll('[data-theme-mode]').forEach((btn) => {
      btn.classList.toggle('is-active', btn.dataset.themeMode === state.themeMode);
    });

    const modified = P.isPresetModified(state);
    const badge = $('preset-badge');
    badge.textContent = P.presetDisplayLabel(state);
    badge.classList.toggle('is-modified', modified);
    $('btn-restore-default').disabled = !modified;
    $('btn-undo').disabled = !state.undoStack.length;
    desktopIcons.classList.toggle('is-hidden', Boolean(state.hideDesktopIcons));
  }

  function renderTaskbar() {
    const mode = state.taskbarMode;
    let bg = 'rgba(15, 23, 42, 0.25)';
    let color = '#f8fafc';
    let border = 'rgba(255, 255, 255, 0.1)';
    if (mode === 'clear') {
      bg = 'transparent';
      border = 'transparent';
      color = state.themeMode === 'light' ? '#0f172a' : '#f8fafc';
    } else if (mode === 'paper_tint') {
      bg = 'rgba(244, 241, 234, 0.88)';
      color = '#1e1d1b';
      border = 'rgba(30, 29, 27, 0.12)';
    } else if (mode === 'metal_bar') {
      bg = 'linear-gradient(180deg, rgba(44,49,59,0.92), rgba(24,27,34,0.96))';
      border = 'rgba(255,255,255,0.16)';
    } else if (mode === 'neon_tint') {
      bg = 'rgba(10, 20, 36, 0.72)';
      border = 'rgba(34, 211, 238, 0.42)';
    } else if (mode === 'blur') {
      bg = 'rgba(244, 248, 252, 0.56)';
      color = '#0f172a';
    }
    taskbarPreview.style.background = bg;
    taskbarPreview.style.color = color;
    taskbarPreview.style.borderTop = `1px solid ${border}`;
    taskbarPreview.innerHTML = `<span>Windows 原生任务栏外观联动（${mode}）</span><span>氛围粒子：${state.particles} · 灵动岛：${state.islandSkin}</span>`;
  }

  function renderWidgets() {
    const rect = stage.getBoundingClientRect();
    const stageW = Math.max(800, rect.width || 1280);
    const stageH = Math.max(520, rect.height || 720);
    const now = new Date();
    const parts = [];

    state.cards.forEach((card, i) => {
      if (!card.enabled) return;
      const effMat = card.material === 'follow' ? state.unifiedMaterial : card.material;
      const sizeSpec = P.SIZE_CLASSES[card.sizeClass] || P.SIZE_CLASSES.medium;
      const scale = card.scale / 100;
      const effW = sizeSpec.w * scale;
      const effH = sizeSpec.h * scale;
      const cx = card.center[0] * stageW;
      const cy = card.center[1] * stageH;
      const left = Math.round(cx - sizeSpec.w * 0.5);
      const top = Math.round(cy - sizeSpec.h * 0.5);

      const localSample = M.sampleLocalWallpaper(state.wallpaper, {
        x: Math.max(0, (cx - effW * 0.5) / stageW),
        y: Math.max(0, (cy - effH * 0.5) / stageH),
        w: Math.min(1, effW / stageW),
        h: Math.min(1, effH / stageH),
      });
      const cardGlass =
        card.glassIntensity !== undefined && card.glassIntensity !== null
          ? card.glassIntensity
          : state.glassIntensity;
      const theme = M.resolveSurfaceTheme(effMat, {
        themeMode: state.themeMode,
        localSample,
        accentHex: state.accent,
        glassIntensity: cardGlass,
      });
      const rendered = W.renderWidgetCard(i, state, theme, { now });
      const radius = sizeSpec.h <= 112 ? 18 : 22;
      const squircle = M.buildSquirclePath(sizeSpec.w, sizeSpec.h, radius, 0.6);
      const isSelected = selectedCard === i;
      const rimSvg = M.renderSquircleRimSvg(sizeSpec.w, sizeSpec.h, radius, theme, `card_${i}`);

      parts.push(`
        <div
          class="widget-host ${card.locked ? 'is-locked' : ''} ${effMat === 'borderless' ? 'is-borderless' : ''} ${isSelected ? 'is-selected' : ''}"
          data-card="${i}"
          style="left:${left}px;top:${top}px;width:${sizeSpec.w}px;height:${sizeSpec.h}px;transform:scale(${scale});opacity:${card.opacity / 100}"
        >
          <div class="widget-capsule">
            <button type="button" class="cap-btn" data-cap="gear" data-card="${i}" title="组件属性">${I.renderIconSvg('gear', { size: 13 })}</button>
            <button type="button" class="cap-btn ${card.locked ? 'is-locked-on' : ''}" data-cap="lock" data-card="${i}" title="${card.locked ? '点击解锁位置' : '锁定位置与尺寸'}">${I.renderIconSvg(card.locked ? 'lock' : 'unlock', { size: 13 })}</button>
          </div>
          <div class="widget-shadow-wrap" style="filter:${theme.dropShadowCss}">
            <div class="widget-surface surface-${effMat} ${theme.isLight ? 'is-light-mat' : 'is-dark-mat'}" style="${theme.surfaceCss}${theme.rimCss}--glass-hi:${theme.glassHighlightOpacity};clip-path:path('${squircle}');color:${theme.inkCss};text-shadow:${theme.textShadowCss}">
              <div class="widget-sheen"></div>
              <div class="widget-body" data-card-body="${i}" style="width:100%;height:100%">${rendered.html}</div>
              ${rimSvg}
            </div>
          </div>
          <div class="resize-handle" data-resize="${i}" title="拖拽等比缩放（双击恢复100%）"></div>
        </div>
      `);
    });

    widgetsLayer.innerHTML = parts.join('');
  }

  function renderDock() {
    const effMat = D.resolveEffectiveDockMaterial(state);
    const edge = state.dock.edge;
    const dockNorm =
      edge === 'left'
        ? { x: 0.01, y: 0.25, w: 0.08, h: 0.5 }
        : edge === 'right'
          ? { x: 0.91, y: 0.25, w: 0.08, h: 0.5 }
          : { x: 0.3, y: 0.86, w: 0.4, h: 0.1 };
    const localSample = M.sampleLocalWallpaper(state.wallpaper, dockNorm);
    const theme = M.resolveSurfaceTheme(effMat, {
      themeMode: state.themeMode,
      localSample,
      accentHex: state.accent,
      glassIntensity: state.glassIntensity,
    });
    dockLayer.innerHTML = D.renderDockHtml(state, theme);
  }

  function renderInspector() {
    if (showCatalogDrawer) {
      inspector.classList.remove('is-hidden');
      inspector.innerHTML = `
        <div class="insp-head">
          <span class="insp-title">9 款桌面组件开关</span>
          <button type="button" class="tb-btn" data-insp="close">关闭</button>
        </div>
        <div class="insp-sec">
          ${state.cards
            .map(
              (c, i) => `
              <div style="display:flex;align-items:center;justify-content:space-between;padding:6px 8px;border-radius:10px;background:rgba(255,255,255,0.05)">
                <span style="font-size:12.5px">${c.name} <span style="opacity:.55;font-size:11px">(${c.sizeClass})</span></span>
                <div style="display:flex;gap:6px">
                  <button type="button" class="tb-btn ${c.enabled ? 'is-active' : ''}" data-toggle-card="${i}">${c.enabled ? '已开启' : '未开启'}</button>
                  <button type="button" class="tb-btn" data-open-card="${i}">属性</button>
                </div>
              </div>`
            )
            .join('')}
        </div>
      `;
      return;
    }

    if (selectedCard === null) {
      inspector.classList.add('is-hidden');
      return;
    }
    const card = state.cards[selectedCard];
    const meta = W.WIDGET_META[selectedCard];
    inspector.classList.remove('is-hidden');
    inspector.innerHTML = `
      <div class="insp-head">
        <span class="insp-title">${meta.name} · 独立属性浮窗</span>
        <button type="button" class="tb-btn" data-insp="close">关闭</button>
      </div>
      <div class="insp-sec">
        <div class="insp-lbl"><span>尺寸规格（Size Class）</span><span>${P.SIZE_CLASSES[card.sizeClass].w}×${P.SIZE_CLASSES[card.sizeClass].h}</span></div>
        <div class="chip-grid chip-grid-2">
          ${meta.supportedSizes
            .map(
              (sz) =>
                `<button type="button" class="chip ${card.sizeClass === sz ? 'is-on' : ''}" data-set-size="${sz}">${P.SIZE_CLASSES[sz].label}</button>`
            )
            .join('')}
        </div>
      </div>
      ${
        meta.variants.length > 1
          ? `<div class="insp-sec">
              <div class="insp-lbl"><span>样式变体</span></div>
              <div class="chip-grid chip-grid-2">
                ${meta.variants
                  .map(
                    (v) =>
                      `<button type="button" class="chip ${card.styleVariant === v.id ? 'is-on' : ''}" data-set-variant="${v.id}">${v.name}</button>`
                  )
                  .join('')}
              </div>
            </div>`
          : ''
      }
      <div class="insp-sec">
        <div class="insp-lbl"><span>组件材质</span><span>${card.material === 'follow' ? '跟随主题' : M.MATERIAL_LABELS[card.material]}</span></div>
        <div class="chip-grid">
          <button type="button" class="chip ${card.material === 'follow' ? 'is-on' : ''}" data-set-mat="follow">跟随主题</button>
          ${M.MATERIAL_IDS.map(
            (id) =>
              `<button type="button" class="chip ${card.material === id ? 'is-on' : ''}" data-set-mat="${id}">${M.MATERIAL_LABELS[id]}</button>`
          ).join('')}
        </div>
      </div>
      <div class="insp-sec">
        <div class="insp-lbl"><span>玻璃感（通透度与折射）</span><span id="lbl-card-glass">${card.glassIntensity === null || card.glassIntensity === undefined ? `跟随全局 (${state.glassIntensity}%)` : `${card.glassIntensity}%`}</span></div>
        <input type="range" id="rng-card-glass" min="0" max="100" value="${card.glassIntensity === null || card.glassIntensity === undefined ? state.glassIntensity : card.glassIntensity}" />
      </div>
      <div class="insp-sec">
        <div class="insp-lbl"><span>连续缩放（60%～180%）</span><span id="lbl-scale">${card.scale}%</span></div>
        <input type="range" id="rng-scale" min="60" max="180" value="${card.scale}" />
      </div>
      <div class="insp-sec">
        <div class="insp-lbl"><span>不透明度</span><span id="lbl-opacity">${card.opacity}%</span></div>
        <input type="range" id="rng-opacity" min="35" max="100" value="${card.opacity}" />
      </div>
      <div style="display:flex;gap:8px">
        <button type="button" class="tb-btn ${card.locked ? 'is-warn' : ''}" style="flex:1;justify-content:center" data-insp="lock">${card.locked ? '已锁定位置（点此解锁）' : '锁定位置（按钮仍可点）'}</button>
        <button type="button" class="tb-btn" data-insp="hide">隐藏组件</button>
      </div>
    `;
  }

  let particles = [];
  function stopParticlesLoop() {
    if (particleRafId !== null) {
      cancelAnimationFrame(particleRafId);
      particleRafId = null;
    }
  }

  function drawParticlesFrame() {
    particleRafId = null;
    const ctx = ptCanvas.getContext('2d');
    ctx.clearRect(0, 0, ptCanvas.width, ptCanvas.height);
    if (state.particles === 'off' || state.reducedMotion) return;
    if (!particles.length) {
      for (let i = 0; i < 34; i++) {
        particles.push({
          x: Math.random() * ptCanvas.width,
          y: Math.random() * ptCanvas.height,
          vx: (Math.random() - 0.5) * 0.6,
          vy: state.particles === 'rain' ? 4 + Math.random() * 3 : 0.4 + Math.random() * 0.7,
          r: 1.8 + Math.random() * 2.6,
        });
      }
    }
    for (const p of particles) {
      p.x = (p.x + p.vx + ptCanvas.width) % ptCanvas.width;
      p.y = (p.y + p.vy + ptCanvas.height) % ptCanvas.height;
      if (state.particles === 'sakura') {
        ctx.fillStyle = 'rgba(251, 207, 232, 0.72)';
        ctx.beginPath();
        ctx.ellipse(p.x, p.y, p.r * 1.4, p.r * 0.8, 0.6, 0, Math.PI * 2);
        ctx.fill();
      } else if (state.particles === 'fireflies') {
        ctx.fillStyle = 'rgba(253, 224, 71, 0.55)';
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.r * 0.9, 0, Math.PI * 2);
        ctx.fill();
      } else if (state.particles === 'rain') {
        ctx.strokeStyle = 'rgba(125, 211, 252, 0.45)';
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(p.x, p.y);
        ctx.lineTo(p.x - 1, p.y + 10);
        ctx.stroke();
      }
    }
    particleRafId = requestAnimationFrame(drawParticlesFrame);
  }

  function updateClockCardInPlace() {
    if (dragCtx || !state.cards[0].enabled) return;
    const bodyEl = widgetsLayer.querySelector('[data-card-body="0"]');
    if (!bodyEl) return;
    const card = state.cards[0];
    const effMat = card.material === 'follow' ? state.unifiedMaterial : card.material;
    const sizeSpec = P.SIZE_CLASSES[card.sizeClass] || P.SIZE_CLASSES.medium;
    const rect = stage.getBoundingClientRect();
    const stageW = Math.max(800, rect.width || 1280);
    const stageH = Math.max(520, rect.height || 720);
    const scale = card.scale / 100;
    const effW = sizeSpec.w * scale;
    const effH = sizeSpec.h * scale;
    const cx = card.center[0] * stageW;
    const cy = card.center[1] * stageH;
    const localSample = M.sampleLocalWallpaper(state.wallpaper, {
      x: Math.max(0, (cx - effW * 0.5) / stageW),
      y: Math.max(0, (cy - effH * 0.5) / stageH),
      w: Math.min(1, effW / stageW),
      h: Math.min(1, effH / stageH),
    });
    const theme = M.resolveSurfaceTheme(effMat, {
      themeMode: state.themeMode,
      localSample,
      accentHex: state.accent,
    });
    bodyEl.innerHTML = W.renderWidgetCard(0, state, theme, { now: new Date() }).html;
  }

  function renderAll() {
    M.renderWallpaperToCanvas(wpCanvas, state.wallpaper);
    syncTopbar();
    renderWidgets();
    renderDock();
    renderTaskbar();
    renderInspector();
    stopParticlesLoop();
    particles = [];
    drawParticlesFrame();
  }

  // 事件绑定
  $('sel-wallpaper').addEventListener('change', (e) => {
    // 切换壁纸时自动进入“自动（跟随壁纸）”模式，方便直接对比暗/亮材质；顶部随时可手动锁定浅/深色
    state = P.updateGlobal(state, { wallpaper: e.target.value, themeMode: 'auto' });
    renderAll();
    showToast('已切换壁纸并自动适配明暗（可在顶部手动锁定浅色/深色）');
  });

  document.querySelectorAll('[data-theme-mode]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state = P.updateGlobal(state, { themeMode: btn.dataset.themeMode });
      renderAll();
      const map = { auto: '自动跟随壁纸明暗', light: '强制浅色模式', dark: '强制深色模式' };
      showToast(`外观模式：${map[btn.dataset.themeMode]}`);
    });
  });

  $('btn-apply-preset').addEventListener('click', () => {
    const id = $('sel-preset').value;
    const preset = P.findPreset(id);
    const applyLayout = $('chk-apply-layout').checked;
    state = P.applyPreset(state, id, { applyLayout });
    renderAll();
    showToast(`已一键应用「${preset.name}」${applyLayout ? '（含官方推荐布局）' : '（保留当前组件布局）'}`);
  });

  $('btn-restore-default').addEventListener('click', () => {
    state = P.restorePresetDefault(state);
    renderAll();
    showToast(`已恢复「${P.findPreset(state.activePresetId).name}」默认参数`);
  });

  $('btn-undo').addEventListener('click', () => {
    state = P.undoLastApply(state);
    renderAll();
    showToast('已单步撤销上次主题应用');
  });

  $('sel-material').addEventListener('change', (e) => {
    state = P.updateGlobal(state, { unifiedMaterial: e.target.value });
    renderAll();
  });

  $('rng-glass-intensity').addEventListener('input', (e) => {
    state = P.updateGlobal(state, { glassIntensity: Number(e.target.value) });
    $('lbl-glass-intensity').textContent = `${state.glassIntensity}%`;
    renderWidgets();
    renderDock();
    syncTopbar();
  });

  $('sel-dock-mat').addEventListener('change', (e) => {
    state = P.updateDock(state, { material: e.target.value });
    renderAll();
  });

  $('sel-dock-edge').addEventListener('change', (e) => {
    state = P.updateDock(state, { edge: e.target.value });
    renderAll();
  });

  $('chk-reduced-motion').addEventListener('change', (e) => {
    state = P.updateGlobal(state, { reducedMotion: e.target.checked });
    renderAll();
  });

  $('btn-widget-drawer').addEventListener('click', () => {
    showCatalogDrawer = !showCatalogDrawer;
    if (showCatalogDrawer) selectedCard = null;
    renderInspector();
  });

  // 卡片点击直操 / 悬停镜面光 / 拖拽与缩放
  widgetsLayer.addEventListener('pointermove', (e) => {
    const host = e.target.closest('.widget-host');
    if (host) {
      const r = host.getBoundingClientRect();
      const x = ((e.clientX - r.left) / Math.max(1, r.width)) * 100;
      const y = ((e.clientY - r.top) / Math.max(1, r.height)) * 100;
      host.style.setProperty('--mx', `${x.toFixed(1)}%`);
      host.style.setProperty('--my', `${y.toFixed(1)}%`);
    }
  });

  widgetsLayer.addEventListener('pointerdown', (e) => {
    // 按钮与胶囊不触发卡片拖拽，具体动作由 click 派发以支持键盘与移出取消
    if (e.target.closest('[data-cap]') || e.target.closest('[data-action]')) {
      e.stopPropagation();
      return;
    }

    const resizeEl = e.target.closest('[data-resize]');
    if (resizeEl) {
      const idx = Number(resizeEl.dataset.resize);
      if (state.cards[idx].locked) return;
      e.stopPropagation();
      dragCtx = {
        mode: 'resize',
        idx,
        host: resizeEl.closest('.widget-host'),
        startX: e.clientX,
        startScale: state.cards[idx].scale,
      };
      return;
    }

    const host = e.target.closest('.widget-host');
    if (!host) return;
    const idx = Number(host.dataset.card);
    if (!W.canInteractWithCard(state.cards[idx], 'body')) {
      showToast('组件已锁定：空白区域穿透桌面，点右上角锁头可解锁');
      return;
    }
    const stageRect = stage.getBoundingClientRect();
    const sizeSpec = P.SIZE_CLASSES[state.cards[idx].sizeClass] || P.SIZE_CLASSES.medium;
    dragCtx = {
      mode: 'move',
      idx,
      host,
      baseW: sizeSpec.w,
      baseH: sizeSpec.h,
      startX: e.clientX,
      startY: e.clientY,
      startCenter: [...state.cards[idx].center],
      stageW: stageRect.width,
      stageH: stageRect.height,
    };
    host.classList.add('is-dragging');
  });

  widgetsLayer.addEventListener('click', (e) => {
    const capBtn = e.target.closest('[data-cap]');
    if (capBtn) {
      e.stopPropagation();
      const idx = Number(capBtn.dataset.card);
      if (capBtn.dataset.cap === 'gear') {
        showCatalogDrawer = false;
        selectedCard = selectedCard === idx ? null : idx;
        renderWidgets();
        renderInspector();
      } else if (capBtn.dataset.cap === 'lock') {
        state = P.updateCard(state, idx, { locked: !state.cards[idx].locked });
        renderAll();
        showToast(state.cards[idx].locked ? '已锁定位置（内部按钮仍可直接点击）' : '已解锁位置与缩放');
      }
      return;
    }

    const actBtn = e.target.closest('[data-action]');
    if (actBtn) {
      e.stopPropagation();
      const host = actBtn.closest('.widget-host');
      const idx = Number(host.dataset.card);
      state = W.dispatchWidgetAction(state, idx, actBtn.dataset.action);
      renderWidgets();
      if (actBtn.dataset.action === 'companion.open_chat') {
        showToast('已模拟唤起陪伴紧凑对话窗');
      }
    }
  });

  widgetsLayer.addEventListener('dblclick', (e) => {
    const resizeEl = e.target.closest('[data-resize]');
    if (!resizeEl) return;
    const idx = Number(resizeEl.dataset.resize);
    if (state.cards[idx].locked) return;
    state = P.updateCard(state, idx, { scale: 100 });
    renderAll();
    showToast('已重置缩放为 100%');
  });

  function finishDrag() {
    if (!dragCtx) return;
    const wasDrag = dragCtx;
    dragCtx = null;
    if (wasDrag.host) wasDrag.host.classList.remove('is-dragging');
    renderWidgets();
    if (selectedCard === wasDrag.idx) renderInspector();
  }

  window.addEventListener('pointermove', (e) => {
    if (!dragCtx) return;
    if (dragCtx.mode === 'move') {
      const dx = (e.clientX - dragCtx.startX) / Math.max(1, dragCtx.stageW);
      const dy = (e.clientY - dragCtx.startY) / Math.max(1, dragCtx.stageH);
      let nx = Math.min(0.94, Math.max(0.06, dragCtx.startCenter[0] + dx));
      let ny = Math.min(0.86, Math.max(0.08, dragCtx.startCenter[1] + dy));
      if (!e.altKey && Math.abs(nx - 0.5) < 0.012) nx = 0.5;
      state = P.updateCard(state, dragCtx.idx, { center: [nx, ny] });
      if (dragCtx.host) {
        dragCtx.host.style.left = `${Math.round(nx * dragCtx.stageW - dragCtx.baseW * 0.5)}px`;
        dragCtx.host.style.top = `${Math.round(ny * dragCtx.stageH - dragCtx.baseH * 0.5)}px`;
      }
    } else if (dragCtx.mode === 'resize') {
      const delta = (e.clientX - dragCtx.startX) * 0.45;
      state = P.updateCard(state, dragCtx.idx, { scale: dragCtx.startScale + delta });
      const curScale = state.cards[dragCtx.idx].scale;
      if (dragCtx.host) dragCtx.host.style.transform = `scale(${curScale / 100})`;
      const lbl = document.getElementById('lbl-scale');
      if (lbl && selectedCard === dragCtx.idx) lbl.textContent = `${curScale}%`;
    }
  });

  window.addEventListener('pointerup', finishDrag);
  window.addEventListener('pointercancel', finishDrag);
  window.addEventListener('blur', finishDrag);

  inspector.addEventListener('click', (e) => {
    const t = e.target.closest('button');
    if (!t) return;
    if (t.dataset.insp === 'close') {
      selectedCard = null;
      showCatalogDrawer = false;
      renderWidgets();
      renderInspector();
      return;
    }
    if (t.dataset.toggleCard !== undefined) {
      const idx = Number(t.dataset.toggleCard);
      state = P.updateCard(state, idx, { enabled: !state.cards[idx].enabled });
      renderAll();
      return;
    }
    if (t.dataset.openCard !== undefined) {
      showCatalogDrawer = false;
      selectedCard = Number(t.dataset.openCard);
      state = P.updateCard(state, selectedCard, { enabled: true });
      renderAll();
      return;
    }
    if (selectedCard === null) return;
    if (t.dataset.setSize) {
      state = P.updateCard(state, selectedCard, { sizeClass: t.dataset.setSize });
      renderAll();
    } else if (t.dataset.setVariant) {
      state = P.updateCard(state, selectedCard, { styleVariant: t.dataset.setVariant });
      renderAll();
    } else if (t.dataset.setMat) {
      state = P.updateCard(state, selectedCard, { material: t.dataset.setMat });
      renderAll();
    } else if (t.dataset.insp === 'lock') {
      state = P.updateCard(state, selectedCard, { locked: !state.cards[selectedCard].locked });
      renderAll();
    } else if (t.dataset.insp === 'hide') {
      state = P.updateCard(state, selectedCard, { enabled: false });
      selectedCard = null;
      renderAll();
    }
  });

  inspector.addEventListener('input', (e) => {
    if (selectedCard === null) return;
    if (e.target.id === 'rng-scale') {
      state = P.updateCard(state, selectedCard, { scale: Number(e.target.value) });
      const lbl = document.getElementById('lbl-scale');
      if (lbl) lbl.textContent = `${state.cards[selectedCard].scale}%`;
      renderWidgets();
      syncTopbar();
    } else if (e.target.id === 'rng-card-glass') {
      state = P.updateCard(state, selectedCard, { glassIntensity: Number(e.target.value) });
      const lbl = document.getElementById('lbl-card-glass');
      if (lbl) lbl.textContent = `${state.cards[selectedCard].glassIntensity}%`;
      renderWidgets();
      syncTopbar();
    } else if (e.target.id === 'rng-opacity') {
      state = P.updateCard(state, selectedCard, { opacity: Number(e.target.value) });
      const lbl = document.getElementById('lbl-opacity');
      if (lbl) lbl.textContent = `${state.cards[selectedCard].opacity}%`;
      renderWidgets();
    }
  });

  window.addEventListener('resize', renderWidgets);

  populateSelects();
  renderAll();
  setInterval(updateClockCardInPlace, 1000);
})();
