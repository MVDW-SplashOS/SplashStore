//! The icons of apps that are not here: being installed, or offloaded to save
//! space. They are desktop files in two folders of the Store's, which the
//! shell has as its last data folders: once the app itself is there, its own
//! desktop file goes first. How far one is goes over the bus.

use crate::flatpak::Installed;
use gtk::gio;
use gtk::prelude::*;
use std::path::{Path, PathBuf};

const GROUP: &str = "Desktop Entry";

/// What brings an offloaded app back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Away {
    pub id: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    pub user: bool,
    pub remote: String,
    pub reference: String,
    /// what it took
    pub size: u64,
    /// for one user, remote, reference
    pub addons: Vec<(bool, String, String)>,
}

/// Gone after a restart, as is the work.
pub fn installing() -> PathBuf {
    glib::user_runtime_dir().join("splash-store/installing")
}

pub fn offloaded() -> PathBuf {
    glib::user_data_dir().join("splash-store/offloaded")
}

/// It becomes a file name and part of a command.
fn safe(id: &str) -> bool {
    id.contains('.') && !id.starts_with(['.', '-']) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
}

/// In one step: the shell looks at every change.
fn write(dir: &Path, name: &str, data: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let new = dir.join(format!(".{name}.new"));
    std::fs::write(&new, data)?;
    std::fs::rename(new, dir.join(name))
}

/// Puts the icon there, and says where.
fn keep_icon(dir: &Path, name: &str, from: Option<PathBuf>) -> String {
    let Some(from) = from else { return "application-x-executable".into() };
    let ext = from.extension().map_or("png".into(), |e| e.to_string_lossy().into_owned());
    let (dir, name) = (dir.join("icons"), format!("{name}.{ext}"));
    match std::fs::read(&from).and_then(|d| write(&dir, &name, &d)) {
        Ok(()) => dir.join(name).display().to_string(),
        Err(_) => "application-x-executable".into(),
    }
}

/// An app that is on its way.
pub fn begin(id: &str, name: &str, icon: Option<PathBuf>, categories: &[String]) {
    if !safe(id) {
        return;
    }
    let dir = installing();
    let f = glib::KeyFile::new();
    let set = |k: &str, v: &str| f.set_string(GROUP, k, v);
    set("Type", "Application");
    set("Name", name);
    set("Icon", &keep_icon(&dir, id, icon));
    // its page, where it can be stopped
    set("Exec", &format!("splash-store appstream:{id}"));
    set("Categories", &categories.iter().map(|c| format!("{c};")).collect::<String>());
    set("X-SplashOS-App", id);
    set("X-SplashOS-State", "installing");
    if let Err(e) = write(&dir.join("applications"), &format!("{id}.desktop"), f.to_data().as_bytes()) {
        glib::g_warning!("splash-store", "no icon for {id}: {e}");
    }
}

pub fn end(id: &str) {
    drop_from(&installing(), id);
}

/// Left by a Store that did not get to the end.
pub fn tidy() {
    let _ = std::fs::remove_dir_all(installing().join("applications"));
    let _ = std::fs::remove_dir_all(installing().join("icons"));
}

fn files(dir: &Path) -> Vec<(PathBuf, glib::KeyFile)> {
    let mut all: Vec<_> = std::fs::read_dir(dir.join("applications"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "desktop"))
        .filter_map(|p| {
            let f = glib::KeyFile::new();
            f.load_from_file(&p, glib::KeyFileFlags::KEEP_TRANSLATIONS).ok()?;
            Some((p, f))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn text(f: &glib::KeyFile, key: &str) -> String {
    f.string(GROUP, key).map(String::from).unwrap_or_default()
}

fn drop_from(dir: &Path, id: &str) {
    for (p, f) in files(dir) {
        if text(&f, "X-SplashOS-App") == id {
            let _ = std::fs::remove_file(&p);
            let icon = PathBuf::from(text(&f, "Icon"));
            if icon.starts_with(dir) {
                let _ = std::fs::remove_file(icon);
            }
        }
    }
}

/// The icon an app brought along, the best for a large one.
pub fn own_icon(a: &Installed, name: &str) -> Option<PathBuf> {
    let p = a.place.parent()?.join("export/share/icons/hicolor");
    ["scalable/apps", "512x512/apps", "256x256/apps", "128x128/apps", "64x64/apps", "48x48/apps"].iter().flat_map(|d| ["svg", "png"].map(|e| p.join(d).join(format!("{name}.{e}")))).find(|p| p.exists())
}

/// Keeps the icons of an app that is about to go, one for each it has in the
/// menu. Under the same names: folders and the dash know them by that.
pub fn put_away(a: &Installed, back: &Away, icon: Option<PathBuf>) -> Result<(), String> {
    if !safe(&a.id) {
        return Err("It has an unusual name".into());
    }
    let dir = offloaded();
    let from = a.place.parent().map(|p| p.join("export/share/applications")).unwrap_or_default();
    let mut any = false;
    for e in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let file = e.file_name().to_string_lossy().into_owned();
        let f = glib::KeyFile::new();
        let Some(stem) = file.strip_suffix(".desktop").filter(|s| safe(s)) else { continue };
        if f.load_from_file(e.path(), glib::KeyFileFlags::KEEP_TRANSLATIONS).is_err() || f.boolean(GROUP, "NoDisplay").unwrap_or(false) || f.boolean(GROUP, "Hidden").unwrap_or(false) {
            continue;
        }
        // what only the app itself can do
        for g in f.groups().iter().filter(|g| g.as_str() != GROUP) {
            let _ = f.remove_group(g);
        }
        for k in f.keys(GROUP).map(|k| k.iter().map(|k| k.to_string()).collect::<Vec<_>>()).unwrap_or_default() {
            if ["TryExec", "MimeType", "Actions", "DBusActivatable", "Path", "Implements", "Terminal", "StartupNotify"].contains(&k.as_str()) || k.starts_with("X-") {
                let _ = f.remove_key(GROUP, &k);
            }
        }
        let set = |k: &str, v: &str| f.set_string(GROUP, k, v);
        set("Icon", &keep_icon(&dir, stem, own_icon(a, &text(&f, "Icon")).or(icon.clone())));
        set("Exec", &format!("splash-store --restore {}", a.id));
        set("X-SplashOS-App", &a.id);
        set("X-SplashOS-State", "offloaded");
        set("X-SplashOS-Title", &back.name);
        set("X-SplashOS-Remote", &back.remote);
        set("X-SplashOS-Reference", &back.reference);
        f.set_boolean(GROUP, "X-SplashOS-User", back.user);
        f.set_uint64(GROUP, "X-SplashOS-Size", back.size);
        let addons: Vec<String> = back.addons.iter().map(|(u, r, a)| format!("{} {r} {a}", if *u { "user" } else { "system" })).collect();
        set("X-SplashOS-Addons", &addons.iter().map(|a| format!("{a};")).collect::<String>());
        write(&dir.join("applications"), &file, f.to_data().as_bytes()).map_err(|e| e.to_string())?;
        any = true;
    }
    any.then_some(()).ok_or("It has no icon to keep".into())
}

pub fn away() -> Vec<Away> {
    let mut all: Vec<Away> = Vec::new();
    for (_, f) in files(&offloaded()) {
        let a = Away {
            id: text(&f, "X-SplashOS-App"),
            name: text(&f, "X-SplashOS-Title"),
            icon: Some(PathBuf::from(text(&f, "Icon"))).filter(|p| p.is_absolute()),
            user: f.boolean(GROUP, "X-SplashOS-User").unwrap_or(false),
            remote: text(&f, "X-SplashOS-Remote"),
            reference: text(&f, "X-SplashOS-Reference"),
            size: f.uint64(GROUP, "X-SplashOS-Size").unwrap_or(0),
            addons: f
                .string_list(GROUP, "X-SplashOS-Addons")
                .map(|l| l.iter().filter_map(|s| s.split(' ').map(String::from).collect::<Vec<_>>().try_into().ok()).map(|[u, r, a]: [String; 3]| (u == "user", r, a)).collect())
                .unwrap_or_default(),
        };
        if safe(&a.id) && !a.reference.is_empty() && !all.iter().any(|b| b.id == a.id) {
            all.push(a);
        }
    }
    all.sort_by_key(|a| a.name.to_lowercase());
    all
}

/// It is back, or not wanted any more.
pub fn forget(id: &str) {
    drop_from(&offloaded(), id);
}

/// For the shell: 0 to 1; below that it waits, above it is over.
pub fn tell(id: &str, part: f64) {
    if let Some(bus) = gio::Application::default().and_then(|a| a.dbus_connection()) {
        let _ = bus.emit_signal(None, "/com/splashos/Store", "com.splashos.Store.Installing", "Progress", Some(&(id, part).to_variant()));
    }
}

pub const WAITS: f64 = -1.0;
pub const OVER: f64 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(safe("org.example.App-1_x"));
        for bad in ["", "app", "../x.y", ".a.b", "-a.b", "a.b c", "a.b;c", "a.b%u"] {
            assert!(!safe(bad), "{bad}");
        }
    }
}
