# Lumi（微光）

**Lumi（微光）** 是一只安静趴在屏幕边缘的桌面小生命。它基于 **Rust + Slint + Win32 原生 API** 构建，将灵动岛陪伴与状态交互、Windows 原生任务栏增强、桌面音频频谱、多屏 Dock 坞与可扩展的 Sidecar 插件体系融为一体。

它不追求喧宾夺主，而是像屏幕边缘一抹会呼吸的微光——在你需要时眨眨眼递上天气、验证码、AI 额度、音乐律动或工作进度；在你专注、勿扰或有全屏窗口遮挡时，又会聪明地避让、隐身，保持极低的资源占用。

## 🌟 核心特性

### 🏝️ 灵动岛与桌面陪伴

- **动态表情与互动事件线**：内置灵动的三点表情与微动画，响应摸头、长按、轻戳、拖岛物理回弹、锁屏重逢、快速切屏、晃动窗口、退格连按、大写锁定等日常桌面互动。
- **无缝话泡与三级气泡语言引擎**：支持侧翼共生胶囊、Telegram 无缝对话泡、Linear 极简流光条、空气感隐形弹幕（OS 级鼠标穿透）及「智能双轨」路由；结合 **L1 本地词库引擎**、**L2 AI 异步补货池** 与 **L3 稀有节点实时生成**（超时无缝降级 L1），默认关闭、按需开启。
- **语言人格与本地互动记忆**：内置微光、小夜、布丁、阿零、豆包五种预设，支持新建/编辑/导入导出自定义人格、AI 生成人格与试聊、从微信聊天记录导入创建人格，并可选开启按人格隔离的本地互动记忆与插件人格绑定。
- **智能窗口避让与隐私守护**：实时感知前台窗口、全屏与勿扰状态，自动平滑避让主工作区并抑制主动打扰；原生 Slint + Win32 渲染兼顾亚克力/玻璃拟态质感与低资源占用。

### 🎛️ 桌面效率与原生系统增强

- **Windows 任务栏原生增强**：遵循**原生优先、最小侵入、随时可逆**原则。支持按桌面/普通窗口/最大化/搜索/全屏/悬停及明暗主题自动切换外观（自定义着色、渐变、壁纸取色），并提供智能隐藏、鼠标手势（滚轮调音量/切桌面/调亮度等）与任务栏信息小组件。
- **桌面音频频谱**：双窗频谱分析，支持锁定指定播放器（网易云音乐、QQ 音乐、Spotify、酷狗、主流浏览器等）或系统输出作为统一音源，提供轻柔/均衡/节奏三档律动、全屏自动暂停与电池省电模式。
- **多屏自适应 Dock 坞**：支持多显示器拓扑可视化布局、右键应用分组与跨栏编辑、自定义贴边边缘提示条，以及双击优先唤醒已隐藏至系统托盘的主窗口。
  - 默认开启「悬浮显示软件名称」。鼠标移到应用图标上时显示自定义名称，未命名时使用快捷方式或程序文件名。移开后隐藏。可按 Dock 单独关闭，旁边的「显示图标文件名」控制常驻文字。
  - 桌面图标被遮挡时，在设置中心选择对应的 Dock，打开「停靠位置与可见性」。默认开启的「智能点击穿透」允许点击空槽和图标间隙。需要移动未锁定的 Dock 时，按住 Alt 拖动。关闭穿透可恢复从空白处直接拖动。
  - 如果桌面图标与 Dock 应用重叠，可将 Dock 贴边，再开启「桌面图标避让」（默认关闭）。Lumi 使用 [Windows AppBar](https://learn.microsoft.com/windows/win32/shell/application-desktop-toolbars) 按 Dock 尺寸和边距预留该屏幕的一整侧。最大化窗口也会让出空间。自动收起时保留预留，避免桌面频繁重排。
  - 切换到悬浮、关闭避让、停用 Dock 或退出 Lumi 会释放预留。图标的排列和恢复由资源管理器管理，Lumi 不修改或保存单个图标的坐标。
- **内置效率面板**：
  - **多源兜底天气**：Open-Meteo 与 `wttr.in` 双源容错与多日预报；
  - **实时收件箱与验证码**：IMAP IDLE 长连接推送、富媒体邮件浏览、自定义过滤规则与验证码自动提取；
  - **AI 额度监控**：同屏对比多模型周期额度，支持 CLI 与 API 多数据源快捷刷新；
  - **无线外设电量**：自定义外设排序与电量状态一览。

### 🧩 Sidecar 模块化插件体系

Lumi 采用轻量主程序 + 独立 Sidecar 插件进程架构，内置可视化**插件商店**（支持一键安装、实时下载进度条、自动更新与设置中心侧边栏原生面板集成），核心保持纯净稳定，丰富能力按需扩展：

- **碎银几两（`salary`）**：实时摸鱼算薪计时器，支持节假日排班、午休扣除与月度统计。
- **光影随行（`wallpaper`）**：壁纸管理与色彩/主题联动同步。
- **消息捕手（`notify`）**：系统通知聚合捕捉与灵动岛联动提醒。
- **序曲（`startup`）**：轻量级开机自启排队调度与注册表快照备份。
- **静界（`netguard`）**：应用联网管控与防火墙管理，支持临时放行倒计时与后台拦截提醒。

### ⚙️ 统一设置中心与 AI 调度

- **Aether UI 设置中心**：基于自研 `aether-ui` 组件库，集中管理灵动岛、任务栏、频谱、Dock、邮箱、AI 额度、外观与扩展插件，支持未保存修改拦截与分模块恢复默认。
- **独立 AI 调度中心**：统一管理多渠道 API Key（按渠道隔离存储）、自定义 Base URL、在线模型拉取与连通性测试，可为气泡补货、实时气泡与人格生成分别指派渠道。
- **静默更新与高优先级自启**：支持免限流在线版本检测、SHA-256 校验与静默升级重启；提供基于 Windows 计划任务的高优先级开机自启，以及异常崩溃诊断日志（`diagnostics/crash.log`）。

## 🌐 网络代理

「设置中心 → 扩展与程序 → 程序 → 跟随 Windows 系统代理」默认开启。使用 Clash Verge 时，打开它的「系统代理」即可，Lumi 不固定端口。是否使用代理节点由 Clash 的分流规则决定。

天气、音乐和额度接口使用 Windows 自动代理。更新、插件商店、邮箱和子进程读取 Windows 手动 HTTP 代理，未配置时直连。仅设置 PAC 或 SOCKS 时，这些模块不保证使用代理。关闭全局开关后，邮箱恢复各账户的连接设置。已运行的插件需要重启以更新代理环境，独立第三方软件仍遵循自身设置。

## 🛠️ 技术栈

- **核心语言**：Rust（Edition 2024，Cargo Workspace 四层模块化架构）
- **界面框架**：Slint UI + 自研 Aether UI 组件库
- **系统集成**：Win32 API（窗口置顶与穿透、多屏 DPI 感知、系统音频捕获、任务栏增强、托盘驻留与计划任务）
- **扩展架构**：跨进程 Sidecar JSON-RPC 协议（`lumi-sdk` / `lumi-plugin-host`，解耦核心渲染与业务插件）

## 🚀 快速开始

### 环境要求

- **操作系统**：Windows 11（推荐 22H2 及以上版本，x64）
- **构建工具**（仅从源码编译时需要）：
  - Rust 工具链（`stable` 最新版）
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

   # 编译 Release 版本（或直接运行 build\build_release.bat）
   cargo build --release
   ```

## 📁 项目结构概览

本项目采用「四层 Cargo Workspace + 轻量宿主注册中心」架构（详见 [docs/PROJECT_STRUCTURE.md](docs/PROJECT_STRUCTURE.md)）：

```text
Lumi/
├── src/                        # 主程序入口、Win32 宿主层与 Runtime 注册中心
├── crates/
│   ├── foundation/             # 基础底座：aether-ui、lumi-core、lumi-render、lumi-sdk
│   ├── providers/              # 数据源与服务：audio、devices、mail、quota、weather、plugin-host
│   ├── modules/                # 桌面业务模块：lumi-island、lumi-visualizer、lumi-dock、lumi-taskbar
│   ├── apps/                   # 应用与组件：lumi-settings、lumi-taskbar-tap、aether-gallery
│   └── plugins/                # 官方 Sidecar 插件：salary、wallpaper、notify、startup、netguard
├── assets/                     # 图标、主题、协议与本地气泡词库资源
├── installer/                  # Inno Setup 安装脚本（Lumi.iss）
├── scripts/                    # Windows 资源清单（app.rc / app.manifest）与构建辅助脚本
└── docs/                       # 架构、设计系统、插件开发与测试规范文档
```

## 🗺️ 路线图 (Roadmap)

- [x] 灵动岛基础形态、三点表情微动画与桌面互动事件线
- [x] 智能窗口避让、勿扰收敛与多显示器支持
- [x] 底部实时音频频谱、多屏 Dock 与 Windows 原生任务栏增强
- [x] Aether UI 统一设置中心与 Sidecar 插件体系（含可视化插件商店）
- [x] 多样式气泡语言引擎、自定义语言人格与独立 AI 调度中心
- [ ] 更多自定义表情动画脚本与玻璃拟态主题预设
- [ ] 更丰富的第三方 Sidecar 插件生态与扩展能力

## 🤝 参与贡献

欢迎提交 Issue 反馈使用体验、提出新奇的小组件点子，或直接发起 Pull Request 一起完善 Lumi！开发规范与贡献流程请参阅 [AGENTS.md](AGENTS.md) 与 [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md)。

1. Fork 本仓库
2. 创建你的特性分支（`git checkout -b feature/amazing-plugin`）
3. 提交修改（`git commit -m 'feat: add amazing plugin'`）
4. 推送到分支（`git push origin feature/amazing-plugin`）
5. 提交 Pull Request
