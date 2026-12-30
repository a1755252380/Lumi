//! 复用静态卡片的 Direct2D 绘制命令与 `ActionHit` 热区列表。
//! 粒子和交互仍在原画布合成，不增加全屏交换链。

use super::*;
use windows::Win32::Graphics::Direct2D::{
    Common::D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_INTERPOLATION_MODE_LINEAR, ID2D1CommandList, ID2D1DeviceContext, ID2D1Image,
};

#[derive(Default)]
pub(crate) struct CardCache {
    config: Option<DesktopWidgets>,
    recorder: Option<ID2D1DeviceContext>,
    slots: Vec<Option<Entry>>,
}

struct Entry {
    commands: ID2D1CommandList,
    actions: Vec<ActionHit>,
    view: WallpaperViewport,
    dpi: [f32; 2],
    light: bool,
    glass_intensity: u32,
    live_wallpaper: bool,
    motion_allowed: bool,
    generation: u64,
    time: [u16; 6],
    calendar_month_offset: i32,
    metrics: [f32; 2],
    history_digest: u64,
    ext_digest: u64,
    weather: Option<WeatherSnapshot>,
    devices: Vec<WirelessDevice>,
    companion: Option<CompanionWidgetInfo>,
}

fn hash_ext_data(kind: usize, data: &Data) -> u64 {
    use std::hash::{Hash, Hasher};
    if kind < 10 {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match kind {
        10 => {
            if let Some(f) = data.focus {
                true.hash(&mut h);
                f.task.hash(&mut h);
                f.total_seconds.hash(&mut h);
                f.remaining_seconds.hash(&mut h);
                f.running.hash(&mut h);
                f.is_break.hash(&mut h);
            }
        }
        12 => {
            if let Some(p) = data.photo {
                true.hash(&mut h);
                p.title.hash(&mut h);
                p.caption.hash(&mut h);
                p.exif.hash(&mut h);
                p.index.hash(&mut h);
                p.total.hash(&mut h);
            }
        }
        13 => {
            data.mixer_sessions.len().hash(&mut h);
            for s in data.mixer_sessions {
                s.id.hash(&mut h);
                s.app_name.hash(&mut h);
                s.volume.to_bits().hash(&mut h);
                s.muted.hash(&mut h);
            }
        }
        14 => {
            if let Some(q) = data.ai_quota {
                true.hash(&mut h);
                q.hash(&mut h);
            }
        }
        15 => {
            if let Some(p) = data.parcel {
                true.hash(&mut h);
                p.hash(&mut h);
            }
        }
        17 => {
            if let Some(m) = data.mail {
                true.hash(&mut h);
                m.account_label.hash(&mut h);
                m.unread_count.hash(&mut h);
                m.latest_subject.hash(&mut h);
                m.authorized.hash(&mut h);
            }
        }
        _ => {}
    }
    h.finish()
}

fn hash_history(cpu_history: &[f32], mem_history: &[f32], gpu: Option<f32>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |v: u32| {
        h ^= u64::from(v);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    feed(cpu_history.len() as u32);
    for &x in cpu_history {
        feed(x.to_bits());
    }
    feed(mem_history.len() as u32);
    for &x in mem_history {
        feed(x.to_bits());
    }
    if let Some(g) = gpu {
        feed(1);
        feed(g.to_bits());
    } else {
        feed(0);
    }
    h
}

/// 尝试回放已缓存的静态卡片命令列表；命中或新录制成功时返回该卡的 `Vec<ActionHit>`。
pub(super) fn replay(
    canvas: &Canvas,
    cfg: &DesktopWidgets,
    slot: usize,
    light: bool,
    data: &Data,
    state: WidgetFrameState,
) -> Option<Vec<ActionHit>> {
    let kind = cfg.kind(slot);
    // 音乐卡片含实时频谱与唱片旋转。预览、动态壁纸、固定测试时间与悬停动画保留直接绘制路径。
    if !cfg.enabled
        || slot >= cfg.slot_count()
        || kind == 1
        || kind == 9
        || state.hover != 0.0
        || data.now.is_some()
    {
        return None;
    }
    let view = state.wallpaper?;
    // 跨屏时即使 DIP 布局不变，文字栅格化也依赖实际 DPI。
    let (mut x, mut y) = (0., 0.);
    unsafe { canvas.context.GetDpi(&mut x, &mut y) };
    let dpi = [x, y];
    // 125% 等比例下回放中文文字的像素对齐会变化，仅复用已通过对照的档位。
    if x != y || !matches!(x, 96.0 | 144.0 | 192.0) {
        return None;
    }
    let material = lumi_core::config::normalize_surface_material_key(
        match cfg.card(slot).material.as_str() {
            "follow" => cfg.material.as_str(),
            other => other,
        },
    );
    let generation = if cfg.adaptive_ink || cfg.theme_mode == "wallpaper"
        || matches!(material, "glass" | "liquid_glass" | "acrylic" | "mica" | "obsidian")
    {
        crate::wallpaper::contrast_generation(view.monitor_size)
    } else {
        0
    };
    if generation == crate::wallpaper::LOADING_GENERATION {
        return None;
    }
    let mut cache = canvas.device.cards.borrow_mut();
    if cache.config.as_ref() != Some(cfg) {
        cache.slots.clear();
        cache.config = Some(cfg.clone());
    }
    let time = if matches!(kind, 0 | 3 | 4 | 16) {
        // SAFETY: 只读取本机时间，无外部指针。
        let t = unsafe { GetLocalTime() };
        [
            t.wYear,
            t.wMonth,
            t.wDay,
            if kind == 0 { t.wHour } else { 0 },
            if kind == 0 { t.wMinute } else { 0 },
            if kind == 0 && cfg.seconds_visible() {
                t.wSecond
            } else {
                0
            },
        ]
    } else {
        [0; 6]
    };
    let history_digest = if kind == 2 {
        hash_history(data.cpu_history, data.mem_history, data.gpu)
    } else {
        0
    };
    let ext_digest = hash_ext_data(kind, data);
    cache.slots.resize_with(cfg.slot_count(), || None);
    let hit = cache.slots[slot].as_ref().is_some_and(|entry| {
        entry.light == light
            && entry.glass_intensity == state.glass_intensity
            && entry.live_wallpaper == state.live_wallpaper
            && entry.motion_allowed == state.motion_allowed
            && entry.dpi == dpi
            && entry.generation == generation
            && entry.view.card_origin == view.card_origin
            && entry.view.card_scale == view.card_scale
            && entry.view.monitor_size == view.monitor_size
            && entry.time == time
            && entry.ext_digest == ext_digest
            && match kind {
                2 => {
                    entry.metrics == [data.cpu, data.mem]
                        && entry.history_digest == history_digest
                }
                4 => entry.calendar_month_offset == data.calendar_month_offset,
                5 => entry.weather.as_ref() == data.weather,
                6 => entry.devices == data.devices,
                8 => entry.companion.as_ref() == data.companion,
                _ => true,
            }
    });
    if !hit {
        let Ok((commands, actions)) = record(&mut cache, canvas, dpi, |c| {
            super::draw_uncached(c, cfg, slot, light, data, state)
        }) else {
            cache.slots[slot] = None;
            return None;
        };
        cache.slots[slot] = Some(Entry {
            commands,
            actions,
            dpi,
            view,
            light,
            glass_intensity: state.glass_intensity,
            live_wallpaper: state.live_wallpaper,
            motion_allowed: state.motion_allowed,
            generation,
            time,
            calendar_month_offset: if kind == 4 {
                data.calendar_month_offset
            } else {
                0
            },
            metrics: [data.cpu, data.mem],
            history_digest,
            ext_digest,
            weather: if kind == 5 {
                data.weather.cloned()
            } else {
                None
            },
            devices: if kind == 6 {
                data.devices.to_vec()
            } else {
                Vec::new()
            },
            companion: if kind == 8 {
                data.companion.cloned()
            } else {
                None
            },
        });
    }
    let entry = cache.slots[slot].as_ref()?;
    // SAFETY: 命令列表已关闭，与当前画布同设备。平移、缩放与透明度由外层画布应用。
    unsafe {
        canvas.context.DrawImage(
            &entry.commands,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
    }
    Some(entry.actions.clone())
}

fn record<T>(
    cache: &mut CardCache,
    canvas: &Canvas,
    dpi: [f32; 2],
    draw: impl FnOnce(&Canvas) -> windows::core::Result<T>,
) -> windows::core::Result<(ID2D1CommandList, T)> {
    // SAFETY: 单线程设备使用独立录制上下文，避免在主画布已有透明图层时切换目标。
    // 即便绘制失败也先结束录制、解绑目标，调用方可回退到直接绘制。
    unsafe {
        let ctx = match &cache.recorder {
            Some(ctx) => ctx,
            None => cache.recorder.insert(
                canvas
                    .context
                    .GetDevice()?
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?,
            ),
        };
        let commands = ctx.CreateCommandList()?;
        ctx.SetDpi(dpi[0], dpi[1]);
        ctx.SetTarget(&commands);
        ctx.BeginDraw();
        let mut local = Canvas::new(canvas.device);
        local.context = ctx;
        let result = draw(&local);
        let end = ctx.EndDraw(None, None);
        ctx.SetTarget(None::<&ID2D1Image>);
        let value = result?;
        end?;
        commands.Close()?;
        Ok((commands, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;
    use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;

    #[test]
    #[ignore = "需要 Windows Direct3D 离屏绘制"]
    fn replay_matches_direct_drawing_and_tracks_data_and_theme() {
        let surface = OffscreenSurface::new(640, 360).unwrap();
        let cfg = DesktopWidgets {
            enabled: true,
            adaptive_ink: false,
            material: "metal".into(),
            ..Default::default()
        };
        let state = WidgetFrameState {
            hover: 0.,
            wallpaper: Some(WallpaperViewport {
                monitor_size: [1920., 1080.],
                card_origin: [0., 0.],
                card_scale: 1.,
            }),
            ..Default::default()
        };
        let mut direct = vec![0; 640 * 360 * 4];
        let mut cached = direct.clone();
        // 使用可控的卡片内容，避免两次绘制间系统内存读数变化。
        for (dpi, light, message) in [
            (96, false, "第一条"),
            (96, false, "更新内容"),
            (96, true, "更新内容"),
            (120, true, "更新内容"),
            (144, true, "更新内容"),
            (168, true, "更新内容"),
            (192, true, "更新内容"),
        ] {
            let info = CompanionWidgetInfo {
                message: message.into(),
                ..Default::default()
            };
            let data = Data {
                companion: Some(&info),
                ..Default::default()
            };
            let mut expected_actions = Vec::new();
            surface
                .draw_rgba(dpi, &mut direct, |c| {
                    expected_actions = draw_uncached(c, &cfg, 8, light, &data, state)?;
                    Ok(())
                })
                .unwrap();
            for _ in 0..2 {
                surface
                    .draw_rgba(dpi, &mut cached, |c| {
                        if matches!(dpi, 120 | 168) {
                            assert!(replay(c, &cfg, 8, light, &data, state).is_none());
                        } else {
                            let hits = replay(c, &cfg, 8, light, &data, state).unwrap();
                            assert_eq!(hits, expected_actions);
                            return Ok(());
                        }
                        draw_with_state(c, &cfg, 8, light, &data, state)
                    })
                    .unwrap();
                let changed = direct.iter().zip(&cached).filter(|(a, b)| a != b).count();
                let max_delta = direct
                    .iter()
                    .zip(&cached)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                // 分数缩放下 Direct2D 抗锯齿的 8 位通道舍入允许相差一级。
                assert!(
                    max_delta <= 1,
                    "dpi={dpi}, changed={changed}, max_delta={max_delta}"
                );
            }
        }
    }

    #[test]
    fn radial_brush_cache_reuses_mirror_palette_and_limits_color_changes() {
        let surface = OffscreenSurface::new(32, 32).unwrap();
        let mut pixels = vec![0; 32 * 32 * 4];
        let mut original = None;
        for frame in 0..4 {
            surface
                .draw_rgba(96, &mut pixels, |c| {
                    for i in 0..44 {
                        let alpha = if frame < 3 {
                            (i % 11) as f32 / 11.
                        } else {
                            i as f32 / 44.
                        };
                        c.radial_ellipse(
                            D2D_POINT_2F { x: 16., y: 16. },
                            8.,
                            8.,
                            rgba([0, 100, 255], alpha),
                            rgba([0, 0, 0], 0.),
                        )?;
                    }
                    let halos = c.device.halos.borrow();
                    if frame < 3 {
                        assert_eq!(halos.len(), 11);
                        assert_eq!(
                            original.get_or_insert_with(|| halos[0].1.clone()),
                            &halos[0].1
                        );
                    } else {
                        assert_eq!(halos.len(), 16);
                    }
                    Ok(())
                })
                .unwrap();
        }
    }
}
