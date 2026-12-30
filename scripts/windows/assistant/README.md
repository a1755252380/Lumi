# 轻语实机回归

在仓库根目录的 Windows 交互桌面运行，使用 Python 3、pywin32 和 psutil。测试会临时显示窗口。关闭其他占用较大的构建有助于减少启动时间波动。测试脚本仅挂起自己启动的临时宿主，不改变系统电源或显示设置。

1. 用 `cargo test --locked -p lumi --bin lumi --no-run`、`cargo test --locked -p lumi-settings --lib --no-run` 与 `cargo test --locked -p lumi-plugin-host --test dev_host --no-run` 得到三个测试程序的路径。
2. 启用两块屏幕后执行 `python -B -X utf8 scripts/windows/assistant/desktop.py <宿主测试程序> <设置测试程序>`。独立轻语与设置中心使用真实 Slint 窗口和回调。验证跨屏、模拟断屏、过期确认、并发修改、挂起恢复与消息合并。两个带 ignored 标记的入口由脚本在独立进程中调用。
3. 执行 `python -B -X utf8 scripts/windows/assistant/plugins.py <dev_host测试程序>`。可追加指定插件标识。脚本从本机已安装的六个官方插件复制程序、资源和清单到临时目录。只在信任这些安装文件时运行。摸鱼搭子用关闭采集、身份识别和归档的临时配置。测试开窗、重复激活、关闭、重开、停用、重新启用与旧票据拒绝。
4. 验证本地静界修复时，先 `cargo build --locked -p plugin-netguard`，将当前测试进程的 `LUMI_TEST_NETGUARD_EXE` 指向 Debug 程序，仅覆盖临时副本。测试后移除该环境变量。

仅检查测试进程的可见非最小化顶层窗口。窗口出现不代表前台焦点、窗口内容、业务动作或物理热拔插已验收。不要用 Python 的优化模式运行，脚本依赖断言。
