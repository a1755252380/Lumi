const assert = require("node:assert/strict");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright-core");

(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    for (const [width, height] of [[860, 610], [1420, 860]]) {
      const page = await browser.newPage({ viewport: { width, height } });
      page.setDefaultTimeout(3000);
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));
      await page.goto(pathToFileURL(path.resolve(__dirname, "../focus-v1/index.html")).href);
      const press = (key) => page.keyboard.press(key);
      const focus = () => page.evaluate(() => document.activeElement.dataset.action || document.activeElement.textContent);
      const click = (id) => page.locator('[data-action="' + id + '"]').click();
      const state = () => page.evaluate(() => JSON.stringify(v));
      const initial = await state();
      assert.equal(await focus(), "取消");
      await page.mouse.click(63, height - 40);
      assert.equal(await page.locator("dialog[open]").count(), 1);
      for (const key of ["Tab", "Shift+Tab"]) {
        for (let i = 0; i < 4; i++) {
          await press(key);
          assert.equal(await focus(), i % 2 ? "取消" : "恢复默认");
        }
      }
      await press("Enter");
      assert.equal(await focus(), "resetTask");
      assert.equal(await state(), initial);
      await press("Enter");
      await press("Escape");
      assert.equal(await focus(), "resetTask");
      assert.equal(await state(), initial);
      await click("reset");
      await press("Shift+Tab");
      assert.equal(await focus(), "恢复默认");
      await press("Shift+Tab");
      assert.equal(await focus(), "查看规则");
      await press("Enter");
      assert.equal(await focus(), "返回");
      await press("Tab");
      assert.equal(await focus(), "返回");
      await press("Escape");
      assert.equal(await focus(), "查看规则");
      await press("Escape");
      assert.equal(await focus(), "reset");
      assert.equal(await state(), initial);
      for (const target of ["removeRule:0", "addRule"]) {
        await click("removeRule:0");
        await press("Tab");
        await press("Enter");
        assert.equal(await focus(), target);
      }
      await page.reload();
      await press("Escape");
      await click("set:task:1");
      await click("resetTask");
      await press("Tab");
      await press("Enter");
      assert.equal(await focus(), "resetTask");
      assert.equal(await page.evaluate(() => v.rules.length), 2);
      await click("set:task:0");
      await click("resetTask");
      await press("Tab");
      await press("Enter");
      assert.equal(await focus(), "resetTask");
      assert.equal(await page.evaluate(() => v.rules.length), 0);
      // 正式基线复用相同行为，不能自动跳页、写入示例规则或打开弹窗。
      await page.goto(pathToFileURL(path.resolve(__dirname, "../index.html")).href);
      assert.equal(await page.locator("dialog[open]").count(), 0);
      await page.evaluate(() => nav(1, 3));
      assert.equal(await page.evaluate(() => v.rules.length), 0);
      await click("resetTask");
      await press("Escape");
      assert.equal(await focus(), "resetTask");
      assert.deepEqual(errors, []);
      console.log("PASS", width, height);
      await page.close();
    }
  } finally {
    await browser.close();
  }
})();
