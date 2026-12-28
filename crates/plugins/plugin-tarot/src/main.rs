#![windows_subsystem = "windows"]

mod artwork;
mod deck;
mod ipc;
mod lunar;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use lumi_sdk::panel::EmbedController;
use rand::Rng;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer,
    SharedString, Timer, TimerMode, VecModel,
};

use crate::artwork::{fetch_rws_rgba, render_fallback_image, try_load_local_card_image};
use crate::deck::{
    build_host_ai_prompt, build_offline_synthesis, create_shuffled_deck, physical_cut, DeckEntry,
    DrawnSlot, SpreadKind,
};
use crate::ipc::{spawn_ipc_bridge, HostToUi, TarotConfig, UiToHost};
use crate::lunar::current_lunar_and_quote;

slint::include_modules!();

#[derive(Clone)]
struct DustState {
    x: f32,
    y: f32,
    r: f32,
    vx: f32,
    vy: f32,
    alpha: f32,
    phase: f32,
}

#[derive(Clone)]
struct SparkState {
    x: f32,
    y: f32,
    born: Instant,
}

struct FlyingAnim {
    deck_idx: usize,
    slot_idx: usize,
    p0x: f32,
    p0y: f32,
    p2x: f32,
    p2y: f32,
    ctrl_x: f32,
    ctrl_y: f32,
    start_w: f32,
    start_h: f32,
    end_w: f32,
    end_h: f32,
    start_time: Instant,
    last_spark: Instant,
}

struct SlotAnim {
    flip_start: Option<Instant>,
    sweep_start: Option<Instant>,
    land_start: Option<Instant>,
}

struct LoadedCardImage {
    slot_idx: usize,
    card_id: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Clone, Copy)]
struct TableCardSpring {
    nudge: f32,
    lift: f32,
    scale: f32,
}

impl Default for TableCardSpring {
    fn default() -> Self {
        Self {
            nudge: 0.0,
            lift: 0.0,
            scale: 1.0,
        }
    }
}

struct AppState {
    config: TarotConfig,
    cache_dir: Option<PathBuf>,
    host_connected: bool,
    lunar_name: &'static str,
    stage: &'static str,
    stage_enter_time: Instant,
    spread: SpreadKind,
    question: String,
    deck: Vec<DeckEntry>,
    cut_index: usize,
    cut_step: i32,
    cut_start: Option<Instant>,
    shuffle_start: Option<Instant>,
    draw_enter_time: Option<Instant>,
    table_width: f32,
    hover_row: i32,
    hover_col: i32,
    table_springs: Vec<TableCardSpring>,
    row_models: [Rc<VecModel<TableCardItem>>; 3],
    drawn_indices: HashSet<usize>,
    drawn_slots: Vec<DrawnSlot>,
    slot_anims: Vec<SlotAnim>,
    slot_images: HashMap<usize, Image>,
    flying: Option<FlyingAnim>,
    sparks: Vec<SparkState>,
    dust: Vec<DustState>,
    astrolabe_angle: f32,
    app_start: Instant,
    reveal_collapse_start: Option<Instant>,
    // AI typewriter streaming
    reading: u64,
    online: bool,
    ai_full_text: String,
    ai_char_pos: usize,
    ai_streaming: bool,
    ai_last_tick: Instant,
    // Mood pop & toast auto-dismiss
    mood_pop_until: Option<Instant>,
    toast_until: Option<Instant>,
}

impl AppState {
    fn new(host_connected: bool, lunar_name: &'static str) -> Self {
        let mut rng = rand::thread_rng();
        let dust = (0..42)
            .map(|_| DustState {
                x: rng.gen_range(0.0..1.0),
                y: rng.gen_range(0.0..1.0),
                r: rng.gen_range(0.6..2.0),
                vx: rng.gen_range(-0.00025..0.00025),
                vy: -rng.gen_range(0.00012..0.00038),
                alpha: rng.gen_range(0.18..0.60),
                phase: rng.gen_range(0.0..std::f32::consts::TAU),
            })
            .collect();

        Self {
            config: TarotConfig::default(),
            cache_dir: None,
            host_connected,
            lunar_name,
            stage: "setup",
            stage_enter_time: Instant::now(),
            spread: SpreadKind::Single,
            question: String::new(),
            deck: Vec::new(),
            cut_index: 39,
            cut_step: 0,
            cut_start: None,
            shuffle_start: None,
            draw_enter_time: None,
            table_width: 920.0,
            hover_row: -1,
            hover_col: -1,
            table_springs: vec![TableCardSpring::default(); 78],
            row_models: [
                Rc::new(VecModel::default()),
                Rc::new(VecModel::default()),
                Rc::new(VecModel::default()),
            ],
            drawn_indices: HashSet::new(),
            drawn_slots: Vec::new(),
            slot_anims: Vec::new(),
            slot_images: HashMap::new(),
            flying: None,
            sparks: Vec::new(),
            dust,
            astrolabe_angle: 0.0,
            app_start: Instant::now(),
            reveal_collapse_start: None,
            reading: 0,
            online: false,
            ai_full_text: String::new(),
            ai_char_pos: 0,
            ai_streaming: false,
            ai_last_tick: Instant::now(),
            mood_pop_until: None,
            toast_until: None,
        }
    }
}

fn set_mood(win: &MainWindow, state: &mut AppState, face: &str, text: &str) {
    win.set_lumi_face(SharedString::from(face));
    win.set_lumi_text(SharedString::from(text));
    win.set_mood_pop(true);
    state.mood_pop_until = Some(Instant::now() + Duration::from_millis(380));
}

fn show_toast(win: &MainWindow, state: &mut AppState, msg: &str) {
    win.set_toast_text(SharedString::from(msg));
    state.toast_until = Some(Instant::now() + Duration::from_millis(2400));
}

fn trigger_stage_fade(win: &MainWindow, state: &mut AppState) {
    state.stage_enter_time = Instant::now();
    win.set_stage_opacity(0.0);
    win.set_stage_offset_y(14.0);
}

fn sync_rec_chips(win: &MainWindow, spread: SpreadKind) {
    let chips: Vec<SharedString> = spread
        .recs()
        .iter()
        .map(|s| SharedString::from(*s))
        .collect();
    win.set_rec_chips(ModelRc::new(VecModel::from(chips)));
    win.set_spread_key(SharedString::from(spread.key()));
    win.set_spread_name(SharedString::from(spread.name()));
    win.set_spread_count(spread.count() as i32);
}

fn sync_slots_ui(win: &MainWindow, state: &AppState) {
    win.set_next_slot_index(state.drawn_slots.len() as i32);
    let labels = state.spread.slot_labels();
    let now = Instant::now();
    let dark = win.get_dark_mode();
    let mut items = Vec::with_capacity(labels.len());

    for (idx, label) in labels.iter().enumerate() {
        if let Some(drawn) = state.drawn_slots.get(idx) {
            let anim = state.slot_anims.get(idx);

            let flip_progress = if let Some(start) = anim.and_then(|a| a.flip_start) {
                let raw = (now.duration_since(start).as_secs_f32() / 0.74).clamp(0.0, 1.0);
                // Smooth cubic ease-out with subtle jelly deceleration
                1.0 - (1.0 - raw).powi(3)
            } else if drawn.flipped {
                1.0
            } else {
                0.0
            };

            let sweep_progress = if let Some(start) = anim.and_then(|a| a.sweep_start) {
                let elapsed = now.duration_since(start).as_secs_f32();
                if elapsed < 0.24 {
                    0.0
                } else {
                    ((elapsed - 0.24) / 0.85).clamp(0.0, 1.0)
                }
            } else {
                0.0
            };

            let (land_scale, ripple_progress) = if let Some(start) = anim.and_then(|a| a.land_start)
            {
                let e = now.duration_since(start).as_secs_f32();
                let ls = if e < 0.46 {
                    let t = e / 0.46;
                    if t < 0.55 {
                        0.90 + (t / 0.55) * 0.15
                    } else {
                        1.05 - ((t - 0.55) / 0.45) * 0.05
                    }
                } else {
                    1.0
                };
                let rp = (e / 0.65).clamp(0.0, 1.0);
                (ls, rp)
            } else {
                (1.0, 1.0)
            };

            let art = state
                .slot_images
                .get(&idx)
                .cloned()
                .unwrap_or_else(|| render_fallback_image(&drawn.card, dark));

            items.push(SlotCardItem {
                slot_index: idx as i32,
                slot_label: SharedString::from(*label),
                filled: true,
                flipped: drawn.flipped,
                flip_progress,
                sweep_progress,
                land_scale,
                ripple_progress,
                num: SharedString::from(drawn.card.num),
                cn_name: SharedString::from(drawn.card.cn.as_str()),
                en_name: SharedString::from(drawn.card.en.as_str()),
                elem: SharedString::from(drawn.card.elem),
                reversed: drawn.reversed,
                art,
            });
        } else {
            items.push(SlotCardItem {
                slot_index: idx as i32,
                slot_label: SharedString::from(*label),
                filled: false,
                flipped: false,
                flip_progress: 0.0,
                sweep_progress: 0.0,
                land_scale: 1.0,
                ripple_progress: 1.0,
                num: SharedString::default(),
                cn_name: SharedString::default(),
                en_name: SharedString::default(),
                elem: SharedString::default(),
                reversed: false,
                art: Image::default(),
            });
        }
    }

    win.set_slot_cards(ModelRc::new(VecModel::from(items)));
}

fn sync_reading_ui(win: &MainWindow, state: &AppState) {
    let mut cards = Vec::new();
    for d in &state.drawn_slots {
        if !d.flipped {
            continue;
        }
        let arcana = if d.card.is_major {
            "大阿卡纳".to_string()
        } else {
            format!("{}元素", d.card.elem)
        };
        cards.push(ReadingCardItem {
            cn_name: SharedString::from(d.card.cn.as_str()),
            orient_text: SharedString::from(if d.reversed { "逆位" } else { "正位" }),
            slot_badge: SharedString::from(format!("{} · {}", d.slot_label, arcana)),
            keywords: SharedString::from(if d.reversed {
                d.card.rev_kw
            } else {
                d.card.up_kw
            }),
            insight: SharedString::from(if d.reversed {
                d.card.rev_tip
            } else {
                d.card.up_tip
            }),
        });
    }
    win.set_reading_cards(ModelRc::new(VecModel::from(cards)));
}

fn sync_status_ui(win: &MainWindow, state: &AppState) {
    let total = state.spread.count();
    let drawn_count = state.drawn_slots.len();
    let flipped_count = state.drawn_slots.iter().filter(|d| d.flipped).count();
    let all_drawn = drawn_count == total;
    let all_flipped = all_drawn && flipped_count == total;

    let counter = if all_drawn {
        format!("已翻开 {} / {}", flipped_count, total)
    } else {
        format!("已抽 {} / {}", drawn_count, total)
    };
    win.set_slots_counter(SharedString::from(counter));

    if state.stage == "draw" && !all_drawn {
        win.set_table_status(SharedString::from(format!(
            "78 张牌已锁定展开，请凭直觉点选（还需 {} 张）",
            total - drawn_count
        )));
    }

    win.set_show_flip_all(drawn_count > 0 && !all_flipped);
    win.set_show_reading(flipped_count > 0);
    win.set_ai_enabled(all_flipped);
}

/// Steps spring-interpolated hover/nudge states and pushes all 3x26 table rows to Slint.
/// Returns `true` if any card spring is still moving.
fn step_and_sync_table_rows_ui(win: &MainWindow, state: &mut AppState) -> bool {
    let container_w = state.table_width.max(360.0);
    let cols = 26usize;
    let card_w = (container_w * 0.062).floor().clamp(34.0, 54.0);
    let card_h = (card_w * 1.72).round();
    let usable_span = (container_w - card_w - 28.0).max(240.0);
    let max_angle = if container_w < 540.0 { 9.0 } else { 13.0 };
    let arc_lift = if container_w < 540.0 { 10.0 } else { 16.0 };

    win.set_table_card_w(card_w);
    win.set_table_card_h(card_h);
    win.set_table_row_h(card_h + arc_lift + 22.0);

    let elapsed_ms = state
        .draw_enter_time
        .map(|t| t.elapsed().as_millis() as f32)
        .unwrap_or(1000.0);

    let mut rows: [Vec<TableCardItem>; 3] = [
        Vec::with_capacity(cols),
        Vec::with_capacity(cols),
        Vec::with_capacity(cols),
    ];
    let mut hovered_item: Option<TableCardItem> = None;
    let mut any_moving = elapsed_ms < 950.0;

    for (r, row_items) in rows.iter_mut().enumerate() {
        for c in 0..cols {
            let deck_idx = r * cols + c;
            let drawn = state.drawn_indices.contains(&deck_idx);
            let norm = (c as f32 / (cols - 1) as f32) * 2.0 - 1.0;
            let base_tx = norm * (usable_span / 2.0);
            let base_ty = -(1.0 - norm * norm) * arc_lift;
            let rot = norm * max_angle;

            let delay = (r as f32) * 110.0 + (c as f32) * 11.0;
            let cascade_t = ((elapsed_ms - delay) / 280.0).clamp(0.0, 1.0);

            let is_hovered = !drawn && state.hover_row == r as i32 && state.hover_col == c as i32;
            let mut target_nudge = 0.0;
            if !drawn && state.hover_row == r as i32 && state.hover_col >= 0 && !is_hovered {
                let dist = c as i32 - state.hover_col;
                if dist.abs() <= 2 {
                    target_nudge = (dist.signum() as f32) * (12.0 - (dist.abs() as f32) * 3.0);
                }
            }
            let target_lift = if is_hovered { -20.0 } else { 0.0 };
            let target_scale = if is_hovered { 1.13 } else { 1.0 };

            let sp = &mut state.table_springs[deck_idx];
            let alpha = 0.24;
            sp.nudge += (target_nudge - sp.nudge) * alpha;
            sp.lift += (target_lift - sp.lift) * alpha;
            sp.scale += (target_scale - sp.scale) * alpha;

            if (target_nudge - sp.nudge).abs() > 0.08
                || (target_lift - sp.lift).abs() > 0.08
                || (target_scale - sp.scale).abs() > 0.002
            {
                any_moving = true;
            } else {
                sp.nudge = target_nudge;
                sp.lift = target_lift;
                sp.scale = target_scale;
            }

            let y_px = base_ty + sp.lift - (1.0 - cascade_t) * 20.0;
            let scale = sp.scale * (0.85 + 0.15 * cascade_t);

            let item = TableCardItem {
                deck_index: deck_idx as i32,
                row: r as i32,
                col: c as i32,
                x_px: base_tx + sp.nudge,
                y_px,
                rot_deg: rot,
                scale,
                opacity: cascade_t,
                drawn,
                hovered: is_hovered,
            };

            if is_hovered {
                hovered_item = Some(item.clone());
            }
            row_items.push(item);
        }
    }

    for (model, row_items) in state.row_models.iter().zip(rows.iter_mut()) {
        if model.row_count() != cols {
            model.set_vec(std::mem::take(row_items));
        } else {
            for (c, item) in row_items.drain(..).enumerate() {
                model.set_row_data(c, item);
            }
        }
    }

    if let Some(h) = hovered_item {
        win.set_hovered_card(h);
        win.set_has_hovered_card(true);
    } else {
        win.set_has_hovered_card(false);
    }

    any_moving
}

fn enter_setup(win: &MainWindow, state: &mut AppState) {
    state.stage = "setup";
    state.cut_step = 0;
    state.cut_start = None;
    state.shuffle_start = None;
    state.draw_enter_time = None;
    state.reveal_collapse_start = None;
    state.flying = None;
    state.sparks.clear();
    state.deck.clear();
    state.drawn_indices.clear();
    state.drawn_slots.clear();
    state.slot_anims.clear();
    state.slot_images.clear();
    state.table_springs.fill(TableCardSpring::default());
    state.hover_row = -1;
    state.hover_col = -1;
    state.online = false;
    state.ai_streaming = false;
    state.ai_full_text.clear();
    state.ai_char_pos = 0;

    win.set_stage(SharedString::from("setup"));
    win.set_show_ai_confirm(false);
    win.set_table_collapsing(false);
    win.set_focus_mode(false);
    win.set_is_flying(false);
    win.set_show_reading(false);
    win.set_ai_visible(false);
    win.set_ai_streaming(false);
    win.set_ai_enabled(false);
    win.set_ai_text(SharedString::default());
    win.set_ai_source(SharedString::default());
    win.set_ai_error(SharedString::default());
    win.set_ai_partial(SharedString::default());
    win.set_show_ai_partial(false);
    win.set_ai_retry_confirm(false);
    win.set_reading_cards(ModelRc::new(VecModel::<ReadingCardItem>::default()));
    win.set_trail_sparks(ModelRc::new(VecModel::<TrailSparkItem>::default()));

    trigger_stage_fade(win, state);
    set_mood(win, state, "(·ω·)", "静候问卜");
}

fn enter_shuffle(win: &MainWindow, state: &mut AppState) {
    let raw_q = win.get_question_text().trim().to_string();
    state.question = if raw_q.is_empty() {
        "无题 · 静心感应".to_string()
    } else {
        raw_q.chars().take(64).collect()
    };

    state.stage = "shuffle";
    state.deck = create_shuffled_deck();
    state.drawn_indices.clear();
    state.drawn_slots.clear();
    state.slot_anims.clear();
    state.slot_images.clear();
    state.table_springs.fill(TableCardSpring::default());
    state.shuffle_start = Some(Instant::now());
    state.online = false;
    state.ai_streaming = false;

    win.set_active_question(SharedString::from(state.question.as_str()));
    win.set_stage(SharedString::from("shuffle"));
    win.set_shuffle_caption(SharedString::from("正在洗匀全套 78 张牌灵…"));
    trigger_stage_fade(win, state);
    set_mood(win, state, "(-ω-)", "洗牌中");
}

fn enter_cut(win: &MainWindow, state: &mut AppState) {
    state.stage = "cut";
    state.cut_index = 39;
    state.cut_step = 0;
    state.cut_start = None;

    win.set_stage(SharedString::from("cut"));
    win.set_cut_index(39);
    win.set_cut_pct(0.5);
    win.set_cut_step(0);
    trigger_stage_fade(win, state);
    set_mood(win, state, "(·ω·)", "请切牌");
}

fn enter_draw(win: &MainWindow, state: &mut AppState) {
    state.stage = "draw";
    state.draw_enter_time = Some(Instant::now());
    state.hover_row = -1;
    state.hover_col = -1;
    state.table_springs.fill(TableCardSpring::default());

    win.set_stage(SharedString::from("draw"));
    win.set_table_collapsing(false);
    win.set_focus_mode(false);
    trigger_stage_fade(win, state);
    set_mood(win, state, "(°▽°)", "凭直觉点选");
    sync_slots_ui(win, state);
    step_and_sync_table_rows_ui(win, state);
    sync_status_ui(win, state);
}

fn trigger_flip_slot(win: &MainWindow, state: &mut AppState, idx: usize) {
    if let Some(drawn) = state.drawn_slots.get_mut(idx) {
        if drawn.flipped {
            return;
        }
        drawn.flipped = true;
        if let Some(anim) = state.slot_anims.get_mut(idx) {
            anim.flip_start = Some(Instant::now());
            anim.sweep_start = Some(Instant::now());
        }

        let good = drawn.card.good;
        let reversed = drawn.reversed;
        let cn = drawn.card.cn.clone();

        if !reversed && good {
            set_mood(win, state, "(★▽★)", "星光眷顾");
        } else if reversed {
            set_mood(win, state, "(-ω-)", "温柔觉察");
        } else {
            set_mood(win, state, "(^▽^)", &cn);
        }

        sync_slots_ui(win, state);
        sync_status_ui(win, state);
        sync_reading_ui(win, state);
    }
}

fn prepare_reading(w: &MainWindow, s: &mut AppState) {
    if !w.get_ai_enabled() || s.online {
        return;
    }
    if s.host_connected && s.config.use_host_ai {
        w.set_ai_retry_confirm(w.get_ai_visible());
        w.set_show_ai_confirm(true);
    } else if !s.ai_streaming {
        start_offline_reading(w, s, None);
    }
}

fn confirm_reading(w: &MainWindow, s: &mut AppState, tx: &Sender<UiToHost>) {
    if !w.get_show_ai_confirm() {
        return;
    }
    w.set_show_ai_confirm(false);
    // 确认期间配置或牌阵可能变化，发送前重新检查。
    if s.online || !w.get_ai_enabled() {
        return;
    }
    if s.host_connected && s.config.use_host_ai {
        request_reading(w, s, tx);
    } else {
        show_toast(w, s, "宿主 AI 当前不可用，已保留现有解读");
    }
}

fn request_reading(w: &MainWindow, s: &mut AppState, tx: &Sender<UiToHost>) {
    let (system, input) = build_host_ai_prompt(&s.question, s.spread, s.lunar_name, &s.drawn_slots);
    s.reading = s.reading.wrapping_add(1);
    s.ai_full_text.clear();
    s.online = true;
    s.ai_streaming = true;
    w.set_ai_visible(true);
    w.set_ai_streaming(true);
    w.set_ai_source("online".into());
    w.set_ai_error(SharedString::default());
    w.set_ai_partial(SharedString::default());
    w.set_show_ai_partial(false);
    w.set_ai_text("正在等待 Lumi AI 推演…".into());
    set_mood(w, s, "(-ω-)", "AI 推演中");
    if tx
        .send(UiToHost::RequestAi {
            reading: s.reading,
            system,
            input,
        })
        .is_err()
    {
        apply_ai(
            w,
            s,
            HostToUi::AiResult(s.reading, Err("宿主连接已关闭".into())),
        );
    }
}

// 管道 ID 在后台线程匹配。主线程再检查牌阵代次，防止重置后旧结果串入新牌阵。
fn apply_ai(w: &MainWindow, s: &mut AppState, msg: HostToUi) {
    if !s.online {
        return;
    }
    match msg {
        HostToUi::AiDelta(id, text) if id == s.reading => {
            s.ai_full_text.push_str(&text);
            w.set_ai_text(s.ai_full_text.as_str().into());
        }
        HostToUi::AiResult(id, result) if id == s.reading => {
            s.online = false;
            match result {
                Ok(text) if !text.trim().is_empty() => {
                    s.ai_full_text.clear();
                    w.set_ai_text(text.into());
                    s.ai_streaming = false;
                    w.set_ai_streaming(false);
                    set_mood(w, s, "(★▽★)", "推演完成");
                }
                result => {
                    let reason = result
                        .err()
                        .filter(|reason| !reason.trim().is_empty())
                        .unwrap_or_else(|| "推演未返回有效内容，请检查 AI 渠道后重试".into());
                    let partial = std::mem::take(&mut s.ai_full_text);
                    start_offline_reading(w, s, Some((reason, partial)));
                }
            }
        }
        _ => {}
    }
}

fn start_offline_reading(
    win: &MainWindow,
    state: &mut AppState,
    failure: Option<(String, String)>,
) {
    let (reason, partial) = failure.unwrap_or_default();
    win.set_ai_error(reason.into());
    win.set_ai_partial(partial.into());
    win.set_show_ai_partial(false);
    win.set_ai_source("offline".into());
    state.online = false;
    state.ai_full_text =
        build_offline_synthesis(&state.question, state.spread, &state.drawn_slots);
    state.ai_char_pos = 0;
    state.ai_streaming = true;
    state.ai_last_tick = Instant::now();
    win.set_ai_visible(true);
    win.set_ai_streaming(true);
    win.set_ai_text(SharedString::default());
    set_mood(win, state, "(-ω-)", "深度推演中");
}

fn spawn_card_image_fetch(
    tx_img: Sender<LoadedCardImage>,
    slot_idx: usize,
    card: deck::TarotCard,
    cache_dir: Option<PathBuf>,
) {
    thread::spawn(move || {
        if let Some((width, height, rgba)) = fetch_rws_rgba(&card, cache_dir.as_ref()) {
            let _ = tx_img.send(LoadedCardImage {
                slot_idx,
                card_id: card.id,
                width,
                height,
                rgba,
            });
        }
    });
}

fn bytemuck_rgba_slice(bytes: &[u8]) -> Vec<Rgba8Pixel> {
    bytes
        .as_chunks::<4>().0.iter()
        .map(|c| Rgba8Pixel::new(c[0], c[1], c[2], c[3]))
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ipc = spawn_ipc_bridge();
    let host_connected = ipc.connected;

    // 延迟创建 Slint 窗口：在宿主模式下收到显式打开/嵌入指令前，保持纯 Headless 等待，
    // 绝不初始化 Slint 图形上下文，避免后台静置占用 30+ MB 内存。
    let mut initial_cfg: Option<TarotConfig> = None;
    let mut initial_cache_dir: Option<PathBuf> = None;
    let mut initial_light: Option<bool> = None;
    let mut first_show_cmd: Option<HostToUi> = None;

    if host_connected {
        while let Ok(msg) = ipc.rx_from_host.recv() {
            match msg {
                HostToUi::Init { config, data_dir, cache_dir } => {
                    initial_cfg = Some(config);
                    initial_cache_dir = cache_dir
                        .map(|d| d.join("card-cache"))
                        .or_else(|| data_dir.map(|d| d.join("card-cache")));
                }
                HostToUi::ApplyConfig(config) => {
                    initial_cfg = Some(config);
                }
                HostToUi::SurfaceChanged(_) => {}
                HostToUi::ThemeChanged { light } => {
                    initial_light = Some(light);
                }
                HostToUi::PanelEmbed(embed) if !embed.visible || embed.parent_hwnd == 0 => {}
                cmd @ (HostToUi::OpenPanel
                | HostToUi::OpenStandalone
                | HostToUi::PanelEmbed(_)) => {
                    first_show_cmd = Some(cmd);
                    break;
                }
                HostToUi::Shutdown => return Ok(()),
                HostToUi::AiDelta(..) | HostToUi::AiResult(..) => {}
            }
        }
        if first_show_cmd.is_none() {
            return Ok(());
        }
    }

    let rx_from_host = Rc::new(RefCell::new(ipc.rx_from_host));
    let tx_to_host = Rc::new(ipc.tx_to_host);

    let lunar = current_lunar_and_quote();
    let win = MainWindow::new()?;
    let state = Rc::new(RefCell::new(AppState::new(host_connected, lunar.name)));
    let embed_ctrl = Rc::new(RefCell::new(EmbedController::default()));
    let (tx_img, rx_img) = mpsc::channel::<LoadedCardImage>();

    // 应用 Headless 期间缓存的初始配置与主题
    if let Some(light) = initial_light {
        win.set_dark_mode(!light);
    }
    if let Some(config) = initial_cfg {
        let mut s = state.borrow_mut();
        s.cache_dir = initial_cache_dir;
        s.spread = SpreadKind::from_key(&config.default_spread);
        win.set_enable_dust(config.enable_dust);
        s.config = config;
    }

    // Bind persistent table row models once so TouchAreas are never recreated during 60fps animations
    {
        let s = state.borrow();
        win.set_row0_cards(ModelRc::from(s.row_models[0].clone()));
        win.set_row1_cards(ModelRc::from(s.row_models[1].clone()));
        win.set_row2_cards(ModelRc::from(s.row_models[2].clone()));
    }

    // Initialize lunar phase SVG index, poetic quote, and default spread chips
    win.set_lunar_phase_index(lunar.phase_index);
    win.set_lunar_name(SharedString::from(lunar.name));
    win.set_poetic_quote(SharedString::from(lunar.poetic_quote));
    win.set_ai_available(host_connected && state.borrow().config.use_host_ai);
    sync_rec_chips(&win, state.borrow().spread);

    // 立即执行触发窗口创建的首条显示/嵌入指令
    if let Some(cmd) = first_show_cmd {
        match cmd {
            HostToUi::OpenPanel | HostToUi::OpenStandalone => {
                win.set_embedded(false);
                lumi_sdk::apply_panel_surface!(win, false);
                let _ = win.show();
            }
            HostToUi::PanelEmbed(embed)
                if embed.visible && embed.parent_hwnd != 0 => {
                    win.set_dark_mode(embed.dark_mode);
                    win.set_panel_x(embed.x);
                    win.set_panel_y(embed.y);
                    win.set_embedded(true);
                    lumi_sdk::apply_panel_surface!(win, true);
                    embed_ctrl
                        .borrow()
                        .attach(&win, embed, |win_ref| win_ref.set_embedded(false));
                }
            _ => {}
        }
    }

    // Handle window close (Alt+F4 / taskbar / titlebar close) per Lumi spec §3.4
    {
        let weak_win = win.as_weak();
        let tx = tx_to_host.clone();
        let connected = host_connected;
        win.window().on_close_requested(move || {
            if !connected {
                return CloseRequestResponse::HideWindow;
            }
            if let Some(w) = weak_win.upgrade() {
                if !w.get_embedded() {
                    let _ = tx.send(UiToHost::StandaloneClosed);
                }
            }
            CloseRequestResponse::HideWindow
        });
    }

    // --- UI Callbacks ---
    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_toggle_theme(move || {
            if let Some(w) = weak_win.upgrade() {
                w.set_dark_mode(!w.get_dark_mode());
                let s = st.borrow();
                if !s.drawn_slots.is_empty() {
                    sync_slots_ui(&w, &s);
                }
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_select_spread(move |key| {
            if let Some(w) = weak_win.upgrade() {
                let sp = SpreadKind::from_key(key.as_str());
                st.borrow_mut().spread = sp;
                sync_rec_chips(&w, sp);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        win.on_pick_rec_chip(move |text| {
            if let Some(w) = weak_win.upgrade() {
                w.set_question_text(text);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_confirm_setup(move || {
            if let Some(w) = weak_win.upgrade() {
                enter_shuffle(&w, &mut st.borrow_mut());
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_reset_reading(move || {
            if let Some(w) = weak_win.upgrade() {
                enter_setup(&w, &mut st.borrow_mut());
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_update_cut_ratio(move |ratio| {
            if let Some(w) = weak_win.upgrade() {
                let mut s = st.borrow_mut();
                if s.stage != "cut" || s.cut_step != 0 {
                    return;
                }
                let r = ratio.clamp(0.0, 1.0);
                let idx = (12.0 + r * (66.0 - 12.0)).round() as usize;
                s.cut_index = idx.clamp(12, 66);
                let pct = (s.cut_index - 12) as f32 / (66 - 12) as f32;
                w.set_cut_index(s.cut_index as i32);
                w.set_cut_pct(pct);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_perform_cut(move || {
            if let Some(w) = weak_win.upgrade() {
                let mut s = st.borrow_mut();
                if s.stage != "cut" || s.cut_step != 0 {
                    return;
                }
                let k = s.cut_index;
                physical_cut(&mut s.deck, k);
                s.cut_step = 1;
                s.cut_start = Some(Instant::now());
                w.set_cut_step(1);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_table_layout_resized(move |width| {
            if let Some(w) = weak_win.upgrade() {
                let mut s = st.borrow_mut();
                s.table_width = width;
                if s.stage == "draw" {
                    step_and_sync_table_rows_ui(&w, &mut s);
                }
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_hover_table_card(move |row, col| {
            if let Some(w) = weak_win.upgrade() {
                let mut s = st.borrow_mut();
                if s.stage != "draw" {
                    return;
                }
                if s.hover_row != row || s.hover_col != col {
                    s.hover_row = row;
                    s.hover_col = col;
                    step_and_sync_table_rows_ui(&w, &mut s);
                }
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_click_table_card(move |deck_idx, start_x, start_y, end_x, end_y, end_w| {
            if let Some(w) = weak_win.upgrade() {
                let mut s = st.borrow_mut();
                let d_idx = deck_idx as usize;
                if s.stage != "draw"
                    || s.flying.is_some()
                    || s.drawn_indices.contains(&d_idx)
                    || s.drawn_slots.len() >= s.spread.count()
                {
                    return;
                }

                let slot_idx = s.drawn_slots.len();
                s.drawn_indices.insert(d_idx);
                s.hover_row = -1;
                s.hover_col = -1;

                // 牌桌和牌位坐标由当前 Slint 布局提供，避免窗口缩放后落点错位。
                let end_h = end_w * 1.74;
                let p0x = start_x;
                let p0y = start_y;
                let ctrl_x = (p0x + end_x) / 2.0 + if end_x > p0x { 48.0 } else { -48.0 };
                let ctrl_y = p0y.min(end_y) - 96.0;

                s.flying = Some(FlyingAnim {
                    deck_idx: d_idx,
                    slot_idx,
                    p0x,
                    p0y,
                    p2x: end_x,
                    p2y: end_y,
                    ctrl_x,
                    ctrl_y,
                    start_w: w.get_table_card_w(),
                    start_h: w.get_table_card_h(),
                    end_w,
                    end_h,
                    start_time: Instant::now(),
                    last_spark: Instant::now(),
                });

                w.set_is_flying(true);
                step_and_sync_table_rows_ui(&w, &mut s);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_flip_slot(move |idx| {
            if let Some(w) = weak_win.upgrade() {
                trigger_flip_slot(&w, &mut st.borrow_mut(), idx as usize);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_flip_all(move || {
            let unflipped: Vec<usize> = st
                .borrow()
                .drawn_slots
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.flipped)
                .map(|(i, _)| i)
                .collect();

            for (order, slot_idx) in unflipped.into_iter().enumerate() {
                let w_clone = weak_win.clone();
                let st_clone = st.clone();
                Timer::single_shot(Duration::from_millis((order as u64) * 140), move || {
                    if let Some(w) = w_clone.upgrade() {
                        trigger_flip_slot(&w, &mut st_clone.borrow_mut(), slot_idx);
                    }
                });
            }
        });
    }

    // 在线请求和重试均需确认。离线解读无需消耗额度。
    {
        let weak_win = win.as_weak();
        let st = state.clone();
        win.on_request_ai(move || {
            if let Some(w) = weak_win.upgrade() {
                prepare_reading(&w, &mut st.borrow_mut());
            }
        });
    }

    {
        let weak_win = win.as_weak();
        win.on_cancel_ai_deduction(move || {
            if let Some(w) = weak_win.upgrade() {
                w.set_show_ai_confirm(false);
            }
        });
    }

    // 确认时再次检查状态，避免重复点击或配置变化触发额外请求。
    {
        let weak_win = win.as_weak();
        let st = state.clone();
        let tx = tx_to_host.clone();
        win.on_confirm_ai_deduction(move || {
            if let Some(w) = weak_win.upgrade() {
                confirm_reading(&w, &mut st.borrow_mut(), &tx);
            }
        });
    }

    {
        let weak_win = win.as_weak();
        win.on_pointer_parallax(move |nx, ny| {
            if let Some(w) = weak_win.upgrade() {
                w.set_altar_px((nx - 0.5) * 10.0);
                w.set_altar_py((ny - 0.5) * 6.0);
            }
        });
    }

    // --- 60fps Master Animation & IPC Pump Timer ---
    let anim_timer = Timer::default();
    {
        let weak_win = win.as_weak();
        let st = state.clone();
        let rx_host = rx_from_host.clone();
        let embed_c = embed_ctrl.clone();
        let tx_img_c = tx_img.clone();

        anim_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(w) = weak_win.upgrade() else {
                return;
            };

            // 1. Drain IPC messages from Lumi host
            while let Ok(msg) = rx_host.borrow().try_recv() {
                match msg {
                    HostToUi::Init { config, data_dir, cache_dir } => {
                        let mut s = st.borrow_mut();
                        w.set_ai_available(s.host_connected && config.use_host_ai);
                        s.cache_dir = cache_dir
                            .map(|d| d.join("card-cache"))
                            .or_else(|| data_dir.map(|d| d.join("card-cache")));
                        s.spread = SpreadKind::from_key(&config.default_spread);
                        w.set_enable_dust(config.enable_dust);
                        sync_rec_chips(&w, s.spread);
                        s.config = config;
                    }
                    HostToUi::ApplyConfig(config) => {
                        let mut s = st.borrow_mut();
                        w.set_ai_available(s.host_connected && config.use_host_ai);
                        w.set_enable_dust(config.enable_dust);
                        if s.stage == "setup" {
                            s.spread = SpreadKind::from_key(&config.default_spread);
                            sync_rec_chips(&w, s.spread);
                        }
                        s.config = config;
                        show_toast(&w, &mut s, "配置已实时应用");
                    }
                    HostToUi::SurfaceChanged(changes) => {
                        if !changes.affects(w.get_embedded()) {
                            continue;
                        }
                        lumi_sdk::apply_panel_surface!(w, w.get_embedded());
                        let s = st.borrow();
                        if !s.drawn_slots.is_empty() {
                            sync_slots_ui(&w, &s);
                        }
                    }
                    HostToUi::ThemeChanged { light } => {
                        w.set_dark_mode(!light);
                        let s = st.borrow();
                        if !s.drawn_slots.is_empty() {
                            sync_slots_ui(&w, &s);
                        }
                    }
                    HostToUi::OpenPanel => {
                        let ec = embed_c.borrow();
                        if !ec.bring_host_to_front() {
                            ec.detach(&w);
                            w.set_embedded(false);
                            lumi_sdk::apply_panel_surface!(w, false);
                            let _ = w.show();
                        }
                    }
                    HostToUi::OpenStandalone => {
                        let ec = embed_c.borrow();
                        ec.detach(&w);
                        w.set_embedded(false);
                        lumi_sdk::apply_panel_surface!(w, false);
                        let _ = w.show();
                    }
                    HostToUi::PanelEmbed(embed) => {
                        let ec = embed_c.borrow();
                        if embed.visible && embed.parent_hwnd != 0 {
                            w.set_panel_x(embed.x);
                            w.set_panel_y(embed.y);
                            w.set_embedded(true);
                            lumi_sdk::apply_panel_surface!(w, true);
                            ec.attach(&w, embed, |win_ref| win_ref.set_embedded(false));
                        } else {
                            ec.detach(&w);
                        }
                    }
                    HostToUi::AiDelta(..) | HostToUi::AiResult(..) => {
                        apply_ai(&w, &mut st.borrow_mut(), msg)
                    }
                    HostToUi::Shutdown => {
                        let _ = slint::quit_event_loop();
                        return;
                    }
                }
            }

            // 窗口隐藏期间跳过全部 60fps 粒子、星盘与动画更新，避免空转分配与重绘
            if !w.window().is_visible() {
                return;
            }

            let now = Instant::now();
            let mut s = st.borrow_mut();

            // 1.2 Stage FadeUp Transition Animation
            let stage_t =
                (now.duration_since(s.stage_enter_time).as_secs_f32() / 0.36).clamp(0.0, 1.0);
            if stage_t < 1.0 || w.get_stage_opacity() < 1.0 {
                let ease = 1.0 - (1.0 - stage_t).powi(3);
                w.set_stage_opacity(ease);
                w.set_stage_offset_y((1.0 - ease) * 14.0);
            }

            // 1.5 Drain async-loaded 1909 RWS card images
            let mut img_updated = false;
            while let Ok(loaded) = rx_img.try_recv() {
                if s.drawn_slots
                    .get(loaded.slot_idx)
                    .map(|d| d.card.id == loaded.card_id)
                    .unwrap_or(false)
                {
                    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(loaded.width, loaded.height);
                    buf.make_mut_slice()
                        .copy_from_slice(&bytemuck_rgba_slice(&loaded.rgba));
                    s.slot_images
                        .insert(loaded.slot_idx, Image::from_rgba8(buf));
                    img_updated = true;
                }
            }
            if img_updated {
                sync_slots_ui(&w, &s);
            }

            // 2. Ambient Gold Dust + 140s Astrolabe Spin + Mini Altar Float
            if s.config.enable_dust {
                s.astrolabe_angle = (s.astrolabe_angle + 0.041) % 360.0;
                w.set_astrolabe_angle(s.astrolabe_angle);

                let mut particles = Vec::with_capacity(s.dust.len());
                for p in &mut s.dust {
                    p.x += p.vx;
                    p.y += p.vy;
                    p.phase += 0.015;
                    if p.y < -0.02 {
                        p.y = 1.02;
                    }
                    if p.x < -0.02 {
                        p.x = 1.02;
                    } else if p.x > 1.02 {
                        p.x = -0.02;
                    }
                    let a = p.alpha * (0.65 + 0.35 * p.phase.sin());
                    particles.push(DustParticle {
                        x_pct: p.x,
                        y_pct: p.y,
                        radius: p.r,
                        alpha: a,
                    });
                }
                w.set_dust_particles(ModelRc::new(VecModel::from(particles)));
            }

            if s.stage == "setup" {
                let t = s.app_start.elapsed().as_secs_f32();
                w.set_altar_float_l(-2.0 + 2.0 * (t * std::f32::consts::TAU / 5.2).sin());
                w.set_altar_float_c(-3.0 + 3.0 * (t * std::f32::consts::TAU / 4.6).sin());
                w.set_altar_float_r(-2.0 + 2.0 * (t * std::f32::consts::TAU / 5.2 + 0.8).sin());
            }

            // 3. Stage 2-A: 1.86s Riffle Shuffle Choreography
            if s.stage == "shuffle" {
                if let Some(start) = s.shuffle_start {
                    let ms = now.duration_since(start).as_millis() as f32;
                    let mut sc_list = Vec::with_capacity(10);

                    if ms >= 1860.0 {
                        enter_cut(&w, &mut s);
                    } else {
                        if ms >= 1420.0 {
                            w.set_shuffle_caption(SharedString::from("牌序已定 · 准备切牌"));
                        } else if ms >= 620.0 {
                            w.set_shuffle_caption(SharedString::from("交错切洗 · 锁定正逆位…"));
                        }

                        for i in 0..10 {
                            let even = i % 2 == 0;
                            let (ox, oy, ang, sc, glow) = if ms < 180.0 {
                                (0.0, 0.0, 0.0, 1.0, false)
                            } else if ms < 620.0 {
                                let t = ((ms - 180.0) / 360.0).clamp(0.0, 1.0);
                                let e = 1.0 - (1.0 - t).powi(3);
                                let dir = if even { -1.0 } else { 1.0 };
                                (66.0 * dir * e, 6.0 * dir * e, 10.0 * dir * e, 1.0, false)
                            } else if ms < 1020.0 {
                                let t = ((ms - 620.0) / 340.0).clamp(0.0, 1.0);
                                let e = 1.0 - (1.0 - t).powi(3);
                                let dir = if even { -1.0 } else { 1.0 };
                                let ox = (66.0 * (1.0 - e) + 18.0 * e) * dir;
                                let oy = if even { -6.0 - 6.0 * e } else { 6.0 };
                                let ang = (10.0 * (1.0 - e) + 3.0 * e) * dir;
                                (ox, oy, ang, 1.0 + 0.03 * e, false)
                            } else if ms < 1420.0 {
                                let t = ((ms - 1020.0) / 340.0).clamp(0.0, 1.0);
                                let e = 1.0 - (1.0 - t).powi(3);
                                let dir = if even { 1.0 } else { -1.0 };
                                (66.0 * dir * e, 6.0 * dir * e, 10.0 * dir * e, 1.0, false)
                            } else {
                                let t = ((ms - 1420.0) / 320.0).clamp(0.0, 1.0);
                                let e = 1.0 - (1.0 - t).powi(3);
                                let dir = if even { 1.0 } else { -1.0 };
                                (
                                    66.0 * dir * (1.0 - e),
                                    6.0 * dir * (1.0 - e),
                                    10.0 * dir * (1.0 - e),
                                    1.0 + 0.04 * e,
                                    true,
                                )
                            };

                            sc_list.push(ShuffleCardItem {
                                offset_x: ox,
                                offset_y: oy,
                                angle: ang,
                                scale: sc,
                                glow,
                            });
                        }
                        w.set_shuffle_cards(ModelRc::new(VecModel::from(sc_list)));
                    }
                }
            }

            // 4. Stage 2-B: Cut Ritual 2-Step Animation
            if s.stage == "cut" && s.cut_step > 0 {
                if let Some(start) = s.cut_start {
                    let ms = now.duration_since(start).as_millis();
                    if ms >= 940 {
                        enter_draw(&w, &mut s);
                    } else if ms >= 420 && s.cut_step == 1 {
                        s.cut_step = 2;
                        w.set_cut_step(2);
                    }
                }
            }

            // 5. Stage 2-C: Smooth Spring Hover & Cascade Unfold Refresh
            if s.stage == "draw" {
                step_and_sync_table_rows_ui(&w, &mut s);
            }

            // 6. Flying Bezier Card + Gold Dust Trail Sparks
            let mut landed_info: Option<(usize, usize)> = None;
            let mut new_spark: Option<SparkState> = None;
            if let Some(fly) = &mut s.flying {
                let raw_t =
                    (now.duration_since(fly.start_time).as_secs_f32() / 0.56).clamp(0.0, 1.0);
                let t = if raw_t < 0.5 {
                    4.0 * raw_t * raw_t * raw_t
                } else {
                    1.0 - (-2.0 * raw_t + 2.0).powi(3) / 2.0
                };
                let inv = 1.0 - t;
                let x = inv * inv * fly.p0x + 2.0 * inv * t * fly.ctrl_x + t * t * fly.p2x;
                let y = inv * inv * fly.p0y + 2.0 * inv * t * fly.ctrl_y + t * t * fly.p2y;
                let cw = fly.start_w + (fly.end_w - fly.start_w) * t;
                let ch = fly.start_h + (fly.end_h - fly.start_h) * t;
                let tilt = (t * std::f32::consts::PI).sin()
                    * if fly.p2x >= fly.p0x { 12.0 } else { -12.0 };

                w.set_fly_x(x);
                w.set_fly_y(y);
                w.set_fly_w(cw);
                w.set_fly_h(ch);
                w.set_fly_rot(tilt);

                if now.duration_since(fly.last_spark) > Duration::from_millis(34) && raw_t < 0.92 {
                    fly.last_spark = now;
                    let mut rng = rand::thread_rng();
                    new_spark = Some(SparkState {
                        x: x + cw / 2.0 + rng.gen_range(-8.0..8.0),
                        y: y + ch / 2.0 + rng.gen_range(-8.0..8.0),
                        born: now,
                    });
                }

                if raw_t >= 1.0 {
                    landed_info = Some((fly.deck_idx, fly.slot_idx));
                }
            }
            if let Some(sp) = new_spark {
                s.sparks.push(sp);
            }

            if let Some((deck_idx, slot_idx)) = landed_info {
                s.flying = None;
                w.set_is_flying(false);

                if let Some(entry) = s.deck.get(deck_idx).cloned() {
                    let label = s.spread.slot_labels()[slot_idx];
                    let card_clone = entry.card.clone();

                    // Instant local-first image load (`assets/cards/` or cache)
                    if let Some(local_img) =
                        try_load_local_card_image(&card_clone, s.cache_dir.as_ref())
                    {
                        s.slot_images.insert(slot_idx, local_img);
                    } else if s.config.fetch_rws_images {
                        spawn_card_image_fetch(
                            tx_img_c.clone(),
                            slot_idx,
                            card_clone,
                            s.cache_dir.clone(),
                        );
                    }

                    s.drawn_slots.push(DrawnSlot {
                        slot_index: slot_idx,
                        slot_label: label,
                        card: entry.card,
                        reversed: entry.reversed,
                        flipped: false,
                    });
                    s.slot_anims.push(SlotAnim {
                        flip_start: None,
                        sweep_start: None,
                        land_start: Some(now),
                    });

                    sync_slots_ui(&w, &s);
                    sync_status_ui(&w, &s);

                    if s.drawn_slots.len() == s.spread.count() {
                        w.set_table_collapsing(true);
                        s.reveal_collapse_start = Some(now);
                    }
                }
            }

            // Update trail sparks
            if !s.sparks.is_empty() {
                s.sparks
                    .retain(|sp| now.duration_since(sp.born) < Duration::from_millis(550));
                let ui_sparks: Vec<TrailSparkItem> = s
                    .sparks
                    .iter()
                    .map(|sp| {
                        let t = (now.duration_since(sp.born).as_secs_f32() / 0.55).clamp(0.0, 1.0);
                        TrailSparkItem {
                            x_px: sp.x,
                            y_px: sp.y - t * 10.0,
                            alpha: (1.0 - t) * 0.85,
                            scale: 1.0 - t * 0.85,
                        }
                    })
                    .collect();
                w.set_trail_sparks(ModelRc::new(VecModel::from(ui_sparks)));
            }

            // Transition from draw -> reveal after table collapse
            if let Some(c_start) = s.reveal_collapse_start {
                if now.duration_since(c_start) >= Duration::from_millis(480) {
                    s.reveal_collapse_start = None;
                    s.stage = "reveal";
                    w.set_stage(SharedString::from("reveal"));
                    w.set_focus_mode(true);
                    trigger_stage_fade(&w, &mut s);
                    set_mood(&w, &mut s, "(^▽^)", "轻触牌面揭晓");
                    sync_status_ui(&w, &s);
                }
            }

            // 7. Active Slot Animations (3D Flip, Sweep, Land Bounce, Ripple)
            let has_active_slot_anim = s.slot_anims.iter().any(|a| {
                a.flip_start
                    .map(|t| t.elapsed() < Duration::from_millis(820))
                    .unwrap_or(false)
                    || a.sweep_start
                        .map(|t| t.elapsed() < Duration::from_millis(1200))
                        .unwrap_or(false)
                    || a.land_start
                        .map(|t| t.elapsed() < Duration::from_millis(700))
                        .unwrap_or(false)
            });
            if has_active_slot_anim {
                sync_slots_ui(&w, &s);
            }

            // 8. 在线正文按宿主增量显示，只有本地解读使用逐字动画。
            if s.ai_streaming {
                let blink = (now.duration_since(s.app_start).as_millis() / 420).is_multiple_of(2);
                w.set_cursor_blink(blink);

                if !s.online
                    && !s.ai_full_text.is_empty()
                    && now.duration_since(s.ai_last_tick) >= Duration::from_millis(22)
                {
                    s.ai_last_tick = now;
                    let total_chars = s.ai_full_text.chars().count();
                    s.ai_char_pos = (s.ai_char_pos + 2).min(total_chars);
                    let slice: String = s.ai_full_text.chars().take(s.ai_char_pos).collect();
                    w.set_ai_text(SharedString::from(slice));

                    if s.ai_char_pos >= total_chars {
                        s.ai_streaming = false;
                        w.set_ai_streaming(false);
                        set_mood(&w, &mut s, "(★▽★)", "推演完成");
                    }
                }
            }

            // 9. Mood pop & auto-dismiss toast timers
            if let Some(until) = s.mood_pop_until {
                if now >= until {
                    s.mood_pop_until = None;
                    w.set_mood_pop(false);
                }
            }
            if let Some(until) = s.toast_until {
                if now >= until {
                    s.toast_until = None;
                    w.set_toast_text(SharedString::default());
                }
            }
        });
    }

    if !host_connected {
        win.show()?;
        slint::run_event_loop()?;
    } else {
        slint::run_event_loop_until_quit()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Required by PLUGIN_DEVELOPMENT_GUIDE.md §6.1
    #[test]
    fn manifest_is_valid_and_parses_default_config() {
        let manifest: lumi_sdk::Manifest =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        let values = manifest.config_values(Default::default()).unwrap();
        let cfg = TarotConfig::from_plugin_config(&lumi_sdk::PluginConfig {
            schema_version: 1,
            revision: 0,
            values,
        })
        .unwrap();
        assert_eq!(cfg.default_spread, "single");
        assert!(cfg.enable_dust);
        assert!(cfg.fetch_rws_images);
        assert!(cfg.use_host_ai);
    }

    #[test]
    fn deck_has_78_unique_cards_and_physical_cut_preserves_all() {
        let mut deck = create_shuffled_deck();
        assert_eq!(deck.len(), 78);
        let before: HashSet<String> = deck.iter().map(|d| d.card.id.clone()).collect();
        assert_eq!(before.len(), 78);

        let first_before = deck[39].card.id.clone();
        physical_cut(&mut deck, 39);
        assert_eq!(deck.len(), 78);
        assert_eq!(deck[0].card.id, first_before);

        let after: HashSet<String> = deck.iter().map(|d| d.card.id.clone()).collect();
        assert_eq!(after.len(), 78);
    }
}

#[cfg(test)]
mod stream_tests;

#[cfg(test)]
mod layout_tests;
