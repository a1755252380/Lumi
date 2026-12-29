const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const url = pathToFileURL(path.resolve(__dirname, "../ai-v2.html")).href;

(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const page = await browser.newPage({ viewport: { width: 1560, height: 1020 } });
    page.setDefaultTimeout(4000);
    const errors = [];
    page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
    page.on("request", (r) => {
      if (/^https?:/.test(r.url())) errors.push(`network: ${r.url()}`);
    });

    await page.goto(url);

    // 1. 3 个视口 × 3 个标签页无水平溢出
    for (const [vp, winW, winH] of [
      ["1520x920", 1560, 1020],
      ["1260x760", 1320, 860],
      ["860x610", 900, 740],
    ]) {
      await page.setViewportSize({ width: winW, height: winH });
      await page.locator(`[data-viewport="${vp}"]`).click();
      for (const tab of ["routing", "persona", "shortcuts"]) {
        await page.locator(`#tab-${tab}`).click();
        const overflow = await page.locator("#page-content").evaluate((el) => ({
          scroll: el.scrollWidth,
          client: el.clientWidth,
        }));
        assert.ok(
          overflow.scroll <= overflow.client + 1,
          `Horizontal overflow at ${vp} tab=${tab}: scrollWidth=${overflow.scroll} clientWidth=${overflow.client}`
        );
      }
    }

    // 切回 1260x760 与 AI 调度页
    await page.setViewportSize({ width: 1320, height: 900 });
    await page.locator('[data-viewport="1260x760"]').click();
    await page.locator("#tab-routing").click();

    // 2. 主题与材质切换
    await page.locator("#btn-theme-mode").click();
    assert.ok(await page.evaluate(() => document.body.classList.contains("dark")), "Dark mode should toggle on");
    await page.selectOption("#select-surface", "obsidian");
    assert.ok(await page.evaluate(() => document.body.classList.contains("surface-obsidian")), "Surface should switch to obsidian");
    await page.selectOption("#select-surface", "paper");
    await page.locator("#btn-theme-mode").click();
    await page.selectOption("#select-surface", "glass");

    // 3. 今日用量刷新 & 场景调度切换
    const totalBefore = await page.locator("#usage-total").innerText();
    await page.locator("#btn-refresh-usage").click();
    const totalAfter = await page.locator("#usage-total").innerText();
    assert.notEqual(totalAfter, totalBefore, "Usage total should update on refresh");

    await page.selectOption("#route-bubble-refill", "m2");
    assert.equal(await page.locator("#route-bubble-refill").inputValue(), "m2");

    // 4. 插件开关即授权、测试（+100 Token）、设置
    await page.locator('[data-plugin-action="test"][data-id="starlight"]').click();
    await page.waitForTimeout(450);
    assert.ok((await page.locator('[data-plugin-id="starlight"]').innerText()).includes("100 / 200k"));

    await page.locator('[data-plugin-action="settings"][data-id="starlight"]').click();
    await page.fill("#modal-plugin-rate", "12");
    await page.locator("#btn-save-plugin").click();
    assert.ok((await page.locator('[data-plugin-id="starlight"]').innerText()).includes("12次/分"));

    await page.locator('[data-plugin-action="toggle"][data-id="starlight"]').click();
    assert.ok((await page.locator('[data-plugin-id="starlight"]').innerText()).includes("未授权"));

    await page.locator('[data-plugin-action="toggle"][data-id="overture"]').click();
    assert.ok((await page.locator('[data-plugin-id="overture"]').innerText()).includes("已授权"));

    // 5. 模型网格卡片增删改与设为默认（验证下拉同步）
    await page.locator("#btn-add-model").click();
    await page.locator('[data-select-provider="openai"]').click();
    await page.fill("#editor-apikey", "demo-openai-key");
    await page.locator("#btn-save-model").click();
    assert.equal(await page.locator("#configured-models-list .model-card").count(), 4);
    assert.ok((await page.locator("#route-bubble-refill").innerText()).includes("OpenAI"));

    const addedCard = page.locator("#configured-models-list .model-card").nth(3);
    await addedCard.locator('[data-model-action="default"]').click();
    assert.ok((await addedCard.innerText()).includes("默认"));
    await addedCard.locator(".model-toggle").click();
    assert.equal(await page.locator(".model-card.is-default").count(), 0);
    await addedCard.locator(".model-toggle").click();
    await addedCard.locator('[data-model-action="delete"]').click();
    assert.equal(await page.locator("#configured-models-list .model-card").count(), 3);

    // 6. 人格切换与新建
    await page.locator("#tab-persona").click();
    await page.locator('[data-persona-id="midnight"]').click();
    assert.equal(await page.locator("#active-persona-name").innerText(), "小夜");

    await page.locator("#btn-new-persona").click();
    await page.fill("#new-persona-name", "温柔学姐");
    await page.fill("#new-persona-tags", "治愈 倾听");
    await page.locator("#btn-create-persona").click();
    assert.equal(await page.locator("#active-persona-name").innerText(), "温柔学姐");
    assert.equal(await page.locator("#persona-grid .persona-card").count(), 6);

    // 7. 快捷键录制与恢复默认
    await page.locator("#tab-shortcuts").click();
    await page.locator('[data-shortcut-action="record"][data-id="open_chat"]').click();
    await page.keyboard.down("Control");
    await page.keyboard.press("k");
    await page.keyboard.up("Control");
    assert.ok((await page.locator('[data-shortcut-id="open_chat"]').innerText()).includes("Ctrl"));

    await page.locator("#btn-reset-shortcuts").click();
    assert.ok((await page.locator('[data-shortcut-id="open_chat"]').innerText()).includes("Alt"));

    assert.deepEqual(errors, [], `Unexpected errors: ${errors.join("; ")}`);
    console.log("ai-v2.cjs PASSED");
  } finally {
    await browser.close();
  }
})();
