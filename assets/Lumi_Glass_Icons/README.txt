AetherBar 3D 玻璃气泡版图标包（Windows 软件 / 任务栏 / 设置中心）
===================================================================

基于定稿的「3D 玻璃气泡圆角方块 + 放大版 Wink 微笑」透明底精细抠图制作，
针对 16~48 px 小尺寸单独做了对比度与边缘清晰度微调。

目录说明：
-------------------------------------------------------------------
1. 01_windows_app_icon/   [Windows 软件主图标]
   - aetherbar.ico          : 多分辨率 32 位 RGBA 图标（内嵌 16/24/32/48/64/128/256 px）
                              用于 aetherbar.exe（Rust winres / embed-resource）、桌面快捷方式、Inno Setup 7 SetupIconFile
   - aetherbar_app_256x256.png / 512x512.png : 高清透明底 PNG

2. 02_taskbar_tray/       [任务栏 / 系统托盘]
   - aetherbar_tray.ico     : 托盘专用多分辨率 ICO（内嵌 16/20/24/32/48 px，零边距更饱满）
   - aetherbar_tray_16x16.png ~ 48x48.png : 对应尺寸透明底 PNG，方便 tray-icon / Win32 API 直接加载

3. 03_settings_center/    [设置中心 UI]
   - aetherbar_settings_24x24.png ~ 256x256.png（24/32/48/64/96/128/256 px 透明底 PNG）
     适配 Slint 设置中心侧边栏、标题栏、关于页及 100%~200% DPI 缩放

4. preview.png            : 浅色/深色背景下的多尺寸效果预览图
