const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");

(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const page = await browser.newPage({ viewport: { width: 1000, height: 720 } });
    const url = require("url").pathToFileURL(require("path").resolve(__dirname, "../widgets-recovery.html"));
    await page.goto(url.href);
    const val = () => page.locator("#display").evaluate(e => e.selectedIndex);
    const rect = await page.locator("#clock").boundingBox();
    await page.mouse.move(rect.x + 12, rect.y + 10);
    await page.mouse.down();
    await page.mouse.move(720, 250, { steps: 5 });
    await page.mouse.up();
    assert.equal(await val(), 1);
    await page.keyboard.press("Control+z");
    assert.equal(await val(), 0);
    await page.keyboard.press("Control+y");
    assert.equal(await val(), 1);
    await page.click("#lock");
    assert.equal(await page.locator("#display").isDisabled(), true);
    await page.click("#silent");
    assert.equal(await page.locator("#clock").evaluate(e => getComputedStyle(e).pointerEvents), "none");
    await page.click("#remove");
    assert.equal(await page.locator("#task").isVisible(), false);
    await page.click("#back");
    assert.equal(await page.locator("#task").isVisible(), true);
    await page.click("#reset");
    assert.equal(await val(), 0);
    await page.click("#back");
    assert.equal(await val(), 1);
    await page.click("#cancel");
    assert.equal(await val(), 0);
    console.log("Desktop recovery passed");
  } finally {
    await browser.close();
  }
})();
