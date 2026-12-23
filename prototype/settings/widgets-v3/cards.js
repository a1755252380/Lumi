const $ = (id) => document.getElementById(id);
const esc = (value) =>
  String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
const types = {
  clock: ["艺术时钟", "时间", "时区 秒数 日期"],
  weather: ["天气预报", "生活", "逐时 气温 离线"],
  music: ["音乐唱片", "生活", "播放 歌词 切歌"],
  todo: ["待办事项", "生活", "任务 重要 排序"],
  stats: ["硬件监控", "系统", "CPU 内存 GPU 网络"],
  calendar: ["极简日历", "时间", "月份 星期"],
  days: ["倒数日", "时间", "纪念日 正计时"],
  battery: ["外设电量", "系统", "耳机 鼠标 键盘"],
  friend: ["陪伴聊天", "生活", "Lumi 安静"],
};
const songs = [
  ["暮色来信", "南屿", ["晚风翻开一页海", "灯塔在岸边醒来", "等一颗星落进窗台"]],
  ["山间漫游", "林野", ["沿着松林的小路", "听风穿过山谷", "把脚步留在日暮"]],
  ["雨后的城", "澄光", ["雨停在旧巷口", "天空又明亮如初", "慢慢走过这条路"]],
];
const devices = ["耳机", "键盘", "鼠标"];
const levels = [82, 64, 37];
const materials = { glass: "毛玻璃", mica: "云母", metal: "金属", paper: "暖纸", bare: "无界" };
const sizes = ["小", "中", "大"];
const btn = (op, label, title = "") =>
  `<button data-do="${op}" title="${title}" aria-label="${title || label}">${label}</button>`;
const row = (...items) => `<div class="row">${items.join("")}</div>`;
const sub = (text) => `<small>${text}</small>`;
const bar = (value) => `<div class="bar"><i style="width:${value}%"></i></div>`;
const pad = (n) => String(n).padStart(2, "0");
const stamp = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

function defaults() {
  const cards = {};
  for (const id in types)
    cards[id] = {
      on: false,
      size: 1,
      scale: 100,
      mat: "follow",
      opacity: 76,
      locked: false,
      x: 0.5,
      y: 0.5,
    };
  const future = new Date();
  future.setDate(future.getDate() + 30);
  Object.assign(cards.clock, {
    on: true,
    x: 0.26,
    y: 0.22,
    mat: "bare",
    style: "minimal",
    zone: "local",
    date: true,
  });
  Object.assign(cards.weather, { on: true, x: 0.75, y: 0.22, city: "杭州" });
  Object.assign(cards.music, { on: true, x: 0.26, y: 0.76, lyrics: true });
  Object.assign(cards.todo, {
    on: true,
    x: 0.75,
    y: 0.76,
    items: ["整理旅行照片", "预订周末车票", "给绿植浇水"].map((text, i) => ({
      text,
      done: i === 2,
      star: i === 0,
    })),
    filter: "全部",
  });
  Object.assign(cards.stats, { cpu: true, mem: true, gpu: true, net: true });
  Object.assign(cards.days, { title: "下一次旅行", target: stamp(future) });
  Object.assign(cards.battery, { device: "全部" });
  return {cards,global:"glass",wall:"dusk",adapt:true,plans:[]};
}
// 播放状态和翻月属于预览会话，不写入布局快照。
const player = { track: 0, sec: 42, playing: false, source: "本地音乐" };

function content(id, c) {
  const small = c.size === 0,
    big = c.size === 2,
    now = new Date();
  switch (id) {
    case "clock": {
      const opts = c.zone === "local" ? {} : { timeZone: c.zone };
      const time = now.toLocaleTimeString("en-GB", {
        ...opts,
        hour: "2-digit",
        minute: "2-digit",
        hourCycle: "h23",
        ...(c.seconds ? { second: "2-digit" } : {}),
      });
      const hh = Number(time.slice(0, 2));
      const digits = c.half ? pad(hh % 12 || 12) + time.slice(2) : time;
      const date = now.toLocaleDateString("zh-CN", {
        ...opts,
        month: "long",
        day: "numeric",
        weekday: "long",
      });
      return `<div class="center time ${c.style}" style="${c.seconds ? "font-size:" + [30, 45, 54][c.size] + "px" : ""}">${digits
        .split(":")
        .map((n) => "<span>" + n + "</span>")
        .join(":")}</div>
      <div class="center">${c.half ? (hh < 12 ? "上午 " : "下午 ") : ""}${c.date ? (small ? date.split("星期")[0] : date) : ""}</div>
      ${big ? sub({ local: "本地时间", "Asia/Shanghai": "上海", "Europe/London": "伦敦", "America/New_York": "纽约" }[c.zone] + " · " + (c.half ? "12" : "24") + " 小时制") : ""}`;
    }
    case "music": {
      const [name, artist, lines] = songs[player.track];
      if (player.source === "无播放器") return "暂无播放器" + sub("在属性中切换模拟音源");
      return (
        row(
          '<div class="disc"></div>',
          `<div class="line"><b>${name}</b><br>${sub(artist + " · " + player.source)}</div>`,
        ) +
        (!small && c.lyrics
          ? `<div class="center">${lines[Math.floor(player.sec / 10) % 3]}</div>`
          : "") +
        (big
          ? row(
              sub(Math.floor(player.sec / 60) + ":" + pad(player.sec % 60)),
              '<input aria-label="播放进度" data-seek type="range" max="179" value="' +
                player.sec +
                '">' +
                sub("3:00"),
            )
          : "") +
        row(
          btn("prev", "◀Ⅰ", "上一首"),
          btn("play", player.playing ? "Ⅱ" : "▶", player.playing ? "暂停" : "播放"),
          btn("next", "Ⅰ▶", "下一首"),
        )
      );
    }
    case "weather": {
      const temp = c.city === "杭州" ? 18 : 23;
      return (
        row(`<b>${c.city}</b>`, sub(c.offline ? "离线缓存" : "晴间多云")) +
        row(`<span class="num">${temp}°</span>`, '<span class="num">☀</span>') +
        (!small ? sub(`体感 ${temp - 1}°　湿度 56%　更新于 14:00`) : "") +
        (big
          ? row(
              ...[0, 1].map((k) =>
                sub([0, 1].map((j) => `${15 + k * 2 + j}时 ${temp - k * 2 - j}°`).join("　")),
              ),
            )
          : "")
      );
    }
    case "todo": {
      const left = c.items.filter((t) => !t.done).length;
      const visible = c.items
        .map((t, i) => ({ ...t, i }))
        .filter(
          (t) =>
            (!c.hide || !t.done) && (c.filter === "全部" || (c.filter === "重要" ? t.star : !t.done)),
        );
      return (
        row(`<b>待办事项 · ${left}</b>`, btn("taskAdd", "＋", "添加待办")) +
        visible
          .slice(0, [1, 3, 5][c.size])
          .map(
            (t) =>
              `<button class="task" data-do="check:${t.i}" aria-pressed="${t.done}">${t.done ? "☑" : "☐"}<span class="line ${t.done ? "done" : ""}">${esc(t.text)}</span>${t.star ? "★" : ""}</button>`,
          )
          .join("") +
        (!visible.length ? sub("当前筛选下没有待办") : "") +
        (big ? bar(c.items.length ? (1 - left / c.items.length) * 100 : 0) : "")
      );
    }
    case "stats": {
      const data = [
        ["cpu", "CPU", c.high ? 93 : 28],
        ["mem", "内存", 56],
        ["gpu", "GPU", 36],
        ["net", "网络", 12],
      ].filter(([key]) => c[key]);
      return (
        data
          .slice(0, [1, 2, 4][c.size])
          .map(
            ([key, name, value]) =>
              row(name, `<b>${value}${key === "net" ? " MB/s" : "%"}</b>`) + bar(value),
          )
          .join("") + (big ? sub("近 30 秒　▁▂▄▃▅▂▃▆▃▅▂" + (c.high ? "▇█" : "▃▂")) : "")
      );
    }
    case "days": {
      const today = stamp(now),
        d = new Date(c.target + "T00:00:00Z");
      if (c.annual) {
        const next = (y) => new Date(Date.UTC(y, d.getUTCMonth(), d.getUTCDate()));
        let event = next(now.getFullYear());
        if (event < Date.parse(today)) event = next(now.getFullYear() + 1);
        d.setTime(event.getTime());
      }
      const days = (d - Date.parse(today)) / 86400000;
      return (
        `<b class="line">${esc(c.title)}</b><div>${days === 0 ? "就是今天" : (days > 0 ? "还有" : "已过") + ' <span class="num">' + Math.abs(days) + "</span> 天"}</div>` +
        (small ? "" : sub(d.toISOString().slice(0, 10))) +
        (big
          ? sub(c.annual ? "每年重复" : "单次事件") +
            bar(100 - Math.min(100, (Math.abs(days) * 100) / 365))
          : "")
      );
    }
    case "calendar": {
      const month=c.month||0;
      const first = new Date(now.getFullYear(), now.getMonth() + month, 1);
      const y = first.getFullYear(),
        m = first.getMonth();
      const weekdays = c.sunday ? "日一二三四五六" : "一二三四五六日";
      const offset = (first.getDay() + (c.sunday ? 0 : 6)) % 7;
      const cells = Array.from(
        { length: new Date(y, m + 1, 0).getDate() },
        (_, i) =>
          `<${!month && i + 1 === now.getDate() ? "b" : "span"}>${i + 1}</${!month && i + 1 === now.getDate() ? "b" : "span"}>`,
      );
      return (
        row(
          btn("monthPrev", "‹", "上个月"),
          btn("today", y + "年" + (m + 1) + "月", "回到本月") + btn("monthNext", "›", "下个月"),
        ) +
        (small
          ? sub(
              month
                ? "点击月份回到本月"
                : now.toLocaleDateString("zh-CN", { day: "numeric", weekday: "long" }),
            )
          : `<div class="grid">${[...weekdays].map(sub).join("")}${"<i></i>".repeat(offset)}${cells.join("")}</div>`) +
        (big ? sub("今天 · " + stamp(now)) : "")
      );
    }
    case "battery":
      return c.empty
        ? "没有已连接的设备" + sub("连接后自动显示电量")
        : devices
            .map((name, i) => ({ name, value: levels[i] }))
            .filter((d) => c.device === "全部" || c.device === d.name)
            .slice(0, c.size + 1)
            .map(
              (d) =>
                row(d.name, "<b>" + d.value + "%</b>") +
                bar(d.value) +
                (big && d.name === "耳机" ? sub("左耳 82% · 右耳 87%") : ""),
            )
            .join("");
    case "friend":
      return (
        row("<b>✦ Lumi</b>", sub(c.quiet ? "安静中" : "在线")) +
        (!small ? "今天想聊点什么？" : "") +
        (big ? sub("当前为离线体验，消息只留在本页。") : "") +
        btn("chat", "打开聊天")
      );
  }
}
