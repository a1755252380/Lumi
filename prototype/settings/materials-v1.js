(() => {
  const root = document.documentElement;
  const lab = document.getElementById("lab");
  const find = id => lab.querySelector("#" + id);
  const presets = [
    [72, 54, 82, 26, 38, 7],
    [90, 72, 90, 52, 16, 4],
    [53, 34, 60, 18, 68, 11],
    [100, 100, 100, 0, 0, 4],
  ];
  const fields = [
    ["窗口", "base", 100], ["侧栏", "rail", 100], ["卡片", "sheet", 100],
    ["模糊", "blur", 60], ["高光", "shine", 100], ["阴影", "shade", 25],
  ];
  // 透明度只影响底色，文字和控件保持原有对比度。各层数值为不透明度。
  const sliders = fields.map(([name, key, max]) => {
    const label = document.createElement("label");
    label.innerHTML = name + '<input type="range" max="' + max + '"><span></span>';
    find("tune").append(label);
    const input = label.querySelector("input");
    input.oninput = () => {
      const value = input.value + (key === "blur" ? "px" : "%");
      root.style.setProperty("--" + key, value);
      label.lastChild.textContent = value;
    };
    return input;
  });
  function preview(enabled) {
    root.classList.toggle("preview", enabled);
    find("compare").textContent = enabled ? "查看原版" : "返回预览";
    find("compare").setAttribute("aria-pressed", String(!enabled));
    sliders.forEach(input => input.disabled = !enabled);
  }
  function apply() {
    preview(true);
    sliders.forEach((input, i) => {
      input.value = presets[find("finish").selectedIndex][i];
      input.oninput();
    });
  }
  for (const event of ["click","input","change","keydown"]) {
    lab.addEventListener(event, e => e.stopPropagation());
  }
  find("finish").onchange = find("resetLab").onclick = apply;
  find("paper").onchange = e => root.dataset.paper = e.target.selectedIndex;
  find("compare").onclick = () => preview(!root.classList.contains("preview"));
  find("mode").onclick = () => {
    v.theme = root.classList.contains("dark") ? 1 : 2;
    theme();
  };
  apply();
})();
