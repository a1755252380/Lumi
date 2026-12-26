(function (root, factory) {
  const materials =
    typeof module === 'object' && module.exports
      ? require('../widgets-studio/materials.js')
      : root.LumiMaterials;
  const presets =
    typeof module === 'object' && module.exports
      ? require('../widgets-studio/presets.js')
      : root.LumiPresets;
  const widgets =
    typeof module === 'object' && module.exports
      ? require('../widgets-studio/widgets.js')
      : root.LumiWidgets;
  const api = factory(materials, presets, widgets);
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.LumiSettingsV2 = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function (materials, presets, widgets) {
  'use strict';

  function createSettingsV2Controller() {
    let studio = presets.createInitialState();
    let scope = { ...presets.DEFAULT_APPLY_SCOPE };
    let inspectorIndex = 0;

    return {
      getState() {
        return {
          studio,
          scope: { ...scope },
          presets: presets.OFFICIAL_PRESETS,
          inspectorIndex,
        };
      },
      getActiveBadge() {
        return presets.presetDisplayLabel(studio);
      },
      canRestorePresetDefault() {
        return presets.isPresetModified(studio);
      },
      canUndo() {
        return studio.undoStack.length > 0;
      },
      setScope(key, val) {
        if (key in scope) scope[key] = Boolean(val);
      },
      selectPreset(presetId) {
        studio = presets.applyPreset(studio, presetId, scope);
      },
      restorePresetDefault() {
        studio = presets.restorePresetDefault(studio);
      },
      undoLastAction() {
        studio = presets.undoLastApply(studio);
      },
      setDockMaterialOverride(materialId) {
        studio = presets.updateDock(studio, { material: materialId });
      },
      setDockRealBlur(on) {
        studio = presets.updateDock(studio, { realBackdropBlur: Boolean(on) });
      },
      setUnifiedMaterial(materialId) {
        studio = presets.updateGlobal(studio, { unifiedMaterial: materialId });
      },
      setGlassIntensity(val) {
        studio = presets.updateGlobal(studio, { glassIntensity: val });
      },
      setInspectorCard(index) {
        inspectorIndex = Math.max(0, Math.min(studio.cards.length - 1, Number(index) || 0));
      },
      updateInspector(patch) {
        studio = presets.updateCard(studio, inspectorIndex, patch);
      },
      getPluginWidgets() {
        return Object.values(studio.pluginCards);
      },
      togglePluginWidget(key, enabled) {
        const next = JSON.parse(JSON.stringify(studio));
        if (next.pluginCards[key]) {
          next.pluginCards[key].enabled = Boolean(enabled);
          studio = next;
        }
      },
    };
  }

  // 浏览器渲染挂接
  if (typeof document !== 'undefined') {
    document.addEventListener('DOMContentLoaded', () => {
      const pane = document.getElementById('main-pane');
      const frame = document.getElementById('app-frame');
      const toastEl = document.getElementById('settings-toast');
      if (!pane || !frame) return;

      const ctrl = createSettingsV2Controller();
      let activeTab = 'themes';
      let toastTimer = null;

      function showToast(msg) {
        toastEl.textContent = msg;
        toastEl.classList.add('is-show');
        if (toastTimer) clearTimeout(toastTimer);
        toastTimer = setTimeout(() => {
          toastEl.classList.remove('is-show');
          toastTimer = null;
        }, 2400);
      }

      function swatchGradient(p) {
        switch (p.unifiedMaterial) {
          case 'paper':
            return 'background:#f4f1ea;color:#1e1d1b;border:1px solid rgba(30,29,27,0.14)';
          case 'metal':
            return 'background:linear-gradient(145deg,#353b47,#171a22);color:#e2e8f0';
          case 'obsidian':
            return 'background:linear-gradient(145deg,#1d2232,#090c14);color:#f8fafc';
          case 'mica':
            return 'background:linear-gradient(145deg,#dbeafe,#ede9fe);color:#1e293b';
          case 'borderless':
            return 'background:linear-gradient(90deg,#f1f5f9 50%,#0f172a 50%);color:#38bdf8';
          default:
            return p.themeMode === 'dark'
              ? 'background:linear-gradient(135deg,#0f172a,#1e3a5f,#0e7490);color:#f8fafc'
              : 'background:linear-gradient(135deg,#e0f2fe,#f8fafc,#e0e7ff);color:#0f172a';
        }
      }

      function renderThemesTab() {
        const { studio, scope, presets: list } = ctrl.getState();
        const modified = ctrl.canRestorePresetDefault();
        return `
          <div class="page-head">
            <div class="page-title">
              <span>主题中心 v2</span>
              <span class="status-badge ${modified ? 'is-modified' : ''}">${ctrl.getActiveBadge()}</span>
            </div>
            <div class="cmd-row">
              <button type="button" class="btn warn" data-act="restore" ${modified ? '' : 'disabled'}>恢复该主题默认</button>
              <button type="button" class="btn" data-act="undo" ${ctrl.canUndo() ? '' : 'disabled'}>撤销上次应用</button>
            </div>
          </div>

          <section class="card">
            <div class="card-title"><span>官方一键桌面方案（8 套）</span><span class="card-desc">一键重置组件与 Dock 跟随，私人待办与快捷应用永不覆盖</span></div>
            <div class="preset-grid">
              ${list
                .map(
                  (p) => `
                  <button type="button" class="preset-card ${studio.activePresetId === p.id ? 'is-active' : ''}" data-preset="${p.id}">
                    <div class="preset-swatch" style="${swatchGradient(p)}">
                      <span>${materials.MATERIAL_LABELS[p.unifiedMaterial]}</span>
                      <span>${p.particles === 'off' ? '静谧' : p.particles}</span>
                    </div>
                    <div class="preset-head"><span>${p.name}</span><span class="preset-tag">${p.badge}</span></div>
                    <div class="preset-meta">${p.description}</div>
                  </button>`
                )
                .join('')}
            </div>
          </section>

          <section class="card">
            <div class="card-title"><span>玻璃感与通透度独立微调</span><span class="card-desc">0% 轻雾毛玻璃 ～ 100% 晶莹液态通透，同步作用于液态玻璃与 Win11 亚克力</span></div>
            <div class="slider-row">
              <span class="card-desc" style="min-width:60px">轻雾收敛</span>
              <input type="range" min="0" max="100" value="${studio.glassIntensity}" data-glass-intensity />
              <span class="card-desc" style="min-width:60px">晶莹通透</span>
              <span class="slider-val" data-glass-val>${studio.glassIntensity}%</span>
            </div>
          </section>

          <section class="card">
            <div class="card-title"><span>套用范围与保护边界</span></div>
            <p class="card-desc">默认同步视觉、材质、Dock、灵动岛、微氛围与任务栏外观（仅透明/模糊外观，绝不破坏原生任务栏布局）；布局与图标隐藏需主动勾选。</p>
            <div class="scope-pills">
              ${[
                ['widget', '桌面组件材质与样式（重置跟随）', false],
                ['dock', 'Dock 同步材质与圆角', false],
                ['island', '灵动岛皮肤', false],
                ['atmosphere', '微氛围粒子（樱花/萤火虫等）', false],
                ['taskbarAppearance', '任务栏透明外观（原生优先）', false],
                ['applyLayout', '同时应用官方推荐桌面组件布局', true],
                ['applyHideDesktopIcons', '同步隐藏原生桌面图标', true],
              ]
                .map(
                  ([key, label, optin]) => `
                  <label class="scope-pill ${optin ? 'is-optin' : ''}">
                    <input type="checkbox" data-scope="${key}" ${scope[key] ? 'checked' : ''} />
                    <span>${label}</span>
                  </label>`
                )
                .join('')}
            </div>
          </section>
        `;
      }

      function renderDockTab() {
        const { studio } = ctrl.getState();
        const follow = studio.dock.material === 'follow';
        const effMat = follow ? studio.unifiedMaterial : studio.dock.material;
        const theme = materials.resolveSurfaceTheme(effMat, { themeMode: studio.themeMode });
        return `
          <div class="page-head">
            <div class="page-title">
              <span>Dock 材质同步</span>
              <span class="status-badge ${ctrl.canRestorePresetDefault() ? 'is-modified' : ''}">${ctrl.getActiveBadge()}</span>
            </div>
            <button type="button" class="btn warn" data-act="restore" ${ctrl.canRestorePresetDefault() ? '' : 'disabled'}>恢复该主题默认</button>
          </div>

          <section class="card">
            <div class="card-title"><span>Dock 与桌面组件共用物理材质引擎</span></div>
            <p class="card-desc">选择「跟随全局主题材质」后，切换官方主题或全局材质时 Dock 与桌面组件实时保持一致；手动独立覆写会标定为该主题下的自定义模式。</p>
            <div class="mat-grid">
              <button type="button" class="chip-btn ${follow ? 'is-on' : ''}" data-dock-mat="follow">跟随全局主题材质（推荐）</button>
              ${materials.MATERIAL_IDS.map(
                (id) =>
                  `<button type="button" class="chip-btn ${studio.dock.material === id ? 'is-on' : ''}" data-dock-mat="${id}">${materials.MATERIAL_LABELS[id]}</button>`
              ).join('')}
            </div>
            <label class="scope-pill" style="width:fit-content">
              <input type="checkbox" data-dock-blur ${studio.dock.realBackdropBlur ? 'checked' : ''} ${theme.useDwmBlurOnDock ? '' : 'disabled'} />
              <span>${theme.useDwmBlurOnDock ? '开启 DWM 超椭圆实时模糊（模糊后方真实窗口）' : `当前材质（${materials.MATERIAL_LABELS[effMat]}）为不透明表面，自动关闭 DWM 模糊省电`}</span>
            </label>
          </section>
        `;
      }

      function renderInspectorTab() {
        const { studio, inspectorIndex } = ctrl.getState();
        const card = studio.cards[inspectorIndex];
        const meta = widgets.WIDGET_META[inspectorIndex];
        return `
          <div class="page-head">
            <div class="page-title"><span>独立属性浮窗 · WidgetInspectorPanel 预览</span></div>
            <select id="sel-insp-card" class="btn">
              ${studio.cards.map((c, i) => `<option value="${i}" ${i === inspectorIndex ? 'selected' : ''}>${c.name}</option>`).join('')}
            </select>
          </div>
          <div class="inspector-stage">
            <div class="inspector-card">
              <div class="card-title"><span>${meta.name}</span><span class="card-desc">右下角可拖宽（340–560px）零截断</span></div>
              <div>
                <div class="card-desc" style="margin-bottom:6px">尺寸规格（Size Class）</div>
                <div class="mat-grid" style="grid-template-columns:repeat(2,minmax(0,1fr))">
                  ${meta.supportedSizes
                    .map(
                      (sz) =>
                        `<button type="button" class="chip-btn ${card.sizeClass === sz ? 'is-on' : ''}" data-insp-size="${sz}">${presets.SIZE_CLASSES[sz].label}</button>`
                    )
                    .join('')}
                </div>
              </div>
              <div>
                <div class="card-desc" style="margin-bottom:6px">样式变体（Style Variant）</div>
                <div class="mat-grid" style="grid-template-columns:repeat(2,minmax(0,1fr))">
                  ${meta.variants
                    .map(
                      (v) =>
                        `<button type="button" class="chip-btn ${card.styleVariant === v.id ? 'is-on' : ''}" data-insp-variant="${v.id}">${v.name}</button>`
                    )
                    .join('')}
                </div>
              </div>
              <div>
                <div class="card-desc" style="margin-bottom:6px">组件材质（2×3+跟随，零水平裁切）</div>
                <div class="mat-grid">
                  <button type="button" class="chip-btn ${card.material === 'follow' ? 'is-on' : ''}" data-insp-mat="follow">跟随主题</button>
                  ${materials.MATERIAL_IDS.map(
                    (id) =>
                      `<button type="button" class="chip-btn ${card.material === id ? 'is-on' : ''}" data-insp-mat="${id}">${materials.MATERIAL_LABELS[id]}</button>`
                  ).join('')}
                </div>
              </div>
              <div>
                <div class="card-desc" style="margin-bottom:6px">连续缩放（完整保留 60%–180%）</div>
                <div class="slider-row">
                  <input type="range" min="60" max="180" value="${card.scale}" data-insp-scale />
                  <span class="slider-val">${card.scale}%</span>
                </div>
              </div>
            </div>
          </div>
        `;
      }

      function renderPluginsTab() {
        const list = ctrl.getPluginWidgets();
        return `
          <div class="page-head">
            <div class="page-title"><span>插件小组件（lumi-sdk v2 声明式原语）</span></div>
          </div>
          <section class="card">
            <div class="card-title"><span>已授权 desktop-widget 能力的插件</span><span class="card-desc">新安装插件默认关闭不打扰桌面，开启后自动继承 6 套材质与主题同步</span></div>
            ${list
              .map(
                (p) => `
                <div class="plugin-row">
                  <div class="plugin-info">
                    <div style="font-weight:700">${p.title} <span style="opacity:.6;font-weight:400">· ${p.pluginName}</span></div>
                    <div class="card-desc">${p.description}</div>
                    <div class="plugin-tags">
                      <span class="mini-tag">权限：${p.capability}</span>
                      <span class="mini-tag">尺寸：${p.supportedSizes.join(' / ')}</span>
                      <span class="mini-tag">原语：${p.blocksPreview.join(' + ')}</span>
                    </div>
                  </div>
                  <button type="button" class="btn ${p.enabled ? 'primary' : ''}" data-plugin-toggle="${p.key}">${p.enabled ? '已开启（桌面可见）' : '默认关闭（点击开启）'}</button>
                </div>`
              )
              .join('')}
          </section>
        `;
      }

      function render() {
        document.querySelectorAll('.nav-btn').forEach((b) => {
          b.classList.toggle('is-on', b.dataset.tab === activeTab);
        });
        if (activeTab === 'themes') pane.innerHTML = renderThemesTab();
        else if (activeTab === 'dock') pane.innerHTML = renderDockTab();
        else if (activeTab === 'inspector') pane.innerHTML = renderInspectorTab();
        else pane.innerHTML = renderPluginsTab();
      }

      document.querySelectorAll('.nav-btn').forEach((b) => {
        b.addEventListener('click', () => {
          activeTab = b.dataset.tab;
          render();
        });
      });

      document.getElementById('vp-1260').addEventListener('click', () => {
        frame.classList.remove('vp-narrow');
        document.getElementById('vp-1260').classList.add('is-on');
        document.getElementById('vp-860').classList.remove('is-on');
      });
      document.getElementById('vp-860').addEventListener('click', () => {
        frame.classList.add('vp-narrow');
        document.getElementById('vp-860').classList.add('is-on');
        document.getElementById('vp-1260').classList.remove('is-on');
      });
      document.getElementById('btn-mode').addEventListener('click', () => {
        frame.classList.toggle('dark');
      });

      pane.addEventListener('click', (e) => {
        const presetBtn = e.target.closest('[data-preset]');
        if (presetBtn) {
          ctrl.selectPreset(presetBtn.dataset.preset);
          render();
          showToast(`已一键应用官方主题「${ctrl.getActiveBadge()}」`);
          return;
        }
        const act = e.target.closest('[data-act]')?.dataset.act;
        if (act === 'restore') {
          ctrl.restorePresetDefault();
          render();
          showToast(`已恢复「${ctrl.getActiveBadge()}」默认配置`);
          return;
        }
        if (act === 'undo') {
          ctrl.undoLastAction();
          render();
          showToast('已单步撤销上次操作');
          return;
        }
        const dockMat = e.target.closest('[data-dock-mat]')?.dataset.dockMat;
        if (dockMat) {
          ctrl.setDockMaterialOverride(dockMat);
          render();
          showToast(dockMat === 'follow' ? 'Dock 已切回跟随全局主题材质' : 'Dock 已切换为独立材质（已标定自定义模式）');
          return;
        }
        const inspSize = e.target.closest('[data-insp-size]')?.dataset.inspSize;
        if (inspSize) {
          ctrl.updateInspector({ sizeClass: inspSize });
          render();
          return;
        }
        const inspVariant = e.target.closest('[data-insp-variant]')?.dataset.inspVariant;
        if (inspVariant) {
          ctrl.updateInspector({ styleVariant: inspVariant });
          render();
          return;
        }
        const inspMat = e.target.closest('[data-insp-mat]')?.dataset.inspMat;
        if (inspMat) {
          ctrl.updateInspector({ material: inspMat });
          render();
          return;
        }
        const plugKey = e.target.closest('[data-plugin-toggle]')?.dataset.pluginToggle;
        if (plugKey) {
          const cur = ctrl.getPluginWidgets().find((p) => p.key === plugKey);
          ctrl.togglePluginWidget(plugKey, !cur.enabled);
          render();
          showToast(!cur.enabled ? `已开启插件小组件「${cur.title}」` : `已关闭插件小组件「${cur.title}」（通知插件暂停轮询）`);
        }
      });

      pane.addEventListener('change', (e) => {
        if (e.target.dataset.scope) {
          ctrl.setScope(e.target.dataset.scope, e.target.checked);
          render();
        } else if (e.target.hasAttribute('data-dock-blur')) {
          ctrl.setDockRealBlur(e.target.checked);
          render();
        } else if (e.target.id === 'sel-insp-card') {
          ctrl.setInspectorCard(Number(e.target.value));
          render();
        }
      });

      pane.addEventListener('input', (e) => {
        if (e.target.hasAttribute('data-insp-scale')) {
          ctrl.updateInspector({ scale: Number(e.target.value) });
          const valEl = pane.querySelector('.slider-val');
          if (valEl) valEl.textContent = `${e.target.value}%`;
        } else if (e.target.hasAttribute('data-glass-intensity')) {
          ctrl.setGlassIntensity(Number(e.target.value));
          const valEl = pane.querySelector('[data-glass-val]');
          if (valEl) valEl.textContent = `${e.target.value}%`;
          const badge = pane.querySelector('.status-badge');
          if (badge) {
            badge.textContent = ctrl.getActiveBadge();
            badge.classList.toggle('is-modified', ctrl.canRestorePresetDefault());
          }
          const restoreBtn = pane.querySelector('[data-act="restore"]');
          if (restoreBtn) restoreBtn.disabled = !ctrl.canRestorePresetDefault();
        }
      });

      render();
    });
  }

  return {
    createSettingsV2Controller,
  };
});
