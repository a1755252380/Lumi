(() => {
  const el = (id) => document.getElementById(id),
    panel = el("panel");
  const escape = (s) =>
    s
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  const records = [
    [
      "2023-09-02",
      "关系变化",
      "我们第一次见面是在摄影社招新那天。",
      "小雨",
      "还记得吗，摄影社招新那天是咱俩第一次见面",
    ],
    [
      "2024-05-12",
      "共同经历",
      "我们在青岛看海时遇到大雨，合买了一把黄伞。",
      "小雨",
      "那次青岛看海雨好大，还好咱俩合买了把黄伞",
    ],
    [
      "2024-05-13",
      "人物喜好",
      "小雨最喜欢海边那家店的烤鱿鱼。",
      "小雨",
      "海边那家店的烤鱿鱼是我的最爱！",
    ],
    [
      "2024-05-14",
      "约定",
      "我们约好明年再去青岛，尚未确定日期。",
      "我",
      "说好明年再去青岛，日期咱们再定",
    ],
    [
      "2025-01-11",
      "专属玩笑",
      "我们把每次出门都遇到雨叫作雨神巡游。",
      "小雨",
      "咱俩每次出门都遇到雨，以后就叫雨神巡游吧哈哈",
    ],
  ].map(([date, type, text, who, source], id) => ({
    date,
    type,
    text,
    who,
    source,
    id,
    include: true,
    keep: false,
    allow: false,
  }));
  let step = 0,
    memory = false,
    saved = [],
    share = false,
    temporary = false,
    query = "还记得我们去青岛看海那次吗？",
    shown = false;
  const selected = () => records.filter((r) => r.include);
  const check = (key, title, value, disabled = false) =>
    `<label><input type="checkbox" data-key="${key}" ${value ? "checked" : ""} ${disabled ? "disabled" : ""}>${title}</label>`;
  const button = (id, label, primary = false, disabled = false) =>
    `<button id="${id}" class="${primary ? "primary" : ""}" ${disabled ? "disabled" : ""}>${label}</button>`;
  function confirmAction(title, detail, action, fn) {
    el("question").textContent = title;
    el("impact").textContent = detail;
    el("accept").textContent = action;
    el("cancel").onclick = () => el("ask").close();
    el("accept").onclick = () => {
      el("ask").close();
      fn();
      draw();
    };
    el("ask").showModal();
  }
  function draw() {
    el("summary").innerHTML =
      '<div class="row"><b>小雨　·　从聊天记录创建</b><small>离线演示　·　虚构材料，刷新重置</small></div>';
    el("tabs").innerHTML = ["选择材料", "核对人格与记忆", "档案与试聊"]
      .map(
        (name, i) =>
          `<button disabled class="${step === i ? "on" : ""}" aria-current="${step === i ? "step" : "false"}">${i + 1}　${name}</button>`,
      )
      .join("");
    const n = selected().length;
    if (step === 0)
      el("page").innerHTML = `<section><h2>分析范围</h2>
<div class="entry item"><div><b>人格分析</b><p>沿用分层抽样，分析语气、关心方式和情境反应。</p></div><small>已包含</small></div>
<div class="entry item"><div><b>同时整理人物档案、关系和共同经历</b><p>独立分批读取全部选中材料，包括只提过一次的事。正式使用会增加模型请求和费用。</p></div>${check("memory", "提取记忆", memory)}</div></section>
<section><div class="row"><b>微信　·　目标为小雨</b><small>已选 ${n} / ${records.length} 条</small></div>
${records.map((r) => `<div class="entry" data-i="${r.id}">${check("include", `<small>${r.date}　${r.who}</small>　${r.source}`, r.include)}</div>`).join("")}</section>
<div class="foot"><small>取消勾选会从两项分析中排除该消息。此处不会联网。</small>${button("start", "预览分析范围", true, !n)}</div>`;
    if (step === 1) {
      const kept = selected().filter((r) => r.keep);
      el("page").innerHTML =
        `<section><h2>人格草稿　·　小雨</h2><p>沿用原有八维分析和盲测流程。此处仅示意合并后的结果。</p><div class="entry">说话直接，常用「咱俩」拉近距离。${records[4].include ? "遇到小麻烦时会用玩笑化解。" : ""}</div></section>
${
  memory
    ? `<section><div class="row"><b>待核对的记忆</b><small>已选 ${kept.length} 条　·　允许引用 ${kept.filter((r) => r.allow).length} 条</small></div><p>可修改摘要。只有同时勾选两项，聊天才可引用这条记忆。原文仅用于核对。</p>
${selected()
  .map(
    (
      r,
    ) => `<div class="entry record" data-i="${r.id}"><div><b>${r.type}</b>　<small>消息日期　${r.date}</small>
<input type="text" aria-label="${r.type}摘要" maxlength="160" value="${escape(r.text)}">
<details><summary>核对原文</summary><p>${r.who}　${r.source}</p></details></div>
<div class="options">${check("keep", "保存到本机", r.keep)}${check("allow", "允许聊天引用", r.allow, !r.keep)}</div></div>`,
  )
  .join("")}</section>`
    : ""
}
<div class="foot">${button("back", "上一步")}<small id="hint">仅在本次演示中保存。</small>${button("save", "保存并试聊", true)}</div>`;
      validate();
    }
    if (step === 2) {
      el("page").innerHTML = `<section><h2>试聊　·　小雨</h2>
<div class="entry actions">${check("share", "发送相关记忆", share)}${check("temporary", "临时聊天", temporary)}<small>仅演示本次将附带的摘要，不调用模型。</small></div>
<div class="entry record"><input type="text" id="query" aria-label="试聊问题" placeholder="输入问题，例如第一次见面在哪里？" value="${escape(query)}">${button("preview", "预览引用", true)}</div>
<div class="entry answer" id="result" aria-live="polite"></div></section>
<section><div class="row"><b>私人档案　·　${saved.length} 条</b><small>授权变更立即生效，仅限小雨的陪伴聊天</small></div>
${saved.map((r) => `<div class="entry record" data-i="${r.id}"><div><small>${r.date}　${r.type}</small><div>${escape(r.text)}</div></div><div class="actions">${check("access", "允许引用", r.allow)}${button("remove-" + r.id, "删除")}</div></div>`).join("") || '<div class="entry">没有保存记忆。可以重新导入并勾选想留下的内容。</div>'}</section>${button("reset", "重新演示")}`;
      preview();
    }
  }
  function validate() {
    const bad = memory && selected().some((r) => r.keep && !r.text.trim());
    el("save").disabled = bad;
    el("hint").textContent = bad
      ? "请填写已勾选的摘要，或取消保存。"
      : "仅在本次演示中保存。";
  }
  // 只对已授权摘要做本地相邻双字匹配，模拟发送前预览，不读取原文。
  function preview() {
    if (temporary || !share || !shown) {
      el("result").textContent = temporary
        ? "临时聊天不读取记忆。"
        : !share
          ? "发送相关记忆已关闭。"
          : "点「预览引用」查看本轮内容。";
      return;
    }
    const pairs = new Set();
    for (const m of query.matchAll(/(?=([\p{L}\d]{2}))/gu)) pairs.add(m[1]);
    const hits = saved
      .filter((r) => r.allow)
      .map((r) => ({
        r,
        score: [...pairs].filter(
          (p) =>
            !["我们", "记得", "还记", "那次"].includes(p) && r.text.includes(p),
        ).length,
      }))
      .filter((h) => h.score)
      .sort((a, b) => b.score - a.score)
      .slice(0, 3);
    el("result").innerHTML = !hits.length
      ? "没有匹配的已授权记忆。建议先询问，不补写往事。"
      : `<b>本轮附带 ${hits.length} 条</b>${hits.map(({ r }) => `<div>${escape(r.text)}</div>`).join("")}`;
  }
  panel.oninput = (e) => {
    const t = e.target;
    if (t.id === "query") {
      query = t.value;
      shown = false;
      preview();
    } else if (t.type === "text") {
      records[t.closest("[data-i]").dataset.i].text = t.value;
      validate();
    }
  };
  panel.onchange = (e) => {
    e.stopPropagation();
    const t = e.target,
      k = t.dataset.key,
      v = t.checked;
    if (!k) return;
    if (k === "memory") memory = v;
    else if (k === "share") share = v;
    else if (k === "temporary") temporary = v;
    else {
      const i = Number(t.closest("[data-i]").dataset.i);
      const r = k === "access" ? saved.find((x) => x.id === i) : records[i];
      r[k === "access" ? "allow" : k] = v;
      if (!v && ["include", "keep"].includes(k)) r.allow = false;
      if (!r.include) r.keep = false;
    }
    draw();
  };
  panel.onclick = (e) => {
    const id = e.target.id;
    const go = (i) => {
      step = i;
      draw();
      document.querySelector("article").scrollTop = 0;
    };
    if (id === "start")
      confirmAction(
        "确认分析范围",
        `共 ${selected().length} 条消息。正式版将把选中材料交给人格模型分析风格${memory ? "，并额外分批分析全部选中消息以提取记忆" : ""}。本次仅模拟。`,
        "模拟分析",
        () => go(1),
      );
    if (id === "back") go(0);
    if (id === "save") {
      const items = memory
        ? selected()
            .filter((r) => r.keep)
            .map((r) => ({ ...r }))
        : [];
      confirmAction(
        "保存小雨的人格草稿？",
        `保存 ${items.length} 条记忆，其中 ${items.filter((r) => r.allow).length} 条可在开启发送后提供给聊天模型。其余仅本机可见。`,
        "确认保存",
        () => {
          saved = items;
          go(2);
        },
      );
    }
    if (id === "preview") {
      shown = true;
      preview();
    }
    if (id.startsWith("remove-")) {
      const i = Number(id.slice(7));
      confirmAction(
        "删除这条记忆？",
        saved.find((r) => r.id === i).text +
          "　删除后不再引用，已发送的内容无法撤回。",
        "删除记忆",
        () => {
          saved = saved.filter((r) => r.id !== i);
        },
      );
    }
    if (id === "reset") location.reload();
  };
  persona = () => '<div id="recall-slot"></div>';
  const shell = render;
  render = () => {
    shell();
    el("recall-slot")?.replaceWith(panel);
  };
  nav(4, 1);
  draw();
})();
