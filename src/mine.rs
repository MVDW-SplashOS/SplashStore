//! What is on this computer: the apps, and what is newer.

use crate::cards::{label, on_local, Getter};
use crate::catalog::Block;
use crate::detail::{self, bytes};
use crate::flatpak::{CLEAN, UPDATES};
use splash_store_ui::images::{self, Icon};
use crate::shop::{News, Shop, State};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::rc::Rc;

fn icon(shop: &Shop, id: &str) -> gtk::Image {
    let i = gtk::Image::builder().pixel_size(48).build();
    let own = || {
        // not in a catalogue: the one it brought along
        let p = shop.installed(id)?.place.join("../export/share/icons/hicolor");
        [("128x128", "png"), ("scalable", "svg"), ("256x256", "png"), ("64x64", "png"), ("48x48", "png")].iter().map(|(d, e)| p.join(d).join("apps").join(format!("{id}.{e}"))).find(|p| p.exists())
    };
    let icon = shop.app(id).and_then(|a| a.icon(64 * i.scale_factor()));
    images::icon(&i, icon.or_else(|| own().or_else(|| shop.away(id)?.icon).map(Icon::File)));
    i
}

fn list() -> gtk::ListBox {
    gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build()
}

fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

pub fn installed(shop: &Rc<Shop>, open: Rc<dyn Fn(&str)>) -> gtk::Widget {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).css_classes(["page"]).build();
    let head = gtk::Box::builder().spacing(6).build();
    let t = label("Installed", &["title-1"]);
    t.set_hexpand(true);
    head.append(&t);
    let order = gtk::DropDown::builder().model(&gtk::StringList::new(&["Name", "Size"])).tooltip_text("Order").valign(gtk::Align::Center).build();
    head.append(&order);
    b.append(&head);
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
    b.append(&body);

    let (s, o, to) = (shop.clone(), order.clone(), body.clone());
    let fill = Rc::new(move || {
        clear(&to);
        let l = s.local.borrow().clone();
        if l.apps.is_empty() && l.away.is_empty() {
            to.append(&adw::StatusPage::builder().icon_name("application-x-executable-symbolic").title("No Apps Yet").description("Apps you get from the Store are here").vexpand(true).build());
        }
        let mut apps = l.apps.clone();
        if o.selected() == 1 {
            apps.sort_by_key(|a| std::cmp::Reverse(a.size));
        }
        let rows = list();
        for a in apps {
            let under = [bytes(a.size), a.version.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&s.name(&a.id))).subtitle(glib::markup_escape_text(&under)).activatable(true).build();
            row.add_prefix(&icon(&s, &a.id));
            let trash = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(format!("Uninstall {}", a.name)).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
            let (s2, id) = (s.clone(), a.id.clone());
            trash.connect_clicked(move |b| {
                detail::remove(&s2, &id, b);
            });
            let g = Getter::new(&s.pages());
            g.set(&a.id);
            row.add_suffix(&trash);
            row.add_suffix(&g.widget);
            let (open, id) = (open.clone(), a.id.clone());
            row.connect_activated(move |_| open(&id));
            rows.append(&row);
        }
        if rows.first_child().is_some() {
            to.append(&rows);
        }
        if !l.away.is_empty() {
            to.append(&label("Offloaded", &["title-3"]));
            let rows = list();
            for a in &l.away {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&s.name(&a.id))).subtitle(format!("Its data is kept · {} freed", bytes(a.size))).activatable(true).build();
                row.add_prefix(&icon(&s, &a.id));
                let trash = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(format!("Uninstall {}", a.name)).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
                let (s2, id) = (s.clone(), a.id.clone());
                trash.connect_clicked(move |b| {
                    detail::remove(&s2, &id, b);
                });
                let g = Getter::new(&s.pages());
                g.set(&a.id);
                row.add_suffix(&trash);
                row.add_suffix(&g.widget);
                let (open, id) = (open.clone(), a.id.clone());
                row.connect_activated(move |_| open(&id));
                rows.append(&row);
            }
            to.append(&rows);
        }
        if l.unused.0 > 0 {
            let row = adw::ActionRow::builder().title("Leftovers").subtitle(format!("{} parts no app needs any more · {}", l.unused.0, bytes(l.unused.1))).build();
            let clean = gtk::Button::builder().label("Remove").valign(gtk::Align::Center).sensitive(!matches!(s.state(CLEAN), State::Busy(_))).build();
            let s2 = s.clone();
            clean.connect_clicked(move |b| {
                b.set_sensitive(false);
                s2.clean();
            });
            row.add_suffix(&clean);
            let rows = list();
            rows.append(&row);
            to.append(&rows);
        }
    });
    fill();
    let f = fill.clone();
    order.connect_selected_notify(move |_| f());
    on_local(&shop.shelves, &b, move || fill());
    crate::discover::scroller(&b, 760)
}

pub fn updates(shop: &Rc<Shop>, open: Rc<dyn Fn(&str)>) -> gtk::Widget {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).css_classes(["page"]).build();
    let head = gtk::Box::builder().spacing(6).build();
    let t = label("Updates", &["title-1"]);
    t.set_hexpand(true);
    head.append(&t);
    let look = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text("Look for Updates").css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
    let wait = gtk::Spinner::builder().spinning(true).tooltip_text("Looking for updates").valign(gtk::Align::Center).build();
    let all = gtk::Button::builder().label("Update All").css_classes(["suggested-action"]).valign(gtk::Align::Center).build();
    let stop = gtk::Button::builder().label("Stop").valign(gtk::Align::Center).build();
    for w in [look.upcast_ref::<gtk::Widget>(), wait.upcast_ref(), all.upcast_ref(), stop.upcast_ref()] {
        head.append(w);
    }
    b.append(&head);
    let bar = gtk::ProgressBar::builder().visible(false).build();
    b.append(&bar);
    let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
    b.append(&body);
    let s = shop.clone();
    look.connect_clicked(move |_| s.check());
    let s = shop.clone();
    all.connect_clicked(move |_| s.update_all());
    let s = shop.clone();
    stop.connect_clicked(move |_| s.cancel(UPDATES));

    let (s, to) = (shop.clone(), body.clone());
    let (l, w, a, st, pb) = (look, wait, all, stop, bar);
    let top = Rc::new(move || {
        let busy = s.state(UPDATES);
        let looking = s.checking.get();
        let working = matches!(busy, State::Busy(_));
        l.set_visible(!looking && !working);
        w.set_visible(looking);
        a.set_visible(!s.updates.borrow().is_empty() && !working);
        st.set_visible(working);
        pb.set_visible(working);
        if let State::Busy(p) = busy {
            pb.set_fraction(p.unwrap_or(0.0));
        }
    });
    let s = shop.clone();
    let fill = move || {
        clear(&to);
        let all = s.updates.borrow().clone();
        if all.is_empty() {
            let p = adw::StatusPage::builder().vexpand(true).build();
            if s.checking.get() || s.loading.get() {
                p.set_title("Looking for Updates");
            } else {
                p.set_icon_name(Some("object-select-symbolic"));
                p.set_title("Everything Is Up to Date");
            }
            to.append(&p);
            return;
        }
        let rows = list();
        for u in all.iter().filter(|u| u.app) {
            let app = s.app(&u.id);
            let new = app.as_ref().map(|a| a.version.clone()).unwrap_or_default();
            let old = s.installed(&u.id).map(|a| a.version).unwrap_or_default();
            let versions = match (old.as_str(), new.as_str()) {
                ("", "") => String::new(),
                (o, n) if o == n || o.is_empty() => n.into(),
                (o, "") => o.into(),
                (o, n) => format!("{o} → {n}"),
            };
            let under = [versions, if u.download > 0 { bytes(u.download) } else { String::new() }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
            let row = adw::ExpanderRow::builder().title(glib::markup_escape_text(&s.name(&u.id))).subtitle(glib::markup_escape_text(&under)).build();
            row.add_prefix(&icon(&s, &u.id));
            let g = Getter::new(&s.pages());
            g.set(&u.id);
            row.add_suffix(&g.widget);
            // what is new is read when somebody wants to know
            let (s2, id, open, filled) = (s.clone(), u.id.clone(), open.clone(), Cell::new(false));
            row.connect_expanded_notify(move |r| {
                if filled.replace(true) {
                    return;
                }
                let notes = s2.app(&id).and_then(|a| a.details(&s2.langs)?.releases.into_iter().next()).map(|r| r.notes).unwrap_or_default();
                let text = notes.iter().map(|b| match b { Block::Text(t) | Block::Item(t) => t.as_str() }).collect::<Vec<_>>().join("\n");
                let row = adw::ActionRow::builder().title(if text.is_empty() { "The developer does not say what is new" } else { &text }).title_lines(0).activatable(true).build();
                row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let (open, id) = (open.clone(), id.clone());
                row.connect_activated(move |_| open(&id));
                r.add_row(&row);
            });
            rows.append(&row);
        }
        if rows.first_child().is_some() {
            to.append(&rows);
        }
        let system: Vec<_> = all.iter().filter(|u| !u.app).collect();
        if !system.is_empty() {
            let rows = list();
            let row = adw::ExpanderRow::builder().title("Shared Parts").subtitle(format!("What apps run on · {}", bytes(system.iter().map(|u| u.download).sum()))).build();
            row.add_prefix(&gtk::Image::builder().icon_name("application-x-addon-symbolic").pixel_size(32).margin_start(8).margin_end(8).build());
            for u in system {
                row.add_row(&adw::ActionRow::builder().title(glib::markup_escape_text(&u.name)).subtitle(glib::markup_escape_text(&u.reference)).build());
            }
            rows.append(&row);
            to.append(&rows);
        }
    };
    top();
    fill();
    shop.watch(&b, move |n, _| {
        top();
        if n != News::Progress {
            fill();
        }
    });
    crate::discover::scroller(&b, 760)
}

/// Whether the network costs money by the byte.
pub fn metered() -> bool {
    gio::NetworkMonitor::default().is_network_metered()
}
