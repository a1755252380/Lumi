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
    pub fn prompt(&self, channel: Channel) -> String {
        let extra = match channel {
            Channel::Bubble => format!(
                "短气泡不超过22字，Emoji概率{}%，示例 {:?}",
                self.emoji,
                self.events
                    .iter()
                    .filter_map(|(k, v)| v.lines.first().map(|l| (k, l)))
                    .take(6)
                    .collect::<Vec<_>>()
            ),
            Channel::Chat => self.chat.clone(),
        };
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
}
pub fn bubble_prompt(lib: &Library, base: &str) -> String {
    match lib.current() {
        Some(p) => format!("{}\n{}", p.prompt(Channel::Bubble), base),
        None => base.into(),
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
