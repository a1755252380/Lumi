# Lumi（微光）插件架构

碎银几两继续由独立插件计算和保存配置。插件通过工资快照驱动搭子面板里的原生工资卡，点击工资卡可打开扩展中心的工资设置。

> 当前接入以[功能归属](../development/ARCHITECTURE.md)、[项目结构](../development/PROJECT_STRUCTURE.md)、[扩展安全](EXTENSIONS.md)和[开发指南](PLUGIN_DEVELOPMENT_GUIDE.md)为准。下方阶段方案用于追溯历史决策。

## 当前宿主与插件边界

- [宿主注册表](../../src/runtime/registry.rs) 包含天气、邮箱、聊天、工作区、桌面外观、小组件和歌词等模块。邮箱和额度仍由宿主侧实现提供，[设置中心](../../crates/apps/lumi-settings/Cargo.toml)保留对应依赖。
- 独立插件由 `lumi-plugin-host` 托管，按清单声明能力，经 SDK 和受管 IPC 交互。工作区成员见 [Cargo.toml](../../Cargo.toml)，发行范围见[打包脚本](../../scripts/pack_plugins.ps1)。
- 先根据所需能力选择插件类型，再选择展示方式。宿主原生面板可由插件提供数据，插件是否需要自建窗口另行判断。

## 当前挂载与贴岛协议

当前仓库的独立插件位于 `crates/plugins/`。AI 额度仍由 `lumi-quota` 采集，灵动岛将其投影为通用 `Ring`。工资插件发布 `Metric`，宿主保留原工资交互。显式 `panel_tab` 由生效插槽动态生成，壁纸插件用该入口打开 Sidecar。Sidecar 声明 `sidecar-anchor` 后可接收宿主推送的锚点、DPI 和停靠方向。模板、生命周期及协议字段见 [插件开发指南](PLUGIN_DEVELOPMENT_GUIDE.md)。

### 设置中心侧边栏与配置容器

未声明 `settings-sidebar` 的插件在扩展中心按 `settings_schema` 配置项数量自动选择容器：配置项 `<= 8` 项使用右侧抽屉（Drawer），`> 8` 项使用居中 Modal 弹窗；设置中心全局 Modal 弹窗的最大宽度与最大高度上限均为设置中心整体尺寸的 90%。

序曲、静界、摸鱼搭子等通过 `settings-sidebar` 声明侧边栏独立页（不受上述 8 项抽屉/弹窗标准约束）。宿主从清单生成 `extensions.list` 的可选 `settings_sidebar` 元数据，设置中心按插件 ID 复用原生配置页（通过 `config.read` 和 `config.write` 持久化），且已融入侧边栏的插件不再在扩展中心提供配置抽屉或配置弹窗。带 `mode: "grid"` + `action: "open_panel"` 插槽的 Sidecar 管理面板通过 `extensions.embed_panel` → `panel.embed` 通知直接嵌入设置中心「管理面板」标签区，并与「参数配置」分段切换，同时保留灵动岛 `open_panel` 独立唤起能力。未声明的插件无需迁移。接入示例见[开发指南第 3.4 节](PLUGIN_DEVELOPMENT_GUIDE.md#34-设置中心侧边栏可选)。

## 历史附录 · 早期拆分方案

以下第 1 至 6 节记录早期设计，阶段编号、迁移目标、历史路径和旧验收条件仅供追溯。现行协议和开发流程见[插件开发指南](PLUGIN_DEVELOPMENT_GUIDE.md)。

### 1. 原迁移目标

当时曾计划把天气、邮箱和额度迁到独立进程并统一后续新功能的插件路径，后续保留了宿主模块和独立插件两条接入方式。旧方案还评估了媒体桥兼容、独立版本更新和多个插件共用宿主面板的代价。

### 2. SDK、协议与进程管理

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

### 3. 灵动岛插槽

调度器位于静态编译的 `lumi-island`，由宿主传入时钟和用户策略。灵动岛继续管理布局、动画和点击。以 `(plugin_id, slot_id, item_id)` 去重，用会话代次和序列拒绝过期更新。内置音乐和设备状态使用保留区，插件只能占用开放组。配置禁用、断连、TTL 到期或撤回后重新计算布局。

| 类型 | 调度与恢复 |
| --- | --- |
| `exclusive` 互斥 | 每组显示一个有资格的候选。宿主优先级高者优先，同级保留当前项并按稳定顺序择候补。当前项失效后立即换下一项。 |
| `queued` 常驻队列轮播 | 对持续有效项轮转，按宿主限制的展示时长推进。更新原键时只换数据，保持排位和当前展示计时。支持用户关闭轮播或移除该插件的卡片。 |
| `preemptive` 高优抢占 | 短时暂盖可抢占组的当前内容，保留中断项的轮播位置和剩余时长。按宿主批准的优先级、时长上限和冷却限流；结束后恢复仍有效的项。重复上报有去重窗口，Toast 使用可重置的单次消失计时器。 |
| `grid` 展开态流式网格 | 展开才展示，按分组、用户顺序和稳定键布局，随可用宽度换行。卡片采用宿主模板，限制总量和内容尺寸，滚动时保持定位。收起后保留有效数据。 |

首批映射：Weather 使用 `exclusive` 和 `grid`，AI Quota 使用 `queued` 和 `grid`，Salary（碎银几两）使用 `metric` 模板，由搭子面板消费，Mail 移除独立收件箱浮窗：新验证码触发 `preemptive` 提醒并支持点击一键复制，展开态 `grid` 展示近期邮件并支持标记已读、忽略，动作通过 IPC 回调给插件。复制、标记已读、忽略等动作仅对当前可用会话发起。邮件正文与验证码默认不进入公开卡片、日志或诊断。

### 4. 扩展中心与配置迁移

设置中心一级侧栏由设置中心代码定义。「天气」「AI 额度」和「邮件」使用独立设置页，并继续通过宿主保存各自的配置。可选插件在「扩展中心」安装、配置和管理。灵动岛的展开页签顺序、静默态两侧图标及留空位置在「灵动岛外观」下编辑，保存到主配置文件。

`%APPDATA%\Lumi\plugins\<id>\config.json` 是插件配置的持久化来源。配置包络采用 `schema_version`、`revision`、`values`。扩展中心经管理 IPC 读写，常驻宿主是唯一写入者。JSON 先按 schema 校验并比较提交的 revision，落盘采用同目录临时文件替换，随后推送配置；冲突刷新后重试，运行态回报已应用、需重启或拒绝，明确区分保存成功与应用成功。插件自行持有的缓存、账号状态和密钥使用独立存储；密码字段持久化密钥引用，密钥不出现在通用配置快照与日志里。原有密钥需验证同 Windows 用户的权限和标识能复用，无法无损迁移的账户明确提示重新授权。

每插件独立迁移，先读取旧 `AppConfig`、Dock 拆分 TOML 及既有插件状态，生成候选 JSON 并校验；有效的独立配置优先。标记记录源和结果，重复启动保持幂等。兼容解析旧字段并保留原始备份，验证状态与功能后再停用旧写路径。切换期间每项业务仅允许一个实现持有轮询、账号会话、剪贴板历史或 HWND。回退使用最后可用的进程版本和相容配置。若新版本需升级配置结构，先基于原文件生成候选，试启动确认后提交，并保留回滚用的配置快照。常规更新保留 `config.json`。

### 5. 安装、原子更新与开发覆盖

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

### 6. 架构决策

| 决策 | 采用理由与代价 |
| --- | --- |
| 独立 exe 和版本化 IPC | 宿主、插件独立更新，减少单插件崩溃影响。代价是新增进程和跨进程状态同步，用生命周期监管、协议协商和有界消息控制开销。 |
| 新受管端点与既有 v1 桥并行 | 保留媒体与脚本使用场景，插件管理可以使用单独授权。代价是维护协议适配及两套端点回归。 |
| 固定一级导航与通用表单 | 扩展入口稳定且宿主可统一验证输入，现有 Mail/Quota 复杂操作需要声明式动作和模板。优先用真实账户流验证覆盖程度。 |
| 版本目录与单文件原子切换 | 多文件包统一生效，可恢复至上一兼容版本。代价是额外磁盘空间、更新日志及延迟清理。 |
