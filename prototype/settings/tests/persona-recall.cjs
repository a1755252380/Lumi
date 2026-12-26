const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
const path = require("node:path");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const p = await browser.newPage({ viewport: { width: 1050, height: 820 } });
    p.setDefaultTimeout(2500);
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.on("request", (r) => {
      if (/^https?:/.test(r.url())) errors.push(r.url());
    });
    await p.goto(
      pathToFileURL(path.resolve(__dirname, "../persona-recall.html")).href,
    );
    const click = (s) => p.locator(s).click(),
      key = (k, i = "") =>
        click(
          (i === "" ? "" : '[data-i="' + i + '"] ') + '[data-key="' + k + '"]',
        );
    const result = () => p.innerText("#result");
    await click("#start");
    await click("#accept");
    assert.equal(await p.locator(".record").count(), 0);
    await click("#back");
    await key("memory");
    await key("include", 4);
    await click("#start");
    await click("#accept");
    assert.equal(await p.locator("#page .record").count(), 4);
    await key("keep", 1);
    await key("allow", 1);
    await key("keep", 3);
    if (process.env.RECALL_SCREEN)
      await p.screenshot({ path: process.env.RECALL_SCREEN });
    await click("#save");
    await click("#accept");
    await click("#preview");
    assert.match(await result(), /关闭/);
    await key("share");
    await click("#preview");
    assert.match(await result(), /黄伞/);
    assert.doesNotMatch(await result(), /明年/);
    await key("temporary");
    assert.doesNotMatch(await result(), /黄伞/);
    await key("temporary");
    await key("access", 1);
    assert.doesNotMatch(await result(), /黄伞/);
    await key("access", 1);
    await click("#remove-1");
    await click("#cancel");
    assert.match(await result(), /黄伞/);
    await click("#remove-1");
    await click("#accept");
    await click("#preview");
    assert.doesNotMatch(await result(), /黄伞/);
    assert.deepEqual(errors, []);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})();
