# 主题中心 V4 设计评审

用 Edge 打开 [离线原型](index.html)。本轮只评审八套官方主题的构图和选择流程。初始桌面为奶油森系，候选为液态极简白。示例时间、媒体、待办和设备数值均为虚构，刷新重置所有选择。

## 设计依据

- [Windows 主题](https://support.microsoft.com/en-us/windows/experience/personalization/personalize-your-windows-experience-with-themes)将整套主题与单项调整放在一起。Lumi 将应用范围放在提交按钮旁边，默认勾选六项外观，组件布局与桌面图标显隐需另选。
- [Raycast Theme Studio](https://manual.raycast.com/themes)允许在应用前看到改动。Lumi 分开呈现推荐构图和按范围合成的结果，图钉可固定同一张背景作对照。
- [macOS 组件](https://support.apple.com/guide/mac-help/add-and-customize-widgets-mchl52be5da5/mac)支持在桌面上放置、调整组件。这里用拖动、方向键和放弃调整试排，位置按主题临时保留。
- 原生依据为 [ThemeBundle](../../../crates/foundation/lumi-core/src/theme_bundle.rs) 的官方方案与 ThemeApplyScope、[应用控制器](../../../crates/apps/lumi-settings/src/material_controller.rs) 和 [桌面编辑器](../../../crates/apps/lumi-settings/src/widget_editor.rs)。保持现有主题名称和组件组合，示意位置按 16∶9 重新排布。

| 方案 | 视觉与布局 | 评审重点 |
| --- | --- | --- |
| 液态极简白 | 中上时钟、右上天气、左下唱片，浅玻璃 Dock | 玻璃边缘在雪峰和湖水上是否清晰 |
| 黑曜暗夜 | 翻页钟与黑胶、硬件曲线构成三角，双层暗釉 | 深色表面层次与萤火亮度 |
| 赛博霓虹 | 青紫棱镜边缘、数字时钟、歌词与硬件曲线 | 细雨和背光是否影响文字 |
| 奶油森系 | 天气、时钟与倒数日沿顶部排布，云母底板 | 下方工作空间与樱花密度 |
| macOS Studio | 左上两张等宽卡片，顶部刘海和底部玻璃 Dock | 工作窗口与桌面信息的分区 |
| 暖纸书房 | 左侧衬线钟，右侧日历、待办纵向排列 | 暖纸纹理、日期和待办层级 |
| 精密工坊 | 左侧表盘，右侧硬件与电量，金属拉丝底板 | 曲线、电量与刻度的可读性 |
| 极境无界 | 居中时钟和歌词，去除卡片、Dock 底板 | 明暗背景对比度与文字安全区 |

## 操作边界

- 推荐桌面展示完整样张。应用预览使用模拟当前壁纸，按勾选结果合成。窗口明暗按钮只切换评审界面，设置中心配色在范围和摘要里展示。固定壁纸只影响对照，应用不会设置系统壁纸。
- 调整布局从当前预览进入。完成调整会勾选布局，确认应用后才改变模拟桌面。恢复推荐位置会清除该主题的位置草稿。撤销只退回上次模拟应用前的状态。
- 这里未模拟用户自定义主题、导入导出、多屏、系统权限或真实文件保存。未改变 [主原型](../index.html) 或正式 Rust / Slint。原生接入前需确认主题构图、选项与样式，复用 Aether UI、原生桌面编辑器和渲染器。CSS 玻璃、阴影、纹理、动效和像素时钟均为视觉提案。原生折射、混合 DPI、壁纸反差、可读性和资源占用需实机复核。
- 八张示意壁纸由本目录 art.cjs 绘制。页面离线加载 WebP，图标复用 LumiIcons。主题切换不会读取系统壁纸或媒体。

## 验证

在工程根目录使用可解析 playwright-core 的 Node 和 Edge 运行以下命令。

```text
node prototype/settings/theme-center-v4/check.cjs --shots
node prototype/settings/tests/check.cjs
```

第一条检查五种尺寸下的 64 种组合、预览、选择范围、调整、提交、撤销和断网加载。可去掉 --shots 跳过输出本地评审图。第二条检查主原型与源码基线。
