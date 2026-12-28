let state = defaults(),
  saved = structuredClone(state),
  selected = "",
  filter = "全部",
  preset = 1,
  mode = "edit",
  drag = null;
const other={state:defaults(),saved:defaults(),undo:[],redo:[]};
let undo = [],
  redo = [],
  favorites = new Set(),
  clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const desk = $("desk"),
  props = $("props"),
  library = $("library");
let toastTimer;
function toast(text) {
  clearTimeout(toastTimer);
  $("toast").textContent = text;
  $("toast").hidden = false;
  toastTimer = setTimeout(() => ($("toast").hidden = true), 2400);
}
function record(before) {
  if (JSON.stringify(before) === JSON.stringify(state)) return;
  undo.push(before);
  if (undo.length > 80) undo.shift();
  redo.length = 0;
}
function modify(fn) {
  const before = structuredClone(state);
  fn();
  record(before);
  render();
}
function historyStep(from, to) {
  if (!from.length) return;
  to.push(state);
  state = from.pop();
  if (!state.cards[selected]?.on) selected = "";
  render();
}
function decorate(el, id, c) {
  const mat = c.mat === "follow" ? state.global : c.mat;
  el.className = `card s${c.size} ${mat} ${c.locked ? "locked" : ""}`;
  el.style.setProperty("--alpha", c.opacity / 100);
  el.innerHTML = content(kind(id), c);
}
function renderLibrary() {
  $("filters").innerHTML = ["全部", "时间", "生活", "系统", "收藏", "已添加"]
    .map((f) => `<button data-do="filter:${f}" class="${filter === f ? "active" : ""}">${f}</button>`)
    .join("");
  $("preset").innerHTML = sizes
    .map((s, i) => `<button data-do="preset:${i}" class="${preset === i ? "active" : ""}">${s}</button>`)
    .join("");
  const list = $("list"),
    scroll = list.scrollTop;
  list.replaceChildren();
  for (const [id, [name, group, desc]] of Object.entries(types)) {
    const c = state.cards[id],
      fav = favorites.has(id);
    if (
      ![group, "全部", fav ? "收藏" : "", c.on ? "已添加" : ""].includes(filter) ||
      !types[id].join("").toLowerCase().includes($("query").value.trim().toLowerCase())
    )
      continue;
    const entry = document.createElement("div");
    entry.className = "entry";
    entry.innerHTML = `<div class="mini" data-drag="${id}" draggable="true" title="拖至桌面放置"><div inert></div></div>
    <div><b>${name}</b><button class="fav ${fav ? "on" : ""}" data-do="fav:${id}" aria-label="收藏${name}" aria-pressed="${fav}">${fav ? "★" : "☆"}</button><br>${sub(c.on ? "已添加 · " + sizes[c.size] : desc)}</div>
    <button data-do="add:${id}" class="${c.on ? "active" : "primary"}">${c.on ? "定位" : "＋ 添加"}</button>`;
    decorate(entry.querySelector(".mini div"), id, { ...c, size: c.on ? c.size : preset });
    list.append(entry);
    const mini = entry.querySelector(".card");
    mini.style.transform = `translate(-50%,-50%) scale(${Math.min(80 / mini.offsetWidth, 60 / mini.offsetHeight)})`;
  }
  for(const key of Object.keys(state.cards)){
    if(!key.includes("-"))continue;
    const c=state.cards[key],type=kind(key);
    if(!["全部",types[type][1],c.on?"已添加":"",favorites.has(type)?"收藏":""].includes(filter)||!instanceName(key).includes($("query").value.trim()))continue;
    const item=document.createElement("div");
    item.className="row instance";
    item.innerHTML="<b>"+instanceName(key)+"</b>"+btn("add:"+key,c.on?"定位":"恢复");
    list.append(item);
  }
  if (!list.children.length) list.textContent = "没有匹配的组件";
  list.scrollTop = scroll;
}
const options = (map, current) =>
  Object.entries(map)
    .map(
      ([key, v]) => `<option value="${key}" ${key === String(current) ? "selected" : ""}>${v}</option>`,
    )
    .join("");
function properties() {
  const id = kind(selected),
    c = state.cards[selected],
    scroll = $("options")?.scrollTop || 0;
  const field = (label, key, html) =>
    `<label>${label}${html.replace("FIELD", 'data-key="' + key + '"')}</label>`;
  const check = (label, key) =>
    field(label, key, `<input FIELD type="checkbox" ${c[key] ? "checked" : ""}>`);
  const select = (label, key, map) =>
    field(label, key, `<select FIELD>${options(map, c[key])}</select>`);
  const range = (label, key, min, max) =>
    field(
      label + " <output>" + c[key] + "%</output>",
      key,
      `<input FIELD type="range" min="${min}" max="${max}" value="${c[key]}" ${key === "scale" && c.locked ? "disabled" : ""}>`,
    );
  let more = "";
  switch (id) {
    case "clock":
      more =
        select("样式", "style", {
          minimal: "极简大字",
          flip: "翻页双卡",
          pill: "玻璃胶囊",
          modern: "现代时钟",
          serif: "衬线时钟",
        }) +
        select("时区", "zone", {
          local: "本地",
          "Asia/Shanghai": "上海",
          "Europe/London": "伦敦",
          "America/New_York": "纽约",
        }) +
        check("12 小时制", "half") +
        check("显示秒数", "seconds") +
        check("显示日期", "date");
      break;
    case "music":
      more =
        `<label>模拟音源<select id="source">${options({ 本地音乐: "本地音乐", 浏览器: "浏览器", 无播放器: "无播放器" }, player.source)}</select></label>` +
        check("显示歌词（中、大）", "lyrics") +
        "<p>大尺寸支持拖动进度。播放仅模拟时间轴，无音频输出。</p>";
      break;
    case "weather":
      more = select("城市", "city", { 杭州: "杭州", 深圳: "深圳" }) + check("模拟离线", "offline");
      break;
    case "calendar":
      more = check("周日为每周第一天", "sunday") + btn("today", "回到本月");
      break;
    case "stats":
      more =
        check("CPU", "cpu") +
        check("内存", "mem") +
        check("GPU", "gpu") +
        check("网络", "net") +
        check("模拟 CPU 高负载", "high") +
        "<p>按上述顺序，小、中、大尺寸分别显示最多 1、2、4 项。</p>";
      break;
    case "days":
      more =
        field("事件", "title", `<input FIELD required maxlength="40" value="${esc(c.title)}">`) +
        field(
          "目标日期",
          "target",
          `<input FIELD type="date" required min="1900-01-01" max="9999-12-31" value="${c.target}">`,
        ) +
        check("每年重复", "annual");
      break;
    case "battery":
      more =
        select("显示设备", "device", Object.fromEntries(["全部", ...devices].map((n) => [n, n]))) +
        check("模拟断开连接", "empty");
      break;
    case "friend":
      more = check("安静模式", "quiet") + btn("chat", "打开模拟聊天");
      break;
    case "todo":
      more =
        select("筛选", "filter", { 全部: "全部", 重要: "重要", 未完成: "未完成" }) +
        check("隐藏已完成", "hide") +
        `<form id="taskForm"><input id="newTask" maxlength="100" placeholder="添加待办，回车确认" required aria-label="新待办"><button class="primary">添加</button></form>` +
        c.items
          .map((t, i) =>
            row(
              btn("check:" + i, t.done ? "☑" : "☐", "切换完成状态") + `<span>${esc(t.text)}</span>`,
              btn("star:" + i, t.star ? "★" : "☆", "切换重要") +
                (i ? btn("up:" + i, "↑", "上移") : "") +
                btn("delete:" + i, "×", "删除待办"),
            ),
          )
          .join("");
      break;
  }
  props.innerHTML =
    row(btn("library", "‹ 全部组件"), "<h2>" + instanceName(selected) + "</h2>") +
    `<div id="options"><div class="row">内容尺寸<div>${sizes.map((s, i) => `<button class="${i === c.size ? "active" : ""}" data-do="size:${i}" ${c.locked ? "disabled" : ""}>${s}</button>`).join("")}</div></div>
    ${range("缩放", "scale", 60, 180)}${select("材质", "mat", { follow: "跟随统一材质", ...materials })}${(c.mat === "follow" ? state.global : c.mat) !== "bare" ? range("背景不透明度", "opacity", 10, 100) : ""}
    ${check("锁定位置和尺寸", "locked")}<h2>内容设置</h2>${more}<h2>布局</h2>${btn("duplicate","复制组件")}
    ${!c.locked ? btn("reset", "恢复默认尺寸") : ""}<button class="danger" data-do="remove">从桌面移除</button><p>移除保留本页数据，可撤销。刷新页面将清空全部修改。</p></div>`;
  $("options").scrollTop = scroll;
}
function position(el, c) {
  const w = desk.clientWidth,
    h = desk.clientHeight;
  // 窄窗口下默认四张卡保持两列。仅压缩显示比例，切回大屏仍使用原缩放值。
  const fit = Math.min(1, (w * 0.46) / 260, (h * 0.45) / 185);
  const scale = Math.min((c.scale / 100) * fit, w / el.offsetWidth, h / el.offsetHeight);
  const width = el.offsetWidth * scale,
    height = el.offsetHeight * scale;
  el.style.transform = "scale(" + scale + ")";
  el.style.left = clamp(c.x * w - width / 2, 0, w - width) + "px";
  el.style.top = clamp(c.y * h - height / 2, 0, h - height) + "px";
}
function drawCard(id) {
  const c = state.cards[id];
  let el = $("card-" + id);
  if (!c.on) {
    el?.remove();
    return;
  }
  if (!el) {
    el = document.createElement("article");
    el.id = "card-" + id;
    el.dataset.id = id;
    el.tabIndex = 0;
    el.setAttribute("aria-label", instanceName(id));
    desk.append(el);
  }
  decorate(el, id, c);
  if (mode === "edit" && selected === id) {
    el.classList.add("selected");
    el.insertAdjacentHTML(
      "beforeend",
      `<button class="gear" data-do="lock">${c.locked ? "解锁" : "锁定"}</button>${c.locked ? "" : '<button class="handle" aria-label="拖动缩放">↘</button>'}`,
    );
  }
  position(el, c);
}
function render() {
  document.body.dataset.wall=state.wall;
  document.body.classList.toggle("adapt",state.adapt);
  $("layouts").hidden=!layoutOpen;
  $("trial").hidden=!trial;
  $("tools").hidden=!!trial;
  desk.inert=!!trial;
  if(layoutOpen)drawLayouts();
  for(const el of [...desk.children])if(!state.cards[el.dataset.id])el.remove();
  document.querySelector('[data-do="library"]').textContent=display?"副屏 · 组件":"＋ 组件";
  const focus = document.activeElement;
  const op = focus?.dataset.do,
    key = focus?.dataset.key,
    owner = focus?.closest("article,section")?.id;
  document.body.classList.toggle("view", mode !== "edit");
  $("back").hidden = mode === "edit";
  $("back").textContent = mode === "preview" ? "返回编辑" : "编辑桌面";
  library.hidden = !!selected||layoutOpen;
  props.hidden = !selected;
  if (mode === "edit") {
    const taskDraft = $("newTask")?.value;
    if (selected) properties();
    else if(!layoutOpen)renderLibrary();
    if (taskDraft && $("newTask")) $("newTask").value = taskDraft;
    $("global").innerHTML = options(
      Object.fromEntries(Object.entries(materials).map(([k, n]) => [k, "统一 · " + n])),
      state.global,
    );
    for (const [name, stack] of [
      ["undo", undo],
      ["redo", redo],
    ])
      document.querySelector('[data-do="' + name + '"]').disabled = !stack.length;
  }
  Object.keys(state.cards).forEach(drawCard);
  if (owner && (op || key))
    $(owner)
      ?.querySelector(op ? '[data-do="' + op + '"]' : '[data-key="' + key + '"]')
      ?.focus({ preventScroll: true });
}
function choose(id) {
  layoutOpen=false;
  selected = id;
  render();
}
function bounds(el) {
  const r = el.getBoundingClientRect(),
    p = desk.getBoundingClientRect();
  return { x: r.left - p.left, y: r.top - p.top, w: r.width, h: r.height };
}
// 只在添加时寻找空位。布局变动保留用户的中心点，不把临时夹紧写回。
function add(id, point, copy) {
  const c = copy||state.cards[id];
  if (c.on && !point) {
    choose(id);
    return;
  }
  if (c.on && c.locked) {
    toast("请先解锁组件");
    return;
  }
  modify(() => {
    if(copy)state.cards[id]=copy;else if (!c.on && !c.locked) c.size = preset;
    c.on = true;
    selected = id;
    drawCard(id);
    if (point) {
      Object.assign(c, point);
      return;
    }
    if (c.locked) return;
    const el = $("card-" + id);
    const peers = [...desk.children].filter((x) => x !== el).map(bounds);
    let best = Infinity,
      spot;
    for (const y of [0.5, 0.2, 0.8, 0.05, 0.95])
      for (const x of [0.5, 0.2, 0.8, 0.05, 0.95]) {
        position(el, { ...c, x, y });
        const r = bounds(el);
        const cost = peers.reduce(
          (sum, p) =>
            sum +
            Math.max(0, Math.min(p.x + p.w, r.x + r.w) - Math.max(p.x, r.x) + 12) *
              Math.max(0, Math.min(p.y + p.h, r.y + r.h) - Math.max(p.y, r.y) + 12),
          0,
        );
        if (cost < best) {
          best = cost;
          spot = { x, y };
        }
      }
    Object.assign(c, spot);
    if (best) toast("空间有限，可拖动组件或切换小尺寸");
  });
}
$("query").oninput = renderLibrary;
$("global").onchange = (e) => modify(() => (state.global = e.target.value));
props.oninput = (e) => {
  const t = e.target;
  if (t.type !== "range") return;
  t.parentNode.querySelector("output").textContent = t.value + "%";
  const el = $("card-" + selected);
  if (t.dataset.key === "scale") position(el, { ...state.cards[selected], scale: +t.value });
  else el.style.setProperty("--alpha", t.value / 100);
};
props.onchange = (e) => {
  const t = e.target,
    k = t.dataset.key,
    c = state.cards[selected];
  if (t.id === "source") {
    player.source = t.value;
    player.playing = false;
    render();
    return;
  }
  if (!k) return;
  if (!t.validity.valid || !t.value.trim()) {
    toast("请填写有效内容");
    t.value = c[k];
    return;
  }
  if (k === "title" || k === "target") {
    const before = structuredClone(state);
    c[k] = t.value.trim();
    record(before);
    drawCard(selected);
    document.querySelector('[data-do="undo"]').disabled = !undo.length;
    document.querySelector('[data-do="redo"]').disabled = !redo.length;
    return;
  }
  if (
    kind(selected) === "stats" &&
    ["cpu", "mem", "gpu", "net"].includes(k) &&
    !t.checked &&
    !["cpu", "mem", "gpu", "net"].some((a) => a !== k && c[a])
  ) {
    t.checked = true;
    toast("至少保留一项指标");
    return;
  }
  modify(
    () => (c[k] = t.type === "checkbox" ? t.checked : t.type === "range" ? +t.value : t.value.trim()),
  );
};
document.addEventListener("submit", (e) => {
  if (e.target.id === "taskForm") {
    e.preventDefault();
    const text = $("newTask").value.trim(),
      c = state.cards[selected];
    if (!text || c.items.length >= 100) {
      toast("请输入有效待办，最多 100 项");
      return;
    }
    $("newTask").value = "";
    modify(() => {
      c.items.unshift({ text, done: false, star: false });
      c.filter = "全部";
    });
    $("newTask").focus();
  } else if (e.target.id === "chat") {
    e.preventDefault();
    const input = e.target.querySelector("input");
    if (!input.value.trim()) return;
    for (const message of ["我 · " + input.value, "Lumi · 我在听。这里是离线对话示例。"]) {
      const p = document.createElement("p");
      p.textContent = message;
      $("messages").append(p);
    }
    $("messages").scrollTop = $("messages").scrollHeight;
    input.value = "";
  }
});
function updateSong() {visibleIds("music").forEach(updateMusicCard)}
function updateMusicCard(id){
  const el = $("card-"+id),
    tmp = document.createElement("div");
  tmp.innerHTML = content("music", state.cards[id]);
  const lyric = tmp.querySelector(".center");
  if (lyric) el.querySelector(".center").textContent = lyric.textContent;
  const slider = el.querySelector("[data-seek]");
  if (slider) {
    slider.value = player.sec;
    slider.previousElementSibling.textContent =
      tmp.querySelector("[data-seek]").previousElementSibling.textContent;
  }
}
function skip(n) {
  player.track = (player.track + n + songs.length) % songs.length;
  player.sec = 0;
  visibleIds("music").forEach(drawCard);
}
document.addEventListener("click", (e) => {
  const button = e.target.closest("[data-do]");
  if (!button) {
    if (!trial && e.target === desk && mode === "edit") choose("");
    return;
  }
  const [op, arg] = button.dataset.do.split(":"),
    i = +arg;
  if(manageLayout(op,arg))return;
const target=button.closest("article")?.dataset.id||selected;
const c = state.cards[selected],tasks=state.cards[target]?.items;
  switch (op) {
    case "library":
      choose("");
      $("query").focus();
      break;
    case "filter":
      filter = arg;
      renderLibrary();
      break;
    case "preset":
      preset = i;
      renderLibrary();
      break;
    case "fav":
      favorites.has(arg) ? favorites.delete(arg) : favorites.add(arg);
      renderLibrary();
      break;
    case "add":
      add(arg);
      break;
    case "size":
      if (!c.locked) modify(() => (c.size = i));
      break;
    case "lock":
      modify(() => (c.locked = !c.locked));
      break;
    case "reset":
      if (!c.locked)
        modify(() => {
          c.scale = 100;
          c.size = 1;
        });
      break;
    case "remove":
      modify(() => {
        c.on = false;
        selected = "";
      });
      toast("已移除 · Ctrl+Z 可撤销");
      break;
    case "undo":
      historyStep(undo, redo);
      break;
    case "redo":
      historyStep(redo, undo);
      break;
    case "preview":
      layoutOpen=false;
      mode = "preview";
      render();
      break;
    case "edit":
      mode = "edit";
      render();
      break;
    case "cancel":
      if (settingsPort) return settingsPort.postMessage(null);
      other.state=structuredClone(other.saved);other.undo.length=other.redo.length=0;state = structuredClone(saved);
      undo.length = redo.length = 0;
      mode = "saved";
      choose("");
      toast("已放弃本次编辑");
      break;
    case "save":
      if (settingsPort) {
        // 切屏只交换工作副本，提交时按固定的主、副屏顺序保存。
        const screens = display ? [other.state, state] : [state, other.state];
        return settingsPort.postMessage({screens});
      }
      other.saved=structuredClone(other.state);
      saved = structuredClone(state);
      mode = "saved";
      choose("");
      toast("已应用到本页，刷新后重置");
      break;
    case "prev":
      skip(-1);
      break;
    case "next":
      skip(1);
      break;
    case "play":
      player.playing = !player.playing;
      visibleIds("music").forEach(drawCard);
      break;
    case "monthPrev":
      state.cards[target].month=(state.cards[target].month||0)-1;
      drawCard(target);
      break;
    case "monthNext":
      state.cards[target].month=(state.cards[target].month||0)+1;
      drawCard(target);
      break;
    case "today":
      state.cards[target].month=0;
      drawCard(target);
      break;
    case "chat":
      document.querySelector("dialog").showModal();
      break;
    case "taskAdd":
      mode = "edit";
      choose(target);
      $("newTask").focus();
      break;
    case "check":
      modify(() => (tasks[i].done = !tasks[i].done));
      if (mode === "saved") saved = structuredClone(state);
      break;
    case "star":
      modify(() => (tasks[i].star = !tasks[i].star));
      break;
    case "up":
      modify(() => ([tasks[i - 1], tasks[i]] = [tasks[i], tasks[i - 1]]));
      break;
    case "delete":
      modify(() => tasks.splice(i, 1));
      toast("已删除 · Ctrl+Z 可撤销");
      break;
  }
});
desk.oninput = (e) => {
  if (e.target.hasAttribute("data-seek")) {
    player.sec = +e.target.value;
    updateSong();
  }
};
desk.oncontextmenu = (e) => {
  const el = e.target.closest("article");
  if (el && mode === "edit") {
    e.preventDefault();
    choose(el.dataset.id);
  }
};
library.ondragstart = (e) => {
  const mini = e.target.closest("[data-drag]");
  if (mini) e.dataTransfer.setData("application/x-lumi-widget", mini.dataset.drag);
};
desk.ondragover = (e) => {
  if (mode === "edit" && e.dataTransfer.types.includes("application/x-lumi-widget")) e.preventDefault();
};
desk.ondrop = (e) => {
  e.preventDefault();
  const id = e.dataTransfer.getData("application/x-lumi-widget"),
    r = desk.getBoundingClientRect();
  if (!trial && mode === "edit" && Object.hasOwn(types, id))
    add(id, { x: (e.clientX - r.left) / r.width, y: (e.clientY - r.top) / r.height });
};
// 统一用画布局部 CSS 像素计算拖拽和参考线。吸附选最小位移，并排除越界候选。
function align(axis, start, length, span, free) {
  const a = clamp(start, 0, span - length);
  if (free) return a;
  const targets = [0, span / 2, span];
  // 用相邻卡片推导等距落点，支持居中插入和沿已有间距继续排列。
  const gaps = [];
  const rects = drag.peers
    .map((p) => [p[axis], p[axis] + (axis === "x" ? p.w : p.h)])
    .sort((a, b) => a[0] - b[0]);
  for (let i = 1; i < rects.length; i++) {
    const [a, b] = rects[i - 1],
      [c, d] = rects[i],
      gap = c - b;
    if (gap <= 0) continue;
    if (gap >= length) gaps.push([(b + c - length) / 2, b, c]);
    gaps.push([d + gap, d, d + gap], [a - gap - length, a - gap, a]);
  }
  for (const p of drag.peers) {
    const len = axis === "x" ? p.w : p.h;
    targets.push(p[axis], p[axis] + len / 2, p[axis] + len);
  }
  let delta = 7,
    line;
  for (const t of targets)
    for (const offset of [0, length / 2, length]) {
      const d = t - offset - a;
      if (t - offset >= 0 && t - offset <= span - length && Math.abs(d) < Math.abs(delta)) {
        delta = d;
        line = t;
      }
    }
  for (const [pos, left, right] of gaps) {
    if (pos < 0 || pos + length > span || Math.abs(pos - a) >= Math.abs(delta)) continue;
    const mark = document.createElement("i");
    mark.style.cssText =
      axis === "x"
        ? "left:" + left + "px;width:" + (right - left) + "px;top:50%;height:2px"
        : "top:" + left + "px;height:" + (right - left) + "px;left:50%;width:2px";
    $("guides").append(mark);
    return pos;
  }
  if (line === undefined) return a;
  const guide = document.createElement("i");
  guide.style.cssText =
    axis === "x" ? `left:${line}px;height:100%;width:1px` : `top:${line}px;width:100%;height:1px`;
  $("guides").append(guide);
  return a + delta;
}
desk.onpointerdown = (e) => {
  const el = e.target.closest("article");
  if (mode !== "edit" || !el || drag || e.button !== 0 || e.target.closest("input,button:not(.handle)"))
    return;
  const id = el.dataset.id;
  drag = {
    id,
    el,
    pointer: e.pointerId,
    x: e.clientX,
    y: e.clientY,
    r: bounds(el),
    before: structuredClone(state),
    resize: e.target.matches(".handle"),
    peers: [...desk.children].filter((n) => n !== el).map(bounds),
  };
  el.setPointerCapture(e.pointerId);
  el.focus({ preventScroll: true });
};
function move(e) {
  if (!drag || drag.pointer !== e.pointerId) return;
  const { id, r, el } = drag,
    c = state.cards[id],
    dx = e.clientX - drag.x,
    dy = e.clientY - drag.y;
  if (c.locked || (!drag.moved && Math.hypot(dx, dy) < 3)) return;
  drag.moved = true;
  $("guides").replaceChildren();
  if (drag.resize) {
    c.scale = clamp(
      Math.round(
        drag.before.cards[id].scale * (1 + (2 * (dx * r.w + dy * r.h)) / (r.w * r.w + r.h * r.h)),
      ),
      60,
      180,
    );
  } else {
    const w = desk.clientWidth,
      h = desk.clientHeight;
    c.x = (align("x", r.x + dx, r.w, w, e.altKey) + r.w / 2) / w;
    c.y = (align("y", r.y + dy, r.h, h, e.altKey) + r.h / 2) / h;
  }
  position(el, c);
}
function finishDrag(cancel) {
  if (!drag) return;
  const d = drag;
  drag = null;
  $("guides").replaceChildren();
  if (d.el.hasPointerCapture(d.pointer)) d.el.releasePointerCapture(d.pointer);
  if (cancel) state = d.before;
  else {
    selected = d.id;
    record(d.before);
  }
  render();
}
desk.onpointermove = move;
desk.onpointerup = (e) => {
  if (e.pointerId === drag?.pointer) {
    move(e);
    finishDrag(false);
  }
};
desk.onlostpointercapture = desk.onpointercancel = () => finishDrag(true);
document.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog").open || e.isComposing) return;
  if(trial){if(e.key==="Escape")closeTrial(false);return;}
if (drag) {
    if (e.key === "Escape") finishDrag(true);
    return;
  }
  if (e.target.matches("input,select,textarea")) return;
  if (e.key === "Escape") {
    if (mode === "preview") {
      mode = "edit";
      render();
    } else if (mode === "edit") choose("");
    return;
  }
  if (mode !== "edit") return;
  if (e.ctrlKey && ["z", "y"].includes(e.key.toLowerCase())) {
    e.preventDefault();
    if (e.key.toLowerCase() === "z" && !e.shiftKey) historyStep(undo, redo);
    else historyStep(redo, undo);
    return;
  }
  if (e.key === "Enter" && e.target.matches("article")) {
    choose(e.target.dataset.id);
    return;
  }
  const c = state.cards[selected];
  if (!c || c.locked || !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)) return;
  e.preventDefault();
  const step = e.shiftKey ? 10 : 1,
    r = bounds($("card-" + selected));
  modify(() => {
    const w = desk.clientWidth,
      h = desk.clientHeight;
    c.x =
      (clamp(r.x + step * ((e.key === "ArrowRight") - (e.key === "ArrowLeft")), 0, w - r.w) + r.w / 2) /
      w;
    c.y =
      (clamp(r.y + step * ((e.key === "ArrowDown") - (e.key === "ArrowUp")), 0, h - r.h) + r.h / 2) / h;
  });
});
new ResizeObserver(() => {
  if (drag) finishDrag(true);
  Object.keys(state.cards).forEach(drawCard);
}).observe(desk);
setInterval(() => {
  if (document.hidden || drag) return;
  for(const id of visibleIds("clock")) {
    const el = $("card-"+id);
    const tmp = document.createElement("div");
    tmp.innerHTML = content("clock", state.cards[id]);
    if (el.firstChild.outerHTML !== tmp.firstChild.outerHTML) {
      el.firstChild.replaceWith(tmp.firstChild);
      el.children[1].replaceWith(tmp.firstChild);
    }
  }
  if (player.playing && visibleIds("music").length && !desk.querySelector("[data-seek]:active")) {
    if (++player.sec >= 180) skip(1);
    else updateSong();
  }
}, 1000);
render();

let settingsPort;
if (parent !== window && location.search === "?embedded") {
  window.addEventListener("message", event => {
    if (event.source !== parent || !event.ports[0]) return;
    settingsPort = event.ports[0];
    const data = event.data;
    if (data.screens) {
      [state, other.state] = data.screens;
      for (const screen of data.screens)
        for (const id of Object.keys(screen.cards)) sequence = Math.max(sequence, Number(id.split("-")[1]) || 0);
    } else {
      // 首次进入给额外开启的组件分配独立位置，避免在中心叠放。
      const initial = {calendar:[.5,.22], stats:[.5,.76], days:[.26,.5], battery:[.75,.5]};
      for (const [id, [x,y]] of Object.entries(initial)) Object.assign(state.cards[id], {x,y,size:0});
    }
    for (const [id,on] of Object.entries(data.enabled)) state.cards[id].on = on;
    if (Number.isInteger(data.layout)) {
      showPlan("g" + (data.layout % gallery.length));
      closeTrial(true);
    }
    if (data.material) state.global = data.material;
    Object.assign(state.cards.todo, {items:data.todos, hide:data.hideDone});
    if (data.countdown) Object.assign(state.cards.days, {title:data.countdown.title, target:data.countdown.targetDate});
    saved = structuredClone(state);
    other.saved = structuredClone(other.state);
    render();
    if (data.focusCard && state.cards[data.focusCard]) add(data.focusCard);
    settingsPort.postMessage({viewport: innerWidth});
  }, {once:true});
  parent.postMessage("editor-ready", "*");
}
