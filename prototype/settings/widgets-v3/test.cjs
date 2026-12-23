const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const url = require("node:url").pathToFileURL(require("node:path").join(__dirname, "index.html")).href;
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const p = await browser.newPage({ viewport: { width: 1200, height: 760 } });
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.on("request", (r) => {
      if (!r.url().startsWith("file:")) errors.push(r.url());
    });
    p.setDefaultTimeout(3000);
    await p.goto(url);
    const run = (fn) => p.evaluate(fn),
      click = (op) => p.locator(`[data-do="${op}"]:visible:not(.mini *)`).first().click();
    const card = (id) => p.locator("#card-" + id);
    const open = async (id) => {
      await click("library");
      await click("add:" + id);
    };
    if (process.env.LUMI_SCREEN) await p.screenshot({ path: process.env.LUMI_SCREEN });
    assert.equal(await p.locator(".entry").count(), 9);
    assert(
      await run(() =>
        [...document.querySelectorAll(".mini")].every((el) => {
          const r = el.getBoundingClientRect(),
            s = el.firstChild.getBoundingClientRect();
          return s.left >= r.left && s.right <= r.right && s.top >= r.top && s.bottom <= r.bottom;
        }),
      ),
    );
    await p.fill("#query", "歌词");
    assert.equal(await p.locator(".entry").count(), 1);
    await p.fill("#query", "");
    await click("fav:clock");
    await click("filter:收藏");
    assert.equal(await p.locator(".entry").count(), 1);
    await click("filter:全部");
    await card("clock").click();
    assert.equal(await run(() => selected), "clock");
    await p.selectOption("#global", "paper");
    assert(await run(() => state.cards.clock.mat === "bare"));
    await click("size:2");
    await click("undo");
    assert.equal(await run(() => state.cards.clock.size), 1);
    await click("redo");
    await click("size:1");
    const before = await card("clock").boundingBox(),
      area = await p.locator("#desk").boundingBox();
    await p.mouse.move(before.x + before.width / 2, before.y + before.height / 2);
    await p.mouse.down();
    await p.mouse.move(area.x + area.width / 2 + 2, area.y + area.height / 2 + 1, { steps: 5 });
    assert((await p.locator("#guides i").count()) > 0);
    await p.mouse.up();
    assert.equal(await run(() => state.cards.clock.x), 0.5);
    await p.keyboard.press("Shift+ArrowRight");
    assert(await run(() => state.cards.clock.x > 0.5));
    await click("lock");
    assert(await p.locator('[data-key="scale"]').isDisabled());
    await click("cancel");
    await click("edit");
    assert.equal(await run(() => state.cards.clock.x), 0.26);
    await click("play");
    await p.waitForFunction(() => player.sec > 42);
    await click("next");
    assert((await card("music").innerText()).includes("山间漫游"));
    await click("taskAdd");
    await p.fill("#newTask", "<b>新任务</b>");
    await p.press("#newTask", "Enter");
    assert((await card("todo").innerText()).includes("<b>新任务</b>"));
    await click("delete:0");
    await click("undo");
    await click("save");
    await click("check:0");
    await click("edit");
    await click("cancel");
    assert(await run(() => state.cards.todo.items[0].done));
    await click("edit");
    await click("library");
    await p.locator('[data-drag="calendar"]').dragTo(p.locator("#desk"));
    assert(await run(() => state.cards.calendar.on));
    await open("calendar");
    await p.locator("#options [data-key=sunday]").check();
    await card("calendar").locator("[data-do=monthNext]").click();
    assert.equal(await run(() => state.cards.calendar.month), 1);
    await open("battery");
    await p.check("[data-key=empty]");
    assert((await card("battery").innerText()).includes("没有"));
    await open("weather");
    await p.check("[data-key=offline]");
    assert((await card("weather").innerText()).includes("离线"));
    await open("days");
    await p.fill("[data-key=target]", "2020-03-01");
    await p.press("[data-key=target]", "Tab");
    assert((await card("days").innerText()).includes("已过"));
    await open("stats");
    await p.check("[data-key=high]");
    assert((await card("stats").innerText()).includes("93"));
    await open("friend");
    await p.locator("#options [data-do=chat]").click();
    await p.fill("#chat input", "你好");
    await p.press("#chat input", "Enter");
    assert((await p.innerText("#messages")).includes("你好"));
    await p.keyboard.press("Escape");
    for (const [width, height] of [
      [1366, 768],
      [860, 720],
      [390, 844],
    ]) {
      await p.setViewportSize({ width, height });
      await p.reload();
      const failures = await run(() => {
        const boxes = [...desk.children].map(bounds);
        for (const [i, a] of boxes.entries())
          for (const b of boxes.slice(i + 1)) {
            if (
              Math.min(a.x + a.w, b.x + b.w) > Math.max(a.x, b.x) &&
              Math.min(a.y + a.h, b.y + b.h) > Math.max(a.y, b.y)
            )
              throw Error("初始组件重叠");
          }
        const fails = [];
        for (const id of Object.keys(types))
          for (const size of [0, 1, 2]) {
            const c = state.cards[id];
            c.on = true;
            c.size = size;
            selected = "";
            drawCard(id);
            const el = $("card-" + id),
              r = bounds(el);
            if (
              r.x < -0.5 ||
              r.y < -0.5 ||
              r.x + r.w > desk.clientWidth + 0.5 ||
              r.y + r.h > desk.clientHeight + 0.5 ||
              el.scrollWidth > el.clientWidth + 1
            )
              fails.push([id, size, r, el.scrollWidth]);
          }
        return fails;
      });
      assert.deepEqual(failures, []);
    }
    assert.deepEqual(errors, []);
    console.log("PASS: 9 widgets, 3 sizes, 3 viewports, desktop actions, history, offline isolation");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
