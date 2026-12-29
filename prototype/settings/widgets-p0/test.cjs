const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright-core");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const dir = process.env.P0_OUTPUT,
      viewport = { width: 1440, height: 850 };
    const ctx = await browser.newContext({
      offline: true,
      viewport,
      recordVideo: dir ? { dir, size: viewport } : undefined,
    });
    const p = await ctx.newPage(),
      errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.on("requestfailed", (r) => errors.push(r.url()));
    await p.goto(
      require("node:url").pathToFileURL(path.join(__dirname, "index.html"))
        .href,
    );
    const read = () => p.evaluate(() => cards);
    const initial = await read();
    const click = (id) => p.click("#" + id);
    const begin = async (i, id, x = 0.45, y = 0.55) => {
      const r = await p.locator(".card").nth(i).boundingBox();
      const target = await p.evaluate(
        ([id, x, y]) => {
          const s = screens.find((m) => m.id === id),
            r = world.getBoundingClientRect();
          return [
            r.left + (s.left + s.width * s.d * x) * zoom,
            r.top + (s.top + s.height * s.d * y) * zoom,
          ];
        },
        [id, x, y],
      );
      await p.mouse.move(r.x + r.width * 0.4, r.y + r.height * 0.4);
      await p.mouse.down();
      await p.mouse.move(...target, { steps: 20 });
      const preview = await p.locator(".dragging").boundingBox();
      assert.ok(Math.abs(preview.x + preview.width * 0.4 - target[0]) < 1.1);
      assert.ok(Math.abs(preview.y + preview.height * 0.4 - target[1]) < 1.1);
    };
    if (dir) await p.screenshot({ path: path.join(dir, "p0.png") });
    for (let i = 0; i < 5; i++) {
      await p.selectOption("#layout", { index: i });
      await begin(0, "A");
      assert.deepEqual(await read(), initial);
      assert.equal(await p.locator(".card:visible").count(), 3);
      assert.ok(await p.evaluate(() => stage.hasPointerCapture(drag.id)));
      await p.mouse.up();
      const moved = await read();
      assert.equal(moved[0].screen, "A");
      assert.deepEqual(moved.slice(1), initial.slice(1));
      await begin(1, "B", 0.65, 0.4);
      await p.mouse.up();
      assert.notDeepEqual((await read())[1], initial[1]);
      await click("undo");
      assert.deepEqual(await read(), moved);
      await begin(0, "B", 0.31, 0.38);
      await p.mouse.up();
      const back = await read();
      assert.equal(back[0].screen, "B");
      await click("undo");
      assert.deepEqual(await read(), moved);
      await click("redo");
      assert.deepEqual(await read(), back);
      await begin(0, "A");
      await p.keyboard.press("Escape");
      await p.mouse.up();
      assert.deepEqual(await read(), back);
      await begin(0, "A");
      await p.keyboard.press("d");
      await p.mouse.up();
      assert.equal(await p.locator(".screen").count(), 1);
      assert.deepEqual(await read(), back);
      await click("plug");
      await click("swap");
      assert.deepEqual(await read(), back);
      await click("swap");
      await click("restart");
      assert.deepEqual(await read(), initial);
    }
    await begin(0, "A");
    await p.evaluate(() => window.dispatchEvent(new Event("blur")));
    await p.mouse.up();
    assert.deepEqual(await read(), initial);
    await begin(0, "A", 0.122, 0.55);
    await p.mouse.up();
    assert.ok(
      await p.evaluate(
        () => Math.abs(position(cards[0], screenFor(cards[0]))[0] - 12) < 0.1,
      ),
    );
    await click("undo");
    await click("copy");
    await click("tone");
    await click("lock");
    const copy = await read();
    assert.equal(copy.length, 4);
    assert.deepEqual(copy.slice(0, 3), initial);
    assert.ok(copy[3].dark && copy[3].locked);
    await click("plug");
    await click("save");
    await click("lock");
    await click("restart");
    await click("plug");
    assert.deepEqual(await read(), copy);
    for (let n = 1; n < 18; n++) await click("copy");
    assert.ok(await p.isDisabled("#copy"));
    assert.deepEqual(errors, []);
    await ctx.close();
    if (dir) {
      await p.video().saveAs(path.join(dir, "p0.webm"));
      await p.video().delete();
    }
    console.log(
      "PASS 5 layouts, history, cancel, reconnect, primary, copies and restore",
    );
  } finally {
    await browser.close();
  }
})();
