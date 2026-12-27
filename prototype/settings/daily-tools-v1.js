(() => {
  "use strict";

  const MAX_TODOS = 100;
  const MAX_TODO_CHARS = 100;
  const MAX_COUNTDOWN_CHARS = 40;

  function localToday() {
    const now = new Date();
    return new Date(now.getFullYear(), now.getMonth(), now.getDate());
  }

  function formatDate(date) {
    const y = date.getFullYear();
    const m = String(date.getMonth() + 1).padStart(2, "0");
    const d = String(date.getDate()).padStart(2, "0");
    return `${y}-${m}-${d}`;
  }

  function addDays(base, offset) {
    const copy = new Date(base.getFullYear(), base.getMonth(), base.getDate() + offset);
    return formatDate(copy);
  }

  // 与 Rust 侧 lumi_render::widgets::days_until 保持一致：严格校验 YYYY-MM-DD 与闰年/当月天数。
  function daysUntil(dateStr) {
    const raw = (dateStr || "").trim();
    const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(raw);
    if (!match) return null;
    const y = Number(match[1]);
    const m = Number(match[2]);
    const d = Number(match[3]);
    if (m < 1 || m > 12 || d < 1 || d > 31) return null;
    const target = new Date(y, m - 1, d);
    if (
      target.getFullYear() !== y ||
      target.getMonth() !== m - 1 ||
      target.getDate() !== d
    ) {
      return null;
    }
    const today = localToday();
    return Math.round((target.getTime() - today.getTime()) / 86400000);
  }

  function summarizeCountdown(dateStr) {
    const delta = daysUntil(dateStr);
    if (delta === null) {
      return { prefix: "日期", number: "--", unit: "", label: "未设置有效日期", cls: "is-past", ratio: 0 };
    }
    if (delta === 0) {
      return { prefix: "今天", number: "0", unit: "天", label: "就是今天", cls: "is-today", ratio: 100 };
    }
    if (delta > 0) {
      const ratio = Math.max(6, Math.min(96, Math.round((1 - Math.min(delta, 90) / 90) * 100)));
      return { prefix: "还有", number: String(delta), unit: "天", label: `还有 ${delta} 天`, cls: "", ratio };
    }
    const past = Math.abs(delta);
    return { prefix: "已过", number: String(past), unit: "天", label: `已过 ${past} 天`, cls: "is-past", ratio: 100 };
  }

  function createInitialState() {
    const today = localToday();
    return {
      dark: false,
      surface: "glass",
      viewport: "1260x760",
      widgetsEnabled: true,
      countdownEnabled: true,
      todoEnabled: true,
      todoHideDone: false,
      clipboardEnabled: true,
      todoFilter: "all",
      editingCountdownId: null,
      editingTodoId: null,
      countdownActiveIndex: 0,
      nextId: 100,
      countdownItems: [
        { id: 1, title: "年度总结提交", targetDate: addDays(today, 12) },
        { id: 2, title: "春节假期", targetDate: addDays(today, 38) },
        { id: 3, title: "项目里程碑复盘", targetDate: addDays(today, -3) },
      ],
      todos: [
        { id: 11, text: "确认日常工具原型交互细节", done: false },
        { id: 12, text: "整理本周会议纪要", done: false },
        { id: 13, text: "备份桌面小组件布局", done: true },
        { id: 14, text: "回复设计评审意见", done: false },
        { id: 15, text: "更新本地工作笔记", done: true },
      ],
    };
  }

  let state = createInitialState();
  let toastTimer = null;

  const $ = (id) => document.getElementById(id);

  function showToast(message) {
    const toast = $("status-toast");
    toast.textContent = message;
    toast.hidden = false;
    if (toastTimer) {
      clearTimeout(toastTimer);
    }
    toastTimer = setTimeout(() => {
      toast.hidden = true;
      toastTimer = null;
    }, 2600);
  }

  function clearError(id) {
    const el = $(id);
    el.textContent = "";
    el.hidden = true;
  }

  function setError(id, msg) {
    const el = $(id);
    el.textContent = msg;
    el.hidden = false;
  }

  function getActiveCountdown() {
    if (state.countdownItems.length === 0) return null;
    const idx = Math.max(0, Math.min(state.countdownActiveIndex, state.countdownItems.length - 1));
    state.countdownActiveIndex = idx;
    return state.countdownItems[idx];
  }

  function syncThemeAndHarness() {
    document.body.classList.toggle("dark", state.dark);
    for (const cls of ["surface-glass", "surface-original", "surface-acrylic", "surface-obsidian", "surface-paper"]) {
      document.body.classList.toggle(cls, cls === `surface-${state.surface}`);
    }
    const modeLabel = state.dark ? "深色" : "浅色";
    $("btn-theme-mode").textContent = modeLabel;
    $("sidebar-mode-label").textContent = modeLabel;
    $("select-surface").value = state.surface;

    const frame = $("app-frame");
    frame.dataset.vp = state.viewport;
    for (const btn of document.querySelectorAll("[data-viewport]")) {
      btn.classList.toggle("is-active", btn.dataset.viewport === state.viewport);
    }

    const globalBtn = $("btn-sim-global-widgets");
    globalBtn.textContent = `全局桌面组件：${state.widgetsEnabled ? "开" : "关"}`;
    globalBtn.setAttribute("aria-pressed", String(state.widgetsEnabled));
    globalBtn.classList.toggle("is-active", state.widgetsEnabled);

    $("global-widgets-banner").hidden = state.widgetsEnabled;
    const chip = $("sim-global-chip");
    chip.textContent = state.widgetsEnabled ? "桌面层已启用" : "全局总开关已关闭";
    chip.classList.toggle("is-off", !state.widgetsEnabled);
  }

  function setToggleState(id, on) {
    const btn = $(id);
    btn.setAttribute("aria-checked", String(Boolean(on)));
  }

  function updateStatusPill(el, enabled) {
    if (!state.widgetsEnabled) {
      el.textContent = "全局已暂停";
      el.className = "status-pill is-warn";
    } else if (!enabled) {
      el.textContent = "桌面已隐藏";
      el.className = "status-pill is-off";
    } else {
      el.textContent = "桌面已同步";
      el.className = "status-pill";
    }
  }

  function renderCountdownSection() {
    $("countdown-count-badge").textContent = `${state.countdownItems.length} 条记录`;
    setToggleState("toggle-countdown-enabled", state.countdownEnabled);
    updateStatusPill($("countdown-desktop-pill"), state.countdownEnabled);

    const list = $("countdown-list");
    list.replaceChildren();

    if (state.countdownItems.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = "暂无倒数日记录，在上方输入事件名称和日期即可添加。";
      list.appendChild(empty);
      return;
    }

    const active = getActiveCountdown();
    state.countdownItems.forEach((item, index) => {
      const row = document.createElement("div");
      const isActive = active && active.id === item.id;
      row.className = `record-row${isActive ? " is-active-desktop" : ""}`;
      row.setAttribute("role", "listitem");
      row.dataset.countdownId = String(item.id);

      if (state.editingCountdownId === item.id) {
        const form = document.createElement("form");
        form.className = "edit-row-form";
        form.noValidate = true;

        const titleInput = document.createElement("input");
        titleInput.type = "text";
        titleInput.className = "text-input input-grow";
        titleInput.maxLength = MAX_COUNTDOWN_CHARS;
        titleInput.value = item.title;
        titleInput.setAttribute("aria-label", "编辑事件名称");

        const dateInput = document.createElement("input");
        dateInput.type = "text";
        dateInput.className = "text-input input-date";
        dateInput.value = item.targetDate;
        dateInput.placeholder = "YYYY-MM-DD";
        dateInput.setAttribute("aria-label", "编辑目标日期");

        const saveBtn = document.createElement("button");
        saveBtn.type = "submit";
        saveBtn.className = "accent-btn compact";
        saveBtn.textContent = "保存";

        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "quiet-btn compact";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", () => {
          state.editingCountdownId = null;
          clearError("countdown-error");
          render();
        });

        form.addEventListener("submit", (e) => {
          e.preventDefault();
          const title = titleInput.value.trim();
          const targetDate = dateInput.value.trim();
          if (!title) {
            setError("countdown-error", "事件名称不能为空。");
            return;
          }
          if (title.length > MAX_COUNTDOWN_CHARS) {
            setError("countdown-error", `事件名称请控制在 ${MAX_COUNTDOWN_CHARS} 个字符以内。`);
            return;
          }
          if (daysUntil(targetDate) === null) {
            setError("countdown-error", "请输入有效的日期格式（YYYY-MM-DD）。");
            return;
          }
          item.title = title;
          item.targetDate = targetDate;
          state.editingCountdownId = null;
          clearError("countdown-error");
          showToast(isActive ? "已更新并同步至桌面倒数日组件" : "倒数日记录已更新");
          render();
        });

        form.append(titleInput, dateInput, saveBtn, cancelBtn);
        row.appendChild(form);
        list.appendChild(row);
        return;
      }

      const main = document.createElement("div");
      main.className = "record-main";

      const info = document.createElement("div");
      info.className = "record-info";

      const titleLine = document.createElement("div");
      titleLine.className = "record-title";
      titleLine.textContent = item.title;

      const meta = document.createElement("div");
      meta.className = "record-meta";
      const dateSpan = document.createElement("span");
      dateSpan.textContent = item.targetDate;
      meta.appendChild(dateSpan);

      const summary = summarizeCountdown(item.targetDate);
      const badge = document.createElement("span");
      badge.className = `days-badge${summary.cls ? ` ${summary.cls}` : ""}`;
      badge.textContent = summary.label;
      meta.appendChild(badge);

      if (isActive) {
        const tag = document.createElement("span");
        tag.className = "active-tag";
        tag.textContent = "桌面显示中";
        meta.appendChild(tag);
      }

      info.append(titleLine, meta);
      main.appendChild(info);

      const actions = document.createElement("div");
      actions.className = "record-actions";

      if (!isActive) {
        const pinBtn = document.createElement("button");
        pinBtn.type = "button";
        pinBtn.className = "quiet-btn compact";
        pinBtn.textContent = "设为桌面";
        pinBtn.dataset.countdownAction = "activate";
        pinBtn.addEventListener("click", () => {
          state.countdownActiveIndex = index;
          showToast(`桌面倒数日已切换为「${item.title}」`);
          render();
        });
        actions.appendChild(pinBtn);
      }

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "quiet-btn compact";
      editBtn.textContent = "编辑";
      editBtn.dataset.countdownAction = "edit";
      editBtn.addEventListener("click", () => {
        state.editingCountdownId = item.id;
        clearError("countdown-error");
        render();
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "quiet-btn compact danger";
      delBtn.textContent = "删除";
      delBtn.dataset.countdownAction = "delete";
      delBtn.addEventListener("click", () => {
        state.countdownItems.splice(index, 1);
        if (state.editingCountdownId === item.id) state.editingCountdownId = null;
        if (state.countdownItems.length === 0) {
          state.countdownActiveIndex = 0;
        } else if (state.countdownActiveIndex >= state.countdownItems.length) {
          state.countdownActiveIndex = state.countdownItems.length - 1;
        } else if (index < state.countdownActiveIndex) {
          state.countdownActiveIndex -= 1;
        }
        clearError("countdown-error");
        showToast(isActive ? "已删除原桌面倒数日并自动切换" : "已删除倒数日记录");
        render();
      });

      actions.append(editBtn, delBtn);
      row.append(main, actions);
      list.appendChild(row);
    });
  }

  function renderTodoSection() {
    const total = state.todos.length;
    const doneCount = state.todos.filter((t) => t.done).length;
    const leftCount = total - doneCount;

    $("todo-count-badge").textContent = `${leftCount} / ${total} 未完成`;
    setToggleState("toggle-todo-enabled", state.todoEnabled);
    setToggleState("toggle-todo-hide-done", state.todoHideDone);
    updateStatusPill($("todo-desktop-pill"), state.todoEnabled);

    const clearBtn = $("btn-clear-done-todos");
    clearBtn.disabled = doneCount === 0;
    clearBtn.textContent = doneCount > 0 ? `清理已完成 (${doneCount})` : "清理已完成";

    for (const seg of document.querySelectorAll("[data-todo-filter]")) {
      const active = seg.dataset.todoFilter === state.todoFilter;
      seg.classList.toggle("is-active", active);
      seg.setAttribute("aria-pressed", String(active));
    }

    const list = $("todo-list");
    list.replaceChildren();

    const filtered = state.todos.filter((item) => {
      if (state.todoFilter === "active") return !item.done;
      if (state.todoFilter === "done") return item.done;
      return true;
    });

    if (filtered.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent =
        state.todos.length === 0
          ? "暂无待办事项，在上方输入内容并回车添加。"
          : "当前筛选下没有待办事项。";
      list.appendChild(empty);
      return;
    }

    filtered.forEach((item) => {
      const row = document.createElement("div");
      row.className = "record-row";
      row.setAttribute("role", "listitem");
      row.dataset.todoId = String(item.id);

      if (state.editingTodoId === item.id) {
        const form = document.createElement("form");
        form.className = "edit-row-form";
        form.noValidate = true;

        const input = document.createElement("input");
        input.type = "text";
        input.className = "text-input input-grow";
        input.maxLength = MAX_TODO_CHARS;
        input.value = item.text;
        input.setAttribute("aria-label", "编辑待办内容");

        const commit = () => {
          const text = input.value.trim();
          if (!text) {
            setError("todo-error", "待办内容不能为空。");
            return;
          }
          if (text.length > MAX_TODO_CHARS) {
            setError("todo-error", `待办内容请控制在 ${MAX_TODO_CHARS} 个字符以内。`);
            return;
          }
          item.text = text;
          state.editingTodoId = null;
          clearError("todo-error");
          showToast("待办已更新并同步至桌面组件");
          render();
        };

        input.addEventListener("keydown", (e) => {
          if (e.key === "Escape") {
            state.editingTodoId = null;
            clearError("todo-error");
            render();
          }
        });

        const saveBtn = document.createElement("button");
        saveBtn.type = "submit";
        saveBtn.className = "accent-btn compact";
        saveBtn.textContent = "保存";

        const cancelBtn = document.createElement("button");
        cancelBtn.type = "button";
        cancelBtn.className = "quiet-btn compact";
        cancelBtn.textContent = "取消";
        cancelBtn.addEventListener("click", () => {
          state.editingTodoId = null;
          clearError("todo-error");
          render();
        });

        form.addEventListener("submit", (e) => {
          e.preventDefault();
          commit();
        });

        form.append(input, saveBtn, cancelBtn);
        row.appendChild(form);
        list.appendChild(row);
        return;
      }

      const main = document.createElement("div");
      main.className = "record-main";

      const check = document.createElement("button");
      check.type = "button";
      check.className = `todo-check${item.done ? " is-done" : ""}`;
      check.setAttribute("aria-pressed", String(item.done));
      check.setAttribute("aria-label", item.done ? "标为未完成" : "标为完成");
      check.textContent = item.done ? "✓" : "";
      check.addEventListener("click", () => {
        item.done = !item.done;
        showToast("已同步待办状态至桌面组件");
        render();
      });

      const title = document.createElement("span");
      title.className = `record-title${item.done ? " is-done" : ""}`;
      title.textContent = item.text;

      main.append(check, title);

      const actions = document.createElement("div");
      actions.className = "record-actions";

      const editBtn = document.createElement("button");
      editBtn.type = "button";
      editBtn.className = "quiet-btn compact";
      editBtn.textContent = "编辑";
      editBtn.dataset.todoAction = "edit";
      editBtn.addEventListener("click", () => {
        state.editingTodoId = item.id;
        clearError("todo-error");
        render();
      });

      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "quiet-btn compact danger";
      delBtn.textContent = "删除";
      delBtn.dataset.todoAction = "delete";
      delBtn.addEventListener("click", () => {
        const idx = state.todos.findIndex((t) => t.id === item.id);
        if (idx >= 0) state.todos.splice(idx, 1);
        if (state.editingTodoId === item.id) state.editingTodoId = null;
        showToast("已删除待办并同步至桌面组件");
        render();
      });

      actions.append(editBtn, delBtn);
      row.append(main, actions);
      list.appendChild(row);
    });
  }

  function renderSimulatedDesktop() {
    // 倒数日模拟卡片
    const countdownVisible = state.widgetsEnabled && state.countdownEnabled;
    $("sim-countdown-overlay").hidden = countdownVisible;
    $("sim-countdown-overlay-text").textContent = !state.widgetsEnabled
      ? "全局桌面组件总开关已关闭"
      : "倒数日桌面卡片已隐藏";

    const active = getActiveCountdown();
    if (!active) {
      $("sim-countdown-title").textContent = "专注当下";
      $("sim-countdown-date").textContent = "未设置日期";
      $("sim-countdown-prefix").textContent = "剩余";
      $("sim-countdown-number").textContent = "--";
      $("sim-countdown-unit").textContent = "";
      $("sim-countdown-meter").style.width = "0%";
    } else {
      const summary = summarizeCountdown(active.targetDate);
      $("sim-countdown-title").textContent = active.title;
      $("sim-countdown-date").textContent = active.targetDate;
      $("sim-countdown-prefix").textContent = summary.prefix;
      $("sim-countdown-number").textContent = summary.number;
      $("sim-countdown-unit").textContent = summary.unit;
      $("sim-countdown-meter").style.width = `${summary.ratio}%`;
    }

    // 待办模拟卡片
    const todoVisible = state.widgetsEnabled && state.todoEnabled;
    $("sim-todo-overlay").hidden = todoVisible;
    $("sim-todo-overlay-text").textContent = !state.widgetsEnabled
      ? "全局桌面组件总开关已关闭"
      : "待办事项桌面卡片已隐藏";

    const leftCount = state.todos.filter((t) => !t.done).length;
    $("sim-todo-count").textContent =
      state.todos.length === 0
        ? "今日待办"
        : leftCount === 0
          ? "全部完成"
          : `${leftCount} 项待办`;

    const eyeBtn = $("sim-todo-hide-done-btn");
    eyeBtn.setAttribute("aria-pressed", String(state.todoHideDone));

    const simList = $("sim-todo-list");
    simList.replaceChildren();
    const visibleTodos = state.todoHideDone
      ? state.todos.filter((t) => !t.done)
      : state.todos;

    if (visibleTodos.length === 0) {
      const empty = document.createElement("div");
      empty.className = "widget-todo-empty";
      empty.textContent = state.todoHideDone && state.todos.length > 0
        ? "已完成项已隐藏"
        : "暂无待办事项";
      simList.appendChild(empty);
      return;
    }

    visibleTodos.slice(0, 6).forEach((item) => {
      const row = document.createElement("button");
      row.type = "button";
      row.className = `widget-todo-row${item.done ? " is-done" : ""}`;
      row.setAttribute("role", "listitem");
      row.dataset.simTodoId = String(item.id);
      row.setAttribute("aria-pressed", String(item.done));

      const dot = document.createElement("span");
      dot.className = "widget-todo-dot";
      dot.textContent = item.done ? "✓" : "";

      const text = document.createElement("span");
      text.className = "widget-todo-text";
      text.textContent = item.text;

      row.append(dot, text);
      row.addEventListener("click", () => {
        item.done = !item.done;
        showToast("已从桌面组件同步待办状态");
        render();
      });
      simList.appendChild(row);
    });
  }

  function render() {
    syncThemeAndHarness();
    renderCountdownSection();
    renderTodoSection();
    setToggleState("toggle-clipboard-enabled", state.clipboardEnabled);
    renderSimulatedDesktop();
  }

  function bindEvents() {
    for (const btn of document.querySelectorAll("[data-viewport]")) {
      btn.addEventListener("click", () => {
        state.viewport = btn.dataset.viewport;
        syncThemeAndHarness();
      });
    }

    const toggleDark = () => {
      state.dark = !state.dark;
      syncThemeAndHarness();
    };
    $("btn-theme-mode").addEventListener("click", toggleDark);
    $("btn-sidebar-mode").addEventListener("click", toggleDark);

    $("select-surface").addEventListener("change", (e) => {
      state.surface = e.target.value;
      syncThemeAndHarness();
    });

    $("btn-sim-global-widgets").addEventListener("click", () => {
      state.widgetsEnabled = !state.widgetsEnabled;
      showToast(state.widgetsEnabled ? "已开启全局桌面组件" : "已关闭全局桌面组件");
      render();
    });

    $("btn-enable-global-widgets").addEventListener("click", () => {
      state.widgetsEnabled = true;
      showToast("已开启全局桌面组件，倒数日与待办已恢复显示");
      render();
    });

    $("btn-reset-demo").addEventListener("click", () => {
      const { dark, surface, viewport } = state;
      state = createInitialState();
      state.dark = dark;
      state.surface = surface;
      state.viewport = viewport;
      clearError("countdown-error");
      clearError("todo-error");
      $("countdown-title-input").value = "";
      $("countdown-date-input").value = "";
      $("todo-text-input").value = "";
      showToast("已重置示例数据");
      render();
    });

    $("btn-open-desktop-editor").addEventListener("click", () => {
      showToast("原型提示：正式版将在此打开桌面小组件编辑器");
    });

    for (const btn of document.querySelectorAll('[data-action="open-style"]')) {
      btn.addEventListener("click", () => {
        const name = btn.dataset.kind === "countdown" ? "倒数日" : "待办事项";
        showToast(`原型提示：正式版将跳转到桌面编辑器并选中「${name}」`);
      });
    }

    // 快捷日期
    for (const chip of document.querySelectorAll("[data-quick-date]")) {
      chip.addEventListener("click", () => {
        const today = localToday();
        const key = chip.dataset.quickDate;
        const value =
          key === "year-end"
            ? `${today.getFullYear()}-12-31`
            : addDays(today, Number(key));
        $("countdown-date-input").value = value;
        clearError("countdown-error");
      });
    }

    // 添加倒数日
    $("countdown-add-form").addEventListener("submit", (e) => {
      e.preventDefault();
      const titleInput = $("countdown-title-input");
      const dateInput = $("countdown-date-input");
      const title = titleInput.value.trim();
      const targetDate = dateInput.value.trim();
      if (!title) {
        setError("countdown-error", "请输入事件名称。");
        return;
      }
      if (title.length > MAX_COUNTDOWN_CHARS) {
        setError("countdown-error", `事件名称请控制在 ${MAX_COUNTDOWN_CHARS} 个字符以内。`);
        return;
      }
      if (daysUntil(targetDate) === null) {
        setError("countdown-error", "请输入有效的日期格式（YYYY-MM-DD）。");
        return;
      }
      const isFirst = state.countdownItems.length === 0;
      state.countdownItems.push({ id: state.nextId++, title, targetDate });
      if (isFirst) state.countdownActiveIndex = 0;
      titleInput.value = "";
      dateInput.value = "";
      clearError("countdown-error");
      showToast(isFirst ? "已添加并自动设为桌面倒数日" : "已添加倒数日记录");
      render();
    });

    // 开关：倒数日在桌面显示
    $("toggle-countdown-enabled").addEventListener("click", () => {
      state.countdownEnabled = !state.countdownEnabled;
      if (state.countdownEnabled && !state.widgetsEnabled) {
        state.widgetsEnabled = true;
        showToast("已同时开启全局桌面组件并显示倒数日");
      } else {
        showToast(state.countdownEnabled ? "已在桌面显示倒数日" : "已在桌面隐藏倒数日");
      }
      render();
    });

    $("btn-sim-enable-countdown").addEventListener("click", () => {
      state.widgetsEnabled = true;
      state.countdownEnabled = true;
      showToast("已开启桌面倒数日显示");
      render();
    });

    // 添加待办
    $("todo-add-form").addEventListener("submit", (e) => {
      e.preventDefault();
      const input = $("todo-text-input");
      const text = input.value.trim();
      if (!text) {
        setError("todo-error", "请输入待办内容。");
        return;
      }
      if (text.length > MAX_TODO_CHARS) {
        setError("todo-error", `待办内容请控制在 ${MAX_TODO_CHARS} 个字符以内。`);
        return;
      }
      if (state.todos.length >= MAX_TODOS) {
        setError("todo-error", `最多保留 ${MAX_TODOS} 条待办事项。`);
        return;
      }
      state.todos.push({ id: state.nextId++, text, done: false });
      input.value = "";
      clearError("todo-error");
      showToast("已添加待办并同步至桌面组件");
      render();
    });

    // 筛选待办
    for (const seg of document.querySelectorAll("[data-todo-filter]")) {
      seg.addEventListener("click", () => {
        state.todoFilter = seg.dataset.todoFilter;
        renderTodoSection();
      });
    }

    // 开关：待办在桌面显示
    $("toggle-todo-enabled").addEventListener("click", () => {
      state.todoEnabled = !state.todoEnabled;
      if (state.todoEnabled && !state.widgetsEnabled) {
        state.widgetsEnabled = true;
        showToast("已同时开启全局桌面组件并显示待办事项");
      } else {
        showToast(state.todoEnabled ? "已在桌面显示待办事项" : "已在桌面隐藏待办事项");
      }
      render();
    });

    $("btn-sim-enable-todo").addEventListener("click", () => {
      state.widgetsEnabled = true;
      state.todoEnabled = true;
      showToast("已开启桌面待办事项显示");
      render();
    });

    // 开关：桌面隐藏已完成（与桌面卡片眼睛按钮双向联动）
    $("toggle-todo-hide-done").addEventListener("click", () => {
      state.todoHideDone = !state.todoHideDone;
      showToast(state.todoHideDone ? "桌面待办已隐藏已完成项" : "桌面待办已显示全部项");
      render();
    });

    $("sim-todo-hide-done-btn").addEventListener("click", () => {
      state.todoHideDone = !state.todoHideDone;
      showToast("已从桌面组件同步「隐藏已完成」设置");
      render();
    });

    // 清理已完成待办
    $("btn-clear-done-todos").addEventListener("click", () => {
      const before = state.todos.length;
      state.todos = state.todos.filter((t) => !t.done);
      const removed = before - state.todos.length;
      if (removed > 0) {
        showToast(`已清理 ${removed} 条已完成待办`);
        render();
      }
    });

    // 剪贴板历史记录开关（保留现有设置）
    $("toggle-clipboard-enabled").addEventListener("click", () => {
      state.clipboardEnabled = !state.clipboardEnabled;
      showToast(state.clipboardEnabled ? "已开启剪贴板历史记录" : "已关闭剪贴板历史记录");
      render();
    });
  }

  bindEvents();
  render();
})();
