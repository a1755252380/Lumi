# Lumi 文档目录

## 从任务开始

| 任务 | 先查 | 再核对 |
|---|---|---|
| 新功能或外来源码 | [全局约束与确认边界](../AGENTS.md) · [功能归属](development/ARCHITECTURE.md) | [宿主接入](development/PROJECT_STRUCTURE.md) 或 [插件接入](plugins/PLUGIN_DEVELOPMENT_GUIDE.md) |
| 设置中心与桌面 UI | [设计依据与原型确认](../AGENTS.md) · [设计系统](components/DESIGN_SYSTEM.md) | [组件选型](components/COMPONENTS.md) · [控件 API](components/AETHER_UI.md) · [表单](components/FORM_GUIDELINES.md) |
| 配置、权限与数据 | [写入和恢复](development/RUST_GUIDELINES.md) · [扩展安全](plugins/EXTENSIONS.md) | 相关功能的输入范围、失败处理与兼容性 |
| 验证、发布 | [按影响面选择验收](development/TESTING.md) | [性能测量](development/PERFORMANCE.md) · [交付与发布](development/CONTRIBUTING.md) |

每条规则在主责文档维护，其他入口使用相对链接。新增或移动专项文档同步本目录，在根目录运行 `pwsh -NoProfile -File scripts/check_standards.ps1`。本地计划记录决策过程和验收证据，正式规则须能独立阅读。

## 组件与设计

- [Aether UI · Slint 使用指南](components/AETHER_UI.md)
- [Aether UI 组件库规范](components/COMPONENTS.md)
- [Lumi UI 设计与交互规范](components/DESIGN_SYSTEM.md)
- [桌面级配置面板开发规范](components/DESKTOP_PANELS.md)
- [Lumi 表单交互规范](components/FORM_GUIDELINES.md)

## 功能说明与规范

- [Lumi（微光）灵动岛 L1 气泡文案 JSON 规范（v1.1）](features/BUBBLE_COPY_SPEC.md)
- [轻语助手](features/ASSISTANT.md)
- [Lumi 人格分析流程](features/PERSONA_ANALYSIS.md)
- [补充人格材料与共同记忆](features/PERSONA_ARCHIVE.md)
- [灵动岛小表情状态变化与时间线全览](features/ROBOT_EXPRESSION_TIMELINE.md)
- [Lumi（微光）灵动岛表情互动与事件线接入规范](features/TIMELINE_SPEC.md)

## 开发与工程

- [架构规范](development/ARCHITECTURE.md)
- [开发与提交规范](development/CONTRIBUTING.md)
- [性能规范](development/PERFORMANCE.md)
- [Lumi（微光）项目目录结构说明](development/PROJECT_STRUCTURE.md)
- [Rust 编码规范](development/RUST_GUIDELINES.md)
- [Slint 编码规范](development/SLINT_GUIDELINES.md)
- [技术栈规范](development/TECH_STACK.md)
- [测试与验收规范](development/TESTING.md)

## 插件与扩展

- [扩展中心与安全规范](plugins/EXTENSIONS.md)
- [Lumi（微光）插件架构](plugins/PLUGIN_ARCHITECTURE.md)
- [Lumi（微光）插件开发教程与接口规范](plugins/PLUGIN_DEVELOPMENT_GUIDE.md)

计划书按功能保存在本地 `docs/plans/`，归档规则见[项目规范](../AGENTS.md)。
