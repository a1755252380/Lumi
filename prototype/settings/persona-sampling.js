"use strict";
const el = (id) => document.getElementById(id);
const scenes = [
  ["日常", "吃饭了吗", "刚吃完", "吃过了", "语言风格", "日常回复简短"],
  [
    "玩笑",
    "今天又睡过头了",
    "哈哈哈｜闹钟也放假啦",
    "闹钟也放假啦",
    "社交习惯",
    "熟悉后会用玩笑接话",
  ],
  [
    "关心",
    "今天好累",
    "咋了｜要不要聊聊",
    "早点休息哦",
    "关心方式",
    "先追问原因，再询问是否愿意聊",
  ],
  [
    "和解",
    "还在生气吗",
    "刚才我也急了｜咱们慢慢说",
    "咱们慢慢说",
    "冲突处理",
    "承认自己的情绪后再商量",
  ],
  ["情感", "有点想家", "我懂｜抱抱", "我懂｜抱抱", "情绪反应", "先表达理解"],
  [
    "经历",
    "终于通过面试了",
    "太好了！｜去庆祝一下",
    "太好了！｜去庆祝一下",
    "性格特征",
    "愿意分享喜悦",
  ],
  [
    "其他",
    "能把聊天发给别人吗",
    "先问问本人吧",
    "先问问本人吧",
    "价值观与边界",
    "转发前先征求同意",
  ],
  ["称呼", "在忙吗", "小禾｜怎么啦", "怎么啦", "关系与称呼", "会先叫昵称"],
];
const periods = ["早期", "中期", "近期"];
const events = [
  "周一",
  "周二",
  "周三",
  "周四",
  "周五",
  "周六",
  "周日",
  "假期",
  "开学",
  "出差",
  "休假",
  "周末",
];
// 同一阶段有重复对话，精简模式按场景、时期轮流选取不同问答。
const rows = scenes.flatMap(([scene, q, a, pred, dim, rule], s) =>
  periods.flatMap((period, t) =>
    events.map((_, j) => ({
      id: 1 + (s * 3 + t) * events.length + j,
      scene,
      period,
      dim,
      rule,
      a,
      pred,
      q: events[j % 8] + "，" + q + "？",
      s,
      t,
      j,
    })),
  ),
);
let mode = 1,
  excluded = new Set(),
  extra = new Set(),
  localOnly = [],
  train = [],
  test = [],
  steps = [],
  done = 0,
  timer;
let progressPort;
function checkpoint(stage) {
  progressPort?.postMessage({progress:{mode, excluded, extra, done, stage}});
}
const key = (r) => r.q + r.a;
const length = (s) => [...s.replaceAll("｜", "")].length;
function plan() {
  const pool = rows;
  const unique = new Map(pool.map((r) => [key(r), r]));
  // 轮换时间段，盲测保留整组同文问答，防止重复样本泄漏。
  const order = [...unique.values()].sort(
    (a, b) => (a.j % 8) - (b.j % 8) || a.s - b.s,
  );
  test = order
    .slice(0, Math.min([8, 32, 32][mode], Math.floor(unique.size / 2)))
    .map((r, i) => {
      const group = pool.filter((x) => key(x) === key(r));
      return group[i % group.length];
    });
  const held = new Set(test.map(key));
  const candidates = pool.filter((r) => !held.has(key(r)));
  const seen = new Set();
  train = candidates
    .filter((r) => {
      const k = r.period + key(r);
      if (mode === 2) return true;
      if (seen.has(k)) return false;
      seen.add(k);
      return true;
    })
    .filter((r, i, all) => {
      const group = all.filter((x) => x.s === r.s && x.t === r.t);
      return (
        (group.indexOf(r) + r.t) % group.length <
        [1, 2, Infinity][mode] + Number(extra.has(r.s))
      );
    });
  const stats = candidates.filter((r) => !excluded.has(r.id));
  train = train.filter((r) => !excluded.has(r.id));
  localOnly = stats.filter((r) => !train.includes(r));
  test = test.filter((r) => !excluded.has(r.id));
  if (!train.length) test = [];
  const batches = Math.ceil(train.length / 12),
    checks = Math.ceil(test.length / 8);
  steps = [
    ...Array(batches).fill("分批提取八维特征"),
    "综合人格证据",
    ...Array(checks).fill("生成盲测回复"),
  ];
  done = 0;
  el("source").textContent = "虚构样本 · " + rows.length + " 组对话";
  [...el("modes").children].forEach((b, i) => {
    b.classList.toggle("on", i === mode);
    b.setAttribute("aria-pressed", i === mode);
  });
  el("desc").textContent =
    [
      "按场景和时期各选一组，快速了解表达习惯。",
      "按场景和时期各选两组，保留少见反应，过滤重复问答。",
      "使用所有可用对话，保留重复内容。盲测及同文问答独立留出。",
    ][mode] + (extra.size ? " 已追加差异场景。" : "");
  el("numbers").textContent = train.length
    ? "提取 " +
      train.length +
      " 组　盲测 " +
      test.length +
      " 组　预计 " +
      steps.length +
      " 次请求"
    : "没有可用对话，请恢复材料";
  const percent = (n) => (100 * n) / rows.length + "%";
  el("meter").children[0].style.width = percent(train.length);
  el("meter").children[1].style.width = percent(test.length);
  el("coverage").textContent =
    "覆盖 " +
    new Set(train.map((r) => r.scene)).size +
    " / 8 类场景 · " +
    new Set(train.map((r) => r.period)).size +
    " / 3 个时期 · 已排除 " +
    excluded.size +
    " 组";
  el("cost").textContent =
    "演示按每批 12 组提取、每批 8 组盲测计算。提取 " +
    batches +
    " 次，综合 " +
    Number(!!train.length) +
    " 次，盲测 " +
    checks +
    " 次。未计重试和场景台词，实际按 Token 分批。";
  el("stats").textContent =
    "本地统计 " +
    stats.length +
    " 组，平均每组回复 " +
    (stats.reduce((n, r) => n + length(r.a), 0) / (stats.length || 1)).toFixed(
      1,
    ) +
    " 字。盲测及同文问答不参与统计。";
  el("start").disabled = !train.length;
  el("undo").disabled = !excluded.size;
  el("clear").disabled = excluded.size === rows.length;
  list();
  checkpoint("plan");
}
function list() {
  const box = el("list"),
    pos = box.scrollTop;
  const visible = [
    [...train, ...test],
    train,
    test,
    rows.filter((r) => excluded.has(r.id)),
    localOnly,
  ][el("filter").selectedIndex];
  box.replaceChildren();
  if (!visible.length) box.textContent = "当前分类暂无对话";
  for (const r of visible) {
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = !excluded.has(r.id);
    input.onchange = () => {
      input.checked ? excluded.delete(r.id) : excluded.add(r.id);
      plan();
      el("start").textContent = "模拟分析";
    };
    const text = document.createElement("span");
    const tag = document.createElement("small");
    tag.textContent =
      "#" +
      r.id +
      " · " +
      (excluded.has(r.id)
        ? "已排除"
        : test.includes(r)
          ? "盲测"
          : localOnly.includes(r)
            ? "仅统计"
            : "提取") +
      " · " +
      r.period +
      " · " +
      r.scene;
    text.append(tag, r.q + "　→　" + r.a);
    label.append(input, text);
    box.append(label);
  }
  box.scrollTop = pos;
}
function page(id) {
  for (const name of ["plan", "work", "result"]) el(name).hidden = name !== id;
}
function stop() {
  clearInterval(timer);
  timer = null;
}
function run() {
  page("work");
  el("pause").textContent = "暂停";
  const bar = document.querySelector("progress");
  bar.max = steps.length;
  function tick() {
    bar.value = done;
    checkpoint("work");
    if (done === steps.length) {
      stop();
      result();
      return;
    }
    el("stage").textContent =
      steps[done] + " · 已完成 " + done + " / " + steps.length;
  }
  tick();
  timer = setInterval(() => {
    done++;
    tick();
  }, 340);
}
function result() {
  page("result");
  checkpoint("result");
  const gap = (r) => Math.abs(length(r.pred) - length(r.a));
  const diff = test.filter((r) => r.pred !== r.a);
  el("score").textContent = test.length
    ? "盲测 " +
      test.length +
      " 组 · 平均字数差 " +
      (test.reduce((n, r) => n + gap(r), 0) / test.length).toFixed(1) +
      " · 断句一致 " +
      test.filter((r) => r.pred.split("｜").length === r.a.split("｜").length)
        .length +
      " 组"
    : "样本不足，跳过盲测";
  el("evidence").innerHTML = scenes
    .map((scene, s) => {
      const group = train.filter((r) => r.s === s);
      return (
        "<details><summary>" +
        scene[4] +
        "　" +
        (group.length ? scene[5] : "证据不足") +
        "</summary><p>" +
        group.map((r) => "#" + r.id + " " + r.a).join("　") +
        "</p></details>"
      );
    })
    .join("");
  el("examples").innerHTML = test
    .map(
      (r) =>
        "<details><summary>#" +
        r.id +
        "　" +
        r.q +
        "　字数差 " +
        gap(r) +
        "</summary><p>模拟回复　" +
        r.pred +
        "<br>原回复　" +
        r.a +
        "</p></details>",
    )
    .join("");
  const additions = new Set(diff.map((r) => r.s));
  el("retry").hidden = mode === 2 || !!extra.size || !additions.size;
  el("retry").onclick = () => {
    extra = additions;
    el("filter").selectedIndex = 0;
    plan();
    page("plan");
  };
}
[...el("modes").children].forEach(
  (b, i) =>
    (b.onclick = () => {
      mode = i;
      extra.clear();
      el("filter").selectedIndex = 0;
      plan();
    }),
);
el("filter").onchange = list;
el("clear").onclick = () => {
  excluded = new Set(rows.map((r) => r.id));
  el("filter").selectedIndex = 3;
  plan();
};
el("undo").onclick = () => {
  excluded.clear();
  el("filter").selectedIndex = 0;
  plan();
};
el("theme").onclick = () =>
  (el("theme").textContent = document.body.classList.toggle("dark")
    ? "切换浅色"
    : "切换深色");
el("start").onclick = run;
el("pause").onclick = () => {
  if (!timer) return run();
  stop();
  el("pause").textContent = "继续分析";
};
el("back").onclick = el("revise").onclick = () => {
  stop();
  plan();
  page("plan");
};
plan();

if (window.parent !== window && location.search === "?embedded") {
  window.addEventListener("message", event => {
    if (event.source !== parent || !event.ports[0]) return;
    const port = event.ports[0];
    const progress = event.data.progress;
    if (progress) {
      ({mode, excluded, extra} = progress);
      plan();
      done = progress.done;
      if (progress.stage === "result") result();
      if (progress.stage === "work") {
        page("work");
        el("stage").textContent = "已暂停 · 已完成 " + done + " / " + steps.length;
        document.querySelector("progress").max = steps.length;
        document.querySelector("progress").value = done;
        el("pause").textContent = "继续分析";
      }
    }
    progressPort = port;
    checkpoint(progress?.stage || "plan");
    document.body.classList.toggle("dark", event.data.dark);
    el("theme").hidden = true;
    const use = document.createElement("button");
    use.textContent = "编辑人格草稿";
    use.className = "primary";
    use.onclick = () => {
      const evidence = scenes.filter((_, i) => train.some(row => row.s === i));
      port.postMessage({speech: evidence.map(scene => scene[5]).join("，")});
    };
    el("retry").after(use);
  }, {once: true});
}
