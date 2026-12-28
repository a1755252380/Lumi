const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const url = require("node:url").pathToFileURL(require("node:path").resolve(__dirname, "../baseline/index.html")).href;
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const errors = [];
    for (const deviceScaleFactor of [1, 1.25, 1.5]) {
      const page = await browser.newPage({ offline: true, deviceScaleFactor });
      page.setDefaultTimeout(5000);
      page.on("pageerror", (e) => errors.push(e.message));
      await page.goto(url);
      await page.click('[data-action="editDesktop"]');
      const f = page.frames()[1];
      await f.waitForSelector("#widget-clock");
      for (const [width, height] of [
        [860, 610],
        [1260, 760],
        [1366, 768],
        [1920, 1080],
      ]) {
        await page.setViewportSize({ width, height });
        await f.waitForFunction(
          ([w, h]) => Math.abs(innerWidth - w) <= 2 && Math.abs(innerHeight - h) <= 2,
          [width, height],
        );
        for (const edge of ["left", "right", "bottom", "off"]) {
          const overlaps = await f.evaluate((edge) => {
            const select = document.querySelector("#edge");
            select.value = edge;
            select.dispatchEvent(new Event("change"));
            const boxes = [
              ...document.querySelectorAll(
                ".widget-wrapper,#dock,#islandDemo,#barDemo,#taskDemo,#topTools,#finishTools",
              ),
            ].map((el) => [el.id, el.getBoundingClientRect()]);
            return boxes.flatMap(([a, r], i) =>
              boxes
                .slice(i + 1)
                .filter(
                  ([b, s]) =>
                    Math.min(r.right, s.right) > Math.max(r.left, s.left) &&
                    Math.min(r.bottom, s.bottom) > Math.max(r.top, s.top),
                )
                .map(([b]) => [a, b]),
            );
          }, edge);
          assert.deepEqual(overlaps, [], [width, height, edge, deviceScaleFactor].join("/"));
        }
      }
      const before = await f.locator("#widget-clock").boundingBox();
      await f.click("#islandDemo");
      await f.waitForSelector("#islandDemo.expanded");
      assert.deepEqual(await f.locator("#widget-clock").boundingBox(), before);
      if (deviceScaleFactor === 1) {
        assert.equal(
          await f.evaluate(() => {
            let count = 0;
            for (const id of Object.keys(appState.widgets)) {
              openDrawer(id);
              for (const style of STYLE_META[id]) {
                document.querySelector('[data-set-style="' + style.id + '"]').click();
                for (const mat of MATERIALS) {
                  document.querySelector('[data-set-mat="' + mat.id + '"]').click();
                  count++;
                }
              }
              closeDrawer();
            }
            return count;
          }),
          96,
        );
      }
      await page.close();
    }
    assert.deepEqual(errors, []);
    console.log("PASS 48 layouts, 96 style/material combinations");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
