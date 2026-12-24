//! Everything that asks flatpak: what is here, what is newer, and the work
//! itself. All of it is slow: never on the main thread.

use crate::place::{self, Away};
use crate::prefs;
use gtk::gio;
use libflatpak::prelude::*;
use libflatpak::{Installation, RefKind, Remote, Transaction, TransactionOperationType};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

const NO: Option<&gio::Cancellable> = None;

/// In the background nobody is there to type a password.
pub static QUIET: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub reference: String,
    pub origin: String,
    pub user: bool,
    pub size: u64,
    pub version: String,
    /// where its files are
    pub place: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    pub id: String,
    pub name: String,
    pub reference: String,
    pub user: bool,
    pub download: u64,
    /// not a runtime
    pub app: bool,
}

/// What is on this computer.
#[derive(Clone, Debug, Default)]
pub struct Local {
    pub apps: Vec<Installed>,
    /// not here, but their icon and data are
    pub away: Vec<Away>,
    /// references of runtimes and add-ons
    pub others: Vec<String>,
    /// remote, for one user, its catalogue
    pub catalogs: Vec<(String, bool, PathBuf)>,
    /// nobody uses them any more: how many, bytes
    pub unused: (usize, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Install { user: bool, remote: String, reference: String },
    Remove { user: bool, reference: String },
    /// for one user, reference
    Update(Vec<(bool, String)>),
    /// a .flatpakref
    Ref(Vec<u8>),
    /// a .flatpak
    Bundle(PathBuf),
    /// runtimes nobody uses
    Clean,
}

pub struct Job {
    /// the app, or UPDATES or CLEAN
    pub key: String,
    pub work: Work,
    pub cancel: gio::Cancellable,
}

pub const UPDATES: &str = "*updates";
pub const CLEAN: &str = "*clean";

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// 0 to 1, and about which app
    Progress(String, f64),
    Done(String),
    Failed(String, String),
    Cancelled(String),
}

/// The system's and the user's.
fn installations() -> Vec<Installation> {
    let user = Installation::new_user(NO);
    // the tests never look at the computer they run on
    let system = if std::env::var_os("SPLASH_STORE_USER_ONLY").is_some() { None } else { Installation::new_system(NO).ok() };
    if let Err(e) = &user {
        glib::g_warning!("splash-store", "{e}");
    }
    let all: Vec<Installation> = system.into_iter().chain(user.ok()).collect();
    all.iter().for_each(|i| i.set_no_interaction(QUIET.load(Ordering::Relaxed)));
    all
}

fn installation(user: bool) -> Result<Installation, String> {
    installations().into_iter().find(|i| i.is_user() == user).ok_or("flatpak does not work here".into())
}

fn remotes(i: &Installation) -> Vec<Remote> {
    let mut r: Vec<Remote> = i.list_remotes(NO).unwrap_or_default().into_iter().filter(|r| !r.is_disabled() && !r.is_noenumerate()).collect();
    // SplashOS's own has everything Flathub has: an app in both is taken from there
    r.sort_by_key(|r| (r.name().as_deref() != Some("splashos"), -r.prio()));
    r
}

/// Where new apps go, that one first.
fn sorted(for_user: bool) -> Vec<Installation> {
    let mut all = installations();
    all.sort_by_key(|i| i.is_user() != for_user);
    all
}

/// What comes free when these folders of apps and runtimes go, all together.
/// The sizes flatpak tells count a file that several have for each of them,
/// and languages that were never downloaded.
pub fn freed(dirs: &[PathBuf]) -> u64 {
    use std::os::unix::fs::MetadataExt;
    // by file: its names in here, all its names, what it takes
    let mut files: std::collections::HashMap<(u64, u64), (u64, u64, u64)> = Default::default();
    let mut todo = dirs.to_vec();
    let mut folders = 0;
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                folders += m.blocks() * 512;
                todo.push(e.path());
            } else {
                files.entry((m.dev(), m.ino())).or_insert((0, m.nlink(), m.blocks() * 512)).0 += 1;
            }
        }
    }
    // one more name is in flatpak's repository, and goes too
    folders + files.values().filter(|(here, all, _)| here + 1 >= *all).map(|f| f.2).sum::<u64>()
}

pub fn local() -> Local {
    let mut l = Local::default();
    for i in sorted(prefs::now().for_user) {
        let user = i.is_user();
        for r in i.list_installed_refs(NO).unwrap_or_default() {
            let (Some(reference), Some(id)) = (r.format_ref(), r.name()) else { continue };
            if r.kind() != RefKind::App {
                l.others.push(reference.into());
                continue;
            }
            // one of two branches starts
            if !r.is_current() {
                continue;
            }
            l.apps.push(Installed {
                name: r.appdata_name().map_or(id.to_string(), |n| n.into()),
                version: r.appdata_version().map(String::from).unwrap_or_default(),
                origin: r.origin().map(String::from).unwrap_or_default(),
                place: r.deploy_dir().map(|d| PathBuf::from(d.as_str()).join("files")).unwrap_or_default(),
                size: r.installed_size(),
                id: id.into(),
                reference: reference.into(),
                user,
            });
        }
        for r in remotes(&i) {
            if let (Some(name), Some(dir)) = (r.name(), r.appstream_dir(None).and_then(|d| d.path())) {
                l.catalogs.push((name.into(), user, dir));
            }
        }
        let unused = i.list_unused_refs(None, NO).unwrap_or_default();
        l.unused.0 += unused.len();
        l.unused.1 += freed(&unused.iter().filter_map(|r| r.deploy_dir()).map(|d| PathBuf::from(d.as_str())).collect::<Vec<_>>());
    }
    l.apps.sort_by_key(|a| a.name.to_lowercase());
    l.away = place::away();
    l.away.retain(|a| !l.apps.iter().any(|b| b.id == a.id));
    l
}

/// Downloads catalogues that are older than `age` seconds. Whether one was,
/// and what went wrong.
pub fn refresh(age: u64) -> (bool, Option<String>) {
    let (mut new, mut wrong, mut any) = (false, None, false);
    for i in installations() {
        for r in remotes(&i) {
            any = true;
            let Some(name) = r.name() else { continue };
            let stamp = r.appstream_timestamp(None).and_then(|t| t.path());
            let fresh = stamp.and_then(|t| t.metadata().ok()?.modified().ok()?.elapsed().ok()).is_some_and(|t| t.as_secs() < age);
            let there = r.appstream_dir(None).and_then(|d| d.path()).is_some_and(|d| d.join("appstream.xml").exists());
            if fresh && there {
                continue;
            }
            match i.update_appstream_sync(&name, None, NO) {
                Ok(()) => new = true,
                Err(e) => wrong = Some(e.message().to_string()),
            }
        }
    }
    (new, wrong.or((!any).then(|| "There is no source of apps on this computer".into())))
}

pub fn updates() -> Vec<Update> {
    let mut found = Vec::new();
    for i in installations() {
        for r in i.list_installed_refs_for_update(NO).unwrap_or_default() {
            let (Some(reference), Some(id)) = (r.format_ref(), r.name()) else { continue };
            // translations and debug files go along with what they belong to
            let app = r.kind() == RefKind::App;
            if !app && [".Locale", ".Debug", ".Sources"].iter().any(|s| id.ends_with(s)) {
                continue;
            }
            let download = r.origin().and_then(|o| i.fetch_remote_size_sync(&o, &r, NO).ok()).map_or(0, |s| s.0);
            found.push(Update { name: r.appdata_name().unwrap_or(id.clone()).into(), id: id.into(), reference: reference.into(), user: i.is_user(), download, app });
        }
    }
    found.sort_by_key(|u| (!u.app, u.name.to_lowercase()));
    found
}

/// Bytes to download, bytes on the disk, and flatpak's metadata.
pub fn about(user: bool, remote: &str, reference: &str) -> Option<(u64, u64, String)> {
    let i = installation(user).ok()?;
    let mut p = reference.split('/');
    let kind = if p.next()? == "app" { RefKind::App } else { RefKind::Runtime };
    let (name, arch, branch) = (p.next()?, p.next()?, p.next()?);
    let r = i.fetch_remote_ref_sync(remote, kind, name, Some(arch), Some(branch), NO).ok()?;
    let meta = r.metadata().map(|m| String::from_utf8_lossy(&m).into_owned()).unwrap_or_default();
    Some((r.download_size(), r.installed_size(), meta))
}

/// The metadata of an app that is here.
pub fn metadata(a: &Installed) -> String {
    a.place.parent().and_then(|p| std::fs::read_to_string(p.join("metadata")).ok()).unwrap_or_default()
}

/// Does jobs one after the other, on a thread of its own.
pub fn worker(events: async_channel::Sender<Event>) -> mpsc::Sender<Job> {
    let (send, jobs) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        for job in jobs {
            let e = match run(&job, &events) {
                // stopped too late is done
                Ok(()) => Event::Done(job.key),
                Err(_) if job.cancel.is_cancelled() => Event::Cancelled(job.key),
                Err(e) => Event::Failed(job.key, e),
            };
            if events.send_blocking(e).is_err() {
                break;
            }
        }
    });
    send
}

fn run(job: &Job, events: &async_channel::Sender<Event>) -> Result<(), String> {
    if job.cancel.is_cancelled() {
        return Err("Stopped".into());
    }
    let user = prefs::now().for_user;
    let to = || sorted(user).into_iter().next().ok_or("flatpak does not work here".to_string());
    let one = |i: Installation, add: &dyn Fn(&Transaction) -> Result<(), glib::Error>| transaction(&i, job, events, add);
    match &job.work {
        Work::Install { user, remote, reference } => one(installation(*user)?, &|t| t.add_install(remote, reference, &[])),
        Work::Remove { user, reference } => one(installation(*user)?, &|t| {
            t.set_include_unused_uninstall_ops(true);
            t.add_uninstall(reference)
        }),
        Work::Ref(data) => one(to()?, &|t| t.add_install_flatpakref(&glib::Bytes::from(data))),
        Work::Bundle(path) => one(to()?, &|t| t.add_install_bundle(&gio::File::for_path(path), None)),
        Work::Update(refs) => {
            for u in [false, true] {
                let mine: Vec<&String> = refs.iter().filter(|r| r.0 == u).map(|r| &r.1).collect();
                if !mine.is_empty() {
                    one(installation(u)?, &|t| mine.iter().try_for_each(|r| t.add_update(r, &[], None)))?;
                }
            }
            Ok(())
        }
        Work::Clean => {
            for i in installations() {
                let unused = i.list_unused_refs(None, NO).unwrap_or_default();
                if !unused.is_empty() {
                    one(i, &|t| unused.iter().filter_map(|r| r.format_ref()).try_for_each(|r| t.add_uninstall(&r)))?;
                }
            }
            Ok(())
        }
    }
}

fn transaction(i: &Installation, job: &Job, events: &async_channel::Sender<Event>, add: &dyn Fn(&Transaction) -> Result<(), glib::Error>) -> Result<(), String> {
    let text = |e: glib::Error| e.message().to_string();
    let t = Transaction::for_installation(i, Some(&job.cancel)).map_err(text)?;
    // runtimes the system has need not be here a second time
    t.add_default_dependency_sources();
    t.set_no_interaction(QUIET.load(Ordering::Relaxed));
    match add(&t) {
        // an add-on may have come back with its app
        Err(e) if e.matches(libflatpak::Error::AlreadyInstalled) => return Ok(()),
        r => r.map_err(text)?,
    }

    // by weight: the download, and a little for the rest
    let weigh = |o: &libflatpak::TransactionOperation| o.download_size() as f64 + 200_000.0;
    let total = Rc::new(Cell::new(0.0));
    let done = Rc::new(Cell::new(0.0));
    let now: Rc<RefCell<Option<(String, f64)>>> = Rc::default();
    let sum = total.clone();
    t.connect_ready(move |t| {
        sum.set(t.operations().iter().map(weigh).sum());
        true
    });
    // the source a .flatpakref names
    t.connect_add_new_remote(|_, _, _, _, _| true);
    let (all, before, cur, key, send) = (total.clone(), done.clone(), now.clone(), job.key.clone(), events.clone());
    t.connect_new_operation(move |_, op, progress| {
        let app = op.get_ref().filter(|r| r.starts_with("app/")).and_then(|r| r.split('/').nth(1).map(String::from));
        let weight = weigh(op);
        cur.replace(Some((app.clone().unwrap_or_default(), weight)));
        progress.set_update_frequency(200);
        let (all, before, key, send) = (all.clone(), before.clone(), key.clone(), send.clone());
        let tell = move |p: f64| {
            let _ = send.try_send(Event::Progress(key.clone(), ((before.get() + weight * p) / f64::max(all.get(), 1.0)).clamp(0.0, 1.0)));
            // one of many updates has its own ring
            if let Some(a) = app.as_ref().filter(|a| **a != key) {
                let _ = send.try_send(Event::Progress(a.clone(), p));
            }
        };
        tell(0.0);
        progress.connect_changed(move |p| tell(p.progress() as f64 / 100.0));
    });
    let (before, cur, key, send) = (done.clone(), now.clone(), job.key.clone(), events.clone());
    // not connect_operation_done: it panics when an uninstall gives no commit
    t.connect_local("operation-done", false, move |args| {
        let op = args.get(1).and_then(|v| v.get::<libflatpak::TransactionOperation>().ok());
        if let (Some((app, weight)), Some(op)) = (cur.take(), op) {
            before.set(before.get() + weight);
            if !app.is_empty() && app != key && op.operation_type() == TransactionOperationType::Update {
                let _ = send.try_send(Event::Done(app));
            }
        }
        None
    });
    let failed: Rc<RefCell<Option<String>>> = Rc::default();
    let f = failed.clone();
    let many = matches!(job.work, Work::Update(_));
    t.connect_operation_error(move |_, op, e, details| {
        // the binding's name for FLATPAK_TRANSACTION_ERROR_DETAILS_NON_FATAL
        if details.contains(libflatpak::TransactionErrorDetails::FATAL) {
            return true;
        }
        let what = op.get_ref().and_then(|r| r.split('/').nth(1).map(String::from)).unwrap_or_default();
        f.borrow_mut().get_or_insert(format!("{what}: {}", e.message()));
        // the other updates go on
        many
    });
    let r = t.run(Some(&job.cancel));
    match (r, failed.take()) {
        // everything was there already
        (Err(e), None) if e.matches(libflatpak::Error::AlreadyInstalled) => Ok(()),
        (Err(e), None) => Err(e.message().to_string()),
        (_, Some(e)) => Err(e),
        (Ok(()), None) => Ok(()),
    }
}

/// Starts an app the way the desktop does.
pub fn open(a: &Installed, context: Option<&impl IsA<gio::AppLaunchContext>>) -> Result<(), String> {
    let desktop = a.place.join("../export/share/applications").join(format!("{}.desktop", a.id));
    if let Some(info) = gio::DesktopAppInfo::from_filename(&desktop) {
        return info.launch(&[], context).map_err(|e| e.message().to_string());
    }
    let mut p = a.reference.split('/').skip(2);
    installation(a.user)?.launch(&a.id, p.next(), p.next(), None, NO).map_err(|e| e.message().to_string())
}

/// An app without a window, in a terminal. False when there is none.
pub fn open_terminal(id: &str) -> bool {
    [&["xdg-terminal-exec"][..], &["splash-terminal", "--"], &["gnome-terminal", "--"], &["x-terminal-emulator", "-e"]].iter().any(|t| {
        std::process::Command::new(t[0]).args(&t[1..]).args(["flatpak", "run", id]).spawn().map(|mut p| std::thread::spawn(move || p.wait())).is_ok()
    })
}

/// SplashOS makes commands of apps (BuildScripts, flatpak).
pub fn commands() -> bool {
    std::path::Path::new("/usr/share/flatpak/triggers/commands.trigger").exists()
}

/// What an app kept, to the trash.
pub fn forget(id: &str) {
    if id.contains('/') || !id.contains('.') {
        return;
    }
    let dir = glib::home_dir().join(".var/app").join(id);
    if dir.is_dir() {
        if let Err(e) = gio::File::for_path(&dir).trash(NO) {
            glib::g_warning!("splash-store", "{}: {e}", dir.display());
        }
    }
}
