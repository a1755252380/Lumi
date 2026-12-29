const readingGroups = [
  {
    name: "硬件监控",
    styles: { sparkline: "微趋势曲线", precision_gauge: "精密仪表" },
    sizes: ["中卡", "小卡", "宽卡"],
    states: ["日常负载", "无 GPU", "无传感器", "零值", "满载"],
    hint: "精修版对齐百分比，标出示例采样峰值。小卡只绘制 CPU 图形，未接入的项目不占位。",
    draw: hardware,
  },
  {
    name: "外设电量",
    styles: { device_rack: "外设电量" },
    sizes: ["中卡", "小卡"],
    states: ["常用设备", "左右耳", "低电量", "充电中", "电量未知", "无设备"],
    hint: "小卡显示前两台设备，中卡最多三台。充电用闪电标记，低电量同时显示文字，未知电量不作零值处理。",
    draw: battery,
  },
  {
    name: "极简日历",
    styles: { tear_page: "极简日历" },
    sizes: ["方卡", "小卡"],
    states: ["本月示例", "闰年二月", "六行月", "跨年"],
    hint: "左右两侧可同步翻月，点「今」回到示例日期。周一为每周第一天，小卡保留当天日期和星期。",
    draw: calendar,
  },
  {
    name: "倒数日",
    styles: { milestone: "倒数日" },
    sizes: ["中卡", "小卡", "方卡"],
    states: ["即将到来", "今天", "已过期", "四位天数", "长标题"],
    hint: "以 2026 年 12 月 29 日为示例今天。精修版分开事件名与时间方向，长标题可悬停查看。",
    draw: countdown,
  },
];
let monthOffset = 0;
function hardware(id, state, fine, small) {
  if (state === "无传感器") return '<div class="empty">暂无传感器数据</div>';
  const metrics = [
    ["CPU", [19, 25, 18, 39, 27, 52, 43, 28, 32]],
    ["内存", [48, 52, 49, 58, 60, 55, 56, 58, 58]],
    ["GPU", [16, 9, 13, 31, 24, 28, 12, 15, 12]],
  ];
  if (state === "无 GPU") metrics.pop();
  const gauge = id === "precision_gauge";
  const parts = metrics.map(([key, data]) => {
    const samples = data.map((v) =>
      state === "满载" ? 100 : state === "零值" ? 0 : v,
    );
    const value = samples.at(-1),
      peak = Math.max(...samples);
    const points = samples.map((v, i) => [5 + i * 11.25, 43 - v * 0.4]);
    const [x, y] = points[samples.indexOf(peak)];
    const graph = gauge
      ? `<svg viewBox="0 0 100 62"><path d="M8 51a42 42 0 0 1 84 0" stroke="var(--line)" stroke-width="8"/><path d="M8 51a42 42 0 0 1 84 0" pathLength="100" stroke-dasharray="${value} 100" stroke-width="8"/>${fine ? Array.from({ length: 11 }, (_, i) => `<path transform="rotate(${i * 18 - 90} 50 51)" d="M50 16v${i % 5 ? 3 : 6}" />`).join("") : ""}</svg>`
      : `<svg viewBox="0 0 100 48"><polyline points="${points.join(" ")}"/>${fine ? `<circle cx="${x}" cy="${y}" r="2.5" fill="currentColor"/>` : ""}</svg>`;
    return `<div class="sensor"><span>${key}</span><b>${value}<small>%</small></b>${graph}${fine && !small && !gauge ? `<small>峰值 ${peak}%</small>` : ""}</div>`;
  });
  if (small)
    return (
      parts[0] +
      `<small>${metrics
        .slice(1)
        .map(
          ([k, d]) =>
            k +
            " " +
            (state === "满载" ? 100 : state === "零值" ? 0 : d.at(-1)) +
            "%",
        )
        .join(" · ")}</small>`
    );
  return parts.join("");
}
function battery(id, state, fine, small) {
  if (state === "无设备") return '<div class="empty">暂无在线外设</div>';
  const level = { 低电量: 8, 充电中: 36, 电量未知: null };
  const rows =
    state === "左右耳"
      ? [
          ["左耳", 82],
          ["右耳", 37],
          ["充电盒", 64],
        ]
      : [
          ["耳机", state in level ? level[state] : 82],
          ["键盘", 64],
          ["鼠标", 37],
        ];
  return rows
    .slice(0, small ? 2 : 3)
    .map(([name, value], i) => {
      const charging = i === 0 && state === "充电中",
        low = value !== null && value < 20;
      const icon =
        {
          键盘: "M2 6h20v12H2zM5 10h14M7 14h10",
          鼠标: "M6 9a6 6 0 0 1 12 0v6a6 6 0 0 1-12 0zM12 4v6",
          充电盒: "M3 7h18v8q0 4-4 4H7q-4 0-4-4zM3 12h18",
        }[name] || "M3 16v-4a9 9 0 0 1 18 0v4M3 13h4v7H3zM17 13h4v7h-4z";
      return `<div class="device ${low ? "low" : ""}"><svg viewBox="0 0 24 24"><path d="${icon}"/></svg><span>${name}</span><b>${charging ? "ϟ " : ""}${value === null ? "—" : value + "%"}</b><div class="charge">${value === null ? "" : `<i style="width:${value}%"></i>`}</div>${fine && (low || charging || value === null) ? `<small>${low ? "低电量" : charging ? "充电中" : "未知"}</small>` : ""}</div>`;
    })
    .join("");
}
function calendar(id, state, fine, small) {
  const [year, month, day] = {
    本月示例: [2026, 12, 29],
    闰年二月: [2024, 2, 29],
    六行月: [2026, 8, 31],
    跨年: [2026, 12, 31],
  }[state];
  const date = new Date(year, month - 1, day);
  if (small)
    return `<div class="leaf"><span>${month}月</span><span>星期${"日一二三四五六"[date.getDay()]}</span><b>${day}</b><small>${year} 年</small></div>`;
  const start = new Date(year, month - 1 + monthOffset, 1),
    end = new Date(year, month + monthOffset, 0);
  const offset = (start.getDay() + 6) % 7;
  const buttons = ["上个月", "回到今天", "下个月"]
    .map(
      (label, i) =>
        `<button data-month="${i - 1}" aria-label="${label}">${["‹", "今", "›"][i]}</button>`,
    )
    .join("");
  return `<div class="month"><b>${start.getFullYear()}年${start.getMonth() + 1}月</b>${buttons}</div><div class="week">${[..."一二三四五六日"].map((d) => "<small>" + d + "</small>").join("")}</div><div class="days">${"<span></span>".repeat(offset)}${Array.from({ length: end.getDate() }, (_, i) => `<span class="${monthOffset === 0 && i + 1 === day ? "today" : ""}">${i + 1}</span>`).join("")}</div>`;
}
function countdown(id, state, fine, small) {
  const [title, delta] = {
    即将到来: ["春日旅行", 68],
    今天: ["生日", 0],
    已过期: ["冬日音乐会", -12],
    四位天数: ["五年纪念日", 1826],
    长标题: ["和好朋友一起去北方看第一场雪的冬日旅行", 18],
  }[state];
  const date = new Date(Date.UTC(2026, 11, 29 + delta))
    .toISOString()
    .slice(0, 10);
  const prefix = delta === 0 ? "今天" : delta < 0 ? "已过" : "距离";
  return (
    `<div class="event"><div class="cut" title="${title}">${fine ? "" : prefix + " · "}${title}</div><div class="remaining">${fine ? "<span>" + prefix + "</span>" : ""}${fine && !delta ? "" : `<b>${Math.abs(delta)}</b>天`}</div><small>${date}</small></div>` +
    (small
      ? ""
      : '<div class="others">其他倒数日<small>暂无其他倒数日</small></div>')
  );
}
