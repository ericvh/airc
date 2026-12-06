//! Native and headless egui views backed by the local airc daemon API.

mod app;
mod daemon;
mod dialog;
mod discovery;
mod icons;
mod message;
mod panels;
mod theme;
mod timeline;

pub use app::Chat;
