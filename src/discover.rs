//! The front page: today's app and the stories large, then shelves.

use crate::cards::{color, flow, label, shelf, tint};
use crate::catalog::App;
use crate::front::Story;
use crate::images;
use crate::shop::Shop;
use adw::prelude::*;
use gtk::{glib, pango};
use std::rc::Rc;
use std::sync::Arc;

/// Where the front page leads.
pub struct Hands {
    pub open: Rc<dyn Fn(&str)>,
    pub story: Rc<dyn Fn(&Story)>,
    /// a chart: its title and apps
    pub list: Rc<dyn Fn(&str, Vec<Arc<App>>)>,
}

fn card(kicker: &str, title: &str, summary: &str, side: &impl IsA<gtk::Widget>, press: impl Fn() + 'static) -> gtk::Button {
    let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).valign(gtk::Align::End).hexpand(true).build();
    let line = |t: &str, classes: &[&str], lines: i32| {
        let l = label(t, classes);
        l.set_wrap(true);
        l.set_lines(lines);
        l.set_ellipsize(pango::EllipsizeMode::End);
        l.set_visible(!t.is_empty());
        words.append(&l);
    };
    line(&kicker.to_uppercase(), &["caption-heading", "kicker"], 1);
    line(title, &["hero-title"], 2);
    line(summary, &["body"], 2);
    let row = gtk::Box::builder().spacing(18).build();
    row.append(&words);
    row.append(side);
    let b = gtk::Button::builder().child(&row).css_classes(["hero"]).hexpand(true).build();
    b.update_property(&[gtk::accessible::Property::Label(&format!("{kicker}: {title}. {summary}"))]);
    b.connect_clicked(move |_| press());
    b
}

fn app_card(a: &Arc<App>, open: &Rc<dyn Fn(&str)>) -> gtk::Button {
    let icon = gtk::Image::builder().valign(gtk::Align::Center).css_classes(["hero-icon", "big"]).build();
    images::icon(&icon, a.icon(128));
    let (id, open) = (a.id.clone(), open.clone());
    let b = card("App of the day", &a.name, &a.summary, &icon, move || open(&id));
    tint(&b, &color(a).unwrap_or("#3d3846".into()));
    b
}

fn story_card(shop: &Shop, s: &Story, open: &Rc<dyn Fn(&Story)>) -> gtk::Button {
    let icons = gtk::Grid::builder().row_spacing(10).column_spacing(10).valign(gtk::Align::Center).build();
    for (i, a) in shop.apps(&s.apps).iter().take(4).enumerate() {
        let icon = gtk::Image::builder().css_classes(["hero-icon", "small"]).build();
        images::icon(&icon, a.icon(128));
        icons.attach(&icon, i as i32 % 2, i as i32 / 2, 1, 1);
    }
    let (me, open) = (s.clone(), open.clone());
    let b = card(&s.kicker, &s.title, &s.summary, &icons, move || open(&me));
    tint(&b, if s.color.is_empty() { "#1c71d8" } else { &s.color });
    b
}

pub fn page(shop: &Rc<Shop>, hands: &Hands) -> gtk::Widget {
    let f = shop.front.borrow().clone();
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(30).css_classes(["page"]).build();

    let mut heroes: Vec<gtk::Button> = shop.app(&f.today).iter().map(|a| app_card(a, &hands.open)).collect();
    heroes.extend(f.stories.iter().filter(|s| !shop.apps(&s.apps).is_empty()).map(|s| story_card(shop, s, &hands.story)));
    if !heroes.is_empty() {
        let carousel = adw::Carousel::builder().spacing(12).allow_scroll_wheel(false).css_classes(["heroes"]).build();
        heroes.iter().for_each(|h| carousel.append(h));
        let n = heroes.len() as u32;
        let over = gtk::Overlay::builder().child(&carousel).build();
        for (icon, tip, step, side) in [("go-previous-symbolic", "Previous", n - 1, gtk::Align::Start), ("go-next-symbolic", "Next", 1, gtk::Align::End)] {
            let go = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["circular", "osd", "hero-go"]).halign(side).valign(gtk::Align::Center).margin_start(6).margin_end(6).visible(n > 1).build();
            let c = carousel.downgrade();
            go.connect_clicked(move |_| {
                if let Some(c) = c.upgrade() {
                    c.scroll_to(&c.nth_page((c.position().round() as u32 + step) % n), true);
                }
            });
            over.add_overlay(&go);
        }
        let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        top.append(&over);
        top.append(&adw::CarouselIndicatorDots::builder().carousel(&carousel).build());
        b.append(&top);
    }

    let mut any = !heroes.is_empty();
    for (title, apps) in [("Made for SplashOS", shop.ours()), ("Trending", shop.apps(&f.trending)), ("Most Popular", shop.apps(&f.popular)), ("New Here", shop.apps(&f.new))] {
        if !apps.is_empty() {
            any = true;
            let (list, all) = (hands.list.clone(), apps.clone());
            b.append(&shelf(shop, title, &apps, 6, hands.open.clone(), Some(Box::new(move || list(title, all.clone())))));
        }
    }
    if !any {
        // without the server there is still a catalogue
        let mut apps = shop.catalog.borrow().apps.clone();
        crate::grid::sort(shop, &mut apps, 2);
        let (list, all) = (hands.list.clone(), apps.clone());
        b.append(&shelf(shop, "Recently Updated", &apps, 18, hands.open.clone(), Some(Box::new(move || list("Recently Updated", all.clone())))));
    }
    scroller(&b, 1080)
}

pub fn scroller(child: &impl IsA<gtk::Widget>, width: i32) -> gtk::Widget {
    let clamp = adw::Clamp::builder().maximum_size(width).tightening_threshold(width - 200).child(child).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).vexpand(true).build().upcast()
}

pub fn story(shop: &Rc<Shop>, s: &Story, open: Rc<dyn Fn(&str)>) -> gtk::Widget {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).css_classes(["page"]).build();
    let head = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["story-head"]).build();
    for (t, c) in [(s.kicker.to_uppercase(), &["caption-heading", "kicker"][..]), (s.title.clone(), &["hero-title"]), (s.summary.clone(), &["body"])] {
        let l = label(&t, c);
        l.set_wrap(true);
        l.set_visible(!t.is_empty());
        head.append(&l);
    }
    tint(&head, if s.color.is_empty() { "#1c71d8" } else { &s.color });
    b.append(&head);
    if !s.text.is_empty() {
        b.append(&gtk::Label::builder().label(&s.text).wrap(true).xalign(0.0).css_classes(["story-text"]).build());
    }
    b.append(&flow(shop, &shop.apps(&s.apps), open));
    scroller(&b, 860)
}

/// Before there is a catalogue, or when there cannot be one.
pub fn waiting(shop: &Rc<Shop>) -> gtk::Widget {
    if shop.loading.get() {
        let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).vexpand(true).build();
        b.append(&gtk::Spinner::builder().spinning(true).width_request(48).height_request(48).halign(gtk::Align::Center).build());
        b.append(&gtk::Label::builder().label("Getting the list of apps").css_classes(["dim-label"]).build());
        return b.upcast();
    }
    let why = shop.wrong.borrow().clone().unwrap_or("There is no list of apps".into());
    let again = gtk::Button::builder().label("Try Again").css_classes(["pill", "suggested-action"]).halign(gtk::Align::Center).build();
    let s = shop.clone();
    again.connect_clicked(move |_| s.check());
    adw::StatusPage::builder().icon_name("network-offline-symbolic").title("No Apps to Show").description(glib::markup_escape_text(&why)).child(&again).vexpand(true).build().upcast()
}
