const { chromium } = require("playwright-core");
(async () => {
  const browser = await chromium.launch({ channel: "msedge" });
  try {
    const pg = await browser.newPage({ viewport: { width: 860, height: 610 } });
    pg.on("pageerror", (e) => {
      console.error(e);
      process.exitCode = 1;
    });
    await pg.goto(require("url").pathToFileURL(require("path").resolve(__dirname, "../index.html")).href);
    const out = await pg.evaluate(() => {
      let errors = [],
        count = 0;
      function test(fn) {
        try {
          fn();
          count++;
        } catch (e) {
          errors.push(e.stack.slice(0, 320));
        }
      }
      function begin(x, y) {
        closeDialog();
        v = structuredClone(defaults);
        nav(x, y);
      }
      for (let x = 0; x < groups.length + 2; x++)
        for (let y = 0; y < (groups[x]?.[2].length || 2); y++) {
          begin(x, y);
          const actions = [...document.querySelectorAll("header .tools button, article button")]
            .filter((el) => !el.disabled)
            .map((el, index) => ({action: el.dataset.action, index}));
          for (const {action: a, index} of actions)
            test(() => {
              begin(x, y);
              if(a==="editDesktop")return; // 独立窗口在 navigation.cjs 中验证。
              if (p === 19) {
                const buttons = document.querySelectorAll("header .tools button, article button");
                [...buttons].filter(el => !el.disabled)[index].click();
              } else handle(a);
              if (modal.open && modal.querySelector("[data-action=confirm]")) handle("confirm");
            });
          begin(x, y);
          for (let i = 0; i < fields[p].length; i++) {
            const [name, hint, k, opt] = fields[p][i];
            if (k === "select") for (let j = 0; j < opt.length; j++) test(() => change(key(i), j));
            if (k === "toggle") test(() => change(key(i), 1));
          }
        }
      begin(4, 0);
      for (let j = 0; j < sourceSpecs.length; j++)
        test(() => {
          handle("drawer:quota");
          change("platformQuota", j);
          saveAccount("quota");
          closeDialog();
        });
      begin(5, 0);
      for (let j = 0; j < providers.length; j++)
        test(() => {
          change("channel", j);
          change("guide", 1);
        });
      begin(5, 1);
      handle("newPerson");
      for (let j = 0; j < 5; j++) test(() => change("editorTab", j));
      for (const a of [
        "chat",
        "searchChat",
        "temporary",
        "pat",
        "temporary",
        "memory",
        "memorySwitch:remember",
        "chat",
        "plans",
        "planHint",
        "chat",
        "clearHistory",
        "confirm",
      ])
        test(() => handle(a));
      return { count, errors };
    });
    console.log(out);
    if (out.errors.length) process.exitCode = 1;
  } finally {
    await browser.close();
  }
})();
