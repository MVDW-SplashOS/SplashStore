use gtk::prelude::*;
use splash_store::{background, gui, storage, ui, APP_ID};
use std::cell::Cell;
use std::rc::Rc;

fn main() -> gtk::glib::ExitCode {
    let first = std::env::args().nth(1);
    if first.as_deref() == Some("--updates") {
        return background::run();
    }
    if let Some(code) = first.as_deref().and_then(storage::option) {
        return code;
    }
    let app = ui::application(APP_ID, gtk::gio::ApplicationFlags::HANDLES_OPEN);
    app.connect_startup(gui::startup);
    for (what, about) in gui::WISHES {
        app.add_main_option(what, 0.into(), gtk::glib::OptionFlags::NONE, gtk::glib::OptionArg::String, about, Some("ID"));
    }
    // done without a window: not to be activated as well
    let quiet = Rc::new(Cell::new(false));
    let q = quiet.clone();
    app.connect_handle_local_options(move |app, options| {
        for (what, _) in gui::WISHES {
            let Ok(Some(id)) = options.lookup::<String>(what) else { continue };
            if let Err(e) = app.register(gtk::gio::Cancellable::NONE) {
                eprintln!("splash-store: {e}");
                return 1;
            }
            // one that is still open since before an update
            if !app.has_action(what) {
                eprintln!("splash-store: the Store that is open does not know --{what}: close it first");
                return 1;
            }
            app.activate_action(what, Some(&id.to_variant()));
            if app.is_remote() {
                if let Some(bus) = app.dbus_connection() {
                    let _ = bus.flush_sync(gtk::gio::Cancellable::NONE);
                }
                return 0;
            }
            q.set(true);
        }
        -1
    });
    app.connect_activate(move |app| {
        if !quiet.take() {
            gui::activate(app);
        }
    });
    app.connect_open(|app, files, _| gui::open(app, files));
    app.run()
}
