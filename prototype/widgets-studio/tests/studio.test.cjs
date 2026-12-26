'use strict';

const assert = require('node:assert/strict');
const materials = require('../materials.js');

// Task 1: 物理材质引擎、G2 超椭圆与局部壁纸亮度采样
{
  // 1. 7 套标准材质（含新增 Win11 亚克力）与旧名兼容映射
  assert.deepEqual(materials.MATERIAL_IDS, [
    'liquid_glass',
    'acrylic',
    'mica',
    'metal',
    'paper',
    'obsidian',
    'borderless',
  ]);
  assert.equal(materials.normalizeMaterialId('acrylic'), 'acrylic');
  assert.equal(materials.normalizeMaterialId('fluent_acrylic'), 'acrylic');
  assert.equal(materials.normalizeMaterialId('glass'), 'liquid_glass');
  assert.equal(materials.normalizeMaterialId('liquid'), 'liquid_glass');
  assert.equal(materials.normalizeMaterialId('solid'), 'mica');
  assert.equal(materials.normalizeMaterialId('clear'), 'borderless');
  assert.equal(materials.normalizeMaterialId('unknown_value'), 'liquid_glass');

  // 2. G2 超椭圆路径合法：包含精确圆弧核心 A 与 G2 过渡三次贝塞尔 C，且支持精确内缩描边
  const path = materials.buildSquirclePath(352, 168, 22, 0.6);
  assert.match(path, /^M\s.+C\s.+A\s.+C\s.+Z$/);
  const insetPath = materials.buildSquirclePath(352, 168, 22, 0.6, 1.0);
  assert.notEqual(insetPath, path, 'inset squircle path must differ from outer clip path');

  // 2b. 液态玻璃与哑光云母必须在光学透亮度、光泽反射与边缘折射上拉开显著差异（明暗模式均成立）
  for (const [wpId, mode, rect] of [
    ['daylight_minimal', 'light', { x: 0.2, y: 0.2, w: 0.25, h: 0.25 }],
    ['obsidian_night', 'dark', { x: 0.2, y: 0.2, w: 0.25, h: 0.25 }],
  ]) {
    const sample = materials.sampleLocalWallpaper(wpId, rect);
    const glass = materials.resolveSurfaceTheme('liquid_glass', { themeMode: mode, localSample: sample });
    const mica = materials.resolveSurfaceTheme('mica', { themeMode: mode, localSample: sample });
    assert.equal(glass.glossy, true, `liquid_glass (${mode}) must be glossy`);
    assert.equal(mica.glossy, false, `mica (${mode}) must be strictly matte`);
    assert.ok(glass.veilOpacity <= 0.42, `liquid_glass (${mode}) too opaque (${glass.veilOpacity}), loses glass feel`);
    assert.ok(mica.veilOpacity >= 0.86, `mica (${mode}) too transparent (${mica.veilOpacity}), too close to glass`);
    assert.ok(
      mica.veilOpacity - glass.veilOpacity >= 0.45,
      `liquid_glass vs mica opacity separation too small in ${mode}`
    );
    assert.ok(glass.rimGradientStops && glass.rimGradientStops.length >= 4, 'liquid_glass must expose multi-stop Fresnel rim');
    assert.ok(glass.outerContrastHairline, 'liquid_glass must include outer contrast hairline for light-mode definition');
  }

  // 2c. 玻璃 / Win11亚克力 / 云母 / 金属 / 暖纸五套双极材质在浅色与深色模式下必须呈现鲜明亮度区分
  const sDay = materials.sampleLocalWallpaper('daylight_minimal', { x: 0.2, y: 0.2, w: 0.25, h: 0.25 });
  const sNight = materials.sampleLocalWallpaper('obsidian_night', { x: 0.2, y: 0.2, w: 0.25, h: 0.25 });
  for (const mat of ['liquid_glass', 'acrylic', 'mica', 'metal', 'paper']) {
    const l = materials.resolveSurfaceTheme(mat, { themeMode: 'light', localSample: sDay });
    const d = materials.resolveSurfaceTheme(mat, { themeMode: 'dark', localSample: sNight });
    assert.equal(l.isLight, true, `${mat} light mode must resolve isLight=true`);
    assert.equal(d.isLight, false, `${mat} dark mode must resolve isLight=false`);
    const lumaGap = materials.relativeLuminance(l.effectiveBgRgb) - materials.relativeLuminance(d.effectiveBgRgb);
    assert.ok(lumaGap >= 0.45, `${mat} light vs dark luma separation too small (${lumaGap.toFixed(2)})`);
  }

  // 2d. 玻璃感独立调节（0% 轻雾 -> 50% 平衡 -> 100% 极致通透）：单调降低遮罩并保持清晰
  const g0 = materials.resolveSurfaceTheme('liquid_glass', { themeMode: 'light', localSample: sDay, glassIntensity: 0 });
  const g50 = materials.resolveSurfaceTheme('liquid_glass', { themeMode: 'light', localSample: sDay, glassIntensity: 50 });
  const g100 = materials.resolveSurfaceTheme('liquid_glass', { themeMode: 'light', localSample: sDay, glassIntensity: 100 });
  assert.ok(g0.veilOpacity > g50.veilOpacity && g50.veilOpacity > g100.veilOpacity, 'glassIntensity must monotonically adjust glass translucency');
  assert.ok(g0.veilOpacity - g100.veilOpacity >= 0.30, 'glassIntensity range should produce clearly visible difference');

  // 2e. Win11 亚克力（acrylic）居中于液态玻璃与哑光云母之间，Dock 支持 DWM 模糊
  const acLight = materials.resolveSurfaceTheme('acrylic', { themeMode: 'light', localSample: sDay });
  assert.equal(acLight.useDwmBlurOnDock, true);
  assert.equal(acLight.glossy, false);
  assert.ok(acLight.veilOpacity > 0.60 && acLight.veilOpacity < 0.84, `acrylic veilOpacity out of expected Win11 range (${acLight.veilOpacity})`);

  // 3. 半明半暗壁纸逐卡片独立采样与 WCAG >= 4.5:1 对比度
  const leftBright = materials.sampleLocalWallpaper('split_half_contrast', {
    x: 0.05,
    y: 0.2,
    w: 0.25,
    h: 0.25,
  });
  const rightDark = materials.sampleLocalWallpaper('split_half_contrast', {
    x: 0.7,
    y: 0.2,
    w: 0.25,
    h: 0.25,
  });
  assert.equal(leftBright.isLight, true);
  assert.equal(rightDark.isLight, false);

  for (const mat of materials.MATERIAL_IDS) {
    const lightTheme = materials.resolveSurfaceTheme(mat, {
      themeMode: 'auto',
      localSample: leftBright,
    });
    const darkTheme = materials.resolveSurfaceTheme(mat, {
      themeMode: 'auto',
      localSample: rightDark,
    });
    const cLight = materials.contrastRatio(lightTheme.inkRgb, lightTheme.effectiveBgRgb);
    const cDark = materials.contrastRatio(darkTheme.inkRgb, darkTheme.effectiveBgRgb);
    assert.ok(cLight >= 4.5, `${mat} light contrast ${cLight.toFixed(2)} < 4.5`);
    assert.ok(cDark >= 4.5, `${mat} dark contrast ${cDark.toFixed(2)} < 4.5`);
  }

  // 4. 墨水暖纸契约强制单色印刷，Dock DWM 模糊按不透明材质自动关闭
  const paper = materials.resolveSurfaceTheme('paper', {
    themeMode: 'light',
    localSample: leftBright,
  });
  assert.equal(paper.chartMode, 'monochrome_ink');
  assert.equal(paper.allowNeonGradient, false);
  assert.equal(paper.useDwmBlurOnDock, false);
  assert.equal(
    materials.resolveSurfaceTheme('liquid_glass', {
      themeMode: 'dark',
      localSample: rightDark,
    }).useDwmBlurOnDock,
    true
  );
  assert.equal(
    materials.resolveSurfaceTheme('mica', {
      themeMode: 'light',
      localSample: leftBright,
    }).useDwmBlurOnDock,
    true
  );
  assert.equal(
    materials.resolveSurfaceTheme('metal', {
      themeMode: 'dark',
      localSample: rightDark,
    }).useDwmBlurOnDock,
    false
  );
  assert.equal(
    materials.resolveSurfaceTheme('obsidian', {
      themeMode: 'dark',
      localSample: rightDark,
    }).useDwmBlurOnDock,
    false
  );
}

console.log('Task 1 materials tests passed.');

// Task 2: 8 套官方主题、自定义模式检测、恢复默认与单步撤销
{
  const presets = require('../presets.js');

  assert.deepEqual(
    presets.OFFICIAL_PRESETS.map((p) => p.id),
    [
      'liquid_glass_light',
      'obsidian_midnight',
      'cyber_neon',
      'forest_cream',
      'macos_studio',
      'warm_paper',
      'anodized_studio',
      'editorial_borderless',
    ]
  );

  assert.equal(presets.mapLegacyClockStyle('modern').styleVariant, 'minimal_poster');
  assert.equal(presets.mapLegacyClockStyle('serif').styleVariant, 'editorial_serif');
  assert.equal(presets.mapLegacyClockStyle('flip_card').styleVariant, 'mechanical_flip');
  assert.equal(presets.mapLegacyClockStyle('glass_pill').suggestedSizeClass, 'banner');
  assert.equal(presets.mapLegacyClockStyle('minimal_typo').suggestedMaterialHint, 'borderless');

  let s0 = presets.createInitialState();
  s0 = presets.updateCard(s0, 0, { material: 'metal', scale: 135 });
  s0 = presets.updateDock(s0, { material: 'paper' });
  const origTodos = JSON.stringify(s0.todos);
  const origCenter0 = JSON.stringify(s0.cards[0].center);

  // 默认 applyLayout = false, applyHideDesktopIcons = false；默认同步材质/Dock/氛围/任务栏外观并重置 follow
  let s1 = presets.applyPreset(s0, 'warm_paper');
  assert.equal(s1.activePresetId, 'warm_paper');
  assert.equal(s1.unifiedMaterial, 'paper');
  assert.equal(s1.cards[0].material, 'follow');
  assert.equal(s1.dock.material, 'follow');
  assert.equal(s1.taskbarMode, 'paper_tint');
  assert.equal(JSON.stringify(s1.todos), origTodos);
  assert.equal(JSON.stringify(s1.cards[0].center), origCenter0);
  assert.equal(presets.isPresetModified(s1), false);
  assert.equal(presets.presetDisplayLabel(s1), '暖纸书房');

  // 二次微调标定为该主题下的自定义模式，且可一键恢复默认、单步撤销
  let s2 = presets.updateCard(s1, 1, { material: 'obsidian' });
  assert.equal(s2.activePresetId, 'warm_paper');
  assert.equal(presets.isPresetModified(s2), true);
  assert.equal(presets.presetDisplayLabel(s2), '暖纸书房 · 自定义');

  let s3 = presets.restorePresetDefault(s2);
  assert.equal(presets.isPresetModified(s3), false);
  assert.equal(s3.cards[1].material, 'follow');

  let sUndone = presets.undoLastApply(s1);
  assert.equal(sUndone.cards[0].material, 'metal');
  assert.equal(sUndone.dock.material, 'paper');

  // 勾选 applyLayout = true 时应用官方推荐桌面组件布局且仍保留私人待办
  let sLayout = presets.applyPreset(s0, 'anodized_studio', { applyLayout: true });
  assert.equal(sLayout.cards[2].enabled, true);
  assert.equal(JSON.stringify(sLayout.todos), origTodos);

  // 缩放区间严格保持 60..=180，插件小组件默认关闭
  assert.equal(presets.updateCard(s0, 0, { scale: 40 }).cards[0].scale, 60);
  assert.equal(presets.updateCard(s0, 0, { scale: 220 }).cards[0].scale, 180);
  assert.ok(Object.values(s0.pluginCards).length >= 2);
  assert.ok(Object.values(s0.pluginCards).every((p) => p.enabled === false));
}

console.log('Task 2 presets tests passed.');

// Task 3: 全矢量图标库与 9 款旗舰多尺寸组件渲染器
{
  const presets = require('../presets.js');
  const icons = require('../icons.js');
  const widgets = require('../widgets.js');

  assert.ok(icons.ICON_NAMES.length >= 20);
  assert.match(icons.renderIconSvg('play'), /^<svg\b[\s\S]+<\/svg>$/);

  const EMOJI_RE = /\p{Extended_Pictographic}/u;
  const baseState = presets.createInitialState();
  const localSample = materials.sampleLocalWallpaper('daylight_minimal', {
    x: 0.2,
    y: 0.2,
    w: 0.2,
    h: 0.2,
  });

  for (let i = 0; i < 9; i++) {
    const meta = widgets.WIDGET_META[i];
    assert.ok(meta, `missing WIDGET_META[${i}]`);
    assert.ok(meta.supportedSizes.length >= 2, `widget ${i} must support >= 2 size classes`);
    for (const sz of meta.supportedSizes) {
      for (const mat of ['liquid_glass', 'paper', 'metal', 'borderless']) {
        const st = presets.updateCard(baseState, i, { sizeClass: sz });
        const theme = materials.resolveSurfaceTheme(mat, { themeMode: 'light', localSample });
        const out = widgets.renderWidgetCard(i, st, theme, {
          now: new Date('2026-12-26T09:41:28'),
        });
        assert.ok(!EMOJI_RE.test(out.html), `widget ${i} (${sz}/${mat}) contains emoji`);
        assert.ok(!out.html.includes('led-dot'), `widget ${i} contains legacy led-dot`);
        assert.ok(
          !out.html.includes('流体毛玻璃') && !out.html.includes('墨水暖纸'),
          `widget ${i} leaks permanent material badge`
        );
        if (i === 2) {
          assert.ok(!out.html.includes('>—<'), 'hardware widget must not show fake dash gauges');
        }
        if (mat === 'paper') {
          assert.ok(
            !out.html.includes('#f97316') && !out.html.includes('#ec4899'),
            `widget ${i} under paper material leaked neon colors`
          );
        }
      }
    }
  }

  // 锁定态允许 ActionHit 与胶囊交互，但阻止卡片本体拖拽
  const lockedCard = { ...baseState.cards[7], locked: true };
  assert.equal(widgets.canInteractWithCard(lockedCard, 'body'), false);
  assert.equal(widgets.canInteractWithCard(lockedCard, 'action'), true);
  assert.equal(widgets.canInteractWithCard(lockedCard, 'capsule'), true);

  // 桌面直操动作生效：待办勾选、音乐播放切换、切歌、日历翻月
  const toggledTodo = widgets.dispatchWidgetAction(
    baseState,
    7,
    `todo.toggle:${baseState.todos[0].id}`
  );
  assert.equal(toggledTodo.todos[0].done, !baseState.todos[0].done);

  const toggledMusic = widgets.dispatchWidgetAction(baseState, 1, 'music.toggle');
  assert.equal(toggledMusic.media.playing, !baseState.media.playing);

  const nextTrack = widgets.dispatchWidgetAction(baseState, 1, 'music.next');
  assert.equal(nextTrack.media.trackIndex, 1);

  const nextMonth = widgets.dispatchWidgetAction(baseState, 4, 'calendar.next_month');
  assert.equal(nextMonth.calendarMonthOffset, 1);
}

console.log('Task 3 icons and widgets tests passed.');

// Task 4: 同步 Dock 渲染器与桌面视觉样板离线无外链检查
{
  const fs = require('node:fs');
  const path = require('node:path');
  const presets = require('../presets.js');
  const dock = require('../dock.js');

  const s = presets.applyPreset(presets.createInitialState(), 'anodized_studio');
  assert.equal(dock.resolveEffectiveDockMaterial(s), 'metal');
  const dockSample = materials.sampleLocalWallpaper('obsidian_night', {
    x: 0.3,
    y: 0.9,
    w: 0.4,
    h: 0.08,
  });
  const dockTheme = materials.resolveSurfaceTheme(dock.resolveEffectiveDockMaterial(s), {
    themeMode: s.themeMode,
    localSample: dockSample,
  });
  const dockHtml = dock.renderDockHtml(s, dockTheme);
  assert.ok(dockHtml.includes('data-material="metal"'));
  assert.ok(dockHtml.includes('clip-path') || dockHtml.includes('<clipPath'));

  // 独立覆写 Dock 材质时脱离全局，并触发该主题下的自定义模式
  const sOverride = presets.updateDock(s, { material: 'liquid_glass' });
  assert.equal(dock.resolveEffectiveDockMaterial(sOverride), 'liquid_glass');
  assert.equal(presets.isPresetModified(sOverride), true);

  // 桌面视觉样板 HTML 存在且严格零外链
  const html = fs.readFileSync(path.join(__dirname, '../index.html'), 'utf8');
  assert.ok(!/https?:\/\//i.test(html), 'studio index.html must be 100% offline');
  assert.ok(html.includes('materials.js') && html.includes('dock.js'));
}

console.log('Task 4 dock and studio tests passed.');

// Final Review Fix Pass: Critical & Important 回归测试
{
  const fs = require('node:fs');
  const path = require('node:path');
  const presets = require('../presets.js');
  const widgets = require('../widgets.js');
  const dock = require('../dock.js');

  // C3: 首次启动必须处于干净的官方默认态，不得误标自定义
  const fresh = presets.createInitialState();
  assert.equal(presets.isPresetModified(fresh), false, 'fresh initial state must not be modified');
  assert.equal(presets.presetDisplayLabel(fresh), '液态极简白');

  // C4 & C5: 全 4 套壁纸 × 全 6 材质 × 全 3 themeMode 均满足对比度 >= 4.5:1，且 borderless 阴影与墨色极性一致
  for (const wp of materials.WALLPAPERS) {
    for (const rect of [
      { x: 0.08, y: 0.15, w: 0.28, h: 0.24 },
      { x: 0.64, y: 0.15, w: 0.28, h: 0.24 },
      { x: 0.35, y: 0.4, w: 0.3, h: 0.25 },
    ]) {
      const sample = materials.sampleLocalWallpaper(wp.id, rect);
      for (const mat of materials.MATERIAL_IDS) {
        for (const mode of ['light', 'dark', 'auto']) {
          const t = materials.resolveSurfaceTheme(mat, { themeMode: mode, localSample: sample });
          const ratio = materials.contrastRatio(t.inkRgb, t.effectiveBgRgb);
          assert.ok(
            ratio >= 4.5,
            `contrast fail: wp=${wp.id} mat=${mat} mode=${mode} ratio=${ratio.toFixed(2)}`
          );
          if (mat === 'borderless') {
            const inkIsDark = materials.relativeLuminance(t.inkRgb) < 0.2;
            assert.equal(t.isLight, inkIsDark, `borderless isLight must match ink polarity on ${wp.id}`);
            if (inkIsDark) {
              assert.ok(
                t.textShadowCss.includes('255, 255, 255'),
                'dark borderless ink must use light halo shadow, not dark shadow'
              );
            } else {
              assert.ok(
                t.textShadowCss.includes('0, 0, 0'),
                'light borderless ink must use dark drop shadow'
              );
            }
          }
          if (mat === 'liquid_glass' && !t.isLight) {
            // 暗色液态玻璃不允许使用低透明浅白顶角导致在亮壁纸上白字融底
            assert.ok(
              !t.surfaceCss.includes('rgba(255,255,255,0.16)'),
              'dark liquid_glass must use dark veil gradient stops'
            );
          }
        }
      }
    }
  }

  // C5: editorial_borderless 推荐时钟不骑跨 split_half_contrast 50% 黑白硬接缝
  const borderlessPreset = presets.findPreset('editorial_borderless');
  const clockSlot = borderlessPreset.recommendedLayout.find((x) => x.slot === 0);
  assert.notEqual(clockSlot.center[0], 0.5, 'editorial_borderless clock must avoid 50% split seam');

  // C6 & I9: Dock 尺寸放在 .dock-surface（防 flexbox 压扁），且带精确超椭圆 SVG 描边
  const sDock = presets.applyPreset(fresh, 'anodized_studio');
  const dSample = materials.sampleLocalWallpaper('obsidian_night', { x: 0.3, y: 0.9, w: 0.4, h: 0.08 });
  const dTheme = materials.resolveSurfaceTheme('metal', { themeMode: 'dark', localSample: dSample });
  const dHtml = dock.renderDockHtml(sDock, dTheme);
  assert.ok(!/class="dock-shell[^"]*"[^>]*height:68px/.test(dHtml), 'dock-shell must not fix height and crush dock-surface');
  assert.ok(dHtml.includes('squircle-rim'), 'dock must render SVG squircle rim stroke');

  // I8: 硬件监控双 Sparkline 的 SVG linearGradient ID 必须唯一
  const hwTheme = materials.resolveSurfaceTheme('liquid_glass', {
    themeMode: 'dark',
    localSample: dSample,
  });
  const hwOut = widgets.renderWidgetCard(2, presets.updateCard(fresh, 2, { styleVariant: 'sparkline', sizeClass: 'medium' }), hwTheme);
  const gradIds = [...hwOut.html.matchAll(/<linearGradient id="([^"]+)"/g)].map((m) => m[1]);
  assert.equal(gradIds.length, 2, 'expected 2 sparkline gradients');
  assert.equal(new Set(gradIds).size, 2, `duplicate SVG gradient IDs: ${gradIds.join(', ')}`);

  // I10: 时钟 swiss_analog 在 banner 尺寸下表盘缩小防裁切；全变体扫描无回归
  const bannerAnalog = widgets.renderWidgetCard(
    0,
    presets.updateCard(fresh, 0, { sizeClass: 'banner', styleVariant: 'swiss_analog' }),
    hwTheme,
    { now: new Date('2026-12-26T09:41:28') }
  );
  const dialMatch = bannerAnalog.html.match(/width="(\d+)" height="(\d+)" viewBox="0 0 120 120"/);
  assert.ok(dialMatch && Number(dialMatch[1]) <= 80, 'banner swiss_analog dial must fit inside 104px height');

  // I11: 撤销还原 wallpaper；修改 dock.edge 与未列出的 styleVariant 均触发自定义模式
  const afterPreset = presets.applyPreset(fresh, 'obsidian_midnight');
  assert.equal(afterPreset.wallpaper, 'obsidian_night');
  const afterUndo = presets.undoLastApply(afterPreset);
  assert.equal(afterUndo.wallpaper, 'daylight_minimal');

  const edgeChanged = presets.updateDock(afterPreset, { edge: 'left' });
  assert.equal(presets.isPresetModified(edgeChanged), true, 'changing dock.edge must mark preset modified');

  const variantChanged = presets.updateCard(afterPreset, 2, { styleVariant: 'precision_gauges' });
  assert.equal(presets.isPresetModified(variantChanged), true);

  // 玻璃感滑块边界（0..=100）、自定义模式检测、恢复默认与撤销
  const gTweak = presets.updateGlobal(afterPreset, { glassIntensity: 95 });
  assert.equal(gTweak.glassIntensity, 95);
  assert.equal(presets.isPresetModified(gTweak), true, 'tweaking glassIntensity must mark preset modified');
  const gRestored = presets.restorePresetDefault(gTweak);
  assert.equal(presets.isPresetModified(gRestored), false);
  assert.equal(presets.updateGlobal(afterPreset, { glassIntensity: 180 }).glassIntensity, 100);
  assert.equal(presets.updateGlobal(afterPreset, { glassIntensity: -20 }).glassIntensity, 0);

  // C1, C2, I13: app.js 粒子 rAF 取消、1s 定时器局部更新时钟、click 派发 ActionHit
  const appSrc = fs.readFileSync(path.join(__dirname, '../app.js'), 'utf8');
  assert.ok(appSrc.includes('cancelAnimationFrame'), 'app.js must cancel active particle rAF before restarting');
  assert.ok(!appSrc.includes('setInterval(renderWidgets, 1000)'), 'must not rebuild all widgets every second');
  assert.ok(appSrc.includes("widgetsLayer.addEventListener('click'"), 'actions/capsules must dispatch on click');
}

console.log('Final review regression tests passed.');
