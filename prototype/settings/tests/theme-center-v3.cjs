'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const v3 = require('../theme-center-v3.js');

// 1. 初始状态检查
const ctrl = v3.createThemeCenterV3Controller();
let s = ctrl.getState();
assert.equal(s.presets.length, 8);
assert.equal(s.customPreset.id, 'custom');
assert.equal(s.scopeExpanded, false);
assert.equal(s.dirty, false);
assert.equal(s.canUndo, false);

const initScope = ctrl.getScopeSummary();
assert.equal(initScope.appearanceCount, 7);
assert.equal(initScope.appearanceTotal, 7);
assert.equal(initScope.hasLayout, false);
assert.equal(initScope.hasHideIcons, false);

assert.equal(s.widgets.length, 9);
assert.equal(ctrl.getWidgetSummary().enabledCount, 5);

// 2. 选择官方主题 -> 预览 -> 应用 -> 单步撤销
s = ctrl.selectPreset('macos_studio');
assert.equal(s.previewPreset, 'macos_studio');
assert.equal(s.activePreset, 'custom');
assert.equal(s.dirty, true);

s = ctrl.applyPreview();
assert.equal(s.activePreset, 'macos_studio');
assert.equal(s.dirty, false);
assert.equal(s.canUndo, true);

s = ctrl.undoLastApply();
assert.equal(s.activePreset, 'custom');
assert.equal(s.previewPreset, 'custom');
assert.equal(s.canUndo, false);

// 3. 已微调官方主题 -> 恢复该主题默认
ctrl.selectPreset('warm_paper');
ctrl.applyPreview();
s = ctrl.simulateModified();
assert.equal(s.activeModified, true);
s = ctrl.restorePresetDefault();
assert.equal(s.activeModified, false);
assert.equal(s.canUndo, true);

// 4. 导入方案进入预览并支持放弃
s = ctrl.importMockBundle();
assert.ok(s.importName.length > 0);
assert.equal(s.dirty, true);
s = ctrl.discardPreview();
assert.equal(s.importName, '');
assert.equal(s.dirty, false);
assert.equal(s.previewPreset, 'warm_paper');

// 5. 应用范围联动与摘要计数
ctrl.toggleScopeExpanded();
assert.equal(ctrl.getState().scopeExpanded, true);
ctrl.setScopeOption('scopeDock', false);
ctrl.setScopeOption('scopeAtmosphere', false);
assert.equal(ctrl.getScopeSummary().appearanceCount, 5);
assert.equal(ctrl.getState().dirty, true);

ctrl.setScopeOption('scopeLayout', true);
ctrl.setScopeOption('scopeHideIcons', true);
assert.equal(ctrl.getScopeSummary().hasLayout, true);
assert.equal(ctrl.getScopeSummary().hasHideIcons, true);
assert.equal(ctrl.getScopeSummary().highImpactCount, 2);

ctrl.selectAllAppearance();
assert.equal(ctrl.getScopeSummary().appearanceCount, 7);

// 6. 小组件总开关与单项记忆
ctrl.toggleWidget('vinyl', true);
assert.equal(ctrl.getWidgetSummary().enabledCount, 6);
ctrl.setWidgetsEnabled(false);
assert.equal(ctrl.getWidgetSummary().allDisabled, true);
assert.equal(ctrl.getWidgetSummary().enabledCount, 6);
ctrl.setWidgetsEnabled(true);
assert.equal(ctrl.getWidgetSummary().allDisabled, false);
assert.equal(ctrl.getWidgetSummary().enabledCount, 6);

// 7. 静态离线合规检查
const htmlPath = path.join(__dirname, '../theme-center-v3.html');
const html = fs.readFileSync(htmlPath, 'utf8');
assert.ok(!/https?:\/\//i.test(html), 'theme-center-v3.html must not contain external URLs');
assert.ok(html.includes('Content-Security-Policy'), 'theme-center-v3.html must declare offline CSP');
for (const text of [
  '1520 × 920',
  '1260 × 760',
  '860 × 610',
  '自定义范围',
  '外观与材质同步',
  '桌面布局与图标',
  '恢复该主题默认',
  '桌面小组件',
  '静默环境态',
  '编辑桌面',
]) {
  assert.ok(html.includes(text), `HTML missing expected anchor text: ${text}`);
}

console.log('theme-center-v3 unit & offline checks passed.');

// 8. 可选：无头 Edge 溢出检查（若环境已安装 playwright-core 与 Edge）
async function runBrowserChecks() {
  let playwright;
  try {
    playwright = require('playwright-core');
  } catch {
    console.log('playwright-core not installed; skipping headless DOM overflow check.');
    return;
  }

  const edgeCandidates = [
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
  ];
  const executablePath = edgeCandidates.find((p) => fs.existsSync(p));
  if (!executablePath) {
    console.log('Microsoft Edge not found; skipping headless DOM overflow check.');
    return;
  }

  const browser = await playwright.chromium.launch({ executablePath, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
    const fileUrl = 'file:///' + htmlPath.replace(/\\/g, '/');
    await page.goto(fileUrl, { waitUntil: 'load' });

    for (const vp of ['1520x920', '1260x760', '860x610']) {
      await page.click(`[data-viewport="${vp}"]`);
      await page.waitForTimeout(220);
      // 每行共用列线，窄窗最后一行仅有一个小组件也应保持半宽。
      for (const [selector, columns, count] of [
        ['.preset-tile', vp === '860x610' ? 2 : 4, 8],
        ['.widget-tile', vp === '860x610' ? 2 : 3, 9],
      ]) {
        const boxes = await page.locator(selector).evaluateAll(items => items.map(item => {
          const { left, width, top } = item.getBoundingClientRect();
          return { left, width, top };
        }));
        assert.equal(boxes.length, count);
        assert.equal(boxes.filter(box => box.top === boxes[0].top).length, columns);
        boxes.forEach(({ left, width }, i) => {
          assert.ok(Math.abs(width - boxes[0].width) <= 1, `${vp} ${selector} width at ${i}`);
          assert.ok(Math.abs(left - boxes[i % columns].left) <= 1, `${vp} ${selector} column at ${i}`);
        });
      }
      const metrics = await page.evaluate(() => {
        const scroll = document.getElementById('scroll-area');
        return {
          scrollWidth: scroll.scrollWidth,
          clientWidth: scroll.clientWidth,
        };
      });
      assert.ok(
        metrics.scrollWidth <= metrics.clientWidth + 1,
        `Horizontal overflow at ${vp}: scrollWidth=${metrics.scrollWidth} > clientWidth=${metrics.clientWidth}`
      );
    }

    // 展开应用范围验证无溢出
    await page.click('[data-viewport="1260x760"]');
    await page.click('[data-action="toggle-scope"]');
    await page.waitForTimeout(100);
    const expanded = await page.evaluate(() => {
      const panel = document.querySelector('.scope-panel');
      const scroll = document.getElementById('scroll-area');
      return {
        visible: !panel.hidden,
        scrollWidth: scroll.scrollWidth,
        clientWidth: scroll.clientWidth,
      };
    });
    assert.equal(expanded.visible, true);
    assert.ok(expanded.scrollWidth <= expanded.clientWidth + 1, 'Horizontal overflow when scope expanded');

    console.log('theme-center-v3 headless Edge viewport & scope checks passed.');
  } finally {
    await browser.close();
  }
}

runBrowserChecks().catch((err) => {
  console.error(err);
  process.exit(1);
});
