# 本地 1909 经典韦特 78 张牌面素材目录 (`assets/cards/`)

已内置 78 张 350 × 600 的韦特牌 JPEG 扫描图。来自 [tarot-json 的固定版本](https://github.com/metabismuth/tarot-json/tree/e6414a098acc87831a8953bca7576b033b2fda54/cards)，原始扫描来源为 data.totl.net。保留原图，仅将 m、w、c、s、p 编号映射为下列插件文件名。见 [上游许可](LICENSE.txt)。

打包脚本会递归复制本目录。运行时仅读取本地素材，不联网补图。可运行 `cargo test -p plugin-tarot bundled_deck` 检查资源完整性。

## 文件名
按以下文件名放入本目录即可（`.jpg` 优先，也兼容 `.png`）：

- **大阿卡纳（22 张）**：`major_0.jpg`（愚者） ~ `major_21.jpg`（世界）
- **权杖（14 张）**：`wands_1.jpg`（王牌） ~ `wands_10.jpg`，`wands_11.jpg`（侍从）、`wands_12.jpg`（骑士）、`wands_13.jpg`（王后）、`wands_14.jpg`（国王）
- **圣杯（14 张）**：`cups_1.jpg` ~ `cups_14.jpg`
- **宝剑（14 张）**：`swords_1.jpg` ~ `swords_14.jpg`
- **星币（14 张）**：`pentacles_1.jpg` ~ `pentacles_14.jpg`
