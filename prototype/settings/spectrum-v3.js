"use strict";
// 主入口与专项页复用同一频谱布局，沿用模拟数据与交互，不读写正式配置。
let showSpectrumDetails = false;
spectrum = function () {
  return spectrumCanvas() +
    list(0, 1, 2, 5, 6) +
    list(17, 14, 15, 16, 21, 22) +
    card(row("外观与布局", button(showSpectrumDetails ? "收起" : "展开", "spectrumDetails"),
      "可直接在桌面频谱上调整样式、颜色和位置")) +
    (showSpectrumDetails ?
      list(4, 7, 8, 9, 10, 11, 12, 18, 19, 20, 24, 25,
        row("自定义频谱颜色", bar(input("hexDraft", "#9380ED"), button("应用", "hex")))) : "");
};
document.addEventListener("click", (event) => {
  if (!event.target.closest('[data-action="spectrumDetails"]')) return;
  event.stopPropagation();
  showSpectrumDetails = !showSpectrumDetails;
  render();
}, true);
const groupIndex = groups.findIndex(group => group[2].some(tab => tab[1] === 2));
if (!currentSettings) nav(groupIndex, groups[groupIndex][2].findIndex(tab => tab[1] === 2));
