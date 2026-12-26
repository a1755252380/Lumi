//! 桌面小组件与 Dock 共用的物理表面兼容适配层。
//!
//! 全部 7 套物理材质（`liquid_glass` / `acrylic` / `mica` / `metal` / `paper` / `obsidian` / `borderless`）、
//! G2 超椭圆几何、同心圆角、双层物理阴影与悬停微光均由 `crate::surface` 统一实现。

use super::*;
use crate::{
    surface::{SurfaceOptions, SurfaceTheme},
    wallpaper::WallpaperViewport,
};

/// 公共表面绘制入口（Dock 与常规圆角容器调用）。
pub fn draw_surface(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
) -> windows::core::Result<()> {
    draw_surface_ex(
        c, b, r, light, key, alpha, border, 0.0, None, 65, None, false, false, false,
    )?;
    Ok(())
}

/// 带壁纸光学折射视口的公共表面绘制入口（供 Dock 统一材质与桌面组件调用，零直角溢出）。
#[allow(clippy::too_many_arguments)]
pub fn draw_surface_with_wallpaper(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
    wallpaper: Option<WallpaperViewport>,
) -> windows::core::Result<()> {
    draw_surface_ex(
        c, b, r, light, key, alpha, border, 0.0, wallpaper, 65, None, false, false, false,
    )?;
    Ok(())
}

/// 带完整光学选项（悬停进度、壁纸视口、通透度、光标微光、实时 DWM 模糊标志、动态壁纸兜底）的统一材质入口。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_surface_ex(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
    hover: f32,
    wallpaper: Option<WallpaperViewport>,
    glass_intensity: u32,
    pointer_local: Option<[f32; 2]>,
    use_live_backdrop: bool,
    adaptive_ink: bool,
    live_wallpaper: bool,
) -> windows::core::Result<SurfaceTheme> {
    let mut opts = SurfaceOptions::new(key, light);
    opts.alpha = alpha;
    opts.border = border;
    opts.hover = hover;
    opts.wallpaper = wallpaper;
    opts.glass_intensity = glass_intensity;
    opts.pointer_local = pointer_local;
    opts.use_live_backdrop = use_live_backdrop;
    opts.adaptive_ink = adaptive_ink;
    opts.live_wallpaper = live_wallpaper;
    crate::surface::draw_surface(c, b, r, opts)
}
