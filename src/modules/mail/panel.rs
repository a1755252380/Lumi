use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use lumi_core::config::{AppConfig, MailAccount};
use lumi_mail::{
    MailLink,
    inbox::{self, Entry, Inbox, MessageBody},
    privacy,
};
use slint::{
    ComponentHandle, Image as SlintImage, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    Timer, TimerMode, VecModel,
};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{PCWSTR, w},
};

mod work;
use work::{Cache, Jobs};

const TOAST_DURATION: Duration = Duration::from_millis(2400);
const TEMP_REVEAL_DURATION: Duration = Duration::from_secs(15);

slint::include_modules!();

#[derive(Clone)]
struct DecodedImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    alt: String,
}

enum Reply {
    List {
        seq: u64,
        result: io::Result<Inbox>,
    },
    Body {
        seq: u64,
        key: String,
        result: io::Result<MessageBody>,
    },
    Images {
        seq: u64,
        key: String,
        images: Arc<[DecodedImage]>,
    },
    Action {
        result: io::Result<String>,
        reload_list: bool,
    },
}

struct State {
    accounts: Vec<MailAccount>,
    selected_account: Option<usize>,
    entries: Vec<Entry>,
    selected_entry: Option<usize>,
    filter_mode: i32,
    sync_actions: bool,
    list_gen: u64,
    body_gen: u64,
    body_cache: Cache<Arc<MessageBody>>,
    image_cache: Cache<Arc<[DecodedImage]>>,
    current_body: Option<Arc<MessageBody>>,
    current_images: Arc<[DecodedImage]>,
    otp_masked: bool,
    jobs: Jobs,
}

impl State {
    fn current_account(&self) -> Option<MailAccount> {
        self.selected_account
            .and_then(|idx| self.accounts.get(idx))
            .cloned()
    }
}

fn is_light_theme() -> bool {
    let theme_setting = AppConfig::path()
        .ok()
        .and_then(|path| AppConfig::load(&path).ok())
        .map(|cfg| cfg.general.settings_theme)
        .unwrap_or_else(|| "system".into());
    match theme_setting.as_str() {
        "light" => true,
        "dark" => false,
        _ => lumi_core::theme::is_apps_light_theme(),
    }
}

fn read_sync_actions() -> bool {
    AppConfig::path()
        .ok()
        .and_then(|path| AppConfig::load(&path).ok())
        .is_some_and(|cfg| cfg.mail.sync_actions)
}

fn show_toast(ui: &MailWindow, timer: &Timer, message: impl Into<SharedString>) {
    timer.stop();
    ui.set_toast_text(message.into());
    let weak = ui.as_weak();
    timer.start(TimerMode::SingleShot, TOAST_DURATION, move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text("".into());
        }
    });
}

fn rebuild_list_view(ui: &MailWindow, state: &State) {
    let unread_total = state
        .entries
        .iter()
        .filter(|e| !e.trashed && !e.seen)
        .count();
    let active_total = state.entries.iter().filter(|e| !e.trashed).count();
    let trash_total = state.entries.iter().filter(|e| e.trashed).count();

    let summary = if state.accounts.is_empty() {
        "请在设置中心关联邮箱账户".into()
    } else if ui.get_loading_list() {
        "正在同步收件箱…".into()
    } else {
        match state.filter_mode {
            1 => format!("{unread_total} 封未读"),
            2 => format!("回收站 {trash_total} 封"),
            _ => format!("{unread_total} 封未读 · 共 {active_total} 封"),
        }
    };
    ui.set_summary_text(summary.into());

    let filtered: Vec<MailItemView> = state
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| match state.filter_mode {
            1 => !e.trashed && !e.seen,
            2 => e.trashed,
            _ => !e.trashed,
        })
        .map(|(idx, e)| MailItemView {
            subject: if e.subject.is_empty() {
                "（无主题）".into()
            } else {
                e.subject.as_str().into()
            },
            sender: e.sender.as_str().into(),
            date: e.date.as_str().into(),
            unread: !e.seen,
            has_otp: e.is_verification_mail(),
            trashed: e.trashed,
            entry_index: idx as i32,
        })
        .collect();
    ui.set_items(Rc::new(VecModel::from_iter(filtered)).into());
    ui.set_selected_entry(state.selected_entry.map_or(-1, |i| i as i32));
}

fn apply_images_to_ui(ui: &MailWindow, images: &[DecodedImage]) {
    let views: Vec<MailImageView> = images
        .iter()
        .map(|pic| {
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &pic.rgba,
                pic.width,
                pic.height,
            );
            let max_h = 128.0_f32;
            let max_w = 240.0_f32;
            let scale = (max_h / pic.height.max(1) as f32)
                .min(max_w / pic.width.max(1) as f32)
                .min(1.0);
            let w = (pic.width as f32 * scale).clamp(48.0, max_w);
            let h = (pic.height as f32 * scale).clamp(48.0, max_h);
            MailImageView {
                img: SlintImage::from_rgba8(buffer),
                width_px: w,
                height_px: h,
                alt: pic.alt.as_str().into(),
            }
        })
        .collect();
    ui.set_detail_images(Rc::new(VecModel::from_iter(views)).into());
}

// 详情最大展示尺寸为 240×128 DIP，预留三倍缩放。解码前限制原始尺寸和分配。
fn thumbnail(bytes: &[u8]) -> Option<image::RgbaImage> {
    let mut reader = image::ImageReader::new(io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() <= 20 || image.height() <= 20 {
        return None;
    }
    Some(if image.width() > 720 || image.height() > 384 {
        image.thumbnail(720, 384).into_rgba8()
    } else {
        image.into_rgba8()
    })
}

fn display_body(
    ui: &MailWindow,
    st: &mut State,
    key: String,
    body: Arc<MessageBody>,
    use_proxy: bool,
) {
    let cached = st.image_cache.get(&key);
    let load = cached.is_none() && !body.images.is_empty();
    st.current_images = cached.unwrap_or_default();
    st.current_body = Some(body.clone());
    ui.set_loading_body(false);
    apply_body_to_ui(ui, st);
    if !load {
        return;
    }
    let seq = st.body_gen;
    let generation = st.jobs.generation.clone();
    st.jobs.images.submit(move || {
        let mut decoded = Vec::new();
        let mut remaining = 16 * 1024 * 1024;
        for img in &body.images {
            if generation.load(Ordering::Acquire) != seq {
                break;
            }
            let Some(bytes) = inbox::fetch_image_bytes(img, use_proxy) else {
                continue;
            };
            if generation.load(Ordering::Acquire) != seq {
                break;
            }
            let Some(rgba) = thumbnail(&bytes) else {
                continue;
            };
            if rgba.len() > remaining {
                break;
            }
            remaining -= rgba.len();
            let (width, height) = rgba.dimensions();
            decoded.push(DecodedImage {
                width,
                height,
                rgba: rgba.into_raw(),
                alt: img.alt.clone(),
            });
        }
        Reply::Images {
            seq,
            key,
            images: decoded.into(),
        }
    });
}

fn apply_body_to_ui(ui: &MailWindow, state: &State) {
    let Some(body) = &state.current_body else {
        ui.set_detail_body("".into());
        ui.set_detail_has_otp(false);
        ui.set_detail_otp_display("".into());
        ui.set_detail_otp_masked(false);
        ui.set_detail_links(ModelRc::default());
        ui.set_detail_images(ModelRc::default());
        return;
    };
    let has_otp = body.otp_code.is_some();
    let masked = has_otp && state.otp_masked;
    ui.set_detail_has_otp(has_otp);
    ui.set_detail_otp_masked(masked);
    if let Some(code) = &body.otp_code {
        ui.set_detail_otp_display(if masked { "••••••".into() } else { code.as_str().into() });
        let text = if masked {
            privacy::mask_code(&body.text, code)
        } else {
            body.text.clone()
        };
        ui.set_detail_body(text.into());
    } else {
        ui.set_detail_otp_display("".into());
        ui.set_detail_body(body.text.as_str().into());
    }
    let links: Vec<LinkView> = body
        .links
        .iter()
        .take(5)
        .map(|l: &MailLink| LinkView {
            label: l.label.as_str().into(),
            url: l.url.as_str().into(),
        })
        .collect();
    ui.set_detail_links(Rc::new(VecModel::from_iter(links)).into());
    apply_images_to_ui(ui, &state.current_images);
}

fn clear_selection(ui: &MailWindow, state: &mut State) {
    state.selected_entry = None;
    state.current_body = None;
    state.body_gen = state.jobs.cancel_detail();
    state.current_images = Arc::default();
    state.otp_masked = false;
    ui.set_selected_entry(-1);
    ui.set_has_selection(false);
    ui.set_loading_body(false);
    apply_body_to_ui(ui, state);
}

fn refresh_list(ui: &MailWindow, state: &mut State) {
    let Some(account) = state.current_account() else {
        state.entries.clear();
        clear_selection(ui, state);
        rebuild_list_view(ui, state);
        return;
    };
    state.list_gen = state.list_gen.wrapping_add(1);
    let seq = state.list_gen;
    state.sync_actions = read_sync_actions();
    ui.set_sync_actions(state.sync_actions);
    ui.set_loading_list(true);
    rebuild_list_view(ui, state);
    state.jobs.list.submit(move || Reply::List {
        seq,
        result: inbox::list(&account),
    });
}

fn select_account(ui: &MailWindow, state: &mut State, selected: Option<usize>) {
    state.list_gen = state.list_gen.wrapping_add(1);
    state.body_cache.clear();
    state.image_cache.clear();
    state.selected_account = selected.filter(|&idx| idx < state.accounts.len());
    ui.set_account_index(state.selected_account.map_or(-1, |idx| idx as i32));
    ui.set_has_webmail(
        state
            .current_account()
            .and_then(|acc| inbox::webmail_url(&acc))
            .is_some(),
    );
    state.entries.clear();
    clear_selection(ui, state);
    if let Some(account) = state.current_account() {
        // 先加载本地离线元数据缓存实现秒开，再后台静默拉取最新列表
        if let Some(cached) = inbox::cached_list(&account) {
            state.entries = cached.entries;
        }
        refresh_list(ui, state);
    } else {
        rebuild_list_view(ui, state);
    }
}

fn reload_accounts(ui: &MailWindow, state: &mut State, toast_timer: &Timer) {
    state.sync_actions = read_sync_actions();
    ui.set_sync_actions(state.sync_actions);
    match inbox::accounts() {
        Ok(accounts) => {
            let selected = state
                .selected_account
                .and_then(|idx| state.accounts.get(idx))
                .and_then(|cur| {
                    accounts
                        .iter()
                        .position(|acc| acc.credential == cur.credential)
                });
            state.accounts = accounts;
            ui.set_accounts(
                Rc::new(VecModel::from_iter(state.accounts.iter().map(|acc| {
                    SharedString::from(format!(
                        "{} ({})",
                        acc.label,
                        inbox::provider_display_name(acc)
                    ))
                })))
                .into(),
            );
            select_account(ui, state, selected.or((!state.accounts.is_empty()).then_some(0)));
        }
        Err(error) => show_toast(ui, toast_timer, format!("读取账户失败：{error}")),
    }
}

fn open_browser(url: &str) -> io::Result<()> {
    let wide: Vec<_> = url.encode_utf16().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(io::Error::other("无法打开系统浏览器"));
    }
    Ok(())
}

pub fn run() {
    let Ok(Some(_instance)) = crate::host::Instance::acquire(w!("Local\\Lumi.Inbox")) else {
        return;
    };
    if let Err(error) = show() {
        eprintln!("Unable to open Lumi inbox: {error}");
    }
}

fn show() -> Result<(), slint::PlatformError> {
    static FONT_INIT: std::sync::Once = std::sync::Once::new();
    FONT_INIT.call_once(|| {
        if let Some(path) = lumi_core::fonts::bundled_font_path()
            && let Ok(bytes) = std::fs::read(path)
        {
            let blob = slint::fontique_012::fontique::Blob::new(std::sync::Arc::new(bytes));
            let mut collection = slint::fontique_012::shared_collection();
            let _ = collection.register_fonts(blob, None);
        }
    });
    let ui = MailWindow::new()?;
    let light = is_light_theme();
    ui.set_light(light);
    ui.global::<Theme>().set_dark_mode(!light);
    if let Ok(path) = AppConfig::path()
        && let Ok(cfg) = AppConfig::load(&path)
    {
        let accent_idx = match cfg.general.settings_accent.as_str() {
            "blue" => 1,
            "green" => 2,
            "amber" => 3,
            _ => 0,
        };
        ui.global::<Theme>().set_accent_index(accent_idx);
    }
    let (tx, rx) = mpsc::sync_channel(4);
    let jobs = Jobs::new(tx).map_err(|e| slint::PlatformError::Other(e.to_string()))?;
    let state = Rc::new(RefCell::new(State {
        accounts: Vec::new(),
        selected_account: None,
        entries: Vec::new(),
        selected_entry: None,
        filter_mode: 0,
        sync_actions: read_sync_actions(),
        list_gen: 0,
        body_gen: 0,
        body_cache: Cache::new(32, 16 * 1024 * 1024),
        image_cache: Cache::new(32, 32 * 1024 * 1024),
        current_body: None,
        current_images: Arc::default(),
        otp_masked: false,
        jobs,
    }));
    let toast_timer = Rc::new(Timer::default());
    let reveal_timer = Rc::new(Timer::default());

    {
        let (ui, state) = (ui.as_weak(), Rc::clone(&state));
        ui.unwrap().on_account_selected(move |index| {
            let ui = ui.unwrap();
            select_account(&ui, &mut state.borrow_mut(), usize::try_from(index).ok());
        });
    }
    {
        let (ui, state) = (ui.as_weak(), Rc::clone(&state));
        ui.unwrap().on_filter_selected(move |mode| {
            let ui = ui.unwrap();
            let mut st = state.borrow_mut();
            st.filter_mode = mode;
            ui.set_filter_mode(mode);
            rebuild_list_view(&ui, &st);
        });
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap()
            .on_refresh(move || reload_accounts(&ui.unwrap(), &mut state.borrow_mut(), &toast));
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap().on_mark_all_read(move || {
            let ui = ui.unwrap();
            let mut st = state.borrow_mut();
            let Some(account) = st.current_account() else {
                return;
            };
            let entries = st.entries.clone();
            let sync = st.sync_actions;
            for e in &mut st.entries {
                if !e.trashed {
                    e.seen = true;
                }
            }
            if let Some(sel) = st.selected_entry
                && let Some(e) = st.entries.get(sel)
            {
                ui.set_detail_unread(!e.seen);
            }
            rebuild_list_view(&ui, &st);
            show_toast(&ui, &toast, "正在标记全部已读…");
            st.jobs.action(move || Reply::Action {
                result: inbox::mark_all_seen(&account, &entries, sync)
                    .map(|()| "已全部标为已读".into()),
                reload_list: false,
            });
        });
    }
    {
        let (ui, state, reveal) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&reveal_timer));
        ui.unwrap().on_select_entry(move |index| {
            let ui = ui.unwrap();
            reveal.stop();
            let mut st = state.borrow_mut();
            let Ok(idx) = usize::try_from(index) else {
                return;
            };
            let Some(account) = st.current_account() else {
                return;
            };
            let Some(entry) = st.entries.get(idx).cloned() else {
                return;
            };
            st.selected_entry = Some(idx);
            st.otp_masked = false;
            ui.set_selected_entry(idx as i32);
            ui.set_has_selection(true);
            ui.set_detail_subject(
                if entry.subject.is_empty() {
                    "（无主题）"
                } else {
                    entry.subject.as_str()
                }
                .into(),
            );
            ui.set_detail_sender(entry.sender.as_str().into());
            ui.set_detail_date(entry.date.as_str().into());
            ui.set_detail_unread(!entry.seen);
            ui.set_detail_trashed(entry.trashed);

            // Auto mark read when opening an unread message.
            if !entry.seen {
                if let Some(slot) = st.entries.get_mut(idx) {
                    slot.seen = true;
                }
                ui.set_detail_unread(false);
                rebuild_list_view(&ui, &st);
                let acc = account.clone();
                let ent = entry.clone();
                let sync = st.sync_actions;
                st.jobs.action(move || Reply::Action {
                    result: inbox::set_seen(&acc, &ent, true, sync).map(|()| String::new()),
                    reload_list: false,
                });
            }

            st.body_gen = st.jobs.cancel_detail();
            let seq = st.body_gen;
            if let Some(cached) = st.body_cache.get(&entry.state_key) {
                display_body(&ui, &mut st, entry.state_key, cached, account.use_proxy);
                return;
            }
            st.current_body = None;
            st.current_images = Arc::default();
            let key = entry.state_key.clone();
            ui.set_loading_body(true);
            apply_body_to_ui(&ui, &st);
            st.jobs.body.submit(move || Reply::Body {
                seq,
                key,
                result: inbox::body(&account, &entry),
            });
        });
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap().on_toggle_read(move || {
            let ui = ui.unwrap();
            let mut st = state.borrow_mut();
            let Some(account) = st.current_account() else {
                return;
            };
            let Some(idx) = st.selected_entry else {
                return;
            };
            let Some(entry) = st.entries.get_mut(idx) else {
                return;
            };
            entry.seen = !entry.seen;
            let new_seen = entry.seen;
            let cloned = entry.clone();
            ui.set_detail_unread(!new_seen);
            rebuild_list_view(&ui, &st);
            let sync = st.sync_actions;
            st.jobs.action(move || Reply::Action {
                result: inbox::set_seen(&account, &cloned, new_seen, sync).map(|()| {
                    if new_seen {
                        "已标为已读".into()
                    } else {
                        "已标为未读".into()
                    }
                }),
                reload_list: false,
            });
            let _ = &toast;
        });
    }
    {
        let (ui, state) = (ui.as_weak(), Rc::clone(&state));
        ui.unwrap().on_trash_or_restore(move || {
            let ui = ui.unwrap();
            let mut st = state.borrow_mut();
            let Some(account) = st.current_account() else {
                return;
            };
            let Some(idx) = st.selected_entry else {
                return;
            };
            let Some(entry) = st.entries.get_mut(idx) else {
                return;
            };
            let was_trashed = entry.trashed;
            entry.trashed = !was_trashed;
            let cloned = entry.clone();
            let sync = st.sync_actions;
            clear_selection(&ui, &mut st);
            rebuild_list_view(&ui, &st);
            st.jobs.action(move || Reply::Action {
                result: if was_trashed {
                    inbox::restore_from_trash(&cloned).map(|()| "已从回收站恢复".into())
                } else {
                    inbox::move_to_trash(&account, &cloned, sync).map(|()| "已移到回收站".into())
                },
                reload_list: !was_trashed && sync,
            });
        });
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap().on_copy_otp(move || {
            let ui = ui.unwrap();
            let st = state.borrow();
            if let Some(code) = st.current_body.as_ref().and_then(|b| b.otp_code.as_deref()) {
                if lumi_mail::copy_code(HWND::default(), code).is_ok() {
                    show_toast(&ui, &toast, format!("验证码 {code} 已复制"));
                } else {
                    show_toast(&ui, &toast, "复制到剪贴板失败");
                }
            }
        });
    }
    {
        let (ui, state, reveal) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&reveal_timer));
        ui.unwrap().on_toggle_otp_mask(move || {
            let ui = ui.unwrap();
            reveal.stop();
            let mut st = state.borrow_mut();
            let was_masked = st.otp_masked;
            st.otp_masked = !was_masked;
            apply_body_to_ui(&ui, &st);
            if was_masked {
                // Temporarily reveal for 15 seconds, then auto-mask again.
                let weak = ui.as_weak();
                let st_ref = Rc::clone(&state);
                reveal.start(TimerMode::SingleShot, TEMP_REVEAL_DURATION, move || {
                    if let Some(ui) = weak.upgrade() {
                        let mut st = st_ref.borrow_mut();
                        st.otp_masked = true;
                        apply_body_to_ui(&ui, &st);
                    }
                });
            }
        });
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap().on_copy_body(move || {
            let ui = ui.unwrap();
            let st = state.borrow();
            if let Some(body) = &st.current_body {
                let text = if st.otp_masked
                    && let Some(code) = &body.otp_code
                {
                    privacy::mask_code(&body.text, code)
                } else {
                    body.text.clone()
                };
                if lumi_mail::copy_code(HWND::default(), &text).is_ok() {
                    show_toast(&ui, &toast, "邮件正文已复制");
                } else {
                    show_toast(&ui, &toast, "复制到剪贴板失败");
                }
            }
        });
    }
    {
        let (ui, toast) = (ui.as_weak(), Rc::clone(&toast_timer));
        ui.unwrap().on_open_link(move |url| {
            if let Err(err) = open_browser(&url) {
                show_toast(&ui.unwrap(), &toast, err.to_string());
            }
        });
    }
    {
        let (ui, state, toast) = (ui.as_weak(), Rc::clone(&state), Rc::clone(&toast_timer));
        ui.unwrap().on_open_webmail(move || {
            let Some(url) = state
                .borrow()
                .current_account()
                .and_then(|acc| inbox::webmail_url(&acc))
            else {
                return;
            };
            if let Err(err) = open_browser(url) {
                show_toast(&ui.unwrap(), &toast, err.to_string());
            }
        });
    }
    {
        ui.on_open_settings(move || {
            crate::host::panels::open_panel(
                lumi_core::settings_ipc::SETTINGS_TITLE,
                "--settings",
            );
        });
    }

    let poll_timer = Timer::default();
    let weak = ui.as_weak();
    let accounts_changed = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&accounts_changed);
    let _watcher = inbox::accounts_path().ok().and_then(|path| {
        lumi_core::hot_reload::watch(&path, move |_| signal.store(true, Ordering::Release)).ok()
    });
    reload_accounts(&ui, &mut state.borrow_mut(), &toast_timer);

    let toast_ref = Rc::clone(&toast_timer);
    poll_timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut st = state.borrow_mut();
        if st.jobs.busy.replace(false) {
            show_toast(&ui, &toast_ref, "操作队列已满，请稍后重试");
            refresh_list(&ui, &mut st);
        }
        for reply in rx.try_iter().take(4) {
            match reply {
                Reply::List { seq, result } => {
                    if seq != st.list_gen {
                        continue;
                    }
                    ui.set_loading_list(false);
                    match result {
                        Ok(inbox) => {
                            st.entries = inbox.entries;
                            rebuild_list_view(&ui, &st);
                        }
                        Err(error) => {
                            rebuild_list_view(&ui, &st);
                            show_toast(&ui, &toast_ref, error.to_string());
                        }
                    }
                }
                Reply::Body { seq, key, result } => {
                    if seq != st.body_gen {
                        continue;
                    }
                    ui.set_loading_body(false);
                    match result {
                        Ok(body) => {
                            if let Some(sel) = st.selected_entry
                                && let Some(entry) = st.entries.get_mut(sel)
                                && entry.state_key == key
                                && entry.otp_hint.is_none()
                                && body.otp_code.is_some()
                            {
                                entry.otp_hint = body.otp_code.clone();
                                rebuild_list_view(&ui, &st);
                            }
                            let use_proxy = st.current_account().is_some_and(|a| a.use_proxy);
                            let bytes = body.text.len()
                                + body
                                    .images
                                    .iter()
                                    .map(|i| {
                                        i.src.len()
                                            + i.alt.len()
                                            + i.inline_bytes.as_ref().map_or(0, Vec::len)
                                    })
                                    .sum::<usize>()
                                + body
                                    .links
                                    .iter()
                                    .map(|l| l.label.len() + l.url.len())
                                    .sum::<usize>();
                            let body = Arc::new(body);
                            st.body_cache.insert(key.clone(), body.clone(), bytes);
                            display_body(&ui, &mut st, key, body, use_proxy);
                        }
                        Err(error) => {
                            show_toast(&ui, &toast_ref, error.to_string());
                        }
                    }
                }
                Reply::Images { seq, key, images } => {
                    if seq == st.body_gen {
                        let bytes = images.iter().map(|i| i.rgba.len() + i.alt.len()).sum();
                        st.image_cache.insert(key, images.clone(), bytes);
                        st.current_images = images;
                        apply_images_to_ui(&ui, &st.current_images);
                    }
                }
                Reply::Action {
                    result,
                    reload_list,
                } => match result {
                    Ok(msg) => {
                        if !msg.is_empty() {
                            show_toast(&ui, &toast_ref, msg);
                        }
                        if reload_list {
                            refresh_list(&ui, &mut st);
                        }
                    }
                    Err(error) => {
                        show_toast(&ui, &toast_ref, error.to_string());
                        refresh_list(&ui, &mut st);
                    }
                },
            }
        }
        if !ui.get_loading_list()
            && accounts_changed.swap(false, Ordering::AcqRel)
            && inbox::accounts().is_ok_and(|accounts| accounts != st.accounts)
        {
            reload_accounts(&ui, &mut st, &toast_ref);
        }
    });

    ui.run()
}
