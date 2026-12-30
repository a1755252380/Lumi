// 直接打开离线页面，不启动服务器。传 --shots 时生成本地评审图。
const assert=require("node:assert/strict");
const path=require("node:path");
const fs=require("node:fs");
const {pathToFileURL}=require("node:url");
const {chromium}=require("playwright-core");
const url=pathToFileURL(path.join(__dirname,"index.html")).href;
const shots=process.argv.includes("--shots");
const dir=path.resolve(__dirname,"../../../docs/plans/themes/2026-12-31-v4");
async function review(page){
  fs.mkdirSync(dir,{recursive:true});
  await page.setViewportSize({width:1260,height:760});
  await page.reload();
  await page.screenshot({path:path.join(dir,"center.png")});
  await page.setViewportSize({width:1640,height:2070});
  const cards=await page.evaluate(()=>themes.map(([name,surface],i)=>
    '<section><h2>'+name+'<small>'+surface+'</small></h2><iframe title="'+name+'" src="index.html"></iframe></section>').join(""));
  await page.evaluate(html=>{
    document.body.innerHTML='<style>body{display:grid;grid-template-columns:1fr 1fr;gap:24px 28px;padding:28px;background:#eef0f5}section{width:auto;padding:0;margin:0}h2{display:flex;align-items:center;gap:16px;font-size:22px;margin:0 0 10px}small{font-size:15px}iframe{width:100%;display:block;aspect-ratio:16/9;border:0;border-radius:14px}</style>'+html;
  },cards);
  await page.frameLocator("iframe").last().locator("#scene .tile").first().waitFor();
  for(const [index,frame] of page.frames().slice(1).entries()){
    await frame.locator(".tile").first().waitFor();
    await frame.evaluate(async i=>{
      choose(i);
      const scene=document.querySelector("#scene");
      document.body.replaceChildren(scene);
      scene.style.height="100vh";
      await scene.querySelector("img").decode();
    },index);
  }
  await page.screenshot({path:path.join(dir,"themes.png"),fullPage:true});
}
(async()=>{
  const browser=await chromium.launch({channel:"msedge"});
  try{
    const p=await browser.newPage({offline:true,reducedMotion:"reduce"});
    const errors=[];
    p.on("pageerror",e=>errors.push(e.message));
    p.on("requestfailed",r=>errors.push(r.url()));
    p.on("request",r=>{if(!r.url().startsWith("file:"))errors.push(r.url())});
    p.setDefaultTimeout(5000);
    await p.goto(url);
    const click=s=>p.locator(s).click();
    assert.equal(await p.locator("nav button").count(),8);
    for(const [width,height] of [[1520,920],[1260,760],[860,610],[768,850],[390,844]]){
      await p.setViewportSize({width,height});
      const issues=await p.evaluate(()=>{
        const bad=[];
        for(let i=0;i<8;i++)for(let j=0;j<8;j++){
          current=preset(i);selected=j;setMode("preview");
          const area=$("#scene").getBoundingClientRect();
          const rects=Array.from(document.querySelectorAll(".tile,.island,.dock,.tools"),el=>el.getBoundingClientRect());
          rects.forEach((a,u)=>{
            if(a.x<area.x-.5||a.y<area.y-.5||a.right>area.right+.5||a.bottom>area.bottom+.5)bad.push([i,j,u,"clip"]);
            for(const [v,b] of rects.entries()){
              if(v>u&&a.x<b.right&&a.right>b.x&&a.bottom>b.y&&a.y<b.bottom)bad.push([i,j,u,v]);
            }
          });
          if(document.documentElement.scrollWidth>innerWidth)bad.push([i,j,"scroll"]);
          if(innerWidth>820&&$("#apply").getBoundingClientRect().bottom>innerHeight)bad.push([i,j,"apply"]);
        }
        return bad;
      });
      assert.equal(issues.length,0,width+" "+JSON.stringify(issues.slice(0,10)));
    }
    await p.setViewportSize({width:1260,height:760});await p.reload();
    await click("#wall");await click("nav button:nth-child(6)");
    assert.equal(await p.getAttribute(".wallpaper","src"),"0.webp");
    await click("#wall");await click("#preview");
    assert.equal(await p.locator(".k4").count(),1);
    await click("#useLayout");assert.equal(await p.locator(".k6").count(),1);
    await click("#scope");await p.locator("#options input").nth(3).uncheck();await click("#done");
    assert.equal(await p.locator(".k6.t3").count(),1);
    await click("#scope");await click("#defaults");await click("#cancel");
    assert.equal(await p.isChecked("#useLayout"),true);
    await click("#edit");await p.keyboard.press("ArrowRight");await click("#apply");
    assert.equal(await p.evaluate(()=>projected().slots[0][1]),21);
    await click("#apply");assert.equal(await p.evaluate(()=>current.slots[0][1]),21);
    await click("#undo");assert.equal(await p.evaluate(()=>current.parts[6]),3);
    await click("#compare");await click("#dark");await click("#expand");await p.keyboard.press("Escape");
    assert.equal(await p.locator("body.zoom").count(),0);
    await click("#scope");await p.locator("#options input").evaluateAll(list=>list.forEach(el=>el.checked=false));await click("#done");
    assert(await p.isDisabled("#apply"));
    if(shots)await review(p);
    assert.deepEqual(errors,[]);
    console.log("PASS 8 themes × 8 layouts × 5 sizes, scope, edit, undo, compare, offline");
  }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
