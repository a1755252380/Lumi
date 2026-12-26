//! 人格只保存可分享的声明式偏好。身份、凭据和会话分别管理。
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
    pub active: String,
    pub custom: BTreeMap<String, Persona>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct SoulProfile {
    /// 你们的关系定位（如前女友、已故挚友、发小、家人等）
    pub relationship: String,
    /// TA 对自己的称呼（如“我”“姐”“哥”“本姑娘”）
    pub self_title: String,
    /// 共同背景、羁绊与人物底稿（TA 的生活习惯、认识经过、重要共同记忆）
    pub backstory: String,
    /// 说话微习惯（标点习惯、单句长短、语气词、是否爱连发短句）
    pub style_notes: String,
    /// 情感与话题边界（不触碰的话题、沟通分寸、底线约定）
    pub boundaries: String,
}

impl SoulProfile {
    pub fn is_empty(&self) -> bool {
        self.relationship.trim().is_empty()
            && self.self_title.trim().is_empty()
            && self.backstory.trim().is_empty()
            && self.style_notes.trim().is_empty()
            && self.boundaries.trim().is_empty()
    }

    pub fn valid(&self) -> bool {
        self.relationship.chars().count() <= 40
            && self.self_title.chars().count() <= 24
            && self.backstory.chars().count() <= 1200
            && self.style_notes.chars().count() <= 600
            && self.boundaries.chars().count() <= 400
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct Persona {
    pub version: u8,
    pub name: String,
    pub identity: String,
    pub address: String,
    pub speech: u8,
    pub initiative: u8,
    pub expression: u8,
    pub emoji: u8,
    pub catchphrase: String,
    pub forbidden: String,
    pub chat: String,
    #[serde(default)]
    pub soul: SoulProfile,
    pub events: BTreeMap<String, Rule>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub lines: Vec<String>,
    pub probability: Option<u8>,
    pub cooldown: Option<u32>,
    /// None 保留事件原有表情和动作语义。
    pub face: Option<Face>,
    pub suppress_gesture: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    Happy,
    Shy,
    Love,
    Dizzy,
    Shocked,
    Stretch,
}
impl Face {
    pub const OPTIONS: [Self; 6] = [
        Self::Happy,
        Self::Shy,
        Self::Love,
        Self::Dizzy,
        Self::Shocked,
        Self::Stretch,
    ];
    pub fn expression(self) -> crate::expressions::Expression {
        use crate::expressions::Expression;
        match self {
            Self::Happy => Expression::Happy,
            Self::Shy => Expression::Shy,
            Self::Love => Expression::Love,
            Self::Dizzy => Expression::Dizzy,
            Self::Shocked => Expression::Shocked,
            Self::Stretch => Expression::Stretch,
        }
    }
}

pub const PRESETS: [&str; 5] = ["lumi", "midnight", "pudding", "zero", "bean"];
pub const EVENTS: [&str; 32] = [
    "time_greeting",
    "time_meal",
    "time_late_night",
    "time_monday",
    "time_off_work",
    "work_fatigue",
    "fullscreen_return",
    "pet_head",
    "poke_react",
    "long_press_hold",
    "clipboard_copy",
    "clipboard_burst",
    "network_offline",
    "network_online",
    "cpu_warm",
    "cpu_high",
    "cpu_cool",
    "volume_mute",
    "volume_loud",
    "notify_arrive",
    "notify_flood",
    "backspace_rage",
    "caps_lock_shout",
    "island_drag_hit",
    "island_drag_dizzy",
    "lock_screen_reunion",
    "rapid_window_switch",
    "window_shake_dizzy",
    "sys_screenshot",
    "sys_audio_switch",
    "sys_recycle_empty",
    "sys_usb_plug",
];
pub const DOMAINS: &[(&str, &str)] = &[
    ("work_fatigue", "专注后休息"),
    ("fullscreen_return", "退出全屏"),
    ("pet_head", "摸头"),
    ("clipboard_burst", "连续复制"),
    ("long_press_hold", "长按拎起"),
    ("cpu_warm", "负载升高"),
    ("cpu_high", "过热"),
    ("cpu_cool", "降温恢复"),
    ("notify_arrive", "收到通知"),
    ("notify_flood", "通知刷屏"),
    ("robot_tease", "被鼠标来回逗弄"),
    ("idle_wake", "离开后回到电脑前"),
    ("typing_finish", "连续敲完一段字停手"),
    ("video_slacking", "工作时段看视频摸鱼"),
    ("idle_daydream", "发呆自言自语主动搭话"),
    ("scene_switch", "切换应用或切出摸鱼"),
    ("meeting_end", "会议或语音结束关麦"),
    ("music_comment", "听歌切歌随口点评"),
];

pub fn presets() -> &'static BTreeMap<String, Persona> {
    static TABLE: std::sync::OnceLock<BTreeMap<String, Persona>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let rows = [
            (
                "微光",
                "自然亲切，有分寸",
                70,
                65,
                60,
                25,
                "今天也慢慢来",
                "早呀",
                "好舒服呀",
                "今天辛苦啦",
                "慢慢改就好",
                "欢迎回来",
                "轻点呀",
            ),
            (
                "小夜",
                "嘴硬心软，含蓄地关心，偶尔吐槽",
                48,
                40,
                40,
                5,
                "真拿你没办法",
                "总算醒了。",
                "只许摸一下。",
                "都几点了，还不睡。",
                "又改主意了？",
                "哦，回来了。",
                "放我下来啦",
            ),
            (
                "布丁",
                "温柔耐心，轻声鼓励",
                80,
                75,
                72,
                35,
                "抱抱",
                "早安呀，慢慢来",
                "再摸摸嘛",
                "辛苦啦，早点休息吧",
                "没关系，慢慢写",
                "见到你真好",
                "带我去哪呀",
            ),
            (
                "阿零",
                "极简克制，直陈事实",
                25,
                20,
                10,
                0,
                "嗯",
                "早。",
                "嗯。",
                "该休息了。",
                "再试一次。",
                "欢迎回来。",
                "放下。",
            ),
            (
                "豆包",
                "活泼幽默，擅长轻松的电脑梗",
                95,
                90,
                95,
                45,
                "嘿嘿",
                "开机大吉！",
                "我的电量满啦",
                "你是夜班猫头鹰吗",
                "退格键申请工伤",
                "失踪人口回归！",
                "请求降落！",
            ),
        ];
        PRESETS
            .into_iter()
            .zip(rows)
            .map(
                |(
                    id,
                    (name, identity, speech, initiative, expression, emoji, tail, g, p, n, b, r, h),
                )| {
                    let events = [
                        ("time_greeting", g),
                        ("pet_head", p),
                        ("time_late_night", n),
                        ("backspace_rage", b),
                        ("lock_screen_reunion", r),
                        ("long_press_hold", h),
                    ]
                    .into_iter()
                    .map(|(k, v)| {
                        (
                            k.into(),
                            Rule {
                                lines: vec![v.into()],
                                ..Default::default()
                            },
                        )
                    })
                    .collect();
                    (
                        id.into(),
                        Persona {
                            version: 1,
                            name: name.into(),
                            identity: identity.into(),
                            speech,
                            initiative,
                            expression,
                            emoji,
                            catchphrase: tail.into(),
                            address: String::new(),
                            forbidden: "主人".into(),
                            chat: String::new(),
                            soul: SoulProfile::default(),
                            events,
                        },
                    )
                },
            )
            .collect()
    })
}
impl Library {
    pub fn is_empty(&self) -> bool {
        self.active.is_empty() && self.custom.is_empty()
    }
    pub fn current(&self) -> Option<&Persona> {
        self.custom
            .get(&self.active)
            .or_else(|| presets().get(&self.active))
            .filter(|p| p.valid())
    }
    pub fn fingerprint(&self, skill: &str) -> String {
        let mut h = DefaultHasher::new();
        self.active.hash(&mut h);
        self.current().hash(&mut h);
        skill.hash(&mut h);
        format!("{:016x}", h.finish())
    }
}
pub enum Channel {
    Bubble,
    Chat,
}
impl Persona {
    pub fn valid(&self) -> bool {
        self.version == 1
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 24
            && [self.speech, self.initiative, self.expression, self.emoji]
                .into_iter()
                .all(|v| v <= 100)
            && self.identity.len() <= 4000
            && self.chat.len() <= 2000
            && self.address.len() <= 64
            && self.catchphrase.len() <= 64
            && self.forbidden.len() <= 256
            && self.soul.valid()
            && self.events.iter().all(|(k, r)| {
                EVENTS.contains(&k.as_str())
                    && r.probability.is_none_or(|v| v <= 100)
                    && r.cooldown.is_none_or(|v| v <= 86400)
                    && r.lines.len() <= 16
                    && r.lines.iter().all(|s| {
                        !s.trim().is_empty()
                            && s.chars().count() <= 22
                            && !s.contains('|')
                            && !s.contains("主人")
                            && !s.contains("作为AI")
                            && !s.contains("作为 AI")
                            && !s.chars().any(char::is_control)
                            && self.allows(s)
                    })
            })
    }
    pub fn allows(&self, text: &str) -> bool {
        !self
            .forbidden
            .split(['，', ','])
            .map(str::trim)
            .any(|w| !w.is_empty() && text.contains(w))
    }
    /// 场景约束与身份分离，聊天不沿用短句限制。
    /// 聊天通道采用“模型无关的自然语言人物灵魂档案”，消除不同模型对冷冰冰数值的理解偏差。
    pub fn prompt(&self, channel: Channel) -> String {
        match channel {
            Channel::Bubble => {
                let extra = format!(
                    "短气泡不超过22字，Emoji概率{}%，示例 {:?}",
                    self.emoji,
                    self.events
                        .iter()
                        .filter_map(|(k, v)| v.lines.first().map(|l| (k, l)))
                        .take(6)
                        .collect::<Vec<_>>()
                );
                format!(
                    "角色 {}，{}。称呼 {}，口头禅 {}，禁用 {}。话量 {}，主动 {}，表现力 {}。{}",
                    self.name,
                    self.identity,
                    self.address,
                    self.catchphrase,
                    self.forbidden,
                    self.speech,
                    self.initiative,
                    self.expression,
                    extra
                )
            }
            Channel::Chat => {
                let speech_desc = match self.speech {
                    0..=30 => "平时话少简短，能一句话说完绝不啰嗦",
                    31..=65 => "话量适中自然，像微信日常聊天一样有来有回",
                    _ => "爱分享日常细节，聊起来比较密，常连发两三条短消息",
                };
                let initiative_desc = match self.initiative {
                    0..=30 => "回应偏克制沉稳，不过度追问",
                    31..=65 => "会自然接话并在合适的时候轻声关心",
                    _ => "会主动惦记对方近况、顺着话题延展聊天",
                };
                let expression_desc = match self.expression {
                    0..=30 => "情绪含蓄克制，关心藏在平淡的字句里",
                    31..=65 => "情绪真实自然，该温柔时温柔，该调侃时调侃",
                    _ => "情绪鲜活直率，喜怒哀乐都带着熟悉的温度",
                };
                let emoji_desc = match self.emoji {
                    0..=10 => "几乎不用表情符号，纯靠文字语气表达",
                    11..=45 => "偶尔在句尾点缀极少量贴合语气的表情",
                    _ => "习惯在合适的地方带一点熟悉的表情或颜文字",
                };

                let mut lines = Vec::new();
                lines.push(format!("你就是「{}」，不是 AI 助手，也不是客服或心理咨询师。", self.name.trim()));
                if !self.soul.relationship.trim().is_empty() {
                    lines.push(format!("你与对方的关系：{}。", self.soul.relationship.trim()));
                }
                if !self.identity.trim().is_empty() {
                    lines.push(format!("你的性格与人物底色：{}。", self.identity.trim()));
                }
                let mut titles = Vec::new();
                if !self.soul.self_title.trim().is_empty() {
                    titles.push(format!("你习惯自称「{}」", self.soul.self_title.trim()));
                }
                if !self.address.trim().is_empty() {
                    titles.push(format!("你称呼对方「{}」", self.address.trim()));
                }
                if !titles.is_empty() {
                    lines.push(format!("{}。", titles.join("，")));
                }
                if !self.soul.backstory.trim().is_empty() {
                    lines.push(format!("你们的共同背景与底稿：{}", self.soul.backstory.trim()));
                }
                lines.push(format!(
                    "你的自然表达节奏：{}；{}；{}；{}。",
                    speech_desc, initiative_desc, expression_desc, emoji_desc
                ));
                if !self.soul.style_notes.trim().is_empty() {
                    lines.push(format!("你的说话微习惯：{}", self.soul.style_notes.trim()));
                }
                if !self.chat.trim().is_empty() {
                    lines.push(format!("聊天习惯与补充：{}", self.chat.trim()));
                }
                if !self.catchphrase.trim().is_empty() {
                    lines.push(format!("偶尔自然带出的口头禅：{}（不必每句硬塞）。", self.catchphrase.trim()));
                }
                if !self.soul.boundaries.trim().is_empty() {
                    lines.push(format!("情感分寸与边界：{}", self.soul.boundaries.trim()));
                }
                if !self.forbidden.trim().is_empty() {
                    lines.push(format!("绝对禁止说出的词语：{}。", self.forbidden.trim()));
                }
                lines.join("\n")
            }
        }
    }
}
pub fn bubble_prompt(lib: &Library, base: &str) -> String {
    match lib.current() {
        Some(p) => format!("{}\n{}", p.prompt(Channel::Bubble), base),
        None => base.into(),
    }
}

/// 在后台读取旧版 Skill，限制文件大小，避免设置页和运行时使用不同的提示或缓存键。
pub fn load_custom_skill_md(config: &crate::config::BubbleAi) -> Option<String> {
    use std::io::Read;
    let path = match config.skill_md_path.trim() {
        "" => "config/bubble_ai_skill.md",
        v => v,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(16004)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}').trim();
    (!text.is_empty()).then(|| text.chars().take(4000).collect())
}
pub fn pool_key(
    domain: &str,
    style: crate::config::RobotCompanionStyle,
    fingerprint: &str,
) -> String {
    use crate::config::RobotCompanionStyle::*;
    let tag = match style {
        Quiet => "quiet",
        Balanced => "balanced",
        Playful => "playful",
    };
    format!("{domain}:{fingerprint}:{tag}")
}

/// 聊天身份在宿主解析。插件只持有不透明绑定，不接触人设、渠道或气泡 Skill。
pub struct ChatIdentity<'a> {
    pub id: &'a str,
    persona: Option<&'a Persona>,
    style: crate::config::RobotCompanionStyle,
}

impl crate::config::AppConfig {
    pub fn chat_identity(&self) -> ChatIdentity<'_> {
        use crate::config::RobotCompanionStyle::*;
        let library = self.personas();
        let persona = library.current();
        let style = self.island.companion_style();
        let id = if persona.is_some() {
            library.active.as_str()
        } else {
            match style {
                Quiet => "legacy/quiet",
                Balanced => "legacy/balanced",
                Playful => "legacy/playful",
            }
        };
        ChatIdentity { id, persona, style }
    }
}

impl ChatIdentity<'_> {
    /// 仅供宿主组装系统消息，不能作为 RPC 的返回值。
    pub fn system_prompt(&self) -> String {
        use crate::config::RobotCompanionStyle::*;
        match self.persona {
            Some(p) => p.prompt(Channel::Chat),
            None => match self.style {
                Quiet => "你是微光，安静克制，按问题需要回答。",
                Balanced => "你是微光，温和有分寸，按问题需要回答。",
                Playful => "你是微光，轻松俏皮，认真回答用户的问题。",
            }
            .to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BubbleAi;
    #[test]
    fn persona_roundtrip_and_identity() {
        let mut ai: BubbleAi = toml::from_str("l2_enabled = false").unwrap();
        assert!(ai.personas.current().is_none());
        for p in presets().values() {
            assert!(p.valid());
            assert!(!p.prompt(Channel::Chat).contains("22字"));
        }
        ai.personas.active = "custom-1".into();
        ai.personas
            .custom
            .insert("custom-1".into(), presets()["bean"].clone());
        let disk = toml::to_string(&ai).unwrap();
        assert_eq!(toml::from_str::<BubbleAi>(&disk).unwrap(), ai);
        let before = ai.personas.fingerprint("A");
        assert_ne!(before, ai.personas.fingerprint("B"));
        ai.personas
            .custom
            .get_mut("custom-1")
            .unwrap()
            .name
            .push('呀');
        assert_ne!(before, ai.personas.fingerprint("A"));
    }
    #[test]
    fn chat_identity_keeps_legacy_settings_and_excludes_bubble_material() {
        let mut cfg = crate::config::AppConfig::default();
        assert!(!cfg.plugins.share_persona_binding);
        cfg.island.robot_companion_style = "quiet".into();
        cfg.personas_mut().active = "missing".into();
        assert_eq!(cfg.chat_identity().id, "legacy/quiet");
        let mut p = presets()["zero"].clone();
        p.chat = "详细讲解".into();
        p.events.get_mut("pet_head").unwrap().lines = vec!["仅限气泡".into()];
        cfg.personas_mut().custom.insert("test".into(), p);
        cfg.personas_mut().active = "test".into();
        let chat = cfg.chat_identity();
        assert_eq!(chat.id, "test");
        assert!(chat.system_prompt().contains("详细讲解"));
        assert!(!chat.system_prompt().contains("仅限气泡"));
    }

    #[test]
    fn reject_unknown_and_out_of_range() {
        let mut p = presets()["zero"].clone();
        p.speech = 101;
        assert!(!p.valid());
        let mut value = serde_json::to_value(p).unwrap();
        value["api_key"] = "no".into();
        assert!(serde_json::from_value::<Persona>(value).is_err());
    }

    #[test]
    fn soul_profile_roundtrip_and_chat_prompt() {
        let mut p = presets()["lumi"].clone();
        // 旧 JSON 缺少 soul 字段时仍可正常反序列化。
        let mut old_json = serde_json::to_value(&p).unwrap();
        old_json.as_object_mut().unwrap().remove("soul");
        let parsed: Persona = serde_json::from_value(old_json).unwrap();
        assert!(parsed.soul.is_empty());

        p.soul.relationship = "前女友，和平分开但仍互相惦记".into();
        p.soul.self_title = "我".into();
        p.soul.backstory = "大学一起在操场夜跑，最爱学校南门的砂锅粥".into();
        p.soul.style_notes = "句末很少用句号，喜欢连发两条短消息".into();
        p.soul.boundaries = "绝不以AI身份说话，不替对方做人生说教".into();
        assert!(p.valid());
        let chat_prompt = p.prompt(Channel::Chat);
        assert!(chat_prompt.contains("前女友"));
        assert!(chat_prompt.contains("砂锅粥"));
        assert!(chat_prompt.contains("句末很少用句号"));
        assert!(!chat_prompt.contains("话量 70"));
    }
}
