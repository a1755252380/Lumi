// 布局仅引用本屏的实例，切换时不复制或覆盖任务、日期、城市等内容。
const kind = id => id.split("-")[0];
let sequence=0, layoutOpen=false, trial=null, display=0;
const displayNames=["主屏","副屏"];
const wallpapers={dusk:"暮色",day:"晨雾",night:"深夜",pattern:"纹理"};
const fields=["x","y","size","scale","mat","opacity","locked"];
const gallery=[
 ["极简","day",[["clock",.5,.25,2],["weather",.5,.78,0]]],
 ["工作","dusk",[["clock",.24,.22,1],["calendar",.76,.25,1],["days",.24,.76,1],["todo",.76,.76,1]]],
 ["音乐","night",[["clock",.5,.2,0],["music",.5,.68,2]]],
 ["游戏","night",[["stats",.22,.25,2],["battery",.78,.22,1]]],
 ["专注","pattern",[["clock",.5,.23,1],["todo",.5,.75,2]]],
 ["陪伴","dusk",[["weather",.24,.24,1],["friend",.76,.74,2]]]
].map(([name,wall,items])=>({name,wall,adapt:true,global:"glass",positions:Object.fromEntries(items.map(([id,x,y,size])=>[id,{x,y,size,scale:100,mat:id==="clock"?"bare":"follow",opacity:80}]))}));
function instanceName(id){
  return types[kind(id)][0]+(id.includes("-")?" · "+id.split("-")[1]:"");
}
function visibleIds(type){
  return Object.keys(state.cards).filter(id=>state.cards[id].on&&(!type||kind(id)===type));
}
function duplicate(id){
  const clone=structuredClone(state.cards[id]);
  clone.locked=false;
  clone.on=false;
  const key=kind(id)+"-"+(++sequence);
  add(key,undefined,clone);
}
function snapshot(name){
  return {name,wall:state.wall,adapt:state.adapt,global:state.global,
    positions:Object.fromEntries(visibleIds().map(id=>[id,Object.fromEntries(fields.map(k=>[k,state.cards[id][k]]))]))};
}
function showPlan(key){
  const plan=key.startsWith("g")?gallery[+key.slice(1)]:state.plans[+key.slice(1)];
  if(!plan)return;
  trial??={before:state};
  trial.key=key;
  state=structuredClone(trial.before);
  for(const [id,c] of Object.entries(state.cards)){
    c.on=Object.hasOwn(plan.positions,id);
    if(c.on) Object.assign(c,plan.positions[id]);
  }
  for(const k of ["wall","adapt","global"])state[k]=plan[k];
  $("trialName").textContent="预览 · "+plan.name;
  render();
}
function closeTrial(apply){
  if(!trial)return;
  if(apply)record(trial.before);
  else state=trial.before;
  trial=null;
  render();
  if(apply)toast("已应用到"+displayNames[display]+" · 可撤销");
}
function drawLayouts(){
  const panel=$("layouts"),scroll=panel.scrollTop;
  const preview=(p,key)=>{
    const shapes=Object.values(p.positions).map(c=>'<i style="left:'+c.x*100+'%;top:'+c.y*100+'%;width:'+[18,26,32][c.size]+'%"></i>').join("");
    return '<button class="plan '+(trial?.key===key?'active':'')+'" data-do="try:'+key+'"><span class="map '+p.wall+'">'+shapes+'</span><b>'+esc(p.name)+'</b>'+sub(Object.keys(p.positions).length+' 项 · '+wallpapers[p.wall])+'</button>';
  };
  panel.innerHTML=row('<h1>桌面布局</h1>',btn("library","返回组件"))+
    '<div class="switcher">'+displayNames.map((n,i)=>'<button data-do="screen:'+i+'" class="'+(i===display?'primary':'')+'">'+n+'</button>').join("")+'</div>'+
    '<h2>官方方案</h2><div class="gallery">'+gallery.map((p,i)=>preview(p,"g"+i)).join("")+'</div>'+
    '<h2>模拟壁纸</h2><div class="walls">'+Object.entries(wallpapers).map(([k,n])=>'<button class="'+(k===state.wall?'active':'')+'" data-do="wall:'+k+'">'+n+'</button>').join("")+'</div>'+
    '<label class="row">自动增强文字对比度<input id="adapt" type="checkbox" '+(state.adapt?'checked':'')+'></label>'+
    '<h2>我的布局</h2><form id="savePlan"><input aria-label="布局名称" required maxlength="24" placeholder="输入布局名称"><button class="primary">另存为</button></form>'+
    state.plans.map((p,i)=>'<div class="personal">'+preview(p,"p"+i)+btn("rename:"+i,"改名")+btn("forget:"+i,"删除")+'</div>').join("")+
    '<p>点方案预览。只调整当前屏的摆放与外观，保留个人内容。完成后保留在本页，刷新清空。</p>';
  panel.querySelectorAll("button:not(.plan),input").forEach(el=>el.disabled=!!trial);
  panel.scrollTop=scroll;
}
function manageLayout(op,arg){
  switch(op){
    case "layouts":layoutOpen=true;selected="";render();break;
    case "screen":if(+arg!==display){[state,other.state]=[other.state,state];
[saved,other.saved]=[other.saved,saved];
[undo,other.undo]=[other.undo,undo];
[redo,other.redo]=[other.redo,redo];
display=+arg;selected="";render()}break;
    case "wall":modify(()=>state.wall=arg);break;
    case "try":showPlan(arg);break;
    case "apply":closeTrial(true);break;
    case "discard":closeTrial(false);break;
    case "duplicate":duplicate(selected);break;
    case "locate":choose(arg);break;
    case "forget":modify(()=>state.plans.splice(+arg,1));toast("布局已移除 · 可撤销");break;
    case "rename":{
      const form=$("savePlan");
      form.dataset.index=arg;
      form.querySelector("button").textContent="确认改名";
      const input=form.querySelector("input");
      input.value=state.plans[+arg].name;
      input.select();input.focus();
      break;
    }
    default:return false;
  }
  return true;
}
$("layouts").onchange=e=>{if(e.target.id==="adapt")modify(()=>state.adapt=e.target.checked)};
$("layouts").onsubmit=e=>{
  e.preventDefault();
  if(trial)return;
  const form=e.target, name=form.querySelector("input").value.trim(), index=Number(form.dataset.index);
  if(!name||state.plans.some((p,i)=>i!==index&&p.name===name)){toast("请输入不重复的布局名称");return}
  modify(()=>{
    if(Number.isInteger(index))state.plans[index].name=name;
    else state.plans.push(snapshot(name));
  });
  toast("已保留在本页，刷新后重置");
};
