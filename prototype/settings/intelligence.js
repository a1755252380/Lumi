"use strict";

// 只有当前预览持有授权与用量。模拟请求不读取渠道密钥，也不共享聊天记录。
defaults.policies = ["星语", "序曲"].map(name => ({
  name, allowed: false, channel: 0, model: "", limit: 10000, rpm: 6, used: 0, calls: [],
}));
v.policies = structuredClone(defaults.policies);

function permissionsPanel() {
  const pluginTokens = v.policies.reduce((sum, policy) => sum + policy.used, 0);
  const totals = [3240, 1080, pluginTokens, 620];
  const total = totals.reduce((a, b) => a + b);
  return card(
    row("<b>今日用量　" + total.toLocaleString() + " Token</b>", button("刷新", "refresh")),
    '<div class="usageBar">' + totals.map(n => '<i style="flex:' + n + '"></i>').join("") + "</div>",
    row("陪伴聊天　3,240", "气泡　1,080", "") + row("插件　" + pluginTokens, "其他　620"),
  ) + card(
    title("插件 AI 权限"),
    ...v.policies.map((policy, index) => row(
      esc(policy.name) + "<small>" + policy.used + " / " + policy.limit + " Token · " + policy.rpm + " 次/分钟</small>",
      bar(button("设置", "policy:" + index), button("模拟调用", "simulate:" + index, "", !policy.allowed),
        toggle("allow" + index, policy.name + " 授权", policy.allowed)))),
  );
}

function editPolicy(index) {
  const policy = v.policies[index];
  Object.assign(v, {policyChannel: policy.channel, policyLimit: policy.limit, policyRate: policy.rpm, policyModel: policy.model});
  popup(policy.name + " · AI 权限",
    row("渠道", select("policyChannel", ["跟随默认渠道", ...providers.map(([name]) => name)])) +
    form("policyModel", "模型", "跟随默认模型") +
    form("policyLimit", "每日 Token 上限（1 至 10,000,000）", "", "number") +
    form("policyRate", "每分钟调用次数（1 至 60）", "", "number"),
    button("取消", "dismiss") + button("保存设置", "commitPolicy:" + index, "primary"));
}

function commitPolicy(index) {
  const limit = Number(v.policyLimit), rpm = Number(v.policyRate);
  if (!Number.isInteger(limit) || limit < 1 || limit > 10000000 ||
      !Number.isInteger(rpm) || rpm < 1 || rpm > 60) return toast("请检查每日额度和每分钟次数");
  Object.assign(v.policies[index], {channel: v.policyChannel, limit, rpm, model: v.policyModel.trim()});
  closeDialog();
  render();
}

function simulatePlugin(index) {
  const policy = v.policies[index];
  const now = Date.now();
  policy.calls = policy.calls.filter(time => now - time < 60000);
  if (!policy.allowed) return toast("请先授权");
  if (policy.calls.length >= policy.rpm) return toast("已达每分钟调用上限");
  if (policy.used + 100 > policy.limit) return toast("今日剩余额度不足");
  policy.calls.push(now);
  policy.used += 100;
  render();
  const channel = policy.channel ? policy.channel - 1 : v.channel || 0;
  toast(providers[channel][0] + " · " + (policy.model || "默认模型") + " · 模拟使用 100 Token");
}

function diagnoseChannel() {
  if (dirty()) return toast("请先保存渠道配置");
  const [name, models] = providers[v.channel || 0];
  const model = models[v.model || 0] || v.modelName;
  const ready = !!v.apiKey?.trim() && !!model;
  const result = ["模拟连接成功", "模型繁忙 · HTTP 429", "额度耗尽 · HTTP 429",
    "鉴权失败 · HTTP 401", "域名解析失败 · 未验证鉴权和模型"][v.diagnostic || 0];
  popup("默认渠道诊断", card(row("渠道", esc(name)), row("模型", esc(model || "待填写")),
    row("示例密钥", v.apiKey?.trim() ? "已填写" : "未填写"),
    row("离线检测", ready ? result : "请补全渠道配置")),
    button("关闭", "dismiss"));
}

function personaCards() {
  const samples = Object.values(PERSONA_PRESETS);
  return '<div class="peopleGrid">'  + v.people.map((name, i) => {
    const selected = (v.person || 0) === i;
    const source = i === 0 ? "系统默认" : i <= presets.length ? "内置预设" : "自定义";
    const radar = i ? buildRadarSvg(samples[(i - 1) % samples.length], "currentColor") : "";
    return button(radar + esc(name) + "<small>" + source + (selected ? " · 当前" : "") + "</small>",
      "set:person:" + i, selected ? "on" : "");
  }).join("") + "</div>";
}

// 版本仅复制人格字段，私人记忆始终单独维护。恢复版本不会重新创建已删除的记忆。
function archivePanel() {
  const person = v["person" + v.person];
  if (!person) return;
  v.addressCorrection = person.addressMe || "";
  v.newMemory = "";
  v.suggestedAddress = "";
  v.recallQuery = "";
  popup(v.people[v.person] + " · 材料与版本",
    card(title("补充材料"), row("材料来源", select("archiveSource", ["微信", "QQ", "朋友圈", "手动"])),
      form("materialText", "示例材料", "输入虚构的称呼或表达习惯"),
      form("suggestedAddress", "提取的称呼建议", "可选，锁定时保留原称呼"),
      button("预览建议", "suggestMaterial")) +
    card(title("纠正称呼"), form("addressCorrection", "称呼"),
      row("锁定称呼", toggle("lockAddress", "锁定称呼", person.locked)),
      button("保存纠正", "correctAddress")) +
    card(title("私人共同记忆"), form("newMemory", "虚构经历"),
      button("单独保存记忆", "keepMemory"),
      row("本地引用预览", bar(input("recallQuery", "输入关键词"), button("查找", "previewRecall"))),
      '<p id="recallResult" role="status"></p>',
      ...(person.memories || []).map((text, index) => row(esc(text), button("删除", "dropMemory:" + index)))) +
    card(title("人格版本"), ...person.versions.map((item, i) =>
      row("版本 " + (i + 1) + " · " + esc(item.addressMe || "未指定称呼"),
        button("恢复", "restorePerson:" + i, "", i === person.versions.length - 1))).reverse()),
    button("完成", "dismiss"), "wide");
}

function saveVersion(person) {
  const {versions, memories, ...fields} = person;
  versions.push(structuredClone(fields));
}

function archiveAction(action, index) {
  const person = v["person" + v.person];
  switch (action) {
    case "lockAddress":
      person.addressMe = v.addressCorrection.trim();
      person.locked = !person.locked;
      saveVersion(person);
      break;
    case "correctAddress":
      person.addressMe = v.addressCorrection.trim();
      saveVersion(person);
      break;
    case "suggestMaterial": {
      const text = v.materialText?.trim();
      if (!text) return toast("请先填写示例材料");
      const source = ["微信", "QQ", "朋友圈", "手动"][v.archiveSource || 0];
      return confirmAction("核对补充建议", () => {
        if (!person.locked && v.suggestedAddress.trim()) person.addressMe = v.suggestedAddress.trim();
        person.speech = [person.speech, text].filter(Boolean).join("\n");
        v.materialText = "";
        saveVersion(person);
        archivePanel();
      }, source + " · " + (person.locked || !v.suggestedAddress.trim() ? "保留现有称呼" : "新称呼 " + v.suggestedAddress.trim()) + "，追加说话习惯。\n" + text);
    }
    case "previewRecall": {
      const query = v.recallQuery?.trim();
      const matches = query ? (person.memories || []).filter(text => text.includes(query)) : [];
      $("#recallResult").textContent = matches.slice(0, 3).join(" · ") || "没有匹配的记忆";
      return;
    }
    case "keepMemory":
      if (!v.newMemory.trim()) return toast("请填写虚构经历");
      (person.memories ??= []).push(v.newMemory.trim());
      break;
    case "dropMemory":
      return confirmAction("删除共同记忆", () => {
        person.memories.splice(index, 1);
        archivePanel();
      }, "删除后，恢复人格版本也无法找回这条记忆。");
    case "restorePerson":
      return confirmAction("恢复人格版本", () => {
        Object.assign(person, structuredClone(person.versions[index]));
        v.people[v.person] = person.nickname;
        saveVersion(person);
        archivePanel();
      }, "将复制所选版本并保留当前私人记忆。");
  }
  archivePanel();
}

// 采样器只回传由示例证据生成的风格摘要，训练文本与盲测答案留在子页。
function resumeSampling() {
  v.historyName = v.sampleProgress.name;
  samplePersona(v.sampleProgress);
}
function samplePersona(progress) {
  if (!v.historyName?.trim()) return toast("请填写目标名称");
  if (!progress && v.sampleProgress) {
    return confirmAction("替换未完成分析", () => {
      delete v.sampleProgress;
      samplePersona();
    }, "将放弃上一次模拟分析的进度，已保存的人格不受影响。");
  }
  popup("从聊天记录创建 · " + v.historyName,
    '<iframe id="sampling" title="样本筛选与盲测"></iframe>',
    button("保存进度并退出", "dismiss"), "wide samplingDialog");
  const frame = $("#sampling");
  const channel = new MessageChannel();
  channel.port1.onmessage = ({data}) => {
    if (!frame.isConnected) return;
    if (data?.progress) {
      v.sampleProgress = {...data.progress, name:v.historyName};
      return;
    }
    if (typeof data?.speech !== "string") return;
    delete v.sampleProgress;
    channel.port1.close();
    render();
    startPerson("newPerson");
    v.nickname = v.historyName.trim();
    v.speech = data.speech;
    v.editorTab = 1;
    editor();
  };
  frame.onload = () => frame.contentWindow.postMessage({progress, dark: document.documentElement.classList.contains("dark")}, "*", [channel.port2]);
  frame.src = "persona-sampling.html?embedded";
}

const builtinChannels = providers.length;
function addChannel() {
  leave(() => {
    v.channelName = "";
    popup("添加兼容渠道", form("channelName", "渠道名称"),
      button("取消", "dismiss") + button("创建", "createChannel", "primary"));
  });
}
function createChannel() {
  const name = v.channelName.trim();
  if (!name || providers.some(([label]) => label === name)) return toast("请输入未重复的渠道名称");
  v.channel = providers.push([name, []]) - 1;
  closeDialog();
  loadDraft();
  render();
}
function removeChannel() {
  const index = v.channel;
  if (index < builtinChannels) return;
  confirmAction("删除渠道", () => {
    providers.splice(index, 1);
    for (let i = index; i < providers.length; i++) v["profile" + i] = v["profile" + (i + 1)];
    delete v["profile" + providers.length];
    const remap = n => n === index + 1 ? 0 : n > index + 1 ? n - 1 : n;
    for (const key of ["route0", "route1", "route2"]) v[key] = remap(v[key]);
    for (const policy of v.policies) policy.channel = remap(policy.channel);
    v.channel = 0;
    loadDraft();
  }, "删除本次预览中的渠道与配置，关联场景和插件改为跟随默认渠道。");
}
