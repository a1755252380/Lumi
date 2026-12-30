const {chromium} = require("playwright-core");
const {pathToFileURL} = require("node:url");
const path = require("node:path");
const assert = require("node:assert/strict");
(async()=>{
  const browser = await chromium.launch({channel:"msedge"});
  try {
    for(const width of [420,1100]){
      const p=await browser.newPage({viewport:{width,height:850},reducedMotion:"reduce",deviceScaleFactor:width===420?1.5:1});
      p.setDefaultTimeout(3500);
      const errors=[];
      p.on("pageerror",e=>errors.push(e));
      await p.goto(pathToFileURL(path.join(__dirname,"../assistant-p15.html")).href);
      if(width===420) await p.click("#theme");
      assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
      await p.fill("#todo","取快递");
      await p.click("#execute");
      assert.equal(await p.textContent("#two"),"未保存");
      assert(await p.isDisabled("#reminder"));
      await p.click("#execute");
      assert.equal(await p.textContent("#two"),"已保存");
      assert.equal(await p.locator("#receipt button").count(),2);
      await p.click("#receipt button");
      assert.equal(await p.textContent("#one"),"已撤销");
      for(const id of ["learn","suggest"]) {assert(!(await p.isChecked("#"+id)));await p.check("#"+id)}
      for(let i=0;i<3;i++) await p.click("#sample");
      assert(await p.isVisible("#tip"));
      await p.click("#reject");
      for(let i=0;i<7;i++){assert(await p.isHidden("#tip")); await p.click("#next");await p.click("#sample")}
      await p.click("#adopt");
      assert.equal(await p.inputValue("#minutes"),"45");
      await p.uncheck("#learn");
      assert.equal(await p.inputValue("#minutes"),"45");
      await p.click("#clear");
      assert.equal(await p.inputValue("#minutes"),"");
      await p.check("#learn");
      await p.click("#next");
      for(let i=1;i<=5;i++){
        await p.selectOption("#mode",{index:i});
        for(let n=0;n<3;n++) await p.click("#sample");
        assert(await p.isHidden("#tip"));
      }
      await p.selectOption("#mode",{index:0});
      await p.uncheck("#suggest");
      for(let n=0;n<3;n++) await p.click("#sample");
      assert(await p.isHidden("#tip"));
      await p.check("#suggest");
      assert(await p.isHidden("#tip"));
      await p.click("#sample");
      assert(await p.isVisible("#tip"));
      await p.uncheck("#suggest");
      assert(await p.isHidden("#tip"));
      assert.deepEqual(errors,[]);
      await p.close();
    }
    console.log("P15–17 passed");
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
