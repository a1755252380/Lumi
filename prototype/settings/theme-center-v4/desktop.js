// 对应 theme_bundle.rs 中的八套方案。位置用 16:9 画布中心百分比，避免在预览里改写真实布局。
const themes = [
  ["液态极简白","液态玻璃","时钟悬在山脊上方，天气靠右，音乐贴近湖面。",[[0,50,21],[1,17,77],[2,87,21]],"海报时钟","磨砂唱片","关闭","透明"],
  ["黑曜暗夜","黑曜釉面","翻页钟、黑胶唱片与硬件趋势，围绕夜色分布。",[[0,50,23],[1,17,76],[3,83,70]],"机械翻页","黑胶唱片","萤火虫","亚克力"],
  ["赛博霓虹","棱镜玻璃","把歌词和性能曲线放在两侧，中央留给城市天际线。",[[0,50,22],[1,18,76],[3,83,70]],"数字时钟","聚焦歌词","细雨","霓虹着色"],
  ["奶油森系","柔雾云母","天气、时间与倒数日沿林线上方排开。",[[0,50,24],[2,15,24],[4,85,24]],"海报时钟","磨砂唱片","樱花","柔雾"],
  ["macOS Studio","液态玻璃","时钟和音乐靠左对齐，给工作窗口留出空间。",[[0,18,19],[1,18,42]],"紧凑时钟","磨砂唱片","关闭","透明"],
  ["暖纸书房","暖调纸张","衬线时钟与撕页日历分列两旁，待办贴在日历下方。",[[0,20,23],[5,84,23],[6,84,54]],"杂志时钟","磨砂唱片","关闭","柔雾"],
  ["精密工坊","阳极氧化铝","左侧读时间，右侧查看硬件负载和外设余量。",[[0,16,26],[3,83,22],[7,83,53]],"瑞士表盘","黑胶唱片","关闭","亚克力"],
  ["极境无界","无边界","时钟与歌词直接落在暮色上，隐藏卡片底板。",[[0,50,27],[1,50,70]],"无界大字","聚焦歌词","关闭","透明"]
];
const names=["时钟","音乐","天气","硬件趋势","倒数日","撕页日历","今日待办","外设电量"];
const glyphs=["clock","music","weather_partly_cloudy","cpu","calendar","calendar","check","bolt"];
const groupNames=["设置中心配色","灵动岛","Dock 材质","组件材质与样式","微氛围","任务栏外观","推荐组件布局","桌面图标显隐"];
const icons={
  moon:"M20 14A9 9 0 0 1 10 3a9 9 0 1 0 10 11Z",
  expand:"M4 9V4h5m6 0h5v5m0 6v5h-5m-6 0H4v-5",
  close:"M5 5l14 14M19 5L5 19",
  move:"M12 2v20M2 12h20M9 5l3-3 3 3M9 19l3 3 3-3M5 9l-3 3 3 3M19 9l3 3-3 3",
  compare:"M12 2v20M9 5H4v14h5m6 0h5V5h-5M6 8v8",
  sliders:"M4 7h5m4 0h7M4 17h9m4 0h3M9 5v4h4V5zm4 10v4h4v-4z"
};
function icon(key,size=17){
  if(!icons[key])return LumiIcons.renderIconSvg(key,{size});
  return '<svg viewBox="0 0 24 24" width="'+size+'" height="'+size+'" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="'+icons[key]+'"/></svg>';
}
function preset(i){
  return {parts:Array(8).fill(i),slots:themes[i][3].map(s=>s.slice()),hidden:i===4||i===7};
}
function labels(i){
  const t=themes[i];
  return [["浅色 · 蓝","深色 · 紫","深色 · 紫","自动 · 绿","自动 · 蓝","浅色 · 琥珀","深色 · 蓝","自动 · 紫"][i],["玻璃胶囊","黑色刘海","像素流光","线条胶囊","黑色刘海","线条胶囊","黑色刘海","透明胶囊"][i],
    t[1],t[4]+" · "+t[5],t[6],t[7],t[3].map(s=>names[s[0]]).join("、"),preset(i).hidden?"隐藏图标":"显示图标"];
}
function timeCard(i){
  const date='<small>12 月 31 日　星期四</small>';
  if(i===1)return '<div class="flip"><b>09</b><b>41</b></div>'+date;
  if(i===6)return '<div class="dial"><b>12</b><b>3</b><b>6</b><b>9</b><i></i><i></i><i></i></div>';
  if(i===5)return '<small>THURSDAY　 /　 31 DEC.</small><strong>09:41</strong><em>二〇二六年　冬</em>';
  return '<strong>09:41</strong>'+date;
}
function musicCard(i){
  if(i===2||i===7)return '<b>风从山谷吹到海岸</b><small>'+icon("music")+' 潮汐之间　·　微光电台</small>';
  return '<span class="cover"></span><div class="track"><b>潮汐之间</b><small>微光电台</small><div>'+icon("prev")+icon("pause")+icon("next")+'</div></div><em class="wave"></em>';
}
function card(k,i){
  switch(k){
    case 0:return timeCard(i);
    case 1:return musicCard(i);
    case 2:return '<div>'+icon("weather_partly_cloudy")+'<b>18°</b></div><small>杭州　晴间多云</small><div class="arc"><i></i></div><small>06:53<span>17:10</span></small>';
    case 3:return '<small>'+icon("cpu")+' 系统负载</small>'+["CPU　24%","GPU　38%","RAM　56%"].map((s,j)=>'<div>'+s+'<svg viewBox="0 0 100 22"><polyline fill="none" stroke="currentColor" stroke-width="2" points="'+Array.from({length:31},(_,a)=>a*3.33+","+(11+Math.sin(a*5+j*7)*5+Math.cos(a*a+j*3)*5)).join(" ")+'"/></svg></div>').join("");
    case 4:return '<small>'+icon("calendar")+'  距离元旦</small><strong>01 <em>天</em></strong><small>2027 年 1 月 1 日</small>';
    case 5:return '<div>十二月　星期四</div><strong>31</strong><small>丙午年　冬月廿三</small>';
    case 6:return '<b>今日待办</b><small><s>归档本月手稿</s></small><small>整理书架</small><small>写一封新年信</small>';
    case 7:return '<b>外设电量</b>'+["keyboard","mouse","headset"].map((x,j)=>'<div>'+icon(x)+'<meter min="0" max="100" value="'+[86,72,53][j]+'"></meter>'+[86,72,53][j]+'%</div>').join("");
  }
}
function drawDesktop(state,wall){
  const [,island,dock,widget,air,taskbar]=state.parts;
  const dust=[1,2,3].includes(air)?Array.from({length:air===2?88:30},(_,j)=>
    '<i style="left:'+((j*137+4)%100)+'%;top:'+((j*j*11+j*3+9)%94)+'%;opacity:'+(j%6+3)/10+'"></i>').join(""):"";
  return '<img class="wallpaper" alt="" src="'+wall+'.webp">'+
    '<div class="air t'+air+'">'+dust+'</div>'+
    '<div class="island t'+island+'"><i></i><em class="wave"></em></div>'+
    (state.hidden?"":'<div class="files">'+icon("folder")+icon("layers")+'</div>')+
    state.slots.map(([k,x,y],j)=>'<div class="tile skin t'+widget+' k'+k+' layout'+state.parts[6]+'" style="left:'+x+'%;top:'+y+'%" data-slot="'+j+'">'+card(k,widget)+'</div>').join("")+
    '<div class="dock skin t'+dock+'">'+["compass","folder","chat","music","calendar","terminal","gear"].map(x=>'<i>'+icon(x)+'</i>').join("")+'</div>'+
    '<div class="taskbar t'+taskbar+'"><i></i>　⌕　'+icon("folder")+icon("compass")+icon("music")+'<span>09:41</span></div>';
}
