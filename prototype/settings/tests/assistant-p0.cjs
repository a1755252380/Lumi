const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const fs = require("node:fs");
const root = path.resolve(__dirname, "..");
const out = path.resolve(root, "../../docs/plans/assistant/p0-design");
fs.mkdirSync(out, { recursive: true });

(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const p = await browser.newPage({ viewport: { width: 1260, height: 760 } });
    p.setDefaultTimeout(3500);
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    await p.route(/^https?:/, (route) => {
      errors.push(route.request().url());
      return route.abort();
    });
    const open = async (name) => {
      await p.goto(pathToFileURL(path.join(root, name + ".html")).href);
      await p.evaluate(() => document.fonts.ready);
    };
    const shot = (name) => p.screenshot({ path: path.join(out, name + ".png"), animations: "disabled" });
    const click = async (name) => {
      if (["任务与提醒", "允许轻语调整的功能", "操作记录"].includes(name)) await p.click("#menu");
      await p.getByRole("button", { name, exact: true }).first().click();
    };
    const see = (text) => p.locator("#stage").getByText(text, { exact: false }).first().waitFor();
    const send = async (text) => {
      await p.fill("#prompt", text);
      await p.press("#prompt", "Enter");
    };
    const count = async (n) => assert.equal(await p.locator("[data-task]").count(), n);
    await open("baseline/index");
    await p.locator('[data-action="chat"]').first().click();
    await p.locator(".chatWindow").waitFor();
    await shot("baseline-chat");
    await p.setViewportSize({ width: 1308, height: 1035 });
    await open("assistant-p0");
    await see("暂未配置 AI 模型");
    await shot("reference");
    const checkTools = async () => {
      const [left, right] = await p.locator("#tools").evaluate((tools) =>
        [".task-center", ".window-mode"].map((selector) => tools.querySelector(selector).getBoundingClientRect().toJSON()),
      );
      assert.ok(left.x + left.width < right.x && left.y === right.y);
    };
    await checkTools();
    await click("任务中心");
    await see("还没有提醒");
    await click("打开轻语");
    assert.deepEqual(await p.locator("#pane").boundingBox(), { x: 244, y: 52, width: 1040, height: 967 });
    await click("最小化");
    await click("还原轻语");
    await click("最大化");
    await click("还原");
    await click("重新检测");
    await see("仍未配置");
    await click("前往配置模型");
    await click("使用模拟模型");
    await see("想聊点什么");
    await click("搜索");
    await p.press("#query", "Escape");
    await send("20 分钟后提醒我关火");
    await see("14:20 提醒你关火");
    await click("搜索");
    await p.fill("#query", "无匹配内容");
    assert.equal(await p.locator(".mine:visible").count(), 0);
    await p.press("#query", "Escape");
    await p.locator(".mine").click({ button: "right" });
    await click("引用");
    await p.press("#prompt", "Enter");
    await count(1);
    await p.locator(".mine").first().click({ button: "right" });
    await click("撤回");
    await see("消息已撤回");
    await count(1);
    await click("轻语快捷操作");
    await click("模拟工具");
    await p.locator("#lab").waitFor();
    await p.setViewportSize({ width: 1260, height: 760 });
    for (const standalone of [true, false]) {
      await open("assistant-p0");
      if (standalone) await click("独立窗口");
      if (standalone) await shot("empty");
      await p.fill("#prompt", "第一行");
      await p.press("#prompt", "Shift+Enter");
      assert.equal(await p.inputValue("#prompt"), "第一行\n");
      await send("20 分钟后提醒我关火");
      await see("14:20 提醒你关火");
      await count(1);
      await shot(standalone ? "standalone" : "embedded");
    }
    await click("模拟工具");
    await click("+3 分钟");
    await send("再加十分钟");
    await see("14:30 提醒你关火");
    await click("+1 分钟");
    await send("放岛上");
    await click("+1 分钟");
    await click("关闭轻语");
    await click("+15 分钟");
    assert.match(await p.innerText("#island"), /10 分钟/);
    await click("下一次到期");
    await see("计时结束");
    await shot("due");
    await click("+1 分钟");
    await click("打开轻语");
    await send("五分钟后再叫我");
    await see("14:36 提醒你关火");
    await click("下一次到期");
    await p.locator("#island").getByText("完成", { exact: true }).click();
    await see("已完成");
    await click("任务与提醒");
    await count(1);
    await shot("manage");
    await open("assistant-p0");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "busy");
    await p.fill("#prompt", "20分钟后提醒我关火");
    await p.locator("#send").dblclick();
    await see("正在设置提醒");
    await click("取消提交");
    await count(0);
    for (const text of ["别设计时器", "如果我说十分钟后叫我呢", "他说‘帮我定五分钟’"]) await send(text);
    await count(0);
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "fail");
    await send("20分钟后提醒我关火");
    await see("还没设好");
    await shot("failure");
    await click("重试");
    await see("14:20 提醒你关火");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "unknown");
    await send("5分钟后提醒我交稿");
    await see("核对是否已保存");
    await click("查结果");
    await count(2);
    await click("任务与提醒");
    await click("暂停");
    await click("继续");
    await click("删除");
    await click("确认删除");
    await count(1);
    await click("轻语");
    await see("已删除");
    await open("assistant-p0");
    await click("任务与提醒");
    await see("还没有提醒");
    await click("打开轻语");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "busy");
    await send("20分钟后提醒我关火");
    // 同一提交经合并发送与重复回调重入，异参回放必须拒绝。
    assert.equal(
      await p.evaluate(() => {
        const req = pending;
        submit(req.input);
        req.finish();
        req.finish();
        commit(req);
        try {
          commit({ ...req, minutes: 30 });
        } catch (error) {
          return error.message;
        }
      }),
      "请求内容已变更",
    );
    await count(1);
    await click("查看任务");
    assert.equal(await p.locator("[data-task]:focus").count(), 1);
    await click("删除");
    await p.keyboard.press("Escape");
    await count(1);
    await click("轻语");
    await click("取消提醒");
    await see("已取消");
    await open("assistant-p0");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "many");
    await send("把它停了");
    await click("交稿 · 14:10");
    assert.equal(await p.getByText("已取消", { exact: true }).count(), 1);
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "conflict");
    await see("已在别处修改");
    await shot("conflict");
    await open("assistant-p0");
    await click("允许轻语调整的功能");
    await p.click("#allow-timer");
    await p.click("#allow-island");
    await click("轻语");
    await send("20分钟后提醒我关火");
    await see("还没设好");
    await count(0);
    await click("权限设置");
    await p.click("#allow-timer");
    await click("任务与提醒");
    await click("重试");
    await see("14:20 提醒你关火");
    await click("放岛上");
    await see("提醒已保存，灵动岛已关闭");
    await open("assistant-p0");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "offline");
    await send("20分钟后提醒我关火");
    await click("关闭轻语");
    await click("查看提醒");
    await see("宿主不可达");
    await click("放弃草稿");
    if (await p.isHidden("#lab")) await p.click("#preview");
    await p.selectOption("#scenario", "long");
    await click("深色");
    for (const [width, height] of [
      [1520, 920],
      [1420, 860],
      [1000, 650],
      [860, 610],
      [426, 636],
      [340, 460],
    ]) {
      await p.setViewportSize({ width, height });
      await checkTools();
      assert.equal(
        await p.evaluate(() =>
          [document.documentElement, document.querySelector("#stream")].every(
            (el) => el.scrollWidth <= el.clientWidth + 1,
          ),
        ),
        true,
      );
      if (width === 860) await shot("long-dark");
    }
    for (const deviceScaleFactor of [1.25, 1.5, 2]) {
      const window = await browser.newPage({ viewport: { width: 860, height: 610 }, deviceScaleFactor });
      await window.goto(p.url());
      await window.click("#preview");
      await window.selectOption("#scenario", "long");
      assert.equal(await window.evaluate(() => document.documentElement.scrollWidth), 860);
      assert.equal(await window.evaluate(() => devicePixelRatio), deviceScaleFactor);
      await window.close();
    }
    assert.deepEqual(errors, []);
    console.log("A01 A02 A03 A05 U01 • Edge passed");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
