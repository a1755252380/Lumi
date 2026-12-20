# Lumi（微光）

**Lumi（微光）** 是一只安静趴在屏幕边缘的桌面小生命。它基于 **Rust + Slint + Win32 原生 API** 构建，将灵动岛陪伴与对话、原生桌面小组件、个性化主题中心、Windows 任务栏增强、桌面音频频谱、多屏 Dock 坞与可扩展的 Sidecar 插件体系融为一体。

它不追求喧宾夺主，而是像屏幕边缘一抹会呼吸的微光——在你需要时眨眨眼递上天气、验证码、AI 额度、音乐律动、工作进度或一句贴心回应；在你专注、勿扰或有全屏窗口遮挡时，又会聪明地避让、隐身，保持极低的资源占用。

---

## 🌟 核心特性

### 🏝️ 灵动岛与桌面陪伴

- **动态表情与互动事件线**：内置灵动的三点表情与微动画（支持 **经典三点 / 像素微光 / 极简线稿** 表情皮肤，以及 **经典硬件黑 / 液态玻璃 / 极简流光** 材质皮肤）。响应摸头、长按、轻戳、拖岛物理回弹、锁屏重逢、快速切屏、晃动窗口、退格连按、大写锁定、剪切板、网络状态、音量边沿及高负载等日常桌面互动。
- **无缝话泡与三级气泡语言引擎**：支持 **侧翼共生胶囊**、**Telegram 无缝对话泡**、**Linear 极简流光条**、**空气感隐形弹幕**（OS 级鼠标穿透）及默认 **「✦ 智能双轨」** 路由；结合 **L1 本地动态词库引擎（含彩色 Emoji）**、**L2 AI 异步补货池** 与 **L3 稀有节点实时生成**（超时无缝降级 L1），默认关闭、按需开启。
- **语言人格与「TA 的灵魂档案」**：内置微光、小夜、布丁、阿零、豆包五种预设；支持新建、复制、编辑、JSON 导入导出自定义人格、AI 生成人格草稿、从微信聊天记录（UTF-8 TXT，最大 8 MiB）在本机提取脱敏样本并导入校准，以及多轮 AI 连续试聊。通过 `SoulProfile` 灵魂档案与 `像 TA` 语料锚点库（DPAPI 加密保存），实现同一人格跨模型无感热切且保持熟悉语气。
- **人格陪伴 2.0（离线低消耗）**：
  - **人格行为与桌面奇遇**：可选温柔、害羞、活泼、克制、调皮五种行为倾向，以及 15 条离线桌面奇遇规则，不额外请求云端模型。
  - **共同经历与自适应分寸**：按人格独立授权并加密保存互动天数、五项首次经历里程碑、偏好互动方式及忽略退避状态；忙碌/专注期间自动减少打扰，支持逐项回顾、忘记或清空。
  - **眼神衔接与情绪余韵**：指针靠近先轻瞥、停留跟随、离开目送；拖动与撞边回弹具备眼睛惯性，空闲时偶发轻度微笑余韵，关闭所有气泡时仍可呈现无文字陪伴表现。
- **智能窗口避让与全屏零打扰**：实时感知前台窗口、全屏/游戏与勿扰状态，自动避让并暂停主动轮询与气泡；气泡支持通道权重仲裁（系统 > 插件 > 陪伴 > 氛围）与悬停阅读保护；支持多屏 DPI 热切换与副屏断开自动回位。

### 💬 陪伴聊天与分层加密记忆

- **双形态无边框聊天体验**：在灵动岛首页点击快捷聊天胶囊，即可在停靠位置融合展开紧凑聊天（宽高与圆角平滑过渡），也可通过右上角按钮弹出独立单聊窗或随时收回，切换时保留消息与草稿；支持全局快捷键 **`Alt+L`** 一键唤起。
- **微信式连续对话**：内置三点机器人吉祥物（表情实时同步灵动岛），支持 1.6 秒连发聚合、多气泡拟真拆条延迟发送（`|||` 分隔）、内联搜索（`Ctrl+F`）、引用/复制/撤回/重编、可拖拽调节高度的多行输入框及「拍一拍」互动。
- **零膨胀分层加密记忆（默认临时聊天）**：按人格独立授权开启 Windows DPAPI 加密历史（最近 100 轮热区 + 超 200 轮按月分片归档）、长期记忆、长对话压缩/滚动摘要、可选记忆建议与情感日记；检索基于纯 Rust 零依赖 **BM25 + 主题/情绪标签加权 + 时间衰减**，支持结构化记忆冲突消解。
- **私人约定与回访**：在聊天「记忆」中独立管理事项、可选鼓劲时间与回访时间（仅在聊天内展示，不与长期事实混淆，临时聊天暂停提醒，错过不补发鼓劲）。

### 🧩 桌面小组件与个性化主题中心

- **零 WebView 原生桌面小组件（默认关闭）**：挂载于 Windows `WorkerW` 桌面层，关闭即释放渲染与计时资源，全屏/游戏自动暂停。首批内置 **8 款组件**：
  - 艺术桌面时钟（极简大字 / 翻页双卡 / 玻璃胶囊）
  - 桌面音乐唱片卡片（同步歌名 / 歌手 / 专辑色与频谱律动）
  - 玻璃硬件仪表盘（CPU 与内存低频采样）
  - 极简倒数日与便签卡
  - 极简日历
  - 天气预报（复用现有天气服务）
  - 外设电量（复用已连接设备数据）
  - 待办事项（独立面板增删与勾选，主题包不携带个人待办）
- **原生桌面编辑模式**：进入后临时收起普通窗口，在当前显示器直接拖动、缩放、锁定组件，调整位置锚点、统一/单项材质与背景透明度；支持纯净预览、取消、保存（失败保留草稿）及默认避让灵动岛收起区域、Dock 栏、任务栏与其他组件（临时避让不覆盖原始位置）。
- **个性化主题中心（`.lumitheme`）**：
  - 内置 **液态极简白 / 黑曜暗夜 / 赛博霓虹 / 奶油森系 / macOS Studio** 五套桌面方案与 **「自定义主题」** 快照。
  - 支持按范围应用（设置中心配色 / 灵动岛配色 / Dock 材质 / 小组件配色）、单步「撤销上次应用」、套用官方主题后二次微调并一键「恢复默认」。
  - 支持导出与导入 `.lumitheme` 方案包（自动剔除个人隐私、待办与密钥）。
- **桌面微氛围与系统联动**：提供低功耗微氛围粒子（跟随天气 / 细雨 / 飘雪 / 樱花 / 萤火虫）、一键隐藏 Windows 原生桌面图标（关闭或退出自动 100% 恢复）与 07:00–19:00 自动昼夜深浅切换。

### 🎛️ 桌面效率与原生系统增强

- **Windows 任务栏原生增强**：遵循 **原生优先、按需增强、最小侵入、随时可逆** 原则。支持按桌面/普通窗口/最大化/搜索/全屏/悬停及明暗主题自动切换外观（自定义着色、渐变、壁纸取色），并提供多屏独立美化归属、智能隐藏、鼠标手势（滚轮调音量/切桌面/调亮度等）与任务栏信息小组件。
- **桌面音频频谱**：双窗频谱分析，支持锁定指定播放器（网易云音乐、QQ 音乐、Spotify、酷狗、主流浏览器等）或系统输出作为统一音源，提供轻柔/均衡/节奏三档律动、全屏自动暂停与电池省电模式。
- **多屏自适应 Dock 坞**：
  - 支持多显示器拓扑可视化布局、右键应用分组与跨栏编辑、自定义贴边提示条，以及双击优先唤醒已隐藏至系统托盘的主窗口。
  - **悬浮显示软件名称**（默认开启）：鼠标悬停图标时显示名称，移开隐藏，可按 Dock 单独开关。
  - **智能点击穿透**（默认开启）：允许点击空槽与图标间隙下方的桌面；按住 **`Alt`** 可拖动未锁定的 Dock。
  - **纯桌面图标避让**（默认关闭）：直接操作桌面 `SysListView32` 图标坐标，仅将重叠图标移至最近空闲网格，**不注册 AppBar、不修改系统工作区**，不影响窗口最大化、贴边分屏或桌面右键；关闭或退出时自动还原未被动过的图标。
  - **视觉质感增强**：支持 **统一图标玻璃底板（Squircle Glass Badge）** 与 **真·实时背景毛玻璃**（独立穿透背景窗裁剪 `ACCENT_ENABLE_BLURBEHIND`，叠加 Liquid Glass 边缘折射高光）。
- **内置效率面板**：
  - **多源兜底天气**：Open-Meteo 与 `wttr.in` 双源容错与多日预报；
  - **实时收件箱与验证码**：IMAP IDLE 长连接推送、富媒体邮件浏览、自定义过滤规则与验证码自动提取；
  - **AI 额度监控**：同屏对比多模型周期额度，支持 CLI 与 API 多数据源快捷刷新；
  - **无线外设电量**：自定义外设排序与电量状态一览。

### 🔌 Sidecar 模块化插件体系

Lumi 采用轻量主程序 + 独立 Sidecar 插件进程架构，内置可视化 **插件市场**（2 列卡片网格 + 居中详情弹窗、一键安装、下载进度条、自动更新与设置中心侧边栏原生嵌入），核心保持纯净稳定，丰富能力按需扩展：

| 插件 | ID | 当前版本 | 简介 |
| --- | --- | --- | --- |
| **摸鱼搭子** | `moyu-buddy` | `v1.0.6` | 本地摄像头防偷窥望风与一键老板键（内嵌 YuNet/SFace ONNX，不落盘不联网）；支持类 Face ID 录入、居中「档案中心」、无痕隐身/最小化/关闭、精准静音、兜底软件拉起、独立实时预览窗及灵动岛 7 种守护表情联动 |
| **碎银几两** | `salary` | `v2.2.0` | 灵动岛「收入」页与实时算薪计时器，支持双休/单休/大小周排班、午休扣除、单日加班覆写、带薪休息计时、目标里程碑与薪资隐私一键隐藏 |
| **光影随行** | `wallpaper` | `v3.0.1` | 独立壁纸管理窗口与壁纸亮度/色彩主题自动同步 |
| **消息捕手** | `notify` | `v2.0.1` | 系统通知聚合捕捉（含飞书、企微等适配）、隐私模式与灵动岛联动提醒 |
| **序曲** | `startup` | `v2.1.2` | 轻量级开机自启排队调度与注册表快照备份（面板按需创建，后台低占用） |
| **静界** | `netguard` | `v1.0.1` | 应用联网管控与防火墙管理，支持一键断网、临时放行倒计时与 GitHub 版本代查 |

### ⚙️ 独立设置中心、AI 调度与稳定性自愈

- **独立进程设置中心（`lumi-settings.exe`）**：基于自研 `aether-ui` 组件库（含「微光滴露」`SectionTabs` 与「磨砂光学键帽」`JellySegment`），与主程序 `lumi.exe` 完全解耦；默认窗口尺寸 `1420 × 860`，集中管理灵动岛、个性化、配置中心与拓展插件，支持未保存修改拦截与分模块恢复默认。
- **配置中心 · 快捷键与 AI 调度**：集中录制并校验全局快捷键；统一管理多渠道 API Key（按渠道隔离存储）、自定义 Base URL、在线模型拉取与连通性测试，内置免费额度获取教程，以及进程内 6 维度 AI 用量统计与 Token 预算护栏。
- **静默更新、高优先级自启与诊断自愈**：支持免限流在线版本检测、SHA-256 校验与静默升级重启；基于 Windows 计划任务的高优先级开机自启；内置无隐私本地滚动诊断日志（`diagnostics/lumi-diag.log`，256 KB 轮转）、崩溃日志（`diagnostics/crash.log`）、异常退出自愈守卫及 `scripts/windows/smoke_check.ps1` 巡检脚本。
- **Windows 系统标识**：主程序嵌入完整版本资源信息，在任务管理器、启动项、音量合成器等界面显示为 **Lumi 微光**。

---

## 🌐 网络代理

「设置中心 → 扩展与程序 → 程序 → 跟随 Windows 系统代理」默认开启。使用 Clash Verge 时，打开其「系统代理」即可，Lumi 不固定端口，是否走代理由分流规则决定。

天气、音乐和额度接口使用 Windows 自动代理；更新、插件市场、邮箱和子进程读取 Windows 手动 HTTP 代理，未配置时直连。仅设置 PAC 或 SOCKS 时，这些模块不保证使用代理。关闭全局开关后，邮箱恢复各账户的连接设置。已运行的插件需要重启以更新代理环境，独立第三方软件仍遵循自身设置。

---

## 🛠️ 技术栈

- **核心语言**：Rust（Edition 2024，Cargo Workspace 四层模块化架构）
- **界面框架**：Slint UI + 自研 Aether UI 组件库
- **系统集成**：Win32 API（`WorkerW` 桌面层、置顶与穿透、实时背景毛玻璃、多屏 DPI 感知、系统音频捕获、任务栏增强、`SysListView32` 图标避让、DPAPI 加密与计划任务）
- **扩展架构**：跨进程 Sidecar JSON-RPC 协议（`lumi-sdk` / `lumi-plugin-host`，支持 `panel.embed` 原生面板嵌入、`persona-binding` 与 `ambient-reaction` 扩展能力）

---

## 🚀 快速开始

### 环境要求

- **操作系统**：Windows 11（推荐 22H2 及以上版本，x64）
- **构建工具**（仅从源码编译时需要）：
  - Rust 工具链（`stable` 最新版，项目 `.cargo/config.toml` 默认启用 `rust-lld` 链接器）
  - MSVC 编译环境（Visual Studio Build Tools，含 Windows SDK / `rc.exe`）
  - Inno Setup 6（仅构建安装程序时需要）

### 安装与运行

1. **下载预编译版本（推荐）**
   前往 [Releases](https://github.com/a1755252380/Lumi/releases) 页面下载最新的免管理员安装器（`Lumi-Setup-*.exe`）完成安装即可；安装后在开始菜单、任务管理器等系统界面中均显示为 **Lumi 微光**。

2. **从源码构建**

   ```powershell
   # 克隆仓库
   git clone https://github.com/a1755252380/Lumi.git
   cd Lumi

   # 快速检查编译
   cargo check

   # 编译主程序与独立设置中心 Release 版本（或直接运行 build\build_release.bat）
   cargo build --release -p lumi -p lumi-settings -p lumi-taskbar-tap

   # 运行核心冒烟校验（可选 -MonitorMinutes 10 进行内存与句柄巡检）
   .\scripts\windows\smoke_check.ps1
   ```

   > 构建脚本提示：`build\build_release.bat` 支持日常快速编译（`release-fast`）与完整发版（`release`，`lto = "thin"` + `codegen-units = 16`）双模式；打包插件可使用 `scripts\pack_plugins.ps1` 或 `build\pack_plugins.bat`。

---

## 📁 项目结构概览

本项目采用「四层 Cargo Workspace + 轻量宿主注册中心」架构（详见 [docs/PROJECT_STRUCTURE.md](docs/PROJECT_STRUCTURE.md)）：

```text
Lumi/
├── src/                        # 主程序入口、Win32 宿主层、Runtime 注册中心及业务胶水模块
│   ├── host/                   # 窗口、托盘、热键、崩溃日志与面板宿主
│   ├── runtime/                # 模块契约与单点注册中心（registry.rs / app.rs）
│   ├── modules/                # chat、desktop_aesthetics、desktop_widgets、dock、island、mail、salary、taskbar、visualizer、workspace_panel
│   └── providers/              # bubble_ai、clipboard、mail、recent_files、weather
├── crates/
│   ├── foundation/             # 基础底座：aether-ui、lumi-core、lumi-render、lumi-sdk
│   ├── providers/              # 数据源与服务：lumi-audio、lumi-devices、lumi-mail、lumi-quota、lumi-weather、lumi-plugin-host
│   ├── modules/                # 桌面业务模块：lumi-island、lumi-visualizer、lumi-dock、lumi-taskbar
│   ├── apps/                   # 独立应用与组件：lumi-settings、lumi-taskbar-tap、aether-gallery
│   └── plugins/                # 官方 Sidecar 插件：plugin-moyu-buddy、plugin-salary、plugin-wallpaper、plugin-notify、plugin-startup、plugin-netguard
├── assets/                     # 图标、主题、协议与本地气泡词库资源
├── prototype/                  # 设置中心、Aether UI 与小组件编辑器 HTML/CSS/JS 交互原型
├── build/                      # Release/安装器/插件打包与脚本导入工具
├── installer/                  # Inno Setup 安装脚本（Lumi.iss）
├── scripts/                    # Windows 资源清单（app.rc / app.manifest）、打包与 smoke_check.ps1 巡检脚本
├── Releases/                   # 版本变更日志（CHANGELOG.md）
└── docs/                       # 架构、设计系统、组件、插件开发与测试规范文档
```

---

## 🗺️ 路线图 (Roadmap)

- [x] 灵动岛基础形态、三点表情微动画与桌面互动事件线
- [x] 智能窗口避让、勿扰收敛与多显示器支持
- [x] 底部实时音频频谱、多屏 Dock（含纯桌面图标避让与实时毛玻璃）与 Windows 原生任务栏增强
- [x] Aether UI 独立进程设置中心与 Sidecar 插件体系（含可视化插件市场）
- [x] 多样式气泡语言引擎、自定义语言人格、独立 AI 调度中心与 Token 预算护栏
- [x] 陪伴聊天窗口（`Alt+L` / 岛内融合展开）、DPAPI 分层加密记忆与人格陪伴 2.0（奇遇 / 共同经历 / 约定回访）
- [x] 原生零 WebView 桌面小组件（8 款）、编辑模式与个性化主题中心（`.lumitheme`）
- [x] 官方本地视觉守护插件「摸鱼搭子」（`plugin-moyu-buddy`）
- [ ] 更多自定义表情动画脚本与第三方主题/小组件创作能力
- [ ] 更丰富的第三方 Sidecar 插件生态与扩展能力

---

## 📚 相关文档

- [发布说明（主程序）](RELEASE_NOTES.md) · [发布说明（插件）](RELEASE_PLUGINS_NOTES.md) · [变更日志](Releases/CHANGELOG.md)
- [架构规范](docs/ARCHITECTURE.md) · [目录结构](docs/PROJECT_STRUCTURE.md) · [设计系统](docs/DESIGN_SYSTEM.md) · [组件库](docs/COMPONENTS.md)
- [插件架构](docs/PLUGIN_ARCHITECTURE.md) · [插件开发指南](docs/PLUGIN_DEVELOPMENT_GUIDE.md) · [测试规范](docs/TESTING.md) · [贡献流程](docs/CONTRIBUTING.md)

## 🤝 参与贡献

欢迎提交 Issue 反馈使用体验、提出新奇的小组件点子，或直接发起 Pull Request 一起完善 Lumi！开发规范与贡献流程请参阅 [AGENTS.md](AGENTS.md) 与 [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md)。

1. Fork 本仓库
2. 创建你的特性分支（`git checkout -b feature/amazing-plugin`）
3. 提交修改（`git commit -m 'feat: add amazing plugin'`）
4. 推送到分支（`git push origin feature/amazing-plugin`）
5. 提交 Pull Request
