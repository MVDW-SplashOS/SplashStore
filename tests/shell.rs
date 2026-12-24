//! What the shell does with the Store: the program itself, started for one
//! wish as the menu of an icon does, with a real flatpak. No window is opened,
//! so whatever goes wrong has to come as a notification.

mod common;
use common::*;
use splash_store::place;
use std::cell::RefCell;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const NOTIFICATIONS: &str = r#"<node><interface name="org.freedesktop.Notifications">
  <method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
  <method name="GetCapabilities"><arg type="as" direction="out"/></method>
  <method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
  <method name="CloseNotification"><arg type="u" direction="in"/></method>
</interface></node>"#;

/// The shell's side of the bus.
struct Shell {
    said: Rc<RefCell<Vec<String>>>,
    heard: Rc<RefCell<Vec<(String, f64)>>>,
    _bus: gio::DBusConnection,
}

impl Shell {
    fn new() -> Shell {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
        let (said, heard): (Rc<RefCell<Vec<String>>>, Rc<RefCell<Vec<(String, f64)>>>) = Default::default();
        let h = heard.clone();
        #[allow(deprecated)]
        bus.signal_subscribe(None, Some("com.splashos.Store.Installing"), None, None, None, gio::DBusSignalFlags::NONE, move |_, _, _, _, _, v| h.borrow_mut().push(v.get().unwrap()));
        let node = gio::DBusNodeInfo::for_xml(NOTIFICATIONS).unwrap();
        let s = said.clone();
        bus.register_object("/org/freedesktop/Notifications", &node.lookup_interface("org.freedesktop.Notifications").unwrap())
            .method_call(move |_, _, _, _, method, args, call| match method {
                "Notify" => {
                    s.borrow_mut().push(format!("{}: {}", args.child_value(3).str().unwrap(), args.child_value(4).str().unwrap()));
                    call.return_value(Some(&(1u32,).to_variant()));
                }
                "GetCapabilities" => call.return_value(Some(&(vec!["body"],).to_variant())),
                "GetServerInformation" => call.return_value(Some(&("test", "test", "1", "1.2").to_variant())),
                _ => call.return_value(None),
            })
            .build()
            .unwrap();
        let _ = gio::bus_own_name_on_connection(&bus, "org.freedesktop.Notifications", gio::BusNameOwnerFlags::NONE, |_, _| (), |_, _| ());
        Shell { said, heard, _bus: bus }
    }

    /// The last thing said since the last time.
    fn told(&self) -> String {
        self.said.borrow_mut().drain(..).next_back().unwrap_or_default()
    }

    /// How far an app came, since the last time.
    fn parts(&self, id: &str) -> Vec<f64> {
        self.heard.borrow_mut().drain(..).filter(|h| h.0 == id).map(|h| h.1).collect()
    }
}

fn start(arg: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_splash-store")).arg(arg).stdin(Stdio::null()).spawn().unwrap()
}

/// Until it is done, and whether it says that it went well.
#[track_caller]
fn finish(mut c: Child) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(s) = c.try_wait().unwrap() {
            // what it said last is still under way
            settle(100);
            return s.success();
        }
        if Instant::now() > end {
            let _ = c.kill();
            panic!("the Store goes on without a window");
        }
        settle(20);
    }
}

#[track_caller]
fn store(what: &str, id: &str) -> bool {
    finish(start(&format!("--{what}={id}")))
}

/// The icon of an app that is away.
fn icon(id: &str) -> Option<gio::DesktopAppInfo> {
    gio::DesktopAppInfo::from_filename(place::offloaded().join(format!("applications/{id}.desktop")))
}

fn nothing_kept() -> bool {
    let empty = |d: &str| std::fs::read_dir(place::offloaded().join(d)).into_iter().flatten().next().is_none();
    empty("applications") && empty("icons")
}

fn main() {
    let stage = Stage::new();
    // icons run it by its name
    let bin = std::path::Path::new(env!("CARGO_BIN_EXE_splash-store")).parent().unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
    // flatpak has it, the catalogue does not
    stage.build("app", "org.example.Secret", "1", "", 1000);
    for id in ["Paint", "Chess", "Secret"] {
        run("flatpak", &["--user", "install", "-y", "splashos", &format!("org.example.{id}")]);
    }
    let shell = Shell::new();

    back_and_forth(&shell, &stage);
    not_possible(&shell, &stage);
    twice(&shell, &stage);
    lost_connection(&shell, &stage);
    an_older_store(&stage);
    println!("ok");
}

fn back_and_forth(shell: &Shell, stage: &Stage) {
    let id = "org.example.Paint";
    let data = stage.dir.join(format!("home/.var/app/{id}/data"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("drawing"), "x").unwrap();
    assert!(store("offload", id));
    assert_eq!((stage.version(id), shell.told()), (None, String::new()));
    let i = icon(id).expect("its icon");
    assert_eq!(i.string("X-SplashOS-State").unwrap(), "offloaded");
    let picture = i.string("Icon").unwrap();
    assert!(std::path::Path::new(picture.as_str()).exists(), "{picture}");
    assert!(data.join("drawing").exists());

    // the icon brings it back
    let line = i.commandline().unwrap().display().to_string();
    let words: Vec<&str> = line.split(' ').collect();
    shell.parts(id);
    assert!(finish(Command::new(words[0]).args(&words[1..]).spawn().unwrap()));
    assert_eq!((stage.version(id).as_deref(), shell.told()), (Some("1"), String::new()));
    assert!(nothing_kept() && data.join("drawing").exists());
    let parts = shell.parts(id);
    assert_eq!((parts[0], parts[parts.len() - 1]), (place::WAITS, place::OVER));
    // nothing to bring back any more
    assert!(store("restore", id));
}

fn not_possible(shell: &Shell, stage: &Stage) {
    // it could not come back
    let id = "org.example.Secret";
    store("offload", id);
    let told = shell.told();
    assert!(told.contains("could not bring it back"), "{told}");
    assert!(stage.version(id).is_some() && nothing_kept());
    // not here at all
    store("offload", "org.example.Write");
    let told = shell.told();
    assert!(told.contains("not installed"), "{told}");
}

fn twice(shell: &Shell, stage: &Stage) {
    // an impatient hand
    let id = "org.example.Chess";
    let all = [start(&format!("--offload={id}")), start(&format!("--offload={id}"))];
    assert!(all.map(finish).iter().all(|ok| *ok));
    assert_eq!((stage.version(id), shell.told()), (None, String::new()));
    assert!(icon(id).is_some());
    // when it is away already
    assert!(store("offload", id));
    assert!(icon(id).is_some());
    shell.told();
}

fn lost_connection(shell: &Shell, stage: &Stage) {
    let id = "org.example.Chess";
    let away = stage.dir.join("elsewhere");
    std::fs::rename(&stage.repo, &away).unwrap();
    store("restore", id);
    let told = shell.told();
    assert!(told.contains("Chess") && told.contains("did not work"), "{told}");
    assert!(stage.version(id).is_none() && icon(id).is_some(), "it can be tried again");
    assert_eq!(shell.parts(id).last(), Some(&place::OVER));
    std::fs::rename(&away, &stage.repo).unwrap();
    assert!(store("restore", id));
    assert!(stage.version(id).is_some() && nothing_kept());
}

/// One that is still open after an update of the system, and does not know
/// what is asked: that must not pass for done.
fn an_older_store(stage: &Stage) {
    let old = gio::Application::new(Some(splash_store::APP_ID), gio::ApplicationFlags::HANDLES_OPEN);
    old.register(gio::Cancellable::NONE).unwrap();
    assert!(!store("offload", "org.example.Paint"));
    assert!(stage.version("org.example.Paint").is_some());
}
