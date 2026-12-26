# Lumi 表情事件线制作与导入操作

字段、信号、仲裁和 Rust 接入以[事件线接入规范](../docs/features/TIMELINE_SPEC.md)为准，既有触发行为见[表情时间线](../docs/features/ROBOT_EXPRESSION_TIMELINE.md)。本文说明文件准备、脚本预演与导入操作。

准备好 `.json` 和配套的可选 `.rs` 后，双击或拖拽至 `build/import_emoji_script.bat`，在菜单中选择对应操作。

---

## 1. 如何使用 `build\import_emoji_script.bat`（无需命令行）

### 方式一：直接双击打开交互菜单（推荐）

1. 将制作好的 `.json`（及同名 `.rs`，如有）放入 `build\` 目录（或任意目录）。
2. 双击运行 `build\import_emoji_script.bat`，界面会显示主菜单：
   - **`[1]` 新增事件线**：导入全新事件线到 Rust 源码，自动运行冲突预检与自动注册。
   - **`[2]` 更新已有事件线**：直接原地覆盖同名的内联配置与 `.rs`，刷新注册。
   - **`[3]` 预演校验**：只检查 JSON 语法、字段规范、表情枚举、重复/冲突预警与注册计划，**不修改任何文件**。
   - **`[4]` 查看当前项目全部 Rust 内置事件线**：按类别列出全部事件线及其接管状态（`[已注册接管]` / `[未接管]`）。
   - **`[5]` 检测重复与冲突事件线**：全项目体检，自动排查**同名冲突、异名同触发域冲突、表情序列相似度 >= 80% 的疑似重复事件线、以及未接管孤儿模块**。
   - **`[6]` 清理冗余 / 冲突模块**：交互式选择保留哪一个（支持按冲突组选保留、清理未接管孤儿模块、或从全部侧边剧本/独立模块中选择删除），自动同步清除 `mod.rs`、`timeline_registry.rs`、`side_dodge_scripts.rs` 中的引用与 `.rs` 文件。
   - **`[0]` 退出**
3. 选择 `[1] / [2] / [3]` 后，可选择：
   - **`[1]` 从 `build\` 目录自动扫描选择**：脚本会自动列出 `build\` 下的 `.json` 及同名 `.rs`，输入编号即可。
   - **`[2]` 手动拖入路径**：将任意位置的文件或文件夹拖进窗口回车即可。

### 方式二：直接把文件或文件夹拖到 `build\import_emoji_script.bat` 上

1. 选中 1 个或多个 `.json` / `.rs` 文件（或整个文件夹），直接拖到 `build\import_emoji_script.bat` 图标上松手。
2. 窗口会自动弹出操作选择：
   - **`[1]` 新增导入**（遇到已存在时逐个询问）
   - **`[2]` 更新已有事件线**（直接覆盖）
   - **`[3]` 仅预演校验**
   - **`[0]` 取消**

> **同名自动配对规则**：若文件名为 `xxx.json` 和 `xxx.rs`，脚本会自动成对处理；若本次仅拖入 1 个 `.json` 和 1 个 `.rs`，即使不同名也会自动配对。

---

## 2. 事件线四大场景的引入规范总览

制作事件线前，请先明确本次属于哪一类操作与哪一种触发模式：

### 2.1 按操作类型划分：新增 vs 更新

| 操作类型 | 文件准备要求 | 脚本自动完成的工作 | 必须遵守的约束 |
| :--- | :--- | :--- | :--- |
| **新增事件线** | 使用**全局唯一**的 `id` / `script_id`（小写字母 + 数字 + 下划线，不得与现有重名） | 1. 侧边剧本直接内联写入 `src/modules/island/side_dodge_scripts.rs` 的 `BUILTIN_SCRIPTS`<br/>2. 独立/随机事件线直接内联生成或写入 `src/modules/island/<id>.rs`（自动把 `include_str!("...json")` 替换为内联原始字符串），并自动挂载到 `src/modules/island/mod.rs` | - 新增 `event_timeline` / `random_pool` 且带状态机 `.rs` 时，脚本已完成纯 Rust 源码写入与模块挂载，还需在 `scene.rs`（或对应调度器）中实例化控制器并接通输入源。<br/>- 新增 `side_dodge` 剧本无需改任何业务代码，重新编译即生效。 |
| **更新已有事件线** | 保持与原事件线**完全一致**的 `id` / `script_id` / 文件名 | 1. 侧边剧本原地替换 `side_dodge_scripts.rs` 中同名 `BUILTIN_SCRIPTS` 内联条目（以及配对 `pub mod`）<br/>2. 独立/随机事件线原地更新 `src/modules/island/<id>.rs`（支持仅传入 `.json` 原地替换该 `.rs` 中的 `DEFAULT_JSON`）<br/>3. 不会在 `BUILTIN_SCRIPTS` 或 `mod.rs` 中产生重复条目 | - 不得随意删除仍在运行的旧版必需字段。<br/>- 项目已全面采用**纯 Rust 源码内联模式**（零外部 JSON 依赖），所有新增/更新后需运行 `cargo check` 并通过 `build\build_release.bat` 编译生效。 |

### 2.2 按是否含「自动随机事件线」划分（核心分类规范）

脚本通过 JSON 顶层的 `category` 与 `auto_random` 字段（未填写时也会按结构自动推断）判断归属目录与引入方式：

| 模式 | `category` 值 | `auto_random` 值 | 写入的 Rust 源码位置 | 适用场景 |
| :--- | :---: | :---: | :--- | :--- |
| **A. 侧边避让自动随机剧本** | `"side_dodge"`（可省略，含 `script_id + phases` 自动识别） | `true`（默认参与侧边随机池） | 直接内联写入 `src/modules/island/side_dodge_scripts.rs` 的 `BUILTIN_SCRIPTS`（可选附带 `pub mod`） | 窗口靠近灵动岛左/右侧或双侧夹击时的交互剧本；单侧随机不连续重复，双侧仅从含 `both`/`sandwich` 的 ID 中抽取 |
| **B. 通用自动随机事件线** | `"random_pool"` | **`true`** | 直接内联写入 `src/modules/island/<id>.rs` 并挂载到 `src/modules/island/mod.rs` | 闲时发呆彩蛋、节日/时段随机小剧场、陪伴随机互动等需要按权重自动抽取的事件线 |
| **C. 确定性事件线（非随机）** | `"event_timeline"`（可省略，非以上两类默认归入） | **`false`** | 直接内联写入 `src/modules/island/<id>.rs` 并挂载到 `src/modules/island/mod.rs` | 认证（Windows Hello / UAC）、摄像头/麦克风隐私守护、低电量/配额告警、番茄钟、游戏状态等**必须由明确事件触发、禁止随机误触**的事件线 |

---

## 3. 各文件必须携带的内容规范

### 3.1 通用元信息头（推荐所有新事件线统一携带）

为保证脚本与未来运行时能 100% 通用解析，建议所有新制作的 `.json` 在顶层携带以下元信息字段：

```json
{
  "version": "1.0",
  "id": "my_timeline_id",
  "name": "事件线中文名称",
  "category": "event_timeline",
  "trigger_domain": "window_avoidance",
  "auto_random": false
}
```

| 字段 | 必填性 | 说明 |
| :--- | :---: | :--- |
| `version` | 建议必填 | 配置版本号（如 `"1.0"`），更新迭代时递增（如 `"1.1"`）。 |
| `id`（侧边剧本用 `script_id`） | **必填** | 小写英文 + 数字 + 下划线（如 `privacy_auth`、`curious`）；决定落盘文件名与 Rust 模块名。 |
| `name`（侧边剧本用 `script_name`） | 建议必填 | 便于在脚本 `[4] 查看全部事件线` 列表中直观展示的中文名。 |
| `category` | 建议必填 | `"side_dodge"` / `"random_pool"` / `"event_timeline"` 三选一。 |
| `trigger_domain` | **强烈建议** | 触发域标识（如 `"window_avoidance"`、`"privacy_auth"`、`"quiet_sleep"`、`"music_cadence"` 等）。用于脚本的**异名同域冲突检测**，以及在 `TimelineRegistry` 接管某域时自动抑制旧硬编码。 |
| `auto_random` | **必填（除 `side_dodge` 外）** | `true` 表示允许纳入自动随机抽取；`false` 表示仅由明确事件触发，禁止自动随机触发。 |

---

### 3.2 类型 A：侧边避让自动随机剧本（`side_dodge`）文件内容规范

#### 1) 单剧本 JSON（`<id>.json`）必须携带的字段

| 字段 | 必填 | 类型 | 规范说明 |
| :--- | :---: | :---: | :--- |
| `script_id` | **是** | `string` | 唯一标识。**约定**：名称包含 `both` 或 `sandwich` 自动归为**双侧夹击随机池**；否则归为**单侧靠近随机池**（引擎自动避免连续两次抽中同一剧本）。 |
| `script_name` | 建议 | `string` | 剧本中文名。 |
| `mirror_by_side` | 否 | `bool` | 是否按左/右侧自动镜像水平偏移。 |
| `phases`（或 `timeline`） | **是** | `Phase[]` | 主时间线阶段数组（至少 1 项），每项含 `start_ms`（或 `enter_ms`，从 `0` 开始）、`expression`（或 `state_id`）、`gesture`（或 `hand_pose`）、`fx`、可选位姿参数 `base_offset_x / scale_x / scale_y / base_tilt_deg / eye_offset / body_shift`。 |
| `dwell_pool` | 否 | `Phase[]` | 长时间停留后的自动轮换随机池（若不需要可留空 `[]`）。 |
| `dwell_start_ms` | 否 | `u64` | 停留满多少毫秒切入 `dwell_pool`，缺省 `5000`。 |
| `dwell_swap_interval_ms` | 否 | `u64` | `dwell_pool` 每次轮换间隔，缺省 `3200`（最小 `500`）。 |
| `leave_phase`（或 `exit_relief`） | 否 | `Phase` | 窗口移开时的收尾表情，缺省映射为 `Happy`。 |
| `exit_relief_ms` | 否 | `u64` | 收尾表情持续时间（运行时钳制在 `800 ~ 3500ms`，缺省 `2000`）。 |

#### 2) 多剧本合集 JSON（`bundle.json`）必须携带的字段

当一次导入或批量更新多个侧边剧本时，可将它们打包在同一个 JSON 中，脚本会自动拆分落盘：

```json
{
  "version": "1.0",
  "category": "side_dodge",
  "dwell_start_ms": 5000,
  "dwell_swap_interval_ms": 3200,
  "exit_relief_ms": 900,
  "exit_relief": { "expression": "pop_relief", "gesture": "wipe_brow", "fx": "sigh" },
  "scripts": {
    "shy": {
      "name": "社恐小可爱",
      "timeline": [
        { "start_ms": 0, "expression": "side_glance", "gesture": "none", "fx": "question" },
        { "start_ms": 600, "expression": "shy_shrink", "gesture": "cover_chest", "fx": "sweat" }
      ],
      "dwell_pool": [
        { "expression": "tremble_shy", "gesture": "cover_eyes", "fx": "sweat" }
      ]
    }
  }
}
```

#### 3) 配对 `.rs`（可选）规范

- 仅用于附带参考状态机/结构体，脚本会将其包裹为 `pub mod <safe_id> { ... }` 写入 `src/modules/island/side_dodge_scripts.rs`。
- **禁止**在文件头部写 `#![...]` 顶层 crate 属性。

---

### 3.3 类型 B：通用自动随机事件线（`random_pool`）文件内容规范

当你需要新增一套「平时自动随机触发」的小剧场或随机陪伴事件线时，JSON 必须携带以下控制字段：

| 字段 | 必填 | 类型 | 规范说明 |
| :--- | :---: | :---: | :--- |
| `version` / `id` / `name` | **是** | `string` | 通用元信息头。 |
| `category` | **是** | `string` | 固定为 `"random_pool"`。 |
| `auto_random` | **是** | `bool` | 固定为 `true`。 |
| `weight` | **是** | `u32` | 随机抽中权重（正整数，默认 `10`；数值越大越容易被抽中）。 |
| `avoid_repeat` | 建议 | `bool` | 是否避免连续两次抽中本事件线（建议 `true`）。 |
| `cooldown_ms` | 建议 | `u64` | 触发后最短冷却间隔（毫秒），防止刷屏。 |
| `allowed_styles` | 建议 | `string[]` | 允许触发的陪伴风格：`["playful"]` 或 `["playful", "balanced"]`（`quiet` 模式下不触发）。 |
| `time_window` | 否 | `{ start_hour, end_hour }` | 限定触发时段（如午后 `13~15` 或深夜 `23~5`），省略表示全天。 |
| `phases` | **是** | `Stage[]` | 顺序播放的阶段数组，每阶段含 `expression`、`gesture`、`fx`、`priority`（通常为 `"Ambient"`）、`duration_ms`。 |

**最小可用模板（`<id>.json`）**：

```json
{
  "version": "1.0",
  "id": "afternoon_tea",
  "name": "午后犯困喝咖啡小剧场",
  "category": "random_pool",
  "auto_random": true,
  "weight": 10,
  "avoid_repeat": true,
  "cooldown_ms": 180000,
  "allowed_styles": ["playful", "balanced"],
  "time_window": { "start_hour": 13, "end_hour": 16 },
  "phases": [
    { "expression": "Yawn",   "gesture": "Stretch", "fx": "zzz",   "priority": "Ambient", "duration_ms": 2000 },
    { "expression": "Coffee", "gesture": "Wave",    "fx": "steam", "priority": "Ambient", "duration_ms": 2500 },
    { "expression": "Happy",  "gesture": "ThumbsUp","fx": "sparkle","priority": "Ambient", "duration_ms": 1500 }
  ]
}
```

---

### 3.4 类型 C：确定性事件线 / 状态机（`event_timeline`）文件内容规范

适用于由明确系统或业务状态驱动的事件线（如 `privacy_auth`、游戏状态、番茄钟、系统安全提醒等），**不参与自动随机**。

#### 1) `<id>.json` 必须携带的内容

- 顶层建议包含 `"version"`、`"id"`、`"name"`、`"category": "event_timeline"`、`"auto_random": false`（若省略 `category`/`auto_random`，脚本也会自动归为 `event_timeline`）。
- 各业务分组下的每个阶段对象必须携带以下 5 个标准字段：

| 字段 | 必填 | 类型 | 说明 |
| :--- | :---: | :---: | :--- |
| `expression` | **是** | `string` | 必须是第 4 节中 72 个标准 `Expression` 枚举之一（精确匹配）。 |
| `gesture` | **是** | `string` | 标准 `Gesture` 枚举或 `"None"`。 |
| `fx` | 建议 | `string` | 微特效标识（如 `scan_line`、`dot_green`、`sigh`、`none`）。 |
| `priority` | **是** | `string` | `"Alert"` / `"Interactive"` / `"Event"` / `"Ambient"`。 |
| `duration_ms` | **是** | `u64 \| null` | 临时阶段毫秒数；`null` 表示常驻直到外部状态结束。 |

#### 2) 配对 `<id>.rs` 必须携带的内容

脚本会将其写入 `src/modules/island/<id>.rs`，并自动在 `src/modules/island/mod.rs` 追加 `mod <id>;`（已存在则不重复添加）。`.rs` 文件应满足：

1. **内置配置常量（支持自动内联）**：
   - 脚本导入时会自动将 `.rs` 中的 `include_str!("...json")` 或已有 `const DEFAULT_JSON: &str = r##"..."##;` 替换为最新的内联原始字符串，无需依赖外部 JSON 文件：
     ```rust
     pub const DEFAULT_JSON: &str = r##"{ ... }"##;
     ```
2. **外部配置可选回退**：可保留 `load_embedded()` 直接解析 `DEFAULT_JSON`。
3. **实现 `IslandTimeline` trait 以支持脚本自动注册接管（推荐）**：
   - 只要结构体实现了 `Default` 与 `super::timeline_registry::IslandTimeline`，`build\import_emoji_script.bat` 在导入或更新时就会自动向 `src/modules/island/timeline_registry.rs` 写入注册调用，`Scene` 会自动调度并接管对应 `trigger_domain`，无需手动修改 `scene.rs`：
     ```rust
     use super::timeline_registry::{IslandTimeline, TimelineContext, TimelineDirective};

     impl Default for MyTimelineController {
         fn default() -> Self { /* 从 DEFAULT_JSON 初始化 */ }
     }

     impl IslandTimeline for MyTimelineController {
         fn id(&self) -> &'static str { "my_timeline_id" }
         fn trigger_domain(&self) -> &'static str { "my_domain" }
         fn auto_random(&self) -> bool { false }
         fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective> {
             // 推荐：直接将 JSON 阶段配置映射为指令（duration_ms 为 None 时自动转为常驻心情）
             // Some(TimelineDirective::from_stage(&stage.expression, &stage.priority, stage.duration_ms))
             //
             // 或使用强类型构造（注意参数个数与类型，切勿传入 5 个字符串参数）：
             // Some(TimelineDirective::reaction(Expression::Happy, 1.2, ReactionPriority::Event))
             // Some(TimelineDirective::mood(Expression::Shield, ReactionPriority::Interactive))
             None
         }
     }
     ```
   - **`TimelineDirective` 构造签名（定义于 `src/modules/island/timeline_registry.rs`）**：
     - `TimelineDirective::from_stage(expression: &str, priority: &str, duration_ms: Option<u64>) -> TimelineDirective`（推荐用于 JSON 阶段配置）
     - `TimelineDirective::reaction(expression: Expression, duration_secs: f32, priority: ReactionPriority) -> TimelineDirective`（临时反应，3 个强类型参数）
     - `TimelineDirective::mood(expression: Expression, priority: ReactionPriority) -> TimelineDirective`（常驻心情，2 个强类型参数）
   - **`TimelineContext` 当前可用字段（严禁访问未定义字段，如需新增系统状态须同步扩展 `timeline_registry.rs` 与 `scene.rs`）**：

     | 字段名 | 类型 | 说明 |
     | :--- | :--- | :--- |
     | `companion_style` | `RobotCompanionStyle` | 灵动岛陪伴风格（`Quiet` 时注册中心不会触发） |
     | `video_playing` | `bool` | 是否正在播放视频 |
     | `music_playing` | `bool` | 是否正在播放音乐（非视频） |
     | `in_work_hours` | `bool` | 当前是否处于工作时段 |
     | `avoidance_near` | `bool` | 前景窗口靠近灵动岛 |
     | `avoidance_shifted` | `bool` | 灵动岛已侧移避让 |
     | `avoidance_covered` | `bool` | 灵动岛被窗口遮挡/挤压 |
     | `foreground_fullscreen` | `bool` | 前景窗口处于全屏 |
     | `foreground_maximized` | `bool` | 前景窗口处于最大化 |
     | `auth_status` | `Option<super::system_auth::SystemAuthStatus>` | 系统认证状态（当前默认 `None`，待接入系统事件源） |
     | `camera_on` | `bool` | 摄像头是否开启（当前默认 `false`，待接入硬件监听） |
     | `mic_on` | `bool` | 麦克风是否开启（当前默认 `false`，待接入硬件监听） |
4. **不要包含 `main()` 或 `#![...]` 顶层 crate 属性**，确保能作为 `src/modules/island` 子模块直接通过 `cargo check`。

---

### 3.5 单时间线内含多剧本随机调用（`variants` 规范）

当**单条独立事件线**（非侧边避让，例如窗体避让、午休彩蛋、特定状态触发等）需要在**同一个模块内部随机抽选多套剧本**时，请统一使用 `variants` 数组结构：

#### 1) 必须遵守的防混淆规则
- 顶层**必须显式声明** `"category": "event_timeline"` 或 `"category": "random_pool"`。
- **推荐统一使用 `"variants"` 作为多剧本数组字段名**（不要在省略 `category` 的情况下使用顶层 `"scripts"`，以免被脚本识别为侧边避让多剧本合集）。

#### 2) 推荐字段清单

| 字段 | 必填 | 类型 | 说明 |
| :--- | :---: | :---: | :--- |
| `category` | **是** | `string` | `"event_timeline"`（由明确事件触发，触发后内部多剧本随机）或 `"random_pool"`（平时自动随机触发）。 |
| `trigger_domain` | **是** | `string` | 该时间线所属的唯一触发域，用于脚本异名冲突检测。 |
| `auto_random` | **是** | `bool` | `true` 表示允许自动随机调度；若仅在特定事件发生时内部随机选剧本，设为 `false`（内部随机由 `avoid_repeat` + `variants` 控制）。 |
| `avoid_repeat` | 建议 | `bool` | 建议 `true`：本次触发抽选剧本时避开上一次抽中的 `variant_id`。 |
| `variants` | **是** | `Variant[]` | 剧本列表（至少 2 项）：每项包含 `variant_id`、`name`、`weight`（默认 `1`）、`phases`（以及可选 `dwell_pool` / `leave_phase`）。 |

#### 3) 标准 JSON 模板（单时间线多剧本随机）

```json
{
  "version": "1.0",
  "id": "break_reminder",
  "name": "久坐休息多剧本提醒",
  "category": "event_timeline",
  "trigger_domain": "break_reminder",
  "auto_random": false,
  "avoid_repeat": true,
  "variants": [
    {
      "variant_id": "stretch_gentle",
      "name": "温柔伸懒腰",
      "weight": 10,
      "phases": [
        { "expression": "Stretch", "gesture": "Stretch", "fx": "none",  "priority": "Ambient", "duration_ms": 2200 },
        { "expression": "Happy",   "gesture": "Wave",    "fx": "spark", "priority": "Ambient", "duration_ms": 1400 }
      ]
    },
    {
      "variant_id": "coffee_boost",
      "name": "喝杯咖啡提神",
      "weight": 10,
      "phases": [
        { "expression": "Yawn",   "gesture": "Stretch", "fx": "zzz",   "priority": "Ambient", "duration_ms": 1800 },
        { "expression": "Coffee", "gesture": "ThumbsUp","fx": "steam", "priority": "Ambient", "duration_ms": 2000 }
      ]
    }
  ]
}
```

#### 4) 配对 `.rs` 内部随机抽选约定
- 控制器在状态从“未触发 → 触发”的边沿调用加权随机选剧本（避开 `last_variant_id`），在本次事件线持续期间锁定该剧本推进 `phases`，结束后释放锁定。
- 实现 `Default` + `super::timeline_registry::IslandTimeline` 后，直接用 `build\import_emoji_script.bat` 导入即可自动内联配置并注册到 `TimelineRegistry`。

---

## 4. 标准枚举字典速查

### 4.1 `ReactionPriority`（抢占优先级：高覆盖低）

`Alert` (3) > `Interactive` (2) > `Event` (1) > `Ambient` (0)

### 4.2 `Gesture`

`None`、`Wave`、`Peace`、`ThumbsUp`、`Heart`、`Clap`、`Cover`、`ChinRest`、`Raise`、`Beat`、`Typing`、`Beckon`、`Push`、`Wipe`、`Shrug`、`Stretch`

### 4.3 标准 `Expression`（72 个）

- **日常**：`Idle`, `Happy`, `Shy`, `Sleepy`, `Peek`, `Sad`, `Dizzy`, `Angry`, `Surprised`, `Annoyed`
- **陪伴**：`Yawn`, `Watching`, `Stretch`, `Daydream`, `Wink`, `Love`, `Shocked`, `Smug`
- **音乐**：`Vibing`, `Singing`, `Rock`, `Chill`, `DJ`, `Bass`, `MusicSad`, `Muted`
- **工作**：`Thinking`, `Working`, `Done`, `Error`, `Boss`, `Overtime`, `Coffee`, `Overloaded`
- **工资**：`Money`, `Slacking`, `Offwork`
- **AI**：`Idea`, `Praise`, `Confused`, `Listening`, `Scanning`, `Proud`
- **天气**：`Sunny`, `Rainy`, `Cold`, `Thunder`, `Snow`, `Hot`, `Night`, `Wind`
- **系统**：`Charging`, `LowAlert`, `DropReady`, `Notify`, `Chewing`, `Offline`, `Shield`
- **避让**：`Wary`, `Yielding`, `Relieved`, `Squeezed`, `Pushing`
- **游戏**：`GameFocus`, `GameWin`, `GameLost`, `GameMvp`, `GameLag`
- **彩蛋**：`Cat`, `Ghost`, `Alien`, `Angel`

> 注：仅 `side_dodge` 剧本允许在 `expression` 中使用非标准别名（引擎会按 `freedom/relief/happy/wave → Happy`、`yawn → Yawn`、`flat/zzz/sleep → Sleepy`、`dizzy → Dizzy`、`sad/give_up/sigh → Sad`、`angry/anger/frown/hmph/annoyed/struggle/push_effort/tsundere/steam → Angry`、`sparkle/done → Done`、`think/read_scan/question → Thinking`、`surrender/hands_up/sweat/squish → LowAlert`、`dumpling/shy/blush/look_away → Shy`、`panic/alert/shock → Shocked`、`love/heart → Love`、`wink → Wink`、`curious/peek/glance/fan → Peek` 顺序回退映射）。`random_pool` 与 `event_timeline` 请一律使用标准 `Expression` 枚举名。

---

## 5. 引入与更新收尾核对清单

1. **预演通过**：在 `build\import_emoji_script.bat` 中先选 `[3] 预演校验`，确认无 JSON 报错、无未命中枚举告警、无 `include_str!` 路径不匹配提示。
2. **正式引入 / 更新**：在菜单中选 `[1] 新增事件线` 或 `[2] 更新已有事件线`。
3. **验证与构建**：
   - 执行 `cargo check` 确认全部 Rust 源码编译无误。
   - 需要发布构建时按[项目构建分工](../AGENTS.md)由用户运行 `build\build_release.bat`。
