//! What every page looks at: the catalogue, what is here, what is being done.

use crate::catalog::{self, App, Catalog, Kind};
use crate::flatpak::{self, Event, Installed, Job, Local, Update, Work, CLEAN, UPDATES};
use crate::front::{self, Front};
use crate::place::{self, Away};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{mpsc, Arc};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Get,
    /// 0 to 1; before that it waits
    Busy(Option<f64>),
    Update,
    Open,
    /// its icon and data are here, it is not
    Offloaded,
}

/// What changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// the catalogue or the front page: build again
    Catalog,
    /// what is here, or newer
    Local,
    /// how far one thing is
    Progress,
}

type Watcher = (glib::WeakRef<gtk::Widget>, Box<dyn Fn(News, &str)>);

pub struct Shop {
    pub catalog: RefCell<Rc<Catalog>>,
    pub front: RefCell<Rc<Front>>,
    pub local: RefCell<Local>,
    pub updates: RefCell<Vec<Update>>,
    pub langs: Vec<String>,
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
    rank: RefCell<HashMap<String, usize>>,
    watchers: RefCell<Vec<Watcher>>,
    jobs: mpsc::Sender<Job>,
    pub loading: Cell<bool>,
    pub checking: Cell<bool>,
    /// why there is no catalogue
    pub wrong: RefCell<Option<String>>,
    /// says something in a toast
    pub say: RefCell<Box<dyn Fn(&str)>>,
    /// says what went wrong with an app
    pub fail: RefCell<Box<dyn Fn(&str, &str)>>,
}

impl Shop {
    pub fn new() -> Rc<Shop> {
        let (send, events) = async_channel::unbounded();
        let s = Rc::new(Shop {
            catalog: Default::default(),
            front: RefCell::new(Rc::new(front::old().unwrap_or_default())),
            local: Default::default(),
            updates: Default::default(),
            langs: catalog::languages(),
            busy: Default::default(),
            cancels: Default::default(),
            forget: Default::default(),
            leaving: Default::default(),
            coming: Default::default(),
            after: Cell::new(0),
            started: Cell::new(false),
            known: Cell::new(false),
            rank: Default::default(),
            watchers: Default::default(),
            jobs: flatpak::worker(send),
            loading: Cell::new(true),
            checking: Cell::new(false),
            wrong: Default::default(),
            say: RefCell::new(Box::new(|_| ())),
            fail: RefCell::new(Box::new(|_, _| ())),
        });
        s.rank();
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

    /// Calls `f` for as long as the widget lives.
    pub fn watch(&self, w: &impl IsA<gtk::Widget>, f: impl Fn(News, &str) + 'static) {
        self.watchers.borrow_mut().push((w.as_ref().downgrade(), Box::new(f)));
    }

    fn tell(&self, news: News, id: &str) {
        // a watcher may make widgets that watch
        let all = self.watchers.take();
        for (w, f) in &all {
            if w.upgrade().is_some() {
                f(news, id);
            }
        }
        let mut now = self.watchers.borrow_mut();
        let new = std::mem::take(&mut *now);
        now.extend(all.into_iter().filter(|(w, _)| w.upgrade().is_some()));
        now.extend(new);
    }

    /// First what is on the disk, then what the network has.
    pub fn start(self: &Rc<Self>) {
        if self.started.replace(true) {
            return;
        }
        let me = self.clone();
        glib::spawn_future_local(async move {
            me.read().await;
            let front = gio::spawn_blocking(front::load);
            me.renew(6 * 3600).await;
            me.loading.set(false);
            me.tell(News::Catalog, "");
            match front.await {
                Ok(Ok(f)) => {
                    me.front.replace(Rc::new(f));
                    me.rank();
                    me.tell(News::Catalog, "");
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
            self.catalog.replace(Rc::new(c));
            self.rank();
            self.tell(News::Catalog, "");
        }
    }

    fn rank(&self) {
        let f = self.front.borrow().clone();
        self.rank.replace(f.popular.iter().enumerate().map(|(i, a)| (a.clone(), i)).collect());
    }

    /// The smaller the more popular: the chart, then how many rated it.
    pub fn popularity(&self, id: &str) -> usize {
        let rated = || self.front.borrow().ratings.get(id).map_or(0, |r| r.1 as usize);
        self.rank.borrow().get(id).copied().unwrap_or_else(|| 1_000_000 - rated().min(900_000))
    }

    pub fn app(&self, id: &str) -> Option<Arc<App>> {
        self.catalog.borrow().get(id).cloned()
    }

    pub fn apps(&self, ids: &[String]) -> Vec<Arc<App>> {
        let c = self.catalog.borrow();
        ids.iter().filter_map(|i| c.get(i).cloned()).collect()
    }

    /// Ours, those only here first.
    pub fn ours(&self) -> Vec<Arc<App>> {
        let mut a: Vec<_> = self.catalog.borrow().apps.iter().filter(|a| a.kind != Kind::Upstream).cloned().collect();
        a.sort_by_key(|a| (a.kind != Kind::Own, a.name.to_lowercase()));
        a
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
                place::begin(id, &a.name, a.icon(128), &a.categories);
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
        let Some((here, away)) = self.back(id) else {
            return (self.fail.borrow())(&self.name(id), "The Store does not have this app, so it could not bring it back");
        };
        if let Err(e) = place::put_away(&here, &away, self.app(id).and_then(|a| a.icon(128))) {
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
