"use strict";
// 桌面歌词设置页隔离原型（AGENTS.md §3.2）：仅使用内存模拟数据，不接触真实配置或密钥。
(function () {
  const LYRIC_STYLES = [
    ["dual", "经典双行交错"],
    ["focus", "极简聚焦"],
    ["fluid", "流体滚动"],
    ["kinetic", "动感逐词弹跳"],
    ["editorial", "杂志竖排诗笺"],
    ["vinyl_ribbon", "黑胶音轨胶囊"],
    ["cinema", "电影字幕遮幅"],
  ];
  const LAYERS = [
    ["floating", "悬浮置顶"],
    ["background", "桌面背景层"],
  ];
  const RENDER_MODES = [
    ["yrc", "逐字长音 (.yrc)"],
    ["lrc", "逐行渐显 (.lrc)"],
  ];
  const ALIGNS = [
    ["left", "左对齐"],
    ["center", "居中"],
    ["right", "右对齐"],
  ];
  const ANCHORS = [
    ["floating", "自由悬浮"],
    ["above_taskbar", "任务栏上方"],
    ["screen_bottom", "屏幕底部"],
    ["center", "居中"],
  ];
  const WIDTH_MODES = [
    ["standard", "标准"],
    ["half", "半宽"],
    ["full", "全宽"],
  ];
  const THEME_MODES = [
    ["auto", "自动（跟随壁纸）"],
    ["dark", "深色"],
    ["light", "浅色"],
  ];
  const WALLPAPERS = [
    ["midnight", "暗夜"],
    ["daylight", "晨光"],
    ["twilight", "暮霞"],
    ["mist", "晨雾"],
  ];

  const multiPreview = currentSettings || new URLSearchParams(location.search).has("screens");
  const state = {
    mirror: false,
    enabled: true,
    layer: "floating",
    style: "fluid",
    render_mode: "yrc",
    show_translation: true,
    align: "left",
    font_size: 23,
    opacity: 100,
    anchor: "center",
    width_mode: "standard",
    position: null,
    size: null,
    drag_unlocked: false,
    click_through: false,
    hover_dodge: false,
    offset_ms: 0,
    theme_mode: "auto",
    pause_fullscreen: true,
    battery_saver: true,

    // 仅原型画布模拟态
    livePreview: true,
    showDetails: false,
    wallpaper: "midnight",
    showSpectrum: true,
    showWorkWindow: true,
    winPos: { x: 24, y: 24 },
  };

  let localToastTimer = null;
  function showLyricsToast(message) {
    const out = document.querySelector("output[role='status']");
    if (!out) return;
    out.textContent = message;
    out.hidden = false;
    clearTimeout(localToastTimer);
    localToastTimer = setTimeout(() => {
      out.hidden = true;
    }, 2000);
  }

  // 旧演示使用 18，当前版将 18 留给轻语。
  const lyricsId = currentSettings ? 19 : 18;
  const personalGroupIdx = groups.findIndex((group) =>
    group[2].some((tab) => tab[1] === 2),
  );
  if (!currentSettings && personalGroupIdx >= 0) {
    const tabs = groups[personalGroupIdx][2];
    const specIdx = tabs.findIndex((tab) => tab[1] === 2);
    if (!tabs.some((tab) => tab[1] === lyricsId)) {
      tabs.splice(specIdx + 1, 0, ["桌面歌词", lyricsId, 0]);
    }
  }

  function resolveLightInk() {
    if (state.theme_mode === "light") return true;
    if (state.theme_mode === "dark") return false;
    return state.wallpaper === "daylight" || state.wallpaper === "mist";
  }

  function formatOffset(ms) {
    const sec = (ms / 1000).toFixed(1);
    return (ms > 0 ? "+" : "") + sec + "s";
  }

  function optionList(items, selected) {
    return items
      .map(
        ([id, label]) =>
          `<option value="${id}"${id === selected ? " selected" : ""}>${esc(label)}</option>`,
      )
      .join("");
  }

  function lyrSelect(field, items, disabled = false) {
    return `<select data-lyr-field="${field}"${disabled ? " disabled" : ""}>${optionList(items, state[field])}</select>`;
  }

  function lyrToggle(field, label, disabled = false) {
    const on = Boolean(state[field]);
    return `<button type="button" class="switch${on ? " on" : ""}" role="switch" aria-checked="${on}" aria-label="${esc(label)}" data-lyr-toggle="${field}"${disabled ? " disabled" : ""}></button>`;
  }

  function lyrSlider(field, min, max, step, unit) {
    const val = state[field];
    const pct = ((val - min) / (max - min)) * 100;
    const bg = `linear-gradient(to right,var(--accent) ${pct}%,var(--control) ${pct}%)`;
    return `<label class="range"><input type="range" data-lyr-range="${field}" min="${min}" max="${max}" step="${step}" value="${val}" style="background:${bg}"/><span>${val}${unit}</span></label>`;
  }

  function renderOverlayContent() {
    const main = "星轨落在静谧的窗台";
    const sub = state.show_translation ? "Starlight settles softly on the window sill" : "";
    const prev = "夜风轻轻拂过记忆边缘";
    const next = "微光会照亮下一段旅程";
    const sweepCls = state.render_mode === "yrc" ? "lyr-sweep" : "";
    switch (state.style) {
      case "dual":
        return `<div class="lyr-main ${sweepCls}" style="text-align:left">${main}</div>
          <div class="lyr-dim" style="text-align:right">${next}</div>`;
      case "focus":
        return `<div class="lyr-main ${sweepCls}">${main}</div>
          ${state.show_translation ? `<div class="lyr-sub">${sub}</div>` : `<div class="lyr-dim">NEXT · ${next}</div>`}`;
      case "vinyl_ribbon":
        return `<div class="lyr-disc" aria-hidden="true"></div>
          <div><div class="lyr-main ${sweepCls}" style="font-size:0.86em">${main}</div>
          ${sub ? `<div class="lyr-sub">${sub}</div>` : ""}</div>`;
      case "editorial":
        return `<div class="lyr-main ${sweepCls}">${main}</div>
          ${sub ? `<div class="lyr-sub">星轨微光</div>` : ""}`;
      case "cinema":
        return `<div class="lyr-main ${sweepCls}">${main}</div>
          ${sub ? `<div class="lyr-sub">${sub}</div>` : ""}`;
      case "kinetic":
        return `<div class="lyr-main ${sweepCls}">星轨 <span style="font-size:1.18em">落</span> 在静谧窗台</div>
          ${sub ? `<div class="lyr-sub">${sub}</div>` : ""}`;
      case "fluid":
      default:
        return `<div class="lyr-dim">${prev}</div>
          <div class="lyr-main ${sweepCls}">${main}</div>
          ${sub ? `<div class="lyr-sub">${sub}</div>` : ""}
          <div class="lyr-dim">${next}</div>`;
    }
  }

  function renderStage() {
    const isLight = resolveLightInk();
    const isFloat = state.layer === "floating";
    const canDrag = state.drag_unlocked && state.anchor === "floating" && state.width_mode === "standard";
    const widthStyle =
      state.style === "editorial"
        ? "width:auto;"
        : state.width_mode === "full"
          ? "left:12px;right:12px;width:auto;"
          : state.width_mode === "half"
            ? "left:25%;right:25%;width:auto;"
            : state.position && state.anchor === "floating"
              ? `left:${state.position[0]}px;top:${state.position[1]}px;`
              : state.anchor === "above_taskbar"
                ? "left:50%;transform:translateX(-50%);bottom:54px;"
                : state.anchor === "screen_bottom"
                  ? "left:50%;transform:translateX(-50%);bottom:14px;"
                  : "left:50%;transform:translateX(-50%);top:72px;";
    const bars = Array.from({ length: 28 }, (_, i) => {
      const h = 8 + Math.round(Math.abs(Math.sin(i * 0.55)) * 18);
      return `<i style="height:${h}px"></i>`;
    }).join("");
    const fontPx = Math.max(13, Math.round(state.font_size * 0.85));
    const opacityVal = (state.opacity / 100).toFixed(2);
    const dodgeCls = isFloat && state.hover_dodge ? " is-dodge" : "";
    const unlockCls = canDrag ? " is-unlocked" : "";

    return `
      <div class="lyr-stage" data-wp="${state.wallpaper}" id="lyr-stage">
        ${state.showSpectrum ? `<div class="lyr-mock-spectrum" aria-hidden="true">${bars}</div>` : ""}
        ${
          state.showWorkWindow
            ? `<div class="lyr-mock-win" id="lyr-mock-win" style="left:${state.winPos.x}px;top:${state.winPos.y}px;">
                <div class="lyr-mock-win-head">
                  <span class="lyr-mock-win-dot"></span><span class="lyr-mock-win-dot"></span>
                  <span>模拟工作窗口</span>
                </div>
                <div class="lyr-mock-win-body">拖动此窗口验证层级：<br>· 悬浮置顶位于窗口上方<br>· 桌面背景层位于窗口下方</div>
              </div>`
            : ""
        }
        ${
          state.enabled && state.livePreview
            ? `<div id="lyr-overlay" class="lyr-overlay ${isFloat ? "is-floating" : "is-background"}${isLight ? " is-light" : ""}${unlockCls}${dodgeCls}"
                data-style="${state.style}"
                style="font-size:${fontPx}px;text-align:${state.align};opacity:${opacityVal};${widthStyle}">
                ${renderOverlayContent()}
              </div>`
            : ""
        }
        <div class="lyr-stage-bar">
          <div style="display:flex;gap:6px;flex-wrap:wrap;">
            ${WALLPAPERS.map(
              ([id, name]) =>
                `<button type="button" class="lyr-stage-chip" data-lyr-wp="${id}" style="${state.wallpaper === id ? "border-color:#7dd3fc;color:#7dd3fc;" : ""}">${name}</button>`,
            ).join("")}
          </div>
          <div style="display:flex;gap:6px;flex-wrap:wrap;">
            <button type="button" class="lyr-stage-chip" data-lyr-flag="showSpectrum">频谱：${state.showSpectrum ? "开" : "关"}</button>
            <button type="button" class="lyr-stage-chip" data-lyr-flag="showWorkWindow">工作窗口：${state.showWorkWindow ? "开" : "关"}</button>
            <button type="button" class="lyr-stage-chip" data-lyr-flag="livePreview">实时预览：${state.livePreview ? "开" : "关"}</button>
          </div>
        </div>
      </div>`;
  }

  function renderLyricsPage() {
    const isBackground = state.layer === "background";
    const coreCard = card(
      row("开启桌面歌词", lyrToggle("enabled", "开启桌面歌词"), "纯歌词展示，不包含任何播放控制按钮"),
      ...(multiPreview ? [
        row("同步到其他屏幕", lyrToggle("mirror", "同步到其他屏幕"),
          state.mirror ? "模拟主屏和副屏同步显示，全屏时仅隐藏所在屏幕的歌词" : "拖动歌词可记住所选屏幕，断开时暂回主屏"),
      ] : []),
      row("挂载层级", lyrSelect("layer", LAYERS), "悬浮置顶盖在窗口上方；桌面背景层位于工作窗口之下"),
      row("歌词设计", lyrSelect("style", LYRIC_STYLES)),
      row("动效模式", lyrSelect("render_mode", RENDER_MODES)),
      row("双语译文", lyrToggle("show_translation", "双语译文")),
      row("鼠标穿透锁定", lyrToggle("click_through", "鼠标穿透锁定"), "开启后不误触下层窗口，按住 Alt 可临时解锁"),
      `<div class="${isBackground ? "lyr-row-disabled" : ""}">` +
        row(
          "悬浮鼠标避让",
          lyrToggle("hover_dodge", "悬浮鼠标避让", isBackground),
          isBackground ? "仅悬浮置顶层级可用" : "鼠标经过时平滑淡出，按住 Alt 暂停避让",
        ) +
        `</div>`,
    );

    const layoutCard = card(
      row(
        "外观与布局",
        button(state.showDetails ? "收起" : "展开", "lyrDetails"),
        "调整对齐、字号、透明度、锚点、时间偏移或恢复默认布局",
      ),
    );

    const detailsCard = state.showDetails
      ? card(
          row("对齐方式", lyrSelect("align", ALIGNS)),
          row("基准字号", lyrSlider("font_size", 16, 38, 1, " px")),
          row("整体不透明度", lyrSlider("opacity", 25, 100, 1, "%")),
          row("对齐锚点", lyrSelect("anchor", ANCHORS)),
          row("铺展宽度", lyrSelect("width_mode", WIDTH_MODES)),
          row(
            "解锁布局拖拽",
            lyrToggle("drag_unlocked", "解锁布局拖拽"),
            "仅在「自由悬浮 + 标准宽度」下可拖动缩放（8px 网格吸附）",
          ),
          row("明暗策略", lyrSelect("theme_mode", THEME_MODES)),
          row("全屏自动隐退", lyrToggle("pause_fullscreen", "全屏自动隐退")),
          row("电池省电降帧", lyrToggle("battery_saver", "电池省电降帧")),
          row(
            "时间轴偏移",
            bar(
              `<button type="button" data-lyr-offset="-500">-0.5s</button>`,
              `<span style="min-width:54px;text-align:center;font-variant-numeric:tabular-nums;">${formatOffset(state.offset_ms)}</span>`,
              `<button type="button" data-lyr-offset="500">+0.5s</button>`,
            ),
          ),
          row(
            "恢复默认布局",
            `<button type="button" data-lyr-reset-layout="1">恢复默认布局</button>`,
            "仅重置位置、尺寸、锚点与宽度，保留已选样式、字号与译文偏好",
          ),
        )
      : "";

    return renderStage() + coreCard + layoutCard + detailsCard;
  }

  const origDesktopPage = desktopPage;
  desktopPage = function () {
    if (p === lyricsId) return renderLyricsPage();
    return origDesktopPage();
  };

  document.addEventListener(
    "click",
    (event) => {
      const target = event.target;
      if (target.closest('[data-action="lyrDetails"]')) {
        event.stopPropagation();
        state.showDetails = !state.showDetails;
        render();
        return;
      }
      const toggleBtn = target.closest("[data-lyr-toggle]");
      if (toggleBtn) {
        event.stopPropagation();
        const key = toggleBtn.dataset.lyrToggle;
        state[key] = !state[key];
        render();
        return;
      }
      const wpBtn = target.closest("[data-lyr-wp]");
      if (wpBtn) {
        event.stopPropagation();
        state.wallpaper = wpBtn.dataset.lyrWp;
        render();
        return;
      }
      const flagBtn = target.closest("[data-lyr-flag]");
      if (flagBtn) {
        event.stopPropagation();
        const key = flagBtn.dataset.lyrFlag;
        state[key] = !state[key];
        render();
        return;
      }
      const offBtn = target.closest("[data-lyr-offset]");
      if (offBtn) {
        event.stopPropagation();
        const delta = Number(offBtn.dataset.lyrOffset);
        state.offset_ms = Math.max(-10000, Math.min(10000, state.offset_ms + delta));
        render();
        showLyricsToast("偏移已调至 " + formatOffset(state.offset_ms));
        return;
      }
      if (target.closest("[data-lyr-reset-layout]")) {
        event.stopPropagation();
        state.position = null;
        state.size = null;
        state.anchor = "center";
        state.width_mode = "standard";
        render();
        showLyricsToast("已恢复默认布局（保留样式、字号与译文）");
      }
    },
    true,
  );

  document.addEventListener(
    "change",
    (event) => {
      const sel = event.target.closest("[data-lyr-field]");
      if (!sel) return;
      event.stopPropagation();
      state[sel.dataset.lyrField] = sel.value;
      if (sel.dataset.lyrField === "layer" && state.layer === "background") {
        state.hover_dodge = false;
      }
      render();
    },
    true,
  );

  document.addEventListener(
    "input",
    (event) => {
      const rng = event.target.closest("[data-lyr-range]");
      if (!rng) return;
      event.stopPropagation();
      const key = rng.dataset.lyrRange;
      state[key] = Number(rng.value);
      const pct = ((state[key] - rng.min) / (rng.max - rng.min)) * 100;
      rng.style.background = `linear-gradient(to right,var(--accent) ${pct}%,var(--control) ${pct}%)`;
      const unit = key === "opacity" ? "%" : " px";
      if (rng.nextElementSibling) rng.nextElementSibling.textContent = state[key] + unit;
      const overlay = document.getElementById("lyr-overlay");
      if (overlay) {
        if (key === "font_size") overlay.style.fontSize = Math.max(13, Math.round(state.font_size * 0.85)) + "px";
        if (key === "opacity") overlay.style.opacity = (state.opacity / 100).toFixed(2);
      }
    },
    true,
  );

  // 画布内拖拽：模拟工作窗口 & 解锁布局后的 8px 网格吸附歌词框
  let dragging = null;
  document.addEventListener("pointerdown", (event) => {
    const win = event.target.closest("#lyr-mock-win");
    const overlay = event.target.closest("#lyr-overlay.is-unlocked");
    const stage = document.getElementById("lyr-stage");
    if (!stage) return;
    if (win) {
      dragging = {
        kind: "win",
        el: win,
        sx: event.clientX,
        sy: event.clientY,
        ox: state.winPos.x,
        oy: state.winPos.y,
      };
      win.setPointerCapture(event.pointerId);
    } else if (overlay) {
      const sRect = stage.getBoundingClientRect();
      const oRect = overlay.getBoundingClientRect();
      dragging = {
        kind: "overlay",
        el: overlay,
        sx: event.clientX,
        sy: event.clientY,
        ox: oRect.left - sRect.left,
        oy: oRect.top - sRect.top,
      };
      overlay.setPointerCapture(event.pointerId);
    }
  });
  document.addEventListener("pointermove", (event) => {
    if (!dragging) return;
    const dx = event.clientX - dragging.sx;
    const dy = event.clientY - dragging.sy;
    if (dragging.kind === "win") {
      state.winPos = {
        x: Math.max(0, Math.round(dragging.ox + dx)),
        y: Math.max(0, Math.round(dragging.oy + dy)),
      };
      dragging.el.style.left = state.winPos.x + "px";
      dragging.el.style.top = state.winPos.y + "px";
    } else if (dragging.kind === "overlay") {
      const x = Math.max(0, Math.round((dragging.ox + dx) / 8) * 8);
      const y = Math.max(0, Math.round((dragging.oy + dy) / 8) * 8);
      state.position = [x, y];
      dragging.el.style.left = x + "px";
      dragging.el.style.top = y + "px";
      dragging.el.style.transform = "none";
    }
  });
  document.addEventListener("pointerup", () => {
    dragging = null;
  });

  if (!currentSettings && personalGroupIdx >= 0) {
    const tabIdx = groups[personalGroupIdx][2].findIndex((tab) => tab[1] === lyricsId);
    nav(personalGroupIdx, tabIdx);
  }
})();
