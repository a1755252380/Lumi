(function (root, factory) {
  const materials =
    typeof module === 'object' && module.exports
      ? require('./materials.js')
      : root.LumiMaterials;
  const icons =
    typeof module === 'object' && module.exports
      ? require('./icons.js')
      : root.LumiIcons;
  const api = factory(materials, icons);
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.LumiDock = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function (materials, icons) {
  'use strict';

  const DOCK_APPS = Object.freeze([
    { id: 'finder', name: '文件', icon: 'folder', bg: 'linear-gradient(145deg, #38bdf8, #2563eb)' },
    { id: 'browser', name: '浏览器', icon: 'compass', bg: 'linear-gradient(145deg, #60a5fa, #4f46e5)' },
    { id: 'terminal', name: '终端', icon: 'terminal', bg: 'linear-gradient(145deg, #334155, #0f172a)' },
    { id: 'music', name: '音乐', icon: 'music', bg: 'linear-gradient(145deg, #fb7185, #e11d48)' },
    { id: 'notes', name: '便签', icon: 'calendar', bg: 'linear-gradient(145deg, #fbbf24, #d97706)' },
    { id: 'studio', name: '组件', icon: 'layers', bg: 'linear-gradient(145deg, #34d399, #059669)' },
    { id: 'settings', name: '设置', icon: 'gear', bg: 'linear-gradient(145deg, #94a3b8, #475569)' },
  ]);

  function resolveEffectiveDockMaterial(state) {
    if (!state?.dock) return 'liquid_glass';
    if (state.dock.material === 'follow') {
      return materials.normalizeMaterialId(state.unifiedMaterial);
    }
    return materials.normalizeMaterialId(state.dock.material);
  }

  function renderDockHtml(state, surfaceTheme) {
    const effective = resolveEffectiveDockMaterial(state);
    const edge = state.dock?.edge || 'bottom';
    const vertical = edge === 'left' || edge === 'right';
    const w = vertical ? 68 : 420;
    const h = vertical ? 420 : 68;
    const r = Math.min(28, Math.max(12, Number(state.dock?.cornerRadius) || 22));
    const squirclePath = materials.buildSquirclePath(w, h, r, 0.6);
    const mono = surfaceTheme.chartMode === 'monochrome_ink';

    const items = DOCK_APPS.map((app) => {
      const tileBg = mono ? surfaceTheme.subSurfaceBg : app.bg;
      const iconColor = mono ? surfaceTheme.inkCss : '#ffffff';
      const tileBorder = mono ? `1px solid ${surfaceTheme.subSurfaceBorder}` : '1px solid rgba(255,255,255,0.22)';
      return `<button type="button" class="dock-item" title="${app.name}" aria-label="${app.name}"><span class="dock-icon" style="background:${tileBg};border:${tileBorder}">${icons.renderIconSvg(app.icon, { size: 20, color: iconColor, strokeWidth: 1.7 })}</span><span class="dock-dot" style="background:${surfaceTheme.accentPalette.primary}"></span></button>`;
    }).join('');

    const modeHint = surfaceTheme.useDwmBlurOnDock
      ? state.dock.realBackdropBlur
        ? 'DWM 超椭圆实时模糊'
        : '壁纸光学折射'
      : '同源物理材质直绘';

    const rimSvg = materials.renderSquircleRimSvg(w, h, r, surfaceTheme, `dock_${edge}`);

    return `
      <div class="dock-shell edge-${edge}" data-material="${effective}" data-follow="${state.dock.material === 'follow'}">
        <div class="dock-surface-wrap" style="width:${w}px;height:${h}px;filter:${surfaceTheme.dropShadowCss}">
          <div class="dock-surface surface-${effective} ${surfaceTheme.isLight ? 'is-light-mat' : 'is-dark-mat'}" style="width:${w}px;height:${h}px;${surfaceTheme.surfaceCss}${surfaceTheme.rimCss}--glass-hi:${surfaceTheme.glassHighlightOpacity || 0};clip-path:path('${squirclePath}');color:${surfaceTheme.inkCss}">
            <div class="dock-sheen"></div>
            <div class="dock-items">${items}</div>
            ${rimSvg}
          </div>
        </div>
        <div class="dock-caption" style="color:${surfaceTheme.mutedCss}">Dock · ${state.dock.material === 'follow' ? '跟随主题' : '独立覆写'} · ${modeHint}</div>
      </div>
    `;
  }

  return {
    DOCK_APPS,
    resolveEffectiveDockMaterial,
    renderDockHtml,
  };
});
