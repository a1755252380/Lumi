const el = id => document.getElementById(id);
const screens = document.querySelectorAll(".mock-display"), clock = el("clock");
const home = {screen: 0, x: .5, y: .42};
let saved = {...home, locked:false, silent:false, task:true, date:"2027-01-01"};
let state = saved, before = [], after = [], drag, timer;
function notify(text) {
  clearTimeout(timer);
  el("status").textContent = text;
  timer = setTimeout(() => el("status").textContent = "", 2400);
}
function place(s) {
  const screen = screens[s.screen];
  if (clock.parentNode !== screen) screen.append(clock);
  clock.style.left = (screen.clientWidth - clock.offsetWidth) * s.x + "px";
  clock.style.top = (screen.clientHeight - clock.offsetHeight) * s.y + "px";
}
function paint() {
  place(state);
  clock.dataset.locked = state.locked;
  clock.dataset.silent = state.silent;
  el("display").selectedIndex = state.screen;
  el("display").disabled = state.locked;
  el("lock").textContent = state.locked ? "解锁位置" : "锁定位置";
  el("silent").textContent = state.silent ? "恢复交互" : "静默穿透";
  el("task").hidden = el("remove").hidden = !state.task;
  el("date").value = state.date;
  el("back").disabled = !before.length;
  el("forward").disabled = !after.length;
}
function edit(patch) {
  before.push(state);
  after = [];
  state = {...state, ...patch};
  paint();
}
function step(from, to) {
  if (!from.length || drag) return;
  to.push(state);
  state = from.pop();
  paint();
}
el("back").onclick = () => step(before, after);
el("forward").onclick = () => step(after, before);
el("reset").onclick = () => {edit(home); notify("已重置，可撤销")};
el("save").onclick = () => {saved = state; notify("已保存模拟布局")};
el("cancel").onclick = () => {state = saved; before = []; after = []; paint()};
el("display").onchange = e => edit({screen:e.target.selectedIndex});
el("lock").onclick = () => edit({locked:!state.locked});
el("silent").onclick = () => edit({silent:!state.silent});
el("remove").onclick = () => {edit({task:false}); notify("已删除，可撤销")};
el("date").onchange = e => edit({date:e.target.value});
clock.onpointerdown = e => {
  if (state.locked || e.button !== 0) return;
  e.preventDefault();
  const rect = clock.getBoundingClientRect();
  drag = {dx:e.clientX-rect.left, dy:e.clientY-rect.top};
  document.body.setPointerCapture(e.pointerId);
};
function target(e) {
  const screen = Number(e.clientX >= screens[1].getBoundingClientRect().left);
  const r = screens[screen].getBoundingClientRect();
  const clamp = n => Math.min(1, Math.max(0,n));
  return {screen,x:clamp((e.clientX-r.left-drag.dx)/(r.width-clock.offsetWidth)),
    y:clamp((e.clientY-r.top-drag.dy)/(r.height-clock.offsetHeight))};
}
document.onpointermove = e => {if (drag) place(target(e))};
document.onpointerup = e => {if (drag) edit(target(e)); drag = null};
document.onpointercancel = () => {drag = null; paint()};
document.onkeydown = e => {
  if (e.key === "Escape" && drag) document.onpointercancel();
  if (!e.ctrlKey || e.target.tagName === "INPUT") return;
  const key = e.key.toLowerCase();
  if (key === "z" || key === "y") {
    e.preventDefault();
    el(key === "z" ? "back" : "forward").click();
  }
};
window.onresize = paint;
paint();
