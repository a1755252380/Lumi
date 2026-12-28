# Lumi · 译影 (`plugin-snap-translate`) v0.2.0

面向 Lumi（微光）的独立 Sidecar 快捷截图提字与中英快译插件源码包。

## v0.2.0 更新内容

- **设置中心侧边栏 + 原生管理面板（`settings-sidebar` + `native-panel`）**：
  - 静态 `settings_schema` 移除了 `offline_model` 下拉框，避免用户选到未下载的模型（同时兼容自动忽略 v0.1.0 旧配置中的残留键）。
  - 在设置中心「译影 → 管理面板」由宿主 Aether UI 原生渲染离线模型管理列表（全程纯 Headless，不触发 Slint/GPU 初始化）。
  - **未下载的模型自动置灰且禁止启用**，直接提供「下载模型」按钮与实时进度/取消控制；下载并校验 SHA-256 后自动解锁启用开关与删除按钮。
- **独立快译窗同步优化**：引擎菜单中的离线模型卡片同步实现「未下载置灰禁选 + 下方下载按钮 + 进度条 + 取消下载」。
- **合并全部编译与零警告修复**：
  - 修复 `ui/overlay.slint` `parent.height` 类型错误；
  - 适配 `windows 0.58` 4 参数 `SoftwareBitmap::CreateCopyFromBuffer`；
  - 修复 `src/ipc.rs` 通用响应匹配；
  - 清理全部 `dead_code` 警告（`storage_paths.rs`、`translate/mod.rs`、`translate/offline_ct2.rs`）。

## 构建与单测

```powershell
cargo test -p plugin-snap-translate
cargo build -p plugin-snap-translate

# 开启本地 CTranslate2 (INT8) 离线推理构建
$env:RUSTFLAGS="-C target-feature=+crt-static"
cargo build -p plugin-snap-translate --features offline-ct2
```

> 提示：若本地 `crates/foundation/lumi-sdk/src/native_panel.rs` 的子结构体字段名与 `src/native_view.rs` 存在轻微差异，仅需按编译器提示对齐 `src/native_view.rs` 单文件即可。
