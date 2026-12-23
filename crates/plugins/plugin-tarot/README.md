# Lumi · 星语 (`plugin-tarot`)

基于 **Rust + Slint 1.8** 1:1 复刻 `lumi_1909_78.html`（1909 经典韦特 78 张塔罗占卜 · 典藏沉浸版）的 Lumi Sidecar 插件，严格遵循 `PLUGIN_DEVELOPMENT_GUIDE.md` 与 `EXTENSIONS.md` 规范。

## 宿主 AI 流式推演

确认消耗后，星语通过 `ai.stream` 发送当前问题和牌阵。按请求 ID 显示 `ai.delta` 正文，最终回复覆盖预览。重置牌阵会忽略旧回复，已经发出的请求仍可能计费。只有旧宿主明确拒绝未知方法且没有任何增量时才尝试一次 `ai.generate`。断流、撤权或连续 45 秒没有新内容时显示失败原因并提供本地解读。已生成的在线片段可展开查看。用户可确认用量后重新推演，每次重试都会发起新的请求。

输出上限为 960 Token，实际预留还包括输入。较长的问题和多牌阵可能超过每日剩余额度。在设置中心的 AI 调度中为星语授权并设置渠道、限额。更新插件后需要重新授权。

从项目根目录运行 `./crates/plugins/plugin-tarot/scripts/test_stream.ps1`。脚本使用独立临时目录、测试版星语子进程、宿主测试进程、Windows 命名管道和回环 SSE 服务，不需要真实密钥。首段写入 Slint 属性后才允许模拟模型继续返回，另测中断、过期消息、兼容回退与撤权。测试覆盖确认后的推演流程，不操作已安装版本。

## v1.1.0 重点优化
1. **零缺字方框（全本地 SVG 图标）**：所有星芒、AI 推演星徽、切牌光刃、8 相月相、深浅主题日/月图标全部内置为 `assets/icons/*.svg`，顶部颜文字全部替换为 Windows 100% 兼容字符。
2. **完整 1:1 动效补齐**：
   - 全阶段切换 `fadeUp` 渐入上浮动画
   - 按钮、牌阵卡片、推荐问题 Chip 果冻弹性悬停与按压反馈
   - 78 张 3×26 扇形牌桌弹簧插值（`lerp`）悬停抬升、邻牌挤让与金边光晕
   - 洗牌收束金光、切牌牌堆厚度阴影与切完金光、贝塞尔飞牌金边与金尘尾迹、3D 翻牌悬空抬升与斜向金光扫过
3. **AI 深度推演 Token 消耗确认弹窗 + 专属 1909 韦特大师 Prompt**：
   - 点击「生成 AI 深度推演」先弹出整窗磨砂确认 Modal，明确提示会消耗 Token 并可能产生额外费用
   - 确认后使用「星语」独有的四段式 1909 韦特塔罗大师 Prompt（融入月相、元素尊贵生克、大小阿卡纳比例、正逆位细微意象与行动指引）调用 Lumi 宿主 `ai.generate`
4. **本地离线牌面目录 `assets/cards/`**：
   - 支持直接将 78 张牌面图片放入 `assets/cards/`（命名见 `assets/cards/README.md`），运行时优先秒开本地素材
   - 附带一键下载脚本 `scripts/download_cards.ps1`，可直接批量下载全部 78 张 1909 韦特公版原画至 `assets/cards/`

## 接入与打包
```powershell
# 1. 可选：一键下载全部 78 张 1909 经典韦特原画到本地 assets/cards/
powershell -ExecutionPolicy Bypass -File crates\plugins\plugin-tarot\scripts\download_cards.ps1

# 2. 编译与单元测试（0 错误 0 警告）
cargo test -p plugin-tarot

# 3. 脱离宿主独立预览
cargo run -p plugin-tarot

# 4. 打包发布插件（pack_plugins.ps1 会自动把 assets/cards/ 一并打入 zip）
powershell -ExecutionPolicy Bypass -File scripts\pack_plugins.ps1 -PluginId tarot
```
