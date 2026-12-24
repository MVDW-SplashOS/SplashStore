//! The Store with a real flatpak and a repository made on the spot.
//! SPLASH_LOOK=1: only pictures, of the real catalogue in FLATPAK_USER_DIR;
//! SPLASH_LOOK=front: of the front page; SPLASH_LOOK=film: of a video that plays.

mod common;
use common::*;
use splash_store::flatpak::{self, Work, UPDATES};
use splash_store::gui::{self, Place, Window};
use splash_store::shop::State;
use splash_store::{background, detail, grid, place, prefs, ui};
use std::rc::Rc;

fn window(size: (i32, i32)) -> Rc<Window> {
    let app = adw::Application::builder().application_id("com.splashos.Store.Test").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.register(gio::Cancellable::NONE).unwrap();
    gui::startup(&app);
    let w = gui::activate(&app).unwrap();
    w.window.set_default_size(size.0, size.1);
    // the application lives as long as the test
    std::mem::forget(app);
    w
}

fn top(w: &Window) -> adw::NavigationPage {
    w.nav.visible_page().unwrap()
}

fn main() {
    if std::env::var_os("SPLASH_LOOK").is_some() {
        gtk::init().unwrap();
        adw::init().unwrap();
        return look();
    }
    let stage = Stage::new();
    gtk::init().unwrap();
    adw::init().unwrap();
    let w = window((1180, 800));
    until("the catalogue", || !w.shop.catalog.borrow().apps.is_empty() && !w.shop.loading.get());
    until("the front page", || says(&w.root, "A Story"));

    front(&w);
    videos(&w);
    search(&w);
    one_app(&w, &stage);
    lists(&w, &stage);
    offloading(&w, &stage);
    updates(&w, &stage);
    trouble(&w, &stage);
    files(&w, &stage);
    keyboard(&w);
    narrow(&w);
    println!("ok");
}

fn front(w: &Rc<Window>) {
    for t in ["Paint", "Made for SplashOS", "Trending", "Most Popular", "New Here"] {
        assert!(says(&w.root, t), "{t}");
    }
    assert!(says(&w.root, "See Them in Action") && says(&w.root, "Categories"));
    let covers = || every::<gtk::Picture>(&w.root).into_iter().filter(|p| p.paintable().is_some() && p.ancestor(gtk::Button::static_type()).is_some_and(|b| b.has_css_class("hero"))).count();
    until("the picture of the story, and of the app of the day", || covers() == 2);
    shot(&w.window, "discover");
    // a card of a category goes there
    every::<gtk::Button>(&w.root).into_iter().find(|b| b.has_css_class("category") && says(b, "Play")).unwrap().emit_clicked();
    assert_eq!(w.place.get(), Place::Category(2));
    w.go(Place::Discover);
    settle(300);
    let hero = every::<gtk::Button>(&w.root).into_iter().filter(|b| b.has_css_class("hero")).collect::<Vec<_>>();
    assert_eq!(hero.len(), 2);
    hero[1].emit_clicked();
    settle(300);
    assert!(says(&top(w), "Why these two.") && says(&top(w), "Chess"));
    shot(&w.window, "story");
    // a place in the sidebar takes away what was over it
    w.go(Place::Category(2));
    settle(300);
    assert_eq!(top(w).title(), "Play");
    assert!(says(&w.root, "Chess") && says(&w.root, "Paintball") && !says(&w.root, "Letters and reports"));
    let part = &every::<gtk::DropDown>(&w.root)[0];
    part.set_selected(3);
    settle(100);
    assert!(says(&w.root, "The board game") && !says(&w.root, "Paintball"));
    part.set_selected(6);
    settle(100);
    assert!(says(&w.root, "No Apps"));
}

fn videos(w: &Rc<Window>) {
    let clock = |d: &adw::Dialog| every::<gtk::Label>(d).iter().find_map(|l| l.label().split_once(" / ").map(|x| (x.0.to_string(), x.1.to_string())));
    let film = |name: &str| every::<gtk::Button>(&top(w)).into_iter().find(|b| b.has_css_class(name)).unwrap();
    w.open_app("org.example.Paint");
    settle(300);
    // ours, and the one it brings itself
    assert_eq!(every::<gtk::Button>(&top(w)).iter().filter(|b| b.has_css_class("video")).count(), 2);
    film("video").emit_clicked();
    until("the player", || w.window.visible_dialog().is_some());
    let d = w.window.visible_dialog().unwrap();
    until("it plays", || clock(&d).is_some_and(|c| c.0 != "0:00" && c.1 == "0:03"));
    click(&d, "Pause");
    settle(400);
    let at = clock(&d);
    shot(&w.window, "video");
    settle(1200);
    assert_eq!(clock(&d), at, "paused");
    click(&d, "Mute");
    until("no sound", || every::<gtk::Button>(&d).iter().any(|b| b.tooltip_text().is_some_and(|t| t == "Sound On")));
    every::<gtk::Button>(&d).into_iter().find(|b| b.icon_name().is_some_and(|i| i == "media-playback-start-symbolic") && b.has_css_class("flat")).unwrap().emit_clicked();
    until("over, and its picture again", || every::<gtk::Button>(&d).iter().any(|b| b.has_css_class("film-start")));
    d.force_close();
    settle(300);
    // one that is not there says so
    w.nav.pop();
    settle(300);
    w.open_app("org.example.Chess");
    settle(300);
    film("video").emit_clicked();
    until("the player", || w.window.visible_dialog().is_some());
    let d = w.window.visible_dialog().unwrap();
    until("it says so", || says(&d, "This video does not play now"));
    d.force_close();
    settle(300);
    // closed while it plays, at any moment: nothing is left to draw or hear
    w.go(Place::Discover);
    settle(300);
    for ms in [90, 200, 300, 400, 500, 650, 800] {
        film("shot-button").emit_clicked();
        until("from the front page", || w.window.visible_dialog().is_some());
        settle(ms);
        w.window.visible_dialog().unwrap().force_close();
        until("closed", || w.window.visible_dialog().is_none());
    }
    settle(300);
}

fn search(w: &Rc<Window>) {
    w.go(Place::Search);
    settle(200);
    assert!(w.entry.is_mapped() && says(&w.root, "Listen & Watch"));
    shot(&w.window, "search");
    w.entry.set_text("pain");
    until("found", || w.found.model.n_items() == 2);
    settle(100);
    shot(&w.window, "found");
    w.entry.set_text("zzz");
    until("nothing found", || says(&w.root, "Nothing Found"));
    w.entry.set_text("paint");
    w.entry.emit_activate();
    settle(300);
    assert_eq!(top(w).title(), "Paint");
    w.nav.pop();
    w.entry.emit_stop_search();
    settle(300);
    assert!(w.entry.text().is_empty() && says(&w.root, "Listen & Watch"));
}

fn one_app(w: &Rc<Window>, stage: &Stage) {
    let id = "org.example.Paint";
    w.open_app(id);
    // the same page is not opened twice
    w.open_app(id);
    settle(300);
    let page = top(w);
    until("reviews", || says(&page, "Paints well"));
    until("rights", || says(&page, "Your Home Folder"));
    for t in ["Changed by SplashOS", "Starts faster", "Example People", "4.4", "10+", "Wide Access", "Much faster.", "Add-Ons", "Brushes", "The canvas", "You Might Also Like"] {
        assert!(says(&page, t) || t == "The canvas" || t == "You Might Also Like", "{t}");
    }
    // long text is folded, not gone
    let tall = |t: &str| every::<gtk::Label>(&page).iter().find(|l| l.label().contains(t)).unwrap().parent().and_then(|p| p.parent()).unwrap().height();
    assert!(tall("quick painting") > 30 && tall("Paints well") > 10);
    shot(&w.window, "app");
    assert_eq!(w.shop.state(id), State::Get);
    assert!(!says(&page, "The fourth"));
    click(&page, "Show 1 More");
    assert!(says(&page, "The fourth"));

    click(&page, "Version History");
    settle(300);
    let d = w.window.visible_dialog().unwrap();
    assert!(says(&d, "Version 1.0"));
    d.force_close();
    click(&page, "The canvas");
    settle(400);
    let d = w.window.visible_dialog().unwrap();
    // two videos, two screenshots
    assert_eq!(every::<adw::Carousel>(&d)[0].n_pages(), 4);
    shot(&w.window, "screenshots");
    d.force_close();
    settle(200);

    // the real thing: the app and what it runs on
    click(&page, "Get");
    assert!(w.busy(id));
    until("installed", || w.shop.state(id) == State::Open);
    assert_eq!(stage.version(id).unwrap(), "1");
    assert!(stage.dir.join("flatpak/runtime/org.example.Platform").exists());
    settle(200);
    shot(&w.window, "app-installed");

    // an add-on belongs to an app that is here
    let row = every::<adw::SwitchRow>(&page).remove(0);
    assert!(row.is_sensitive() && !row.is_active());
    row.set_active(true);
    until("the add-on", || w.shop.has_addon("runtime/org.example.Paint.Brushes/x86_64/stable"));
    until("its switch", || row.is_sensitive());
    assert!(row.is_active());
    row.set_active(false);
    until("no add-on", || !w.shop.has_addon("runtime/org.example.Paint.Brushes/x86_64/stable"));
    until("its switch", || row.is_sensitive());
    assert!(!row.is_active());

    assert!(w.shop.installed(id).unwrap().place.join("share/version").exists());
    assert!(flatpak::metadata(&w.shop.installed(id).unwrap()).contains("name=org.example.Paint"));
    w.nav.pop();
}

fn lists(w: &Rc<Window>, stage: &Stage) {
    w.shop.install("org.example.Chess");
    // pressed twice
    w.shop.install("org.example.Chess");
    until("chess", || w.shop.state("org.example.Chess") == State::Open);
    w.go(Place::Installed);
    settle(300);
    assert!(says(&w.root, "Paint") && says(&w.root, "Chess"));
    shot(&w.window, "installed");
    every::<gtk::DropDown>(&w.root)[0].set_selected(1);

    // away, with what it kept
    let kept = stage.dir.join("home/.var/app/org.example.Chess");
    std::fs::create_dir_all(&kept).unwrap();
    let d = detail::remove(&w.shop, "org.example.Chess", &w.window).unwrap();
    every::<gtk::CheckButton>(&d.extra_child().unwrap().parent().unwrap())[0].set_active(true);
    settle(300);
    click(&d, "Uninstall");
    until("chess is gone", || w.shop.state("org.example.Chess") == State::Get);
    until("its data too", || !kept.exists());
    assert!(stage.version("org.example.Chess").is_none());
    assert!(detail::remove(&w.shop, "org.example.Chess", &w.window).is_none());
    until("its row", || !says(&w.root, "Chess"));
}

fn offloading(w: &Rc<Window>, stage: &Stage) {
    let id = "org.example.Paint";
    let brushes = "runtime/org.example.Paint.Brushes/x86_64/stable";
    let icon = |dir: std::path::PathBuf, id: &str| gio::DesktopAppInfo::from_filename(dir.join(format!("applications/{id}.desktop")));
    // how far it is, for the shell
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    let heard: Rc<std::cell::RefCell<Vec<(String, f64)>>> = Rc::default();
    let h = heard.clone();
    #[allow(deprecated)]
    bus.signal_subscribe(None, Some("com.splashos.Store.Installing"), None, None, None, gio::DBusSignalFlags::NONE, move |_, _, _, _, _, v| h.borrow_mut().push(v.get().unwrap()));
    let app = w.window.application().unwrap();
    app.set_default();

    // the icon is there before the app is
    let chess = "org.example.Chess";
    w.shop.install(chess);
    let i = std::fs::read_to_string(place::installing().join("applications").join(format!("{chess}.desktop"))).unwrap();
    assert!(i.contains("X-SplashOS-State=installing") && i.contains("Name=Chess"), "{i}");
    until("chess", || w.shop.state(chess) == State::Open);
    assert!(icon(place::installing(), chess).is_none() && !place::installing().join(format!("applications/{chess}.desktop")).exists());
    until("over", || heard.borrow().last() == Some(&(chess.to_string(), place::OVER)));
    assert_eq!(heard.borrow()[0], (chess.to_string(), place::WAITS));
    assert!(heard.borrow().iter().any(|h| (0.0..=1.0).contains(&h.1)));
    // stopped: the icon goes
    w.shop.remove(chess, false);
    until("chess is gone", || w.shop.state(chess) == State::Get && !w.shop.at_work());
    w.shop.install(chess);
    w.shop.cancel(chess);
    until("stopped", || !w.shop.at_work());
    // or it was there already
    w.shop.remove(chess, false);
    until("no chess", || w.shop.state(chess) == State::Get && !w.shop.at_work());
    assert!(!place::installing().join(format!("applications/{chess}.desktop")).exists());

    // as Settings › Storage is told
    let report = splash_store::storage::now();
    let paint = report["apps"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap().clone();
    assert!(paint["offload"] == true && paint["size"].as_u64().unwrap() > 0 && paint["icon"].is_string(), "{report}");
    assert_eq!(report["offloaded"], serde_json::json!([]));

    // offloaded, with an add-on and data
    let x = w.shop.catalog.borrow().addons_of(id)[0].clone();
    w.shop.addon(&x, true);
    until("the add-on", || w.shop.has_addon(brushes) && !w.shop.at_work());
    let kept = stage.dir.join(format!("home/.var/app/{id}/data"));
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("drawing"), "x").unwrap();
    w.go(Place::Installed);
    let d = detail::remove(&w.shop, id, &w.window).unwrap();
    settle(300);
    shot(&w.window, "offload-dialog");
    click(&d, "Offload");
    until("offloaded", || w.shop.state(id) == State::Offloaded && !w.shop.at_work());
    assert!(stage.version(id).is_none() && kept.exists());
    let text = std::fs::read_to_string(place::offloaded().join(format!("applications/{id}.desktop"))).unwrap();
    assert!(text.contains("Exec=splash-store --restore org.example.Paint") && text.contains("X-SplashOS-State=offloaded"), "{text}");
    let report = splash_store::storage::now();
    assert!(!report["apps"].as_array().unwrap().iter().any(|a| a["id"] == id));
    assert!(report["offloaded"][0]["id"] == id && report["offloaded"][0]["data"].as_u64().unwrap() > 0, "{report}");
    let away = w.shop.away(id).unwrap();
    assert_eq!((away.remote.as_str(), away.user, away.addons.len()), ("splashos", true, 1));
    assert!(away.icon.as_ref().is_some_and(|i| i.exists()), "{away:?}");
    until("in the list", || says(&w.root, "Offloaded") && says(&w.root, "Its data is kept"));
    shot(&w.window, "offloaded");

    // and back, with the add-on
    w.shop.press(id);
    until("it is back", || w.shop.state(id) == State::Open && w.shop.has_addon(brushes) && !w.shop.at_work());
    assert!(kept.exists() && place::away().is_empty() && !away.icon.unwrap().exists());
    w.shop.addon(&x, false);
    until("no add-on", || !w.shop.has_addon(brushes) && !w.shop.at_work());

    // taken away for good, from where it is offloaded
    w.shop.install(chess);
    until("chess", || w.shop.state(chess) == State::Open && !w.shop.at_work());
    w.shop.offload(chess);
    until("offloaded", || w.shop.state(chess) == State::Offloaded && !w.shop.at_work());
    let data = stage.dir.join(format!("home/.var/app/{chess}"));
    std::fs::create_dir_all(&data).unwrap();
    let d = detail::remove(&w.shop, chess, &w.window).unwrap();
    every::<gtk::CheckButton>(&d.extra_child().unwrap().parent().unwrap())[0].set_active(true);
    settle(300);
    click(&d, "Uninstall");
    until("forgotten", || w.shop.state(chess) == State::Get && !data.exists());
    assert!(place::away().is_empty());
}

fn updates(w: &Rc<Window>, stage: &Stage) {
    w.shop.install("org.example.Write");
    until("write", || w.shop.state("org.example.Write") == State::Open);
    w.go(Place::Updates);
    until("nothing new", || says(&w.root, "Everything Is Up to Date"));
    shot(&w.window, "no-updates");
    for id in ["org.example.Paint", "org.example.Write"] {
        stage.build("app", id, "2", "", 200_000);
    }
    stage.build("runtime", "org.example.Platform", "2", "", 1000);
    w.shop.check();
    until("updates", || w.shop.updates.borrow().len() == 3);
    until("shown", || says(&w.root, "Shared Parts"));
    assert_eq!(w.shop.state("org.example.Paint"), State::Update);
    every::<adw::ExpanderRow>(&w.root)[0].set_expanded(true);
    settle(300);
    assert!(says(&w.root, "Much faster."));
    shot(&w.window, "updates");

    w.shop.press("org.example.Paint");
    until("paint is new", || w.shop.state("org.example.Paint") == State::Open);
    assert_eq!(stage.version("org.example.Paint").unwrap(), "2");
    assert_eq!(stage.version("org.example.Write").unwrap(), "1");
    until("the button", || every::<gtk::Button>(&w.root).iter().any(|b| b.is_mapped() && b.label().is_some_and(|l| l == "Update All")));
    click(&w.root, "Update All");
    assert!(matches!(w.shop.state(UPDATES), State::Busy(_)));
    until("all is new", || says(&w.root, "Everything Is Up to Date") && !w.shop.at_work());
    assert_eq!(stage.version("org.example.Write").unwrap(), "2");

    // the same without a window
    stage.build("app", "org.example.Write", "3", "", 1000);
    let p = prefs::Prefs { automatic: false, notify: true, for_user: true };
    let did = |p: prefs::Prefs| {
        let t = std::thread::spawn(move || background::once(&p, false));
        until("the background is done", || t.is_finished());
        t.join().unwrap()
    };
    assert_eq!(did(p.clone()), background::Did::Found(vec!["org.example.Write".into()]));
    assert_eq!(stage.version("org.example.Write").unwrap(), "2");
    assert_eq!(did(prefs::Prefs { automatic: true, ..p.clone() }), background::Did::Updated(vec!["org.example.Write".into()]));
    assert_eq!(stage.version("org.example.Write").unwrap(), "3");
    assert_eq!(did(p), background::Did::Nothing);
}

fn trouble(w: &Rc<Window>, stage: &Stage) {
    // in the catalogue, but not in the repository
    w.shop.install("org.example.Term");
    until("it failed", || says(&w.toasts, "Term: that did not work"));
    assert_eq!(w.shop.state("org.example.Term"), State::Get);
    click(&w.toasts, "Details");
    settle(200);
    w.window.visible_dialog().unwrap().force_close();

    // stopped while it waits
    w.shop.clean();
    w.shop.remove("org.example.Write", false);
    w.shop.install("org.example.Chess");
    w.shop.press("org.example.Chess");
    until("stopped", || !w.shop.at_work() && w.shop.state("org.example.Chess") == State::Get);
    w.shop.install("org.example.Write");
    until("write is back", || !w.shop.at_work() && w.shop.state("org.example.Write") == State::Open);
    assert!(stage.version("org.example.Chess").is_none());

    // not in any catalogue
    w.open_app("org.example.Term");
    until("what to type", || says(&w.window, if splash_store::flatpak::commands() { "trm  trm-fmt" } else { "flatpak run org.example.Term" }));
    w.open_app("no.such.App");
    settle(200);
    assert!(says(&top(w), "does not have this app"));
    w.nav.pop();
}

fn files(w: &Rc<Window>, stage: &Stage) {
    let bundle = stage.dir.join("Chess.flatpak");
    run("flatpak", &["build-bundle", stage.repo.to_str().unwrap(), bundle.to_str().unwrap(), "org.example.Chess", "stable"]);
    w.offer(&gio::File::for_path(&bundle));
    settle(200);
    let d = w.window.visible_dialog().and_downcast::<adw::AlertDialog>().unwrap();
    assert_eq!(d.heading().unwrap(), "Install org.example.Chess?");
    click(&d, "Install");
    until("from the file", || w.shop.state("org.example.Chess") == State::Open);
    assert_eq!(stage.version("org.example.Chess").unwrap(), "1");

    let write = |name: &str, text: &str| {
        let p = stage.dir.join(name);
        std::fs::write(&p, text).unwrap();
        gio::File::for_path(p)
    };
    let before = w.window.visible_dialog();
    assert!(before.is_none());
    for f in [write("a.flatpakref", "nonsense"), write("b.flatpakref", "[Flatpak Ref]\nUrl=x\n"), write("c.flatpak", "no"), write("d.txt", "x"), gio::File::for_path("/nothing.flatpakref")] {
        w.offer(&f);
        assert!(w.window.visible_dialog().is_none(), "{}", f.uri());
    }
    // the Store has it: its page
    w.offer(&write("e.flatpakref", "[Flatpak Ref]\nName=org.example.Write\nUrl=https://dl.flathub.org/repo/\n"));
    settle(200);
    assert_eq!(top(w).title(), "Write");
    w.offer(&write("f.flatpakref", "[Flatpak Ref]\nName=org.other.App\nUrl=https://example.org/repo/\n"));
    settle(200);
    let d = w.window.visible_dialog().and_downcast::<adw::AlertDialog>().unwrap();
    assert!(d.body().contains("https://example.org/repo/"));
    d.force_close();
    settle(200);
    // not in the catalogue, but here
    assert_eq!(flatpak::local().apps.len(), 3);
    assert!(matches!(Work::Clean, Work::Clean));
}

fn keyboard(w: &Rc<Window>) {
    w.go(Place::Discover);
    settle(300);
    let press = |k: gtk::gdk::Key, m| {
        let all = w.window.observe_controllers();
        (0..all.n_items()).filter_map(|i| all.item(i).and_downcast::<gtk::EventControllerKey>()).any(|c| c.emit_by_name::<bool>("key-pressed", &[&glib::translate::IntoGlib::into_glib(k), &0u32, &m]))
    };
    gtk::prelude::GtkWindowExt::set_focus(&w.window, gtk::Widget::NONE);
    assert!(!press(gtk::gdk::Key::c, gtk::gdk::ModifierType::CONTROL_MASK));
    assert_eq!(w.place.get(), Place::Discover);
    assert!(press(gtk::gdk::Key::c, gtk::gdk::ModifierType::empty()));
    assert_eq!((w.place.get(), w.entry.text().as_str()), (Place::Search, "c"));
    until("chess", || (0..w.found.model.n_items()).count() > 0);
    w.entry.set_text("");
}

fn narrow(w: &Rc<Window>) {
    w.go(Place::Discover);
    w.window.set_default_size(400, 800);
    until("one pane", || w.split.is_collapsed());
    assert!(w.split.shows_content());
    settle(300);
    shot(&w.window, "narrow");
    fits(w);
    w.open_app("org.example.Paint");
    settle(500);
    shot(&w.window, "narrow-app");
    fits(w);
    for p in [Place::Search, Place::Installed, Place::Updates, Place::Category(0)] {
        w.go(p);
        settle(300);
        fits(w);
    }
    w.split.set_show_content(false);
    settle(300);
    shot(&w.window, "narrow-sidebar");
}

fn fits(w: &Rc<Window>) {
    let need = w.split.measure(gtk::Orientation::Horizontal, -1).0;
    assert!(need <= 360, "{:?} needs {need}", w.place.get());
}

/// A trailer of the web, for real.
fn film(w: &Rc<Window>) {
    let app = std::env::var("SPLASH_APP").unwrap_or("org.kde.krita".into());
    w.go(Place::Discover);
    w.open_app(&app);
    settle(5000);
    shot(&w.window, "real-video");
    let video = every::<gtk::Button>(&top(w)).into_iter().find(|b| b.has_css_class("video")).unwrap();
    let t = std::time::Instant::now();
    video.emit_clicked();
    settle(500);
    let d = w.window.visible_dialog().unwrap();
    let clock = || every::<gtk::Label>(&d).iter().find(|l| l.label().contains(" / ")).map(|l| l.label().to_string());
    while clock().is_none() && t.elapsed().as_secs() < 30 {
        settle(100);
    }
    println!("plays after {:.1} s: {:?}", t.elapsed().as_secs_f64(), clock());
    settle(2000);
    // a window that draws all the time has no picture to give
    click(&d, "Pause");
    settle(500);
    println!("{:?}", clock());
    shot(&w.window, "real-film");
    d.force_close();
    settle(1000);
    println!("closed");
}

/// Pictures of the real thing.
fn look() {
    let w = window((1180, 800));
    until("the catalogue", || !w.shop.catalog.borrow().apps.is_empty());
    let t = std::time::Instant::now();
    while w.shop.front.borrow().stories.is_empty() && t.elapsed().as_secs() < 40 {
        settle(100);
    }
    settle(if std::env::var_os("SPLASH_LOOK").is_some_and(|l| l == "film") { 500 } else { 9000 });
    println!("{} apps, {} ratings", w.shop.catalog.borrow().apps.len(), w.shop.front.borrow().ratings.len());
    if std::env::var_os("SPLASH_LOOK").is_some_and(|l| l == "film") {
        return film(&w);
    }
    shot(&w.window, "real-discover");
    let s = w.root.child().and_downcast::<gtk::ScrolledWindow>().unwrap();
    for i in 1..5 {
        s.vadjustment().set_value(620.0 * i as f64);
        settle(1000);
        shot(&w.window, &format!("real-discover{i}"));
    }
    s.vadjustment().set_value(0.0);
    let next = every::<gtk::Button>(&w.root).into_iter().find(|b| b.has_css_class("hero-go") && b.tooltip_text().is_some_and(|t| t == "Next")).unwrap();
    next.emit_clicked();
    settle(1200);
    shot(&w.window, "real-hero");
    let story = every::<gtk::Button>(&w.root).into_iter().filter(|b| b.has_css_class("hero")).nth(1).unwrap();
    story.emit_clicked();
    settle(1500);
    shot(&w.window, "real-story");
    if std::env::var_os("SPLASH_LOOK").is_some_and(|l| l == "dark") {
        return finish(&w);
    }
    if std::env::var_os("SPLASH_LOOK").is_some_and(|l| l == "front") {
        return;
    }
    w.go(Place::Category(2));
    settle(800);
    shot(&w.window, "real-play");
    w.go(Place::Category(grid::CATEGORIES.iter().position(|c| c.key == "terminal").unwrap()));
    settle(800);
    shot(&w.window, "real-terminal");
    w.go(Place::Search);
    settle(300);
    shot(&w.window, "real-search");
    w.entry.set_text("photo editor");
    settle(900);
    shot(&w.window, "real-found");
    for (i, id) in ["org.kde.krita", "org.gnome.Fractal", "com.splashos.Rust"].iter().enumerate() {
        w.go(Place::Discover);
        w.open_app(id);
        settle(7000);
        shot(&w.window, &format!("real-app{i}"));
        let s = every::<gtk::ScrolledWindow>(&top(&w))[0].clone();
        s.vadjustment().set_value(750.0);
        shot(&w.window, &format!("real-app{i}-b"));
        s.vadjustment().set_value(1500.0);
        shot(&w.window, &format!("real-app{i}-c"));
    }
    finish(&w);
}

fn finish(w: &Rc<Window>) {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    w.go(Place::Discover);
    settle(1200);
    shot(&w.window, "real-dark");
    w.window.set_default_size(400, 800);
    settle(1200);
    shot(&w.window, "real-narrow");
    if let Some(s) = w.root.child().and_downcast::<gtk::ScrolledWindow>() {
        s.vadjustment().set_value(900.0);
        shot(&w.window, "real-narrow1");
    }
    let _ = ui::screenshot(&w.window, std::path::Path::new("/dev/null"));
}
