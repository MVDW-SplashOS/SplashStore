//! The front page and the ratings (one file on SplashOS's own server) and
//! what people wrote about an app (ODRS, shared with GNOME and KDE).

use crate::video::Video;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::io::Write;

const FRONT: &str = "https://usrpkg.splashos.com/store/front.json";
const REVIEWS: &str = "https://odrs.gnome.org/1.0/reviews/api/fetch";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Story {
    pub kicker: String,
    pub title: String,
    pub summary: String,
    pub text: String,
    pub color: String,
    /// the address of its picture, or nothing
    pub banner: String,
    pub apps: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Front {
    pub today: String,
    pub stories: Vec<Story>,
    pub trending: Vec<String>,
    pub popular: Vec<String>,
    pub new: Vec<String>,
    pub videos: HashMap<String, Vec<Video>>,
    /// average and how many
    pub ratings: HashMap<String, (f64, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Review {
    pub stars: u32,
    pub title: String,
    pub text: String,
    pub who: String,
    pub version: String,
    pub when: i64,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

fn address() -> String {
    std::env::var("SPLASH_STORE_FRONT").unwrap_or_else(|_| FRONT.into())
}

/// A picture beside the front page: `art/x.png`.
fn beside(from: &str, name: &str) -> String {
    match from.rsplit_once('/') {
        Some((folder, _)) if !name.is_empty() && !name.contains("..") && !name.contains(':') && !name.starts_with('/') => format!("{folder}/{name}"),
        _ => String::new(),
    }
}

pub fn parse(json: &str) -> Option<Front> {
    let from = address();
    let v: Value = serde_json::from_str(json).ok()?;
    v.is_object().then(|| Front {
        today: v["today"].as_str().unwrap_or("").into(),
        stories: v["stories"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                let t = |k: &str| s[k].as_str().unwrap_or("").to_string();
                Story { kicker: t("kicker"), title: t("title"), summary: t("summary"), text: t("text"), color: t("color"), banner: beside(&from, &t("banner")), apps: strings(&s["apps"]) }
            })
            .filter(|s| !s.title.is_empty() && !s.apps.is_empty())
            .collect(),
        trending: strings(&v["trending"]),
        popular: strings(&v["popular"]),
        new: strings(&v["new"]),
        videos: v["videos"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, all)| {
                let t = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
                (k.clone(), all.as_array().into_iter().flatten().filter_map(|x| Video::new(&t(x, "url"), &t(x, "caption"))).collect::<Vec<_>>())
            })
            .filter(|x| !x.1.is_empty())
            .collect(),
        ratings: v["ratings"].as_object().into_iter().flatten().filter_map(|(k, r)| Some((k.clone(), (r[0].as_f64()?, r[1].as_u64()? as u32)))).collect(),
    })
}

/// Downloads with curl; `send` makes it a POST of JSON.
pub fn fetch(url: &str, send: Option<&str>) -> Result<Vec<u8>, String> {
    let mut c = Command::new("curl");
    c.args(["-sSfL", "--max-time", "30", "--max-filesize", "40000000", "--proto", "=https,http,file", "-A", "splash-store"]);
    if send.is_some() {
        c.args(["-H", "Content-Type: application/json", "--data-binary", "@-"]);
    }
    let mut child = c.arg("--").arg(url).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    if let (Some(mut i), Some(s)) = (child.stdin.take(), send) {
        let _ = i.write_all(s.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn kept() -> PathBuf {
    glib::user_cache_dir().join("splash-store/front.json")
}

/// The front page of the last time, at once.
pub fn old() -> Option<Front> {
    parse(&std::fs::read_to_string(kept()).ok()?)
}

pub fn load() -> Result<Front, String> {
    let text = String::from_utf8(fetch(&address(), None)?).map_err(|e| e.to_string())?;
    let front = parse(&text).ok_or("not a front page")?;
    let _ = std::fs::create_dir_all(kept().parent().unwrap());
    let _ = std::fs::write(kept(), text);
    Ok(front)
}

pub fn reviews(app: &str, version: &str) -> Result<Vec<Review>, String> {
    let url = std::env::var("SPLASH_STORE_REVIEWS").unwrap_or_else(|_| REVIEWS.into());
    let locale = glib::language_names().first().map(|l| l.split('.').next().unwrap_or("en_US").to_string()).filter(|l| l != "C").unwrap_or("en_US".into());
    // the service wants a mark of who asks; everybody here is the same nobody
    let ask = json!({"user_hash": "0".repeat(40), "app_id": app, "locale": locale, "distro": "SplashOS", "version": if version.is_empty() { "unknown" } else { version }, "limit": 30});
    let send = ask.to_string();
    let data = fetch(&url, (!url.starts_with("file:")).then_some(send.as_str()))?;
    Ok(parse_reviews(&String::from_utf8_lossy(&data)))
}

pub fn parse_reviews(json: &str) -> Vec<Review> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let t = |k: &str| r[k].as_str().unwrap_or("").trim().to_string();
            let stars = (r["rating"].as_u64()? as u32).div_ceil(20).clamp(1, 5);
            let text = t("description");
            (!text.is_empty()).then(|| Review { stars, title: t("summary"), text, who: t("user_display"), version: t("version"), when: r["date_created"].as_f64().unwrap_or(0.0) as i64 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front() {
        let f = parse(r##"{"today":"a.b.C","trending":["x"],"stories":[{"title":"T","summary":"S","apps":["x","y"],"color":"#112233"},{"title":"empty","apps":[]}],"ratings":{"x":[4.5,12],"bad":[]}}"##).unwrap();
        assert_eq!((f.today.as_str(), f.stories.len(), f.ratings["x"], f.ratings.len()), ("a.b.C", 1, (4.5, 12), 1));
        assert_eq!(f.stories[0].apps, ["x", "y"]);
        assert!(f.popular.is_empty() && f.stories[0].banner.is_empty());
        let f = parse(r#"{"stories":[{"title":"T","apps":["x"],"banner":"art/a.png"}],"videos":{"x":[{"url":"https://example.org/a.webm"},{"url":"nonsense"}],"y":[]}}"#).unwrap();
        assert!(f.stories[0].banner.ends_with("/art/a.png") && f.stories[0].banner.contains("://"));
        assert_eq!((f.videos.len(), f.videos["x"].len()), (1, 1));
        for bad in ["../x", "file:///x", "/x", ""] {
            assert_eq!(beside("https://a/b/c", bad), "", "{bad}");
        }
        assert!(parse("[]").is_none() && parse("<html>").is_none());
    }

    #[test]
    fn said() {
        let r = parse_reviews(r#"[{"rating":100,"summary":"Good","description":"Works","user_display":"A","version":"1","date_created":1.0},{"rating":20,"description":"no"},{"rating":60,"description":" "},{"app_id":"x"}]"#);
        assert_eq!(r.iter().map(|r| r.stars).collect::<Vec<_>>(), [5, 1]);
        assert_eq!((r[0].title.as_str(), r[0].when), ("Good", 1));
        assert!(parse_reviews("nothing").is_empty());
    }

    #[test]
    fn fetching() {
        assert!(fetch("file:///nothing/there", None).is_err());
        assert_eq!(fetch(concat!("file://", env!("CARGO_MANIFEST_DIR"), "/tests/catalog/.keep"), None).unwrap(), b"");
        assert!(fetch("ftp://example.org/x", None).is_err());
    }
}
