//! Native and headless egui views backed by the local airc daemon API.

mod activity;
mod app;
mod attachment;
mod composer;
mod daemon;
mod dialog;
mod discovery;
mod emoji;
mod forward;
mod icons;
mod identifiers;
mod later;
mod markdown;
mod message;
mod panels;
mod people;
mod person;
pub mod preferences;
mod previews;
mod profile;
mod service;
pub mod settings;
mod theme;
mod thread;
mod timeline;
pub mod typography;

pub use app::Chat;
