# Lumi（微光）灵动岛表情互动与事件线接入规范

本文档定义 Lumi（微光）灵动岛表情事件线的统一信号总线、优先级仲裁规则、五种标准形态、左右镜像（朝向）策略以及 `.timeline.json` 导入契约。遵循本规范的新增互动，只需放入配置文件或实现 `IslandTimeline` 并执行 `build/import_emoji_script.bat`，无需反复修改 `scene.rs` 与 `timeline_registry.rs`。

---

## 1. 信号总线规范（`TimelineContext`）

所有事件线模块均为只读消费者，统一从 `TimelineContext` 获取当前帧/轮询周期的快照，不再各自私自调用 Windows API 轮询。

### 1.1 已有信号（保持兼容）

| 字段                    | 类型                       | 说明                                        |
|:----------------------- |:-------------------------- |:------------------------------------------- |
| `companion_style`       | `RobotCompanionStyle`      | `Playful` / `Balanced` / `Quiet`            |
| `video_playing`         | `bool`                     | 当前是否在播放视频                          |
| `music_playing`         | `bool`                     | 当前是否在播放纯音乐                        |
| `in_work_hours`         | `bool`                     | 是否处于配置的工作时段                      |
| `avoidance_near`        | `bool`                     | 窗口靠近触发警惕                            |
| `avoidance_shifted`     | `bool`                     | 窗口逼近触发侧移避让                        |
| `avoidance_covered`     | `bool`                     | 窗口挤压/遮挡（`HalfSqueezed` / `Covered`） |
| `foreground_fullscreen` | `bool`                     | 前台全屏                                    |
| `foreground_maximized`  | `bool`                     | 前台最大化                                  |
| `auth_status`           | `Option<SystemAuthStatus>` | 系统认证状态                                |
| `camera_on` / `mic_on`  | `bool`                     | 摄像头 / 麦克风硬件占用状态                 |

### 1.2 扩展信号（一次性补齐）

| 分组                                       | 字段                       | 类型                    | 说明                                                            |
|:------------------------------------------ |:-------------------------- |:----------------------- |:--------------------------------------------------------------- |
| **全局门控与空间**                         | `dnd_enabled`              | `bool`                  | 系统或应用免打扰模式是否开启（用于全局静默门控）                |
|                                            | `avoidance_side`           | `AvoidanceSide`         | 侧边窗口靠近方向：`None` / `Left` / `Right` / `Both`            |
| **时间与节律**                             | `local_minute`             | `u16`                   | 当天分钟数（`0..=1439`）                                        |
|                                            | `weekday`                  | `u8`                    | 星期（`1` = 周一 … `7` = 周日）                                 |
|                                            | `idle_secs`                | `u32`                   | 系统无键鼠输入秒数                                              |
|                                            | `active_streak_secs`       | `u32`                   | 连续活动时长（静置满 `120s` 后归零，用于工作疲劳阶梯提醒）      |
|                                            | `typing_streak_secs`       | `u32`                   | 纯键盘连续专注输入时长（无鼠标操作且间隔 `<= 8s` 时累计）       |
| **指针与手势**                             | `cursor_rel`               | `Option<(f32, f32)>`    | 光标相对岛中心的归一化坐标（超出感知区为 `None`）               |
|                                            | `cursor_speed_px_s`        | `f32`                   | 光标瞬时移动速率（px/s）                                        |
|                                            | `pointer_held_on_robot_ms` | `u32`                   | 左键按住 `PokeRobot` 区域的持续时长（ms）                       |
|                                            | `poke_triggered`           | `bool`                  | 本周期是否触发单击戳一戳（单 tick 脉冲）                        |
|                                            | `drag_hovering`            | `bool`                  | 文件拖拽正悬停于灵动岛上方                                      |
| **媒体与系统状态**                         | `audio_energy`             | `f32`                   | 当前音频归一化能量（`0.0..=1.0`，用于副歌高潮检测）             |
|                                            | `weather_expression`       | `Option<Expression>`    | 当前生效的天气/插件环境表情（如 `Sunny` / `Rainy` / `Snow`）    |
|                                            | `network_online`           | `bool`                  | 网络连通状态（持续状态，经 2s 防抖）                            |
|                                            | `cpu_load_pct`             | `u8`                    | CPU 占用率（`0..=100`，持续状态，低频采样）                     |
| **系统脉冲**<br>*(单 tick 有效，读完即清)* | `notify_channel`           | `Option<NotifyChannel>` | 通知来源分类：`Work`（飞书/企微）/ `Social`（微信/QQ）/ `Other` |
|                                            | `notify_burst_5s`          | `u8`                    | 过去 5 秒内累计收到的通知数                                     |
|                                            | `clipboard_event`          | `Option<ClipboardKind>` | 剪贴板更新类型：`Image` / `Text`                                |
|                                            | `clipboard_text_burst_4s`  | `u8`                    | 过去 4 秒内连续文本复制次数                                     |
|                                            | `volume_edge`              | `Option<VolumeEdge>`    | 音量跨越阈值脉冲：`Muted` / `TooLoud`（≥90%）                   |
|                                            | `last_fullscreen_secs`     | `Option<u32>`           | 刚刚退出全屏时，本次全屏持续的总秒数（单 tick 脉冲）            |
| **会话与电源**<br>*(单 tick 脉冲)*         | `last_lock_away_secs`      | `Option<u32>`           | 刚刚从锁屏解锁归来时，本次锁屏离开的总秒数（单 tick 脉冲）      |
|                                            | `session_resumed_from_sleep` | `bool`                | 刚刚从系统休眠/睡眠唤醒（单 tick 脉冲）                         |
| **键盘微习惯**<br>*(滑动窗口 / 持续状态)*  | `backspace_burst_2s`       | `u8`                    | 过去 2 秒内连续按下 Backspace 次数                              |
|                                            | `backspace_hold_ms`        | `u32`                   | 当前连续按住 Backspace 的持续时长（ms）                         |
|                                            | `caps_lock_on`             | `bool`                  | 当前系统 CapsLock 是否处于开启状态                              |
|                                            | `caps_alpha_burst_5s`      | `u8`                    | CapsLock 开启状态下，过去 5 秒内连续敲击字母键次数              |
| **窗口与拖岛物理**                         | `foreground_switch_burst_3s` | `u8`                  | 过去 3 秒内前台窗口快速切换次数                                 |
|                                            | `window_shake_active`      | `bool`                  | 前台窗口正处于快速左右晃动（Aero Shake）状态                    |
|                                            | `island_dragging`          | `bool`                  | 用户是否正在拖动灵动岛                                          |
|                                            | `island_drag_vx`           | `f32`                   | 拖动灵动岛时的水平速度（px/s，左负右正）                        |
|                                            | `island_drag_reversals_1500ms` | `u8`                | 过去 1.5 秒内拖岛水平方向折返次数                               |
|                                            | `island_drag_wall_hit`     | `bool`                  | 拖岛撞击屏幕左右边界（单 tick 脉冲）                            |

### 1.3 信号生命周期与采集约束

1. **单 tick 脉冲锁存与清空**：
   - 所有标记为“单 tick 脉冲”的字段（`poke_triggered`、`notify_channel`、`clipboard_event`、`volume_edge`、`last_fullscreen_secs` 等）由宿主在事件发生时写入暂存槽，在 `Scene::poll_robot_activity` 组装 `TimelineContext` 后统一投喂给所有已注册事件线，**本轮 `TimelineRegistry::tick` 结束后立即清零**。
   - 若同一 tick 周期内发生多次同类脉冲，宿主需累加计数窗口（如 `notify_burst_5s`、`clipboard_text_burst_4s`），避免丢事件。
2. **轮询周期、防抖与 `Quiet` 模式驱动边界**：
   - 默认驱动周期 `dt_ms = 500ms`（交互类事件如 `poke_triggered`、拖放悬停可在事件到达时触发即时补帧 tick，保证零延迟反馈）。
   - **`Quiet` 模式不断链**：`Scene::sync_robot_activity` 不得因 `companion_style == Quiet` 而直接关停 `TimelineRegistry` 的驱动（仅跳过 `RobotActivity` 等伴随轮询）；`Quiet` 与 `dnd_enabled` 的静默过滤统一交由 `TimelineRegistry::tick` 内部门控执行，确保 `Alert` 级告警（断网、系统认证、隐私守护）与显式用户交互（`poke_combo`）在静默模式下仍可正常响应。
   - 网络、CPU 等系统状态由后台线程低频采集并完成防抖后写入共享快照，**严禁在 `IslandTimeline::tick` 内执行阻塞 IO 或直接调用耗时 Win32 API**。
3. **只读契约**：
   - 事件线模块不得反向修改 `TimelineContext`；若模块需要维持内部状态（如防抖计时、连击计数、已触发阶段、上次抽选的 `variant_id`），应保存在模块自身实例字段中。

---

## 2. 全局仲裁与防打架铁律

所有规则由 `TimelineRegistry::tick` 统一执行，单个事件线无需重复判断：

1. **四档优先级**：`Alert` > `Interactive` > `Event` > `Ambient`。
   * 高优先级可随时打断低优先级；同优先级下，后触发的新脉冲覆盖旧脉冲，但不突破同域冷却时间。
2. **持续底色（`mood`）与瞬时插播（`reaction`）分离**：
   * `duration_ms: null` 输出为常驻 `mood`；
   * `duration_ms: Some(ms)` 输出为瞬时 `reaction`，播完后自动回落至当前最高优先级的 `mood`。
3. **域接管与同名覆盖**：
   * `id` 全局唯一，重复注册自动覆盖旧实现；
   * `trigger_domain` 用于同域互斥（例如 `notify_flood` 触发时，自动抑制同属 `notify` 域的 `notify_channel`）。
4. **全局静默门控**：
   * `companion_style == Quiet`、免打扰开启（`dnd_enabled == true`）、或存在 `Alert` 级接管时，自动跳过所有 `Event` 与 `Ambient` 级模块。
5. **独立微动画叠加层**：
   * `gaze`（视线追踪）与 `idle_blink`（定时眨眼）不参与 `TimelineRegistry` 竞争；当存在 `Interactive` 及以上表情时，`gaze` 自动平滑归零。

### 2.1 仲裁决策流程

```mermaid
flowchart TD
    A["输入当前周期 TimelineContext"] --> B{"全局静默门控<br/>Quiet 或 dnd_enabled?"}
    B -- "是" --> C["仅评估 Alert 级与直接 Interactive 交互<br/>跳过所有 Event / Ambient"]
    B -- "否" --> D["遍历全部已注册 IslandTimeline::tick"]
    C --> E["收集本 tick 产出的 mood 与 reaction 候选"]
    D --> E
    E --> F{"存在 Alert 级输出?"}
    F -- "是" --> G["过滤掉所有 Event / Ambient 候选"]
    F -- "否" --> H["执行同域互斥与 suppress_domains 抑制"]
    G --> H
    H --> I["分别按优先级选出最高 mood 与最高 reaction<br/>并解析最终 mirror_x 朝向"]
    I --> J["渲染合成: 拖放覆盖 > 高优 reaction > 避让层 > Ambient reaction > mood > Idle"]
```

### 2.2 冷却、同域抑制与退场衔接细则

1. **两层冷却模型**：
   - **同域冷却（`cooldown_ms`）**：按 `trigger_domain` 独立计时，触发后在冷却期内屏蔽同域新脉冲，防止刷屏（例如连续复制、高频通知）。
   - **冷却豁免（`cooldown_exempt: true`）**：仅用于关键节律与强反馈场景（如久坐疲劳提醒、静置打哈欠、唤醒欢迎、连击反击），不受全局 `Ambient` 冷却约束。
2. **同优先级决胜规则**：
   - 若同一 tick 内多个同优先级模块同时产出 `reaction`：具备更具体触发条件的模块（如带 `burst` 阈值的 `notify_flood`）通过 `suppress_domains` 或 `suppress_ids` 抑制普通模块；若仍并列，按新触发边沿优先于持续输出，其次按注册顺序决定。
3. **退场阶段（`exit` / `leave_phase`）保护**：
   - 当 `state_takeover` 或 `multi_stage` 从激活态退出时，其 `exit` 瞬时表情以原模块声明的优先级（通常为 `Event`）播放完毕，不会被同级 `Ambient` 轮播打断；播放结束后自动回落至当前最高优先级 `mood` 或 `Idle`。
4. **多剧本池例外**：
   - 仅 `side_dodge_single`、`side_dodge_both`、`daydream_pool` 三个域允许多个事件线共存参与随机抽选；其余所有 `trigger_domain` 均遵循**单域唯一主导**原则，防止异名重复争抢。
5. **瞬时 `reaction` 边沿发射与去重**：
   - 瞬时反应（`duration_secs: Some(...)`）在 `500ms` 轮询周期下可能跨越多个 tick。事件线模块应采用**边沿发射**（仅在进入该阶段的第 1 个 tick 发出一次 `reaction`），或由 `TimelineRegistry` 按 `(timeline_id, stage_signature)` 去重，禁止连续多个 tick 重复下发同一瞬时反应，防止反复触发 240ms 切换果冻弹跳并无限延长气泡自动消失倒计时。
   - **去重缓存写入铁律**：仅允许为本 tick 最终仲裁胜出的 `best_reaction` 写入去重签名；同 tick 内被更高优先级压制的候选不得写入缓存，以免胜出者结束后在下一 tick 被误吞。

> **信号接通状态说明（宿主生产端）**
> - **已全部接通**：`TimelineContext` 中全部信号均已接入宿主采集端。其中 `cpu_load_pct`（`GetSystemTimes`）、`network_online`（UDP 路由表零发包 + 防抖）、`dnd_enabled`（`SHQueryUserNotificationState`）、`camera_on` / `mic_on`（ConsentStore 注册表）、`auth_status`（凭据弹窗检测）、`clipboard_event` / `clipboard_text_burst_4s`（`GetClipboardSequenceNumber`）由 `src/modules/island/signal_probes.rs` 低频采集；`notify_channel` / `notify_burst_5s` 由插件通知流分类注入；`volume_edge` 与 `last_fullscreen_secs` 由系统音量事件与全屏状态切换注入。

---

## 3. 合法字典约束

JSON 中的 `priority`、`expression`、`gesture`、`fx`、`facing`、`allowed_styles` 必须使用 `timeline_registry.rs` 与 `lumi-core` 已内置的标准字符串（大小写不敏感，推荐使用 `snake_case`）：

### 3.1 优先级（`priority`）

`alert` | `interactive` | `event` | `ambient`

### 3.2 标准表情（`expression`，全量 72 个）

* **基础 / 互动（17）**：`idle`, `happy`, `shy`, `sleepy`, `peek`, `sad`, `dizzy`, `angry`, `wink`, `love`, `shocked`, `smug`, `surprised`, `annoyed`, `praise`, `confused`, `proud`
* **工作 / 陪伴 / 工资（15）**：`working`, `thinking`, `done`, `slacking`, `offwork`, `money`, `boss`, `overtime`, `coffee`, `overloaded`, `watching`, `stretch`, `yawn`, `daydream`, `chewing`
* **音乐 / AI / 系统（18）**：`vibing`, `singing`, `rock`, `chill`, `dj`, `music_sad`, `muted`, `bass`, `idea`, `listening`, `scanning`, `charging`, `low_alert`, `error`, `notify`, `offline`, `shield`, `drop_ready`
* **环境 / 避让 / 游戏（18）**：`sunny`, `rainy`, `cold`, `hot`, `thunder`, `snow`, `wind`, `night`, `wary`, `yielding`, `squeezed`, `relieved`, `pushing`, `game_focus`, `game_win`, `game_lost`, `game_mvp`, `game_lag`
* **彩蛋变身（4）**：`cat`, `ghost`, `alien`, `angel`

> 说明：`parse_expression` 同时兼容 `PascalCase` 与 `snake_case`（如 `LowAlert` 与 `low_alert` 等价）；未命中标准 72 个枚举时校验器将报错/告警，运行时回退为 `idle`。

### 3.3 手势（`gesture`，可选）

省略时默认按 `Gesture::for_face(expression)` 自动匹配；显式指定时须取以下标准值之一：

`none` | `wave` | `peace` | `thumbs_up` | `heart` | `clap` | `cover` | `chin_rest` | `raise` | `beat` | `typing` | `beckon` | `push` | `wipe` | `shrug` | `stretch`

### 3.4 微特效（`fx`，可选）

用于驱动表情旁的轻量视觉点缀，省略时默认为 `none`：

`none` | `question` | `sweat` | `sparkle` | `anger` | `sigh` | `zzz` | `steam` | `dot_green` | `dot_orange` | `dot_green_orange` | `alert_blue` | `scan_line` | `check_green` | `error_red`

### 3.5 左右镜像 / 朝向策略（`facing`，可选）

用于解决侧边避让（`side_dodge` / `window_avoidance`）、光标交互等需要动态左右翻转的场景，避免同一套剧本写两份左右对称的 JSON。假设默认美术/绘制朝向为**朝右（`mirror_x = false`）**：

| `facing` 取值        | 含义                                       | 最终 `mirror_x` 解析规则                                                               |
|:-------------------- |:------------------------------------------ |:-------------------------------------------------------------------------------------- |
| `none`（默认）       | 不镜像，保持默认朝向                       | `false`                                                                                |
| `left`               | 强制朝左（水平镜像）                       | `true`                                                                                 |
| `right`              | 强制朝右（不镜像）                         | `false`                                                                                |
| `toward_obstacle`    | 面向障碍物/窗口靠近侧（如好奇探头、推开）  | `avoidance_side == Left` 时为 `true`，`Right` 时为 `false`，`None`/`Both` 回退 `false` |
| `away_from_obstacle` | 背向障碍物/窗口靠近侧（如社恐躲避、缩起）  | `avoidance_side == Right` 时为 `true`，`Left` 时为 `false`，`None`/`Both` 回退 `false` |
| `toward_cursor`      | 面向当前光标所在侧（如慢速摸头、探头张望） | `cursor_rel.x < 0.0` 时为 `true`，否则 `false`                                         |

> **渲染镜像边界铁律**：
>
> 1. **只镜像视觉本体**：`mirror_x == true` 时，仅水平翻转小机器人眼型/姿态偏移、手势（`gesture`）及方向性微特效（`fx`）的挂载坐标。
> 2. **文字绝不镜像**：轻量气泡（`bubbles`）内的文字内容禁止水平翻转，仅可将气泡锚点从右侧顺滑切换到左侧（或保持居中上方）。
> 3. **双侧夹击（`AvoidanceSide::Both`）**：`toward_obstacle` / `away_from_obstacle` 自动回退为 `false`（正视）；若剧本需要“左右张望”效果，可在不同 `phases` 中交替显式指定 `"facing": "left"` 与 `"facing": "right"`。

### 3.6 陪伴风格（`allowed_styles`）

`playful` | `balanced` | `quiet`（未填写时默认 `["playful", "balanced"]`；仅 `Alert` 与显式用户交互允许包含 `"quiet"`）。

### 3.7 条件运算符（`condition.op`）

| 运算符                  | 适用信号类型                     | 说明                                                                                                    |
|:----------------------- |:-------------------------------- |:------------------------------------------------------------------------------------------------------- |
| `==` / `!=`             | 任意标量 / 枚举                  | 精确相等 / 不等（枚举字符串大小写不敏感）                                                               |
| `>` / `>=` / `<` / `<=` | 数值型（`u8`/`u16`/`u32`/`f32`） | 数值比较                                                                                                |
| `between`               | 数值型                           | 闭区间判定，`value: [min, max]`（若 `min > max` 表示跨午夜环绕，如 `[1380, 299]` 表示 `23:00..=04:59`） |
| `in`                    | 标量 / 枚举                      | 集合包含判定，`value: [...]`                                                                            |
| `is_some` / `is_none`   | `Option<T>`                      | 是否非空 / 为空（无需填 `value`）                                                                       |
| `changed`               | 任意信号                         | 本 tick 相对上一 tick 发生变化时为真（无需填 `value`）                                                  |

---

## 4. 五种标准互动形态与完整 JSON 示例

所有 `.timeline.json` 必须包含 `schema_version: 1`、`id`、`trigger_domain`、`form`、`priority` 字段。

| 形态 (`form`)    | 中文名         | 典型场景                                                  | 驱动方式                                                                   |
|:---------------- |:-------------- |:--------------------------------------------------------- |:-------------------------------------------------------------------------- |
| `state_takeover` | 状态接管型     | 断网、摄像头/麦克风隐私守护、免打扰、视频陪看             | 布尔/状态条件持续接管（`enter` → `hold` → `exit`）                         |
| `event_pulse`    | 事件脉冲型     | 通知/消息轰炸、剪贴板复制、音量越限、全屏回归             | 单 tick 脉冲或边沿触发瞬时 `reaction`（支持多分支 `cases`）                |
| `multi_stage`    | 阶段递进型     | 静置犯困唤醒、连续工作疲劳、专注打字、认证耗时递进        | 按持续时间/累计计时跨越有序阈值阶段（支持 `dwell_pool` 与 `repeat_after`） |
| `combo_gesture`  | 连击手势型     | 戳一戳四连击、晕眩再戳反击、长按抚摸、鼠标左右逗弄        | 直接指针点击连击窗、长按时长或高速折返手势                                 |
| `scheduled_pool` | 时段与随机池型 | 闲时发呆卖萌、午后/深夜节律彩蛋、音乐律动轮播、多剧本避让 | 定时/时段触发或边沿触发后从加权池（`pool`/`variants`）防重抽选             |

---

### 形态 1：`state_takeover`（状态接管型）

适用于某系统状态持续期间全程接管，支持进入（`enter`）、持续（`hold`）、退出（`exit`）三段式表情、防抖（`debounce_ms`）以及可选的超时冷静退场（`habituate_after_ms`）。

```json
{
  "schema_version": 1,
  "id": "network_state",
  "name": "网络断连与恢复守护",
  "trigger_domain": "network",
  "form": "state_takeover",
  "priority": "alert",
  "allowed_styles": ["playful", "balanced", "quiet"],
  "debounce_ms": 2000,
  "condition": {
    "signal": "network_online",
    "op": "==",
    "value": false
  },
  "enter": {
    "expression": "shocked",
    "gesture": "raise",
    "fx": "question",
    "duration_ms": 800,
    "bubbles": ["断网了!"]
  },
  "hold": {
    "expression": "offline",
    "gesture": "none",
    "fx": "none",
    "duration_ms": null
  },
  "exit": {
    "expression": "happy",
    "gesture": "thumbs_up",
    "fx": "sparkle",
    "duration_ms": 1500,
    "bubbles": ["满血复活"]
  }
}
```

> **行为要点**：
>
> - `condition` 持续满足达到 `debounce_ms` 后才真正进入 `enter`；若在防抖期内恢复，则不触发任何表情。
> - `enter` 播完后无缝切入 `hold`（`duration_ms: null`，作为常驻 `mood`）；当 `condition` 变为假时播放 `exit` 并释放接管。
> - 可选字段 `habituate_after_ms`（如窗口长期停靠避让场景）：持续处于 `hold` 超过该时长后自动触发 `exit` 并进入静默习惯态，直至 `condition` 重置后再重新激活。

---

### 形态 2：`event_pulse`（事件脉冲 / 瞬时响应型）

适用于监听单 tick 系统脉冲（通知、剪贴板、音量越限、退出全屏等），按 `cases` 自上而下匹配首个命中的分支，播放一次瞬时 `reaction`，受同域 `cooldown_ms` 节流控制。

```json
{
  "schema_version": 1,
  "id": "notify_reaction",
  "name": "通知来源与消息轰炸响应",
  "trigger_domain": "notify",
  "form": "event_pulse",
  "priority": "event",
  "allowed_styles": ["playful", "balanced"],
  "cooldown_ms": 3000,
  "cases": [
    {
      "name": "burst_flood",
      "priority": "interactive",
      "when": {
        "all": [
          { "signal": "notify_channel", "op": "is_some" },
          { "signal": "notify_burst_5s", "op": ">=", "value": 4 }
        ]
      },
      "action": {
        "expression": "overloaded",
        "gesture": "shrug",
        "fx": "sweat",
        "duration_ms": 2200,
        "bubbles": ["消息炸啦!", "好多消息!"]
      }
    },
    {
      "name": "work_channel",
      "when": { "signal": "notify_channel", "op": "==", "value": "work" },
      "action": {
        "expression": "boss",
        "gesture": "raise",
        "fx": "alert_blue",
        "duration_ms": 1500,
        "bubbles": ["工作消息"]
      }
    },
    {
      "name": "social_channel",
      "when": { "signal": "notify_channel", "op": "==", "value": "social" },
      "action": {
        "expression": "notify",
        "gesture": "wave",
        "fx": "sparkle",
        "duration_ms": 1300
      }
    }
  ]
}
```

> **行为要点**：
>
> - `cases` 按声明顺序短路匹配，将更严格的条件（如 `burst_flood`）写在前面即可自然覆盖普通分支。
> - 单个 `case` 可声明局部 `priority` 与 `cooldown_ms` 覆盖顶层默认值。
> - `event_pulse` 的 `action.duration_ms` 必须为正整数（禁止为 `null`），确保瞬时脉冲不会永久锁死表情。

---

### 形态 3：`multi_stage`（阶段递进 / 阶梯时间线型）

适用于随某计时信号或持续状态推进、依次跨越多个阈值的阶梯式时间线（如静置犯困与唤醒、连续工作疲劳提醒、专注打字节奏、系统认证扫描超时等）。

```json
{
  "schema_version": 1,
  "id": "idle_sleep_cycle",
  "name": "静置犯困与唤醒时间线",
  "trigger_domain": "quiet_sleep",
  "form": "multi_stage",
  "priority": "ambient",
  "allowed_styles": ["playful", "balanced"],
  "cooldown_exempt": true,
  "metric": {
    "signal": "idle_secs",
    "unit": "sec"
  },
  "guard": {
    "signal": "video_playing",
    "op": "==",
    "value": false
  },
  "stages": [
    {
      "at": 30,
      "once": true,
      "action": {
        "expression": "peek",
        "gesture": "none",
        "fx": "question",
        "duration_ms": 2400
      }
    },
    {
      "at": 60,
      "once": true,
      "action": {
        "expression": "yawn",
        "gesture": "stretch",
        "fx": "zzz",
        "duration_ms": 2800
      }
    },
    {
      "at": 180,
      "once": false,
      "action": {
        "expression": "sleepy",
        "gesture": "stretch",
        "fx": "zzz",
        "duration_ms": null
      }
    }
  ],
  "exit": {
    "min_reached_at": 30,
    "action": {
      "expression": "happy",
      "gesture": "wave",
      "fx": "sparkle",
      "duration_ms": 2200,
      "bubbles": ["欢迎回来~"]
    }
  }
}
```

> **行为要点**：
>
> - `stages` 按 `at` 升序排列：`once: true` 表示单次生命周期内跨越阈值仅触发一次瞬时 `reaction`；`once: false` 且 `duration_ms: null` 表示作为该阶段常驻 `mood`。
> - 当 `metric` 回落（如 `idle_secs` 归零）或 `guard` 变为假时重置全部阶段标记；若本次曾达到 `exit.min_reached_at`，则播放 `exit.action` 作为唤醒/收尾反馈。
> - 支持可选扩展字段 `repeat_after`（用于“90 分钟后每 30 分钟交替提醒”类周期疲劳场景）与 `style_overrides`（按 `playful` / `balanced` 覆盖各阶段 `at` 阈值）。

---

### 形态 4：`combo_gesture`（连击 / 指针手势互动型）

适用于响应用户直接鼠标/指针交互（戳一戳连击、晕眩反击、长按抚摸、鼠标快速左右逗弄），统一由时间窗与手势判定器驱动，优先级默认为 `interactive`。

```json
{
  "schema_version": 1,
  "id": "robot_poke_and_pet",
  "name": "戳一戳连击与长按抚摸",
  "trigger_domain": "poke_combo",
  "form": "combo_gesture",
  "priority": "interactive",
  "allowed_styles": ["playful", "balanced", "quiet"],
  "combo": {
    "trigger_signal": "poke_triggered",
    "window_ms": 650,
    "loop": true,
    "steps": [
      { "expression": "happy", "gesture": "thumbs_up", "fx": "sparkle", "duration_ms": 1400 },
      { "expression": "shy",   "gesture": "cover",     "fx": "none",    "duration_ms": 1600 },
      { "expression": "love",  "gesture": "heart",     "fx": "sparkle", "duration_ms": 1600 },
      { "expression": "dizzy", "gesture": "none",      "fx": "sweat",   "duration_ms": 2200 }
    ],
    "override_when": [
      {
        "allowed_styles": ["playful"],
        "current_expression": "dizzy",
        "reset_combo": true,
        "action": {
          "expression": "angry",
          "gesture": "shrug",
          "fx": "anger",
          "duration_ms": 2000,
          "bubbles": ["别戳啦!"]
        }
      }
    ]
  },
  "hold_gesture": {
    "signal": "pointer_held_on_robot_ms",
    "threshold_ms": 450,
    "hold_action": {
      "expression": "love",
      "gesture": "heart",
      "fx": "sparkle",
      "facing": "toward_cursor",
      "duration_ms": null
    },
    "release_action": {
      "expression": "shy",
      "gesture": "cover",
      "fx": "none",
      "duration_ms": 1200
    }
  }
}
```

> **行为要点**：
>
> - `combo` 在两次触发间隔 `<= window_ms` 时累加连击步数；超时自动重置为第 1 步。`override_when` 优先于普通 `steps` 判定（如晕眩态再戳触发 `angry` 并清零连击）。
> - **长按与拖岛/单击边界**：`pointer_held_on_robot_ms` 仅在指针按下命中 `IslandHit::PokeRobot` 时开始计时（不与 `IslandHit::ToggleExpand` 的拖岛逻辑冲突）；一旦触发 `hold_gesture`，松手时宿主必须置位 `suppress_click = true`，防止松手瞬间又误触发一次 `poke_triggered`。
> - 若需描述“鼠标快速左右逗弄”，可在同形态下配置 `shake_gesture`（指定 `cursor_rel` 感知范围、窗口时长 `window_ms`、最小速度 `min_speed_px_s` 与折返次数 `reversals`）。

---

### 形态 5：`scheduled_pool`（时段节律 / 加权随机池型）

适用于两类场景：

1. **定时 / 时段节律随机池**（`trigger_mode: "interval"`）：在空闲且满足条件时，按陪伴风格对应的间隔从加权池中抽选单表情或短剧场（如闲时发呆卖萌、午后/深夜彩蛋、音乐律动轮播）。
2. **事件边沿多剧本随机抽选**（`trigger_mode: "on_enter"`）：在某条件从假变真时锁定一套加权剧本（`variants`）播放完整 `phases` / `dwell_pool` / `leave_phase`，配合 `facing: "toward_obstacle"` / `"away_from_obstacle"` 自动适配左右侧窗口避让。

```json
{
  "schema_version": 1,
  "id": "idle_daydream_pool",
  "name": "闲时发呆与时段节律小剧场",
  "trigger_domain": "daydream_pool",
  "form": "scheduled_pool",
  "priority": "ambient",
  "auto_random": true,
  "allowed_styles": ["playful", "balanced"],
  "avoid_repeat": true,
  "trigger_mode": "interval",
  "interval_ms_by_style": {
    "playful": 18000,
    "balanced": 75000
  },
  "cooldown_ms": 8000,
  "guard": {
    "all": [
      { "signal": "video_playing", "op": "==", "value": false },
      { "signal": "idle_secs", "op": "<", "value": 30 },
      { "signal": "typing_streak_secs", "op": "<", "value": 15 }
    ]
  },
  "variants": [
    {
      "variant_id": "afternoon_coffee",
      "name": "午后犯困喝咖啡",
      "weight": 12,
      "daily_limit": 2,
      "cooldown_ms": 1800000,
      "when": {
        "all": [
          { "signal": "in_work_hours", "op": "==", "value": true },
          { "signal": "local_minute", "op": "between", "value": [810, 900] }
        ]
      },
      "phases": [
        { "expression": "yawn",   "gesture": "stretch",   "fx": "zzz",     "duration_ms": 1800 },
        { "expression": "coffee", "gesture": "wave",      "fx": "steam",   "duration_ms": 2200 },
        { "expression": "happy",  "gesture": "thumbs_up", "fx": "sparkle", "duration_ms": 1400 }
      ]
    },
    {
      "variant_id": "work_slacking",
      "name": "上班偷偷摸鱼",
      "weight": 10,
      "when": { "signal": "in_work_hours", "op": "==", "value": true },
      "phases": [
        { "expression": "slacking", "gesture": "shrug", "fx": "none", "duration_ms": 3000 }
      ]
    },
    {
      "variant_id": "cat_easter_egg",
      "name": "猫猫变身彩蛋",
      "weight": 6,
      "phases": [
        { "expression": "cat", "gesture": "wave", "fx": "sparkle", "duration_ms": 3000 }
      ]
    }
  ]
}
```

> **行为要点**：
>
> - 抽选前先按每个 `variant` 的 `when`、`daily_limit`（单日最大触发次数，跨零点重置）与独立 `cooldown_ms` 过滤候选集，避免高权重时段彩蛋在短时间内反复刷屏。
> - 若 `avoid_repeat: true` 且候选数量 `> 1`，自动排除上一次抽中的 `variant_id`，再按 `weight` 加权随机。
> - 每个 `variant` 可选配置 `dwell_pool` 与 `leave_phase`（与 `trigger_mode: "on_enter"` 及 `facing` 配合时，一套剧本即可完整覆盖左右单侧避让与双侧夹击模型）。

---

## 5. 通用 Schema 字段、动作节点与条件表达式规范

### 5.1 顶层通用字段

| 字段                 | 必填   | 类型       | 默认值                   | 说明                                                                                  |
|:-------------------- |:------:|:---------- |:------------------------ |:------------------------------------------------------------------------------------- |
| `schema_version`     | **是** | `u32`      | —                        | 固定为 `1`（用于未来向后兼容升级）                                                    |
| `id`                 | **是** | `string`   | —                        | 全局唯一标识（`^[a-z][a-z0-9_]*$`）                                                   |
| `name`               | 建议   | `string`   | 同 `id`                  | 中文可读名称，用于管理列表与排查日志                                                  |
| `trigger_domain`     | **是** | `string`   | —                        | 触发域标识，用于同域互斥、冲突体检与旧逻辑接管                                        |
| `form`               | **是** | `string`   | —                        | `state_takeover` / `event_pulse` / `multi_stage` / `combo_gesture` / `scheduled_pool` |
| `priority`           | **是** | `string`   | —                        | `alert` / `interactive` / `event` / `ambient`                                         |
| `allowed_styles`     | 否     | `string[]` | `["playful","balanced"]` | 允许触发的陪伴风格列表                                                                |
| `auto_random`        | 否     | `bool`     | `false`                  | 是否允许纳入自动随机池（仅 `scheduled_pool` 推荐为 `true`）                           |
| `cooldown_ms`        | 否     | `u64`      | `0`                      | 触发后同域最短冷却时长（ms）                                                          |
| `cooldown_exempt`    | 否     | `bool`     | `false`                  | 是否豁免全局 `Ambient` 活动冷却                                                       |
| `suppress_domains`   | 否     | `string[]` | `[]`                     | 本事件线激活期间额外抑制的其他 `trigger_domain`                                       |
| `default_facing`     | 否     | `string`   | `"none"`                 | 顶层默认朝向策略，可被单个 `ActionNode.facing` 覆写                                   |
| `enabled_by_default` | 否     | `bool`     | `true`                   | 是否默认启用（便于后续接入设置中心开关）                                              |

### 5.2 动作节点（`ActionNode`）与轻量气泡约束

```json
{
  "expression": "pushing",
  "gesture": "push",
  "fx": "sweat",
  "facing": "toward_obstacle",
  "priority": "event",
  "duration_ms": 1500,
  "bubbles": ["别挤过来呀!"]
}
```

- `expression`（必填）：第 3.2 节 72 个标准表情之一。
- `gesture`（可选）：省略时按 `Gesture::for_face(expression)` 自动派生；填 `"none"` 强制关闭手势。
- `fx`（可选）：省略时默认 `"none"`。
- `facing`（可选）：第 3.5 节朝向策略之一；省略时继承顶层 `default_facing`（默认 `"none"`）。
- `priority`（可选）：仅在单阶段需高于/低于顶层优先级时填写。
- `duration_ms`（必填）：`u64` 表示瞬时 `reaction`（毫秒）；`null` 表示常驻 `mood`。
- `bubbles`（可选）：轻量提示文案候选数组（触发时随机取一条，省略则纯表情无气泡）。
  - **自动消失铁律**：遵循项目 UI 交互规范，所有轻量气泡**禁止常驻**，单次展示时长须由单次定时器自动关闭（默认跟随 `duration_ms` 并钳制在 **`1600ms ~ 3000ms`**，缺省 `2400ms`）；连续触发新气泡时必须停止并重置旧计时器；单条文案建议 `<= 12` 个汉字。

### 5.3 复合条件表达式（`Condition`）

支持单叶条件或 `all`（与）/ `any`（或）/ `not`（非）嵌套组合：

```json
{
  "all": [
    { "signal": "in_work_hours", "op": "==", "value": true },
    { "not": { "signal": "foreground_fullscreen", "op": "==", "value": true } },
    {
      "any": [
        { "signal": "cpu_load_pct", "op": ">=", "value": 85 },
        { "signal": "notify_burst_5s", "op": ">=", "value": 4 }
      ]
    }
  ]
}
```

---

## 6. Rust 扩展接入契约（`IslandTimeline` 与 `TimelineRegistry`）

### 6.1 声明式 JSON 与自定义 Rust 模块的边界

- **优先使用纯 `.timeline.json`**：凡能由第 1 节信号 + 第 4 节五种标准形态完整表达的互动，一律写为 `.timeline.json`，零 Rust 业务代码。
- **按需使用自定义 Rust `IslandTimeline`**：仅当互动依赖复杂几何计算、跨帧积分（如多窗口碰撞判定、音频能量包络积分）或外部子系统专用回调时，编写独立 `src/modules/island/<id>.rs` 并实现 `IslandTimeline`。

### 6.2 JSON 与 Rust 源码配套强约束（自定义 Rust 模块必守）

凡采用自定义 Rust 实现的事件线，**必须严格遵守 `.json` + `.rs` 配套契约**（导入脚本在预演与导入阶段自动强制校验，违者阻断导入）：

1. **成对提供、同名对齐**：
   - 必须同时提供 `<id>.json`（或 `<id>.timeline.json`）与 `<id>.rs`，文件名主干（`<id>`）一致；禁止导入缺少配套 `.json` 元数据的孤立 `.rs` 文件。
   - `.json` 必须通过 `schema_version: 1` 规范校验（`id`、`name`、`trigger_domain`、`form`、`priority` 等顶层元数据齐全）。
   - 导入脚本会将 `.json` 内容以 `pub const DEFAULT_JSON: &str = ...;` 内联到 `.rs` 顶部，作为可追溯元数据快照。
2. **元数据单一真相（JSON 与 RS 严格一致）**：
   - `.rs` 中的 `fn id(&self)` 返回值必须与 `.json` 的 `"id"` 字段完全一致；
   - `.rs` 中的 `fn trigger_domain(&self)` 返回值必须与 `.json` 的 `"trigger_domain"` 字段完全一致；
   - `.rs` 中的 `fn auto_random(&self)` 必须与 `.json` 的 `"auto_random"` 一致；
   - `.rs` 中的 `fn suppress_domains(&self)` 必须与 `.json` 的 `"suppress_domains"` 列表保持一致。
3. **强制实现 `Default`**：
   - `TimelineRegistry::build_default()` 自动注册代码固定调用 `super::<id>::<StructName>::default()`，因此实现 `IslandTimeline` 的结构体**必须**标注 `#[derive(Default)]` 或显式编写 `impl Default for <StructName>`（仅写 `fn new()` 会导致编译失败）。
4. **统一从 `super::timeline_registry` 导入公共类型**：
   - `timeline_registry.rs` 已统一 `pub(crate) use` 重导出 `Expression`、`Gesture`、`GestureOverride`、`RobotFx`、`ReactionPriority`、`RobotCompanionStyle` 等全部常用类型。
   - 自定义 `.rs` 模块应统一写：
     ```rust
     use super::timeline_registry::{
         Expression, FacingPolicy, Gesture, GestureOverride, IslandTimeline,
         ReactionPriority, RobotFx, TimelineContext, TimelineDirective,
     };
     ```
   - 禁止手写容易漂移的底层 crate 路径（如 `lumi_core::expressions::Gesture` 或私有子模块路径 `lumi_island::robot::*`）。
5. **信号边界与扩展先于导入**：
   - `.rs` 中读取的任意 `ctx.<field>` 及 `.json` 中声明的 `signal` 必须已在第 1 节与 `TimelineContext` 结构体中定义。
   - 若新互动需要新的底层系统信号，必须**先**在 `TimelineContext`（`timeline_registry.rs`）、宿主采集器（`scene.rs` / `host`）与本规范第 1 节完成补齐，再导入事件线；严禁导入引用未定义 `ctx.*` 字段的 `.rs`。

### 6.3 `FacingPolicy`、`TimelineDirective` 与 `IslandTimeline` Trait 契约

以下类型由 `src/modules/island/timeline_registry.rs` 定义或统一 `pub(crate) use` 重导出（其中 `Gesture`、`GestureOverride`、`RobotFx`、`ReactionPriority` 定义于 `lumi-island`，`Expression` 定义于 `lumi-core`）：

```rust
/// 表情与动作的左右镜像朝向策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FacingPolicy {
    #[default]
    None,
    Left,
    Right,
    TowardObstacle,
    AwayFromObstacle,
    TowardCursor,
}

impl FacingPolicy {
    /// 根据当前上下文解析是否需要水平镜像（默认绘制朝向为右）。
    pub(crate) fn resolve_mirror_x(self, ctx: &TimelineContext) -> bool {
        match self {
            Self::None | Self::Right => false,
            Self::Left => true,
            Self::TowardObstacle => ctx.avoidance_side == AvoidanceSide::Left,
            Self::AwayFromObstacle => ctx.avoidance_side == AvoidanceSide::Right,
            Self::TowardCursor => ctx.cursor_rel.is_some_and(|(x, _)| x < 0.0),
        }
    }
}

/// 手势三态覆写策略：区分“按表情自动派生”、“强制关闭手势”与“显式指定手势”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GestureOverride {
    /// 省略 `gesture` 字段：按 `Gesture::for_face(expression)` 自动匹配。
    #[default]
    Auto,
    /// 显式 `"none"`：强制关闭手势。
    Suppress,
    /// 显式指定标准手势。
    Explicit(Gesture),
}

/// 统一事件线单次 tick 产出的表情指令（同步承载手势、微特效、左右镜像与轻量气泡）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TimelineDirective {
    pub expression: Expression,
    pub priority: ReactionPriority,
    /// `Some(secs)` 表示临时反应；`None` 表示作为常驻心情持续至条件结束。
    pub duration_secs: Option<f32>,
    /// 手势三态覆写策略（默认 `GestureOverride::Auto`）。
    pub gesture: GestureOverride,
    /// 表情旁轻量微特效；`None` 表示无特效。
    pub fx: Option<RobotFx>,
    /// 朝向/镜像策略；由 `TimelineRegistry` 解析为最终 `mirror_x` 下发给渲染层。
    pub facing: FacingPolicy,
    /// 轻量气泡文案（使用 `Cow<'static, str>` 同时兼容静态模块零分配与运行时 JSON 解释器；受自动消失铁律约束，渲染层禁止镜像文字）。
    pub bubble: Option<std::borrow::Cow<'static, str>>,
}

pub(crate) trait IslandTimeline {
    /// 全局唯一事件线 ID（如 "network_state"、"window_avoidance"）。
    fn id(&self) -> &'static str;

    /// 触发域标识，用于同域互斥与旧硬编码逻辑的渐进接管。
    fn trigger_domain(&self) -> &'static str;

    /// 是否允许参与自动随机事件线调度（false 表示仅由明确事件/状态触发）。
    fn auto_random(&self) -> bool {
        false
    }

    /// 本事件线处于激活态时，额外抑制的其他 `trigger_domain` 列表。
    fn suppress_domains(&self) -> &'static [&'static str] {
        &[]
    }

    /// 每周期推进状态机；若当前应产出表情则返回 TimelineDirective。
    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective>;
}
```

- **指令构造**：
  - `TimelineDirective::from_stage(expression: &str, priority: &str, duration_ms: Option<u64>)`（基础构造，其余可选字段默认为 `None` / `FacingPolicy::None`，支持链式 `.with_gesture(...)` / `.with_fx(...)` / `.with_facing(...)` / `.with_bubble(...)`）
  - `TimelineDirective::reaction(expression: Expression, duration_secs: f32, priority: ReactionPriority)`
  - `TimelineDirective::mood(expression: Expression, priority: ReactionPriority)`
- **旧逻辑渐进接管**：
  - 迁移期间，`scene.rs` / `robot_activity.rs` 可通过 `timeline_registry.has_domain("<domain>")` 判断某域是否已被新事件线接管；若已接管则跳过对应旧硬编码分支，实现零回归平滑替换。

---

## 7. 导入、校验与冲突治理流程

1. **命名与存放约定**：
   - 声明式时间线统一命名为 `<id>.timeline.json`（或带状态机的 `<id>.json` + `<id>.rs` 成对文件）。
   - 项目采用**纯 Rust 源码内联模式**（零运行时外部 JSON 依赖），由 `build/import_emoji_script.bat` 负责内联并维护 `src/modules/island/mod.rs` 与 `timeline_registry.rs` 中的 `// <AUTO_TIMELINES_START>` … `// <AUTO_TIMELINES_END>` 区域。
2. **导入前强制预演校验（`[3] 预演校验`）**：
   - JSON 语法与 `schema_version == 1` 检查；
   - `form`、`priority`、`expression`（72 枚举）、`gesture`、`fx`、`facing`、`condition.signal` 合法性检查；
   - 脉冲类形态（`event_pulse`）禁止 `duration_ms: null` 检查；
   - **JSON 与 RS 配套强校验**：拦截孤立无配套 `.json` 的 `.rs`；检查 `.rs` 实现的 `id()` / `trigger_domain()` 与 `.json` 是否一致；检查结构体是否实现 `Default`；检查 `.rs` 中访问的 `ctx.<field>` 是否全部属于 `TimelineContext` 合法字段；检查是否存在失效的旧 crate 导入路径；
   - **冲突与重复体检**：拦截同名冲突、异名同 `trigger_domain` 冲突（多剧本池除外）、以及表情集合 Jaccard 相似度 `>= 80%` 的疑似重复事件线。
3. **验证与构建分工**：
   - 导入或修改 Rust 代码后，执行 `cargo check`（及相关单元测试）确认编译与仲裁逻辑通过；
   - Release 构建由用户运行 `build/build_release.bat` 完成。

---

## 8. 现有与规划事件线迁移对照表

下表将当前 `docs/features/ROBOT_EXPRESSION_TIMELINE.md` 中的存量时间线及本规范新增信号对应的互动，统一映射至五种标准形态，供后续逐项重构时核对：

| 迁移项                  | `trigger_domain`    | 目标形态 (`form`)                | 优先级 (`priority`)     | 依赖核心信号                                                     | 备注                                                                    |
|:----------------------- |:------------------- |:-------------------------------- |:----------------------- |:---------------------------------------------------------------- |:----------------------------------------------------------------------- |
| 系统认证与权限核验      | `system_auth`       | `state_takeover` / `multi_stage` | `alert`                 | `auth_status`                                                    | 已有 `system_auth.rs`，按新信号接通                                     |
| 摄像头 / 麦克风隐私守护 | `hardware_privacy`  | `state_takeover`                 | `interactive` / `event` | `camera_on`, `mic_on`                                            | 已有 `hardware_privacy.rs`                                              |
| 网络断连与恢复          | `network`           | `state_takeover`                 | `alert`                 | `network_online`                                                 | 形态 1 示例，激活预留表情 `offline`                                     |
| 前景 / 侧边窗口避让     | `window_avoidance`  | `scheduled_pool` (`on_enter`)    | `event` / `ambient`     | `avoidance_*`, `avoidance_side`                                  | 统一合并 `side_dodge` 与 `window_avoidance`，使用 `facing` 自动左右镜像 |
| 静置犯困与唤醒          | `quiet_sleep`       | `multi_stage`                    | `ambient`               | `idle_secs`, `video_playing`                                     | 形态 3 示例，替代 `robot_activity` 静置分支                             |
| 连续工作疲劳提醒        | `work_fatigue`      | `multi_stage`                    | `ambient`               | `active_streak_secs`                                             | 使用 `repeat_after` 支持 90m 后每 30m 交替                              |
| 专注打字陪伴            | `focus_typing`      | `multi_stage`                    | `ambient`               | `typing_streak_secs`, `local_minute`                             | 支持深夜 25m 打哈欠与结束庆祝                                           |
| 视频陪看与上班摸鱼      | `video_watch`       | `state_takeover`                 | `ambient`               | `video_playing`, `in_work_hours`                                 | `enter` 摸鱼、`hold` 常驻 `watching`                                    |
| 戳一戳连击与长按抚摸    | `poke_combo`        | `combo_gesture`                  | `interactive`           | `poke_triggered`, `pointer_held_on_robot_ms`                     | 形态 4 示例，含晕眩再戳反击与 `toward_cursor`                           |
| 鼠标快速左右逗弄        | `mouse_tease`       | `combo_gesture`                  | `ambient`               | `cursor_rel`, `cursor_speed_px_s`                                | 使用 `shake_gesture` 判定                                               |
| 通知频道与消息轰炸      | `notify`            | `event_pulse`                    | `event` / `interactive` | `notify_channel`, `notify_burst_5s`                              | 形态 2 示例，激活 `boss`/`overloaded`                                   |
| 剪贴板复制与连拷        | `clipboard`         | `event_pulse`                    | `event`                 | `clipboard_event`, `clipboard_text_burst_4s`                     | 区分图片/文本/连续复制                                                  |
| 音量静音与过大提醒      | `volume`            | `event_pulse`                    | `event`                 | `volume_edge`                                                    | 静音启用标准表情 `muted`                                                |
| 长时间全屏回归欢迎      | `fullscreen_return` | `event_pulse`                    | `event`                 | `last_fullscreen_secs`                                           | 替代 `scene.rs` 全屏回归硬编码                                          |
| CPU 高负载预警          | `system_load`       | `state_takeover`                 | `event`                 | `cpu_load_pct`                                                   | 经防抖后触发 `overloaded` / `hot`                                       |
| 闲时发呆与时段彩蛋      | `daydream_pool`     | `scheduled_pool` (`interval`)    | `ambient`               | `local_minute`, `weekday`, `in_work_hours`, `weather_expression` | 形态 5 示例，替代 `robot_activity` 发呆池                               |
| 音乐律动与副歌高潮      | `music_cadence`     | `scheduled_pool` + 自定义状态机  | `ambient`               | `music_playing`, `audio_energy`                                  | 音频能量积分建议保留 Rust 状态机实现                                    |