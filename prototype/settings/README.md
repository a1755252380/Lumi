# Lumi 设置中心交互原型

[打开主原型](index.html) · [原型导航](../index.html) · [旧版基线](baseline/index.html) · [版本与归档](../README.md)

## 设计与确认流程

1. 设置中心的视觉、布局、组件和交互改动先在此目录用 HTML、CSS 和 JavaScript 预览。首次复刻逐页还原正式界面的布局、控件、状态和操作，保留基线，调整方案另建版本。
2. 核对 Aether UI、Slint 布局、Rust 回调和状态模型，标明[模拟边界](#数据和操作范围)。系统、网络、账户和持久化操作仅用隔离数据，禁止接触真实密钥或更改系统设置。原型不进入正式运行时。
3. 实现受限时说明影响与替代方案，先征得确认。**用户确认最终方案前，不得为该设计调整正式 Rust 或 Slint 实现。**
4. 确认后按定版原型实现，使用相同窗口尺寸、缩放、主题和数据状态逐页对照截图与交互，验收后同步基线。
5. 在[原型导航](../index.html)与[版本清单](../README.md)登记入口和状态。定版交互合回主原型，历史方案折叠归档。设置界面更新后在仓库根目录运行 `node prototype/settings/tests/check.cjs`，逐项核对变更提示，仅更新已复核的源码记录。

## 专项预览

下列说明记录各独立方案的模拟范围。当前主入口的操作与归档状态见[整合路径](../README.md)。

[轻语 · 任务与提醒 P0](assistant-p0.html) 按轻语设置页展示未配置模型的空态。可直接输入「20 分钟后提醒我关火」。点击标题「轻语」或输入区的挥手图标进入任务管理、记录和权限。左下角文件夹打开模拟工具，可推进时间、模拟失败或冲突。窗口、模型和消息均在当前页面模拟，刷新清空。使用 Edge 与 playwright-core 运行 `node prototype/settings/tests/assistant-p0.cjs`，新版截图保存至本地 `docs/plans/assistant/p0-design/`。

[智脑（AI 调度、人格管理与快捷键）原型 v2](ai-v2.html)（独立隔离，纯内存模拟，零外链 CDN，不改动正式 Rust/Slint）融合了新版 Bento 交互布局与 Lumi Aether UI 设计语言（5 种窗口材质、浅/深色、侧栏分组、JellyToggle 与 `1520 × 920` / `1260 × 760` / `860 × 610` 视口切换）：包含「AI 调度」（今日用量堆叠条、3 场景实时路由、星语/序曲插件授权与限额、12 官方渠道与自定义模型增删改测）、「人格管理」（5 个内置人格 + 6 维 SVG 雷达图 + 新建人格 + 插件共享开关）及「快捷键」（`Alt+L` / `Alt+1` / `Alt+2` 点击录制与清除）。对应正式文件：[main.slint](../../crates/apps/lumi-settings/ui/main.slint)、[ai_permissions.slint](../../crates/apps/lumi-settings/ui/pages/ai_permissions.slint)、[persona_grid.slint](../../crates/apps/lumi-settings/ui/pages/persona_grid.slint) 及 [pages.rs](../../crates/apps/lumi-settings/src/pages.rs)。验证命令：`node prototype/settings/tests/ai-v2.cjs`。

[日常工具（倒数日与待办）原型 v1](daily-tools-v1.html)（独立隔离，纯内存模拟，不改动正式 Rust/Slint）演示「日常管家 → 日常工具」的倒数日多条记录管理（增删改、`YYYY-MM-DD` 严格校验、快捷日期、设为桌面同步）、待办事项编辑与筛选（增删改、勾选、筛选、`hide_done` 联动、清理已完成）、原有剪贴板历史开关，以及底部「模拟桌面层」的双向实时联动（桌面待办勾选和眼睛按钮反向同步回设置页，并演示全局桌面组件总开关关闭时的提示与一键开启）。正式版对应 `crates/apps/lumi-settings/`（`pages.rs`、`main.slint`、新增 `daily_tools.slint`）及 `crates/foundation/lumi-core/src/config.rs` 中的 `DesktopWidgets`（计划向后兼容扩展 `countdown_items` + `countdown_active_index`，复用现有 `todos` 与 `cards[7].hide_done`）。验证命令：`node prototype/settings/tests/daily-tools-v1.cjs`。

[主题中心布局重构原型 v3](theme-center-v3.html)（独立隔离，保留 `baseline/index.html` 基线）用于确认方案 A 的布局重构：主预览舞台卡片 + 紧凑主题画廊（自定义主题胶囊 + 8 套官方预设 `4×2` / 窄窗 `2×4`）+ 默认收起的分组「应用范围」+ 独立小卡片网格「桌面小组件」。顶部测试栏支持 `1520 × 920`、`1260 × 760`、`860 × 610` 视口切换、浅/深色与 5 种窗口材质预览。所有导入导出、跳转、保存与桌面联动均为纯内存模拟，对应正式文件 [personalization.slint](../../crates/apps/lumi-settings/ui/pages/personalization.slint) 及 Aether UI 组件（`Card`、`JellySegment`、`JellyToggle`、`QuietButton`、`Theme`）。验证命令：`node prototype/settings/tests/theme-center-v3.cjs`。

[导入与记忆引用](persona-recall.html) 使用五条虚构材料、本地预设结果和关键词模拟，刷新重置。Edge 验证脚本为 `tests/persona-recall.cjs`。

[人格与共同记忆 P6–P8](persona-archive.html) 使用虚构记录和预设分析结果。浏览器只保留当前页面的内存状态，不读取真实文件、不持久化、不请求模型。安装 playwright-core 和 Edge 后运行 `node prototype/settings/tests/persona-archive.cjs`。

- P6 在材料页勾选提取共同经历，审核时逐条选择。QQ 和朋友圈对同一次躲雨经历只有一个候选。删除后恢复旧人格也不会恢复该记忆。实际导入时需要根据日期、人物和事件消歧，示例用预设事件编号模拟。
- P7 纠正并锁定称呼，再补充材料。新增建议不能覆盖锁定项。恢复历史版本会复制字段、锁定状态和当时的导入进度，创建一个新版本。
- P8 选择微信、QQ、朋友圈文字或手动材料，按时期过滤。相同阶段只处理新增材料，切换阶段重新分析当前所选材料。示例阶段为预设标签，未实现自动识别、图片识别或真实格式解析。

正式入口位于智脑 → 人格管理 → 自定义人格 → 材料、共同记忆与人格版本。正式版通过日期范围划分阶段，追加材料时选择来源。沿用 `persona_chat.rs` 的发送确认与分批任务、`persona.rs` 的草稿保存，以及 `persona_archive.rs` 的按人格隔离机制。私人经历不进入可分享的人格字段、气泡或插件。版本仅保留人格修改和材料标识，恢复版本不应绕过删除记录。原型是独立预览，尚未与 Slint 逐页对照。

[AI 调度与插件权限预览](ai-v1.html) 使用独立入口，沿用原型控件和主题。示例授权、限额、每分钟频率和模拟用量仅存在页面内存中。每次模拟调用记 100 Token，刷新重置。页面不连接模型或读取正式账本。可运行 `node prototype/settings/tests/ai-v1.cjs` 验证。


## 主原型

用 Edge 打开 [index.html](index.html)。无需启动服务器、安装依赖或运行 Lumi。建议按 100% 浏览器缩放，使用 1260 × 760 CSS 像素的视口。最小窗口为 860 × 610。浏览器标题栏和地址栏不计入视口。

主入口默认打开「灵动岛 → 外观与布局」。进入「桌面美学 → 主题中心」后，可试用主题分范围应用与单步撤销、9 个桌面小组件快捷开关和「编辑桌面」入口（详细配置项见 [WIDGET_CONFIG_SPEC.md](WIDGET_CONFIG_SPEC.md)）、Dock 融合画布卡片与独立材质、任务栏置顶实时预览及桌面效果分区。插画和组件数据仅用于预览，导入导出使用内置示例。主题不更换真实壁纸。

## 数据和操作范围

- 每次打开加载示例数据，包括两个 Codex 账号和一个已安装的插件。刷新页面会清空编辑。请勿填写真实密钥、邮件、聊天记录和个人信息。
- 页面使用内存模拟保存、导入导出、授权、聊天、更新、插件和设备操作。复制 JSON 会按按钮请求写入剪贴板。最大化按钮使用浏览器全屏，Esc 可退出。
- 系统目录、文件选择、第三方网页、OAuth、注册快捷键、扫描和联网不执行真实操作。示例数据和模拟成功响应不能证明服务可用。
- 侧栏可进入轻语、扩展中心和已安装插件。安装示例插件后会出现新的侧栏入口。插件的管理面板、配置字段与聊天窗口只演示典型流程。真实插件的自定义面板、系统窗口拖动与后台提醒不在浏览器里执行。
- 灵动岛支持切换展开状态、展开后滚轮切页、轻量提示和模拟避让。插槽顺序可拖动或用箭头调整。表情使用项目的 SVG 静态帧。物理动画、粒子、实时音频、Dock 与窗口碰撞、材质合成和不同 DPI 下的字体效果仍需原生端验收。

## 与正式实现的对应关系

| 原型文件 | 正式来源及定版后需核对的内容 |
| --- | --- |
| index.html、style.css | main.slint 与 Aether UI 的 theme.slint、sidebar.slint、navigation.slint。保持主题参数、行高与窄窗规则一致 |
| catalog.js | ui/main.slint 的导航，src/pages.rs 的字段顺序，lumi-core 的 expressions.rs、config.rs、persona.rs。静态快照随正式界面更新，不能按原型索引直接写配置 |
| controls.js | fields.slint、components.slint、overlays.slint 的字段控件与弹窗。浏览器原生选择框、焦点框及提示样式有差异 |
| personal.js | 个性化提案的主题预览、应用范围、Dock 材质、小组件和桌面效果 |
| desktop.js | 灵动岛、Dock、频谱、任务栏、设备与音频、快捷键及个性化入口。正式预览仍由现有 Rust 渲染服务负责 |
| services.js | AI 额度、邮箱、天气、日常工具、AI 调度、人格、扩展、聊天及通用设置。正式账号与插件数据由已有 Rust 服务提供 |
| app.js | Settings 回调、草稿、确认、重置和状态提示。正式代码需要保留 Rust 校验、后台执行、错误恢复和窗口生命周期 |

主窗口按 main.slint 的 7 个分组、26 个标签组织，轻语单页隐藏标签条。扩展中心与插件面板各有两个标签。current.js 负责主入口的导航与插件快捷键示例，catalog.js 保留旧专项页的六组数据。轻语在页内和独立弹窗之间共享模拟消息，桌面歌词复用 lyrics-v1.js，支持多屏选项。

## 复核方法

在装有 Node.js、Edge 和可解析的 playwright-core 的测试环境运行以下命令。浏览原型无需这些测试工具。

```powershell
node prototype/settings/tests/navigation.cjs
node prototype/settings/tests/states.cjs
node prototype/settings/tests/desktop.cjs
node prototype/settings/tests/inventory.cjs
node prototype/settings/tests/integration.cjs
```

第一个脚本在两种尺寸下检查 30 个页面状态的水平溢出，并通过浏览器点击检查部分关键路径。第二个脚本直接调用原型的状态处理函数，检查字段、分支和弹窗是否抛出异常。第三个脚本检查旧版基线编辑器的缩放、避让、样式和材质。模拟测试无法证明与原生端行为完全一致。

已抽查现有原生软件渲染测试的任务栏、额度、聊天记录创建人格截图。其余页面、罕见失败状态、动态插件、键盘与屏幕阅读器、不同缩放比例仍须逐项对照。定版前使用相同主题、尺寸、数据和滚动位置检查原型与原生图，逐项记录偏差。

