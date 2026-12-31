# Lumi（微光）开发规范

## 全局红线

- 开工先查分支、工作区和相关差异，保留已有改动。禁止提交密钥、令牌、个人数据或无关修改。
- 轻语助手 V2、BGE、助手专属交互与插件化只在 `codex/assistant-v2` 开发。其他工作在 `main` 开发，包括基础陪伴聊天和通用 SDK。分开提交，禁止将助手分支整体合回主线。
- 第一方 UI 用 Slint，共用控件归 Aether UI。业务、系统调用和 I/O 用 Rust，禁止阻塞 UI 线程。
- 未经确认不得改变设计与交互、配置格式、公共接口、扩展协议或架构，不得引入第二套 UI 框架或 Web 运行环境。禁止静默覆盖用户数据。
- 有 `.codegraph/` 时，查代码先用 `codegraph_explore` 或 `codegraph explore`。已定位文件、图谱未覆盖或查询失败时可直接读取或搜索。仅在 Rust 或核心源码改动后运行 `codegraph index`。无索引目录则跳过两步。
- Rust 改动运行相关 `cargo check` 或 `cargo test`。未经明确委托，禁止自动构建 Release、release-fast 或运行发布脚本。

## 按任务查阅

| 触发条件 | 触发时必读 |
|---|---|
| 产品精修与创作规划 | [先精修，再开放创作](README.md#先精修再开放创作) |
| 新功能、外来源码、依赖选型 | [架构与归属](docs/development/ARCHITECTURE.md) · [项目接入](docs/development/PROJECT_STRUCTURE.md) · [技术栈](docs/development/TECH_STACK.md) |
| Rust、配置或数据恢复 | [Rust 规范](docs/development/RUST_GUIDELINES.md) |
| AI 调用 | [AI 服务与上下文隔离](docs/development/AI_SERVICE.md) |
| 界面设计与 Slint 实现 | [设计系统](docs/components/DESIGN_SYSTEM.md) · [Slint](docs/development/SLINT_GUIDELINES.md) |
| 共用控件与轻量反馈 | [组件选型](docs/components/COMPONENTS.md) · [Aether UI](docs/components/AETHER_UI.md) |
| 表单或桌面面板 | [表单](docs/components/FORM_GUIDELINES.md) · [桌面面板](docs/components/DESKTOP_PANELS.md) |
| 设置中心界面与交互 | [隔离原型与用户确认](prototype/settings/README.md#设计与确认流程) |
| Windows 任务栏 | [任务栏增强原则](docs/features/TASKBAR.md) |
| 插件、SDK 或权限 | [扩展安全](docs/plugins/EXTENSIONS.md) · [插件开发指南](docs/plugins/PLUGIN_DEVELOPMENT_GUIDE.md) |
| 性能与资源 | [性能规范](docs/development/PERFORMANCE.md) |
| 文档与计划 | [文档归档](docs/README.md#文档归档) |
| 分支同步 | [分支与同步](docs/development/CONTRIBUTING.md#分支与同步) |
| 索引锁冲突 | [索引锁](docs/development/CONTRIBUTING.md#codegraph-索引锁) |
| 验证与交付 | [测试与验收](docs/development/TESTING.md) · [工作区与交付](docs/development/CONTRIBUTING.md#工作区与交付) |
| 代码交付或构建 | [构建交接](docs/development/CONTRIBUTING.md#构建及发布交接) |
| 用户可感知的功能变更或发布 | [按分支更新变更日志](docs/development/CONTRIBUTING.md#变更日志) |
