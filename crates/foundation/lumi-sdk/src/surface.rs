//! 每个插件进程只连接一个宿主会话。首次显示前可接收样式，无需初始化图形后端。
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

pub const CAPABILITY: &str = "theme-surface-v1";
pub const CHANGED: &str = "theme.surface.v1";

/// 枚举限制线上值，同时固定 Aether UI 对应的材质序号。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum Material {
    LiquidGlass = 0,
    Acrylic = 1,
    Mica = 2,
    Metal = 3,
    Paper = 4,
    Obsidian = 5,
    Borderless = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Default,
    Cyber,
    Studio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub material: Material,
    pub dark: bool,
    pub tone: Tone,
}

impl Style {
    pub fn tone_index(self) -> i32 {
        match (self.material, self.tone) {
            (Material::LiquidGlass, Tone::Cyber) => 8,
            (Material::LiquidGlass, Tone::Studio) => 9,
            _ => self.material as i32,
        }
    }
}

/// 两个目标同时提交，避免窗口切换时读到另一份配置的样式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub revision: u64,
    pub embedded: Style,
    pub standalone: Style,
}

/// 仅更新真正发生变化的目标，避免设置窗口换肤覆盖独立窗口的手动明暗。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub embedded: bool,
    pub standalone: bool,
}
impl Changes {
    pub fn affects(self, embedded: bool) -> bool {
        if embedded {
            self.embedded
        } else {
            self.standalone
        }
    }
}

#[derive(Default)]
pub struct Cache(Mutex<Option<Update>>);
impl Cache {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }
    /// 仅接受严格递增的完整快照，重复或无法解析的通知保留上一有效值。
    pub fn accept(&self, params: serde_json::Value) -> Changes {
        let Ok(update) = serde_json::from_value::<Update>(params) else {
            return Changes::default();
        };
        let mut latest = self.0.lock().unwrap();
        if update.revision == 0 || latest.is_some_and(|prev| prev.revision >= update.revision) {
            return Changes::default();
        }
        let changes = Changes {
            embedded: latest.is_none_or(|prev| prev.embedded != update.embedded),
            standalone: latest.is_none_or(|prev| prev.standalone != update.standalone),
        };
        *latest = Some(update);
        changes
    }
    pub fn get(&self, embedded: bool) -> Option<Style> {
        self.0
            .lock()
            .unwrap()
            .map(|u| if embedded { u.embedded } else { u.standalone })
    }
}

/// 第一方独立进程使用。多会话客户端为每条连接创建独立 Cache。
pub static CURRENT: Cache = Cache::new();

/// 供使用 Aether UI 的第一方窗口在显示前、切换挂载方式和样式通知时调用。
/// 旧宿主没有快照，此时保留原窗口自己的明暗与配色。
#[macro_export]
macro_rules! apply_panel_surface {
    ($window:expr, $embedded:expr) => {{
        if let Some(style) = $crate::surface::CURRENT.get($embedded) {
            $window.invoke_apply_surface(style.material as i32, style.tone_index(), style.dark);
        }
    }};
}

#[test]
fn surface_cache_rejects_stale_and_unknown_styles() {
    let cache = Cache::new();
    let data = serde_json::json!({"revision":2,"embedded":{"material":"paper","dark":false,"tone":"default"},"standalone":{"material":"metal","dark":true,"tone":"default"}});
    assert!(cache.accept(data.clone()).embedded);
    assert_eq!(cache.accept(data.clone()), Changes::default());
    let mut stale = data.clone();
    stale["revision"] = 1.into();
    stale["embedded"]["material"] = "mica".into();
    assert_eq!(cache.accept(stale.clone()), Changes::default());
    stale["revision"] = 3.into();
    stale["embedded"]["material"] = "original".into();
    assert_eq!(cache.accept(stale), Changes::default());
    assert_eq!(cache.get(true).unwrap().material, Material::Paper);
    assert_eq!(cache.get(false).unwrap().material, Material::Metal);
    assert!(Cache::new().accept(data.clone()).embedded);
    let mut local = data;
    local["revision"] = 4.into();
    local["embedded"]["material"] = "mica".into();
    assert_eq!(
        cache.accept(local),
        Changes {
            embedded: true,
            standalone: false
        }
    );
    assert!(
        serde_json::from_value::<crate::rpc::ThemeChanged>(
            serde_json::json!({"light":true,"material":"metal"})
        )
        .is_err()
    );
}
