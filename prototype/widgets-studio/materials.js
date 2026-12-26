(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root) {
    root.LumiMaterials = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  const MATERIAL_IDS = Object.freeze([
    'liquid_glass',
    'acrylic',
    'mica',
    'metal',
    'paper',
    'obsidian',
    'borderless',
  ]);

  const MATERIAL_LABELS = Object.freeze({
    liquid_glass: '液态玻璃',
    acrylic: 'Win11 亚克力',
    mica: '哑光云母',
    metal: '阳极金属',
    paper: '墨水暖纸',
    obsidian: '暗夜黑曜',
    borderless: '无界悬浮',
  });

  const MATERIAL_DESCRIPTIONS = Object.freeze({
    liquid_glass: '可调通透度晶体 · Fresnel 折射高光 · 顶弧反光',
    acrylic: '原味 Windows 11 小组件磨砂亚克力 · 细腻噪点 · Fluent 描边',
    mica: '大半径柔雾陶瓷 · 温润环境染底 · 零反光',
    metal: '三段阳极光泽 · 微拉丝纹 · CNC 硬质倒角',
    paper: '暖纸浆纤维 · 纯单色印刷契约 · 零霓虹高反差',
    obsidian: '极低反射黑曜釉面 · 冷白釉光 · 深邃通透',
    borderless: '无底无框 · 杂志大字报排版 · 双层柔光投影',
  });

  const WALLPAPERS = Object.freeze([
    { id: 'daylight_minimal', name: '晨光极简', kind: 'light' },
    { id: 'obsidian_night', name: '深邃暗夜', kind: 'dark' },
    { id: 'vivid_abstract', name: '高饱和流光', kind: 'vivid' },
    { id: 'split_half_contrast', name: '半明半暗对比', kind: 'split' },
  ]);

  function clamp(v, lo, hi) {
    return Math.min(hi, Math.max(lo, v));
  }

  function lerp(a, b, t) {
    return a + (b - a) * t;
  }

  function mixRgb(a, b, t) {
    const k = clamp(t, 0, 1);
    return [
      Math.round(lerp(a[0], b[0], k)),
      Math.round(lerp(a[1], b[1], k)),
      Math.round(lerp(a[2], b[2], k)),
    ];
  }

  function rgbCss(rgb, alpha) {
    if (alpha === undefined || alpha >= 0.999) {
      return `rgb(${rgb[0]}, ${rgb[1]}, ${rgb[2]})`;
    }
    return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${Number(alpha.toFixed(3))})`;
  }

  function hexToRgb(hex) {
    const clean = String(hex || '').replace('#', '').trim();
    if (!/^[0-9a-fA-F]{6}$/.test(clean)) return [56, 189, 248];
    return [
      parseInt(clean.slice(0, 2), 16),
      parseInt(clean.slice(2, 4), 16),
      parseInt(clean.slice(4, 6), 16),
    ];
  }

  function relativeLuminance(rgb) {
    const lin = rgb.map((c) => {
      const s = clamp(c / 255, 0, 1);
      return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  }

  function contrastRatio(fgRgb, bgRgb) {
    const l1 = relativeLuminance(fgRgb);
    const l2 = relativeLuminance(bgRgb);
    const hi = Math.max(l1, l2);
    const lo = Math.min(l1, l2);
    return (hi + 0.05) / (lo + 0.05);
  }

  function normalizeMaterialId(raw) {
    switch (String(raw || '').toLowerCase()) {
      case 'glass':
      case 'liquid':
      case 'liquid_glass':
      case 'apple_glass':
      case 'prism_glass':
      case 'multi_grid':
        return 'liquid_glass';
      case 'acrylic':
      case 'fluent_acrylic':
      case 'win11_acrylic':
        return 'acrylic';
      case 'mica':
      case 'solid':
      case 'frosted_island':
      case 'modular_pills':
        return 'mica';
      case 'metal':
        return 'metal';
      case 'paper':
        return 'paper';
      case 'obsidian':
        return 'obsidian';
      case 'borderless':
      case 'clear':
      case 'transparent':
      case 'ambient_aura':
        return 'borderless';
      default:
        return 'liquid_glass';
    }
  }

  /**
   * 构造 Apple / Figma 精确连续曲率超椭圆（G2 Squircle）SVG 路径。
   * 采用「三次贝塞尔 G2 过渡 + 精确圆弧核心 A + 对称三次贝塞尔」三段式圆角，
   * 彻底消除普通单段贝塞尔的捏扁与折肩；支持 inset 参数用于 100% 贴合的内缩高光描边。
   */
  function buildSquirclePath(width, height, radius, smoothing = 0.6, inset = 0) {
    const pad = Math.max(0, Number(inset) || 0);
    const w = Math.max(4, (Number(width) || 4) - pad * 2);
    const h = Math.max(4, (Number(height) || 4) - pad * 2);
    const x0 = pad;
    const y0 = pad;
    const x1 = pad + w;
    const y1 = pad + h;
    const maxR = Math.min(w, h) * 0.44;
    const r = clamp((Number(radius) || 0) - pad, 2, maxR);
    const s = clamp(Number(smoothing), 0.08, 0.82);

    const theta = (Math.PI / 4) * s;
    const sinT = Math.sin(theta);
    const cosT = Math.cos(theta);
    const tanT = Math.tan(theta);

    const ax = r * (1 - sinT);
    const ay = r * (1 - cosT);
    const tx = ax + ay / tanT;
    const leg = ay / sinT;
    const p = Math.min(tx + leg * 1.85, Math.min(w, h) * 0.48);
    const c1 = tx + (p - tx) * 0.45;
    const c2 = tx;

    const f = (n) => Number(n.toFixed(2));

    return [
      // 顶边 → 右上角
      `M ${f(x0 + p)} ${f(y0)}`,
      `L ${f(x1 - p)} ${f(y0)}`,
      `C ${f(x1 - c1)} ${f(y0)} ${f(x1 - c2)} ${f(y0)} ${f(x1 - ax)} ${f(y0 + ay)}`,
      `A ${f(r)} ${f(r)} 0 0 1 ${f(x1 - ay)} ${f(y0 + ax)}`,
      `C ${f(x1)} ${f(y0 + c2)} ${f(x1)} ${f(y0 + c1)} ${f(x1)} ${f(y0 + p)}`,
      // 右边 → 右下角
      `L ${f(x1)} ${f(y1 - p)}`,
      `C ${f(x1)} ${f(y1 - c1)} ${f(x1)} ${f(y1 - c2)} ${f(x1 - ay)} ${f(y1 - ax)}`,
      `A ${f(r)} ${f(r)} 0 0 1 ${f(x1 - ax)} ${f(y1 - ay)}`,
      `C ${f(x1 - c2)} ${f(y1)} ${f(x1 - c1)} ${f(y1)} ${f(x1 - p)} ${f(y1)}`,
      // 底边 → 左下角
      `L ${f(x0 + p)} ${f(y1)}`,
      `C ${f(x0 + c1)} ${f(y1)} ${f(x0 + c2)} ${f(y1)} ${f(x0 + ax)} ${f(y1 - ay)}`,
      `A ${f(r)} ${f(r)} 0 0 1 ${f(x0 + ay)} ${f(y1 - ax)}`,
      `C ${f(x0)} ${f(y1 - c2)} ${f(x0)} ${f(y1 - c1)} ${f(x0)} ${f(y1 - p)}`,
      // 左边 → 左上角
      `L ${f(x0)} ${f(y0 + p)}`,
      `C ${f(x0)} ${f(y0 + c1)} ${f(x0)} ${f(y0 + c2)} ${f(x0 + ay)} ${f(y0 + ax)}`,
      `A ${f(r)} ${f(r)} 0 0 1 ${f(x0 + ax)} ${f(y0 + ay)}`,
      `C ${f(x0 + c2)} ${f(y0)} ${f(x0 + c1)} ${f(y0)} ${f(x0 + p)} ${f(y0)}`,
      'Z',
    ].join(' ');
  }

  /**
   * 为卡片和 Dock 生成像素精确的超椭圆双层光学边缘 SVG（零圆角裁切缺口）。
   */
  function renderSquircleRimSvg(width, height, radius, theme, uid) {
    if (!theme || theme.material === 'borderless') return '';
    const w = Math.max(4, Number(width) || 4);
    const h = Math.max(4, Number(height) || 4);
    const safeUid = String(uid || 'rim').replace(/[^a-zA-Z0-9_-]/g, '_');

    if (theme.rimGradientStops && theme.rimGradientStops.length >= 2) {
      const outerPath = buildSquirclePath(w, h, radius, 0.6, 0.45);
      const innerPath = buildSquirclePath(w, h, radius, 0.6, 1.3);
      const gradId = `fresnel_${safeUid}`;
      const stops = theme.rimGradientStops
        .map((st) => `<stop offset="${st.offset}" stop-color="${st.color}"/>`)
        .join('');
      const outerStroke = theme.outerContrastHairline
        ? `<path d="${outerPath}" fill="none" stroke="${theme.outerContrastHairline}" stroke-width="0.9"/>`
        : '';
      return `<svg class="squircle-rim" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true"><defs><linearGradient id="${gradId}" x1="0%" y1="0%" x2="100%" y2="100%">${stops}</linearGradient></defs>${outerStroke}<path d="${innerPath}" fill="none" stroke="url(#${gradId})" stroke-width="1.65"/></svg>`;
    }

    if (!theme.rimStrokeColor || theme.rimStrokeColor === 'transparent') return '';
    const rimPath = buildSquirclePath(w, h, radius, 0.6, 0.65);
    return `<svg class="squircle-rim" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true"><path d="${rimPath}" fill="none" stroke="${theme.rimStrokeColor}" stroke-width="1.15"/></svg>`;
  }

  /**
   * 解析 4 套离线程序化壁纸在归一化坐标 (u, v) ∈ [0,1]² 上的像素颜色。
   * 晨光与暗夜壁纸内置柔和光丝色彩层次，让液态玻璃的透明折射与哑光云母的均匀柔雾一眼分明。
   */
  function evaluateWallpaperPixel(wallpaperId, u, v) {
    const x = clamp(u, 0, 1);
    const y = clamp(v, 0, 1);
    switch (wallpaperId) {
      case 'split_half_contrast': {
        if (x < 0.5) {
          const ribbon = 0.5 + 0.5 * Math.sin(x * 11 + y * 5.2);
          const base = mixRgb([244, 247, 252], [202, 224, 252], ribbon * 0.42);
          return mixRgb(base, [252, 224, 212], Math.exp(-Math.hypot(x - 0.18, y - 0.32) * 3.6) * 0.45);
        }
        const ribbon = 0.5 + 0.5 * Math.sin((x - 0.5) * 10 - y * 5.5);
        const base = mixRgb([10, 15, 28], [26, 46, 86], ribbon * 0.52);
        return mixRgb(base, [18, 92, 128], Math.exp(-Math.hypot(x - 0.78, y - 0.64) * 3.5) * 0.48);
      }
      case 'obsidian_night': {
        const base = mixRgb([7, 11, 22], [15, 22, 42], y * 0.75 + x * 0.25);
        const wave1 = Math.exp(-Math.pow((y - (0.34 + 0.14 * Math.sin(x * Math.PI * 2.1))), 2) * 16);
        const wave2 = Math.exp(-Math.pow((y - (0.68 + 0.12 * Math.cos(x * Math.PI * 1.9 + 0.8))), 2) * 14);
        let col = mixRgb(base, [56, 130, 232], wave1 * 0.62);
        col = mixRgb(col, [20, 174, 168], wave2 * 0.46);
        col = mixRgb(col, [124, 77, 224], Math.exp(-Math.hypot(x - 0.78, y - 0.28) * 3.1) * 0.52);
        return col;
      }
      case 'vivid_abstract': {
        const wave = 0.5 + 0.5 * Math.sin(x * Math.PI * 2.2 + y * 2.4);
        const c1 = mixRgb([238, 108, 77], [56, 189, 248], wave);
        const c2 = mixRgb([124, 58, 237], [244, 180, 94], clamp(y * 0.85 + x * 0.25, 0, 1));
        return mixRgb(c1, c2, 0.48);
      }
      case 'daylight_minimal':
      default: {
        // 晨光流韵：清爽高明度白蓝底 + 柔和丝绸彩带（清晰展示浅色液态玻璃折射）
        const base = mixRgb([238, 244, 252], [218, 232, 250], y * 0.65 + x * 0.35);
        const silk1 = Math.exp(-Math.pow((y - (0.30 + 0.13 * Math.sin(x * Math.PI * 2.0))), 2) * 15);
        const silk2 = Math.exp(-Math.pow((y - (0.72 + 0.11 * Math.cos(x * Math.PI * 1.8))), 2) * 14);
        let col = mixRgb(base, [132, 196, 252], silk1 * 0.52);
        col = mixRgb(col, [252, 194, 168], silk2 * 0.48);
        col = mixRgb(col, [196, 181, 253], Math.exp(-Math.hypot(x - 0.72, y - 0.26) * 2.8) * 0.44);
        return col;
      }
    }
  }

  /**
   * 模拟 Rust 侧 64×36 局部壁纸网格：对卡片归一化区域做 5×5 均匀采样返回局部亮度与环境染光色。
   */
  function sampleLocalWallpaper(wallpaperId, rectNorm) {
    const rx = clamp(rectNorm?.x ?? 0.25, 0, 0.99);
    const ry = clamp(rectNorm?.y ?? 0.25, 0, 0.99);
    const rw = clamp(rectNorm?.w ?? 0.2, 0.01, 1 - rx);
    const rh = clamp(rectNorm?.h ?? 0.2, 0.01, 1 - ry);

    let rSum = 0;
    let gSum = 0;
    let bSum = 0;
    let lumaSum = 0;
    const steps = 5;
    for (let iy = 0; iy < steps; iy++) {
      for (let ix = 0; ix < steps; ix++) {
        const u = rx + ((ix + 0.5) / steps) * rw;
        const v = ry + ((iy + 0.5) / steps) * rh;
        const rgb = evaluateWallpaperPixel(wallpaperId, u, v);
        rSum += rgb[0];
        gSum += rgb[1];
        bSum += rgb[2];
        lumaSum += relativeLuminance(rgb);
      }
    }
    const n = steps * steps;
    const tintRgb = [Math.round(rSum / n), Math.round(gSum / n), Math.round(bSum / n)];
    const luma = lumaSum / n;
    return {
      luma: Number(luma.toFixed(4)),
      isLight: luma >= 0.42,
      tintRgb,
    };
  }

  function renderWallpaperToCanvas(canvas, wallpaperId) {
    if (!canvas || typeof canvas.getContext !== 'function') return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const w = Math.max(1, canvas.width);
    const h = Math.max(1, canvas.height);
    const img = ctx.createImageData(w, h);
    const data = img.data;
    for (let y = 0; y < h; y++) {
      const v = y / Math.max(1, h - 1);
      for (let x = 0; x < w; x++) {
        const u = x / Math.max(1, w - 1);
        const [r, g, b] = evaluateWallpaperPixel(wallpaperId, u, v);
        const idx = (y * w + x) * 4;
        data[idx] = r;
        data[idx + 1] = g;
        data[idx + 2] = b;
        data[idx + 3] = 255;
      }
    }
    ctx.putImageData(img, 0, 0);
  }

  /**
   * 材质-内容联动契约（SurfaceTheme）：
   * 不仅输出物理表面样式，还规定正文墨色、分割线、图表模式、强调色与 Dock 模糊策略。
   */
  function resolveSurfaceTheme(materialId, opts = {}) {
    const material = normalizeMaterialId(materialId);
    const local = opts.localSample || { luma: 0.2, isLight: false, tintRgb: [24, 32, 48] };
    const mode = opts.themeMode || 'auto';
    const isLight =
      material === 'obsidian'
        ? false
        : mode === 'light'
          ? true
          : mode === 'dark'
            ? false
            : Boolean(local.isLight);

    const accentBase = hexToRgb(opts.accentHex || (isLight ? '#0284c7' : '#38bdf8'));
    const glassIntensity = clamp(
      opts.glassIntensity === undefined || opts.glassIntensity === null ? 65 : Number(opts.glassIntensity),
      0,
      100
    );
    const gNorm = glassIntensity / 100;

    let effectiveBgRgb;
    let inkRgb;
    let resolvedLight = isLight;
    let mutedAlpha = 0.68;
    let hairlineRgba;
    let subSurfaceBg;
    let subSurfaceBorder;
    let chartMode = 'luminous_glass';
    let allowNeonGradient = true;
    let useDwmBlurOnDock = false;
    let glossy = false;
    let veilOpacity = 1.0;
    let glassHighlightOpacity = 0;
    let surfaceCss;
    let rimCss;
    let rimStrokeColor = isLight ? 'rgba(255, 255, 255, 0.72)' : 'rgba(255, 255, 255, 0.22)';
    let rimGradientStops = null;
    let outerContrastHairline = null;
    let shadowCss;
    let dropShadowCss = 'none';
    let textShadowCss = 'none';
    let accentPalette;

    switch (material) {
      case 'acrylic': {
        // 原味 Windows 11 Fluent 亚克力：中性灰白/炭黑高质感磨砂 + 细腻亚克力噪点 + Fluent 1px 顶亮底暗描边
        const acBase = isLight ? [252, 252, 252] : [40, 42, 46];
        const acAlpha = Number(lerp(isLight ? 0.80 : 0.82, isLight ? 0.64 : 0.66, gNorm).toFixed(2));
        const acBlur = Math.round(lerp(36, 22, gNorm));
        veilOpacity = acAlpha;
        glossy = false;
        effectiveBgRgb = mixRgb(local.tintRgb, acBase, acAlpha);
        inkRgb = isLight ? [24, 24, 27] : [244, 244, 246];
        mutedAlpha = 0.68;
        hairlineRgba = isLight ? 'rgba(0, 0, 0, 0.08)' : 'rgba(255, 255, 255, 0.09)';
        subSurfaceBg = isLight ? 'rgba(255, 255, 255, 0.68)' : 'rgba(255, 255, 255, 0.055)';
        subSurfaceBorder = isLight ? 'rgba(0, 0, 0, 0.075)' : 'rgba(255, 255, 255, 0.085)';
        chartMode = 'fluent_acrylic';
        allowNeonGradient = true;
        useDwmBlurOnDock = true;
        surfaceCss = `background: ${rgbCss(acBase, acAlpha)}; backdrop-filter: blur(${acBlur}px) saturate(125%);`;
        rimCss = isLight
          ? 'box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.78);'
          : 'box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.11);';
        outerContrastHairline = isLight ? 'rgba(0, 0, 0, 0.09)' : 'rgba(0, 0, 0, 0.44)';
        rimGradientStops = isLight
          ? [
              { offset: '0%', color: 'rgba(255, 255, 255, 0.72)' },
              { offset: '45%', color: 'rgba(255, 255, 255, 0.25)' },
              { offset: '100%', color: 'rgba(0, 0, 0, 0.08)' },
            ]
          : [
              { offset: '0%', color: 'rgba(255, 255, 255, 0.18)' },
              { offset: '50%', color: 'rgba(255, 255, 255, 0.08)' },
              { offset: '100%', color: 'rgba(255, 255, 255, 0.05)' },
            ];
        rimStrokeColor = isLight ? 'rgba(0, 0, 0, 0.08)' : 'rgba(255, 255, 255, 0.10)';
        shadowCss = isLight
          ? '0 2px 6px rgba(0, 0, 0, 0.06), 0 10px 24px rgba(0, 0, 0, 0.09)'
          : '0 3px 10px rgba(0, 0, 0, 0.36), 0 16px 32px rgba(0, 0, 0, 0.34)';
        dropShadowCss = isLight
          ? 'drop-shadow(0 2px 4px rgba(0, 0, 0, 0.06)) drop-shadow(0 10px 22px rgba(0, 0, 0, 0.09))'
          : 'drop-shadow(0 3px 8px rgba(0, 0, 0, 0.38)) drop-shadow(0 14px 28px rgba(0, 0, 0, 0.34))';
        accentPalette = {
          primary: isLight ? '#0067c0' : '#60cdff',
          secondary: isLight ? '#4f46e5' : '#a78bfa',
          warn: isLight ? '#c2410c' : '#fce100',
          ok: isLight ? '#0f7b0f' : '#6ccb5f',
        };
        break;
      }
      case 'paper': {
        effectiveBgRgb = isLight ? [244, 241, 234] : [30, 29, 27];
        inkRgb = isLight ? [26, 25, 22] : [236, 232, 222];
        mutedAlpha = 0.64;
        hairlineRgba = rgbCss(inkRgb, 0.14);
        subSurfaceBg = isLight ? 'rgba(26, 25, 22, 0.045)' : 'rgba(236, 232, 222, 0.055)';
        subSurfaceBorder = isLight ? 'rgba(26, 25, 22, 0.12)' : 'rgba(236, 232, 222, 0.13)';
        chartMode = 'monochrome_ink';
        allowNeonGradient = false;
        useDwmBlurOnDock = false;
        surfaceCss = isLight
          ? 'background: #f4f1ea;'
          : 'background: #1e1d1b;';
        rimCss = '';
        rimStrokeColor = isLight ? 'rgba(36, 33, 28, 0.16)' : 'rgba(236, 232, 222, 0.15)';
        shadowCss = isLight
          ? '0 2px 5px rgba(32, 26, 18, 0.10), 0 14px 30px rgba(32, 26, 18, 0.11)'
          : '0 2px 6px rgba(0, 0, 0, 0.42), 0 16px 32px rgba(0, 0, 0, 0.36)';
        dropShadowCss = isLight
          ? 'drop-shadow(0 2px 4px rgba(32, 26, 18, 0.10)) drop-shadow(0 14px 26px rgba(32, 26, 18, 0.12))'
          : 'drop-shadow(0 2px 5px rgba(0, 0, 0, 0.42)) drop-shadow(0 16px 28px rgba(0, 0, 0, 0.38))';
        const inkAccent = isLight ? [44, 41, 36] : [224, 219, 208];
        const inkSecondary = isLight ? [120, 113, 102] : [168, 162, 150];
        accentPalette = {
          primary: rgbCss(inkAccent),
          secondary: rgbCss(inkSecondary),
          warn: rgbCss(isLight ? [138, 62, 34] : [214, 152, 112]),
          ok: rgbCss(inkAccent),
        };
        break;
      }
      case 'metal': {
        effectiveBgRgb = isLight ? [210, 215, 223] : [33, 37, 46];
        inkRgb = isLight ? [18, 24, 38] : [234, 240, 248];
        mutedAlpha = 0.68;
        hairlineRgba = rgbCss(inkRgb, 0.14);
        subSurfaceBg = isLight ? 'rgba(255, 255, 255, 0.44)' : 'rgba(8, 10, 15, 0.34)';
        subSurfaceBorder = isLight ? 'rgba(15, 23, 42, 0.14)' : 'rgba(0, 0, 0, 0.44)';
        chartMode = 'cnc_precision';
        allowNeonGradient = false;
        useDwmBlurOnDock = false;
        surfaceCss = isLight
          ? 'background: linear-gradient(155deg, #e7ebf0 0%, #cfd5df 54%, #bec5d1 100%);'
          : 'background: linear-gradient(155deg, #353b47 0%, #222630 52%, #171a22 100%);';
        rimCss = isLight
          ? 'box-shadow: inset 0 1px 0 rgba(255,255,255,0.95), inset 0 -2px 4px rgba(15,23,42,0.12);'
          : 'box-shadow: inset 0 1px 0 rgba(255,255,255,0.24), inset 0 -2px 4px rgba(0,0,0,0.52);';
        rimStrokeColor = isLight ? 'rgba(255, 255, 255, 0.85)' : 'rgba(116, 128, 148, 0.55)';
        shadowCss = isLight
          ? '0 2px 0 #9aa2b0, 0 4px 10px rgba(15, 23, 42, 0.14), 0 18px 34px rgba(15, 23, 42, 0.14)'
          : '0 2px 0 #0e1015, 0 5px 14px rgba(0, 0, 0, 0.50), 0 20px 38px rgba(0, 0, 0, 0.42)';
        dropShadowCss = isLight
          ? 'drop-shadow(0 2px 0 #9aa2b0) drop-shadow(0 14px 28px rgba(15, 23, 42, 0.18))'
          : 'drop-shadow(0 2px 0 #0e1015) drop-shadow(0 18px 34px rgba(0, 0, 0, 0.52))';
        accentPalette = {
          primary: isLight ? '#0f766e' : '#34d399',
          secondary: isLight ? '#0369a1' : '#38bdf8',
          warn: isLight ? '#b45309' : '#fb923c',
          ok: isLight ? '#047857' : '#34d399',
        };
        break;
      }
      case 'obsidian': {
        resolvedLight = false;
        effectiveBgRgb = mixRgb(local.tintRgb, [12, 14, 21], 0.88);
        inkRgb = [246, 248, 252];
        mutedAlpha = 0.64;
        hairlineRgba = 'rgba(255, 255, 255, 0.10)';
        subSurfaceBg = 'rgba(255, 255, 255, 0.055)';
        subSurfaceBorder = 'rgba(255, 255, 255, 0.09)';
        chartMode = 'obsidian_glow';
        allowNeonGradient = true;
        useDwmBlurOnDock = false;
        surfaceCss =
          'background: linear-gradient(150deg, rgba(28, 32, 46, 0.92) 0%, rgba(12, 14, 21, 0.95) 60%, rgba(8, 10, 16, 0.97) 100%); backdrop-filter: blur(22px) saturate(130%);';
        rimCss =
          'box-shadow: inset 0 1px 0 rgba(226, 238, 255, 0.22), inset 0 -1px 0 rgba(0, 0, 0, 0.6);';
        rimStrokeColor = 'rgba(255, 255, 255, 0.15)';
        shadowCss = '0 3px 10px rgba(0, 0, 0, 0.52), 0 22px 46px rgba(0, 0, 0, 0.52)';
        dropShadowCss = 'drop-shadow(0 3px 8px rgba(0, 0, 0, 0.55)) drop-shadow(0 20px 40px rgba(0, 0, 0, 0.52))';
        glossy = true;
        veilOpacity = 0.94;
        accentPalette = {
          primary: rgbCss(mixRgb(accentBase, [125, 211, 252], 0.35)),
          secondary: '#a78bfa',
          warn: '#fbbf24',
          ok: '#34d399',
        };
        break;
      }
      case 'mica': {
        // 哑光云母：90% 高浓哑光雾面陶瓷质感，完全看不到壁纸细节，仅温和染入 ~10% 壁纸环境色温；零镜面高光
        const micaBase = isLight ? [245, 246, 249] : [25, 28, 36];
        const micaTinted = mixRgb(micaBase, local.tintRgb, isLight ? 0.10 : 0.12);
        const micaAlpha = isLight ? 0.92 : 0.90;
        veilOpacity = micaAlpha;
        glossy = false;
        effectiveBgRgb = mixRgb(local.tintRgb, micaTinted, micaAlpha);
        inkRgb = isLight ? [18, 24, 38] : [238, 242, 248];
        mutedAlpha = 0.66;
        hairlineRgba = rgbCss(inkRgb, 0.10);
        subSurfaceBg = isLight ? 'rgba(15, 23, 42, 0.045)' : 'rgba(255, 255, 255, 0.06)';
        subSurfaceBorder = isLight ? 'rgba(15, 23, 42, 0.07)' : 'rgba(255, 255, 255, 0.08)';
        chartMode = 'soft_mica';
        allowNeonGradient = true;
        useDwmBlurOnDock = true;
        surfaceCss = `background: ${rgbCss(micaTinted, micaAlpha)}; backdrop-filter: blur(56px) saturate(108%);`;
        rimCss = '';
        rimStrokeColor = isLight ? 'rgba(15, 23, 42, 0.10)' : 'rgba(255, 255, 255, 0.09)';
        shadowCss = isLight
          ? '0 2px 6px rgba(15, 23, 42, 0.05), 0 12px 26px rgba(15, 23, 42, 0.07)'
          : '0 2px 8px rgba(0, 0, 0, 0.28), 0 14px 28px rgba(0, 0, 0, 0.26)';
        dropShadowCss = isLight
          ? 'drop-shadow(0 2px 5px rgba(15, 23, 42, 0.06)) drop-shadow(0 12px 24px rgba(15, 23, 42, 0.08))'
          : 'drop-shadow(0 2px 6px rgba(0, 0, 0, 0.30)) drop-shadow(0 14px 26px rgba(0, 0, 0, 0.28))';
        accentPalette = {
          primary: rgbCss(accentBase),
          secondary: isLight ? '#6366f1' : '#a78bfa',
          warn: isLight ? '#d97706' : '#fbbf24',
          ok: isLight ? '#059669' : '#34d399',
        };
        break;
      }
      case 'borderless': {
        // 先按实际对比度决定最终墨色极性，再统一推导阴影、强调色与柔和底衬保护（绝不产生黑字配黑影）
        const lightInk = [252, 253, 255];
        const darkInk = [12, 18, 30];
        const cLightInk = contrastRatio(lightInk, local.tintRgb);
        const cDarkInk = contrastRatio(darkInk, local.tintRgb);
        const useDarkInk = cDarkInk >= cLightInk;
        inkRgb = useDarkInk ? darkInk : lightInk;
        resolvedLight = useDarkInk;
        const rawContrast = Math.max(cLightInk, cDarkInk);
        let scrimCss = 'background: transparent;';
        if (rawContrast < 4.5) {
          const scrimRgb = useDarkInk ? [250, 252, 255] : [10, 14, 24];
          effectiveBgRgb = mixRgb(local.tintRgb, scrimRgb, 0.52);
          scrimCss = `background: radial-gradient(ellipse at center, ${rgbCss(scrimRgb, 0.46)} 0%, ${rgbCss(scrimRgb, 0.16)} 74%, transparent 100%);`;
        } else {
          effectiveBgRgb = local.tintRgb;
        }
        mutedAlpha = 0.78;
        hairlineRgba = rgbCss(inkRgb, 0.20);
        subSurfaceBg = useDarkInk ? 'rgba(15, 23, 42, 0.08)' : 'rgba(255, 255, 255, 0.13)';
        subSurfaceBorder = 'transparent';
        chartMode = 'editorial_poster';
        allowNeonGradient = true;
        useDwmBlurOnDock = false;
        surfaceCss = scrimCss;
        rimCss = '';
        rimStrokeColor = 'transparent';
        shadowCss = 'none';
        textShadowCss = useDarkInk
          ? '0 1px 10px rgba(255, 255, 255, 0.78), 0 0 2px rgba(255, 255, 255, 0.90)'
          : '0 2px 14px rgba(0, 0, 0, 0.62), 0 1px 3px rgba(0, 0, 0, 0.72)';
        accentPalette = {
          primary: useDarkInk ? '#0369a1' : '#7dd3fc',
          secondary: useDarkInk ? '#4f46e5' : '#c4b5fd',
          warn: useDarkInk ? '#b45309' : '#fcd34d',
          ok: useDarkInk ? '#047857' : '#6ee7b7',
        };
        break;
      }
      case 'liquid_glass':
      default: {
        // 液态玻璃：由 glassIntensity (0..100) 连续调控「轻雾收敛 <-> 极致通透水晶」
        const oppositePolarity = Boolean(local.isLight) !== Boolean(isLight);
        const veilRgb = isLight ? [255, 255, 255] : [10, 16, 28];
        const samePolVeil = Number(lerp(isLight ? 0.56 : 0.58, isLight ? 0.14 : 0.16, gNorm).toFixed(2));
        const oppPolVeil = Number(lerp(isLight ? 0.76 : 0.78, isLight ? 0.62 : 0.64, gNorm).toFixed(2));
        veilOpacity = oppositePolarity ? oppPolVeil : samePolVeil;
        glossy = true;
        glassHighlightOpacity = Number(lerp(0.22, 1.0, gNorm).toFixed(2));
        const blurPx = Math.round(lerp(28, 9, gNorm));
        const satPct = Math.round(lerp(145, 230, gNorm));

        effectiveBgRgb = mixRgb(local.tintRgb, veilRgb, veilOpacity);
        inkRgb = isLight ? [10, 18, 34] : [250, 252, 255];
        mutedAlpha = 0.74;
        hairlineRgba = rgbCss(inkRgb, 0.14);
        subSurfaceBg = isLight
          ? `rgba(255, 255, 255, ${Number(lerp(0.50, 0.28, gNorm).toFixed(2))})`
          : `rgba(255, 255, 255, ${Number(lerp(0.11, 0.07, gNorm).toFixed(2))})`;
        subSurfaceBorder = isLight ? 'rgba(255, 255, 255, 0.80)' : 'rgba(255, 255, 255, 0.20)';
        chartMode = 'luminous_glass';
        allowNeonGradient = true;
        useDwmBlurOnDock = true;
        const aTop = Number(clamp(veilOpacity + 0.08, 0.12, 0.88).toFixed(2));
        const aMid = Number(clamp(veilOpacity - 0.06, 0.08, 0.82).toFixed(2));
        const aBot = Number(clamp(veilOpacity + 0.02, 0.10, 0.86).toFixed(2));
        surfaceCss = isLight
          ? `background: linear-gradient(138deg, rgba(255,255,255,${aTop}) 0%, rgba(242,248,255,${aMid}) 48%, rgba(226,240,255,${aBot}) 100%); backdrop-filter: blur(${blurPx}px) saturate(${satPct}%) brightness(1.06);`
          : `background: linear-gradient(138deg, rgba(16,26,46,${aTop}) 0%, rgba(8,14,26,${aMid}) 52%, rgba(12,22,42,${aBot}) 100%); backdrop-filter: blur(${blurPx}px) saturate(${satPct}%) brightness(1.08);`;
        const hi = glassHighlightOpacity;
        rimCss = isLight
          ? `box-shadow: inset 0 2px 10px rgba(255,255,255,${Number((0.68 * hi).toFixed(2))}), inset 0 -2px 8px rgba(125,211,252,${Number((0.24 * hi).toFixed(2))});`
          : `box-shadow: inset 0 2px 12px rgba(255,255,255,${Number((0.24 * hi).toFixed(2))}), inset 0 -2px 10px rgba(56,189,248,${Number((0.20 * hi).toFixed(2))});`;
        outerContrastHairline = isLight
          ? 'rgba(15, 23, 42, 0.14)'
          : 'rgba(255, 255, 255, 0.14)';
        rimGradientStops = isLight
          ? [
              { offset: '0%', color: `rgba(255, 255, 255, ${Number(lerp(0.65, 1.0, gNorm).toFixed(2))})` },
              { offset: '34%', color: `rgba(255, 255, 255, ${Number(lerp(0.18, 0.40, gNorm).toFixed(2))})` },
              { offset: '66%', color: `rgba(125, 211, 252, ${Number(lerp(0.14, 0.62, gNorm).toFixed(2))})` },
              { offset: '100%', color: `rgba(255, 255, 255, ${Number(lerp(0.55, 0.94, gNorm).toFixed(2))})` },
            ]
          : [
              { offset: '0%', color: `rgba(255, 255, 255, ${Number(lerp(0.36, 0.88, gNorm).toFixed(2))})` },
              { offset: '34%', color: `rgba(255, 255, 255, ${Number(lerp(0.08, 0.18, gNorm).toFixed(2))})` },
              { offset: '68%', color: `rgba(56, 189, 248, ${Number(lerp(0.14, 0.54, gNorm).toFixed(2))})` },
              { offset: '100%', color: `rgba(255, 255, 255, ${Number(lerp(0.28, 0.64, gNorm).toFixed(2))})` },
            ];
        rimStrokeColor = isLight ? 'rgba(255, 255, 255, 0.92)' : 'rgba(255, 255, 255, 0.42)';
        shadowCss = isLight
          ? '0 2px 6px rgba(15, 23, 42, 0.08), 0 18px 36px rgba(15, 23, 42, 0.14)'
          : '0 3px 10px rgba(0, 0, 0, 0.36), 0 20px 44px rgba(0, 0, 0, 0.42)';
        dropShadowCss = isLight
          ? 'drop-shadow(0 1px 2px rgba(15, 23, 42, 0.10)) drop-shadow(0 14px 28px rgba(15, 23, 42, 0.14))'
          : 'drop-shadow(0 2px 6px rgba(0, 0, 0, 0.38)) drop-shadow(0 18px 36px rgba(0, 0, 0, 0.44))';
        accentPalette = {
          primary: rgbCss(accentBase),
          secondary: isLight ? '#6366f1' : '#a78bfa',
          warn: isLight ? '#d97706' : '#fbbf24',
          ok: isLight ? '#059669' : '#34d399',
        };
        break;
      }
    }

    return {
      material,
      label: MATERIAL_LABELS[material],
      isLight: resolvedLight,
      inkRgb,
      inkCss: rgbCss(inkRgb),
      mutedCss: rgbCss(inkRgb, mutedAlpha),
      subtleCss: rgbCss(inkRgb, mutedAlpha * 0.72),
      effectiveBgRgb,
      hairlineRgba,
      subSurfaceBg,
      subSurfaceBorder,
      chartMode,
      allowNeonGradient,
      useDwmBlurOnDock,
      glossy,
      veilOpacity,
      glassIntensity,
      glassHighlightOpacity,
      surfaceCss,
      rimCss,
      rimStrokeColor,
      rimGradientStops,
      outerContrastHairline,
      shadowCss,
      dropShadowCss,
      textShadowCss,
      accentPalette,
      localTintCss: rgbCss(local.tintRgb, 0.24),
    };
  }

  return {
    MATERIAL_IDS,
    MATERIAL_LABELS,
    MATERIAL_DESCRIPTIONS,
    WALLPAPERS,
    normalizeMaterialId,
    buildSquirclePath,
    renderSquircleRimSvg,
    evaluateWallpaperPixel,
    sampleLocalWallpaper,
    renderWallpaperToCanvas,
    relativeLuminance,
    contrastRatio,
    resolveSurfaceTheme,
    rgbCss,
  };
});
