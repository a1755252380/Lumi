# Aether UI 0.1.0 · 组件交互原型

用 Edge 或任意现代浏览器直接打开 [index.html](index.html)，无需启动服务器、安装依赖或编译 Rust。建议在 100% 缩放、视口宽度 ≥ 820px 下浏览。

本原型从 `crates/foundation/aether-ui/ui/index.slint` 完整抽离，用于离线预览、交互验收以及后续视觉/动效参数的快速迭代调整。**所有状态与操作仅在浏览器内存中运行，不读写真实配置文件或系统设置。**

## 内置能力

- **全局切换**：顶部工具栏随时切换浅色/深色模式（`Theme.dark-mode`）、4 组强调色（`Theme.accent-index`：紫罗兰 / 晴空蓝 / 薄荷绿 / 琥珀金）及减弱动效（`Theme.anim-duration: 0ms`）。
- **Token 实时微调器**：点击右上角「调参抽屉」可实时调整卡片圆角、控件圆角和动效时长，并一键复制对应 Slint 参数片段。
- **回调日志条**：底部实时记录各组件触发的回调事件及传参，便于对照 Slint 接口契约。

## 组件覆盖清单（18 / 18 项导出）

| 分类 | 组件 / 导出项 | 正式源码对应 | 原型分页 |
| --- | --- | --- | --- |
| L0 Tokens | `Theme` | `crates/foundation/aether-ui/ui/theme.slint` | 概览与 Tokens |
| L1 动作 | `QuietButton` | `crates/foundation/aether-ui/ui/QuietButton.slint` | 按钮与开关 |
| L1 开关 | `JellyToggle` | `crates/foundation/aether-ui/ui/navigation.slint` | 按钮与开关 |
| L1 输入 | `SettingInput` | `crates/foundation/aether-ui/ui/input.slint` | 输入与选择 |
| L2 选择器 | `SettingSelect`、`SettingSelectOption`、`StringSelect`、`OptionSelect` | `crates/foundation/aether-ui/ui/setting-select.slint` | 输入与选择 |
| L2 导航 | `SidebarBrand`、`SidebarIndicator`、`SidebarItem` | `crates/foundation/aether-ui/ui/sidebar.slint` | 导航与过渡（及左侧工作台侧栏） |
| L2 分段与页签 | `JellySegment`、`OptionItem`、`SectionTabs` | `crates/foundation/aether-ui/ui/navigation.slint` | 导航与过渡 |
| L2 过渡 | `PageTransition` | `crates/foundation/aether-ui/ui/feedback.slint` | 导航与过渡 |
| L1/L2 加载 | `LoadingBar`、`ScopedLoadingOverlay`、`LoadingOverlay` | `crates/foundation/aether-ui/ui/feedback.slint` | 反馈与加载 |
| L2 提示 | `Toast`、`TooltipHost`、`HelpTooltip`、`TooltipOverlay` | `feedback.slint` / `tooltip.slint` | 反馈与加载 |
| L2 浮层 | `Drawer` (`SettingsDrawer`)、`Modal` | `SettingsDrawer.slint` / `feedback.slint` | 浮层与弹窗 |
| L1 图标 | `PluginIconBox` | `crates/foundation/aether-ui/ui/PluginIconBox.slint` | 图标与组合 |

## 文件说明

- [index.html](index.html)：离线入口页面（含严格 CSP，禁止网络请求与表单提交）。
- [tokens.css](tokens.css)：1:1 映射 `theme.slint` 的 CSS Custom Properties。
- [components.css](components.css)：全部 Aether UI 组件样式（`.ae-*`）与工作台布局样式。
- [components.js](components.js)：可复用组件交互引擎（含双速果冻拉伸动画、键盘导航、Esc 浮层栈、2.4s Toast 自动消失计时器与 Tooltip 边界避让）。
- [app.js](app.js)：7 个组件展示页与 Token 实时微调抽屉。

## 同步回正式实现

在原型中确认视觉或交互调整后，按 `docs/components/AETHER_UI.md` 与 `docs/components/COMPONENTS.md` 同步修改 `crates/foundation/aether-ui/ui/` 对应 `.slint` 文件，并通过 `cargo run -p aether-gallery` 进行原生端验收。
