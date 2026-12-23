//! The window: a sidebar with the places, and the pages beside it.

use crate::catalog::App;
use crate::discover::{self, Hands};
use crate::flatpak::Work;
use crate::front::Story;
use crate::grid::{self, Category, Grid, CATEGORIES};
use crate::shop::{News, Shop, State};
use crate::ui::{self, Settings};
use crate::{detail, images, mine, place, APP_ID};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Discover,
    Search,
    Category(usize),
    Installed,
    Updates,
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub shop: Rc<Shop>,
    pub split: adw::NavigationSplitView,
    pub sidebar: gtk::ListBox,
    /// the place, and what was opened over it
    pub nav: adw::NavigationView,
    /// what the place shows
    pub root: adw::Bin,
    pub entry: gtk::SearchEntry,
    pub found: Rc<Grid>,
    pub place: Cell<Place>,
    places: Vec<Place>,
    title: adw::NavigationPage,
    badge: gtk::Label,
    pub toasts: adw::ToastOverlay,
    settings: RefCell<Settings>,
    hands: RefCell<Option<Rc<Hands>>>,
    search: gtk::Stack,
    /// works on without being seen
    lingers: Cell<bool>,
    /// for what is here to be known
    waits: Cell<bool>,
}

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

pub fn startup(app: &adw::Application) {
    ui::style(include_str!("style.css"));
    ui::about(app, APP_ID, "Store");
    // from the notification of the background updates
    let a = app.clone();
    ui::action(app, app, "app", "updates", &[], move || {
        if let Some(w) = activate(&a) {
            w.go(Place::Updates);
        }
    });
    let show = gio::SimpleAction::new("show-app", Some(glib::VariantTy::STRING));
    let a = app.clone();
    show.connect_activate(move |_, id| {
        if let (Some(w), Some(id)) = (activate(&a), id.and_then(|v| v.get::<String>())) {
            w.open_app(&id);
        }
    });
    app.add_action(&show);
    place::tidy();
    for (what, _) in WISHES {
        let action = gio::SimpleAction::new(what, Some(glib::VariantTy::STRING));
        let a = app.clone();
        action.connect_activate(move |_, id| {
            if let Some(id) = id.and_then(|v| v.str()) {
                wish(&a, what, id);
            }
        });
        app.add_action(&action);
    }
}

pub fn activate(app: &adw::Application) -> Option<Rc<Window>> {
    let w = hidden(app);
    w.window.present();
    w.shop.start();
    Some(w)
}

/// The window, not on the screen yet when it is new.
fn hidden(app: &adw::Application) -> Rc<Window> {
    if let Some(w) = WINDOW.with_borrow(|w| w.clone()) {
        return w;
    }
    let w = Window::new(app);
    gio::spawn_blocking(images::tidy);
    WINDOW.set(Some(w.clone()));
    // what is being installed is finished without a window
    let a = app.clone();
    w.window.connect_close_request(move |win| {
        let Some(w) = WINDOW.with_borrow(|w| w.clone()) else { return glib::Propagation::Proceed };
        w.remember();
        if w.shop.at_work() {
            win.set_visible(false);
            linger(&a, &w);
            return glib::Propagation::Stop;
        }
        WINDOW.set(None);
        glib::Propagation::Proceed
    });
    w
}

/// Without a window it goes on until the work is done.
fn linger(app: &adw::Application, w: &Rc<Window>) {
    if w.window.is_visible() || w.lingers.replace(true) {
        return;
    }
    let hold = RefCell::new(Some(app.hold()));
    let w = Rc::downgrade(w);
    glib::timeout_add_seconds_local(1, move || {
        if let Some(w) = w.upgrade() {
            if !w.window.is_visible() && (w.shop.at_work() || w.waits.get()) {
                return glib::ControlFlow::Continue;
            }
            w.lingers.set(false);
            if !w.window.is_visible() {
                w.window.destroy();
                WINDOW.set(None);
            }
        }
        hold.take();
        glib::ControlFlow::Break
    });
}

/// What the shell asks for: `splash-store --restore ID` and so on.
pub const WISHES: [(&str, &str); 4] = [
    ("restore", "Download an offloaded app again"),
    ("offload", "Take an app away, but not its icon and data"),
    ("stop", "Stop installing an app"),
    ("uninstall", "Ask whether an app has to go"),
];

fn wish(app: &adw::Application, what: &str, id: &str) {
    match what {
        "restore" => {
            let w = hidden(app);
            // pressed again: how far it is, and the button to stop it
            if w.busy(id) {
                activate(app).inspect(|w| w.open_app(id));
                return;
            }
            w.shop.restore(id);
            linger(app, &w);
        }
        "stop" => {
            if let Some(w) = WINDOW.with_borrow(|w| w.clone()) {
                w.shop.cancel(id);
            }
        }
        "offload" => {
            let w = hidden(app);
            w.waits.set(true);
            let id = id.to_string();
            w.when_known(move |w| {
                w.waits.set(false);
                w.shop.offload(&id);
            });
            linger(app, &w);
        }
        _ => {
            let Some(w) = activate(app) else { return };
            let id = id.to_string();
            w.when_known(move |w| {
                w.open_app(&id);
                detail::remove(&w.shop, &id, &w.window);
            });
        }
    }
}

/// appstream:ID links, .flatpakref and .flatpak files.
pub fn open(app: &adw::Application, files: &[gio::File]) {
    let Some(w) = activate(app) else { return };
    for f in files {
        let uri = f.uri().to_string();
        if let Some(id) = link(&uri) {
            w.open_app(&id);
        } else {
            w.offer(f);
        }
    }
}

/// The app an address is about.
pub fn link(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("appstream:")?.trim_start_matches('/');
    let id = rest.split(['?', '#', '/']).next()?.trim_end_matches(".desktop");
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))).then(|| id.to_string())
}

fn row(icon: &str, title: &str) -> (gtk::ListBoxRow, gtk::Box) {
    let b = gtk::Box::builder().spacing(12).build();
    b.append(&gtk::Image::from_icon_name(icon));
    b.append(&gtk::Label::builder().label(title).xalign(0.0).hexpand(true).build());
    (gtk::ListBoxRow::builder().child(&b).build(), b)
}

impl Window {
    pub fn new(app: &adw::Application) -> Rc<Window> {
        let shop = Shop::new();
        let settings = Settings::open("splash-store");

        let sidebar = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).css_classes(["navigation-sidebar"]).build();
        let badge = gtk::Label::builder().css_classes(["badge", "numeric"]).valign(gtk::Align::Center).visible(false).build();
        let mut places = Vec::new();
        let mut add = |place, icon: &str, title: &str| {
            let (r, b) = row(icon, title);
            if place == Place::Updates {
                b.append(&badge);
            }
            sidebar.append(&r);
            places.push(place);
        };
        add(Place::Discover, "starred-symbolic", "Discover");
        add(Place::Search, "system-search-symbolic", "Search");
        for (i, c) in CATEGORIES.iter().enumerate() {
            add(Place::Category(i), c.icon, c.title);
        }
        add(Place::Installed, "computer-symbolic", "Installed");
        add(Place::Updates, "software-update-available-symbolic", "Updates");
        let heads = [(2, "Categories"), (2 + CATEGORIES.len() as i32, "This Computer")];
        sidebar.set_header_func(move |r, _| {
            let h = heads.iter().find(|h| h.0 == r.index()).map(|h| gtk::Label::builder().label(h.1).xalign(0.0).css_classes(["section", "heading", "dim-label"]).build());
            r.set_header(h.as_ref());
        });

        let menu = gio::Menu::new();
        menu.append(Some("_Look for Updates"), Some("win.check"));
        menu.append(Some("_Settings"), Some("win.settings"));
        menu.append(Some("_About Store"), Some("app.about"));
        let side = adw::ToolbarView::new();
        let bar = adw::HeaderBar::new();
        bar.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text("Main Menu").menu_model(&menu).primary(true).build());
        side.add_top_bar(&bar);
        side.set_content(Some(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&sidebar).build()));

        let entry = gtk::SearchEntry::builder().placeholder_text("Apps, games, and what you want to do").search_delay(150).hexpand(true).build();
        let root = adw::Bin::new();
        let title = adw::NavigationPage::builder().title("Discover").child(&view(&root)).build();
        let nav = adw::NavigationView::new();
        nav.add(&title);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let split = adw::NavigationSplitView::builder()
            .min_sidebar_width(200.0)
            .max_sidebar_width(240.0)
            .show_content(true)
            .sidebar(&adw::NavigationPage::builder().title("Store").tag("sidebar").child(&side).build())
            .content(&adw::NavigationPage::builder().title("Apps").tag("content").child(&toasts).build())
            .build();
        let window = adw::ApplicationWindow::builder().application(app).title("Store").content(&split).default_width(settings.int("width", 1180)).default_height(settings.int("height", 800)).width_request(360).height_request(300).build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 700sp").unwrap());
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        for (signal, on) in [("apply", true), ("unapply", false)] {
            let win = window.downgrade();
            narrow.connect_local(signal, false, move |_| {
                if let Some(w) = win.upgrade() {
                    if on { w.add_css_class("narrow") } else { w.remove_css_class("narrow") }
                }
                None
            });
        }
        window.add_breakpoint(narrow);

        let to: Rc<RefCell<std::rc::Weak<Window>>> = Rc::default();
        let t = to.clone();
        let go: Rc<dyn Fn(&str)> = Rc::new(move |id: &str| {
            if let Some(w) = t.borrow().upgrade() {
                w.open_app(id);
            }
        });
        let found = Grid::new(&shop, go.clone());
        let search = gtk::Stack::new();
        let w = Rc::new(Window { window, shop, split, sidebar, nav, root, entry, found, place: Cell::new(Place::Discover), places, title, badge, toasts, settings: RefCell::new(settings), hands: RefCell::default(), search, lingers: Cell::new(false), waits: Cell::new(false) });
        to.replace(Rc::downgrade(&w));
        let (a, b, c) = (Rc::downgrade(&w), Rc::downgrade(&w), Rc::downgrade(&w));
        w.hands.replace(Some(Rc::new(Hands {
            open: go,
            story: Rc::new(move |s| {
                if let Some(w) = a.upgrade() {
                    w.open_story(s);
                }
            }),
            list: Rc::new(move |t, apps| {
                if let Some(w) = b.upgrade() {
                    w.open_list(t, apps);
                }
            }),
            kind: Rc::new(move |i| {
                if let Some(w) = c.upgrade() {
                    w.go(Place::Category(i));
                }
            }),
        })));
        w.make_search();
        w.connect(app);
        w.show();
        w
    }

    fn hands(&self) -> Rc<Hands> {
        self.hands.borrow().clone().expect("made with the window")
    }

    fn connect(self: &Rc<Self>, app: &adw::Application) {
        let me = Rc::downgrade(self);
        self.sidebar.connect_row_activated(move |_, r| {
            if let Some(w) = me.upgrade() {
                w.go(w.places[r.index() as usize]);
            }
        });
        let action = |name: &str, keys: &[&str], f: fn(&Rc<Window>)| {
            let me = Rc::downgrade(self);
            ui::action(app, &self.window, "win", name, keys, move || {
                if let Some(w) = me.upgrade() {
                    f(&w);
                }
            });
        };
        action("find", &["<Control>f"], |w| w.go(Place::Search));
        action("check", &["<Control>r", "F5"], |w| {
            w.go(Place::Updates);
            w.shop.check();
        });
        action("settings", &["<Control>comma"], |w| w.settings());
        action("close", &["<Control>w"], |w| w.window.close());
        action("quit", &["<Control>q"], |w| w.window.close());

        // typing anywhere searches
        let keys = gtk::EventControllerKey::new();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(w) = me.upgrade() else { return glib::Propagation::Proceed };
            let in_text = gtk::prelude::GtkWindowExt::focus(&w.window).is_some_and(|f| f.is::<gtk::Text>() || f.is::<gtk::Label>() || f.ancestor(gtk::Popover::static_type()).is_some());
            let c = key.to_unicode().filter(|c| c.is_alphanumeric());
            match c {
                Some(c) if !in_text && w.window.visible_dialog().is_none() && !mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK) => {
                    w.go(Place::Search);
                    w.entry.set_text(&c.to_string());
                    w.entry.set_position(-1);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.window.add_controller(keys);

        let me = Rc::downgrade(self);
        self.shop.watch(&self.window, move |n, _| {
            let Some(w) = me.upgrade() else { return };
            let n_updates = w.shop.updates.borrow().iter().filter(|u| u.app).count();
            w.badge.set_label(&n_updates.to_string());
            w.badge.set_visible(n_updates > 0);
            if n == News::Catalog {
                match w.place.get() {
                    Place::Search => w.search(),
                    // it fills itself
                    Place::Installed | Place::Updates => {}
                    _ => w.show(),
                }
            }
        });
        let t = self.toasts.downgrade();
        let _ = self.shop.say.replace(Box::new(move |what| {
            if let Some(t) = t.upgrade() {
                t.add_toast(adw::Toast::builder().title(what).use_markup(false).build());
            }
        }));
        let me = Rc::downgrade(self);
        let _ = self.shop.fail.replace(Box::new(move |name, why| {
            glib::g_message!("splash-store", "{name}: {why}");
            let Some(w) = me.upgrade() else { return };
            if !w.window.is_visible() {
                let n = gio::Notification::new(&format!("{name}: that did not work"));
                n.set_body(Some(why));
                n.set_icon(&gio::ThemedIcon::new(APP_ID));
                if let Some(app) = w.window.application() {
                    app.send_notification(Some("failed"), &n);
                }
                return;
            }
            let toast = adw::Toast::builder().title(format!("{name}: that did not work")).use_markup(false).button_label("_Details").timeout(0).build();
            let (win, name, why) = (w.window.downgrade(), name.to_string(), why.to_string());
            toast.connect_button_clicked(move |_| {
                if let Some(win) = win.upgrade() {
                    let d = adw::AlertDialog::new(Some(&name), Some(&why));
                    d.add_response("close", "_Close");
                    d.set_close_response("close");
                    d.present(Some(&win));
                }
            });
            w.toasts.add_toast(toast);
        }));
        // colours of the apps for light and dark differ
        let me = Rc::downgrade(self);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(w) = me.upgrade().filter(|w| w.place.get() == Place::Discover) {
                w.show();
            }
        });
    }

    /// To one of the places in the sidebar.
    pub fn go(self: &Rc<Self>, place: Place) {
        let again = self.place.replace(place) == place;
        self.nav.pop_to_page(&self.title);
        if let Some(i) = self.places.iter().position(|p| *p == place) {
            self.sidebar.select_row(self.sidebar.row_at_index(i as i32).as_ref());
        }
        self.split.set_show_content(true);
        if !again {
            self.show();
        }
        if place == Place::Search {
            self.entry.grab_focus();
        }
    }

    fn show(self: &Rc<Self>) {
        let place = self.place.get();
        self.title.set_title(match place {
            Place::Discover => "Discover",
            Place::Search => "Search",
            Place::Category(i) => CATEGORIES[i].title,
            Place::Installed => "Installed",
            Place::Updates => "Updates",
        });
        let empty = self.shop.catalog.borrow().apps.is_empty();
        let hands = self.hands();
        let page: gtk::Widget = match place {
            Place::Installed => mine::installed(&self.shop, hands.open.clone()),
            Place::Updates => mine::updates(&self.shop, hands.open.clone()),
            Place::Search => {
                self.search();
                self.search.clone().upcast()
            }
            _ if empty => discover::waiting(&self.shop),
            Place::Discover => discover::page(&self.shop, &hands),
            Place::Category(i) => self.category(&CATEGORIES[i]),
        };
        // the same page again, after news: stay where the reader was
        let at = self.root.child().and_then(|c| c.downcast::<gtk::ScrolledWindow>().ok()).map(|s| s.vadjustment().value()).filter(|v| *v > 0.0);
        self.root.set_child(Some(&page));
        if let (Some(at), Ok(s)) = (at.filter(|_| self.root.widget_name() == format!("{place:?}")), page.downcast::<gtk::ScrolledWindow>()) {
            glib::idle_add_local_once(move || s.vadjustment().set_value(at));
        }
        self.root.set_widget_name(&format!("{place:?}"));
    }

    fn category(&self, c: &'static Category) -> gtk::Widget {
        let apps = self.shop.catalog.borrow().apps.iter().filter(|a| a.is(c.is)).cloned().collect();
        grid::page(&self.shop, self.hands().open.clone(), c.title, apps, Some(c), false).upcast()
    }

    fn make_search(self: &Rc<Self>) {
        let tiles = discover::categories(&self.hands().kind);
        tiles.set_valign(gtk::Align::Start);
        tiles.add_css_class("page");
        let none = adw::StatusPage::builder().icon_name("edit-find-symbolic").title("Nothing Found").description("Try other words").build();
        self.search.add_named(&discover::scroller(&tiles, 900), Some("start"));
        self.search.add_named(&self.found.widget, Some("found"));
        self.search.add_named(&none, Some("none"));
        let clamp = adw::Clamp::builder().maximum_size(520).child(&self.entry).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).visible(false).build();
        if let Some(v) = self.title.child().and_downcast::<adw::ToolbarView>() {
            v.add_top_bar(&clamp);
        }
        let c = clamp.downgrade();
        self.title.connect_title_notify(move |t| {
            if let Some(c) = c.upgrade() {
                c.set_visible(t.title() == "Search");
            }
        });
        let me = Rc::downgrade(self);
        self.entry.connect_search_changed(move |_| {
            if let Some(w) = me.upgrade() {
                w.search();
            }
        });
        let me = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            // Enter opens the first one
            let Some(w) = me.upgrade() else { return };
            w.search();
            if let Some(o) = w.found.model.item(0).and_downcast::<glib::BoxedAnyObject>() {
                let id = o.borrow::<Arc<App>>().id.clone();
                w.open_app(&id);
            }
        });
        let me = Rc::downgrade(self);
        self.entry.connect_stop_search(move |e| {
            e.set_text("");
            if let Some(w) = me.upgrade() {
                w.search();
            }
        });
    }

    fn search(&self) {
        let q = self.entry.text();
        let apps = self.shop.catalog.borrow().search(&q, |id| self.shop.popularity(id));
        self.found.show(&apps);
        self.search.set_visible_child_name(if q.trim().is_empty() { "start" } else if apps.is_empty() { "none" } else { "found" });
    }

    fn push(&self, title: &str, tag: &str, child: &impl IsA<gtk::Widget>) {
        // not the same page twice
        if self.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == tag) {
            return;
        }
        let bin = adw::Bin::builder().child(child).build();
        let p = adw::NavigationPage::builder().title(if title.is_empty() { "App" } else { title }).tag(tag).child(&view(&bin)).build();
        // further down with the same tag: go on without it
        if self.nav.find_page(tag).is_some() {
            p.set_tag(None);
        }
        self.nav.push(&p);
        self.split.set_show_content(true);
    }

    /// Later, when it is known what is on this computer.
    fn when_known(self: &Rc<Self>, f: impl FnOnce(&Rc<Window>) + 'static) {
        self.shop.start();
        let (me, f) = (Rc::downgrade(self), Cell::new(Some(f)));
        let look = move || {
            let Some(w) = me.upgrade() else { return glib::ControlFlow::Break };
            if !w.shop.known.get() {
                return glib::ControlFlow::Continue;
            }
            if let Some(f) = f.take() {
                f(&w);
            }
            glib::ControlFlow::Break
        };
        if look() == glib::ControlFlow::Continue {
            glib::timeout_add_local(std::time::Duration::from_millis(100), look);
        }
    }

    pub fn open_app(self: &Rc<Self>, id: &str) {
        if self.shop.catalog.borrow().apps.is_empty() && self.shop.loading.get() {
            // started with a link: the catalogue is still being read
            let (me, id) = (Rc::downgrade(self), id.to_string());
            glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                if let Some(w) = me.upgrade() {
                    w.open_app(&id);
                }
            });
            return;
        }
        match self.shop.app(id) {
            Some(a) => self.push(&a.name, id, &detail::page(&self.shop, &a, &self.hands())),
            None => self.push(id, id, &detail::unknown(&self.shop, id)),
        }
    }

    pub fn open_story(&self, s: &Story) {
        self.push(&s.title, &format!("story {}", s.title), &discover::story(&self.shop, s, self.hands().open.clone()));
    }

    pub fn open_list(&self, title: &str, apps: Vec<Arc<App>>) {
        self.push(title, &format!("list {title}"), &grid::page(&self.shop, self.hands().open.clone(), title, apps, None, true));
    }

    /// Asks before something from a file is installed.
    pub fn offer(self: &Rc<Self>, f: &gio::File) {
        let name = f.basename().map(|b| b.display().to_string()).unwrap_or_default();
        let say = |what: &str| (self.shop.fail.borrow())(&name, what);
        let (work, id, from) = if name.ends_with(".flatpakref") {
            let data = match f.load_contents(gio::Cancellable::NONE) {
                Ok((d, _)) => d.to_vec(),
                Err(e) => return say(e.message()),
            };
            let kf = glib::KeyFile::new();
            if kf.load_from_bytes(&glib::Bytes::from(&data), glib::KeyFileFlags::NONE).is_err() {
                return say("This is not an app");
            }
            let get = |k| kf.string("Flatpak Ref", k).map(String::from).unwrap_or_default();
            let (id, from) = (get("Name"), get("Url"));
            // an app the Store has: its own page says more
            if self.shop.app(&id).is_some() && from.contains("flathub.org") {
                return self.open_app(&id);
            }
            (Work::Ref(data), id, from)
        } else if name.ends_with(".flatpak") {
            let Some(p) = f.path() else { return say("Only files on this computer can be installed") };
            let id = match libflatpak::BundleRef::new(f) {
                Ok(b) => libflatpak::prelude::RefExt::name(&b).map(String::from).unwrap_or_default(),
                Err(e) => return say(e.message()),
            };
            (Work::Bundle(p), id, "this file".to_string())
        } else {
            return say("The Store cannot open this");
        };
        if id.is_empty() {
            return say("This is not an app");
        }
        let d = adw::AlertDialog::new(Some(&format!("Install {id}?")), Some(&format!("It comes from {from}, not from the Store. Only install it when you trust where you got it.")));
        d.add_responses(&[("cancel", "_Cancel"), ("install", "_Install")]);
        d.set_response_appearance("install", adw::ResponseAppearance::Suggested);
        d.set_close_response("cancel");
        let me = Rc::downgrade(self);
        d.connect_response(Some("install"), move |_, _| {
            if let Some(w) = me.upgrade() {
                w.shop.bring(&id, work.clone());
                w.push(&id, &id, &detail::unknown(&w.shop, &id));
            }
        });
        d.present(Some(&self.window));
    }

    /// The page of the Store in the Settings app.
    fn settings(&self) {
        let panel = format!("app/{APP_ID}");
        let Some(bus) = self.window.application().and_then(|a| a.dbus_connection()) else { return };
        let args = ("show-panel", vec![panel.to_variant()], std::collections::HashMap::<String, glib::Variant>::new()).to_variant();
        let toasts = self.toasts.clone();
        bus.call(Some("com.splashos.Settings"), "/com/splashos/Settings", "org.freedesktop.Application", "ActivateAction", Some(&args), None, gio::DBusCallFlags::NONE, 10_000, gio::Cancellable::NONE, move |r| {
            if r.is_err() {
                toasts.add_toast(adw::Toast::new("The Settings app did not open"));
            }
        });
    }

    fn remember(&self) {
        let (w, h) = self.window.default_size();
        if !self.window.is_maximized() && w > 0 && h > 0 {
            let s = self.settings.borrow();
            s.set_int("width", w);
            s.set_int("height", h);
        }
    }

    /// Whether this app is being worked on; for the tests.
    pub fn busy(&self, id: &str) -> bool {
        matches!(self.shop.state(id), State::Busy(_))
    }
}

fn view(child: &impl IsA<gtk::Widget>) -> adw::ToolbarView {
    let v = adw::ToolbarView::new();
    v.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    v.set_content(Some(child));
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn links() {
        use super::link;
        assert_eq!(link("appstream:org.a.B").unwrap(), "org.a.B");
        assert_eq!(link("appstream://org.a.B.desktop?x=1").unwrap(), "org.a.B");
        assert!(link("appstream:").is_none() && link("file:///x").is_none() && link("appstream:a%20b").is_none());
    }
}
