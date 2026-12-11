use crate::runtime::{FeatureModule, ModuleAction, RuntimeContext};

mod panel;

pub use panel::run;

pub use lumi_core::settings_ipc::MAIL_TITLE as TITLE;

pub struct MailFeature;

impl FeatureModule for MailFeature {
    fn id(&self) -> &'static str {
        "mail"
    }

    fn on_action(&mut self, action: &ModuleAction, _: &mut RuntimeContext<'_>) -> bool {
        if let ModuleAction::Command { target, name } = action
            && *target == self.id()
            && name == "open_panel"
        {
            crate::host::panels::open_panel(TITLE, "--mail");
            return true;
        }
        false
    }
}
