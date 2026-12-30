"use strict";
const el = id => document.getElementById(id);
el("theme").onclick = () => document.body.classList.toggle("dark");
let phase = 0;
const fields = ["reminder","time","todo"];
function status(message) {
  el("receipt").textContent = message;
  fields.forEach((id,i)=>el(id).disabled = phase === 2 || (phase === 1 && i < 2));
  el("execute").hidden = phase === 2;
  el("execute").textContent = phase ? "只重试待办" : "确认两步";
  for (const [index,id] of ["one","two"].entries()) {
    if (phase <= index) continue;
    const undo = document.createElement("button");
    undo.textContent = index ? "撤销待办" : "撤销提醒";
    undo.onclick = () => { el(id).textContent = "已撤销"; undo.remove(); };
    if(el(id).textContent === "已保存") el("receipt").append(undo);
  }
}
el("plan").onreset = () => {
  phase = 0;
  el("one").textContent = el("two").textContent = "待确认";
  status("");
};
el("plan").onsubmit = event => {
  event.preventDefault();
  if(phase === 2) return;
  if (!el("todo").value.trim() || !el("reminder").value.trim()) return;
  if (!phase) {
    el("one").textContent = "已保存";
    if (el("fail").checked) {
      phase = 1;
      el("two").textContent = "未保存";
      status("待办列表已更改。请核对后只重试待办。");
      return;
    }
  }
  phase = 2;
  el("two").textContent = "已保存";
  status("已完成本次操作。");
};
let count=0, day=1, allowed=1, duration=null;
function refresh() {
  const active = el("mode").selectedIndex === 0 && el("learn").checked && el("suggest").checked;
  if(!active || count<3 || duration===45) el("tip").hidden=true;
  el("basis").textContent = "第 "+day+" 天 · 默认时长 "+(duration ? duration+" 分钟":"未设置")+" · 连续选择 45 分钟 "+count+" 次";
}
el("sample").onclick=()=>{
  if(el("learn").checked && el("mode").selectedIndex===0) count++;
  if(count>=3 && day>=allowed && el("suggest").checked && el("learn").checked && el("mode").selectedIndex===0 && duration!==45) {
    el("tip").hidden=false;
    allowed=day+1;
  }
  refresh();
};
el("learn").onchange=()=>{count=0;refresh()};
el("suggest").onchange=el("mode").onchange=refresh;
el("next").onclick=()=>{day++;el("tip").hidden=true;refresh()};
el("reject").onclick=()=>{allowed=day+7;el("tip").hidden=true};
el("save").onclick=()=>{if(el("minutes").reportValidity()){duration=el("minutes").valueAsNumber||null;refresh()}};
el("adopt").onclick=()=>{duration=45;el("minutes").value=45;refresh()};
el("clear").onclick=()=>{duration=null;count=0;el("minutes").value="";refresh()};
refresh();
