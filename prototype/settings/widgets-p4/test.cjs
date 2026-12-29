const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict"),
  path = require("node:path");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const page = await browser.newPage({
      offline: true,
      viewport: { width: 1150, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto(
      require("node:url").pathToFileURL(path.join(__dirname, "index.html"))
        .href,
    );
    for (let i = 0; i < 7; i++) {
      await page.locator("nav button").nth(i).click();
      if (process.env.P4_OUTPUT)
        await page.screenshot({
          fullPage: true,
          path: path.join(
            process.env.P4_OUTPUT,
            [
              "clock",
              "weather",
              "music",
              "hardware",
              "battery",
              "calendar",
              "countdown",
            ][i] + ".png",
          ),
        });
      const results = await page.evaluate(() => {
        const issues = new Set();
        let count = 0;
        for (const variant of [0, 1, 2, 3]) {
          $("theme").selectedIndex = variant % 2;
          $("wall").selectedIndex = Number(variant >= 2);
          $("bare").checked = variant >= 2;
          for (const size of group.sizes)
            for (const state of group.states) {
              $("size").value = size;
              $("state").value = state;
              reset();
              for (const card of document.querySelectorAll(".sample")) {
                count++;
                const r = card.getBoundingClientRect();
                for (const el of card.querySelectorAll("*")) {
                  const a = el.getBoundingClientRect();
                  if (
                    a.width &&
                    (a.left < r.left - 1 ||
                      a.right > r.right + 1 ||
                      a.bottom > r.bottom + 1 ||
                      a.top < r.top - 1)
                  )
                    issues.add(
                      card.className + " " + el.tagName + " " + el.className,
                    );
                }
              }
            }
        }
        $("theme").selectedIndex = $("wall").selectedIndex = 0;
        $("bare").checked = false;
        return [count, [...issues]];
      });
      console.log(results);
      errors.push(...results[1]);
      await page.selectOption("#size", { index: 0 });
      await page.selectOption("#state", { index: 0 });
      if (i === 0) {
        await page.click("#step");
        assert.match(
          await page.locator(".digits").first().textContent(),
          /10:00:00/,
        );
        await page.selectOption("#state", { index: 2 });
        await page.click("#step");
        assert.match(
          await page.locator(".readout").first().textContent(),
          /1月1日/,
        );
        await page.uncheck("#seconds");
        assert.equal(
          await page.locator(".digits").first().textContent(),
          "00:00",
        );
      }
      if (i === 5) {
        await page.selectOption("#state", { label: "闰年二月" });
        assert.equal(await page.locator(".fine .today").textContent(), "29");
        await page.selectOption("#state", { label: "六行月" });
        assert.equal(await page.locator(".fine .days span").count(), 36);
        await page.selectOption("#state", { label: "跨年" });
        await page.locator(".fine [data-month='1']").click();
        assert.equal(
          await page.getByText("2027年1月", { exact: true }).count(),
          2,
        );
        await page.locator("[data-month='0']").first().click();
        assert.equal(await page.locator(".today").count(), 2);
      }
      if (i === 3 || i === 4 || i === 6) {
        for (const [label, expected] of [
          [
            ["无传感器", "暂无传感器数据"],
            ["零值", "0%"],
            ["满载", "100%"],
          ],
          [
            ["左右耳", "右耳37%"],
            ["低电量", "低电量"],
            ["电量未知", "未知"],
          ],
          [],
          [
            ["今天", "今天"],
            ["已过期", "已过12天"],
            ["四位天数", "1826天"],
          ],
        ][i - 3]) {
          await page.selectOption("#state", { label });
          assert.ok(
            (await page.locator(".fine").first().textContent()).includes(
              expected,
            ),
          );
        }
      }
      if (i === 2) {
        await page.locator('[data-op="0"]').first().click();
        assert.equal(
          await page.getByRole("button", { name: "播放", exact: true }).count(),
          6,
        );
        await page.locator('[data-op="1"]').last().click();
        assert.equal(
          await page.getByText("山间漫游", { exact: true }).count(),
          6,
        );
      }
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
})();
