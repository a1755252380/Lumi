const actions = (...pairs) => bar(...pairs.map(([l, a, cls, disabled]) => button(l, a, cls, disabled)));
const sourceSpecs = [
  ["DeepSeek", true, false],
  ["Antigravity CLI", false, false],
  ["Codex 订阅", true, false],
  ["Gemini 网页订阅", true, false],
  ["Kimi / Moonshot", true, false],
  ["Kimi Coding", true, false],
  ["GLM 智谱", true, false],
  ["MiniMax", true, false],
  ["OpenCode Go", true, false],
  ["豆包", true, false],
  ["Grok Bot", true, false],
  ["WorkBuddy", true, false],
  ["Kiro", false, false],
  ["New API 中转", true, true],
  ["One API 中转", true, true],
  ["Sub2API 中转", true, true],
  ["通用中转站", true, true],
  ["自定义兼容接口", true, true],
  ["Codex CLI", false, false],
  ["OpenRouter", true, false],
  ["Antigravity Cloud 项目", true, true],
  ["Gemini Code Assist", true, true],
  ["Claude 本地缓存", false, false],
  ["Codex 本地缓存", false, false],
  ["Gemini 本地缓存", false, false],
  ["Antigravity 本地缓存", false, false],
];
const sourceNames = sourceSpecs.map((s) => s[0]);
const guides = [
  "登录 Google AI Studio，选择或创建项目，确认项目使用 Free Tier 后创建 API Key。\\n2. 在 Gemini API 定价页确认所选模型的免费层可用。",
  "登录智谱开放平台，在项目的 API 密钥管理中创建通用 API Key。\\n2. 在模型广场查找明确标为免费的 Flash 模型，核对完整模型 ID。",
  "登录硅基流动，在 API 密钥页面新建密钥。\\n2. 在模型广场筛选免费对话模型，确认输入和输出单价均为 0，复制完整模型 ID。",
  "登录 Groq Console，确认当前组织使用 Free Plan，点击 Create API Key。\\n2. 在 Limits 中查看免费计划支持的模型及请求上限。",
  "登录 OpenRouter，在 API Keys 页面点击 Create Key。\\n2. 在 Models 中选择免费模型，复制包含 :free 后缀的完整模型 ID。",
];
const cities = [
  "北京 Beijing",
  "上海 Shanghai",
  "广州 Guangzhou",
  "深圳 Shenzhen",
  "杭州 Hangzhou",
  "成都 Chengdu",
  "武汉 Wuhan",
  "南京 Nanjing",
  "重庆 Chongqing",
  "香港 Hong Kong",
  "东京 Tokyo",
  "伦敦 London",
];
const storeNames = ["开机启动管理", "摸鱼搭子", "译影", "剪贴板工具"];
// 只遮盖本次模拟刷新的账号及关联额度卡，独立刷新不阻塞其他账号。
function refreshQuota(target) {
  const buttons = document.querySelectorAll('.quota [data-action^="refreshQuota:"]');
  const masks = [];
  for (const button of buttons) {
    const id = button.dataset.action.split(":")[1];
    if (id === "all" || (target !== "all" && id !== target)) continue;
    const card = button.closest(".row, .rings section");
    if (!card || card.ariaBusy === "true") continue;
    card.ariaBusy = "true";
    const mask = document.createElement("div");
    mask.className = "loading-mask";
    mask.role = "status";
    mask.innerHTML = '<span class="flip"></span>正在刷新额度…';
    for (const item of card.children) item.inert = true;
    card.append(mask);
    masks.push(mask);
  }
  if (!masks.length) return;
  setTimeout(() => {
    for (const mask of masks) {
      const card = mask.parentElement;
      mask.remove();
      card.removeAttribute("aria-busy");
      for (const item of card.children) item.inert = false;
    }
  }, 2400);
}

function quotaPage() {
  const used = v["9.1"];
  const rings = v.quota.map((l, i) => {
    const left = [88, 43, 65][i % 3],
      n = used ? 100 - left : left;
    return card(
      '<div class="ring" style="--amount:' +
        n +
        '%"></div><div>' +
        bar("<span>◉　" + esc(l) + "</span>", button("刷新", "refreshQuota:" + i)) +
        "<p>本周　" +
        (used ? "已用" : "剩余") +
        " " +
        n +
        "%</p></div>",
    );
  });
  return (
    '<div class="quota">' +
    card(
      row(
        bar("AI 额度监控", toggle("9.0", "AI 额度监控")),
        bar(seg("9.1", ["显示剩余", "显示已用"], used, 142), button("刷新", "refreshQuota:all")),
      ),
    ) +
    (rings.length ? '<div class="rings">' + rings.join("") + "</div>" : "") +
    card(
      '<div class="pad"><b>已连接账号</b><small>离线模拟，请勿输入真实凭据</small>' +
        v.quota
          .map((l, i) =>
            row("◉　" + esc(l), actions(["刷新", "refreshQuota:" + i], ["移除", "remove:quota:" + i, "danger"])),
          )
          .join("") +
        "</div>",
    ) +
    list(2) +
    "</div>"
  );
}
function accounts(id) {
  return card(
    row(id === "mail" ? "已关联账户" : "已连接账号", button(id === "mail" ? "刷新账户" : "刷新", "refresh")),
    v[id].length
      ? v[id]
          .map((a, i) =>
            row(
              esc(a),
              actions(
                ...(id === "mail"
                  ? [
                      ["测试", "refresh"],
                      [v["mailOff" + i] ? "已关闭" : "监控", "toggle:mailOff" + i],
                    ]
                  : [["刷新", "refresh"]]),
                [id === "mail" ? "取消关联" : "移除", "remove:" + id + ":" + i, "danger"],
              ),
            ),
          )
          .join("")
      : row(id === "mail" ? "暂无关联邮箱，点击右上角「+ 关联邮箱」添加" : "暂无已连接账号"),
  );
}
function connect(id) {
  const mail = id === "mail",
    mode = v.login || 0,
    q = v.platformQuota || 0;
  popup(
    mail ? "关联邮箱账户" : "添加数据源",
    "<p>离线模拟，请勿填写真实凭据。</p>" +
      (mail
        ? seg("login", ["标准 IMAP", "自定义 IMAP", "Gmail OAuth"], mode, 356) +
          (mode === 0
            ? row(
                "邮箱平台",
                select("platform", ["QQ 邮箱", "163 邮箱", "126 邮箱", "腾讯企业邮", "iCloud", "Gmail IMAP"]),
              ) + button("打开官网", "external")
            : mode === 1
              ? form("host", "IMAP 服务器", "imap.example.com") + form("port", "端口", "993", "number")
              : "") +
          form("address", "邮箱地址", "name@example.com", "email") +
          (mode === 2
            ? form("oauth", "Google OAuth 桌面客户端 JSON 路径") + button("选择文件…", "pick")
            : form("secret", "客户端授权码", "仅填写示例值", "password"))
        : row("选择平台", select("platformQuota", sourceNames)) +
          form("alias", "账号别名（可选）", "例如：主力账号") +
          (q === 1 ? button("CLI 安装说明", "guide") : "") +
          form(
            "endpoint",
            [20, 21].includes(q)
              ? "Google Cloud 项目 ID"
              : q === 1 || q === 18
                ? "CLI 路径（可选）"
                : q >= 22
                  ? "缓存路径（可选）"
                  : "接口地址 / 地区 / 路径",
          ) +
          (sourceSpecs[q][1]
            ? form("secret", q === 3 ? "登录 Cookie" : "API Key / 凭据", "仅填写示例值", "password")
            : "") +
          button("获取步骤", "guide")) +
      '<p class="error" role="alert"></p>',
    button("取消", "dismiss") +
      (mail ? "" : button("直接保存", "connect:quota")) +
      button(mail ? "验证并关联" : "测试并保存", "connect:" + id, "primary"),
    "drawer",
  );
}
function saveAccount(id) {
  const fail = (m) => (modal.querySelector(".error").textContent = m);
  if (id === "mail") {
    if (!v.address?.match(/^[^@\s]+@[^@\s]+\.[^@\s]+$/)) return fail("请输入有效的邮箱地址");
    if (v.login === 1 && (!v.host || (v.port && !(+v.port > 0 && +v.port <= 65535))))
      return fail("请检查服务器和端口（1–65535）");
    if (v.login === 2 ? !v.oauth : !v.secret) return fail("请填写示例授权信息");
  } else {
    const [, secret, endpoint] = sourceSpecs[v.platformQuota || 0];
    if (secret && !v.secret) return fail("请填写示例凭据");
    if (endpoint && !v.endpoint) return fail("请填写接口地址或路径");
  }
  const l = id === "mail" ? v.address : v.alias || sourceNames[v.platformQuota || 0];
  if (v[id].includes(l)) return fail("账户已经存在");
  v[id].push(l);
  v.secret = "";
  closeDialog();
  render();
  toast("已添加模拟账户");
}
function mailPage() {
  return (
    list(...range(7, 14)) +
    accounts("mail") +
    card(
      row("验证码识别规则与过滤", actions(["取消修改", "discard"], ["保存规则", "save", "primary"])),
      row("屏蔽发件人（逗号分隔）", input("ignored", "例如：marketing@example.com")),
      row("自定义验证码关键词（逗号分隔）", input("keywords", "动态码，临时密码")),
    )
  );
}
function weather() {
  return (
    card(field(4), field(3), row("Open-Meteo · 已连接", button("刷新", "refresh"))) +
    card(
      row("定位模式", seg("autoCity", ["手动指定", "自动 IP 定位"], v.autoCity, 200)),
      v.autoCity
        ? row("当前识别：上海", "开启代理可能导致定位偏移，建议使用手动指定")
        : row(
            "当前城市　" + esc(v.city),
            bar(input("search", "搜索城市名、拼音或英文..."), button("清空", "clearCity")),
          ) + '<div id="results"></div>',
      field(5),
      sw("aqi", "空气质量 (AQI)"),
      row("温度单位", seg("temp", ["°C", "°F"])),
      row("风速单位", seg("wind", ["级", "km/h"])),
      row("", button("查看配置 JSON", "weatherJson")),
    )
  );
}
function ai() {
  const names = providers.map((x) => x[0]),
    [name, models] = providers[v.channel || 0];
  return (
    (currentSettings ? permissionsPanel() : "") +
    card(
      ...["气泡补货", "实时气泡", "人格生成"].map((l, i) =>
        row(l, select("route" + i, ["跟随默认渠道", ...names])),
      ),
      row("渠道选择即时生效，不会开启自动请求。密钥、模型和地址需单独保存。"),
    ) +
    card(
      row("默认渠道与模型", select("channel", names)),
      currentSettings ? row("兼容渠道", bar(button("添加渠道", "addChannel"),
        v.channel >= builtinChannels ? button("删除渠道", "removeChannel", "danger") : "")) : "",
      guides[v.channel || 0]
        ? row(name, button(v.guide ? "收起教程" : "免费额度获取教程", "toggle:guide"))
        : "",
      v.guide && guides[v.channel || 0]
        ? row(
            "1. " + guides[v.channel || 0].replace("\\n", "<br>") + "<br>3. 保存后测试连接。",
            button("前往获取密钥 ↗", "external"),
          )
        : "",
      row(
        "API Key",
        bar(
          input("apiKey", "离线原型，请勿输入真实密钥", v.reveal ? "text" : "password"),
          button(v.reveal ? "隐藏" : "显示", "toggle:reveal"),
        ),
      ),
      row(
        "模型选择",
        bar(
          select("model", [...models, "自定义"]),
          button("拉取模型", "models"),
          button("官方列表 ↗", "external"),
        ),
      ),
      (v.model || 0) === models.length
        ? row("自定义模型名", input("modelName", "输入模型 ID，如 deepseek-chat"))
        : "",
      row("自定义 Base URL", input("base", "使用默认地址")),
      row(
        '<span id="dirty">渠道参数需手动保存</span>',
        actions(["取消修改", "discard"], ["保存配置", "save", "primary"]),
      ),
    ) +
    card(row("默认渠道诊断", button("测试连接", "testAI")),
      currentSettings ? row("模拟结果", select("diagnostic", ["连接成功", "模型繁忙", "额度耗尽", "密钥无效", "DNS 失败"])) : "")
  );
}
const draftKeys = () =>
  p === 13
    ? ["apiKey", "model", "modelName", "base"]
    : p === 8 && s === 0
      ? ["ignored", "keywords"]
      : p === 12
        ? ["pluginName", "pluginDelay"]
        : [];
const draftId = () =>
  p === 13 ? "profile" + (v.channel || 0) : p === 12 ? "extension" + v.plugins[v.plugin] : "mailRules";
const dirty = () => draftKeys().some((k) => (v[k] || "") !== (v[draftId()]?.[k] || ""));
function loadDraft() {
  for (const k of draftKeys()) v[k] = v[draftId()]?.[k] ?? "";
}
function saveDraft() {
  if (p === 13) {
    if (v.base && !/^https?:\/\/[^\s/]+/.test(v.base)) {
      toast("请输入有效的接口地址");
      return false;
    }
    if ((v.model || 0) === providers[v.channel || 0][1].length && !v.modelName) {
      toast("请输入模型 ID");
      return false;
    }
  }
  v[draftId()] = Object.fromEntries(draftKeys().map((k) => [k, v[k]]));
  return true;
}
function leave(fn) {
  if (currentSettings && finishDirty()) {
    pending = fn;
    return popup("有未保存修改", "离开前应用设置中心材质？",
      button("取消", "dismiss") + button("放弃修改", "discardFinishLeave") +
      button("应用并继续", "saveFinishLeave", "primary"));
  }
  if (!dirty()) return fn();
  pending = fn;
  popup(
    "有未保存修改",
    "离开前保存本次修改？",
    button("取消", "dismiss") +
      button("放弃修改", "discardLeave") +
      button("保存并继续", "saveLeave", "primary"),
  );
}
function exportablePerson() {
  const person = v["person" + v.person];
  if (!person) return {name: v.people[v.person]};
  // 仅导出公开编辑字段，排除私人记忆、锁定状态和版本记录。
  return Object.fromEntries([...personKeys, "events"].map(key => [key, person[key]]));
}
function persona() {
  const n = v.person || 0;
  return (currentSettings ? personaCards() : "") + card(
    row(
      bar("当前人格", select("person", v.people)),
      actions(
        ["新建", "newPerson"],
        [n > 5 ? "编辑" : "编辑副本", "editPerson"],
        ["复制", "copyPerson", "", n <= 5],
      ),
    ),
    row(
      actions(
        ["从聊天记录创建", "history"],
        ...(currentSettings && v.sampleProgress ? [["继续分析", "resumeSampling"]] : []),
        ...(currentSettings && n > 5 ? [["材料与版本", "archive"]] : []),
        ["导入 JSON", "importPerson"],
        ["导出", "exportPerson", "", !n],
        ["恢复默认", "resetPerson"],
        ...(n > 5 ? [["删除", "deletePerson", "danger"]] : []),
      ),
    ),
    row("允许声明人格绑定的独立窗口插件获取当前人格标识和切换通知", toggle("share", "向插件共享人格标识")),
  );
}
const personKeys = [
  "nickname",
  "addressMe",
  "relation",
  "self",
  "character",
  "experience",
  "speech",
  "boundary",
  "phrase",
  "banned",
  "lines",
  "chance",
  "cooldown",
];
function editor() {
  const idx = v.editorTab || 0;
  const pages = [
    () =>
      form("nickname", "人格名称") +
      form("addressMe", "称呼", "如何称呼你") +
      form("relation", "关系") +
      form("self", "自称") +
      form("character", "人设", "", "area") +
      form("experience", "共同经历", "", "area"),
    () =>
      form("speech", "微习惯", "", "area") +
      form("boundary", "情绪边界", "", "area") +
      form("phrase", "口头禅") +
      form("banned", "禁用词", "逗号分隔"),
    () =>
      row(
        "模拟事件",
        select("event", ["摸头", "连续复制", "专注后休息", "退出全屏", "长按拎起", "负载升高", "收到通知"]),
      ) +
      form("lines", "台词", "用 | 分隔，每句最多 22 字", "area") +
      form("chance", "自定义开口概率", "", "number") +
      form("cooldown", "自定义冷却秒数", "", "number") +
      actions(["预览", "linePreview"], ["生成", "generateLines"], ["重置", "resetLines"]),
    () => form("prompt", "生成要求", "", "area") + button("AI 生成草稿", "generate"),
    () =>
      conversation("trial") +
      actions(
        ["安慰", "sample:0"],
        ["惊讶", "sample:1"],
        ["玩笑", "sample:2"],
        ["清空", "clearChat:trial"],
        ["应用校准", "calibrate"],
      ),
  ];
  popup(
    v.editing ? "编辑人格" : "新建人格",
    seg("editorTab", ["基础信息", "说话习惯", "事件台词", "AI 生成", "试聊"], idx, 560) + pages[idx](),
    button("取消", "dismiss") + button("保存", "savePerson", "primary"),
    "wide",
  );
}
function conversation(id) {
  return (
    '<div class="chat">' +
    (currentSettings && id !== "trial" && !v[id]?.length
      ? '<div class="emptyChat">想聊点什么？<small>离线模拟，请使用示例消息</small></div>'
      : "") +
    (id === "chat" && v.bubbleQuote ? "<small>引用 · " + esc(v.bubbleQuote) + "</small>" : "") +
    (v[id] || []).map((m, i) => m ? '<p class="' + (i % 2 ? "" : "me") + '">' + esc(m) + "</p>" : "").join("") +
    "</div>" +
    row(input(currentSettings && id === "trial" ? "trialMessage" : "message", "输入消息"), button("发送", "send:" + id, "primary"))
  );
}
// 聊天和约定只维护当前标签页的示例状态，不注册系统提醒。
function chatBody() {
  const id = v.temporary ? "temporaryChat" : "chat";
  return row(select("person", v.people), button("搜索", "searchChat")) +
      (v.chatSearch
        ? bar(input("query", "搜索聊天记录"), button("上一条", "find:-1"), button("下一条", "find:1"))
        : "") +
      conversation(id) +
      actions(
        ["记忆", "memory"],
        ...(currentSettings ? [["信息", "chatInfo"]] : []),
        ["查看约定", "plans"],
        ["新会话", "session"],
        [v.temporary ? "退出临时聊天" : "进入临时聊天", "temporary"],
      );
}
function chatActions() {
  return button("拍一拍 Lumi", "pat") + button("清空历史", "clearHistory", "danger");
}
function chat(standalone = false) {
  if (currentSettings && p === 18 && !standalone && !(modal.open && modal.classList.contains("chatWindow"))) {
    closeDialog();
    render();
  } else {
    popup(currentSettings ? "轻语" : "Lumi 陪伴聊天", chatBody(), chatActions() + button("关闭", "dismiss"), "chatWindow");
  }
  const log = (modal.open ? modal : article).querySelector(".chat");
  log.scrollTop = log.scrollHeight;
}
function memoryPanel() {
  v.memories ??= [];
  popup(
    "记忆",
    actions(
      [v.remember ? "暂停记忆" : "开启记忆", "memorySwitch:remember"],
      [v.shareMemory ? "停止发送记忆" : "允许发送相关记忆", "memorySwitch:shareMemory", "", !v.remember],
    ) +
      form("memory", "记忆内容", "", "area") +
      button("记住", "remember", "primary", !v.remember) +
      v.memories.map((l, i) => row(esc(l), button("忘记", "forgetMemory:" + i))).join(""),
    button("全部忘记", "clearMemory") + button("返回", "chat"),
  );
}
function plans() {
  v.plans ??= [];
  popup(
    "约定",
    button("从最近的消息填写约定", "planHint") +
      form("planTitle", "事项") +
      form("planTime", "事项时间", "", "datetime-local") +
      form("planCheer", "提前鼓劲", "可选，留空不提醒") +
      form("planFollow", "回访时间", "", "datetime-local") +
      button(v.planIndex >= 0 ? "确认改期" : "确认约定", "savePlan", "primary") +
      v.plans
        .map(([l, d], i) =>
          row(
            esc(l) + "<small>" + esc(d) + "</small>",
            actions(["聊聊", "discuss:" + i], ["改期", "reschedule:" + i], ["结束", "endPlan:" + i]),
          ),
        )
        .join(""),
    button("清空约定", "clearPlans") + button("返回", "chat"),
  );
}
function findMessage(step) {
  const lines = [...(modal.open ? modal : article).querySelectorAll(".chat p")];
  lines.forEach((el) => (el.style.outline = ""));
  const matches = lines.filter((el) => el.textContent.includes(v.query || ""));
  if (!matches.length) return toast("未找到匹配消息");
  v.matchIndex = ((v.matchIndex ?? -1) + matches.length + step) % matches.length;
  const el = matches[v.matchIndex];
  el.style.outline = "2px solid var(--accent)";
  el.scrollIntoView({ block: "nearest" });
}
function extensions() {
  if (p === 12)
    return t
      ? card(
          row("参数配置", ""),
          row("显示名称", input("pluginName", "名称")),
          row("启动延迟", input("pluginDelay", "秒", "number")),
        )
      : card(
          row("管理面板", button("启动插件", "run")),
          v.running ? row("插件运行中", button("停止", "run")) : row("插件未启动"),
        );
  const entries = t ? storeNames : v.plugins;
  return (
    (t
      ? card(
          row(
            "检测源",
            bar(
              input("repo", "本地目录或插件索引地址"),
              button("选择目录", "pick"),
              button("检测版本", "refresh"),
            ),
          ),
        )
      : "") +
    card(
      ...entries.map((l, i) =>
        row(
          l + "<small>v1.0.0</small>",
          actions(
            ["详情", "detail:" + i],
            ...(v.plugins.includes(l)
              ? [
                  ["配置", "plugin:" + v.plugins.indexOf(l)],
                  ["日志", "opendiagnostics"],
                  ["卸载", "uninstall:" + v.plugins.indexOf(l), "danger"],
                ]
              : [["安装", "install:" + i, "primary"]]),
          ),
        ),
      ),
      entries.length ? "" : row("暂无插件"),
    )
  );
}
function general() {
  switch (s) {
    case 0:
      return (
        card(
          grid(
            "界面主题",
            ["浅色", "深色", "跟随系统"].map((l, i) =>
              button(
                '<i class="screen" style="background:' +
                  ["#eef0f5", "#202128", "linear-gradient(120deg,#202128 50%,#eef0f5 50%)"][i] +
                  '"></i>' +
                  l,
                "set:theme:" + ((i + 1) % 3),
                v.theme === (i + 1) % 3 ? "on" : "",
              ),
            ),
          ),
        ) +
        card(
          row(
            "主题强调色",
            bar(
              ...palette.map(
                (c, i) =>
                  '<button class="dot ' +
                  (v.accent === i ? "on" : "") +
                  '" title="' +
                  ["紫罗兰", "晴空蓝", "薄荷绿", "琥珀金"][i] +
                  '" style="background:' +
                  c +
                  '" data-action="set:accent:' +
                  i +
                  '"></button>',
              ),
            ),
          ),
          row("外观方案", button("编辑方案", "appearance")),
        ) + (currentSettings ? finishPicker() : "")
      );
    case 1:
      return list(...range(0, 7));
    case 2:
      return list(...range(7, 12));
    case 3:
      return (
        (currentSettings ? card(row("初见微光", '<a href="welcome/index.html" target="_blank" rel="noopener">重新体验引导</a>')) : "") +
        card(row("软件版本与在线更新　v" + prototypeVersion, actions(["检查更新", "update"], ["发布页", "external"]))) +
        list(13, 14, 15, 16) +
        card(row("完全重置所有 Dock 容器", button("重置 Dock", "resetDock", "danger")))
      );
  }
}
function page() {
  switch (p) {
    case 18:
      if (currentSettings) return card(chatBody(), chatActions());
      return desktopPage();
    case 8:
      if (currentSettings && s === 1)
        return '<iframe id="dailyTools" title="日常工具">日常工具</iframe>';
      return s === 0 ? mailPage() : s === 1 ? list(1) : weather();
    case 9:
      return quotaPage();
    case 10:
      return general();
    case 11:
    case 12:
      return extensions();
    case 13:
      return ai();
    case 14:
      return persona();
    default:
      return desktopPage();
  }
}
function historyWizard(step) {
  if (currentSettings) {
    return popup("1 / 4　从聊天记录创建人格",
      form("historyName", "目标名称", "小林") + "<p>使用内置虚构对话。可排除样本、暂停分批分析并查看盲测结果。</p>",
      button("取消", "dismiss") + button("预览样本", "samplePersona", "primary"));
  }
  v.historyText ??= "目标：你好";
  const inputPanel = bar(
    input("historyRelation", "关系，如大学同学（可选）"),
    input("historyDesc", "简短描述（可选）"),
  );
  const screens = [
    [
      "选择聊天记录",
      form("historyName", "提取谁的风格", "小林") +
        bar(input("historyStart", "开始日期", "date"), input("historyEnd", "结束日期", "date")) +
        "<p>使用内置示例记录，不读取本机聊天文件。</p>",
      "预览样本",
    ],
    [
      "确认分析样本",
      inputPanel +
        "<p>已读取 3 条</p><p>本地统计　" +
        esc(v.historyName || "小林") +
        ' · 目标共 2 条</p><p>以下为按时间抽取的片段。“目标”用于分析，“上下文”仅帮助理解。</p><p>请确认有权使用这些记录。此处仅模拟发送，请勿输入真实聊天内容。</p><textarea style="width:100%;height:130px" data-key="historyText">' +
        esc(v.historyText) +
        "</textarea>",
      "同意发送并分析",
    ],
    [
      "查看分析结果",
      "<p>AI 分析　基于 2 条抽样发言（模拟）</p><p>自然亲切，使用简短问候。</p>",
      "生成人格草稿",
    ],
    [
      "确认人格草稿",
      form("historyName", "人格名称", "小林") + form("historyText", "说话习惯", "", "area"),
      "编辑草稿",
    ],
  ];
  const [l, html, next] = screens[step];
  popup(
    step + 1 + " / 4　" + l,
    html,
    button("取消", "dismiss") +
      (step ? button(step === 1 ? "重新筛选" : "上一步", "historyStep:" + (step - 1)) : "") +
      button(next, step === 3 ? "historyDraft" : "historyStep:" + (step + 1), "primary"),
    "wide",
  );
}
