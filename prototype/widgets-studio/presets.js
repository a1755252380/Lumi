(function (root, factory) {
  const materials =
    typeof module === 'object' && module.exports
      ? require('./materials.js')
      : root.LumiMaterials;
  const api = factory(materials);
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.LumiPresets = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function (materials) {
  'use strict';

  const SIZE_CLASSES = Object.freeze({
    small: { id: 'small', label: 'Small · 1×1', w: 168, h: 168 },
    medium: { id: 'medium', label: 'Medium · 2×1', w: 352, h: 168 },
    square: { id: 'square', label: 'Square · 2×2', w: 352, h: 352 },
    wide: { id: 'wide', label: 'Wide · 4×2', w: 520, h: 216 },
    banner: { id: 'banner', label: 'Banner · 紧凑条', w: 312, h: 104 },
  });

  const DEFAULT_APPLY_SCOPE = Object.freeze({
    app: true,
    island: true,
    dock: true,
    widget: true,
    atmosphere: true,
    taskbarAppearance: true,
    applyLayout: false,
    applyHideDesktopIcons: false,
  });

  const OFFICIAL_PRESETS = Object.freeze([
    {
      id: 'liquid_glass_light',
      name: '液态极简白',
      badge: '重制',
      description: '浅色液态玻璃折射 + 巨幕极简时钟 + 磨砂音乐 + 底部通透 Dock + 轻透任务栏',
      themeMode: 'light',
      accent: '#0284c7',
      unifiedMaterial: 'liquid_glass',
      wallpaper: 'daylight_minimal',
      islandSkin: 'liquid_glass',
      dockEdge: 'bottom',
      dockCornerRadius: 24,
      dockRealBlur: true,
      particles: 'off',
      taskbarMode: 'clear',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'minimal_poster', sizeClass: 'medium' },
        1: { styleVariant: 'frosted_album', sizeClass: 'medium' },
        5: { styleVariant: 'solar_arc', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'medium', center: [0.5, 0.2] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.19, 0.72] },
        { slot: 5, enabled: true, sizeClass: 'medium', center: [0.81, 0.22] },
        { slot: 7, enabled: true, sizeClass: 'medium', center: [0.81, 0.72] },
      ],
    },
    {
      id: 'obsidian_midnight',
      name: '黑曜暗夜',
      badge: '重制',
      description: '暗夜黑曜釉面 + 机械翻页时钟 + 硬件微趋势 + 经典暗黑灵动岛 + 萤火微光',
      themeMode: 'dark',
      accent: '#38bdf8',
      unifiedMaterial: 'obsidian',
      wallpaper: 'obsidian_night',
      islandSkin: 'default',
      dockEdge: 'bottom',
      dockCornerRadius: 22,
      dockRealBlur: false,
      particles: 'fireflies',
      taskbarMode: 'acrylic',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'mechanical_flip', sizeClass: 'medium' },
        1: { styleVariant: 'vinyl', sizeClass: 'medium' },
        2: { styleVariant: 'sparkline', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'medium', center: [0.5, 0.2] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.2, 0.72] },
        { slot: 2, enabled: true, sizeClass: 'medium', center: [0.8, 0.72] },
        { slot: 6, enabled: true, sizeClass: 'small', center: [0.13, 0.24] },
      ],
    },
    {
      id: 'cyber_neon',
      name: '赛博霓虹',
      badge: '重制',
      description: '暗色高折射棱镜玻璃 + 像素灵动岛 + 细雨微氛围 + 霓虹着色任务栏',
      themeMode: 'dark',
      accent: '#22d3ee',
      unifiedMaterial: 'liquid_glass',
      wallpaper: 'vivid_abstract',
      islandSkin: 'aurora_bar',
      dockEdge: 'bottom',
      dockCornerRadius: 18,
      dockRealBlur: true,
      particles: 'rain',
      taskbarMode: 'neon_tint',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'minimal_poster', sizeClass: 'banner' },
        1: { styleVariant: 'lyric_focus', sizeClass: 'medium' },
        2: { styleVariant: 'sparkline', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'banner', center: [0.5, 0.16] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.2, 0.72] },
        { slot: 2, enabled: true, sizeClass: 'medium', center: [0.8, 0.72] },
        { slot: 3, enabled: true, sizeClass: 'small', center: [0.86, 0.24] },
      ],
    },
    {
      id: 'forest_cream',
      name: '奶油森系',
      badge: '重制',
      description: '昼夜自适应哑光云母 + 柔和樱花微氛围 + 温暖天气与专注倒数日',
      themeMode: 'auto',
      accent: '#10b981',
      unifiedMaterial: 'mica',
      wallpaper: 'daylight_minimal',
      islandSkin: 'liquid_glass',
      dockEdge: 'bottom',
      dockCornerRadius: 24,
      dockRealBlur: true,
      particles: 'sakura',
      taskbarMode: 'blur',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'editorial_serif', sizeClass: 'medium' },
        3: { styleVariant: 'milestone', sizeClass: 'medium' },
        5: { styleVariant: 'solar_arc', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'medium', center: [0.5, 0.22] },
        { slot: 5, enabled: true, sizeClass: 'medium', center: [0.2, 0.7] },
        { slot: 3, enabled: true, sizeClass: 'medium', center: [0.8, 0.7] },
        { slot: 8, enabled: true, sizeClass: 'small', center: [0.14, 0.24] },
      ],
    },
    {
      id: 'macos_studio',
      name: 'macOS Studio',
      badge: '重制',
      description: '自适应液态玻璃底部悬浮 Dock + 刘海灵动岛 + 极净全透明任务栏',
      themeMode: 'auto',
      accent: '#2563eb',
      unifiedMaterial: 'liquid_glass',
      wallpaper: 'daylight_minimal',
      islandSkin: 'default',
      dockEdge: 'bottom',
      dockCornerRadius: 22,
      dockRealBlur: true,
      particles: 'off',
      taskbarMode: 'clear',
      hideDesktopIcons: true,
      widgetStyles: {
        0: { styleVariant: 'minimal_poster', sizeClass: 'banner' },
        1: { styleVariant: 'frosted_album', sizeClass: 'medium' },
        4: { styleVariant: 'tear_page', sizeClass: 'small' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'banner', center: [0.2, 0.18] },
        { slot: 4, enabled: true, sizeClass: 'small', center: [0.86, 0.22] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.2, 0.72] },
        { slot: 5, enabled: true, sizeClass: 'small', center: [0.86, 0.72] },
      ],
    },
    {
      id: 'warm_paper',
      name: '暖纸书房',
      badge: '新增',
      description: '浅暖墨水纸浆肌理 + 杂志衬线时钟 + 撕页日历 + 纯单色印刷待办（零霓虹）',
      themeMode: 'light',
      accent: '#2c2924',
      unifiedMaterial: 'paper',
      wallpaper: 'daylight_minimal',
      islandSkin: 'paper_ink',
      dockEdge: 'bottom',
      dockCornerRadius: 18,
      dockRealBlur: false,
      particles: 'off',
      taskbarMode: 'paper_tint',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'editorial_serif', sizeClass: 'medium' },
        4: { styleVariant: 'tear_page', sizeClass: 'small' },
        7: { styleVariant: 'clean_list', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'medium', center: [0.5, 0.21] },
        { slot: 4, enabled: true, sizeClass: 'small', center: [0.15, 0.24] },
        { slot: 7, enabled: true, sizeClass: 'medium', center: [0.8, 0.7] },
        { slot: 3, enabled: true, sizeClass: 'medium', center: [0.21, 0.7] },
      ],
    },
    {
      id: 'anodized_studio',
      name: '精密工坊',
      badge: '新增',
      description: '阳极氧化金属微拉丝 + 瑞士轨道表盘 + CNC 精密硬件仪表与外设电量',
      themeMode: 'dark',
      accent: '#34d399',
      unifiedMaterial: 'metal',
      wallpaper: 'obsidian_night',
      islandSkin: 'anodized',
      dockEdge: 'bottom',
      dockCornerRadius: 18,
      dockRealBlur: false,
      particles: 'off',
      taskbarMode: 'metal_bar',
      hideDesktopIcons: false,
      widgetStyles: {
        0: { styleVariant: 'swiss_analog', sizeClass: 'small' },
        2: { styleVariant: 'precision_gauges', sizeClass: 'medium' },
        6: { styleVariant: 'device_rack', sizeClass: 'medium' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'small', center: [0.15, 0.24] },
        { slot: 2, enabled: true, sizeClass: 'medium', center: [0.5, 0.24] },
        { slot: 6, enabled: true, sizeClass: 'medium', center: [0.82, 0.7] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.21, 0.7] },
      ],
    },
    {
      id: 'editorial_borderless',
      name: '极境无界',
      badge: '新增',
      description: '壁纸自适应无界悬浮大字报 + 极净悬浮 Dock + 全透明任务栏',
      themeMode: 'auto',
      accent: '#38bdf8',
      unifiedMaterial: 'borderless',
      wallpaper: 'split_half_contrast',
      islandSkin: 'minimal_line',
      dockEdge: 'bottom',
      dockCornerRadius: 22,
      dockRealBlur: false,
      particles: 'off',
      taskbarMode: 'clear',
      hideDesktopIcons: true,
      widgetStyles: {
        0: { styleVariant: 'minimal_poster', sizeClass: 'wide' },
        1: { styleVariant: 'lyric_focus', sizeClass: 'medium' },
        5: { styleVariant: 'solar_arc', sizeClass: 'small' },
      },
      recommendedLayout: [
        { slot: 0, enabled: true, sizeClass: 'medium', center: [0.24, 0.22] },
        { slot: 1, enabled: true, sizeClass: 'medium', center: [0.24, 0.72] },
        { slot: 5, enabled: true, sizeClass: 'medium', center: [0.76, 0.24] },
      ],
    },
  ]);

  function findPreset(id) {
    return OFFICIAL_PRESETS.find((p) => p.id === id) || OFFICIAL_PRESETS[0];
  }

  function mapLegacyClockStyle(legacy) {
    switch (String(legacy || '').toLowerCase()) {
      case 'serif':
        return { styleVariant: 'editorial_serif' };
      case 'flip_card':
        return { styleVariant: 'mechanical_flip' };
      case 'glass_pill':
        return { styleVariant: 'minimal_poster', suggestedSizeClass: 'banner' };
      case 'minimal_typo':
        return { styleVariant: 'minimal_poster', suggestedMaterialHint: 'borderless' };
      case 'modern':
      default:
        return { styleVariant: 'minimal_poster' };
    }
  }

  function clone(obj) {
    return JSON.parse(JSON.stringify(obj));
  }

  function clampScale(scale) {
    const n = Math.round(Number(scale));
    if (!Number.isFinite(n)) return 100;
    return Math.min(180, Math.max(60, n));
  }

  const DEFAULT_CARD_VARIANTS = Object.freeze([
    'minimal_poster',
    'frosted_album',
    'sparkline',
    'milestone',
    'tear_page',
    'solar_arc',
    'device_rack',
    'clean_list',
    'persona_card',
  ]);

  function createDefaultCards() {
    return [
      { id: 0, name: '艺术时钟', enabled: true, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[0], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.5, 0.2], showSeconds: true, showDate: true },
      { id: 1, name: '音乐唱片', enabled: true, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[1], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.2, 0.68] },
      { id: 2, name: '硬件监控', enabled: true, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[2], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.8, 0.68] },
      { id: 3, name: '倒数日与便签', enabled: false, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[3], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.2, 0.24], title: 'v3.2 正式发布', targetDate: '2027-01-20' },
      { id: 4, name: '极简日历', enabled: true, sizeClass: 'small', styleVariant: DEFAULT_CARD_VARIANTS[4], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.14, 0.24] },
      { id: 5, name: '天气与环境', enabled: true, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[5], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.8, 0.24] },
      { id: 6, name: '外设电量', enabled: false, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[6], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.8, 0.48] },
      { id: 7, name: '今日待办', enabled: true, sizeClass: 'medium', styleVariant: DEFAULT_CARD_VARIANTS[7], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.5, 0.68], hideDone: false },
      { id: 8, name: '陪伴微光', enabled: false, sizeClass: 'small', styleVariant: DEFAULT_CARD_VARIANTS[8], material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.14, 0.48] },
    ];
  }

  function createDefaultPluginCards() {
    return {
      'lumi.ai-quota:daily_budget': {
        key: 'lumi.ai-quota:daily_budget',
        pluginId: 'lumi.ai-quota',
        pluginName: 'AI 额度管家',
        widgetId: 'daily_budget',
        title: '今日 AI 额度',
        description: '复用宿主 AI 账本统计今日调用与剩余额度',
        supportedSizes: ['small', 'medium'],
        blocksPreview: ['Hero', 'Progress', 'Sparkline'],
        capability: 'desktop-widget',
        enabled: false,
        card: { sizeClass: 'medium', material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.5, 0.45] },
      },
      'lumi.salary-ticker:today_income': {
        key: 'lumi.salary-ticker:today_income',
        pluginId: 'lumi.salary-ticker',
        pluginName: '班次计量器',
        widgetId: 'today_income',
        title: '今日班次进度',
        description: '展示工作班次进度与休息倒计时（纯本地计算）',
        supportedSizes: ['small', 'medium', 'banner'],
        blocksPreview: ['Hero', 'Progress', 'ActionBar'],
        capability: 'desktop-widget',
        enabled: false,
        card: { sizeClass: 'banner', material: 'follow', opacity: 100, scale: 100, locked: false, center: [0.5, 0.5] },
      },
    };
  }

  function clampGlassIntensity(val) {
    const n = Math.round(Number(val));
    if (!Number.isFinite(n)) return 65;
    return Math.min(100, Math.max(0, n));
  }

  function presetGlassIntensity(preset) {
    return preset?.glassIntensity !== undefined ? preset.glassIntensity : 65;
  }

  function captureUndoSnapshot(state) {
    return {
      activePresetId: state.activePresetId,
      wallpaper: state.wallpaper,
      themeMode: state.themeMode,
      accent: state.accent,
      unifiedMaterial: state.unifiedMaterial,
      glassIntensity: state.glassIntensity,
      islandSkin: state.islandSkin,
      particles: state.particles,
      taskbarMode: state.taskbarMode,
      hideDesktopIcons: state.hideDesktopIcons,
      dock: clone(state.dock),
      cards: clone(state.cards),
      pluginCards: clone(state.pluginCards),
    };
  }

  function createInitialState() {
    const preset = OFFICIAL_PRESETS[0];
    return {
      activePresetId: preset.id,
      wallpaper: preset.wallpaper,
      themeMode: preset.themeMode,
      accent: preset.accent,
      unifiedMaterial: preset.unifiedMaterial,
      glassIntensity: presetGlassIntensity(preset),
      islandSkin: preset.islandSkin,
      particles: preset.particles,
      taskbarMode: preset.taskbarMode,
      hideDesktopIcons: preset.hideDesktopIcons,
      reducedMotion: false,
      dock: {
        edge: preset.dockEdge,
        material: 'follow',
        realBackdropBlur: preset.dockRealBlur,
        cornerRadius: preset.dockCornerRadius,
      },
      cards: createDefaultCards(),
      pluginCards: createDefaultPluginCards(),
      todos: [
        { id: 't1', text: '确认 6 套物理材质在半明半暗壁纸下的对比度', done: true },
        { id: 't2', text: '验收 9 款桌面组件多尺寸切换与矢量图标', done: false },
        { id: 't3', text: '检查官方主题一键重置跟随与单步撤销', done: false },
      ],
      media: {
        playing: true,
        trackIndex: 0,
        tracks: [
          { title: 'Weightless Horizon', artist: 'Aether Ensemble', album: 'Glass Studies', progress: 0.42, durationSec: 238, palette: ['#0ea5e9', '#6366f1'] },
          { title: 'Kyoto Rain at Dawn', artist: 'Haruka Sato', album: 'Warm Paper', progress: 0.64, durationSec: 194, palette: ['#f59e0b', '#ec4899'] },
          { title: 'Dieter 1968', artist: 'Studio Braun', album: 'Anodized', progress: 0.28, durationSec: 215, palette: ['#10b981', '#0f766e'] },
        ],
      },
      hardware: {
        cpuPct: 28,
        memPct: 54,
        memUsedGb: 17.3,
        memTotalGb: 32,
        gpuPct: null, // 未采集时不画假占位
        cpuHistory: [18, 22, 20, 26, 35, 31, 24, 29, 34, 27, 25, 28],
        memHistory: [51, 51, 52, 52, 53, 54, 54, 53, 54, 54, 54, 54],
      },
      weather: {
        city: '杭州',
        tempC: 19,
        feelsLikeC: 18,
        humidity: 52,
        windKmh: 11,
        condition: '晴间多云',
        icon: 'weather_partly_cloudy',
        sunrise: '06:51',
        sunset: '17:08',
        solarProgress: 0.58,
        updatedAt: '3 分钟前',
      },
      devices: [
        { name: 'MX Master 3S', kind: 'mouse', pct: 84, charging: false },
        { name: 'Keychron Q1 Pro', kind: 'keyboard', pct: 62, charging: false },
        { name: 'AirPods Pro', kind: 'headset', pct: 21, charging: true },
      ],
      companion: {
        persona: '微光',
        status: '安静陪伴中',
        message: '下午光线很柔和，专注完手头这段代码记得起身活动一下。',
        lastAction: '',
      },
      calendarMonthOffset: 0,
      undoStack: [],
    };
  }

  function applyPreset(state, presetId, scopeOverride = {}) {
    const preset = findPreset(presetId);
    const scope = { ...DEFAULT_APPLY_SCOPE, ...scopeOverride };
    const next = clone(state);
    next.undoStack = [...(state.undoStack || []).slice(-9), captureUndoSnapshot(state)];

    if (scope.app) {
      next.themeMode = preset.themeMode;
      next.accent = preset.accent;
      next.wallpaper = preset.wallpaper;
    }
    if (scope.island) {
      next.islandSkin = preset.islandSkin;
    }
    if (scope.widget) {
      next.unifiedMaterial = materials.normalizeMaterialId(preset.unifiedMaterial);
      next.glassIntensity = presetGlassIntensity(preset);
      for (const card of next.cards) {
        card.material = 'follow';
        card.glassIntensity = null;
        const style = preset.widgetStyles?.[card.id];
        card.styleVariant = style?.styleVariant || DEFAULT_CARD_VARIANTS[card.id];
        if (scope.applyLayout && style?.sizeClass) {
          card.sizeClass = style.sizeClass;
        }
      }
      for (const key of Object.keys(next.pluginCards || {})) {
        next.pluginCards[key].card.material = 'follow';
      }
    }
    if (scope.dock) {
      next.dock.material = 'follow';
      next.dock.edge = preset.dockEdge;
      next.dock.cornerRadius = preset.dockCornerRadius;
      next.dock.realBackdropBlur = preset.dockRealBlur;
    }
    if (scope.atmosphere) {
      next.particles = preset.particles;
    }
    if (scope.taskbarAppearance) {
      next.taskbarMode = preset.taskbarMode;
    }
    if (scope.applyHideDesktopIcons) {
      next.hideDesktopIcons = preset.hideDesktopIcons;
    }
    if (scope.applyLayout && Array.isArray(preset.recommendedLayout)) {
      const layoutMap = new Map(preset.recommendedLayout.map((item) => [item.slot, item]));
      for (const card of next.cards) {
        const slot = layoutMap.get(card.id);
        if (slot) {
          card.enabled = Boolean(slot.enabled);
          if (slot.sizeClass) card.sizeClass = slot.sizeClass;
          if (slot.center) card.center = [...slot.center];
        } else {
          card.enabled = false;
        }
      }
    }

    next.activePresetId = preset.id;
    return next;
  }

  function updateCard(state, index, patch) {
    const next = clone(state);
    const card = next.cards[index];
    if (!card) return next;
    Object.assign(card, patch);
    if (patch.scale !== undefined) {
      card.scale = clampScale(patch.scale);
    }
    if (patch.opacity !== undefined) {
      card.opacity = Math.min(100, Math.max(20, Math.round(Number(patch.opacity) || 100)));
    }
    if (patch.material !== undefined && patch.material !== 'follow') {
      card.material = materials.normalizeMaterialId(patch.material);
    }
    if (patch.glassIntensity !== undefined) {
      card.glassIntensity =
        patch.glassIntensity === null ? null : clampGlassIntensity(patch.glassIntensity);
    }
    return next;
  }

  function updateDock(state, patch) {
    const next = clone(state);
    Object.assign(next.dock, patch);
    if (patch.material !== undefined && patch.material !== 'follow') {
      next.dock.material = materials.normalizeMaterialId(patch.material);
    }
    return next;
  }

  function updateGlobal(state, patch) {
    const next = clone(state);
    Object.assign(next, patch);
    if (patch.unifiedMaterial !== undefined) {
      next.unifiedMaterial = materials.normalizeMaterialId(patch.unifiedMaterial);
    }
    if (patch.glassIntensity !== undefined) {
      next.glassIntensity = clampGlassIntensity(patch.glassIntensity);
    }
    return next;
  }

  function isPresetModified(state) {
    const preset = OFFICIAL_PRESETS.find((p) => p.id === state.activePresetId);
    if (!preset) return false;
    if (
      state.themeMode !== preset.themeMode ||
      state.accent !== preset.accent ||
      state.unifiedMaterial !== preset.unifiedMaterial ||
      state.glassIntensity !== presetGlassIntensity(preset) ||
      state.islandSkin !== preset.islandSkin ||
      state.particles !== preset.particles ||
      state.taskbarMode !== preset.taskbarMode ||
      state.dock.material !== 'follow' ||
      state.dock.edge !== preset.dockEdge ||
      state.dock.cornerRadius !== preset.dockCornerRadius ||
      state.dock.realBackdropBlur !== preset.dockRealBlur
    ) {
      return true;
    }
    for (const card of state.cards) {
      if (card.material !== 'follow') return true;
      if (card.glassIntensity !== undefined && card.glassIntensity !== null) return true;
      const expectedVariant = preset.widgetStyles?.[card.id]?.styleVariant || DEFAULT_CARD_VARIANTS[card.id];
      if (card.styleVariant !== expectedVariant) {
        return true;
      }
    }
    for (const pCard of Object.values(state.pluginCards || {})) {
      if (pCard.card.material !== 'follow') return true;
    }
    return false;
  }

  function presetDisplayLabel(state) {
    const preset = findPreset(state.activePresetId);
    return isPresetModified(state) ? `${preset.name} · 自定义` : preset.name;
  }

  function restorePresetDefault(state) {
    return applyPreset(state, state.activePresetId, {
      ...DEFAULT_APPLY_SCOPE,
      applyLayout: false,
      applyHideDesktopIcons: false,
    });
  }

  function undoLastApply(state) {
    if (!state.undoStack || state.undoStack.length === 0) return state;
    const next = clone(state);
    const snap = next.undoStack.pop();
    Object.assign(next, {
      activePresetId: snap.activePresetId,
      wallpaper: snap.wallpaper,
      themeMode: snap.themeMode,
      accent: snap.accent,
      unifiedMaterial: snap.unifiedMaterial,
      glassIntensity: snap.glassIntensity,
      islandSkin: snap.islandSkin,
      particles: snap.particles,
      taskbarMode: snap.taskbarMode,
      hideDesktopIcons: snap.hideDesktopIcons,
      dock: snap.dock,
      cards: snap.cards,
      pluginCards: snap.pluginCards,
    });
    return next;
  }

  return {
    SIZE_CLASSES,
    DEFAULT_APPLY_SCOPE,
    OFFICIAL_PRESETS,
    findPreset,
    mapLegacyClockStyle,
    clampScale,
    createInitialState,
    applyPreset,
    updateCard,
    updateDock,
    updateGlobal,
    isPresetModified,
    presetDisplayLabel,
    restorePresetDefault,
    undoLastApply,
  };
});
