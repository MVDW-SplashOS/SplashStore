pub mod background;
pub mod detail;
pub mod flatpak;
pub mod gui;
pub mod mine;
mod mpv;
pub mod place;
pub mod prefs;
pub mod shop;
pub mod storage;
pub mod video;

// the pages, which the website shows too
pub use splash_store_ui::{cards, catalog, discover, front, grid};
pub use splash_ui as ui;

pub const APP_ID: &str = "com.splashos.Store";
