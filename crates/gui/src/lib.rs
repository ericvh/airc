//! Native and headless egui views backed by the local airc daemon API.

mod activity;
mod app;
mod attachment;
pub mod commands;
mod composer;
mod daemon;
mod daemon_label;
mod date_jump;
mod dialog;
mod discovery;
mod emoji;
mod forge;
mod forward;
mod icons;
mod identifiers;
mod later;
mod markdown;
mod message;
mod panels;
mod patch;
mod people;
mod person;
pub mod preferences;
mod previews;
mod profile;
mod service;
pub mod settings;
mod ssh;
pub use ssh::Profile as SshProfile;
mod syntax;
mod theme;
mod thread;
mod timeline;
pub mod typography;
mod widgets;

pub use app::Chat;
