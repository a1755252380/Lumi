# 灵动岛小表情状态变化与时间线全览

本文档根据当前代码实现整理了灵动岛机器人（小表情）的全部**状态层级、时间线、触发事件、侧边避让剧本、手势动效**以及 **72 个内置表情的接入状态**。

新增或修改事件线请遵循[事件线接入规范](TIMELINE_SPEC.md)，下文用于核对已有表现。

> 主要源码位置：
> - 表情资产定义：`crates/foundation/lumi-core/src/expressions.rs`
> - 动画与状态机核心：`crates/modules/lumi-island/src/robot.rs`、`crates/modules/lumi-island/src/motion.rs`
> - 岛内事件与音乐/工资/天气触发：`crates/modules/lumi-island/src/state.rs`
> - 陪伴活动时间线：`src/modules/island/robot_activity.rs`
> - 侧边避让剧本引擎：`src/modules/island/side_dodge.rs`、`assets/expressions/side_dodge/*.json`
> - 场景轮询、戳一戳与避让集成：`src/modules/island/scene.rs`、`src/runtime/app.rs`

---

## 1. 渲染决策优先级与模式配置

### 1.1 最终表情决策链（高优先级覆盖低优先级）

`RobotAnimator::expression()` 按以下顺序决定当前渲染的表情：

1. **总开关 / 开场攀爬**：若关闭 `robot_expressions` 或处于启动攀爬阶段（`climb_timer` 未结束），不渲染 SVG 表情（攀爬阶段使用程序化五官动画）。
2. **文件拖放悬停**：拖拽文件悬停到灵动岛上方时，强制显示 `DropReady`（置物张嘴）。
3. **高优先级临时反应（`reaction`）**：当存在优先级高于 `Ambient`（即 `Event` / `Interactive` / `Alert`）的临时反应时，显示该反应表情直至倒计时结束。
4. **窗口避让表情（`avoidance_face`）**：当无临时反应、或当前反应仅为 `Ambient` 级别时，显示避让表情（`Wary` / `Yielding`）。
5. **环境级临时反应（`Ambient`）**：若存在 `Ambient` 级别临时反应，显示该反应表情。
6. **常驻心情（`mood`）**：
   - 若正在播放音频（非视频）：除 `Sleeping` 与 `Working` 会优先保留外，默认为 `MusicBeat`（映射 `Vibing`）。
   - 否则采用 `companion_mood`（由 `SideDodge` 优先于 `RobotActivity` 提供：`Sleeping`、`Working`、`Watching` 或侧边避让阶段表情），若均无则回落为 `Idle`（基础待机眼睛 + 眨眼）。

### 1.2 临时反应抢占优先级（`ReactionPriority`）

当已有 `reaction` 正在播放时，新反应必须满足 **`新优先级 >= 当前优先级`** 才会覆盖（高优先级不被低优先级打断）：

| 优先级 | 数值 | 典型来源 |
| :--- | :---: | :--- |
| `Alert` | 3 | 低电量告警（`LowBatteryAlert`）、AI 配额不足（`< 10%`） |
| `Interactive` | 2 | 戳一戳连击、文件入库/复制验证码/整元工资庆祝、OTP/Toast 通知 |
| `Event` | 1 | 侧边避让离开、窗口避让回位、工资里程碑/下班、充电/断连、切歌连切、剪贴板/音量/壁纸/主题切换、全屏回归、拖放取消、配额报错 |
| `Ambient` | 0 | 活动时间线（静置/打哈欠/疲劳/发呆/逗弄/打字思考与完成/视频摸鱼）、天气与插件环境表情、音乐副歌/律动轮播、单次切歌开场、配额刷新思考 |

### 1.3 三种陪伴风格参数对照（`robot_companion_style`）

默认配置：`robot_expressions = true`，`robot_companionship = true`，`robot_companion_style = "playful"`，`robot_face_motion = true`，`robot_gestures = true`。

| 参数 / 行为 | `Playful`（活泼，默认） | `Balanced`（均衡） | `Quiet`（安静） |
| :--- | :---: | :---: | :---: |
| 活动与侧边避让轮询（`ROBOT_ACTIVITY_TIMER`） | 每 `500ms` | 每 `500ms` | 关闭（重置状态） |
| 专注打字判定时长（`focus_delay`） | `15s` | `30s` | 关闭 |
| 视频陪看判定时长（`watch_delay`） | `15s` | `45s` | 关闭 |
| 闲时发呆/卖萌轮播间隔（`daydream_interval`） | `18s` | `75s` | 关闭 |
| 活动反应冷却时间（`cooldown`） | `8s` | `24s` | 关闭 |
| 音乐副歌高潮触发（持续时长 / 冷却） | `1.2s` / `10s` | `2.2s` / `22s` | 关闭 |
| 音乐定时律动轮播（每 `11s`） | 开启 | 关闭 | 关闭 |
| 切歌表情 & 连切思考 | 开启 | 关闭 | 关闭 |
| 鼠标快速左右逗弄 / 晕眩再戳生气 | 开启 | 关闭 | 关闭 |
| 打字中途思考（`90s`） & 结束庆祝 | 开启 | 关闭 | 关闭 |
| 剪贴板 / 音量 / 壁纸 / 拖放取消反应 | 开启 | 关闭 | 关闭 |
| 工资步进里程碑（每满金额） | 每 `10` 元 | 每 `100` 元 | 关闭 |
| 全屏专注回归欢迎阈值 | `>= 5 分钟`（300s） | `>= 10 分钟`（600s） | 关闭 |

---

## 2. 核心时间线总览

### 2.1 启动入场、眨眼与切换过渡时间线

```mermaid
flowchart LR
    A["0.00s~0.25s 探头张望<br/>climb: 0.34→0.44<br/>0.12s 视线左→右"] --> B["0.25s~0.65s 挤眼拉起<br/>climb: 0.44→1.03<br/>squeeze_eyes=true"]
    B --> C["0.65s~0.95s 过冲回落<br/>climb: 1.03→1.00<br/>eye_height=1.12"]
    C --> D["0.95s~1.15s 落地轻眨<br/>1.02s~1.09s 眨眼<br/>hands 归零"]
    D --> E["进入 Idle 待机<br/>按 2.6/3.9/3.1/4.7/3.5s 周期眨眼"]
```

- **启动攀爬动画**（总长 `1.15s`，仅 `robot_face_motion = true` 时播放）：
  - `0.00s ~ 0.25s`：双手扒住边缘探头（`climb_progress: 0.34 -> 0.44`），`0.12s` 时视线从左（`-3.0`）切向右（`+3.0`）。
  - `0.25s ~ 0.65s`：用力拉起（`0.44 -> 1.03`），挤眼、撇嘴、身体纵向拉伸、双手摆动。
  - `0.65s ~ 0.95s`：回弹稳定（`1.03 -> 1.00`），眼睛微睁（`eye_height = 1.12`）。
  - `0.95s ~ 1.15s`：松手落地，在 `1.02s ~ 1.09s` 完成一次短眨眼（`eye_height = 0.14`）。
- **遮挡恢复入场动效（`EntranceStyle`）**：从 `Avoidance::Covered` 恢复显示时触发（非全屏、非 `off`）：
  - `robot_pull`（默认）：`1.24s`
  - `cyber_scan` / `portal_warp`：`0.82s`
  - `peek_slide` / `liquid_drop` / `spring_pop`：`0.62s`
- **待机眨眼周期**：仅在 `motion = true`、`mood == Idle` 且无其他动画时调度；间隔在 **`[2600ms, 3900ms, 3100ms, 4700ms, 3500ms]`** 中循环，单次眨眼持续 **`140ms`**（`sin` 曲线闭合至 `eye_height = 0.14`）。
- **表情切换与微动画**：
  - 任意表情切换时，播放 **`240ms`** 过渡融合，并施加一次果冻弹性脉冲（`stretch.impulse(4.2)`）。
  - 支持双帧微动画的表情以 **`2.4 Hz`**（约 `417ms/帧`）交替切换主/副 SVG 帧。

---

### 2.2 静置 / 犯困 / 唤醒时间线（`RobotActivity`）

基于系统最后键鼠输入时间 `quiet_for`（每 `500ms` 轮询一次）：

| 时间节点 | 条件 | 表情 / 状态变化 | 持续时间 | 类型 / 优先级 | 备注 |
| :--- | :--- | :--- | :---: | :---: | :--- |
| `0s ~ 30s` | 正常操作或短暂停顿 | `Idle`（微笑待机 + 定时眨眼） | 常驻 | Mood | — |
| `>= 30s` | 首次进入静置期 | `Peek`（好奇张望） | `2.4s` | `Ambient` | 单次静置期仅触发 1 次，豁免冷却 |
| `>= 60s` | 持续静置 1 分钟 | `Yawn`（打哈欠） | `2.8s` | `Ambient` | 单次静置期仅触发 1 次，豁免冷却 |
| `>= 180s` | 持续静置 3 分钟 | `RobotMood::Sleeping`（`Sleepy` 犯困打盹） | 常驻 | Mood | 即使播放音乐也会保持睡觉 |
| 任意键鼠输入 | 从 `quiet_for >= 30s` 恢复活动 | `Happy`（开心眯眼） | `2.2s` | `Ambient` | 唤醒欢迎，重置静置标记，豁免冷却 |

---

### 2.3 连续工作疲劳提醒时间线（`RobotActivity`）

只要有键鼠活动或 `quiet_for < 30s`，即累计连续活动时长 `active_for`；**静置满 `2 分钟`（`120s`）后全部清零重置**。所有疲劳提醒均**豁免冷却**：

```mermaid
flowchart LR
    S0["开始活动"] --> S1["20 分钟<br/>Stretch 伸懒腰 (3.4s)"]
    S1 --> S2["30 分钟<br/>Yawn 打哈欠 (3.4s)"]
    S2 --> S3["60 分钟<br/>LowAlert 精力告急 (3.6s)"]
    S3 --> S4["90 分钟<br/>Sad 委屈提醒休息 (3.6s)"]
    S4 --> S5["之后每 30 分钟<br/>交替 Stretch / Sad (3.6s)"]
    S5 -. "静置 >= 2 分钟" .-> S0
```

| 连续活动时长 | 阶段 | 触发表情 | 持续时间 |
| :--- | :---: | :--- | :---: |
| `20 分钟` | Stage 1 | `Stretch`（伸懒腰） | `3.4s` |
| `30 分钟` | Stage 2 | `Yawn`（打哈欠） | `3.4s` |
| `60 分钟` | Stage 3 | `LowAlert`（额度/电量告急） | `3.6s` |
| `90 分钟` | Stage 4 | `Sad`（委屈瘪嘴） | `3.6s` |
| `90 分钟` 之后每 `30 分钟` | Stage 5+ | 奇数阶段 `Stretch` / 偶数阶段 `Sad` 交替 | `3.6s` |
| 任意时刻静置 `>= 2 分钟` | 重置 | 清空 `active_since` 与 `active_stage` | — |

---

### 2.4 专注打字时间线（`RobotActivity`）

仅在**纯键盘输入**（无鼠标移动、无鼠标按键点击）且相邻输入间隔不超过 `8s`（`INPUT_GRACE`）时累计 `focus_elapsed`：

| 时间节点 | 条件 | 表情 / 状态变化 | 持续时间 | 备注 |
| :--- | :--- | :--- | :---: | :--- |
| `>= 15s`（Playful） / `>= 30s`（Balanced） | 持续打字 | `RobotMood::Face(Working)`（专注干活） | 常驻 | 即使播放音乐也会优先保持 `Working` |
| 深夜每 `25 分钟` | 本地时间 `00:00 ~ 04:59` 且持续专注 | `Yawn`（打哈欠） | `2.6s` | 豁免冷却 |
| 每 `90 秒` | 仅 `Playful` 模式 | `Thinking`（思考推理） | `2.8s` | 受冷却约束 |
| 结束打字（移动鼠标或停顿 `> 8s`） | 仅 `Playful` 模式，且本次打字 `>= 30s` | 交替触发 `Smug`（得意挑眉）/ `Done`（任务完成） | `2.2s` | 受冷却约束 |

---

### 2.5 视频陪看时间线（`RobotActivity`）

当媒体会话识别为视频播放（`is_playing && is_video`）时，优先于静置/专注/发呆逻辑：

| 时间节点 | 条件 | 表情 / 状态变化 | 持续时间 | 备注 |
| :--- | :--- | :--- | :---: | :--- |
| `0 ~ 15s`（Playful） / `0 ~ 45s`（Balanced） | 刚开始看视频 | 保持原状 | — | 等待确认持续观看 |
| `>= 15s`（Playful） / `>= 45s`（Balanced） | 持续看视频 | 常驻 `Watching`（吃瓜陪看） | 常驻 | 退出视频播放后重置 |
| 首次进入 `Watching` 时 | 处于工作时段（`salary.progress ∈ (0, 1)`） | 额外触发 `Slacking`（摸鱼划水） | `3.0s` | 单次连续观影仅触发 1 次，豁免冷却 |

---

### 2.6 音乐播放与律动时间线（`IslandState`）

音频播放（`playing() && !video_playing()`）期间：

| 触发场景 | 时间 / 阈值条件 | 表情变化 | 持续时间 | 优先级 | 适用风格 |
| :--- | :--- | :--- | :---: | :---: | :---: |
| 音频播放基态 | 持续播放（非 `Sleeping` / `Working`） | `MusicBeat` → `Vibing`（听歌晃头） | 常驻 | Mood | 全部 |
| 切歌开场 | 曲目变化且 6 秒内切歌 `< 3` 次 | 轮播 `Wink → Happy → Done → Peek` | `2.0s` | `Ambient` | 仅 `Playful` |
| 频繁切歌 | `6s` 窗口内切歌 `>= 3` 次 | `Thinking`（思考推理） | `2.0s` | `Event` | 仅 `Playful` |
| 副歌高潮 | `audio_energy >= 0.42` 持续 `1.2s`（Playful）/ `2.2s`（Balanced）；冷却 `10s` / `22s`（能量不足时按 `0.6x` 衰减） | `Singing`（陶醉哼唱） | `3.6s` | `Ambient` | `Playful` / `Balanced` |
| 定时律动轮播 | 每 `11.0s` 触发一次（副歌触发会重置计时） | 轮播 `Singing → Chill → Rock → DJ → Bass → Wink` | `3.2s` | `Ambient` | 仅 `Playful` |

---

### 2.7 闲时发呆 / 卖萌轮播时间线（`RobotActivity`）

在未处于视频、静置、专注、且当前无其他反应时，按 `daydream_interval`（`Playful: 18s` / `Balanced: 75s`）定期触发一次 **`3.0s`** 的 `Ambient` 表情（受冷却约束）：

1. 若 `step % 5 == 4` 且存在天气表情或展开态插件环境表情 → 展示该**环境表情**（如 `Sunny / Rainy / Snow / Thunder / Hot / Cold / Night`）。
2. 否则若处于工作时段且 `step % 5 == 3` → **`Slacking`**（摸鱼划水）。
3. 否则若处于午后犯困时段（`13:30 ~ 14:30`）或深夜（`23:00 ~ 04:59`）且 `step % 3 == 2` → **`Yawn`**（打哈欠）。
4. 否则按顺序从 **11 表情轮播池** 取值：
   `Wink` → `Daydream` → `Peek` → `Happy` → `Love` → `Shy` → `Smug` → `Cat` → `Ghost` → `Alien` → `Angel`

> **冷却豁免清单**：`RobotActivity::apply_cooldown` 中，以下 8 个表情不受 `8s / 24s` 冷却限制，总是立即触发：`Dizzy`、`Slacking`、`Yawn`、`Peek`、`Happy`、`Stretch`、`LowAlert`、`Sad`。

---

## 3. 窗口避让与侧边避让剧本时间线

### 3.1 普通前景窗口避让与挤压（`Scene::sync_avoidance` & `Presentation`）

| 避让状态变化 | 表情 / 视觉表现 | 持续时间 | 优先级 |
| :--- | :--- | :---: | :---: |
| `Clear -> Near`（窗口靠近，非从退避恢复） | `avoidance_face = Wary`（靠近警惕） | 保持至状态改变 | 避让层（覆盖 `Ambient`） |
| 进入 `Shifted`（岛被挤开侧移） | `avoidance_face = Yielding`（侧身避让） | 保持至状态改变 | 避让层（覆盖 `Ambient`） |
| 进入 `Covered`（被最大化/全屏遮挡） | 进入挤压状态 `Squeeze`（`Peek / Struggle / Push / Pout`），前 `180ms` 压缩过冲，`900ms` 稳定 | 保持至恢复 | 渲染层 |
| `Shifted / Covered -> Clear / Near`（恢复空旷） | `Relieved`（回位舒气）；若从 `Covered` 恢复则同时播放入场动效 | `1.2s` | `Event` |

### 3.2 侧边窗口靠近剧本（`SideDodge`）

- **检测条件**：每 `500ms` 扫描所有可见非最小化、非自身、非系统桌面/任务栏、尺寸 `>= 120×80px` 且纵向与灵动岛重叠的窗口；窗口边缘距离灵动岛左/右侧 **`<= 42px`**（且深入不超过 `24px`）即判定为 `Left`、`Right` 或 `Both`。
- **剧本加载**：每 `10s` 热扫描用户数据目录 / 程序目录 / `assets/expressions/side_dodge/*.json` 并合并内置剧本。
- **选角规则**：
  - 单侧靠近（`Left` / `Right`）：从非双侧剧本（`shy`、`curious`、`territorial`）中随机选取，且**避免连续两次选中同一剧本**。
  - 双侧夹击（`Both`）：从 ID 含 `both` 或 `sandwich` 的剧本（`sandwiched`、`sandwich_both`）中随机选取。
  - 窗口离开（回到 `None`）：播放 `leave_phase` 表情（默认 `Happy`，持续时间由 `exit_relief_ms` 钳制在 `0.8s ~ 3.5s`，缺省 `2.0s`），优先级为 `Event`。

#### 剧本 1：`shy`（社恐小可爱，单侧）

| 停留时长 | 剧本阶段 (`expression` / `gesture` / `fx`) | 实际映射 `Expression` |
| :--- | :--- | :--- |
| `0ms ~ 600ms` | `side_glance` / `none` / `question` | `Peek`（好奇张望） |
| `600ms ~ 2200ms` | `shy_shrink` / `cover_chest` / `sweat` | `Shy`（害羞贴贴） |
| `2200ms ~ 5000ms` | `peek_one_eye` / `peek_hold` / `none` | `Peek`（好奇张望） |
| `>= 5000ms`（每 `3200ms` 轮换） | `dwell_pool`: `tremble_shy` → `look_away` → `wipe_sweat` | `Shy` → `Shy` → `LowAlert` |
| 窗口离开 | `pop_relief` / `wipe_brow` / `sigh` (`900ms`) | `Happy`（`0.9s`, Event） |

#### 剧本 2：`curious`（爱凑热闹，单侧）

| 停留时长 | 剧本阶段 (`expression` / `gesture` / `fx`) | 实际映射 `Expression` |
| :--- | :--- | :--- |
| `0ms ~ 550ms` | `sparkle_eye` / `wave_hi` / `sparkle` | `Done`（任务完成） |
| `550ms ~ 2400ms` | `lean_peek` / `grab_edge` / `none` | `Peek`（好奇张望） |
| `2400ms ~ 5000ms` | `read_scan` / `chin_think` / `none` | `Thinking`（思考推理） |
| `>= 5000ms`（每 `3200ms` 轮换） | `dwell_pool`: `happy_nod` → `tilt_think` → `yawn_sleepy` | `Happy` → `Thinking` → `Yawn` |
| 窗口离开 | `pop_relief` / `wipe_brow` / `sigh` (`900ms`) | `Happy`（`0.9s`, Event） |

#### 剧本 3：`territorial`（护地盘小凶，单侧）

| 停留时长 | 剧本阶段 (`expression` / `gesture` / `fx`) | 实际映射 `Expression` |
| :--- | :--- | :--- |
| `0ms ~ 450ms` | `alert_frown` / `none` / `anger` | `Angry`（生气鼓腮） |
| `450ms ~ 2000ms` | `push_effort` / `push_side` / `anger` | `Angry`（生气鼓腮） |
| `2000ms ~ 5000ms` | `puff_angry` / `hips_cross` / `anger` | `Angry`（生气鼓腮） |
| `>= 5000ms`（每 `3200ms` 轮换） | `dwell_pool`: `hmph_side` → `poke_annoyed` → `give_up_sigh` | `Angry` → `Angry` → `Sad` |
| 窗口离开 | `pop_relief` / `wipe_brow` / `sigh` (`900ms`) | `Happy`（`0.9s`, Event） |

#### 剧本 4：`sandwiched`（双侧夹击彩蛋，双侧）

| 停留时长 | 剧本阶段 (`expression` / `gesture` / `fx`) | 实际映射 `Expression` |
| :--- | :--- | :--- |
| `0ms ~ 500ms` | `panic_both` / `hands_up` / `question` | `Shocked`（震惊瞪眼） |
| `500ms ~ 2400ms` | `squish_tight` / `push_both` / `sweat` | `LowAlert`（告急） |
| `2400ms ~ 5000ms` | `dizzy_squeezed` / `push_both` / `sweat` | `Dizzy`（晕头转向） |
| `>= 5000ms`（每 `3200ms` 轮换） | `dwell_pool`: `sad_squish` → `struggle_push` → `flat_zen` | `Sad` → `Angry` → `Sleepy` |
| 窗口离开 | `pop_relief` / `wipe_brow` / `sigh` (`900ms`) | `Happy`（`0.9s`, Event） |

#### 剧本 5：`sandwich_both`（剧本4 · 双侧夹击彩蛋，双侧）

| 停留时长 | 剧本阶段 (`state_id` / `hand_pose` / `fx`) | 实际映射 `Expression` |
| :--- | :--- | :--- |
| `0ms ~ 3500ms` | `both_panicked` / `guard_front` / `alert_wisp` | `Shocked`（震惊瞪眼） |
| `3500ms ~ 9500ms` | `both_dumpling` / `guard_front` / `sweat` | `LowAlert`（`fx: sweat` 优先命中） |
| `9500ms ~ 16000ms` | `both_surrender` / `hands_up` / `sweat` | `LowAlert`（告急） |
| `>= 16000ms` | `both_flat` / `idle_rest` / `zzz` | `Sleepy`（犯困打盹） |
| 窗口离开 | `both_freedom` / `wave_both` / `relief_puff` | `Happy`（`2.0s`, Event） |

---

## 4. 用户交互与系统事件触发全表

### 4.1 交互触发

| 触发动作 | 判定规则 / 时间窗 | 表情变化 | 持续时间 | 优先级 | 附加特效 |
| :--- | :--- | :--- | :---: | :---: | :--- |
| **戳一戳（第 1 下）** | 距上次点击 `> 650ms` 重置连击 | `Happy`（开心眯眼） | `1.4s` | `Interactive` | 星星特效 + 弹跳 + 金币/火花粒子 |
| **戳一戳（第 2 下）** | `650ms` 内连击 | `Shy`（害羞贴贴） | `1.6s` | `Interactive` | 同上 |
| **戳一戳（第 3 下）** | `650ms` 内连击 | `Love`（爱心眼） | `1.6s` | `Interactive` | 同上 |
| **戳一戳（第 4 下）** | `650ms` 内连击（之后循环回第 1 下） | `Dizzy`（晕头转向） | `2.2s` | `Interactive` | 同上 |
| **晕眩时再戳** | 当前处于 `Dizzy` 且为 `Playful` 模式 | `Angry`（生气鼓腮） | `2.0s` | `Interactive` | 清零连击 + 星星/粒子特效 |
| **鼠标左右逗弄** | `Playful` 模式，在岛中心 `±240×±160px` 内，`4s` 窗口中水平单步 `>= 24px` 且方向折返 `>= 3` 次 | `Dizzy`（晕头转向） | `2.2s` | `Ambient` | 豁免冷却 |
| **文件拖放悬停** | 拖着文件悬停在岛上方 | `DropReady`（置物张嘴） | 悬停期间 | 最高覆盖层 | 弹跳脉冲 `1.8` |
| **文件拖放取消** | 悬停后未松手移走（`Playful`） | `Sad`（委屈瘪嘴） | `1.5s` | `Event` | — |
| **文件放入暂存架** | `show_collected_files()` | `Chewing`（嚼文件入库）* | `1.4s` | `Interactive` | 星星特效 `0.7s` + 弹跳 `2.8` |
| **复制验证码** | 点击 `CopyOtp` 成功 | `Chewing`（`celebrate`）* | `1.4s` | `Interactive` | 星星特效 `0.7s` + 弹跳 `2.8` |
| **手动触发金币雨** | 点击 `SalaryCoinRain` | `Chewing`（`celebrate`）* | `1.4s` | `Interactive` | 星星 + 弹跳 + 金币雨 |

> \* 注：`celebrate()` 在 `robot_expressions = true` 时播放 `Expression::Chewing`（`1.4s`）；在 `robot_expressions = false` 时回退为程序化 `RobotMood::Happy`（`0.7s`）。

### 4.2 系统与业务事件触发

| 模块 | 触发事件 | 表情变化 | 持续时间 | 优先级 | 风格限制 |
| :--- | :--- | :--- | :---: | :---: | :--- |
| **通知 / OTP** | 收到验证码 `show_otp` | `Notify`（新消息/验证码） | `1.3s` | `Interactive` | 无 |
| **通知 / Toast** | 弹出轻量提示 `show_toast` | `Notify`（新消息/验证码） | `1.1s` | `Interactive` | 无 |
| **电量 / 外设** | 设备低电量告警 `LowBattery` | `LowBatteryAlert`（`LowAlert`） | `1.6s` | `Alert` | 无 |
| **电量 / 外设** | 接入电源 `on_ac: true` / 充电开始 / 充满 | `Charging`（充电回血） | `2.2s` | `Event` | 外设需非 `Quiet` |
| **电量 / 外设** | 外设断开 / 离线 | `Sad`（委屈瘪嘴） | `1.8s` | `Event` | 非 `Quiet` |
| **AI 配额** | 配额拉取报错 `QuotaStatus::Error` | `Error`（卡住报错） | `1.8s` | `Event` | 无 |
| **AI 配额** | 任意配额剩余 `< 10%` | `LowAlert`（额度告急） | `1.8s` | `Alert` | 无 |
| **AI 配额** | 正常刷新配额数据 | `AiThinking`（`Thinking`） | `0.75s` | `Ambient` | 无（仅空闲时） |
| **工资计算器** | 满整元 `SalaryCelebration::WholeYuan` | `celebrate()` → `Chewing` | `1.4s` | `Interactive` | 无 |
| **工资计算器** | 工资里程碑 `Milestone` / 步进（10元或100元） | `Money`（搞钱入账） | `2.2s` / `2.6s` | `Event` | 步进需非 `Quiet` |
| **工资计算器** | 下班进度达 `100%`（回落 `<95%` 后重置） | `Offwork`（下班狂欢） | `3.8s` | `Event` | 非 `Quiet` |
| **天气更新** | 天气表情变化（按 雷→雪→热≥34℃→冷≤8℃→雨→晴/夜 判定） | `Thunder / Snow / Hot / Cold / Rainy / Night / Sunny` | `2.8s` | `Ambient` | 非 `Quiet` |
| **插件槽位** | 展开态插件环境表情变化 | 同上 7 种天气/环境表情 | `2.8s` | `Ambient` | 非 `Quiet` |
| **剪贴板** | 剪贴板顶部内容变更 | `Done`（任务完成） | `1.6s` | `Event` | 仅 `Playful` |
| **系统音量** | 静音 `muted == true` | `Shy`（害羞贴贴） | `1.6s` | `Event` | 仅 `Playful` |
| **系统音量** | 音量骤升 `>= 85%` 或单次跳增 `>= 20%` | `Shocked`（震惊瞪眼） | `1.8s` | `Event` | 仅 `Playful` |
| **壁纸切换** | 应用新壁纸 `on_wallpaper_applied` | `Happy`（开心眯眼） | `1.6s` | `Event` | 仅 `Playful` |
| **明暗主题** | 切换浅色 / 深色主题（带动画） | 浅色 `Sunny` / 深色 `Wink` | `2.4s` | `Event` | 无 |
| **全屏回归** | 退出全屏且持续时长 `>= 5m`（Playful）/ `>= 10m`（Balanced） | `Happy`（开心眯眼） | `2.0s` | `Event` | 非 `Quiet` |

---

## 5. 表情微动效与手势映射

### 5.1 表情身体/眼睛微动效（`RobotAnimator::update`）

当 `robot_face_motion = true` 时，特定表情会叠加程序化位姿动画：

| 表情 | 微动效表现 |
| :--- | :--- |
| `Peek` | 跟随视线幅度 `0.65x`，柔和上下浮动（`2.6 rad/s`） |
| `Watching` | 跟随视线幅度 `0.45x`，微向下看（`y = 0.35`） |
| `Working` | 视线锁定居中（`0, 0`） |
| `Daydream` | 眼神向左上缓慢漂移画圈 |
| `Happy / Done / Offwork / Money` | 轻快小跳（`6.0 rad/s` 绝对值正弦）+ 身体微弹 |
| `Love / Shy / Wink` | 轻微左右摇摆（`3.8 rad/s` 椭圆轨迹） |
| `Yawn / Stretch` | 缓慢向上伸展拉长（`2.2 rad/s`，`stretch +0.07`） |
| `Smug / Sunny` | 轻微上下点头浮动（`2.8 rad/s`） |
| `Shocked` | 前 `0.35s` 瞬间拉高弹跳（`stretch +0.12` 线性回落） |
| `Singing` | 随音频能量与节拍左右摇摆弹跳 |
| `Vibing` / `MusicBeat` | 随音频能量下压弹动（`y` 与 `stretch` 随 `audio_energy` 律动） |
| `Dizzy` | 持续左右晃动（`13.0 rad/s`） |
| `Cold` | 前 `1.1s` 高频发抖（`32.0 rad/s`） |
| `Angry / Error` | 前 `0.55s` 气愤抖动（`26.0 rad/s`） |
| `DropReady` | 轻度跟随视线（`0.3x`），向下张嘴伸长（`stretch = 1.05`） |
| `LowBatteryAlert` | 举起双手高频挥动 + 机身剧烈左右抖动（`36.0 rad/s`） |

### 5.2 手势动画映射（`Gesture::for_face`）

单次表情触发手势动效持续 **`1.2s`**（`drag_hover` 与 `MusicBeat` 下持续循环）：

| 手势 (`Gesture`) | 关联表情 |
| :--- | :--- |
| `Wave`（挥手） | `Wink`, `Angel` |
| `Peace`（比耶） | `Money`, `Offwork`, `GameWin`, `GameMvp` |
| `ThumbsUp`（点赞） | `Happy`, `Praise`, `Chewing` |
| `Heart`（比心） | `Love` |
| `Clap`（鼓掌） | `Done`, `Proud` |
| `Cover`（捂脸/捂耳） | `Shy`, `Muted` |
| `ChinRest`（托腮） | `Thinking`, `Confused` |
| `Raise`（举手） | `Idea`, `Notify` |
| `Beat`（打节拍） | `Vibing`, `Singing`, `Rock`, `DJ`, `Bass`, `Chill` |
| `Typing`（敲键盘） | `Working`, `Overtime`, `Overloaded` |
| `Beckon`（招手接物） | `DropReady` |
| `Push`（推开） | `Pushing`, `Yielding` |
| `Wipe`（擦汗） | `Relieved`, `Hot` |
| `Shrug`（摊手） | `Annoyed`, `Boss`, `GameLag` |
| `Stretch`（伸懒腰） | `Stretch`, `Yawn`, `Sleepy` |

---

## 6. 全量 72 个表情资产索引与接入状态

> 下表列出 `crates/foundation/lumi-core/src/expressions.rs` 中的全部 72 个 `Expression` 枚举。标记 **「已接入」** 表示当前代码或侧边剧本可自动触发；标记 **「预留」** 表示资产与手势已就绪，尚未绑定自动触发逻辑。

| 分组 | 枚举名 | 中文名 | 接入状态 | 主要触发来源 |
| :--- | :--- | :--- | :---: | :--- |
| **日常** | `Idle` | 微笑待机 | 已接入 | 默认待机状态 |
| 日常 | `Happy` | 开心眯眼 | 已接入 | 戳1下、唤醒、发呆池、切歌、壁纸、全屏回归、避让离开 |
| 日常 | `Shy` | 害羞贴贴 | 已接入 | 戳2下、静音、发呆池、侧边剧本 `shy` |
| 日常 | `Sleepy` | 犯困打盹 | 已接入 | 静置 180s (`Sleeping`)、双侧夹击躺平阶段 |
| 日常 | `Peek` | 好奇张望 | 已接入 | 静置 30s、发呆池、切歌、侧边剧本 `shy`/`curious` |
| 日常 | `Sad` | 委屈瘪嘴 | 已接入 | 连续活动 90m+、外设断连、拖放取消、侧边剧本 |
| 日常 | `Dizzy` | 晕头转向 | 已接入 | 戳4下、鼠标左右逗弄、双侧夹击 `sandwiched` |
| 日常 | `Angry` | 生气鼓腮 | 已接入 | 晕眩时再戳、侧边剧本 `territorial`/`sandwiched` |
| 日常 | `Surprised` | 突然吓一跳 | 预留 | 暂未绑定自动触发 |
| 日常 | `Annoyed` | 无语凝噎 | 预留 | 已配手势 `Shrug`，暂未绑定自动触发 |
| **陪伴** | `Yawn` | 打哈欠 | 已接入 | 静置 60s、连续活动 30m、深夜专注 25m、午后/深夜发呆、剧本 `curious` |
| 陪伴 | `Watching` | 吃瓜陪看 | 已接入 | 视频播放 15s / 45s |
| 陪伴 | `Stretch` | 伸懒腰 | 已接入 | 连续活动 20m、90m 后每 30m 交替 |
| 陪伴 | `Daydream` | 发呆放空 | 已接入 | 闲时发呆轮播池 |
| 陪伴 | `Wink` | 单眼眨眼 | 已接入 | 发呆池、切歌、音乐轮播、切换深色主题 |
| 陪伴 | `Love` | 爱心眼 | 已接入 | 戳3下、发呆池 |
| 陪伴 | `Shocked` | 震惊瞪眼 | 已接入 | 音量骤升、双侧夹击开场阶段 |
| 陪伴 | `Smug` | 得意挑眉 | 已接入 | 专注打字完成交替、发呆池 |
| **音乐** | `Vibing` | 听歌晃头 | 已接入 | 音频播放基态 (`MusicBeat`) |
| 音乐 | `Singing` | 陶醉哼唱 | 已接入 | 音频高能量副歌、音乐定时轮播 |
| 音乐 | `Rock` | 摇滚狂热 | 已接入 | 音乐定时轮播（Playful） |
| 音乐 | `Chill` | 抒情陶醉 | 已接入 | 音乐定时轮播（Playful） |
| 音乐 | `DJ` | 打碟电音 | 已接入 | 音乐定时轮播（Playful） |
| 音乐 | `Bass` | 重低音震动 | 已接入 | 音乐定时轮播（Playful） |
| 音乐 | `MusicSad` | 伤感情歌 | 预留 | 暂未绑定自动触发 |
| 音乐 | `Muted` | 静音捂耳 | 预留 | 已配手势 `Cover`（当前静音事件使用 `Shy`） |
| **工作** | `Thinking` | 思考推理 | 已接入 | AI 配额刷新、打字 90s、6s 内连切 3 首歌、剧本 `curious` |
| 工作 | `Working` | 专注干活 | 已接入 | 纯键盘持续输入 15s / 30s |
| 工作 | `Done` | 任务完成 | 已接入 | 打字完成交替、剪贴板更新、切歌、剧本 `curious` |
| 工作 | `Error` | 卡住报错 | 已接入 | AI 配额拉取报错 |
| 工作 | `Boss` | 老板来了 | 预留 | 已配手势 `Shrug`，暂未绑定 |
| 工作 | `Overtime` | 熬夜加班 | 预留 | 已配手势 `Typing`，暂未绑定 |
| 工作 | `Coffee` | 续命咖啡 | 预留 | 暂未绑定 |
| 工作 | `Overloaded` | 需求爆炸 | 预留 | 已配手势 `Typing`，暂未绑定 |
| **工资** | `Money` | 搞钱入账 | 已接入 | 工资里程碑与步进（10元 / 100元） |
| 工资 | `Slacking` | 摸鱼划水 | 已接入 | 工作时段看视频、工作时段发呆轮播 |
| 工资 | `Offwork` | 下班狂欢 | 已接入 | 工资进度达到 `100%` |
| **AI** | `Idea` | 灵感乍现 | 预留 | 已配手势 `Raise`，暂未绑定 |
| AI | `Praise` | 夸夸鼓励 | 预留 | 已配手势 `ThumbsUp`，暂未绑定 |
| AI | `Confused` | 满头问号 | 预留 | 已配手势 `ChinRest`，暂未绑定 |
| AI | `Listening` | 专注倾听 | 预留 | 暂未绑定 |
| AI | `Scanning` | 数据扫描 | 预留 | 暂未绑定 |
| AI | `Proud` | 得意洋洋 | 预留 | 已配手势 `Clap`，暂未绑定 |
| **天气** | `Sunny` | 晴朗墨镜 | 已接入 | 晴天更新、插件环境、发呆池、切换浅色主题 |
| 天气 | `Rainy` | 下雨郁闷 | 已接入 | 雨天更新、插件环境、发呆池 |
| 天气 | `Cold` | 降温发抖 | 已接入 | 温度 `<= 8℃`、插件环境、发呆池 |
| 天气 | `Thunder` | 雷暴预警 | 已接入 | 雷暴天气码/关键字、插件环境、发呆池 |
| 天气 | `Snow` | 冬日飘雪 | 已接入 | 降雪天气码/关键字、插件环境、发呆池 |
| 天气 | `Hot` | 酷暑融化 | 已接入 | 温度 `>= 34℃`、插件环境、发呆池 |
| 天气 | `Night` | 静谧星空 | 已接入 | 夜间晴朗、插件环境、发呆池 |
| 天气 | `Wind` | 大风吹乱 | 预留 | 暂未绑定 |
| **系统** | `Charging` | 充电回血 | 已接入 | 接入电源、外设充电开始/充满 |
| 系统 | `LowAlert` | 额度/电量告急 | 已接入 | 低电量告警、配额 `<10%`、连续活动 60m、侧边剧本 |
| 系统 | `DropReady` | 置物张嘴 | 已接入 | 拖放文件悬停灵动岛 |
| 系统 | `Notify` | 新消息/验证码 | 已接入 | OTP 验证码、Toast 通知 |
| 系统 | `Chewing` | 嚼文件入库 | 已接入 | 文件入库、复制验证码、整元工资、金币雨（`celebrate`） |
| 系统 | `Offline` | 断网失联 | 预留 | 暂未绑定（当前外设离线使用 `Sad`） |
| 系统 | `Shield` | 隐私保护 | 预留 | 暂未绑定 |
| **避让** | `Wary` | 靠近警惕 | 已接入 | 前景窗口靠近（`Avoidance::Near`） |
| 避让 | `Yielding` | 侧身避让 | 已接入 | 前景窗口挤开岛体（`Avoidance::Shifted`） |
| 避让 | `Relieved` | 回位舒气 | 已接入 | 窗口移开恢复（`Shifted/Covered -> Clear/Near`） |
| 避让 | `Squeezed` | 委屈被挤 | 预留 | 暂未绑定（当前遮挡由 `Squeeze` 样式渲染） |
| 避让 | `Pushing` | 努力顶出 | 预留 | 已配手势 `Push`，暂未绑定 |
| **游戏** | `GameFocus` | 全神贯注 | 预留 | 暂未绑定 |
| 游戏 | `GameWin` | 大吉大利 | 预留 | 已配手势 `Peace`，暂未绑定 |
| 游戏 | `GameLost` | 遗憾落败 | 预留 | 暂未绑定 |
| 游戏 | `GameMvp` | 全场 MVP | 预留 | 已配手势 `Peace`，暂未绑定 |
| 游戏 | `GameLag` | 延迟飙高 | 预留 | 已配手势 `Shrug`，暂未绑定 |
| **彩蛋** | `Cat` | 猫猫卖萌 | 已接入 | 闲时发呆轮播池 |
| 彩蛋 | `Ghost` | 调皮幽灵 | 已接入 | 闲时发呆轮播池 |
| 彩蛋 | `Alien` | 外星信号 | 已接入 | 闲时发呆轮播池 |
| 彩蛋 | `Angel` | 天使光环 | 已接入 | 闲时发呆轮播池 |
