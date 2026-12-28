const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
(async () => {
  const browser = await chromium.launch({ channel: "msedge", headless: true });
  try {
    const pg = await browser.newPage({ viewport: { width: 1260, height: 760 } });
    pg.setDefaultTimeout(5000);
    const errors = [];
    pg.on("pageerror", (e) => {
      console.error(e);
      errors.push(e);
    });
    pg.on("console", (m) => {
      if (m.type() === "error") console.log(m.text());
    });
    await pg.goto(require("url").pathToFileURL(require("path").resolve(__dirname, "../index.html")).href);

    const click = (a) =>
      pg
        .locator('[data-action="' + a + '"]:visible')
        .last()
        .click();
    const fill = (k, value) => pg.locator('[data-key="' + k + '"]').fill(value);
    for (const [width, height] of [
      [1260, 760],
      [860, 610],
    ]) {
      await pg.setViewportSize({ width, height });
      const result = await pg.evaluate(() => {
        let count = 0,
          issues = [];
        for (let x = 0; x < groups.length + 2; x++)
          for (let y = 0; y < (groups[x]?.[2].length || 2); y++) {
            nav(x, y);
            count++;
            for (let el of document.querySelectorAll("header,article,section,.row,.segment button,nav"))
              if (el.scrollWidth > el.clientWidth + 2 || el.clientHeight < 1)
                issues.push([
                  x,
                  y,
                  el.className,
                  el.textContent.slice(0, 16),
                  el.scrollWidth - el.clientWidth,
                ]);
          }
        return { count, issues };
      });
      assert.equal(result.count, 30);
      assert.deepEqual(result.issues, []);
      console.log(width, height, result);
    }
    await click("nav:1:0");
    await fill("message", "页内消息");
    await pg.keyboard.press("Enter");
    assert.equal(await pg.locator("article .chat p.me").textContent(), "页内消息");
    await click("memory");
    await click("chat");
    assert.equal(await pg.locator("dialog").isVisible(), false);
    await click("nav:2:0");
    await click("set:tabs:5");
    await pg.locator('[data-lyr-toggle="mirror"]').click();
    await click("lyrDetails");
    await pg.locator('[data-lyr-offset="500"]').click();
    await click("nav:5:0");
    await click("set:tabs:2");
    for (const id of ["boss", "restore", "pause", "snap", "quick_translate"]) {
      assert.equal(await pg.locator('[data-action="record:' + id + '"]').count(), 1);
    }
    await click("record:snap");
    await pg.keyboard.press("Alt+K");
    assert.equal(await pg.evaluate(() => v.snap), "Alt+K");
    await click("record:boss");
    await pg.keyboard.press("Alt+K");
    assert.equal(await pg.evaluate(() => v.boss), undefined);
    await click("clearPluginHotkey:snap");
    assert.equal(await pg.evaluate(() => v.snap), "");
    await click("resetPluginHotkey:snap");
    assert.equal(await pg.evaluate(() => v.snap), undefined);
    await click("nav:0:0");
    await click("toggle:1.0");
    await click("set:1.5:3");
    await click("reset");
    await click("confirm");
    assert.equal(await pg.evaluate(() => v["1.0"]), 1);
    await click("set:tabs:1");
    await click("addSlot:slots");
    await click("up:5:slots");
    await click("nav:2:0");
    await click("set:tabs:1");
    for (const tab of [1, 2, 0]) {
      await click("set:dockTab:" + tab);
      assert(await pg.locator(".mapScreens .mapDock").isVisible());
      if (tab === 1) {
        await click("set:4.0.2:3");
        assert(await pg.locator(".mapDock.vertical").isVisible());
      }
    }
    await click("set:tabs:4");
    assert.equal(await pg.locator(".spectrumMap .wave i").count(), 64);
    await click("toggle:2.3");
    assert.equal(
      await pg
        .locator(".wave i")
        .first()
        .evaluate((el) => el.style.animationPlayState),
      "paused",
    );
    await click("set:2.17:1");
    assert(await pg.locator(".wave.inIsland").isVisible());
    await click("set:tabs:1");
    await click("customize");
    await click("toggle:4.0.24");
    assert.equal(await pg.evaluate(() => v["4.0.24"]), 0);
    await click("set:tabs:0");
    await click("set:look:3");
    await click("applyLook");
    assert.deepEqual(await pg.evaluate(() => [v.dockLook, v["4.0.24"], v["16.7"]]), [3, 0, 50]);
    await click("undoLook");
    assert.equal(await pg.evaluate(() => v.dockLook), 1);
    await click("editDesktop");
    const editor = pg.frameLocator("#desktopEditor");
    await editor.locator("#card-music").click({button:"right"});
    await editor.locator('[data-do="remove"]').click();
    await editor.locator('[data-do="save"]').click();
    await pg.waitForSelector("#desktopEditor", { state: "detached" });
    assert.equal(await pg.evaluate(() => v["16.13"]), 0);
    await click("editDesktop");
    await editor.locator("#card-clock").click({button:"right"});
    await editor.locator('[data-do="remove"]').click();
    await editor.locator('[data-do="cancel"]').click();
    await pg.waitForSelector("#desktopEditor", { state: "detached" });
    assert.deepEqual(await pg.evaluate(() => [v["16.13"], v.editorState[0].cards.clock.on]), [0, true]);
    await click("restoreDesktop");
    await click("confirm");
    assert.equal(await pg.evaluate(() => v["16.13"]), 1);
    await click("set:tabs:1");
    await click("addDock");
    await click("deleteDock");
    await click("confirm");
    assert.equal(await pg.evaluate(() => v["1.0"]), 1);
    await click("set:tabs:3");
    await click("toggle:3.4");
    await click("toggle:3.4");
    await fill("target", "example.exe");
    await click("addRule");
    for (let i = 1; i <= 2; i++) await click("set:task:" + i);
    await click("nav:4:0");
    await click("drawer:quota");
    await fill("secret", "mock");
    await click("connect:quota");
    await click("set:tabs:1");
    await click("drawer:mail");
    await click("connect:mail");
    assert(await pg.locator(".error").textContent());
    await fill("address", "demo@example.com");
    await fill("secret", "demo");
    await click("connect:mail");
    await fill("keywords", "demo");
    await click("set:tabs:2");
    await click("saveLeave");
    assert.equal(await pg.evaluate(() => v.mailRules.keywords), "demo");
    await fill("search", "shang");
    await click("city:1");
    await click("weatherJson");
    await click("dismiss");
    await click("nav:5:0");
    await fill("apiKey", "test");
    await click("set:tabs:1");
    await click("discardLeave");
    assert(!(await pg.evaluate(() => v.apiKey)));
    await click("newPerson");
    await fill("nickname", "Lumi");
    await click("set:editorTab:4");
    await fill("trialMessage", "hello");
    await click("send:trial");
    await click("savePerson");
    assert.equal(await pg.evaluate(() => v.people[v.person]), "Lumi");
    await click("nav:6:0");
    await click("appearance");
    await click("applyTheme");
    await click("nav:7:0");
    await click("set:tabs:1");
    await click("install:3");
    await click("plugin:3");
    await click("set:tabs:1");
    await fill("pluginName", "test");
    await click("save");
    await click("nav:1:0");
    await click("openChat");
    await pg.locator('dialog [data-key="message"]').fill("hello");
    await click("send:chat");
    await click("dismiss");
    assert.equal(await pg.locator("article .chat p.me").last().textContent(), "hello");
    assert.equal(errors.length, 0);
    console.log("PASS");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
