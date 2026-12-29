# Lumi 原型目录

用 Edge 打开[原型导航](index.html)。四个常用入口直接可见，专项预览、基线与历史方案按用途折叠。所有数据只用于模拟，请勿填写真实凭据。

## 版本清单 · 2026-12-29

| 入口 | 状态与核对范围 | 参考来源 |
| --- | --- | --- |
| [初见微光](settings/welcome/index.html) | P0 待确认 · 四步引导、模拟桌面与设置重看，刷新重置 | 灵动岛悬停、托盘菜单与设置导航。所有跳转均为页内演示 |
| [插件快捷键](settings/plugin-hotkeys.html) | 已确认 · 双入口同步模拟 | 插件清单与快捷键页 |
| [渠道与额度 · 纯 Logo](settings/provider-logo.html) | 正式界面已接入。渠道切换与紧凑弹窗，模拟数据 | [AI 调度](../crates/apps/lumi-settings/ui/pages/bubble_language.slint)、[额度](../crates/apps/lumi-settings/ui/pages/quota.slint) |
| [轻语 · 记忆设置](settings/chat-memory.html) | 已确认 420ms 展开动效。高级设置使用 Collapse，模拟开关与摘要，工作台「浮层与弹窗」可单独试用 | [聊天界面](../crates/apps/lumi-settings/ui/chat.slint) |
| [轻语 · 信息与微信表情](settings/chat-v2.html) | 已确认。记忆旁的信息入口、双头像、灵动岛模拟与微信组件 110 个表情 | [聊天界面](../crates/apps/lumi-settings/ui/chat.slint) |
| [设置中心](settings/index.html) | P1 主原型。核对七组导航、标题栏、页码与分区，增加轻语、桌面歌词、插件快捷键示例 | [导航](../crates/apps/lumi-settings/ui/main.slint)、[字段](../crates/apps/lumi-settings/src/pages.rs)、[初始页](../crates/apps/lumi-settings/src/controller.rs) |
| [Aether UI](aether-ui/index.html) | 组件工作台，单独维护 | [说明](aether-ui/README.md) |
| [桌面歌词](lyrics/index.html) | 独立演示，歌词设置在桌面美学中 | [说明](lyrics/README.md) |
| [桌面组件工作室](settings/widgets-v3/index.html) | 主原型和独立演示共用 V3。旧版基线使用 V2 | [说明](settings/widgets-v3/README.md) |
| [原始导航基线](settings/baseline/index.html) | 六组 24 项，默认主题中心，复用公共脚本 | 整套原始文件可在 Git 版本 056112362a3d455320f69dcc8b71d8d3b6d933bb 的 prototype/settings 查阅 |

## 维护与归档

- [导航页](index.html) 是入口清单。新方案加入对应专项，保留实际版本路径。已替代的方案移入折叠历史区并保留旧地址，迁移前检查脚本、样式、iframe、测试和文档引用。
- 正式页面更新时对照相同窗口、缩放、主题和模拟状态。记录核对范围与日期，确认后更新主原型。基线用于回看。版本号表示方案迭代，验收状态另记。
- 运行 `node prototype/settings/tests/inventory.cjs` 检查清单、离线加载与主导航映射。交互检查见[设置中心说明](settings/README.md)。

## 主原型内的合并路径

| 操作 | 入口与模拟边界 |
| --- | --- |
| 模型与插件 | 智脑 → AI 调度。授权、额度、每分钟调用限制、渠道和诊断使用内存数据，模拟调用每次 100 Token。 |
| 人格 | 智脑 → 人格管理 → 从聊天记录创建。采样、排除、暂停、继续、盲测后可编辑草稿。保存后可追加材料、纠正称呼、管理记忆和恢复版本。雷达数值为示例，私人记忆与版本不进入导出。 |
| 主题材质 | 桌面美学 → 主题中心。选择范围后应用，可撤销一次。偏好 → 界面与主题可单独预览、对比或跟随材质。 |
| 组件 | 主题中心 → 编辑桌面。V3 在完成时提交两屏布局，取消放弃本次编辑。主屏基础实例与设置开关联动，副屏和复制实例单独编辑。 |
| 待办和倒数日 | 日常管家 → 日常工具。桌面样式按钮直达相应组件。切换页面前先保存正在编辑的条目。 |
| 灵动岛与轻语 | 气泡与语言可试用主动程度、引用与续聊。任务与提醒 P0 保留为独立实验。 |
| 频谱与歌词 | 桌面美学 → 桌面频谱或桌面歌词。共用专项画布及折叠设置。 |

历史方案按入口归档。保留原路径以兼容书签、基线和专项回归。浏览器模拟的材质、桌面行为、模型结果与真实系统仍需分开验收。

## 更新检查

在仓库根目录用 `node prototype/settings/tests/check.cjs` 运行主原型检查，需要 Edge 与 playwright-core。检查覆盖离线入口、导航映射、版本、页面状态、跨页交互与源码快照。清单中的更新日期和源码快照记录对照起点，视觉验收另行记录。

`node prototype/settings/tests/sources.cjs` 可独立列出变化的设置 UI 和相关 Rust 文件。核对对应页面后，运行 `node prototype/settings/tests/sources.cjs --reviewed ui/main.slint` 更新指定条目，将示例路径替换为实际核对过的路径。可一次提供多个路径。快照只比较文件内容，自动忽略换行符差异。
