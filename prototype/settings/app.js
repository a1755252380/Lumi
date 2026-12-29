"use strict";

const system = matchMedia("(prefers-color-scheme: dark)");
function theme(mode = v.theme, accent = v.accent) {
  document.documentElement.classList.toggle("dark", mode === 2 || (!mode && system.matches));
  document.documentElement.style.setProperty("--accent", palette[accent]);
}
system.onchange = () => theme();
const svg = (path) => '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="' + path + '"/></svg>';
const boxes = "M4 4H10V10H4Z M14 4H20V10H14Z M4 14H10V20H4Z M14 14H20V20H14Z";
function toolbar() {
  if (currentSettings && p === 10 && !s) return button("恢复材质跟随", "followFinish");
  switch (p) {
    case 18:
      return currentSettings ? button("独立窗口 ↗", "openChat") : "";
    case 19:
      return "";
    case 17:
      return s ? button("恢复桌面效果", "reset") : button("导入方案", "importTheme") + button("导出方案", "exportTheme");
    case 4:
      return (
        button("+ 新增 Dock", "addDock") +
        (currentSettings ? button("+ 桌面联动栏", "addSyncDock") : "") +
        button("删除容器", "deleteDock", "danger", !v.dockNames.length) +
        button("恢复默认", "reset")
      );
    case 8:
      return s ? "" : button("打开收件箱 ↗", "inbox") + button("+ 关联邮箱", "drawer:mail", "primary");
    case 9:
      return button("+ 添加数据源", "drawer:quota", "primary");
    case 11:
      return (
        button(t ? "刷新市场" : "检查更新", "refresh") +
        button("本地 ZIP", "zip") +
        button("插件目录", "external")
      );
    case 12:
      return t ? button("恢复默认", "resetPlugin") + button("保存配置", "save", "primary") : "";
    case 13:
    case 14:
    case 15:
      return "";
  }
  return (p === 1 || p === 10) && s === 3
    ? ""
    : button(p === 3 ? "恢复任务栏设置" : "恢复当前页默认", "reset", "ghost");
}
function paintSlider(el) {
  const fraction = ((el.value - el.min) / (el.max - el.min)) * 100;
  el.style.background =
    "linear-gradient(to right,var(--accent) " + fraction + "%,var(--control) " + fraction + "%)";
}
function render() {
  theme();
  if (currentSettings) renderCurrentFrame();
  else renderLegacyFrame();
  renderContent();
}
function renderLegacyFrame() {
  $("aside").innerHTML =
    '<div class="brand"><i class="logo"></i><div>Lumi<small>微光 · v1.8.0</small></div></div><nav><b>默认</b>' +
    groups.map(([l, path], i) => button(svg(path) + l, "nav:" + i + ":0", g === i ? "on" : "")).join("") +
    '</nav><hr><nav class="plugins"><b>拓展</b>' +
    button(svg(boxes) + "扩展中心", "nav:6:0", g === 6 ? "on" : "") +
    button(svg("M4 4H20V17H11L5 21V17H4Z") + "陪伴聊天", "chat") +
    v.plugins
      .map((name, i) => button(svg(boxes) + esc(name), "plugin:" + i, g === 7 && i === v.plugin ? "on" : ""))
      .join("") +
    "</nav><hr><footer>" +
    button(svg("M12 3A9 9 0 1 0 21 12A9 9 0 0 1 12 3Z") + themeNames[v.theme], "cycle") +
    button(svg("M2 6H9L11 8H22V19H2Z") + "<span hidden>配置目录</span>", "external") +
    "</footer>";
  const tabs =
    g < 6 ? groups[g][2].map((a) => a[0]) : g === 6 ? ["已安装", "插件市场"] : ["管理面板", "参数配置"];
  $("header").innerHTML =
    "<strong>" +
    esc(g < 6 ? groups[g][0] : g === 6 ? "扩展中心" : v.plugins[v.plugin]) +
    "</strong>" +
    seg("tabs", tabs, t, tabs.length === 6 ? 456 : tabs.length === 5 ? 385 : tabs.length * 82) +
    '<div class="tools">' +
    toolbar() +
    '</div><div class="win">' +
    button("−", "minimize") +
    button("□", "maximize") +
    button("×", "close") +
    "</div>";
}
function renderContent() {
  article.dataset.page = p;
  article.innerHTML = page();
  if (currentSettings && p === 8 && s === 1) mountDailyTools();
  article.querySelectorAll("input[type=range]").forEach(paintSlider);
  const islandNode = $(".island");
  if (islandNode && v.expanded) {
    const dimensions = [
      [512, 236],
      [600, 260],
      [720, 300],
      [v["1.6"], v["1.7"]],
    ][v["1.5"] || 0];
    islandNode.style.width = Math.min(480, dimensions[0] * 0.56) + "px";
    islandNode.style.height = Math.min(156, dimensions[1] * 0.56) + "px";
  }

  updateDraft();
}
function updateDraft() {
  if ($("#dirty"))
    $("#dirty").textContent = dirty() ? "尚未保存，保存后可拉取模型或测试连接" : "渠道参数需手动保存";
  for (const el of document.querySelectorAll("main [data-action=save],main [data-action=discard]"))
    el.disabled = !dirty();
}
function nav(group, tab = 0, plugin = 0) {
  leave(() => {
    g = group;
    t = tab;
    recording = "";
    v.plugin = plugin;
    [, p, s] = groups[g] ? groups[g][2][t] : ["", g === groups.length ? 11 : 12, 0];
    loadDraft();
    render();
    article.scrollTop = 0;
  });
}
function reset(scope) {
  let ids = range(0, fields[p].length);
  if (p === 1) ids = [range(0, 18), [35, 36, 37], range(19, 24), [], range(39, 46)][s];
  if (p === 10) ids = [[], range(1, 7), range(8, 12)][s];
  if (scope === "resetTask") ids = taskGroups[v.task || 0];
  if (p === 17) ids = [5,6,7,9];
  if (p === 0) delete v["17.8"];
  restore(ids);
  if (p === 1 && s === 4)
    for (const key of ["initiative", "quietFull", "quietFocus", "syncBubble", "bubbleClick", "bubbleMode"]) delete v[key];
  if (p === 1 && s === 0) v.expanded = 0;
  if (p === 1 && s === 1) for (const k of ["slots", "left", "right"]) v[k] = [...defaults[k]];
  if (p === 10 && s === 0) v.theme = v.accent = 0;
  if (p === 3 && ids.includes(8)) v.rules = [];
  if (p === 2) {
    v.sources = [0];
    delete v.waveOffset;
    delete v.hex;
  }
  if (p === 0) delete v.speed;
  if (p === 4) for (const k of Object.keys(v)) if (k.startsWith("4." + (v.dock || 0) + ".")) delete v[k];
  render();
  toast("已恢复默认");
}
function clearDocks() {
  delete v.undoLook;
  for (const k of Object.keys(v)) if (k.startsWith("4.")) delete v[k];
  v.dockNames = ["Dock 1"];
  v.dock = 0;
  v.globalDock = 1;
}
function moveSlot(i, j, track) {
  v[track].splice(j, 0, ...v[track].splice(i, 1));
  render();
}
function change(k, n) {
  if (["2.17","2.18","2.19"].includes(k)) delete v.waveOffset;
  if (k === "look") v.overrideDock = 0;
  if (k === "tabs" && n === t) return;
  if (k === "tabs") return nav(g, n, v.plugin);
  if (k === "notch") {
    k = "1.4";
    n = +!v[k];
  }
  if (k === "event") {
    saveEventDraft();
    v.event = n;
    for (const id of eventKeys) v[id] = v.eventDrafts[n]?.[id] ?? "";
    return editor();
  }
  if (k === "2.1") {
    v.sources =
      n === 0
        ? [0]
        : v.sources.includes(n)
          ? v.sources.filter((x) => x !== n)
          : [...v.sources.filter(Boolean), n];
    if (!v.sources.length) v.sources = [0];
  }
  if (k === "speed") v["0.0"] = [150, 200, 260, 380][n];
  if (k === "channel")
    return leave(() => {
      v.channel = n;
      v.reveal = false;
      loadDraft();
      render();
    });
  if (k === "mode") v.expanded = +!n;
  if (k === "1.5") v.expanded = 1;
  if (k === "1.0") v.expanded = 0;
  if (/^rule\d+$/.test(k)) v.rules[+k.slice(4)][1] = n;
  if (k === "person") v.materialText = "";
  v[k] = n;
  if (["1.36", "1.37"].includes(k)) {
    const track = k === "1.36" ? "left" : "right";
    v[track] = n ? [["无", "自动外设", "AI 额度", "无线鼠标", "蓝牙耳机（离线）"][n]] : [];
  }
  if (k === "login" || k === "platformQuota") return connect(k === "login" ? "mail" : "quota");
  if (k === "editorTab") return editor();
  if (k === "themePreview" || k === "accentPreview") return theme(v.themePreview, v.accentPreview);
  render();
  if (k === "0.9") $(".island").animate([{ transform: "translateY(-80px)" }, { transform: "none" }], 500);
  if (k === "face") article.scrollTop = 0;
}
function appearance() {
  v.themePreview = v.theme;
  v.accentPreview = v.accent;
  popup(
    "外观方案",
    row("主题模式", select("themePreview", themeNames)) +
      row("主题强调色", select("accentPreview", ["紫罗兰", "晴空蓝", "薄荷绿", "琥珀金"])),
    button("取消", "dismiss") + button("保存", "applyTheme", "primary"),
  );
}
function info(name, message) {
  popup(name, "<p>" + esc(message) + "</p>", button("关闭", "dismiss"));
}
const eventKeys = ["lines", "chance", "cooldown"];
function saveEventDraft() {
  v.eventDrafts[v.event] = Object.fromEntries(eventKeys.map((k) => [k, v[k]]));
}
function personSnapshot() {
  saveEventDraft();
  return JSON.stringify([
    personKeys.filter((k) => !eventKeys.includes(k)).map((k) => v[k]),
    Object.entries(v.eventDrafts).filter(([, values]) => Object.values(values).some(Boolean)),
  ]);
}
function startPerson(type) {
  v.editing = type === "editPerson" && v.person > 5;
  const data = type === "newPerson" ? {} : v["person" + v.person] || { nickname: v.people[v.person || 0] };
  for (const k of personKeys) v[k] = data[k] || "";
  v.event = 0;
  v.eventDrafts = structuredClone(data.events || {});
  for (const k of eventKeys) v[k] = v.eventDrafts[0]?.[k] ?? "";
  if (!v.editing && v.nickname) v.nickname += " 副本";
  v.personBaseline = personSnapshot();
  v.editorTab = 0;
  v.trial = [];
  v[currentSettings ? "trialMessage" : "message"] = "";
  editor();
}
function savePerson() {
  if (!v.nickname?.trim()) return toast("请填写人格名称");
  saveEventDraft();
  if (Object.values(v.eventDrafts).some((e) => e.lines?.split("|").some((x) => x.trim().length > 22))) {
    editor();
    return toast("每句最多 22 字");
  }
  if (!v.editing) v.person = v.people.length;
  v.people[v.person] = v.nickname.trim();
  const existing = v.editing ? v["person" + v.person] : null;
  v["person" + v.person] = Object.fromEntries(personKeys.map((k) => [k, v[k]]));
  v["person" + v.person].events = structuredClone(v.eventDrafts);
  if (currentSettings) {
    const person = v["person" + v.person];
    person.versions = existing?.versions || [];
    person.memories = existing?.memories || [];
    person.locked = existing?.locked || false;
    saveVersion(person);
  }
  closeDialog();
  render();
  toast("人格已保存");
}
let previewTimer;
function preview(l) {
  const node = $(".island");
  if (node) {
    node.textContent = l;
    clearTimeout(previewTimer);
    previewTimer = setTimeout(() => {
      if (node.isConnected) render();
    }, 2400);
  }
}
function handle(action) {
  const [a, b, c] = action.split(":"),
    i = Number(b),
    j = Number(c);
  switch (a) {
    case "nav":
      return nav(i, j);
    case "plugin":
      return nav(groups.length + 1, 0, i);
    case "addChannel":
      return addChannel();
    case "createChannel":
      return createChannel();
    case "removeChannel":
      return removeChannel();
    case "policy":
      return editPolicy(i);
    case "commitPolicy":
      return commitPolicy(i);
    case "simulate":
      return simulatePlugin(i);
    case "archive":
      v.materialText = "";
      return archivePanel();
    case "correctAddress":
    case "suggestMaterial":
    case "previewRecall":
    case "keepMemory":
    case "dropMemory":
    case "restorePerson":
      return archiveAction(a, i);
    case "samplePersona":
      return samplePersona();
    case "toggle":
      if (b === "lockAddress") return archiveAction(b);
      if (/^allow[01]$/.test(b)) {
        const policy = v.policies[Number(b.slice(-1))];
        policy.allowed = !policy.allowed;
        return render();
      }
      return change(b, +!(v[b] ?? defaults[b.replace(/^4\.\d+\./, "4.")]));
    case "set":
      return change(b, j);
    case "dismiss":
      if (currentSettings && $("#sampling")) render();
      if (modal.querySelector('[data-action="resumePerson"]')) return editor();
      if (modal.querySelector('[data-action="set:editorTab:0"]') && v.personBaseline !== personSnapshot()) {
        return popup(
          "有未保存修改",
          "离开前保存人格草稿？",
          button("继续编辑", "resumePerson") +
            button("放弃修改", "discardPerson") +
            button("保存", "savePerson", "primary"),
        );
      }
      v.secret = "";
      if (currentSettings && p === 18) render();
      theme();
      return closeDialog();
    case "resumePerson":
      return editor();
    case "discardPerson":
      return closeDialog();
    case "confirm":
      closeDialog();
      pending();
      return render();
    case "cycle":
      return change("theme", (v.theme + 1) % 3);
    case "appearance":
      return appearance();
    case "applyTheme":
      v.theme = v.themePreview;
      v.accent = v.accentPreview;
      closeDialog();
      break;
    case "minimize":
    case "close":
      return leave(() =>
        popup(
          "Lumi 设置中心",
          "窗口已" + (a === "close" ? "关闭" : "最小化") + "（模拟）",
          button("重新打开", "dismiss"),
        ),
      );
    case "maximize":
      return (
        document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()
      ).catch(() => toast("浏览器未允许全屏"));
    case "reset":
    case "resetTask":
      return confirmAction(a === "resetTask" ? "恢复本分区默认" : "恢复当前页默认", () => reset(a));
    case "resetall":
      return confirmAction("恢复全部主配置", () => {
        for (const k of Object.keys(v)) if (/^\d+\./.test(k) && !k.startsWith("4.")) delete v[k];
        delete v.editorState;
        delete v.editorBackup;
        for (const key of ["finish", "finishDraft", "studioMaterial", "recommendedLayout", "customLook",
          "initiative", "syncBubble", "bubbleClick", "bubbleMode", "quietFull", "quietFocus"]) delete v[key];
        delete v.daily;
        delete v.undoLook;
        Object.assign(v, structuredClone(defaults), {
          mail: v.mail,
          quota: v.quota,
          plugins: v.plugins,
          people: v.people,
          dockNames: v.dockNames,
        });
      });
    case "preset":
      if (p === 2 && i === 22) delete v.waveOffset;
      restore(i === 9 ? [7, 8] : [17, 18, 19, 20, 21]);
      break;
    case "clearPluginHotkey":
      v[b] = "";
      break;
    case "resetPluginHotkey":
      if (shortcutConflict(b, pluginBindings.find(([, id]) => id === b)[3]))
        return toast("默认快捷键已被占用，请先修改冲突项。");
      delete v[b];
      break;
    case "record":
      recording = b;
      break;
    case "bubble":
      return preview(b);
    case "preview":
      return preview("轻量提示");
    case "addSlot":
      v[b].push("空插槽");
      break;
    case "up":
    case "down":
      return moveSlot(i, i + (a === "up" ? -1 : 1), c);
    case "removeSlot":
      v[c].splice(i, 1);
      break;
    case "addRule":
      if (!v.target?.trim()) return toast("请输入应用名或屏幕");
      v.rules.push([v.target, v.material || 0]);
      v.target = "";
      break;
    case "removeRule":
      v.rules.splice(i, 1);
      break;
    case "hex":
      if (!/^#?[a-f\d]{6}$/i.test(v.hexDraft)) return toast("请输入 6 位 HEX 颜色");
      v.hex = "#" + v.hexDraft.replace("#", "");
      break;
    case "addSyncDock":
    case "addDock":
      v.dock = v.dockNames.length;
      v.dockNames.push((a === "addSyncDock" ? "桌面联动栏 " : "Dock ") + (v.dock + 1));
      if (a === "addSyncDock") v[key("sync")] = true;
      setMaterial(v.dock,v.dockLook,false);
      break;
    case "deleteDock":
      return confirmAction("删除 Dock 容器", () => {
        const d = v.dock || 0;
        delete v.undoLook;
        v.dockNames.splice(d, 1);
        const old = { ...v };
        for (const k in old)
          if (/^4\.\d+\./.test(k)) {
            const [, n, id] = k.split(".");
            if (+n >= d) delete v[k];
            if (+n > d) v["4." + (n - 1) + "." + id] = old[k];
          }
        v.dock = 0;
      });
    case "resetDock":
      return confirmAction("重置 Dock", clearDocks);
    case "tryBubble": {
      if (v.quietFull && document.fullscreenElement) return toast("全屏免打扰已开启");
      if (v.quietFocus && v.mockFocus) return toast("专注免打扰已开启");
      if (v.initiative === 0) return toast("静默模式已停止主动气泡");
      const line = "忙了一阵，休息一下吧。";
      if (v.syncBubble && !v.temporary) {
        if (v.bubbleMode === 1) (v.chat ??= []).push("", line);
        else v.bubbleQuote = line;
      }
      if (v.bubbleClick) return popup("陪伴互动", line, button("继续聊", "continueBubble"));
      return toast(line);
    }
    case "continueBubble":
      closeDialog();
      return nav(1);
    case "compareFinish":
      return updateFinish();
    case "discardFinishLeave":
    case "saveFinishLeave":
      if (a === "saveFinishLeave") saveFinish();
      delete v.finishDraft;
      closeDialog();
      return pending();
    case "saveFinish":
      saveFinish();
      break;
    case "followFinish":
      v.finishDraft = -1;
      return render();
    case "discardFinish":
      delete v.finishDraft;
      break;
    case "rememberLook":
      v.customLook = Object.fromEntries(["theme", "accent", "dockLook", "widgetLook", "finish", "studioMaterial", "17.9", "1.2"].map(key => [key, v[key]]));
      toast("已保存当前样式");
      break;
    case "loadLook":
      v.undoLook = Object.entries(v.customLook).map(([key, value]) => [key, v[key], value]);
      v.previousLook = v.appliedLook ?? v.dockLook;
      Object.assign(v, v.customLook);
      v.look = v.appliedLook = v.dockLook;
      break;
    case "applyLook":
      if (currentSettings && (v.scopeLayout || v.scopeHideIcons || v.overrideDock))
        return confirmAction("应用主题", applyLook, "将按勾选范围更新模拟桌面，包括所选布局、图标或独立 Dock 材质。");
      return applyLook();
    case "undoLook":
      return undoLook();
    case "customize":
      return customize();
    case "follow":
      return confirmAction("恢复跟随主题", () => setMaterial(v.dock || 0, v.dockLook, false), "当前 Dock 的独立材质将替换为主题材质，位置和图标保持不变。");
    case "editDesktop":
      return editDesktop();
    case "restoreDesktop":
      return restoreDesktop();
    case "scan":
      v.scanned = 1;
      toast("模拟扫描完成");
      break;
    case "supported":
      return popup(
        "已适配设备与型号",
        card(...["蓝牙耳机", "无线鼠标", "蓝牙键盘", "游戏手柄"].map((l) => row(l, "蓝牙"))),
        "",
        "drawer",
      );
    case "drawer":
      v.endpoint = v.secret = v.address = v.alias = "";
      return connect(b);
    case "connect":
      return saveAccount(b);
    case "remove":
      return confirmAction("移除 " + v[b][j], () => v[b].splice(j, 1));
    case "inbox":
      return info("收件箱", v.mail.length ? "暂无新邮件" : "尚未关联邮箱");
    case "city":
      v.city = cities[i].split(" ")[0];
      v.search = "";
      break;
    case "clearCity":
      v.city = v.search = "";
      break;
    case "weatherJson":
      return popup(
        "天气配置 JSON",
        "<pre>" +
          esc(
            JSON.stringify(
              {
                enabled: !!v["8.4"],
                city: v.autoCity ? "auto" : v.city,
                temperature: v.temp ? "F" : "C",
                aqi: !!v.aqi,
                interval: val(5),
                wind: v.wind ? "km/h" : "级",
              },
              null,
              2,
            ),
          ) +
          "</pre>",
        button("刷新", "weatherJson") + button("复制 JSON", "copy"),
        "drawer",
      );
    case "copy":
      return navigator.clipboard.writeText($("pre").textContent).then(
        () => toast("已复制"),
        () => toast("浏览器未允许复制"),
      );
    case "discardLeave":
    case "saveLeave":
      if (a === "saveLeave" && !saveDraft()) return;
      loadDraft();
      closeDialog();
      return pending();
    case "discard":
      loadDraft();
      break;
    case "save":
      if (!saveDraft()) return;
      toast("已保存到本次预览");
      break;
    case "models":
    case "testAI":
      if (currentSettings && a === "testAI") return diagnoseChannel();
      return toast(
        dirty()
          ? "请先保存配置"
          : !v.apiKey
            ? "请先填写示例 Key"
            : a === "models"
              ? "已加载内置模型列表"
              : "模拟连接成功",
      );
    case "bonds":
      return popup(
        "共同经历",
        card(
          ...[
            "第一次打招呼",
            "第一次一起专注",
            "第一次等到网络恢复",
            "第一次收到夸奖",
            "第一次一起收工",
            "当前人格全部经历",
            "所有人格全部经历",
          ].map((l, n) =>
            row(l, button(v["forget" + n] ? "已忘记" : "忘记", "forget:" + n, "danger", v["forget" + n])),
          ),
        ),
      );
    case "forget":
      return confirmAction("忘记共同经历", () => (v["forget" + i] = true));
    case "clearPref":
      return confirmAction(
        "清除全部陪伴偏好并关闭",
        () => (v.lively = v.encounter = v.bond = v.adaptive = 0),
      );
    case "refill":
      v.refilled = true;
      toast("已模拟生成文案");
      break;
    case "pool":
      return popup(
        "L2 补货文案缓存",
        v.refilled
          ? row("今天也慢慢来", button("预览", "poolPreview"))
          : "暂无缓存文案，点击「立即补货」生成",
        button("刷新", "pool"),
        "drawer",
      );
    case "poolPreview":
      closeDialog();
      return preview("今天也慢慢来");
    case "newPerson":
    case "editPerson":
    case "copyPerson":
      return startPerson(a);
    case "savePerson":
      return savePerson();
    case "resetPerson":
      return confirmAction("恢复默认人格", () => (v.person = 0));
    case "deletePerson":
      return confirmAction("删除人格", () => {
        v.people.splice(v.person, 1);
        for (let k = v.person; k < v.people.length; k++) v["person" + k] = v["person" + (k + 1)];
        delete v["person" + v.people.length];
        v.materialText = "";
        v.person = 0;
      });
    case "history":
      return historyWizard(0);
    case "historyStep":
      return historyWizard(i);
    case "historyDraft":
      startPerson("newPerson");
      v.nickname = v.historyName || "小林";
      v.speech = v.historyText;
      return editor();
    case "generate":
      v.character = v.prompt || "自然亲切，有分寸";
      v.editorTab = 0;
      return editor();
    case "generateLines":
    case "resetLines":
      v.lines = a === "resetLines" ? "" : "早呀 | 今天也慢慢来";
      return editor();
    case "linePreview":
      return toast(v.lines?.split("|")[0] || "今天也慢慢来");
    case "resumeSampling":
      return resumeSampling();
    case "openChat":
      return chat(true);
    case "chat":
      return chat();
    case "clearChat":
      v[b] = [];
      return b === "trial" ? editor() : chat();
    case "sample":
      v[currentSettings ? "trialMessage" : "message"] = ["今天有点累", "猜猜发生了什么", "讲个笑话吧"][i];
      return handle("send:trial");
    case "send": {
      const draft = b === "trial" && currentSettings ? "trialMessage" : "message";
      if (!v[draft]?.trim()) return toast("请输入消息");
      (v[b === "chat" && v.temporary ? "temporaryChat" : b] ??= []).push(
        v[draft],
        "（离线模拟）收到啦，今天也慢慢来。",
      );
      v[draft] = "";
      if (b === "chat" && !v.temporary) delete v.bubbleQuote;
      b === "trial" ? editor() : chat();
      const log = (modal.open ? modal : article).querySelector(".chat");
      log.scrollTop = log.scrollHeight;
      return;
    }
    case "calibrate":
      v.speech = "自然、简短";
      return toast("已写入说话习惯草稿");
    case "chatInfo":
      return window.open("chat-v2.html#info", "_blank", "noopener");
    case "memory":
      return v.temporary ? toast("临时聊天不读写记忆") : memoryPanel();
    case "memorySwitch":
      v[b] = !v[b];
      return memoryPanel();
    case "remember":
      if (!v.memory?.trim()) return toast("请输入记忆内容");
      v.memories.push(v.memory);
      v.memory = "";
      return memoryPanel();
    case "forgetMemory":
      v.memories.splice(i, 1);
      return memoryPanel();
    case "clearMemory":
      return confirmAction("全部忘记", () => {
        v.memories = [];
        memoryPanel();
      });
    case "plans":
      return plans();
    case "planHint":
      v.planTitle = v.chat?.at(-2) || "";
      return plans();
    case "savePlan": {
      if (!v.planTitle?.trim() || !v.planTime) return toast("请填写事项和时间");
      const plan = [v.planTitle, v.planTime, v.planCheer, v.planFollow];
      if (v.planIndex >= 0) v.plans[v.planIndex] = plan;
      else v.plans.push(plan);
      v.planIndex = -1;
      v.planTitle = v.planTime = v.planCheer = v.planFollow = "";
      return plans();
    }
    case "discuss":
      v.message = v.plans[i][0];
      return chat();
    case "reschedule":
      v.planIndex = i;
      [v.planTitle, v.planTime, v.planCheer, v.planFollow] = v.plans[i];
      return plans();
    case "endPlan":
      v.plans.splice(i, 1);
      v.planIndex = -1;
      return plans();
    case "clearPlans":
      return confirmAction("清空约定", () => {
        v.plans = [];
        v.planIndex = -1;
        plans();
      });
    case "session":
      v.sessions ??= [];
      v.sessions.push(v.chat || []);
      v.chat = [];
      return chat();
    case "clearHistory":
      return confirmAction("清空历史", () => {
        v.sessions = [];
        v.chat = [];
        v.temporaryChat = [];
        chat();
      });
    case "temporary":
      v.temporary = !v.temporary;
      v.temporaryChat = [];
      return chat();
    case "pat":
      v.message = "拍一拍 Lumi";
      return handle("send:chat");
    case "searchChat":
      v.chatSearch = !v.chatSearch;
      v.matchIndex = -1;
      chat();
      return (modal.open ? modal : article).querySelector("[data-key=query]")?.focus();
    case "find":
      return findMessage(i);
    case "install":
      v.plugins.push(storeNames[i]);
      toast("模拟安装完成");
      break;
    case "uninstall":
      return confirmAction("卸载插件", () => v.plugins.splice(i, 1));
    case "detail": {
      const l = (t ? storeNames : v.plugins)[i];
      return popup(
        l,
        "<p>Official Registry · v1.0.0</p>" +
          row("校验状态", "模拟数据") +
          row("安装状态", v.plugins.includes(l) ? "已安装" : "未安装"),
        button("关闭", "dismiss"),
      );
    }
    case "run":
      v.running = !v.running;
      break;
    case "resetPlugin":
      return confirmAction("恢复插件默认设置", () => {
        delete v[draftId()];
        loadDraft();
      });
    case "importTheme":
    case "importPerson":
    case "zip":
      return popup(
        "本地导入",
        "离线原型仅载入内置示例。",
        button("取消", "dismiss") + button("载入示例", "example:" + a),
      );
    case "example":
      closeDialog();
      if (b === "importPerson") return startPerson("copyPerson");
      if (b === "zip") {
        if (!v.plugins.includes(storeNames[1])) v.plugins.push(storeNames[1]);
      } else {v.look=0;v.overrideDock=0;toast("已载入示例，选择应用范围后生效");}
      break;
    case "exportTheme":
    case "exportPerson":
      return popup(
        "导出预览",
        "<pre>" +
          esc(
            JSON.stringify(
              a === "exportPerson"
                ? exportablePerson()
                : { theme: v.theme, accent: v.accent, dock: looks[v.dockLook][0], widgets: looks[v.widgetLook][0], island: v["1.2"] || 0 },
              null,
              2,
            ),
          ) +
          "</pre>",
        button("复制 JSON", "copy"),
      );
    case "update":
      return info("软件版本与在线更新", "v" + prototypeVersion + " · 离线模拟，暂无可用更新");
    case "opendiagnostics":
      return info("运行日志", "[模拟] Lumi 设置中心已启动");
    case "guide":
      return toast("示例流程：选择平台，填写测试凭据，再保存。");
    case "pick":
      if (p === 11) {
        v.repo = "示例插件目录";
        break;
      }
      v.oauth = "example.json";
      return connect("mail");
    case "refreshQuota":
      return refreshQuota(b);
    case "refresh":
      return toast("已刷新示例数据");
    case "external":
    case "opendatadirectory":
      return toast("离线原型未打开系统目录或外部链接");
  }
  render();
}

document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-action]");
  if (el) {
    if (!el.dataset.action.startsWith("record:")) recording = "";
    handle(el.dataset.action);
    if (!modal.open && !el.isConnected) {
      document.querySelector('[data-action="' + el.dataset.action + '"]')?.focus({ preventScroll: true });
    }
  } else if (e.target === modal) {
    const r = modal.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)
      handle("dismiss");
  }
});
document.addEventListener("input", (e) => {
  const el = e.target,
    k = el.dataset.key;
  if (!k || el.tagName === "SELECT") return;
  v[k] = el.type === "range" ? +el.value : el.value;
  if (el.type === "range") { paintSlider(el); refreshScene(); }
  if (el.type === "range") el.nextElementSibling.textContent = format(v[k], el.dataset.unit);
  if (k === "search") {
    const found = cities
      .map((c, i) =>
        c.toLowerCase().includes(v.search.trim().toLowerCase()) ? row(c, button("选择", "city:" + i)) : "",
      )
      .join("");
    $("#results").innerHTML = v.search ? found || row("未找到匹配城市") : "";
  }
  updateDraft();
});
document.addEventListener("change", (e) => {
  if (e.target.tagName === "SELECT") {
    const el = e.target,
      k = el.dataset.key,
      n = +el.value;
    if (k === "channel") el.value = v.channel || 0;
    change(k, n);
  } else if (e.target.type === "range" && [1, 2].includes(p)) render();
});
modal.oncancel = (e) => {
  e.preventDefault();
  handle("dismiss");
};
document.addEventListener("keydown", (e) => {
  if (e.ctrlKey && e.key === "f" && (modal.open ? modal.classList.contains("chatWindow") : p === 18 && currentSettings)) {
    e.preventDefault();
    return handle("searchChat");
  }
  if (recording) {
    e.preventDefault();
    if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return;
    if (e.key !== "Escape") {
      const modifiers = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(Boolean);
      const shortcut = [...modifiers, e.key.toUpperCase()].join("+");
      if (!modifiers.length || !/^([a-z0-9]|F[1-9]|F1[0-2])$/i.test(e.key)) toast("请输入带修饰键的组合键");
      else if (shortcutConflict(recording, shortcut)) toast("该组合键已被占用");
      else v[recording] = shortcut;
    }
    recording = "";
    return render();
  }
  if (e.key === "Enter" && !e.isComposing && ["message", "trialMessage"].includes(e.target.dataset.key))
    return handle("send:" + (modal.open && modal.querySelector('[data-action="send:trial"]') ? "trial" : "chat"));
  const parent = e.target.closest(".segment,.tabs,nav");
  if (!parent || !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) return;
  e.preventDefault();
  const items = [...parent.querySelectorAll("button:not(:disabled)")],
    n = items.length;
  const next =
    items[
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? n - 1
          : (items.indexOf(e.target) + n + (["ArrowLeft", "ArrowUp"].includes(e.key) ? -1 : 1)) % n
    ];
  if (parent.tagName === "NAV") return next.focus();
  next.click();
  document.querySelector('[data-action="' + next.dataset.action + '"]')?.focus();
});
let drag;
article.ondragstart = (e) => {
  drag = e.target.dataset;
};
article.ondragover = (e) => {
  if (e.target.closest("[data-slot]")) e.preventDefault();
};
article.ondrop = (e) => {
  const el = e.target.closest("[data-slot]");
  if (el && drag?.track === el.dataset.track) {
    e.preventDefault();
    moveSlot(+drag.slot, +el.dataset.slot, drag.track);
  }
};
article.ondragend = () => (drag = null);
article.onwheel = (e) => {
  if (v.expanded && e.target.closest(".island") && v.slots.length) {
    e.preventDefault();
    v.slotView = ((v.slotView || 0) + v.slots.length + Math.sign(e.deltaY)) % v.slots.length;
    render();
  }
};
$("header").ondblclick = (e) => {
  if (!e.target.closest("button")) handle("maximize");
};
nav(currentSettings ? 0 : 1);
