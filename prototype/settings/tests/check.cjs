const {spawnSync} = require("node:child_process");
const path = require("node:path");
const os = require("node:os");
const fs = require("node:fs");

// 优先使用开发环境已安装的依赖。桌面运行时的依赖路径仅对子进程生效。
const env = {...process.env};
try {
  require.resolve("playwright-core");
} catch (error) {
  if (error.code !== "MODULE_NOT_FOUND") throw error;
  const modules = path.join(os.homedir(), ".cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules");
  if (!fs.existsSync(path.join(modules, "playwright-core/package.json"))) {
    throw new Error("请安装 playwright-core 或通过 NODE_PATH 指向已有的 node_modules 目录。");
  }
  env.NODE_PATH = [env.NODE_PATH, modules].filter(Boolean).join(path.delimiter);
}

// 顺序运行，避免并发启动多个 Edge 实例造成点击超时。源码变化时仍执行其余回归。
for (const suite of ["sources", "inventory", "navigation", "integration", "assistant-p15", "states"]) {
  console.log("\n" + suite);
  const result = spawnSync(process.execPath, [path.join(__dirname, suite + ".cjs")], {stdio:"inherit", env});
  if (result.error) throw result.error;
  if (result.status !== 0) process.exitCode = 1;
}
