(() => {
  const AXES = [
    { key: "speech", label: "话量" },
    { key: "initiative", label: "主动" },
    { key: "expression", label: "表现力" },
    { key: "empathy", label: "共情" },
    { key: "humor", label: "幽默" },
    { key: "emoji", label: "Emoji" },
  ];

  const MODELS = {
    "deepseek-chat": { label: "deepseek-chat", mode: "ok" },
    "gpt-4o-mini": { label: "gpt-4o-mini", mode: "rate_limit" },
    "local-7b": { label: "qwen-7b", mode: "json_error" },
  };

  const personas = [
    {
      id: "default",
      name: "跟随原有风格",
      kind: "default",
      sourceLabel: "系统默认",
      sourceClass: "default",
      identity: "保留 Lumi 原生互动节奏、默认语气和场景台词。",
      accent: "#16a34a",
      accentBg: "rgba(22, 163, 74, 0.13)",
      avatar: "默",
      eventsCount: 0,
      metrics: null,
    },
    {
      id: "lumi",
      name: "微光",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      identity: "自然亲切，有分寸",
      accent: "#4d90fe",
      accentBg: "rgba(77, 144, 254, 0.14)",
      avatar: "微",
      eventsCount: 6,
      metrics: { speech: 70, initiative: 65, expression: 60, empathy: 74, humor: 48, emoji: 25 },
    },
    {
      id: "midnight",
      name: "小夜",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      identity: "嘴硬心软，含蓄地关心，偶尔吐槽",
      accent: "#6366f1",
      accentBg: "rgba(99, 102, 241, 0.14)",
      avatar: "夜",
      eventsCount: 6,
      metrics: { speech: 48, initiative: 40, expression: 40, empathy: 62, humor: 70, emoji: 5 },
    },
    {
      id: "pudding",
      name: "布丁",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      identity: "温柔耐心，轻声鼓励",
      accent: "#d97706",
      accentBg: "rgba(245, 158, 11, 0.16)",
      avatar: "布",
      eventsCount: 6,
      metrics: { speech: 80, initiative: 75, expression: 72, empathy: 92, humor: 42, emoji: 35 },
    },
    {
      id: "zero",
      name: "阿零",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      identity: "极简克制，直陈事实",
      accent: "#64748b",
      accentBg: "rgba(100, 116, 139, 0.16)",
      avatar: "零",
      eventsCount: 6,
      metrics: { speech: 25, initiative: 20, expression: 10, empathy: 34, humor: 15, emoji: 0 },
    },
    {
      id: "bean",
      name: "豆包",
      kind: "builtin",
      sourceLabel: "内置预设",
      sourceClass: "builtin",
      identity: "活泼幽默，擅长轻松的电脑梗",
      accent: "#db2777",
      accentBg: "rgba(236, 72, 153, 0.14)",
      avatar: "豆",
      eventsCount: 6,
      metrics: { speech: 95, initiative: 90, expression: 95, empathy: 68, humor: 94, emoji: 45 },
    },
    {
      id: "custom_rain",
      name: "小雨",
      kind: "custom",
      sourceLabel: "聊天记录提取",
      sourceClass: "chat",
      identity: "平时爱接梗，安慰人时很认真",
      accent: "#7c3aed",
      accentBg: "rgba(124, 58, 237, 0.14)",
      avatar: "雨",
      eventsCount: 18,
      metrics: { speech: 68, initiative: 54, expression: 78, empathy: 84, humor: 76, emoji: 30 },
    },
    {
      id: "custom_work",
      name: "工作搭子",
      kind: "custom",
      sourceLabel: "JSON 导入",
      sourceClass: "json",
      identity: "简洁利落，提醒休息和节奏，不打断心流",
      accent: "#0d9488",
      accentBg: "rgba(13, 148, 136, 0.14)",
      avatar: "工",
      eventsCount: 10,
      metrics: { speech: 38, initiative: 45, expression: 28, empathy: 52, humor: 24, emoji: 10 },
    },
  ];

  const incompleteTasks = [
    {
      id: "task_linchuan",
      name: "林川",
      avatar: "林",
      accent: "#d97706",
      accentBg: "rgba(217, 119, 6, 0.14)",
      phase: "analysis",
      lastModel: "local-7b",
      updatedAt: "今天 19:22",
      shortReason: "JSON 格式校验失败",
      failedError: "第 5 批返回 JSON 格式校验失败。前 4 批结果已缓存，续传不重复计费。",
      scenesDone: 0,
      scenesTotal: 32,
      steps: [
        { id: "b1", label: "第 1 批提取", kind: "extract", status: "done" },
        { id: "b2", label: "第 2 批提取", kind: "extract", status: "done" },
        { id: "b3", label: "第 3 批提取", kind: "extract", status: "done" },
        { id: "b4", label: "第 4 批提取", kind: "extract", status: "done" },
        { id: "b5", label: "第 5 批提取", kind: "extract", status: "failed", splitDepth: 0 },
        { id: "b6", label: "第 6 批提取", kind: "extract", status: "pending" },
        { id: "merge", label: "合并证据", kind: "merge", status: "pending" },
        { id: "synth", label: "综合人格", kind: "synth", status: "pending" },
        { id: "blind", label: "盲测校准", kind: "blind", status: "pending" },
      ],
    },
    {
      id: "task_azhe",
      name: "阿哲",
      avatar: "哲",
      accent: "#ea580c",
      accentBg: "rgba(234, 88, 12, 0.14)",
      phase: "analysis",
      lastModel: "gpt-4o-mini",
      updatedAt: "今天 18:45",
      shortReason: "429 限流超时",
      failedError: "盲测校准遭遇 429 限流（已自动重试 2 次）。可换渠道继续，或跳过盲测直接生成。",
      scenesDone: 0,
      scenesTotal: 32,
      steps: [
        { id: "b1", label: "第 1 批提取", kind: "extract", status: "done" },
        { id: "b2", label: "第 2 批提取", kind: "extract", status: "done" },
        { id: "b3", label: "第 3 批提取", kind: "extract", status: "done" },
        { id: "b4", label: "第 4 批提取", kind: "extract", status: "done" },
        { id: "merge", label: "合并证据", kind: "merge", status: "done" },
        { id: "synth", label: "综合人格", kind: "synth", status: "done" },
        { id: "blind", label: "盲测校准", kind: "blind", status: "failed" },
      ],
    },
    {
      id: "task_qingzi",
      name: "晴子",
      avatar: "晴",
      accent: "#c026d3",
      accentBg: "rgba(192, 38, 211, 0.14)",
      phase: "scenes",
      lastModel: "deepseek-chat",
      updatedAt: "昨天 23:10",
      shortReason: "第 3 批生成超时",
      failedError: "第 3 批场景台词生成超时。前 16 个场景已保留，可继续补齐或直接保存。",
      scenesDone: 16,
      scenesTotal: 32,
      steps: [
        { id: "analysis_ok", label: "人格分析", kind: "analysis", status: "done" },
        { id: "s1", label: "台词第 1 批", kind: "scenes", status: "done" },
        { id: "s2", label: "台词第 2 批", kind: "scenes", status: "done" },
        { id: "s3", label: "台词第 3 批", kind: "scenes", status: "failed" },
        { id: "s4", label: "台词第 4 批", kind: "scenes", status: "pending" },
      ],
    },
  ];

  const state = {
    activeId: "custom_rain",
    filter: "all",
    currentModel: "deepseek-chat",
    confirmDeleteTaskId: null,
    activeTaskId: null,
    running: false,
    runAbort: null,
  };

  const gridEl = document.getElementById("personaGrid");
  const filterEl = document.getElementById("filterPills");
  const activeNameEl = document.getElementById("activeName");
  const activeMetaEl = document.getElementById("activeMeta");
  const toastEl = document.getElementById("toast");
  const modelSelect = document.getElementById("modelSelect");
  const resumeDialog = document.getElementById("resumeDialog");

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
    div.textContent = String(text ?? "");
    return div.innerHTML;
  }

  function polar(cx, cy, r, idx, total) {
    const angle = (-90 + (360 / total) * idx) * (Math.PI / 180);
    return [cx + Math.cos(angle) * r, cy + Math.sin(angle) * r];
  }

  function buildRadarSvg(metrics, color) {
    const size = 210;
    const cx = 105;
    const cy = 105;
    const radius = 63;
    const labelRadius = 81;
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
    const dataPoly = AXES.map((a, i) => {
      const v = Math.max(4, Math.min(100, metrics[a.key] ?? 0)) / 100;
      const [x, y] = polar(cx, cy, radius * v, i, total);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    }).join(" ");
    const labels = AXES.map((a, i) => {
      const [x, y] = polar(cx, cy, labelRadius, i, total);
      const anchor = Math.abs(x - cx) < 6 ? "middle" : x > cx ? "start" : "end";
      return `<text class="axis-label" x="${x.toFixed(1)}" y="${y.toFixed(1)}" text-anchor="${anchor}" dominant-baseline="middle">${a.label}</text>`;
    }).join("");
    return `
      <svg class="radar-svg" viewBox="0 0 ${size} ${size}" role="img" aria-label="六维性格雷达图">
        ${rings}${axesLines}
        <polygon points="${dataPoly}" fill="${color}" fill-opacity="0.18" stroke="${color}" stroke-width="1.8" stroke-linejoin="round" />
        ${labels}
      </svg>`;
  }

  function taskProgress(task) {
    const done = task.steps.filter((s) => s.status === "done" || s.status === "skipped").length;
    const cached = task.steps.filter((s) => s.status === "done").length;
    const total = task.steps.length;
    const failedStep = task.steps.find((s) => s.status === "failed");
    const pct = total ? Math.round((done / total) * 100) : 0;
    return { done, cached, total, pct, failedStep };
  }

  function renderActiveSummary() {
    const active = personas.find((p) => p.id === state.activeId) || personas[0];
    activeNameEl.textContent = active.name;
    activeMetaEl.textContent =
      active.kind === "default"
        ? "系统默认 · 不覆写原有风格"
        : `${active.sourceLabel} · 已定制 ${active.eventsCount}/32 场景`;
  }

  function renderFilters() {
    const defs = [
      { key: "all", label: "全部" },
      { key: "builtin", label: "内置" },
      { key: "custom", label: "自定义" },
      { key: "default", label: "默认" },
      { key: "incomplete", label: "未完成", count: incompleteTasks.length },
    ];
    filterEl.innerHTML = defs
      .map((f) => {
        const badge =
          f.key === "incomplete" && f.count > 0
            ? `<span class="pill-count">${f.count}</span>`
            : "";
        return `<button type="button" class="filter-pill ${state.filter === f.key ? "active" : ""}" data-filter="${f.key}">${f.label}${badge}</button>`;
      })
      .join("");
  }

  function renderIncompleteCard(task) {
    const { done, total, pct, failedStep } = taskProgress(task);
    const whereText =
      task.phase === "ready"
        ? "已就绪 · 待保存"
        : task.phase === "scenes"
          ? `卡在台词 ${task.scenesDone} / ${task.scenesTotal}`
          : failedStep
            ? `卡在 ${failedStep.label}`
            : `已暂停 · ${done}/${total} 步`;
    const summaryText =
      task.phase === "scenes"
        ? `已生成 ${task.scenesDone}/32 场景 · 点击继续`
        : `已完成 ${done}/${total} 步 · 点击继续`;
    const confirming = state.confirmDeleteTaskId === task.id;
    return `
      <article class="card incomplete-card" tabindex="0" data-task-id="${task.id}">
        <div class="card-head">
          <div class="card-id">
            <div class="avatar" style="background:${task.accentBg};color:${task.accent}">${escapeHtml(task.avatar)}</div>
            <div class="card-name">${escapeHtml(task.name)}</div>
          </div>
          <span class="badge incomplete">未完成</span>
        </div>
        <div class="incomplete-panel">
          <div class="incomplete-where">${escapeHtml(whereText)}</div>
          <div class="mini-progress-track">
            <div class="mini-progress-fill" style="width:${pct}%"></div>
          </div>
          <div class="incomplete-reason">${escapeHtml(task.shortReason || "已暂存")}</div>
        </div>
        <div class="card-desc">${escapeHtml(summaryText)}</div>
        <div class="card-foot">
          ${
            confirming
              ? `<div class="card-confirm-bar">
                  <span>删除进度？</span>
                  <div class="card-foot-actions">
                    <button type="button" class="card-link danger" data-task-del-yes="${task.id}">确认</button>
                    <button type="button" class="card-link" data-task-del-no="${task.id}">取消</button>
                  </div>
                </div>`
              : `<span class="card-meta">${escapeHtml(task.updatedAt)}</span>
                 <button type="button" class="card-link danger" data-task-del="${task.id}">删除</button>`
          }
        </div>
      </article>
    `;
  }

  function renderPersonaCard(p) {
    const isActive = p.id === state.activeId;
    const center =
      p.kind === "default"
        ? `<div class="default-radar-placeholder">
             <strong>保持系统默认</strong>
             <span>不叠加人格数值与台词覆写</span>
           </div>`
        : `<div class="radar-slot">${buildRadarSvg(p.metrics, p.accent)}</div>`;
    const meta = p.kind === "default" ? "原生风格" : `${p.sourceLabel} · ${p.eventsCount}/32`;
    return `
      <article class="card ${isActive ? "active" : ""}" tabindex="0" data-persona-id="${p.id}">
        <div class="card-head">
          <div class="card-id">
            <div class="avatar" style="background:${p.accentBg};color:${p.accent}">${escapeHtml(p.avatar)}</div>
            <div class="card-name">${escapeHtml(p.name)}</div>
          </div>
          <span class="badge ${isActive ? "current" : p.sourceClass}">${isActive ? "启用中" : escapeHtml(p.sourceLabel)}</span>
        </div>
        ${center}
        <div class="card-desc">${escapeHtml(p.identity)}</div>
        <div class="card-foot">
          <span class="card-meta">${escapeHtml(meta)}</span>
          <span class="card-link">详情</span>
        </div>
      </article>
    `;
  }

  function renderGrid() {
    const customList = personas.filter((p) => p.kind === "custom");
    const builtinList = personas.filter((p) => p.kind === "builtin");
    const defaultList = personas.filter((p) => p.kind === "default");

    let html = "";
    if (state.filter === "incomplete") {
      html = incompleteTasks.length
        ? incompleteTasks.map(renderIncompleteCard).join("")
        : `<div class="empty-state">暂无未完成的导入进度</div>`;
    } else if (state.filter === "custom") {
      html = customList.map(renderPersonaCard).join("");
    } else if (state.filter === "builtin") {
      html = builtinList.map(renderPersonaCard).join("");
    } else if (state.filter === "default") {
      html = defaultList.map(renderPersonaCard).join("");
    } else {
      html = [
        ...incompleteTasks.map(renderIncompleteCard),
        ...customList.map(renderPersonaCard),
        ...builtinList.map(renderPersonaCard),
        ...defaultList.map(renderPersonaCard),
      ].join("");
    }
    gridEl.innerHTML = html;
  }

  function getActiveTask() {
    return incompleteTasks.find((t) => t.id === state.activeTaskId) || null;
  }

  function renderResumeModal() {
    const task = getActiveTask();
    if (!task) return;
    const { done, cached, total, pct, failedStep } = taskProgress(task);
    const switched = task.lastModel !== state.currentModel;

    const av = document.getElementById("resumeAvatar");
    av.textContent = task.avatar;
    av.style.background = task.accentBg;
    av.style.color = task.accent;

    document.getElementById("resumeTitle").textContent = `${task.name} · 继续导入`;
    const badge = document.getElementById("resumeStageBadge");
    badge.textContent = task.phase === "ready" ? "已就绪" : "未完成";
    badge.className = `badge ${task.phase === "ready" ? "default" : "incomplete"}`;

    document.getElementById("resumeSub").textContent = switched
      ? `已切换为 ${MODELS[state.currentModel].label}，前序 ${cached} 步缓存继续复用`
      : `已缓存 ${cached} 步，续传不重复计费`;

    document.getElementById("progressSummary").textContent =
      task.phase === "scenes"
        ? `场景台词 · ${task.scenesDone} / ${task.scenesTotal}`
        : task.phase === "ready"
          ? "全部步骤已完成"
          : `深度分析 · ${done} / ${total} 步`;
    document.getElementById("progressPct").textContent = `${pct}%`;
    document.getElementById("progressFill").style.width = `${pct}%`;

    const runningBox = document.getElementById("runningBox");
    const errorBox = document.getElementById("errorBox");
    const readyBox = document.getElementById("readyBox");
    const primaryBtn = document.getElementById("btnPrimaryAction");

    runningBox.hidden = !state.running;
    errorBox.hidden = state.running || task.phase === "ready" || !failedStep;
    readyBox.hidden = state.running || task.phase !== "ready";

    if (!state.running && failedStep) {
      document.getElementById("errorMessage").textContent = task.failedError;
      const actionsEl = document.getElementById("recoveryActions");
      const btns = [];
      if (failedStep.kind === "extract") {
        if ((failedStep.splitDepth || 0) < 2) {
          btns.push(`<button type="button" class="btn sm" data-recover="split">拆分本批重试</button>`);
        }
        btns.push(`<button type="button" class="btn sm" data-recover="skip-batch">跳过本批继续</button>`);
      } else if (failedStep.kind === "blind") {
        btns.push(`<button type="button" class="btn sm" data-recover="skip-blind">跳过盲测直接生成</button>`);
      } else if (failedStep.kind === "scenes") {
        btns.push(`<button type="button" class="btn sm" data-recover="save-partial">先保存已有 ${task.scenesDone} 个场景</button>`);
      }
      actionsEl.innerHTML = btns.join("");
    }

    if (task.phase === "ready") {
      document.getElementById("readyTitle").textContent = `「${task.name}」已就绪`;
      document.getElementById("readyDesc").textContent =
        `已生成 ${task.scenesDone} / ${task.scenesTotal} 个场景台词，保存后自动清理缓存。`;
    }

    primaryBtn.disabled = state.running;
    primaryBtn.textContent =
      task.phase === "ready"
        ? "保存并启用"
        : task.phase === "scenes"
          ? "继续生成台词"
          : "继续导入";
  }

  function sleep(ms, signal) {
    return new Promise((resolve, reject) => {
      const id = setTimeout(resolve, ms);
      signal?.addEventListener("abort", () => {
        clearTimeout(id);
        reject(new Error("ABORTED"));
      });
    });
  }

  async function runResumeFlow() {
    const task = getActiveTask();
    if (!task || state.running) return;
    if (task.phase === "ready") {
      finalizeTask(task, task.scenesDone);
      return;
    }

    const controller = new AbortController();
    state.running = true;
    state.runAbort = controller;
    document.getElementById("discardConfirm").hidden = true;
    renderResumeModal();

    const modelId = state.currentModel;
    const modelInfo = MODELS[modelId];
    task.lastModel = modelId;

    const runTitle = document.getElementById("runningTitle");
    const runDesc = document.getElementById("runningDesc");

    try {
      while (true) {
        const target = task.steps.find((s) => s.status === "failed" || s.status === "pending");
        if (!target) {
          task.phase = "ready";
          task.shortReason = "已就绪";
          task.failedError = "";
          break;
        }

        target.status = "active";
        runTitle.textContent = `正在执行：${target.label}`;
        runDesc.textContent = `当前渠道 ${modelInfo.label}`;
        renderResumeModal();

        if (modelInfo.mode === "rate_limit") {
          for (let attempt = 1; attempt <= 2; attempt++) {
            await sleep(500, controller.signal);
            runTitle.textContent = `${target.label} · 429 限流，自动重试 (${attempt}/2)…`;
            runDesc.textContent = "已缓存步骤不会丢失，可随时停止";
            await sleep(700, controller.signal);
          }
          target.status = "failed";
          task.shortReason = "429 限流超时";
          task.failedError = `${target.label} 遭遇 429 限流（已自动重试 2 次）。可暂存后切换渠道继续。`;
          break;
        }

        if (modelInfo.mode === "json_error" && (target.kind === "extract" || target.kind === "blind")) {
          await sleep(550, controller.signal);
          target.status = "failed";
          task.shortReason = "JSON 格式校验失败";
          task.failedError = `${target.label} 返回 JSON 格式校验失败。可拆分本批、跳过，或切换渠道继续。`;
          break;
        }

        await sleep(450, controller.signal);
        target.status = "done";
        if (target.kind === "scenes") {
          task.scenesDone = Math.min(task.scenesTotal, task.scenesDone + 8);
        }

        if (task.phase === "analysis" && task.steps.every((s) => s.status === "done" || s.status === "skipped")) {
          task.phase = "scenes";
          task.steps = [
            { id: "analysis_ok", label: "人格分析", kind: "analysis", status: "done" },
            { id: "s1", label: "台词第 1 批", kind: "scenes", status: "pending" },
            { id: "s2", label: "台词第 2 批", kind: "scenes", status: "pending" },
            { id: "s3", label: "台词第 3 批", kind: "scenes", status: "pending" },
            { id: "s4", label: "台词第 4 批", kind: "scenes", status: "pending" },
          ];
        }
        renderResumeModal();
      }
    } catch (err) {
      if (err && err.message === "ABORTED") {
        const activeStep = task.steps.find((s) => s.status === "active");
        if (activeStep) activeStep.status = "failed";
        task.shortReason = "已手动暂停";
        task.failedError = "已停止后续请求，已完成进度已保留。";
      }
    } finally {
      state.running = false;
      state.runAbort = null;
      renderFilters();
      renderGrid();
      renderResumeModal();
    }
  }

  function finalizeTask(task, eventsCount) {
    const newId = `custom_${Date.now()}`;
    personas.push({
      id: newId,
      name: task.name,
      kind: "custom",
      sourceLabel: "聊天记录提取",
      sourceClass: "chat",
      identity: "由聊天记录导入生成",
      accent: task.accent,
      accentBg: task.accentBg,
      avatar: task.avatar,
      eventsCount,
      metrics: { speech: 66, initiative: 58, expression: 74, empathy: 80, humor: 62, emoji: 28 },
    });
    const idx = incompleteTasks.findIndex((t) => t.id === task.id);
    if (idx >= 0) incompleteTasks.splice(idx, 1);
    state.activeId = newId;
    state.activeTaskId = null;
    if (state.filter === "incomplete" && incompleteTasks.length === 0) state.filter = "all";
    resumeDialog.close();
    renderActiveSummary();
    renderFilters();
    renderGrid();
    showToast(`已保存并启用「${task.name}」`);
  }

  function openResumeTask(taskId) {
    state.activeTaskId = taskId;
    document.getElementById("discardConfirm").hidden = true;
    renderResumeModal();
    resumeDialog.showModal();
  }

  function stashAndClose() {
    if (state.running && state.runAbort) state.runAbort.abort();
    resumeDialog.close();
    renderFilters();
    renderGrid();
    showToast("进度已暂存至「未完成」");
  }

  filterEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-filter]");
    if (!btn) return;
    state.filter = btn.dataset.filter;
    state.confirmDeleteTaskId = null;
    renderFilters();
    renderGrid();
  });

  gridEl.addEventListener("click", (e) => {
    const delBtn = e.target.closest("[data-task-del]");
    if (delBtn) {
      e.stopPropagation();
      state.confirmDeleteTaskId = delBtn.dataset.taskDel;
      renderGrid();
      return;
    }
    const delNo = e.target.closest("[data-task-del-no]");
    if (delNo) {
      e.stopPropagation();
      state.confirmDeleteTaskId = null;
      renderGrid();
      return;
    }
    const delYes = e.target.closest("[data-task-del-yes]");
    if (delYes) {
      e.stopPropagation();
      const idx = incompleteTasks.findIndex((t) => t.id === delYes.dataset.taskDelYes);
      if (idx >= 0) {
        const [removed] = incompleteTasks.splice(idx, 1);
        showToast(`已删除「${removed.name}」的暂存进度`);
      }
      state.confirmDeleteTaskId = null;
      renderFilters();
      renderGrid();
      return;
    }
    const taskCard = e.target.closest("[data-task-id]");
    if (taskCard) {
      openResumeTask(taskCard.dataset.taskId);
      return;
    }
    const personaCard = e.target.closest("[data-persona-id]");
    if (personaCard) {
      state.activeId = personaCard.dataset.personaId;
      renderActiveSummary();
      renderGrid();
      const p = personas.find((x) => x.id === state.activeId);
      showToast(`已切换为「${p.name}」`);
    }
  });

  document.getElementById("recoveryActions").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-recover]");
    if (!btn || state.running) return;
    const task = getActiveTask();
    if (!task) return;
    const action = btn.dataset.recover;
    const failedIdx = task.steps.findIndex((s) => s.status === "failed");
    if (action === "split" && failedIdx >= 0) {
      const target = task.steps[failedIdx];
      const depth = (target.splitDepth || 0) + 1;
      const base = target.label.replace(/-[ab]$/, "");
      task.steps.splice(
        failedIdx,
        1,
        { id: `${target.id}a`, label: `${base}-a`, kind: "extract", status: "pending", splitDepth: depth },
        { id: `${target.id}b`, label: `${base}-b`, kind: "extract", status: "pending", splitDepth: depth }
      );
      task.failedError = "";
      renderResumeModal();
      runResumeFlow();
    } else if (action === "skip-batch" && failedIdx >= 0) {
      task.steps[failedIdx].status = "skipped";
      task.failedError = "";
      renderResumeModal();
      runResumeFlow();
    } else if (action === "skip-blind" && failedIdx >= 0) {
      task.phase = "scenes";
      task.failedError = "";
      task.shortReason = "待生成场景台词";
      task.steps = [
        { id: "analysis_ok", label: "人格分析", kind: "analysis", status: "done" },
        { id: "s1", label: "台词第 1 批", kind: "scenes", status: "pending" },
        { id: "s2", label: "台词第 2 批", kind: "scenes", status: "pending" },
        { id: "s3", label: "台词第 3 批", kind: "scenes", status: "pending" },
        { id: "s4", label: "台词第 4 批", kind: "scenes", status: "pending" },
      ];
      renderFilters();
      renderGrid();
      renderResumeModal();
      runResumeFlow();
    } else if (action === "save-partial") {
      finalizeTask(task, task.scenesDone);
    }
  });

  document.getElementById("btnPrimaryAction").addEventListener("click", runResumeFlow);
  document.getElementById("btnStopRun").addEventListener("click", () => state.runAbort?.abort());
  document.getElementById("btnStashClose").addEventListener("click", stashAndClose);
  document.getElementById("resumeCloseX").addEventListener("click", stashAndClose);

  document.getElementById("btnDiscardDraft").addEventListener("click", () => {
    document.getElementById("discardConfirm").hidden = false;
  });
  document.getElementById("btnDiscardNo").addEventListener("click", () => {
    document.getElementById("discardConfirm").hidden = true;
  });
  document.getElementById("btnDiscardYes").addEventListener("click", () => {
    const task = getActiveTask();
    if (task) {
      const idx = incompleteTasks.findIndex((t) => t.id === task.id);
      if (idx >= 0) incompleteTasks.splice(idx, 1);
      showToast(`已放弃「${task.name}」`);
    }
    state.activeTaskId = null;
    resumeDialog.close();
    renderFilters();
    renderGrid();
  });

  let simCount = 1;
  document.getElementById("btnHistory").addEventListener("click", () => {
    const id = `task_new_${Date.now()}`;
    const name = `新对象 ${simCount++}`;
    incompleteTasks.unshift({
      id,
      name,
      avatar: "新",
      accent: "#2563eb",
      accentBg: "rgba(37, 99, 235, 0.14)",
      phase: "analysis",
      lastModel: state.currentModel,
      updatedAt: "刚刚",
      shortReason: "第 3 批请求超时",
      failedError: "第 3 批请求超时。前 2 批结果已缓存，可随时继续或换渠道重试。",
      scenesDone: 0,
      scenesTotal: 32,
      steps: [
        { id: "b1", label: "第 1 批提取", kind: "extract", status: "done" },
        { id: "b2", label: "第 2 批提取", kind: "extract", status: "done" },
        { id: "b3", label: "第 3 批提取", kind: "extract", status: "failed", splitDepth: 0 },
        { id: "b4", label: "第 4 批提取", kind: "extract", status: "pending" },
        { id: "merge", label: "合并与综合", kind: "synth", status: "pending" },
      ],
    });
    renderFilters();
    renderGrid();
    openResumeTask(id);
  });

  modelSelect.addEventListener("change", () => {
    state.currentModel = modelSelect.value;
    showToast(`已切换模拟渠道：${MODELS[state.currentModel].label}`);
  });

  document.getElementById("themeToggle").addEventListener("click", (e) => {
    const dark = document.body.classList.toggle("dark");
    e.currentTarget.textContent = dark ? "深色" : "浅色";
    e.currentTarget.setAttribute("aria-pressed", String(dark));
  });

  document.getElementById("shareToggle").addEventListener("click", (e) => {
    state.sharePersona = !state.sharePersona;
    e.currentTarget.classList.toggle("on", state.sharePersona);
    e.currentTarget.setAttribute("aria-checked", String(state.sharePersona));
  });

  document.getElementById("btnReset").addEventListener("click", () => {
    state.activeId = "default";
    renderActiveSummary();
    renderGrid();
    showToast("已恢复系统默认");
  });

  renderActiveSummary();
  renderFilters();
  renderGrid();
})();
