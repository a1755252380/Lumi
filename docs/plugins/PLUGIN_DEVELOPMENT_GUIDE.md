# Lumi（微光）插件开发教程与接口规范

Slint Sidecar 可选用 [Aether UI 组件包](../components/AETHER_UI.md) 作为构建依赖。Drawer、Modal 和 LoadingOverlay 统一覆盖整个窗口。嵌入面板可通过 [面板浮层协议](#面板浮层协议) 请求宿主显示。轻量数据插件无需引入 UI。

本文适用于独立可执行插件。新功能先按[架构规范](../development/ARCHITECTURE.md)确定归属，宿主模块参见[项目结构](../development/PROJECT_STRUCTURE.md)。

## 1. 插件分类与选型

先列出必需能力，对照 [SDK 清单校验](../../crates/foundation/lumi-sdk/src/manifest.rs)检查类型限制，然后选择展示方式。只需让宿主展示结果、但需要 `ai-generate` 的插件也须选择 Sidecar。开发覆盖模式不开放 AI 授权，参见[宿主资格判断](../../crates/providers/lumi-plugin-host/src/supervisor/ai_policy.rs)。

| 类型 | `manifest.kind` | 适用场景 | 内部依赖限制 | 官方参考实现 |
| --- | --- | --- | --- | --- |
| **轻量数据插件** | `"data"` | 无可见窗口，后台采集/计算数据并推送到灵动岛插槽 | 仅依赖 `lumi-sdk`（禁止引入 `lumi-core`、`lumi-render` 或 GUI 框架） | `plugin-salary` |
| **独立窗口 Sidecar 插件** | `"sidecar"`（或 `"window"`） | 依赖 Sidecar 专属能力，或需要独立 UI 窗口（如 Slint/Win32 面板） | 运行时内部依赖为 `lumi-sdk`，构建时可引入 `aether-ui`（可自行引入 `slint`、Win32 等第三方库） | `plugin-wallpaper` |

---

### 1.1 多形态展示能力（原生面板 / 独立窗口 / 桌面组件）

Lumi 插件支持在同一套独立进程业务状态上，按需声明并组合多种展示形态（均通过 `manifest.json` 的 `capabilities` 可选开启，100% 向后兼容旧插件）：

| 展示形态 | 能力声明与 RPC 契约 | 入口与默认行为 | 职责与退出 |
| --- | --- | --- | --- |
| **宿主原生管理面板（推荐）** | 能力 `native-panel`；RPC `panel.mount`、`panel.render`（`PanelView`）、`panel.event`（`PanelEvent`） | 配合 `settings-sidebar` 在设置中心独立页展示。参考 [静界](../../crates/plugins/plugin-netguard/src/native_view.rs) | 插件推送强类型结构化视图（支持顶栏、`Form`、`List`+`JellyToggle`+底部翻页、`Timeline` 区间条、`Detail` 只读详情、局部 `ScopedLoadingOverlay` 与 `input_patch` 防草稿覆盖），设置中心直接用 Aether UI 原生渲染，无 HWND 嵌入风险 |
| **HWND 嵌入管理面板（特殊界面）** | `panel.embed`，统一使用 `lumi_sdk::panel::EmbedController` | 仅用于需要实时视频流（如摸鱼搭子）或自定义指针拖拽排序（如序曲）的 Sidecar | 宿主提供父窗口、物理像素范围和主题；`EmbedController` 负责核验父子关系、去除任务栏样式并在首次显示后复核 |
| **独立顶层窗口** | 能力 `standalone-window`；RPC `panel.open_standalone`（宿主→插件）、`panel.standalone_closed`（插件→宿主） | 有独立页的插件在顶栏右侧显示「独立窗口 ↗」；无独立页的插件在扩展中心详情弹窗操作区显示「独立窗口 ↗」 | Sidecar 管理顶层窗口、DPI 与关闭；`panel.embed` 插件切出独立窗后设置中心展示「收回至设置中心」引导卡，用户关闭独立窗后上报 `panel.standalone_closed` 自动收回；关闭设置中心不影响已独立的窗口 |
| **桌面小组件（协议底座已就绪）** | 能力 `desktop-widget`；清单 `desktop_widgets: Vec<DesktopWidgetSpec>`；RPC `widget.upsert`、`widget.remove`、`widget.action` | 轻量数据插件与 Sidecar 均可声明（最多 8 个模板：`metric` / `status` / `progress` / `list`），数据与视图解耦 | 插件只推送 `WidgetUpdate`（上限受 64 KiB 帧与字段校验约束）；宿主 [desktop_widgets](../../src/modules/desktop_widgets/mod.rs) 统一负责绘制、位置、缩放、多屏恢复与全屏暂停，**自动联动主题中心的明暗模式、统一材质、透明度与强调色**；停止/崩溃时自动清理缓存 |

**接入边界**

- 数据与视图分离。插件的业务状态由 Rust 管理，独立窗口、管理面板与桌面组件共享同一状态；轻量数据插件使用 `native-panel` 或 `desktop-widget` 无需引入 GUI 依赖。
- 样式按「实例覆盖 > 插件语义色调建议（`PanelTone`） > 宿主主题中心默认」取值，切换主题包不覆盖插件布局和个人数据。
- 禁用、崩溃或卸载时宿主立即清理缓存的 `PanelView` 与 `WidgetUpdate`，重连后拒绝旧进程迟到更新。

## 2. 目录结构与文件规范

### 2.1 源码目录布局

所有官方/内置开发的插件统一放在 `crates/plugins/plugin-<id>/`，并在根 `Cargo.toml` 的 `[workspace].members` 中登记（**禁止**加入根 `[dependencies]`）。插件自身 `Cargo.toml` 中对 SDK 的依赖路径固定为 `lumi-sdk = { path = "../../foundation/lumi-sdk" }`（若通过 [build/import_plugin.bat](../../build/import_plugin.bat) 导入源码包会自动修正路径并完成登记）：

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

### 2.3 运行时目录约定

宿主在握手后的 `host.snapshot` 中会下发四个按插件隔离的目录字段（除 `data_dir` 外均为可选字段，兼容旧版宿主）：
- `data_dir`：插件配置与持久化状态目录。
  - **正式安装插件**：`<data_dir>/plugins/<id>/`（配置位于 `config.json`）。
  - **开发覆盖插件**：`<data_dir>/dev-plugin-config/<id>/`（与正式版隔离，互不干扰）。
- `download_dir`：插件下载临时文件或资源包目录，默认 `<宿主 download_dir>/plugins/<id>/`。
- `cache_dir`：插件可重建缓存目录（图片、元数据、临时结果等），默认 `<宿主 cache_dir>/plugins/<id>/`。
- `models_dir`：插件按需下载的本地模型目录，默认 `<宿主 models_dir>/plugins/<id>/`。

插件通过 `lumi_sdk::storage::initialize_paths(...)` 初始化后，应使用 `download_dir()`、`cache_dir()`、`models_dir()` 获取对应目录；当旧宿主未下发扩展字段时，SDK 会自动回退到 `<data_dir>/downloads`、`<data_dir>/cache`、`<download_dir>/models`。内嵌在可执行文件中的资源不受影响。

用户在「偏好 → 数据与维护」中切换或迁移下载、缓存、模型目录后，插件下次启动时会自动读取新路径。

---

### 2.4 全局快捷键声明与触发

插件可在 `manifest.json` 的顶层 `hotkeys` 数组声明全局快捷键（最多 16 项），无需自行调用 Win32 `RegisterHotKey`：

```json
"hotkeys": [
  {
    "id": "boss",
    "label": "摸鱼老板键",
    "description": "立即静音并切换至工作软件",
    "default": "Ctrl+Shift+B"
  }
]
```

- 宿主统一在「智脑 → 快捷键」展示、录制、恢复默认、解绑并对核心快捷键与全部插件快捷键做全局冲突检测。
- 用户覆盖保存在 `config.toml` 的 `[general].plugin_hotkeys`（键为 `<plugin_id>:<hotkey_id>`，空字符串表示显式解绑）。
- 按下热键时，宿主通过 Named Pipe 向运行中的插件发送 `hotkey.triggered` 通知（参数 `{ "id": "<hotkey_id>" }`）；未运行的插件不会被意外自动拉起。

---

### 2.5 插件网络代理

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
  "autostart": false,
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
- `autostart`（可选，默认 `false`）：是否随宿主启动自动拉起。所有新插件必须显式声明 `autostart`：仅确实需要后台实时监听的插件（如 `notify`、`salary`）允许设为 `true`；其余插件一律设为 `false`（按需启动，未打开时零进程、0 MB 占用）。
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
  - `highlights`：详情弹窗的功能标签。建议 3 条，每条约 4～8 个汉字，较长说明写入 `description`。最多 8 条，单条 ≤ 160 字节。
  - `latest_change`：当前版本最新变更摘要（单行，上限 256 字节）。

### 3.1.1 双阶段图标渲染与 `PluginIconBox`

设置中心「扩展中心」插件市场卡片（`40×40`）与详情弹窗（`48×48`）统一复用 Aether UI 的 `PluginIconBox` 组件（`crates/foundation/aether-ui/ui/PluginIconBox.slint`）：

1. **阶段一（秒开兜底）**：使用 `icon.key` 与 `icon.accent` 即时渲染内置矢量图标，无阻塞 IO。
2. **阶段二（自定义图命中）**：通过 `lumi_sdk::resolve_local_icon_path` 依次解析已安装插件包内 `icon.file` 或本地缓存目录 `%APPDATA%\Lumi\cache\plugin-icons\<id>-<version>.<ext>`，命中后直接渲染自定义图片。

### 3.1.2 `registry.json` 索引与打包

`scripts/pack_plugins.ps1` 自动从各插件 `manifest.json` 读取 `runtime`、`icon`、`summary`、`description`、`highlights`、`latest_change`，计算 `.zip` 体积（`size_bytes`）与 SHA-256；若包内存在 `icon.file`，脚本会将其复制至 `dist/plugins/icons/<id>-<version>.<ext>` 并向 `registry.json` 注入 `icon.url` 与 `icon.sha256`。GitHub 工作流 `.github/workflows/release-plugins.yml` 会一并上传图标资源并同步至 `Lumi-plugins` 仓库。

#### 扩展中心检测源

「插件市场 → 检测源」默认选中「自动」，沿用宿主配置和地区选源逻辑。「国内源」优先使用 Gitee 官方索引，「国外源」优先使用 GitHub 官方索引。「自定义」支持输入索引地址、本地路径或选择插件目录。点击「检测版本」或选定目录后，当前设置窗口内的市场刷新、安装及批量更新会沿用该索引。插件包的下载地址和备用地址由索引提供。

#### 扩展中心封面与头像

任意插件都可在 `manifest.json` 的 `icon` 内声明可选的 `cover`。有独立小图标时继续使用原文件，其余插件可在 `icon.file` 中复用 `assets/cover.svg`。清单顶层会拒绝未知字段。

```json
{
  "icon": {
    "key": "coins",
    "accent": "#F59E0B",
    "cover": {
      "file": "assets/cover.png",
      "vector": "assets/cover.svg"
    }
  }
}
```

- 在插件根目录放置两份文件。PNG 建议 1200 × 675，必须为 16:9，最大 4096 × 2304、4 MiB。SVG 上限 256 KiB，保留静态画面，避免脚本、外部引用和动画依赖。主体居中以适应方形头像裁剪。原有小图标仍放在 `icon.file`。
- **新增插件无需修改设置中心源码。** 已安装列表从宿主确认的包目录读取 `assets/cover.png`。市场从 `icon.cover.file` 读取 HTTPS 地址和 SHA-256，按摘要校验并缓存。本地索引只读取相邻 `icons/<id>-<version>-cover.png` 并核对摘要，也支持本地 ZIP 和解压目录。动态封面在后台解码并缩放到 768 × 432 以内，卡片、头像、详情复用。缺失、解码或校验失败时沿用旧版内嵌素材，再回退到插件图标。运行时不会直接渲染外部 SVG。
- 执行 `.\scripts\pack_plugins.ps1 -ValidateOnly -PluginId snap-translate` 可单独检查清单字段和封面，无需编译、修改版本或发布。新包按 `crates/plugins/plugin-<id>` 命名，可显式传入 `-PluginId <id>`。进入默认发布名单仍需维护打包清单。原有 JPEG 编码的同名旧素材在打包暂存区转为 1200 × 675 PNG，源文件保留。
- [打包脚本](../../scripts/pack_plugins.ps1) 将两份资源写入 ZIP，提取到 `dist/plugins/icons/`，并生成市场 `icon.cover.file`、`icon.cover.vector`，各含 `url` 与 `sha256`。GitHub Release 附件按文件名平铺，静态源使用 `icons/`。发布前核对公开资源摘要与 ZIP 内同名文件一致。
- 两个列表默认按 288 × 242 逻辑像素的封面卡片和 14 像素间距计算列数，余宽均分，最后一行保留列宽。内容宽度 589、590、892 时应分别有 1、2、3 列。
- 在插件市场切换「封面卡片」「头像卡片」，在已安装页切换「封面卡片」「紧凑卡片」，检查浅色、深色下的裁剪和状态文字，再打开详情检查封面及底部操作。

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

#### 枚举标签、字段按钮与动态状态

下面是一个完整的顶层字段。仅需静态标签时省略 `dynamic_options` 与 `actions`。

```json
{
  "key": "model", "label": "离线模型", "type": "enum",
  "options": ["auto", "small"], "default": "auto",
  "option_labels": {"auto": "自动选择", "small": "轻量模型"},
  "dynamic_options": true,
  "actions": [{"id": "download_small", "label": "下载轻量模型"}]
}
```

- `option_labels` 以原始值为键，可部分提供，缺失时显示原值。标签不超过 128 UTF-8 字节，保存仍使用原值。静态枚举无需启动插件。
- 顶层字段可声明最多 4 个操作，ID 使用 SDK 的 `valid_id`，字段内唯一，按钮文字不超过 64 UTF-8 字节。按钮独立执行，不提交草稿。宿主仅向对应运行中的插件转发已声明的 `settings.action` 通知，例如 `{"key":"model","action":"download_small"}`。收到通知后在后台执行，防止重复下载，校验可信摘要、完整安装后才解锁。转发成功不代表任务成功。
- 动态枚举在配置表单可见时由宿主通知 `settings.query`，参数为 `{}`。插件通过 `Client::notify("settings.options", ...)` 回传完整快照。所有动态字段和各自的全部选项都须出现一次。下载开始、失败、完成、取消、删除时主动推送更新，无需关闭抽屉。例子如下。

```json
{"model":[{"value":"auto","disabled":false},{"value":"small","disabled":true,"hint":"未下载"}]}
```

- `hint` 可省略，最长 128 UTF-8 字节，标签和提示均不含控制字符。未收到有效快照时动态选项暂不可选。禁用项会置灰，鼠标和键盘均无法选中，宿主保存时复核新选择。原有值暂时不可用时可保留并保存其他字段。表单刷新保留未保存编辑，插件停止后宿主清空状态。
- 旧宿主会拒绝未知的 `SettingField` 字段。先升级宿主和设置中心，再分发使用新字段的插件，市场发布时把最低宿主版本设为实际支持版本。原有清单无需修改。参考[译影清单](../../crates/plugins/plugin-snap-translate/manifest.json)和[通知处理](../../crates/plugins/plugin-snap-translate/src/ipc.rs)。译影默认跟随管理面板，指定模型缺失时仍跟随面板。模型发布需要提供实际包和 SHA-256，离线推理还需启用 `offline-ct2`。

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

#### 方案 A（推荐）：宿主原生渲染管理面板（`native-panel`）

适合绝大多数非高频视频流的管理面板（如列表、卡片、开关、表单、日志、时间轴、详情页等）。声明 `"native-panel"` 后，插件无需在设置中心创建或嵌入 HWND，设置中心直接使用 Aether UI 原生渲染，彻底消除跨进程窗口脱离、遮挡和任务栏重复图标问题（参考 [静界清单](../../crates/plugins/plugin-netguard/manifest.json) 与 [native_view.rs](../../crates/plugins/plugin-netguard/src/native_view.rs)）：

```json
{
  "capabilities": ["settings-sidebar", "native-panel", "standalone-window"]
}
```

1. **纯数据无 GUI 依赖**：协议结构体位于 `lumi_sdk::native_panel`（并在 `lumi_sdk::rpc` 重导出），轻量数据插件与 Sidecar 均可使用。
2. **生命周期与增量渲染**：
   - 进入插件管理面板时，宿主下发 `panel.mount`（`PanelMount { active: true }`）；离开、切至参数配置、最小化或关闭设置中心时下发 `active: false`。
   - 插件仅在 `active == true` 时推送 `panel.render`（`PanelView`），每次内容变更单调递增 `revision`，设置中心按 `since_revision` 跳过无变化重绘。
3. **支持区块与交互能力**：
   - `toolbar_left` / `toolbar_right`（最多各 6 个按钮）、`banner` 说明行、`busy` + `busy_message`（宿主自动叠加 Aether UI `ScopedLoadingOverlay`）。
   - `PanelSection::Form`（最多 4 行内联表单，支持 `require_non_empty` 本地即时启停提交按钮；插件需要回写/清空输入框时通过递增 `input_patch.seq` 下发，普通轮询绝不覆盖用户正在输入的草稿）。
   - `PanelSection::List`（标准/紧凑卡片列表，最多 80 条；支持徽章、高亮边框、`CountButton` 计数跳转、`JellyToggle` 行开关、行尾操作按钮与底部 `footer_action` 翻页）。
   - `PanelSection::Timeline`（复用 Aether UI `IntervalBar` 的时间轴区间条，最多 40 条）与 `PanelSection::Detail`（只读等宽详情卡片，最多 4096 字符）。
   - `toast` 通过递增 `toast.seq` 接入设置中心自带的自动消失状态气泡。
4. **安全边界**：所有动作 ID、表单键必须符合 `valid_id`；外部链接等敏感操作不得经协议透传任意 URL，必须传业务 `target_id` 由插件查自身已校验数据再执行。

#### 方案 B（仅限特殊界面）：HWND 嵌入管理面板（`panel.embed`）

仅用于包含摄像头实时视频流（如 [摸鱼搭子](../../crates/plugins/plugin-moyu-buddy/src/main.rs)）或自定义指针拖拽排序（如 [序曲](../../crates/plugins/plugin-startup/src/main.rs)）的 Sidecar。声明 `settings-sidebar` + `mode: "grid"` / `action: "open_panel"` 插槽且**不声明** `native-panel` 时，设置中心走 `panel.embed`：

1. **强制复用 `lumi_sdk::panel::EmbedController`**：开启 `lumi-sdk = { path = "../../foundation/lumi-sdk", features = ["panel"] }`，**禁止在插件内重复手写 `SetParent`、样式位操作或 HWND 缓存**。`EmbedController` 统一负责动态读取 HWND、`SetParent` + 去除 `WS_EX_APPWINDOW` 与顶层框样式、首次显示后 50ms × 6 次复核校验、安全脱离还原，以及已嵌入时前置宿主窗口（`bring_host_to_front`）。
2. **强制复用 Aether UI 公共组件**：Slint 界面**禁止**重复定义 `Theme` / 颜色 / 字号 / 圆角 / 阴影 Token 或手写按钮、开关、分段控件、卡片、提示气泡，统一从 `@aether-ui` 导入并同步 `dark_mode` 与 `accent_index`。
3. **强制使用 SDK 结构反序列化**：必须直接使用 `serde_json::from_value::<lumi_sdk::rpc::PanelEmbed>(msg.params)`，禁止手写自定义结构体。

#### 统一独立窗口入口与自动收回（`standalone-window`）

支持以独立顶层窗口打开的 Sidecar，在 `capabilities` 中追加 `"standalone-window"`：

- **入口位置**：有侧边栏独立页（`settings-sidebar`）的插件，在插件独立页**顶栏右侧**显示「独立窗口 ↗」；无独立页（仅扩展中心抽屉/Modal）的插件，在扩展中心**详情弹窗底部操作区**显示「独立窗口 ↗」。
- **协议约定**：
  - 宿主点击后发送 `panel.open_standalone`（区别于灵动岛 `action.invoke("open_panel")`：明确要求脱离嵌入并以顶层窗口显示，**严禁复用 `open_panel` 分支或调用 `bring_host_to_front()`**）。
  - 走 `panel.embed` 的插件切至独立窗口后，设置中心暂停嵌入并展示「已在独立窗口中打开」引导卡（支持手动点「收回至设置中心」）：
    - 收到 `panel.embed` 且 `embed.visible && embed.parent_hwnd != 0` 时（含手动点击「收回至设置中心」），**必须无条件退出独立态并重新 `attach`**，禁止用本地 `is_standalone` 标志拦截嵌入请求。
    - 收到 `panel.embed` 且 `!embed.visible || embed.parent_hwnd == 0` 时，直接调用 `embed_ctrl.detach(&win)` 即可——`EmbedController::detach` 对已脱离的独立窗口本身是空操作，不会误关独立窗口。
  - 当用户在独立窗口关闭时，插件应隐藏窗口并发送 `client.notify(PANEL_STANDALONE_CLOSED, json!({}))`，设置中心收到后自动收回并重新嵌入。若为 `no-frame: true` 自绘标题栏窗口，**必须同时处理自绘关闭按钮与系统级 `ui.window().on_close_requested(...)`**（覆盖 `Alt+F4` 与任务栏关闭，返回 `CloseRequestResponse::HideWindow`）。
  - 关闭设置中心时不影响已独立打开的窗口。
- **三路入口与关闭的标准模板（`panel.embed` 类 Sidecar）**：
  ```rust
  // 1. 灵动岛/卡片入口（action.invoke: "open_panel"）：已嵌入时仅前置宿主，避免弹出重复窗口
  if !embed_ctrl.bring_host_to_front() {
      embed_ctrl.detach(&win);
      win.set_embedded(false);
      let _ = win.show();
  }

  // 2. 独立窗口入口（panel.open_standalone）：明确脱离嵌入并弹出顶层窗，禁止调用 bring_host_to_front()
  embed_ctrl.detach(&win);
  win.set_embedded(false);
  let _ = win.show();

  // 3. 嵌入/缩放/收回（panel.embed）：visible && parent_hwnd != 0 必须允许从独立态切回嵌入
  if embed.visible && embed.parent_hwnd != 0 {
      win.set_embedded(true);
      embed_ctrl.attach(&win, embed, |w| w.set_embedded(false));
  } else {
      embed_ctrl.detach(&win); // 已脱离的独立窗口调用 detach 为空操作，不会误关
  }

  // 4. 独立窗关闭（同时覆盖自绘关闭按钮与 Alt+F4 / 任务栏关闭）
  ui.window().on_close_requested(move || {
      if !win.get_embedded() {
          let _ = notify_standalone_closed(); // 发送 panel.standalone_closed: {}
      }
      slint::CloseRequestResponse::HideWindow
  });
  ```

4. **未运行与移除兜底**：插件未运行时，「管理面板」页显示引导卡片并提供「启动插件」按钮；参数配置页仍可随时编辑保存。清单既无设置字段也无面板插槽/`native-panel` 时，宿主不提供空入口；卸载或移除声明后，侧边栏入口自动消失，若正在查看该页则自动返回扩展中心。

`settings-sidebar` 仅提供配置导航与受控内容区呈现，不授予额外系统权限；插件不能指定宿主路由或任意执行宿主命令。`settings-sidebar`、`native-panel`、`standalone-window`、`sidecar-anchor` 与灵动岛 `panel_tab` 可按需独立组合。

#### 轻语调用独立窗口

用户说「打开星语」或「打开 tarot」，轻语显示安装名称、标识和版本，确认后请求独立窗口。用户说「有哪些插件」可查看符合条件的窗口。重名时按标识排序列出候选。输入精确匹配已安装标识时，优先按标识选择。该目标不可用时不回退到另一插件的同名展示名。名称和版本不得为空白或包含控制字符、双向文本控制符。开窗须说「确认」或点「确认执行」，「好」不会发起请求。用户可在轻语说「禁止打开插件」并确认，权限按当前人格保存。

| 接入条件 | 行为 |
| --- | --- |
| 正式安装、已启用的 Sidecar，清单声明 `standalone-window` | 沿用 SDK v1，按需待命或已连接运行时可以发现。仅发现和预览不会启动进程 |
| 开发映射、停用、启动中、失败、未确认退出、不支持独立窗口 | 不提供轻语开窗。原设置中心手动管理仍按已有流程运行 |
| 插件已更新、被替换、断开重连，或同一目标再次预览 | 旧确认作废。重新按当前状态生成预览，不自动重放 |
| 旧版宿主不识别内部方法 | 提示核对版本，禁止回退到可能重新启用插件的通用管理操作 |

插件继续处理以下 JSON-RPC 通知，参数必须为空对象。调用方不会传入用户原话、历史、任务标题、密钥、人格资料或内部确认凭据。独立的主题、锚点与人格绑定仍遵循各自既有授权。

```json
{"jsonrpc":"2.0","method":"panel.open_standalone","params":{}}
```

收到通知时显示独立窗，已有窗口则激活，关闭后按原流程报告 `panel.standalone_closed`。不得把开窗当作扫码、抽牌、在线解读、截图、读写账户数据或其他业务动作的许可。需要调用 AI 时另走 `ai-generate` 及宿主授权流程。

**宿主内部调用示例**。以下两个方法只存在于校验身份的第一方管理管道。插件不调用、不实现、不转发它们。

1. `extensions.assistant_windows` 接收 `{"name":"星语"}`。空名称只列目录。唯一匹配才在 `windows` 元素中返回 `id`、`name`、`version` 与一次性 `ticket`。有效期 120 秒。
2. 用户确认后，`extensions.assistant_open` 仅接收原 `id`、`version` 和 `ticket`。宿主复核安装来源、清单、可执行文件状态、启用状态和连接代次。成功回执 `{"queued":true}` 表示进入通知队列。轻语显示「已请求打开」，窗口是否真正可见需要插件自身或实机验收。断连后先核对窗口，不自动重试。
3. 阅读数据、修改状态和插件主动发起联动均未开放。增加能力前按[扩展安全规范](EXTENSIONS.md)逐项评审参数、授权和撤权，不将方法名或插件说明直接交给模型执行。

**验收**。运行 `cargo test -p lumi-plugin-host --lib` 与 `cargo test -p lumi-plugin-host --test dev_host`。覆盖按需待命、空参数开窗、二次提交、停用、包替换、开发映射。新增窗口还需实测打开、重复激活、关闭收回、禁用和升级。参考[星语](../../crates/plugins/plugin-tarot/src/ipc.rs)与[管理入口](../../crates/providers/lumi-plugin-host/src/supervisor/assistant.rs)。

### 3.5 桌面小组件声明（`desktop_widgets`，可选）

轻量数据插件与 Sidecar 均可在 `capabilities` 中追加 `"desktop-widget"`，并在 `manifest.json` 顶层声明 `desktop_widgets`（最多 8 项，`id` 在插件内唯一）：

```json
{
  "capabilities": ["desktop-widget"],
  "desktop_widgets": [
    {
      "id": "today_income",
      "title": "今日收入",
      "description": "实时展示今日已赚金额与班次进度",
      "template": "progress",
      "default_size": [260, 128],
      "min_refresh_ms": 1000
    }
  ]
}
```

- `template`：`metric` / `status` / `progress` / `list`。
- `default_size`：`[width, height]`，宽 `140..=640`，高 `72..=480`（默认 `[260, 128]`）。
- `min_refresh_ms`：最小刷新间隔，不得小于 `500`。
- 运行时通过 `widget.upsert`（`WidgetUpdate`）推送数据、`widget.remove`（`WidgetKey`）撤回实例，并可响应宿主转发的 `widget.action`（`WidgetActionEvent`）。
- **主题中心自动联动**：宿主桌面组件引擎统一绘制并自动同步主题中心的明暗模式、统一材质、透明度与强调色，插件仅需通过 `PanelTone` 表达语义色调（`neutral`/`amber`/`mint`/`accent`/`danger`），无需关心主题适配。插件停止、崩溃或卸载时宿主自动清理所有缓存实例。

---

## 4. SDK 与接口规范

### 4.1 通信协议（JSON-RPC 2.0 over Named Pipe）

- 传输层：UTF-8 编码、`\n`（LF）分帧的 JSON-RPC 2.0，单帧上限 **64 KiB**（`lumi_sdk::MAX_FRAME`），限流 120 帧/秒。
- 宿主启动插件时自动通过命令行参数传入专用 Named Pipe 路径，插件调用 `Client::from_host_args("<id>")` 即可完成连接、握手（`plugin.hello`）并接收初始快照（`client.snapshot: HostSnapshot`）。

#### 双向 RPC 方法一览与 SDK 常量导出位置

> **注意常量所在模块**：
> - `lumi_sdk::rpc` 导出 `HELLO`、`READY`、`SNAPSHOT`、`PING`（不是 `PLUGIN_PING`）、`SHUTDOWN`（不是 `PLUGIN_SHUTDOWN`）、`CONFIG_APPLY`、`SIDECAR_ANCHOR`、`PANEL_EMBED`、`PANEL_OVERLAY`、`PANEL_OVERLAY_RESULT`、`NATIVE_PANEL_CAPABILITY`、`STANDALONE_WINDOW_CAPABILITY`、`PANEL_MOUNT`、`PANEL_RENDER`、`PANEL_EVENT`、`PANEL_OPEN_STANDALONE`、`PANEL_STANDALONE_CLOSED`、`DESKTOP_WIDGET_CAPABILITY`、`WIDGET_UPSERT`、`WIDGET_REMOVE`、`WIDGET_ACTION`、`THEME_CHANGED`、`MEDIA_STATE`、`WALLPAPER_THEME_HINT`、`WALLPAPER_APPLIED`。
> - `lumi_sdk::panel`（需启用 `panel` feature）导出统一 HWND 挂载控制器 `EmbedController` 与 `hwnd()`。
> - `lumi_sdk::slots` 导出 `SLOT_UPSERT`、`SLOT_REMOVE`、`ACTION_INVOKE`、`SlotAddress { slot_id, item_id }`（无 `::new()`）、`SlotUpdate { address, content, reaction }`。
> - `lumi_sdk::Client` 提供公共字段 `snapshot`，以及 `ready()`、`request()`、`notify()`、`receive(timeout)`（超时返回 `io::ErrorKind::TimedOut` / `WouldBlock`）、`reply(id, result)`、`reject(id, code, message)`（无 `initial_snapshot()`、`recv_timeout()`、`reply_error()`）。

| 方向 | 方法名 (`lumi_sdk::rpc` / `slots`) | 类型 | 语义 |
| --- | --- | --- | --- |
| 插件 → 宿主 | `plugin.hello` | Request | SDK 自动发送，协商协议版本 |
| 插件 → 宿主 | `plugin.ready` | Request | 初始化完成后上报就绪 |
| 插件 → 宿主 | `slot.upsert` | Notify | 新增或更新已声明的插槽卡片（`SlotUpdate`） |
| 插件 → 宿主 | `slot.remove` | Notify | 撤回指定插槽卡片（`SlotAddress`） |
| 插件 → 宿主 | `panel.render` | Notify | 声明 `native-panel` 后推送最新原生管理面板视图快照（`PanelView`） |
| 插件 → 宿主 | `panel.standalone_closed` | Notify | 独立顶层窗口被用户关闭后上报，供设置中心自动收回嵌入态 |
| 插件 → 宿主 | `panel.overlay` | Notify | 请求宿主在设置中心顶层展示确认/加载/抽屉浮层（`PanelOverlay`） |
| 插件 → 宿主 | `widget.upsert` | Notify | 声明 `desktop-widget` 后推送桌面小组件数据快照（`WidgetUpdate`） |
| 插件 → 宿主 | `widget.remove` | Notify | 撤回指定桌面小组件实例（`WidgetKey`） |
| 插件 → 宿主 | `wallpaper.theme_hint` | Notify | Sidecar 上报壁纸主题建议（`ThemeHint { light: Option<bool> }`） |
| 插件 → 宿主 | `wallpaper.applied` | Notify | Sidecar 上报壁纸切换事件（触发主程序主题同步与 Toast） |
| 宿主 → 插件 | `host.snapshot` | Notify | 首次握手后下发初始 `PluginConfig` 与 `data_dir` |
| 宿主 → 插件 | `plugin.ping` | Request | 心跳保活（每 5 秒），插件必须回复 `Value::Null` |
| 宿主 → 插件 | `config.apply` | Request | 用户在扩展中心或插件独立配置页保存新配置后下发；若 `revision > current` 须生效并回复 `Null`，校验失败回复 `-32602` |
| 宿主 → 插件 | `action.invoke` | Request | 用户点击灵动岛卡片或按钮时触发（`SlotAction { address, action }`） |
| 宿主 → 插件 | `sidecar.anchor` | Notify | 仅发送给声明 `sidecar-anchor` 的 Sidecar。参数为 `{ bounds: [left, top, right, bottom], dpi, edge }` 或 `null` |
| 宿主 → 插件 | `panel.mount` | Notify | 通知 `native-panel` 插件当前管理面板是否处于可见挂载态（`PanelMount { active }`） |
| 宿主 → 插件 | `panel.event` | Notify | 转发用户在原生面板触发的按钮/开关/表单提交事件（`PanelEvent`） |
| 宿主 → 插件 | `panel.open_standalone` | Notify | 要求声明 `standalone-window` 的插件脱离嵌入并以独立顶层窗口打开/前置 |
| 宿主 → 插件 | `panel.embed` | Notify | 设置中心请求嵌入、缩放或脱离 Sidecar 管理面板（`PanelEmbed`），须统一交给 `lumi_sdk::panel::EmbedController` 处理 |
| 宿主 → 插件 | `panel.overlay.result` | Notify | 回传宿主确认浮层结果（`OverlayResult { token, confirmed }`） |
| 宿主 → 插件 | `widget.action` | Notify | 转发用户在桌面小组件上触发的点击动作（`WidgetActionEvent`） |
| 宿主 → 插件 | `theme.changed` | Notify | 未声明新版材质能力时接收明暗广播（`ThemeChanged { light: bool }`） |
| 宿主 → 插件 | `theme.surface.v1` | Notify | 仅向声明 `theme-surface-v1` 的插件发送两种窗口的有效样式 |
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
- 绑定可关联历史，已知预设可能被识别。绑定不提供授权、插件真实性保证或密钥访问。协议不传递人设原文、称呼、模型配置、Skill、聊天记录或凭据。模型调用需单独声明 `ai-generate` 并获用户授权，绑定本身不开放桌面交互控制。

#### 可选窗口材质通知

在 manifest 的 `capabilities` 中加入 `"theme-surface-v1"`。协议主版本仍为 1，原有 `theme.changed` 与 `panel.embed` 的字段保持不变。新宿主在插件就绪后发送首次快照，重连时重发最新值。应用、撤销或明暗切换改变有效样式时才更新，预览不会广播。以下为通知的 `params`。

```json
{
  "revision": 1,
  "embedded": {"material": "paper", "dark": false, "tone": "default"},
  "standalone": {"material": "metal", "dark": false, "tone": "default"}
}
```

- `embedded` 跟随设置中心，设置中心为原生时插件内容采用桌面材质。`standalone` 跟随桌面。宿主已解析跟随与回退，不传原图或完整配置。
- `material` 可取 `liquid_glass`、`acrylic`、`mica`、`metal`、`paper`、`obsidian`、`borderless`。`tone` 默认 `default`，液态玻璃还支持 `cyber` 和 `studio`。`dark` 表示该窗口采用深色。
- 单连接插件用 [SDK](../../crates/foundation/lumi-sdk/src/surface.rs) 的 `lumi_sdk::surface::CURRENT.accept(params)` 缓存快照。序号从 1 开始递增，重复、过期或格式错误时保留上次有效值。跨会话复用进程时为每条连接创建独立的 `Cache::new()`。
- 根据返回值的 `changes.affects(embedded)` 只刷新受影响的可见窗口。隐藏时只缓存，在显示前或挂载方式改变时用 `CURRENT.get(embedded)` 读取最新样式。参数为 `true` 表示嵌入。
- 使用 Aether UI 时可在 Slint 窗口实现 `public function apply-surface(material: int, tone: int, dark: bool)`，在 UI 线程调用 `lumi_sdk::apply_panel_surface!(window, embedded)`。旧宿主没有快照时保留插件原有主题处理。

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

### AI 调用与数据隔离

#### 宿主内部保护机制

宿主内部的 `PluginAccess` 默认拒绝请求。它只供可信宿主代码使用，不能作为外部插件身份凭证。宿主核验已安装插件、版本、声明能力与连接身份，再绑定 Worker 停止标记。不得接受插件传入的身份、授权、渠道、地址或密钥。用户确认授权前不得调用 `authorize` 或 `authorize_route`。停用、卸载、断开和重连必须撤销旧连接权限。已发送的请求可能产生费用，撤销后丢弃结果。

- 插件按标识共享本日计数及最近 60 秒的请求次数。重授权不会刷新余额。发送前预留估算输入和输出上限，成功按实报结算，缺少输出用量时按预留输出计。普通网络失败释放预留，流式请求收到成功响应头后中断则按预留保守结算，已经尝试的请求仍计入限频。进程异常退出释放并发锁，未结算的插件额度保守保留至次日。
- 同一数据目录下，宿主和设置中心的生成请求共用 4 个位置。非聊天任务至多占 3 个，插件合计至多占 2 个。满载时返回忙碌，避免静默重试。共享日账本在 `ai-usage/today.json`，按 UTC 日划分，下一次写入时滚动。仅工作线程可访问 `ai_usage::shared::today()`。不把账本当作供应商账单或安全凭据。
- 当前正式聊天窗口继续显示进程统计。设置中心「配置中心 → AI 调度」已提供正式插件授权、限额管理、撤销、停用及跨进程今日用量汇总。

#### 外部插件 AI RPC（`ai-generate`）

Sidecar 插件如需调用用户授权的 AI 渠道，须按以下方式接入，严禁绕过宿主直接读取密钥或自行拼装模型请求地址：

1. **声明能力**：在 `manifest.json` 的 `capabilities` 中添加 `"ai-generate"`（仅 `kind: "sidecar"` 允许声明；开发模式未安装插件不开放授权）。
2. **用户授权**：插件安装并运行后，默认处于未授权状态；用户需在设置中心「配置中心 → AI 调度 → 插件 AI 权限」中手动授权并设定每日 Token 上限（1～10,000,000）与每分钟调用次数（1～60）。授权绑定清单与可执行文件 SHA-256 指纹，插件更新后需重新授权。
3. **发起单轮或多轮调用**：
   - 单轮生成：`lumi_sdk::Client::ai_generate(&AiGenerateRequest::new(system, input, max_tokens))` 发送 `ai.generate`；
   - 独立多轮会话：`lumi_sdk::Client::ai_chat(&AiChatRequest::new(system, messages, max_tokens))` 发送 `ai.chat`（`messages` 仅接受 `User` / `Assistant` 角色且最多 24 条、最后一条须为 `User`；会话历史由插件自行维护，可结合 `PersonaBinding.binding` 分区隔离）；
   - 输入总长不超过 32 KB，`max_tokens` 为 `1..=2048`，单插件最多 2 个并发在途请求；在主循环中按返回的请求 ID 匹配 `AiGenerateResponse` / `AiChatResponse { text }` 回复。
4. **可选人格风格共享**：在请求上调用 `.with_persona_style(true)` 时，须同时在清单声明 `"persona-binding"` 且用户在设置中心开启了「插件人格共享」；宿主会在工作线程内将当前人格表达风格前置注入系统提示词，不向插件暴露人设原文，也不携带陪伴聊天历史或长期记忆。

- 不能将 `persona-binding` 单独当作模型调用授权，也不能直接链接宿主内部服务来获取凭据。依赖 AI 能力的功能在未获用户授权前应妥善降级。
- 不同插件和会话独立管理上下文。不得把插件输入或输出写入陪伴记忆，也不得读取其他插件或陪伴聊天的历史。
- 日志和错误信息不得包含密钥、完整提示词、聊天历史或业务原文。授权撤回、插件停用或重连后停止交付在途结果。

#### 插件独立渠道、测试和统计

在「配置中心 → AI 调度 → 插件 AI 权限」点击“授权”或“设置”。在模型渠道中选择跟随默认渠道，或指定一个已在 AI 调度保存的渠道。渠道的模型随该渠道已保存的配置变化。旧授权缺少 `route` 时跟随默认，指定渠道缺少密钥、地址或模型时直接失败，不自动发送给其他服务商。路由由可信宿主管理，插件 RPC 不接受渠道、模型、地址和密钥参数。

- **测试连接** 使用当前插件的活跃授权，发送固定 ping，最多申请 512 个输出 Token。它检查渠道、授权、额度、频率和真实推理，可能计费。测试不读取插件历史，不启用人格共享，不把测试回复发送给插件。测试通过只表示宿主调用成功，插件自己的消息循环仍需单独验收。
- **统计** 按插件 ID 和 UTC 日汇总，北京时间 08:00 重置。成功率为成功数除以成功数与失败数之和，包含测试。进入授权会话的生成按最终结果计一次，协议校验、未授权拦截等会话前错误不计。最近失败只记录分类。重试不增加逻辑调用次数，每一次实际尝试都会重新检查授权、并发、每分钟限频和每日预算。授权修改不会重置用量。
- **重试** 仅明确可恢复的 HTTP 429 最多重试一次。默认等 1 秒，支持数值型 `Retry-After`，超过 3 秒、剩余预算不足、非数值等待、欠费、权限错误、断线和已经开始的流均不自动重发。插件不得在收到超时或部分输出后静默再请求。用量不完整时保守估算，最终账单以渠道为准。
- **撤销** 更换授权、停用、撤权或断开连接会使旧会话失效。已经显示的增量无法收回。调用方应在断开或本地等待超时时清理待处理请求，避免永久等待已丢弃的结果。

#### 可选流式输出

现有 `ai.generate`、`ai.chat` 及其返回结构保持不变。新版 SDK 在同一 `ai-generate` 能力下增加 `ai.stream`，参数和限制与 `ai.chat` 相同。旧宿主不支持时，在明确收到方法不存在且尚无任何增量后，可让用户选择普通调用。不要在不确定请求是否执行时重放。

```rust
use lumi_sdk::{Client, rpc::{AiChatMessage, AiChatRequest, AiDelta, Message, AI_DELTA}};

fn start(client: &mut Client) -> std::io::Result<u64> {
    let request = AiChatRequest::new(
        "用一句话回答", vec![AiChatMessage::user("介绍一下春分")], 256,
    );
    client.ai_stream(&request)
}

// 在已有的消息循环中调用，继续处理心跳、关闭及其他请求。
fn append(message: &Message, pending: u64, preview: &mut String) {
    if let Message::Call(call) = message {
        if call.id.is_none() && call.method == AI_DELTA {
            if let Ok(delta) = serde_json::from_value::<AiDelta>(call.params.clone()) {
                if delta.request_id == pending {
                    preview.push_str(&delta.text);
                }
            }
        }
    }
}
```

宿主按到达顺序转发 OpenAI 兼容 SSE 的 `choices[0].delta.content`。增量是无 RPC ID 的通知，例如 `{"jsonrpc":"2.0","method":"ai.delta","params":{"request_id":7,"text":"春分"}}`。不回复通知。并行调用请以请求 ID 分别缓存。最终按原请求 ID 解析 `AiChatResponse { text }`，用完整正文替换预览，避免重复追加。仅在最终成功后将内容加入插件自己的历史。若渠道返回普通 JSON，可能只有最终回复。流中断、超出限制或收到失败响应时标注未完成，不能把预览当作完整答案。

每个管道帧包含 JSON 封装后上限为 64 KiB。处理参数错误 `-32602`、人格能力不足 `-32003`、插件并发已满 `-32029` 和调用失败 `-32020`。开发验收至少覆盖两条并发流的 ID 隔离、中文跨块、普通 JSON、限流及重试、流中撤权、断流、渠道失效和每日限额。测试使用本地模拟服务与临时凭据。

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

参考 [crates/plugins/plugin-wallpaper/src/main.rs](../../crates/plugins/plugin-wallpaper/src/main.rs)：

1. **线程分离**：主线程运行 GUI 事件循环（如 `slint::run_event_loop_until_quit()`），独立后台线程运行 `lumi_sdk::Client` 的 Named Pipe 读写循环，通过 `mpsc` 通道与主线程通信，避免阻塞界面或错过 `plugin.ping` 心跳。
2. **延迟创建窗口与闲置回收**：默认采用**两阶段入口**——收到首条 `PANEL_OPEN_STANDALONE` / `PANEL_EMBED(visible: true)` / `open_panel` 前，主线程仅在纯 Rust 通道上阻塞等待，不创建 `AppWindow::new()`、不进入 `slint::run_event_loop`；独立窗口关闭或隐藏时必须上报 `rpc::PANEL_STANDALONE_CLOSED`，由宿主按第 5.4 节的后台任务条件判断是否开始闲置回收。
3. **优雅退出**：收到 `plugin.shutdown` 时先回复 `client.reply(id, Value::Null)`，再停止子线程与钩子、退出事件循环并以退出码 `0` 正常结束（禁止直接 `std::process::exit` 跳过清理），确保在 2 秒内释放 exe 文件锁；非常驻插件主动完成任务退出时（如开机调度结束），同样以退出码 `0` 退出，宿主不会将其误判为崩溃重试。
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

### 5.4 生命周期、UI 懒加载与资源红线

1. **生命周期与形态选择**
   - **默认按需启动**：所有新插件的 `manifest.json` 必须显式声明 `autostart`（默认 `false`），仅真正需要后台实时监听的插件允许设为 `true`。
   - **轻量数据插件优先**。能力均支持 `data` 且无需独立窗口或复杂交互时，使用 `data`，禁止引入 Slint。依赖 `ai-generate`、`persona-binding` 或 `sidecar-anchor` 时按第 1 节选择 Sidecar。
   - **优先 `native-panel`**：设置中心仅需表单、列表、开关等标准交互时，优先接入 `native-panel` 由宿主渲染，插件全程保持纯 Headless，不创建 Slint 窗口。
   - **进行中后台任务边界**：若 `autostart: false` 的插件在关闭窗口时仍有进行中的定时/监听任务（如倒计时重锁、实时守护），必须在关闭前明确提示用户停止任务或采取保活策略，禁止放任任务在 15 秒闲置回收时被静默中断。
2. **严格 UI 懒加载（Strict Lazy UI）**
   - **禁止启动即初始化窗口**：严禁在 `main()` 一启动就调用 `AppWindow::new()` 或构建 Slint 组件树。优先采用**两阶段入口**（Headless `mpsc::Receiver::recv()` 阻塞等待 → 收到首条显式显示/嵌入指令后再创建窗口并进入 `slint::run_event_loop`）；若因特殊原因已进入事件循环，则必须用 `RefCell<Option<Rc<Window>>>` 延迟创建窗口。
   - **无窗口态静默缓存 IPC**：窗口尚未创建或已隐藏时，收到宿主广播的 `THEME_CHANGED`、`SIDECAR_ANCHOR`、`MEDIA_STATE`、`CONFIG_APPLY` 等消息，只更新 Rust 内存中的状态字段，**严禁**调用 `slint::invoke_from_event_loop` 或读写任何 Slint 属性，避免在后台触发 GPU/字体子系统初始化。
3. **定时器与动效纪律（Hidden = Zero Cost）**
   - **动效强绑定可见性**：任何高频 `slint::Timer`（如 16ms 动画、粒子、进度刷新）必须在窗口可见时运行，窗口隐藏或关闭回调中第一时间 `stop()`（或跳过全部更新），并主动释放大尺寸 `slint::Image` 缓存（重置为 `Image::default()`）。
   - **禁止高频轮询 IPC**：不要使用 32ms/60ms 的 `slint::Timer` 轮询消息队列。Named Pipe 读取必须放在独立后台线程中阻塞等待，仅在收到有效指令且需要更新可见 UI 时才通过 `slint::invoke_from_event_loop` 唤醒事件循环。
4. **图像、通道与 Win32 资源红线**
   - **图片先降采样再进 UI**：壁纸、封面、图标等转成 `slint::Image` 前，必须在后台工作线程按实际渲染尺寸缩放（如预览图不超过 `256×256`）并立刻释放原图缓冲，解码前校验文件大小/尺寸上限；严禁将 4K 原图直接解码进内存或在启动阶段无条件全图解码。
   - **高频数据流禁止无界通道**：摄像头帧、音频频谱、拦截日志、状态进度等高频数据流向 UI 线程推送时，严禁使用无界 `mpsc::channel`，必须采用“最新值覆盖”（`Arc<Mutex<Option<T>>>` + 原子脏标记）或有界 `sync_channel` 丢旧保新；低频控制命令（`Shutdown`/`ApplyConfig`/`OpenPanel`）可使用普通通道避免互等死锁。
   - **系统资源 RAII 封装**：调用 `windows` crate 创建的 `HDC`、`HBITMAP`、`HICON`、`HANDLE`、COM 套间（`CoInitializeEx`）、系统钩子（`WinEventHook`/`ShellHook`）及全局热键，必须使用自定义 `Drop` 结构体管理释放，不在业务函数里手动散落清理调用。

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
2. 在 `%APPDATA%\Lumi\dev_plugins.json` 中登记映射（见下方示例）：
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

1. 将新插件加入 [scripts/pack_plugins.ps1](../../scripts/pack_plugins.ps1) 的 `$Plugins` 列表。
2. 生成扁平 `.zip` 与 `dist/plugins/registry.json`（联调可用 `-DebugBuild`）：
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1 -DebugBuild `
     -PrimaryBaseUrl "file:///F:/AiProject/AetherBar/dist/plugins" `
     -FallbackBaseUrl "file:///F:/AiProject/AetherBar/dist/plugins"
   ```
3. 在「设置中心 → 扩展中心 → 插件市场」填入 `F:/AiProject/AetherBar/dist/plugins/registry.json`，验证 **安装 → 修改配置 → 升级版本（验证 `config.json` 保留）→ 卸载** 全流程。

---

## 7. 新插件交付自检清单

- [ ] 使用 AI 的 Sidecar 已声明 `ai-generate`，验证未授权、指定渠道缺失、限额、撤权、流中断和普通响应降级。使用多轮时按插件、会话隔离历史，禁止传递或持久化宿主凭据。

- [ ] 源码位于 `crates/plugins/plugin-<id>/`，已加入根 `Cargo.toml` 的 `[workspace].members`，且**未**加入根 `[dependencies]`。
- [ ] `cargo tree -p lumi -e normal,build` 中无新插件 crate；插件运行时内部依赖仅有 `lumi-sdk`，Slint 插件构建依赖可含 `aether-ui`。
- [ ] `manifest.json` 通过 `Manifest::validate()`，字段均符合长度与类型限制，敏感字段使用 `secret_ref`。
- [ ] 带 Slint UI 的 Sidecar 已全部复用 `@aether-ui` 的 Theme / Design Tokens 与公共组件，未重复手写公共按钮、开关、卡片、分段控件或提示气泡。
- [ ] `cargo check --workspace` 与 `cargo test --workspace` 均 0 警告、0 失败。
- [ ] 若声明 `settings-sidebar`，验证安装后侧边栏独立入口、扩展中心隐藏该插件「配置」按钮与抽屉、保存与恢复默认、停止后编辑、重启和卸载移除；管理面板优先接入 `native-panel`（验证 `PanelView::valid()`、草稿不被轮询覆盖、单帧 < 64 KiB），仅特殊界面走 `panel.embed` 且必须使用 `lumi_sdk::panel::EmbedController`。
- [ ] 若声明 `standalone-window`，验证「独立窗口 ↗」入口位置（有独立页在顶栏右侧，无独立页在扩展详情弹窗操作区）、在嵌入态点击后确实弹出独立顶层窗、关闭设置中心不影响独立窗，以及嵌入类插件手动点击「收回至设置中心」可重新嵌入、通过关闭按钮与 `Alt+F4`/任务栏关闭独立窗后均上报 `panel.standalone_closed` 自动收回。
- [ ] 若声明 `desktop-widget`，验证 `desktop_widgets` 声明与 `WidgetUpdate::valid()`，停止/卸载后缓存自动清理。
- [ ] 在扩展中心验证了配置保存/热应用、重启恢复、Reload、停止与卸载。
- [ ] 压缩包根目录平铺且不含 `config.json`，通过 SHA-256 校验安装。
- [ ] **资源与生命周期验收（任务管理器“内存”列 / 专用工作集，盯 1 分钟 + 反复开关面板 5 次）**：
  - 未打开/未启用时，`autostart: false` 插件进程数为 `0`（占用 `0 MB`）；
  - 后台常驻型插件静置内存 `< 5 MB`（纯计算 `data` 插件目标 `< 2 MB`），空闲 CPU、GPU 按[性能预算与采样要求](../development/PERFORMANCE.md)实测；
  - 带 UI 的按需插件打开后静置无动画时 CPU `< 1%`；无可见窗口且无有效保活任务时检查 **15 秒**闲置回收及实际退出时间；
  - 连续开关面板 5 次后，句柄数、GDI 对象数与线程数无持续增长。
- [ ] 按[项目规范第 9 节](../../AGENTS.md)在已建索引的仓库同步 CodeGraph。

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
- 参考 [序曲](../../crates/plugins/plugin-startup/src/main.rs) 的确认回传和 [静界](../../crates/plugins/plugin-netguard/src/main.rs) 的加载结束通知。外部插件无需引入 lumi-settings 或 lumi-core。
