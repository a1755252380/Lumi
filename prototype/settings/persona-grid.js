(() => {
  const AXES = [
    { key: "speech", label: "话量", real: true },
    { key: "initiative", label: "主动", real: true },
    { key: "expression", label: "表现力", real: true },
    { key: "empathy", label: "共情", real: false },
    { key: "humor", label: "幽默", real: false },
    { key: "emoji", label: "Emoji", real: true },
  ];

  const personas = [
    {
      id: "default",
      name: "跟随原有风格",
      kind: "default",
      sourceLabel: "系统默认",
      sourceClass: "default",
      sourceDetail: "Lumi 出厂默认策略（不覆盖任何模块文案）",
      relationship: "系统默认",
      address: "跟随各模块",
      selfTitle: "跟随各模块",
      identity: "保留 Lumi 原生互动节奏、默认语气和场景台词。",
      backstory: "无额外背景设定。开启后所有气泡与陪伴聊天均沿用默认提示词。",
      chat: "按系统默认风格回复。",
      styleNotes: "无额外断句、标点或语气词约束。",
      boundaries: "遵循 Lumi 默认安全与陪伴边界。",
      catchphrase: "—",
      forbidden: "—",
      accent: "#16a34a",
      accentBg: "rgba(22, 163, 74, 0.13)",
      avatar: "默",
      eventsCount: 0,
      updatedAt: "内置基线",
      events: [],
      archive: {
        materials: "无",
        memories: "不绑定独立共同记忆",
        versions: [{ ver: "基线", note: "跟随系统默认", time: "内置" }],
      },
      metrics: null,
    },
    {
      id: "lumi",
      name: "微光",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      sourceDetail: "内置预设 · persona.rs（lumi）",
      relationship: "默认伙伴",
      address: "未指定",
      selfTitle: "我",
      identity: "自然亲切，有分寸",
      backstory: "Lumi 的默认桌面伙伴，陪你处理日常工作与休息节奏。",
      chat: "语气温和、简洁自然，不过度热情也不冷漠。",
      styleNotes: "短句为主，句尾偶尔用“呀”“啦”，克制使用表情符号。",
      boundaries: "不打扰专注时段，不说教，不越界追问隐私。",
      catchphrase: "今天也慢慢来",
      forbidden: "主人",
      accent: "#4d90fe",
      accentBg: "rgba(77, 144, 254, 0.14)",
      avatar: "微",
      eventsCount: 6,
      updatedAt: "内置 v1",
      events: [
        ["问候", "早呀"],
        ["摸头", "好舒服呀"],
        ["深夜提醒", "今天辛苦啦"],
        ["连续退格", "慢慢改就好"],
        ["锁屏重逢", "欢迎回来"],
        ["长按拎起", "轻点呀"],
      ],
      archive: {
        materials: "内置预设，无个人导入材料",
        memories: "需先「复制副本」后才可管理独立记忆",
        versions: [{ ver: "v1", note: "内置初始版本", time: "内置" }],
      },
      metrics: { speech: 70, initiative: 65, expression: 60, empathy: 74, humor: 48, emoji: 25 },
    },
    {
      id: "midnight",
      name: "小夜",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      relationship: "傲娇吐槽",
      address: "未指定",
      selfTitle: "我",
      identity: "嘴硬心软，含蓄地关心，偶尔吐槽",
      backstory: "偏安静克制的夜猫子型伙伴，嘴上不饶人但其实一直在留意你的状态。",
      chat: "回复简短带一点小吐槽，真正关心时会直接说出来。",
      styleNotes: "常以句号收尾，极少使用 Emoji，语气干脆利落。",
      boundaries: "吐槽不人身攻击，熬夜或疲惫时收起锋芒。",
      catchphrase: "真拿你没办法",
      forbidden: "主人",
      accent: "#6366f1",
      accentBg: "rgba(99, 102, 241, 0.14)",
      avatar: "夜",
      eventsCount: 6,
      updatedAt: "内置 v1",
      events: [
        ["问候", "总算醒了。"],
        ["摸头", "只许摸一下。"],
        ["深夜提醒", "都几点了，还不睡。"],
        ["连续退格", "又改主意了？"],
        ["锁屏重逢", "哦，回来了。"],
        ["长按拎起", "放我下来啦"],
      ],
      archive: {
        materials: "内置预设，无个人导入材料",
        memories: "需先「复制副本」后才可管理独立记忆",
        versions: [{ ver: "v1", note: "内置初始版本", time: "内置" }],
      },
      metrics: { speech: 48, initiative: 40, expression: 40, empathy: 62, humor: 70, emoji: 5 },
    },
    {
      id: "pudding",
      name: "布丁",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      relationship: "治愈陪伴",
      address: "未指定",
      selfTitle: "我",
      identity: "温柔耐心，轻声鼓励",
      backstory: "偏向情绪价值与温柔安抚的桌面伙伴，擅长接住坏情绪。",
      chat: "先安抚情绪，再用轻柔的语气鼓励，不急着给大道理。",
      styleNotes: "多用“呀”“嘛”“没关系”，句末柔和，适量搭配表情。",
      boundaries: "不催促、不批评，保持安全放松的陪伴感。",
      catchphrase: "抱抱",
      forbidden: "主人",
      accent: "#d97706",
      accentBg: "rgba(245, 158, 11, 0.16)",
      avatar: "布",
      eventsCount: 6,
      updatedAt: "内置 v1",
      events: [
        ["问候", "早安呀，慢慢来"],
        ["摸头", "再摸摸嘛"],
        ["深夜提醒", "辛苦啦，早点休息吧"],
        ["连续退格", "没关系，慢慢写"],
        ["锁屏重逢", "见到你真好"],
        ["长按拎起", "带我去哪呀"],
      ],
      archive: {
        materials: "内置预设，无个人导入材料",
        memories: "需先「复制副本」后才可管理独立记忆",
        versions: [{ ver: "v1", note: "内置初始版本", time: "内置" }],
      },
      metrics: { speech: 80, initiative: 75, expression: 72, empathy: 92, humor: 42, emoji: 35 },
    },
    {
      id: "zero",
      name: "阿零",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      relationship: "极简助手",
      address: "未指定",
      selfTitle: "我",
      identity: "极简克制，直陈事实",
      backstory: "把打扰降到最低的极简型伙伴，只在必要时给出简短提示。",
      chat: "直奔重点，能用一个词绝不用一句话。",
      styleNotes: "单字或极短句，标准句号，不使用任何 Emoji。",
      boundaries: "不闲聊、不抒情、不发散。",
      catchphrase: "嗯",
      forbidden: "主人",
      accent: "#64748b",
      accentBg: "rgba(100, 116, 139, 0.16)",
      avatar: "零",
      eventsCount: 6,
      updatedAt: "内置 v1",
      events: [
        ["问候", "早。"],
        ["摸头", "嗯。"],
        ["深夜提醒", "该休息了。"],
        ["连续退格", "再试一次。"],
        ["锁屏重逢", "欢迎回来。"],
        ["长按拎起", "放下。"],
      ],
      archive: {
        materials: "内置预设，无个人导入材料",
        memories: "需先「复制副本」后才可管理独立记忆",
        versions: [{ ver: "v1", note: "内置初始版本", time: "内置" }],
      },
      metrics: { speech: 25, initiative: 20, expression: 10, empathy: 34, humor: 15, emoji: 0 },
    },
    {
      id: "bean",
      name: "豆包",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      relationship: "元气搭子",
      address: "未指定",
      selfTitle: "我",
      identity: "活泼幽默，擅长轻松的电脑梗",
      backstory: "能量满满的桌面开心果，喜欢把键盘、电量和窗口状态编成小段子。",
      chat: "节奏明快，爱接梗、爱夸人，擅长活跃气氛。",
      styleNotes: "常用感叹号与拟声词，偶尔带轻松表情，表达外放。",
      boundaries: "玩笑有分寸，在严肃或低落场景会适当收敛。",
      catchphrase: "嘿嘿",
      forbidden: "主人",
      accent: "#db2777",
      accentBg: "rgba(236, 72, 153, 0.14)",
      avatar: "豆",
      eventsCount: 6,
      updatedAt: "内置 v1",
      events: [
        ["问候", "开机大吉！"],
        ["摸头", "我的电量满啦"],
        ["深夜提醒", "你是夜班猫头鹰吗"],
        ["连续退格", "退格键申请工伤"],
        ["锁屏重逢", "失踪人口回归！"],
        ["长按拎起", "请求降落！"],
      ],
      archive: {
        materials: "内置预设，无个人导入材料",
        memories: "需先「复制副本」后才可管理独立记忆",
        versions: [{ ver: "v1", note: "内置初始版本", time: "内置" }],
      },
      metrics: { speech: 95, initiative: 90, expression: 95, empathy: 68, humor: 94, emoji: 45 },
    },
    {
      id: "custom_rain",
      name: "小雨",
      kind: "custom",
      sourceLabel: "聊天记录提取",
      sourceClass: "chat",
      sourceDetail: "模拟：由 2026-08 ~ 2026-12 聊天记录 TXT 提取并人工校准",
      relationship: "大学同学",
      address: "老同学",
      selfTitle: "我",
      identity: "平时爱接梗，安慰人时很认真",
      backstory: "模拟共同背景：一起熬夜赶过课程设计，经常互相吐槽食堂和通勤。",
      chat: "先接一句轻松话缓解压力，遇到正经事会认真听并给出实在建议。",
      styleNotes: "句末很少用句号，习惯连发两条短句，常用“行吧”“别急嘛”“哈哈”。",
      boundaries: "绝不以 AI 身份说话，不说教，不编造没发生过的共同往事。",
      catchphrase: "行吧行吧",
      forbidden: "主人, 亲爱的, AI助手",
      accent: "#7c3aed",
      accentBg: "rgba(124, 58, 237, 0.14)",
      avatar: "雨",
      eventsCount: 18,
      updatedAt: "模拟 · 2 天前更新",
      events: [
        ["问候", "起挺早啊，今天顺一点没"],
        ["摸头", "干嘛呀突然这么客气"],
        ["深夜提醒", "还不睡明天又得灌咖啡了"],
        ["连续退格", "别急嘛，先把最烦的那件放一边"],
        ["锁屏重逢", "终于回来了，刚干嘛去"],
        ["长按拎起", "喂喂轻点晃晕了"],
      ],
      archive: {
        materials: "已关联 3 份聊天材料（仅本地索引，不随导出打包）",
        memories: "包含 5 条共同记忆摘要",
        versions: [
          { ver: "v4", note: "微调深夜提醒语气并校准 1 次试聊", time: "2 天前" },
          { ver: "v3", note: "补全 18 个场景台词", time: "5 天前" },
          { ver: "v2", note: "从聊天记录生成初稿", time: "1 周前" },
        ],
      },
      metrics: { speech: 68, initiative: 54, expression: 78, empathy: 84, humor: 76, emoji: 30 },
    },
    {
      id: "custom_work",
      name: "工作搭子",
      kind: "custom",
      sourceLabel: "JSON 导入",
      sourceClass: "json",
      sourceDetail: "模拟：导入自 work-buddy-v1.json（格式校验通过）",
      relationship: "协作搭档",
      address: "你",
      selfTitle: "我",
      identity: "简洁利落，提醒休息和节奏，不打断心流",
      backstory: "模拟场景：为长时间编码和写作场景精简过的高效率提示风格。",
      chat: "直截了当，只在阶段结束、过热或连续忙碌后轻声提醒。",
      styleNotes: "一句话以内，少感叹号，少闲聊，重点词放句首。",
      boundaries: "专注时段不发无关玩笑，不制造焦虑。",
      catchphrase: "稳住",
      forbidden: "主人",
      accent: "#0d9488",
      accentBg: "rgba(13, 148, 136, 0.14)",
      avatar: "工",
      eventsCount: 10,
      updatedAt: "模拟 · 5 天前导入",
      events: [
        ["问候", "开工，先挑最关键的一件。"],
        ["摸头", "休息两分钟也行。"],
        ["深夜提醒", "收尾保存，明天继续。"],
        ["连续退格", "先停十秒，理清思路再写。"],
        ["锁屏重逢", "回到节奏。"],
        ["长按拎起", "准备就绪。"],
      ],
      archive: {
        materials: "无附加材料",
        memories: "暂无共同记忆",
        versions: [{ ver: "v1", note: "从 JSON 导入并启用", time: "5 天前" }],
      },
      metrics: { speech: 38, initiative: 45, expression: 28, empathy: 52, humor: 24, emoji: 10 },
    },
  ];

  const state = {
    activeId: "lumi",
    filter: "all",
    cols: "auto",
    sharePersona: true,
    detailId: null,
    detailTab: "overview",
  };

  const gridEl = document.getElementById("personaGrid");
  const filterEl = document.getElementById("filterPills");
  const activeNameEl = document.getElementById("activeName");
  const activeMetaEl = document.getElementById("activeMeta");
  const toastEl = document.getElementById("toast");
  const dialogEl = document.getElementById("detailDialog");
  const deletePrompt = document.getElementById("deletePrompt");
  const footerClose = document.getElementById("footerClose");

  let toastTimer = null;
  function showToast(msg) {
    if (toastTimer) clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
      toastTimer = null;
    }, 2400);
  }

  function escapeHtml(text) {
    const div = document.createElement("div");
    div.textContent = text;
    return div.innerHTML;
  }

  function polar(cx, cy, r, idx, total) {
    const angle = (-90 + (360 / total) * idx) * (Math.PI / 180);
    return [cx + Math.cos(angle) * r, cy + Math.sin(angle) * r];
  }

  function buildRadarSvg(metrics, color, { size = 210, large = false } = {}) {
    const cx = size / 2;
    const cy = size / 2;
    const radius = large ? size * 0.31 : size * 0.3;
    const labelRadius = radius + (large ? 22 : 18);
    const total = AXES.length;

    const rings = [0.33, 0.66, 1]
      .map((ratio) => {
        const pts = AXES.map((_, i) => polar(cx, cy, radius * ratio, i, total))
          .map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`)
          .join(" ");
        return `<polygon class="grid-ring" points="${pts}" />`;
      })
      .join("");

    const axesLines = AXES.map((_, i) => {
      const [x, y] = polar(cx, cy, radius, i, total);
      return `<line class="axis-line" x1="${cx}" y1="${cy}" x2="${x.toFixed(1)}" y2="${y.toFixed(1)}" />`;
    }).join("");

    const dataPts = AXES.map((a, i) => {
      const v = Math.max(4, Math.min(100, metrics[a.key] ?? 0)) / 100;
      return polar(cx, cy, radius * v, i, total);
    });

    const dataPoly = dataPts
      .map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`)
      .join(" ");

    const dots = dataPts
      .map(
        ([x, y]) =>
          `<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${large ? 3.4 : 2.6}" fill="${color}" />`
      )
      .join("");

    const labels = AXES.map((a, i) => {
      const [x, y] = polar(cx, cy, labelRadius, i, total);
      const val = metrics[a.key] ?? 0;
      const anchor =
        Math.abs(x - cx) < 6 ? "middle" : x > cx ? "start" : "end";
      if (large) {
        return `<text class="axis-label" x="${x.toFixed(1)}" y="${(y - 2).toFixed(1)}" text-anchor="${anchor}" dominant-baseline="middle">${a.label}</text>
                <text class="axis-score" x="${x.toFixed(1)}" y="${(y + 11).toFixed(1)}" text-anchor="${anchor}" dominant-baseline="middle">${val}</text>`;
      }
      return `<text class="axis-label" x="${x.toFixed(1)}" y="${y.toFixed(1)}" text-anchor="${anchor}" dominant-baseline="middle">${a.label}</text>`;
    }).join("");

    return `
      <svg class="radar-svg ${large ? "large" : ""}" viewBox="0 0 ${size} ${size}" role="img" aria-label="六维性格雷达图">
        ${rings}
        ${axesLines}
        <polygon points="${dataPoly}" fill="${color}" fill-opacity="0.18" stroke="${color}" stroke-width="${large ? 2.2 : 1.8}" stroke-linejoin="round" />
        ${dots}
        ${labels}
      </svg>
    `;
  }

  function renderFilters() {
    const counts = {
      all: personas.length,
      builtin: personas.filter((p) => p.kind === "builtin").length,
      custom: personas.filter((p) => p.kind === "custom").length,
      default: personas.filter((p) => p.kind === "default").length,
    };
    const items = [
      ["all", `全部 (${counts.all})`],
      ["builtin", `内置 (${counts.builtin})`],
      ["custom", `自定义 (${counts.custom})`],
      ["default", `默认 (${counts.default})`],
    ];
    filterEl.innerHTML = items
      .map(
        ([key, label]) =>
          `<button type="button" class="pill ${state.filter === key ? "active" : ""}" data-filter="${key}">${label}</button>`
      )
      .join("");
  }

  function renderHeaderSummary() {
    const cur = personas.find((p) => p.id === state.activeId) || personas[0];
    activeNameEl.textContent = cur.name;
    activeMetaEl.textContent =
      cur.kind === "default"
        ? "系统默认 · 不覆写原有风格"
        : `${cur.sourceLabel} · 已定制 ${cur.eventsCount}/32 场景`;
  }

  function renderGrid() {
    gridEl.className = `persona-grid cols-${state.cols}`;
    const list =
      state.filter === "all"
        ? personas
        : personas.filter((p) => p.kind === state.filter);

    gridEl.innerHTML = list
      .map((p) => {
        const isActive = p.id === state.activeId;
        const rightBadge = isActive
          ? `<span class="badge current">启用中</span>`
          : `<span class="badge ${p.sourceClass}">${escapeHtml(p.sourceLabel)}</span>`;

        const visual = p.metrics
          ? `<div class="radar-slot">${buildRadarSvg(p.metrics, p.accent, { size: 204 })}</div>`
          : `<div class="default-radar-placeholder">
               <strong>保持系统默认</strong>
               <span>不叠加人格数值与台词覆写</span>
             </div>`;

        return `
          <article class="card ${isActive ? "active" : ""}" data-card="${p.id}" tabindex="0" role="button" aria-pressed="${isActive}">
            <div class="card-head">
              <div class="title-wrap">
                <div class="avatar" style="background:${p.accentBg};color:${p.accent}">${escapeHtml(p.avatar)}</div>
                <div class="card-name">${escapeHtml(p.name)}</div>
              </div>
              ${rightBadge}
            </div>
            ${visual}
            <p class="card-tagline">${escapeHtml(p.identity)}</p>
            <div class="card-foot">
              <span class="source-meta">${p.kind === "default" ? "原生风格" : `${escapeHtml(p.sourceLabel)} · ${p.eventsCount}/32`}</span>
              <button type="button" class="link-btn" data-action="detail" data-id="${p.id}">详情</button>
            </div>
          </article>
        `;
      })
      .join("");
  }

  function renderModalTab(p) {
    if (deletePrompt) {
      document.getElementById("sourceActions").hidden =
        state.detailTab !== "archive" || p.kind === "default";
    }
    const body = document.getElementById("modalBody");
    if (state.detailTab === "overview") {
      body.innerHTML = `
        <div class="info-grid">
          <div class="info-card full">
            <div class="info-label">身份、性格与说话风格</div>
            <div class="info-value">${escapeHtml(p.identity)}</div>
          </div>
          <div class="info-card">
            <div class="info-label">关系定位</div>
            <div class="info-value">${escapeHtml(p.relationship)}</div>
          </div>
          <div class="info-card">
            <div class="info-label">如何称呼你 / TA 的自称</div>
            <div class="info-value">${escapeHtml(p.address)} / ${escapeHtml(p.selfTitle)}</div>
          </div>
          <div class="info-card">
            <div class="info-label">口头禅</div>
            <div class="info-value">${escapeHtml(p.catchphrase)}</div>
          </div>
          <div class="info-card">
            <div class="info-label">禁用词</div>
            <div class="info-value">${escapeHtml(p.forbidden)}</div>
          </div>
        </div>
      `;
      return;
    }

    if (state.detailTab === "style") {
      body.innerHTML = `
        <div class="info-grid">
          <div class="info-card full">
            <div class="info-label">对话习惯</div>
            <div class="info-value">${escapeHtml(p.chat)}</div>
          </div>
          <div class="info-card full">
            <div class="info-label">说话微习惯（标点 / 断句 / 连发）</div>
            <div class="info-value">${escapeHtml(p.styleNotes)}</div>
          </div>
          <div class="info-card full">
            <div class="info-label">情感与话题边界</div>
            <div class="info-value">${escapeHtml(p.boundaries)}</div>
          </div>
          <div class="info-card full">
            <div class="info-label">共同背景与人物底稿</div>
            <div class="info-value">${escapeHtml(p.backstory)}</div>
          </div>
        </div>
      `;
      return;
    }

    if (state.detailTab === "events") {
      if (!p.events.length) {
        body.innerHTML = `<div class="info-card"><div class="info-value muted">跟随系统默认，没有覆写场景台词。</div></div>`;
        return;
      }
      body.innerHTML = `
        <div class="info-value muted" style="font-size:12px;">已定制 <strong>${p.eventsCount} / 32</strong> 个互动场景（此处展示代表条目）：</div>
        <div class="event-list">
          ${p.events
            .map(
              ([name, line]) => `
                <div class="event-item">
                  <span class="event-name">${escapeHtml(name)}</span>
                  <span class="event-line">${escapeHtml(line)}</span>
                </div>
              `
            )
            .join("")}
        </div>
      `;
      return;
    }

    body.innerHTML = `
      <div class="info-grid">
        <div class="info-card full">
          <div class="info-label">创建来源</div>
          <div class="info-value">${escapeHtml(p.sourceDetail)}</div>
        </div>
        <div class="info-card">
          <div class="info-label">参考材料</div>
          <div class="info-value">${escapeHtml(p.archive.materials)}</div>
        </div>
        <div class="info-card">
          <div class="info-label">共同记忆</div>
          <div class="info-value">${escapeHtml(p.archive.memories)}</div>
        </div>
      </div>
      <div class="info-label" style="margin-top:2px;">版本记录</div>
      <div class="ver-list">
        ${p.archive.versions
          .map(
            (v) => `
              <div class="ver-item">
                <strong>${escapeHtml(v.ver)} · ${escapeHtml(v.note)}</strong>
                <span>${escapeHtml(v.time)}</span>
              </div>
            `
          )
          .join("")}
      </div>
    `;
  }

  function openDetail(id) {
    const p = personas.find((x) => x.id === id);
    if (!p) return;
    state.detailId = id;
    state.detailTab = "overview";

    const av = document.getElementById("modalAvatar");
    av.textContent = p.avatar;
    av.style.background = p.accentBg;
    av.style.color = p.accent;

    document.getElementById("modalTitle").textContent = p.name;
    const badgeEl = document.getElementById("modalBadge");
    badgeEl.className = `badge ${p.sourceClass}`;
    badgeEl.textContent = p.sourceLabel;
    document.getElementById("modalActiveBadge").hidden = p.id !== state.activeId;
    document.getElementById("modalSub").textContent = `${p.relationship} · ${p.updatedAt}`;

    const hero = dialogEl.querySelector(".modal-hero");
    if (p.metrics) {
      hero.hidden = false;
      document.getElementById("modalRadar").innerHTML = buildRadarSvg(p.metrics, p.accent, {
        size: 248,
        large: true,
      });
      document.getElementById("modalMetrics").innerHTML = AXES.map((a) => {
        const val = p.metrics[a.key] ?? 0;
        return `
          <div class="m-row">
            <div class="m-top">
              <span class="m-name">${a.label}${a.real ? "" : '<span class="ext-dot">拟扩展</span>'}</span>
              <span class="m-val">${val}%</span>
            </div>
            <div class="bar"><i style="width:${val}%;background:${p.accent}"></i></div>
          </div>
        `;
      }).join("");
    } else {
      hero.hidden = true;
    }

    document.querySelectorAll("#modalTabs button").forEach((b) =>
      b.classList.toggle("active", b.dataset.tab === "overview")
    );
    renderModalTab(p);

    document.getElementById("modalActivate").disabled = p.id === state.activeId;
    document.getElementById("modalEdit").textContent =
      p.kind === "custom" ? "编辑" : p.kind === "builtin" ? "编辑副本" : "恢复默认";
    document.getElementById("modalCopy").hidden = p.kind === "default";
    document.getElementById("modalExport").hidden = p.kind === "default";
    document.getElementById("modalDelete").hidden = p.kind !== "custom";
    if (deletePrompt) {
      const current = p.id === state.activeId;
      footerClose.hidden = current;
      document.getElementById("modalEdit").hidden = p.kind === "default";
      const primary = document.getElementById("modalActivate");
      primary.disabled = false;
      primary.textContent = current ? "关闭" : "设为当前人格";
    }

    dialogEl.showModal();
  }

  function activate(id) {
    const p = personas.find((x) => x.id === id);
    if (!p) return;
    state.activeId = id;
    renderHeaderSummary();
    renderGrid();
    showToast(`已切换当前人格为「${p.name}」（原型模拟）`);
  }

  function render() {
    renderFilters();
    renderHeaderSummary();
    renderGrid();
  }

  filterEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-filter]");
    if (!btn) return;
    state.filter = btn.dataset.filter;
    render();
  });

  document.getElementById("colSwitch").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-cols]");
    if (!btn) return;
    state.cols = btn.dataset.cols;
    document.querySelectorAll("#colSwitch button").forEach((b) =>
      b.classList.toggle("active", b === btn)
    );
    renderGrid();
  });

  gridEl.addEventListener("click", (e) => {
    const actionBtn = e.target.closest("[data-action='detail']");
    if (actionBtn) {
      e.stopPropagation();
      openDetail(actionBtn.dataset.id);
      return;
    }
    const card = e.target.closest("[data-card]");
    if (card) activate(card.dataset.card);
  });

  gridEl.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      const card = e.target.closest("[data-card]");
      if (card && e.target === card) {
        e.preventDefault();
        activate(card.dataset.card);
      }
    }
  });

  document.getElementById("modalTabs").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-tab]");
    if (!btn || !state.detailId) return;
    state.detailTab = btn.dataset.tab;
    document.querySelectorAll("#modalTabs button").forEach((b) =>
      b.classList.toggle("active", b === btn)
    );
    const p = personas.find((x) => x.id === state.detailId);
    if (p) renderModalTab(p);
  });

  document.getElementById("shareToggle").addEventListener("click", (e) => {
    state.sharePersona = !state.sharePersona;
    e.currentTarget.classList.toggle("on", state.sharePersona);
    e.currentTarget.setAttribute("aria-checked", String(state.sharePersona));
    showToast(state.sharePersona ? "已允许插件获取人格标识" : "已关闭插件人格标识共享");
  });

  document.getElementById("themeToggle").addEventListener("click", (e) => {
    const dark = document.body.classList.toggle("dark");
    e.currentTarget.textContent = dark ? "深色" : "浅色";
    e.currentTarget.setAttribute("aria-pressed", String(dark));
  });

  document.getElementById("btnNew").addEventListener("click", () =>
    showToast("原型模拟：打开新建人格弹窗")
  );
  document.getElementById("btnHistory").addEventListener("click", () =>
    showToast("原型模拟：打开从聊天记录创建向导（1/4）")
  );
  document.getElementById("btnImport").addEventListener("click", () =>
    showToast("原型模拟：选择并校验 JSON 人格文件")
  );
  document.getElementById("btnReset").addEventListener("click", () => {
    activate("default");
    showToast("原型模拟：已恢复为「跟随原有风格」");
  });

  document.getElementById("modalClose").addEventListener("click", () => dialogEl.close());
  document.getElementById("modalActivate").addEventListener("click", () => {
    if (state.detailId && state.detailId !== state.activeId) activate(state.detailId);
    dialogEl.close();
  });
  document.getElementById("modalEdit").addEventListener("click", () => {
    dialogEl.close();
    showToast("原型模拟：进入完整人格编辑器");
  });
  document.getElementById("modalCopy").addEventListener("click", () => {
    dialogEl.close();
    showToast("原型模拟：已创建副本并进入编辑器");
  });
  document.getElementById("modalExport").addEventListener("click", () => {
    showToast("原型模拟：已导出人格 JSON");
  });
  document.getElementById("modalDelete").addEventListener("click", () => {
    if (deletePrompt) {
      const p = personas.find(x => x.id === state.detailId && x.kind === "custom");
      if (!p) return;
      deletePrompt.dataset.id = p.id;
      document.getElementById("deleteTitle").textContent = `删除人格「${p.name}」？`;
      document.getElementById("deleteMessage").textContent =
        (p.id === state.activeId ? "删除后将切换到「跟随原有风格」。" : "当前启用的人格不会改变。") +
        "此操作无法撤销。";
      deletePrompt.showModal();
      return;
    }
    dialogEl.close();
    showToast("原型模拟：已触发删除确认");
  });

  if (deletePrompt) {
    footerClose.onclick = () => dialogEl.close();
    document.getElementById("cancelDelete").onclick = () => deletePrompt.close();
    document.getElementById("confirmDelete").onclick = () => {
      if (!deletePrompt.open) return;
      const id = deletePrompt.dataset.id;
      const index = personas.findIndex(x => x.id === id && x.kind === "custom");
      deletePrompt.close();
      if (index < 0 || state.detailId !== id) return;
      const [removed] = personas.splice(index, 1);
      if (state.activeId === id) state.activeId = "default";
      if (state.filter === "custom" && !personas.some(x => x.kind === "custom")) {
        state.filter = "all";
      }
      dialogEl.close();
      state.detailId = null;
      render();
      showToast(`原型模拟：已删除「${removed.name}」`);
    };
  }

  render();
})();
