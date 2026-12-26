'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const v2 = require('../theme-widgets-v2.js');

// 1. 初始状态与 8 套主题卡片、默认范围（布局与隐藏桌面图标默认关闭）
const app = v2.createSettingsV2Controller();
assert.equal(app.getState().presets.length, 8);
assert.equal(app.getState().scope.applyLayout, false);
assert.equal(app.getState().scope.applyHideDesktopIcons, false);
assert.equal(app.getState().scope.atmosphere, true);
assert.equal(app.getState().scope.taskbarAppearance, true);

// 2. 应用官方主题 -> 单项微调 -> 「<主题名> · 自定义」 -> 恢复该主题默认 -> 单步撤销
app.selectPreset('anodized_studio');
assert.equal(app.getActiveBadge(), '精密工坊');
assert.equal(app.canRestorePresetDefault(), false);

app.setDockMaterialOverride('paper');
assert.equal(app.getActiveBadge(), '精密工坊 · 自定义');
assert.equal(app.canRestorePresetDefault(), true);

app.restorePresetDefault();
assert.equal(app.getActiveBadge(), '精密工坊');
assert.equal(app.canRestorePresetDefault(), false);

app.undoLastAction();
assert.equal(app.getActiveBadge(), '精密工坊 · 自定义');

// 3. 属性浮窗 Size Class / 变体 / 缩放 60..=180 / 单项覆写材质同步触发自定义模式
app.setInspectorCard(0);
app.updateInspector({ sizeClass: 'wide', styleVariant: 'editorial_serif', scale: 145 });
const card0 = app.getState().studio.cards[0];
assert.equal(card0.sizeClass, 'wide');
assert.equal(card0.styleVariant, 'editorial_serif');
assert.equal(card0.scale, 145);

// 4. 插件小组件默认关闭，开启后进入可见列表
const plugins = app.getPluginWidgets();
assert.ok(plugins.length >= 2);
assert.ok(plugins.every((p) => p.enabled === false));
app.togglePluginWidget(plugins[0].key, true);
assert.equal(app.getPluginWidgets()[0].enabled, true);

// 5. HTML 离线无外链且覆盖全部必需控件文案
const html = fs.readFileSync(path.join(__dirname, '../theme-widgets-v2.html'), 'utf8');
assert.ok(!/https?:\/\//i.test(html), 'theme-widgets-v2.html must not load external URLs');
assert.ok(html.includes('恢复该主题默认'));
assert.ok(html.includes('同时应用官方推荐桌面组件布局'));
assert.ok(html.includes('同步隐藏原生桌面图标'));
assert.ok(html.includes('插件小组件'));
assert.ok(html.includes('860 × 610'));
assert.ok(html.includes('1260 × 760'));

console.log('Task 5 settings v2 tests passed.');

// Final Review Fix Pass: I7 & I12 回归测试
{
  const html = fs.readFileSync(path.join(__dirname, '../theme-widgets-v2.html'), 'utf8');
  const iconsIdx = html.indexOf('icons.js');
  const widgetsIdx = html.indexOf('widgets.js');
  assert.ok(iconsIdx > 0 && iconsIdx < widgetsIdx, 'theme-widgets-v2.html must load icons.js before widgets.js');

  const jsSrc = fs.readFileSync(path.join(__dirname, '../theme-widgets-v2.js'), 'utf8');
  assert.ok(jsSrc.includes('data-insp-variant'), 'Inspector tab must render styleVariant picker');
  assert.ok(jsSrc.includes('data-glass-intensity'), 'Settings v2 must expose glass intensity slider');
  assert.equal(v2.createSettingsV2Controller().canRestorePresetDefault(), false, 'fresh controller must not start modified');
}

console.log('Settings v2 final review regression tests passed.');
