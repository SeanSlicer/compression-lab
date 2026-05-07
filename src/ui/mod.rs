//! GUI layer. The entry point is [`App::run`], which boots an `eframe`
//! window and hands frame-by-frame rendering to [`App::update`].

pub mod app;
pub mod views;

pub use app::App;
