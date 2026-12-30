//! The Soyeht desktop client for Linux, Windows and macOS, drawn with GPUI.
//!
//! `soyeht-client` owns the engine connection and the state; this crate owns the window: the
//! design tokens (`theme`), the neumorphic surfaces (`neo`), the terminal painter and the views.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod agent_actions;
mod agent_keys;
mod alert_locks;
mod alerts;
mod app;
mod assets;
mod attach;
pub mod avatar;
mod avatar_actions;
mod avatar_settings_ui;
mod avatar_voice_test;
mod build_info;
mod cloud_form;
mod cloud_providers;
mod composer_field;
mod destination;
mod diagnostics_copy;
mod editor_input;
mod editor_ui;
mod editor_view;
mod file_open;
#[cfg(feature = "dev-tools")]
mod fixture;
mod folder;
mod folder_flow;
mod fonts;
#[cfg(feature = "dev-tools")]
mod gallery;
mod graphics;
mod inbox_flow;
#[cfg(all(test, feature = "dev-tools"))]
mod layout_audit;
mod layout_edit;
mod logging;
mod loop_form;
mod motion;
#[cfg(feature = "dev-tools")]
mod move_fixture;
mod move_ui;
mod neo;
mod open_menu;
mod os_notify;
mod pairing_ui;
mod pane_floors;
mod pane_ui;
mod picture;
mod pointer;
mod popup_fit;
mod prefs;
mod race_flow;
mod redock;
mod rename;
mod shortcuts;
mod slash_ui;
mod stage;
mod start_flow;
mod switch_flow;
mod tasks_ui;
mod terminal_input;
mod terminal_mouse;
mod terminal_view;
#[cfg(test)]
mod test_sources;
pub mod theme;
mod uninstall_ui;
mod update_checks;
mod views;
mod voice_choices;
mod voice_models;
mod voice_session;
mod web_page;
mod web_surface;
mod window_size;
mod workbench;
mod writing_flow;
mod writing_style;
mod writing_ui;

pub use app::run;
#[cfg(feature = "dev-tools")]
pub use fixture::run as run_fixture;
#[cfg(feature = "dev-tools")]
pub use gallery::run as run_gallery;
