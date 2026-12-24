//! What every page looks at: the catalogue, what is here, what is being done.

use crate::catalog::{self, App, Catalog};
use crate::flatpak::{self, Event, Installed, Job, Local, Update, Work, CLEAN, UPDATES};
use crate::front;
use crate::place::{self, Away};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use splash_store_ui::shop::{About, Here, Later, Shelves};
pub use splash_store_ui::shop::{News, State};
use splash_store_ui::video::{Play, Video};
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc};

fn address() -> String {
    std::env::var("SPLASH_STORE_FRONT").unwrap_or_else(|_| front::FRONT.into())
}

fn kept() -> PathBuf {
    glib::user_cache_dir().join("splash-store/front.json")
}

pub struct Shop {
    /// what there is; also reached as if it were this
    pub shelves: Shelves,
    pub local: RefCell<Local>,
    pub updates: RefCell<Vec<Update>>,
    /// how far, by app
    busy: RefCell<HashMap<String, Option<f64>>>,
    cancels: RefCell<HashMap<String, gio::Cancellable>>,
    /// taken away together with what it kept
    forget: RefCell<HashSet<String>>,
    /// goes, but its icon stays
    leaving: RefCell<HashSet<String>>,
    /// comes, with its icon already in the launcher
    coming: RefCell<HashSet<String>>,
    /// what is still done after a job
    after: Cell<usize>,
    started: Cell<bool>,
    /// it is known what is here
    pub known: Cell<bool>,
    jobs: mpsc::Sender<Job>,
    pub checking: Cell<bool>,
    /// says something in a toast
    pub say: RefCell<Box<dyn Fn(&str)>>,
    /// says what went wrong with an app
    pub fail: RefCell<Box<dyn Fn(&str, &str)>>,
}

impl Shop {
    pub fn new() -> Rc<Shop> {
        let (send, events) = async_channel::unbounded();
        let s = Rc::new(Shop {
            shelves: Shelves::new(catalog::languages()),
            local: Default::default(),
            updates: Default::default(),
            busy: Default::default(),
            cancels: Default::default(),
            forget: Default::default(),
            leaving: Default::default(),
            coming: Default::default(),
            after: Cell::new(0),
            started: Cell::new(false),
            known: Cell::new(false),
            jobs: flatpak::worker(send),
            checking: Cell::new(false),
            say: RefCell::new(Box::new(|_| ())),
            fail: RefCell::new(Box::new(|_, _| ())),
        });
        // the front page of the last time, at once
        if let Some(f) = std::fs::read_to_string(kept()).ok().and_then(|t| front::parse(&t, &address())) {
            s.set_front(f);
        }
        let me = Rc::downgrade(&s);
        glib::spawn_future_local(async move {
            while let Ok(e) = events.recv().await {
                match me.upgrade() {
                    Some(s) => s.event(e),
                    None => break,
                }
            }
        });
        s
    }

    /// For the pages, which know nothing of flatpak.
    pub fn pages(self: &Rc<Self>) -> Rc<dyn splash_store_ui::shop::Shop> {
        Rc::new(Counter(self.clone()))
    }

    /// First what is on the disk, then what the network has.
    pub fn start(self: &Rc<Self>) {
        if self.started.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            me.read().await;
            let front = glib::spawn_future_local(async { front::load(&address()).await });
            me.renew(6 * 3600).await;
            me.loading.set(false);
            me.tell(News::Catalog, "");
            match front.await {
                Ok(Ok((f, text))) => {
                    let _ = std::fs::create_dir_all(kept().parent().unwrap());
                    let _ = std::fs::write(kept(), text);
                    me.set_front(f);
                }
                Ok(Err(e)) => glib::g_message!("splash-store", "no front page: {e}"),
                Err(_) => {}
            }
        });
    }

    /// Asks the network for newer catalogues and updates.
    pub fn check(self: &Rc<Self>) {
        if self.checking.get() {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move { me.renew(0).await });
    }

    async fn renew(self: &Rc<Self>, age: u64) {
        self.checking.set(true);
        self.tell(News::Local, "");
        let (new, wrong) = gio::spawn_blocking(move || flatpak::refresh(age)).await.unwrap_or_default();
        self.wrong.replace(wrong.clone());
        if new {
            self.read().await;
        }
        if let (Some(e), 0) = (wrong, age) {
            (self.say.borrow())(&format!("Could not look for updates: {e}"));
        }
        self.look().await;
        self.checking.set(false);
        self.tell(News::Local, "");
    }

    async fn look(&self) {
        if let Ok(u) = gio::spawn_blocking(flatpak::updates).await {
            self.updates.replace(u);
        }
    }

    async fn read(&self) {
        let langs = self.langs.clone();
        let r = gio::spawn_blocking(move || {
            let l = flatpak::local();
            let c = Catalog::read(&l.catalogs.iter().filter(|c| c.2.join("appstream.xml").exists()).cloned().collect::<Vec<_>>(), &langs);
            (l, c)
        });
        if let Ok((l, c)) = r.await {
            // installed again without the Store
            if !self.known.replace(true) && !self.at_work() {
                l.apps.iter().for_each(|a| place::forget(&a.id));
            }
            self.local.replace(l);
            self.set_catalog(c);
        }
    }

    pub fn installed(&self, id: &str) -> Option<Installed> {
        self.local.borrow().apps.iter().find(|a| a.id == id).cloned()
    }

    pub fn state(&self, id: &str) -> State {
        if let Some(p) = self.busy.borrow().get(id) {
            State::Busy(*p)
        } else if self.updates.borrow().iter().any(|u| u.app && u.id == id) {
            State::Update
        } else if self.installed(id).is_some() {
            State::Open
        } else if self.away(id).is_some() {
            State::Offloaded
        } else {
            State::Get
        }
    }

    /// Whether anything is being done.
    pub fn at_work(&self) -> bool {
        !self.cancels.borrow().is_empty() || self.after.get() > 0
    }

    fn queue(&self, key: &str, work: Work) {
        if self.cancels.borrow().contains_key(key) {
            return;
        }
        let cancel = gio::Cancellable::new();
        self.cancels.borrow_mut().insert(key.into(), cancel.clone());
        self.busy.borrow_mut().insert(key.into(), None);
        let _ = self.jobs.send(Job { key: key.into(), work, cancel });
        self.tell(News::Progress, key);
    }

    pub fn install(&self, id: &str) {
        if self.away(id).is_some() {
            return self.restore(id);
        }
        if let Some(a) = self.app(id).filter(|_| self.installed(id).is_none() && !self.busy.borrow().contains_key(id)) {
            // what has no window has no place among the icons
            if !a.terminal {
                place::begin(id, &a.name, a.icon_file(128), &a.categories);
                self.coming.borrow_mut().insert(id.into());
                place::tell(id, place::WAITS);
            }
            self.queue(id, Work::Install { user: a.source.user, remote: a.source.remote.clone(), reference: a.reference.clone() });
        }
    }

    pub fn away(&self, id: &str) -> Option<Away> {
        self.local.borrow().away.iter().find(|a| a.id == id).cloned()
    }

    /// Where an app can be had again; None when it could not come back.
    fn back(&self, id: &str) -> Option<(Installed, Away)> {
        let (here, app) = (self.installed(id)?, self.app(id).filter(|a| !a.terminal)?);
        let known = self.local.borrow().catalogs.iter().any(|c| c.0 == here.origin && c.1 == here.user);
        let (user, remote, reference) = if known { (here.user, here.origin.clone(), here.reference.clone()) } else { (app.source.user, app.source.remote.clone(), app.reference.clone()) };
        let addons = self.catalog.borrow().addons_of(id).into_iter().filter(|x| self.has_addon(&x.reference)).map(|x| (x.source.user, x.source.remote.clone(), x.reference.clone())).collect();
        let away = Away { id: id.into(), name: here.name.clone(), icon: None, user, remote, reference, size: here.size, addons };
        Some((here, away))
    }

    pub fn can_offload(&self, id: &str) -> bool {
        self.back(id).is_some()
    }

    /// Takes an app away, but not its icon and data.
    pub fn offload(&self, id: &str) {
        if self.busy.borrow().contains_key(id) {
            return;
        }
        if self.installed(id).is_none() {
            // asked twice
            if self.away(id).is_none() {
                (self.fail.borrow())(&self.name(id), "It is not installed");
            }
            return;
        }
        let Some((here, away)) = self.back(id) else {
            return (self.fail.borrow())(&self.name(id), "The Store does not have this app, so it could not bring it back");
        };
        if let Err(e) = place::put_away(&here, &away, self.app(id).and_then(|a| a.icon_file(128))) {
            place::forget(id);
            return (self.fail.borrow())(&here.name, &e);
        }
        self.leaving.borrow_mut().insert(id.into());
        self.queue(id, Work::Remove { user: here.user, reference: here.reference });
    }

    /// Brings an offloaded app back. Also before it is known what is here.
    pub fn restore(&self, id: &str) {
        if self.busy.borrow().contains_key(id) {
            return;
        }
        let Some(a) = place::away().into_iter().find(|a| a.id == id) else { return };
        self.coming.borrow_mut().insert(id.into());
        place::tell(id, place::WAITS);
        self.queue(id, Work::Install { user: a.user, remote: a.remote, reference: a.reference });
    }

    /// An add-on, under its own reference.
    pub fn addon(&self, a: &catalog::Addon, on: bool) {
        let (user, reference) = (a.source.user, a.reference.clone());
        self.queue(&a.reference, if on { Work::Install { user, remote: a.source.remote.clone(), reference } } else { Work::Remove { user, reference } });
    }

    pub fn has_addon(&self, reference: &str) -> bool {
        self.local.borrow().others.iter().any(|r| r == reference)
    }

    pub fn remove(self: &Rc<Self>, id: &str, forget: bool) {
        if let Some(a) = self.installed(id) {
            if forget {
                self.forget.borrow_mut().insert(id.into());
            }
            self.queue(id, Work::Remove { user: a.user, reference: a.reference });
        } else if self.away(id).is_some() && !self.busy.borrow().contains_key(id) {
            place::forget(id);
            if forget {
                let id = id.to_string();
                self.after.set(self.after.get() + 1);
                let me = self.clone();
                glib::spawn_future_local(async move {
                    let _ = gio::spawn_blocking(move || flatpak::forget(&id)).await;
                    me.after.set(me.after.get() - 1);
                });
            }
            self.local.borrow_mut().away.retain(|a| a.id != id);
            self.tell(News::Local, id);
        }
    }

    pub fn update(&self, id: &str) {
        let refs: Vec<_> = self.updates.borrow().iter().filter(|u| u.id == id).map(|u| (u.user, u.reference.clone())).collect();
        if !refs.is_empty() {
            self.queue(id, Work::Update(refs));
        }
    }

    pub fn update_all(&self) {
        let refs: Vec<_> = self.updates.borrow().iter().filter(|u| !self.busy.borrow().contains_key(&u.id)).map(|u| (u.user, u.reference.clone())).collect();
        if !refs.is_empty() {
            self.queue(UPDATES, Work::Update(refs));
        }
    }

    pub fn clean(&self) {
        self.queue(CLEAN, Work::Clean);
    }

    /// From a file or a link.
    pub fn bring(&self, key: &str, work: Work) {
        self.queue(key, work);
    }

    pub fn cancel(&self, id: &str) {
        let c = self.cancels.borrow();
        // an app that is updated with all the others
        if let Some(c) = c.get(id).or_else(|| c.get(UPDATES)) {
            c.cancel();
        }
    }

    pub fn open(&self, id: &str) {
        if let Some(a) = self.installed(id) {
            if let Some(app) = self.app(id).filter(|a| a.terminal) {
                if !flatpak::open_terminal(id) {
                    (self.fail.borrow())(&a.name, &format!("Type “{}” in a terminal", app.commands[0]));
                }
                return;
            }
            let context = gtk::gdk::Display::default().map(|d| d.app_launch_context());
            if let Err(e) = flatpak::open(&a, context.as_ref()) {
                (self.fail.borrow())(&a.name, &e);
            }
        }
    }

    /// What the button of an app does.
    pub fn press(&self, id: &str) {
        match self.state(id) {
            State::Get => self.install(id),
            State::Offloaded => self.restore(id),
            State::Busy(_) => self.cancel(id),
            State::Update => self.update(id),
            State::Open => self.open(id),
        }
    }

    pub fn name(&self, key: &str) -> String {
        match key {
            UPDATES => "Updates".into(),
            CLEAN => "Cleaning up".into(),
            _ => self.app(key).map(|a| a.name.clone()).or_else(|| self.installed(key).map(|a| a.name)).or_else(|| place::away().into_iter().find(|a| a.id == key).map(|a| a.name)).or_else(|| self.catalog.borrow().addons.iter().find(|a| a.reference == key).map(|a| a.name.clone())).unwrap_or(key.into()),
        }
    }

    fn event(self: &Rc<Self>, e: Event) {
        let done = matches!(e, Event::Done(_));
        let key = match e {
            Event::Progress(id, p) => {
                if self.coming.borrow().contains(&id) {
                    place::tell(&id, p);
                }
                self.busy.borrow_mut().insert(id.clone(), Some(p));
                return self.tell(News::Progress, &id);
            }
            Event::Done(k) => {
                self.updates.borrow_mut().retain(|u| u.id != k);
                k
            }
            Event::Failed(k, why) => {
                self.forget.borrow_mut().remove(&k);
                (self.fail.borrow())(&self.name(&k), &why);
                k
            }
            Event::Cancelled(k) => {
                self.forget.borrow_mut().remove(&k);
                k
            }
        };
        let whole = self.cancels.borrow_mut().remove(&key).is_some();
        if self.leaving.borrow_mut().remove(&key) && !done {
            place::forget(&key);
        }
        if self.coming.borrow_mut().remove(&key) {
            if done {
                let addons = place::away().into_iter().find(|a| a.id == key).map(|a| a.addons).unwrap_or_default();
                place::forget(&key);
                for (user, remote, reference) in addons {
                    self.queue(&reference.clone(), Work::Install { user, remote, reference });
                }
            }
            place::end(&key);
            place::tell(&key, place::OVER);
        }
        if key == UPDATES {
            // apps that were under way when it stopped
            let others: Vec<String> = self.cancels.borrow().keys().cloned().collect();
            self.busy.borrow_mut().retain(|k, _| others.contains(k));
        }
        let me = self.clone();
        me.after.set(me.after.get() + 1);
        glib::spawn_future_local(async move {
            if let Ok(l) = gio::spawn_blocking(flatpak::local).await {
                me.local.replace(l);
            }
            if me.forget.borrow_mut().remove(&key) && me.installed(&key).is_none() {
                let id = key.clone();
                let _ = gio::spawn_blocking(move || flatpak::forget(&id)).await;
            }
            // from here on it says what is there now
            if !me.cancels.borrow().contains_key(&key) {
                me.busy.borrow_mut().remove(&key);
            }
            if whole {
                me.look().await;
            }
            me.tell(News::Local, &key);
            me.after.set(me.after.get() - 1);
        });
    }
}

impl Deref for Shop {
    type Target = Shelves;
    fn deref(&self) -> &Shelves {
        &self.shelves
    }
}

/// What the pages see of it.
pub struct Counter(pub Rc<Shop>);

impl splash_store_ui::shop::Shop for Counter {
    fn shelves(&self) -> &Shelves {
        &self.0.shelves
    }

    fn state(&self, id: &str) -> State {
        self.0.state(id)
    }

    fn press(&self, id: &str) {
        self.0.press(id);
    }

    fn open(&self, id: &str) {
        self.0.open(id);
    }

    fn again(&self) {
        self.0.check();
    }

    fn here(&self, id: &str) -> Option<Here> {
        self.0.installed(id).map(|a| Here { name: a.name, size: a.size })
    }

    fn remove(&self, id: &str, over: &gtk::Widget) {
        crate::detail::remove(&self.0, id, over);
    }

    fn has_addon(&self, reference: &str) -> bool {
        self.0.has_addon(reference)
    }

    fn addon(&self, a: &catalog::Addon, on: bool) {
        self.0.addon(a, on);
    }

    fn about(&self, a: &Arc<App>) -> Later<Option<About>> {
        let (user, remote, reference, here) = (a.source.user, a.source.remote.clone(), a.reference.clone(), self.0.installed(&a.id));
        let find = move || flatpak::about(user, &remote, &reference).or_else(|| here.map(|h| (0, h.size, flatpak::metadata(&h))));
        Box::pin(async move { gio::spawn_blocking(find).await.ok().flatten().map(|(download, disk, metadata)| About { download, disk, metadata }) })
    }

    fn play(&self, v: &Video) -> Option<(gtk::Widget, Rc<dyn Play>)> {
        let (w, p) = crate::video::Player::new(v);
        Some((w, Rc::new(crate::video::Handle(p))))
    }

    fn command(&self, a: &App) -> (String, String) {
        if flatpak::commands() {
            ("For the terminal: type".into(), a.commands.join("  "))
        } else {
            ("For the terminal".into(), format!("flatpak run {}", a.id))
        }
    }

    fn reviews(&self) -> Option<String> {
        Some(std::env::var("SPLASH_STORE_REVIEWS").unwrap_or_else(|_| front::REVIEWS.into()))
    }
}
