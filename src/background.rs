//! `splash-store --updates`: started by a timer now and then. Updates what
//! can be updated, or tells about it.

use crate::{flatpak, mine, prefs, APP_ID};
use gtk::gio;
use gtk::prelude::*;

/// What it did, or could not do.
#[derive(Debug, PartialEq)]
pub enum Did {
    Nothing,
    Updated(Vec<String>),
    /// there are updates, for the user to decide
    Found(Vec<String>),
}

pub fn once(p: &prefs::Prefs, metered: bool) -> Did {
    if !p.automatic && !p.notify || metered {
        return Did::Nothing;
    }
    if let (_, Some(e)) = flatpak::refresh(3600) {
        glib::g_message!("splash-store", "{e}");
    }
    let found = flatpak::updates();
    let names = |all: &[flatpak::Update]| all.iter().filter(|u| u.app).map(|u| u.name.clone()).collect::<Vec<_>>();
    if found.is_empty() {
        return Did::Nothing;
    }
    if !p.automatic {
        let n = names(&found);
        return if n.is_empty() { Did::Nothing } else { Did::Found(n) };
    }
    let (send, events) = async_channel::unbounded();
    let jobs = flatpak::worker(send);
    let _ = jobs.send(flatpak::Job { key: flatpak::UPDATES.into(), work: flatpak::Work::Update(found.iter().map(|u| (u.user, u.reference.clone())).collect()), cancel: gio::Cancellable::new() });
    while let Ok(e) = events.recv_blocking() {
        match e {
            flatpak::Event::Failed(_, why) => {
                glib::g_warning!("splash-store", "{why}");
                break;
            }
            flatpak::Event::Done(k) | flatpak::Event::Cancelled(k) if k == flatpak::UPDATES => break,
            _ => {}
        }
    }
    // only what really is new now
    let left = flatpak::updates();
    let done: Vec<_> = found.iter().filter(|u| !left.iter().any(|l| l.reference == u.reference && l.user == u.user)).cloned().collect();
    if done.is_empty() { Did::Nothing } else { Did::Updated(names(&done)) }
}

pub fn words(did: &Did) -> Option<(String, String)> {
    let some = |names: &[String]| match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} others", rest.len()),
    };
    match did {
        Did::Updated(n) if !n.is_empty() => Some((if n.len() == 1 { "App Updated".into() } else { format!("{} Apps Updated", n.len()) }, some(n))),
        Did::Found(n) => Some((if n.len() == 1 { "Update Available".into() } else { format!("{} Updates Available", n.len()) }, some(n))),
        _ => None,
    }
}

pub fn run() -> glib::ExitCode {
    flatpak::QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
    let p = prefs::now();
    let did = once(&p, mine::metered());
    println!("{did:?}");
    if let Some((title, body)) = words(&did).filter(|_| p.notify) {
        let app = gio::Application::new(Some(APP_ID), gio::ApplicationFlags::NON_UNIQUE);
        if app.register(gio::Cancellable::NONE).is_ok() {
            let n = gio::Notification::new(&title);
            n.set_body(Some(&body));
            n.set_icon(&gio::ThemedIcon::new(APP_ID));
            n.set_default_action("app.updates");
            app.send_notification(Some("updates"), &n);
            if let Some(b) = app.dbus_connection() {
                let _ = b.flush_sync(gio::Cancellable::NONE);
            }
        }
    }
    glib::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says() {
        let n = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(words(&Did::Nothing), None);
        assert_eq!(words(&Did::Updated(vec![])), None);
        assert_eq!(words(&Did::Updated(n(&["A"]))).unwrap(), ("App Updated".into(), "A".into()));
        assert_eq!(words(&Did::Found(n(&["A", "B"]))).unwrap(), ("2 Updates Available".into(), "A and B".into()));
        assert_eq!(words(&Did::Found(n(&["A", "B", "C"]))).unwrap().1, "A, B and C");
        assert_eq!(words(&Did::Updated(n(&["A", "B", "C", "D"]))).unwrap().1, "A, B and 2 others");
    }

    #[test]
    fn leaves_it() {
        let p = prefs::Prefs { automatic: false, notify: false, for_user: true };
        assert_eq!(once(&p, false), Did::Nothing);
        assert_eq!(once(&prefs::Prefs { automatic: true, ..p }, true), Did::Nothing);
    }
}
