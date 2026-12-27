const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const url = pathToFileURL(path.resolve(__dirname, "../daily-tools-v1.html")).href;

(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const page = await browser.newPage({ viewport: { width: 1560, height: 1000 } });
    page.setDefaultTimeout(4000);
    const errors = [];
    page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
    page.on("request", (r) => {
      if (/^https?:/.test(r.url())) errors.push(`network: ${r.url()}`);
    });

    await page.goto(url);

    // 1. 响应式无水平溢出检查（1520x920, 1260x760, 860x610）
    for (const [vp, winW, winH] of [
      ["1520x920", 1560, 1020],
      ["1260x760", 1320, 860],
      ["860x610", 900, 740],
    ]) {
      await page.setViewportSize({ width: winW, height: winH });
      await page.locator(`[data-viewport="${vp}"]`).click();
      const overflow = await page.locator("#page-content").evaluate((el) => ({
        scroll: el.scrollWidth,
        client: el.clientWidth,
      }));
      assert.ok(
        overflow.scroll <= overflow.client + 1,
        `Horizontal overflow at ${vp}: scrollWidth=${overflow.scroll} clientWidth=${overflow.client}`
      );
    }

    // 切回默认视口做交互验证
    await page.setViewportSize({ width: 1320, height: 900 });
    await page.locator('[data-viewport="1260x760"]').click();

    // 2. 倒数日流程：非法日期被拦截 -> 新增 -> 设为桌面 -> 编辑同步 -> 删除回退
    await page.fill("#countdown-title-input", "发布会彩排");
    await page.fill("#countdown-date-input", "2026-02-30");
    await page.locator('#countdown-add-form button[type="submit"]').click();
    assert.ok(await page.locator("#countdown-error").isVisible(), "Invalid date should show error");

    await page.fill("#countdown-date-input", "2027-06-15");
    await page.locator('#countdown-add-form button[type="submit"]').click();
    assert.equal(await page.locator("#countdown-list .record-row").count(), 4);

    // 将新增记录设为桌面显示
    const newCountdownRow = page.locator("#countdown-list .record-row").nth(3);
    await newCountdownRow.locator('[data-countdown-action="activate"]').click();
    assert.equal(await page.locator("#sim-countdown-title").innerText(), "发布会彩排");
    assert.equal(await page.locator("#sim-countdown-date").innerText(), "2027-06-15");

    // 内联编辑当前桌面倒数日，桌面卡片实时同步
    await page.locator("#countdown-list .record-row.is-active-desktop [data-countdown-action='edit']").click();
    await page.locator('#countdown-list .edit-row-form input[aria-label="编辑事件名称"]').fill("正式发布会");
    await page.locator('#countdown-list .edit-row-form button[type="submit"]').click();
    assert.equal(await page.locator("#sim-countdown-title").innerText(), "正式发布会");

    // 删除当前桌面倒数日，自动回退到其余记录
    await page.locator("#countdown-list .record-row.is-active-desktop [data-countdown-action='delete']").click();
    assert.equal(await page.locator("#countdown-list .record-row").count(), 3);
    assert.notEqual(await page.locator("#sim-countdown-title").innerText(), "正式发布会");

    // 3. 待办事项流程：新增 -> 内联编辑 -> 桌面双向勾选 -> 隐藏已完成双向联动 -> 筛选 -> 清理已完成
    await page.fill("#todo-text-input", "联调桌面待办组件");
    await page.locator('#todo-add-form button[type="submit"]').click();
    assert.equal(await page.locator("#todo-list .record-row").count(), 6);

    const lastTodoRow = page.locator("#todo-list .record-row").nth(5);
    await lastTodoRow.locator('[data-todo-action="edit"]').click();
    await page.locator('#todo-list .edit-row-form input[aria-label="编辑待办内容"]').fill("完成桌面待办联调");
    await page.locator('#todo-list .edit-row-form button[type="submit"]').click();
    assert.ok(
      (await page.locator("#sim-todo-list").innerText()).includes("完成桌面待办联调"),
      "Desktop todo preview should show edited todo"
    );

    // 直接在模拟桌面卡片点击第一条待办（未完成 -> 已完成），反向同步到设置页
    const firstSimTodo = page.locator("#sim-todo-list .widget-todo-row").first();
    const firstId = await firstSimTodo.getAttribute("data-sim-todo-id");
    await firstSimTodo.click();
    const syncedCheck = page.locator(`#todo-list .record-row[data-todo-id="${firstId}"] .todo-check`);
    assert.equal(await syncedCheck.getAttribute("aria-pressed"), "true", "Desktop click should toggle settings todo");

    // 在模拟桌面卡片点击眼睛按钮，反向同步到设置页「桌面隐藏已完成」开关
    await page.locator("#sim-todo-hide-done-btn").click();
    assert.equal(await page.locator("#toggle-todo-hide-done").getAttribute("aria-checked"), "true");
    assert.equal(await page.locator("#sim-todo-list .widget-todo-row.is-done").count(), 0);

    // 筛选「已完成」并清理已完成
    await page.locator('[data-todo-filter="done"]').click();
    assert.equal(await page.locator("#todo-list .record-row").count(), 3);
    await page.locator("#btn-clear-done-todos").click();
    await page.locator('[data-todo-filter="all"]').click();
    assert.equal(await page.locator("#todo-list .record-row").count(), 3);

    // 4. 全局桌面组件开关联动
    await page.locator("#btn-sim-global-widgets").click();
    assert.ok(await page.locator("#global-widgets-banner").isVisible());
    assert.ok(await page.locator("#sim-countdown-overlay").isVisible());
    assert.ok(await page.locator("#sim-todo-overlay").isVisible());

    await page.locator("#btn-enable-global-widgets").click();
    assert.ok(await page.locator("#global-widgets-banner").isHidden());
    assert.ok(await page.locator("#sim-countdown-overlay").isHidden());
    assert.ok(await page.locator("#sim-todo-overlay").isHidden());

    // 5. 剪贴板历史记录开关保留验证
    assert.equal(await page.locator("#toggle-clipboard-enabled").getAttribute("aria-checked"), "true");
    await page.locator("#toggle-clipboard-enabled").click();
    assert.equal(await page.locator("#toggle-clipboard-enabled").getAttribute("aria-checked"), "false");

    assert.deepEqual(errors, []);
    console.log("Daily tools prototype verification passed (zero errors, zero network requests).");
  } finally {
    await browser.close();
  }
})();
