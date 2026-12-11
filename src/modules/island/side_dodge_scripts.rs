//! Auto-managed side-dodge timeline scripts (spliced by `import_emoji_script.bat`).
//! Do not remove the `AUTO_SCRIPTS_*` markers below.

pub(crate) const BUILTIN_SCRIPTS: &[(&str, &str)] = &[
    // <AUTO_SCRIPTS_JSON_START>
    // <AUTO_SCRIPTS_JSON_END>
];

// <AUTO_SCRIPTS_RS_START>
#[allow(dead_code, unreachable_patterns, clippy::all)]
pub mod bundle_emjio_shy {
    /// 旁侧窗口入侵方向
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum DodgeSide {
        None,
        Left,
        Right,
        Both,
    }

    /// 4 套避让剧本
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum DodgeScriptId {
        /// 1. 社恐小可爱：侧目 -> 缩成一团 -> 偷偷探头 -> 长驻微动作
        Shy,
        /// 2. 爱凑热闹：眼睛一亮 -> 扒边围观 -> 跟着看内容 -> 长驻微动作
        Curious,
        /// 3. 护地盘小凶：皱眉警觉 -> 双手推拒 -> 鼓腮生气 -> 长驻微动作
        Territorial,
        /// 4. 双侧夹击彩蛋（DodgeSide::Both 时自动接管）
        Sandwiched,
    }

    /// 渲染给 Slint 的统一视觉指令（直接绑定到灵动岛小表情）
    #[derive(Debug, Clone, PartialEq)]
    pub struct DodgeRenderState {
        pub active: bool,
        pub script: DodgeScriptId,
        /// 表情 ID（对应你已接入的表情枚举/字符串）
        pub expression: &'static str,
        /// 手势 ID（对应你已接入的 16 态极简手势）
        pub gesture: &'static str,
        /// 辅助微特效：none / sweat / sparkle / anger / question / sigh / zzz
        pub fx: &'static str,
        /// 是否水平镜像（窗口在左侧时自动镜像，保持朝向正确）
        pub mirror_x: bool,
        /// 表情横向微偏移（px，正数向右，负数向左）
        pub offset_x: f32,
        /// 弹性挤压缩放
        pub scale_x: f32,
        pub scale_y: f32,
        /// 轻微歪头角度（deg）
        pub tilt_deg: f32,
    }

    impl Default for DodgeRenderState {
        fn default() -> Self {
            Self {
                active: false,
                script: DodgeScriptId::Shy,
                expression: "idle",
                gesture: "none",
                fx: "none",
                mirror_x: false,
                offset_x: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                tilt_deg: 0.0,
            }
        }
    }

    #[derive(Debug, Clone, Copy)]
    struct Keyframe {
        /// 阶段开始时间（ms）
        start_ms: u64,
        expression: &'static str,
        gesture: &'static str,
        fx: &'static str,
        /// 基于“窗口在右侧”的基准偏移，窗口在左侧时会自动取反
        base_offset_x: f32,
        scale_x: f32,
        scale_y: f32,
        base_tilt_deg: f32,
    }

    // ==================== 4 套剧本完整时间线定义 ====================

    /// 剧本 1：社恐小可爱
    const SCRIPT_SHY: &[Keyframe] = &[
        Keyframe { start_ms: 0,    expression: "side_glance", gesture: "none",        fx: "question", base_offset_x: -1.5, scale_x: 1.0,  scale_y: 1.0,  base_tilt_deg: -3.0 },
        Keyframe { start_ms: 600,  expression: "shy_shrink",  gesture: "cover_chest", fx: "sweat",    base_offset_x: -4.5, scale_x: 0.92, scale_y: 0.94, base_tilt_deg: -6.0 },
        Keyframe { start_ms: 2200, expression: "peek_one_eye",gesture: "peek_hold",   fx: "none",     base_offset_x: -3.0, scale_x: 0.96, scale_y: 0.98, base_tilt_deg: -2.0 },
    ];
    const DWELL_SHY: &[Keyframe] = &[
        Keyframe { start_ms: 0, expression: "tremble_shy", gesture: "cover_eyes", fx: "sweat", base_offset_x: -5.0, scale_x: 0.90, scale_y: 0.94, base_tilt_deg: -5.0 },
        Keyframe { start_ms: 0, expression: "look_away",   gesture: "whistle",    fx: "none",  base_offset_x: -4.0, scale_x: 0.98, scale_y: 1.00, base_tilt_deg: -8.0 },
        Keyframe { start_ms: 0, expression: "wipe_sweat",  gesture: "wipe_brow",  fx: "sweat", base_offset_x: -3.5, scale_x: 0.96, scale_y: 0.98, base_tilt_deg: -3.0 },
    ];

    /// 剧本 2：爱凑热闹
    const SCRIPT_CURIOUS: &[Keyframe] = &[
        Keyframe { start_ms: 0,    expression: "sparkle_eye", gesture: "wave_hi",    fx: "sparkle", base_offset_x: 2.0,  scale_x: 1.04, scale_y: 1.04, base_tilt_deg: 4.0 },
        Keyframe { start_ms: 550,  expression: "lean_peek",   gesture: "grab_edge",  fx: "none",    base_offset_x: 5.0,  scale_x: 1.02, scale_y: 1.00, base_tilt_deg: 8.0 },
        Keyframe { start_ms: 2400, expression: "read_scan",   gesture: "chin_think", fx: "none",    base_offset_x: 4.0,  scale_x: 1.00, scale_y: 1.00, base_tilt_deg: 5.0 },
    ];
    const DWELL_CURIOUS: &[Keyframe] = &[
        Keyframe { start_ms: 0, expression: "happy_nod",  gesture: "thumbs_up",  fx: "sparkle", base_offset_x: 4.5, scale_x: 1.02, scale_y: 1.02, base_tilt_deg: 6.0 },
        Keyframe { start_ms: 0, expression: "tilt_think", gesture: "chin_think", fx: "question",base_offset_x: 3.5, scale_x: 1.00, scale_y: 1.00, base_tilt_deg: 10.0 },
        Keyframe { start_ms: 0, expression: "yawn_sleepy",gesture: "cover_mouth",fx: "zzz",     base_offset_x: 2.0, scale_x: 0.98, scale_y: 1.03, base_tilt_deg: 2.0 },
    ];

    /// 剧本 3：护地盘小凶
    const SCRIPT_TERRITORIAL: &[Keyframe] = &[
        Keyframe { start_ms: 0,    expression: "alert_frown", gesture: "none",       fx: "anger", base_offset_x: 1.5,  scale_x: 1.02, scale_y: 0.98, base_tilt_deg: 3.0 },
        Keyframe { start_ms: 450,  expression: "push_effort", gesture: "push_side",  fx: "anger", base_offset_x: 3.5,  scale_x: 0.95, scale_y: 1.05, base_tilt_deg: -6.0 },
        Keyframe { start_ms: 2000, expression: "puff_angry",  gesture: "hips_cross", fx: "anger", base_offset_x: -1.5, scale_x: 1.06, scale_y: 0.94, base_tilt_deg: -4.0 },
    ];
    const DWELL_TERRITORIAL: &[Keyframe] = &[
        Keyframe { start_ms: 0, expression: "hmph_side",   gesture: "hips_cross", fx: "anger", base_offset_x: -2.0, scale_x: 1.02, scale_y: 0.98, base_tilt_deg: -7.0 },
        Keyframe { start_ms: 0, expression: "poke_annoyed",gesture: "poke_side",  fx: "none",  base_offset_x: 4.0,  scale_x: 1.00, scale_y: 1.00, base_tilt_deg: 5.0 },
        Keyframe { start_ms: 0, expression: "give_up_sigh",gesture: "shrug",      fx: "sigh",  base_offset_x: -1.0, scale_x: 0.98, scale_y: 0.96, base_tilt_deg: 0.0 },
    ];

    /// 剧本 4：双侧夹击彩蛋
    const SCRIPT_SANDWICHED: &[Keyframe] = &[
        Keyframe { start_ms: 0,    expression: "panic_both",    gesture: "hands_up",   fx: "question", base_offset_x: 0.0, scale_x: 0.94, scale_y: 1.04, base_tilt_deg: 0.0 },
        Keyframe { start_ms: 500,  expression: "squish_tight",  gesture: "push_both",  fx: "sweat",    base_offset_x: 0.0, scale_x: 0.80, scale_y: 1.14, base_tilt_deg: 0.0 },
        Keyframe { start_ms: 2400, expression: "dizzy_squeezed",gesture: "push_both",  fx: "sweat",    base_offset_x: 0.0, scale_x: 0.84, scale_y: 1.10, base_tilt_deg: 4.0 },
    ];
    const DWELL_SANDWICHED: &[Keyframe] = &[
        Keyframe { start_ms: 0, expression: "sad_squish",    gesture: "cover_chest", fx: "sweat", base_offset_x: 0.0, scale_x: 0.82, scale_y: 1.12, base_tilt_deg: -3.0 },
        Keyframe { start_ms: 0, expression: "struggle_push", gesture: "push_both",   fx: "anger", base_offset_x: 0.0, scale_x: 0.86, scale_y: 1.08, base_tilt_deg: 2.0 },
        Keyframe { start_ms: 0, expression: "flat_zen",      gesture: "none",        fx: "sigh",  base_offset_x: 0.0, scale_x: 0.78, scale_y: 1.15, base_tilt_deg: 0.0 },
    ];

    /// 离开时的通用舒气回弹帧
    const EXIT_RELIEF_MS: u64 = 900;
    const DWELL_START_MS: u64 = 5000;
    const DWELL_SWAP_INTERVAL_MS: u64 = 3200;

    // ==================== 状态机控制器 ====================

    pub struct SideDodgeController {
        /// 单侧入侵时使用的默认剧本（可在设置页切换，或每次入侵随机轮换）
        pub preferred_script: DodgeScriptId,
        /// 是否每次新窗口靠近时在 3 套单侧剧本间自动轮换
        pub auto_rotate_script: bool,

        current_side: DodgeSide,
        active_script: DodgeScriptId,
        dwell_ms: u64,
        exit_relief_ms: u64,
        rotate_counter: usize,
        dwell_seed: usize,
    }

    impl SideDodgeController {
        pub fn new(preferred_script: DodgeScriptId, auto_rotate_script: bool) -> Self {
            Self {
                preferred_script,
                auto_rotate_script,
                current_side: DodgeSide::None,
                active_script: preferred_script,
                dwell_ms: 0,
                exit_relief_ms: 0,
                rotate_counter: 0,
                dwell_seed: 0,
            }
        }

        /// 每帧调用（例如 33ms / 16ms 定时器），返回当前应渲染的避让表情状态
        pub fn tick(&mut self, dt_ms: u64, side: DodgeSide) -> DodgeRenderState {
            // 1. 检测离开：从有窗口 -> 无窗口，触发 900ms 舒气回弹
            if self.current_side != DodgeSide::None && side == DodgeSide::None {
                self.current_side = DodgeSide::None;
                self.dwell_ms = 0;
                self.exit_relief_ms = EXIT_RELIEF_MS;
            }

            // 2. 正在播放离开舒气动画
            if side == DodgeSide::None {
                if self.exit_relief_ms > 0 {
                    self.exit_relief_ms = self.exit_relief_ms.saturating_sub(dt_ms);
                    return DodgeRenderState {
                        active: true,
                        script: self.active_script,
                        expression: "pop_relief",
                        gesture: "wipe_brow",
                        fx: "sigh",
                        mirror_x: false,
                        offset_x: 0.0,
                        scale_x: 1.04,
                        scale_y: 0.96,
                        tilt_deg: 0.0,
                    };
                }
                return DodgeRenderState::default();
            }

            // 3. 新窗口靠近 或 切换为双侧夹击
            if self.current_side == DodgeSide::None {
                self.dwell_ms = 0;
                self.exit_relief_ms = 0;
                self.active_script = self.pick_script(side);
            } else if side == DodgeSide::Both && self.current_side != DodgeSide::Both {
                self.dwell_ms = 0;
                self.active_script = DodgeScriptId::Sandwiched;
            } else if side != DodgeSide::Both && self.current_side == DodgeSide::Both {
                // 从双侧夹击解除为单侧
                self.dwell_ms = 0;
                self.active_script = self.pick_script(side);
            }

            self.current_side = side;
            self.dwell_ms = self.dwell_ms.saturating_add(dt_ms);

            // 4. 根据 dwell_ms 采样关键帧或长驻微动作池
            let (timeline, dwell_pool) = match self.active_script {
                DodgeScriptId::Shy => (SCRIPT_SHY, DWELL_SHY),
                DodgeScriptId::Curious => (SCRIPT_CURIOUS, DWELL_CURIOUS),
                DodgeScriptId::Territorial => (SCRIPT_TERRITORIAL, DWELL_TERRITORIAL),
                DodgeScriptId::Sandwiched => (SCRIPT_SANDWICHED, DWELL_SANDWICHED),
            };

            let kf = if self.dwell_ms >= DWELL_START_MS {
                let slot = ((self.dwell_ms - DWELL_START_MS) / DWELL_SWAP_INTERVAL_MS) as usize;
                let idx = (slot + self.dwell_seed) % dwell_pool.len();
                dwell_pool[idx]
            } else {
                timeline
                    .iter()
                    .rev()
                    .find(|k| self.dwell_ms >= k.start_ms)
                    .copied()
                    .unwrap_or(timeline[0])
            };

            // 5. 左右自动镜像计算（窗口在左侧时镜像翻转）
            let mirror_x = side == DodgeSide::Left;
            let dir = if mirror_x { -1.0 } else { 1.0 };

            DodgeRenderState {
                active: true,
                script: self.active_script,
                expression: kf.expression,
                gesture: kf.gesture,
                fx: kf.fx,
                mirror_x,
                offset_x: kf.base_offset_x * dir,
                scale_x: kf.scale_x,
                scale_y: kf.scale_y,
                tilt_deg: kf.base_tilt_deg * dir,
            }
        }

        fn pick_script(&mut self, side: DodgeSide) -> DodgeScriptId {
            if side == DodgeSide::Both {
                return DodgeScriptId::Sandwiched;
            }
            self.dwell_seed = self.dwell_seed.wrapping_add(1);
            if !self.auto_rotate_script {
                return self.preferred_script;
            }
            const SINGLE_SCRIPTS: [DodgeScriptId; 3] = [
                DodgeScriptId::Shy,
                DodgeScriptId::Curious,
                DodgeScriptId::Territorial,
            ];
            let s = SINGLE_SCRIPTS[self.rotate_counter % SINGLE_SCRIPTS.len()];
            self.rotate_counter = self.rotate_counter.wrapping_add(1);
            s
        }
    }
}

// <AUTO_SCRIPTS_RS_END>
