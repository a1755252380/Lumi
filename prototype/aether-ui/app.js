/**
 * Aether UI 0.1.0 离线组件工作台主逻辑
 * 将所有 18 个导出组件分 7 个页面呈现，支持实时深浅色、4 强调色、减弱动效与 Token 调参。
 */

(function () {
  "use strict";

  const UI = window.AetherUI;
  const { el } = UI;

  const ACCENTS = [
    { name: "紫罗兰", hex: "#9380ED" },
    { name: "晴空蓝", hex: "#5B9BF8" },
    { name: "薄荷绿", hex: "#4CC38A" },
    { name: "琥珀金", hex: "#E5A055" },
  ];

  const NAV_PAGES = [
    {
      id: "tokens",
      label: "概览与 Tokens",
      subtitle: "Theme 全局色彩、圆角、排版、阴影与渐变预览（theme.slint）",
      icon: "M 12 3 L 20 7.5 L 20 16.5 L 12 21 L 4 16.5 L 4 7.5 Z M 12 12 L 20 7.5 M 12 12 L 12 21 M 12 12 L 4 7.5",
    },
    {
      id: "actions",
      label: "按钮与开关",
      subtitle: "QuietButton 全变体状态矩阵与 JellyToggle 果冻开关（QuietButton.slint / navigation.slint）",
      icon: "M 4 8 H 20 A 4 4 0 0 1 20 16 H 4 A 4 4 0 0 1 4 8 Z M 16 12 A 2 2 0 1 0 16 12.01",
    },
    {
      id: "inputs",
      label: "输入与选择",
      subtitle: "SettingInput、SettingSelect、StringSelect、OptionSelect（input.slint / setting-select.slint）",
      icon: "M 4 6 H 20 M 4 12 H 14 M 4 18 H 11 M 16 15 L 19 18 L 22 15",
    },
    {
      id: "navigation",
      label: "导航与过渡",
      subtitle: "SidebarBrand、SidebarIndicator、SidebarItem、JellySegment、SectionTabs、PageTransition",
      icon: "M 4 6 H 20 M 4 12 H 20 M 4 18 H 20 M 8 3 V 9 M 16 9 V 15 M 10 15 V 21",
    },
    {
      id: "feedback",
      label: "反馈与加载",
      subtitle: "LoadingBar、ScopedLoadingOverlay、LoadingOverlay、Toast、HelpTooltip / TooltipOverlay",
      icon: "M 12 3 A 9 9 0 1 0 21 12 M 12 7 V 12 L 15 15",
    },
    {
      id: "overlays",
      label: "浮层与弹窗",
      subtitle: "Drawer 侧边抽屉与 Modal 确认/危险/三按钮/表单弹窗（SettingsDrawer.slint / feedback.slint）",
      icon: "M 4 5 H 20 V 19 H 4 Z M 14 5 V 19",
    },
    {
      id: "icons",
      label: "图标与组合",
      subtitle: "PluginIconBox 全部内置矢量图标、自定义图像与综合交互卡片（PluginIconBox.slint）",
      icon: "M 4 4 H 10 V 10 H 4 Z M 14 4 H 20 V 10 H 14 Z M 4 14 H 10 V 20 H 4 Z M 14 14 H 20 V 20 H 14 Z",
    },
  ];

  const state = {
    pageIndex: 0,
    darkMode: false,
    accentIndex: 0,
    reducedMotion: false,
    schemeName: "默认方案",
    tuner: {
      cardRadius: 15,
      controlRadius: 9,
      animDuration: 260,
    },
  };

  let sidebarNav = null;
  let accentDotButtons = [];
  let darkToggleBtn = null;
  let motionToggleBtn = null;

  function logEvent(source, detail = "") {
    const node = document.getElementById("event-log-text");
    if (!node) return;
    const now = new Date();
    const ts = `${String(now.getHours()).padStart(2, "0")}:${String(
      now.getMinutes()
    ).padStart(2, "0")}:${String(now.getSeconds()).padStart(2, "0")}`;
    node.textContent = `[${ts}] ${source}${detail ? ` → ${detail}` : ""}`;
  }

  function applyTheme() {
    const root = document.documentElement;
    root.dataset.theme = state.darkMode ? "dark" : "light";
    root.dataset.accent = String(state.accentIndex);
    root.dataset.reducedMotion = String(state.reducedMotion);

    root.style.setProperty("--card-radius", `${state.tuner.cardRadius}px`);
    root.style.setProperty("--control-radius", `${state.tuner.controlRadius}px`);
    root.style.setProperty("--standard-motion", `${state.tuner.animDuration}ms`);

    accentDotButtons.forEach((btn, idx) => {
      btn.classList.toggle("is-active", idx === state.accentIndex);
    });
    if (darkToggleBtn) darkToggleBtn.setChecked(state.darkMode);
    if (motionToggleBtn) motionToggleBtn.setChecked(state.reducedMotion);
  }

  function createSection(title, tag, sourceFile) {
    const sec = el("section", "demo-section");
    const head = el("div", "demo-section-head");
    const h = el("h2", "demo-section-title");
    h.appendChild(document.createTextNode(title));
    if (tag) h.appendChild(el("span", "demo-tag", tag));
    head.appendChild(h);
    if (sourceFile) head.appendChild(el("span", "demo-source", sourceFile));
    sec.appendChild(head);
    return sec;
  }

  /* ========================================================================
     Token 实时微调抽屉（方便后续设计迭代）
     ======================================================================== */
  function openTokenTunerDrawer() {
    const wrap = el("div");
    wrap.style.display = "flex";
    wrap.style.flexDirection = "column";
    wrap.style.gap = "16px";

    const tip = el(
      "p",
      "demo-card-desc",
      "实时微调当前原型中的 Aether UI Theme 参数，修改即时作用于全站所有组件，不会改写正式源码。"
    );
    wrap.appendChild(tip);

    // 主题模式
    const modeField = el("div", "tuner-field");
    modeField.appendChild(el("label", "", "主题模式（Theme.dark-mode）"));
    modeField.appendChild(
      UI.createJellySegment({
        options: ["浅色模式", "深色模式"],
        selected: state.darkMode ? 1 : 0,
        onChange: (idx) => {
          state.darkMode = idx === 1;
          applyTheme();
          logEvent("Theme.dark-mode", String(state.darkMode));
        },
      })
    );
    wrap.appendChild(modeField);

    // 强调色
    const accentField = el("div", "tuner-field");
    accentField.appendChild(el("label", "", "强调色（Theme.accent-index）"));
    accentField.appendChild(
      UI.createSelect({
        items: ACCENTS.map((a, i) => ({ label: `${i} · ${a.name} (${a.hex})`, swatch: a.hex })),
        currentIndex: state.accentIndex,
        label: "强调色",
        onSelect: (idx, item) => {
          state.accentIndex = idx;
          applyTheme();
          logEvent("Theme.accent-index", item.label);
        },
      })
    );
    wrap.appendChild(accentField);

    // 滑块辅助
    function addRange(labelText, key, min, max, unit) {
      const box = el("div", "tuner-field");
      const lbl = el("label");
      const valSpan = el("span", "", `${state.tuner[key]}${unit}`);
      lbl.appendChild(el("span", "", labelText));
      lbl.appendChild(valSpan);

      const input = el("input");
      input.type = "range";
      input.min = String(min);
      input.max = String(max);
      input.value = String(state.tuner[key]);
      input.addEventListener("input", () => {
        state.tuner[key] = Number(input.value);
        valSpan.textContent = `${state.tuner[key]}${unit}`;
        applyTheme();
        codePreview.textContent = formatSlintSnippet();
      });

      box.appendChild(lbl);
      box.appendChild(input);
      wrap.appendChild(box);
    }

    addRange("卡片圆角 (card-radius)", "cardRadius", 6, 24, "px");
    addRange("控件圆角 (control-radius)", "controlRadius", 4, 16, "px");
    addRange("标准动效时长 (standard-motion)", "animDuration", 0, 500, "ms");

    function formatSlintSnippet() {
      return [
        `dark-mode: ${state.darkMode};`,
        `accent-index: ${state.accentIndex}; // ${ACCENTS[state.accentIndex].name}`,
        `card-radius: ${state.tuner.cardRadius}px;`,
        `control-radius: ${state.tuner.controlRadius}px;`,
        `standard-motion: ${state.tuner.animDuration}ms;`,
      ].join("\n");
    }

    const codePreview = el("pre", "demo-code-line", formatSlintSnippet());
    codePreview.style.margin = "0";
    codePreview.style.whiteSpace = "pre-wrap";
    wrap.appendChild(codePreview);

    const actions = el("div", "demo-row");
    actions.appendChild(
      UI.createQuietButton({
        label: "复制 Slint 参数",
        primary: true,
        onActivate: () => {
          navigator.clipboard?.writeText(formatSlintSnippet()).catch(() => {});
          UI.Toast.show("已复制当前 Theme 参数片段");
          logEvent("TokenTuner", "复制参数");
        },
      })
    );
    actions.appendChild(
      UI.createQuietButton({
        label: "恢复默认",
        danger: true,
        onActivate: () => {
          state.tuner = { cardRadius: 15, controlRadius: 9, animDuration: 260 };
          state.reducedMotion = false;
          applyTheme();
          UI.Drawer.close();
          UI.Toast.show("已恢复 Aether UI 0.1.0 默认 Token");
          logEvent("TokenTuner", "恢复默认");
        },
      })
    );
    wrap.appendChild(actions);

    UI.Drawer.open({
      heading: "Theme Token 实时微调器",
      contentEl: wrap,
      onDismiss: () => logEvent("Drawer.dismissed", "Token 微调器关闭"),
    });
  }

  /* ========================================================================
     页面 1：概览与 Tokens
     ======================================================================== */
  function renderTokensPage() {
    const frag = document.createDocumentFragment();

    // 色彩系统
    const colorSec = createSection("语义色彩 Tokens", "L0 · Theme", "theme.slint");
    const colorCard = el("div", "demo-card");
    colorCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "所有颜色均通过 CSS 变量 1:1 映射 theme.slint。切换顶部深浅色或强调色可即时观察对比度与衍生色变化。"
      )
    );

    const tokenList = [
      ["bg-canvas", "--bg-canvas"],
      ["bg-sidebar", "--bg-sidebar"],
      ["bg-card", "--bg-card"],
      ["bg-card-hover", "--bg-card-hover"],
      ["bg-control", "--bg-control"],
      ["visual-card-bg", "--visual-card-bg"],
      ["text-primary", "--text-primary"],
      ["text-secondary", "--text-secondary"],
      ["text-muted", "--text-muted"],
      ["accent-primary", "--accent-primary"],
      ["accent-hover", "--accent-hover"],
      ["accent-soft", "--accent-soft"],
      ["accent-text", "--accent-text"],
      ["accent-ink", "--accent-ink"],
      ["danger / coral", "--danger"],
      ["mint", "--mint"],
      ["violet", "--violet"],
      ["mascot-warm", "--mascot-warm"],
    ];

    const swatchGrid = el("div", "swatch-grid");
    const cs = getComputedStyle(document.documentElement);
    tokenList.forEach(([name, cssVar]) => {
      const item = el("div", "swatch-item");
      const chip = el("div", "swatch-chip");
      chip.style.background = `var(${cssVar})`;
      const meta = el("div", "swatch-meta");
      meta.appendChild(el("div", "swatch-name", name));
      meta.appendChild(el("div", "swatch-val", cs.getPropertyValue(cssVar).trim() || cssVar));
      item.appendChild(chip);
      item.appendChild(meta);
      swatchGrid.appendChild(item);
    });
    colorCard.appendChild(swatchGrid);
    colorSec.appendChild(colorCard);
    frag.appendChild(colorSec);

    // 圆角、字号与尺寸
    const shapeSec = createSection("圆角与排版规范", "Geometry", "theme.slint");
    const shapeCard = el("div", "demo-card");
    const radiusGrid = el("div", "radius-grid");
    [
      ["window-radius", "20px", "var(--window-radius)"],
      ["panel-radius", "18px", "var(--panel-radius)"],
      ["dialog-radius", "16px", "var(--dialog-radius)"],
      ["card-radius", "15px", "var(--card-radius)"],
      ["control-radius", "9px", "var(--control-radius)"],
    ].forEach(([name, val, css]) => {
      const chip = el("div", "radius-chip");
      chip.style.borderRadius = css;
      chip.appendChild(el("span", "swatch-name", name));
      chip.appendChild(el("span", "swatch-val", val));
      radiusGrid.appendChild(chip);
    });
    shapeCard.appendChild(radiusGrid);

    const typoBox = el("div", "demo-state-box");
    typoBox.appendChild(el("div", "demo-state-title", "字号层级（MiSans）"));
    const t1 = el("div", "", "title-size · 22px · 设置中心页面主标题");
    t1.style.fontSize = "var(--title-size)";
    t1.style.fontWeight = "650";
    const t2 = el("div", "", "heading-size · 15px · 卡片与模态框标题");
    t2.style.fontSize = "var(--heading-size)";
    t2.style.fontWeight = "650";
    const t3 = el("div", "", "body-size · 13px · 正文、按钮、表单输入与提示说明文案");
    t3.style.fontSize = "var(--body-size)";
    t3.style.color = "var(--text-secondary)";
    typoBox.append(t1, t2, t3);
    shapeCard.appendChild(typoBox);
    shapeSec.appendChild(shapeCard);
    frag.appendChild(shapeSec);

    // 预设渐变（taskbar-previews / stage-wall）
    const gradSec = createSection("任务栏与舞台渐变预览", "Brushes", "theme.slint");
    const gradCard = el("div", "demo-card");
    const gradGrid = el("div", "demo-grid");
    [
      ["taskbar-previews[0] · 幻彩", "linear-gradient(90deg, #9380ED2E 0%, #5B9BF82E 100%)"],
      ["taskbar-previews[1] · 轻透", "linear-gradient(90deg, #FFFFFF33 0%, #FFFFFF14 100%)"],
      ["taskbar-previews[2] · 深曜", "linear-gradient(90deg, #202128D9 0%, #343644D9 100%)"],
      ["stage-wall · 舞台背景", "linear-gradient(135deg, var(--stage-wall-start), var(--stage-wall-mid), var(--stage-wall-end))"],
    ].forEach(([label, bg]) => {
      const strip = el("div", "gradient-strip", label);
      strip.style.background = bg;
      if (label.includes("深曜")) strip.style.color = "#F3F4F6";
      gradGrid.appendChild(strip);
    });
    gradCard.appendChild(gradGrid);
    gradSec.appendChild(gradCard);
    frag.appendChild(gradSec);

    return frag;
  }

  /* ========================================================================
     页面 2：按钮与开关
     ======================================================================== */
  function renderActionsPage() {
    const frag = document.createDocumentFragment();

    // QuietButton
    const btnSec = createSection("QuietButton", "L1 · Action", "QuietButton.slint");
    const btnCard = el("div", "demo-card");
    btnCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "按压时背景内缩（width - 4px, height - 3px）并以果冻曲线回弹；支持键盘 Tab 聚焦、Space / Enter 触发。"
      )
    );

    const enabledBox = el("div", "demo-state-box");
    enabledBox.appendChild(el("div", "demo-state-title", "可用状态（Default / Hover / Active / Focus）"));
    const row1 = el("div", "demo-row");
    row1.append(
      UI.createQuietButton({
        label: "默认按钮",
        onActivate: () => logEvent("QuietButton.activated", "default"),
      }),
      UI.createQuietButton({
        label: "主要提交 (primary)",
        primary: true,
        onActivate: () => {
          UI.Toast.show("已触发 primary 提交");
          logEvent("QuietButton.activated", "primary");
        },
      }),
      UI.createQuietButton({
        label: "低强调 (ghost)",
        ghost: true,
        onActivate: () => logEvent("QuietButton.activated", "ghost"),
      }),
      UI.createQuietButton({
        label: "危险操作 (danger)",
        danger: true,
        onActivate: () => logEvent("QuietButton.activated", "danger"),
      }),
      UI.createQuietButton({
        label: "×",
        ghost: true,
        iconOnly: true,
        ariaLabel: "关闭图标按钮",
        onActivate: () => logEvent("QuietButton.activated", "icon-only"),
      })
    );
    enabledBox.appendChild(row1);
    btnCard.appendChild(enabledBox);

    const disabledBox = el("div", "demo-state-box");
    disabledBox.appendChild(el("div", "demo-state-title", "禁用状态（enabled: false）"));
    const row2 = el("div", "demo-row");
    row2.append(
      UI.createQuietButton({ label: "默认禁用", enabled: false }),
      UI.createQuietButton({ label: "主要禁用", primary: true, enabled: false }),
      UI.createQuietButton({ label: "幽灵禁用", ghost: true, enabled: false }),
      UI.createQuietButton({ label: "危险禁用", danger: true, enabled: false })
    );
    disabledBox.appendChild(row2);
    btnCard.appendChild(disabledBox);

    btnSec.appendChild(btnCard);
    frag.appendChild(btnSec);

    // JellyToggle
    const toggleSec = createSection("JellyToggle", "L1 · Boolean", "navigation.slint");
    const toggleCard = el("div", "demo-card");
    toggleCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "42×24px 果冻开关：点击或按 Space / Enter 切换时触发 95ms 轨道拉伸与圆点形变脉冲。"
      )
    );

    const toggleRows = [
      { title: "开机自启动", desc: "默认开启态，点击观察果冻回弹", checked: true, enabled: true },
      { title: "自动避让全屏应用", desc: "默认关闭态", checked: false, enabled: true },
      { title: "已开启但暂不可改", desc: "禁用态（checked: true, enabled: false）", checked: true, enabled: false },
      { title: "未满足前置条件", desc: "禁用态（checked: false, enabled: false）", checked: false, enabled: false },
    ];

    toggleRows.forEach((item) => {
      const row = el("div", "demo-field-row");
      const left = el("div");
      left.appendChild(el("div", "demo-field-label", item.title));
      left.appendChild(el("div", "demo-field-note", item.desc));
      const right = el("div", "demo-row");
      right.style.justifyContent = "flex-end";
      right.appendChild(
        UI.createJellyToggle({
          label: item.title,
          checked: item.checked,
          enabled: item.enabled,
          onChange: (val) => logEvent("JellyToggle.changed", `${item.title} = ${val}`),
        })
      );
      row.append(left, right);
      toggleCard.appendChild(row);
    });

    toggleSec.appendChild(toggleCard);
    frag.appendChild(toggleSec);

    return frag;
  }

  /* ========================================================================
     页面 3：输入与选择
     ======================================================================== */
  function renderInputsPage() {
    const frag = document.createDocumentFragment();

    // SettingInput
    const inputSec = createSection("SettingInput", "L1 · Text Input", "input.slint");
    const inputCard = el("div", "demo-card");
    inputCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "高度 34px、圆角 8px。支持 clearable 一键清空（清空后自动归还焦点）、密钥遮蔽、错误描边及 Enter 提交。"
      )
    );

    const addInputRow = (label, note, control) => {
      const row = el("div", "demo-field-row");
      const left = el("div");
      left.appendChild(el("div", "demo-field-label", label));
      if (note) left.appendChild(el("div", "demo-field-note", note));
      row.append(left, control);
      inputCard.appendChild(row);
    };

    addInputRow(
      "标准文本输入",
      "按 Enter 触发 accepted",
      UI.createSettingInput({
        label: "插件源名称",
        placeholder: "例如：Lumi 官方扩展源",
        onEdit: (v) => logEvent("SettingInput.edited", JSON.stringify(v)),
        onAccept: (v) => {
          UI.Toast.show(`已提交：${v || "(空)"}`);
          logEvent("SettingInput.accepted", JSON.stringify(v));
        },
      })
    );

    addInputRow(
      "可清空输入",
      "clearable: true，聚焦切 bg-card",
      UI.createSettingInput({
        label: "搜索关键词",
        value: "aether-ui",
        placeholder: "输入搜索内容…",
        clearable: true,
        onEdit: (v) => logEvent("SettingInput.edited (clearable)", JSON.stringify(v)),
      })
    );

    addInputRow(
      "密钥 / 密码输入",
      "input-type: password，不显示清空按钮",
      UI.createSettingInput({
        label: "API Key",
        value: "sk-demo-placeholder-0000",
        type: "password",
        clearable: false,
        onEdit: (v) => logEvent("SettingInput.edited (password)", `length=${v.length}`),
      })
    );

    const validatedInput = UI.createSettingInput({
      label: "方案名称",
      value: "",
      placeholder: "不能为空（输入后自动消除错误态）",
      clearable: true,
      invalid: true,
      errorText: "方案名称不能为空，请输入至少 1 个非空白字符。",
      onEdit: (v) => {
        const isInv = v.trim() === "";
        validatedInput.setInvalid(
          isInv,
          isInv ? "方案名称不能为空，请输入至少 1 个非空白字符。" : ""
        );
        logEvent("SettingInput.validate", isInv ? "invalid" : "valid");
      },
    });
    addInputRow("校验失败状态", "invalid: true（红色描边 + 提示）", validatedInput);

    addInputRow(
      "禁用状态",
      "enabled: false",
      UI.createSettingInput({
        label: "只读配置路径",
        value: "config/settings.json（受托管）",
        enabled: false,
      })
    );

    inputSec.appendChild(inputCard);
    frag.appendChild(inputSec);

    // Select 家族
    const selSec = createSection(
      "SettingSelect / StringSelect / OptionSelect",
      "L2 · Combobox",
      "setting-select.slint"
    );
    const selCard = el("div", "demo-card");
    selCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "完整键盘支持：Enter / Space / ↑ / ↓ 展开，↑ / ↓ / Home / End 移动高亮，Enter 选择，Esc 收起并恢复焦点。超过 7 项自动滚动。"
      )
    );

    const addSelectRow = (label, note, selectEl) => {
      const row = el("div", "demo-field-row");
      const left = el("div");
      left.appendChild(el("div", "demo-field-label", label));
      if (note) left.appendChild(el("div", "demo-field-note", note));
      row.append(left, selectEl);
      selCard.appendChild(row);
    };

    addSelectRow(
      "SettingSelect",
      "整数业务值 + 长列表滚动（9 项）",
      UI.createSelect({
        label: "刷新频率",
        placeholder: "选择采样间隔",
        currentIndex: 2,
        items: [
          { label: "16 ms（60 FPS）", value: 16 },
          { label: "33 ms（30 FPS）", value: 33 },
          { label: "100 ms（均衡）", value: 100 },
          { label: "250 ms（节能）", value: 250 },
          { label: "500 ms", value: 500 },
          { label: "1000 ms（1 秒）", value: 1000 },
          { label: "2000 ms（2 秒）", value: 2000 },
          { label: "5000 ms（5 秒）", value: 5000 },
          { label: "10000 ms（10 秒）", value: 10000 },
        ],
        onSelect: (idx, item) =>
          logEvent("SettingSelect.selected", `index=${idx}, value=${item.value}`),
      })
    );

    addSelectRow(
      "StringSelect（带色样）",
      "swatches 与选项按索引配对",
      UI.createSelect({
        label: "强调色",
        currentIndex: state.accentIndex,
        items: ACCENTS.map((a) => ({ label: a.name, swatch: a.hex })),
        onSelect: (idx, item) => {
          state.accentIndex = idx;
          applyTheme();
          logEvent("StringSelect.selected", `(${idx}, "${item.label}")`);
        },
      })
    );

    addSelectRow(
      "OptionSelect（含禁用项）",
      "支持单条 OptionItem.enabled = false",
      UI.createSelect({
        label: "渲染后端",
        currentIndex: 0,
        items: [
          { label: "Direct3D 11（推荐）", enabled: true },
          { label: "Software 软件渲染", enabled: true },
          { label: "Vulkan（当前驱动不可用）", enabled: false },
          { label: "OpenGL 兼容模式", enabled: true },
        ],
        onSelect: (idx, item) =>
          logEvent("OptionSelect.selected", `index=${idx} (${item.label})`),
      })
    );

    addSelectRow(
      "禁用态下拉框",
      "enabled: false",
      UI.createSelect({
        label: "目标显示器",
        currentIndex: 0,
        enabled: false,
        items: [{ label: "主显示器 · 2560×1440" }],
      })
    );

    selSec.appendChild(selCard);
    frag.appendChild(selSec);

    return frag;
  }

  /* ========================================================================
     页面 4：导航与过渡
     ======================================================================== */
  function renderNavigationPage() {
    const frag = document.createDocumentFragment();

    // JellySegment
    const segSec = createSection("JellySegment · 磨砂光学键帽", "L2 · Segmented", "navigation.slint");
    const segCard = el("div", "demo-card");
    segCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "磨砂光学键帽：双边弹簧 leading(k: 340, d: 21) / trailing(k: 160, d: 16)，按压缩放 0.96，移动垂直压扁下限 0.84。"
      )
    );

    const stdBox = el("div", "demo-state-box");
    stdBox.appendChild(el("div", "demo-state-title", "标准尺寸（34px，track-radius 11px / thumb-radius 8.5px）"));
    const seg1 = UI.createJellySegment({
      options: ["外观与材质", "动效参数", "高级选项"],
      selected: 0,
      onChange: (idx, label) => logEvent("JellySegment.changed (standard)", `${idx}: ${label}`),
    });
    seg1.style.width = "340px";
    stdBox.appendChild(seg1);
    segCard.appendChild(stdBox);

    const inlineBox = el("div", "demo-state-box");
    inlineBox.appendChild(
      el("div", "demo-state-title", "行内紧凑尺寸（inline-control: true，32px，track-radius 10px / thumb-radius 7.5px）")
    );
    const seg2 = UI.createJellySegment({
      inlineControl: true,
      options: [
        { label: "浅色", enabled: true },
        { label: "深色", enabled: true },
        { label: "跟随系统", enabled: true },
        { label: "实验室（禁用）", enabled: false },
      ],
      selected: 2,
      onChange: (idx, label) => logEvent("JellySegment.changed (inline)", `${idx}: ${label}`),
    });
    seg2.style.width = "400px";
    inlineBox.appendChild(seg2);
    segCard.appendChild(inlineBox);

    segSec.appendChild(segCard);
    frag.appendChild(segSec);

    // SectionTabs + PageTransition
    const tabSec = createSection(
      "SectionTabs & PageTransition",
      "L2 · Droplet / Comet",
      "navigation.slint / feedback.slint"
    );
    const tabCard = el("div", "demo-card");
    tabCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "默认「方案 01 · 微光滴露」（4px 液态滴露 + 上浮光晕），可选「方案 04 · 彗星双轨」（1.5px 渐隐底轨 + 5.5px 弧线飞点与动态拖尾）。"
      )
    );

    const pageCopies = [
      {
        title: "运行状态概览",
        body: "灵动岛驻留正常，双边独立阻尼弹簧 leading(k: 340, d: 21) / trailing(k: 160, d: 16) 实时驱动液态拉伸。",
      },
      {
        title: "规则与权限管理",
        body: "即使标签文字长度差异显著，微光滴露（width-ratio 0.68）与彗星双轨（width-ratio 0.64）均能精准居中对齐。",
      },
      {
        title: "实时诊断日志",
        body: "在顶部开启「减弱动效」后，SectionTabs、JellySegment、Drawer 与 Modal 均自动切换为 0ms 即时响应。",
      },
    ];

    let activeVariant = "droplet";
    let activeTabIdx = 0;

    const variantRow = el("div", "demo-row");
    variantRow.appendChild(el("span", "demo-field-label", "SectionTabs 样式变体："));
    variantRow.appendChild(
      UI.createJellySegment({
        inlineControl: true,
        options: ["方案 01 · 微光滴露（默认）", "方案 04 · 彗星双轨"],
        selected: 0,
        onChange: (idx) => {
          activeVariant = idx === 0 ? "droplet" : "comet";
          mountTabs();
          logEvent("SectionTabs.variant", activeVariant);
        },
      })
    );

    const tabsHost = el("div");
    const stage = el("div", "demo-state-box ae-page-transition");

    function renderStage(idx, dir = 0) {
      stage.innerHTML = "";
      stage.appendChild(
        el("div", "demo-state-title", `PageTransition · ${activeVariant.toUpperCase()} · Page ${idx + 1}`)
      );
      stage.appendChild(el("strong", "", pageCopies[idx].title));
      stage.appendChild(el("p", "demo-card-desc", pageCopies[idx].body));

      if (dir !== 0 && !state.reducedMotion) {
        stage.style.transition = "none";
        stage.style.opacity = "0";
        stage.style.transform = `translateX(${dir * 12}px) scale(0.985)`;
        requestAnimationFrame(() => {
          stage.style.transition =
            "opacity 240ms cubic-bezier(0.22, 1, 0.36, 1), transform 280ms cubic-bezier(0.22, 1, 0.36, 1)";
          stage.style.opacity = "1";
          stage.style.transform = "translateX(0) scale(1)";
        });
      }
    }

    function mountTabs() {
      tabsHost.innerHTML = "";
      const tabs = UI.createSectionTabs({
        tabs: ["概览", "规则与权限管理", "诊断日志"],
        selected: activeTabIdx,
        variant: activeVariant,
        onChange: (idx, label, dir) => {
          activeTabIdx = idx;
          renderStage(idx, dir);
          logEvent(`SectionTabs(${activeVariant}).changed`, `${idx}: ${label}`);
        },
      });
      tabsHost.appendChild(tabs);
      renderStage(activeTabIdx, 0);
    }

    mountTabs();
    tabCard.append(variantRow, tabsHost, stage);
    tabSec.appendChild(tabCard);
    frag.appendChild(tabSec);

    // Sidebar 独立沙盒
    const sbSec = createSection(
      "SidebarBrand / SidebarIndicator / SidebarItem",
      "L2 · Sidebar",
      "sidebar.slint"
    );
    const sbCard = el("div", "demo-card");
    sbCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "左侧本工作台导航栏即直接使用此组件。下方提供独立沙盒，演示 42px 步长弹性滑块与禁用项。"
      )
    );

    const sbShell = el("div");
    sbShell.style.width = "220px";
    sbShell.style.padding = "12px";
    sbShell.style.borderRadius = "var(--panel-radius)";
    sbShell.style.background = "var(--bg-sidebar)";
    sbShell.style.border = "1px solid var(--border-subtle)";
    sbShell.style.display = "flex";
    sbShell.style.flexDirection = "column";
    sbShell.style.gap = "12px";

    sbShell.appendChild(UI.createSidebarBrand("独立沙盒预览"));
    sbShell.appendChild(
      UI.createSidebarNav({
        selected: 0,
        items: [
          {
            label: "设置中心",
            icon: "M 4 6 H 20 M 4 12 H 20 M 4 18 H 20 M 8 3 V 9 M 16 9 V 15 M 10 15 V 21",
          },
          {
            label: "插件面板",
            icon: "M 4 4 H 10 V 10 H 4 Z M 14 4 H 20 V 10 H 14 Z M 4 14 H 10 V 20 H 4 Z M 14 14 H 20 V 20 H 14 Z",
          },
          {
            label: "禁用模块",
            icon: "M 12 3 A 9 9 0 1 0 12 21 A 9 9 0 1 0 12 3 Z M 6 6 L 18 18",
            enabled: false,
          },
        ],
        onSelect: (idx, item) => logEvent("SidebarItem.activated (sandbox)", `${idx}: ${item.label}`),
      })
    );

    sbCard.appendChild(sbShell);
    sbSec.appendChild(sbCard);
    frag.appendChild(sbSec);

    return frag;
  }

  /* ========================================================================
     页面 5：反馈与加载
     ======================================================================== */
  function renderFeedbackPage() {
    const frag = document.createDocumentFragment();

    // LoadingBar
    const barSec = createSection("LoadingBar", "L1 · Progress", "feedback.slint");
    const barCard = el("div", "demo-card");

    const indetBox = el("div", "demo-state-box");
    indetBox.appendChild(el("div", "demo-state-title", "不定进度（progress: -1，1200ms 往返）"));
    indetBox.appendChild(UI.createLoadingBar({ active: true, progress: -1 }));
    barCard.appendChild(indetBox);

    const detBox = el("div", "demo-state-box");
    const detLabel = el("div", "demo-state-title", "确定进度（progress: 0.62 → 62%）");
    const detBar = UI.createLoadingBar({ active: true, progress: 0.62 });
    const slider = el("input");
    slider.type = "range";
    slider.min = "0";
    slider.max = "100";
    slider.value = "62";
    slider.style.accentColor = "var(--accent-primary)";
    slider.addEventListener("input", () => {
      const p = Number(slider.value) / 100;
      detLabel.textContent = `确定进度（progress: ${p.toFixed(2)} → ${slider.value}%）`;
      detBar.update(true, p);
    });
    detBox.append(detLabel, detBar, slider);
    barCard.appendChild(detBox);

    barSec.appendChild(barCard);
    frag.appendChild(barSec);

    // ScopedLoadingOverlay & LoadingOverlay
    const overlaySec = createSection(
      "ScopedLoadingOverlay & LoadingOverlay",
      "L2 · Busy Mask",
      "feedback.slint"
    );
    const overlayCard = el("div", "demo-card");

    // 局部加载卡片
    const scopedHost = el("div", "ae-scoped-host");
    const scopedInner = el("div", "demo-state-box");
    scopedInner.style.minHeight = "120px";
    scopedInner.appendChild(el("div", "demo-state-title", "ScopedLoadingOverlay · 局部卡片遮罩"));
    scopedInner.appendChild(
      el("p", "demo-card-desc", "仅阻塞当前卡片内容并保留卡片圆角，不阻断页面其他区域操作。")
    );

    const scopedMask = el("div", "ae-scoped-overlay");
    const scopedPill = el("div", "ae-scoped-pill");
    const localLoader = el("div", "ae-local-loader");
    localLoader.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 4; i++) localLoader.appendChild(el("span"));
    scopedPill.appendChild(localLoader);
    scopedPill.appendChild(el("div", "ae-scoped-pill-text", "刷新中…"));
    scopedMask.appendChild(scopedPill);

    const scopedBtnRow = el("div", "demo-row");
    scopedBtnRow.appendChild(
      UI.createQuietButton({
        label: "触发 2.2 秒局部刷新",
        primary: true,
        onActivate: () => {
          scopedMask.classList.add("is-busy");
          logEvent("ScopedLoadingOverlay", "busy = true");
          setTimeout(() => {
            scopedMask.classList.remove("is-busy");
            UI.Toast.show("局部卡片刷新完成");
            logEvent("ScopedLoadingOverlay", "busy = false");
          }, 2200);
        },
      })
    );
    scopedInner.appendChild(scopedBtnRow);
    scopedHost.append(scopedInner, scopedMask);
    overlayCard.appendChild(scopedHost);

    // 全窗加载遮罩
    const fullRow = el("div", "demo-row");
    fullRow.append(
      UI.createQuietButton({
        label: "全窗不定进度（可取消）",
        onActivate: () => {
          logEvent("LoadingOverlay", "show(indeterminate, cancellable=true)");
          const timer = setTimeout(() => {
            UI.LoadingOverlay.hide();
            UI.Toast.show("读取完成（演示）");
          }, 3600);
          UI.LoadingOverlay.show({
            message: "正在读取扩展列表…",
            progress: -1,
            cancellable: true,
            onCancel: () => {
              clearTimeout(timer);
              UI.Toast.show("已取消读取");
              logEvent("LoadingOverlay.cancelled");
            },
          });
        },
      }),
      UI.createQuietButton({
        label: "全窗确定进度（0% → 100%）",
        primary: true,
        onActivate: () => {
          let pct = 0;
          logEvent("LoadingOverlay", "show(determinate)");
          UI.LoadingOverlay.show({
            message: "正在安装插件包…",
            progress: 0,
            cancellable: false,
          });
          const iv = setInterval(() => {
            pct += 8;
            if (pct >= 100) {
              clearInterval(iv);
              UI.LoadingOverlay.update(1);
              setTimeout(() => {
                UI.LoadingOverlay.hide();
                UI.Toast.show("安装完成（演示）");
                logEvent("LoadingOverlay", "completed 100%");
              }, 260);
            } else {
              UI.LoadingOverlay.update(pct / 100);
            }
          }, 160);
        },
      })
    );
    overlayCard.appendChild(fullRow);
    overlaySec.appendChild(overlayCard);
    frag.appendChild(overlaySec);

    // Toast & HelpTooltip
    const tipSec = createSection(
      "Toast & HelpTooltip / TooltipOverlay",
      "L2 · Notice",
      "feedback.slint / tooltip.slint"
    );
    const tipCard = el("div", "demo-card");

    const toastRow = el("div", "demo-row");
    toastRow.append(
      UI.createQuietButton({
        label: "触发成功 Toast（2.4s）",
        onActivate: () => {
          UI.Toast.show("设置已保存（2.4 秒后自动消失）");
          logEvent("Toast.show", "success");
        },
      }),
      UI.createQuietButton({
        label: "连续触发重置计时",
        danger: true,
        onActivate: () => {
          UI.Toast.show("保存失败，请重试（计时器已重置为 2.4s）");
          logEvent("Toast.show", "reset timer");
        },
      }),
      UI.createQuietButton({
        label: "立即清除 clear()",
        ghost: true,
        onActivate: () => {
          UI.Toast.clear();
          logEvent("Toast.clear");
        },
      })
    );
    tipCard.appendChild(toastRow);

    const helpBox = el("div", "demo-state-box");
    helpBox.appendChild(
      el("div", "demo-state-title", "HelpTooltip（悬停 / 聚焦 / 点击显示，自动避让视口边界）")
    );
    const helpRow = el("div", "demo-row");
    helpRow.style.justifyContent = "space-between";

    const mkTipLabel = (txt, tip) => {
      const span = el("span", "demo-field-label");
      span.appendChild(document.createTextNode(txt));
      span.appendChild(UI.createHelpTooltip(tip));
      return span;
    };

    helpRow.append(
      mkTipLabel(
        "左侧边界提示",
        "TooltipOverlay 挂在窗口顶层，不拦截鼠标事件，靠近左侧边界时自动向右偏移。"
      ),
      mkTipLabel(
        "居中说明提示",
        "用于补充字段解释。费用、权限、错误和危险后果需直接展示，不可隐藏在 Tooltip 中。"
      ),
      mkTipLabel(
        "右侧边界提示",
        "靠近窗口右边缘时自动向左避让，顶部空间不足时自动翻转到触发器下方。"
      )
    );
    helpBox.appendChild(helpRow);
    tipCard.appendChild(helpBox);

    tipSec.appendChild(tipCard);
    frag.appendChild(tipSec);

    return frag;
  }

  /* ========================================================================
     页面 6：浮层与弹窗
     ======================================================================== */
  function renderOverlaysPage() {
    const frag = document.createDocumentFragment();

    const collapse = createSection("Collapse 折叠面板", "交互原型", "components.js");
    const controls = el("div", "demo-row");
    controls.append("长对话压缩", UI.createJellyToggle({ label: "长对话压缩", checked: true }));
    collapse.append(UI.createCollapse({
      title: "高级设置",
      summary: "语感 26 条 · 上限：不限",
      content: controls,
      onChange: open => logEvent("Collapse", open ? "展开" : "收起"),
    }));
    frag.append(collapse);

    // Drawer
    const drawerSec = createSection("Drawer (SettingsDrawer)", "L2 · Sheet", "SettingsDrawer.slint");
    const drawerCard = el("div", "demo-card");
    drawerCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "宽度 400px、圆角 18px、四周留 12px shell-inset 边距；右侧滑入 340ms，支持点击遮罩或按 Esc 关闭并归还焦点。"
      )
    );

    const drawerRow = el("div", "demo-row");
    drawerRow.append(
      UI.createQuietButton({
        label: "打开外观预览抽屉",
        primary: true,
        onActivate: () => {
          const body = el("div");
          body.style.display = "flex";
          body.style.flexDirection = "column";
          body.style.gap = "14px";
          body.appendChild(
            el("p", "demo-card-desc", "抽屉内可直接承载 JellySegment、表单与详情信息。")
          );
          body.appendChild(
            UI.createJellySegment({
              options: ["浅色模式", "深色模式"],
              selected: state.darkMode ? 1 : 0,
              onChange: (idx) => {
                state.darkMode = idx === 1;
                applyTheme();
                logEvent("Drawer -> JellySegment", state.darkMode ? "dark" : "light");
              },
            })
          );
          UI.Drawer.open({
            heading: "外观预览抽屉",
            contentEl: body,
            onDismiss: () => logEvent("Drawer.dismissed"),
          });
          logEvent("Drawer.opened", "外观预览抽屉");
        },
      }),
      UI.createQuietButton({
        label: "打开 Token 微调抽屉",
        onActivate: openTokenTunerDrawer,
      })
    );
    drawerCard.appendChild(drawerRow);
    drawerSec.appendChild(drawerCard);
    frag.appendChild(drawerSec);

    // Modal
    const modalSec = createSection("Modal", "L2 · Dialog", "feedback.slint");
    const modalCard = el("div", "demo-card");
    modalCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "默认聚焦取消按钮，Esc 关闭，点击遮罩不确认。支持标准确认、危险确认、三按钮操作及自定义表单插槽。"
      )
    );

    const modalRow = el("div", "demo-row");
    modalRow.append(
      UI.createQuietButton({
        label: "标准确认弹窗",
        onActivate: () => {
          logEvent("Modal.opened", "confirm");
          UI.Modal.open({
            heading: "保存当前修改？",
            message: "保存后配置立即生效，可随时在设置中心恢复默认。",
            confirmLabel: "保存",
            cancelLabel: "取消",
            onConfirm: () => {
              UI.Modal.close();
              UI.Toast.show("已确认保存（演示）");
              logEvent("Modal.confirmed");
            },
            onDismiss: () => logEvent("Modal.dismissed"),
          });
        },
      }),
      UI.createQuietButton({
        label: "危险确认弹窗 (danger)",
        danger: true,
        onActivate: () => {
          logEvent("Modal.opened", "danger");
          UI.Modal.open({
            heading: "恢复默认外观？",
            message: "此操作将重置当前主题与强调色为默认值，无法通过单步撤销恢复。",
            confirmLabel: "恢复默认",
            cancelLabel: "取消",
            danger: true,
            onConfirm: () => {
              state.darkMode = false;
              state.accentIndex = 0;
              applyTheme();
              UI.Modal.close();
              UI.Toast.show("已恢复默认外观");
              logEvent("Modal.confirmed", "danger");
            },
            onDismiss: () => logEvent("Modal.dismissed"),
          });
        },
      }),
      UI.createQuietButton({
        label: "三按钮弹窗 (secondary-label)",
        onActivate: () => {
          logEvent("Modal.opened", "3-button");
          UI.Modal.open({
            heading: "存在未保存的草稿",
            message: "离开当前页面前，你可以保存草稿或直接放弃修改。",
            cancelLabel: "留在当前页",
            secondaryLabel: "放弃修改",
            secondaryDanger: true,
            confirmLabel: "保存并离开",
            onSecondary: () => {
              UI.Modal.close();
              UI.Toast.show("已放弃未保存的修改");
              logEvent("Modal.secondary-activated");
            },
            onConfirm: () => {
              UI.Modal.close();
              UI.Toast.show("已保存草稿");
              logEvent("Modal.confirmed");
            },
            onDismiss: () => logEvent("Modal.dismissed"),
          });
        },
      }),
      UI.createQuietButton({
        label: "表单内容弹窗（编辑外观方案）",
        primary: true,
        onActivate: openSchemeFormModal,
      })
    );

    modalCard.appendChild(modalRow);
    modalSec.appendChild(modalCard);
    frag.appendChild(modalSec);

    return frag;
  }

  function openSchemeFormModal() {
    let draftName = state.schemeName;
    let draftAccent = state.accentIndex;

    const form = el("div");
    form.style.display = "flex";
    form.style.flexDirection = "column";
    form.style.gap = "12px";

    const nameInput = UI.createSettingInput({
      label: "方案名称",
      value: draftName,
      placeholder: "输入方案名称（不能为空）",
      clearable: true,
      onEdit: (v) => {
        draftName = v;
        const invalid = v.trim() === "";
        nameInput.setInvalid(invalid, invalid ? "请输入方案名称" : "");
        UI.Modal.setConfirmEnabled(!invalid);
      },
      onAccept: submit,
    });

    const accentSelect = UI.createSelect({
      label: "强调色",
      currentIndex: draftAccent,
      items: ACCENTS.map((a) => ({ label: a.name, swatch: a.hex })),
      onSelect: (idx) => {
        draftAccent = idx;
      },
    });

    form.append(
      el("div", "demo-field-label", "方案名称"),
      nameInput,
      el("div", "demo-field-label", "强调色"),
      accentSelect
    );

    function submit() {
      if (draftName.trim() === "") return;
      state.schemeName = draftName.trim();
      state.accentIndex = draftAccent;
      applyTheme();
      UI.Modal.close();
      UI.Toast.show(`方案「${state.schemeName}」已应用`);
      logEvent("Modal(Form).confirmed", `${state.schemeName} / ${ACCENTS[draftAccent].name}`);
    }

    UI.Modal.open({
      heading: "编辑外观方案",
      dialogWidth: 420,
      confirmLabel: "保存",
      confirmEnabled: draftName.trim() !== "",
      contentEl: form,
      onPresented: () => nameInput.inputEl.focus(),
      onConfirm: submit,
      onDismiss: () => logEvent("Modal(Form).dismissed"),
    });
  }

  /* ========================================================================
     页面 7：图标与组合场景
     ======================================================================== */
  function renderIconsPage() {
    const frag = document.createDocumentFragment();

    const iconSec = createSection("PluginIconBox", "L1 · Plugin Icon", "PluginIconBox.slint");
    const iconCard = el("div", "demo-card");
    iconCard.appendChild(
      el(
        "p",
        "demo-card-desc",
        "内置 7 种矢量占位图标（accent 14% 背景 + 28% 描边），并支持 has-custom-icon 自定义图片渲染。"
      )
    );

    const iconList = [
      { key: "layers", name: "光影随行 / 壁纸", accent: "#9380ED" },
      { key: "coins", name: "碎银几两 / 薪资", accent: "#E5A055" },
      { key: "message", name: "消息捕手 / 通知", accent: "#5B9BF8" },
      { key: "shield", name: "静界 / 网络守卫", accent: "#4CC38A" },
      { key: "zap", name: "序曲 / 启动调度", accent: "#F59E0B" },
      { key: "orbit", name: "星轨额度 / AI 监控", accent: "#8B7CF6" },
      { key: "default", name: "通用扩展（兜底）", accent: "#64748B" },
    ];

    let iconSize = 40;
    const sizeControl = el("div", "demo-row");
    sizeControl.appendChild(el("span", "demo-field-label", "图标容器尺寸 (box-size)："));
    sizeControl.appendChild(
      UI.createJellySegment({
        inlineControl: true,
        options: ["32px", "40px（默认）", "52px"],
        selected: 1,
        onChange: (idx) => {
          iconSize = [32, 40, 52][idx];
          renderIcons();
          logEvent("PluginIconBox.box-size", `${iconSize}px`);
        },
      })
    );
    iconCard.appendChild(sizeControl);

    const grid = el("div", "demo-grid");
    function renderIcons() {
      grid.innerHTML = "";
      iconList.forEach((item) => {
        const card = el("div", "plugin-icon-card");
        card.appendChild(
          UI.createPluginIconBox({
            iconKey: item.key,
            accent: item.accent,
            boxSize: iconSize,
          })
        );
        const meta = el("div", "swatch-meta");
        meta.appendChild(el("div", "swatch-name", `key: "${item.key}"`));
        meta.appendChild(el("div", "swatch-val", item.name));
        card.appendChild(meta);
        grid.appendChild(card);
      });

      // 自定义图像示例（使用项目内 SVG 图标）
      const customCard = el("div", "plugin-icon-card");
      customCard.appendChild(
        UI.createPluginIconBox({
          iconKey: "custom",
          accent: "#9380ED",
          boxSize: iconSize,
          customImageSrc: "../../assets/icons/aetherbar.svg",
        })
      );
      const customMeta = el("div", "swatch-meta");
      customMeta.appendChild(el("div", "swatch-name", "has-custom-icon: true"));
      customMeta.appendChild(el("div", "swatch-val", "自定义图片（aetherbar.svg）"));
      customCard.appendChild(customMeta);
      grid.appendChild(customCard);
    }

    renderIcons();
    iconCard.appendChild(grid);
    iconSec.appendChild(iconCard);
    frag.appendChild(iconSec);

    return frag;
  }

  /* ========================================================================
     工作台渲染与初始化
     ======================================================================== */
  function renderTopbar() {
    const topbar = document.getElementById("workbench-topbar");
    const page = NAV_PAGES[state.pageIndex];
    topbar.innerHTML = "";

    const titleGroup = el("div", "workbench-title-group");
    titleGroup.appendChild(el("h1", "workbench-title", page.label));
    titleGroup.appendChild(el("p", "workbench-subtitle", page.subtitle));

    const toolbar = el("div", "workbench-toolbar");

    // 强调色快捷切换
    const accentPill = el("div", "toolbar-pill");
    accentPill.appendChild(el("span", "", "强调色"));
    const dots = el("div", "accent-dots");
    accentDotButtons = ACCENTS.map((a, idx) => {
      const d = el("button", "accent-dot");
      d.type = "button";
      d.title = a.name;
      d.setAttribute("aria-label", `强调色：${a.name}`);
      d.style.background = a.hex;
      d.classList.toggle("is-active", idx === state.accentIndex);
      d.addEventListener("click", () => {
        state.accentIndex = idx;
        applyTheme();
        if (state.pageIndex === 0) renderPage();
        logEvent("Theme.accent-index", `${idx} (${a.name})`);
      });
      dots.appendChild(d);
      return d;
    });
    accentPill.appendChild(dots);

    // 深色模式开关
    const darkPill = el("div", "toolbar-pill");
    darkPill.appendChild(el("span", "", "深色"));
    darkToggleBtn = UI.createJellyToggle({
      label: "深色模式",
      checked: state.darkMode,
      onChange: (on) => {
        state.darkMode = on;
        applyTheme();
        if (state.pageIndex === 0) renderPage();
        logEvent("Theme.dark-mode", String(on));
      },
    });
    darkPill.appendChild(darkToggleBtn);

    // 减弱动效开关
    const motionPill = el("div", "toolbar-pill");
    motionPill.appendChild(el("span", "", "减弱动效"));
    motionToggleBtn = UI.createJellyToggle({
      label: "减弱动效",
      checked: state.reducedMotion,
      onChange: (on) => {
        state.reducedMotion = on;
        applyTheme();
        logEvent("Theme.anim-duration", on ? "0ms" : `${state.tuner.animDuration}ms`);
      },
    });
    motionPill.appendChild(motionToggleBtn);

    // Token 实时调参抽屉按钮
    const tunerBtn = UI.createQuietButton({
      label: "调参抽屉",
      primary: true,
      onActivate: openTokenTunerDrawer,
    });

    toolbar.append(accentPill, darkPill, motionPill, tunerBtn);
    topbar.append(titleGroup, toolbar);
  }

  function renderPage() {
    renderTopbar();
    const content = document.getElementById("workbench-content");
    const scroll = document.getElementById("workbench-scroll");
    content.innerHTML = "";
    content.className = "workbench-content ae-page-transition is-entering";

    const renderers = [
      renderTokensPage,
      renderActionsPage,
      renderInputsPage,
      renderNavigationPage,
      renderFeedbackPage,
      renderOverlaysPage,
      renderIconsPage,
    ];

    content.appendChild(renderers[state.pageIndex]());
    scroll.scrollTop = 0;

    requestAnimationFrame(() => {
      requestAnimationFrame(() => content.classList.remove("is-entering"));
    });
  }

  function init() {
    const sidebar = document.getElementById("workbench-sidebar");
    sidebar.appendChild(UI.createSidebarBrand("Aether UI · 原型"));

    sidebarNav = UI.createSidebarNav({
      selected: state.pageIndex,
      items: NAV_PAGES.map((p) => ({ label: p.label, icon: p.icon })),
      onSelect: (idx, item) => {
        state.pageIndex = idx;
        UI.TooltipHost.dismiss();
        renderPage();
        logEvent("Sidebar.navigate", item.label);
      },
    });
    sidebar.appendChild(sidebarNav);

    const footer = el("div", "workbench-sidebar-footer");
    footer.appendChild(el("code", "", "aether-ui 0.1.0"));
    footer.appendChild(
      el("span", "", "覆盖 index.slint 全部 18 项导出，离线纯静态原型。")
    );
    sidebar.appendChild(footer);

    applyTheme();
    renderPage();
  }

  init();
})();
