//! A flatpak repository of tiny apps, made here, and looking at widgets.
#![allow(dead_code)]

pub use adw::prelude::*;
pub use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn settle(ms: u64) {
    let ctx = glib::MainContext::default();
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        while ctx.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
pub fn until(why: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "never: {why}");
        settle(20);
    }
}

/// Everything of a type below a widget that can be seen.
pub fn every<T: IsA<gtk::Widget> + IsA<glib::Object>>(w: &impl IsA<gtk::Widget>) -> Vec<T> {
    let mut found = Vec::new();
    let mut c = w.as_ref().first_child();
    while let Some(x) = c {
        if x.is_visible() {
            found.extend(x.downcast_ref::<T>().cloned());
            found.extend(every::<T>(&x));
        }
        c = x.next_sibling();
    }
    found
}

pub fn says(w: &impl IsA<gtk::Widget>, text: &str) -> bool {
    every::<gtk::Label>(w).iter().any(|l| l.label().contains(text))
}

/// Presses the button with this label or tooltip.
#[track_caller]
pub fn click(w: &impl IsA<gtk::Widget>, text: &str) {
    let b = every::<gtk::Button>(w).into_iter().find(|b| b.is_mapped() && (b.label().is_some_and(|l| l.replace('_', "") == text) || b.tooltip_text().is_some_and(|t| t == text)));
    b.unwrap_or_else(|| panic!("no button {text}")).emit_clicked();
}

pub fn shot(w: &impl IsA<gtk::Widget>, name: &str) {
    if let Some(dir) = std::env::var_os("SPLASH_SHOTS") {
        settle(350);
        if !splash_store::ui::screenshot(w, &Path::new(&dir).join(format!("{name}.png"))) {
            eprintln!("no picture of {name}");
        }
    }
}

pub fn run(cmd: &str, args: &[&str]) {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).output().unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

pub struct Stage {
    pub dir: PathBuf,
    pub repo: PathBuf,
}

impl Stage {
    /// Everything of flatpak's and the Store's in a folder of its own. Before
    /// any thread is started.
    pub fn new() -> Stage {
        let dir = std::env::temp_dir().join(format!("splash-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (var, sub) in [("HOME", "home"), ("XDG_CONFIG_HOME", "home/.config"), ("XDG_CACHE_HOME", "home/.cache"), ("XDG_DATA_HOME", "home/.local/share"), ("FLATPAK_USER_DIR", "flatpak"), ("XDG_RUNTIME_DIR", "run")] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            std::env::set_var(var, dir.join(sub));
        }
        std::env::set_var("SPLASH_STORE_USER_ONLY", "1");
        std::env::set_var("LANG", "C.UTF-8");
        std::env::set_var("LANGUAGE", "");
        std::env::set_var("SPLASH_STORE_FRONT", format!("file://{}/front.json", dir.display()));
        std::env::set_var("SPLASH_STORE_REVIEWS", format!("file://{}/reviews.json", dir.display()));
        std::fs::write(dir.join("front.json"), FRONT.replace("@DIR@", &format!("file://{}", dir.display()))).unwrap();
        run("ffmpeg", &["-v", "error", "-f", "lavfi", "-i", "testsrc=s=320x180:d=3", "-f", "lavfi", "-i", "sine=d=3", "-c:v", "mpeg4", "-c:a", "aac", dir.join("film.mp4").to_str().unwrap()]);
        std::fs::write(dir.join("reviews.json"), REVIEWS).unwrap();
        std::fs::create_dir_all(dir.join("home/.config/splashos/settings")).unwrap();
        std::fs::write(dir.join("home/.config/splashos/settings/com.splashos.Store.json"), r#"{"scope": "user", "notify": false}"#).unwrap();
        let s = Stage { repo: dir.join("repo"), dir };
        s.build("runtime", "org.example.Platform", "1", "", 1000);
        for (id, rights) in [("org.example.Paint", "shared=network;\nfilesystems=home;\n"), ("org.example.Chess", ""), ("org.example.Write", "")] {
            s.build("app", id, "1", rights, 200_000);
        }
        s.build("runtime", "org.example.Paint.Brushes", "1", "", 1000);
        s.catalogue();
        run("flatpak", &["--user", "remote-add", "--no-gpg-verify", "splashos", &format!("file://{}", s.repo.display())]);
        s
    }

    pub fn build(&self, kind: &str, id: &str, version: &str, context: &str, size: usize) {
        let b = self.dir.join("build");
        let _ = std::fs::remove_dir_all(&b);
        let files = if kind == "app" { "files" } else { "usr" };
        std::fs::create_dir_all(b.join(files).join("share")).unwrap();
        std::fs::create_dir_all(b.join("files")).unwrap();
        std::fs::write(b.join(files).join("share/version"), version).unwrap();
        // does not compress: there is something to download
        let mut x = version.len() as u64 + id.len() as u64;
        let noise: Vec<u8> = (0..size).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as u8 }).collect();
        std::fs::write(b.join(files).join("share/data"), noise).unwrap();
        let group = if kind == "app" { "Application" } else { "Runtime" };
        let ext = if id == "org.example.Paint.Brushes" { "\n[ExtensionOf]\nref=app/org.example.Paint/x86_64/stable\n" } else { "" };
        std::fs::write(b.join("metadata"), format!("[{group}]\nname={id}\nruntime=org.example.Platform/x86_64/stable\nsdk=org.example.Platform/x86_64/stable\ncommand=true\n\n[Context]\n{context}{ext}")).unwrap();
        let mut args = vec!["build-export", "--no-update-summary", "--disable-sandbox"];
        if kind == "app" {
            std::fs::create_dir_all(b.join("export/share/applications")).unwrap();
            std::fs::write(b.join(format!("export/share/applications/{id}.desktop")), format!("[Desktop Entry]\nType=Application\nName={id}\nExec=true\n")).unwrap();
        } else {
            args.push("--runtime");
        }
        let (repo, build) = (self.repo.display().to_string(), b.display().to_string());
        args.extend([repo.as_str(), build.as_str(), "stable"]);
        run("flatpak", &args);
        run("flatpak", &["build-update-repo", "--no-update-appstream", &repo]);
    }

    /// Ours instead of the one flatpak would make.
    pub fn catalogue(&self) {
        let from = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/catalog");
        let to = self.dir.join("catalog");
        let _ = std::fs::remove_dir_all(&to);
        run("cp", &["-r", from, to.to_str().unwrap()]);
        let xml = std::fs::read_to_string(to.join("appstream.xml")).unwrap().replace("@DIR@", from);
        std::fs::write(to.join("appstream.xml"), xml).unwrap();
        let repo = format!("--repo={}", self.repo.display());
        run("ostree", &["commit", &repo, "--branch=appstream2/x86_64", "--owner-uid=0", "--owner-gid=0", "--no-xattrs", "--subject=x", &format!("--tree=dir={}", to.display())]);
        run("flatpak", &["build-update-repo", "--no-update-appstream", self.repo.to_str().unwrap()]);
    }

    pub fn version(&self, id: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(format!("flatpak/app/{id}/current/active/files/share/version"))).ok()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const FRONT: &str = r##"{"version":1,"today":"org.example.Paint","stories":[{"kicker":"Try it","title":"A Story","summary":"Two apps","text":"Why these two.","color":"#c01c28","banner":"catalog/shot.png","apps":["org.example.Chess","org.example.Write","not.here.X"]}],
"trending":["org.example.Chess","org.example.Paint"],"popular":["org.example.Write"],"new":["org.example.Term"],"videos":{"org.example.Paint":[{"url":"@DIR@/film.mp4","caption":"Three seconds"}],"org.example.Chess":[{"url":"@DIR@/nothing.webm"}]},"ratings":{"org.example.Paint":[4.4,120],"org.example.Chess":[5,1]}}"##;
const REVIEWS: &str = r#"[{"rating":100,"summary":"Lovely","description":"Paints well","user_display":"Ann","version":"2.0","date_created":1790000000},
{"rating":40,"summary":"Hm","description":"Too small for me","user_display":"Bob","version":"1.0","date_created":1780000000},
{"rating":80,"summary":"a","description":"b"},{"rating":80,"summary":"The fourth","description":"d"}]"#;
