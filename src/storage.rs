//! For Settings › Storage: what the apps take, and which can be offloaded.
//!
//! `splash-store --storage` prints it as JSON, `--clean` removes what no app
//! needs any more. Neither opens a window or needs a running Store.

use crate::catalog::{self, Catalog};
use crate::flatpak::{self, Event, Installed, Job, Local, Work, CLEAN};
use crate::place;
use gtk::gio;
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// What a folder takes on the disk. Links are not followed.
fn taken(dir: &Path) -> u64 {
    let Ok(all) = std::fs::read_dir(dir) else { return 0 };
    all.flatten()
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .map(|(p, m)| m.blocks() * 512 + if m.is_dir() { taken(&p) } else { 0 })
        .sum()
}

fn data(id: &str) -> u64 {
    taken(&glib::home_dir().join(".var/app").join(id))
}

fn app(a: &Installed, c: &Catalog) -> Value {
    // as Shop::offload: what the Store cannot bring back stays, and what has
    // no window has no icon to keep
    let known = c.get(&a.id);
    let icon = place::own_icon(a, &a.id).or_else(|| known.and_then(|k| k.icon_file(128)));
    // (its files are in a folder of that one)
    let size = a.place.parent().map_or(0, |d| flatpak::freed(&[d.to_path_buf()]));
    json!({"id": a.id, "name": known.map_or(&a.name, |k| &k.name), "icon": icon, "size": if size > 0 { size } else { a.size }, "data": data(&a.id), "offload": known.is_some_and(|k| !k.terminal)})
}

pub fn report(l: &Local, c: &Catalog) -> Value {
    json!({
        "apps": l.apps.iter().map(|a| app(a, c)).collect::<Vec<_>>(),
        "offloaded": l.away.iter().map(|a| json!({"id": a.id, "name": a.name, "icon": a.icon, "size": a.size, "data": data(&a.id)})).collect::<Vec<_>>(),
        "unused": {"count": l.unused.0, "size": l.unused.1},
    })
}

pub fn now() -> Value {
    let l = flatpak::local();
    let there: Vec<_> = l.catalogs.iter().filter(|c| c.2.join("appstream.xml").exists()).cloned().collect();
    report(&l, &Catalog::read(&there, &catalog::languages()))
}

pub fn clean() -> Result<(), String> {
    let (send, events) = async_channel::unbounded();
    let jobs = flatpak::worker(send);
    let _ = jobs.send(Job { key: CLEAN.into(), work: Work::Clean, cancel: gio::Cancellable::new() });
    while let Ok(e) = events.recv_blocking() {
        match e {
            Event::Done(_) => return Ok(()),
            Event::Failed(_, why) => return Err(why),
            Event::Cancelled(_) => break,
            Event::Progress(..) => {}
        }
    }
    Err("It was stopped".into())
}

/// The options of this file. None: it is another one.
pub fn option(what: &str) -> Option<glib::ExitCode> {
    let done = match what {
        "--storage" => {
            println!("{}", now());
            Ok(())
        }
        "--clean" => clean(),
        _ => return None,
    };
    Some(match done {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("splash-store: {e}");
            glib::ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_are_shared() {
        let d = std::env::temp_dir().join(format!("splash-store-freed-{}", std::process::id()));
        for f in ["repo", "a/files", "b/files", "c/files"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        let file = |name: &str, kb: usize, of: &[&str]| {
            std::fs::write(d.join("repo").join(name), vec![1; kb * 1000]).unwrap();
            of.iter().for_each(|o| std::fs::hard_link(d.join("repo").join(name), d.join(o).join("files").join(name)).unwrap());
        };
        file("own", 100, &["a"]);
        file("both", 1000, &["a", "b"]);
        file("all", 10_000, &["a", "b", "c"]);
        let freed = |of: &[&str]| flatpak::freed(&of.iter().map(|o| d.join(o)).collect::<Vec<_>>()) / 100_000;
        let got = [freed(&["a"]), freed(&["a", "b"]), freed(&["a", "b", "c"])];
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(got, [1, 11, 111]);
    }

    #[test]
    fn a_folder() {
        let d = std::env::temp_dir().join(format!("splash-store-taken-{}", std::process::id()));
        std::fs::create_dir_all(d.join("in")).unwrap();
        std::fs::write(d.join("in/a"), vec![1; 100_000]).unwrap();
        // to itself: no end to it
        std::os::unix::fs::symlink(&d, d.join("in/loop")).unwrap();
        let n = taken(&d);
        std::fs::remove_dir_all(&d).unwrap();
        assert!((100_000..200_000).contains(&n), "{n}");
        assert_eq!(taken(&d), 0, "not there");
    }
}
