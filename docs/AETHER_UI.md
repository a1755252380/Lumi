# Aether UI 0.1.0 · Slint 使用指南

运行 `cargo run -p aether-gallery`，或打开调试目录的 `aether-gallery.exe`。在设置中心和插件面板间切换，试用深浅色、四种强调色、原版果冻控件和三组交互。展示使用内存状态和五秒演示任务，不读写真实设置。

[完整示例](../crates/apps/aether-gallery/ui/main.slint) · [组件入口](../crates/foundation/aether-ui/ui/index.slint) · [构建脚本](../crates/apps/aether-gallery/build.rs)

## 引入

适用于 Slint 主窗口、仓库内 Sidecar 和外部 Slint 工程。无界面插件继续只用 SDK。设置中心原有 Theme、QuietButton、SettingsDrawer 导入路径通过转导保留。正式设置中心与三个 Slint 插件已接入共享控件。示例中的方案名称是窗口内演示数据，不写入配置。

## 正式设置中心

- 「通用与外观 → 外观方案 → 编辑方案」使用内容型 Modal，一次提交主题模式和强调色。原主题卡片及强调色快捷入口保留。取消或 Esc 丢弃草稿。现有 settings_theme、settings_accent 字段继续由原配置服务保存。旧 settings_animations 仍可读取，界面不再提供单独的动效开关，继续尊重 Windows 动效偏好。
- [主窗口](../crates/apps/lumi-settings/ui/main.slint) 负责原版侧栏、果冻分页、业务页面和抽屉挂载。[SettingsFeedback](../crates/apps/lumi-settings/ui/feedback.slint) 负责全窗确认、外观表单、扩展操作进度和嵌入面板反馈。日志、更新窗口和业务表单继续使用专用内容。
- 扩展管理操作持续超过 180ms 时显示全窗 Loading。安装路径使用已有进度，其他操作显示不定进度。列表轮询和打开面板不遮挡窗口。扩展文本字段和插件源输入框支持一键清空，密钥输入不额外显示清空按钮。
- 序曲的手动移出队列使用确认框。静界使用共享输入框和忙碌遮罩。光影随行使用 StringSelect 选择目标屏幕。宿主与插件仅通过 [可选面板浮层消息](PLUGIN_DEVELOPMENT_GUIDE.md#面板浮层协议) 同步跨窗口状态，不共享 Slint 对象。

在仓库内从 crates/apps 或 crates/plugins 下的项目添加构建依赖。以下版本在 Slint 1.19.1 验证。

```toml
[dependencies]
slint = "1.19.1"

[build-dependencies]
slint-build = "1.19.1"
aether-ui = { version = "=0.1.0", path = "../../foundation/aether-ui" }
```

外部项目可将整个 crates/foundation/aether-ui 复制到项目的 vendor/aether-ui，改用 `path = "vendor/aether-ui"`。也可以运行 `cargo package -p aether-ui`，解包 target/package/aether-ui-0.1.0.crate 后将 path 指向解包出的 Cargo.toml 所在目录。尚未发布到公共注册表。升级时同时更新版本约束和源码。组件随消费方编译，运行时无需加载宿主 DLL。

在 build.rs 注册库。已有编译配置时保留原来的字体、路径和其他库映射。多入口项目为每个使用该库的入口注册。

```rust
fn main() -> Result<(), slint_build::CompileError> {
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/main.slint", config)
}
```

## 面板根层示例

主程序和插件的 Drawer、LoadingOverlay、Modal 统一挂在窗口根层，位于顶部、Tab 栏和页面布局之后，遮罩宽高绑定整个窗口。抽屉本体仍从右侧滑入；全局 Modal 弹窗的最大宽度与最大高度上限为设置中心整体窗口尺寸的 90%。不要放进滚动列表或单张卡片。遮罩拦截指针，调用方还要禁用下层键盘操作并在关闭后恢复焦点。

```slint
import { Theme, QuietButton, Modal, LoadingOverlay, Toast } from "@aether-ui";

export component Panel inherits Window {
    in-out property <bool> asking;
    in property <bool> busy;
    in property <float> progress: -1;
    callback save();
    background: Theme.bg-canvas;
    action := QuietButton {
        label: "保存";
        enabled: !root.busy && !root.asking;
        activated => { root.asking = true; }
    }
    LoadingOverlay {
        busy: root.busy;
        message: "正在保存…";
        progress: root.progress;
    }
    Modal {
        opened: root.asking;
        heading: "保存修改？";
        message: "保存后立即生效。";
        dismissed => { root.asking = false; action.focus(); }
        confirmed => { root.asking = false; root.save(); }
    }
    notice := Toast {
        x: parent.width - self.width - Theme.shell-inset;
        y: parent.height - self.height - Theme.shell-inset;
    }
    public function report(message: string) { notice.show(message); action.focus(); }
}
```

Rust 侧在 on_save 中立即置 busy，后台完成 IO 后通过弱引用回到事件循环，核对任务和页面仍有效，清除 busy，再调用 invoke_report。失败时保留输入并显示错误。按钮、弹窗、遮罩自身不执行 IO。

## 组件约定

| 导出 | 属性和事件 | 使用要点 |
| --- | --- | --- |
| Theme | dark-mode、accent-index、anim-duration | 强调色索引 0 至 3。沿用 standard-motion 和原版果冻曲线，预览不提供动效开关。每个窗口初始化自己的主题 |
| QuietButton | label、primary、ghost、danger、enabled、activated | 按压回弹，支持空格及回车 |
| SidebarBrand | subtitle | 原版 Lumi 品牌区，副标题由调用方传入 |
| SidebarIndicator | selected | 侧栏选择背景，放在条目下方，按索引滑动 |
| SidebarItem | label、icon、active、enabled、activated | icon 使用 SVG 路径，条目与指示器按 42px 步长排列。左侧切换模块，右侧 JellySegment 切换当前模块的分页 |
| SectionTabs | tabs、selected、enabled、changed(index) | 可选的下划线页签，设置中心默认使用 JellySegment，遮罩打开时禁用 |
| JellyToggle | checked、label、enabled、changed(bool) | 原版果冻开关，回调更新绑定值 |
| JellySegment | options、selected、changed(index) | options 为 OptionItem 数组，每项包含 label、enabled、selected，用于右侧分页及抽屉内的主题选择 |
| PageTransition | active | 保持挂载，切入淡显和位移。不可见页停止任务和动画 |
| Drawer | opened、heading、dismissed、子内容 | 右侧滑入，打开时调用 focus()，Esc 或点击遮罩关闭 |
| Modal | opened、heading、message、danger、confirm-label、cancel-label、confirmed、dismissed | 默认聚焦取消，Esc 取消，遮罩点击不确认。可插入额外内容，保持挂载以播放退场 |
| LoadingOverlay | busy、message、progress、cancellable、cancelled | 负数为未知进度，0 到 1 为确定进度。仅可取消任务开放取消。可插入额外动作按钮 |
| Toast | show(string)、clear() | 2.4 秒自动关闭，重复触发重置。隐藏复用窗口或离开页面时 clear()，销毁时定时器随组件释放 |

## 验收与业务接入边界

- 从左侧选择设置中心或插件面板，进入右侧「交互预览」分页，分别打开抽屉、弹窗和模拟加载，整个窗口客户区均被覆盖，侧栏、顶部和 Tab 栏不可操作。加载中的切页按钮用于演示离开。
- 模拟读取时切页立即取消。模拟修改时切页暂停演示并确认，取消则继续，放弃则离开。真实任务需要区分可取消阶段和已提交阶段，不能把隐藏界面当作撤销成功。
- 连续点击成功和失败，第二条提示应完整保留 2.4 秒。切换主题观察果冻开关和抽屉内的分段选择器，切换页签观察滑块回弹。选择「外观设置」后切换侧栏再返回，原分页应保留。
- 正式嵌入面板通过 panel.overlay 请求宿主展示整窗反馈。宿主沿用 panel-covered 脱离机制。演示任务的暂停和取消只适用于展示程序，已提交的真实写操作不因关闭遮罩而撤销。
## 内容弹窗与表单

在「设置中心」或「插件面板」的「交互预览」中点击「编辑方案」。两个入口共享本次窗口的预览主题。名称和色彩先写入草稿，取消后重开会重新读取已应用值。保存时去掉名称两侧空白，空名称不能提交，成功后仅更新当前预览。真实配置仍由调用方负责保存。

- `Modal` 的主体插槽支持布局和控件。用 `dialog-width` 指定期望宽度，`presented` 将焦点移入首个输入框，`confirm-enabled` 绑定校验结果。长表单请在插槽内提供限高的 ScrollView。回车和确认按钮共用保存函数，函数内再次检查有效性。
- `SettingInput` 的 `text` 双向绑定草稿，`input-label` 为无障碍标签。按需开启 `clearable`，清空时触发 `edited("")` 并恢复焦点。`invalid` 控制错误描边，提示文案由表单提供。`accepted` 响应回车。
- `StringSelect` 绑定 `model` 与 `current-index`，通过 `selected(index, value)` 更新草稿。可选 `swatches` 按索引提供颜色，缺失的项目只显示文字。展开后方向键移动，Home / End 跳至首尾，回车选择，Esc 收起。整数值和带禁用状态的选项可分别使用 SettingSelect 和 OptionSelect。
- 原设置中心的输入与选择控件导入路径继续可用。新项目从 `@aether-ui` 导入。下列片段放在窗口中，完整草稿初始化、回调和 Rust 校验见[示例窗口](../crates/apps/aether-gallery/ui/main.slint)和[入口](../crates/apps/aether-gallery/src/main.rs)。

```slint
// 在文件顶部导入
import { Theme, Modal, SettingInput, StringSelect } from "@aether-ui";

// 窗口内
Modal {
    opened: root.editing;
    heading: "编辑外观方案";
    confirm-label: "保存";
    confirm-enabled: !root.invalid;
    presented => { field.focus(); }
    dismissed => { root.editing = false; }
    confirmed => { root.save-scheme(); }
    field := SettingInput {
        text <=> root.draft;
        input-label: "方案名称";
        placeholder-text: "输入方案名称";
        clearable: true;
        invalid: root.invalid;
        accepted => { root.save-scheme(); }
    }
    StringSelect {
        label: "强调色";
        model: root.accents;
        swatches: Theme.accent-palette;
        current-index: root.draft-accent;
        selected(index, value) => { root.draft-accent = index; }
    }
}
```
