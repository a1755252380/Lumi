const assert = require("node:assert/strict");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const {chromium} = require("playwright-core");

(async () => {
  const browser = await chromium.launch({channel:"msedge"});
  try {
    const page = await browser.newPage({offline:true, viewport:{width:860,height:610}});
    const errors = [];
    page.on("pageerror", err => errors.push(err.message));
    page.on("requestfailed", req => errors.push(req.url()));
    page.on("request", req => { if (/^https?:/.test(req.url())) errors.push(req.url()); });
    page.setDefaultTimeout(7000);
    await page.goto(pathToFileURL(path.resolve(__dirname,"../index.html")).href);
    const click = action => page.locator('[data-action="' + action + '"]:visible').last().click();
    const fill = (key, text) => page.locator('[data-key="' + key + '"]').fill(text);

    await click("nav:5:0");
    await click("toggle:allow0");
    await click("policy:0");
    await fill("policyLimit", "100");
    await click("commitPolicy:0");
    await click("simulate:0");
    await click("simulate:0");
    assert.equal(await page.evaluate(() => v.policies[0].used), 100);
    await click("toggle:allow0");
    assert(await page.locator('[data-action="simulate:0"]').isDisabled());

    await click("set:tabs:1");
    await click("history");
    await fill("historyName", "小林");
    await click("samplePersona");
    const sampling = page.frameLocator("#sampling");
    await sampling.locator("#start").click();
    await sampling.locator("#pause").click();
    await page.waitForFunction(() => v.sampleProgress?.stage === "work");
    await click("dismiss");
    await click("resumeSampling");
    await sampling.getByText("继续分析").click();
    await sampling.getByText("编辑人格草稿").click({timeout:20000});
    assert((await page.locator('[data-key="speech"]').inputValue()).length > 0);
    await click("savePerson");
    await click("archive");
    await fill("newMemory","周末散步");
    await click("keepMemory");
    await fill("addressCorrection","小雨");
    await click("correctAddress");
    await click("dropMemory:0");
    await click("confirm");
    await click("restorePerson:0");
    await click("confirm");
    assert.deepEqual(await page.evaluate(() => v["person"+v.person].memories), []);
    await click("dismiss");
    await click("exportPerson");
    assert.doesNotMatch(await page.locator("dialog pre").textContent(), /memories|versions|周末散步/);
    await click("dismiss");

    await click("nav:4:0");
    await click("set:tabs:3");
    const daily = page.frameLocator("#dailyTools");
    await daily.locator("#todo-text-input").fill("周末看展");
    await daily.locator("#todo-add-form button").click();
    await page.waitForFunction(() => v.daily.todos.some(item => item.text === "周末看展"));
    await daily.locator('[data-kind="todo"]').click();
    await page.frameLocator("#desktopEditor").locator("#newTask").waitFor();
    await page.frameLocator("#desktopEditor").locator('[data-do="cancel"]').click();
    await page.waitForSelector("#desktopEditor",{state:"detached"});
    await click("nav:2:0");
    await click("editDesktop");
    const editor = page.frameLocator("#desktopEditor");
    await editor.locator("#card-todo").waitFor();
    await page.waitForFunction(() => !!document.querySelector("#desktopEditor"));
    await editor.locator('[data-do="save"]').click();
    await page.waitForSelector("#desktopEditor",{state:"detached"});
    assert.equal(await page.evaluate(() => v.editorState[0].cards.todo.items.at(-1).text), "周末看展");
    await click("nav:6:0");
    await click("set:finishDraft:4");
    await click("nav:2:0");
    await click("saveFinishLeave");
    assert.equal(await page.getAttribute("body","data-finish"),"paper");
    await click("set:look:7");
    await click("applyLook");
    assert.equal(await page.getAttribute("body","data-finish"),"paper");
    await click("undoLook");
    await page.goto(pathToFileURL(path.resolve(__dirname, "../chat-v2.html")).href);
    await page.click("#info");
    await page.click("#island");
    await page.click('[data-edit="me"]');
    await page.setInputFiles("#photo input", {
      name: "avatar.png", mimeType: "image/png", buffer: await page.screenshot(),
    });
    await page.waitForSelector("#profile .photo");
    await page.click('[data-edit="me"]');
    await page.click("#reset");
    assert.equal(await page.locator(".photo").count(), 0);
    await page.click("#done");
    await page.click("#picker");
    assert.equal(await page.locator("#emoji button").count(), 110);
    await page.click('#emoji button[title="捂脸"]');
    await page.press("textarea", "Enter");
    assert.equal(await page.locator("article:last-child .icon").getAttribute("title"), "捂脸");
    for (const width of [360, 1150]) {
      await page.setViewportSize({width, height: 790});
      const gaps = await page.locator("article.mine").evaluateAll(rows => rows.map(row =>
        row.querySelector(".avatar").getBoundingClientRect().left - row.querySelector("p").getBoundingClientRect().right));
      assert(gaps.length >= 2 && gaps.every(gap => gap === 9));
    }
    assert.deepEqual(errors, []);
    console.log("PASS permissions, sampling, archive, daily/studio, material, undo and chat");
  } finally {
    await browser.close();
  }
})();
