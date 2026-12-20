# Lumi（微光）项目开发总规范

## 1. 项目定位

面向 Windows 的轻量、现代、可扩展原生桌面工具。优先保证正确性、安全性、原生体验、视觉一致性和可维护性。

## 2. 强制约束

- 第一方 UI 使用 Slint，业务逻辑使用 Rust，共用控件统一归入 Aether UI。
- 禁止未经批准引入第二套 UI 框架或 Web 运行环境；现有 WebView2 在迁移完成前可保留，不得擅自删除功能。
- 优先复用现有组件、服务、配置和依赖；禁止重复造轮子。
- 页面通过语义化 Design Tokens 获取颜色、字号、间距、圆角及动效，不得随意硬编码。
- 禁止在 UI 线程执行阻塞 IO；系统调用、持久化、网络请求由 Rust 处理。
- 复杂逻辑、公共接口和安全边界使用中文注释，解释原因及约束。
- 不得擅自改变用户配置格式、公共接口、扩展协议或项目架构。
- 不得提交密钥、令牌、个人数据或无关改动。
- 查找符号定义、调用方/被调用方、修改影响面或模块结构时，优先使用codegraph，禁止先大范围 grep 或递归遍历目录。仅在以下情况回退到原生搜索/读文件：`codegraph` 返回空或报错；目标是 `.slint`、`Cargo.toml`、`*.md` 等非代码索引文件；已通过 `codegraph` 定位到目标文件，需要读取具体源码行来修改

## 3. UI 设计与实现约束

- 视觉设计以用户最新确认的设计稿、设计规范及已确认的实现为准，本工程规范不指定视觉风格或参数。
- 禁止擅自修改配色、字体、圆角、布局、图标风格及交互方式；非 UI 任务默认保持外观不变。
- 新增页面优先复用 Aether UI 和现有 Design Tokens，延续已确认的设计语言。
- 设计资料缺失或冲突时，先核对现有实现；涉及新的视觉决策时征求确认，不自行套用其他设计体系。
- Slint 实现受限时说明限制、影响及替代方案，获得确认后再调整设计。
- 工程重构与视觉重构分离，未经批准不得扩大改动范围。

### 3.1 Windows 任务栏增强原则

1. **原生优先**。用户只开启外观美化时，必须保留系统布局、图标、交互、自动隐藏及多屏设置。新增布局和交互增强默认关闭，升级保留已有选择。
2. **按需增强**。外观、智能场景、布局、隐藏、交互和信息组件独立控制。预设只是一组可修改的选择，必要依赖须明确说明，禁止静默开启无关能力。
3. **最小侵入**。只修改已启用功能需要的系统属性。兼容性不足时保留原生功能，禁止为实现美化擅自替换系统任务栏。
4. **随时可逆**。支持单项关闭和一键恢复原生任务栏。关闭、退出和卸载时撤销 Lumi 的修改，保留用户在运行期间变更的系统设置。异常中断须有恢复路径。
5. **按需加载**。未启用的能力不得启动专属钩子、定时器、渲染或采集任务。关闭后释放对应资源，共享服务按实际使用情况保留。

### 3.2 设置中心先做交互原型

1. 在独立目录 `prototype/settings/` 维护 HTML、CSS、JavaScript 交互原型。首次复刻按当前正式界面逐页还原布局、控件、状态和操作，保留基线，设计调整另做版本。
2. 设置中心的视觉、布局、组件和交互调整先在原型中预览。系统、网络、账户和持久化操作只用隔离的模拟数据，禁止接触真实密钥或改变系统设置。原型不进入正式运行时。
3. 设计时核对 Aether UI、Slint 布局及 Rust 回调和状态模型，标明模拟边界。发现实现限制时说明影响和可行替代方案，征得确认后再调整。
4. 用户确认最终方案前，不得为该设计调整正式 Rust 或 Slint 实现。确认后按定版原型实现，使用相同窗口尺寸、缩放、主题及数据状态逐页对照截图和交互，验收后同步基线。

## 4. AI 开发流程

1. 阅读本文件、相关专项规范及现有源码，确认实际目录、依赖和组件接口。
2. 明确任务范围、验收条件、影响模块；重大架构变更先征得确认。
3. 优先最小可维护改动；先查找可复用组件，再决定是否新增。
4. 实现完整状态及错误处理，不以假数据或空回调冒充已完成功能。
5. 执行适用的格式化、静态检查、测试和 Windows UI 验收。
6. 汇报改动文件、验证结果、未验证事项及剩余风险，不虚构测试结果。

## 5. 专项规范索引

- [架构规范](docs/ARCHITECTURE.md)
- [技术栈](docs/TECH_STACK.md)
- [设计系统](docs/DESIGN_SYSTEM.md)
- [表单填写、保存与提交](docs/FORM_GUIDELINES.md)
- [组件库](docs/COMPONENTS.md)
- [Rust 编码](docs/RUST_GUIDELINES.md)
- [Slint 编码](docs/SLINT_GUIDELINES.md)
- [扩展安全](docs/EXTENSIONS.md)
- [性能](docs/PERFORMANCE.md)
- [测试](docs/TESTING.md)
- [任务栏改进路线图与验收](docs/TASKBAR_ROADMAP.md)
- [贡献流程](docs/CONTRIBUTING.md)

## 6. 规范维护

本规范为项目级默认约束。专项规范补充细节；冲突时先报告并确认，不自行选择破坏性方案。建议值须经实测确认。视觉参数由最新确认的设计资料决定，不能由旧版工程规范覆盖。目录示例不要求强制搬迁现有代码。

## 7. 模块化目录规范与新功能接入流程

本项目采用「四层 Cargo Workspace + 轻量宿主注册中心」架构（详见 `docs/PROJECT_STRUCTURE.md`）。当用户要求新增功能、或直接把新功能源码粘贴到目录中要求接入时，**必须遵循以下规范**：

1. **严格按职责放置源码，禁止向 `src/main.rs` 或 `src/runtime/app.rs` 堆砌业务逻辑**

   - **纯数据源 / 后台服务 / 系统动作**（如壁纸切换、天气、系统信息、外部 API）：放在 `src/providers/<功能名>/` 下；若体量较大且需要独立依赖/增量编译，可演进为 `crates/providers/aether-<功能名>/`。
   - **桌面浮窗 / UI 业务模块**（如番茄钟、快捷启动、桌面便签、新组件）：放在 `src/modules/<功能名>/` 下；若体量较大，可演进为 `crates/modules/aether-<功能名>/`。
   - **底层通用能力**（配置、事件、物理动画、窗口渲染底座）：放在 `crates/foundation/lumi-core/` 或 `crates/foundation/lumi-render/`；Win32 宿主基础设施放在 `src/host/`。
   - **独立进程或 DLL**：放在 `crates/apps/`，并在根 `Cargo.toml` 的 `[workspace].members` 中对应分组登记。

2. **新功能统一通过 `src/runtime/` 契约接入（最小侵入 4 步法）**

   - **Step 1（配置扩展，按需）**：在 `crates/foundation/lumi-core/src/config.rs` 的 `AppConfig` 中新增对应模块配置结构体（必须带 `#[serde(default, deny_unknown_fields)]` 与合理的 `Default` 实现，保证旧配置文件向后兼容）。
   - **Step 2（事件扩展，按需）**：若模块需要跨模块通信，在 `crates/foundation/lumi-core/src/event.rs` 的 `LumiEvent` 中新增事件变体，通过 `RuntimeContext::emit(...)` 发布。
   - **Step 3（实现接入 Trait）**：在 `src/providers/<name>/mod.rs` 实现 `crate::runtime::ProviderModule`，或在 `src/modules/<name>/mod.rs` 实现 `crate::runtime::FeatureModule`，并在 `src/providers/mod.rs` 或 `src/modules/mod.rs` 导出。
   - **Step 4（单点注册）**：在 `src/runtime/registry.rs` 的 `ModuleRegistry::build_default()` 中添加一行 `registry.add_provider(...)` 或 `registry.add_feature(...)`；如需托盘菜单项，在 `src/host/tray.rs` 挂接入口。

3. **新增子 Crate 时的路径规范**

   - 位于 `crates/{foundation,providers,modules,apps}/<crate-name>/` 的子 crate 互相依赖时，使用准确的相对路径（跨层使用 `../../<layer>/<crate-name>`，同层使用 `../<crate-name>`）。
   - 引用根目录 `assets/` 或 `scripts/windows/build_rc.rs` 时，按引用文件所在位置计算相对路径。

4. **每个新模块必须提供对应的设置界面**

   - 在 `crates/apps/lumi-settings/` 中为新模块增加可从设置中心访问的页面或明确命名的设置分区，并接通该模块的用户可配置项、账户关联或管理操作。
   - 模块交付前验证设置中心入口可达、设置保存后会被模块读取、重启后能恢复。托盘入口和手动编辑配置文件可以作为补充入口。

---

## 8. UI 交互规范

1. **轻量提示小弹窗（Toast / 状态浮层）必须自动消失**
   - 凡用于展示操作反馈、保存成功、校验失败或错误提示的轻量浮层小弹窗（例如设置中心右下角 `Settings.status` 状态气泡、灵动岛提示气泡等），**禁止常驻屏幕不消失**，必须通过单次定时器在短时间后自动关闭（建议 `1.6s ~ 3s`，如默认 `2.4s`）。
   - 连续触发新提示时，必须先停止并重置上一次的自动消失计时器，防止旧计时器提前清除新提示；窗口关闭或模块销毁时须停止计时器。

---

## 9. 代码更新后的校验、构建分工与 CodeGraph 图谱维护

每当对本项目进行任何代码修改或内容更新（包括新增、修改、重构或删除源码/配置）后，**必须遵循以下收尾流程**，无需等待用户再次提醒：

1. **编译校验与 Release 构建分工**

   - **禁止自动执行 `cargo build --release`**（Release 配置开启了 `lto = "fat"` 与 `codegen-units = 1`，耗时较长），除非用户明确要求代为编译 Release。
   - 修改 Rust 代码后，按需执行 `cargo check`（或相关 `cargo test`）进行快速语法与类型校验，确保代码可正常通过检查。
   - Release 版本统一由用户自行双击或运行 [build/build_release.bat](build/build_release.bat) 进行编译（该脚本会自动停止运行中的 `lumi.exe`，然后执行 `cargo build --release`）。Agent 完成代码修改后，在回复中提示用户运行该脚本即可。

2. **查询与更新 CodeGraph 代码图谱**

   - 根目录已有 `.codegraph/` 时，查找或理解代码前先使用 MCP `codegraph_explore`，也可运行 `codegraph explore`。图谱未覆盖的文件可以直接读取。

   - 根目录没有 `.codegraph/` 时，跳过 CodeGraph 查询和索引。由用户决定是否初始化。

   - 完成项目修改后，在已建索引的项目根目录执行：

     ```powershell
     codegraph index
     ```

   - 确保 `.codegraph/` 中的代码图谱与最新源码保持同步。

3. **遇锁进程自动解锁并重试**

   - 如果 `codegraph index` 因锁文件或残留写入进程失败（例如提示 `.codegraph\writer.pid` 锁冲突 / already locked / writer lock 等错误），**自动执行**项目根目录的 `unlock_codegraph.bat` 检查本仓库残留锁。遇到仍在运行的写入进程或无法确认锁状态时，保留锁并报告：

     ```powershell
     .\unlock_codegraph.bat
     ```

   - 解锁成功后，立即重新执行 `codegraph index` 验证代码图谱更新完成。

4. **功能变更记录（CHANGELOG.md）**

所有用户可感知的功能新增、修复、优化及删除，新增内容需要更加详细的记录以及功能解释，均需记录在 `Releases\CHANGELOG.md` 中。

- **无需记录**：微小的视觉/样式调整（如字体、间距、对齐微调）或无感知的内部代码整理。
- **合并规则**：按日期（`YYYY-MM-DD`）分组记录；同一天内的多次变更必须合并到同一个日期与对应分类下，避免重复出现相同日期或空分类。
- **记录模板**：

YYYY-MM-DD

✨ 新增功能

- 简明描述新增的功能点

🐛 问题修复

- 简明描述修复的具体问题

⚡ 优化改进

- 简明描述体验或性能上的优化

🗑️ 功能移除

- 简明描述下线或删除的功能（若无则省略该分类）
