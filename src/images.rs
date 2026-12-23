//! Pictures from the web, kept for the next time.

use crate::front;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::PathBuf;

/// An icon from a file, decoded off the main thread. `now` says whether the
/// widget still wants it.
pub fn icon(image: &gtk::Image, path: Option<PathBuf>) {
    let mark = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    image.set_widget_name(&mark);
    image.set_icon_name(Some("application-x-executable"));
    let Some(path) = path else { return };
    let weak = image.downgrade();
    glib::spawn_future_local(async move {
        let t = gio::spawn_blocking(move || gdk::Texture::from_filename(path)).await;
        // a row that is used again may be another app's by now
        if let (Some(i), Ok(Ok(t))) = (weak.upgrade().filter(|i| i.widget_name() == mark), t) {
            i.set_paintable(Some(&t));
        }
    });
}

fn kept(url: &str) -> PathBuf {
    let name = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, url).unwrap_or_default();
    glib::user_cache_dir().join("splash-store/pictures").join(name.as_str())
}

fn get(url: &str) -> Result<gdk::Texture, String> {
    let path = kept(url);
    if let Ok(t) = gdk::Texture::from_filename(&path) {
        return Ok(t);
    }
    let data = front::fetch(url, None)?;
    let t = gdk::Texture::from_bytes(&glib::Bytes::from(&data)).map_err(|e| e.to_string())?;
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(&path, data);
    Ok(t)
}

/// Shows a picture of the web; `done` hears whether it worked.
pub fn picture(p: &gtk::Picture, url: &str, done: impl Fn(bool) + 'static) {
    let url = url.to_string();
    first(p, move || vec![url], done);
}

/// Shows the first of these that there is. `urls` is asked off the main thread.
pub fn first(p: &gtk::Picture, urls: impl FnOnce() -> Vec<String> + Send + 'static, done: impl Fn(bool) + 'static) {
    let weak = p.downgrade();
    glib::spawn_future_local(async move {
        let t = gio::spawn_blocking(move || urls().iter().find_map(|u| get(u).ok()).ok_or(())).await;
        let Some(p) = weak.upgrade() else { return };
        match t {
            Ok(Ok(t)) => {
                p.set_paintable(Some(&t));
                done(true);
            }
            _ => done(false),
        }
    });
}

/// Pictures nobody looked at for a month.
pub fn tidy() {
    let old = std::time::Duration::from_secs(30 * 24 * 3600);
    for f in std::fs::read_dir(glib::user_cache_dir().join("splash-store/pictures")).into_iter().flatten().flatten() {
        let used = f.metadata().and_then(|m| m.accessed().or(m.modified()));
        if used.ok().and_then(|u| u.elapsed().ok()).is_some_and(|e| e > old) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
