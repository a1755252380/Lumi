# 技术栈规范

| 类别 | 选型 |
|---|---|
| 核心 | Rust、Cargo |
| UI | Slint、slint-build、Standard Widgets |
| 共用组件 | Aether UI（项目内部组件库） |
| Windows | windows-rs / 现有 Win32 封装 |
| 图标 | 复用现有图标资源，具体风格以确认设计为准 |
| 渲染 | Slint 支持的渲染后端，按实测确定 |
| 配置、网络、日志 | 优先现有实现；Serde、Tokio、Reqwest、Tracing 为候选 |

- 保留 Cargo.lock，新增依赖评估许可证、维护状态、漏洞、体积及必要性。
- 不为统一表面技术栈而重写稳定模块。
- 若确认设计需要 Mica/Acrylic，仅在窗口与渲染后端兼容时启用，并提供纯色回退。
- 第一方扩展中心逐步原生化。迁移完成前保留已批准的隔离 WebView2，不得擅自删除现有功能。
