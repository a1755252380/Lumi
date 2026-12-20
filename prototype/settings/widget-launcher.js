"use strict";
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
function widgetSwitches() {
  return card(
    row(
      bar("<b>桌面小组件</b>", toggle("16.1", "桌面小组件")),
      button("编辑桌面", "editDesktop", "primary", !v["16.1"]),
    ),
    '<div class="widgetSwitches">' +
      widgetOptions.map(([, label, k]) => row(label, toggle(k, label))).join("") +
      "</div>",
  );
}
// file:// 下源为 null。只接受本次创建的沙盒窗口，并通过临时通道交换模拟配置。
function editDesktop() {
  if (!v["16.1"] || $("iframe#desktopEditor")) return;
  const frame = document.createElement("iframe");
  frame.id = "desktopEditor";
  frame.title = "桌面小组件编辑器";
  frame.setAttribute("sandbox", "allow-scripts");
  frame.src = "widgets-v2/index.html";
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
      { state: v.editorState, enabled: Object.fromEntries(widgetOptions.map(([id, , k]) => [id, !!v[k]])) },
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
    v.editorState = data;
    for (const [id, , k] of widgetOptions) v[k] = +data.widgets[id].enabled;
    render();
    $('[data-action="editDesktop"]').focus({ preventScroll: true });
    toast("本次预览已更新");
  };
  window.addEventListener("message", ready);
  $("main").inert = $("aside").inert = true;
  document.body.append(frame);
  frame.focus();
}
