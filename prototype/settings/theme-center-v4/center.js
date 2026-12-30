const $=s=>document.querySelector(s);
const defaults=[true,true,true,true,true,true,false,false];
let scope=defaults.slice(),selected=0,mode="showcase",fixed=null,compare=false;
let current=preset(3), previous=null, adjusted=null, editing=null, timer, drag;
const drafts=new Map();
const pressed=(el,v)=>el.setAttribute("aria-pressed",v);
const clone=state=>structuredClone(state);
function notify(text){
  clearTimeout(timer);
  $("output").textContent=text;
  $("output").hidden=false;
  timer=setTimeout(()=>$("output").hidden=true,2300);
}
document.addEventListener("visibilitychange",()=>{
  clearTimeout(timer);
  $("output").hidden=true;
});
document.querySelectorAll("[data-icon]").forEach(i=>i.innerHTML=icon(i.dataset.icon));
$("nav").innerHTML=themes.map(([name,material],i)=>'<button data-index="'+i+'"><img src="'+i+'.webp" alt=""><span><b>'+name+'</b><small>'+material+'</small></span><span class="applied" title="当前已应用" aria-label="当前已应用">'+icon("check",13)+'</span></button>').join("");

// 同一个计算结果用于按范围预览、确认和撤销。布局与组件样式互不隐式开启。
function projected(){
  const next=clone(current),theme=preset(selected);
  for(let i=0;i<8;i++)if(scope[i])next.parts[i]=selected;
  if(scope[6]){
    next.slots=clone(adjusted?.slots||theme.slots);
    next.parts[6]=adjusted?.layout??selected;
  }
  if(scope[7])next.hidden=theme.hidden;
  return next;
}
function render(){
  const t=themes[selected], rec=mode==="showcase", edit=!!editing;
  const state=editing||(compare?current:rec?preset(selected):projected());
  const wall=fixed??(rec&&!compare&&!edit?selected:3);
  const [app,,dock,widget]=state.parts;
  const label=compare?"当前桌面":edit?"调整布局":rec?"推荐桌面":"应用预览";
  document.querySelectorAll("nav button").forEach((el,i)=>{
    pressed(el,selected===i);
    el.querySelector(".applied").hidden=!current.parts.slice(0,6).every(v=>v===i);
    el.disabled=edit;
  });
  $("#name").textContent=t[0];
  $("#desc").textContent=edit?"拖动组件或使用方向键微调。完成后可预览，应用时才生效。":t[2];
  $("#scene").innerHTML=drawDesktop(state,wall);
  $("#scene").classList.toggle("editing",edit);
  $("#scene").setAttribute("role",edit?"group":"img");
  $("#scene").setAttribute("aria-label",label+"，"+themes[widget][1]+"，"+state.slots.map(([k])=>names[k]).join("、")+"，"+(state.hidden?"隐藏图标":"显示图标"));
  if(edit)document.querySelectorAll(".tile").forEach((el,j)=>{
    el.tabIndex=0;el.setAttribute("aria-label",names[state.slots[j][0]]+"，方向键移动");
  });
  $("#stamp").hidden=!compare&&fixed===null;
  $("#stamp").textContent=compare?"当前桌面":"已固定壁纸";
  $("#parts").innerHTML=[["layers",themes[dock][1]+" Dock"],...state.slots.map(([k])=>[glyphs[k],k<2?themes[widget][4+k]:names[k]])]
    .map(([g,s])=>"<span>"+icon(g,16)+s+"</span>").join("");
  $("#undo").disabled=!previous||edit;
  $("#apply").disabled=compare||(!edit&&(!scope.some(Boolean)||JSON.stringify(projected())===JSON.stringify(current)));
  $("#apply").textContent=edit?"完成调整":"应用主题";
  $("#useLayout").checked=scope[6];
  $("#layout").lastChild.textContent=adjusted?"套用调整后的布局":"套用推荐布局";
  $("#count").textContent=scope.filter(Boolean).length+" / 8";
  $("#edit").innerHTML=edit?"放弃调整":icon("move")+"调整布局";
  $("#scope").disabled=$("#useLayout").disabled=$("#compare").disabled=edit;
  $("#edit").disabled=compare;
  $("#restore").hidden=!adjusted||edit||compare;
  $("#showcase").disabled=$("#preview").disabled=edit;
  pressed($("#showcase"),rec&&!compare);pressed($("#preview"),!rec&&!compare);
  pressed($("#wall"),fixed!==null);pressed($("#compare"),compare);
  const note=scope[6]?"替换当前组件组合、尺寸和位置":"保留当前组件和布局";
  const appLabel=scope[0]?"设置中心配色为"+labels(app)[0].replace(" · "," / "):"保留设置中心配色";
  const iconsLabel=scope[7]?"，"+labels(selected)[7]:"";
  $("#note").textContent=edit?"本次仅调整样张中的组件位置。":compare?"正在查看已应用的模拟桌面，再按对比键返回。":
    !scope.some(Boolean)?"尚未选择应用范围。":(rec?"推荐图展示完整方案。":"正在预览勾选后的效果。")+"应用时"+note+iconsLabel+"，"+appLabel+"。壁纸仅供示意。";
}
function setMode(value){mode=value;compare=false;render()}
function choose(i){
  if(editing)return;
  if(i!==selected){selected=i;adjusted=drafts.get(i)??null}
  setMode("showcase");
}
$("nav").onclick=e=>{
  const el=e.target.closest("button");
  if(el)choose(+el.dataset.index);
};
$("nav").onkeydown=e=>{
  const dir={ArrowDown:1,ArrowRight:1,ArrowUp:-1,ArrowLeft:-1}[e.key];
  if(!dir)return;
  e.preventDefault();choose((selected+dir+8)%8);$("nav").children[selected].focus();
};
$("#dark").onclick=()=>{
  const on=document.documentElement.classList.toggle("dark");
  $("#dark").innerHTML=icon(on?"weather_sun":"moon");
  pressed($("#dark"),on);
};
$("#showcase").onclick=()=>setMode("showcase");
$("#preview").onclick=()=>setMode("preview");
$("#wall").onclick=()=>{
  fixed=fixed===null?(mode==="showcase"&&!compare&&!editing?selected:3):null;
  render();
};
$("#compare").onclick=()=>{compare=!compare;render()};
function zoom(){
  const on=document.body.classList.toggle("zoom");
  const label=on?"退出放大":"放大预览";
  $("#expand").innerHTML=icon(on?"close":"expand");
  $("#expand").setAttribute("aria-label",label);$("#expand").title=label;
  document.querySelectorAll("header,aside,section > :not(#viewer)").forEach(el=>el.inert=on);
  $("#expand").focus({preventScroll:true});
}
$("#expand").onclick=zoom;
$("#useLayout").onchange=e=>{scope[6]=e.target.checked;setMode("preview")};
$("#restore").onclick=()=>{
  drafts.delete(selected);adjusted=null;
  setMode(scope[6]?"preview":"showcase");
};
function fillOptions(flags){
  const info=labels(selected);
  $("#options").innerHTML=groupNames.map((s,i)=>'<label><input type="checkbox" '+(flags[i]?"checked":"")+'>'+s+'<span class="space"></span><small>'+(i===6&&adjusted?"已调整位置":info[i])+'</small></label>').join("");
}
$("#scope").onclick=()=>{fillOptions(scope);$("#sheet").showModal()};
$("#defaults").onclick=()=>fillOptions(defaults);
$("#cancel").onclick=()=>$("#sheet").close();
$("#done").onclick=()=>{
  scope=Array.from(document.querySelectorAll("#options input"),el=>el.checked);
  $("#sheet").close();setMode("preview");
};
$("#undo").onclick=()=>{
  current=previous;previous=null;compare=true;render();notify("已还原上次应用前的桌面");
};
$("#apply").onclick=()=>{
  if(editing){
    adjusted={slots:editing.slots,layout:editing.parts[6]};
    drafts.set(selected,adjusted);
    editing=null;scope[6]=true;
    setMode("preview");notify("位置已更新，等待应用");return;
  }
  previous=current;current=projected();setMode("preview");notify("已在原型中应用，可撤销");
};
$("#edit").onclick=()=>{
  if(editing){editing=null;render();return}
  editing=mode==="showcase"?preset(selected):projected();
  render();$(".tile").focus({preventScroll:true});
};
function move(el,x,y){
  const area=$("#scene").getBoundingClientRect(),r=el.getBoundingClientRect();
  const bound=(v,min,max)=>Math.max(min,Math.min(max,v));
  const slot=editing.slots[+el.dataset.slot];
  const dx=r.width*50/area.width,dy=r.height*50/area.height;
  slot[1]=bound(x,dx,100-dx);slot[2]=bound(y,dy,100-dy);
  el.style.left=slot[1]+"%";el.style.top=slot[2]+"%";
}
$("#scene").onpointerdown=e=>{
  const el=e.target.closest(".tile");if(!editing||!el||!e.isPrimary)return;
  const [,x,y]=editing.slots[+el.dataset.slot];
  drag={x,y,startX:e.clientX,startY:e.clientY,el};el.setPointerCapture(e.pointerId);
};
$("#scene").onpointermove=e=>{
  if(!editing||!drag||!drag.el.hasPointerCapture(e.pointerId))return;
  const area=$("#scene").getBoundingClientRect();
  move(drag.el,drag.x+(e.clientX-drag.startX)*100/area.width,drag.y+(e.clientY-drag.startY)*100/area.height);
};
$("#scene").onlostpointercapture=()=>drag=null;
document.onkeydown=e=>{
  if($("#sheet").open)return;
  if(e.key==="Escape"){
    if(document.body.classList.contains("zoom"))zoom();
    else if(editing)$("#edit").click();
    else if(compare)$("#compare").click();
  }
  if(!editing||!e.target.matches(".tile")||!e.key.startsWith("Arrow"))return;
  const [,x,y]=editing.slots[+e.target.dataset.slot];
  e.preventDefault();
  move(e.target,x+(e.key==="ArrowRight")-(e.key==="ArrowLeft"),y+(e.key==="ArrowDown")-(e.key==="ArrowUp"));
};
render();
