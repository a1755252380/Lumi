(() => {
  "use strict";

  const LEVELS = {
    silent: {
      label: "静默",
      summary: "仅手动交互 · L3 关闭",
      l3Quota: "L3 关闭",
      suggestedInterval: 300,
      allowAmbient: false,
      allowScene: false,
      allowDaydream: false,
    },
    restrained: {
      label: "克制",
      summary: "时间/专注提醒 · L3 2次/天",
      l3Quota: "L3 2次/天",
      suggestedInterval: 120,
      allowAmbient: true,
      allowScene: false,
      allowDaydream: false,
    },
    balanced: {
      label: "适中",
      summary: "日常开口 · 场景感知 · L3 8次/天",
      l3Quota: "L3 8次/天",
      suggestedInterval: 30,
      allowAmbient: true,
      allowScene: true,
      allowDaydream: false,
    },
    lively: {
      label: "活跃",
      summary: "全面开口 · 碎碎念 · L3 18次/天",
      l3Quota: "L3 18次/天",
      suggestedInterval: 15,
      allowAmbient: true,
      allowScene: true,
      allowDaydream: true,
    },
    clingy: {
      label: "粘人",
      summary: "高频心流 · 即时接话 · L3 30次/天",
      l3Quota: "L3 30次/天",
      suggestedInterval: 15,
      allowAmbient: true,
      allowScene: true,
      allowDaydream: true,
    },
  };

  const SYNC_MODES = {
    quote: {
      label: "轻量引用",
      hint: "仅底栏引用，回复后入历史",
    },
    stream: {
      label: "融入对话流",
      hint: "直接入流，未读最多保留 2 条",
    },
    both: {
      label: "双模式",
      hint: "碎碎念引用，重点气泡入流",
    },
  };

  const SCENARIOS = {
    bilibili: {
      kind: "scene",
      highValue: true,
      mood: "smug",
      tone: "accent",
      source: "L3",
      text: "写了半天代码终于切出来刷 B 站摸鱼啦？",
      replyHint: "休息五分钟就回去写~",
    },
    meeting_end: {
      kind: "scene",
      highValue: true,
      mood: "love",
      tone: "accent",
      source: "L3",
      text: "麦克风关啦，漫长的会议终于结束咯",
      replyHint: "开得头都大了，歇会儿",
    },
    music: {
      kind: "scene",
      highValue: false,
      mood: "idle",
      tone: "info",
      source: "L2",
      text: "又切回《晴天》啦，今天心情挺温柔嘛",
      replyHint: "写东西听这首最稳",
    },
    typing_done: {
      kind: "ambient",
      highValue: false,
      mood: "smug",
      tone: "accent",
      source: "L2",
      text: "一口气敲了这么久，手腕晃一晃呀",
      replyHint: "终于把这段写顺了",
    },
    daydream: {
      kind: "daydream",
      highValue: false,
      mood: "sleepy",
      tone: "accent",
      source: "L2",
      text: "刚才在岛里发了会儿呆，你在忙什么呢~",
      replyHint: "在调设置原型呢",
    },
    focus_care: {
      kind: "care",
      highValue: true,
      mood: "love",
      tone: "warning",
      source: "L3",
      text: "连续专注 60 分钟啦，喝口水眨眨眼吧",
      replyHint: "马上去接杯水",
    },
    sys_copy: {
      kind: "system",
      highValue: false,
      mood: "idle",
      tone: "neutral",
      source: "系统",
      text: "已复制到剪贴板",
      replyHint: "",
    },
  };

  const state = {
    bubblesEnabled: true,
    dark: false,
    proactivity: "balanced",
    intervalSecs: 30,
    busyMute: true,
    fullscreenMute: true,
    adaptive: true,
    chatSyncEnabled: true,
    chatSyncMode: "quote",
    clickToChat: true,
    privacyGuard: true,
    tempMuted: false,
    pokeCombo: 0,
    activeBubble: null,
    quoteBubble: null,
    unreadCount: 0,
    messages: [
      {
        role: "assistant",
        text: "晚上好呀，点左边按钮试试气泡和聊天联动~",
        meta: "微光",
        fromBubble: false,
      },
    ],
  };

  const $ = (id) => document.getElementById(id);
  let bubbleTimer = null;
  let toastTimer = null;

  function showToast(msg) {
    const el = $("toast");
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      el.hidden = true;
    }, 2200);
  }

  function formatInterval(secs) {
    return secs >= 60 && secs % 60 === 0 ? `${secs / 60} 分钟` : `${secs} 秒`;
  }

  function setSwitch(el, on) {
    el.classList.toggle("on", on);
    el.setAttribute("aria-checked", String(on));
  }

  function escapeHtml(str) {
    return str
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function renderSettings() {
    const lv = LEVELS[state.proactivity];
    $("proactivitySummary").textContent = lv.summary;
    $("l3QuotaPill").textContent = lv.l3Quota;
    $("stageStatusTag").textContent = state.tempMuted
      ? `${lv.label} · 临时静音`
      : `${lv.label} · ${state.chatSyncEnabled ? SYNC_MODES[state.chatSyncMode].label : "不融入"}`;
    $("btnSimQuietMute").hidden = !state.tempMuted;

    $("proactivitySegment")
      .querySelectorAll("button")
      .forEach((btn) => {
        const active = btn.dataset.level === state.proactivity;
        btn.classList.toggle("active", active);
        btn.setAttribute("aria-checked", String(active));
      });

    $("intervalSlider").value = String(state.intervalSecs);
    $("intervalReadout").textContent = formatInterval(state.intervalSecs);
    $("intervalPresets")
      .querySelectorAll("button")
      .forEach((btn) => {
        btn.classList.toggle("active", Number(btn.dataset.val) === state.intervalSecs);
      });

    setSwitch($("busyMuteToggle"), state.busyMute);
    setSwitch($("fullscreenMuteToggle"), state.fullscreenMute);
    setSwitch($("adaptiveToggle"), state.adaptive);
    setSwitch($("chatSyncToggle"), state.chatSyncEnabled);
    setSwitch($("clickToChatToggle"), state.clickToChat);
    setSwitch($("privacyGuardToggle"), state.privacyGuard);
    $("chatSyncDetails").hidden = !state.chatSyncEnabled;

    $("chatSyncModeSegment")
      .querySelectorAll("button")
      .forEach((btn) => {
        const active = btn.dataset.mode === state.chatSyncMode;
        btn.classList.toggle("active", active);
        btn.setAttribute("aria-checked", String(active));
      });
    $("syncModeHint").textContent = SYNC_MODES[state.chatSyncMode].hint;
    $("chatModeLabel").textContent = !state.chatSyncEnabled
      ? "未融入"
      : state.privacyGuard
        ? `${SYNC_MODES[state.chatSyncMode].label} · 仅内存`
        : SYNC_MODES[state.chatSyncMode].label;

    renderChat();
  }

  function renderChat() {
    const list = $("chatMessages");
    list.innerHTML = state.messages
      .map(
        (m) => `
        <div class="chat-msg ${m.role}${m.fromBubble ? " from-bubble" : ""}">
          <div>${escapeHtml(m.text)}</div>
          <div class="chat-msg-meta">${escapeHtml(m.meta)}</div>
        </div>`
      )
      .join("");
    list.scrollTop = list.scrollHeight;

    const showQuote =
      state.chatSyncEnabled &&
      state.quoteBubble &&
      (state.chatSyncMode === "quote" || state.chatSyncMode === "both");
    $("chatQuoteBar").hidden = !showQuote;
    if (showQuote) $("chatQuoteText").textContent = state.quoteBubble.text;

    const hasUnread = state.unreadCount > 0;
    $("chatUnreadBadge").hidden = !hasUnread;
    $("chatUnreadBadge").textContent = String(state.unreadCount);
    $("islandChatDot").hidden = !hasUnread;
  }

  function setRobotMood(mood) {
    $("robotFace").dataset.mood = mood || "idle";
  }

  function displayBubble(payload) {
    if (!state.bubblesEnabled) return;
    state.activeBubble = payload;
    setRobotMood(payload.mood);
    $("bubbleToneDot").dataset.tone = payload.tone || "accent";
    $("bubbleText").textContent = payload.text;
    $("bubbleSource").textContent = payload.source;
    $("bubbleFloat").hidden = false;

    clearTimeout(bubbleTimer);
    bubbleTimer = setTimeout(() => {
      $("bubbleFloat").hidden = true;
      state.activeBubble = null;
      setRobotMood("idle");
    }, 6500);

    if (payload.kind !== "system" && state.chatSyncEnabled) {
      const mode = state.chatSyncMode;
      const shouldStream = mode === "stream" || (mode === "both" && payload.highValue);
      const shouldQuote = mode === "quote" || (mode === "both" && !payload.highValue);
      if (shouldStream) {
        pushStreamBubble(payload);
      } else if (shouldQuote) {
        state.quoteBubble = payload;
      }
      renderChat();
    }
  }

  function pushStreamBubble(payload) {
    let trailingUnread = 0;
    for (let i = state.messages.length - 1; i >= 0; i--) {
      if (state.messages[i].fromBubble) trailingUnread++;
      else break;
    }
    if (trailingUnread >= 2) {
      state.messages.splice(state.messages.length - trailingUnread, 1);
    } else {
      state.unreadCount = Math.min(2, state.unreadCount + 1);
    }
    state.messages.push({
      role: "assistant",
      text: payload.text,
      meta: state.privacyGuard ? "灵动岛 · 仅内存" : "灵动岛",
      fromBubble: true,
    });
  }

  function triggerScenario(key) {
    if (!state.bubblesEnabled) return;
    const sc = SCENARIOS[key];
    if (!sc) return;
    if (sc.kind === "system") {
      displayBubble(sc);
      showToast("系统提示已过滤，不进聊天");
      return;
    }
    if (state.tempMuted) {
      showToast("临时静音中");
      return;
    }
    const lv = LEVELS[state.proactivity];
    if (!lv.allowAmbient) {
      showToast("静默档不主动冒泡");
      return;
    }
    if (sc.kind === "scene" && !lv.allowScene) {
      showToast(`${lv.label}档不触发场景吐槽`);
      return;
    }
    if (sc.kind === "daydream" && !lv.allowDaydream) {
      showToast(`${lv.label}档不触发发呆自语`);
      return;
    }
    displayBubble(sc);
  }

  function triggerPet() {
    state.pokeCombo = 0;
    displayBubble({
      kind: "manual",
      highValue: false,
      mood: "love",
      tone: "accent",
      source: "摸头",
      text: "嗯~ 摸头好舒服呀",
      replyHint: "乖，继续陪我干活~",
    });
  }

  function triggerPoke() {
    state.pokeCombo = (state.pokeCombo % 4) + 1;
    const stages = [
      { mood: "idle", text: "干嘛戳我呀？" },
      { mood: "love", text: "别老戳啦，有点痒~" },
      { mood: "smug", text: "再戳我就要反击了哦！" },
      { mood: "dizzy", text: "晕了晕了，饶了我吧…" },
    ];
    const stage = stages[state.pokeCombo - 1];
    displayBubble({
      kind: "manual",
      highValue: false,
      mood: stage.mood,
      tone: "accent",
      source: `×${state.pokeCombo}`,
      text: stage.text,
      replyHint: "逗你玩的",
    });
  }

  function handleBubbleLeftClick() {
    const bubble = state.activeBubble;
    if (!bubble) return;
    $("bubbleFloat").hidden = true;
    clearTimeout(bubbleTimer);
    state.activeBubble = null;
    setRobotMood("idle");

    if (bubble.kind === "system" || !state.chatSyncEnabled || !state.clickToChat) {
      showToast("已关闭气泡");
      return;
    }
    const inStream = state.messages.some((m) => m.fromBubble && m.text === bubble.text);
    if (!inStream) state.quoteBubble = bubble;
    state.unreadCount = 0;
    renderChat();
    const input = $("chatInput");
    input.value = bubble.replyHint || "";
    input.focus();
  }

  function handleBubbleRightClick(e) {
    e.preventDefault();
    if (!state.activeBubble) return;
    $("bubbleFloat").hidden = true;
    clearTimeout(bubbleTimer);
    state.activeBubble = null;
    setRobotMood("sleepy");
    if (state.adaptive) {
      state.tempMuted = true;
      renderSettings();
      showToast("已临时静音 30 分钟");
    }
  }

  function handleChatSend(e) {
    e.preventDefault();
    const input = $("chatInput");
    const text = input.value.trim();
    if (!text) return;
    if (state.quoteBubble) {
      state.messages.push({
        role: "assistant",
        text: state.quoteBubble.text,
        meta: "引用自灵动岛",
        fromBubble: false,
      });
      state.quoteBubble = null;
    }
    state.messages.push({ role: "user", text, meta: "你", fromBubble: false });
    state.unreadCount = 0;
    input.value = "";
    state.messages.push({
      role: "assistant",
      text: "收到啦，刚刚在岛上随口一句你还真接上话了~",
      meta: state.privacyGuard ? "微光 · 不落盘" : "微光",
      fromBubble: false,
    });
    renderChat();
  }

  $("themeToggle").addEventListener("click", () => {
    state.dark = !state.dark;
    document.documentElement.classList.toggle("dark", state.dark);
    $("themeToggle").textContent = state.dark ? "深色" : "浅色";
    $("themeToggle").setAttribute("aria-pressed", String(state.dark));
  });

  $("proactivitySegment").addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-level]");
    if (!btn) return;
    state.proactivity = btn.dataset.level;
    state.intervalSecs = LEVELS[state.proactivity].suggestedInterval;
    state.tempMuted = false;
    renderSettings();
  });

  $("intervalSlider").addEventListener("input", (e) => {
    state.intervalSecs = Number(e.target.value);
    renderSettings();
  });

  $("intervalPresets").addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-val]");
    if (!btn) return;
    state.intervalSecs = Number(btn.dataset.val);
    renderSettings();
  });

  // 仅专项预览插入开关，原链接保留定版布局。
  if (new URLSearchParams(location.search).has("switch-top")) {
    const template = $("bubbleSwitchPreview");
    template.replaceWith(template.content);
    $("bubbleToggle").addEventListener("click", () => {
      state.bubblesEnabled = !state.bubblesEnabled;
      setSwitch($("bubbleToggle"), state.bubblesEnabled);
      if (!state.bubblesEnabled) {
        clearTimeout(bubbleTimer);
        $("bubbleFloat").hidden = true;
        state.activeBubble = null;
        setRobotMood("idle");
      }
    });
  }

  $("busyMuteToggle").addEventListener("click", () => {
    state.busyMute = !state.busyMute;
    renderSettings();
  });

  $("fullscreenMuteToggle").addEventListener("click", () => {
    state.fullscreenMute = !state.fullscreenMute;
    renderSettings();
  });

  $("adaptiveToggle").addEventListener("click", () => {
    state.adaptive = !state.adaptive;
    if (!state.adaptive) state.tempMuted = false;
    renderSettings();
  });

  $("chatSyncToggle").addEventListener("click", () => {
    state.chatSyncEnabled = !state.chatSyncEnabled;
    if (!state.chatSyncEnabled) {
      state.quoteBubble = null;
      state.unreadCount = 0;
    }
    renderSettings();
  });

  $("chatSyncModeSegment").addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-mode]");
    if (!btn) return;
    state.chatSyncMode = btn.dataset.mode;
    renderSettings();
  });

  $("clickToChatToggle").addEventListener("click", () => {
    state.clickToChat = !state.clickToChat;
    renderSettings();
  });

  $("privacyGuardToggle").addEventListener("click", () => {
    state.privacyGuard = !state.privacyGuard;
    renderSettings();
  });

  $("simScenarioBtns").addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-sim]");
    if (btn) triggerScenario(btn.dataset.sim);
  });

  $("btnSimPet").addEventListener("click", triggerPet);
  $("btnSimPoke").addEventListener("click", triggerPoke);
  $("islandPill").addEventListener("click", triggerPoke);
  $("btnSimQuietMute").addEventListener("click", () => {
    state.tempMuted = false;
    renderSettings();
  });

  $("bubbleFloat").addEventListener("click", handleBubbleLeftClick);
  $("bubbleFloat").addEventListener("contextmenu", handleBubbleRightClick);

  $("btnQuoteReply").addEventListener("click", () => {
    if (!state.quoteBubble) return;
    $("chatInput").value = state.quoteBubble.replyHint || "";
    $("chatInput").focus();
  });
  $("btnQuoteDismiss").addEventListener("click", () => {
    state.quoteBubble = null;
    renderChat();
  });

  $("chatForm").addEventListener("submit", handleChatSend);

  $("btnResetDemo").addEventListener("click", () => {
    state.bubblesEnabled = true;
    if ($("bubbleToggle")) setSwitch($("bubbleToggle"), true);
    state.proactivity = "balanced";
    state.intervalSecs = 30;
    state.busyMute = true;
    state.fullscreenMute = true;
    state.adaptive = true;
    state.chatSyncEnabled = true;
    state.chatSyncMode = "quote";
    state.clickToChat = true;
    state.privacyGuard = true;
    state.tempMuted = false;
    state.pokeCombo = 0;
    state.quoteBubble = null;
    state.unreadCount = 0;
    state.messages = [
      {
        role: "assistant",
        text: "晚上好呀，点左边按钮试试气泡和聊天联动~",
        meta: "微光",
        fromBubble: false,
      },
    ];
    $("bubbleFloat").hidden = true;
    renderSettings();
  });

  renderSettings();
})();
