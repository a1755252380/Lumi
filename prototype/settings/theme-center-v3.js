(function (root, factory) {
  if (typeof module === "object" && module.exports) {
    module.exports = factory();
  } else {
    root.ThemeCenterV3 = factory();
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  const CUSTOM_PRESET = {
    id: "custom",
    label: "自定义主题",
    sky: "#3E4E78",
    glow: "#C4B5FD",
    hill: "#4E5888",
    base: "#1B2038",
    lightIsland: true,
    dockBg: "rgba(245, 247, 255, 0.8)",
    dockRadius: 12,
    clockColor: "#F4F5FF",
    surface: "glass",
  };

  // 与 crates/apps/lumi-settings/ui/pages/personalization.slint 保持完全一致
  const OFFICIAL_PRESETS = [
    {
      id: "liquid_glass_light",
      label: "液态极简白",
      sky: "#669CDB",
      glow: "#FFF1DC",
      hill: "#5077AC",
      base: "#14375A",
      lightIsland: true,
      dockBg: "rgba(255, 255, 255, 0.6)",
      dockRadius: 12,
      clockColor: "#FFFFFF",
      surface: "glass",
    },
    {
      id: "obsidian_midnight",
      label: "黑曜暗夜",
      sky: "#111933",
      glow: "#917DB5",
      hill: "#423E75",
      base: "#111629",
      lightIsland: false,
      dockBg: "rgba(27, 32, 54, 0.8)",
      dockRadius: 10,
      clockColor: "#F3EDFF",
      surface: "obsidian",
    },
    {
      id: "cyber_neon",
      label: "赛博霓虹",
      sky: "#241356",
      glow: "#FF7CBA",
      hill: "#8646C8",
      base: "#1E1550",
      lightIsland: false,
      dockBg: "rgba(156, 142, 252, 0.54)",
      dockRadius: 14,
      clockColor: "#FFE2FA",
      surface: "obsidian",
    },
    {
      id: "forest_cream",
      label: "奶油森系",
      sky: "#83B9AD",
      glow: "#FFEDBF",
      hill: "#57867D",
      base: "#163E42",
      lightIsland: true,
      dockBg: "rgba(231, 234, 255, 0.66)",
      dockRadius: 13,
      clockColor: "#F4FFE4",
      surface: "acrylic",
    },
    {
      id: "macos_studio",
      label: "macOS Studio",
      sky: "#6D8FE2",
      glow: "#F8BCDC",
      hill: "#685AA8",
      base: "#1F285C",
      lightIsland: true,
      dockBg: "rgba(255, 255, 255, 0.6)",
      dockRadius: 11,
      clockColor: "#F8F4FF",
      surface: "glass",
    },
    {
      id: "warm_paper",
      label: "暖纸书房",
      sky: "#E7DFD1",
      glow: "#F7F2E8",
      hill: "#CBBFA9",
      base: "#8B7E6A",
      lightIsland: true,
      dockBg: "rgba(244, 242, 236, 0.9)",
      dockRadius: 9,
      clockColor: "#242320",
      surface: "paper",
    },
    {
      id: "anodized_studio",
      label: "精密工坊",
      sky: "#232833",
      glow: "#4B5566",
      hill: "#323846",
      base: "#151820",
      lightIsland: false,
      dockBg: "rgba(42, 47, 58, 0.91)",
      dockRadius: 9,
      clockColor: "#E2E8F0",
      surface: "obsidian",
    },
    {
      id: "editorial_borderless",
      label: "极境无界",
      sky: "#2D3748",
      glow: "#94A3B8",
      hill: "#334155",
      base: "#0F172A",
      lightIsland: false,
      dockBg: "rgba(15, 23, 42, 0.25)",
      dockRadius: 14,
      clockColor: "#FFFFFF",
      surface: "glass",
    },
  ];

  const ALL_PRESETS = [CUSTOM_PRESET, ...OFFICIAL_PRESETS];

  const SCOPE_APPEARANCE = [
    { key: "materialFollow", label: "设置中心材质", shortcut: true },
    { key: "scopeApp", label: "设置中心配色" },
    { key: "scopeIsland", label: "灵动岛配色" },
    { key: "scopeDock", label: "Dock 材质" },
    { key: "scopeWidget", label: "桌面组件材质与样式" },
    { key: "scopeAtmosphere", label: "微氛围粒子" },
    { key: "scopeTaskbar", label: "任务栏透明外观" },
  ];

  const SCOPE_LAYOUT = [
    { key: "scopeLayout", label: "套用官方推荐组件布局" },
    { key: "scopeHideIcons", label: "同步隐藏桌面图标" },
  ];

  const DEFAULT_SCOPE = {
    materialFollow: true,
    scopeApp: true,
    scopeIsland: true,
    scopeDock: true,
    scopeWidget: true,
    scopeAtmosphere: true,
    scopeTaskbar: true,
    scopeLayout: false,
    scopeHideIcons: false,
  };

  // 默认小组件开关状态还原用户截图
  const DEFAULT_WIDGETS = [
    { id: "clock", name: "艺术时钟", enabled: true },
    { id: "vinyl", name: "音乐唱片", enabled: false },
    { id: "hardware", name: "硬件监控", enabled: true },
    { id: "countdown", name: "倒数日", enabled: false },
    { id: "calendar", name: "极简日历", enabled: true },
    { id: "weather", name: "天气预报", enabled: true },
    { id: "battery", name: "外设电量", enabled: true },
    { id: "todo", name: "待办事项", enabled: false },
    { id: "chat", name: "陪伴聊天", enabled: false },
  ];

  function clone(value) {
    return JSON.parse(JSON.stringify(value));
  }

  function findPreset(id) {
    return ALL_PRESETS.find((item) => item.id === id) || CUSTOM_PRESET;
  }

  function scopesEqual(a, b) {
    return Object.keys(DEFAULT_SCOPE).every((key) => Boolean(a[key]) === Boolean(b[key]));
  }

  function createThemeCenterV3Controller() {
    let state = {
      activePreset: "custom",
      activeModified: false,
      previewPreset: "custom",
      importName: "",
      scene: 0,
      scopeExpanded: false,
      scope: clone(DEFAULT_SCOPE),
      committedScope: clone(DEFAULT_SCOPE),
      undoSnapshot: null,
      widgetsEnabled: true,
      widgetsAmbient: false,
      widgets: clone(DEFAULT_WIDGETS),
      lastToast: "",
    };

    function isDirty() {
      return (
        state.importName !== "" ||
        state.previewPreset !== state.activePreset ||
        !scopesEqual(state.scope, state.committedScope)
      );
    }

    function notify(message) {
      state.lastToast = message;
      return message;
    }

    return {
      getState() {
        return {
          ...clone(state),
          dirty: isDirty(),
          canUndo: state.undoSnapshot !== null,
          presets: clone(OFFICIAL_PRESETS),
          customPreset: clone(CUSTOM_PRESET),
        };
      },

      getScopeSummary() {
        const appearanceKeys = SCOPE_APPEARANCE.map((item) => item.key);
        const appearanceCount = appearanceKeys.filter((key) => state.scope[key]).length;
        return {
          appearanceCount,
          appearanceTotal: appearanceKeys.length,
          hasLayout: Boolean(state.scope.scopeLayout),
          hasHideIcons: Boolean(state.scope.scopeHideIcons),
          highImpactCount:
            (state.scope.scopeLayout ? 1 : 0) + (state.scope.scopeHideIcons ? 1 : 0),
        };
      },

      getWidgetSummary() {
        const enabledCount = state.widgets.filter((item) => item.enabled).length;
        return {
          enabledCount,
          totalCount: state.widgets.length,
          allDisabled: !state.widgetsEnabled,
        };
      },

      getCurrentPreset() {
        return clone(findPreset(state.previewPreset));
      },

      selectPreset(id) {
        const target = findPreset(id);
        state.previewPreset = target.id;
        state.importName = "";
        return this.getState();
      },

      setScene(sceneIndex) {
        state.scene = Math.max(0, Math.min(2, Number(sceneIndex) || 0));
        return this.getState();
      },

      toggleScopeExpanded() {
        state.scopeExpanded = !state.scopeExpanded;
        return this.getState();
      },

      setScopeOption(key, value) {
        if (!(key in DEFAULT_SCOPE)) return this.getState();
        state.scope[key] = Boolean(value);
        return this.getState();
      },

      selectAllAppearance() {
        SCOPE_APPEARANCE.forEach((item) => {
          state.scope[item.key] = true;
        });
        notify("已全选 7 项外观与材质同步");
        return this.getState();
      },

      applyPreview() {
        if (!isDirty()) return this.getState();
        state.undoSnapshot = {
          activePreset: state.activePreset,
          activeModified: state.activeModified,
          committedScope: clone(state.committedScope),
        };
        const nextName = state.importName || findPreset(state.previewPreset).label;
        state.activePreset = state.previewPreset;
        state.activeModified = false;
        state.importName = "";
        state.committedScope = clone(state.scope);
        notify(`已应用「${nextName}」`);
        return this.getState();
      },

      discardPreview() {
        state.previewPreset = state.activePreset;
        state.importName = "";
        state.scope = clone(state.committedScope);
        notify("已放弃预览");
        return this.getState();
      },

      undoLastApply() {
        if (!state.undoSnapshot) return this.getState();
        const prev = state.undoSnapshot;
        state.activePreset = prev.activePreset;
        state.activeModified = prev.activeModified;
        state.previewPreset = prev.activePreset;
        state.importName = "";
        state.committedScope = clone(prev.committedScope);
        state.scope = clone(prev.committedScope);
        state.undoSnapshot = null;
        notify(`已撤销并恢复「${findPreset(state.activePreset).label}」`);
        return this.getState();
      },

      saveCustomStyle() {
        state.activePreset = "custom";
        state.activeModified = false;
        state.previewPreset = "custom";
        notify("已将当前外观保存为「自定义主题」（原型模拟）");
        return this.getState();
      },

      restorePresetDefault() {
        if (state.activePreset === "custom" || !state.activeModified) return this.getState();
        state.undoSnapshot = {
          activePreset: state.activePreset,
          activeModified: true,
          committedScope: clone(state.committedScope),
        };
        state.activeModified = false;
        notify(`已恢复「${findPreset(state.activePreset).label}」默认样式`);
        return this.getState();
      },

      simulateModified() {
        if (state.activePreset === "custom") {
          state.activePreset = "liquid_glass_light";
          state.previewPreset = "liquid_glass_light";
        }
        state.activeModified = !state.activeModified;
        notify(
          state.activeModified
            ? `已模拟「${findPreset(state.activePreset).label} · 自定义」状态`
            : "已清除模拟微调标记"
        );
        return this.getState();
      },

      importMockBundle() {
        state.previewPreset = "macos_studio";
        state.importName = "晨雾玻璃.lumi-theme";
        notify("已载入导入预览（不会立即修改桌面）");
        return this.getState();
      },

      exportMockBundle() {
        notify(`已导出「${findPreset(state.activePreset).label}」方案包（原型模拟）`);
        return this.getState();
      },

      jumpMaterial() {
        notify("正式版将跳转至「通用与外观 → 界面与主题」（预览不提交）");
        return this.getState();
      },

      setWidgetsEnabled(enabled) {
        state.widgetsEnabled = Boolean(enabled);
        notify(state.widgetsEnabled ? "已开启桌面小组件" : "已关闭桌面小组件（保留单项开关记忆）");
        return this.getState();
      },

      setWidgetsAmbient(enabled) {
        state.widgetsAmbient = Boolean(enabled);
        notify(state.widgetsAmbient ? "已开启静默环境态" : "已关闭静默环境态");
        return this.getState();
      },

      toggleWidget(id, enabled) {
        const target = state.widgets.find((item) => item.id === id);
        if (!target) return this.getState();
        target.enabled = Boolean(enabled);
        notify(`${target.enabled ? "已开启" : "已关闭"}「${target.name}」`);
        return this.getState();
      },

      editDesktop() {
        notify("正式版将打开桌面布局编辑器（原型模拟）");
        return this.getState();
      },

      resetDemo() {
        state = {
          activePreset: "custom",
          activeModified: false,
          previewPreset: "custom",
          importName: "",
          scene: 0,
          scopeExpanded: false,
          scope: clone(DEFAULT_SCOPE),
          committedScope: clone(DEFAULT_SCOPE),
          undoSnapshot: null,
          widgetsEnabled: true,
          widgetsAmbient: false,
          widgets: clone(DEFAULT_WIDGETS),
          lastToast: "",
        };
        notify("已重置示例状态");
        return this.getState();
      },
    };
  }

  // 浏览器端渲染与交互绑定
  if (typeof document !== "undefined") {
    const WIDGET_ICONS = {
      clock: '<circle cx="8" cy="8" r="5.5"/><path d="M8 4.8V8l2.2 1.4"/>',
      vinyl: '<circle cx="8" cy="8" r="5.5"/><circle cx="8" cy="8" r="1.7"/>',
      hardware: '<rect x="3.2" y="3.2" width="9.6" height="9.6" rx="1.6"/><path d="M6 6h4v4H6z"/>',
      countdown: '<path d="M4.5 2.5h7M4.5 13.5h7M5.5 2.5c0 3 5 3 5 5.5s-5 2.5-5 5.5M10.5 2.5c0 3-5 3-5 5.5s5 2.5 5 5.5"/>',
      calendar: '<rect x="2.5" y="3.5" width="11" height="10" rx="1.8"/><path d="M2.5 6.8h11M5.5 2v2.4M10.5 2v2.4"/>',
      weather: '<path d="M5 11.5h6.2a2.5 2.5 0 0 0 .3-5 3.6 3.6 0 0 0-6.8-1A2.8 2.8 0 0 0 5 11.5z"/>',
      battery: '<rect x="2.2" y="4.8" width="10.4" height="6.4" rx="1.4"/><path d="M13.8 6.8v2.4M4.8 7h3.8v2H4.8z"/>',
      todo: '<rect x="2.8" y="2.8" width="10.4" height="10.4" rx="2"/><path d="M5.2 8.2l1.8 1.8 3.8-4"/>',
      chat: '<path d="M3 4.2h10v6.2H7.2L4 12.6v-2.2H3z"/>',
    };

    let vistaUid = 0;
    function escapeHtml(text) {
      return String(text)
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
    }

    function renderVistaSvg(preset, uniqueKey) {
      const uid = `v3_${uniqueKey}_${vistaUid++}`;
      return `<svg class="vista-svg" viewBox="0 0 600 180" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
        <defs>
          <linearGradient id="sky_${uid}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="${preset.sky}"/>
            <stop offset="68%" stop-color="${preset.glow}"/>
            <stop offset="100%" stop-color="${preset.hill}"/>
          </linearGradient>
        </defs>
        <rect width="600" height="180" fill="url(#sky_${uid})"/>
        <circle cx="372" cy="64" r="76" fill="#FFF5CE" fill-opacity="0.26"/>
        <circle cx="372" cy="64" r="19" fill="#FFF8DB"/>
        <ellipse cx="145" cy="176" rx="220" ry="74" fill="${preset.hill}" fill-opacity="0.72"/>
        <ellipse cx="448" cy="172" rx="246" ry="78" fill="${preset.hill}"/>
        <ellipse cx="300" cy="196" rx="340" ry="64" fill="${preset.base}"/>
      </svg>`;
    }

    function initApp() {
      const mount = document.getElementById("theme-center-root");
      const toastEl = document.getElementById("settings-toast");
      const frame = document.getElementById("app-frame");
      if (!mount || !toastEl || !frame) return;

      const controller = createThemeCenterV3Controller();
      let toastTimer = null;

      function showToast(message) {
        if (!message) return;
        if (toastTimer) {
          clearTimeout(toastTimer);
          toastTimer = null;
        }
        toastEl.textContent = message;
        toastEl.hidden = false;
        // 遵守 AGENTS.md §8：轻提示 2.4 秒后自动消失，连续触发时重置计时器
        toastTimer = setTimeout(() => {
          toastEl.hidden = true;
          toastTimer = null;
        }, 2400);
      }

      function renderStageBody(state, preset) {
        if (state.scene === 0) {
          const isLightIsland = state.scope.scopeIsland ? preset.lightIsland : !document.body.classList.contains("dark");
          const clockColor = state.scope.scopeWidget ? preset.clockColor : "#FFFFFF";
          const dockBg = state.scope.scopeDock ? preset.dockBg : "rgba(32, 34, 46, 0.8)";
          const dockIcons = ["#408BF4", "#7557DC", "#31B997", "#F35071", "#25283B", "rgba(255,255,255,0.34)"];
          return `
            ${renderVistaSvg(preset, "hero")}
            ${state.scope.scopeAtmosphere ? '<div class="stage-particles" aria-hidden="true"></div>' : ""}
            ${!state.scope.scopeHideIcons ? '<div class="stage-desktop-icons" aria-hidden="true"><span></span><span></span><span></span></div>' : ""}
            <div class="stage-island ${isLightIsland ? "is-light" : "is-dark"}">• ᴗ •</div>
            <div class="stage-clock" style="color:${clockColor}">
              <div class="stage-clock-time">10:08</div>
              <div class="stage-clock-date">星期日　12 月 20 日</div>
            </div>
            ${state.scope.scopeLayout ? `
              <div class="stage-layout-cards" aria-hidden="true">
                <div class="stage-mini-widget"><span>天气</span><strong>21°</strong></div>
                <div class="stage-mini-widget"><span>待办</span><strong>3 项</strong></div>
              </div>
            ` : ""}
            <div class="stage-dock" style="background:${dockBg};border-radius:${preset.dockRadius}px" aria-hidden="true">
              ${dockIcons.map((color) => `<i style="background:${color}"></i>`).join("")}
            </div>
            <div class="stage-taskbar ${state.scope.scopeTaskbar ? "is-transparent" : ""}" aria-hidden="true"></div>
          `;
        }

        const isDarkSurface = preset.surface === "obsidian" || document.body.classList.contains("dark");
        const mockBg = preset.surface === "paper"
          ? "linear-gradient(140deg,#f5ead7,#dfd0b8)"
          : preset.surface === "obsidian"
            ? "linear-gradient(140deg,#2c314b,#121423)"
            : `linear-gradient(135deg,${preset.sky},${preset.glow})`;
        const panelBg = isDarkSurface ? "rgba(20, 24, 38, 0.82)" : "rgba(255, 255, 255, 0.82)";
        const ink = isDarkSurface ? "#f3f6ff" : "#1f2937";
        const accent = preset.surface === "paper" ? "#88502f" : preset.surface === "obsidian" ? "#b8b6ed" : "#385e9a";
        return `
          <div class="stage-app-mock" style="background:${mockBg}">
            <div class="mock-window" style="background:${panelBg};color:${ink}">
              ${state.scene === 1 ? `
                <div class="mock-sidebar" style="background:${isDarkSurface ? "rgba(255,255,255,0.06)" : "rgba(24,24,27,0.05)"}">
                  <div class="mock-nav-pill" style="background:${accent};opacity:0.9"></div>
                  <div class="mock-nav-pill" style="background:currentColor;opacity:0.14"></div>
                  <div class="mock-nav-pill" style="background:currentColor;opacity:0.14"></div>
                </div>
              ` : ""}
              <div class="mock-main">
                <strong style="font-size:14px">${state.scene === 1 ? "界面与主题" : "插件面板"}</strong>
                <div class="mock-card" style="background:${isDarkSurface ? "rgba(255,255,255,0.08)" : "rgba(255,255,255,0.88)"}">
                  <span class="mock-bar" style="background:${accent}"></span>
                  <span class="mock-dot" style="background:${accent}"></span>
                </div>
                <span style="font-size:11.5px;opacity:0.78">${escapeHtml(state.importName || preset.label)}</span>
              </div>
            </div>
          </div>
        `;
      }

      function renderScopeTile(item, checked, isWarn) {
        return `
          <div class="scope-tile ${isWarn ? "is-warn" : ""}">
            <span class="scope-tile-label" title="${escapeHtml(item.label)}">${escapeHtml(item.label)}</span>
            <span class="scope-tile-controls">
              ${item.shortcut ? '<button type="button" class="quiet-btn ghost icon-only" data-action="jump-material" aria-label="前往设置中心材质">→</button>' : ""}
              <button
                type="button"
                role="switch"
                class="jelly-toggle"
                data-scope-key="${item.key}"
                aria-checked="${checked ? "true" : "false"}"
                aria-label="${escapeHtml(item.label)}"
              ></button>
            </span>
          </div>
        `;
      }

      function render() {
        const state = controller.getState();
        const preset = controller.getCurrentPreset();
        const scopeSummary = controller.getScopeSummary();
        const widgetSummary = controller.getWidgetSummary();
        const isCurrentActiveModified =
          preset.id !== "custom" && preset.id === state.activePreset && state.activeModified;
        const displayName = state.importName
          ? `导入预览 · ${state.importName}`
          : isCurrentActiveModified
            ? `${preset.label} · 自定义`
            : preset.label;

        const heroActionsHtml = [
          state.dirty ? '<button type="button" class="quiet-btn ghost compact" data-action="discard">放弃预览</button>' : "",
          state.canUndo ? '<button type="button" class="quiet-btn ghost compact" data-action="undo">撤销上次应用</button>' : "",
          preset.id === "custom" && !state.dirty
            ? '<button type="button" class="quiet-btn compact" data-action="save-custom">保存当前样式</button>'
            : "",
          isCurrentActiveModified && !state.dirty
            ? '<button type="button" class="quiet-btn compact" data-action="restore-default">恢复该主题默认</button>'
            : "",
          state.dirty
            ? '<button type="button" class="quiet-btn primary compact" data-action="apply">应用主题</button>'
            : "",
        ].join("");

        mount.innerHTML = `
          <div class="tc-wrap">
            <!-- 区块 1：主预览舞台卡片 -->
            <section class="tc-card hero-card" aria-label="主题预览与控制">
              <div class="hero-head">
                <div class="hero-title-group">
                  <strong>${escapeHtml(displayName)}</strong>
                  <span class="status-pill ${state.dirty ? "is-preview" : ""}">${state.dirty ? "预览中" : "当前生效"}</span>
                  <span class="hero-subtitle">${state.dirty ? "应用后生效，不影响未勾选范围" : "选择下方主题卡片即时预览"}</span>
                </div>
                <div class="scene-segment" role="tablist" aria-label="预览场景">
                  ${["桌面", "设置窗口", "插件"].map((name, idx) => `
                    <button type="button" role="tab" data-scene="${idx}" aria-selected="${state.scene === idx ? "true" : "false"}">${name}</button>
                  `).join("")}
                </div>
              </div>

              <div class="hero-stage">
                ${renderStageBody(state, preset)}
              </div>

              <div class="hero-foot">
                <div class="scope-summary-bar">
                  <span class="scope-label">应用范围</span>
                  <span class="summary-chip">外观 ${scopeSummary.appearanceCount}/${scopeSummary.appearanceTotal}</span>
                  ${scopeSummary.hasLayout ? '<span class="summary-chip is-warn">+ 推荐布局</span>' : ""}
                  ${scopeSummary.hasHideIcons ? '<span class="summary-chip is-warn">+ 隐藏图标</span>' : ""}
                  ${!scopeSummary.hasLayout && !scopeSummary.hasHideIcons ? '<span class="summary-chip is-neutral">不改动布局与图标</span>' : ""}
                  <button
                    type="button"
                    class="quiet-btn ghost compact"
                    data-action="toggle-scope"
                    aria-expanded="${state.scopeExpanded ? "true" : "false"}"
                  >${state.scopeExpanded ? "收起范围 ▴" : "自定义范围 ▾"}</button>
                </div>
                <div class="hero-actions">${heroActionsHtml}</div>
              </div>

              <div class="scope-panel" ${state.scopeExpanded ? "" : "hidden"}>
                <div class="scope-group">
                  <div class="scope-group-head">
                    <div class="scope-group-title">
                      <span>外观与材质同步</span>
                      <span class="summary-chip">${scopeSummary.appearanceCount}/${scopeSummary.appearanceTotal}</span>
                    </div>
                    <button type="button" class="quiet-btn ghost compact" data-action="select-all-appearance">全选外观</button>
                  </div>
                  <div class="scope-grid">
                    ${SCOPE_APPEARANCE.map((item) => renderScopeTile(item, state.scope[item.key], false)).join("")}
                  </div>
                </div>

                <div class="scope-group">
                  <div class="scope-group-head">
                    <div class="scope-group-title">
                      <span>桌面布局与图标</span>
                      <span class="summary-chip is-warn">高影响项 · 默认关闭</span>
                    </div>
                  </div>
                  <div class="scope-grid two-col">
                    ${SCOPE_LAYOUT.map((item) => renderScopeTile(item, state.scope[item.key], true)).join("")}
                  </div>
                </div>

                <p class="scope-note">一键套用会重置卡片单项材质为跟随新主题；始终保留私人待办、账户与 Dock 固定应用，并支持单步撤销。</p>
              </div>
            </section>

            <!-- 区块 2：紧凑主题画廊（自定义胶囊 + 8 套官方主题 4×2 / 2×4） -->
            <section class="gallery-section" aria-label="桌面主题">
              <div class="gallery-head">
                <div class="gallery-title-wrap">
                  <h2>桌面主题</h2>
                  <span>8 套官方预设</span>
                </div>
                <button
                  type="button"
                  class="custom-chip ${state.previewPreset === "custom" ? "is-selected" : ""}"
                  data-preset="custom"
                  aria-pressed="${state.previewPreset === "custom" ? "true" : "false"}"
                >
                  <span class="custom-swatch" aria-hidden="true"></span>
                  <span>自定义主题</span>
                  ${state.activePreset === "custom" ? '<span class="active-check" aria-label="当前生效">✓</span>' : ""}
                </button>
              </div>
              <div class="preset-grid">
                ${state.presets.map((item) => {
                  const selected = state.previewPreset === item.id;
                  const active = state.activePreset === item.id;
                  const label = active && state.activeModified ? `${item.label} · 自定义` : item.label;
                  return `
                    <button
                      type="button"
                      class="preset-tile ${selected ? "is-selected" : ""}"
                      data-preset="${item.id}"
                      aria-pressed="${selected ? "true" : "false"}"
                    >
                      <div class="preset-thumb">${renderVistaSvg(item, item.id)}</div>
                      <div class="preset-meta">
                        <span class="preset-name">${escapeHtml(label)}</span>
                        ${active ? '<span class="active-check" aria-label="当前生效">✓</span>' : ""}
                      </div>
                    </button>
                  `;
                }).join("")}
              </div>
            </section>

            <!-- 区块 3：独立小卡片网格桌面小组件 -->
            <section class="tc-card widgets-card" aria-label="桌面小组件">
              <div class="widgets-head">
                <div class="widgets-head-left">
                  <strong>桌面小组件</strong>
                  <button
                    type="button"
                    role="switch"
                    class="jelly-toggle"
                    data-action="toggle-widgets-master"
                    aria-checked="${state.widgetsEnabled ? "true" : "false"}"
                    aria-label="桌面小组件总开关"
                  ></button>
                  <span class="widgets-count">已启用 ${widgetSummary.enabledCount} / ${widgetSummary.totalCount}</span>
                </div>
                <div class="widgets-head-right">
                  <label class="ambient-wrap">
                    <span>静默环境态</span>
                    <button
                      type="button"
                      role="switch"
                      class="jelly-toggle"
                      data-action="toggle-widgets-ambient"
                      aria-checked="${state.widgetsAmbient ? "true" : "false"}"
                      aria-label="静默环境态"
                      ${state.widgetsEnabled ? "" : "disabled"}
                    ></button>
                  </label>
                  <button
                    type="button"
                    class="quiet-btn primary compact"
                    data-action="edit-desktop"
                    ${state.widgetsEnabled ? "" : "disabled"}
                  >编辑桌面</button>
                </div>
              </div>

              <div class="widget-grid ${state.widgetsEnabled ? "" : "is-disabled"}">
                ${state.widgets.map((widget) => `
                  <div class="widget-tile ${widget.enabled ? "is-on" : ""}">
                    <div class="widget-info">
                      <span class="widget-icon" aria-hidden="true">
                        <svg viewBox="0 0 16 16">${WIDGET_ICONS[widget.id] || ""}</svg>
                      </span>
                      <span class="widget-name">${escapeHtml(widget.name)}</span>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      class="jelly-toggle"
                      data-widget-id="${widget.id}"
                      aria-checked="${widget.enabled ? "true" : "false"}"
                      aria-label="${escapeHtml(widget.name)}"
                      ${state.widgetsEnabled ? "" : "disabled"}
                    ></button>
                  </div>
                `).join("")}
              </div>
            </section>
          </div>
        `;
      }

      function syncThemeModeButtons() {
        const isDark = document.body.classList.contains("dark");
        const modeBtn = document.getElementById("btn-theme-mode");
        const sideLabel = document.getElementById("sidebar-mode-label");
        if (modeBtn) modeBtn.textContent = isDark ? "深色" : "浅色";
        if (sideLabel) sideLabel.textContent = isDark ? "深色" : "浅色";
      }

      function toggleDarkMode() {
        document.body.classList.toggle("dark");
        syncThemeModeButtons();
        render();
      }

      mount.addEventListener("click", (event) => {
        const target = event.target.closest("button");
        if (!target || target.disabled) return;

        if (target.dataset.preset) {
          controller.selectPreset(target.dataset.preset);
          render();
          return;
        }
        if (target.dataset.scene !== undefined) {
          controller.setScene(Number(target.dataset.scene));
          render();
          return;
        }
        if (target.dataset.scopeKey) {
          const cur = controller.getState().scope[target.dataset.scopeKey];
          controller.setScopeOption(target.dataset.scopeKey, !cur);
          render();
          return;
        }
        if (target.dataset.widgetId) {
          const widget = controller.getState().widgets.find((item) => item.id === target.dataset.widgetId);
          if (widget) {
            const next = controller.toggleWidget(widget.id, !widget.enabled);
            showToast(next.lastToast);
            render();
          }
          return;
        }

        const action = target.dataset.action;
        if (!action) return;
        let next = null;
        if (action === "toggle-scope") {
          controller.toggleScopeExpanded();
        } else if (action === "select-all-appearance") {
          next = controller.selectAllAppearance();
        } else if (action === "apply") {
          next = controller.applyPreview();
        } else if (action === "discard") {
          next = controller.discardPreview();
        } else if (action === "undo") {
          next = controller.undoLastApply();
        } else if (action === "save-custom") {
          next = controller.saveCustomStyle();
        } else if (action === "restore-default") {
          next = controller.restorePresetDefault();
        } else if (action === "jump-material") {
          next = controller.jumpMaterial();
        } else if (action === "toggle-widgets-master") {
          next = controller.setWidgetsEnabled(!controller.getState().widgetsEnabled);
        } else if (action === "toggle-widgets-ambient") {
          next = controller.setWidgetsAmbient(!controller.getState().widgetsAmbient);
        } else if (action === "edit-desktop") {
          next = controller.editDesktop();
        }
        if (next && next.lastToast) showToast(next.lastToast);
        render();
      });

      // 调试栏与顶栏控制
      document.querySelectorAll("[data-viewport]").forEach((btn) => {
        btn.addEventListener("click", () => {
          document.querySelectorAll("[data-viewport]").forEach((item) => item.classList.remove("is-active"));
          btn.classList.add("is-active");
          frame.setAttribute("data-vp", btn.dataset.viewport);
        });
      });

      const modeBtn = document.getElementById("btn-theme-mode");
      const sideModeBtn = document.getElementById("btn-sidebar-mode");
      if (modeBtn) modeBtn.addEventListener("click", toggleDarkMode);
      if (sideModeBtn) sideModeBtn.addEventListener("click", toggleDarkMode);

      const surfaceSelect = document.getElementById("select-surface");
      if (surfaceSelect) {
        surfaceSelect.addEventListener("change", () => {
          document.body.classList.remove("surface-glass", "surface-original", "surface-acrylic", "surface-obsidian", "surface-paper");
          document.body.classList.add(`surface-${surfaceSelect.value}`);
          render();
        });
      }

      const simModBtn = document.getElementById("btn-sim-modified");
      if (simModBtn) {
        simModBtn.addEventListener("click", () => {
          const next = controller.simulateModified();
          showToast(next.lastToast);
          render();
        });
      }

      const resetBtn = document.getElementById("btn-reset-demo");
      if (resetBtn) {
        resetBtn.addEventListener("click", () => {
          const next = controller.resetDemo();
          showToast(next.lastToast);
          render();
        });
      }

      const importBtn = document.getElementById("btn-import-bundle");
      if (importBtn) {
        importBtn.addEventListener("click", () => {
          const next = controller.importMockBundle();
          showToast(next.lastToast);
          render();
        });
      }

      const exportBtn = document.getElementById("btn-export-bundle");
      if (exportBtn) {
        exportBtn.addEventListener("click", () => {
          const next = controller.exportMockBundle();
          showToast(next.lastToast);
        });
      }

      syncThemeModeButtons();
      render();
    }

    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", initApp);
    } else {
      initApp();
    }
  }

  return {
    CUSTOM_PRESET,
    OFFICIAL_PRESETS,
    SCOPE_APPEARANCE,
    SCOPE_LAYOUT,
    DEFAULT_WIDGETS,
    createThemeCenterV3Controller,
  };
});
