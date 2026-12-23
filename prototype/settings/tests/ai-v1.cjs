const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const url = require("node:url").pathToFileURL(require("node:path").resolve(__dirname, "../ai-v1.html")).href;
(async () => {
  const browser = await chromium.launch({channel: "msedge"});
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(3500);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.on("request", r => { if (/^https?:/.test(r.url())) errors.push(r.url()); });
    for (const width of [860, 1280]) {
      await page.setViewportSize({width, height: 720});
      await page.goto(url);
      const control = op => page.locator('[data-action="policy:' + op + ':0"]');
      const click = op => control(op).click();
      assert.equal(await page.locator('[data-action^="policy:edit"]').count(), 3, errors.join());
      assert(await page.locator("article").evaluate(el => el.scrollWidth <= el.clientWidth));
      await click("edit");
      await page.fill("#rpm","0");
      await click("save");
      assert(await page.locator("dialog").isVisible());
      await page.fill("#rpm","1");
      await page.fill("#daily","99");
      await click("save");
      await click("run");
      assert.match(await page.locator("output").innerText(), /额度不足/);
      await click("edit");
      await page.fill("#daily","1000");
      await click("save");
      await click("run");
      await click("revoke");
      await click("edit");
      await click("save");
      await click("run");
      assert.match(await page.locator("output").innerText(), /过于频繁/);
      await click("toggle");
      assert(await control("edit").isDisabled());
      await click("toggle");
      assert.equal(await control("run").count(),0);
      await page.waitForTimeout(1600);
      assert.doesNotMatch(await page.locator("output").innerText(),/模拟完成/);
    }
    assert.deepEqual(errors,[]);
    console.log("AI permissions preview passed");
  } finally { await browser.close(); }
})();
