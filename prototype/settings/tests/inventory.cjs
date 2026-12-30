const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright-core");

const root = path.resolve(__dirname, "../..");
const url = file => pathToFileURL(path.join(root, file)).href;
const normUrl = value => value.replace(/^file:\/\/\/([a-zA-Z]):/, (_, d) => `file:///${d.toLowerCase()}:`);

// 同时核对显示文字和实际路由，避免同名页跳到错误的分区。
function nativeGroups() {
  const source = fs.readFileSync(path.resolve(root, "../crates/apps/lumi-settings/ui/main.slint"), "utf8");
  const nav = source.split("<[NavigationGroup]> nav:")[1].split("];")[0];
  const groups = [];
  for (const [, name, tabs, options] of nav.matchAll(/label:\s*"([^"]+)",\s*icon:[^[]*tabs:\s*\[([^\]]*)\],\s*options:\s*\[([^\]]*)\]/g)) {
    const routes = Array.from(tabs.matchAll(/label:\s*"([^"]+)",\s*page:\s*(\d+)(?:,\s*section:\s*(\d+))?/g),
      ([, label, page, section]) => [label, +page, Number(section || 0)]);
    const labels = Array.from(options.matchAll(/label:\s*"([^"]+)"/g), match => match[1]);
    assert.deepEqual(routes.map(route => route[0]), labels, name);
    groups.push([name, routes]);
  }
  return groups;
}

(async () => {
  const browser = await chromium.launch({channel: "msedge"});
  try {
    const pg = await browser.newPage({offline: true, viewport: {width: 860, height: 610}});
    const errors = [];
    pg.on("pageerror", error => errors.push(error.message));
    pg.on("requestfailed", request => {
      if (pg.url().includes("stitch_lumi_windows_desktop_widgets/code.html")) return;
      errors.push(request.url());
    });
    pg.setDefaultTimeout(4000);
    await pg.goto(url("index.html"));
    assert.equal(await pg.locator("nav a").count(), 4);
    const entries = await pg.locator("a").evaluateAll(links => links.map(a => a.href));
    const files = fs.readdirSync(root, {recursive: true}).filter(f => f.endsWith(".html") && f !== "index.html");
    const bubblePreview = url("settings/bubble-proactivity-v1.html") + "?switch-top#bubbleToggle";
    assert.deepEqual(entries.map(normUrl).sort(), [...files.map(url), bubblePreview].map(normUrl).sort());
    await pg.goto(bubblePreview);
    const toggle = pg.locator('[aria-labelledby="proactivityHeading"] .card-body > :first-child #bubbleToggle');
    await toggle.click();
    await pg.click("#btnSimPet");
    assert.equal(await pg.isVisible("#bubbleFloat"), false);
    await toggle.click();
    await pg.click("#btnSimPet");
    assert.equal(await pg.isVisible("#bubbleFloat"), true);
    for (const entry of entries) await pg.goto(entry);
    await pg.goto(url("settings/baseline/index.html"));
    assert.equal(await pg.locator("aside nav:first-of-type button").count(), 6);
    await pg.click('[data-action="editDesktop"]');
    await pg.frameLocator("#desktopEditor").locator("#widget-clock").waitFor();
    await pg.goto(url("settings/index.html"));
    const manifest = fs.readFileSync(path.resolve(root, "../Cargo.toml"), "utf8");
    assert.equal(await pg.evaluate(() => prototypeVersion), manifest.match(/^version = "([^"]+)"/m)[1]);
    const expected = nativeGroups();
    assert.deepEqual(await pg.evaluate(() => groups.map(([name, , tabs]) => [name, tabs])), expected);
    assert.deepEqual(await pg.evaluate(() => [p, s]), [1, 0]);
    for (const [i, [name, tabs]] of expected.entries()) {
      await pg.click('[data-action="nav:' + i + ':0"]');
      assert.equal(await pg.locator("header strong").textContent(), name);
      const buttons = pg.locator("header .segment button");
      assert.deepEqual(await buttons.allTextContents(), tabs.length > 1 ? tabs.map(tab => tab[0]) : []);
      for (const [j, [, page, section]] of tabs.entries()) {
        if (j) await buttons.nth(j).click();
        assert.deepEqual(await pg.evaluate(() => [p, s]), [page, section]);
        if (page === 8 && section === 1) {
          await pg.frameLocator("#dailyTools").locator("#todo-add-form").waitFor();
        } else assert.ok((await pg.locator("article").innerText()).trim());
      }
    }
    assert.deepEqual(errors, []);
    console.log("PASS", files.length, "entries,", expected.length, "native groups");
  } finally {
    await browser.close();
  }
})();
