use std::time::Instant;

use lumi_core::{config::AppConfig, event::LumiEvent};

use super::{
    context::RuntimeContext,
    traits::{FeatureModule, ModuleAction, ProviderModule},
};

/// Central registration hub for drop-in providers and feature modules.
///
/// To wire a newly pasted module under `src/providers/<name>/` or `src/modules/<name>/`:
/// 1. Implement `ProviderModule` or `FeatureModule`.
/// 2. Register one line inside `ModuleRegistry::build_default()`.
#[derive(Default)]
pub struct ModuleRegistry {
    providers: Vec<Box<dyn ProviderModule>>,
    features: Vec<Box<dyn FeatureModule>>,
}

impl ModuleRegistry {
    pub fn build_default() -> Self {
        let mut registry = Self::default();
        // Register drop-in providers here:
        registry.add_provider(crate::providers::weather::WeatherProvider::default());
        registry.add_provider(crate::providers::mail::MailboxProvider::default());
        //
        // Register drop-in desktop feature modules here:
        registry.add_feature(crate::modules::mail::MailFeature);
        registry.add_feature(crate::modules::chat::ChatFeature);
        registry.add_feature(crate::modules::workspace_panel::WorkspacePanel::default());
        registry.add_feature(crate::modules::desktop_aesthetics::DesktopAestheticsModule::default());
        registry.add_feature(crate::modules::desktop_widgets::DesktopWidgetsModule::default());
        registry.add_feature(crate::modules::lyrics::DesktopLyricsModule::default());
        registry
    }

    #[allow(dead_code)]
    pub fn add_provider<P: ProviderModule + 'static>(&mut self, provider: P) {
        self.providers.push(Box::new(provider));
    }

    #[allow(dead_code)]
    pub fn add_feature<F: FeatureModule + 'static>(&mut self, feature: F) {
        self.features.push(Box::new(feature));
    }

    pub fn on_config(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        for provider in &mut self.providers {
            provider.on_config(config, previous, ctx);
        }
        for feature in &mut self.features {
            feature.on_config(config, previous, ctx);
        }
    }

    pub fn poll_providers(&mut self, ctx: &mut RuntimeContext<'_>) {
        for provider in &mut self.providers {
            provider.poll_events(ctx);
        }
    }

    pub fn dispatch_event(&mut self, event: &LumiEvent, ctx: &mut RuntimeContext<'_>) {
        for feature in &mut self.features {
            feature.on_event(event, ctx);
        }
    }

    #[allow(dead_code)]
    pub fn dispatch_action(&mut self, action: &ModuleAction, ctx: &mut RuntimeContext<'_>) -> bool {
        for provider in &mut self.providers {
            if provider.on_action(action, ctx) {
                return true;
            }
        }
        for feature in &mut self.features {
            if feature.on_action(action, ctx) {
                return true;
            }
        }
        false
    }

    pub fn tick_features(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
        let mut animating = false;
        for feature in &mut self.features {
            animating |= feature.tick_and_render(now, ctx);
        }
        animating
    }

    pub fn wants_idle_tick(&self) -> bool {
        self.features.iter().any(|feature| feature.wants_idle_tick())
    }

    pub fn dispatch_window_message(
        &mut self,
        message: u32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
        ctx: &mut RuntimeContext<'_>,
    ) -> bool {
        for feature in &mut self.features {
            if feature.on_window_message(message, wparam, lparam, ctx) {
                return true;
            }
        }
        false
    }
}
