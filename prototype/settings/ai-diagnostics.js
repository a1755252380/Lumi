// 仅用一次推理的可观察结果判断阶段。429 无法证明密钥和模型权限均有效。
const test = document.querySelector("#test");
const output = document.querySelector("output");
const scenario = document.querySelector("select");
const results = [
  "接口已响应 · 推理受限\n模型繁忙，请稍后重试或切换模型（HTTP 429 · 1305），已重试一次",
  "接口已响应 · 推理受限\n已达到使用上限，请检查额度重置时间（HTTP 429 · 1308）",
  "接口已响应 · 鉴权失败\n请检查密钥（HTTP 401）",
  "网络连接失败 · 未验证鉴权和模型\nDNS 解析失败，请检查域名和网络（WinHTTP 12007）",
  "接口已响应 · 推理成功\nGLM-4.7-Flash · 386 ms",
];
scenario.onchange = () => { output.textContent = ""; };
test.onclick = async () => {
  test.disabled = scenario.disabled = true;
  test.textContent = "测试中…";
  output.textContent = "正在检查渠道配置…";
  await new Promise(resolve => setTimeout(resolve, 350));
  output.textContent = "配置完整，正在请求模型…";
  await new Promise(resolve => setTimeout(resolve, 650));
  output.textContent = results[scenario.selectedIndex];
  test.textContent = "测试连接";
  test.disabled = scenario.disabled = false;
};
