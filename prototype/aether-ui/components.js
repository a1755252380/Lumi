/**
 * Aether UI 0.1.0 交互原型组件库
 * 覆盖 crates/foundation/aether-ui/ui/index.slint 全部 18 个导出项：
 *   Theme, QuietButton, Drawer, Modal, LoadingBar, ScopedLoadingOverlay,
 *   LoadingOverlay, Toast, PageTransition, OptionItem, JellyToggle,
 *   JellySegment, SectionTabs, SidebarBrand, SidebarIndicator, SidebarItem,
 *   SettingSelectOption, SettingSelect, StringSelect, OptionSelect,
 *   SettingInput, TooltipHost, HelpTooltip, TooltipOverlay, PluginIconBox
 */

(function (global) {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";

  // 与 crates/foundation/aether-ui/ui/PluginIconBox.slint 完全一致的矢量路径
  const PLUGIN_GLYPHS = {
    layers:
      "M 12 3 L 21 8 L 12 13 L 3 8 Z M 3 13 L 12 18 L 21 13 M 3 17.5 L 12 22 L 21 17.5",
    coins:
      "M 11 5.8 A 7.2 7.2 0 1 0 11 20.2 A 7.2 7.2 0 1 0 11 5.8 Z M 13 10.8 C 12 9.8 9.2 10 9.2 11.6 C 9.2 13.1 13 12.8 13 14.8 C 13 16.4 10 16.6 9 15.6 M 11 8.4 L 11 9.5 M 11 16.3 L 11 17.4 M 19 3.5 L 19 6.5 M 17.5 5 L 20.5 5",
    message:
      "M 21 11.5 A 8.4 8.4 0 0 1 12.5 20 A 8.5 8.5 0 0 1 8.7 19.1 L 3 21 L 4.9 15.3 A 8.4 8.4 0 0 1 4 11.5 A 8.5 8.5 0 0 1 12.5 3 A 8.4 8.4 0 0 1 21 11.5 Z M 17.5 5.5 A 1.3 1.3 0 1 0 17.5 8.1 A 1.3 1.3 0 1 0 17.5 5.5 Z",
    shield:
      "M 12 22 C 12 22 20 18 20 12 L 20 5 L 12 2 L 4 5 L 4 12 C 4 18 12 22 12 22 Z M 9.5 11.5 L 14.5 11.5 L 14.5 15.5 L 9.5 15.5 Z M 10.5 11.5 L 10.5 9.8 A 1.5 1.5 0 0 1 13.5 9.8 L 13.5 11.5",
    zap: "M 13 2 L 3 14 L 12 14 L 11 22 L 21 10 L 12 10 L 13 2 Z",
    orbit:
      "M 12 8.8 A 3.2 3.2 0 1 0 12 15.2 A 3.2 3.2 0 1 0 12 8.8 Z M 3.8 16.4 C 2.2 13.4 4.8 9 9.7 6.4 C 14.6 3.8 19.6 4.4 20.2 7.6 C 21.8 10.6 19.2 15 14.3 17.6 C 9.4 20.2 4.4 19.6 3.8 16.4 Z",
    default:
      "M 4 4 L 10 4 L 10 10 L 4 10 Z M 14 4 L 20 4 L 20 10 L 14 10 Z M 14 14 L 20 14 L 20 20 L 14 20 Z M 4 14 L 10 14 L 10 20 L 4 20 Z",
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = text;
    return node;
  }

  function svgPath(d, viewBox = "0 0 24 24", className = "") {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", viewBox);
    svg.setAttribute("aria-hidden", "true");
    if (className) svg.setAttribute("class", className);
    const path = document.createElementNS(SVG_NS, "path");
    path.setAttribute("d", d);
    svg.appendChild(path);
    return svg;
  }

  function isReducedMotion() {
    return document.documentElement.dataset.reducedMotion === "true";
  }

  // 弹簧物理单元（双边弹簧：leading(k: 340, d: 21) / trailing(k: 160, d: 16)）
  class Spring {
    constructor(val = 0) {
      this.pos = val;
      this.vel = 0;
      this.target = val;
    }
    snap(val) {
      this.pos = val;
      this.vel = 0;
      this.target = val;
    }
    step(dt, k, d) {
      const force = -k * (this.pos - this.target) - d * this.vel;
      this.vel += force * dt;
      this.pos += this.vel * dt;
    }
    settled() {
      return Math.abs(this.pos - this.target) < 0.08 && Math.abs(this.vel) < 0.08;
    }
  }

  /* ========================================================================
     QuietButton
     ======================================================================== */
  function createQuietButton({
    label = "",
    labelVisible = true,
    primary = false,
    ghost = false,
    danger = false,
    iconOnly = false,
    enabled = true,
    ariaLabel = "",
    customContent = null,
    onActivate = null,
  } = {}) {
    const classes = ["ae-btn"];
    if (primary) classes.push("ae-btn--primary");
    if (ghost) classes.push("ae-btn--ghost");
    if (danger) classes.push("ae-btn--danger");
    if (iconOnly) classes.push("ae-btn--icon");

    const btn = el("button", classes.join(" "));
    btn.type = "button";
    btn.disabled = !enabled;
    if (ariaLabel || !labelVisible) {
      btn.setAttribute("aria-label", ariaLabel || label);
    }

    const content = el("span", "ae-btn-content");
    if (customContent) {
      content.appendChild(customContent);
    }
    if (labelVisible && label) {
      content.appendChild(document.createTextNode(label));
    }
    btn.appendChild(content);

    btn.addEventListener("click", () => {
      if (!btn.disabled && onActivate) onActivate();
    });

    return btn;
  }

  /* ========================================================================
     JellyToggle
     ======================================================================== */
  function createJellyToggle({
    checked = false,
    label = "",
    enabled = true,
    onChange = null,
  } = {}) {
    let state = Boolean(checked);
    let pulseTimer = null;

    const btn = el("button", "ae-toggle");
    btn.type = "button";
    btn.setAttribute("role", "switch");
    btn.setAttribute("aria-checked", String(state));
    if (label) btn.setAttribute("aria-label", label);
    btn.disabled = !enabled;

    const track = el("span", "ae-toggle-track");
    const thumb = el("span", "ae-toggle-thumb");
    track.appendChild(thumb);
    btn.appendChild(track);

    function setChecked(next, triggerCallback = false) {
      const nextBool = Boolean(next);
      if (nextBool === state) return;
      state = nextBool;
      btn.setAttribute("aria-checked", String(state));

      if (!isReducedMotion()) {
        btn.classList.add("is-pulsing");
        clearTimeout(pulseTimer);
        pulseTimer = setTimeout(() => btn.classList.remove("is-pulsing"), 95);
      }

      if (triggerCallback && onChange) onChange(state);
    }

    btn.addEventListener("click", () => {
      if (btn.disabled) return;
      setChecked(!state, true);
    });

    btn.setChecked = (v) => setChecked(v, false);
    btn.getChecked = () => state;
    return btn;
  }

  /* ========================================================================
     JellySegment · 磨砂光学键帽
     双边弹簧 leading(k: 340, d: 21) / trailing(k: 160, d: 16)
     按压缩放 pressScale = 0.96，垂直压扁下限 0.84
     ======================================================================== */
  function createJellySegment({
    options = [],
    selected = 0,
    inlineControl = false,
    onChange = null,
  } = {}) {
    const normalized = options.map((opt) =>
      typeof opt === "string"
        ? { label: opt, enabled: true }
        : { label: opt.label, enabled: opt.enabled !== false }
    );
    let currentIndex = selected;
    let rafId = null;
    let lastTime = 0;
    let movingRight = true;
    let baseWidth = 0;
    let pressScale = 1;
    const leftSpring = new Spring(0);
    const rightSpring = new Spring(0);

    const root = el(
      "div",
      inlineControl ? "ae-segment ae-segment--inline" : "ae-segment"
    );
    root.setAttribute("role", "tablist");

    const pill = el("div", "ae-segment-pill");
    root.appendChild(pill);

    const buttons = normalized.map((opt, idx) => {
      const item = el("button", "ae-segment-item", opt.label);
      item.type = "button";
      item.setAttribute("role", "tab");
      item.setAttribute("aria-selected", String(idx === currentIndex));
      item.disabled = !opt.enabled;
      if (idx === currentIndex) item.classList.add("is-selected");

      item.addEventListener("pointerdown", () => {
        if (!item.disabled && idx === currentIndex) {
          pressScale = 0.96;
          applyPill();
        }
      });
      const releasePress = () => {
        if (pressScale !== 1) {
          pressScale = 1;
          applyPill();
        }
      };
      item.addEventListener("pointerup", releasePress);
      item.addEventListener("pointerleave", releasePress);
      item.addEventListener("pointercancel", releasePress);

      item.addEventListener("click", () => {
        if (item.disabled) return;
        selectIndex(idx, true);
      });

      item.addEventListener("keydown", (e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          const dir = e.key === "ArrowLeft" ? -1 : 1;
          const next = idx + dir;
          if (
            next >= 0 &&
            next < normalized.length &&
            normalized[next].enabled
          ) {
            e.preventDefault();
            selectIndex(next, true);
            buttons[next].focus();
          }
        }
      });

      root.appendChild(item);
      return item;
    });

    function measureCell(idx) {
      const count = Math.max(1, normalized.length);
      const innerW = Math.max(0, root.clientWidth - 6);
      const cellW = innerW / count;
      return { left: 3 + idx * cellW, right: 3 + (idx + 1) * cellW, width: cellW };
    }

    function applyPill() {
      const l = leftSpring.pos;
      const r = Math.max(l + 12, rightSpring.pos);
      const w = r - l;
      const stretch = baseWidth > 0 ? Math.max(0, w - baseWidth) / baseWidth : 0;
      const scaleY = Math.max(0.84, 1 - stretch * 0.45) * pressScale;
      const scaleX = pressScale;
      pill.style.left = `${l.toFixed(2)}px`;
      pill.style.width = `${w.toFixed(2)}px`;
      pill.style.transform = `scale(${scaleX.toFixed(3)}, ${scaleY.toFixed(3)})`;
    }

    function startLoop() {
      if (rafId) return;
      lastTime = performance.now();
      function tick(now) {
        const dt = Math.min(0.032, (now - lastTime) / 1000);
        lastTime = now;
        const lk = movingRight ? 160 : 340;
        const ld = movingRight ? 16 : 21;
        const rk = movingRight ? 340 : 160;
        const rd = movingRight ? 21 : 16;

        leftSpring.step(dt, lk, ld);
        rightSpring.step(dt, rk, rd);
        applyPill();

        if (!leftSpring.settled() || !rightSpring.settled()) {
          rafId = requestAnimationFrame(tick);
        } else {
          leftSpring.snap(leftSpring.target);
          rightSpring.snap(rightSpring.target);
          applyPill();
          rafId = null;
        }
      }
      rafId = requestAnimationFrame(tick);
    }

    function snapTo(idx) {
      const m = measureCell(idx);
      baseWidth = m.width;
      leftSpring.snap(m.left);
      rightSpring.snap(m.right);
      applyPill();
    }

    function selectIndex(nextIdx, emit = false) {
      if (nextIdx < 0 || nextIdx >= normalized.length) return;
      const prev = currentIndex;
      currentIndex = nextIdx;
      buttons.forEach((b, i) => {
        const active = i === currentIndex;
        b.classList.toggle("is-selected", active);
        b.setAttribute("aria-selected", String(active));
      });
      const m = measureCell(currentIndex);
      movingRight = m.left >= leftSpring.target;
      baseWidth = m.width;
      if (isReducedMotion() || prev < 0 || prev === currentIndex) {
        snapTo(currentIndex);
      } else {
        leftSpring.target = m.left;
        rightSpring.target = m.right;
        startLoop();
      }
      if (emit && prev !== currentIndex && onChange) {
        onChange(currentIndex, normalized[currentIndex].label);
      }
    }

    const ro = new ResizeObserver(() => {
      if (currentIndex >= 0 && currentIndex < normalized.length) {
        snapTo(currentIndex);
      }
    });
    ro.observe(root);
    requestAnimationFrame(() => snapTo(currentIndex));

    root.setSelected = (idx) => selectIndex(idx, false);
    root.getSelected = () => currentIndex;
    return root;
  }

  /* ========================================================================
     SectionTabs · 方案 01 微光滴露 ("droplet") & 方案 04 彗星双轨 ("comet")
     ======================================================================== */
  function createSectionTabs({
    tabs = [],
    selected = 0,
    enabled = true,
    variant = "droplet",
    onChange = null,
  } = {}) {
    const isComet = variant === "comet";
    let currentIndex = selected;
    let rafId = null;
    let lastTime = 0;
    let movingRight = true;
    let baseWidth = 0;

    const leftSpring = new Spring(0);
    const rightSpring = new Spring(0);
    const dotSpring = new Spring(0);
    let dotProgress = 1;

    const root = el(
      "div",
      isComet ? "ae-tabs ae-tabs--comet" : "ae-tabs ae-tabs--droplet"
    );
    root.setAttribute("role", "tablist");

    let auraEl = null;
    let dropletEl = null;
    let beamEl = null;
    let trailEl = null;
    let dotEl = null;

    if (isComet) {
      root.appendChild(el("div", "ae-tabs-track"));
      trailEl = el("div", "ae-tabs-trail");
      beamEl = el("div", "ae-tabs-beam");
      dotEl = el("div", "ae-tabs-dot");
      root.append(trailEl, beamEl, dotEl);
    } else {
      auraEl = el("div", "ae-tabs-aura");
      dropletEl = el("div", "ae-tabs-droplet");
      root.append(auraEl, dropletEl);
    }

    const btns = tabs.map((label, idx) => {
      const btn = el("button", "ae-tab", label);
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", String(idx === currentIndex));
      btn.disabled = !enabled;
      if (idx === currentIndex) btn.classList.add("is-active");

      btn.addEventListener("click", () => {
        if (btn.disabled) return;
        setSelected(idx, true);
      });

      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          const next = idx + (e.key === "ArrowLeft" ? -1 : 1);
          if (next >= 0 && next < tabs.length) {
            e.preventDefault();
            setSelected(next, true);
            btns[next].focus();
          }
        }
      });

      root.appendChild(btn);
      return btn;
    });

    function measure(idx) {
      const btn = btns[idx];
      if (!btn) return null;
      const l = btn.offsetLeft;
      const w = btn.offsetWidth;
      const ratio = isComet ? 0.64 : 0.68;
      const minW = isComet ? 20 : 22;
      const bw = Math.max(minW, w * ratio);
      const cx = l + w / 2;
      return {
        left: cx - bw / 2,
        right: cx + bw / 2,
        width: bw,
        dotX: Math.max(2, l - 12),
      };
    }

    function applyVisuals() {
      const l = leftSpring.pos;
      const r = Math.max(l + 10, rightSpring.pos);
      const w = r - l;
      const stretch = baseWidth > 0 ? Math.max(0, w - baseWidth) / baseWidth : 0;

      if (!isComet) {
        const scaleY = Math.max(0.62, 1 - stretch * 0.48);
        dropletEl.style.left = `${l.toFixed(2)}px`;
        dropletEl.style.width = `${w.toFixed(2)}px`;
        dropletEl.style.transform = `scaleY(${scaleY.toFixed(3)})`;

        auraEl.style.left = `${(l - 16).toFixed(2)}px`;
        auraEl.style.width = `${(w + 32).toFixed(2)}px`;
        auraEl.style.transform = `scaleY(${(0.92 + Math.min(0.18, stretch * 0.25)).toFixed(3)})`;
      } else {
        const scaleY = Math.max(0.7, 1 - stretch * 0.35);
        beamEl.style.left = `${l.toFixed(2)}px`;
        beamEl.style.width = `${w.toFixed(2)}px`;
        beamEl.style.transform = `scaleY(${scaleY.toFixed(3)})`;

        const speed = Math.abs(leftSpring.vel + rightSpring.vel) * 0.5;
        const trailLen = Math.min(68, speed * 0.085);
        const opacity = Math.min(0.75, speed / 420);
        if (trailLen > 2) {
          const movingR = leftSpring.vel + rightSpring.vel >= 0;
          trailEl.style.opacity = opacity.toFixed(3);
          trailEl.style.width = `${trailLen.toFixed(2)}px`;
          if (movingR) {
            trailEl.style.left = `${(l - trailLen + 6).toFixed(2)}px`;
            trailEl.style.background = "linear-gradient(90deg, transparent, var(--accent-primary))";
          } else {
            trailEl.style.left = `${(r - 6).toFixed(2)}px`;
            trailEl.style.background = "linear-gradient(270deg, transparent, var(--accent-primary))";
          }
        } else {
          trailEl.style.opacity = "0";
        }

        const arcY = -12 * Math.sin(dotProgress * Math.PI);
        const landSquash = dotProgress > 0.88 && dotProgress < 1 ? 0.78 : 1;
        dotEl.style.transform = `translate3d(${dotSpring.pos.toFixed(2)}px, calc(-50% + ${arcY.toFixed(
          2
        )}px), 0) scale(${(2 - landSquash).toFixed(2)}, ${landSquash.toFixed(2)})`;
      }
    }

    function startLoop() {
      if (rafId) return;
      lastTime = performance.now();
      function tick(now) {
        const dt = Math.min(0.032, (now - lastTime) / 1000);
        lastTime = now;
        const lk = movingRight ? 160 : 340;
        const ld = movingRight ? 16 : 21;
        const rk = movingRight ? 340 : 160;
        const rd = movingRight ? 21 : 16;

        leftSpring.step(dt, lk, ld);
        rightSpring.step(dt, rk, rd);
        if (isComet) {
          dotSpring.step(dt, 280, 22);
          if (dotProgress < 1) dotProgress = Math.min(1, dotProgress + dt * 3.1);
        }
        applyVisuals();

        const settled =
          leftSpring.settled() &&
          rightSpring.settled() &&
          (!isComet || (dotSpring.settled() && dotProgress >= 1));

        if (!settled) {
          rafId = requestAnimationFrame(tick);
        } else {
          leftSpring.snap(leftSpring.target);
          rightSpring.snap(rightSpring.target);
          if (isComet) {
            dotSpring.snap(dotSpring.target);
            dotProgress = 1;
          }
          applyVisuals();
          rafId = null;
        }
      }
      rafId = requestAnimationFrame(tick);
    }

    function snapTo(idx) {
      const m = measure(idx);
      if (!m) return;
      baseWidth = m.width;
      leftSpring.snap(m.left);
      rightSpring.snap(m.right);
      if (isComet) {
        dotSpring.snap(m.dotX);
        dotProgress = 1;
      }
      applyVisuals();
    }

    function setSelected(idx, emit = false) {
      if (idx < 0 || idx >= tabs.length) return;
      const prev = currentIndex;
      currentIndex = idx;
      btns.forEach((b, i) => {
        const active = i === currentIndex;
        b.classList.toggle("is-active", active);
        b.setAttribute("aria-selected", String(active));
      });
      const m = measure(currentIndex);
      if (!m) return;
      movingRight = m.left >= leftSpring.target;
      baseWidth = m.width;
      if (isReducedMotion() || prev === currentIndex) {
        snapTo(currentIndex);
      } else {
        leftSpring.target = m.left;
        rightSpring.target = m.right;
        if (isComet) {
          dotSpring.target = m.dotX;
          dotProgress = 0;
        }
        startLoop();
      }
      if (emit && prev !== currentIndex && onChange) {
        onChange(currentIndex, tabs[currentIndex], idx > prev ? 1 : -1);
      }
    }

    const ro = new ResizeObserver(() => snapTo(currentIndex));
    ro.observe(root);
    requestAnimationFrame(() => snapTo(currentIndex));

    root.setSelected = (idx) => setSelected(idx, false);
    return root;
  }

  /* ========================================================================
     SidebarBrand / SidebarIndicator / SidebarItem
     ======================================================================== */
  function createSidebarBrand(subtitle = "Aether UI · v0.1.0") {
    const brand = el("div", "ae-sidebar-brand");
    const logo = el("div", "ae-sidebar-logo");
    const textWrap = el("div", "ae-sidebar-brand-text");
    textWrap.appendChild(el("div", "ae-sidebar-brand-name", "Lumi"));
    textWrap.appendChild(el("div", "ae-sidebar-brand-sub", subtitle));
    brand.appendChild(logo);
    brand.appendChild(textWrap);
    return brand;
  }

  function createSidebarNav({
    items = [],
    selected = 0,
    useSlidingIndicator = true,
    onSelect = null,
  } = {}) {
    let currentIndex = selected;
    const list = el("div", "ae-sidebar-list");

    let indicator = null;
    if (useSlidingIndicator) {
      indicator = el("div", "ae-sidebar-indicator");
      list.appendChild(indicator);
    }

    const nodes = items.map((item, idx) => {
      const btn = el(
        "button",
        `ae-sidebar-item${!useSlidingIndicator ? " show-active-bg" : ""}`
      );
      btn.type = "button";
      btn.disabled = item.enabled === false;
      if (idx === currentIndex) btn.classList.add("is-active");
      btn.appendChild(svgPath(item.icon));
      btn.appendChild(el("span", "ae-sidebar-item-label", item.label));

      btn.addEventListener("click", () => {
        if (btn.disabled) return;
        setSelected(idx, true);
      });

      list.appendChild(btn);
      return btn;
    });

    function syncIndicator() {
      if (!indicator) return;
      indicator.style.transform = `translateY(${currentIndex * 42}px)`;
    }

    function setSelected(idx, emit = false) {
      if (idx < 0 || idx >= items.length) return;
      const prev = currentIndex;
      currentIndex = idx;
      nodes.forEach((n, i) => n.classList.toggle("is-active", i === currentIndex));
      syncIndicator();
      if (emit && onSelect) onSelect(currentIndex, items[currentIndex]);
    }

    syncIndicator();
    list.setSelected = (idx) => setSelected(idx, false);
    return list;
  }

  /* ========================================================================
     SettingInput
     ======================================================================== */
  function createSettingInput({
    value = "",
    placeholder = "",
    label = "",
    type = "text",
    enabled = true,
    clearable = false,
    invalid = false,
    errorText = "",
    onEdit = null,
    onAccept = null,
  } = {}) {
    const container = el("div");
    const wrap = el("div", "ae-input-wrap");
    if (clearable) wrap.classList.add("is-clearable");
    if (invalid) wrap.classList.add("is-invalid");
    if (!enabled) wrap.classList.add("is-disabled");

    const input = el("input", "ae-input");
    input.type = type;
    input.value = value;
    input.placeholder = placeholder;
    input.disabled = !enabled;
    if (label) input.setAttribute("aria-label", label);
    wrap.appendChild(input);

    const clearBtn = el("button", "ae-input-clear", "×");
    clearBtn.type = "button";
    clearBtn.setAttribute("aria-label", `清空${label || "输入"}`);
    clearBtn.hidden = true;
    wrap.appendChild(clearBtn);

    const errorEl = el("div", "ae-input-error", errorText);
    errorEl.hidden = !invalid || !errorText;

    function syncClear() {
      const show = clearable && !input.disabled && input.value !== "";
      clearBtn.hidden = !show;
      wrap.classList.toggle("has-clear", show);
    }

    input.addEventListener("input", () => {
      syncClear();
      if (onEdit) onEdit(input.value);
    });

    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.isComposing && onAccept) {
        onAccept(input.value);
      }
    });

    clearBtn.addEventListener("click", () => {
      input.value = "";
      syncClear();
      input.focus();
      if (onEdit) onEdit("");
    });

    syncClear();
    container.appendChild(wrap);
    container.appendChild(errorEl);

    container.inputEl = input;
    container.setInvalid = (isInv, msg = "") => {
      wrap.classList.toggle("is-invalid", isInv);
      errorEl.textContent = msg;
      errorEl.hidden = !isInv || !msg;
    };
    container.setValue = (val) => {
      input.value = val;
      syncClear();
    };
    container.getValue = () => input.value;
    return container;
  }

  /* ========================================================================
     SettingSelect / StringSelect / OptionSelect
     ======================================================================== */
  let openSelectCloseFn = null;

  document.addEventListener("pointerdown", (e) => {
    if (openSelectCloseFn && !e.target.closest(".ae-select")) {
      openSelectCloseFn(false);
    }
  });

  function createSelect({
    items = [], // [{ label, value?, swatch?, enabled? }]
    currentIndex = -1,
    placeholder = "请选择",
    label = "",
    enabled = true,
    onSelect = null,
  } = {}) {
    let selectedIndex = currentIndex;
    let highlighted = Math.max(0, currentIndex);
    let isOpen = false;

    const root = el("div", "ae-select");
    const trigger = el("button", "ae-select-trigger");
    trigger.type = "button";
    trigger.disabled = !enabled;
    trigger.setAttribute("role", "combobox");
    trigger.setAttribute("aria-haspopup", "listbox");
    trigger.setAttribute("aria-expanded", "false");
    if (label) trigger.setAttribute("aria-label", label);

    const swatchDot = el("span", "ae-select-swatch");
    swatchDot.hidden = true;
    const valueText = el("span", "ae-select-value");
    const caret = svgPath("M 1 1 L 5 5 L 9 1", "0 0 10 6", "ae-select-caret");

    trigger.appendChild(swatchDot);
    trigger.appendChild(valueText);
    trigger.appendChild(caret);
    root.appendChild(trigger);

    const popup = el("div", "ae-select-popup");
    popup.setAttribute("role", "listbox");
    root.appendChild(popup);

    const optionNodes = items.map((item, idx) => {
      const optBtn = el("button", "ae-select-option");
      optBtn.type = "button";
      optBtn.setAttribute("role", "option");
      optBtn.disabled = item.enabled === false;

      if (item.swatch) {
        const sw = el("span", "ae-select-swatch");
        sw.style.background = item.swatch;
        optBtn.appendChild(sw);
      }

      optBtn.appendChild(el("span", "ae-select-value", item.label));
      const check = svgPath(
        "M 1.5 5.2 L 4.6 8.2 L 10.5 1.8",
        "0 0 12 10",
        "ae-select-check"
      );
      check.style.visibility = "hidden";
      optBtn.appendChild(check);

      optBtn.addEventListener("mouseenter", () => {
        if (!optBtn.disabled) setHighlighted(idx);
      });

      optBtn.addEventListener("click", () => {
        if (!optBtn.disabled) choose(idx);
      });

      popup.appendChild(optBtn);
      return { btn: optBtn, check };
    });

    function syncDisplay() {
      const item = items[selectedIndex];
      if (item) {
        valueText.textContent = item.label;
        trigger.classList.remove("is-placeholder");
        if (item.swatch) {
          swatchDot.hidden = false;
          swatchDot.style.background = item.swatch;
        } else {
          swatchDot.hidden = true;
        }
      } else {
        valueText.textContent = placeholder;
        trigger.classList.add("is-placeholder");
        swatchDot.hidden = true;
      }

      optionNodes.forEach(({ btn, check }, i) => {
        const isSel = i === selectedIndex;
        btn.classList.toggle("is-selected", isSel);
        btn.setAttribute("aria-selected", String(isSel));
        check.style.visibility = isSel ? "visible" : "hidden";
      });
    }

    function setHighlighted(idx) {
      highlighted = Math.max(0, Math.min(items.length - 1, idx));
      optionNodes.forEach(({ btn }, i) => {
        btn.classList.toggle("is-highlighted", i === highlighted);
      });
      const node = optionNodes[highlighted]?.btn;
      if (node) node.scrollIntoView({ block: "nearest" });
    }

    function openMenu() {
      if (trigger.disabled || items.length === 0) return;
      if (openSelectCloseFn && openSelectCloseFn !== closeMenu) {
        openSelectCloseFn(false);
      }
      isOpen = true;
      root.classList.add("is-open");
      trigger.setAttribute("aria-expanded", "true");
      setHighlighted(selectedIndex >= 0 ? selectedIndex : 0);
      openSelectCloseFn = closeMenu;
    }

    function closeMenu(returnFocus = true) {
      if (!isOpen) return;
      isOpen = false;
      root.classList.remove("is-open");
      trigger.setAttribute("aria-expanded", "false");
      if (openSelectCloseFn === closeMenu) openSelectCloseFn = null;
      if (returnFocus) trigger.focus();
    }

    function choose(idx) {
      const item = items[idx];
      if (!item || item.enabled === false) return;
      selectedIndex = idx;
      syncDisplay();
      closeMenu(true);
      if (onSelect) onSelect(idx, item);
    }

    trigger.addEventListener("click", () => {
      if (isOpen) closeMenu(false);
      else openMenu();
    });

    root.addEventListener("keydown", (e) => {
      if (!isOpen) {
        if (["Enter", " ", "ArrowDown", "ArrowUp"].includes(e.key)) {
          e.preventDefault();
          openMenu();
        }
        return;
      }

      if (e.key === "Escape") {
        e.preventDefault();
        closeMenu(true);
      } else if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        choose(highlighted);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setHighlighted(highlighted + 1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setHighlighted(highlighted - 1);
      } else if (e.key === "Home") {
        e.preventDefault();
        setHighlighted(0);
      } else if (e.key === "End") {
        e.preventDefault();
        setHighlighted(items.length - 1);
      }
    });

    syncDisplay();
    root.setSelected = (idx) => {
      selectedIndex = idx;
      syncDisplay();
    };
    root.getSelected = () => selectedIndex;
    return root;
  }

  /* ========================================================================
     LoadingBar
     ======================================================================== */
  function createLoadingBar({ active = true, progress = -1 } = {}) {
    const bar = el("div", "ae-loading-bar");
    const fill = el("div", "ae-loading-bar-fill");
    bar.appendChild(fill);

    function update(nextActive, nextProgress) {
      const indet = nextActive && nextProgress < 0;
      bar.classList.toggle("is-indeterminate", indet);
      if (!indet) {
        const clamped = Math.max(0, Math.min(1, nextProgress));
        fill.style.width = `${Math.round(clamped * 100)}%`;
      } else {
        fill.style.width = "";
      }
    }

    update(active, progress);
    bar.update = update;
    return bar;
  }

  /* ========================================================================
     TooltipHost & HelpTooltip & TooltipOverlay
     ======================================================================== */
  const TooltipHost = (() => {
    let currentAnchor = null;
    let currentText = "";

    function getOverlay() {
      return document.getElementById("ae-tooltip");
    }

    function position(anchorEl, text) {
      const overlay = getOverlay();
      if (!overlay) return;
      overlay.textContent = text;
      overlay.classList.add("is-open");

      const rect = anchorEl.getBoundingClientRect();
      const tipRect = overlay.getBoundingClientRect();
      const margin = 12;
      const gap = 8;

      const centerX = rect.left + rect.width / 2;
      const x = Math.max(
        margin,
        Math.min(window.innerWidth - tipRect.width - margin, centerX - tipRect.width / 2)
      );
      const aboveY = rect.top - tipRect.height - gap;
      const belowY = rect.bottom + gap;
      const y =
        aboveY >= margin
          ? aboveY
          : Math.min(window.innerHeight - tipRect.height - margin, belowY);

      overlay.style.left = `${x}px`;
      overlay.style.top = `${y}px`;
    }

    function show(anchorEl, text) {
      if (!text) return dismiss();
      currentAnchor = anchorEl;
      currentText = text;
      position(anchorEl, text);
    }

    function hide(text) {
      if (currentText === text) dismiss();
    }

    function dismiss() {
      const overlay = getOverlay();
      if (overlay) overlay.classList.remove("is-open");
      currentAnchor = null;
      currentText = "";
    }

    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", () => {
      if (currentAnchor && currentText) position(currentAnchor, currentText);
    });

    return {
      show,
      hide,
      dismiss,
      isOpenFor: (text) => currentText === text && getOverlay()?.classList.contains("is-open"),
    };
  })();

  function createHelpTooltip(text) {
    const btn = el("button", "ae-help-tip", "?");
    btn.type = "button";
    btn.setAttribute("aria-label", text);

    btn.addEventListener("mouseenter", () => TooltipHost.show(btn, text));
    btn.addEventListener("mouseleave", () => TooltipHost.hide(text));
    btn.addEventListener("focus", () => TooltipHost.show(btn, text));
    btn.addEventListener("blur", () => TooltipHost.hide(text));
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      if (TooltipHost.isOpenFor(text)) TooltipHost.dismiss();
      else TooltipHost.show(btn, text);
    });

    return btn;
  }

  /* ========================================================================
     Toast（2.4s 自动消失 + 连续触发重置计时器）
     ======================================================================== */
  const Toast = (() => {
    let timer = null;

    function show(message) {
      const node = document.getElementById("ae-toast");
      if (!node || !message) return;
      clearTimeout(timer);
      node.textContent = message;
      node.classList.add("is-visible");
      timer = setTimeout(() => clear(), 2400);
    }

    function clear() {
      const node = document.getElementById("ae-toast");
      clearTimeout(timer);
      timer = null;
      if (node) node.classList.remove("is-visible");
    }

    return { show, clear };
  })();

  /* ========================================================================
     Drawer (SettingsDrawer)
     ======================================================================== */
  const Drawer = (() => {
    let isOpen = false;
    let onDismissCb = null;
    let restoreFocusEl = null;

    function open({ heading = "", contentEl = null, onDismiss = null } = {}) {
      const root = document.getElementById("ae-drawer-root");
      if (!root) return;
      restoreFocusEl = document.activeElement;
      onDismissCb = onDismiss;
      root.innerHTML = "";

      const scrim = el("div", "ae-drawer-scrim");
      scrim.addEventListener("click", () => close());

      const panel = el("div", "ae-drawer-panel");
      panel.setAttribute("role", "dialog");
      panel.setAttribute("aria-modal", "true");
      panel.setAttribute("aria-label", heading);

      const header = el("div", "ae-drawer-header");
      header.appendChild(el("div", "ae-drawer-title", heading));
      const closeBtn = createQuietButton({
        label: "×",
        ghost: true,
        iconOnly: true,
        ariaLabel: "关闭抽屉",
        onActivate: () => close(),
      });
      header.appendChild(closeBtn);

      const body = el("div", "ae-drawer-body");
      if (contentEl) body.appendChild(contentEl);

      panel.appendChild(header);
      panel.appendChild(body);
      root.appendChild(scrim);
      root.appendChild(panel);

      isOpen = true;
      root.setAttribute("aria-hidden", "false");
      requestAnimationFrame(() => {
        root.classList.add("is-open");
        closeBtn.focus();
      });
    }

    function close() {
      if (!isOpen) return;
      const root = document.getElementById("ae-drawer-root");
      isOpen = false;
      if (root) {
        root.classList.remove("is-open");
        root.setAttribute("aria-hidden", "true");
      }
      if (onDismissCb) {
        const cb = onDismissCb;
        onDismissCb = null;
        cb();
      }
      if (restoreFocusEl && typeof restoreFocusEl.focus === "function") {
        restoreFocusEl.focus();
      }
      restoreFocusEl = null;
    }

    return { open, close, isOpen: () => isOpen };
  })();

  /* ========================================================================
     Modal
     ======================================================================== */
  const Modal = (() => {
    let isOpen = false;
    let onDismissCb = null;
    let restoreFocusEl = null;
    let confirmBtnRef = null;

    function open({
      heading = "",
      message = "",
      confirmLabel = "确认",
      cancelLabel = "取消",
      secondaryLabel = "",
      secondaryDanger = false,
      danger = false,
      confirmEnabled = true,
      dialogWidth = null,
      contentEl = null,
      onPresented = null,
      onConfirm = null,
      onSecondary = null,
      onDismiss = null,
    } = {}) {
      const root = document.getElementById("ae-modal-root");
      if (!root) return;
      restoreFocusEl = document.activeElement;
      onDismissCb = onDismiss;
      root.innerHTML = "";

      // 遮罩点击不确认，也不误关闭（与 feedback.slint 一致，仅拦截指针）
      const scrim = el("div", "ae-modal-scrim");
      const dialog = el("div", "ae-modal-dialog");
      dialog.setAttribute("role", "dialog");
      dialog.setAttribute("aria-modal", "true");
      dialog.setAttribute("aria-label", heading);
      if (dialogWidth) {
        dialog.style.setProperty("--modal-width", `${dialogWidth}px`);
      }

      dialog.appendChild(el("h3", "ae-modal-heading", heading));
      if (message) dialog.appendChild(el("p", "ae-modal-message", message));
      if (contentEl) {
        const slot = el("div", "ae-modal-slot");
        slot.appendChild(contentEl);
        dialog.appendChild(slot);
      }

      const footer = el("div", "ae-modal-footer");
      const cancelBtn = createQuietButton({
        label: cancelLabel,
        onActivate: () => close(true),
      });
      footer.appendChild(cancelBtn);

      if (secondaryLabel) {
        footer.appendChild(
          createQuietButton({
            label: secondaryLabel,
            danger: secondaryDanger,
            onActivate: () => {
              if (onSecondary) onSecondary();
            },
          })
        );
      }

      confirmBtnRef = createQuietButton({
        label: confirmLabel,
        primary: !danger,
        danger,
        enabled: confirmEnabled,
        onActivate: () => {
          if (onConfirm) onConfirm();
        },
      });
      footer.appendChild(confirmBtnRef);
      dialog.appendChild(footer);

      root.appendChild(scrim);
      root.appendChild(dialog);

      isOpen = true;
      root.setAttribute("aria-hidden", "false");
      requestAnimationFrame(() => {
        root.classList.add("is-open");
        cancelBtn.focus();
        if (onPresented) onPresented();
      });
    }

    function setConfirmEnabled(enabled) {
      if (confirmBtnRef) confirmBtnRef.disabled = !enabled;
    }

    function close(triggerDismiss = false) {
      if (!isOpen) return;
      const root = document.getElementById("ae-modal-root");
      isOpen = false;
      confirmBtnRef = null;
      if (root) {
        root.classList.remove("is-open");
        root.setAttribute("aria-hidden", "true");
      }
      if (triggerDismiss && onDismissCb) {
        const cb = onDismissCb;
        onDismissCb = null;
        cb();
      } else {
        onDismissCb = null;
      }
      if (restoreFocusEl && typeof restoreFocusEl.focus === "function") {
        restoreFocusEl.focus();
      }
      restoreFocusEl = null;
    }

    return { open, close, setConfirmEnabled, isOpen: () => isOpen };
  })();

  /* ========================================================================
     LoadingOverlay（全窗加载遮罩）
     ======================================================================== */
  const LoadingOverlay = (() => {
    let isBusy = false;
    let msgNode = null;
    let barNode = null;
    let baseMessage = "";

    function show({
      message = "加载中…",
      progress = -1,
      cancellable = false,
      onCancel = null,
      extraButtons = [],
    } = {}) {
      const root = document.getElementById("ae-loading-root");
      if (!root) return;
      baseMessage = message;
      root.innerHTML = "";

      const card = el("div", "ae-loading-card");
      card.setAttribute("role", "alertdialog");
      card.setAttribute("aria-busy", "true");

      const spinner = el("div", "ae-global-loader");
      spinner.setAttribute("aria-hidden", "true");
      msgNode = el("div");
      msgNode.style.textAlign = "center";
      barNode = createLoadingBar({ active: true, progress });
      barNode.hidden = progress < 0;
      card.appendChild(spinner);
      card.appendChild(msgNode);
      card.appendChild(barNode);

      if (cancellable || extraButtons.length > 0) {
        const actions = el("div", "ae-loading-actions");
        if (cancellable) {
          actions.appendChild(
            createQuietButton({
              label: "取消",
              onActivate: () => {
                hide();
                if (onCancel) onCancel();
              },
            })
          );
        }
        extraButtons.forEach((b) => actions.appendChild(b));
        card.appendChild(actions);
      }

      root.appendChild(card);
      update(progress, message);
      isBusy = true;
      root.setAttribute("aria-hidden", "false");
      requestAnimationFrame(() => root.classList.add("is-busy"));
    }

    function update(progress, message) {
      if (message !== undefined) baseMessage = message;
      if (msgNode) {
        const pct =
          progress < 0 ? "" : `  ${Math.round(Math.min(1, Math.max(0, progress)) * 100)}%`;
        msgNode.textContent = `${baseMessage}${pct}`;
      }
      if (barNode) {
        barNode.hidden = progress < 0;
        barNode.update(true, progress);
      }
    }

    function hide() {
      const root = document.getElementById("ae-loading-root");
      isBusy = false;
      if (root) {
        root.classList.remove("is-busy");
        root.setAttribute("aria-hidden", "true");
      }
    }

    return { show, update, hide, isBusy: () => isBusy };
  })();

  /* ========================================================================
     PluginIconBox
     ======================================================================== */
  function createPluginIconBox({
    iconKey = "default",
    accent = "#8B7CF6",
    boxSize = 40,
    customImageSrc = "",
  } = {}) {
    const box = el("div", "ae-plugin-icon");
    box.style.setProperty("--icon-accent", accent);
    box.style.setProperty("--box-size", `${boxSize}px`);

    if (customImageSrc) {
      const img = el("img");
      img.src = customImageSrc;
      img.alt = iconKey;
      box.appendChild(img);
    } else {
      const d = PLUGIN_GLYPHS[iconKey] || PLUGIN_GLYPHS.default;
      box.appendChild(svgPath(d));
    }

    return box;
  }

  // 全局 Esc 层级分发：始终只关闭最上层浮层（Modal > Drawer > Select > Tooltip）
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    if (Modal.isOpen()) {
      e.preventDefault();
      Modal.close(true);
    } else if (Drawer.isOpen()) {
      e.preventDefault();
      Drawer.close();
    } else if (openSelectCloseFn) {
      e.preventDefault();
      openSelectCloseFn(true);
    } else {
      TooltipHost.dismiss();
    }
  });

  // 使用原生 disclosure 语义，收起时保留子控件状态并自动移出键盘焦点序列。
  function createCollapse({ title, summary = "", content, expanded = false, onChange }) {
    const panel = el("details", "ae-collapse");
    const header = el("summary", "ae-collapse-header");
    const hint = el("span", "ae-collapse-summary", summary);
    const arrow = svgPath("M9 6l6 6-6 6", "0 0 24 24", "ae-collapse-arrow");
    header.append(el("span", "ae-collapse-title", title), hint, arrow);
    const body = el("div", "ae-collapse-body");
    body.append(content);
    panel.append(header, body);
    panel.open = expanded;
    panel.setSummary = value => { hint.textContent = value; };
    if (onChange) panel.addEventListener("toggle", () => onChange(panel.open));
    return panel;
  }

  global.AetherUI = {
    createCollapse,
    el,
    svgPath,
    PLUGIN_GLYPHS,
    createQuietButton,
    createJellyToggle,
    createJellySegment,
    createSectionTabs,
    createSidebarBrand,
    createSidebarNav,
    createSettingInput,
    createSelect,
    createLoadingBar,
    createHelpTooltip,
    createPluginIconBox,
    TooltipHost,
    Toast,
    Drawer,
    Modal,
    LoadingOverlay,
  };
})(window);
