const $ = s => document.querySelector(s);
let active=true, allowed=true, route=0, day=2000, rpm=6, used=420, success=3, failed=1;
const dialog=$('dialog'), select=$('select'), [limit,rate]=document.querySelectorAll('input');
function render(note=''){
  $('#total').textContent='今日用量 · 约 '+(1100+used).toLocaleString('zh-CN')+' Token';
  $('#usage').textContent=used;
  $('#name').textContent='塔罗牌 · '+(active?allowed?'已授权':'未授权':'已停用');
  $('#note').textContent=note;
  $('#edit').disabled=!active;
  $('#edit').textContent=allowed?'设置':'授权';
  $('#stop').textContent=active?'停用':'启用';
  $('#test').disabled=$('#revoke').disabled=!allowed;
  $('#detail').textContent=allowed?select.options[route].text+' · '+used+' / '+day+' Token · '+rpm+' 次/分钟':'今日 '+used+' Token';
  $('#stats').textContent='成功 '+success+' · 失败 '+failed+' · 成功率 '+Math.round(100*success/(failed+success))+'% · 最近失败：模型繁忙';
}
$('#edit').onclick=()=>{select.selectedIndex=route;limit.value=day;rate.value=rpm;dialog.showModal()};
$('form').onsubmit=e=>{e.preventDefault();route=select.selectedIndex;day=Number(limit.value);rpm=Number(rate.value);allowed=true;dialog.close();render('设置已保存')};
$('#cancel').onclick=()=>dialog.close();
$('#stop').onclick=()=>{active=!active;allowed=false;render()};
$('#revoke').onclick=()=>{allowed=false;render()};
$('#refresh').onclick=()=>render();
$('#test').onclick=()=>{if(used+520>day){failed++;render('测试未完成 · 今日插件额度不足')}else{success++;used+=32;render('测试成功 · 已验证授权、限额和模型调用')}};
render();
