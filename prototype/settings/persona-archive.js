(() => {
  const $ = (id) => document.getElementById(id);
  const sources = ["微信 TXT", "QQ 导出", "朋友圈文字", "手动补充"];
  const stages = ["全部时期", "初识 · 2023", "熟悉 · 2024", "近期 · 2025"];
  // 同一次经历有两个来源。材料去重和事件去重分别进行。
  const records = [
    [
      "2023-05-01",
      0,
      1,
      "小林，明天去看展吗",
      "小林",
      "先询问，再提议",
      "一起去看摄影展",
      "展览",
    ],
    [
      "2024-04-09",
      1,
      2,
      "林同学，咱俩又没带伞哈哈",
      "林同学",
      "喜欢用玩笑回应",
      "散步遇雨，一起躲雨",
      "雨",
    ],
    [
      "2024-04-09",
      2,
      2,
      "今天和小林躲雨，笑死了",
      "",
      "用短句分享日常",
      "散步遇雨，一起躲雨",
      "雨",
    ],
    [
      "2025-01-11",
      0,
      3,
      "阿林，吃饭没",
      "阿林",
      "用短问句表达关心",
      "一起去吃夜宵",
      "夜宵",
    ],
    [
      "2025-02-03",
      3,
      3,
      "她通常叫我阿林，先问我冷不冷",
      "阿林",
      "先关心，再给建议",
      "一起去山顶看日出",
      "日出",
    ],
  ].map(([date, source, period, text, address, habit, fact, key]) => ({
    date,
    source,
    period,
    text,
    values: [address, habit],
    fact,
    key,
  }));
  const fields = ["称呼", "回应习惯"];
  const versions = [
    {
      reason: "首次创建",
      values: ["小林", "简短回应"],
      locks: [false, false],
      seen: [],
      stage: 0,
    },
  ];
  let current = versions[0],
    tab = 0,
    selected = new Set([0, 1]),
    stage = 0;
  let timeline = [],
    blocked = new Set();
  const notify = toast;
  const checks = (b) => (b ? "checked" : "");
  function confirmAction(title, impact, verb, run) {
    $("question").textContent = title;
    $("impact").textContent = impact;
    $("cancel").onclick = () => $("ask").close();
    $("accept").textContent = verb;
    $("accept").onclick = () => {
      $("ask").close();
      run();
    };
    $("ask").showModal();
  }
  function commit(next, reason) {
    current = { ...next, reason };
    versions.push(current);
    draw();
    notify("已保存为 V" + versions.length);
  }
  function draw() {
    $("page").oninput = $("page").onchange = null;

    article.scrollTop = 0;
    $("summary").innerHTML = `
    <div class="row"><b>小雨　·　V${versions.length}</b><small>${stages[current.stage]}　·　离线示例，刷新重置</small></div>
    <div class="row traits">${fields.map((f, i) => `<div><small>${f}${current.locks[i] ? " · 已锁定" : ""}</small><span>${esc(current.values[i])}</span></div>`).join("")}</div>`;
    $("tabs").innerHTML = [
      "材料与阶段",
      "共同记忆 (" + timeline.length + ")",
      "纠正人格",
      "版本记录",
    ]
      .map(
        (t, i) =>
          '<button class="' +
          (tab === i ? "on" : "") +
          '" aria-pressed="' +
          (tab === i) +
          '">' +
          t +
          "</button>",
      )
      .join("");
    [...$("tabs").children].forEach(
      (b, i) =>
        (b.onclick = () => {
          if (tab === i) return;
          tab = i;
          draw();
          $("tabs").children[i].focus({ preventScroll: true });
        }),
    );
    [materials, memories, correct, historyList][tab]();
  }
  function materials() {
    const memory = $("memory")?.checked ?? false;
    $("page").onchange = null;
    $("page").innerHTML =
      '<section><div class="row"><span>材料来源</span><div class="actions">' +
      sources
        .map(
          (s, i) =>
            '<label><input type="checkbox" ' +
            checks(selected.has(i)) +
            ">" +
            s +
            "</label>",
        )
        .join("") +
      '</div></div><label class="row">参考阶段<select id="period">' +
      stages
        .map(
          (s, i) =>
            "<option " +
            (stage === i ? "selected" : "") +
            ">" +
            s +
            "</option>",
        )
        .join("") +
      '</select></label><label class="row"><span>提取共同经历<small>逐条确认后加入私人时间线</small></span><input type="checkbox" id="memory" role="switch"></label></section>' +
      '<section><div class="title">材料预览<small id="count"></small></div><div id="rows"></div></section>' +
      '<div class="foot"><small>仅分析示例材料。切换阶段会重新分析，保留锁定项。</small><button class="primary" id="analyze">模拟分析并对比</button></div>';
    document.querySelectorAll("#page .actions input").forEach(
      (el, i) =>
        (el.onchange = () => {
          if (el.checked) selected.add(i);
          else selected.delete(i);
          materials();
        }),
    );
    $("period").onchange = (e) => {
      stage = e.target.selectedIndex;
      materials();
    };
    const ids = records
      .map((_, i) => i)
      .filter(
        (i) =>
          selected.has(records[i].source) &&
          (!stage || records[i].period === stage),
      );
    const fresh = ids.filter(
      (i) => stage !== current.stage || !current.seen.includes(i),
    );
    const candidates = new Map();
    for (const i of ids) {
      const key = records[i].key;
      if (!blocked.has(key) && !timeline.some((m) => m.key === key)) {
        if (!candidates.has(key)) candidates.set(key, []);
        candidates.get(key).push(i);
      }
    }
    $("rows").innerHTML = ids
      .map((i) => {
        const { date, source, text } = records[i];
        return (
          '<div class="row sample"><small>' +
          date +
          "</small><span>" +
          sources[source] +
          "</span><div>" +
          text +
          "</div><small>" +
          (fresh.includes(i) ? "待分析" : "已处理") +
          "</small></div>"
        );
      })
      .join("");
    $("count").textContent = ids.length
      ? ids.length + " 条材料 · " + fresh.length + " 条待分析"
      : "没有匹配材料，请调整来源或阶段";
    function refresh() {
      $("analyze").disabled =
        !fresh.length && !($("memory").checked && candidates.size);
    }
    $("memory").checked = memory;
    $("memory").onchange = refresh;
    refresh();
    $("analyze").onclick = () =>
      review(fresh, $("memory").checked ? [...candidates] : []);
  }
  function review(ids, events) {
    article.scrollTop = 0;
    const options = fields.map((_, j) => [
      ...new Set(
        ids
          .map((i) => records[i].values[j])
          .filter((v) => v && v !== current.values[j]),
      ),
    ]);
    $("page").innerHTML =
      "<section><h2>审核人格变化</h2><p>默认保留当前值。未选择的建议会跳过，本批材料将标为已处理。</p>" +
      fields
        .map(
          (name, j) =>
            '<div class="entry suggestion"><label>' +
            name +
            '<select id="field' +
            j +
            '" ' +
            (current.locks[j] ? "disabled" : "") +
            "><option>保留 · " +
            esc(current.values[j]) +
            "</option>" +
            options[j].map((v) => "<option>" + v + "</option>").join("") +
            "</select>" +
            (current.locks[j]
              ? "已锁定"
              : options[j].length > 1
                ? "多种表达，请选择"
                : "") +
            "</label>" +
            options[j]
              .map(
                (v) =>
                  "<small>" +
                  v +
                  "　来自 " +
                  ids
                    .filter((i) => records[i].values[j] === v)
                    .map(
                      (i) => sources[records[i].source] + " " + records[i].date,
                    )
                    .join("、") +
                  "</small>",
              )
              .join("") +
            "</div>",
        )
        .join("") +
      "</section>" +
      (events.length
        ? "<section><h2>共同经历 · 默认不保存</h2>" +
          events
            .map(
              ([, group], i) =>
                '<label class="row event"><input id="event' +
                i +
                '" type="checkbox">' +
                records[group[0]].date +
                "　" +
                records[group[0]].fact +
                "　" +
                group.length +
                " 个来源</label>",
            )
            .join("") +
          "</section>"
        : "") +
      '<div class="foot"><button id="back">返回调整</button><button id="save" class="primary">保存所选内容</button></div>';
    $("back").onclick = render;
    const picked = () => events.filter((_, i) => $("event" + i).checked);
    $("page").onchange = () => {
      $("save").disabled = !ids.length && !picked().length;
    };
    $("page").onchange();
    $("save").onclick = () => {
      const values = options.map(
        (opts, j) =>
          opts[$("field" + j).selectedIndex - 1] ?? current.values[j],
      );
      for (const [key, group] of picked()) timeline.push({ key, group });
      if (ids.length)
        commit(
          {
            ...current,
            stage,
            values,
            seen: stage === current.stage ? current.seen.concat(ids) : ids,
          },
          "导入 " + ids.length + " 条材料",
        );
      else {
        tab = 1;
        draw();
        notify("已更新私人时间线");
      }
    };
  }
  function memories() {
    timeline.sort((a, b) =>
      records[a.group[0]].date.localeCompare(records[b.group[0]].date),
    );
    $("page").innerHTML =
      "<section><h2>私人时间线</h2><p>独立于人格版本，不进入桌面气泡和插件。</p>" +
      (timeline
        .map(({ group }) => {
          const { date, fact } = records[group[0]];
          return (
            '<div class="entry item"><div><b>' +
            date +
            "　" +
            fact +
            "</b><p>" +
            group
              .map((i) => sources[records[i].source] + " · " + records[i].text)
              .join("<br>") +
            "</p></div><button class='danger'>删除记忆</button></div>"
          );
        })
        .join("") ||
        '<div class="row">还没有共同经历。请在材料页勾选提取，再逐条确认。</div>') +
      "</section>";
    document.querySelectorAll("#page button").forEach(
      (b, i) =>
        (b.onclick = () =>
          confirmAction(
            "删除该条共同记忆？",
            "保留原始示例材料。本次演示不再提取这条经历，恢复人格也不会找回它。",
            "删除记忆",
            () => {
              blocked.add(timeline[i].key);
              timeline.splice(i, 1);
              draw();
              notify("记忆已删除");
            },
          )),
    );
  }
  function correct() {
    $("page").innerHTML =
      "<section><h2>纠正与锁定</h2><p>锁定后，新增材料无法改写该项。手动纠正会生成新版本。</p>" +
      fields
        .map(
          (f, i) =>
            '<div class="entry edit"><label>' +
            f +
            '<input type="text" maxlength="' +
            (i ? 120 : 24) +
            '" value="' +
            esc(current.values[i]) +
            '"></label><label><input type="checkbox" ' +
            checks(current.locks[i]) +
            ">锁定" +
            f +
            "</label></div>",
        )
        .join("") +
      '</section><div class="foot"><small class="error" id="error"></small><button class="primary" id="apply" disabled>保存纠正</button></div>';
    function draft() {
      const values = [
        ...document.querySelectorAll("#page input[type=text]"),
      ].map((e) => e.value.trim());
      const locks = [
        ...document.querySelectorAll("#page input[type=checkbox]"),
      ].map((e) => e.checked);
      $("error").textContent = values.every(Boolean)
        ? ""
        : "请填写称呼和回应习惯";
      $("apply").disabled =
        !values.every(Boolean) ||
        values.every(
          (v, i) => v === current.values[i] && locks[i] === current.locks[i],
        );
      return { ...current, values, locks };
    }
    $("page").oninput = draft;
    $("apply").onclick = () => commit(draft(), "手动纠正");
  }
  function historyList() {
    $("page").innerHTML =
      "<section><h2>版本记录</h2><p>恢复会复制当时的人格、锁定状态和导入进度，私人时间线保持不变。</p>" +
      versions
        .map(
          (v, i) =>
            '<div class="entry item"><div><b>V' +
            (i + 1) +
            "　" +
            v.reason +
            " · " +
            stages[v.stage] +
            "</b>" +
            fields
              .map(
                (name, j) =>
                  "<div>" +
                  name +
                  "　" +
                  esc(v.values[j]) +
                  (v.locks[j] ? "（锁定）" : "") +
                  "</div>",
              )
              .join("") +
            "</div>" +
            (v === current
              ? "当前版本"
              : '<button data-index="' + i + '">恢复此版本</button>') +
            "</div>",
        )
        .reverse()
        .join("") +
      "</section>";
    document.querySelectorAll("#page button").forEach(
      (b) =>
        (b.onclick = () => {
          const i = Number(b.dataset.index);
          confirmAction(
            "恢复 V" + (i + 1) + "？",
            "当前版本仍可查看。新版本将采用所选版本的锁定状态和分析进度。",
            "恢复并创建版本",
            () => {
              stage = versions[i].stage;
              commit(versions[i], "恢复自 V" + (i + 1));
            },
          );
        }),
    );
  }

  // 仅在独立预览入口替换人格页。保留节点，主题切换不重置审核草稿。
  const panel = $("panel");
  panel.addEventListener("change", (e) => e.stopPropagation());
  persona = () => '<div id="archive-slot"></div>';
  const shellRender = render;
  render = () => {
    shellRender();
    $("archive-slot")?.replaceWith(panel);
  };
  nav(4, 1);
  draw();
})();
