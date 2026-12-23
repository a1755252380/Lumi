# 本地 1909 经典韦特 78 张牌面素材目录 (`assets/cards/`)

将 78 张塔罗牌面图片（支持 `.jpg` 或 `.png`）放入本目录即可实现**完全离线秒开**，打包时 `pack_plugins.ps1` 会自动一并打入插件包。

## 方式一：一键自动下载全部 78 张 1909 韦特公版原画
在 `plugin-tarot` 根目录执行：
```powershell
powershell -ExecutionPolicy Bypass -File scripts\download_cards.ps1
```
脚本会自动从 Wikimedia Commons / Sacred-Texts 依次下载全部 78 张经典 1909 韦特公版牌面并按规范命名保存至本目录（支持断点续传，已存在的文件自动跳过）。

## 方式二：自行放入自定义牌面
按以下文件名放入本目录即可（`.jpg` 优先，也兼容 `.png`）：

- **大阿卡纳（22 张）**：`major_0.jpg`（愚者） ~ `major_21.jpg`（世界）
- **权杖（14 张）**：`wands_1.jpg`（王牌） ~ `wands_10.jpg`，`wands_11.jpg`（侍从）、`wands_12.jpg`（骑士）、`wands_13.jpg`（王后）、`wands_14.jpg`（国王）
- **圣杯（14 张）**：`cups_1.jpg` ~ `cups_14.jpg`
- **宝剑（14 张）**：`swords_1.jpg` ~ `swords_14.jpg`
- **星币（14 张）**：`pentacles_1.jpg` ~ `pentacles_14.jpg`

## 运行时加载优先级
1. 本地素材目录：`assets/cards/<id>.jpg`（或 `.png`）
2. 运行时本地缓存：`%APPDATA%\Lumi\plugins\tarot\card-cache\<id>.jpg`
3. 联网拉取并自动缓存（遵循 Windows 系统代理）
4. 离线程序化符纹底图兜底
