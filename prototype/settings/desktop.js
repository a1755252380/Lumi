const stage = (content, tools = "", hint = "") =>
  '<div class="stage">' +
  content +
  '<div class="bar">' +
  (hint ? '<span class="hint">' + hint + "</span>" : "<span></span>") +
  bar(...tools) +
  "</div></div>";
const face = (i) =>
  '<svg viewBox="0 0 48 24" style="width:48px;height:24px;stroke:none;vertical-align:middle">' +
  faces[i][2] +
  "</svg>";
function slotOrder(track, heading) {
  const items = v[track],
    limit = track === "slots" ? 10 : 6;
  return card(
    row(heading, button("+ 空插槽", "addSlot:" + track, "", items.length >= limit)),
    ...items.map(
      (l, i) =>
        '<div draggable="true" data-track="' +
        track +
        '" data-slot="' +
        i +
        '">' +
        row(
          "⠿　" + (i + 1) + "　" + esc(l),
          bar(
            button("↑", "up:" + i + ":" + track, "", i === 0),
            button("↓", "down:" + i + ":" + track, "", i === items.length - 1),
            l === "空插槽" ? button("移除", "removeSlot:" + i + ":" + track) : "",
          ),
        ) +
        "</div>",
    ),
  );
}
function island() {
  const open = v.expanded;
  const edge = v["1.3"] || 0,
    side = ["top", "bottom", "left", "right"][edge];
  const style = v["1.2"] === 2 ? "lightIsland" : "";
  const slot = v.slots[v.slotView || 0] || "搭子";
  const detail =
    {
      搭子: "今天也慢慢来",
      音乐: "◀　Ⅱ　▶",
      置物: "待办　 ·　 剪贴板",
      设备音频: "扬声器　65%",
      额度: "Codex　88%",
      天气: v.city + "　23°C",
      邮箱: v.mail[0] || "暂无关联邮箱",
      扩展: v.plugins[0] || "暂无插件",
    }[slot] || "";
  const preview = stage(
    (v.avoid ? '<div class="mock">模拟前台窗口</div>' : "") +
      button(
        (v["1.19"] ? face(v.face || 0) : "Lumi") +
          (open ? "<br>" + esc(slot) + "　 ·　 " + esc(detail) : "　12:30"),
        "toggle:expanded",
        "island " +
          style +
          " skin" +
          (v["1.16"] || 0) +
          " " +
          (open ? "expanded " : "") +
          (v.avoid ? "avoid " : "") +
          side +
          (!v["1.4"] && !edge ? " notch" : ""),
      ),
    [
      button(open ? "收起" : "展开", "toggle:expanded"),
      button("轻量提示", "preview"),
      button("模拟避让", "toggle:avoid", v.avoid ? "on" : ""),
    ],
    "点击灵动岛切换形态",
  );
  if (p === 0)
    return (
      preview +
      card(
        row(
          "展开与收起速度",
          bar(
            seg("speed", ["极速", "灵敏", "标准", "舒缓"], v.speed ?? 2, 208),
            button("微调", "toggle:fine"),
          ),
        ),
        v.fine ? field(0, "", "精确动画时长") : "",
        field(1),
        field(2),
        field(3),
      ) +
      list(4, 5, !val(4) && 6, !val(4) && val(6) && field(7, "drop"), !val(4) && val(6) && 8, 10, 16) +
      list(15, 11, 12, 14, 13) +
      list(field(9, "", "出场动画（点击预览）"))
    );
  switch (s) {
    case 0:
      return (
        preview +
        list(0, field(2, 166), field(1, 144)) +
        list(field(3, "grid"), 4) +
        list(field(5, 188), val(5) === 3 && 6, val(5) === 3 && 7) +
        list(8, 9, 10, 11) +
        list(field(12, 248), 13, 14, 15, field(16, 248), field(17, 248))
      );
    case 1:
      return (
        preview +
        card(row("编辑插槽模式", seg("mode", ["展开态", "静默态"]))) +
        (v.mode
          ? list(35, 36, 37) +
            slotOrder("left", "静默态左侧插槽顺序") +
            slotOrder("right", "静默态右侧插槽顺序")
          : slotOrder("slots", "展开态插槽"))
      );
    case 2:
      return preview + list(19, 20, 21, 22, 23);
    case 3: {
      const cats = ["全部", ...fields[1].slice(24, 35).map((f) => f[0])];
      const chips = cats.map((l, i) => button(l, "set:category:" + i, (v.category || 0) === i ? "on" : ""));
      return (
        preview +
        "<div>" +
        bar(...chips.slice(0, 6)) +
        "<br>" +
        bar(...chips.slice(6)) +
        "</div>" +
        cats
          .slice(1)
          .filter((c) => !v.category || cats[v.category] === c)
          .map((c) =>
            card(
              grid(
                c,
                faces
                  .map(([l, cat], i) =>
                    cat === c
                      ? button(
                          '<span style="display:block;background:#191921;color:white;border-radius:15px;margin:4px">' +
                            face(i) +
                            "</span>" +
                            l,
                          "set:face:" + i,
                          v.face === i ? "on" : "",
                        )
                      : "",
                  )
                  .filter(Boolean),
              ),
            ),
          )
          .join("")
      );
    }
    case 4:
      return (
        preview +
        card(
          title("气泡效果模拟"),
          ...[
            "侧翼胶囊 无缝对话泡 Linear流光条 空气感弹幕",
            "默认提示 正向反馈 轻度提醒 陪伴互动 纯简无点",
            "下方左指 下方右指 右侧齐平 左侧齐平 悬停冻结 挥走退场",
          ].map((a, i) =>
            row(["形态", "色调", "交互"][i], bar(...a.split(" ").map((l) => button(l, "bubble:" + l)))),
          ),
        ) +
        card(
          row("当前人格　" + esc(v.people[v.person || 0]), button("人格管理", currentSettings ? "nav:5:1" : "nav:4:1")),
          title("本地互动记忆与情绪"),
          sw("lively", "人格行为"),
          sw("encounter", "桌面奇遇"),
          sw("bond", "共同经历（本机加密保存）"),
          v.lively || v.encounter
            ? row("当前人格行为", select("temper", ["跟随人设", "温柔", "害羞", "活泼", "克制", "调皮"]))
            : "",
          v.bond ? row("查看或刷新当前人格的共同经历", button("查看", "bonds")) : "",
          row(
            "主动气泡最短间隔",
            select("intervalBubble", [
              "5 秒",
              "15 秒",
              "30 秒",
              "1 分钟",
              "5 分钟",
              "15 分钟",
              "30 分钟",
              "60 分钟",
            ]),
          ),
          sw("adaptive", "自适应频率"),
          row("", button("清除全部陪伴偏好并关闭", "clearPref", "danger")),
        ) +
        (currentSettings ? bubblePolicy() : "") +
        list(!currentSettings && 39, 40, 41, 42, 43, val(42) && 44, val(42) && 45) +
        card(
          row("管理模型和各功能使用的渠道", button("AI 调度", currentSettings ? "nav:5:0" : "nav:4:0")),
          row("后台文案池", bar(button("查看补货文案", "pool"), button("立即补货", "refill"))),
        )
      );
  }
}
const taskGroups = [
  [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 28, 29, 30, 31, 32, 33, 34, 35],
  [12, 13, 14, 15, 21, 22, 36, 37, 38, 39, 40, 41, 42],
  [16, 17, 18, 19, 20, 23, 24, 25, 26, 27],
];
function taskbar() {
  const idx = v.task || 0,
    drop = (i) => field(i, "drop");
  const colors = [
    "linear-gradient(90deg,#9380ED2E,#5B9BF82E)",
    "linear-gradient(90deg,#FFFFFF33,#FFFFFF14)",
    "linear-gradient(90deg,#202128D9,#343644D9)",
    "linear-gradient(90deg,#2C2F3A,#23252E)",
    "#d8dae2",
    "var(--accent)",
    "var(--wall)",
  ];
  const beautify = !!val(0),
    smart = !!val(4),
    previewMax = !!v.taskPreviewMax,
    canHide = beautify && val(12) > 1,
    isHidden = canHide && !!v.taskPreviewHidden;
  const activeMode = !beautify ? 3 : previewMax && smart ? val(3) : val(2);
  const tintOn = !!(val(9) || val(28));
  const opacity = Math.max(0, Math.min(1, (val(11) || 0) / 100));
  const tintHex = /^#[0-9a-fA-F]{6}$/.test(val(10) || "") ? val(10) : "#181818";
  const hexRgb = (h) => `${parseInt(h.slice(1, 3), 16)},${parseInt(h.slice(3, 5), 16)},${parseInt(h.slice(5, 7), 16)}`;
  const tintBase = val(28) ? "147,128,237" : hexRgb(tintHex);
  const endHex = /^#[0-9a-fA-F]{6}$/.test(val(29) || "") ? val(29) : "#2B4C7E";
  const barStyles = [
    tintOn && opacity > 0
      ? `background:rgba(${tintBase},${(opacity * 0.72).toFixed(2)});border-top:1px solid rgba(255,255,255,.16)`
      : "background:transparent;border-top:none",
    "background:rgba(255,255,255,.18);backdrop-filter:blur(10px);border-top:1px solid rgba(255,255,255,.22)",
    tintOn
      ? `background:rgba(${tintBase},${Math.min(0.92, 0.28 + opacity * 0.62).toFixed(2)});backdrop-filter:blur(14px);border-top:1px solid rgba(255,255,255,.18)`
      : "background:rgba(30,32,42,.84);backdrop-filter:blur(14px);border-top:1px solid rgba(255,255,255,.16)",
    "background:rgba(32,34,42,.95);border-top:1px solid rgba(255,255,255,.14)",
    "background:linear-gradient(90deg,rgba(48,46,71,.92),rgba(38,50,72,.92));border-top:1px solid rgba(255,255,255,.16)",
    tintOn
      ? `background:rgb(${tintBase});border-top:1px solid rgba(255,255,255,.16)`
      : "background:#1b1d26;border-top:1px solid rgba(255,255,255,.14)",
    `background:linear-gradient(90deg,rgba(${tintBase},${Math.min(1, 0.47 + opacity * 0.53).toFixed(2)}),rgba(${hexRgb(endHex)},${Math.min(1, 0.47 + opacity * 0.53).toFixed(2)}));border-top:1px solid rgba(255,255,255,.18)`,
  ];
  const infoText = ["↓1.2 MB/s ↑120 KB/s", "CPU 18%  RAM 42%", "↓1.2M ↑120K · CPU 18%  RAM 42%"][val(40) || 0];
  const infoBadge = '<span class="tpInfo">' + infoText + "</span>";
  const summary = !beautify
    ? "已暂停 · 原生任务栏"
    : [fields[3][2][3][activeMode], fields[3][12][3][val(12)], val(39) ? "信息组件" : ""].filter(Boolean).join(" · ");
  const preview =
    card(
      '<div class="pad">' +
        bar(
          "实时效果预览",
          bar(
            "<small>" + summary + "</small>",
            button(previewMax ? "桌面态" : "最大化态", "toggle:taskPreviewMax"),
            canHide ? button(isHidden ? "显示任务栏" : "模拟隐藏", "toggle:taskPreviewHidden") : "",
          ),
        ) +
        '<div class="taskPreview">' +
        (previewMax
          ? '<div class="tpWindow' +
            (isHidden ? " full" : "") +
            '"><span><i></i><i></i><i></i> 模拟最大化窗口</span></div>'
          : "") +
        (isHidden
          ? '<div class="tpWake" style="height:' + Math.max(3, Math.round((val(15) || 3) * 0.6)) + 'px"></div>'
          : '<div class="tpBar" style="' +
            barStyles[activeMode] +
            '">' +
            '<div class="tpLeft">' +
            (!beautify || !val(36) ? '<span class="tpWeather">☀ 23°</span>' : "") +
            (beautify && val(39) && val(41) === 1 ? infoBadge : "") +
            "</div>" +
            '<div class="tpCenter">' +
            '<i class="tpStart"></i>' +
            (!beautify || !val(37) ? '<span class="tpSearch">搜索</span>' : "") +
            (!beautify || !val(38) ? '<i class="tpTaskView"></i>' : "") +
            '<i style="background:#9380ED"></i><i style="background:#4CC38A"></i><i style="background:#E5A055"></i>' +
            "</div>" +
            '<div class="tpRight">' +
            (beautify && val(39) && val(41) === 0 ? infoBadge : "") +
            '<span class="tpClock">12:30</span>' +
            "</div></div>") +
        "</div></div>",
    ) +
    '<div class="tabs">' +
    ["外观", "智能隐藏与信息组件", "鼠标手势"]
      .map((l, i) => button(l, "set:task:" + i, "tab " + (idx === i ? "on" : "")))
      .join("") +
    button("⟲　恢复本分区默认", "resetTask") +
    "</div>";
  function material(i, l) {
    const items = fields[3][i][3].map((name, j) =>
      button(
        (j < 4 ? '<i style="background:' + colors[j] + '"></i>' : "") +
          (j === 0 && tintOn && val(11) > 0 ? "着色透明" : name),
        "set:3." + i + ":" + j,
        val(i) === j ? "on" : "",
      ),
    );
    return card(
      '<div class="pad material"><b>' +
        l +
        '</b><div class="grid">' +
        items.slice(0, 4).join("") +
        '</div><div class="grid">' +
        items.slice(4).join("") +
        "</div></div>",
    );
  }
  if (idx === 1)
    return (
      preview +
      list(drop(12), val(12) === 6 && 21, val(12) > 1 && 22, ...(val(12) > 1 ? [13, 14, 15] : [])) +
      list(36, 37, 38) +
      list(39, val(39) && drop(40), val(39) && drop(41), val(39) && 42)
    );
  if (idx === 2)
    return (
      preview + list(16, val(16) && drop(23), 17, val(17) && drop(24), 25, 18, 19, 20, drop(26), drop(27))
    );
  const hasGradient =
    val(2) === 6 ||
    val(3) === 6 ||
    val(5) === 7 ||
    val(6) === 6 ||
    val(7) === 7 ||
    (val(30) && (val(31) === 7 || val(32) === 7)) ||
    val(33) === 7;
  return (
    preview +
    list(0, 1) +
    list(4) +
    (val(4)
      ? '<div class="pair">' + material(2, "在桌面时") + material(3, "窗口最大化时") + "</div>"
      : material(2, "固定材质")) +
    (val(4)
      ? list(...[5, 6, 7, 33].map(drop)) +
        card(
          title("应用与屏幕规则"),
          ...v.rules.map(([l, m], i) =>
            row(esc(l), bar(select("rule" + i, fields[3][2][3], m), button("移除", "removeRule:" + i))),
          ),
          row(
            input("target", "应用名或屏幕，如 code.exe、DISPLAY2"),
            bar(select("material", fields[3][2][3]), button("添加", "addRule")),
          ),
        )
      : "") +
    list(
      28,
      !val(28) && 9,
      !val(28) && (val(9) || hasGradient) && 10,
      (val(28) || val(9) || hasGradient) && 11,
      hasGradient && 29,
    ) +
    list(30, val(30) && drop(31), val(30) && drop(32), 34, 35)
  );
}
function spectrum() {
  return (
    spectrumCanvas() +
    list(0,1,2,...range(4,13)) +
    list(...range(14, 23)) +
    list(24, 25, row("自定义频谱颜色", bar(input("hexDraft", "#9380ED"), button("应用", "hex"))))
  );
}
function desktopPage() {
  switch (p) {
    case 0:
    case 1:
      return island() + (p === 0 ? card(title("系统反馈"), sw("17.8", "音量、大小写和电源状态提示")) : "");
    case 2:
      return spectrum();
    case 3:
      return taskbar();
    case 4:
      return dockPage();
    case 5:
      return (
        list(0, 1) +
        ["播放设备", "录制设备"]
          .map((l, i) =>
            card(
              title(l),
              sw("audio" + i, i ? "麦克风（Realtek Audio）" : "扬声器（Realtek Audio）"),
              sw("headset" + i, "Bluetooth Headset"),
            ),
          )
          .join("")
      );
    case 6:
      return (
        card(
          row(
            bar("无线外设电量监控", toggle("6.1", "无线外设电量监控")),
            bar(seg("filter", ["全部", "在线"]), button("扫描", "scan", "", !val(1))),
          ),
          !val(1)
            ? row("无线外设监控已关闭")
            : !v.scanned
              ? row("暂未检测到无线外设")
              : row("无线鼠标", "82%") + (!v.filter ? row("蓝牙耳机", "离线") : ""),
          row("已适配设备与型号", button("查看支持列表", "supported")),
        ) + list(...range(2, 6))
      );
    case 15:
      return currentSettings ? hotkeysPage() : list(0, 1, 2);
    case 16:
      return widgetSwitches();
    case 17:
      return s ? effectsPage() : themeCenter();
  }
}
