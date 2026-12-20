# Lumi（微光）插件架构与实施计划

碎银几两继续由独立插件计算和保存配置。插件通过工资快照驱动搭子面板里的原生工资卡，点击工资卡可打开扩展中心的工资设置。

> 本文保留插件拆分的阶段方案和验收记录。当前源码以 [项目目录结构](PROJECT_STRUCTURE.md) 为准。当前独立插件包括碎银几两、消息捕手、序曲、静界和光影随行，天气、邮箱和 AI 额度由宿主内的实现提供。开发和打包流程见 [插件开发指南](PLUGIN_DEVELOPMENT_GUIDE.md)。

## 当前挂载与贴岛协议

当前仓库的独立插件位于 `crates/plugins/`。AI 额度仍由 `lumi-quota` 采集，灵动岛将其投影为通用 `Ring`。工资插件发布 `Metric`，宿主保留原工资交互。显式 `panel_tab` 由生效插槽动态生成，壁纸插件用该入口打开 Sidecar。Sidecar 声明 `sidecar-anchor` 后可接收宿主推送的锚点、DPI 和停靠方向。模板、生命周期及协议字段见 [插件开发指南](PLUGIN_DEVELOPMENT_GUIDE.md)。下文章节保留历史迁移计划。

### 设置中心侧边栏与配置容器

未声明 `settings-sidebar` 的插件在扩展中心按 `settings_schema` 配置项数量自动选择容器：配置项 `<= 8` 项使用右侧抽屉（Drawer），`> 8` 项使用居中 Modal 弹窗；设置中心全局 Modal 弹窗的最大宽度与最大高度上限均为设置中心整体尺寸的 90%。

序曲、静界、摸鱼搭子等通过 `settings-sidebar` 声明侧边栏独立页（不受上述 8 项抽屉/弹窗标准约束）。宿主从清单生成 `extensions.list` 的可选 `settings_sidebar` 元数据，设置中心按插件 ID 复用原生配置页（通过 `config.read` 和 `config.write` 持久化），且已融入侧边栏的插件不再在扩展中心提供配置抽屉或配置弹窗。带 `mode: "grid"` + `action: "open_panel"` 插槽的 Sidecar 管理面板通过 `extensions.embed_panel` → `panel.embed` 通知直接嵌入设置中心「管理面板」标签区，并与「参数配置」分段切换，同时保留灵动岛 `open_panel` 独立唤起能力。未声明的插件无需迁移。接入示例见[开发指南第 3.4 节](PLUGIN_DEVELOPMENT_GUIDE.md#34-设置中心侧边栏可选)。

## 1. 当前实现与目标边界

- 根 [Cargo.toml](../Cargo.toml) 同时声明 Workspace 成员与宿主依赖。经过存量拆分范围评估，Dock、Taskbar（含 TAP DLL）、Visualizer、Clipboard 与 Workspace Panel 保留在主程序基本盘内不再拆出；存量业务仅迁出 4 个无可见窗口的轻量数据插件（`plugin-weather`、`plugin-ai-quota`、`plugin-mail`、`plugin-salary`）与 1 个独立窗口 Sidecar 插件（`plugin-wallpaper`），后续新增功能再严格按插件化开发。
- [注册表](../src/runtime/registry.rs) 保留 Wallpaper provider（Phase 3 迁出）与 Workspace Panel feature；Mail provider、Mail feature 与 Quota/Mail 后台轮询服务在 Phase 2B 移除，由 `lumi-plugin-host` 托管独立可执行插件接管。设置中心 [Cargo.toml](../crates/apps/lumi-settings/Cargo.toml) 同步切断对 `lumi-quota` 与 `lumi-mail` 的静态依赖，并移除对应的旧设置页及硬编码的碎银几两设置页。
- 重构前的 `aether-plugin` 有四部分，保留的实现现位于 [lumi-plugin-host](../crates/providers/lumi-plugin-host)。`pipe_host.rs` 提供本地双向 Named Pipe、异步 I/O、限流和会话清理，反向指令目前只发给当前媒体所有者。`protocol.rs` 使用换行分帧的 JSON-RPC 2.0，处理媒体、Dock 小组件、灵动岛卡片和 Toast。`registry.rs` 扫描和监听主题/HID 资源包。`native_loader.rs` 按显式配置加载导出 `aether_plugin_v1` 的 DLL。现有协议见 [PLUGIN_SPEC.md](PLUGIN_SPEC.md)。
- [当前目录结构](PROJECT_STRUCTURE.md) 中，Clipboard 历史监听、Workspace Panel、Dock 拆分 TOML 持久化、Desktop Visualizer 与 Taskbar（含 TAP DLL）作为主程序基本盘继续留在宿主进程内，避免高频系统集成与桌面窗口联动的跨进程复杂度。

| 边界 | 目标 |
| --- | --- |
| 宿主静态编译 | `src/host/`、`src/runtime/`、`lumi-core`、`lumi-render` |
| 核心业务与桌面基本盘静态编译 | `lumi-audio`、`src/providers/audio.rs`、`src/providers/media.rs`、`src/providers/clipboard/`、`lumi-island`、`lumi-devices`、`lumi-dock`、`lumi-taskbar`（含 `lumi-taskbar-tap`）、`lumi-visualizer`、`src/modules/workspace_panel/`、`lumi-settings`。设置仍由 `lumi.exe --settings` 启动，可与常驻宿主分进程运行，共用宿主提供的扩展管理 API。 |
| 插件宿主静态编译 | 将 `crates/providers/aether-plugin/` 更名为 `crates/providers/lumi-plugin-host/`。管理可执行插件发现、信任、启动、会话、配置与更新。主题/HID 资源包继续使用原有注册和监听逻辑。 |
| 无可见窗口的轻量数据插件（存量 4 个） | `weather`（`plugin-weather`，Phase 2A 已完成）、`ai-quota`（`plugin-ai-quota`）、`mail`（`plugin-mail`）、`salary`（`plugin-salary`，碎银几两）。每个独立 `[[bin]]`，通过 SDK 向宿主推送标准 JSON，岛内由宿主控件渲染。 |
| 独立窗口 Sidecar 插件（存量 1 个，Phase 3） | `wallpaper`（`plugin-wallpaper`，合并原 `aether-wallpaper` provider 与 app）。独立 `[[bin]]`，负责自己的 HWND 与消息循环，订阅宿主的主题、避让和配置。 |
| 后续所有新功能 | 严格按插件化开发（归属 `crates/plugins/plugin-<id>/`），不再向主程序静态堆砌业务模块。 |

可执行插件统一放在 `crates/plugins/plugin-<id>/`，二进制命名 `plugin-<id>.exe`。存量迁出稳定 ID 为 `weather`、`ai-quota`、`mail`、`salary` 与 `wallpaper`。插件仍可作为 Workspace 成员独立构建。Phase 2B 验收要求 `cargo tree -p lumi -e normal,build` 中无 `lumi-quota`、`lumi-mail`，也不通过设置中心、岛或 SDK 间接引入；Phase 3 验收要求进一步移除 `aether-wallpaper` 与 `aether-wallpaper-app`。

轻量插件唯一的内部 crate 依赖是 `lumi-sdk`。轻量插件不引入 `lumi-render`、`lumi-core` 或 Slint，可使用 Win32、TLS、HTTP、IMAP 等业务所需的第三方 crate。

```mermaid
flowchart LR
    Settings["设置中心 · 扩展中心"] <-->|管理 IPC| Host["常驻宿主 · lumi-plugin-host"]
    Data["四个轻量数据插件 (weather/ai-quota/mail/salary)"] <-->|Named Pipe · 卡片、命令、配置| Host
    Windows["独立窗口 Sidecar (wallpaper 及后续窗口插件)"] <-->|Named Pipe · 主题、避让、配置、命令| Host
    Host -->|运行时事件与快照| Island["灵动岛 · 四类插槽"]
    Island -->|用户动作| Host
    Core["宿主基本盘：主题、屏幕、媒体、音频、Dock、Taskbar、Visualizer、Clipboard、Workspace"] --> Host
    Host --> Disk["APPDATA · plugins"]
```

## 2. SDK、协议与进程管理

在 `crates/foundation/lumi-sdk/` 提供协议 DTO、类型校验、Named Pipe 双向客户端和协商错误。SDK 与宿主内部的 `AppConfig`、`LumiEvent`、渲染对象隔离，由宿主适配 DTO，`src/runtime/` 只负责生命周期挂接和事件转发。

| 类型 | v1 建议字段和约束 |
| --- | --- |
| `Manifest` | `manifest_version`、`id`、`name`、`version`、`kind`（`data` / `window`）、相对路径 `entry`、支持的 `protocol` 版本范围、`capabilities`、`slots`、`settings_schema`。ID 采用小写 ASCII，拦截 Windows 保留名和大小写碰撞。按声明大小限制解析，入口须是安装版本内的普通 exe。 |
| `SlotSpec` | `id`、`mode`、`group`、`priority`、展示时长/TTL 上限、`template`、可选声明式动作 ID。分组和优先级由宿主审核并封顶。 |
| `SettingField` | `key`、`label`、`type`、默认值、是否必填、范围/枚举选项。基础类型覆盖开关、整数、数字、文本、枚举、密码引用和有界重复组。动作通过声明式 action ID 和有类型的请求/结果承载，覆盖授权、测试连接及账户管理。 |

保留现有 `lumi-plugin-v1` 媒体桥和脚本 API，并为受管插件启用独立端点。两套端点各自限流和授权。兼容端点的 Dock 小组件由宿主转发给 Dock sidecar，现有卡片经宿主适配进入调度器。原媒体桥回落到 WNP/SMTC 的行为保持。Phase 1 移除通用 DLL 加载器与启动调用，兼容解析旧 `native_enabled` / `native_library` 且显示迁移诊断，后续再清理旧字段。Taskbar TAP 只在 Taskbar sidecar 提供的现有系统集成范围内使用。

**受管协议。** 沿用 UTF-8、LF 分帧、JSON-RPC 2.0，初始每帧上限 64 KiB。双方可同时发起请求，各自维护待处理 ID 和超时。会话绑定主进程维护的 `plugin_id` 和启动代次，消息中的自报 ID 不授予权限。通知不等待回包，RPC 成功代表请求已接受或已完成，由每个方法固定语义。

| 方向 | 消息与语义 |
| --- | --- |
| 插件 → 宿主 | `plugin.hello` 协商协议和声明能力；加载初始快照后 `plugin.ready`；`slot.upsert` / `slot.remove` 提交已声明的 slot；`window.region` 发布本进程自有区域；经许可的 `wallpaper.applied` / `wallpaper.theme_hint`。 |
| 宿主 → 插件 | `host.snapshot` 首连/重连发送最新主题、显示器、避让区及配置 revision；`theme.changed`、`avoidance.changed`、`config.apply` 更新状态；`action.invoke` 转发用户动作；`plugin.ping` / `plugin.shutdown` 检查存活和请求退出。 |
| 设置进程 ↔ 常驻宿主 | 受控管理端点提供 `extensions.list`、`config.read`、`config.write`、启停、安装、更新、Reload 与状态订阅。设置进程断开不影响插件；常驻宿主不可用时展示离线和重连状态。 |

宿主将主题拆成可序列化颜色/模式，避让用显示器标识、DPI、屏幕物理像素矩形、来源和 revision，允许负坐标。聚合快照剔除已断开进程的区域，插件忽略自己的区域，版本倒序或重复的消息丢弃。Visualizer 订阅仅包含时间戳/序列号及频段值的有界音频快照，限制发送频率并合并旧帧。壁纸插件提交亮度或主题建议，宿主按用户覆盖、壁纸建议、系统默认的既有优先规则发布全局主题，并抑制回环。数据卡片的通用模板包括状态、进度、条目列表、短提示；列表分页，动作走已声明的 ID。初始快照和最大合法数据均须适配帧限制。

**生命周期。** 宿主预建进程专用的本地 pipe，限制到当前登录会话的显式 DACL，拒绝远程客户端；核验连接 PID 与启动的子进程句柄及会话信息。管理端点另行核验对端的登录会话和 Lumi 可执行文件路径。正式与 dev 入口均由宿主以标准用户身份直接启动。Phase 1 的开发插件在提升权限的宿主中拒绝启动。每插件维护单一进程和会话，受管子进程纳入 Job Object，验证宿主异常退出时能回收。失联即撤卡、撤避让区并令旧动作失效；异常退出按有上限的退避重启，连续故障后停止自动重启并显示原因。正常退出发 `plugin.shutdown`，同时等待确认及进程退出；超时上报，更新不得覆盖仍被占用的文件。读取、写入、检测和安装在后台完成，UI 线程只消费合并后的事件，命令队列保留退出/控制容量。进程隔离用于故障隔离，用户级插件仍可访问该用户可访问的资源。 [Named Pipe 权限](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights) · [客户端 PID](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-functions) · [Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects)

## 3. 灵动岛插槽

调度器位于静态编译的 `lumi-island`，由宿主传入时钟和用户策略。灵动岛继续管理布局、动画和点击。以 `(plugin_id, slot_id, item_id)` 去重，用会话代次和序列拒绝过期更新。内置音乐和设备状态使用保留区，插件只能占用开放组。配置禁用、断连、TTL 到期或撤回后重新计算布局。

| 类型 | 调度与恢复 |
| --- | --- |
| `exclusive` 互斥 | 每组显示一个有资格的候选。宿主优先级高者优先，同级保留当前项并按稳定顺序择候补。当前项失效后立即换下一项。 |
| `queued` 常驻队列轮播 | 对持续有效项轮转，按宿主限制的展示时长推进。更新原键时只换数据，保持排位和当前展示计时。支持用户关闭轮播或移除该插件的卡片。 |
| `preemptive` 高优抢占 | 短时暂盖可抢占组的当前内容，保留中断项的轮播位置和剩余时长。按宿主批准的优先级、时长上限和冷却限流；结束后恢复仍有效的项。重复上报有去重窗口，Toast 使用可重置的单次消失计时器。 |
| `grid` 展开态流式网格 | 展开才展示，按分组、用户顺序和稳定键布局，随可用宽度换行。卡片采用宿主模板，限制总量和内容尺寸，滚动时保持定位。收起后保留有效数据。 |

首批映射：Weather 使用 `exclusive` 和 `grid`，AI Quota 使用 `queued` 和 `grid`，Salary（碎银几两）使用 `metric` 模板，由搭子面板消费，Mail 移除独立收件箱浮窗：新验证码触发 `preemptive` 提醒并支持点击一键复制，展开态 `grid` 展示近期邮件并支持标记已读、忽略，动作通过 IPC 回调给插件。复制、标记已读、忽略等动作仅对当前可用会话发起。邮件正文与验证码默认不进入公开卡片、日志或诊断。

## 4. 扩展中心与配置迁移

设置中心一级侧栏由设置中心代码定义。「天气」「AI 额度」和「邮件」使用独立设置页，并继续通过宿主保存各自的配置。可选插件在「扩展中心」安装、配置和管理。灵动岛的展开页签顺序、静默态两侧图标及留空位置在「灵动岛外观」下编辑，保存到主配置文件。

`%APPDATA%\Lumi\plugins\<id>\config.json` 是插件配置的持久化来源。配置包络采用 `schema_version`、`revision`、`values`。扩展中心经管理 IPC 读写，常驻宿主是唯一写入者。JSON 先按 schema 校验并比较提交的 revision，落盘采用同目录临时文件替换，随后推送配置；冲突刷新后重试，运行态回报已应用、需重启或拒绝，明确区分保存成功与应用成功。插件自行持有的缓存、账号状态和密钥使用独立存储；密码字段持久化密钥引用，密钥不出现在通用配置快照与日志里。原有密钥需验证同 Windows 用户的权限和标识能复用，无法无损迁移的账户明确提示重新授权。

每插件独立迁移，先读取旧 `AppConfig`、Dock 拆分 TOML 及既有插件状态，生成候选 JSON 并校验；有效的独立配置优先。标记记录源和结果，重复启动保持幂等。兼容解析旧字段并保留原始备份，验证状态与功能后再停用旧写路径。切换期间每项业务仅允许一个实现持有轮询、账号会话、剪贴板历史或 HWND。回退使用最后可用的进程版本和相容配置。若新版本需升级配置结构，先基于原文件生成候选，试启动确认后提交，并保留回滚用的配置快照。常规更新保留 `config.json`。

## 5. 安装、原子更新与开发覆盖

建议目录布局

```text
%APPDATA%\Lumi\
  dev_plugins.json
  plugins\<id>\
    config.json
    active.json
    versions\<version>-<digest>\
      manifest.json
      plugin-<id>.exe
      ...包内资源、Taskbar TAP DLL（仅 Taskbar 包）
```

1. Phase 4 默认从 GitHub Releases 下载插件包，以静态 `registry.json` 作为索引，预留 Cloudflare R2 和国内镜像的多源兜底配置。同一版本切换镜像时沿用可信索引中的 SHA-256。比对可信来源提供的 SHA-256，复核清单、版本、协议、文件路径和包内容。拒绝目录穿越、绝对入口、重解析点、Windows 特殊路径以及超限包。摘要校验保证文件与可信摘要一致，发布者身份来自安装来源和发布授权。
2. 在目标卷的 `versions\<version>-<digest>.new\` 展开并验证，写入完成后重命名为不可变版本目录。宿主只从 `active.json` 选择正式版本，忽略暂存目录。每 ID 的安装、更新、Reload、写配置串行化。
3. 发送 `plugin.shutdown`，等退出并完成系统资源清理。Taskbar 额外等待 TAP 清理确认；若旧 DLL 仍被 Explorer 映射，保留旧目录并延后清理。无法确认恢复任务栏状态时，保留当前活动版本并显示更新失败。
4. 写入与目标同卷的 `active.json.new`，落盘后原子替换活动指针并保留旧指针。已有目标使用 Windows 单文件替换接口，首次安装走同卷创建。多文件包通过指针一次切换，避免 exe、manifest 和 DLL 混版。更新日志记录旧、新指针和事务阶段；恢复按实际文件和日志判断，包括替换接口可能返回的部分失败状态。 [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew)
5. 启动并等待新版本握手、配置应用及 `ready`，成功后提交，失败时原子恢复旧指针、恢复相容配置并重启旧版。保留最近可用版本；清理不可达暂存与过期版本时跳过正在使用或锁定的文件。

**开发覆盖。** 建议 `%APPDATA%\Lumi\dev_plugins.json` 由本地开发者维护，显式开发开关开启才读取。每条记录绑定 ID、该开发版本的清单路径与本地绝对 exe 路径，例如 `F:\AiProject\AetherBar\target\debug\plugin-weather.exe`。匹配 ID 时优先使用 dev 记录，允许开发独有插件；路径或清单失效时显示错误。开发配置独立写入 `%APPDATA%\Lumi\dev-plugin-config\<id>\config.json`，扩展中心明确标记「开发版」。Reload 重读映射、schema 和配置，先验证候选，再经 IPC 停止并等待旧实例退出，随后直接重启 debug exe，无需重启 AetherBar 或走安装流程。Windows 正在运行的 exe 可能锁住 Cargo 输出；扩展中心提供停止操作以支持「停止 → debug 构建 → Reload」。Phase 1～3 移除映射后重新扫描会停止并移除对应开发实例。Phase 4 支持移除覆盖后切回正式版本，正式包的更新使用独立生产事务。

## 6. Phase 1～4 实施清单

每项迁移先记录旧入口和期望行为，再走新旧互斥切换。各 Phase 单独验收，Phase 1 的回退基线为静态业务与旧媒体桥，通用 DLL 加载从 Phase 1 起退出支持。Phase 1～3 开发期仅通过 `dev_plugins.json` 加载本地插件。Phase 4 接入下载源与原子更新。命令在确认实施后执行。

### Phase 1 · SDK、插件宿主和开发闭环

- [x] 新增 `crates/foundation/lumi-sdk/`，在根 `Cargo.toml` 注册。冻结清单、表单、插槽 DTO 与协议主要版本、消息方向、错误码。加入正反向请求和坏帧的固定样本。
- [x] 重命名 `crates/providers/aether-plugin/`，迁移现有分帧、取消 I/O、限流与兼容会话；拆出受管会话与设置管理端点。保留主题/HID 注册表。清理 `native_loader.rs`、`src/providers/services.rs` 中的加载路径和对应依赖，兼容读取旧配置。
- [x] 在宿主实现发现、校验、进程监管、握手、退出、状态与启动代次。通过 `src/runtime/` 统一挂接，`src/host/` 提供设置进程接入。用测试 fixture 跑满九个受管会话，同时验证旧媒体桥仍能收发及回落。
- [x] 接入 `dev_plugins.json` 和扩展中心固定一级入口。修改 `crates/apps/lumi-settings/src/{model,controller,pages}.rs` 与 `ui/main.slint`。先验收列表、诊断、启停和 Reload；用 fixture 验证最小表单的配置保存、重启恢复和回包。
- [ ] 完整验收：`cargo check -p lumi`、`cargo test -p lumi-sdk -p lumi-plugin-host` 通过。Windows 双向 IPC 测试覆盖不兼容版本、未授权客户端、碎片/超长帧、限流、慢客户端、崩溃重启、宿主退出回收和 dev 切换。现有音乐控制、媒体源回落、主题/HID 热更新通过回归。

已验证 SDK 与宿主定向测试，覆盖九个同时连接的开发实例、管理端点授权、配置与版本冲突、Reload、优雅退出、进程崩溃恢复与 Job Object 回收。既有媒体桥和资源包测试通过。扩展中心桌面点击验收及完整媒体场景回归待独立执行。

### Phase 2 · 四类插槽、动态配置和四个轻量数据插件

Phase 2A 落地插槽、动态表单和 `crates/plugins/plugin-weather/`。Phase 2B 仅迁出其余 3 个存量轻量数据插件：`crates/plugins/plugin-ai-quota/`、`crates/plugins/plugin-mail/`、`crates/plugins/plugin-salary/`（碎银几两）；Dock、Taskbar（含 TAP DLL）、Visualizer、Clipboard 与 Workspace Panel 保留在主程序基本盘内不再拆出。每个插件独立配置写入 `%APPDATA%\\Lumi\\dev-plugin-config\\<id>\\config.json`，宿主首次发现旧配置时按旧 JSON、活跃 TOML 的顺序自动导入，已有插件配置优先。

- [x] 在 `crates/modules/lumi-island/` 增加确定性插槽调度，在 `src/modules/island/{mod,scene}.rs` 接收宿主快照和派发操作。用可注入时钟验证四类布局、抢占恢复、同键更新、公平轮转、断线撤卡和 TTL；旧卡片兼容接入。
- [x] 扩展中心二级设置页按清单渲染开关、滑块、数字、文本、下拉框和重复组，接通宿主持久化及 IPC 在线应用。将 `src/providers/weather/` 迁为首个无可见窗口的独立 bin（`plugin-weather`）。
- [x] Phase 2B · 迁出 `crates/plugins/plugin-ai-quota/`：迁移原 `lumi-quota` 逻辑，仅依赖 `lumi-sdk` 及必要第三方库，声明 `queued` 与 `grid` 插槽及 `settings_schema`，实现旧配置自动迁移，从主程序 `Cargo.toml`、`src/providers/`、`src/runtime/registry.rs` 与 `lumi-settings` 移除静态依赖与旧设置页。
- [x] Phase 2B · 迁出 `crates/plugins/plugin-mail/`：迁移原 `lumi-mail` 与 `src/providers/mail/`，移除独立 `src/modules/mail/` 收件箱浮窗；验证码走 `preemptive` 抢占插槽（点击一键复制），近期邮件走 `grid` 插槽（标记已读/忽略经 IPC Action 回调）；实现旧配置自动迁移，从主程序与 `lumi-settings` 彻底解耦。
- [x] Phase 2B · 迁出 `crates/plugins/plugin-salary/`（碎银几两）：将灵动岛与设置中心中的工资实时计算、薪资与工时配置逻辑迁出为独立轻量数据插件，声明搭子面板消费的 `salary` 快照及薪资、工时等 `settings_schema`，实现旧配置自动迁移，由 `lumi-island` 渲染旧版工资卡片与互动。
- [x] Phase 2B 验收：更新 `examples/dev_plugins.json` 补齐 `weather`、`ai-quota`、`mail`、`salary` 四个插件映射；运行 `cargo check --workspace` 与全量 `cargo test --workspace`（0 失败）；验证 `cargo tree -p lumi -e normal,build` 无 `lumi-quota`、`lumi-mail`。

### Phase 3 · 独立窗口 Sidecar（Wallpaper）

存量窗口模块中仅将 Wallpaper 迁出为独立窗口 Sidecar 插件 `crates/plugins/plugin-wallpaper/`；Dock、Taskbar（含 TAP DLL）、Visualizer、Workspace Panel 继续作为主程序基本盘运行。

- [x] 冻结主题、避让、显示器与窗口命令 DTO。在 `src/host/`、`src/runtime/` 与 `src/modules/island/avoidance.rs` 复用宿主的主题和显示器来源，验证重连、负坐标、多 DPI、乱序和环路。
- [x] 合并 `crates/providers/aether-wallpaper/`、`src/providers/wallpaper/` 与 `crates/apps/aether-wallpaper/` 为 `crates/plugins/plugin-wallpaper/`。以同一个侧车接管面板、壁纸应用、Wallpaper Engine 联动、音乐静音和主题提示。`--wallpaper`、托盘和设置入口转发给宿主；须兼容未启动时的激活。
- [x] 原生验收后移除静态 Wallpaper 适配器、主循环分支、根包依赖和旧配置写路径。验收：`cargo check --workspace`、受影响 crate 定向测试、`cargo tree -p lumi -e normal,build` 无 `aether-wallpaper` 与 `aether-wallpaper-app`，完成多屏、DPI 切换、独立崩溃与停用清理回归。

### Phase 4 · 安装更新、打包、故障恢复和最终切换

- [x] 在宿主接入受信安装源、SHA-256 校验、`.new` 暂存、原子目录切换（`.bak` 备份）、配置保留、故障自动回滚与卸载。扩展中心接入「已安装 / 插件市场」双 Tab，支持版本对比、一键安装/更新/卸载与状态气泡提示；单元测试覆盖 SHA-256 校验失败拒绝安装、更新保留 `config.json`、切换失败自动回滚与多源兜底。
- [x] `scripts/pack_plugins.ps1` 为 5 个官方插件生成独立 `.zip` 和 `dist/plugins/registry.json`。基础版随包提供天气、AI 额度和邮件。宿主为当前用户补齐缺少的内置功能，并保留已安装版本与配置。这三项在设置中心各自的页面启用、关闭和配置，碎银几两和壁纸继续通过插件市场安装。
- [x] 清理已迁出模块的旧静态入口与旧 crate，同步 `PROJECT_STRUCTURE.md` 与 `PLUGIN_ARCHITECTURE.md`。
- [x] 最终验收：`cargo check --workspace` 与 `cargo test --workspace`（0 警告、0 失败）通过；`cargo tree -p lumi -e normal,build` 无 5 个已迁出业务插件；执行 `codegraph index`。Release 构建由用户运行 `build_release.bat`。

## 7. 架构决策

| 决策 | 采用理由与代价 |
| --- | --- |
| 独立 exe 和版本化 IPC | 宿主、插件独立更新，减少单插件崩溃影响。代价是新增进程和跨进程状态同步，用生命周期监管、协议协商和有界消息控制开销。 |
| 新受管端点与既有 v1 桥并行 | 保留媒体与脚本使用场景，插件管理可以使用单独授权。代价是维护协议适配及两套端点回归。 |
| 固定一级导航与通用表单 | 扩展入口稳定且宿主可统一验证输入，现有 Mail/Quota 复杂操作需要声明式动作和模板。优先用真实账户流验证覆盖程度。 |
| 版本目录与单文件原子切换 | 多文件包统一生效，可恢复至上一兼容版本。代价是额外磁盘空间、更新日志及延迟清理。 |
