const assert = require("node:assert/strict");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const {chromium} = require("playwright-core");

(async () => {
  const browser = await chromium.launch({channel:"msedge"});
  try {
    for (const [width,height] of [[860,610],[1420,860]]) {
      const page = await browser.newPage({viewport:{width,height}});
      const errors = [];
      page.on("pageerror", e => errors.push(e.message));
      page.setDefaultTimeout(3000);
      await page.goto(pathToFileURL(path.resolve(__dirname,"../controls-v2/index.html")).href);
      const press = key => page.keyboard.press(key);
      await page.click(".group button");
      await press("ArrowRight");
      assert.equal(await page.textContent(".group :focus"), "亚克力");
      await press("Home");
      await press("Tab");
      assert.equal(await page.textContent(".group :focus"), "亚克力");
      assert.equal(await page.textContent('.group [aria-pressed="true"]'), "透明");
      await press("Tab");
      await press("Enter");
      await press("ArrowDown");
      assert.equal(await page.textContent("#options :focus"), "显示器 3");
      await press("End");
      assert.equal(await page.textContent("#options :focus"), "显示器 11");
      await press("Escape");
      assert.equal(await page.textContent("#source"), "主屏幕");
      await press("Tab");
      assert(await page.isVisible("#hint"));
      await press("Escape");
      assert(await page.isHidden("#hint"));
      await page.click("[role=switch]");
      assert(await page.isDisabled('[aria-label="最大化时切换材质"]'));
      await page.click("#dark");
      await page.selectOption("#palette","#4cc38a");
      if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"controls-"+width+".png")});
      await page.click("nav button");
      await press("ArrowRight");
      await page.click("#reset");
      await page.click("#end");
      assert(await page.evaluate(()=>document.querySelector("#content").scrollTop>0));
      await press("Escape");
      await page.click("#load");
      assert(await page.evaluate(()=>document.querySelector("#busy").matches(":modal")));
      await press("Escape");
      assert.equal(await page.evaluate(()=>document.activeElement.id),"load");
      await page.click("#local");
      assert(await page.evaluate(()=>{
        const mask=document.querySelector("#localMask");
        const row=document.querySelector("#localRow").getBoundingClientRect();
        const box=mask.getBoundingClientRect();
        return box.width===row.width && box.height>=row.height-1 &&
          mask.querySelectorAll(".blink-loader span").length===4 &&
          mask.getAnimations({subtree:true}).length===(matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 4);
      }));
      await page.click("#notify");
      assert.equal(await page.getAttribute("#local","aria-busy"), "true");
      await page.click("#local");
      await page.click("#notify");
      assert(await page.isHidden("#localMask"));
      await page.waitForSelector("output:empty",{state:"attached",timeout:4000});
      await page.goto(pathToFileURL(path.resolve(__dirname,"../index.html")).href);
      await page.evaluate(()=>nav(4,0));
      await page.click('.rings [data-action="refreshQuota:0"]');
      assert.equal(await page.locator(".quota .loading-mask").count(),2);
      assert.equal(await page.locator(".rings section:not([aria-busy])").count(),1);
      await page.click('.rings [data-action="refreshQuota:1"]');
      assert.equal(await page.locator(".quota .loading-mask").count(),4);
      await page.waitForSelector(".quota .loading-mask",{state:"detached",timeout:4000});
      assert.equal(await page.locator(".quota [inert]").count(),0);
      assert.deepEqual(errors,[]);
      console.log("PASS",width,height);
      await page.close();
    }
  } finally { await browser.close(); }
})();