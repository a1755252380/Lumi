# plugin-netguard（静界）v0.2.0

基于新版 Lumi（微光）插件规范编写的纯原生 Rust + Slint Sidecar 插件，支持**设置中心原生嵌入（`panel.embed`）**：

- **设置中心原生嵌入**：声明 `sidecar-anchor` 与 `settings-sidebar`，支持 `panel.embed` 协议（`SetParent` 无边框子窗口挂载/脱离、跟随缩放、同步 `dark_mode` 与 4 套 `accent_index` 强调色、Design Tokens 与 `MiSans` 视觉融合）。
- **兼容灵动岛唤起**：已嵌入时点击 `open_panel` 前置宿主窗口；未嵌入时以无边框独立窗口弹出（带自定义标题栏拖动与关闭按钮）。
- **开源程序一键断网**：统一在 Windows Defender 防火墙 `Lumi-NetGuard` 分组下创建出站阻止规则，按需 UAC 提权（`--fw-helper`），不误伤系统规则。
- **临时放行更新 + 灵动岛倒计时**：支持一键临时放行并在灵动岛显示进度条与「立即重锁」快捷按钮，到期自动重锁。
- **插件代查 GitHub 更新**：目标开源程序保持彻底断网，由本插件查询 GitHub Releases API 检测新版本。

## 导入与编译

```powershell
cargo test -p plugin-netguard
cargo build -p plugin-netguard
```
