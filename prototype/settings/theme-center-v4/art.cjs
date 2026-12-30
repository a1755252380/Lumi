// 主题样张的原创背景。离线生成一次即可，页面运行时只加载本地 WebP。
const {chromium} = require("playwright-core");
const fs = require("node:fs");
const path = require("node:path");

function draw(id) {
  const el = document.createElement("canvas"), c = el.getContext("2d");
  const W = el.width = 1920, H = el.height = 1080;
  let seed = 13821 + id;
  const R = () => (seed = Math.imul(1664525,seed) + 1013904223 >>> 0) / 4294967296;
  const n = Array.from({length:65536},R);
  const mix = (a,b,t) => a+(b-a)*t;
  function noise(x,y=0){
    const i = Math.floor(x), j = Math.floor(y), k = i + 471*j;
    x-=i; y-=j;
    return mix(mix(n[k&65535],n[(k+1)&65535],x),mix(n[(k+471)&65535],n[(k+472)&65535],x),y);
  }
  function rough(x,y=0) {
    let a=1,v=0;
    for(let i=0;i<8;i++,a*=.54) {
      v+=(noise(x,y)-.5)*a;
      x=x*2.07+10; y=y*2.07+17;
    }
    return v;
  }
  function grad(y,h,...colors){
    const g=c.createLinearGradient(0,y,0,h);
    colors.forEach((t,i)=>g.addColorStop(i/(colors.length-1),t));
    return g;
  }
  function box(color,x=0,y=0,w=W,h=H){c.fillStyle=color;c.fillRect(x,y,w,h)}
  function sun(x,y,r,color,halo){
    const g=c.createRadialGradient(x,y,0,x,y,r*4);
    g.addColorStop(0,halo);g.addColorStop(1,halo.slice(0,7)+"00");
    box(g); c.beginPath();c.arc(x,y,r,0,Math.PI*2);c.fillStyle=color;c.fill();
  }
  const night=id===1, paper=id===5, forest=id===3;
  if([0,1,3,5].includes(id)){
    box(grad(0,735,...(night?["#08091a","#272443","#ac869e"]:forest?
      ["#abc6af","#f6ecca","#f8e5b5"]:paper?["#e8d6b8","#fff3d8","#e8d4b7"]:
      ["#609cc9","#b9ddec","#fff0dc"])));
    if(night) {
      for(let i=0;i<1200;i++)box("#fffb",R()*W,R()*600,R()*3,1.8);
      sun(1260,355,112,"#fff1db","#ffdcb46b");
      sun(1228,325,107,"#211f38","#3c31505c");
    } else if(paper) sun(1150,391,99,"#c24c34","#ffca9822");
    else sun(forest?1110:570,forest?452:480,52,"#fffceb","#ffeac5ed");
    // 三维高度场逐行投影，坡面朝向决定雪面明暗。
    if(id===0||night){
      for(let z=0;z<390;z++){
        for(let x=0;x<W;x++){
          const xx=x/310, yy=z/195;
          const range= Math.max(0,1-Math.abs(x-1250-z*.6+100)/355, .72-Math.abs(x-1490)/440,.54-Math.abs(x-745)/480);
          const y=527+z*.54-246*range+rough(xx,yy)*118+Math.abs(z-135)*.32;
          const slope=rough(xx+.012,yy)-rough(xx,yy);
          const k=Math.min(1,Math.max(0,.55+slope*8+(x<1220?.14:-.08)));
          const snow=y<435+rough(xx*3,yy*2)*112;
          c.fillStyle=night?'hsl(241 25% '+(13+12*k+(snow?14:0))+'%)':
            snow?'hsl('+(210-175*k**5)+' '+(40+40*k)+'% '+(58+42*k)+'%)':
              'hsl(209 33% '+(38+30*k)+'%)';
          c.fillRect(x,y,1,210);
        }
      }
    }
    const layers=forest?8:paper?6:4;
    for(let j=0;j<layers;j++){
      const u=j/(layers-1);
      const shade=forest?'hsl('+(132+u*39)+' 26% '+(77-61*u)+'%)':
        paper?'hsl(38 15% '+(76-52*u)+'%)':
        night?'hsl(240 28% '+(19-13*u)+'%)':'hsl('+(207-17*u)+' 41% '+(58-43*u)+'%)';
      const floor = forest?517+u*536:paper?543+u*489:608+u*135;
      const fog=forest?"#f9f2cd":paper?"#f9ebce":night?"#705071":"#c4e1eb";
      const fill=grad(floor-75,floor+130,shade,fog);
      for(let x=0;x<W;x++){
        const y=floor+rough(x/460,j*17+8)*(forest?170:121)-Math.pow(Math.abs(x-969)/960,1.5)*(paper?187:157);
        box(fill,x,y,1,H);
        if(!paper && R()<.32){
          const h=(4+u**3*(forest?129:42))*(.25+R()*.85);
          for(let t=0;t<h;t+=1.2){
            const w=(1+R())*t*.092;
            box(fill,x-w,y-h+t,w*2,2);
          }
        }
      }
    }
    if(!paper&&!forest){
      const level=725;
      for(let y=level;y<H;y++){
        const v=(y-level)/355;
        const offset=(R()-.5)*v*65;
        c.drawImage(el,0,level-1-Math.floor(v*322+R()*v*24),W,1,offset,y,W,1);
      }
      box(grad(level,H,...(night?["#392b5e55","#090819ce"]:["#91dcdf40","#007e8f9c","#004058dc"])),0,level);
      for(let i=0;i<6000;i++)box("#e6ffff20",R()*W,level+R()*355,R()*30,1);
    }
    if(!night){
      for(let i=0;i<9;i++){
        const x=710+R()*257,y=340+R()*86+(paper?95:0),r=4+R()*9;
        c.beginPath();c.moveTo(x-r,y-3);c.quadraticCurveTo(x,y,x,y+5);
        c.quadraticCurveTo(x+3,y-3,x+r,y-6);c.strokeStyle="#293435ae";c.lineWidth=1.6;c.stroke();
      }
    }
  } else if(id===2){
    box(grad(0,760,"#0c032b","#391676","#ff4d91"));
    sun(1120,493,184,"#ffb977","#ff5e9f99");
    for(let i=0;i<10;i++)box("#d8457e",930,461+i*21,380,2+i);
    for(let j=0;j<4;j++){
      let x=-40;
      while(x<W){
        const w=23+R()*104, y=450+j*126+R()*234-Math.abs(x-1030)*.33;
        const color=["#562181","#361960","#1d1046","#100c2b"][j];
        const edge=R()<.5?"#00edfe":"#ff4aac";
        box(color,x,y,w,H);box(color,x+w*.3,y-25,w*.37,25);
        box(edge,x+w*.3,y-26,2,26);box(edge,x,y,2,H);
        for(let a=6;a<w-5;a+=11)for(let b=y+9;b<H;b+=13)
          if(R()<.46)box(R()<.85?edge+"88":"#fffacf",x+a,b,6,3);
        x+=w;
      }
    }
    box(grad(759,H,"#11022d00","#11022d"),0,759);
  } else {
    const steel=id===6, dunes=id===7;
    box(grad(0,H,...(steel?["#d7dce0","#78808e"]:dunes?["#6e7690","#f9aa80","#ffdea0","#6c3345"]:["#6c84ec","#f5c9de","#fff0b9"])));
    if(dunes) sun(1340,464,69,"#fff2cf","#ffd6a2c9");
    const checks=steel?28:dunes?6:7;
    const hues=["#ff9686","#fa516d","#c63683","#6f3cc7","#3d4ada","#2084ef","#16309e"];
    for(let i=0;i<checks;i++){
      const y=steel?-100+i*51:dunes?550+i*84:97+i*134;
      const g=steel?grad(y-222,y+246,"#343b47","#e7edf2","#69717c","#1e2531"):
        dunes?grad(y-97,y+213,["#ffcf92","#f99a65","#df6b4a","#ac4750","#853254","#4b284a"][i],"#341e3d"):
        grad(y-260,y+323,hues[i],hues[(i+1)%7],"#1e125a");
      c.beginPath();c.moveTo(0,H);c.lineTo(0,y+(dunes?Math.sin(i*4)*148:295));
      c.bezierCurveTo(550,y+(dunes?-135:490-i*53),1060,y+(dunes?185:-540+i*48),W,y+(dunes?Math.cos(i*3)*133:-100));
      c.lineTo(W,H);c.fillStyle=g;c.fill();
      c.strokeStyle=steel?"#fff8":"#ffdfba47";c.lineWidth=steel?2:1;c.stroke();
    }
  }
  const pixels=c.getImageData(0,0,W,H), data=pixels.data;
  for(let i=0;i<data.length;i+=4){
    const v=(R()-.5)*(paper?24:12);
    for(let a=0;a<3;a++)data[i+a]+=v;
  }
  c.putImageData(pixels,0,0);
  return el.toDataURL("image/webp",.86).split(",")[1];
}

(async()=>{
  const browser=await chromium.launch({channel:"msedge"});
  try {
    const page=await browser.newPage({offline:true});
    for(let i=0;i<8;i++)fs.writeFileSync(path.join(__dirname,i+".webp"),Buffer.from(await page.evaluate(draw,i),"base64"));
  } finally {await browser.close()}
})();
