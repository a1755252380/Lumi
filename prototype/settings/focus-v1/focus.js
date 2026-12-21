"use strict";

// 独立实验只接管任务栏的恢复与移除。沿用基线的字段、默认值和内存渲染。
(() => {
  const find = (action) => document.querySelector('[data-action="' + action + '"]');
  const stack = [];
  const enabled = (node) => node?.isConnected && !node.disabled && node.getClientRects().length;

  function returnTo(node) {
    if (!enabled(node)) return;
    node.classList.add("returned");
    node.addEventListener("blur", () => node.classList.remove("returned"), { once: true });
    node.focus({ preventScroll: true });
    node.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function present(trigger, title, message, actions, content) {
    const layer = document.createElement("dialog");
    const id = "focus-" + stack.length;
    layer.className = "focus-test" + (stack.length ? " nested" : "");
    layer.setAttribute("aria-labelledby", id);
    layer.setAttribute("aria-describedby", id + "-message");
    const heading = document.createElement("h3");
    heading.id = id;
    heading.textContent = title;
    const text = document.createElement("p");
    text.id = id + "-message";
    text.textContent = message;
    const row = document.createElement("div");
    row.className = "actions";
    layer.append(heading, text);
    if (content) layer.append(content);
    layer.append(row);

    function finish(commit) {
      if (stack.at(-1) !== layer) return;
      stack.pop();
      layer.close();
      layer.remove();
      // 提交可能重绘整个页面。取消时优先使用原节点，提交后按动作重新定位。
      const replacement = commit?.();
      returnTo(replacement || (enabled(trigger) ? trigger : find(trigger.dataset.action))
        || document.querySelector(".tabs .tab.on"));
    }

    for (const { label, style, inspect, commit } of actions) {
      const btn = document.createElement("button");
      btn.className = style || "";
      btn.textContent = label;
      btn.onclick = () => inspect ? inspect(btn) : finish(commit);
      row.append(btn);
    }
    row.firstElementChild.autofocus = true;
    // 点击遮罩或弹窗留白时保留原焦点，避免下一次 Tab 从浏览器地址栏开始。
    layer.onmousedown = (event) => {
      if (!event.target.closest("button")) event.preventDefault();
    };
    layer.oncancel = (event) => {
      event.preventDefault();
      finish();
    };
    layer.onkeydown = (event) => {
      if (stack.at(-1) !== layer || event.isComposing) return;
      if (event.key !== "Tab") return;
      event.preventDefault();
      const buttons = [...layer.querySelectorAll("button, [tabindex='0']")].filter(enabled);
      const index = buttons.indexOf(document.activeElement);
      buttons[(index + (event.shiftKey ? -1 : 1) + buttons.length) % buttons.length].focus();
    };
    document.body.append(layer);
    stack.push(layer);
    layer.showModal();
    row.firstElementChild.focus();
  }

  function inspectRules(trigger) {
    const list = document.createElement("ul");
    if (v.rules.length > 8) list.tabIndex = 0;
    for (const [name] of v.rules) {
      const item = document.createElement("li");
      item.textContent = name;
      list.append(item);
    }
    present(trigger, "受影响的规则", "恢复后将清除以下模拟规则。", [{ label: "返回" }], list);
  }

  function open(trigger) {
    const action = trigger.dataset.action;
    const cancel = { label: "取消" };
    if (action.startsWith("removeRule:")) {
      const index = Number(action.split(":")[1]);
      present(trigger, "移除这条规则？", v.rules[index][0] + " 将改为跟随任务栏设置。", [
        cancel, { label: "移除", style: "danger", commit() {
          v.rules.splice(index, 1);
          render();
          toast("已移除模拟规则");
          return find("removeRule:" + index) || find("removeRule:" + (index - 1)) || find("addRule");
        } },
      ]);
      return;
    }
    const all = action === "reset";
    const choices = [cancel];
    if (all && v.rules.length) choices.push({ label: "查看规则", style: "details", inspect: inspectRules });
    choices.push({ label: "恢复默认", style: "danger", commit() {
      reset(action);
      return find(action);
    } });
    present(trigger, all ? "恢复任务栏设置" : "恢复当前分区",
      all ? "恢复任务栏的全部分区并清除自定义应用规则。仅影响本次预览。"
        : v.task ? "仅恢复当前分区的设置，保留其他分区。"
        : "恢复外观设置并清除自定义应用规则，保留其他分区。", choices);
  }

  // 长按回车不能在关闭后重新打开，长按 Esc 也只能退出一层。
  document.addEventListener("keydown", (event) => {
    if (event.repeat && !event.isComposing && (stack.length || event.target.closest(".returned"))
        && ["Enter", "Escape", " "].includes(event.key)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }, true);
  document.addEventListener("click", (event) => {
    const trigger = event.target.closest("[data-action]");
    if (!trigger || modal.open || p !== 3 || stack.length) return;
    if (!/^(resetTask|reset|removeRule:\d+)$/.test(trigger.dataset.action)) return;
    event.stopImmediatePropagation();
    open(trigger);
  }, true);
  // 原型保留真实的底栏交互，弹窗期间由 showModal 隔离，便于验证键盘穿透。
  if (!document.currentScript.hasAttribute("data-demo")) return;
  v.rules = [["code.exe", 1], ["notepad.exe", 2]];
  nav(1, 3);
  open(find("resetTask"));
})();
