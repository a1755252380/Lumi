# Lumi（微光）插件开发教程与接口规范

本文档面向后续所有新功能开发，定义 Lumi（微光）插件的**目录与文件规范**、**`manifest.json` 契约**、**SDK 与 IPC 接口规范**、**本地联调与打包发布流程**。

> 本文覆盖独立可执行插件。当前仓库提供实时工资数据插件和壁纸联动 Sidecar。宿主模块的目录与接入规则见 [项目目录结构](PROJECT_STRUCTURE.md) 和 [模块接入指南](MODULE_GUIDE.md)。

---

## 1. 插件分类与选型

| 类型 | `manifest.kind` | 适用场景 | 内部依赖限制 | 官方参考实现 |
| --- | --- | --- | --- | --- |
| **轻量数据插件** | `"data"` | 无可见窗口，后台采集/计算数据并推送到灵动岛插槽 | 仅依赖 `lumi-sdk`（禁止引入 `lumi-core`、`lumi-render` 或 GUI 框架） | `plugin-salary` |
| **独立窗口 Sidecar 插件** | `"sidecar"`（或 `"window"`） | 需要独立 UI 窗口（如 Slint/Win32 面板）且与主程序双向联动 | 仅依赖 `lumi-sdk`（可自行引入 `slint`、Win32 等第三方库） | `plugin-wallpaper` |

---

## 2. 目录结构与文件规范

### 2.1 源码目录布局

所有官方/内置开发的插件统一放在 `crates/plugins/plugin-<id>/`，并在根 `Cargo.toml` 的 `[workspace].members` 中登记（**禁止**加入根 `[dependencies]`）：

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

## 3. `manifest.json` 规范

`manifest.json` 采用 `#[serde(deny_unknown_fields)]` 严格校验（上限 32 KiB），任何未定义字段都会导致校验失败。

### 3.1 顶层字段

```json
{
  "manifest_version": 1,
  "id": "pomodoro",
  "name": "番茄钟",
  "version": "0.1.0",
  "kind": "data",
  "entry": "plugin-pomodoro.exe",
  "protocol": { "min": 1, "max": 1 },
  "capabilities": [],
  "slots": [ ... ],
  "settings_schema": [ ... ]
}
```

- `manifest_version`：当前固定为 `1`。
- `protocol`：`{ "min": 1, "max": 1 }`（当前协议版本 `lumi_sdk::PROTOCOL_VERSION = 1`）。
- `capabilities`：可选能力声明（最多 32 项，每项须符合 `valid_id`），如天气插件使用 `["ambient-reaction"]` 以允许触发机器人环境表情。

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

---

## 4. SDK 与接口规范

### 4.1 通信协议（JSON-RPC 2.0 over Named Pipe）

- 传输层：UTF-8 编码、`\n`（LF）分帧的 JSON-RPC 2.0，单帧上限 **64 KiB**（`lumi_sdk::MAX_FRAME`），限流 120 帧/秒。
- 宿主启动插件时自动通过命令行参数传入专用 Named Pipe 路径，插件调用 `Client::from_host_args("<id>")` 即可完成连接、握手（`plugin.hello`）并接收初始快照（`host.snapshot`）。

#### 双向 RPC 方法一览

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
| 宿主 → 插件 | `config.apply` | Request | 用户在扩展中心保存新配置后下发；若 `revision > current` 须生效并回复 `Null`，校验失败回复 `-32602` |
| 宿主 → 插件 | `action.invoke` | Request | 用户点击灵动岛卡片或按钮时触发（`SlotAction { address, action }`） |
| 宿主 → 插件 | `sidecar.anchor` | Notify | 仅发送给声明 `sidecar-anchor` 的 Sidecar。参数为 `{ bounds: [left, top, right, bottom], dpi, edge }` 或 `null` |
| 宿主 → 插件 | `theme.changed` | Notify | 主程序主题变化广播（`ThemeChanged { light: bool }`） |
| 宿主 → 插件 | `media.state` | Notify | 主程序媒体播放状态变化广播（`MediaState { playing: bool }`） |
| 宿主 → 插件 | `plugin.shutdown` | Request | 优雅退出请求（更新/卸载/停止/主程序退出时发送），**必须在 2 秒内回复 `Null` 并退出进程**，否则宿主强制结束 |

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
- [ ] `cargo tree -p lumi -e normal,build` 中无新插件 crate；插件自身内部依赖仅有 `lumi-sdk`。
- [ ] `manifest.json` 通过 `Manifest::validate()`，字段均符合长度与类型限制，敏感字段使用 `secret_ref`。
- [ ] `cargo check --workspace` 与 `cargo test --workspace` 均 0 警告、0 失败。
- [ ] 在扩展中心验证了配置保存/热应用、重启恢复、Reload、停止与卸载。
- [ ] 压缩包根目录平铺且不含 `config.json`，通过 SHA-256 校验安装。
- [ ] 提交前执行 `codegraph index` 同步代码图谱。
