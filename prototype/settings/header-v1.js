// 基线原型切换页面时会重建整个侧栏。仅监听直接子节点，保留原有导航事件。
{
  const sidebar = document.querySelector("aside");
  const template = document.querySelector("#brand-preview");
  new MutationObserver(() => {
    sidebar.querySelector(".brand")?.replaceChildren(template.content.cloneNode(true));
  }).observe(sidebar, { childList: true });
}
