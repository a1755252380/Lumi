const {chromium}=require("playwright-core");
const assert=require("node:assert/strict");
const url=require("node:url").pathToFileURL(require("node:path").join(__dirname,"index.html")).href;
(async()=>{
 const browser=await chromium.launch({channel:"msedge"});
 try{
 const p=await browser.newPage({viewport:{width:1280,height:800}});
 p.setDefaultTimeout(3200);
 const errors=[];
 p.on("pageerror",e=>errors.push(e.message));
 p.on("request",r=>{if(!r.url().startsWith("file:"))errors.push(r.url())});
 await p.goto(url);
 const click=op=>p.locator('[data-do="'+op+'"]:visible:not(.mini *)').first().click();
 const read=fn=>p.evaluate(fn);
 const snapshot=()=>read(()=>JSON.stringify(state));
 const save=async name=>{await p.fill("#savePlan input",name);await p.click("#savePlan button")};
 await click("layouts");
 const initial=await snapshot();
 for(let i=0;i<6;i++){
   await click("try:g"+i);
   assert(await read(()=>desk.inert&&!!trial));
   assert(await read(()=>desk.children.length===visibleIds().length));
   const overlap=await read(()=>{
     const boxes=[...desk.children].map(bounds);
     return boxes.some((a,i)=>boxes.slice(i+1).some(b=>Math.min(a.x+a.w,b.x+b.w)>Math.max(a.x,b.x)&&Math.min(a.y+a.h,b.y+b.h)>Math.max(a.y,b.y)));
   });
   assert(!overlap,"模板发生重叠 "+i);
   if(i===1&&process.env.LUMI_SCREEN)await p.screenshot({path:process.env.LUMI_SCREEN});
   await p.keyboard.press("Escape");
   assert.equal(await snapshot(),initial);
 }
 await click("try:g0");await click("try:g2");await click("apply");
 assert.deepEqual(await read(()=>visibleIds()),["clock","music"]);
 await click("undo");assert.equal(await snapshot(),initial);
 await click("wall:day");
 assert.equal(await read(()=>getComputedStyle($("card-clock")).color),"rgb(18, 40, 66)");
 await p.uncheck("#adapt");
 assert.equal(await read(()=>getComputedStyle($("card-clock")).color),"rgb(255, 255, 255)");
 await click("library");await click("add:clock");await click("duplicate");
 await p.selectOption('[data-key="zone"]',"Europe/London");
 assert(await read(()=>state.cards.clock.zone==="local"&&state.cards[selected].zone==="Europe/London"));
 await click("library");await click("add:todo");await click("duplicate");
 const task=await read(()=>selected);
 await p.locator("#card-"+task+" [data-do='check:0']").click();
 assert(await read(()=>!state.cards.todo.items[0].done&&state.cards[selected].items[0].done));
 await click("library");await click("layouts");await save("双时钟");
 assert(await read(()=>!JSON.stringify(state.plans).includes("旅行照片")));
 await click("rename:0");await save("跨时区");
 await click("try:g0");await click("apply");await click("library");await click("add:todo");
 await p.fill("#newTask","切换后添加");await p.press("#newTask","Enter");
 await click("library");await click("layouts");await click("try:p0");await click("apply");
 assert(await read(()=>visibleIds().length===6&&state.cards.todo.items[0].text==="切换后添加"));
 const primary=await snapshot();
 await click("screen:1");assert.equal(await snapshot(),initial);
 await click("try:g4");await click("apply");await click("screen:0");
 assert.equal(await snapshot(),primary);
 await click("forget:0");await click("undo");assert.equal(await snapshot(),primary);
 await click("save");await click("edit");await click("layouts");await click("screen:1");await click("wall:day");
 await click("cancel");assert.equal(await read(()=>state.wall),"pattern");
 await click("edit");await click("layouts");await click("screen:0");assert.equal(await snapshot(),primary);
 for(const width of [860,390]){
   await p.setViewportSize({width,height:760});
   await click("try:g5");await click("discard");
   assert(await read(()=>$("layouts").scrollWidth<=$("layouts").clientWidth+1));
 }
 assert.deepEqual(errors,[]);
 console.log("PASS: 6 layout previews, cancel/apply, wallpaper contrast, independent clocks and tasks, layout management, display isolation");
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
