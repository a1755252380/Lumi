use lumi_core::expressions::Expression;
use lumi_render::canvas::Canvas;
use windows::{Win32::Graphics::Direct2D::Common::D2D1_COLOR_F, core::Result};

use crate::{
    DockEdge, IslandState,
    motion::{Entrance, EntranceStyle, Gesture, Squeeze, SqueezeLevel, SqueezeStyle},
};

use super::{Palette, rect, rounded, with_alpha};

fn hand(canvas: &Canvas, x: f32, y: f32, w: f32, h: f32, color: D2D1_COLOR_F) -> Result<()> {
    canvas.solid_round_rect(
        rounded(
            rect(x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0),
            w.min(h) / 2.0,
        ),
        color,
    )
}

pub(super) fn draw_gesture(
    canvas: &Canvas,
    gesture: Gesture,
    x: f32,
    y: f32,
    time: f32,
    alpha: f32,
    palette: &Palette,
) -> Result<()> {
    let ink = with_alpha(palette.ink, alpha);
    let accent = with_alpha(palette.accent, alpha);
    let swing = (time * 12.0).sin();
    let tap = swing.abs();
    match gesture {
        Gesture::Wave | Gesture::Beckon => {
            let dy = if gesture == Gesture::Wave { -5.0 } else { 1.0 };
            hand(
                canvas,
                x + 29.0 + 2.0 * swing,
                y + dy + 2.0 * tap,
                6.0,
                10.0,
                ink,
            )
        }
        Gesture::Peace => {
            for sign in [-1.0, 1.0] {
                let cx = x + sign * (28.0 + swing);
                canvas.stroke_polyline(
                    &[(cx - 2.5, y - 6.0), (cx, y + 2.0), (cx + 3.0, y - 5.0)],
                    2.0,
                    ink,
                )?;
            }
            Ok(())
        }
        Gesture::ThumbsUp => {
            hand(canvas, x + 28.0, y + 4.0 - tap * 2.0, 8.0, 6.0, ink)?;
            hand(canvas, x + 26.0, y - tap * 2.0, 4.0, 9.0, ink)
        }
        Gesture::Heart => {
            let cy = y + 9.5 - tap;
            let heart = [
                (x, cy + 3.0),
                (x - 4.0, cy - 0.5),
                (x - 2.0, cy - 2.5),
                (x, cy - 1.0),
                (x + 2.0, cy - 2.5),
                (x + 4.0, cy - 0.5),
                (x, cy + 3.0),
            ];
            canvas.stroke_polyline(&heart, 1.5, accent)?;
            hand(canvas, x - 9.0, cy + 1.0, 5.0, 5.0, ink)?;
            hand(canvas, x + 9.0, cy + 1.0, 5.0, 5.0, ink)
        }
        Gesture::Raise => hand(canvas, x + 27.0, y - 4.0 - tap * 3.0, 5.0, 13.0, accent),
        Gesture::Wipe => hand(canvas, x + 19.0 + swing * 5.0, y - 8.0, 9.0, 4.0, ink),
        _ => {
            for side in [-1.0, 1.0] {
                let (dx, dy, w, h, color) = match gesture {
                    Gesture::Clap => (24.0 - 15.0 * tap, 10.0, 6.0, 6.0, ink),
                    Gesture::Cover => (9.0 + tap, -1.5 + tap, 9.0, 7.0, ink),
                    Gesture::ChinRest => (14.0, 9.0 - tap, 8.0, 4.0, ink),
                    Gesture::Beat => (28.0, 3.0 + side * swing * 4.0, 6.0, 5.0, accent),
                    Gesture::Typing => (24.0, 10.0 + side * swing * 2.0, 8.0, 4.0, ink),
                    Gesture::Push => (25.0 + 7.0 * tap, 5.0, 7.0, 5.0, accent),
                    Gesture::Shrug => (27.0 + tap * 2.0, 6.0 - tap * 4.0, 8.0, 4.0, ink),
                    Gesture::Stretch => (24.0 + tap * 4.0, -3.0 - tap * 4.0, 5.0, 11.0, ink),
                    _ => unreachable!(),
                };
                hand(canvas, x + side * dx, y + dy, w, h, color)?;
            }
            Ok(())
        }
    }
}

pub(super) fn squeeze(
    canvas: &Canvas,
    width: f32,
    height: f32,
    state: &IslandState,
    squeeze: Squeeze,
    faces: bool,
    hands: bool,
) -> Result<()> {
    let palette = Palette::new(state.light_mode);
    let box_rect = rect(0.0, 0.0, width, height);
    canvas.solid_round_rect(rounded(box_rect, width.min(height) / 2.0), palette.fill)?;
    if !faces {
        return Ok(());
    }
    let (face, gesture) = match squeeze.style {
        SqueezeStyle::Peek => (Expression::Peek, None),
        SqueezeStyle::Struggle => (Expression::Squeezed, Some(Gesture::Push)),
        SqueezeStyle::Push => (Expression::Pushing, Some(Gesture::Push)),
        SqueezeStyle::Pout => (Expression::Sad, Some(Gesture::Shrug)),
    };
    let t = squeeze.time;
    let settle = (1.0 - t / 0.9).clamp(0.0, 1.0);
    let sway_amp = match squeeze.level {
        SqueezeLevel::Half => 1.6,
        SqueezeLevel::Full => 2.3,
    };
    let sway = if matches!(squeeze.style, SqueezeStyle::Struggle | SqueezeStyle::Push) {
        (t * 30.0).sin() * settle * sway_amp
    } else {
        0.0
    };
    let x = width / 2.0;
    let y = height / 2.0;
    canvas.with_clip(box_rect, || {
        canvas.with_jelly_transform(
            x,
            y,
            (width / 76.0).min(1.0),
            (height / 29.0).min(1.0),
            0.0,
            0.0,
            || {
                if let Some(art) = super::super::robot_face::artwork(face, state.light_mode, 0) {
                    let bitmap = canvas.artwork_bitmap(art)?;
                    canvas.draw_bitmap(
                        &bitmap,
                        rect(x + sway - 24.0, y - 12.0, x + sway + 24.0, y + 12.0),
                    );
                }
                if let Some(gesture) = gesture.filter(|_| hands) {
                    draw_gesture(canvas, gesture, x, y, t, 1.0, &palette)?;
                }
                Ok(())
            },
        )
    })
}

pub(super) fn entrance(
    canvas: &Canvas,
    width: f32,
    height: f32,
    state: &IslandState,
    entrance: Entrance,
    config: &lumi_core::config::Island,
    draw: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let p = entrance.progress();
    let ease = |t: f32| 1.0 - (1.0 - t).powi(3);
    let horizontal = matches!(state.edge(), DockEdge::Top | DockEdge::Bottom);
    let (x, y) = match state.edge() {
        DockEdge::Top => (width / 2.0, 0.0),
        DockEdge::Bottom => (width / 2.0, height),
        DockEdge::Left => (0.0, height / 2.0),
        DockEdge::Right => (width, height / 2.0),
    };
    let bounds = rect(0.0, 0.0, width, height);
    if entrance.style == EntranceStyle::Pull && p < 0.44 {
        let depth = width
            .min(height)
            .min(config.squeeze_thickness.clamp(6, 14) as f32);
        let (left, top, w, h) = match state.edge() {
            DockEdge::Top => (0.0, 0.0, width, depth),
            DockEdge::Bottom => (0.0, height - depth, width, depth),
            DockEdge::Left => (0.0, 0.0, depth, height),
            DockEdge::Right => (width - depth, 0.0, depth, height),
        };
        let style = if p < 0.18 {
            SqueezeStyle::Peek
        } else {
            SqueezeStyle::Push
        };
        return canvas.with_translation(left, top, || {
            squeeze(
                canvas,
                w,
                h,
                state,
                Squeeze {
                    level: SqueezeLevel::Full,
                    style,
                    thickness: depth,
                    time: entrance.time,
                },
                config.robot_expressions,
                config.robot_gestures,
            )
        });
    }
    let spring = |t: f32| {
        let rest = 1.0 - t;
        1.0 - rest * rest * (3.0 * rest - 2.0)
    };
    let (along, depth, alpha) = match entrance.style {
        EntranceStyle::Pull => (1.0, 0.28 + 0.72 * spring((p - 0.44) / 0.56), 1.0),
        EntranceStyle::Slide => (1.0, 1.0, 1.0),
        EntranceStyle::Liquid => (0.60 + 0.4 * ease(p), 0.14 + 0.86 * spring(p), 1.0),
        EntranceStyle::Spring => (1.0, 0.14 + 0.86 * spring(p), 1.0),
        EntranceStyle::Scan => (1.0, ease(p).max(0.1), (0.25 + p * 2.0).min(1.0)),
        EntranceStyle::Portal => (0.14 + 0.86 * ease(p), 0.08 + 0.92 * spring(p), ease(p)),
    };
    let (sx, sy) = if horizontal {
        (along, depth)
    } else {
        (depth, along)
    };
    if entrance.style == EntranceStyle::Slide {
        let offset = (1.0 - ease(p)) * 0.85;
        let (dx, dy) = match state.edge() {
            DockEdge::Top => (0.0, -height * offset),
            DockEdge::Bottom => (0.0, height * offset),
            DockEdge::Left => (-width * offset, 0.0),
            DockEdge::Right => (width * offset, 0.0),
        };
        canvas.with_clip(bounds, || canvas.with_translation(dx, dy, draw))?;
    } else {
        canvas.with_opacity(bounds, alpha, || {
            canvas.with_jelly_transform(x, y, sx, sy, 0.0, 0.0, draw)
        })?;
    }
    let palette = Palette::new(state.light_mode);
    if matches!(entrance.style, EntranceStyle::Scan | EntranceStyle::Portal) {
        let color = with_alpha(palette.accent, (1.0 - p) * 0.9);
        let scan_depth = if entrance.style == EntranceStyle::Scan {
            ease(p)
        } else {
            0.0
        };
        let points = match state.edge() {
            DockEdge::Top => [
                (2.0, height * scan_depth),
                (width - 2.0, height * scan_depth),
            ],
            DockEdge::Bottom => [
                (2.0, height * (1.0 - scan_depth)),
                (width - 2.0, height * (1.0 - scan_depth)),
            ],
            DockEdge::Left => [
                (width * scan_depth, 2.0),
                (width * scan_depth, height - 2.0),
            ],
            DockEdge::Right => [
                (width * (1.0 - scan_depth), 2.0),
                (width * (1.0 - scan_depth), height - 2.0),
            ],
        };
        canvas.stroke_polyline(&points, 1.8, color)?;
    } else if entrance.style == EntranceStyle::Pull
        && p > 0.65
        && config.robot_gestures
        && config.robot_expressions
    {
        draw_gesture(
            canvas,
            Gesture::Wipe,
            width / 2.0,
            height / 2.0,
            entrance.time,
            (1.0 - p) / 0.35,
            &palette,
        )?;
    }
    Ok(())
}
