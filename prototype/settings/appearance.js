"use strict";

// 预设沿用 V3 画廊的色板，Dock 的材质参数仍由 personal.js 计算。
for (const preset of ThemeCenterV3.OFFICIAL_PRESETS.slice(looks.length)) {
  const material = {warm_paper: 2, anodized_studio: 3, editorial_borderless: 0}[preset.id];
  looks.push([preset.label, preset.sky, preset.glow, preset.hill, preset.base,
    preset.lightIsland ? 1 : 2, 0, material, preset.dockRadius, 45, 48]);
}
const windowFinishes = [...LumiMaterials.MATERIAL_IDS, "original"];
const finishNames = {...LumiMaterials.MATERIAL_LABELS, original: "原生"};
const presetFinishes = [0, 5, 1, 4, 2, 4, 3, 6];
const studioFinishes = ["glass", "mica", "glass", "paper", "mica", "paper", "metal", "bare"];
Object.assign(defaults, {scopeAtmosphere: 1, scopeTaskbar: 1});
Object.assign(v, {scopeAtmosphere: 1, scopeTaskbar: 1});
const scopeOptions = [...ThemeCenterV3.SCOPE_APPEARANCE.slice(1), ...ThemeCenterV3.SCOPE_LAYOUT];

function paintMaterial(index) {
  const finish = windowFinishes[index ?? presetFinishes[v.appliedLook ?? v.dockLook]];
  document.body.dataset.finish = finish;
}

function finishPicker() {
  const selected = v.finishDraft ?? v.finish ?? -1;
  return card(
    row("<b>设置中心材质</b>", bar(button("跟随主题中心", "set:finishDraft:-1", selected === -1 ? "on" : ""),
      button("主题中心 →", "nav:2:0", "ghost"))),
    '<div class="finishGrid">' + windowFinishes.map((id, i) =>
      button('<i data-finish="' + id + '"></i>' + finishNames[id], "set:finishDraft:" + i,
        selected === i ? "on" : "")).join("") + "</div>",
    row(selected === -1 ? "随主题" : "独立指定",
      bar(button("按住对比", "compareFinish", "", !finishDirty()),
        button("放弃", "discardFinish", "", !finishDirty()),
        button("应用", "saveFinish", "primary", !finishDirty()))));
}
function finishDirty() {
  return v.finishDraft !== undefined && v.finishDraft !== (v.finish ?? -1);
}
function saveFinish() {
  v.finish = v.finishDraft;
  delete v.finishDraft;
}
function updateFinish() {
  const value = v.finishDraft ?? v.finish;
  paintMaterial(value === -1 ? undefined : value);
}
document.addEventListener("pointerdown", event => {
  const button = event.target.closest('[data-action="compareFinish"]');
  if (!button || button.disabled) return;
  button.setPointerCapture(event.pointerId);
  paintMaterial(v.finish === -1 ? undefined : v.finish);
  button.onlostpointercapture = updateFinish;
});

function themeGallery() {
  const changes = lookChanges();
  const custom = v.dockNames.some((_, i) => v["4." + i + ".custom"]);
  return card(stageScene(),
    row("<b>" + looks[v.look][0] + "</b>", bar(
      button("应用范围", "toggle:showScopes"),
      v.undoLook ? button("撤销上次应用", "undoLook") : "",
      button("应用主题", "applyLook", "primary", !Object.keys(changes).length))),
    v.showScopes ? row("设置中心材质", button("前往偏好", "nav:6:0")) +
      scopeOptions.map(({key, label}) => sw(key, label)).join("") +
      (custom && v.scopeDock ? sw("overrideDock", "覆盖独立 Dock 材质") : "") : "") +
    card(row("<b>桌面主题</b>", bar(
      button("保存当前样式", "rememberLook"),
      button("自定义主题", "loadLook", "", !v.customLook))),
      '<div class="lookShelf">' + looks.map(([name], i) =>
        button(wallpaper(i, i) + "<span>" + name + "</span>", "set:look:" + i,
          "lookTile " + (i === v.look ? "chosen" : ""))).join("") + "</div>") +
    widgetSwitches();
}

function themeExtras(i) {
  const changes = {};
  if (v.scopeWidget) Object.assign(changes, {widgetLook: i, studioMaterial: studioFinishes[i]});
  if (v.scopeAtmosphere) changes["17.9"] = [0, 3, 5, 4, 1, 0, 2, 0][i];
  if (v.scopeTaskbar) changes["3.2"] = 0;
  if (v.scopeHideIcons) changes["17.7"] = 1;
  if (v.scopeLayout) changes.recommendedLayout = i;
  return changes;
}

function bubblePolicy() {
  return card(field(39), title("主动打扰程度"),
    row("主动气泡", seg("initiative", ["静默", "克制", "适中", "活跃", "粘人"], v.initiative ?? 2)),
    sw("quietFull", "全屏免打扰"), sw("quietFocus", "专注时免打扰"),
    v.quietFocus ? sw("mockFocus", "模拟专注中") : "",
    sw("syncBubble", "气泡融入陪伴聊天"),
    v.syncBubble ? row("同步方式", select("bubbleMode", ["轻量引用", "融入对话流", "双模式"])) : "",
    sw("bubbleClick", "点击气泡续聊"),
    row("模拟陪伴互动", button("预览气泡", "tryBubble")));
}
