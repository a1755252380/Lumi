const $ = id => document.getElementById(id);
const main = document.querySelector("main");
const face = '<span class="face" aria-hidden="true"><i></i><i></i><i></i></span>';
const logo = '<img alt="" src="../../../assets/icons/lumi-mascot-color.svg">';
const apps = '<span class="apps"><i>✦</i><i>✓</i><i>♫</i><i>◒</i></span>';
const features = [
  ["灵动岛", "换个喜欢的外观", "灵动岛 / 外观与布局", face],
  ["桌面组件", "把时钟放到桌面", "桌面组件工作室", '<span class="clock">10:24</span><span class="date">周二<br>29</span>'],
  ["Dock 栏", "让常用应用触手可及", "桌面美学 / Dock 栏", apps],
  ["AI 陪伴", "认识不同性格的微光", "智脑 / 人格管理", logo+'<span class="hello">你好呀！</span>'],
  ["任务栏", "试试透明材质", "桌面美学 / 任务栏", '<span class="bar">'+apps+'</span>'],
  ["扩展中心", "发现更多实用工具", "扩展中心", '<span class="plugins"><i>译</i><i>☀</i><i>✧</i></span>']
];
const preview = i => '<span class="art a'+i+'">'+features[i][3]+'</span>';
let step = 0, opened = false, switched = false, found = false;
let timers = [];
function later(fn, delay) { timers.push(setTimeout(fn, delay)); }
function theme(dark) {
  document.body.classList.toggle("dark", dark);
  $("theme").textContent = dark ? "☀" : "☾";
}
theme(matchMedia("(prefers-color-scheme: dark)").matches);
$("theme").onclick = () => theme(!document.body.classList.contains("dark"));
$("back").onclick = () => show(step-1);
$("next").onclick = () => show(step+1);
$("skip").onclick = () => show(4, true);

function show(n, skipped=false) {
  timers.forEach(clearTimeout);
  timers = [];
  step = n;
  main.dataset.step = n;
  $("skip").hidden = n>=4;
  $("back").hidden = !n;
  $("next").textContent = ["认识一下　→","下一步　→","下一步　→","开始使用　→"][n] || "";
  $("progress").innerHTML = [0,1,2,3].map(i=>'<b class="'+(n===i?'current':'')+'"></b>').join("");
  $("progress").setAttribute("aria-label", "第 "+(n+1)+" 步，共 4 步");
  const page = $("page");
  page.innerHTML = "<section></section>";
  const section = page.firstChild;
  const title = (h,p) => '<h1 tabindex="-1">'+h+'</h1><p>'+p+'</p>';
  if(n===0) {
    opened = switched = found = false;
    section.innerHTML = '<div class="sky"><div class="orbit"><b>✦</b><b>✧</b><b>✦</b><b>✦</b></div>'+face+
      '<span class="bubble">终于见到你啦！</span></div>'+title("你好，我是微光","让你的桌面，多一点温度。");
    section.onpointermove = e => {
      section.querySelector(".face").style.setProperty("--look", (e.clientX/innerWidth-.5)*16+"px");
    };
  } else if(n===1) {
    section.innerHTML = title("我住在屏幕上方","把鼠标移到灵动岛上，再试着切换功能。")+
      '<div class="demo"><div id="island"><button id="head" aria-label="展开或收起灵动岛">'+face+'</button>'+
      '<div id="panel" hidden><div id="sample"></div><div id="tabs"><button>音乐</button><button>设备</button><button>聊天</button></div></div></div>'+
      '<span class="hint">↑<br>试着靠近我</span></div><div id="tasks" role="status"></div>';
    island();
  } else if(n===2) {
    section.innerHTML = title("随时都能找到我","右键点击任务栏里的微光图标，选择「打开设置…」。")+
      '<div class="desktop"><div class="wallClock">10:24<small>12 月 29 日　星期二</small></div><div id="mini" hidden>'+logo+'<strong>微光 · 设置中心</strong><p>灵动岛　 /　 外观与布局</p></div>'+
      '<div class="tray">'+apps+'<button id="fold" aria-label="隐藏的图标">⌃</button><button id="tray" aria-label="微光">'+logo+'</button>◔　10:24</div>'+
      '<div id="menu" hidden><button id="settings">打开设置…</button></div><span class="cursor"></span></div><p id="tip" role="status"></p>';
    tray();
  } else if(n===3) {
    section.innerHTML = title("接下来，想玩点什么？","选一项前往设置，或直接开始使用。")+
      '<div class="grid">'+features.map(([name,desc],i)=>'<button>'+preview(i)+'<strong>'+name+'</strong><small>'+desc+'</small></button>').join("")+'</div>';
    section.querySelectorAll("button").forEach((button,i)=>button.onclick=()=>settings(i));
  } else {
    section.innerHTML = '<div class="home '+(skipped?'skip':'')+'">'+face+'</div>'+
      '<button id="again">微光设置　·　重新体验引导</button>';
    $("again").onclick=()=>show(0);
    if(!skipped) later(()=>{
      section.querySelector(".home").insertAdjacentHTML("beforeend",'<span class="bubble" role="status">以后我就在这里啦，有事随时找我。</span>');
      later(()=>section.querySelector(".bubble")?.remove(),4200);
    },850);
  }
  (section.querySelector("h1") || $("again")).focus({preventScroll:true});
}

function island() {
  const box = $("island"), tabs = [...$("tabs").children];
  function status() {
    $("tasks").innerHTML = [opened,switched].map((done,i)=>'<span class="'+(done?'done':'')+'">'+(done?'✓':'○')+'　'+["展开灵动岛","切换功能"][i]+'</span>').join("");
  }
  function pick(i) {
    tabs.forEach((t,j)=>t.setAttribute("aria-pressed",i===j));
    $("sample").innerHTML = [
      '<span class="cover">♫</span><div>午后漫步<small>01:24　<progress value="84" max="198"></progress>　03:18</small></div>',
      '<span class="ring">86%</span>耳机　<span class="ring">72%</span>鼠标',
      logo+'<span>今天想聊点什么？</span>'
    ][i];
  }
  function expand(on) {
    opened ||= on;
    box.classList.toggle("open",on);
    $("head").setAttribute("aria-expanded",on);
    $("panel").hidden=!on;
    status();
  }
  tabs.forEach((t,i)=>t.onclick=()=>{
    switched ||= t.getAttribute("aria-pressed")==="false";
    pick(i);
    status();
  });
  pick(0);
  status();
  box.onpointerenter=e=>{ if(e.pointerType==="mouse") expand(true); };
  box.onpointerleave=e=>{ if(e.pointerType==="mouse" && !box.matches(":focus-visible, :has(:focus-visible)")) expand(false); };
  $("head").onclick=e=>expand(e.pointerType==="mouse" || $("panel").hidden);
  box.onfocusout=e=>{ if(!box.contains(e.relatedTarget) && !box.matches(":hover")) expand(false); };
  box.onkeydown=e=>{ if(e.key==="Escape"){ $("head").focus(); expand(false); } };
}

function tray() {
  const desktop = document.querySelector(".desktop");
  function stopDemo() {
    desktop.classList.remove("guide");
    timers.forEach(clearTimeout);
    timers=[];
  }
  function menu(on) {
    $("menu").hidden=!on;
    $("tray").setAttribute("aria-expanded",on);
  }
  function open(e) {
    e.preventDefault();
    stopDemo();
    $("mini").hidden=true;
    menu(true);
    $("settings").focus({preventScroll:true});
  }
  $("tray").oncontextmenu=open;
  $("tray").onclick=open;
  $("fold").onclick=()=>{
    stopDemo();
    menu(false);
    desktop.classList.toggle("folded");
  };
  $("settings").onclick=()=>{
    stopDemo();
    found=true;
    menu(false);
    $("mini").hidden=false;
    $("tip").textContent="✓　找到设置了！以后也可以在设置里重看引导。";
    $("next").focus();
  };
  desktop.onkeydown=e=>{ if(e.key==="Escape"){stopDemo(); menu(false); $("tray").focus();} };
  $("tip").textContent=found?"✓　已找到设置入口":"没看到微光？点一下任务栏的 ⌃，看看隐藏的图标。";
  function demo() {
    desktop.classList.add("guide");
    later(()=>menu(true),1600);
    later(()=>menu(false),3600);
    later(demo,5000);
  }
  if(!found && !matchMedia("(prefers-reduced-motion: reduce)").matches) demo();
}

// 仅模拟设置落点，不读取配置、调用宿主或记录用户选择。
function settings(i) {
  main.dataset.step="settings";
  $("skip").hidden=true;
  $("page").innerHTML='<section><p>微光 · 设置中心　/　模拟预览</p>'+preview(i)+
    '<h1 tabindex="-1">'+features[i][0]+'</h1><p>'+features[i][2]+'</p><div><button id="return">←　继续探索</button>'+
    '<button id="finish" class="primary">返回桌面</button></div><button id="review">重新体验引导</button></section>';
  $("return").onclick=()=>show(3);
  $("finish").onclick=()=>show(4);
  $("review").onclick=()=>show(0);
  document.querySelector("h1").focus();
}
show(0);
