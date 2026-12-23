// 独立入口。示例插件、计数和授权只在本页内存中存活。
(() => {
  const entries = [
    ["翻译助手", "将选中的文本发送给默认模型进行翻译"],
    ["邮件摘要", "将选中的邮件正文发送给默认模型生成摘要"],
    ["智能剪贴板", "将选中的剪贴板内容发送给默认模型润色"],
  ].map(([name, purpose]) => ({
    name, purpose, enabled: true, allowed: false, day: 2000, rpm: 6,
    used: 0, calls: [], generation: 0, pending: false,
  }));
  const original = ai;
  const fmt = n => n.toLocaleString("zh-CN");
  const control = (text, op, i, cls = "", off = false) =>
    button(text, "policy:" + op + ":" + i, cls, off);
  const total = () => entries.reduce((n, e) => n + e.used, 0);
  const summary = () => card(
    row("今日用量 · 模拟数据", fmt(1260 + 340 + total()) + " Token"),
    row("陪伴聊天 1,260　气泡 340　插件 " + fmt(total()), "每日 08:00 重置（北京时间）"),
    row("优先保障陪伴聊天", "并发上限 4，插件最多占 2 个"),
  );
  function pluginRow(e, i) {
    const state = !e.enabled ? "已停用" : !e.allowed ? "未授权" : e.pending ? "生成中" : "已授权";
    const info = fmt(e.used) + " / " + fmt(e.day) + " Token · " + e.rpm + " 次/分钟";
    return row(e.name + " · " + state + '<br><small>' + info + '</small>',
      bar(control(e.enabled ? "停用" : "启用", "toggle", i),
        ...(e.allowed ? [
          control("模拟调用", "run", i, "", e.pending),
          control("限额", "edit", i), control("撤销", "revoke", i, "danger"),
        ] : [control("授权", "edit", i, "primary", !e.enabled)])));
  }
  ai = () => summary() + title("插件 AI 权限 · 离线预览") +
    card(...entries.map(pluginRow), row("默认关闭。插件无法读取陪伴聊天记录、长期记忆或密钥。")) + original();
  function edit(e, i) {
    popup(e.name + (e.allowed ? " · 调整限额" : " · 授权 AI 调用"),
      "<p>" + e.purpose + "。模型服务商可能处理这些内容，调用会消耗你的额度。</p>" +
      '<label>每日 Token 上限<input required type="number" id="daily" min="1" max="10000000" value="' + e.day + '"></label>' +
      '<label>每分钟最多调用次数<input required type="number" id="rpm" min="1" max="60" value="' + e.rpm + '"></label>' +
      '<p>撤销或停用后不再接收结果。已发出的请求仍可能计费。</p>',
      button("取消", "dismiss") + control(e.allowed ? "保存" : "确认授权", "save", i, "primary"));
  }
  function invalidate(e) {
    e.generation++;
    e.pending = false;
  }
  function run(e) {
    if (!e.allowed || !e.enabled || e.pending) return;
    const now = Date.now();
    e.calls = e.calls.filter(t => now - t < 60000);
    if (e.calls.length >= e.rpm) return toast("调用过于频繁，请稍后重试");
    if (e.used + 100 > e.day) return toast("今日额度不足，本次模拟需要 100 Token");
    if (entries.filter(x => x.pending).length >= 2) return toast("插件并发已满，请稍后重试");
    const gen = ++e.generation;
    e.calls.push(now);
    e.pending = true;
    e.used += 100;
    render();
    setTimeout(() => {
      if (gen !== e.generation) return;
      e.pending = false;
      if (p === 13) { render(); toast(e.name + "模拟完成，已用 100 Token"); }
    }, 1500);
  }
  document.addEventListener("click", event => {
    const action = event.target.closest("[data-action]")?.dataset.action;
    if (!action?.startsWith("policy:")) return;
    event.stopImmediatePropagation();
    const [, op, i] = action.split(":");
    const e = entries[i];
    if (op === "edit") return edit(e, i);
    if (op === "run") return run(e);
    if (op === "save") {
      if (!$("#daily").reportValidity() || !$("#rpm").reportValidity()) return;
      e.day = $("#daily").valueAsNumber;
      e.rpm = $("#rpm").valueAsNumber;
      e.allowed = true;
      closeDialog();
    } else {
      if (op === "toggle") e.enabled = !e.enabled;
      e.allowed = false;
    }
    invalidate(e);
    render();
    toast(e.name + (e.allowed ? "授权已更新" : e.enabled ? "未授权" : "已停用"));
  }, true);
  nav(4, 0);
})();
