# Lumi（微光）插件开发教程与接口规范

Slint Sidecar 可选用 [Aether UI 组件包](AETHER_UI.md) 作为构建依赖。Drawer、Modal 和 LoadingOverlay 统一覆盖整个窗口。嵌入面板可通过 [面板浮层协议](#面板浮层协议) 请求宿主显示。轻量数据插件无需引入 UI。

本文档面向后续所有新功能开发，定义 Lumi（微光）插件的**目录与文件规范**、**`manifest.json` 契约**、**SDK 与 IPC 接口规范**、**本地联调与打包发布流程**。

> 本文覆盖独立可执行插件。当前仓库提供碎银几两数据插件、光影随行和序曲等 Sidecar 示例。宿主模块的目录与接入规则见 [项目目录结构](PROJECT_STRUCTURE.md) 和 [模块接入指南](MODULE_GUIDE.md)。

---

## 1. 插件分类与选型

| 类型 | `manifest.kind` | 适用场景 | 内部依赖限制 | 官方参考实现 |
| --- | --- | --- | --- | --- |
| **轻量数据插件** | `"data"` | 无可见窗口，后台采集/计算数据并推送到灵动岛插槽 | 仅依赖 `lumi-sdk`（禁止引入 `lumi-core`、`lumi-render` 或 GUI 框架） | `plugin-salary` |
| **独立窗口 Sidecar 插件** | `"sidecar"`（或 `"window"`） | 需要独立 UI 窗口（如 Slint/Win32 面板）且与主程序双向联动 | 运行时内部依赖为 `lumi-sdk`，构建时可引入 `aether-ui`（可自行引入 `slint`、Win32 等第三方库） | `plugin-wallpaper` |

---

## 2. 目录结构与文件规范

### 2.1 源码目录布局

所有官方/内置开发的插件统一放在 `crates/plugins/plugin-<id>/`，并在根 `Cargo.toml` 的 `[workspace].members` 中登记（**禁止**加入根 `[dependencies]`）。插件自身 `Cargo.toml` 中对 SDK 的依赖路径固定为 `lumi-sdk = { path = "../../foundation/lumi-sdk" }`（若通过 [build/import_plugin.bat](../build/import_plugin.bat) 导入源码包会自动修正路径并完成登记）：

```text
crates/plugins/plugin-<id>/
├── Cargo.toml           # 独立 [[bin]]，name = "plugin-<id>"
├── manifest.json        # 插件清单（必须位于插件根目录）
├── build.rs             # 可选（仅 Sidecar 使用 Slint 编译 UI 时需要）
├── ui/                  # 可选（Sidecar 的 .slint 界面文件）
├── assets/              # 可选（随插件包分发的静态资源）
└── src/
    └── main.rs          # 入口（建议顶部加 #![windows_subsystem = "windows"] 隐藏控制台黑框）
```

### 2.2 命名与路径强制约束

宿主（`lumi-plugin-host`）与 SDK（`lumi-sdk`）在加载和校验阶段会强制检查以下规则，违反将被拒绝启动或拒绝安装：

1. **插件 ID (`id`)**：
   - 仅允许小写 ASCII 字母、数字、`-`、`_`，长度 `1..=64`，必须以字母或数字开头。
   - 禁止 Windows 保留名（`con`、`prn`、`aux`、`nul`、`com0`..`com9`、`lpt0`..`lpt9`）。
2. **可执行文件命名 (`entry`)**：
   - 必须为相对路径且文件名严格等于 **`plugin-<id>.exe`**（例如 `id = "pomodoro"` → `entry = "plugin-pomodoro.exe"`）。
   - 不允许目录穿越（`..`）、绝对路径或空格/点号结尾。
3. **发布压缩包（`.zip`）结构规范**：
   - 命名格式：`<id>-v<version>-x86_64-pc-windows-msvc.zip`。
   - **压缩包根目录必须直接平铺** `manifest.json`、`plugin-<id>.exe` 与可选的 `assets/`，**不能多套一层文件夹**。
   - **严禁将 `config.json` 打入压缩包**（解压器也会显式跳过包内 `config.json`，防止覆盖用户配置）。

### 2.3 运行时数据目录

宿主在握手后的 `host.snapshot` 中会下发 `data_dir`：
- **正式安装插件**：`%APPDATA%\Lumi\plugins\<id>\`（配置位于 `config.json`，缓存/状态文件建议写入 `lumi_sdk::storage` 提供的目录）。
- **开发覆盖插件**：`%APPDATA%\Lumi\dev-plugin-config\<id>\`（与正式版隔离，互不干扰）。

---

### 2.4 插件网络代理

宿主在启动插件时按「跟随 Windows 系统代理」设置构建独立的进程环境。启用且存在 Windows 手动 HTTP 代理时，宿主写入 `HTTP_PROXY`、`HTTPS_PROXY` 和 `ALL_PROXY`，并通过 `NO_PROXY` 标记本机回环地址。否则清除这四个继承值。代理切换后请重新启动插件。

插件应选用支持环境代理的客户端。例如 ureq 2 使用 `.try_proxy_from_env(true)`。访问本地服务时请确认客户端支持回环地址排除。插件自行创建的原始套接字不会自动走代理。

## 3. `manifest.json` 规范

`manifest.json` 采用 `#[serde(deny_unknown_fields)]` 校验（上限 32 KiB），同时所有扩展展示字段与 `PluginIconSpec` 均标注 `#[serde(default)]`，保证 100% 兼容历史旧版 `manifest.json`。

### 3.1 顶层字段

```json
{
  "manifest_version": 1,
  "id": "wallpaper",
  "name": "光影随行",
  "version": "3.1.0",
  "kind": "sidecar",
  "runtime": "Sidecar",
  "entry": "plugin-wallpaper.exe",
  "icon": {
    "key": "layers",
    "file": "assets/icon.png",
    "accent": "#6366F1"
  },
  "summary": "独立壁纸管理与 Wallpaper Engine 联动控制。",
  "description": "独立壁纸管理窗口，支持本地静态/动态壁纸切换，深度对接 Wallpaper Engine 播放控制。",
  "highlights": [
    "支持本地壁纸库与 Wallpaper Engine 统一管理",
    "根据当前壁纸明暗自动同步 Lumi 主题色",
    "独立窗口进程，不阻塞主程序渲染"
  ],
  "latest_change": "新增动态壁纸帧率自适应与休眠暂停机制",
  "protocol": { "min": 1, "max": 1 },
  "capabilities": ["sidecar-anchor", "surface-panel-tab"],
  "slots": [ ... ],
  "settings_schema": [ ... ]
}
```

- `manifest_version`：当前固定为 `1`。
- `protocol`：`{ "min": 1, "max": 1 }`（当前协议版本 `lumi_sdk::PROTOCOL_VERSION = 1`）。
- `capabilities`：可选能力声明（最多 32 项，每项须符合 `valid_id`），如天气插件使用 `["ambient-reaction"]` 以允许触发机器人环境表情。
- **插件市场展示元数据（全部可选，带 `#[serde(default)]`）**：
  - `runtime`：展示用运行形态标签（如 `"Sidecar"` / `"Data"` / `"Window"`），上限 32 字节。
  - `icon`：双阶段图标描述对象 `PluginIconSpec`：
    - `key`：阶段一内置矢量图标占位 key（支持 `layers`、`coins`、`message`、`shield`、`zap`、`orbit`，其余回退至通用方格图标）。
    - `file`：插件包内相对图标路径（如 `"assets/icon.png"`，仅 `manifest.json` 使用，禁止绝对路径或 `..` 穿越）。
    - `url`：阶段二远程图标地址（仅 `registry.json` 由 `scripts/pack_plugins.ps1` 自动提取并注入）。
    - `sha256`：可选远程图标 SHA-256 完整性校验值。
    - `accent`：图标容器微光强调色（十六进制 `#RRGGBB`，如 `"#6366F1"`）。
  - `summary`：市场卡片精简摘要（1–2 行，上限 256 字节）。
  - `description`：详情弹窗完整简介（上限 1024 字节）。
  - `highlights`：详情弹窗核心亮点列表（建议 3 条，上限 8 条，单条 ≤ 160 字节）。
  - `latest_change`：当前版本最新变更摘要（单行，上限 256 字节）。

### 3.1.1 双阶段图标渲染与 `PluginIconBox`

设置中心「扩展中心」插件市场卡片（`40×40`）与详情弹窗（`48×48`）统一复用 Aether UI 的 `PluginIconBox` 组件（`crates/foundation/aether-ui/ui/PluginIconBox.slint`）：

1. **阶段一（秒开兜底）**：使用 `icon.key` 与 `icon.accent` 即时渲染内置矢量图标，无阻塞 IO。
2. **阶段二（自定义图命中）**：通过 `lumi_sdk::resolve_local_icon_path` 依次解析已安装插件包内 `icon.file` 或本地缓存目录 `%APPDATA%\Lumi\cache\plugin-icons\<id>-<version>.<ext>`，命中后直接渲染自定义图片。

### 3.1.2 `registry.json` 索引与打包

`scripts/pack_plugins.ps1` 自动从各插件 `manifest.json` 读取 `runtime`、`icon`、`summary`、`description`、`highlights`、`latest_change`，计算 `.zip` 体积（`size_bytes`）与 SHA-256；若包内存在 `icon.file`，脚本会将其复制至 `dist/plugins/icons/<id>-<version>.<ext>` 并向 `registry.json` 注入 `icon.url` 与 `icon.sha256`。GitHub 工作流 `.github/workflows/release-plugins.yml` 会一并上传图标资源并同步至 `Lumi-plugins` 仓库。

### 3.2 插槽声明（`slots`）

最多声明 32 个插槽，`id` 须在插件内唯一：

| 字段 | 类型 | 说明与限制 |
| --- | --- | --- |
| `id` | `string` | 插槽 ID（符合 `valid_id`） |
| `mode` | `enum` | `"exclusive"`（互斥）/ `"queued"`（常驻轮播）/ `"preemptive"`（高优抢占）/ `"grid"`（展开态网格） |
| `group` | `string` | 调度分组名（符合 `valid_id`） |
| `priority` | `i16` | 优先级（可选，默认 `0`，数值越高越优先） |
| `surface` | `enum?` | `notch_compact`、`notch_popup`、`notch_side`、`companion_ring`、`companion_feed`、`panel_tab` |
| `tab_title` | `string?` | 仅用于显式 `panel_tab`。非空、最多 16 字符，无控制字符。缺省显示 `group` |
| `template` | `enum` | `status`、`progress`、`list`、`notice`、`badge`、`feed_item`、`metric`、`ring` |
| `duration_ms` | `u32?` | `queued` 轮播展示时长（毫秒，必须 > 0） |
| `ttl_ms` | `u32?` | `preemptive` 抢占/自动过期时长（毫秒，必须 > 0） |
| `action` | `string?` | 卡片主点击动作 ID（符合 `valid_id`，点击卡片时经 `action.invoke` 回调插件） |
| `extra_actions` | `array` | 最多 2 个附加按钮：`[{ "id": "next", "label": "下一张" }]`（`label` 最多 6 个字符，无控制字符） |

省略 `surface` 时，`preemptive` 走弹窗，`grid` 继续进入宿主扩展网格，其他模式走收起态插槽。显式 `notch_side` 和 `panel_tab` 分别需要 `surface-notch-side`、`surface-panel-tab`。

显式 `panel_tab` 按插件 ID 和 `group` 生成独立 Tab。同组插槽应使用相同的 `tab_title`。组内有生效卡片时出现 Tab，最后一张卡片撤回、过期或会话停止时移除。旧版工资包的 `salary` 模板仍可读取，新发布使用 `metric`。

### 3.3 动态设置表单（`settings_schema`）

设置中心的「扩展中心」会根据 `settings_schema` 自动渲染二级设置页并负责持久化与下发，无需修改 `lumi-settings` 代码。最多 32 个字段，嵌套深度不超过 2 层。

| `type` | 适用值类型 | 支持约束 | 渲染控件 |
| --- | --- | --- | --- |
| `"boolean"` | `bool` | `default` | 开关按钮 |
| `"integer"` | `i64` / `u64` | `min`、`max`、`default` | 数字输入框 |
| `"number"` | `f64` | `min`、`max`、`default` | 小数输入框 |
| `"slider"` | `f64`（按步长对齐） | 必填 `min`、`max`、`step`、`default`（步数 `1..=10000`） | 滑块 |
| `"text"` | `string` | `max_length`（`1..=4096`）、`default` | 文本输入框 |
| `"enum"` | `string` | `options`（最多 32 项）、`default` | 下拉选择框 |
| `"secret_ref"` | `string` | **禁止**声明 `default`；仅允许字母数字及 `-_: .`（最多 256 字符） | 密码/密钥引用框 |
| `"rgb"` | `[u8, u8, u8]` | 3 元素数组 | JSON 数组输入 |
| `"group"` | `array<object>` | `fields`（子字段数组）、`max_items`（`1..=32`）、`default` | JSON 数组输入 |

> **注意**：滑块控件保存后 JSON 中可能是浮点数（如 `300.0`），插件在反序列化为整数类型（`u32`）前建议做一次浮点取整归一化。

#### 配置容器呈现规范（抽屉 / Modal 弹窗 / 侧边栏）

- **未启用侧边栏模式（未声明 `settings-sidebar`）的插件**：
  - 配置项 **未超过 8 项（`<= 8` 项）**：可使用扩展中心右侧 **抽屉（Drawer）** 呈现配置表单。
  - 配置项 **超过 8 项（`> 8` 项）**：使用居中 **Modal 弹窗** 呈现配置表单（避免窄抽屉内长表单拥挤与文字截断）。
- **启用侧边栏模式（声明 `settings-sidebar`）的插件**：不按上述 8 项抽屉/弹窗标准设计，统一在设置中心左侧「拓展」侧边栏独立页中承载配置与管理面板。
- **全局 Modal 弹窗尺寸上限**：设置中心内所有 Modal 弹窗的最大宽度与最大高度上限均为设置中心整体窗口尺寸的 **90%**；超出高度时弹窗内部滚动，标题栏与底部操作按钮（取消 / 恢复默认 / 保存配置）始终可达。

### 3.4 设置中心侧边栏（可选）

需要独立配置页时，在插件清单的 `capabilities` 数组中追加 `settings-sidebar`，保留已有能力。宿主从已加载的清单发现入口，设置中心使用插件 `id` 区分页面，以 `name` 为导航文字，并支持通过可选字段 `sidebar_icon` 自定义侧边栏图标（24×24 坐标系 SVG Path 字符串，上限 512 字节，仅允许数字与标准 SVG 路径指令，自动跟随深浅主题与选中强调色；省略时默认显示四宫格图标）。无需修改宿主路由或分配页面编号。

只有配置项的插件可使用以下清单片段。把字段合并到现有清单中。

```json
{
  "capabilities": ["settings-sidebar"],
  "sidebar_icon": "M 12 3 L 19 6 V 12 C 19 16.5 16 19.5 12 21 C 8 19.5 5 16.5 5 12 V 6 Z",
  "settings_schema": [
    { "key": "enabled", "label": "启用功能", "type": "boolean", "default": true }
  ]
}
```

设置中心在右侧用原生 Slint 表单显示 `settings_schema`，并与宿主共用配置校验、保存和恢复默认值流程。请先点「保存配置」再离开页面；停止插件后仍可保存设置，下次启动读取。

> **重要约束（不再具备配置抽屉 / 弹窗）**：插件开启 `settings-sidebar` 融入侧边栏后，不受「配置项 ≤ 8 项用抽屉、> 8 项用 Modal 弹窗」的标准约束；扩展中心（「已安装」与「插件市场」列表）将**隐藏该插件的「配置」按钮并禁用配置抽屉/弹窗**，所有配置与管理操作统一在侧边栏独立页中完成。

#### 带嵌入式管理面板的 Sidecar 插件

[序曲清单](../crates/plugins/plugin-startup/manifest.json) 同时声明了 `sidecar-anchor` 和 `settings-sidebar`。下面仅展示与管理面板接入相关的字段：

```json
{
  "capabilities": ["sidecar-anchor", "settings-sidebar"],
  "slots": [
    {
      "id": "manager_entry",
      "mode": "grid",
      "group": "startup",
      "priority": 20,
      "template": "status",
      "action": "open_panel"
    }
  ]
}
```

1. **顶部标签切换**：宿主按清单顺序选取第一个 `mode: "grid"` 且主动作是 `open_panel` 的插槽。存在该插槽时，设置中心在该插件独立页顶部展示 **「管理面板」 / 「参数配置」** 分段标签（默认进入「管理面板」），不再显示独立的「打开管理面板 ↗」弹窗按钮。
2. **宿主原生嵌入协议（`panel.embed`）**：当用户停留在「管理面板」页且插件处于 `running` 状态、设置中心可见且无弹窗/遮罩覆盖时，设置中心通过管理端 `extensions.embed_panel` 向插件推送 `lumi_sdk::rpc::PANEL_EMBED`（`panel.embed`）通知，参数为 `lumi_sdk::rpc::PanelEmbed`（包含 `parent_hwnd`、`x`、`y`、`width`、`height`、`visible`、`dark_mode`、`accent_index`，坐标和尺寸为内容区物理像素，右侧/底部已预留窗口缩放边框）。切到「参数配置」、切页、打开弹窗、最小化或关闭设置中心时，宿主发送 `visible: false, parent_hwnd: 0` 通知插件脱离并隐藏。
   - **强制约束**：插件侧**必须直接使用 `serde_json::from_value::<lumi_sdk::rpc::PanelEmbed>(msg.params)` 反序列化**，禁止手写自定义结构体，以保证对宿主后续新增可选字段（自带 `#[serde(default)]`）向后兼容。
3. **Sidecar 嵌入实现规范**（参考 [序曲主循环](../crates/plugins/plugin-startup/src/main.rs) 与 [manager.slint](../crates/plugins/plugin-startup/ui/manager.slint)）：
   - **无边框与视觉融合**：管理面板窗口必须声明 `no-frame: true`，同步 `dark_mode` 与 `accent_index`（`0..=3` 对应紫罗兰 `#9380ED` / 晴空蓝 `#5B9BF8` / 薄荷绿 `#4CC38A` / 琥珀金 `#E5A055`），采用与设置中心一致的 Design Tokens（`MiSans` 字体、画布 `#141519/#EEF0F5`、卡片 `#202128/#F8F9FC`、圆角 `15px`、`QuietButton` / `JellyToggle` 风格控件），嵌入态隐藏自定义标题栏。
   - **Win32 挂载与脱离**：收到 `visible == true && parent_hwnd != 0` 时，先校验 `IsWindow(parent_hwnd)`；若 `HWND` 已存在，**先**清除 `WS_POPUP | WS_CAPTION | WS_DLGFRAME | WS_THICKFRAME | WS_BORDER | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX` 并设置 `WS_CHILD | WS_CLIPSIBLINGS` 后 `SetParent` 到宿主，再仅在 `!win.window().is_visible()` 时调用 Slint `win.show()` 激活渲染表面（避免闪出顶层窗口），并在 `show()` 后再次校验无边框子窗口样式，随后调用 `SetWindowPos`、`win.window().set_size(...)` 与 `request_redraw()`。收到 `visible == false || parent_hwnd == 0` 或 `plugin.shutdown` 时，必须先 `ShowWindow(SW_HIDE)` 并 `SetParent(child, 0)` 脱离宿主，**恢复原样式时务必清除 `WS_VISIBLE` 位（`orig & !(WS_VISIBLE as isize)`）**再调用 `win.hide()`，防止脱离瞬间闪出空白顶层窗口框，同时避免设置中心关闭时级联销毁插件窗口。
   - **兼容灵动岛唤起**：插件仍需持续用 `slot.upsert` 发布该插槽卡片并处理 `action.invoke`（`open_panel`）。若面板当前已嵌入可见设置中心，收到 `open_panel` 时前置宿主窗口；否则以无边框独立窗口展示（带自定义标题栏拖动与关闭按钮）。
4. **未运行与移除兜底**：插件未运行时，「管理面板」页显示引导卡片并提供「启动插件」按钮；参数配置页仍可随时编辑保存。清单既无设置字段也无上述面板插槽时，宿主不提供空入口；卸载或移除声明后，侧边栏入口自动消失，若正在查看该页则自动返回扩展中心。

`settings-sidebar` 仅提供配置导航与受控内容区嵌入，不授予额外系统权限；插件不能指定宿主路由或任意执行宿主命令。`settings-sidebar` 与灵动岛的 `panel_tab`、贴岛定位的 `sidecar-anchor` 可独立组合使用。

---

## 4. SDK 与接口规范

### 4.1 通信协议（JSON-RPC 2.0 over Named Pipe）

- 传输层：UTF-8 编码、`\n`（LF）分帧的 JSON-RPC 2.0，单帧上限 **64 KiB**（`lumi_sdk::MAX_FRAME`），限流 120 帧/秒。
- 宿主启动插件时自动通过命令行参数传入专用 Named Pipe 路径，插件调用 `Client::from_host_args("<id>")` 即可完成连接、握手（`plugin.hello`）并接收初始快照（`client.snapshot: HostSnapshot`）。

#### 双向 RPC 方法一览与 SDK 常量导出位置

> **注意常量所在模块**：
> - `lumi_sdk::rpc` 导出 `HELLO`、`READY`、`SNAPSHOT`、`PING`（不是 `PLUGIN_PING`）、`SHUTDOWN`（不是 `PLUGIN_SHUTDOWN`）、`CONFIG_APPLY`、`SIDECAR_ANCHOR`、`PANEL_EMBED`、`THEME_CHANGED`、`MEDIA_STATE`、`WALLPAPER_THEME_HINT`、`WALLPAPER_APPLIED`。
> - `lumi_sdk::slots` 导出 `SLOT_UPSERT`、`SLOT_REMOVE`、`ACTION_INVOKE`、`SlotAddress { slot_id, item_id }`（无 `::new()`）、`SlotUpdate { address, content, reaction }`。
> - `lumi_sdk::Client` 提供公共字段 `snapshot`，以及 `ready()`、`request()`、`notify()`、`receive(timeout)`（超时返回 `io::ErrorKind::TimedOut` / `WouldBlock`）、`reply(id, result)`、`reject(id, code, message)`（无 `initial_snapshot()`、`recv_timeout()`、`reply_error()`）。

| 方向 | 方法名 (`lumi_sdk::rpc` / `slots`) | 类型 | 语义 |
| --- | --- | --- | --- |
| 插件 → 宿主 | `plugin.hello` | Request | SDK 自动发送，协商协议版本 |
| 插件 → 宿主 | `plugin.ready` | Request | 初始化完成后上报就绪 |
| 插件 → 宿主 | `slot.upsert` | Notify | 新增或更新已声明的插槽卡片（`SlotUpdate`） |
| 插件 → 宿主 | `slot.remove` | Notify | 撤回指定插槽卡片（`SlotAddress`） |
| 插件 → 宿主 | `wallpaper.theme_hint` | Notify | Sidecar 上报壁纸主题建议（`ThemeHint { light: Option<bool> }`） |
| 插件 → 宿主 | `wallpaper.applied` | Notify | Sidecar 上报壁纸切换事件（触发主程序主题同步与 Toast） |
| 宿主 → 插件 | `host.snapshot` | Notify | 首次握手后下发初始 `PluginConfig` 与 `data_dir` |
| 宿主 → 插件 | `plugin.ping` | Request | 心跳保活（每 5 秒），插件必须回复 `Value::Null` |
| 宿主 → 插件 | `config.apply` | Request | 用户在扩展中心或插件独立配置页保存新配置后下发；若 `revision > current` 须生效并回复 `Null`，校验失败回复 `-32602` |
| 宿主 → 插件 | `action.invoke` | Request | 用户点击灵动岛卡片或按钮时触发（`SlotAction { address, action }`） |
| 宿主 → 插件 | `sidecar.anchor` | Notify | 仅发送给声明 `sidecar-anchor` 的 Sidecar。参数为 `{ bounds: [left, top, right, bottom], dpi, edge }` 或 `null` |
| 宿主 → 插件 | `panel.embed` | Notify | 设置中心请求嵌入、缩放或脱离 Sidecar 管理面板。参数为 `PanelEmbed { parent_hwnd, x, y, width, height, visible, dark_mode, accent_index }` |
| 宿主 → 插件 | `theme.changed` | Notify | 主程序主题变化广播（`ThemeChanged { light: bool }`） |
| 宿主 → 插件 | `media.state` | Notify | 主程序媒体播放状态变化广播（`MediaState { playing: bool }`） |
| 宿主 → 插件 | `plugin.shutdown` | Request | 优雅退出请求（更新/卸载/停止/主程序退出时发送），**必须在 2 秒内回复 `Null` 并退出进程**，否则宿主强制结束 |

#### Sidecar 人格绑定（可选）

仅 kind 为 sidecar 且 capabilities 包含 `persona-binding` 的插件可使用。用户在「灵动岛 → 气泡与语言」开启共享后，所有声明该能力并主动订阅的 Sidecar 均能获得各自的绑定标识。默认关闭。SDK 类型位于 `lumi_sdk::rpc::PersonaBinding`。

| 方向 | 方法 | 约定 |
|---|---|---|
| 插件 → 宿主 | `persona.current` | ready 后发送带 id 的请求，params 为 null。成功返回当前绑定并订阅本连接后续变化 |
| 宿主 → 插件 | `persona.changed` | 通知的 params 与上面结果同型，只传最新状态，重连须重新请求 |

```json
{"jsonrpc":"2.0","id":12,"method":"persona.current","params":null}
{"jsonrpc":"2.0","id":12,"result":{"binding":null,"revision":0}}
```

- 开启后 binding 是 64 位十六进制字符串，按插件 ID 和当前人格 ID 分区。revision 只在当前宿主运行期间用于判变，同一人格修改对话人设会更新 revision。不得以 revision 为历史主键。
- 关闭或撤回后为 null 和 0，必须解除旧绑定并丢弃旧在途结果。未授权时不要把 null 当作跨用户共享的会话键。断开连接后订阅自动结束。
- 能力缺失返回 -32003，非空参数返回 -32602。不能传入其他插件 ID 或要求读取其他人格。旧宿主报告未知方法时停用绑定功能。
- 绑定可关联历史，已知预设可能被识别。绑定不提供授权、插件真实性保证或密钥访问。协议不传递人设原文、称呼、模型配置、Skill、聊天记录或凭据。当前未开放模型代理及桌面交互控制。

### 4.2 插槽内容模板与长度限制（`SlotContent`）

宿主会严格校验每个 `slot.upsert` 的 `SlotContent`，超限或包含控制字符会被拒绝（建议使用 `lumi_sdk::data_plugin::preview(text, limit)` 清洗文本）：

- `title` 或徽标的 `label` 非空且最多 64 字符。
- `SlotContent::Status { title, detail }`：`template == "status"`，`detail <= 192` 字符。
- `SlotContent::Progress { title, detail, fraction }`：`template == "progress"`，`detail <= 192` 字符，`fraction` 在 `0.0..=1.0`。
- `SlotContent::List { title, items }`：`template == "list"`，`items.len() <= 4`，每行 `<= 96` 字符。
- `SlotContent::Notice { title, detail }`：`template == "notice"`，`detail <= 192` 字符（配合 `preemptive` 使用）。
- `SlotContent::Metric` 对应 `metric`。包含有限数值 `value`、最多 16 字符的 `unit`、最多 128 字符的 `detail`。可提供 `rate: { value, interval_seconds }` 和归一化 `progress`。`interval_seconds` 必须大于零。`show_compact` 和 `revision` 为可选元数据，默认分别为 `false` 和 `0`。
- `SlotContent::Ring` 对应 `ring`。包含 `fraction`（0 到 1）、最多 128 字符的 `detail`、可选 `icon` 和 `accent`。用于 `companion_ring` 或扩展卡片。当前内置 AI 额度复用同一环形视图。
- `SlotContent::Badge` 对应 `badge`。用于 `notch_side`，包含 `icon`、`label`、`unread`、`pulse` 和可选 `accent`。省略 `ttl_ms` 时持续到撤回、停用或会话退出。
- `SlotContent::FeedItem` 对应 `feed_item`。用于 `companion_feed`，包含 `icon`、`title`、最多 128 字符的 `detail`、最多 16 字符的 `time_text`、`unread` 和可选 `accent`。通知各自使用独立 `item_id`。点击后，该值会原样出现在 `action.invoke` 的 `address.item_id` 中。
- `IconRef` 的 JSON 形状为 `{"builtin":"mail"}` 或 `{"asset":"icons/mail.png"}`。`asset` 相对于插件包 `assets/` 目录，使用正斜杠。宿主只解码不超过 256 KiB、宽高各不超过 256 像素的 PNG 或 JPEG。颜色以 RGB 三字节数组表示。


---

## 5. 开发实战模板

### 5.1 轻量数据插件模板（推荐直接实现 `DataPlugin` trait）

`lumi_sdk::data_plugin::run` 已封装握手、`storage::initialize`、心跳、配置热更新、动作分发、差异推送（`Outputs::replace` 自动 diff `slot.upsert` / `slot.remove`）和优雅退出。默认每 500 ms 调用 `poll`，可覆盖 `poll_interval()`。成功应用新配置或处理用户动作后会立即刷新。


```rust
#![windows_subsystem = "windows"]

use std::io;
use lumi_sdk::{
    PluginConfig,
    data_plugin::{self, DataPlugin, Outputs, card, preview},
    invalid,
    slots::{SlotAction, SlotContent},
};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MyConfig {
    enabled: bool,
}

#[derive(Default)]
struct MyPlugin {
    config: MyConfig,
    counter: u32,
}

impl DataPlugin for MyPlugin {
    fn configure(&mut self, config: PluginConfig) -> io::Result<()> {
        self.config = serde_json::from_value(serde_json::Value::Object(config.values))?;
        Ok(())
    }

    fn poll(&mut self, slots: &mut Outputs<'_>) -> io::Result<()> {
        if !self.config.enabled {
            return slots.replace(std::iter::empty());
        }
        slots.replace([card(
            "status",
            "main",
            SlotContent::Status {
                title: preview("示例插件", 64),
                detail: preview(&format!("点击次数：{}", self.counter), 192),
            },
        )])
    }

    fn action(&mut self, action: SlotAction) -> io::Result<()> {
        if action.action != "increment" {
            return Err(invalid("unknown action"));
        }
        self.counter += 1;
        Ok(())
    }
}

fn main() -> io::Result<()> {
    data_plugin::run("my-plugin", MyPlugin::default())
}
```

### 5.2 独立窗口 Sidecar 插件要点

参考 [crates/plugins/plugin-wallpaper/src/main.rs](../crates/plugins/plugin-wallpaper/src/main.rs)：

1. **线程分离**：主线程运行 GUI 事件循环（如 `slint::run_event_loop_until_quit()`），独立后台线程运行 `lumi_sdk::Client` 的 Named Pipe 读写循环，通过 `mpsc` 通道与主线程通信，避免阻塞界面或错过 `plugin.ping` 心跳。
2. **后台驻留**：启动时窗口保持隐藏，收到 `action.invoke`（如 `"open_panel"`）时才 `ui.show()` 并前置焦点；监听窗口关闭事件返回 `CloseRequestResponse::HideWindow`，避免用户点右上角 `×` 导致进程退出触发宿主重试。
3. **优雅退出**：收到 `plugin.shutdown` 时先回复 `client.reply(id, Value::Null)`，再调用 `slint::quit_event_loop()` 并清理系统资源（如恢复外部状态），确保在 2 秒内正常退出释放 exe 文件锁。
4. **贴岛锚点**。在 `kind: "sidecar"` 的清单里声明 `sidecar-anchor`，接收首个锚点和后续位置更新。`bounds` 使用虚拟桌面的物理像素，`edge` 为 `top`、`bottom`、`left` 或 `right`。`null` 表示宿主当前没有可用锚点。Sidecar 用锚点所在屏幕的工作区约束自身窗口，锚点更新仅移动已打开的窗口，外部点击收起由 Sidecar 自己处理。
5. **轻量提示气泡**：任何操作反馈提示（Toast/状态条）必须使用可重置的单次定时器在 `1.6s ~ 3s` 后自动消失，禁止常驻。
6. **Sidecar `Client` 最小握手与循环示例**：

```rust
use std::{io, time::Duration};
use lumi_sdk::{
    Client,
    rpc::{self, Message},
    slots::{ACTION_INVOKE, SLOT_UPSERT, SlotAddress, SlotContent, SlotUpdate},
};
use serde_json::{Value, json};

let mut client = Client::from_host_args("my-sidecar")?;
if let Some(dir) = client.snapshot.data_dir.clone() {
    lumi_sdk::storage::initialize(dir)?;
}
let mut revision = client.snapshot.config.revision;
let ready = client.ready()?;
client.receive(Duration::from_secs(3))?.result(ready)?;

client.notify(
    SLOT_UPSERT,
    json!(SlotUpdate {
        address: SlotAddress { slot_id: "entry".into(), item_id: "main".into() },
        content: SlotContent::Status { title: "面板".into(), detail: "就绪".into() },
        reaction: None,
    }),
)?;

loop {
    let frame = match client.receive(Duration::from_millis(60)) {
        Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => continue,
        Ok(frame) => frame,
        Err(_) => break,
    };
    let Message::Call(msg) = frame else { continue };
    match msg.method.as_str() {
        rpc::PING => if let Some(id) = msg.id { client.reply(id, Value::Null)?; },
        rpc::SHUTDOWN => {
            if let Some(id) = msg.id { let _ = client.reply(id, Value::Null); }
            break;
        }
        ACTION_INVOKE => { /* 处理后 client.reply(id, Value::Null) 或 client.reject(id, -32602, "...") */ }
        _ => {}
    }
}
```

### 5.3 本地存储与敏感凭据

- **非敏感缓存**：使用 `lumi_sdk::storage`（在插件自己的 `data_dir` 下读写文件），不要写入主程序安装目录或硬编码 `%APPDATA%` 路径。
- **密钥与密码**：使用 `lumi_sdk::secrets` 读写 Windows 凭据管理器；`config.json` 中只保存 `secret_ref` 凭据引用名，**严禁明文落盘或写入卡片/日志**。

---

## 6. 本地调试、打包与商店联调流程

### 6.1 单元测试（必写）

每个插件至少应包含清单与默认配置校验测试：

```rust
#[test]
fn manifest_is_valid_and_parses_default_config() {
    let manifest: lumi_sdk::Manifest =
        serde_json::from_str(include_str!("../manifest.json")).unwrap();
    manifest.validate().unwrap();
    let values = manifest.config_values(Default::default()).unwrap();
    // 验证默认配置能被插件正确解析
}
```

### 6.2 本地开发热重载（`dev_plugins.json`）

1. 构建插件 debug 二进制：
   ```powershell
   cargo build -p plugin-<id>
   ```
2. 在 `%APPDATA%\Lumi\dev_plugins.json` 中登记映射（可参考 [examples/dev_plugins.json](../examples/dev_plugins.json)）：
   ```json
   {
     "enabled": true,
     "plugins": {
       "<id>": {
         "manifest": "F:/AiProject/AetherBar/crates/plugins/plugin-<id>/manifest.json",
         "executable": "F:/AiProject/AetherBar/target/debug/plugin-<id>.exe"
       }
     }
   }
   ```
3. 在「设置中心 → 扩展中心 → 已安装」点击 **重新扫描** 即可加载；修改代码后按「**停止 → `cargo build -p plugin-<id>` → Reload**」完成热更新，无需重启主程序。

### 6.3 打包与本地插件市场闭环测试

1. 将新插件加入 [scripts/pack_plugins.ps1](../scripts/pack_plugins.ps1) 的 `$Plugins` 列表。
2. 生成扁平 `.zip` 与 `dist/plugins/registry.json`（联调可用 `-DebugBuild`）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1 -DebugBuild `
     -PrimaryBaseUrl "file:///F:/AiProject/AetherBar/dist/plugins" `
     -FallbackBaseUrl "file:///F:/AiProject/AetherBar/dist/plugins"
   ```
3. 在「设置中心 → 扩展中心 → 插件市场」填入 `F:/AiProject/AetherBar/dist/plugins/registry.json`，验证 **安装 → 修改配置 → 升级版本（验证 `config.json` 保留）→ 卸载** 全流程。

---

## 7. 新插件交付自检清单

- [ ] 源码位于 `crates/plugins/plugin-<id>/`，已加入根 `Cargo.toml` 的 `[workspace].members`，且**未**加入根 `[dependencies]`。
- [ ] `cargo tree -p lumi -e normal,build` 中无新插件 crate；插件运行时内部依赖仅有 `lumi-sdk`，Slint 插件构建依赖可含 `aether-ui`。
- [ ] `manifest.json` 通过 `Manifest::validate()`，字段均符合长度与类型限制，敏感字段使用 `secret_ref`。
- [ ] `cargo check --workspace` 与 `cargo test --workspace` 均 0 警告、0 失败。
- [ ] 若声明 `settings-sidebar`，验证安装后侧边栏独立入口、扩展中心不再显示该插件「配置」按钮与配置抽屉、保存与恢复默认、停止后编辑、重新启动和卸载移除；若提供管理面板，验证「管理面板 / 参数配置」切换、嵌入区无系统标题栏且跟随缩放/主题/强调色、切页/弹窗/关闭设置中心时正常脱离，以及灵动岛 `open_panel` 唤起正常。
- [ ] 在扩展中心验证了配置保存/热应用、重启恢复、Reload、停止与卸载。
- [ ] 压缩包根目录平铺且不含 `config.json`，通过 SHA-256 校验安装。
- [ ] 提交前执行 `codegraph index` 同步代码图谱。

## 面板浮层协议

可选扩展，保留原始 `panel.embed` 结构和协议主版本。独立窗口直接使用 Aether UI 根层组件。已嵌入的 Sidecar 可在后台 IPC 线程用 SDK 发送通知。旧宿主可能忽略新通知，因此插件保留本地 UI，接到脱离通知时隐藏子窗口，不能把脱离解释为用户同意。

```rust
use lumi_sdk::rpc::{PanelOverlay, OverlayKind, PANEL_OVERLAY};

let layer = PanelOverlay {
    token: 17, // 示例值。实际使用每次操作唯一的非零 u64
    kind: OverlayKind::Confirm,
    message: "将此项目移出队列？".into(),
};
client.notify(PANEL_OVERLAY, serde_json::to_value(layer)?)?;
```

| 方向 | 方法 | 内容 |
| --- | --- | --- |
| 插件 → 宿主 | panel.overlay | token、kind、message。kind 为 loading、confirm、drawer 或 close。drawer 是纯文本详情抽屉 |
| 设置中心 → 宿主管理端 | extensions.overlay | id 和可选 answer。只查询当前可见管理面板，离开时取消已展示的请求 |
| 宿主 → 插件 | panel.overlay.result | token、confirmed。只有 confirm 的肯定回答可以为 true |

- 每个 Worker 最多保留一个请求。展示文本限 120 个字符，禁用控制字符。插件身份来自连接，标题由宿主提供。禁止传入宿主命令、路由、代码、窗口句柄或秘密信息。
- 接收方在后台解析 `OverlayResult`，核对 token 和当前业务对象，回到 UI 线程再处理。过期、重复和错配的回答不能触发操作。请求超过 120 秒失效。超时、未回复及关闭窗口均不代表同意。
- 加载完成或本地已处理时发送同一 token 的 `OverlayKind::Close` 与空 message。宿主只关闭匹配的浮层。耗时任务自行管理取消、失败与回滚。
- 设置中心每 240ms 检查可见管理面板，最多一个读取在途。宿主整窗浮层展示期间按现有机制隐藏子窗口，关闭后按当前页面决定是否重新嵌入。
- 参考 [序曲](../crates/plugins/plugin-startup/src/main.rs) 的确认回传和 [静界](../crates/plugins/plugin-netguard/src/main.rs) 的加载结束通知。外部插件无需引入 lumi-settings 或 lumi-core。
