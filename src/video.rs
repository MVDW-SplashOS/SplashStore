//! Videos of an app: where they are, and what plays them. Nothing of a video
//! is fetched before somebody presses play, only its picture.

use crate::images;
use crate::mpv::{self, Event, Mpv};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::process::{Command, Stdio};
use std::rc::{Rc, Weak};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Video {
    /// a file, or a page of YouTube
    pub url: String,
    pub caption: String,
    /// pictures of it, the best first
    pub posters: Vec<String>,
}

impl Video {
    /// None for what is not an address of the web.
    pub fn new(url: &str, caption: &str) -> Option<Video> {
        let url = url.trim();
        if !["https://", "http://", "file://"].iter().any(|s| url.starts_with(s)) || url.contains(char::is_whitespace) {
            return None;
        }
        let posters = youtube(url).map(|id| ["maxresdefault", "hqdefault"].map(|n| format!("https://i.ytimg.com/vi/{id}/{n}.jpg")).to_vec()).unwrap_or_default();
        Some(Video { url: url.into(), caption: caption.into(), posters })
    }
}

/// The video an address of YouTube is about.
fn youtube(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtu.be" => path,
        "youtube.com" | "youtube-nocookie.com" => match path.split_once("watch?") {
            Some((_, q)) => q.split('&').find_map(|p| p.strip_prefix("v="))?,
            None => path.strip_prefix("embed/").or(path.strip_prefix("shorts/"))?,
        },
        _ => return None,
    };
    let id = id.split(['?', '&', '#', '/']).next()?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))).then(|| id.to_string())
}

/// What mpv can open: the picture, and the sound when that is apart. The
/// quick way finds a small video in seconds, the other a sharp one later.
fn addresses(url: &str, quick: bool) -> Result<Vec<String>, String> {
    let mut c = Command::new("yt-dlp");
    c.args(["-g", "--no-playlist", "--no-warnings", "--socket-timeout", "15"]);
    if quick {
        c.args(["--extractor-args", "youtube:player_client=android_vr", "-f", "b[height<=?480]/b"]);
    } else {
        c.args(["-f", "bv*[height<=?720]+ba/b[height<=?720]/b"]);
    }
    let out = c.arg("--").arg(url).stdin(Stdio::null()).output().map_err(|e| format!("yt-dlp: {e}"))?;
    let found: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with("https://")).map(String::from).collect();
    if found.is_empty() {
        Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("yt-dlp found nothing").into())
    } else {
        Ok(found)
    }
}

fn time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A round sign over a picture: this one moves.
pub fn badge(size: i32) -> gtk::Image {
    gtk::Image::builder().icon_name("media-playback-start-symbolic").pixel_size(size).css_classes(["play-badge"]).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build()
}

/// One video with its buttons. It is its picture until it is played, and
/// again when it is over or no longer on screen.
pub struct Player {
    video: Video,
    mpv: RefCell<Option<Rc<Mpv>>>,
    /// counts what was started: an answer for an earlier one is late
    turn: Cell<u32>,
    /// how many addresses are still being looked for
    asked: Cell<u32>,
    stack: gtk::Stack,
    screen: adw::Bin,
    start: gtk::Button,
    wait: gtk::Spinner,
    wrong: gtk::Label,
    bar: gtk::Revealer,
    play: gtk::Button,
    mute: gtk::Button,
    at: gtk::Scale,
    clock: gtk::Label,
    length: Cell<f64>,
    hide: RefCell<Option<glib::SourceId>>,
}

impl Player {
    pub fn new(video: &Video) -> (gtk::Widget, Rc<Player>) {
        let poster = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).alternative_text(&video.caption).hexpand(true).vexpand(true).build();
        let all = video.posters.clone();
        images::first(&poster, move || all, |_| ());
        let screen = adw::Bin::builder().hexpand(true).vexpand(true).build();
        let stack = gtk::Stack::builder().css_classes(["film"]).overflow(gtk::Overflow::Hidden).build();
        stack.add_named(&poster, Some("poster"));
        stack.add_named(&screen, Some("film"));

        let button = |icon: &str, tip: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
        let (play, mute) = (button("media-playback-pause-symbolic", "Pause"), button("audio-volume-high-symbolic", "Mute"));
        let web = button("adw-external-link-symbolic", "Open in the Browser");
        let at = gtk::Scale::builder().adjustment(&gtk::Adjustment::new(0.0, 0.0, 1.0, 5.0, 10.0, 0.0)).draw_value(false).hexpand(true).build();
        at.update_property(&[gtk::accessible::Property::Label("Position")]);
        let clock = gtk::Label::builder().css_classes(["numeric", "caption"]).build();
        let controls = gtk::Box::builder().spacing(6).css_classes(["osd", "film-bar"]).build();
        controls.append(&play);
        controls.append(&at);
        controls.append(&clock);
        controls.append(&mute);
        controls.append(&web);
        let bar = gtk::Revealer::builder().child(&controls).transition_type(gtk::RevealerTransitionType::Crossfade).valign(gtk::Align::End).build();

        let start = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text("Play").css_classes(["circular", "osd", "film-start"]).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let wait = gtk::Spinner::builder().spinning(true).visible(false).width_request(48).height_request(48).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build();
        let wrong = gtk::Label::builder().visible(false).wrap(true).justify(gtk::Justification::Center).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(72).css_classes(["osd", "film-wrong"]).build();
        let widget = gtk::Overlay::builder().child(&stack).hexpand(true).vexpand(true).build();
        widget.add_overlay(&wrong);
        widget.add_overlay(&bar);
        widget.add_overlay(&start);
        widget.add_overlay(&wait);

        let p = Rc::new(Player { video: video.clone(), mpv: RefCell::default(), turn: Cell::new(0), asked: Cell::new(0), stack, screen, start, wait, wrong, bar, play, mute, at, clock, length: Cell::new(0.0), hide: RefCell::default() });
        let on = |b: &gtk::Button, f: fn(&Rc<Player>)| {
            let me = Rc::downgrade(&p);
            b.connect_clicked(move |_| {
                if let Some(p) = me.upgrade() {
                    f(&p);
                }
            });
        };
        on(&p.start, |p| p.start());
        on(&p.play, |p| p.toggle());
        on(&p.mute, |p| p.with(|m| m.set("mute", if m.get("mute") == true { "no" } else { "yes" })));
        let url = video.url.clone();
        web.connect_clicked(move |b| {
            let w = b.root().and_downcast::<gtk::Window>();
            gtk::UriLauncher::new(&url).launch(w.as_ref(), gio::Cancellable::NONE, |_| ());
        });
        let me = Rc::downgrade(&p);
        p.at.connect_change_value(move |_, _, to| {
            if let Some(p) = me.upgrade() {
                p.with(|m| m.command(&["seek", &format!("{:.2}", to.clamp(0.0, p.length.get())), "absolute"]));
            }
            glib::Propagation::Proceed
        });
        let click = gtk::GestureClick::new();
        let me = Rc::downgrade(&p);
        click.connect_released(move |_, _, _, _| {
            if let Some(p) = me.upgrade() {
                p.toggle();
            }
        });
        p.screen.add_controller(click);
        let motion = gtk::EventControllerMotion::new();
        let me = Rc::downgrade(&p);
        let last = Cell::new((0.0, 0.0));
        motion.connect_motion(move |_, x, y| {
            // GTK tells of motion too when only the picture changed
            if let Some(p) = me.upgrade().filter(|_| last.replace((x, y)) != (x, y)) {
                p.controls();
            }
        });
        widget.add_controller(motion);
        // this one keeps it, for as long as the widget is there
        let me = p.clone();
        widget.connect_unmap(move |_| me.stop());
        (widget.upcast(), p)
    }

    fn with(&self, f: impl FnOnce(&Mpv)) {
        let m = self.mpv.borrow().clone();
        if let Some(m) = m {
            f(&m);
        }
    }

    pub fn playing(&self) -> bool {
        self.mpv.borrow().as_ref().is_some_and(|m| m.number("time-pos") > 0.0)
    }

    pub fn failed(&self) -> bool {
        self.wrong.is_visible()
    }

    pub fn pause(self: &Rc<Self>, on: bool) {
        self.with(|m| m.set("pause", if on { "yes" } else { "no" }));
        self.controls();
    }

    /// Starts, pauses, or goes on.
    pub fn toggle(self: &Rc<Self>) {
        let now = self.mpv.borrow().as_ref().map(|m| m.get("pause") == true);
        match now {
            Some(paused) => self.pause(!paused),
            None => self.start(),
        }
    }

    pub fn start(self: &Rc<Self>) {
        if self.mpv.borrow().is_some() {
            return;
        }
        self.wrong.set_visible(false);
        self.start.set_visible(false);
        self.wait.set_visible(true);
        // hwdec: only where it is known to work
        let m = match Mpv::new(&[("vo", "libmpv"), ("hwdec", "auto-safe"), ("ytdl", "no"), ("idle", "yes"), ("audio-fallback-to-null", "yes"), ("audio-client-name", "Store"), ("network-timeout", "20"), ("user-agent", "Mozilla/5.0"), ("cache-secs", "60"), ("load-scripts", "no")]) {
            Ok(m) => m,
            Err(e) => return self.fail(&e),
        };
        m.observe(&["pause", "mute", "duration", "time-pos"]);
        let me = Rc::downgrade(self);
        m.listen(move |e| {
            if let Some(p) = me.upgrade() {
                p.heard(e);
            }
        });
        self.screen.set_child(Some(&area(&m)));
        self.mpv.replace(Some(m));
        // it only draws where it is seen
        self.stack.set_visible_child_name("film");
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        if youtube(&self.video.url).is_none() {
            return self.load(&[self.video.url.clone()]);
        }
        self.asked.set(2);
        for quick in [true, false] {
            let (me, url) = (Rc::downgrade(self), self.video.url.clone());
            glib::spawn_future_local(async move {
                let found = gio::spawn_blocking(move || addresses(&url, quick)).await;
                let Some(p) = me.upgrade().filter(|p| p.turn.get() == turn) else { return };
                p.asked.set(p.asked.get() - 1);
                match found {
                    // the small one is too late when the sharp one plays
                    Ok(Ok(f)) if !quick || p.asked.get() == 1 => p.load(&f),
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => p.lost(&e),
                    Err(_) => p.lost("yt-dlp stopped"),
                }
            });
        }
    }

    fn load(&self, from: &[String]) {
        self.with(|m| {
            // a sharper one goes on where the first was
            m.set("start", &format!("{:.2}", m.number("time-pos")));
            for sound in &from[1..] {
                m.command(&["change-list", "audio-files", "append", sound]);
            }
            m.command(&["loadfile", &from[0], "replace"]);
        });
    }

    /// One way did not work; that is only bad when it was the last.
    fn lost(&self, why: &str) {
        if self.asked.get() == 0 && !self.playing() {
            self.fail(why);
        }
    }

    fn fail(&self, why: &str) {
        eprintln!("splash-store: {}: {why}", self.video.url);
        self.stop();
        self.wrong.set_label("This video does not play now");
        self.wrong.set_visible(true);
        // the way to the browser is still there
        self.bar.set_reveal_child(true);
    }

    fn heard(self: &Rc<Self>, e: Event) {
        match e {
            Event::Restart => {
                self.wait.set_visible(false);
                self.controls();
            }
            Event::End(None) => self.stop(),
            Event::End(Some(why)) => self.lost(&why),
            Event::Property(name, v) => match name.as_str() {
                "pause" => {
                    let on = v == true;
                    self.play.set_icon_name(if on { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" });
                    self.play.set_tooltip_text(Some(if on { "Play" } else { "Pause" }));
                }
                "mute" => {
                    let on = v == true;
                    self.mute.set_icon_name(if on { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" });
                    self.mute.set_tooltip_text(Some(if on { "Sound On" } else { "Mute" }));
                }
                "duration" => {
                    if let Some(d) = v.as_f64().filter(|d| *d > 0.0) {
                        self.length.set(d);
                        self.at.set_range(0.0, d);
                    }
                }
                "time-pos" => {
                    if let Some(t) = v.as_f64() {
                        self.at.set_value(t);
                        self.clock.set_label(&format!("{} / {}", time(t), time(self.length.get())));
                    }
                }
                _ => {}
            },
        }
    }

    /// Shows the buttons, and takes them away when nothing happens.
    fn controls(self: &Rc<Self>) {
        self.bar.set_reveal_child(self.mpv.borrow().is_some() || self.failed());
        if let Some(h) = self.hide.take() {
            h.remove();
        }
        let me: Weak<Player> = Rc::downgrade(self);
        self.hide.replace(Some(glib::timeout_add_seconds_local_once(3, move || {
            let Some(p) = me.upgrade() else { return };
            p.hide.take();
            let mut paused = false;
            p.with(|m| paused = m.get("pause") == true);
            let in_use = p.bar.child().is_some_and(|c| c.state_flags().intersects(gtk::StateFlags::PRELIGHT | gtk::StateFlags::FOCUS_WITHIN));
            if !paused && !in_use && !p.failed() {
                p.bar.set_reveal_child(false);
            }
        })));
    }

    /// Back to the picture.
    pub fn stop(&self) {
        self.turn.set(self.turn.get() + 1);
        self.asked.set(0);
        if let Some(h) = self.hide.take() {
            h.remove();
        }
        self.stack.set_visible_child_name("poster");
        self.screen.set_child(gtk::Widget::NONE);
        // not from inside its own event
        if let Some(m) = self.mpv.take() {
            m.set("pause", "yes");
            glib::idle_add_local_once(move || drop(m));
        }
        self.wait.set_visible(false);
        self.bar.set_reveal_child(false);
        self.start.set_visible(true);
    }
}

/// mpv draws into a GtkGLArea.
fn area(mpv: &Rc<Mpv>) -> gtk::GLArea {
    let area = gtk::GLArea::builder().hexpand(true).vexpand(true).auto_render(false).has_depth_buffer(false).build();
    let m = mpv.clone();
    area.connect_realize(move |a| {
        a.make_current();
        if let Some(e) = a.error() {
            return eprintln!("splash-store: no OpenGL: {e}");
        }
        // mpv's sharp scaling draws black or a grid on Mesa's CPU renderer
        // (virtual machines), and is slow there
        if ["llvmpipe", "softpipe", "swrast"].iter().any(|n| mpv::renderer().contains(n)) {
            for o in ["scale", "cscale", "dscale"] {
                m.set(o, "bilinear");
            }
        }
        let weak = a.downgrade();
        let redraw = move || {
            if let Some(a) = weak.upgrade() {
                a.queue_render();
            }
        };
        if let Err(e) = m.start_drawing(wayland(&a.display()), redraw) {
            eprintln!("splash-store: mpv cannot draw: {e}");
        }
    });
    let m = mpv.clone();
    area.connect_unrealize(move |a| {
        a.make_current();
        m.stop_drawing();
    });
    let m = mpv.clone();
    area.connect_render(move |a, _| {
        let s = a.scale_factor();
        m.draw(a.width() * s, a.height() * s);
        glib::Propagation::Stop
    });
    area.connect_resize(|a, _, _| a.queue_render());
    area
}

/// The wl_display, null on X11.
fn wayland(display: &gdk::Display) -> glib::ffi::gpointer {
    if display.type_().name() != "GdkWaylandDisplay" {
        return std::ptr::null_mut();
    }
    type Get = unsafe extern "C" fn(*mut gdk::ffi::GdkDisplay) -> glib::ffi::gpointer;
    unsafe {
        let f = libc::dlsym(libc::RTLD_DEFAULT, c"gdk_wayland_display_get_wl_display".as_ptr());
        if f.is_null() { f } else { std::mem::transmute::<*mut libc::c_void, Get>(f)(display.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos() {
        for u in ["https://www.youtube.com/watch?v=gqfLYIJMv7I", "https://www.youtube.com/watch?list=x&v=gqfLYIJMv7I", "https://youtu.be/gqfLYIJMv7I?t=3", "https://www.youtube.com/embed/gqfLYIJMv7I"] {
            assert_eq!(Video::new(u, "").unwrap().posters[0], "https://i.ytimg.com/vi/gqfLYIJMv7I/maxresdefault.jpg", "{u}");
        }
        assert!(Video::new(" https://example.org/a.webm\n", "x").unwrap().posters.is_empty());
        for u in ["https://www.youtube.com/watch?v=../../a", "https://example.org/watch?v=gqfLYIJMv7I"] {
            assert!(Video::new(u, "").unwrap().posters.is_empty());
        }
        for u in ["", "javascript:x", "/etc/passwd", "https://a b", "--exec=x"] {
            assert!(Video::new(u, "").is_none(), "{u}");
        }
    }

    #[test]
    fn times() {
        assert_eq!([0.0, 65.9, 3725.0, -1.0].map(time), ["0:00", "1:05", "1:02:05", "0:00"]);
    }
}
