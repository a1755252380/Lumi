const dimensions = {
  中卡: [352, 168],
  小卡: [168, 168],
  宽卡: [520, 216],
  横条: [312, 104],
  方卡: [352, 352],
};
const groups = [
  {
    name: "艺术时钟",
    styles: {
      minimal_poster: "巨幕极简",
      mechanical_flip: "机械翻页",
      swiss_analog: "瑞士表盘",
      editorial_serif: "杂志衬线",
    },
    sizes: ["中卡", "小卡", "宽卡", "横条"],
    states: ["整点前", "整点后", "跨日前", "跨日后"],
    hint: "点击下一秒比较整点与跨日。精修版固定时分位置，弱化秒数，区分整点和分钟刻度。",
  },
  {
    name: "天气预报",
    styles: { solar_arc: "天气实况" },
    sizes: ["中卡", "小卡", "方卡"],
    states: ["晴间多云", "负温", "长地名", "离线无数据", "过期缓存"],
    hint: "温度和天气状况优先显示。长地名可悬停查看，过期示例仅模拟缓存标记。",
  },
  {
    name: "音乐唱片",
    styles: {
      vinyl: "黑胶唱片",
      frosted_album: "磨砂封面",
      lyric_focus: "歌词焦点",
    },
    sizes: ["中卡", "横条", "小卡", "方卡"],
    states: ["播放中", "暂停", "长歌名", "无封面", "无会话", "无歌词"],
    hint: "两侧播放键同步。精修版为控制区留出固定空间，长歌名可悬停查看。",
  },
  ...readingGroups,
];
let group, time, track, playing;
const options = (labels) => labels.map((x) => `<option>${x}</option>`).join("");
function selectGroup(i) {
  group = groups[i];
  document
    .querySelectorAll("nav button")
    .forEach((b, j) => b.setAttribute("aria-pressed", i === j));
  $("size").innerHTML = options(group.sizes);
  $("state").innerHTML = options(group.states);
  $("hint").textContent = group.hint;
  $("sec").hidden = $("step").hidden = i !== 0;
  reset();
}
function reset() {
  monthOffset = 0;
  time = [35999, 36000, 86399, 86400][$("state").selectedIndex];
  track = 0;
  playing = $("state").value !== "暂停";
  render();
}
function clock(id, fine) {
  const h = Math.floor(time / 3600) % 24,
    m = Math.floor(time / 60) % 60,
    s = time % 60;
  const date = time >= 86400 ? "1月1日 周五" : "12月31日 周四";
  const sec = $("seconds").checked;
  const dial = id === "swiss_analog";
  const small = $("size").value === "小卡";
  const digits = `<div class="digits"><b>${pad(h)}</b><span>:</span><b>${pad(m)}</b><em>${sec ? ":" + pad(s) : ""}</em></div>`;
  const hand = (angle, length, width, color = "currentColor") =>
    `<line x1="50" y1="50" x2="50" y2="${50 - length}" stroke="${color}" stroke-width="${width}" transform="rotate(${angle} 50 50)"/>`;
  const face = dial
    ? `<svg viewBox="0 0 100 100" class="dial">${Array.from({ length: 60 }, (_, i) => `<path d="M50 3v${i % 5 ? 3 : fine ? 9 : 6}" stroke="currentColor" opacity="${i % 5 ? 0.42 : 1}" stroke-width="${i % 5 ? 0.8 : fine ? 2.5 : 1.5}" transform="rotate(${6 * i} 50 50)"/>`).join("")}${hand(h * 30 + m / 2, 24, 4)}${hand(m * 6 + s / 10, 36, 2.5)}${sec ? hand(s * 6, 42, 1.4, "#ef553e") : ""}<circle cx="50" cy="50" r="3" fill="currentColor"/></svg>`
    : "";
  return (
    face +
    (dial && small
      ? ""
      : `<div class="readout">${digits}<small>${date}</small></div>`)
  );
}
function weather(state, fine) {
  if (state === "离线无数据")
    return "<strong>等待天气数据同步</strong><small>联网后自动更新当地实况</small>";
  const cold = state === "负温",
    stale = state === "过期缓存";
  const city =
    state === "长地名" ? "新疆维吾尔自治区 · 克孜勒苏柯尔克孜自治州" : "杭州";
  const condition = cold ? "小雪" : "晴间多云";
  const icon = `<div class="sky">${cold ? "❄" : "<i></i><b></b>"}</div>`;
  const temp = `<strong>${cold ? "−18" : "23"}°</strong>`;
  const split = fine || $("size").value !== "中卡";
  const status = `<small>${split ? condition + " · " : ""}体感 ${cold ? "−24" : "25"}°</small>`;
  return (
    `<div class="forecast"><div><div class="cut" title="${city}">${city}${fine && stale && $("size").value !== "方卡" ? " · 已过期" : ""}${split ? "" : " · " + condition}</div>${temp}${status}</div>${icon}</div>` +
    (stale && fine && $("size").value === "方卡"
      ? "<small>缓存已过期</small>"
      : "") +
    '<div class="metrics"><span>湿度　68%</span><span>风速　8 km/h</span></div>' +
    ($("size").value !== "小卡"
      ? '<div class="sun">06:51 <i></i> 17:10</div>'
      : "")
  );
}
function music(id, state) {
  if (state === "无会话")
    return "<strong>等待音乐播放</strong><small>连接任意播放器自动同步</small>";
  const [name, artist, lines] = songs[track];
  const title =
    state === "长歌名"
      ? name + " · 在日落之前穿过很远很远的海岸线（现场录音特别版）"
      : name;
  const focus = id === "lyric_focus",
    small = $("size").value === "小卡";
  const art = `<div class="art ${state === "无封面" ? "blank" : ""}">${state === "无封面" ? "♫" : ""}</div>`;
  const control = (op, label, shape) =>
    `<button data-op="${op}" aria-label="${label}" title="${label}"><svg viewBox="0 0 20 20"><path fill="currentColor" d="${shape}"/></svg></button>`;
  const controls = `<div class="controls">${small ? "" : control(-1, "上一曲", "M3 4h2v12H3zM16 4 6 10l10 6z")}${control(0, playing ? "暂停" : "播放", playing ? "M5 4h3v12H5zM12 4h3v12h-3z" : "M5 3v14l12-7z")}${small ? "" : control(1, "下一曲", "M15 4h2v12h-2zM4 4l10 6-10 6z")}</div>`;
  const meta = `<div class="meta"><strong class="cut" title="${title}">${title}</strong><small>${artist}</small></div>`;
  const progress = '<div class="meter"></div>';
  if (focus)
    return `<div class="top">${art}${meta}</div><strong class="line cut">${state === "无歌词" ? title : lines[1]}</strong>${progress}${controls}`;
  return art + `<div class="info">${meta}${progress}${controls}</div>`;
}
function render() {
  const size = $("size").value,
    [w, h] = dimensions[size],
    state = $("state").value;
  const list = $("list");
  list.className = [
    $("theme").selectedIndex ? "dark" : "",
    $("bare").checked ? "bare" : "",
    $("wall").selectedIndex ? "contrast" : "",
  ].join(" ");
  list.innerHTML = Object.entries(group.styles)
    .map(
      ([id, name]) =>
        `<article><h2>${name}<small>${w} × ${h}</small></h2><div class="pair">${[false, true].map((fine) => `<div><div class="caption">${fine ? "精修提案" : "现有样式 · 模拟"}</div><div class="scene"><div style="width:${w}px;height:${h}px" class="sample ${id} ${size} ${fine ? "fine" : ""}">${group.draw ? group.draw(id, state, fine, size === "小卡") : group === groups[0] ? clock(id, fine) : group === groups[1] ? weather(state, fine) : music(id, state)}</div></div></div>`).join("")}</div></article>`,
    )
    .join("");
}
document.querySelector("nav").innerHTML = groups
  .map((g) => `<button>${g.name}</button>`)
  .join("");
document
  .querySelectorAll("nav button")
  .forEach((b, i) => (b.onclick = () => selectGroup(i)));
document.querySelector("section").onchange = (e) =>
  e.target.id === "state" ? reset() : render();
$("step").onclick = () => {
  time++;
  $("state").selectedIndex =
    time >= 86400 ? 3 : time >= 86399 ? 2 : time >= 36000 ? 1 : 0;
  render();
};
$("list").onclick = (e) => {
  const button = e.target.closest("button");
  if (!button) return;
  if (button.hasAttribute("data-month")) {
    const index = [...document.querySelectorAll("[data-month]")].indexOf(
      button,
    );
    const step = Number(button.dataset.month);
    monthOffset = step ? monthOffset + step : 0;
    render();
    document
      .querySelectorAll("[data-month]")
      [index].focus({ preventScroll: true });
    return;
  }
  const op = Number(button.dataset.op);
  if (op) {
    track = (track + op + songs.length) % songs.length;
    playing = true;
  } else playing = !playing;
  if ($("state").selectedIndex < 2) $("state").selectedIndex = playing ? 0 : 1;
  const buttons = [...document.querySelectorAll(".controls button")],
    index = buttons.indexOf(button);
  render();
  document
    .querySelectorAll(".controls button")
    [index].focus({ preventScroll: true });
};
selectGroup(3);
