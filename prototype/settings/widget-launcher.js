"use strict";
const widgetEditorUrl = new URL(currentSettings ? "widgets-v3/index.html?embedded" : "widgets-v2/index.html", document.currentScript.src);
const widgetOptions = [
  ["clock", "艺术时钟", "16.5"],
  ["calendar", "极简日历", "calendarOn"],
  ["weather", "天气预报", "weatherOn"],
  ["hardware", "硬件监控", "16.17"],
  ["music", "音乐唱片", "16.13"],
  ["countdown", "倒数日", "16.21"],
  ["battery", "外设电量", "batteryOn"],
  ["todo", "待办事项", "todoOn"],
];
if (currentSettings) widgetOptions.push(["friend", "陪伴聊天", "friendOn"]);
function widgetSwitches() {
  return card(
    row(
      bar("<b>桌面小组件</b>", toggle("16.1", "桌面小组件")),
      button("编辑桌面", "editDesktop", "primary", !v["16.1"]),
    ),
    currentSettings && v.editorBackup ? row("上次编辑前的布局", button("恢复布局", "restoreDesktop")) : "",
    '<div class="widgetSwitches">' +
      widgetOptions.map(([, label, k]) => row(label, toggle(k, label))).join("") +
      "</div>",
  );
}
// file:// 下源为 null。只接受本次创建的编辑器窗口，并通过临时通道交换模拟配置。
function editDesktop(focusCard) {
  if (!v["16.1"] || $("iframe#desktopEditor")) return;
  const frame = document.createElement("iframe");
  frame.id = "desktopEditor";
  frame.title = "桌面小组件编辑器";
  // Edge 的 file:// 沙盒会阻止 V3 加载本地脚本和样式。V3 仅加载固定的第一方页面，
  // 由页面 CSP 禁止网络连接，旧版单文件编辑器继续使用原沙盒。
  if (!currentSettings) frame.setAttribute("sandbox", "allow-scripts");
  frame.src = widgetEditorUrl.href;
  const { port1, port2 } = new MessageChannel();
  const focus = document.activeElement;
  const close = () => {
    window.removeEventListener("message", ready);
    port1.close();
    frame.remove();
    $("main").inert = $("aside").inert = false;
    if (focus?.isConnected) focus.focus({ preventScroll: true });
  };
  function ready(e) {
    if (e.source !== frame.contentWindow || e.data !== "editor-ready") return;
    window.removeEventListener("message", ready);
    e.source.postMessage(
      currentSettings ? {...studioInput(), focusCard} : { state: v.editorState, enabled: enabledWidgets() },
      "*",
      [port2],
    );
  }
  port1.onmessage = ({ data }) => {
    // Edge 在隔离的本地子窗口中有时按设备像素报告视口，用两侧实际宽度校准。
    if (data?.viewport) {
      const factor = frame.clientWidth / data.viewport;
      const correction = Math.abs(factor - 1) < 0.01 ? 1 : factor;
      frame.style.width = 100 * correction + "vw";
      frame.style.height = 100 * correction + "vh";
      return;
    }
    close();
    if (!data) return;
    if (currentSettings) {
      if (!data.screens?.[0]?.cards || !data.screens[1]?.cards) return toast("布局无效，已保留原配置");
      v.editorBackup = {editorState: v.editorState, enabled: enabledWidgets(), material:v.studioMaterial, layout:v.recommendedLayout};
      v.editorState = data.screens;
      delete v.recommendedLayout;
      v.studioMaterial = data.screens[0].global;
      const cards = data.screens[0].cards;
      for (const [id, , key] of widgetOptions) v[key] = +cards[studioId(id)].on;
      const daily = currentDaily();
      daily.todos = cards.todo.items.map(item => ({...item, id: item.id ?? daily.nextId++}));
      daily.todoHideDone = !!cards.todo.hide;
      const active = daily.countdownItems[daily.countdownActiveIndex];
      if (active) Object.assign(active, {title: cards.days.title, targetDate: cards.days.target});
    } else {
      v.editorState = data;
      for (const [id, , k] of widgetOptions) v[k] = +data.widgets[id].enabled;
    }
    render();
    $('[data-action="editDesktop"]')?.focus({ preventScroll: true });
    toast("本次预览已更新");
  };
  window.addEventListener("message", ready);
  $("main").inert = $("aside").inert = true;
  document.body.append(frame);
  frame.focus();
}

function enabledWidgets() {
  return Object.fromEntries(widgetOptions.map(([id, , key]) => [id, !!v[key]]));
}
function studioId(id) {
  return {hardware: "stats", countdown: "days"}[id] || id;
}
function currentDaily() {
  return v.daily ??= dailyData.createInitialState();
}
function studioInput() {
  const daily = currentDaily();
  return {
    screens: v.editorState,
    enabled: Object.fromEntries(widgetOptions.map(([id, , key]) => [studioId(id), !!v[key]])),
    todos: daily.todos, hideDone: daily.todoHideDone,
    countdown: daily.countdownItems[daily.countdownActiveIndex],
    material: v.studioMaterial, layout: v.recommendedLayout,
  };
}
function restoreDesktop() {
  return confirmAction("恢复上次布局", () => {
    v.editorState = v.editorBackup.editorState;
    v.studioMaterial = v.editorBackup.material;
    v.recommendedLayout = v.editorBackup.layout;
    for (const [id, , key] of widgetOptions) v[key] = +v.editorBackup.enabled[id];
    delete v.editorBackup;
  }, "恢复两块屏幕的布局和组件开关，保留当前待办与倒数日。");
}
function mountDailyTools() {
  const frame = $("#dailyTools");
  const channel = new MessageChannel();
  const daily = currentDaily();
  Object.assign(daily, {
    widgetsEnabled: !!v["16.1"], countdownEnabled: !!v["16.21"], todoEnabled: !!v.todoOn,
    dark: document.documentElement.classList.contains("dark"),
    viewport: innerWidth < 1100 ? "860x610" : "1260x760",
  });
  channel.port1.onmessage = ({data}) => {
    if (!frame.isConnected) return;
    if (["todo", "countdown"].includes(data?.edit)) {
      if (!v["16.1"]) return toast("请先开启桌面组件");
      return editDesktop(studioId(data.edit));
    }
    if (!Array.isArray(data?.todos)) return;
    v.daily = data;
    v["16.1"] = +data.widgetsEnabled;
    v["16.21"] = +data.countdownEnabled;
    v.todoOn = +data.todoEnabled;
  };
  frame.onload = () => frame.contentWindow.postMessage(daily, "*", [channel.port2]);
  frame.src = "daily-tools-v1.html?embedded";
}
