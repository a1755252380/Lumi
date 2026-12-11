# 架构规范

## 职责分层
| 层 | 职责 |
|---|---|
| Presentation | Slint 页面、Aether UI、局部视觉状态 |
| Application | Rust 事件处理、ViewModel、任务调度 |
| Domain | 核心业务规则、模块及扩展生命周期 |
| Infrastructure | Win32、IPC、网络、文件、配置 |

- UI 通过回调提交意图，Rust 更新状态并反馈 UI；禁止 UI 直接操作文件或网络。
- 配置以 Rust 管理的持久化状态为唯一事实来源；预览状态与已保存状态分离。
- 跨进程通信应明确消息版本、超时、错误及权限边界。
- 后台任务支持取消，窗口关闭后释放不再使用的资源。
- 小模块不强制引入复杂分层；禁止循环依赖。

## 建议目录（以现有源码为准）
```text
src/          # Rust 业务与平台集成
ui/
  design-system/  # tokens、theme
  components/     # 通用控件
  layouts/        # 页面布局
  pages/          # 业务页面
assets/           # 图标与图片
```
