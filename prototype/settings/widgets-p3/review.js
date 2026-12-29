"use strict";
const tools = $("tools"),
  inspector = $("inspect"),
  dialog = $("dialog");
let appsDark = false,
  swapped = false,
  night = false,
  floating = null,
  moving = null,
  folded = false,
  trial = null;
const baseCards = structuredClone(cards);
const isDark = (s) => (s.id === "B") !== swapped;
function themeCard(el, c, s) {
  const mode = c.tone ?? (c.dark ? 2 : 0);
  const dark =
    c.material === 1 ||
    mode === 2 ||
    (mode === 0 && [appsDark, isDark(s), night, false, true][options.source]);
  el.classList.toggle("dark", dark);
  el.classList.toggle("ink", options.ink);
  el.classList.toggle("serif", !!c.serif);
  el.classList.toggle("glow", !!c.glow);
}
function put(el, x, y) {
  el.style.left = clamp(x, stage.clientWidth - el.offsetWidth - 8) + "px";
  el.style.top = clamp(y, stage.clientHeight - el.offsetHeight - 8) + "px";
}
function rect(s) {
  const r = world.getBoundingClientRect(),
    b = stage.getBoundingClientRect();
  return {
    x: r.left - b.left + s.x * zoom,
    y: r.top - b.top + s.y * zoom,
    w: s.w * zoom,
    h: s.h * zoom,
  };
}
function dock() {
  const r = rect(screens.find((s) => s.main));
  const center = r.x + (r.w - tools.offsetWidth) / 2;
  const [x, y] = floating ?? [center, r.y + r.h + 8];
  put(tools, x, y);
}
function updateStudio() {
  const c = cards[selected],
    s = screenFor(c),
    r = rect(s);
  world
    .querySelectorAll(".screen")
    .forEach((el, i) => el.classList.toggle("night", isDark(screens[i])));
  world
    .querySelectorAll(".card")
    .forEach((el, i) => themeCard(el, cards[i], screenFor(cards[i])));
  world.style.setProperty("--opacity", 0.68 + options.glass * 0.003);
  $("source").selectedIndex = options.source;
  $("tone").selectedIndex = c.tone ?? (c.dark ? 2 : 0);
  $("tone").disabled = c.material === 1;
  $("material").selectedIndex = c.material ?? 0;
  $("ink").checked = options.ink;
  $("glass").value = options.glass;
  for (const id of ["plain", "style"]) {
    $(id).querySelector("b").textContent = c.value;
    $(id).setAttribute("aria-pressed", String((id === "style") === !!c.serif));
  }
  $("effect").textContent = c.glow ? "关闭柔光" : "柔光";
  $("reset").disabled = !!c.locked;
  $("add").disabled = $("copy").disabled;
  inspector.hidden = folded;
  dock();
  if (!folded) placeInspector(r);
}
// 优先在选中屏内找空位。缩小模拟桌面后空间不足时，允许面板移入画布留白。
function placeInspector(r) {
  const ref = stage.getBoundingClientRect(),
    w = inspector.offsetWidth,
    h = inspector.offsetHeight;
  const blocks = [tools, ...world.querySelectorAll(".card")].map((el) => {
    const b = el.getBoundingClientRect();
    return {
      x: b.left - ref.left - 6,
      y: b.top - ref.top - 6,
      right: b.right - ref.left + 6,
      bottom: b.bottom - ref.top + 6,
      weight: el === tools ? 500 : el.classList.contains("selected") ? 50 : 1,
    };
  });
  const overlap = (x, y, b) =>
    Math.max(0, Math.min(x + w, b.right) - Math.max(x, b.x)) *
    Math.max(0, Math.min(y + h, b.bottom) - Math.max(y, b.y));
  let best = Infinity,
    point;
  const anchor = cards[selected].x < 5000 ? r.x + r.w - w - 12 : r.x + 12;
  for (const u of [
    anchor,
    r.x + 12,
    r.x + r.w - w - 12,
    8,
    stage.clientWidth - w - 8,
    ...blocks.flatMap((b) => [b.x - w, b.right]),
  ]) {
    for (const v of [
      r.y + 12,
      r.y + r.h - h - 12,
      8,
      stage.clientHeight - h - 8,
      ...blocks.flatMap((b) => [b.y - h, b.bottom]),
    ]) {
      const x = clamp(u, stage.clientWidth - w - 8),
        y = clamp(v, stage.clientHeight - h - 8);
      const cost =
        blocks.reduce((n, b) => n + overlap(x, y, b) * b.weight, 0) * 100 +
        Math.abs(x - anchor) +
        Math.abs(y - r.y - 12) +
        (x < r.x || x + w > r.x + r.w ? 500 : 0);
      if (cost < best) {
        point = [x, y];
        best = cost;
      }
    }
  }
  put(inspector, ...point);
}
inspector.querySelector("details").ontoggle = updateStudio;
function edit(change) {
  commit(cards.with(selected, { ...cards[selected], ...change }));
}
for (const id of ["tone", "material"])
  $(id).onchange = () => edit({ [id]: $(id).selectedIndex });
$("tone").onclick = null;
$("source").onchange = () =>
  commit(cards, { ...options, source: $("source").selectedIndex });
$("glass").oninput = () =>
  world.style.setProperty("--opacity", 0.68 + Number($("glass").value) * 0.003);
$("glass").onchange = () =>
  commit(cards, { ...options, glass: Number($("glass").value) });
$("ink").onchange = () => commit(cards, { ...options, ink: $("ink").checked });
$("apps").onclick = () => {
  appsDark = !appsDark;
  $("apps").textContent = appsDark ? "应用深色" : "应用浅色";
  render();
};
$("day").onclick = () => {
  night = !night;
  $("day").textContent = night ? "夜晚" : "白天";
  render();
};
$("wall").onclick = () => {
  swapped = !swapped;
  render();
};
$("panel").onclick = () => {
  $("panel").textContent = stage.classList.toggle("light-panel")
    ? "面板浅色"
    : "面板深色";
};
$("style").onclick = () => edit({ serif: true });
$("plain").onclick = () => edit({ serif: false });
$("effect").onclick = () => edit({ glow: !cards[selected].glow });
$("restore").onclick = () => edit({ serif: false, glow: false });
$("fold").onclick = () => {
  folded = true;
  updateStudio();
  $("add").focus();
};
stage.addEventListener("pointerdown", (e) => {
  if (folded && e.target.closest(".card")) {
    folded = false;
    updateStudio();
  }
});
stage.addEventListener("pointermove", (e) => {
  if (!drag?.next) return;
  themeCard(drag.el, drag.next, screenFor(drag.next));
});
$("mode").onchange = () => {
  floating = null;
  dock();
};
stage.oncontextmenu = (e) => {
  if (!$("mode").selectedIndex || e.target.closest("aside,nav,.card")) return;
  e.preventDefault();
  const r = stage.getBoundingClientRect();
  floating = [e.clientX - r.left - tools.offsetWidth / 2, e.clientY - r.top];
  updateStudio();
};
const grip = $("handle");
grip.onpointerdown = (e) => {
  if ($("mode").selectedIndex) return;
  moving = [
    e.clientX - tools.offsetLeft,
    e.clientY - tools.offsetTop,
    floating,
  ];
  grip.setPointerCapture(e.pointerId);
};
grip.onpointermove = (e) => {
  if (moving) {
    floating = [e.clientX - moving[0], e.clientY - moving[1]];
    dock();
  }
};
grip.onpointerup = () => {
  moving = null;
  updateStudio();
};
grip.onpointercancel = () => {
  if (moving) {
    floating = moving[2];
    moving = null;
    dock();
  }
};
grip.ondblclick = () => {
  floating = null;
  dock();
};
function choose(title, description, actions) {
  const focus = document.activeElement;
  $("title").textContent = title;
  $("description").textContent = description;
  $("actions").replaceChildren();
  for (const [label, fn] of actions) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    b.onclick = () => {
      dialog.close();
      focus?.focus();
      fn?.();
    };
    $("actions").append(b);
  }
  dialog.showModal();
}
$("add").onclick = () =>
  choose(
    "添加组件",
    "添加独立副本，内容使用示例数据。",
    baseCards.map((c, i) => [
      c.label,
      () => {
        selected = i;
        folded = false;
        $("copy").click();
      },
    ]),
  );
function reset(scope) {
  const c = cards[selected];
  const affected = cards.map(
    (item, i) =>
      !item.locked &&
      (scope === 0
        ? i === selected
        : scope === 1
          ? item.screen === c.screen
          : true),
  );
  choose(
    "重置位置",
    ["当前组件", c.screen + " 屏", "所有屏幕"][scope] +
      " · " +
      affected.filter(Boolean).length +
      " 项。保留锁定项、尺寸、外观与屏幕归属。",
    [
      ["取消"],
      [
        "重置位置",
        () => {
          commit(
            cards.map((item, i) => {
              if (!affected[i]) return item;
              const initial = baseCards.find((t) => t.label === item.label);
              return { ...item, x: initial.x, y: initial.y };
            }),
          );
        },
      ],
    ],
  );
}
$("reset").onclick = () => reset(0);
$("arrange").onclick = () =>
  choose("桌面布局", "选择位置重置范围，或先试用当前屏的水平排列。", [
    ["当前组件", () => reset(0)],
    ["当前屏", () => reset(1)],
    ["所有屏幕", () => reset(2)],
    [
      "试用排列",
      () => {
        const screen = cards[selected].screen;
        const local = cards.filter((c) => c.screen === screen && !c.locked);
        if (!local.length) {
          info("该屏组件均已锁定");
          return;
        }
        trial = cards;
        cards = cards.map((c) =>
          local.includes(c)
            ? {
                ...c,
                x: Math.round(
                  (10000 * (local.indexOf(c) + 1)) / (local.length + 1),
                ),
                y: 5000,
              }
            : c,
        );
        render();
        choose("试用排列", "按 Esc 返回原布局。", [
          ["返回", discardTrial],
          [
            "应用",
            () => {
              const next = cards;
              discardTrial();
              commit(next);
            },
          ],
        ]);
      },
    ],
  ]);
function discardTrial() {
  if (trial) {
    cards = trial;
    trial = null;
    render();
  }
}
dialog.oncancel = discardTrial;
const restart = $("restart").onclick;
function leave() {
  if (saved === JSON.stringify(snapshot())) {
    restart();
    return;
  }
  choose("保存桌面更改？", "本次编辑包含所有屏幕。保存点只在当前页面有效。", [
    ["继续编辑"],
    ["放弃", restart],
    ["保存", () => $("save").click()],
  ]);
}
$("leave").onclick = $("restart").onclick = leave;
const keyboard = window.onkeydown;
window.onkeydown = (e) => {
  if (dialog.open) return;
  if (e.key === "Escape") {
    if (inspector.querySelector("details").open && !drag && !moving) {
      inspector.querySelector("details").open = false;
      return;
    }
    if (moving) {
      grip.onpointercancel();
      return;
    }
    if (drag) {
      cancel();
      return;
    }
    if (e.target.matches("input,select")) {
      e.target.blur();
      return;
    }
    if (!folded) {
      $("fold").click();
      return;
    }
    leave();
    return;
  }
  if (e.target.matches("input,select")) return;
  const step = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  }[e.key];
  if (step && !drag) {
    e.preventDefault();
    const [x, y] = step.map((n) => n * (e.shiftKey ? 10 : 1));
    if (e.target === grip) {
      floating = [tools.offsetLeft + x, tools.offsetTop + y];
      dock();
      return;
    }
    const c = cards[selected],
      s = screenFor(c);
    if (c.locked) {
      info("组件已锁定，请先解锁");
      return;
    }
    const [u, v] = position(c, s);
    edit({
      x: Math.round(
        ((clamp(u + x, s.width - c.w) + c.w / 2) * 10000) / s.width,
      ),
      y: Math.round(
        ((clamp(v + y, s.height - c.h) + c.h / 2) * 10000) / s.height,
      ),
    });
    return;
  }
  keyboard(e);
};
render();
