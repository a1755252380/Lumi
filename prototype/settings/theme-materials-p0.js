/* 复用设置中心外壳，在界面与主题和主题中心挂载隔离草稿。所有应用、导入和插件事件只在内存中模拟。 */
(() => {
  const library = LumiMaterials;
  const presets = LumiPresets.OFFICIAL_PRESETS;
  // 强调色跟随最终窗口材质。相同玻璃材质在不同官方主题下有独立色调。
  const tones = {
    liquid_glass: ["#385e9a", "#a7c7ff"],
    acrylic: ["#23686d", "#8dd7cf"],
    mica: ["#45634e", "#acceb2"],
    paper: ["#88502f", "#ecbb87"],
    metal: ["#405267", "#c1d3e7"],
    obsidian: ["#b8b6ed", "#b8b6ed"],
    borderless: ["#354a87", "#bdcfff"],
    cyber_neon: ["#265e83", "#89dbef"],
    macos_studio: ["#4556a0", "#b8c3ff"],
  };
  function appearance(state) {
    return state.mode === "auto"
      ? system.matches
        ? "dark"
        : "light"
      : state.mode;
  }
  function accent(state) {
    const id = effective(state, "settings");
    if (id === "original") return palette[v.accent];
    const variant = state.settings === "follow" && presets[state.preset].id;
    return (tones[variant] || tones[id])[appearance(state) === "dark" ? 1 : 0];
  }
  // 原生只在本窗口的材质列表中追加，避免改变主题包和桌面材质集合。
  const windowMaterials = [...library.MATERIAL_IDS, "original"];
  const names = { ...library.MATERIAL_LABELS, clear: "透明", original: "原生" };
  const parents = {
    settings: "global",
    dock: "global",
    extra: "global",
    widgets: "global",
    clock: "widgets",
    plugin: "widgets",
    panel: "settings",
    standalone: "global",
  };
  const views = { settings: "设置窗口", desktop: "桌面", plugins: "插件" };
  const initial = {
    global: presets[0].unifiedMaterial,
    colors: true,
    settings: "follow",
    dock: "follow",
    extra: "clear",
    widgets: "follow",
    clock: "paper",
    plugin: "follow",
    panel: "follow",
    standalone: "follow",
    mode: presets[0].themeMode,
    preset: 0,
  };
  let saved = { ...initial },
    draft = { ...saved },
    undo,
    exported;
  let view = "settings",
    wall = -1;
  let comparing = false,
    failNext = false,
    error = "",
    presetIndex = null;
  const local = () => p === 10 && s === 0;
  const changed = () =>
    Object.keys(saved).some((key) => draft[key] !== saved[key]);
  function effective(state, key) {
    // 原生仅属于设置窗口，插件内容仍使用桌面主题的材质。
    if (key === "panel" && state.settings === "original") return state.global;
    return state[key] === "follow"
      ? effective(state, parents[key])
      : state[key];
  }
  const active = () => local() || (p === 17 && s === 0);
  const btn = (action, label, on = false, disabled = false) =>
    `<button type="button" data-m="${action}" class="${on ? "on" : ""}" ${disabled ? "disabled" : ""}>${label}</button>`;
  const select = (key, choices, value, label) =>
    `<select aria-label="${label}" data-choice="${key}">${Object.entries(
      choices,
    )
      .map(
        ([id, name]) =>
          `<option value="${id}" ${String(value) === id ? "selected" : ""}>${name}</option>`,
      )
      .join("")}</select>`;
  const skies = [0, 1, 2, 4, 5, 6, 7, "float"];
  const backgrounds = {
    "-1": "主题背景",
    0: "晨曦",
    1: "暮色",
    2: "极光",
    3: "明暗对照",
  };
  const paint = (id, appearance) => {
    if (id === "clear")
      return "background:transparent;color:white;box-shadow:none;border:0";
    if (id === "acrylic" || id === "mica")
      return `background:var(--${id}-panel);box-shadow:var(--${id}-depth);color:var(--${id}-ink);--inner:var(--${id}-inset);backdrop-filter:blur(${id === "mica" ? 18 : 7}px)`;
    if (id === "liquid_glass")
      return "background:var(--glass-pane);backdrop-filter:blur(9px) saturate(150%);box-shadow:var(--glass-shadow);color:var(--ink);--inner:var(--glass-inset)";
    if (id === "original")
      return "background:var(--native-face);color:var(--native-ink);--inner:var(--native-sheet)";
    const t = library.resolveSurfaceTheme(id, { themeMode: appearance });
    const base =
      id === "borderless"
        ? "background:transparent;color:white;border:0;text-shadow:0 1px 4px #142443,0 0 12px #0b173b;"
        : t.surfaceCss +
          "color:" +
          t.inkCss +
          ";box-shadow:" +
          t.shadowCss +
          ";";
    return base + "--inner:" + t.subSurfaceBg + ";--rim:" + t.hairlineRgba;
  };
  function landscape(i) {
    return `<div class="mt-sky wall${i}"><i></i><b></b><em></em></div>`;
  }
  function samples() {
    const material = local();
    const ids = material ? windowMaterials : presets.map((_, i) => i);
    const chosen = material ? effective(draft, "settings") : draft.preset;
    return ids
      .map((id, i) => {
        const item = material ? null : presets[id];
        const label = material ? names[id] : item.name;
        const bg = material
          ? ["glass", "acrylic", "mica", 7, 6, 1, "float", "native"][i]
          : skies[id];
        const selected = chosen === id;
        const current = material
          ? effective(saved, "settings") === id
          : saved.preset === id;
        return `<button class="mt-sample" data-m="pick:${id}" aria-pressed="${selected}">
        <div>${landscape(bg)}${material ? `<i style="${paint(id, appearance(draft))}"><b></b><em></em></i>` : ""}
        ${selected ? "<strong>✓</strong>" : ""}</div>
        <span>${label}</span>${current ? "<small>当前</small>" : ""}</button>`;
      })
      .join("");
  }
  function scene(state) {
    const currentMode = appearance(state);
    const style = (key) =>
      `style="${paint(effective(state, key), currentMode)}"`;
    const icons = [
      "M4 5H10L12 8H20V19H4Z",
      "M5 5H19V19H5ZM5 10H19",
      "M9 18V6L19 4V16M9 18A3 2 0 1 1 8 16M19 16A3 2 0 1 1 18 14",
      "M3 6H21V18H3ZM3 6L12 13L21 6",
      "M12 3L21 12L12 21L3 12Z",
    ];
    const dock = icons.map((path) => `<i>${svg(path)}</i>`).join("");
    const frame = (key, title, rows) => `<div class="mt-window" ${style(key)}>
      <div><b>◈　Lumi</b><span>${title}</span><span>外观</span><span>通用</span></div>
      <div><b>${title}</b><div class="mt-sheet">${rows.map((r, i) => `<span>${r}<i class="toggle${i}"></i></span>`).join("")}</div>
      <small>${names[effective(state, key)]}</small></div></div>`;
    let content = frame("settings", "个性化", [
      "跟随系统配色",
      "窗口动效",
      "显示提示",
    ]);
    if (view === "desktop")
      content = `<div class="mt-cards">
      <div ${style("clock")}>12 月 26 日　星期六<strong>10:08</strong>时钟 · ${names[effective(state, "clock")]}</div>
      <div ${style("widgets")}>杭州　晴<strong>18°</strong>天气 · ${names[effective(state, "widgets")]}</div>
      <div ${style("plugin")}>网络监控<strong>2.6</strong>插件 · MB/s</div></div>
      <div class="mt-dock extra" ${style("extra")}>${dock}</div>
      <div class="mt-dock" ${style("dock")}>${dock}</div>`;
    if (view === "plugins")
      content =
        frame("panel", "启动管理", ["登录时启动", "按顺序启动", "静默启动"]) +
        `<div class="mt-plugin" ${style("standalone")}><b>独立窗口</b><span>${names[effective(state, "standalone")]}</span></div>`;
    return landscape(wall < 0 ? skies[state.preset] : wall) + content;
  }
  function inspector() {
    const options = {
      colors: "设置中心配色",
      settings: "设置中心材质",
      dock: "Dock 材质",
      widgets: "桌面组件材质",
    };
    return (
      "<h3>应用范围</h3>" +
      Object.entries(options)
        .map(([key, label]) => {
          const on = key === "colors" ? draft.colors : draft[key] === "follow";
          const shortcut =
            key === "settings"
              ? '<button class="mt-jump" data-m="go-settings" title="前往界面与主题" aria-label="前往界面与主题">' +
                svg("M5 19L19 5M6 5H19V18") +
                "</button>"
              : "";
          return `<div class="mt-line"><span>${label}${shortcut}</span><button role="switch" aria-label="${label}" aria-checked="${on}" data-m="scope:${key}" class="switch ${on ? "on" : ""}"></button></div>`;
        })
        .join("")
    );
  }
  // 窗口使用设置中心最终继承值。局部编辑 Dock 或组件时只更新对应场景。
  function previewWindow(state) {
    const id = effective(state, "settings");
    const root = document.documentElement;
    const body = document.body;
    theme(appearance(state) === "dark" ? 2 : 1);
    delete body.dataset.finish;
    delete body.dataset.variant;
    const nativeControls = article.querySelector(".dot")?.closest("section");
    if (local() && nativeControls) nativeControls.hidden = id !== "original";
    body.style.removeProperty("--accent");
    body.style.setProperty("--accent", accent(state));
    if (id === "original") return;
    // 无界桌面卡片按壁纸采样选色，设置窗口有自己的明暗背景，沿用上方 theme 的结果。
    if (id !== "borderless") {
      const surface = library.resolveSurfaceTheme(id, {
        themeMode: appearance(state),
      });
      root.classList.toggle("dark", !surface.isLight);
    }
    body.dataset.finish = id;
    if (state.settings === "follow")
      body.dataset.variant = presets[state.preset].id;
    body.dataset.wall = wall;
  }
  function draw() {
    const host = document.getElementById("mt");
    if (!host || !active()) return;
    const focused = document.activeElement.dataset;
    const material = local();
    const state = comparing ? saved : draft;
    previewWindow(state);
    const follows = draft.settings === "follow";
    const title = material ? "设置中心材质" : "主题中心";
    const label = material
      ? names[effective(draft, "settings")]
      : presets[draft.preset].name;
    host.innerHTML = `<div class="mt-bar"><h2>${title}</h2>
      <small id="mt-window-label">窗口 · ${names[effective(state, "settings")]}　离线预览</small></div>
      <div class="mt-bar">${material ? btn("follow", "跟随主题中心", follows) : "<b>官方主题</b>"}
      <span>${material ? (follows ? "随主题 · " : "仅本窗口 · ") : ""}${label}</span>
      ${material ? btn("go-themes", "主题中心 →") : ""}</div>
      <div class="mt-samples ${material ? "" : "themes"}">${samples()}</div>
      ${
        material
          ? ""
          : `<div class="mt-layout"><div>
        <div class="mt-bar">${Object.entries(views)
          .map(([k, v]) => btn("view:" + k, v, view === k))
          .join("")}</div>
        <div class="mt-scene" style="--pick:${accent(state)}">${scene(state)}</div>
        </div><section class="mt-info">${inspector()}</section></div>`
      }
      <div class="mt-bar">${select("wall", backgrounds, wall, "预览背景")}${btn("compare", "按住对比", false, !changed())}
      ${material ? `<label class="mt-test"><input type="checkbox" data-choice="fail" ${failNext ? "checked" : ""}>模拟下次保存失败</label>` : ""}</div>
      <div class="mt-actions"><div role="status">${error || (changed() ? "待应用 · " + label : "已应用 · " + label)}</div>
      ${btn("undo", "撤销上次应用", false, !undo || changed() || undo.local !== material)}${btn("discard", "放弃修改", false, !changed())}${btn("apply", error ? "重试" : material ? "应用材质" : "应用主题", true, !changed())}</div>`;
    for (const k of ["m", "choice"])
      if (focused[k])
        host
          .querySelector(`[data-${k}="${focused[k]}"]`)
          ?.focus({ preventScroll: true });
  }
  function applyPreset() {
    const item = presets[presetIndex];
    Object.assign(draft, {
      mode: draft.colors ? item.themeMode : saved.mode,

      global: item.unifiedMaterial,
      preset: presetIndex,
    });

    wall = -1;
  }
  function commit() {
    if (failNext) {
      failNext = false;
      error = "模拟保存失败，草稿已保留";
      draw();
      return false;
    }
    undo = { local: local(), state: saved };
    saved = { ...draft };
    if (!local()) syncThemeControls();
    presetIndex = null;
    error = "";
    toast(local() ? "设置中心材质已应用" : "主题已应用");
    return true;
  }
  function guard(next) {
    if (!changed()) return next();

    const dialog = document.createElement("dialog");
    dialog.className = "mt-dialog";
    dialog.innerHTML = `<h3>有尚未应用的修改</h3><p>离开前如何处理当前预览？</p>${btn("stay", "继续编辑")}${btn("drop", "放弃")}${btn("save", "应用并继续", true)}`;
    document.body.append(dialog);
    dialog.onclick = (e) => {
      const action = e.target.dataset.m;
      if (!action) return;
      const proceed = action === "drop" || (action === "save" && commit());

      dialog.close();
      if (proceed) {
        draft = { ...saved };
        presetIndex = null;
        error = "";
        draw();
        next();
      }
    };
    dialog.onclose = () => dialog.remove();
    dialog.showModal();
  }
  function click(action) {
    const [op, key] = action.split(":");
    if (op === "compare") return;
    if (op === "view") {
      view = key;
      draw();
      return;
    }
    if (op === "go-settings" || op === "go-themes")
      return guard(() => {
        nav(op === "go-settings" ? 5 : 1);
        if (local())
          document.getElementById("mt").scrollIntoView({ block: "nearest" });
      });
    error = "";
    if (op === "scope") {
      // 关闭跟随时锁定应用前的值，避免把正在试看的方案写入独立设置。
      if (key === "colors") {
        draft.colors = !draft.colors;
        draft.mode = draft.colors
          ? presets[draft.preset].themeMode
          : saved.mode;
      } else {
        draft[key] = draft[key] === "follow" ? effective(saved, key) : "follow";
      }
    }
    if (op === "pick" && !local()) {
      presetIndex = Number(key);
      applyPreset();
    }
    if (local() && ["pick", "follow"].includes(op))
      draft.settings = op === "pick" ? key : op;
    if (op === "apply") commit();
    if (op === "undo" && undo) {
      presetIndex = null;
      saved = undo.local
        ? { ...saved, settings: undo.state.settings }
        : undo.state;
      if (!local()) syncThemeControls();
      draft = { ...saved };
      undo = null;
      toast("已撤销上次应用");
    }
    if (!local() && (op === "undo" || op === "apply")) return render();
    if (op === "discard") {
      draft = { ...saved };
      presetIndex = null;
    }
    draw();
  }
  function syncThemeControls() {
    v.theme = { auto: 0, light: 1, dark: 2 }[saved.mode];
  }
  syncThemeControls();
  const baseRender = render;
  render = function () {
    const selectedMode = ["auto", "light", "dark"][v.theme];
    if (saved.mode !== selectedMode) {
      saved.mode = draft.mode = selectedMode;
      if (undo && !undo.local) undo = null;
    }
    baseRender();
    if (!active()) return previewWindow(saved);
    if (local()) {
      // 保持原有模式值和操作回调，按浅色、深色、跟随系统排列。
      const tabs = [1, 2, 0]
        .map((id) => {
          const selected = v.theme === id;
          return (
            '<button data-action="set:theme:' +
            id +
            '" class="' +
            (selected ? "on" : "") +
            '" aria-pressed="' +
            selected +
            '">' +
            themeNames[id] +
            "</button>"
          );
        })
        .join("");
      const section = article.firstElementChild;
      section.innerHTML = row(
        "界面主题",
        '<div class="segment mt-modes" role="group" aria-label="界面主题">' +
          tabs +
          "</div>",
      );
      section.insertAdjacentHTML(
        "afterend",
        '<section id="mt" class="mt-info"></section>',
      );
    } else article.innerHTML = '<div id="mt"></div>';
    draw();
  };
  document.addEventListener(
    "click",
    (e) => {
      if (!active()) return;
      const m = e.target.closest("#mt [data-m]");
      if (m) {
        click(m.dataset.m);
        return;
      }
      const action = e.target.closest("[data-action]")?.dataset.action;
      if (!action) return;
      if (local() && action === "reset") draft.settings = "follow";
      if (action === "exportTheme" || action === "importTheme") {
        e.stopImmediatePropagation();
        if (action === "exportTheme") {
          exported = { ...saved };
          delete exported.settings;
          toast("已将当前方案导出到模拟缓存");
        } else
          guard(() => {
            presetIndex = null;
            draft = { ...(exported || initial), settings: saved.settings };
            draw();
            toast(exported ? "已预览缓存方案" : "已预览内置示例方案");
          });
      } else if (
        changed() &&
        /^(nav:|set:tabs:|plugin:|close|chat)/.test(action)
      ) {
        e.stopImmediatePropagation();
        guard(() => handle(action));
      }
    },
    true,
  );
  document.addEventListener("change", (e) => {
    if (!e.target.closest("#mt")) return;
    const { choice } = e.target.dataset;
    if (choice === "wall") wall = Number(e.target.value);

    if (choice === "fail") failNext = e.target.checked;
    draw();
  });
  function compare(on) {
    const sceneNode = document.querySelector("#mt .mt-scene");
    if (comparing === on) return;
    if (!active()) {
      comparing = false;
      return;
    }
    comparing = on;
    const state = on ? saved : draft;
    previewWindow(state);
    document.getElementById("mt-window-label").textContent =
      "窗口 · " +
      names[effective(state, "settings")] +
      (on ? "　当前已应用" : "　离线预览");
    if (!sceneNode) return;
    sceneNode.classList.toggle("comparing", on);
    sceneNode.style.setProperty("--pick", accent(state));
    sceneNode.innerHTML = scene(state);
  }
  document.addEventListener("pointerdown", (e) => {
    if (e.target.matches('#mt [data-m="compare"]:enabled')) {
      e.target.setPointerCapture(e.pointerId);
      compare(true);
    }
  });
  for (const event of ["pointerup", "pointercancel", "blur"])
    window.addEventListener(event, () => compare(false));
  document.addEventListener("keydown", (e) => {
    if (!active() || document.querySelector("dialog[open]")) return;
    if (e.key === "Escape" && changed()) guard(() => draw());
    if (e.target.dataset.m === "compare" && [" ", "Enter"].includes(e.key)) {
      e.preventDefault();
      compare(true);
    }
  });
  document.addEventListener("keyup", () => compare(false));
  document.addEventListener("focusout", (e) => {
    if (e.target.dataset.m === "compare") compare(false);
  });
  system.onchange = () => (active() ? draw() : previewWindow(saved));
  nav(5);
})();
