// 只比较正式源码的快照，不根据文件时间猜测验收结果。
const fs = require("node:fs");
const path = require("node:path");
const {createHash} = require("node:crypto");
const settings = path.resolve(__dirname, "../../../crates/apps/lumi-settings");
const snapshot = path.join(__dirname, "sources.json");
const files = fs.readdirSync(settings, {recursive:true})
  .map(file => file.replaceAll("\\", "/"))
  .filter(file => !file.endsWith("_tests.rs"))
  .filter(file => /^ui\/.*\.slint$|^src\/(pages|controller|ai_permissions|daily_tools|material\w*|persona\w*|widget\w*|lyrics_canvas|dock_canvas)\.rs$/.test(file))
  .sort();
const current = Object.fromEntries(files.map(file => {
  const content = fs.readFileSync(path.join(settings, file), "utf8").replaceAll("\r\n", "\n");
  return [file, createHash("sha256").update(content).digest("hex").slice(0, 16)];
}));
const previous = fs.existsSync(snapshot) ? JSON.parse(fs.readFileSync(snapshot, "utf8")) : {};
const changed = [...new Set([...files, ...Object.keys(previous)])].filter(file => current[file] !== previous[file]);
const reviewed = process.argv.slice(2);
if (reviewed.length) {
  if (reviewed[0] !== "--reviewed" || reviewed.length < 2 || reviewed.slice(1).some(file => !changed.includes(file)))
    throw new Error("请在 --reviewed 后逐项提供已核对的变更路径");
  for (const file of reviewed.slice(1)) previous[file] = current[file];
  fs.writeFileSync(snapshot, JSON.stringify(previous, Object.keys(previous).sort(), 2) + "\n");
}
const pending = changed.filter(file => previous[file] !== current[file]);
if (pending.length) {
  console.error("以下正式源码有变化，请核对相应原型\n" + pending.join("\n"));
  process.exitCode = 1;
} else console.log("PASS", files.length, "settings source snapshots");
