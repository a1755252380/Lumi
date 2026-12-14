# Lumi（微光）项目目录结构说明

[Aether UI](AETHER_UI.md) 的独立组件包位于 `crates/foundation/aether-ui`，交互展示程序位于 `crates/apps/aether-gallery`，展示程序不参与宿主运行时注册。

设置中心按职责拆分。ui/main.slint 负责导航和页面，ui/feedback.slint 管理根层浮窗，ui/overlays.slint 保留专用抽屉表单、日志与更新内容。src/panel_overlay.rs 串行转发插件浮层请求和回答，src/extensions.rs 负责面板嵌入与配置请求。通用控件统一从 aether-ui/ui/index.slint 导出。

本项目采用 **「四层 Cargo Workspace + 轻量宿主注册中心」** 的模块化架构，兼顾大型子系统的增量编译速度与新功能的「粘贴即接入」开发效率。

---

## 一、顶层目录总览

```text
AetherBar/
├── Cargo.toml                 # Workspace 根配置（声明 4 层子 crate 与根包依赖）
├── Cargo.lock                 # Workspace 锁定依赖
├── build.rs                   # Cargo 自动调用的主程序构建入口
├── README.md                  # 构建入口与文档导航
├── AGENTS.md                  # 开发协作规范
├── build/                     # 双击执行的构建与工具入口
│   ├── build_release.bat      # Release 主程序
│   ├── build_installer.bat    # Inno Setup 安装包
│   ├── pack_plugins.bat       # 插件 ZIP 和商店索引
│   └── import_emoji_script.bat # 表情脚本导入
├── unlock_codegraph.bat       # CodeGraph 锁冲突一键解锁脚本
├── src/                       # 主程序入口、Win32 宿主、模块化运行时与粘贴接入区
├── crates/                    # 按 4 个架构层级组织的子 Crate 集合
├── assets/                    # 内置图标、HID 协议和主题
├── config/                    # 运行时配置、Dock 配置、歌词缓存与诊断日志
├── docs/                      # 架构、设计、接入指南、协议和里程碑
├── examples/                  # 外部插件示例脚本与开发插件映射
├── installer/                # Inno Setup 安装器定义
└── scripts/
    ├── pack_plugins.ps1       # 打包五个官方插件并生成 registry.json
    ├── plugin_versions.ps1    # 插件版本计算
    ├── import_emoji_script.ps1 # 表情脚本导入实现
    ├── Test-M0.ps1 … Test-M4.ps1
    └── windows/              # app.rc、app.manifest、build_rc.rs
```

`target/` 是 Cargo 构建输出，`dist/` 存放打包产物。Windows MSVC 构建由根目录的 `build.rs` 调用 SDK 的 `rc.exe`，从 `scripts/windows/` 读取清单和资源声明。

项目品牌图标统一引用 [AetherBar 玻璃图标包](../assets/Lumi_Glass_Icons/README.txt)。主程序、托盘和 Slint 界面分别引用图标包中的对应资源，安装器复用主程序图标，安装向导使用 `inno_setup/` 中的多尺寸 BMP。

---

## 二、根包 `src/` 目录结构（宿主 + 运行时 + 粘贴接入区）

```text
src/
├── main.rs                    # 分发 --settings、--mail 或单实例启动主宿主
│
├── host/                      # Win32 宿主基础设施（稳定底座，一般无需改动）
│   ├── mod.rs                 # 统一重导出
│   ├── instance.rs            # 单实例互斥锁与重复启动激活广播
│   ├── window.rs              # 隐藏宿主窗口（Host）、WM_APP 消息与定时器常量、EventSink
│   ├── hooks.rs               # WinEventHook（前台/窗口位置）、MouseHook、HoverRegion
│   ├── hotkeys.rs             # 全局快捷键注册与分发
│   ├── monitor.rs             # 多显示器查找与 DPI 辅助
│   ├── config_store.rs        # 配置文件防抖保存、打开配置目录/设置中心
│   ├── panels.rs              # 宿主浮窗管理
│   ├── tray.rs                # 系统托盘图标与右键菜单
│   └── autostart.rs           # 开机自启注册表管理
│
├── runtime/                   # 模块化接入引擎（解耦主循环与具体业务）
│   ├── mod.rs
│   ├── traits.rs              # 统一模块契约：ProviderModule / FeatureModule / ModuleAction
│   ├── context.rs             # 共享上下文 RuntimeContext（host HWND、config、config_path、events）
│   ├── registry.rs            # ★ 唯一模块注册清单 ModuleRegistry::build_default()
│   └── app.rs                 # 主消息循环与帧调度（自动驱动所有已注册模块）
│
├── providers/                 # ★ 核心数据源与后台服务编排（不画 UI）
│   ├── mod.rs
│   ├── audio.rs               # WASAPI Loopback 频谱采集封装、音频端点切换与滚轮调音
│   ├── media.rs               # 歌词异步查询与外部媒体桥接状态（BridgeConnection / MediaSource）
│   ├── clipboard/             # 剪贴板历史
│   ├── mail/                  # 邮件后台服务接入
│   ├── weather/               # 天气数据源
│   └── services.rs            # 统一后台服务编排（SMTC / WNP / Devices / PluginHost）
│
└── modules/                   # ★ 桌面基本盘业务模块（保留在主程序内）
    ├── mod.rs
    ├── island/                # 灵动岛宿主场景与拖拽交互（mod.rs / scene.rs）
    ├── visualizer/            # 桌面音乐频谱宿主托管与拖拽定位（mod.rs）
    ├── dock/                  # 桌面 Dock 栏适配器（mod.rs）
    ├── taskbar/               # 透明任务栏适配器（mod.rs）
    ├── mail/                  # 收件箱与灵动岛邮件功能
    └── workspace_panel/       # 工作区浮窗
```

---

## 三、`crates/` 四层结构与独立插件

`foundation` 提供公共底座，`providers` 和 `modules` 提供可复用能力。根包负责组装，`apps` 提供通过命令行参数打开的 Slint 工具窗口与独立 DLL。

```text
crates/
├── foundation/                # 第 1 层：稳定底座（所有上层均可依赖）
│   ├── lumi-core/           # AppConfig、LumiEvent、Spring 物理、Theme、Avoidance、Secrets、IPC
│   ├── lumi-render/         # D2D/D3D11/DComp 渲染画布、OverlayWindow、FrameTimer
│   └── lumi-sdk/            # 托管插件清单、协议和 Named Pipe 客户端
│
├── providers/                 # 第 2 层：核心数据源与插件宿主
│   ├── lumi-audio/          # Core Audio 端点枚举、默认设备切换、WASAPI Loopback 与 FFT 频谱
│   ├── lumi-devices/        # 无线外设电量（AirPods / Bluetooth PnP / USB HID / 声明式协议）
│   ├── lumi-mail/           # 邮箱连接、收件箱数据和验证码提取
│   ├── lumi-quota/          # AI 额度采集和本地数据源
│   └── lumi-plugin-host/    # 媒体桥、插件进程管理、商店拉取/SHA-256 校验/原子更新与资源包注册表
│
├── modules/                   # 第 3 层：桌面基本盘渲染库
│   ├── lumi-island/         # 灵动岛状态机、四类插槽调度、三点机器人、D2D 绘制、SMTC、WNP 与歌词
│   ├── lumi-visualizer/     # 无边框底部频谱与 WorkerW 桌面背景挂载
│   ├── lumi-dock/           # 七种 Dock 容器样式、图标提取缓存、Shell 启动与小组件
│   └── lumi-taskbar/        # 透明任务栏状态机、SWCA 效果与 Win11 TAP 桥接
│
├── apps/                      # 第 4 层：工具 UI 与任务栏注入 DLL
│   ├── lumi-settings/       # Slint 设置中心与扩展中心/插件市场（lumi.exe --settings）
│   └── lumi-taskbar-tap/    # Win11 任务栏外观注入 cdylib DLL
└── plugins/                   # 独立可执行插件
    ├── plugin-netguard/       # 静界，提供应用联网管理
    ├── plugin-notify/         # 消息捕手，推送即时消息通知
    ├── plugin-startup/        # 序曲，提供设置侧边栏入口和独立管理面板
    ├── plugin-salary/         # 碎银几两插件，向搭子面板推送工资快照
    └── plugin-wallpaper/      # 光影随行独立窗口 Sidecar 插件
```

---

## 四、相关文档索引

- [项目 README](../README.md) 包含开发命令和完整文档索引。
- [模块接入指南](MODULE_GUIDE.md) 包含 `ProviderModule` 和 `FeatureModule` 示例。
- [插件开发指南](PLUGIN_DEVELOPMENT_GUIDE.md) 说明独立插件的开发、联调与打包。
- [协作规范](../AGENTS.md) 说明构建分工和 CodeGraph 维护流程。
