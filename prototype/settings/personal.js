"use strict";
// 外观预览只保留视觉参数，不复制账户、布局或模块开关。
const looks = [
  ["液态极简白", "#669cdb", "#fff1dc", "#5077ac", "#14375a", 1, 1, 1, 22, 62, 45],
  ["黑曜暗夜", "#111933", "#917db5", "#423e75", "#111629", 2, 0, 3, 16, 32, 70],
  ["赛博霓虹", "#241356", "#ff7cba", "#8646c8", "#1e1550", 2, 0, 4, 26, 56, 80],
  ["奶油森系", "#83b9ad", "#ffedbf", "#57867d", "#163e42", 1, 2, 2, 24, 38, 40],
  ["macOS Studio", "#6d8fe2", "#f8bcdc", "#685aa8", "#1f285c", 1, 1, 1, 20, 50, 65],
];

Object.assign(defaults, {
  look: 1,
  dockLook: 1,
  widgetLook: 1,
  scopeApp: 1,
  scopeDock: 1,
  scopeIsland: 1,
  scopeWidget: 1,
  16.1: 1,
  16.3: 1,
  16.5: 1,
  "16.13":1,"16.17":1,"16.21":1, calendarOn:1, weatherOn:1,batteryOn:1,todoOn:1,
  16.7: 50,
  16.8: 24,
  16.9: 100,
  16.11: 1,
  16.14: 18,
  16.15: 76,
  16.18: 82,
  16.19: 76,
  16.22: 82,
  16.23: 24,
  4.1: 3,
  4.3: 50,
  4.16: 32,
  4.17: 70,
  4.18: 16,
  4.24: 1,
});
Object.assign(v, structuredClone(defaults));

function wallpaper(i, id) {
  const [, sky, glow, hills, base] = looks[i];
  const sun = [640, 690, 310, 420, 365, 680, 430, 620][i];
  const stars = [1, 2].includes(i)
    ? range(1, 65)
        .map(
          (n) =>
            `<circle cx="${(n * 173) % 1000}" cy="${(n * n * 31) % 133}" r="${(n % 3) * 0.35 + 0.35}" fill="white" opacity=".66"/>`,
        )
        .join("")
    : "";
  return `<svg class="vista" aria-hidden="true" viewBox="0 0 1000 300" preserveAspectRatio="xMidYMid slice">
    <defs><linearGradient id="sky${id}" x2="0" y2="1"><stop stop-color="${sky}"/><stop offset=".68" stop-color="${glow}"/><stop offset="1" stop-color="${hills}"/></linearGradient>
    <radialGradient id="sun${id}"><stop stop-color="#fff5ce" stop-opacity=".7"/><stop offset="1" stop-color="${glow}" stop-opacity="0"/></radialGradient></defs>
    <rect width="1000" height="300" fill="url(#sky${id})"/>${stars}
    <circle cx="${sun}" cy="112" r="115" fill="url(#sun${id})"/><circle cx="${sun}" cy="112" r="24" fill="#fff8db"/>
    <g fill="${hills}" transform="${i % 2 ? "translate(1000 0) scale(-1 1)" : ""}">
    <path opacity=".37" d="M0 62 L80 99 146 73 260 132 328 109 377 141 462 120 570 164 702 128 803 167 1000 100V300H0Z"/>
    <path opacity=".65" d="M0 123L100 91 172 137 229 118 310 155 345 149 511 190 687 154 754 163 882 107 1000 134V300H0Z"/>
    <path d="M0 100Q180 183 228 163T525 206Q775 157 829 163T1000 126V300H0Z"/>
    <path fill="${base}" opacity=".56" d="M0 175Q110 132 255 199T611 209Q800 180 1000 145V300H0Z"/>
    <path fill="${base}" d="M0 151Q140 200 230 209T450 262Q650 251 789 202T1000 175V300H0Z"/></g></svg>`;
}
function materialValues(i) {
  const a = looks[i];
  return { 1: a[7], 16: a[9], 17: a[10], 18: a[8], 24: 1, shine: +(i !== 1) };
}
function setMaterial(d, i, custom) {
  for (const [k, n] of Object.entries({ ...materialValues(i), custom: +custom })) v["4." + d + "." + k] = n;
}
function customize() {
  setMaterial(v.dock || 0, v.dockLook, true);
  render();
}
function dockSample(m) {
  const icons = [
    "M4 6H10L12 8H20V18H4Z",
    "M6 17L12 5L18 17M9 13H15",
    "M4 12L10 18L20 6",
    "M9 17V7L19 5V15M9 17a3 2 0 1 1-3-2H9M19 15a3 2 0 1 1-3-2H19",
    "M12 4L20 9V16L12 20L4 16V9ZM4 9L12 13L20 9M12 13V20",
    "M5 12H19M12 5V19",
  ];
  const fill = ["transparent", "#fff", "#e7eaff", "#1b2036", "#9c8efc", "#78dfda", "#313755"][m[1]];
  return (
    `<div class="sampleDock mat${m[1]}" style="--glass:${fill};--opacity:${100 - m[16]}%;--round:${m[18]}px;--blur:${m[1] && m[24] ? m[17] * 0.2 : 0}px;--edge:${m[1] && m.shine ? ".85" : ".22"}">` +
    icons
      .map(
        (path, i) =>
          `<i style="background:${["#408bf4", "#7557dc", "#31b997", "#f35071", "#25283b", "#ffffff32"][i]}">${svg(path)}</i>`,
      )
      .join("") +
    "</div>"
  );
}
function currentMaterial(d = v.dock || 0) {
  if (!v["4." + d + ".custom"]) return materialValues(v.dockLook);
  return Object.fromEntries(
    Object.entries(materialValues(v.dockLook)).map(([k, n]) => [k, v["4." + d + "." + k] ?? n]),
  );
}
function scene() {

  const i = p === 4 ? v.dockLook : v.look;
  const m =
    p === 4 || !v.scopeDock || (v["4." + (v.dock || 0) + ".custom"] && !v.overrideDock)
      ? currentMaterial()
      : materialValues(i);
  const islandLight = v.scopeIsland ? looks[i][5] === 1 : v["1.2"] === 2;
  return (
    wallpaper(i, "hero") +
    (p === 4
      ? ""
      : `<span class="miniIsland ${islandLight ? "pale" : ""}">• ᴗ •</span><div class="miniClock" style="color:${clockColor(v.scopeWidget ? i : v.widgetLook)}">10:08<small>星期日　12 月 20 日</small></div>`) +
    dockSample(m)
  );
}
function refreshScene() {
  if ($(".mapScreens")) $(".mapScreens").outerHTML = dockCanvas();
  if ($(".scene")) $(".scene").innerHTML = scene();
}
function stageScene() {
  return '<div class="scene">' + scene() + "</div>";
}
function themeCenter() {
  if (currentSettings) return themeGallery();
  const custom = v.dockNames.filter((_, i) => v["4." + i + ".custom"]).length;
  const pending = lookChanges();
  return (
    '<div class="lookHead"><strong>桌面主题</strong><span>选择主题预览效果，应用后生效</span>' +
    (v.undoLook ? button("撤销上次应用", "undoLook", "ghost") : "") +
    "</div>" +
    '<div class="lookShelf">' +
    looks
      .map(([name], i) =>
        button(
          wallpaper(i, i) + "<span>" + name + "</span>",
          "set:look:" + i,
          "lookTile " + (i === v.look ? "chosen" : ""),
        ),
      )
      .join("") +
    "</div>" +
    '<div class="themeGrid"><section>' +
    stageScene() +
    row(
      "<b>" + looks[v.look][0] + '</b>　<span class="subtle">示意壁纸</span>',
      button("应用主题", "applyLook", "primary", !Object.keys(pending).length),
    ) +
    "</section>" +
    card(
      title("应用范围"),
      sw("scopeApp", "设置中心配色"),
      sw("scopeIsland", "灵动岛配色"),
      sw("scopeDock", "Dock 材质"),
      custom && v.scopeDock ? sw("overrideDock", "覆盖独立材质（" + custom + "）") : "",

    ) +
    "</div>" +
    '<div class="fine">保留当前壁纸、桌面布局、组件开关和任务栏设置。' +
    (custom && !v.overrideDock ? "已保护 " + custom + " 个独立 Dock。" : "") +
    "</div>" +
    widgetSwitches()
  );
}
function lookChanges() {
  const changes = {},
    i = v.look;
  if (currentSettings) Object.assign(changes, themeExtras(i));
  if (v.scopeApp) Object.assign(changes, { theme: looks[i][5], accent: looks[i][6] });
  if (v.scopeIsland) changes["1.2"] = looks[i][5] === 1 ? 2 : 1;

  if (v.scopeDock) {
    changes.dockLook = i;
    v.dockNames.forEach((_, d) => {
      if (!v["4." + d + ".custom"] || v.overrideDock)
        for (const [k, n] of Object.entries({ ...materialValues(i), custom: 0 }))
          changes["4." + d + "." + k] = n;
    });
  }
  return Object.fromEntries(Object.entries(changes).filter(([k, n]) => v[k] !== n));
}
function applyLook() {
  const changes = lookChanges();
  if (!Object.keys(changes).length) return;
  v.previousLook = v.appliedLook ?? v.dockLook;
  v.appliedLook = v.look;
  v.undoLook = Object.entries(changes).map(([k, n]) => [k, v[k], n]);
  Object.assign(v, changes, { overrideDock: 0 });
  render();
  toast("已应用「" + looks[v.look][0] + "」");
}
function undoLook() {
  for (const [k, old, n] of v.undoLook)
    if (v[k] === n) {
      if (old === undefined) delete v[k];
      else v[k] = old;
    }
  v.look = v.appliedLook = v.previousLook;
  delete v.undoLook;
  render();
  toast("已撤销上次主题应用");
}

function dockPage() {
  const active = v.dock || 0;
  const activeEdge = v["4." + active + ".2"] ?? 0;
  const activeDisplay = v["4." + active + ".display"] ?? 0;
  const activeVis = v["4." + active + ".4"] ?? 0;
  const displayNames = ["跟随主屏", "主屏幕", "显示器 2"];
  const activeSummary = v.dockNames.length
    ? [
        v.dockNames[active] || "Dock 1",
        displayNames[activeDisplay] || "跟随主屏",
        fields[4][2][3][activeEdge],
        fields[4][4][3][activeVis],
        "点击切换",
      ].join(" · ")
    : "暂无容器";
  const chips = v.dockNames.length
    ? '<div class="dockChips">' +
      v.dockNames
        .map((name, d) => {
          const edge = v["4." + d + ".2"] ?? 0;
          return button(
            "<i></i>" + esc(name) + " · " + fields[4][2][3][edge],
            "set:dock:" + d,
            "dockChip " + (d === active ? "current" : ""),
          );
        })
        .join("") +
      "</div>"
    : "";
  const unifiedHeader = card(
    row(
      bar(
        "<b>桌面布局模拟画布</b>",
        '<span class="dockCountBadge">共 ' + v.dockNames.length + " 个容器</span>",
      ),
      '<span class="subtle">' + esc(activeSummary) + "</span>",
    ),
    '<div class="dockCanvasBody">' + dockCanvas() + chips + "</div>",
    ...(v.dockNames.length
      ? [
          row(
            bar("当前容器", select("dock", v.dockNames), toggle(key(0), "启用当前 Dock", val(0))),
            bar("全局 Dock", toggle("globalDock", "全局 Dock")),
          ),
          row("绑定显示器", select(key("display"), displayNames)),
          ...(currentSettings && v[key("sync")] ? [
            row("桌面联动栏", select(key("folder"), ["桌面", "桌面 / 项目", "桌面 / 图片"]), "仅模拟文件夹选择"),
          ] : []),
        ]
      : []),
  );
  if (!v.dockNames.length) return unifiedHeader + stage("暂无 Dock 容器");
  const custom = v[key("custom")],
    m = currentMaterial();
  const dockTabIdx = v.dockTab || 0;
  const head =
    unifiedHeader +
    '<div class="tabs dockSectionTabs">' +
    ["外观与材质", "布局与图标", "显示与交互"]
      .map((l, i) => button(l, "set:dockTab:" + i, "tab " + (dockTabIdx === i ? "on" : "")))
      .join("") +
    "</div>";
  if (dockTabIdx === 1)
    return (
      head +
      list(
        title("停靠位置"),
        2,
        val(2) !== 4 && 3,
        15,
        9,
      ) +
      list(
        title("图标布局"),
        11,
        12,
        13,
        19,
        row(
          "快捷固定系统图标",
          bar(
            ...["我的电脑", "回收站"].map((l, i) =>
              button((v[key("pin" + i)] ? "✓ " : "+ ") + l, "toggle:" + key("pin" + i)),
            ),
          ),
        ),
      )
    );
  if (dockTabIdx === 2)
    return (
      head +
      list(title("显示策略"), field(4, 216, "可见性策略"), field(5, "drop"), 6, 7, 8, 10) +
      list(
        title("悬停与提示"),
        14,
        21,
        22,
        sw(key("edge"), "边缘提示"),
        ...(v[key("edge")] ? [field(25, "drop"), 26, 27, 28, 29, 30] : []),
      )
    );
  return (
    head +
    card(
      row(
        custom ? "独立设置 · 仅当前 Dock" : "跟随主题 · " + looks[v.dockLook][0],
        custom
          ? button("恢复跟随主题", "follow")
          : bar(fields[4][1][3][m[1]], button("自定义材质", "customize", "primary")),
      ),
      stageScene(),
    ) +
    (custom
      ? list(
          title("容器材质"),
          field(1, "drop"),
          ...(m[1] ? [16, 18, 24, m[24] ? 17 : "", sw(key("shine"), "边缘高光")] : []),
        )
      : "") +
    list(title("图标效果"), 20, 23)
  );
}
function effectsPage() {
  return (
    list(title("环境联动"), 5, 6) +
    list(title("桌面背景"), field(9, "drop"), 7) +
    card(row("音量与系统状态提示已归入灵动岛", button("交互与避让 ↗", "nav:0:2")))
  );
}
function clockColor(i) {
  if (currentSettings) return ThemeCenterV3.OFFICIAL_PRESETS[i].clockColor;
  return ["#fff", "#f3edff", "#ffe2fa", "#f4ffe4", "#f8f4ff", "#fff4de"][i];
}
function dockCanvas() {
  const active = v.dock || 0;
  const activeScreen = (v["4." + active + ".display"] ?? 0) === 2 ? 1 : 0;
  const screens = [0, 1]
    .map((screen) => {
      const bars = v.dockNames
        .map((name, d) => {
          const read = (id, fallback = 0) => v["4." + d + "." + id] ?? fallback;
          const boundScreen = read("display") === 2 ? 1 : 0;
          if (boundScreen !== screen) return "";
          const edge = read(2),
            vertical = edge === 2 || edge === 3;
          const pos = read(3, 50),
            gap = 6 + read(15) * 0.2;
          const along = vertical ? "top" : "left";
          const move = vertical ? "Y" : "X";
          const side = ["bottom", "top", "left", "right"][edge];
          const place =
            edge === 4
              ? "left:50%;top:50%;transform:translate(-50%,-50%)"
              : `${side}:${gap}px;${along}:${pos}%;transform:translate${move}(-${pos}%)`;
          const desc = name + " · " + fields[4][2][3][edge];
          const dots =
            '<span class="mapPillDots"><i style="background:#9380ed"></i><i style="background:#5b9bf8"></i><i style="background:#4cc38a"></i><i style="background:#e5a055"></i></span>';
          return `<button class="mapDock mapDockPill ${vertical ? "vertical" : ""} ${d === active ? "current" : ""}" style="${place};opacity:${v.globalDock && read(0, 1) ? 1 : 0.42}" title="${esc(desc)}" aria-label="${esc(desc)}" data-action="set:dock:${d}"><span>D${d + 1}</span>${dots}</button>`;
        })
        .join("");
      return `<div class="mapDisplay ${activeScreen === screen ? "bound" : ""}"><div class="mapLabel">${screen ? "显示器 2" : "主屏幕"}<span>${screen ? "1920 × 1080" : "2560 × 1440"}</span></div><div class="mapArea">${bars}</div></div>`;
    })
    .join("");
  return '<div class="mapScreens">' + screens + "</div>";
}
function spectrumCanvas() {
  const embedded = val(17) === 1;
  const bars = range(0, val(6))
    .map(
      (i) =>
        `<i style="height:${20 + Math.abs(Math.sin(i / 6)) * 75}%;animation-delay:-${i * 0.1}s;${v.hex ? "background:" + v.hex : ""}${val(3) ? "" : ";animation-play-state:paused"}"></i>`,
    )
    .join("");
  const offset = v.waveOffset || [0, 0];
  const layer = `<div class="wave mount${val(18)} ${embedded ? "inIsland" : ""} ${val(21) ? "unlocked" : ""}" style="--columns:${val(6)};--coverage:${[40, 50, 100][val(19)]}%;--dx:${offset[0]}px;--dy:${offset[1]}px">${bars}</div>`;
  return card(
    row("<b>桌面频谱模拟画布</b>", '<span class="subtle">示例波形 · 不读取系统音频</span>'),
    '<div class="stage spectrumMap"><div class="workMock">工作窗口</div>' +
      (embedded ? "" : '<div class="islandMock">●　Lumi</div>') +
      layer +
      '<div class="taskMock"><i></i><i></i><i></i><i></i><i></i></div></div>',
    row(
      fields[2][4][3][val(4)] + " · " + (embedded ? "灵动岛" : fields[2][18][3][val(18)]),
      bar(val(3) ? "实时预览" : "预览已暂停", toggle("2.3", "实时预览", val(3))),
    ),
  );
}
article.addEventListener("pointerdown", (e) => {
  const wave = e.target.closest(".wave.unlocked");
  if (!wave || e.button !== 0) return;
  const frame = wave.parentNode.getBoundingClientRect(),
    box = wave.getBoundingClientRect();
  const origin = v.waveOffset || [0, 0];
  wave.setPointerCapture(e.pointerId);
  wave.onpointermove = (move) => {
    const x =
      origin[0] +
      Math.max(frame.left - box.left, Math.min(frame.right - box.right, move.clientX - e.clientX));
    const y =
      origin[1] +
      Math.max(frame.top - box.top, Math.min(frame.bottom - box.bottom, move.clientY - e.clientY));
    v.waveOffset = [x, y];
    wave.style.setProperty("--dx", x + "px");
    wave.style.setProperty("--dy", y + "px");
  };
  wave.onlostpointercapture = () => {
    wave.onpointermove = null;
  };
});
