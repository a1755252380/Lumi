// Lumi 智脑 v2 离线交互原型（纯内存模拟，无网络请求，无真实凭据）
(() => {
  "use strict";

  const PROVIDER_CATALOG = [
    {
      id: "gemini",
      name: "Google Gemini",
      short: "G",
      badgeClass: "pv-sky",
      tag: "免费额度",
      guide: "免费额度说明：前往 Google AI Studio 创建 API Key，本地仅作离线模拟。",
      baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
      models: ["gemini-2.5-flash-lite", "gemini-2.5-flash", "gemini-2.0-flash", "gemini-2.0-flash-lite"],
    },
    {
      id: "zhipu",
      name: "智谱 BigModel",
      short: "智",
      badgeClass: "pv-blue",
      tag: "Flash 免费",
      guide: "免费额度说明：智谱开放平台注册后可免费调用 glm-4-flash 系列。",
      baseUrl: "https://open.bigmodel.cn/api/paas/v4",
      models: ["glm-4-flash", "glm-4-flashx", "glm-4.5-flash", "glm-4-air"],
    },
    {
      id: "siliconflow",
      name: "硅基流动",
      short: "硅",
      badgeClass: "pv-violet",
      tag: "部分免费",
      guide: "免费额度说明：部分小参数模型提供免费调用额度，请勿输入真实密钥。",
      baseUrl: "https://api.siliconflow.cn/v1",
      models: ["Qwen/Qwen2.5-7B-Instruct", "Qwen/Qwen3-8B", "THUDM/glm-4-9b-chat", "deepseek-ai/DeepSeek-V3"],
    },
    {
      id: "groq",
      name: "Groq",
      short: "Gq",
      badgeClass: "pv-orange",
      tag: "免费额度",
      guide: "免费额度说明：Groq 提供低延迟免费推理额度，适合实时气泡场景。",
      baseUrl: "https://api.groq.com/openai/v1",
      models: ["llama-3.1-8b-instant", "llama-3.3-70b-versatile", "qwen-qwq-32b", "gemma2-9b-it"],
    },
    {
      id: "openrouter",
      name: "OpenRouter",
      short: "OR",
      badgeClass: "pv-slate",
      tag: "免费/收费",
      guide: "免费额度说明：带 :free 后缀的模型通常支持免费试用。",
      baseUrl: "https://openrouter.ai/api/v1",
      models: [
        "google/gemini-2.0-flash-exp:free",
        "meta-llama/llama-3.3-70b-instruct:free",
        "deepseek/deepseek-chat-v3-0324:free",
        "openai/gpt-4o-mini",
      ],
    },
    {
      id: "deepseek",
      name: "DeepSeek",
      short: "DS",
      badgeClass: "pv-indigo",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://api.deepseek.com/v1",
      models: ["deepseek-chat", "deepseek-reasoner"],
    },
    {
      id: "dashscope",
      name: "通义千问 DashScope",
      short: "通",
      badgeClass: "pv-indigo",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
      models: ["qwen-turbo", "qwen-plus", "qwen-flash", "qwen2.5-7b-instruct"],
    },
    {
      id: "volcengine",
      name: "火山方舟 / 豆包",
      short: "豆",
      badgeClass: "pv-cyan",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://ark.cn-beijing.volces.com/api/v3",
      models: ["doubao-lite-32k", "doubao-1-5-lite-32k-250115", "doubao-1-5-pro-32k-250115"],
    },
    {
      id: "kimi",
      name: "月之暗面 Kimi",
      short: "K",
      badgeClass: "pv-slate",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://api.moonshot.cn/v1",
      models: ["moonshot-v1-8k", "moonshot-v1-32k", "kimi-k2-0711-preview"],
    },
    {
      id: "openai",
      name: "OpenAI",
      short: "OA",
      badgeClass: "pv-emerald",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://api.openai.com/v1",
      models: ["gpt-4o-mini", "gpt-4.1-mini", "gpt-4.1-nano", "gpt-5-nano"],
    },
    {
      id: "claude",
      name: "Claude / 中转",
      short: "C",
      badgeClass: "pv-amber",
      tag: "按量收费",
      guide: "",
      baseUrl: "https://api.anthropic.com/v1",
      models: ["claude-3-5-haiku-latest", "claude-3-7-sonnet-latest", "claude-sonnet-4-0"],
    },
    {
      id: "custom",
      name: "自定义 OpenAI 兼容",
      short: "自",
      badgeClass: "pv-slate",
      tag: "视渠道而定",
      guide: "",
      baseUrl: "http://localhost:11434/v1",
      models: ["qwen2.5:7b"],
    },
  ];

  const USAGE_SNAPSHOTS = [
    { chat: 1260, bubble: 340, plugin: 180, other: 60 },
    { chat: 2480, bubble: 620, plugin: 400, other: 120 },
    { chat: 4120, bubble: 980, plugin: 650, other: 210 },
  ];

  const RADAR_AXES = [
    { key: "speech", label: "话量", angle: -90 },
    { key: "initiative", label: "主动", angle: -30 },
    { key: "expression", label: "表现力", angle: 30 },
    { key: "empathy", label: "共情", angle: 90 },
    { key: "humor", label: "幽默", angle: 150 },
    { key: "emoji", label: "Emoji", angle: 210 },
  ];

  const PERSONA_PRESETS = {
    balanced: { speech: 65, initiative: 60, expression: 62, empathy: 70, humor: 52, emoji: 35 },
    lively: { speech: 86, initiative: 82, expression: 84, empathy: 68, humor: 74, emoji: 80 },
    calm: { speech: 38, initiative: 35, expression: 42, empathy: 86, humor: 30, emoji: 18 },
    witty: { speech: 62, initiative: 58, expression: 80, empathy: 56, humor: 88, emoji: 32 },
  };

  function createInitialState() {
    return {
      dark: false,
      surface: "glass",
      viewport: "1260x760",
      activeTab: "routing",
      usageIndex: 0,
      extraPluginTokens: 0,
      routes: {
        refill: "default",
        live: "m2",
        persona: "default",
      },
      models: [
        {
          uid: "m1",
          providerId: "deepseek",
          model: "deepseek-chat",
          apiKey: "demo-deepseek-placeholder",
          baseUrl: "https://api.deepseek.com/v1",
          isDefault: true,
          latency: 142,
        },
        {
          uid: "m2",
          providerId: "zhipu",
          model: "glm-4-flash",
          apiKey: "demo-zhipu-placeholder",
          baseUrl: "https://open.bigmodel.cn/api/paas/v4",
          isDefault: false,
          latency: 96,
        },
        {
          uid: "m3",
          providerId: "volcengine",
          model: "doubao-1-5-lite-32k-250115",
          apiKey: "demo-doubao-placeholder",
          baseUrl: "https://ark.cn-beijing.volces.com/api/v3",
          isDefault: false,
          latency: null,
        },
      ],
      plugins: [
        {
          id: "starlight",
          name: "星语",
          version: "v1.1.5",
          iconClass: "icon-indigo",
          iconPath: '<path d="M12 3l2 6 6 2-6 2-2 6-2-6-6-2 6-2z"/>',
          authorized: true,
          channelUid: "default",
          dailyQuota: 200000,
          usedTokens: 0,
          rpm: 6,
          calls: [],
          latency: null,
          pending: false,
        },
        {
          id: "overture",
          name: "序曲",
          version: "v1.0.2",
          iconClass: "icon-emerald",
          iconPath: '<path d="M9 18V5l10-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="16" cy="16" r="3"/>',
          authorized: false,
          channelUid: "default",
          dailyQuota: 50000,
          usedTokens: 0,
          rpm: 6,
          calls: [],
          latency: null,
          pending: false,
        },
      ],
      sharePersonaToPlugins: true,
      activePersonaId: "lumi",
      personas: [
        {
          id: "default",
          avatar: "默",
          name: "跟随原有风格",
          sourceLabel: "系统默认",
          scenes: "0/32 场景",
          desc: "保留 Lumi 原生互动节奏、默认语气和场景台词，不覆盖各模块文案。",
          tags: ["系统默认", "无覆盖"],
          accent: "#16a34a",
          accentBg: "rgba(22, 163, 74, 0.14)",
          metrics: null,
        },
        {
          id: "lumi",
          avatar: "微",
          name: "微光",
          sourceLabel: "内置预设",
          scenes: "6/32 场景",
          desc: "自然亲切，有分寸。陪你处理日常工作与休息节奏。",
          tags: ["默认伙伴", "温和简洁"],
          accent: "#4d90fe",
          accentBg: "rgba(77, 144, 254, 0.16)",
          metrics: { speech: 70, initiative: 65, expression: 60, empathy: 74, humor: 48, emoji: 25 },
        },
        {
          id: "midnight",
          avatar: "夜",
          name: "小夜",
          sourceLabel: "内置预设",
          scenes: "8/32 场景",
          desc: "嘴硬心软，含蓄地关心，回复简短带一点小吐槽。",
          tags: ["傲娇吐槽", "克制"],
          accent: "#8b5cf6",
          accentBg: "rgba(139, 92, 246, 0.16)",
          metrics: { speech: 44, initiative: 40, expression: 76, empathy: 62, humor: 82, emoji: 20 },
        },
        {
          id: "pudding",
          avatar: "布",
          name: "布丁",
          sourceLabel: "内置预设",
          scenes: "7/32 场景",
          desc: "软萌元气，主动打招呼，喜欢用轻松语气为你打气。",
          tags: ["元气陪伴", "积极"],
          accent: "#f59e0b",
          accentBg: "rgba(245, 158, 11, 0.18)",
          metrics: { speech: 84, initiative: 86, expression: 80, empathy: 78, humor: 62, emoji: 76 },
        },
        {
          id: "zero",
          avatar: "零",
          name: "阿零",
          sourceLabel: "内置预设",
          scenes: "5/32 场景",
          desc: "极简高效，直奔重点，适合深度专注与低打扰工作时段。",
          tags: ["高效简洁", "低打扰"],
          accent: "#0ea5e9",
          accentBg: "rgba(14, 165, 233, 0.16)",
          metrics: { speech: 28, initiative: 30, expression: 36, empathy: 46, humor: 24, emoji: 10 },
        },
      ],
      shortcuts: [
        {
          id: "open_chat",
          label: "唤起陪伴聊天",
          desc: "在任意窗口按下组合键，快速打开或切回 1 对 1 陪伴聊天窗口（默认 Alt+L）",
          keys: ["Alt", "L"],
        },
        {
          id: "cycle_output",
          label: "切换播放设备",
          desc: "按下组合键循环切换默认输出设备（默认 Alt+1）",
          keys: ["Alt", "1"],
        },
        {
          id: "cycle_input",
          label: "切换录制设备",
          desc: "按下组合键循环切换默认输入设备（默认 Alt+2）",
          keys: ["Alt", "2"],
        },
      ],
      editingModelUid: null,
      editorProviderId: "gemini",
      editingPluginId: null,
      recordingShortcutId: null,
    };
  }

  let state = createInitialState();
  let toastTimer = null;

  const $ = (sel) => document.querySelector(sel);
  const $$ = (sel) => Array.from(document.querySelectorAll(sel));

  const fmtNum = (n) => Number(n || 0).toLocaleString("zh-CN");
  const fmtQuota = (n) => (n >= 1000 && n % 1000 === 0 ? `${n / 1000}k` : fmtNum(n));

  function escapeHtml(str) {
    return String(str ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  }

  function showToast(msg) {
    const container = $("#toast-container");
    container.innerHTML = `<div class="toast-pill"><span class="toast-dot"></span><span>${escapeHtml(msg)}</span></div>`;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      container.innerHTML = "";
    }, 2400);
  }

  function getProvider(id) {
    return PROVIDER_CATALOG.find((p) => p.id === id) || PROVIDER_CATALOG[PROVIDER_CATALOG.length - 1];
  }

  function getChannelLabel(uid) {
    if (uid === "default") return "跟随默认渠道";
    const m = state.models.find((item) => item.uid === uid);
    if (!m) return "跟随默认渠道";
    const p = getProvider(m.providerId);
    return `${p.name} · ${m.model}`;
  }

  // ---------- Harness & Theme ----------
  function applyShellPrefs() {
    document.body.classList.toggle("dark", state.dark);
    document.body.classList.remove(
      "surface-glass",
      "surface-original",
      "surface-acrylic",
      "surface-obsidian",
      "surface-paper"
    );
    document.body.classList.add(`surface-${state.surface}`);

    const frame = $("#app-frame");
    frame.dataset.vp = state.viewport;
    $$("[data-viewport]").forEach((btn) => {
      btn.classList.toggle("is-active", btn.dataset.viewport === state.viewport);
    });

    const themeLabel = state.dark ? "深色" : "浅色";
    $("#btn-theme-mode").textContent = themeLabel;
    $("#btn-theme-mode").setAttribute("aria-pressed", String(state.dark));
    $("#sidebar-mode-label").textContent = themeLabel;
    $("#select-surface").value = state.surface;
  }

  // ---------- Tabs ----------
  function switchTab(tabId) {
    state.activeTab = tabId;
    state.recordingShortcutId = null;
    $$(".tab-btn").forEach((btn) => {
      const active = btn.dataset.tab === tabId;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", String(active));
    });
    $$(".tab-panel").forEach((panel) => {
      panel.hidden = panel.id !== `panel-${tabId}`;
    });
    if (tabId === "shortcuts") renderShortcuts();
  }

  // ---------- Tab 1: Usage & Routing ----------
  function renderUsage() {
    const base = USAGE_SNAPSHOTS[state.usageIndex % USAGE_SNAPSHOTS.length];
    const data = {
      chat: base.chat,
      bubble: base.bubble,
      plugin: base.plugin + state.extraPluginTokens,
      other: base.other,
    };
    const total = data.chat + data.bubble + data.plugin + data.other;
    $("#usage-total").textContent = fmtNum(total);
    $("#stat-chat").textContent = fmtNum(data.chat);
    $("#stat-bubble").textContent = fmtNum(data.bubble);
    $("#stat-plugin").textContent = fmtNum(data.plugin);
    $("#stat-other").textContent = fmtNum(data.other);

    const pct = (v) => (total > 0 ? `${((v / total) * 100).toFixed(1)}%` : "0%");
    $("#bar-chat").style.width = pct(data.chat);
    $("#bar-bubble").style.width = pct(data.bubble);
    $("#bar-plugin").style.width = pct(data.plugin);
    $("#bar-other").style.width = pct(data.other);
  }

  function buildChannelOptionsHtml(selectedUid) {
    const opts = [{ uid: "default", label: "跟随默认渠道" }];
    for (const m of state.models) {
      const p = getProvider(m.providerId);
      opts.push({ uid: m.uid, label: `${p.name} · ${m.model}${m.isDefault ? "（默认）" : ""}` });
    }
    const validUid = opts.some((o) => o.uid === selectedUid) ? selectedUid : "default";
    return opts
      .map(
        (o) =>
          `<option value="${escapeHtml(o.uid)}" ${o.uid === validUid ? "selected" : ""}>${escapeHtml(o.label)}</option>`
      )
      .join("");
  }

  function renderRoutingDropdowns() {
    const mapping = [
      ["#route-bubble-refill", "refill"],
      ["#route-bubble-live", "live"],
      ["#route-persona", "persona"],
    ];
    for (const [sel, key] of mapping) {
      const el = $(sel);
      if (!state.models.some((m) => m.uid === state.routes[key])) {
        state.routes[key] = "default";
      }
      el.innerHTML = buildChannelOptionsHtml(state.routes[key]);
    }
  }

  // ---------- Tab 1: Plugins (开即授权) ----------
  function renderPlugins() {
    const authCount = state.plugins.filter((p) => p.authorized).length;
    $("#plugin-auth-count").textContent = `已授权 ${authCount} 个插件`;

    $("#plugin-list").innerHTML = state.plugins
      .map((pl) => {
        const pct = Math.min(100, pl.dailyQuota > 0 ? Math.max(pl.usedTokens > 0 ? 4 : 0, (pl.usedTokens / pl.dailyQuota) * 100) : 0);
        const statusText = !pl.authorized ? "已关闭" : pl.pending ? "测试中…" : "已开启";
        const authBadge = pl.authorized
          ? `<span class="status-pill">已授权</span>`
          : `<span class="status-pill is-off">未授权</span>`;
        const latencyBadge = pl.latency
          ? `<span class="status-pill mono-num">${pl.latency}ms</span>`
          : "";
        return `
          <div class="plugin-row" data-plugin-id="${escapeHtml(pl.id)}">
            <div class="plugin-identity">
              <div class="plugin-icon ${pl.iconClass}" aria-hidden="true">
                <svg viewBox="0 0 24 24">${pl.iconPath}</svg>
              </div>
              <div class="plugin-meta">
                <div class="plugin-title-line">
                  <strong>${escapeHtml(pl.name)}</strong>
                  <span class="badge mono-num">${escapeHtml(pl.version)}</span>
                  ${authBadge}
                </div>
                <div class="plugin-sub-line">
                  <span class="status-dot-label">
                    <i class="s-dot ${pl.authorized ? "is-on" : ""}"></i>
                    <span>${statusText}</span>
                  </span>
                  <span>·</span>
                  <span class="badge">${escapeHtml(getChannelLabel(pl.channelUid))}</span>
                  ${latencyBadge}
                </div>
              </div>
            </div>
            <div class="plugin-controls-wrap">
              <div class="quota-block">
                <div class="quota-bar-wrap">
                  <div class="quota-top">
                    <span>额度</span>
                    <strong class="mono-num">${fmtQuota(pl.usedTokens)} / ${fmtQuota(pl.dailyQuota)}</strong>
                  </div>
                  <div class="quota-track">
                    <div class="quota-fill" style="width:${pct}%"></div>
                  </div>
                </div>
                <span class="badge mono-num">${pl.rpm}次/分</span>
              </div>
              <div class="v-divider" aria-hidden="true"></div>
              <div class="plugin-actions">
                <button type="button" class="jelly-toggle ${pl.authorized ? "is-on" : ""}" role="switch" aria-checked="${pl.authorized}" aria-label="${pl.authorized ? "关闭" : "开启"}${escapeHtml(pl.name)} AI 授权" title="${pl.authorized ? "关闭即停用 AI 授权（保留配置）" : "开启即授权调用 AI"}" data-plugin-action="toggle" data-id="${escapeHtml(pl.id)}">
                  <span class="jelly-thumb"></span>
                </button>
                <button type="button" class="quiet-btn compact" data-plugin-action="test" data-id="${escapeHtml(pl.id)}" ${!pl.authorized || pl.pending ? "disabled" : ""}>${pl.pending ? "测试中…" : "测试"}</button>
                <button type="button" class="quiet-btn compact" data-plugin-action="settings" data-id="${escapeHtml(pl.id)}">设置</button>
              </div>
            </div>
          </div>
        `;
      })
      .join("");
  }

  // ---------- Tab 1: Configured Models (网格卡片) ----------
  function renderConfiguredModels() {
    $("#configured-count-pill").textContent = `${state.models.length} 个可用`;
    const list = $("#configured-models-list");
    if (state.models.length === 0) {
      list.innerHTML = `<div class="empty-box">暂未配置任何模型，请点击右上角「添加模型 / 渠道」</div>`;
      return;
    }

    list.innerHTML = state.models
      .map((m) => {
        const p = getProvider(m.providerId);
        return `
          <div class="model-card ${m.isDefault ? "is-default" : ""}" data-model-uid="${escapeHtml(m.uid)}">
            <div class="model-card-head">
              <div class="model-card-brand">
                <div class="provider-badge sm ${p.badgeClass}">${escapeHtml(p.short)}</div>
                <strong title="${escapeHtml(p.name)}">${escapeHtml(p.name)}</strong>
              </div>
              <div class="model-card-badges">
                ${m.latency ? `<span class="status-pill mono-num">${m.latency}ms</span>` : ""}
                ${m.isDefault ? `<span class="status-pill is-accent">默认</span>` : ""}
              </div>
            </div>
            <div class="model-card-body">
              <span class="badge mono-num model-id-pill" title="${escapeHtml(m.model)}">${escapeHtml(m.model)}</span>
              <div class="model-url mono-num" title="${escapeHtml(m.baseUrl)}">${escapeHtml(m.baseUrl)}</div>
            </div>
            <div class="model-card-foot">
              <button type="button" class="quiet-btn compact" data-model-action="test" data-uid="${escapeHtml(m.uid)}">测试</button>
              ${
                !m.isDefault
                  ? `<button type="button" class="quiet-btn compact" data-model-action="default" data-uid="${escapeHtml(m.uid)}">设为默认</button>`
                  : ""
              }
              <button type="button" class="quiet-btn compact" data-model-action="edit" data-uid="${escapeHtml(m.uid)}">配置</button>
              <button type="button" class="quiet-btn compact danger-ghost" data-model-action="delete" data-uid="${escapeHtml(m.uid)}" aria-label="移除 ${escapeHtml(m.model)}">移除</button>
            </div>
          </div>
        `;
      })
      .join("");
  }

  // ---------- Modals ----------
  function openModal(id) {
    $(`#${id}`).hidden = false;
  }

  function closeModal(id) {
    $(`#${id}`).hidden = true;
  }

  function renderProviderGrid() {
    $("#modal-provider-grid").innerHTML = PROVIDER_CATALOG.map((p) => {
      const selected = p.id === state.editorProviderId;
      return `
        <button type="button" class="provider-card ${selected ? "is-selected" : ""}" data-select-provider="${escapeHtml(p.id)}">
          <span class="provider-badge sm ${p.badgeClass}">${escapeHtml(p.short)}</span>
          <span class="provider-card-text">
            <strong>${escapeHtml(p.name)}</strong>
            <small>${escapeHtml(p.tag)}</small>
          </span>
        </button>
      `;
    }).join("");
  }

  function populateEditorFields(providerId, apiKey, baseUrl, selectedModel) {
    const p = getProvider(providerId);
    $("#editor-apikey").value = apiKey || "";
    $("#editor-apikey").type = "password";
    $("#editor-baseurl").value = baseUrl || p.baseUrl;

    const guideBanner = $("#provider-guide-banner");
    if (p.guide) {
      $("#provider-guide-text").textContent = p.guide;
      guideBanner.hidden = false;
    } else {
      guideBanner.hidden = true;
    }

    const select = $("#editor-model");
    const knownModels = p.models.slice();
    const isCustom = selectedModel && !knownModels.includes(selectedModel);
    const options = [...knownModels, "__custom__"];
    select.innerHTML = options
      .map((val) => {
        if (val === "__custom__") {
          return `<option value="__custom__" ${isCustom ? "selected" : ""}>自定义模型…</option>`;
        }
        return `<option value="${escapeHtml(val)}" ${!isCustom && val === selectedModel ? "selected" : ""}>${escapeHtml(val)}</option>`;
      })
      .join("");

    const customField = $("#custom-model-field");
    if (isCustom || knownModels.length === 0) {
      select.value = "__custom__";
      customField.hidden = false;
      $("#editor-custom-model").value = selectedModel || "";
    } else {
      customField.hidden = true;
      $("#editor-custom-model").value = "";
    }
  }

  function openModelModal(uid) {
    state.editingModelUid = uid;
    $("#editor-error").hidden = true;
    $("#editor-test-result").hidden = true;

    const selector = $("#provider-selector-section");
    if (uid) {
      const m = state.models.find((item) => item.uid === uid);
      if (!m) return;
      $("#model-modal-title").textContent = "配置模型渠道";
      selector.hidden = true;
      state.editorProviderId = m.providerId;
      populateEditorFields(m.providerId, m.apiKey, m.baseUrl, m.model);
    } else {
      $("#model-modal-title").textContent = "添加模型 / 渠道";
      selector.hidden = false;
      state.editorProviderId = "gemini";
      renderProviderGrid();
      const p = getProvider("gemini");
      populateEditorFields(p.id, "", p.baseUrl, p.models[0]);
    }
    openModal("modal-model-editor");
  }

  function saveModelConfig() {
    const apiKey = $("#editor-apikey").value.trim();
    const baseUrl = $("#editor-baseurl").value.trim();
    const modelSel = $("#editor-model").value;
    const model = modelSel === "__custom__" ? $("#editor-custom-model").value.trim() : modelSel;
    const errEl = $("#editor-error");

    if (!apiKey) {
      errEl.textContent = "请先填写模拟 API Key（切勿填写真实密钥）";
      errEl.hidden = false;
      return;
    }
    if (!/^https?:\/\/[^\s/]+/.test(baseUrl)) {
      errEl.textContent = "请输入有效的 Base URL（以 http:// 或 https:// 开头）";
      errEl.hidden = false;
      return;
    }
    if (!model) {
      errEl.textContent = "请选择或输入模型 ID";
      errEl.hidden = false;
      return;
    }
    errEl.hidden = true;

    if (state.editingModelUid) {
      const target = state.models.find((m) => m.uid === state.editingModelUid);
      if (target) {
        target.apiKey = apiKey;
        target.baseUrl = baseUrl;
        target.model = model;
      }
      showToast(`已更新模型 ${model}`);
    } else {
      state.models.push({
        uid: "m" + Date.now(),
        providerId: state.editorProviderId,
        model,
        apiKey,
        baseUrl,
        isDefault: state.models.length === 0,
        latency: null,
      });
      showToast(`已添加模型 ${model}`);
    }

    closeModal("modal-model-editor");
    renderConfiguredModels();
    renderRoutingDropdowns();
    renderPlugins();
  }

  function openPluginSettings(id) {
    const pl = state.plugins.find((p) => p.id === id);
    if (!pl) return;
    state.editingPluginId = id;
    $("#plugin-settings-error").hidden = true;
    $("#plugin-modal-title").textContent = `${pl.name} · AI 调用设置`;
    $("#plugin-modal-subtitle").textContent = `${pl.version} · 独立渠道与调用限额策略`;
    $("#modal-plugin-channel").innerHTML = buildChannelOptionsHtml(pl.channelUid);
    $("#modal-plugin-quota").value = String(pl.dailyQuota);
    $("#modal-plugin-rate").value = String(pl.rpm);
    $("#btn-save-plugin").textContent = "保存设置";
    openModal("modal-plugin-settings");
  }

  function savePluginSettings() {
    const pl = state.plugins.find((p) => p.id === state.editingPluginId);
    if (!pl) return;
    const quota = Number($("#modal-plugin-quota").value);
    const rpm = Number($("#modal-plugin-rate").value);
    const errEl = $("#plugin-settings-error");

    if (!Number.isInteger(quota) || quota < 1 || quota > 10000000) {
      errEl.textContent = "每日 Token 上限须为 1 至 10,000,000 的整数";
      errEl.hidden = false;
      return;
    }
    if (!Number.isInteger(rpm) || rpm < 1 || rpm > 60) {
      errEl.textContent = "频率限制须为 1 至 60 次/分的整数";
      errEl.hidden = false;
      return;
    }

    pl.channelUid = $("#modal-plugin-channel").value;
    pl.dailyQuota = quota;
    pl.rpm = rpm;

    closeModal("modal-plugin-settings");
    renderPlugins();
    showToast(`插件「${pl.name}」限额与渠道设置已保存`);
  }

  function testPlugin(id) {
    const pl = state.plugins.find((p) => p.id === id);
    if (!pl || !pl.authorized || pl.pending) return;
    const now = Date.now();
    pl.calls = pl.calls.filter((t) => now - t < 60000);
    if (pl.calls.length >= pl.rpm) {
      return showToast("调用过于频繁，请稍后重试");
    }
    if (pl.usedTokens + 100 > pl.dailyQuota) {
      return showToast("今日额度不足，本次模拟测试需要 100 Token");
    }
    pl.calls.push(now);
    pl.pending = true;
    renderPlugins();

    setTimeout(() => {
      const current = state.plugins.find((p) => p.id === id);
      if (!current) return;
      current.pending = false;
      current.usedTokens += 100;
      current.latency = 92 + Math.floor(Math.random() * 58);
      state.extraPluginTokens += 100;
      renderPlugins();
      renderUsage();
      showToast(`${current.name} 连接正常 · ${current.latency}ms（+100 Token）`);
    }, 350);
  }

  // ---------- Tab 2: Personas & 6-Axis Radar ----------
  function buildRadarSvg(metrics, accent) {
    const cx = 74;
    const cy = 58;
    const rMax = 36;
    const pt = (angleDeg, ratio) => {
      const rad = (angleDeg * Math.PI) / 180;
      return [cx + Math.cos(rad) * rMax * ratio, cy + Math.sin(rad) * rMax * ratio];
    };
    const ring = (ratio) =>
      RADAR_AXES.map((a) => pt(a.angle, ratio).map((n) => n.toFixed(1)).join(",")).join(" ");
    const dataPts = RADAR_AXES.map((a) =>
      pt(a.angle, Math.max(0.12, (metrics[a.key] || 0) / 100))
        .map((n) => n.toFixed(1))
        .join(",")
    ).join(" ");
    const spokes = RADAR_AXES.map((a) => {
      const [x, y] = pt(a.angle, 1);
      return `<line x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}" stroke="currentColor" stroke-opacity="0.16" />`;
    }).join("");
    const labels = RADAR_AXES.map((a) => {
      const [x, y] = pt(a.angle, 1.32);
      return `<text x="${x.toFixed(1)}" y="${(y + 3).toFixed(1)}" text-anchor="middle" font-size="9" fill="currentColor" fill-opacity="0.65">${a.label}</text>`;
    }).join("");

    return `
      <svg viewBox="0 0 148 116" aria-hidden="true">
        <polygon points="${ring(1)}" fill="none" stroke="currentColor" stroke-opacity="0.22" />
        <polygon points="${ring(0.66)}" fill="none" stroke="currentColor" stroke-opacity="0.12" />
        <polygon points="${ring(0.33)}" fill="none" stroke="currentColor" stroke-opacity="0.12" />
        ${spokes}
        <polygon points="${dataPts}" fill="${accent}" fill-opacity="0.22" stroke="${accent}" stroke-width="1.6" />
        ${labels}
      </svg>
    `;
  }

  function renderPersonas() {
    const active = state.personas.find((p) => p.id === state.activePersonaId) || state.personas[0];
    $("#active-persona-name").textContent = active.name;
    $("#active-persona-meta").textContent = `${active.sourceLabel} · ${active.scenes}`;

    const shareBtn = $("#toggle-persona-share");
    shareBtn.classList.toggle("is-on", state.sharePersonaToPlugins);
    shareBtn.setAttribute("aria-checked", String(state.sharePersonaToPlugins));

    $("#persona-grid").innerHTML = state.personas
      .map((p) => {
        const isActive = p.id === state.activePersonaId;
        return `
          <button type="button" class="persona-card ${isActive ? "is-active" : ""}" data-persona-id="${escapeHtml(p.id)}">
            <div>
              <div class="persona-card-top">
                <span class="persona-avatar" style="background:${p.accentBg};color:${p.accent}">${escapeHtml(p.avatar)}</span>
                <span class="status-pill ${isActive ? "is-accent" : "is-off"}">${isActive ? "当前使用" : "点击启用"}</span>
              </div>
              <h3 style="margin-top:10px">${escapeHtml(p.name)}</h3>
              <p>${escapeHtml(p.desc)}</p>
            </div>
            ${
              p.metrics
                ? `<div class="persona-radar">${buildRadarSvg(p.metrics, p.accent)}</div>`
                : `<div class="radar-neutral">跟随各模块原生策略</div>`
            }
            <div class="persona-tags">
              ${p.tags.map((t) => `<span class="badge"># ${escapeHtml(t)}</span>`).join("")}
            </div>
          </button>
        `;
      })
      .join("");
  }

  // ---------- Tab 3: Shortcuts ----------
  function renderShortcuts() {
    $("#shortcuts-list").innerHTML = state.shortcuts
      .map((s) => {
        const isRec = state.recordingShortcutId === s.id;
        const keysHtml = isRec
          ? `<span>请按下组合键…</span>`
          : s.keys.length > 0
            ? s.keys
                .map((k) => `<kbd>${escapeHtml(k)}</kbd>`)
                .join(`<span class="head-hint">+</span>`)
            : `<span class="head-hint">未绑定</span>`;
        return `
          <div class="shortcut-row" data-shortcut-id="${escapeHtml(s.id)}">
            <div class="shortcut-info">
              <strong>${escapeHtml(s.label)}</strong>
              <small>${escapeHtml(s.desc)}</small>
            </div>
            <div class="shortcut-controls">
              <button type="button" class="keycap-btn ${isRec ? "is-recording" : ""}" data-shortcut-action="record" data-id="${escapeHtml(s.id)}" aria-label="录制${escapeHtml(s.label)}快捷键">
                ${keysHtml}
              </button>
              <button type="button" class="quiet-btn compact danger-ghost" data-shortcut-action="clear" data-id="${escapeHtml(s.id)}">清除</button>
            </div>
          </div>
        `;
      })
      .join("");
  }

  // ---------- Full Render ----------
  function renderAll() {
    applyShellPrefs();
    renderUsage();
    renderConfiguredModels();
    renderRoutingDropdowns();
    renderPlugins();
    renderPersonas();
    renderShortcuts();
  }

  // ---------- Event Bindings ----------
  function bindEvents() {
    // Harness controls
    $$("[data-viewport]").forEach((btn) => {
      btn.addEventListener("click", () => {
        state.viewport = btn.dataset.viewport;
        applyShellPrefs();
      });
    });

    const toggleDark = () => {
      state.dark = !state.dark;
      applyShellPrefs();
    };
    $("#btn-theme-mode").addEventListener("click", toggleDark);
    $("#btn-sidebar-mode").addEventListener("click", toggleDark);

    $("#select-surface").addEventListener("change", (e) => {
      state.surface = e.target.value;
      applyShellPrefs();
    });

    $("#btn-reset-demo").addEventListener("click", () => {
      const keepVp = state.viewport;
      const keepDark = state.dark;
      const keepSurface = state.surface;
      state = createInitialState();
      state.viewport = keepVp;
      state.dark = keepDark;
      state.surface = keepSurface;
      switchTab("routing");
      renderAll();
      showToast("已重置示例状态");
    });

    // Tab switching
    $$(".tab-btn").forEach((btn) => {
      btn.addEventListener("click", () => switchTab(btn.dataset.tab));
    });

    // Usage refresh
    $("#btn-refresh-usage").addEventListener("click", () => {
      state.usageIndex = (state.usageIndex + 1) % USAGE_SNAPSHOTS.length;
      renderUsage();
      showToast("已刷新模拟用量数据");
    });

    // Scenario route changes
    $$(".route-select").forEach((sel) => {
      sel.addEventListener("change", (e) => {
        const keyMap = {
          "route-bubble-refill": "refill",
          "route-bubble-live": "live",
          "route-persona": "persona",
        };
        state.routes[keyMap[e.target.id]] = e.target.value;
        showToast(`已将「${e.target.dataset.routeLabel}」切换至 ${getChannelLabel(e.target.value)}`);
      });
    });

    // 模拟窗口按钮轻提示
    $$("[data-win-msg]").forEach((btn) => {
      btn.addEventListener("click", () => showToast(btn.dataset.winMsg));
    });

    // Plugin list actions (delegated — 开即授权)
    $("#plugin-list").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-plugin-action]");
      if (!btn) return;
      const { pluginAction, id } = btn.dataset;
      const pl = state.plugins.find((p) => p.id === id);
      if (!pl) return;

      if (pluginAction === "toggle") {
        pl.authorized = !pl.authorized;
        renderPlugins();
        showToast(
          pl.authorized
            ? `已授权插件「${pl.name}」调用 AI`
            : `已关闭插件「${pl.name}」AI 授权，配置已保留`
        );
      } else if (pluginAction === "test") {
        testPlugin(id);
      } else if (pluginAction === "settings") {
        openPluginSettings(id);
      }
    });

    // Configured models actions (delegated)
    $("#btn-add-model").addEventListener("click", () => openModelModal(null));

    $("#configured-models-list").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-model-action]");
      if (!btn) return;
      const { modelAction, uid } = btn.dataset;
      const m = state.models.find((item) => item.uid === uid);
      if (!m) return;

      if (modelAction === "test") {
        btn.disabled = true;
        btn.textContent = "测试中…";
        setTimeout(() => {
          const target = state.models.find((item) => item.uid === uid);
          if (!target) return;
          target.latency = 80 + Math.floor(Math.random() * 110);
          renderConfiguredModels();
          showToast(`${target.model} 连接正常 · ${target.latency}ms`);
        }, 300);
      } else if (modelAction === "default") {
        state.models.forEach((item) => {
          item.isDefault = item.uid === uid;
        });
        renderConfiguredModels();
        renderRoutingDropdowns();
        showToast(`已将 ${m.model} 设为默认渠道`);
      } else if (modelAction === "edit") {
        openModelModal(uid);
      } else if (modelAction === "delete") {
        const idx = state.models.findIndex((item) => item.uid === uid);
        const wasDefault = state.models[idx].isDefault;
        const removed = state.models[idx].model;
        state.models.splice(idx, 1);
        if (wasDefault && state.models.length > 0) {
          state.models[0].isDefault = true;
        }
        renderConfiguredModels();
        renderRoutingDropdowns();
        renderPlugins();
        showToast(`已移除模型 ${removed}`);
      }
    });

    // Model editor modal events
    $("#modal-provider-grid").addEventListener("click", (e) => {
      const card = e.target.closest("[data-select-provider]");
      if (!card) return;
      state.editorProviderId = card.dataset.selectProvider;
      renderProviderGrid();
      const p = getProvider(state.editorProviderId);
      populateEditorFields(p.id, "", p.baseUrl, p.models[0] || "");
    });

    $("#editor-model").addEventListener("change", (e) => {
      $("#custom-model-field").hidden = e.target.value !== "__custom__";
    });

    $("#btn-toggle-apikey").addEventListener("click", () => {
      const input = $("#editor-apikey");
      input.type = input.type === "password" ? "text" : "password";
    });

    $("#btn-copy-apikey").addEventListener("click", () => {
      const val = $("#editor-apikey").value;
      if (!val) return showToast("尚未填写 API Key");
      showToast("模拟操作：已复制 API Key");
    });

    $("#btn-fetch-models").addEventListener("click", () => {
      showToast("模拟操作：已拉取最新可用模型列表");
    });
    $("#btn-official-models").addEventListener("click", () => {
      showToast("离线原型不打开外部网页");
    });
    $("#btn-provider-guide-link").addEventListener("click", () => {
      showToast("离线原型不打开外部网页");
    });
    $("#btn-editor-test").addEventListener("click", () => {
      const res = $("#editor-test-result");
      res.hidden = false;
      res.textContent = "✓ 模拟连接成功 · 118ms";
    });
    $("#btn-save-model").addEventListener("click", saveModelConfig);

    // Plugin modal events
    $("#btn-save-plugin").addEventListener("click", savePluginSettings);

    // Persona events
    $("#toggle-persona-share").addEventListener("click", () => {
      state.sharePersonaToPlugins = !state.sharePersonaToPlugins;
      renderPersonas();
      showToast(state.sharePersonaToPlugins ? "已开启向插件共享人格标识" : "已关闭向插件共享人格标识");
    });

    $("#btn-persona-from-chat").addEventListener("click", () => showToast("离线原型：请在正式版中使用聊天记录创建人格"));
    $("#btn-persona-import").addEventListener("click", () => showToast("离线原型：暂不读取本地 JSON 文件"));
    $("#btn-persona-reset").addEventListener("click", () => {
      state.activePersonaId = "lumi";
      renderPersonas();
      showToast("已恢复默认人格「微光」");
    });

    $("#btn-new-persona").addEventListener("click", () => {
      $("#new-persona-error").hidden = true;
      $("#new-persona-name").value = "";
      $("#new-persona-desc").value = "";
      $("#new-persona-tags").value = "";
      openModal("modal-new-persona");
    });

    $("#btn-create-persona").addEventListener("click", () => {
      const avatar = $("#new-persona-avatar").value.trim() || "星";
      const name = $("#new-persona-name").value.trim();
      const desc = $("#new-persona-desc").value.trim() || "由你创建的自定义桌面 AI 陪伴人格。";
      const tagsRaw = $("#new-persona-tags").value.trim();
      const presetKey = $("#new-persona-preset").value;
      const errEl = $("#new-persona-error");

      if (!name) {
        errEl.textContent = "请输入人格名称";
        errEl.hidden = false;
        return;
      }

      const id = "custom-" + Date.now();
      state.personas.push({
        id,
        avatar,
        name,
        sourceLabel: "自定义",
        scenes: "0/32 场景",
        desc,
        tags: tagsRaw ? tagsRaw.split(/\s+/).slice(0, 3) : ["自定义"],
        accent: "#385e9a",
        accentBg: "rgba(56, 94, 154, 0.16)",
        metrics: { ...(PERSONA_PRESETS[presetKey] || PERSONA_PRESETS.balanced) },
      });
      state.activePersonaId = id;
      closeModal("modal-new-persona");
      renderPersonas();
      showToast(`已创建并启用人格「${name}」`);
    });

    $("#persona-grid").addEventListener("click", (e) => {
      const card = e.target.closest("[data-persona-id]");
      if (!card) return;
      state.activePersonaId = card.dataset.personaId;
      const active = state.personas.find((p) => p.id === state.activePersonaId);
      renderPersonas();
      if (active) showToast(`已切换人格为「${active.name}」`);
    });

    // Shortcuts events
    $("#btn-reset-shortcuts").addEventListener("click", () => {
      state.shortcuts = createInitialState().shortcuts;
      state.recordingShortcutId = null;
      renderShortcuts();
      showToast("已恢复默认全局快捷键");
    });

    $("#shortcuts-list").addEventListener("click", (e) => {
      const btn = e.target.closest("[data-shortcut-action]");
      if (!btn) return;
      const { shortcutAction, id } = btn.dataset;
      const target = state.shortcuts.find((s) => s.id === id);
      if (!target) return;

      if (shortcutAction === "record") {
        state.recordingShortcutId = id;
        renderShortcuts();
      } else if (shortcutAction === "clear") {
        target.keys = [];
        state.recordingShortcutId = null;
        renderShortcuts();
        showToast(`已清除「${target.label}」快捷键`);
      }
    });

    // Close modals via button or backdrop
    $$("[data-close-modal]").forEach((btn) => {
      btn.addEventListener("click", () => closeModal(btn.dataset.closeModal));
    });
    $$(".modal-backdrop").forEach((backdrop) => {
      backdrop.addEventListener("click", (e) => {
        if (e.target === backdrop) backdrop.hidden = true;
      });
    });

    // Global keydown: Esc closes modal / cancels shortcut recording, else records combo
    window.addEventListener("keydown", (e) => {
      if (state.recordingShortcutId) {
        e.preventDefault();
        if (e.key === "Escape") {
          state.recordingShortcutId = null;
          renderShortcuts();
          showToast("已取消录制");
          return;
        }
        if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return;
        const keys = [];
        if (e.ctrlKey) keys.push("Ctrl");
        if (e.altKey) keys.push("Alt");
        if (e.shiftKey) keys.push("Shift");
        if (e.metaKey) keys.push("Win");
        const mainKey = e.key === " " ? "Space" : e.key.length === 1 ? e.key.toUpperCase() : e.key;
        keys.push(mainKey);

        const target = state.shortcuts.find((s) => s.id === state.recordingShortcutId);
        if (target) {
          target.keys = keys;
          showToast(`已更新「${target.label}」为 ${keys.join(" + ")}`);
        }
        state.recordingShortcutId = null;
        renderShortcuts();
        return;
      }

      if (e.key === "Escape") {
        $$(".modal-backdrop").forEach((m) => {
          if (!m.hidden) m.hidden = true;
        });
      }
    });
  }

  bindEvents();
  renderAll();
})();
