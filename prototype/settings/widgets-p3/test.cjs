const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
const url = require("node:url").pathToFileURL(
  require("node:path").join(__dirname, "index.html"),
).href;
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const page = await browser.newPage({
      offline: true,
      viewport: { width: 1440, height: 900 },
    });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.setDefaultTimeout(2200);
    await page.goto(url);
    const click = (id) => page.click("#" + id),
      choose = (id, index) => page.selectOption("#" + id, { index });
    const get = (fn) => page.evaluate(fn);
    const button = (text) =>
      page.getByRole("dialog").getByText(text, { exact: true }).click();
    const shot = async (name) => {
      if (process.env.P3_OUTPUT)
        await page.screenshot({
          path: process.env.P3_OUTPUT + "/" + name + ".png",
        });
    };
    const checkOverlap = async () =>
      assert.ok(
        await get(() => {
          const a = inspector.getBoundingClientRect();
          return [tools, ...world.querySelectorAll(".card")].every((el) => {
            const b = el.getBoundingClientRect();
            return (
              a.right <= b.left ||
              a.left >= b.right ||
              a.bottom <= b.top ||
              a.top >= b.bottom
            );
          });
        }),
      );
    await shot("light");
    await checkOverlap();
    assert.deepEqual(errors, []);
    const tones = () =>
      get(() =>
        [...document.querySelectorAll(".card")].map((el) =>
          el.classList.contains("dark"),
        ),
      );
    assert.deepEqual(await tones(), [false, true, false]);
    await click("apps");
    assert.deepEqual(await tones(), [true, true, true]);
    await shot("dark");
    await choose("source", 1);
    assert.deepEqual(await tones(), [true, true, false]);
    await click("wall");
    assert.deepEqual(await tones(), [false, true, true]);
    await choose("tone", 2);
    await click("apps");
    assert.deepEqual(await tones(), [true, true, true]);
    await choose("material", 1);
    assert.ok(await page.isDisabled("#tone"));
    await click("undo");
    await click("lock");
    await click("copy");
    await click("undo");
    assert.ok(await get(() => cards[0].locked && cards.length === 3));
    await click("lock");
    await click("arrange");
    await button("试用排列");
    await page.keyboard.press("Escape");
    assert.equal(await get(() => trial), null);
    await page.click("summary");
    await click("style");
    await click("effect");
    assert.ok(await get(() => cards[selected].serif && cards[selected].glow));
    await click("restore");
    assert.ok(await get(() => !cards[selected].serif && !cards[selected].glow));
    await page.keyboard.press("Escape");
    await click("leave");
    await button("继续编辑");
    await click("leave");
    await button("放弃");
    assert.deepEqual(await get(() => options), {
      source: 0,
      glass: 62,
      ink: true,
    });
    await click("ink");
    await click("save");
    await click("ink");
    await click("restart");
    await button("放弃");
    assert.equal(await get(() => options.ink), false);
    const pos = () => get(() => tools.offsetLeft),
      start = await pos();
    await page.focus("#handle");
    await page.keyboard.press("ArrowLeft");
    assert.equal(await pos(), start - 1);
    await choose("mode", 1);
    await page
      .locator("#stage")
      .click({ button: "right", position: { x: 120, y: 65 } });
    assert.ok((await pos()) < start);
    await page.setViewportSize({ width: 850, height: 740 });
    await page.waitForTimeout(100);
    await shot("narrow");
    await checkOverlap();
    assert.ok(
      await get(() => document.documentElement.scrollWidth <= innerWidth),
    );
    assert.deepEqual(errors, []);
    console.log(
      "PASS theme, overrides, undo, trial, discard, save, keyboard, toolbars and narrow viewport",
    );
  } finally {
    await browser.close();
  }
})();
