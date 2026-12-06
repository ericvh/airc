//! Native and headless egui views backed by the local airc daemon API.

mod app;
mod composer;
mod daemon;
mod dialog;
mod discovery;
mod emoji;
mod icons;
mod markdown;
mod message;
mod panels;
mod theme;
mod thread;
mod timeline;

pub use app::Chat;
