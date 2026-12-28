"use strict";
const $ = (s) => document.querySelector(s),
  article = $("article"),
  modal = $("dialog"),
  statusBox = $("output");
const esc = (s) =>
  String(s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
const range = (start, end) => Array.from({ length: end - start }, (_, i) => start + i);
const defaults = {
  theme: 0,
  accent: 0,
  "0.0": 260,
  0.1: 100,
  0.2: 260,
  0.3: 2500,
  0.5: 1,
  0.6: 1,
  0.8: 10,
  0.12: 4,
  1.6: 512,
  1.7: 236,
  1.13: 12,
  1.14: 14,
  1.15: 14,
  1.21: 2,
  2.6: 64,
  "3.0": 1,
  3.1: 1,
  3.3: 2,
  3.4: 1,
  3.6: 3,
  "3.10": "#181818",
  3.11: 40,
  3.13: 100,
  3.14: 500,
  3.15: 3,
  3.29: "#2B4C7E",
  "9.0": 1,
  9.2: 300,
  4.11: 48,
  4.13: 1,
  4.14: 120,
  "5.0": "Alt+1",
  5.1: "Alt+2",
  "15.0": "Alt+L",
  globalDock: 1,
  city: "上海",
  interval: 30,
  themeView: 2,
  sources: [0],
  slots: ["搭子", "音乐", "置物", "设备音频", "额度", "天气", "邮箱", "扩展"],
  left: ["自动外设"],
  right: ["自动外设"],
  rules: [],
  mail: [],
  quota: ["Codex #1", "Codex #2"],
  dockNames: ["Dock 1"],
  plugins: ["开机启动管理", "摸鱼搭子", "译影"],
  people: ["默认", ...presets],
};
for (const [p, a] of [
  [0, [11, 13, 14, 15, 16]],
  [1, [0, 8, 9, 10, 11, 19, 20, 22, 23, 35]],
  [2, [0, 3, 5, 15]],
  [4, [0]],
  [6, [1]],
  [8, [3, 4]],
  [10, [5, 6]],
])
  for (const i of a) defaults[p + "." + i] = 1;
let v = structuredClone(defaults),
  g = 0,
  t = 0,
  p = 1,
  s = 0,
  recording = "",
  pending,
  toastTimer;
const themeNames = ["跟随系统", "浅色", "深色"],
  palette = ["#9380ed", "#5b9bf8", "#4cc38a", "#e5a055"];
// 页面与字段编号沿用 pages.rs。Dock 按容器分开，音频快捷键共用同一份值。
const key = (i) =>
  p === 4 ? "4." + (v.dock || 0) + "." + i : p === 15 && i > 0 ? "5." + (i - 1) : p + "." + i;
const val = (i) => v[key(i)] ?? defaults[p + "." + i] ?? (fields[p][i][2] === "slider" ? fields[p][i][3] : 0);
function toast(message) {
  clearTimeout(toastTimer);
  (modal.open ? modal : document.body).append(statusBox);
  statusBox.textContent = message;
  statusBox.hidden = false;
  toastTimer = setTimeout(() => (statusBox.hidden = true), 2400);
}
const button = (text, action, cls = "", disabled = false) =>
  `<button class="${cls}" data-action="${esc(action)}" ${disabled ? "disabled" : ""}>${text}</button>`;
const row = (label, control = "", hint = "") =>
  `<div class="row"><span>${label}${hint ? '<span class="help" tabindex="0" title="' + esc(hint) + '">ⓘ</span>' : ""}</span>${control}</div>`;
const card = (...a) => "<section>" + a.join("") + "</section>";
const title = (l) => '<div class="title">' + l + "</div>";
const bar = (...a) => '<div class="bar">' + a.join("") + "</div>";
const toggle = (k, label, on = v[k]) =>
  `<button role="switch" aria-label="${esc(label)}" aria-checked="${!!on}" data-action="toggle:${k}" class="switch ${on ? "on" : ""}"></button>`;
const sw = (k, l) => row(l, toggle(k, l));
const seg = (k, labels, n = v[k] || 0, width = labels.length * 66 + 6) =>
  `<div class="segment" style="width:${width}px">${labels.map((l, i) => button(esc(l), "set:" + k + ":" + i, i === n ? "on" : "")).join("")}</div>`;
const select = (k, labels, n = v[k] || 0, label = k) =>
  `<select aria-label="${esc(label)}" data-key="${k}">${labels.map((l, i) => '<option value="' + i + '" ' + (n === i ? "selected" : "") + ">" + esc(l) + "</option>").join("")}</select>`;
const input = (k, ph = "", type = "text", value = v[k] ?? "") =>
  `<input data-key="${k}" type="${type}" aria-label="${esc(ph || k)}" autocomplete="off" value="${esc(value)}" placeholder="${esc(ph)}">`;
const form = (k, l, ph = "", type = "text") =>
  "<label>" +
  l +
  (type === "area"
    ? '<textarea data-key="' + k + '">' + esc(v[k]) + "</textarea>"
    : input(k, ph || l, type)) +
  "</label>";
const grid = (l, items) =>
  '<div class="pad"><b>' + l + '</b><div class="grid">' + items.join("") + "</div></div>";
const format = (n, u) =>
  u === "decimal" ? (n / 100).toFixed(2) : u === "tenths_px" ? n / 10 + " px" : n + u;
function field(i, mode = "", override = "") {
  if (typeof i !== "number") return i || "";
  const [name, hint, kind, a, b, c, u] = fields[p][i],
    l = override || name,
    k = key(i),
    n = val(i);
  let ctl;
  switch (kind) {
    case "section":
      return title(l);
    case "toggle":
      ctl = toggle(k, l, n);
      break;
    case "slider":
      ctl = `<div class="slide"><input aria-label="${l}" type="range" min="${a}" max="${b}" step="${c}" value="${n}" data-key="${k}" data-unit="${u}"><b>${format(n, u)}</b></div>`;
      break;
    case "select":
      if (k === "1.4") return val(3) === 0 ? row("顶部刘海造型", toggle("notch", "顶部刘海造型", !n)) : "";
      if (a.length === 1) ctl = button(a[0], "preset:" + i);
      else if (mode === "grid" || (a.length > 4 && mode !== "drop"))
        return grid(
          l,
          a.map((x, j) =>
            button(
              (k === "1.3"
                ? '<i class="screen edge e' + j + '"></i>'
                : mode === "grid"
                  ? '<i class="screen" style="background:' +
                    ["#becbdf", "#d9e8ff", "#2c2f3a", "#818797", "#9380ed", "#4cc38a", "var(--wall)"][j % 7] +
                    '"></i>'
                  : "") + x,
              "set:" + k + ":" + j,
              (k === "2.1" ? v.sources.includes(j) : j === n) ? "on" : "",
            ),
          ),
        );
      else
        ctl =
          mode === "drop"
            ? select(k, a, n, l)
            : seg(
                k,
                a,
                n,
                typeof mode === "number"
                  ? mode
                  : Math.max(a.length * 66 + 6, Math.max(...a.map((x) => x.length)) * 14 * a.length + 16),
              );
      break;
    case "hotkey":
      ctl = button(recording === k ? "请按下组合键" : esc(n), "record:" + k);
      break;
    case "standbyicon":
      ctl = select(
        k,
        ["无", "自动外设", "AI 额度", ...(v.scanned ? ["无线鼠标", "蓝牙耳机（离线）"] : [])],
        v[k] ?? 1,
        l,
      );
      break;
    case "taskbartext":
      ctl = input(k, hint || name);
      break;
    case "info":
      return row(l + prototypeVersion);
    default:
      ctl = button(kind === "resetall" ? "恢复主配置" : "打开", kind, kind === "resetall" ? "danger" : "");
  }
  return row(l, ctl, hint);
}
const list = (...idx) => card(...idx.map((i) => field(i)));
function closeDialog() {
  clearTimeout(toastTimer);
  statusBox.hidden = true;
  document.body.append(statusBox);
  modal.close();
  modal.innerHTML = "";
}
function popup(name, body, actions = "", style = "") {
  closeDialog();
  modal.className = style;
  modal.innerHTML =
    bar("<h3>" + esc(name) + "</h3>", button("×", "dismiss")) +
    body +
    (actions ? '<div class="tools">' + actions + "</div>" : "");
  modal.showModal();
}
function confirmAction(name, fn, msg = "此操作只影响本次预览中的模拟数据。") {
  pending = fn;
  popup(name, "<p>" + esc(msg) + "</p>", button("取消", "dismiss") + button("确认", "confirm", "primary"));
}
function restore(indices) {
  for (const i of indices) {
    const k = key(i);
    if (k in defaults) v[k] = defaults[k];
    else delete v[k];
  }
}
