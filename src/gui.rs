//! The window: a sidebar with the places, and the pages beside it.

use crate::flatpak::Work;
use crate::shop::{Shop, State};
use crate::ui::{self, Settings};
use crate::{detail, mine, place, APP_ID};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use splash_store_ui::browse::{Around, Browse, Own};
use splash_store_ui::detail::unknown;
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;

pub use splash_store_ui::browse::Place;

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub shop: Rc<Shop>,
    /// the sidebar and the pages; also reached as if it were this
    pub browse: Rc<Browse>,
    badge: gtk::Label,
    settings: RefCell<Settings>,
    /// works on without being seen
    lingers: Cell<bool>,
    /// for what is here to be known
    waits: Cell<bool>,
}

impl Deref for Window {
    type Target = Rc<Browse>;
    fn deref(&self) -> &Rc<Browse> {
        &self.browse
    }
}

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

pub fn startup(app: &adw::Application) {
    ui::style(splash_store_ui::STYLE);
    ui::about!(app, APP_ID, "Store");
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
    splash_net::keep_pictures_in(glib::user_cache_dir().join("splash-store/pictures"));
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
    gio::spawn_blocking(splash_net::tidy);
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

impl Window {
    pub fn new(app: &adw::Application) -> Rc<Window> {
        let shop = Shop::new();
        let settings = Settings::open("splash-store");

        let menu = gio::Menu::new();
        menu.append(Some("_Look for Updates"), Some("win.check"));
        menu.append(Some("_Settings"), Some("win.settings"));
        menu.append(Some("_About Store"), Some("app.about"));
        let badge = gtk::Label::builder().css_classes(["badge", "numeric"]).valign(gtk::Align::Center).visible(false).build();
        let s = shop.clone();
        let around = Around {
            own: vec![
                Own { place: Place::Installed, icon: "computer-symbolic", title: "Installed", badge: None },
                Own { place: Place::Updates, icon: "software-update-available-symbolic", title: "Updates", badge: Some(badge.clone().upcast()) },
            ],
            heading: "This Computer",
            page: Box::new(move |p, hands| if p == Place::Installed { mine::installed(&s, hands.open.clone()) } else { mine::updates(&s, hands.open.clone()) }),
            menu: Some(gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text("Main Menu").menu_model(&menu).primary(true).build().upcast()),
        };
        let browse = Browse::new(&shop.pages(), around);
        let window = adw::ApplicationWindow::builder().application(app).title("Store").content(&browse.split).default_width(settings.int("width", 1180)).default_height(settings.int("height", 800)).width_request(360).height_request(300).build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 700sp").unwrap());
        browse.fold_at(&narrow);
        window.add_breakpoint(narrow);
        let w = Rc::new(Window { window, shop, browse, badge, settings: RefCell::new(settings), lingers: Cell::new(false), waits: Cell::new(false) });
        w.connect(app);
        w
    }

    fn connect(self: &Rc<Self>, app: &adw::Application) {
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
        self.shop.watch(&self.window, move |_, _| {
            let Some(w) = me.upgrade() else { return };
            let n_updates = w.shop.updates.borrow().iter().filter(|u| u.app).count();
            w.badge.set_label(&n_updates.to_string());
            w.badge.set_visible(n_updates > 0);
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
                w.push(&id, &id, &unknown(&w.browse.shop, &id));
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
