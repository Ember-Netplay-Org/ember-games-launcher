//! SF4 Ember's own settings (%APPDATA%\sf4e\settings.json), for the settings Ember shows players, edited
//! while the game is closed: Ember rewrites every key from memory when it saves. Each key goes in the
//! section Ember keeps it in, with the range Ember accepts; everything else in the file stays as it is.

use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Kind {
    /// On/off; `invert` when the label means the opposite of the key.
    Toggle { invert: bool },
    /// One of these values, with their labels.
    Choice { options: Vec<(i64, &'static str)> },
    /// A number from min to max in steps, shown with `unit`.
    Number { min: f64, max: f64, step: f64, unit: &'static str },
    /// The player name.
    Text { max_bytes: usize },
}

pub struct Spec {
    pub key: &'static str,
    /// "netplay" or "profile".
    pub section: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub default: fn() -> Value,
    pub kind: fn() -> Kind,
}

/// Input delay is two keys in the file (inputDelay, autoInputDelay); here it is one row, Auto = -1.
const INPUT_DELAY: &str = "inputDelay";

fn toggle() -> Kind {
    Kind::Toggle { invert: false }
}

pub fn specs() -> Vec<Spec> {
    macro_rules! s {
        ($key:expr, $sec:expr, $group:expr, $label:expr, $help:expr, $def:expr, $kind:expr) => {
            Spec {
                key: $key,
                section: $sec,
                group: $group,
                label: $label,
                help: $help,
                default: || json!($def),
                kind: $kind,
            }
        };
    }
    vec![
        s!("displayName", "profile", "Player", "Player name", "1 to 31 characters.", "Player", || Kind::Text { max_bytes: 31 }),
        s!(INPUT_DELAY, "netplay", "Netplay", "Input delay", "Adjust from 0 to 5 frames, or Auto. 0 adds no delay and needs a steady, low ping.", -1, || Kind::Choice {
            options: vec![(-1, "Auto"), (0, "0"), (1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")]
        }),
        s!("autoDelayStyle", "netplay", "Netplay", "Auto style", "How Auto uses the connection check. Balanced: 1 to 3 frames. Responsive: one frame less, 0 to 2, more rollback. Smooth: one frame more, 1 to 4, less rollback.", 0, || Kind::Choice {
            options: vec![(0, "Balanced"), (1, "Responsive"), (2, "Smooth")]
        }),
        s!("fasterDisplay", "netplay", "Display", "Faster display (1 frame less)", "", true, toggle),
        s!("borderless", "netplay", "Display", "Borderless", "", false, toggle),
        s!("lowerInputLag", "netplay", "Display", "Lower input lag (experimental)", "", false, toggle),
        s!("lowerKeyboardLag", "netplay", "Display", "Less keyboard lag (experimental)", "", false, toggle),
        s!("controllerLayer", "netplay", "Display", "Let the game read controllers", "", true, || Kind::Toggle { invert: true }),
        s!("backgroundPlay", "netplay", "Display", "Play in the background", "", false, toggle),
        s!("tvMode", "netplay", "Interface", "TV mode", "", false, toggle),
        s!("interfaceScale", "netplay", "Interface", "Interface size", "Above 1.00x is easier to read on a TV. Below 1.00x fits more on a monitor, with smaller text.", 1.0, || Kind::Number {
            min: 0.7, max: 1.5, step: 0.05, unit: "x"
        }),
        s!("showMatchHud", "netplay", "Interface", "Match HUD", "", true, toggle),
        s!("matchHudSize", "netplay", "Interface", "Match HUD size", "Changes in-match text and panel size.", 1, || Kind::Choice {
            options: vec![(0, "Small"), (1, "Standard"), (2, "Large")]
        }),
        s!("matchFrameMeter", "netplay", "Interface", "Match frame meter", "", false, toggle),
        s!("readySound", "netplay", "Sound", "Challenger call", "", true, toggle),
        s!("readySoundVolume", "netplay", "Sound", "Challenger call volume", "A share of the game's voice volume.", 100, || Kind::Number {
            min: 10.0, max: 100.0, step: 10.0, unit: "%"
        }),
        s!("chatFilter", "netplay", "Online", "Chat filter", "", true, toggle),
        s!("discordPresence", "netplay", "Online", "Discord: show activity", "", true, toggle),
        s!("discordInvites", "netplay", "Online", "Discord: allow invitations", "", true, toggle),
        s!("sendProblemReportsWithDump", "netplay", "Online", "Send problem reports", "", false, toggle),
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    /// As the row shows it (a toggle with `invert` already turned round, input delay Auto = -1).
    pub value: Value,
}

fn spec(key: &str) -> Result<Spec, String> {
    specs().into_iter().find(|s| s.key == key).ok_or_else(|| format!("{key} is not a setting the launcher changes"))
}

/// The file as Ember needs it: schema 1 and its four sections, or nothing is touched.
fn parse(text: &str) -> Result<Map<String, Value>, String> {
    let v: Value = serde_json::from_str(text)
        .map_err(|_| "Ember's settings file cannot be read; start the game once to make a new one.".to_string())?;
    let Value::Object(doc) = v else { return Err("Ember's settings file is not what Ember writes.".into()) };
    let ok = doc.get("schemaVersion") == Some(&json!(1))
        && ["profile", "netplay", "overlay", "legacyLauncher"]
            .iter()
            .all(|s| doc.get(*s).is_some_and(Value::is_object));
    if !ok {
        return Err("Ember's settings file is from another Ember version; change these settings in the game.".into());
    }
    Ok(doc)
}

fn shown(s: &Spec, doc: &Map<String, Value>) -> Value {
    let sec = &doc[s.section];
    if s.key == INPUT_DELAY {
        if sec.get("autoInputDelay").and_then(Value::as_bool).unwrap_or(true) {
            return json!(-1);
        }
        return json!(sec.get(INPUT_DELAY).and_then(Value::as_i64).filter(|d| (0..=5).contains(d)).unwrap_or(2));
    }
    let v = sec.get(s.key).cloned().filter(|v| valid(s, v).is_ok()).unwrap_or_else(s.default);
    match (s.kind)() {
        Kind::Toggle { invert: true } => json!(!v.as_bool().unwrap_or(true)),
        _ => v,
    }
}

/// Whether Ember accepts the value as the file holds it.
fn valid(s: &Spec, v: &Value) -> Result<(), String> {
    let bad = || format!("{} cannot be {v}", s.label);
    match (s.kind)() {
        Kind::Toggle { .. } => v.as_bool().map(|_| ()).ok_or_else(bad),
        Kind::Choice { options } => {
            let n = v.as_i64().ok_or_else(bad)?;
            options.iter().any(|(x, _)| *x == n).then_some(()).ok_or_else(bad)
        }
        Kind::Number { min, max, step, .. } => {
            let n = v.as_f64().ok_or_else(bad)?;
            let steps = (n - min) / step;
            (n >= min - 1e-9 && n <= max + 1e-9 && (steps - steps.round()).abs() < 1e-6).then_some(()).ok_or_else(bad)
        }
        Kind::Text { max_bytes } => {
            let t = v.as_str().ok_or_else(bad)?;
            if t.trim().is_empty() || t.len() > max_bytes || t.chars().any(char::is_control) {
                return Err(format!("A player name has 1 to {max_bytes} characters (bytes), no control characters."));
            }
            Ok(())
        }
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// Where SF4 Ember keeps the file for this install (inside the Proton prefix on Linux).
pub fn file_for(install: Option<&crate::steam::GameInstall>) -> Option<PathBuf> {
    let src = crate::catalog::LogSource { dir: "{appdata}/sf4e".into(), files: Vec::new(), dumps: Vec::new() };
    crate::logs::source_dir(&src, None, install).map(|d| path(&d))
}

/// The games whose mod keeps its settings this way.
pub fn supported(game_id: &str) -> bool {
    game_id == "usf4"
}

/// The rows with their values in the file.
pub fn read(file: &Path) -> Result<Vec<Row>, String> {
    let text = std::fs::read_to_string(file).map_err(|_| {
        "Ember's settings are made the first time the game starts with Ember. Start it once, then come back."
            .to_string()
    })?;
    let doc = parse(&text)?;
    Ok(specs()
        .into_iter()
        .map(|s| Row {
            key: s.key,
            group: s.group,
            label: s.label,
            help: s.help,
            kind: (s.kind)(),
            value: shown(&s, &doc),
        })
        .collect())
}

/// The document with one setting changed, as the row shows it (see `Row::value`).
pub fn set(text: &str, key: &str, value: &Value) -> Result<String, String> {
    let mut doc = parse(text)?;
    let s = spec(key)?;
    let mut v = value.clone();
    if let (Kind::Number { step, .. }, Some(n)) = ((s.kind)(), v.as_f64()) {
        // 0.7 + 3 * 0.05 is 0.8500000000000001: keep what Ember writes.
        let r = (n / step).round() * step;
        v = if step.fract() == 0.0 { json!(r as i64) } else { json!((r * 100.0).round() / 100.0) };
    }
    if let Kind::Text { .. } = (s.kind)() {
        v = json!(v.as_str().unwrap_or_default().trim());
    }
    let sec = doc.get_mut(s.section).and_then(Value::as_object_mut).expect("checked by parse");
    if key == INPUT_DELAY {
        valid(&s, &v)?;
        match v.as_i64() {
            Some(-1) => {
                sec.insert("autoInputDelay".into(), json!(true));
            }
            Some(n) => {
                sec.insert("autoInputDelay".into(), json!(false));
                sec.insert(INPUT_DELAY.into(), json!(n));
            }
            None => unreachable!(),
        }
    } else {
        if let (Kind::Toggle { invert: true }, Some(b)) = ((s.kind)(), v.as_bool()) {
            v = json!(!b);
        }
        valid(&s, &v)?;
        sec.insert(key.into(), v);
    }
    let mut out = serde_json::to_string_pretty(&Value::Object(doc)).unwrap();
    // Keep the file's last line break as it was.
    if text.ends_with('\n') {
        out.push('\n');
    }
    if out.len() > 256 * 1024 {
        return Err("Ember's settings file would be too big".into());
    }
    Ok(out)
}

/// Changes one setting in the file. Holds Ember's own lock (settings.lock) on Windows while it reads and
/// writes, the way Ember does, and replaces the file in one step.
pub fn write(file: &Path, key: &str, value: &Value) -> Result<(), String> {
    let _lock = lock(file)?;
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let out = set(&text, key, value)?;
    if out == text {
        return Ok(());
    }
    crate::install::write_atomic(file, out.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn lock(file: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(file.with_file_name("settings.lock"))
        .map_err(|_| {
            "Ember is using its settings right now. Close the game and Ember's own launcher, then try again.".into()
        })
}

/// Linux: the game runs under Proton, whose file locks Linux cannot see; the game is closed anyway.
#[cfg(not(windows))]
fn lock(_: &Path) -> Result<Option<std::fs::File>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"schemaVersion":1,"profile":{"displayName":"Ryu"},"netplay":{"zKeep":1,"inputDelay":3,"autoInputDelay":false,"controllerLayer":true,"interfaceScale":"x"},"overlay":{},"legacyLauncher":{"menuMusic":2}}"#;

    fn rows(text: &str) -> Vec<(String, Value)> {
        let dir = std::env::temp_dir().join(format!("egl-embercfg-{}-{}", std::process::id(), text.len()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(path(&dir), text).unwrap();
        let r = read(&path(&dir)).unwrap().into_iter().map(|r| (r.key.to_string(), r.value)).collect();
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    fn get(rows: &[(String, Value)], key: &str) -> Value {
        rows.iter().find(|(k, _)| k == key).unwrap().1.clone()
    }

    #[test]
    fn reads_values_as_rows_show_them() {
        let r = rows(FILE);
        assert_eq!(get(&r, "displayName"), json!("Ryu"));
        assert_eq!(get(&r, "inputDelay"), json!(3));
        assert_eq!(get(&r, "controllerLayer"), json!(false), "the label is the opposite of the key");
        assert_eq!(get(&r, "interfaceScale"), json!(1.0), "a bad value reads as Ember's default");
        assert_eq!(get(&r, "matchHudSize"), json!(1));
    }

    #[test]
    fn the_same_value_gives_the_same_bytes() {
        let once = set(FILE, "inputDelay", &json!(-1)).unwrap();
        assert_eq!(set(&once, "inputDelay", &json!(-1)).unwrap(), once);
        let nl = format!("{once}\n");
        assert_eq!(set(&nl, "inputDelay", &json!(-1)).unwrap(), nl, "the last line break stays");
    }

    #[test]
    fn set_writes_where_ember_reads_and_keeps_the_rest() {
        let t = set(FILE, "inputDelay", &json!(-1)).unwrap();
        let t = set(&t, "controllerLayer", &json!(true)).unwrap();
        let t = set(&t, "interfaceScale", &json!(0.7 + 3.0 * 0.05)).unwrap();
        let t = set(&t, "displayName", &json!("  Ken ")).unwrap();
        let v: Value = serde_json::from_str(&t).unwrap();
        assert_eq!(v["netplay"]["autoInputDelay"], json!(true));
        assert_eq!(v["netplay"]["inputDelay"], json!(3), "Auto keeps the fixed delay for later");
        assert_eq!(v["netplay"]["controllerLayer"], json!(false));
        assert_eq!(v["netplay"]["interfaceScale"], json!(0.85));
        assert_eq!(v["profile"]["displayName"], json!("Ken"));
        assert_eq!(v["netplay"]["zKeep"], json!(1));
        assert_eq!(v["legacyLauncher"]["menuMusic"], json!(2));
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["schemaVersion", "profile", "netplay", "overlay", "legacyLauncher"], "order kept");
    }

    #[test]
    fn refuses_what_ember_would_not_take() {
        assert!(set(FILE, "inputDelay", &json!(6)).is_err());
        assert!(set(FILE, "interfaceScale", &json!(1.6)).is_err());
        assert!(set(FILE, "readySoundVolume", &json!(55)).is_ok(), "rounded to a step");
        assert!(set(FILE, "displayName", &json!("x".repeat(32))).is_err());
        assert!(set(FILE, "displayName", &json!("a\tb")).is_err());
        assert!(set(FILE, "welcomed", &json!(true)).is_err(), "not a launcher setting");
        assert!(set(r#"{"schemaVersion":2}"#, "tvMode", &json!(true)).is_err());
        assert!(set("{", "tvMode", &json!(true)).is_err());
    }
}
