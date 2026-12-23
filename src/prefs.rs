//! What Settings › Apps › Store has: `data/settings/` declares it, Settings
//! writes the changed values to a file, read here.

use crate::APP_ID;
use serde_json::Value;
use std::path::{Path, PathBuf};

const DECLARED: &str = include_str!("../data/settings/com.splashos.Store.json");

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub automatic: bool,
    pub notify: bool,
    /// not for the whole computer
    pub for_user: bool,
}

pub fn path() -> PathBuf {
    glib::user_config_dir().join(format!("splashos/settings/{APP_ID}.json"))
}

pub fn now() -> Prefs {
    read(&path())
}

pub fn read(path: &Path) -> Prefs {
    let json = |s: &str| serde_json::from_str::<Value>(s).unwrap_or_default();
    let (set, declared) = (json(&std::fs::read_to_string(path).unwrap_or_default()), json(DECLARED));
    let get = |key: &str| {
        let d = declared["groups"].as_array().into_iter().flatten().flat_map(|g| g["settings"].as_array().into_iter().flatten()).find(|s| s["key"] == key).map(|s| s["default"].clone()).unwrap_or_default();
        // of another type than declared: a damaged file
        let v = set[key].clone();
        if std::mem::discriminant(&v) == std::mem::discriminant(&d) { v } else { d }
    };
    Prefs { automatic: get("automatic") == Value::Bool(true), notify: get("notify") == Value::Bool(true), for_user: get("scope") == "user" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let p = std::env::temp_dir().join(format!("splash-store-prefs-{}.json", std::process::id()));
        assert_eq!(read(&p), Prefs { automatic: true, notify: true, for_user: false });
        std::fs::write(&p, r#"{"automatic": false, "notify": "no", "scope": "user"}"#).unwrap();
        assert_eq!(read(&p), Prefs { automatic: false, notify: true, for_user: true });
        let _ = std::fs::remove_file(p);
    }
}
