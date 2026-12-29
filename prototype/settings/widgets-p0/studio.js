"use strict";
const $ = (id) => document.getElementById(id);
const stage = $("stage"),
  world = $("world");
let cards = [
  {
    label: "时钟",
    value: "10:28",
    sub: "12 月 29 日",
    screen: "B",
    x: 2700,
    y: 3300,
    w: 360,
    h: 196,
  },
  {
    label: "天气",
    value: "18°",
    sub: "杭州 · 多云",
    screen: "B",
    x: 7300,
    y: 6700,
    w: 282,
    h: 214,
    dark: true,
  },
  {
    label: "日历",
    value: "29",
    sub: "十二月 / 周二",
    screen: "A",
    x: 7600,
    y: 3200,
    w: 244,
    h: 230,
    locked: true,
  },
];
// 评审页可以把全局选项一起纳入草稿，P0 的卡片数据和快捷键保持不变。
let options = window.widgetDefaults ?? {};
const snapshot = () => ({ cards, options });
let saved = JSON.stringify(snapshot()),
  selected = 0,
  drag,
  screens,
  zoom,
  online = true,
  primary = "A";
const past = [],
  future = [];
const clamp = (v, max) => Math.max(0, Math.min(max, v));
function topology() {
  const i = $("layout").selectedIndex;
  const [a, b] = [
    [1, 1.25],
    [1, 1.5],
    [1.25, 1.5],
    [1, 1.25],
    [1.5, 1.25],
  ][i];
  const A = { id: "A", x: 0, y: 0, w: 1920, h: 1080, d: a, edge: "bottom" };
  const B = {
    id: "B",
    x: [-1920, 1920, 0, 0, -1080][i],
    y: [0, 0, -1080, 1080, 0][i],
    w: i === 4 ? 1080 : 1920,
    h: i === 4 ? 1920 : 1080,
    d: b,
    edge: ["bottom", "left", "top", "right", "left"][i],
  };
  // 虚拟桌面用物理像素，主屏原点随主屏变化。工作区内的尺寸与吸附使用 DIP。
  const origin = online && primary === "B" ? B : A;
  return (online ? [A, B] : [A]).map((s) => {
    const vertical = ["left", "right"].includes(s.edge),
      bar = 62 * s.d;
    const x = s.x - origin.x,
      y = s.y - origin.y;
    return {
      ...s,
      x,
      y,
      bar,
      vertical,
      main: s === origin,
      left: x + (s.edge === "left" ? bar : 0),
      top: y + (s.edge === "top" ? bar : 0),
      width: s.w / s.d - (vertical ? 62 : 0),
      height: s.h / s.d - (vertical ? 0 : 62),
    };
  });
}
function box(el, x, y, w, h, d = 1) {
  Object.assign(el.style, {
    left: x + "px",
    top: y + "px",
    width: w + "px",
    height: h + "px",
    transform: "scale(" + d + ")",
  });
}
function screenFor(c) {
  return screens.find((s) => s.id === c.screen) || screens[0];
}
function position(c, s) {
  return [
    clamp((c.x * s.width) / 10000 - c.w / 2, s.width - c.w),
    clamp((c.y * s.height) / 10000 - c.h / 2, s.height - c.h),
  ];
}
function info(message) {
  const c = cards[selected],
    s = screenFor(c);
  $("name").textContent =
    c.label +
    " · " +
    c.screen +
    " 屏" +
    (s.id !== c.screen ? "（临时显示在 A）" : "");
  $("detail").textContent =
    c.w +
    " × " +
    c.h +
    " DIP　中心 " +
    c.x / 100 +
    "% / " +
    c.y / 100 +
    "%　副本 " +
    (cards.length - 3) +
    "/18";
  $("lock").textContent = c.locked ? "解锁" : "锁定";
  $("copy").disabled = cards.length >= 21;
  $("undo").disabled = !past.length;
  $("redo").disabled = !future.length;
  $("plug").textContent = online ? "断开 B 屏" : "重连 B 屏";
  $("swap").disabled = !online;
  $("status").textContent =
    message ||
    (saved === JSON.stringify(snapshot()) ? "已保存" : "有未保存的更改");
}
function render(message) {
  screens = topology();
  const x = Math.min(...screens.map((s) => s.x)),
    y = Math.min(...screens.map((s) => s.y));
  const w = Math.max(...screens.map((s) => s.x + s.w)) - x,
    h = Math.max(...screens.map((s) => s.y + s.h)) - y;
  zoom = Math.min((stage.clientWidth - 48) / w, (stage.clientHeight - 48) / h);
  box(
    world,
    (stage.clientWidth - w * zoom) / 2 - x * zoom,
    (stage.clientHeight - h * zoom) / 2 - y * zoom,
    w,
    h,
    zoom,
  );
  world.replaceChildren();
  for (const s of screens) {
    const el = document.createElement("div"),
      bar = document.createElement("div");
    el.className = "screen";
    bar.className = "task";
    box(el, s.x, s.y, s.w, s.h);
    box(
      bar,
      s.edge === "right" ? s.w - s.bar : 0,
      s.edge === "bottom" ? s.h - s.bar : 0,
      s.vertical ? s.bar : s.w,
      s.vertical ? s.h : s.bar,
    );
    if (s.vertical) bar.style.writingMode = "vertical-rl";
    bar.textContent =
      s.id + "　" + (s.main ? "主屏" : "副屏") + "　" + s.d * 100 + "%";
    el.append(bar);
    world.append(el);
  }
  cards.forEach((c, i) => {
    const s = screenFor(c),
      [u, v] = position(c, s),
      el = document.createElement("div");
    el.className =
      "card" +
      (c.dark ? " dark" : "") +
      (c.locked ? " locked" : "") +
      (i === selected ? " selected" : "");
    el.dataset.id = i;
    el.innerHTML =
      "<b>" + c.value + "</b>" + c.sub + (c.locked ? " · 已锁" : "");
    box(el, s.left + u * s.d, s.top + v * s.d, c.w, c.h, s.d);
    world.append(el);
  });
  info(message);
  window.updateStudio?.();
}
function commit(next, settings = options) {
  if (
    JSON.stringify({ cards: next, options: settings }) !==
    JSON.stringify(snapshot())
  ) {
    past.push(snapshot());
    options = settings;
    future.length = 0;
    cards = next;
  }
  render();
}
function historyStep(from, to) {
  if (!from.length) return;
  to.push(snapshot());
  ({ cards, options } = from.pop());
  selected = Math.min(selected, cards.length - 1);
  render();
}
function cancel() {
  if (!drag) return;
  const id = drag.id;
  drag = null;
  if (stage.hasPointerCapture(id)) stage.releasePointerCapture(id);
  render("拖动已取消");
}
function point(e) {
  const r = world.getBoundingClientRect();
  return [(e.clientX - r.left) / zoom, (e.clientY - r.top) / zoom];
}
stage.onpointerdown = (e) => {
  const el = e.target.closest(".card");
  if (!el || drag || e.button !== 0) return;
  selected = Number(el.dataset.id);
  world.querySelector(".selected").classList.remove("selected");
  el.classList.add("selected");
  info();
  window.updateStudio?.();
  if (cards[selected].locked) return;
  const r = el.getBoundingClientRect();
  drag = {
    id: e.pointerId,
    el,
    x: e.clientX,
    y: e.clientY,
    fx: (e.clientX - r.left) / r.width,
    fy: (e.clientY - r.top) / r.height,
  };
  stage.setPointerCapture(e.pointerId);
};
function snap(v, size, extent, peers) {
  const targets = [12, extent - size - 12, (extent - size) / 2];
  for (const [p, n] of peers)
    targets.push(p, p + n - size, p - size - 12, p + n + 12);
  let delta = Infinity;
  for (const t of targets) if (Math.abs(t - v) < Math.abs(delta)) delta = t - v;
  return clamp(v + (Math.abs(delta) <= 10 ? delta : 0), extent - size);
}
function move(e) {
  if (e.pointerId !== drag?.id) return;
  if (!drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 3)
    return;
  drag.moved = true;
  const [x, y] = point(e),
    c = cards[selected];
  const s = screens.find(
    (m) => x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h,
  );
  drag.next = null;
  if (!s) {
    info("屏幕外松手将取消");
    return;
  }
  // 仅移动预览，跨接缝时保留相对抓取点。最终落位才限制在目标工作区。
  const u = (x - s.left) / s.d - c.w * drag.fx,
    v = (y - s.top) / s.d - c.h * drag.fy;
  const peers = cards
    .filter((p) => p !== c && screenFor(p) === s)
    .map((p) => [...position(p, s), p.w, p.h]);
  const a = snap(
    u,
    c.w,
    s.width,
    peers.map((p) => [p[0], p[2]]),
  );
  const b = snap(
    v,
    c.h,
    s.height,
    peers.map((p) => [p[1], p[3]]),
  );
  drag.el.classList.add("dragging");
  box(drag.el, s.left + u * s.d, s.top + v * s.d, c.w, c.h, s.d);
  drag.next = {
    ...c,
    screen: s.id,
    x: Math.round(((a + c.w / 2) * 10000) / s.width),
    y: Math.round(((b + c.h / 2) * 10000) / s.height),
  };
  info(
    "松开放到 " +
      s.id +
      " 屏 · " +
      Math.round(a) +
      ", " +
      Math.round(b) +
      " DIP",
  );
}
stage.onpointermove = move;
stage.onpointerup = (e) => {
  if (e.pointerId !== drag?.id) return;
  move(e);
  const next = drag.next;
  drag = null;
  if (next) commit(cards.with(selected, next));
  else render();
};
stage.onpointercancel = stage.onlostpointercapture = (e) => {
  if (e.pointerId === drag?.id) cancel();
};
window.onblur = cancel;
window.onresize = () => {
  cancel();
  render();
};
$("layout").onchange = () => {
  cancel();
  render();
};
$("swap").onclick = () => {
  cancel();
  primary = primary === "A" ? "B" : "A";
  render();
};
$("plug").onclick = () => {
  cancel();
  online = !online;
  render(online ? "已按草稿恢复 B 屏" : "B 屏已断开，临时位置不会保存");
};
$("undo").onclick = () => historyStep(past, future);
$("redo").onclick = () => historyStep(future, past);
$("save").onclick = () => {
  saved = JSON.stringify(snapshot());
  info();
};
$("restart").onclick = () => {
  ({ cards, options } = JSON.parse(saved));
  selected = 0;
  past.length = future.length = 0;
  render();
};
for (const [id, key] of [
  ["lock", "locked"],
  ["tone", "dark"],
])
  $(id).onclick = () => {
    const c = cards[selected];
    commit(cards.with(selected, { ...c, [key]: !c[key] }));
  };
$("copy").onclick = () => {
  const c = cards[selected],
    offset = (v) => (v > 6500 ? v - 2300 : v + 2300);
  selected = cards.length;
  commit([...cards, { ...c, x: offset(c.x), y: offset(c.y), locked: false }]);
};
window.onkeydown = (e) => {
  if (e.key === "Escape") cancel();
  if (e.code === "KeyD" && !e.repeat && !e.ctrlKey && !e.altKey)
    $("plug").click();
  if (drag && (e.key === "Enter" || e.key === " ")) e.preventDefault();
  if (!drag && e.ctrlKey && ["KeyZ", "KeyY"].includes(e.code)) {
    e.preventDefault();
    $(e.code === "KeyZ" ? "undo" : "redo").click();
  }
};
render();
