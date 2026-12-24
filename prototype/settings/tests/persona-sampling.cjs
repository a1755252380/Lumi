const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
const path = require("node:path");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const p = await browser.newPage({ viewport: { width: 1000, height: 740 } });
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.on("request", (r) => {
      if (!r.url().startsWith("file:")) errors.push(r.url());
    });
    await p.goto(
      pathToFileURL(path.resolve(__dirname, "../persona-sampling.html")).href,
    );
    const count = () => p.locator("#list input").count();
    assert.equal(await count(), 80);
    assert(
      await p.evaluate(() =>
        test.every((t) => train.every((r) => key(t) !== key(r))),
      ),
    );
    await p.locator("#list input").first().click();
    assert.equal(await count(), 79);
    await p.click("#undo");
    for (const [i, n] of [
      [0, 32],
      [2, 128],
      [1, 80],
    ]) {
      await p.locator("#modes button").nth(i).click();
      assert.equal(await count(), n);
    }
    await p.selectOption("#filter", { label: "仅统计" });
    assert.equal(await count(), 48);
    await p.locator("#list input").first().click();
    assert.match(await p.textContent("#stats"), /95 组/);
    await p.click("#clear");
    assert(await p.isDisabled("#start"));
    await p.click("#undo");
    await p.click("#theme");
    await p.click("#start");
    await p.waitForTimeout(450);
    await p.click("#pause");
    const before = await p.textContent("#stage");
    await p.waitForTimeout(450);
    assert.equal(await p.textContent("#stage"), before);
    await p.click("#pause");
    await p.waitForSelector("#result:visible", { timeout: 6000 });
    assert.equal(await p.locator("#evidence details").count(), 8);
    assert.equal(await p.locator("#examples details").count(), 32);
    await p.click("#retry");
    assert((await count()) > 80);
    await p.setViewportSize({ width: 390, height: 720 });
    assert(
      await p.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    assert.deepEqual(errors, []);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
