//! What an app looks like in a list: its icon, two lines and its button.

use crate::catalog::{App, Kind};
use crate::images;
use crate::shop::{News, Shop, State};
use adw::prelude::*;
use gtk::{gdk, pango};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::f64::consts::PI;
use std::rc::Rc;
use std::sync::Arc;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).css_classes(classes.iter().map(|c| c.to_string()).collect::<Vec<_>>()).build()
}

/// The button of one app: Get, a ring while it works, Open.
pub struct Getter {
    pub widget: gtk::Stack,
    pub button: gtk::Button,
    pub stop: gtk::Button,
    ring: gtk::DrawingArea,
    part: Rc<Cell<Option<f64>>>,
    id: RefCell<String>,
    shop: Rc<Shop>,
}

impl Getter {
    pub fn new(shop: &Rc<Shop>) -> Rc<Getter> {
        let button = gtk::Button::builder().css_classes(["pill-small"]).valign(gtk::Align::Center).halign(gtk::Align::End).build();
        let part: Rc<Cell<Option<f64>>> = Rc::default();
        let ring = gtk::DrawingArea::builder().content_width(30).content_height(30).build();
        let p = part.clone();
        ring.set_draw_func(move |w, c, width, height| {
            let (x, y, r) = (width as f64 / 2.0, height as f64 / 2.0, width.min(height) as f64 / 2.0 - 2.0);
            let color = w.color();
            let set = |a: f32| c.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, (color.alpha() * a) as f64);
            c.set_line_width(3.0);
            set(0.2);
            c.arc(x, y, r, 0.0, 2.0 * PI);
            let _ = c.stroke();
            set(1.0);
            c.arc(x, y, r, -PI / 2.0, -PI / 2.0 + 2.0 * PI * p.get().unwrap_or(0.0));
            let _ = c.stroke();
        });
        let inside = gtk::Overlay::builder().child(&ring).build();
        inside.add_overlay(&gtk::Image::builder().icon_name("media-playback-stop-symbolic").pixel_size(12).halign(gtk::Align::Center).valign(gtk::Align::Center).build());
        let stop = gtk::Button::builder().child(&inside).css_classes(["flat", "circular", "ring"]).tooltip_text("Stop").valign(gtk::Align::Center).halign(gtk::Align::End).build();
        let widget = gtk::Stack::builder().hhomogeneous(false).transition_type(gtk::StackTransitionType::Crossfade).valign(gtk::Align::Center).build();
        widget.add_child(&button);
        widget.add_child(&stop);
        let g = Rc::new(Getter { widget, button, stop, ring, part, id: RefCell::default(), shop: shop.clone() });
        for b in [&g.button, &g.stop] {
            let me = Rc::downgrade(&g);
            b.connect_clicked(move |_| {
                if let Some(g) = me.upgrade() {
                    let id = g.id.borrow().clone();
                    g.shop.press(&id);
                }
            });
        }
        // the widget keeps it, and the shop asks the widget
        let me = g.clone();
        shop.watch(&g.widget, move |_, id| {
            if id.is_empty() || *me.id.borrow() == id {
                me.show();
            }
        });
        g
    }

    pub fn set(&self, id: &str) {
        self.id.replace(id.into());
        self.show();
    }

    fn show(&self) {
        let id = self.id.borrow().clone();
        if id.is_empty() {
            return;
        }
        let state = self.shop.state(&id);
        if let State::Busy(p) = state {
            self.part.set(p);
            self.ring.queue_draw();
            self.stop.set_tooltip_text(Some(&match p {
                Some(p) => format!("{} % – Stop", (p * 100.0) as i32),
                None => "Waiting – Stop".into(),
            }));
            self.widget.set_visible_child(&self.stop);
            return;
        }
        self.button.set_label(match state {
            State::Update => "Update",
            State::Open => "Open",
            _ => "Get",
        });
        let name = self.shop.app(&id).map(|a| a.name.clone()).unwrap_or_default();
        self.button.update_property(&[gtk::accessible::Property::Label(&format!("{} {name}", self.button.label().unwrap_or_default()))]);
        self.widget.set_visible_child(&self.button);
    }
}

/// An app in a grid. The grid uses it again for another one.
pub struct Tile {
    pub widget: gtk::Box,
    icon: gtk::Image,
    name: gtk::Label,
    sign: gtk::Image,
    summary: gtk::Label,
    rating: gtk::Label,
    getter: Rc<Getter>,
    shop: Rc<Shop>,
}

impl Tile {
    pub fn new(shop: &Rc<Shop>) -> Rc<Tile> {
        let icon = gtk::Image::builder().pixel_size(64).build();
        let name = label("", &["heading"]);
        name.set_ellipsize(pango::EllipsizeMode::End);
        let sign = gtk::Image::builder().pixel_size(14).visible(false).build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&name);
        top.append(&sign);
        let summary = label("", &["dim-label", "caption"]);
        summary.set_ellipsize(pango::EllipsizeMode::End);
        summary.set_lines(2);
        summary.set_wrap(true);
        let rating = label("", &["dim-label", "caption", "numeric"]);
        let words = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).valign(gtk::Align::Center).build();
        words.append(&top);
        words.append(&summary);
        words.append(&rating);
        let getter = Getter::new(shop);
        let widget = gtk::Box::builder().spacing(12).css_classes(["tile"]).height_request(88).build();
        widget.append(&icon);
        widget.append(&words);
        widget.append(&getter.widget);
        Rc::new(Tile { widget, icon, name, sign, summary, rating, getter, shop: shop.clone() })
    }

    pub fn show(&self, a: &App) {
        images::icon(&self.icon, a.icon(64 * self.icon.scale_factor()));
        self.name.set_label(&a.name);
        self.summary.set_label(&a.summary);
        let (icon, tip) = sign(a);
        self.sign.set_visible(icon.is_some());
        self.sign.set_icon_name(icon);
        self.sign.set_tooltip_text(tip.as_deref());
        let r = self.shop.front.borrow().ratings.get(&a.id).copied();
        self.rating.set_visible(r.is_some());
        if let Some((stars, _)) = r {
            self.rating.set_label(&format!("★ {stars:.1}"));
        }
        self.getter.set(&a.id);
    }
}

/// What is said next to the name.
pub fn sign(a: &App) -> (Option<&'static str>, Option<String>) {
    match a.kind {
        Kind::Own => (Some("starred-symbolic"), Some("Made for SplashOS".into())),
        Kind::Changed => (Some("document-edit-symbolic"), Some(format!("Changed by SplashOS: {}", a.note))),
        Kind::Upstream if a.verified => (Some("object-select-symbolic"), Some("From its own developer".into())),
        _ => (None, None),
    }
}

/// A few apps under a title. "See All" when there are more.
pub fn shelf(shop: &Rc<Shop>, title: &str, apps: &[Arc<App>], most: usize, open: Rc<dyn Fn(&str)>, all: Option<Box<dyn Fn()>>) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let t = label(title, &["title-2"]);
    t.set_hexpand(true);
    t.set_margin_start(12);
    head.append(&t);
    if let Some(all) = all.filter(|_| apps.len() > most) {
        let more = gtk::Button::builder().label("See All").css_classes(["flat"]).build();
        more.update_property(&[gtk::accessible::Property::Label(&format!("See all of {title}"))]);
        more.connect_clicked(move |_| all());
        head.append(&more);
    }
    b.append(&head);
    b.append(&flow(shop, &apps[..apps.len().min(most)], open));
    b
}

/// Apps side by side, as many as fit. For a few; many are a grid.
pub fn flow(shop: &Rc<Shop>, apps: &[Arc<App>], open: Rc<dyn Fn(&str)>) -> gtk::FlowBox {
    let f = gtk::FlowBox::builder().homogeneous(true).min_children_per_line(1).max_children_per_line(3).selection_mode(gtk::SelectionMode::None).row_spacing(0).column_spacing(6).css_classes(["shelf"]).build();
    let ids: Vec<String> = apps.iter().map(|a| a.id.clone()).collect();
    for a in apps {
        let t = Tile::new(shop);
        t.widget.set_width_request(250);
        t.show(a);
        f.insert(&t.widget, -1);
        if let Some(c) = t.widget.parent() {
            c.update_property(&[gtk::accessible::Property::Label(&format!("{}: {}", a.name, a.summary))]);
        }
    }
    f.connect_child_activated(move |_, c| {
        if let Some(id) = ids.get(c.index() as usize) {
            open(id);
        }
    });
    f
}

thread_local! {
    static TINTS: RefCell<HashSet<String>> = RefCell::default();
}

/// Paints a widget in a colour of the app's, with words that can be read on it.
pub fn tint(w: &impl IsA<gtk::Widget>, color: &str) {
    let Ok(c) = gdk::RGBA::parse(color) else { return };
    let class = format!("tint-{}", color.trim_start_matches('#').to_lowercase());
    if !class[5..].bytes().all(|b| b.is_ascii_hexdigit()) {
        return;
    }
    if TINTS.with_borrow_mut(|t| t.insert(class.clone())) {
        let text = if light(&c) { "rgb(0 0 0 / 0.85)" } else { "white" };
        crate::ui::style(&format!(".{class} {{ background: linear-gradient(135deg, color-mix(in srgb, {color} 88%, white), {color} 45%, color-mix(in srgb, {color} 82%, black)); color: {text}; }}"));
    }
    w.as_ref().add_css_class(&class);
}

fn light(c: &gdk::RGBA) -> bool {
    let l = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(c.red()) + 0.7152 * l(c.green()) + 0.0722 * l(c.blue()) > 0.36
}

/// The app's colour for how the desktop looks now.
pub fn color(a: &App) -> Option<String> {
    let dark = adw::StyleManager::default().is_dark();
    let [l, d] = &a.colors;
    if dark { d.clone().or(l.clone()) } else { l.clone().or(d.clone()) }
}

/// Runs when what is here changes, not at every percent.
pub fn on_local(shop: &Shop, w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    shop.watch(w, move |n, _| {
        if n != News::Progress {
            f();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable() {
        for (c, l) in [("#ffffff", true), ("#ffcc00", true), ("#1c71d8", false), ("#000000", false)] {
            assert_eq!(light(&gdk::RGBA::parse(c).unwrap()), l, "{c}");
        }
    }
}
