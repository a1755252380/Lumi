# Lumi（微光）灵动岛 L1 气泡文案 JSON 规范（v1.1）

本文档定义 Lumi 灵动岛 **L1 动态气泡语言引擎（`BubbleCopyEngine`）** 的外置词库 JSON 格式、文案与彩色 Emoji 编写规范，以及使用 `build/import_bubble_copy.bat` 一键校验并自动导入的方法。

---

## 1. 文件落点与加载优先级

Lumi 启动时自动按以下优先级加载 L1 词库（均采用 UTF-8 无 BOM 编码）：

1. **`config/bubble_copy_l1.json`**（运行时优先热覆盖，导入后无需重新编译即可在下次启动生效）
2. **`assets/bubble_copy_l1.json`**（仓库内置词库，随打包发布）
3. 内置 Rust 兜底模板（当两处文件均不存在，或某事件未在 JSON 中定义时自动兜底）

---

## 2. JSON Schema 规范（v1.1）

```json
{
  "version": "1.1",
  "shared_slots": {
    "soft_tail": ["~", "哦", "呀", ""],
    "care_action": ["喝口温水", "眨眨眼", "伸个懒腰", "活动下脖子", "看看远处"]
  },
  "events": {
    "work_fatigue": {
      "tone": "info",
      "speak_prob": 0.75,
      "cooldown_sec": 1800,
      "local_slots": {
        "lead": ["已经专注", "连着忙了", "盯屏幕", "连续工作"],
        "tip": ["起来晃两步", "喝口水歇会儿💧", "先放松两分钟"]
      },
      "rules": [
        {
          "id": "fatigue_balanced",
          "styles": ["balanced", "quiet"],
          "weight": 10,
          "when": { "min_streak_min": 30 },
          "pattern": "[lead]{streak_min}分钟了，[care_action]"
        },
        {
          "id": "fatigue_playful",
          "styles": ["playful"],
          "weight": 10,
          "when": { "min_streak_min": 30 },
          "pattern": "[lead]{streak_min}分钟啦，[tip][soft_tail]"
        }
      ]
    }
  }
}
```

### 2.1 字段详解

| 路径 | 类型 | 必填 | 默认值 | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| `version` | `string` | 是 | `"1.1"` | 规范版本号，兼容 `"1.0"` 与 `"1.1"` |
| `shared_slots` | `map<string, string[]>` | 否 | `{}` | 全局共享词块表，任意事件的 `pattern` 均可用 `[词块名]` 引用 |
| `events` | `map<string, Event>` | 是 | — | 按标准事件 key 索引的事件表（见第 4 节） |
| `events[k].tone` | `string` | 否 | 引擎自动推导 | 气泡左侧语义光点：`info`（蓝）/ `success`（绿）/ `warning`（橙）/ `accent`（紫）/ `neutral`（无点） |
| `events[k].speak_prob` | `number` | 否 | `1.0` | 触发时开口说话概率（`0.0 ~ 1.0`）；高频事件建议 `0.3 ~ 0.5` |
| `events[k].cooldown_sec` | `integer` | 否 | `0` | 单事件冷却秒数，防止高频刷屏 |
| `events[k].local_slots` | `map<string, string[]>` | 否 | `{}` | 仅当前事件可用的局部词块表（与 `shared_slots` 同名时局部优先） |
| `rules[].id` | `string` | 否 | `""` | 规则标识，便于排查与统计 |
| `rules[].styles` | `string[]` | 否 | `[]`（全性格） | 生效的陪伴性格：`quiet` / `balanced` / `playful` |
| `rules[].weight` | `integer` | 否 | `10` | 同事件多条匹配规则的抽选权重（`>= 1`） |
| `rules[].when` | `object` | 否 | `null` | 触发门控条件，全部满足才参与抽选 |
| `rules[].when.hours` | `integer[]` | 否 | `[]`（全天） | 允许触发的小时列表（`0 ~ 23`） |
| `rules[].when.min_streak_min` | `integer` | 否 | — | 连续专注分钟数下限 |
| `rules[].when.min_fullscreen_min` | `integer` | 否 | — | 退出全屏前的持续分钟数下限 |
| `rules[].when.min_cpu_pct` | `integer` | 否 | — | CPU 占用率下限（`0 ~ 100`） |
| `rules[].pattern` | `string` | 是 | — | 模板字符串：**`[slot]`** 展开词块，**`{var}`** 替换上下文环境变量 |

---

## 3. 上下文环境变量（`{var}`）

| 变量 | 类型/格式 | 说明 |
| :--- | :--- | :--- |
| `{period}` | 字符串 | 自动根据当前时间推导：`清晨` / `上午` / `中午` / `下午` / `傍晚` / `深夜` / `凌晨` |
| `{streak_min}` | 正整数 | 连续活动/专注分钟数（引擎自动保证 `>= 1`） |
| `{fullscreen_min}` | 正整数 | 刚刚退出全屏的持续分钟数（引擎自动保证 `>= 1`） |
| `{cpu_pct}` | `0..100` | 当前 CPU 占用率百分比 |

---

## 4. 文案与彩色 Emoji 编写红线

> `lumi-render` 已开启 Direct2D 彩色字体渲染（`D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`），气泡内可直接渲染 Windows 彩色 Emoji。

1. **彩色 Emoji 适度点缀（不要每句都带）**：
   - 建议整份词库中 **约 20% ~ 35%** 的词块或句子带 1 个 Emoji 作为情绪点缀，其余保持纯净文字，避免视觉杂乱；
   - 优先选用 Windows 10/11 原生全兼容的常见基础 Emoji（如 `☀️` `🌙` `✨` `💧` `☕` `🔥` `❄️` `⚡` `🎧` `🎉`），尽量避开极生僻或最新 Unicode 扩展字符。
2. **字数严格克制**：
   - 单条最终拼出成品建议 **4 ~ 18 字**，运行时硬上限为 **22 个 Unicode 标量值**。词块和变量展开后，将每个回车和换行换成空格，裁去首尾空白、包裹引号和列表符号，再裁去空白，按 Rust `chars().count()` 计数。超长成品丢弃。例：21 个汉字加 🎧 共 22 个值，加 ☀️ 则为 23 个值（含 U+FE0F）。见[共用边界样本](../../crates/modules/lumi-island/tests/fixtures/bubble_copy_lengths.json)。
3. **去 AI 味**：
   - 严禁出现“主人”“您好”“亲爱的”“作为AI”等模板腔；保持自然、简短、微光陪伴感。
4. **性格区分**：
   - `quiet` / `balanced`：温和、克制、信息清晰；
   - `playful`：活泼、俏皮、可带轻微吐槽与适度 Emoji。

---

## 5. 标准事件 Key 清单（`events`）

| 分类 | 标准 Key | 推荐 `tone` | 说明 |
| :--- | :--- | :--- | :--- |
| **时间节律** | `time_greeting` | `info` | 每日问候（可按 `when.hours` 分早/午/晚规则） |
| | `time_meal` | `info` | 午饭 / 晚饭提醒（如 `hours: [12, 13, 18, 19]`） |
| | `time_late_night` | `warning` | 深夜熬夜提醒（如 `hours: [23, 0, 1, 2, 3, 4]`） |
| | `time_monday` | `info` | 周一开工加油 |
| | `time_off_work` | `success` | 快下班提醒 |
| | `work_fatigue` | `info` | 连续专注/久坐提醒（可用 `{streak_min}`） |
| **交互陪伴** | `fullscreen_return` | `success` | 退出全屏回归（可用 `{fullscreen_min}`） |
| | `pet_head` | `accent` | 摸头互动 |
| | `poke_react` | `accent` | 单击戳一戳 |
| | `long_press_hold` | `accent` | 长按拎起 |
| **系统状态** | `clipboard_copy` | `success` | 普通复制（建议 `speak_prob: 0.35`） |
| | `clipboard_burst` | `accent` | 连续高频复制 |
| | `network_offline` | `warning` | 断网提醒 |
| | `network_online` | `success` | 恢复联网 |
| | `cpu_warm` | `info` | CPU 负载偏高（可用 `{cpu_pct}`） |
| | `cpu_high` | `warning` | CPU 高温高载（可用 `{cpu_pct}`） |
| | `cpu_cool` | `success` | CPU 降温恢复 |
| | `volume_mute` | `neutral` | 静音提示 |
| | `volume_loud` | `warning` | 音量过大护耳提醒 |
| | `notify_arrive` | `info` | 普通通知到达（建议 `speak_prob: 0.45`） |
| | `notify_flood` | `warning` | 通知刷屏提醒 |
| **P1 扩展** | `backspace_rage` | `accent` | 狂按退格键 |
| | `caps_lock_shout` | `warning` | 大写锁定连打 |
| | `island_drag_hit` | `accent` | 拖拽灵动岛撞边 |
| | `island_drag_dizzy` | `accent` | 拖拽甩晕 |
| | `lock_screen_reunion` | `success` | 锁屏/休眠回归 |
| | `rapid_window_switch` | `accent` | 高频切窗 |
| | `window_shake_dizzy` | `accent` | 晃动窗口晕眩 |
| **轻量系统反馈** | `sys_screenshot` / `sys_audio_switch` / `sys_recycle_empty` / `sys_usb_plug` | `success` / `info` | 可选扩展（`sys_low_battery` 保留在岛内红字告警，不建议放气泡） |

---

## 6. 一键自动导入方法

处理好 JSON 文件后，使用项目自带脚本 **`build/import_bubble_copy.bat`** 即可完成校验与导入：

- **方式 1（最方便）**：直接把你的 `.json` 文件 **拖拽到 `build/import_bubble_copy.bat` 图标上**；
- **方式 2（双击交互）**：直接双击 `build/import_bubble_copy.bat`，按提示拖入或粘贴 `.json` 文件路径回车；
- **方式 3（命令行）**：
  ```powershell
  .\build\import_bubble_copy.bat "D:\path\to\your_bubble_copy.json"
  ```

仅校验可执行 `powershell -NoProfile -File scripts/import_bubble_copy.ps1 -SourcePath <文件路径> -CheckOnly`。该模式在备份和写入前退出，警告需查看输出。脚本按词块和示例变量抽样，运行时以实际展开值为准。

完整导入步骤如下。

1. 解析 JSON 并检查 `events`、规则内容、`tone`、`speak_prob` 与 `styles`，版本兼容性另按第 2 节核对。
2. 对每条规则做抽样展开质检（检查是否超过 22 个 Unicode 标量值、是否含违禁 AI 模板腔、统计彩色 Emoji 占比）；
3. 自动备份旧词库至 `config/cache/bubble_copy_l1.bak.json`；
4. 以 UTF-8（无 BOM）写入 `assets/bubble_copy_l1.json` 与 `config/bubble_copy_l1.json`。
