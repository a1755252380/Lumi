const panel = document.querySelector("#panel");
const modes = [
  ["快速分析", "抽取少量典型对话，适合先试试说话风格。", 128, 8, "约 1.6 万"],
  ["深度分析 · 推荐", "兼顾不同场景和时期，适合日常陪伴。", 740, 32, "约 9 万"],
  [
    "全量分析",
    "保留重复对话，耗时和费用较高，重复内容也可能放大某些口头禅。",
    11737,
    32,
    "约 140 万",
  ],
];
const groups = ["疑似地址", "联系方式", "其他对话", "验证问题"];
const examples = [
  ["晚上吃什么？", "嘿嘿 我想吃面"],
  ["今天有点累", "那先歇会儿嘛 我陪你"],
  ["明天考试了", "别急 你准备得挺好的"],
  ["你又猜错了", "哈哈哈哈 再来一次"],
  ["刚才语气重了", "没事啦 说开就好"],
  ["到家了吗", "到了到了 放心吧"],
];
const panelText = (s) =>
  s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
let mode = 1,
  step = 2,
  person = "阿南",
  relation = "",
  description = "",
  view = "",
  filter = 0,
  page = 0,
  query = "";
let percent = 0,
  timer,
  paused = false,
  reply = "",
  saved = false;
const excluded = new Set();
function button(action, label, css = "", disabled = false) {
  return `<button type="button" class="${css}" data-act="${action}" ${
    disabled ? "disabled" : ""
  }>${label}</button>`;
}
function tabs(labels, index, action) {
  return (
    '<div class="tabs">' +
    labels
      .map(
        (label, i) =>
          `<button data-act="${action}${i}" aria-pressed="${
            index === i
          }">${label}</button>`
      )
      .join("") +
    "</div>"
  );
}
// 固定示例编号，切换模式后仍保留排除决定。验证问题不展示或发送答案。
function rows() {
  const [, , count, tests] = modes[mode];
  return Array.from({ length: count + tests }, (_, i) => {
    const test = i >= count;
    const id = test ? "Q" + (i - count + 1) : "A" + (i + 1);
    const group = test ? 3 : i < 2 ? 0 : i < 5 ? 1 : 2;
    const [q, a] = examples[i % examples.length];
    const text =
      group === 0
        ? [
            "在哪里碰面？ → 在 [地址已遮盖] 门口呀",
            "快递寄哪里？ → 寄到 [地址已遮盖] 就行",
          ][i]
        : group === 1
        ? [
            "换号码了？ → 嗯嗯 [电话已遮盖]",
            "发到哪里呀？ → [邮箱已遮盖] 谢啦",
            "怎么联系？ → 打 [电话已遮盖] 吧",
          ][i - 2]
        : test
        ? q
        : q + " → " + a;
    return { group, id, text };
  });
}
function render() {
  const active = rows().filter((r) => !excluded.has(r.id));
  const learn = active.filter((r) => r.group !== 3).length;
  const masked = active.filter((r) => r.group < 2).length;
  const [, hint, count, tests, cost] = modes[mode];
  const off = count + tests - active.length;
  const track = ["选择记录", "确认分析", "试聊与保存"]
    .map(
      (s, i) =>
        `<span class="${i + 1 === step ? "current" : ""}">0${
          i + 1
        }　${s}</span>`
    )
    .join("<i></i>");
  let html = "";
  if (step === 1)
    html = `<h1>从聊天记录创建人格</h1>
 <div class="box"><b>双人聊天记录.txt</b><p>76,864 条消息 · 2021.03.25 至 2023.01.22</p>${button(
   "load",
   "重新载入示例 TXT"
 )}</div>
 <h2>想学习谁的说话风格？</h2>${tabs(
   ["阿南", "小林"],
   person === "阿南" ? 0 : 1,
   "who"
 )}
 <details><summary>补充关系与描述（可选）</summary>
 <label>你们的关系<input id="relation" value="${panelText(
   relation
 )}" placeholder="例如，大学同学"></label>
 <label>简短描述<input id="description" value="${panelText(
   description
 )}" placeholder="例如，平时爱接梗"></label></details>
 <p>示例已载入。整理对话在本地完成，下一步确认后才会发送。</p>
 <div class="actions"><small>使用虚构示例</small>${button(
   "next",
   "查看分析范围",
   "primary"
 )}</div>`;
  else if (view === "review")
    html = `<div class="flex"><h1>核对对话</h1>${button(
      "close",
      "返回分析设置",
      "link"
    )}</div>
 <p>疑似隐私已遮盖。可以直接保留上下文，或整组排除。排除后不会自动加入其他对话。</p>
 ${tabs(["已遮盖", "全部待发", "已排除"], filter, "filter")}
 <div id="records"></div>
 <div class="actions"><small>当前将发送 ${active.length} 组</small>${button(
      "close",
      "完成核对",
      "primary"
    )}</div>`;
  else if (view === "running")
    html = `<h1>${paused ? "分析已暂停" : "正在了解" + person}</h1>
 <p>${
   modes[mode][0]
 } · ${percent}%</p><progress max="100" value="${percent}"></progress>
 <div class="box">${[
   "整理对话",
   "学习说话习惯",
   "分析性格特点",
   "用留出的问题验证",
   "生成场景台词",
 ]
   .map(
     (s, i) =>
       `<p>${
         percent >= 20 * (i + 1) ? "✓" : percent >= 20 * i ? "●" : "○"
       }　${s}</p>`
   )
   .join("")}</div>
 <p>暂停后可继续。已发送的请求可能计费。</p>
 <div class="actions">${
   button("stop", "停止并返回") +
   button("pause", paused ? "继续分析" : "暂停分析", "primary")
 }</div>`;
  else if (step === 2)
    html = `<h1>选择分析方式</h1>
 <div class="flex"><p>${person} · 76,864 条消息</p><small>2021.03.25 至 2023.01.22</small></div>
 <h2>分析模式</h2>${tabs(
   modes.map((m) => m[0]),
   mode,
   "mode"
 )}
 <p>${hint}</p>
 <div class="box"><div class="flex"><b>学习 ${learn.toLocaleString()} 组对话 · 验证 ${
      active.length - learn
    } 组</b><span class="badge">${
      ["消耗较低", "消耗适中", "消耗较高"][mode]
    }</span></div>
 <p>${
   masked
     ? "已遮盖 " + masked + " 组对话中的疑似地址或联系方式。"
     : "已排除所有标记的隐私对话。"
 }无需逐条确认。</p>
 <div class="flex">${
   button("review", "查看遮盖与批量处理 ›", "link") +
   button(
     "all",
     "查看待发内容" + (off ? " · 已排除 " + off + " 组" : ""),
     "link"
   )
 }</div></div>
 <details><summary>分析详情 · ${cost} Token（示例，排除前）</summary>
 <p>${
   mode === 2
     ? "保留重复内容，单独留出验证问题。"
     : "按 8 类场景和 3 个时期抽样，去除重复问答。仅统计的对话不会发送原文。"
 }验证答案和本地对照留在本机。</p>
 <p>关系与描述　${panelText(
   [relation, description].filter(Boolean).join(" · ") || "未填写"
 )}</p></details>
 <p class="note">将向所选 AI 服务发送关系、描述、汇总统计、学习对话和验证问题，并生成场景台词，可能产生费用。自动遮盖可能遗漏，请确认有权使用这些记录。</p>
 ${
   learn < 8 || active.length === learn
     ? "<p>样本不足，请在已排除列表中恢复学习对话和验证问题。</p>"
     : ""
 }
 <div class="actions">${
   button("back", "上一步") +
   button(
     "start",
     "同意发送并分析",
     "primary",
     learn < 8 || active.length === learn
   )
 }</div>`;
  else
    html = `<h1>${person}${saved ? "已启用（模拟）" : "的草稿已生成"}</h1>
 <p>${
   saved ? "本次演示已完成，刷新后重置。" : "试试熟悉的场景，看看语气像不像。"
 }</p>
 <div class="box"><b>试聊 · 选择一句话</b>
 <p>${button("try0", "今天有点累")} ${button("try1", "你又猜错了")}</p>
 <p aria-live="polite">${reply || "选择后显示模拟回复"}</p></div>
 <div class="actions">${
   button("again", saved ? "重新体验" : "返回调整") +
   button("save", "保存并启用", "primary", saved)
 }</div>`;
  panel.innerHTML = '<div class="track">' + track + "</div>" + html;
  if (view === "review") list();
}
function list() {
  const all = rows();
  const items = all.filter((r) =>
    filter === 2
      ? excluded.has(r.id)
      : !excluded.has(r.id) && (filter === 1 || r.group < 2)
  );
  const matches = items.filter((r) =>
    (r.text + r.id + groups[r.group]).includes(query)
  );
  const last = Math.max(0, Math.ceil(matches.length / 6) - 1);
  page = Math.min(page, last);
  const batch = groups
    .slice(0, 2)
    .map((g, i) => {
      const pool = all.filter((r) => r.group === i);
      const n = pool.filter((r) => !excluded.has(r.id)).length;
      return `<div class="flex"><span>${g} · 保留 ${n}/${
        pool.length
      } 组</span>${button(
        "batch" + i,
        n ? "整组排除" : "恢复此类",
        "link"
      )}</div>`;
    })
    .join("");
  document.querySelector("#records").innerHTML = `
 ${filter === 0 ? batch : ""}
 <input id="search" aria-label="搜索示例" value="${panelText(
   query
 )}" placeholder="搜索对话、类别或编号">
 <div id="list">${
   matches
     .slice(page * 6, page * 6 + 6)
     .map(
       (r) =>
         `<div class="entry"><small>${r.id} · ${
           groups[r.group]
         }</small><div class="flex"><span>${r.text}</span>${button(
           "toggle" + r.id,
           filter === 2 ? "恢复" : "排除"
         )}</div></div>`
     )
     .join("") || "<p>这里没有匹配的对话。</p>"
 }</div>
 <div class="flex"><small>共 ${matches.length} 组 · ${page + 1} / ${
    last + 1
  } 页</small><div>${button("prev", "上一页", "", !page)} ${button(
    "more",
    "下一页",
    "",
    page === last
  )}</div></div>`;
}
function run() {
  clearInterval(timer);
  timer = setInterval(() => {
    percent += 5;
    if (percent === 100) {
      clearInterval(timer);
      step = 3;
      view = "";
      reply = "";
    }
    render();
  }, 500);
}
panel.oninput = (e) => {
  if (e.target.id === "relation") relation = e.target.value;
  if (e.target.id === "description") description = e.target.value;
  if (e.target.id === "search" && !e.isComposing) {
    query = e.target.value;
    const pos = e.target.selectionStart;
    page = 0;
    list();
    const input = document.querySelector("#search");
    input.focus();
    input.setSelectionRange(pos, pos);
  }
};
panel.onclick = (e) => {
  const a = e.target.dataset.act;
  if (!a) return;
  const n = Number(a.slice(-1));
  if (a.startsWith("mode")) mode = n;
  if (a.startsWith("who") || a === "load") {
    const next = n === 1 ? "小林" : "阿南";
    if (person !== next || a === "load") {
      excluded.clear();
      relation = description = "";
    }
    person = next;
  }
  if (a === "back") step = 1;
  if (a === "next") step = 2;
  if (a === "review" || a === "all" || a.startsWith("filter")) {
    view = "review";
    filter = a === "review" ? 0 : a === "all" ? 1 : n;
    page = 0;
    query = "";
  }
  if (a === "prev") page--;
  if (a === "more") page++;
  if (a.startsWith("batch")) {
    const pool = rows().filter((r) => r.group === n);
    const remove = pool.some((r) => !excluded.has(r.id));
    for (const r of pool) remove ? excluded.add(r.id) : excluded.delete(r.id);
  }
  if (a.startsWith("toggle")) {
    const id = a.slice(6);
    excluded.has(id) ? excluded.delete(id) : excluded.add(id);
  }
  if (a === "close" || a === "stop") {
    view = "";
    clearInterval(timer);
  }
  if (a === "start") {
    view = "running";
    paused = false;
    percent = 0;
    run();
  }
  if (a === "pause") {
    paused = !paused;
    if (paused) clearInterval(timer);
    else run();
  }
  if (a.startsWith("try")) reply = person + "　" + examples[n ? 3 : 1][1];
  if (a === "save") saved = true;
  if (a === "again") {
    if (saved) {
      location.reload();
      return;
    }
    step = 2;
  }
  render();
};
render();
