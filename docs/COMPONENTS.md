# Aether UI 组件库规范

[Aether UI 0.1.0 组件接口、展示程序与完整调用示例](AETHER_UI.md)。运行 `cargo run -p aether-gallery` 预览。正式设置中心由 `SettingsFeedback` 挂载全窗反馈，外观方案通过 `Settings.apply-appearance(mode, accent)` 一次提交。嵌入面板参考[面板浮层协议](PLUGIN_DEVELOPMENT_GUIDE.md#面板浮层协议)。

## 分层
L0 Tokens → L1 基础组件 → L2 复合组件 → L3 业务组件 → L4 页面。高层可依赖低层，反向依赖禁止。

| 层 | 建议组件 |
|---|---|
| L1 | Button、Icon、Input、Switch、Slider、Checkbox |
| L2 | SettingRow、SettingGroup、Sidebar、Dialog、Toast、SearchBox |
| L3 | ExtensionCard、ThemePreview、ModuleEditor |

- 优先封装 Standard Widgets，保留键盘及无障碍能力。
- 组件接口使用明确属性、回调和变体，不暴露内部实现细节。
- 根据用途覆盖 default、hover、pressed、focused、disabled、loading、error、selected 状态。
- 业务页面禁止复制组件仅修改颜色或尺寸；通过变体及 token 解决。
- 新组件需说明用途、接口、状态、主题及使用示例；避免无实际需求的过度抽象。
- 通用组件不得直接依赖网络、配置或具体业务服务。

- 组件外观、变体及尺寸以最新确认设计为准；组件重构不得擅自改变外观或交互。
