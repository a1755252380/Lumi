"use strict";

// 旧专项页使用原来的六组索引。仅在主入口按 main.slint 的次序装配导航。
const [islandGroup, desktopGroup, deviceGroup, dailyGroup, aiGroup, preferenceGroup] = groups;
desktopGroup[2].push(["桌面歌词", 19, 0]);
groups.splice(0, groups.length,
  islandGroup,
  ["轻语", "M21 11a9 9 0 0 1-13 8L3 21l1-5a9 9 0 1 1 17-5Z", [["轻语", 18, 0]]],
  ["桌面美学", desktopGroup[1], desktopGroup[2]],
  ["外设声场", deviceGroup[1], deviceGroup[2]],
  ["日常管家", dailyGroup[1], dailyGroup[2]],
  ["智脑", aiGroup[1], aiGroup[2]],
  ["偏好", preferenceGroup[1], preferenceGroup[2]],
);
fields[18] = [];
fields[19] = [];

function renderCurrentFrame() {
  updateFinish();
  const core = groups[g];
  const extension = p === 11;
  const name = core ? core[0] : extension ? "扩展中心" : v.plugins[v.plugin];
  const tabs = core ? core[2].map(([label]) => label) :
    extension ? ["插件市场", "已安装"] : ["管理面板", "参数配置"];
  const sidebar = $("aside");
  const scroll = sidebar.querySelector(".plugins")?.scrollTop || 0;
  sidebar.innerHTML =
    '<div class="brand"><img src="../../assets/icons/lumi-mascot-color.svg" width="48" height="48" alt="">' +
    '<div>Lumi 微光<small>Desktop Companion</small></div></div><nav><b>核心</b>' +
    groups.map(([label, icon], index) =>
      button(svg(icon) + label, "nav:" + index + ":0", g === index ? "on" : "")
    ).join("") +
    '</nav><hr><nav class="plugins"><b>拓展</b>' +
    button(svg(boxes) + "扩展中心", "nav:" + groups.length + ":0", extension ? "on" : "") +
    v.plugins.map((plugin, index) =>
      button(svg(boxes) + esc(plugin), "plugin:" + index, p === 12 && v.plugin === index ? "on" : "")
    ).join("") +
    "</nav><hr><footer>" +
    button(svg("M12 3A9 9 0 1 0 21 12A9 9 0 0 1 12 3Z") + themeNames[v.theme], "cycle") +
    '<button data-action="external" aria-label="配置目录" title="配置目录">' +
    svg("M2 6H9L11 8H22V19H2Z") + "</button></footer>";
  $(".plugins").scrollTop = scroll;
  $(".plugins .on")?.scrollIntoView({block: "nearest"});

  // 市场排在左侧，底层沿用已安装 0、市场 1 的状态值。
  const strip = tabs.length > 1 ? '<div class="segment">' + tabs.map((label, index) => {
    const tab = extension ? 1 - index : index;
    return button(label, "set:tabs:" + tab, t === tab ? "on" : "");
  }).join("") + "</div>" : "";
  $("header").innerHTML =
    "<strong>" + svg(core ? core[1] : boxes) + esc(name) + "</strong>" +
    '<div class="tools">' + toolbar() + '</div><div class="win">' +
    button("−", "minimize") + button("□", "maximize") + button("×", "close") +
    "</div>" + strip;
  $("header .segment .on")?.scrollIntoView({block: "nearest", inline: "nearest"});
}

// 模拟已安装插件清单。切换插件安装状态后，保留原来的改键记录。
const pluginBindings = [
  ["摸鱼搭子", "boss", "摸鱼老板键", "Ctrl+Shift+B"],
  ["摸鱼搭子", "restore", "恢复原样", "Ctrl+Shift+R"],
  ["摸鱼搭子", "pause", "暂停/恢复望风", "Ctrl+Shift+P"],
  ["译影", "snap", "截图提字与翻译", "Alt+S"],
  ["译影", "quick_translate", "输入快译浮窗", "Alt+T"],
];

function activeBindings() {
  return pluginBindings.filter(([plugin]) => v.plugins.includes(plugin));
}

function shortcutConflict(key, value) {
  const bindings = activeBindings().map(([, id, , fallback]) => [id, v[id] ?? fallback]);
  for (const id of ["15.0", "5.0", "5.1"]) bindings.push([id, v[id]]);
  return bindings.some(([id, shortcut]) => id !== key && shortcut === value);
}

function hotkeysPage() {
  const core = list(title("核心快捷键"), 0, 1, 2);
  const rows = activeBindings().map(([plugin, id, label, fallback]) => {
    const shortcut = v[id] ?? fallback;
    return row(plugin + " · " + label, bar(
      button(recording === id ? "请按下组合键" : esc(shortcut || "未绑定"), "record:" + id),
      id in v ? button("恢复默认", "resetPluginHotkey:" + id) : "",
      shortcut ? button("解绑", "clearPluginHotkey:" + id) : "",
    ));
  });
  return rows.length ? core + card(title("插件快捷键"), ...rows) : core;
}
