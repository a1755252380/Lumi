const {chromium} = require("playwright-core");
const assert = require("node:assert/strict");
const path = require("node:path");
const fs = require("node:fs");
const out = path.resolve(__dirname,"../../../docs/plans/onboarding");
fs.mkdirSync(out,{recursive:true});
(async()=>{
  const browser = await chromium.launch({channel:"msedge"});
  try {
    const page = await browser.newPage({offline:true});
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    page.on("request",r=>{if(!r.url().startsWith("file:")) errors.push(r.url());});
    page.setDefaultTimeout(3000);
    for(const [width,height] of [[960,640],[860,610],[390,720]]) {
      const shot=async name=>{
        await page.waitForTimeout(520);
        assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),name);
        if(width===960) await page.screenshot({path:path.join(out,name+".png")});
      };
      await page.setViewportSize({width,height});
      await page.emulateMedia({colorScheme:width===860?"dark":"light",reducedMotion:width===390?"reduce":"no-preference"});
      await page.goto(require("node:url").pathToFileURL(path.join(__dirname,"index.html")).href);
      await page.waitForTimeout(1200);
      await shot("01");
      await page.click("#next");
      await page.hover("#head");
      await page.click("#tabs button:nth-child(2)");
      assert.equal(await page.locator(".done").count(),2);
      await shot("02");
      await page.hover("#next");
      await page.waitForSelector("#panel",{state:"hidden"});
      await page.click("#next");
      await page.click("#tray",{button:"right"});
      await shot("03");
      await page.click("#settings");
      await page.waitForSelector("#mini");
      await page.click("#next");
      await shot("04");
      for(const card of await page.locator(".grid button").all()){
        const label=await card.locator("strong").innerText();
        await card.click();
        assert.equal(await page.innerText("h1"),label);
        const hints=new Set();
        for(const option of await page.locator("#options button").all()){
          await option.click();
          assert.equal(await option.getAttribute("aria-pressed"),"true");
          hints.add(await page.innerText("#explain"));
        }
        assert.equal(hints.size,3);
        await shot("trial-"+label);
        await page.click("#return");
        await card.click();
        assert.equal(await page.getAttribute("#scene","data-variant"),"2");
        await page.click("#return");
      }
      await page.click("#theme");
      await shot("theme");
      await page.click("#next");
      await page.waitForSelector(".home .bubble");
      await page.click("#again");
      await page.click("#skip");
      await page.waitForSelector(".home.skip");
      assert.deepEqual(errors,[]);
      console.log("PASS",width);
    }
  } finally { await browser.close(); }
})();
