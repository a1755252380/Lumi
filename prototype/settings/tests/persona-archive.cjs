const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const p = await browser.newPage({ viewport: { width: 1000, height: 740 } });
    p.setDefaultTimeout(2200);
    const errors = [];
    p.on("request", (r) => {
      if (/^https?:/.test(r.url())) errors.push(r.url());
    });
    p.on("pageerror", (e) => errors.push(e.message));
    await p.goto(
      pathToFileURL(
        require("node:path").resolve(__dirname, "../persona-archive.html"),
      ).href,
    );
    const click = (s) => p.click(s),
      tab = (i) => click("#tabs button:nth-child(" + (i + 1) + ")");
    const text = (s) => p.innerText(s);
    for (const width of [860, 1280]) {
      await p.setViewportSize({ width, height: 680 });
      assert(
        await p.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
    }
    await click("#page .actions label:nth-child(3) input");
    await click("#memory");
    await click("#analyze");
    assert.equal(await p.locator("[id^=event]").count(), 3);
    assert.equal(await text("#field0 option:nth-child(2)"), "林同学");
    assert.equal(await text("#field1 option:nth-child(2)"), "先询问，再提议");
    assert.match(await text("#page"), /散步遇雨，一起躲雨.*2 个来源/);
    await click("#event1");
    await click("[data-action=cycle]");
    await click("[data-action=cycle]");
    assert(await p.isChecked("#event1"));
    await click("[data-action=cycle]");
    await click("#save");
    assert(await p.isDisabled("#analyze"));
    await tab(2);
    await p.fill("#page input[type=text] >> nth=0", "林林");
    await click("#page input[type=checkbox] >> nth=0");
    await click("#apply");
    await tab(0);
    await click("#page .actions label:nth-child(4) input");
    assert.match(await text("#count"), /1 条待分析/);
    await click("#analyze");
    assert(await p.isDisabled("#field0"));
    await click("#save");
    await tab(1);
    assert.match(await text("#page"), /QQ 导出.*|朋友圈文字/);
    assert.match(await text("#page"), /散步遇雨，一起躲雨/);
    await click("#page button");
    await click("#accept");
    await tab(3);
    await click('[data-index="0"]');
    await click("#cancel");
    await click('[data-index="0"]');
    await click("#accept");
    assert.match(await text("#summary"), /V5/);
    await tab(1);
    assert.match(await text("#page"), /还没有/);
    await tab(0);
    await p.selectOption("#period", { index: 2 });
    await click("#memory");
    await click("#analyze");
    assert.equal(await p.locator("[id^=event]").count(), 0);
    for (const width of [860, 1062, 1280]) {
      await p.setViewportSize({ width, height: 610 });
      for (const i of [1, 2, 3, 0]) {
        await tab(i);
        assert(
          await p.evaluate(() =>
            [
              document.documentElement,
              document.querySelector("main article"),
              ...document.querySelectorAll(
                "#panel section,#panel .row,#panel .entry",
              ),
            ].every((e) => e.scrollWidth <= e.clientWidth + 1),
          ),
        );
      }
    }
    assert.deepEqual(errors, []);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})();
