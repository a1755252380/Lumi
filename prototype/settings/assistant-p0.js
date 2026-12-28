"use strict";
// 所有数据只在当前页面存活。模拟宿主、请求回执和聊天窗口分别保留状态。
const $ = (selector) => document.querySelector(selector);
let configured = false;
const views = {
  model: "AI 调度",
  chat: "轻语",
  tasks: "任务与提醒",
  history: "操作记录",
  access: "允许轻语调整的功能",
  closed: "轻语已关闭",
};
const tasks = new Map();
const receipts = new Map();
const messages = [];
const historyRows = [];
const permissions = { timer: true, island: true, body: false };
let now = 840;
let page = "chat";
let solo = false;
let pinned = null;
let recent = null;
let pending = null;
let timer;
let nextId = 0;
let notice = "";
const time = (minutes) =>
  (minutes >= 1440 ? Math.floor(minutes / 1440) + " 天后 " : "") +
  [Math.floor(minutes / 60) % 24, minutes % 60].map((n) => String(n).padStart(2, "0")).join(":");
const active = (t) => ["运行中", "已暂停", "待处理"].includes(t.state);
const live = () => [...tasks.values()].filter(active).sort((a, b) => a.due - b.due);

function element(parent, tag, text = "", cls = "") {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = cls;
  parent.append(node);
  return node;
}
function button(parent, text, run, cls) {
  const node = element(parent, "button", text, cls);
  node.onclick = run;
  return node;
}
function record(task, action) {
  historyRows.unshift({ at: now, title: task.title, action, due: task.due });
}
function advance(minutes) {
  now += minutes;
  for (const task of live()) {
    if (task.state === "运行中" && task.due <= now) {
      task.state = "待处理";
      task.version++;
      record(task, "计时结束");
    }
  }
  render();
}
function remember(task) {
  recent = { id: task.id, version: task.version, at: now };
}
function create(title, minutes) {
  const task = { id: ++nextId, title, due: now + minutes, state: "运行中", version: 1 };
  tasks.set(task.id, task);
  remember(task);
  record(task, "创建提醒");
  return task;
}
// 相同请求只能提交一次。断连后通过原标识取回回执。
function commit(req) {
  const saved = receipts.get(req.id);
  if (saved) {
    if (saved.input !== req.input || saved.title !== req.title || saved.minutes !== req.minutes) {
      throw Error("请求内容已变更");
    }
    return saved.task;
  }
  if (req !== pending || !permissions.timer || req.state !== "busy") return;
  const task = create(req.title, req.minutes);
  receipts.set(req.id, { input: req.input, title: req.title, minutes: req.minutes, task });
  return task;
}
function resolve(req) {
  if (req !== pending) return;
  const saved = receipts.get(req.id);
  if (!saved) return;
  req.task = saved.task;
  req.state = "ok";
  pending = null;
  render();
}
function cancelRequest(req) {
  if (pending !== req || receipts.has(req.id)) return;
  clearTimeout(timer);
  req.state = "cancelled";
  pending = null;
  render();
}
function start(req) {
  if (pending && pending !== req) return;
  pending = req;
  timer = null;
  req.finish = null;
  req.state = "busy";
  const mode = $("#scenario").value;
  $("#scenario").value = "ok";
  render();
  function finish() {
    timer = null;
    if (pending !== req || req.state !== "busy") return;
    if (!permissions.timer || mode === "fail" || mode === "offline") {
      req.state = "failed";
      req.reason = !permissions.timer ? "计时权限已关闭" : mode === "fail" ? "写入失败" : "宿主不可达";
      render();
      return;
    }
    commit(req);
    if (mode === "unknown") {
      req.state = "unknown";
      render();
    } else resolve(req);
  }
  if (mode === "busy") req.finish = finish;
  else timer = setTimeout(finish, 450);
}
function change(task, version, action) {
  notice = "";
  if (task.version !== version || !tasks.has(task.id)) {
    notice = "这条提醒已在别处修改，请核对最新时间后重新操作。";
    render();
    return;
  }
  if (action === "放岛上" && !permissions.island) {
    notice = "提醒已保存，灵动岛已关闭。可在权限设置中开启。";
    render();
    return;
  }
  switch (action) {
    case "暂停":
      task.left = task.due - now;
      task.state = "已暂停";
      break;
    case "继续":
      task.due = now + task.left;
      task.state = "运行中";
      break;
    case "加 10 分钟":
      if (task.state === "已暂停") task.left += 10;
      else task.due += 10;
      break;
    case "延后 5 分钟":
      task.due = now + 5;
      task.state = "运行中";
      break;
    case "完成":
      task.state = "已完成";
      break;
    case "取消提醒":
      task.state = "已取消";
      break;
    case "放岛上":
      pinned = task.id;
      break;
    case "移出岛":
      pinned = null;
      break;
    case "删除":
      tasks.delete(task.id);
      task.state = "已删除";
      break;
    default:
      return;
  }
  if (!active(task) && pinned === task.id) pinned = null;
  task.version++;
  remember(task);
  record(task, action);
  render();
}
function askDelete(t, version) {
  const dialog = $("dialog");
  $("dialog p").textContent = "将删除「" + t.title + "」并撤下岛上展示，聊天回执会标记为已删除。";
  $("#remove").onclick = () => {
    dialog.close();
    change(t, version, "删除");
  };
  $("#back").onclick = () => dialog.close();
  dialog.showModal();
}
function submit(text) {
  const input = text.trim();
  if (!input || pending) return;
  $("#query").value = "";
  $("#query").hidden = true;
  $("#prompt").value = "";
  notice = "";
  messages.push({ input });
  const match = input.match(/^(\d{1,3}|十|二十|五)\s*分钟后(?:提醒我|叫我)(.{1,240})$/u);
  const minutes = match && (Number(match[1]) || { 十: 10, 二十: 20, 五: 5 }[match[1]]);
  if (minutes && match[2].trim()) {
    const req = { id: ++nextId, input, title: match[2].trim(), minutes };
    messages.push(req);
    if (!permissions.timer) {
      pending = req;
      req.state = "failed";
      req.reason = "计时权限已关闭";
    } else start(req);
  } else {
    const action = new Map([
      ["再加十分钟", "加 10 分钟"],
      ["放岛上", "放岛上"],
      ["五分钟后再叫我", "延后 5 分钟"],
      ["把它停了", "取消提醒"],
      ["取消提醒", "取消提醒"],
      ["还剩多久", "查询"],
      ["暂停", "暂停"],
      ["继续", "继续"],
    ]).get(input);
    const candidates = live();
    const last = tasks.get(recent?.id);
    const target =
      last && active(last) && now - recent.at <= 5 && recent.version === last.version
        ? last
        : candidates.length === 1
          ? candidates[0]
          : null;
    if (!action)
      notice = configured
        ? "模拟会话已收到消息。可以试试「20 分钟后提醒我关火」。"
        : "普通聊天需要配置模型。可以试试「20 分钟后提醒我关火」。";
    else if (!permissions.timer) notice = "计时权限已关闭。";
    else if (!candidates.length) notice = "当前没有待处理的计时。";
    else if (!target) messages.push({ choices: candidates.map((t) => ({ t, version: t.version })), action });
    else follow(target, target.version, action);
  }
  render();
}
function follow(t, version, action) {
  if (version !== t.version) return change(t, version, action);
  if (action === "查询") notice = t.title + " · " + statusText(t);
  else if (actionsFor(t).includes(action)) change(t, version, action);
  else notice = t.title + " · " + statusText(t) + "，请在任务与提醒中选择可用操作。";
}
function actionsFor(t) {
  if (t.state === "待处理") return ["完成", "延后 5 分钟"];
  if (!active(t)) return [];
  return [
    t.state === "已暂停" ? "继续" : "暂停",
    "加 10 分钟",
    pinned === t.id ? "移出岛" : "放岛上",
    "取消提醒",
  ];
}
function statusText(t) {
  if (t.state === "运行中") return "还剩 " + (t.due - now) + " 分钟";
  if (t.state === "已暂停") return "已暂停 · 剩余 " + t.left + " 分钟";
  return t.state;
}
function go(view, id) {
  $("#manage").hidePopover();
  $("#shell").classList.remove("wide");
  $("#max").setAttribute("aria-label", "最大化");
  $("#query").hidden = true;
  $("#query").value = "";
  page = view;
  notice = "";
  if (view !== "chat") solo = false;
  render();
  if (id) $('[data-task="' + id + '"]')?.focus();
}
function card(parent, t, embedded) {
  const box = element(parent, "div", "", "sheet" + (embedded ? " receipt" : ""));
  box.tabIndex = -1;
  const version = t.version;
  if (t.state === "已删除") {
    element(box, "p", "已删除");
    return;
  }
  box.dataset.task = t.id;
  const head = element(box, "div", "", "summary");
  element(head, "h2", t.state === "运行中" ? time(t.due) + " 提醒你" + t.title : t.title);
  element(head, "b", statusText(t));
  if (active(t)) element(box, "p", "已保存到本机 · 任务与提醒" + (pinned === t.id ? " · 已放岛上" : ""));
  if (embedded && active(t)) element(box, "p", "关闭轻语后仍会提醒。Lumi 退出或电脑休眠期间，恢复后查看。");
  const row = element(box, "div", "", "actions");
  if (!embedded || permissions.timer) {
    for (const a of actionsFor(t)) button(row, a, () => change(t, version, a), a === "完成" ? "primary" : "");
  }
  if (embedded) button(row, "查看任务", () => go("tasks", t.id));
  else button(row, "删除", () => askDelete(t, version), "danger");
}
function receipt(parent, req) {
  if (req.task) return card(parent, req.task, true);
  if (req.state === "cancelled") return element(parent, "p", "已取消提交", "reply");
  const box = element(parent, "div", "", "sheet receipt");
  element(box, "h2", req.title);
  const row = element(box, "div", "", "actions");
  if (req.state === "unknown") {
    element(row, "span", "连接中断，正在核对是否已保存。");
    button(row, "查结果", () => resolve(req), "primary");
  } else if (req.state === "failed") {
    element(row, "span", "还没设好 · " + req.reason + "，草稿已保留。");
    if (permissions.timer) button(row, "重试", () => start(req), "primary");
    else button(row, "权限设置", () => go("access"));
    button(row, "放弃草稿", () => cancelRequest(req));
  } else {
    element(row, "span", "正在设置提醒…");
    button(row, "取消提交", () => cancelRequest(req));
    if (req.finish) button(row, "模拟提交", req.finish);
  }
}
function showChat(stream) {
  if (!messages.length && !notice) {
    const intro = element(stream, "div", "", "intro");
    element(intro, "span", "", "face");
    if (configured) {
      element(intro, "h2", "想聊点什么？");
      button(intro, "20 分钟后提醒我关火", () => submit("20 分钟后提醒我关火"), "primary");
    } else {
      element(intro, "h2", "暂未配置 AI 模型");
      element(
        intro,
        "p",
        "未配置可用 AI 模型，请先前往「AI 调度」完成配置（请先填写 API Key（或配置 Windows 凭据 bubble_ai_api_key））",
      );
      const row = element(intro, "div", "", "actions");
      button(row, "前往配置模型", () => go("model"), "primary");
      button(row, "重新检测", (e) => {
        e.currentTarget.textContent = "仍未配置";
      });
    }
  }
  for (const msg of messages) {
    if (msg.state) receipt(stream, msg);
    else if (msg.choices) {
      const row = element(stream, "div", "要操作哪一条？", "sheet actions");
      for (const { t, version } of msg.choices) {
        const opt = button(row, t.title + " · " + time(t.due), () => {
          msg.done = true;
          follow(t, version, msg.action);
          render();
        });
        opt.disabled = !!msg.done || version !== t.version || !permissions.timer;
      }
    } else element(stream, "div", msg.input, "mine").oncontextmenu = (e) => messageMenu(e, msg);
  }
  const quick = $("#quick");
  quick.replaceChildren();
  const suggestions = live().some((t) => t.state === "待处理")
    ? ["五分钟后再叫我"]
    : live().length
      ? ["再加十分钟", "放岛上", "还剩多久"]
      : [];
  for (const text of suggestions)
    button(quick, text, () => submit(text)).disabled = !!pending || !permissions.timer;
  if (!permissions.island) element(quick, "small", "灵动岛已关闭，只能在提醒列表查看。");
  if (!permissions.timer) button(quick, "计时权限已关闭", () => go("access"));
  $("#send").disabled = !!pending || !$("#prompt").value.trim();
}
function showIsland() {
  const island = $("#island");
  island.replaceChildren();
  const due = live().filter((t) => t.state === "待处理");
  const t = due[0] || tasks.get(pinned);
  if (!permissions.island || !t) return;

  const version = t.version;
  const title = permissions.body ? t.title.slice(0, 24) + " · " : "";
  if (due.length) {
    button(island, title + "计时结束" + (due.length > 1 ? " × " + due.length : ""), () => go("tasks", t.id));
    for (const a of actionsFor(t)) button(island, a, () => change(t, version, a));
  } else button(island, title + statusText(t), () => go("tasks", t.id));
}
function showAccess(stream) {
  for (const [key, label, description] of [
    ["timer", "允许轻语创建与调整计时", "关闭后仍可在任务与提醒中管理已保存的项目。"],
    ["island", "灵动岛提醒", "关闭后只在任务列表保留待处理项。"],
    ["body", "在岛上显示标题", "默认仅展示剩余时间或「计时结束」。"],
  ]) {
    const row = element(stream, "div", "", "sheet");
    const line = element(row, "div", "", "summary");
    element(line, "h2", label);
    const toggle = button(
      line,
      permissions[key] ? "已开启" : "已关闭",
      () => {
        permissions[key] = !permissions[key];
        if (key === "island" && !permissions.island) pinned = null;
        render();
        document.getElementById("allow-" + key).focus();
      },
      permissions[key] ? "selected" : "",
    );
    toggle.id = "allow-" + key;
    toggle.setAttribute("aria-label", label);
    toggle.setAttribute("aria-pressed", permissions[key]);
    element(row, "p", description);
  }
}
function render() {
  $("#clock").textContent = "12/" + (27 + Math.floor(now / 1440)) + " " + time(now).slice(-5);
  const running = live().filter((t) => t.state === "运行中");
  $("#next").disabled = !running.length;
  showIsland();
  $("#example").disabled = !!pending;
  $("#shell").classList.toggle("solo", solo);
  for (const b of document.querySelectorAll("[data-view]"))
    b.setAttribute("aria-current", b.dataset.view === page);
  $("#pane").dataset.page = page;
  $("h1").textContent = views[page];
  if (page === "chat") {
    $("h1").replaceChildren();
    element($("h1"), "span", "", "face");
    const name = element($("h1"), "div", "陈憨憨");
    element(name, "small", configured ? "模拟模型" : "未配置模型");
  }
  $("#chat-tools").hidden = page !== "chat";
  $("#prompt").placeholder =
    configured || messages.length || document.activeElement === $("#prompt")
      ? "发消息给 陈憨憨…  Enter 发送，Shift+Enter 换行"
      : "请先在「AI 调度」配置模型后再使用陪伴聊天";
  const tools = $("#tools");
  tools.replaceChildren();
  if (page === "chat") {
    button(tools, "任务中心", () => go("tasks"), "task-center");
    const mode = button(tools, solo ? "嵌入设置" : "独立窗口", () => {
      $("#shell").classList.remove("wide");
      $("#max").setAttribute("aria-label", "最大化");
      solo = !solo;
      render();
    });
    mode.className = "window-mode";
    mode.setAttribute("aria-label", mode.textContent);
  } else button(tools, "打开轻语", () => go("chat"));
  const stream = $("#stream");
  stream.replaceChildren();
  $("#compose").hidden = page !== "chat";
  if (page === "chat") showChat(stream);
  if (page === "model") {
    const card = element(stream, "div", "", "sheet");
    element(card, "h2", "陪伴聊天");
    element(card, "p", "仅模拟模型就绪状态，无需输入密钥。提醒在本机模拟，刷新后清空。");
    button(
      card,
      configured ? "移除模拟模型" : "使用模拟模型",
      () => {
        configured = !configured;
        go("chat");
      },
      "primary",
    );
  }
  if (page === "tasks") {
    element(stream, "p", "本机提醒 · 关闭轻语后仍会提醒，Lumi 退出或电脑休眠期间需等待恢复。");
    if (pending) receipt(stream, pending);
    if (!tasks.size && !pending) element(stream, "div", "还没有提醒。打开轻语，告诉我何时提醒你。", "sheet");
    for (const t of [...live(), ...[...tasks.values()].filter((t) => !active(t))]) card(stream, t, false);
  }
  if (page === "history") {
    if (!historyRows.length) element(stream, "p", "暂无操作记录");
    for (const h of historyRows)
      element(stream, "div", time(h.at) + "　" + h.action + " · " + h.title + "　到期 " + time(h.due), "sheet");
  }
  if (page === "access") showAccess(stream);
  if (page === "closed") {
    const box = element(stream, "div", "", "intro");
    element(box, "h2", live().length + " 条提醒仍由 Lumi 管理");
    element(box, "p", "推进模拟时间可查看到期提醒。");
    button(box, "查看提醒", () => go("tasks"));
  }
  if (notice) {
    const box = element(stream, "div", notice, "reply");
    if (!permissions.island || !permissions.timer) button(box, "权限设置", () => go("access"));
  }
  if (page === "chat") {
    findMessage();
    stream.scrollTop = stream.scrollHeight;
  }
}
const paths = {
  chat: "M21 11.5a9 9 0 0 1-13 8L3 21l1.5-5A9 9 0 1 1 21 11.5Z",
  sun: "M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1",
  folder: "M3 18V5h7l2 3h8v4M3 19l4-7h15l-4 7Z",
  minus: "M6 12h12",
  square: "M5 5h14v14H5Z",
  close: "M6 6l12 12M18 6 6 18",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0M15 15l6 6",
  spark: "M9 6l2 6 6 2-6 2-2 6-2-6-6-2 6-2Z M18 2v8m-4-4h8",
  monitor: "M3 4h18v13H3ZM12 17v3m-4 0h8",
  audio: "M4 13V12a8 8 0 0 1 16 0v1M4 13h4v7H4zm12 0h4v7h-4Z",
  date: "M11 20H4V5h16v5M4 9h16M8 3v4m8-4v4M22 17a5 5 0 1 1-10 0 5 5 0 1 1 10 0M17 15v2l2 1",
  cpu: "M5 5h14v14H5ZM9 9h6v6H9ZM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3",
  settings: "M3 5h8m4 0h6M3 12h3m4 0h11M3 19h11m4 0h3M13 3v4m-5 3v4m8 3v4",
  grid: "M4 4h6v6H4zm10 0h6v6h-6zM4 14h6v6H4zm10 0h6v6h-6z",
  shield: "M12 4l6 3v5q0 5-6 8-6-3-6-8V7Z M12 9v6m-2-4h4",
  bolt: "M14 2 4 14h7l-1 8 10-12h-7Z",
  star: "M12 1l2 9 8 2-8 2-2 9-2-9-8-2 8-2Z",
};
function drawIcon(node, key) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", paths[key]);
  svg.append(path);
  node.prepend(svg);
}
for (const node of document.querySelectorAll("[data-icon]")) drawIcon(node, node.dataset.icon);
for (const [title, items] of [
  [
    "核心",
    [
      ["灵动岛", "spark", "access"],
      ["轻语", "chat", "chat"],
      ["桌面美学", "monitor"],
      ["外设声场", "audio"],
      ["日常管家", "date", "tasks"],
      ["智脑", "cpu", "model"],
      ["偏好", "settings", "access"],
    ],
  ],
  [
    "拓展",
    [
      ["扩展中心", "grid"],
      ["静界", "shield"],
      ["序曲", "bolt"],
      ["星语", "star"],
    ],
  ],
]) {
  element($("#sections"), "b", title);
  for (const [label, icon, view] of items) {
    const entry = button($("#sections"), label, () => go(view));
    entry.dataset.icon = icon;
    drawIcon(entry, icon);
    if (!view) entry.disabled = true;
    if (view === "chat") entry.dataset.view = "chat";
  }
}
function placeMenu(menu, x, y) {
  menu.style.left = Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 6)) + "px";
  menu.style.top = Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 6)) + "px";
}
$("#manage").ontoggle = (e) => {
  if (e.newState === "open") {
    const anchor = (e.source || $("#menu")).getBoundingClientRect();
    placeMenu(
      $("#manage"),
      anchor.left,
      anchor.top > innerHeight / 2 ? anchor.top - $("#manage").offsetHeight - 6 : anchor.bottom + 6,
    );
  }
};
function toggleLab() {
  $("#manage").hidePopover();
  $("#lab").hidden = !$("#lab").hidden;
}
$("#simulation").onclick = $("#preview").onclick = toggleLab;
$("#example").onclick = () => {
  go("chat");
  submit($("#example").textContent);
};
$("#min").onclick = () => {
  $("#workspace").hidden = true;
  $("#rail").inert = true;
  const restore = button($("#shell"), "还原轻语", () => {
    $("#workspace").hidden = false;
    $("#rail").inert = false;
    restore.remove();
  });
  restore.style.placeSelf = "center";
};
$("#max").onclick = () => {
  const wide = $("#shell").classList.toggle("wide");
  $("#max").setAttribute("aria-label", wide ? "还原" : "最大化");
};
$("#close").onclick = () => go(page === "chat" ? "closed" : "chat");
$("#appearance").onclick = () => $("#theme").click();
function findMessage() {
  const term = $("#query").value.trim().toLowerCase();
  for (const el of $("#stream").children) el.hidden = !!term && !el.textContent.toLowerCase().includes(term);
}
$("#query").oninput = findMessage;
$("#search").onclick = () => {
  const input = $("#query");
  input.hidden = !input.hidden;
  input.value = "";
  findMessage();
  if (!input.hidden) input.focus();
};
$("#query").onkeydown = (e) => {
  if (e.key === "Escape") $("#search").click();
};
function messageMenu(e, msg) {
  e.preventDefault();
  const menu = $("#message-menu");
  menu.showPopover();
  placeMenu(menu, e.clientX, e.clientY);
  $("#quote").onclick = () => {
    menu.hidePopover();
    const field = $("#prompt");
    field.value = "「" + msg.input + "」\n" + field.value;
    field.dispatchEvent(new Event("input"));
    field.focus();
  };
  $("#withdraw").onclick = () => {
    menu.hidePopover();
    messages.splice(messages.indexOf(msg), 1);
    notice = "消息已撤回，已提交的任务可在「任务与提醒」中管理。";
    render();
  };
}

$("#prompt").onfocus = () => {
  $("#prompt").placeholder = "试试「20 分钟后提醒我关火」 · 本机计时无需模型";
};
$("#prompt").onblur = () => {
  if (!messages.length && !configured) $("#prompt").placeholder = "请先在「AI 调度」配置模型后再使用陪伴聊天";
};
$("form").onsubmit = (e) => {
  e.preventDefault();
  submit($("#prompt").value);
};
$("#prompt").oninput = (e) => {
  $("#send").disabled = !!pending || !e.target.value.trim();
};
$("#prompt").onkeydown = (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    if (!$("#send").disabled) $("form").requestSubmit();
  }
};
for (const b of document.querySelectorAll("[data-view]")) b.onclick = () => go(b.dataset.view);
for (const b of document.querySelectorAll("[data-step]")) b.onclick = () => advance(Number(b.dataset.step));
$("#next").onclick = () => advance(live().find((t) => t.state === "运行中").due - now);
$("#theme").onclick = (e) => {
  e.target.textContent = document.body.classList.toggle("dark") ? "浅色" : "深色";
  $("#appearance").lastChild.textContent = document.body.classList.contains("dark") ? "深色" : "浅色";
};
$("#reset").onclick = () => location.reload();
$("#scenario").onchange = (e) => {
  const mode = e.target.value;
  if (!["many", "long", "conflict"].includes(mode)) return;
  e.target.value = "ok";
  if (mode === "many") {
    for (const minutes of [10, 25]) messages.push({ task: create("交稿", minutes), state: "ok" });
    recent = null;
    notice = "有两条同名提醒。试试「把它停了」。";
  } else if (mode === "long") {
    messages.push({
      task: create("核对下周项目复盘材料，确认全部会议纪要与附件已归档。".repeat(5), 20),
      state: "ok",
    });
  } else {
    const task = create("交稿", 20);
    messages.push({ task, state: "ok" });
    const old = task.version;
    change(task, old, "加 10 分钟");
    change(task, old, "取消提醒");
  }
  page = "chat";
  render();
};
window.addEventListener("pagehide", () => {
  clearTimeout(timer);
  if (pending?.state === "busy") {
    pending.state = "failed";
    pending.reason = "页面已关闭，提交已中止";
  }
});
window.addEventListener("pageshow", render);
render();
