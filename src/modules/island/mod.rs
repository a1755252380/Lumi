mod avoidance;
mod file_drop;
mod companionship;
mod companion_motion;
mod encounters;
pub mod scene;
mod robot_activity;
mod side_dodge;
mod side_dodge_scripts;
mod declarative_timeline;
mod signal_probes;
mod timeline_registry;
pub(crate) use timeline_registry::VolumeEdge;

#[allow(dead_code)]
mod system_auth;

#[allow(dead_code)]
mod hardware_privacy;

#[allow(dead_code)]
mod window_avoidance;

#[allow(dead_code)]
mod volume_extreme;

#[allow(dead_code)]
mod time_rituals;

#[allow(dead_code)]
mod petting_and_hold;

#[allow(dead_code)]
mod notify_reaction;

#[allow(dead_code)]
mod network_state;

#[allow(dead_code)]
mod high_load_cheer;

#[allow(dead_code)]
mod fullscreen_return;

#[allow(dead_code)]
mod clipboard_reaction;

#[allow(dead_code)]
mod backspace_rage;

#[allow(dead_code)]
mod caps_lock_shout;

#[allow(dead_code)]
mod island_drag_physics;

#[allow(dead_code)]
mod lock_screen_reunion;

#[allow(dead_code)]
mod rapid_window_switch;

#[allow(dead_code)]
mod window_shake_dizzy;

pub use scene::Scene;
