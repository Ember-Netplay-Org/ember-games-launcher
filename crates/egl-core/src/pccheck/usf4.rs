//! USF4 with SF4 Ember: the game's config.ini, Ember's own settings and the
//! game sessions in Ember's logs (which build ran, how the picture was drawn,
//! the frame-rate lines).

use super::Usf4Facts;
use crate::catalog::LogSource;
use crate::steam::GameInstall;
use regex::Regex;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Ember settings.json `netplay` keys that matter for lag and the picture.
const EMBER_KEYS: [&str; 14] = [
    "fasterDisplay",
    "lowerInputLag",
    "lowerKeyboardLag",
    "borderless",
    "fullscreenActualSize",
    "tvMode",
    "pictureMode",
    "inputDelay",
    "autoInputDelay",
    "autoDelayStyle",
    "backgroundPlay",
    "controllerLayer",
    "interfaceScale",
    "matchFrameMeter",
];

pub fn collect(install: Option<&GameInstall>, unreadable: &mut Vec<String>) -> Usf4Facts {
    let mut f = Usf4Facts::default();
    let configs = config_paths(install);
    f.config_copies = configs.len();
    if let Some(main) = configs.first() {
        match std::fs::read(main) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                f.config = parse_config_ini(&text);
                f.config_lines = text
                    .lines()
                    .map(str::trim_end)
                    .filter(|l| !l.trim().is_empty())
                    .take(120)
                    .map(String::from)
                    .collect();
            }
            Err(e) => unreadable.push(format!("config.ini: {e}")),
        }
    }
    let data = |sub: &str| appdata(sub, install);
    if let Some(sj) = ember_settings_path(install) {
        if let Ok(text) = std::fs::read_to_string(&sj) {
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => f.ember = ember_settings(&v),
                Err(e) => unreadable.push(format!("Ember settings.json: {e}")),
            }
        }
    }
    if let Some(dir) = data("sf4e/logs") {
        let logs = log_files(&dir);
        let mut all = String::new();
        // Oldest first, so the sessions come out in order.
        for p in logs.iter().rev() {
            if let Ok(t) = read_tail(p, 8 << 20) {
                all.push_str(&t);
                all.push('\n');
            }
        }
        f.logs_read = logs.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        f.sessions = parse_sessions(&all);
    }
    f
}

fn appdata(sub: &str, install: Option<&GameInstall>) -> Option<PathBuf> {
    let src = LogSource { dir: format!("{{appdata}}/{sub}"), files: Vec::new(), dumps: Vec::new() };
    crate::logs::source_dir(&src, None, install)
}

/// SF4 Ember's own settings file.
pub(crate) fn ember_settings_path(install: Option<&GameInstall>) -> Option<PathBuf> {
    appdata("sf4e", install).map(|d| d.join("settings.json")).filter(|p| p.is_file())
}

/// config.ini copies the game may use, the one it reads first.
pub(crate) fn config_paths(install: Option<&GameInstall>) -> Vec<PathBuf> {
    const REL: &str = "CAPCOM/SUPERSTREETFIGHTERIV/config.ini";
    let mut c: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        c.extend(dirs::document_dir().map(|d| d.join(REL)));
        if let Some(h) = dirs::home_dir() {
            c.push(h.join("Documents").join(REL));
            c.push(h.join("OneDrive/Documents").join(REL));
        }
        c.extend(dirs::data_local_dir().map(|d| d.join(REL)));
    } else if let Some(i) = install {
        let users = crate::steam::proton_prefix(i).join("drive_c/users/steamuser");
        c.push(users.join("Documents").join(REL));
        c.push(users.join("My Documents").join(REL));
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for p in c {
        if p.is_file() && !out.iter().any(|o| crate::steam::same_folder(o, &p)) {
            out.push(p);
        }
    }
    out
}

/// key = value lines of an ini, keys upper case, values upper case and trimmed.
pub fn parse_config_ini(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with(['[', ';', '#']) {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            if !k.trim().is_empty() {
                out.insert(k.trim().to_uppercase(), v.trim().to_uppercase());
            }
        }
    }
    out
}

fn ember_settings(v: &serde_json::Value) -> BTreeMap<String, String> {
    let n = &v["netplay"];
    EMBER_KEYS
        .iter()
        .filter_map(|k| {
            n.get(*k).map(|x| {
                let s = match x {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => match n.as_f64() {
                        Some(f) if f.fract() != 0.0 => format!("{f:.2}"),
                        _ => n.to_string(),
                    },
                    other => other.to_string(),
                };
                (k.to_string(), s)
            })
        })
        .collect()
}

/// sf4e.log and its rotated copies (sf4e.1.log ...), newest first, at most 5.
fn log_files(dir: &Path) -> Vec<PathBuf> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^sf4e(\.\d+)?\.log$").unwrap());
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| NAME.is_match(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter().take(5).map(|(_, p)| p).collect()
}

fn read_tail(path: &Path, max: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(max)))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Session {
    pub start: String,
    pub end: String,
    pub minutes: u64,
    pub revision: Option<String>,
    /// "Fullscreen fit: ..." and "Overlay: game draws at ..." lines, once each.
    pub picture: Vec<String>,
    pub rates: Vec<RateLine>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct RateLine {
    pub text: String,
    pub late: u32,
    /// The minute it covers had the start-up or a loading screen in it.
    pub loading: bool,
}

impl Session {
    /// Ember drew the picture with fullscreen fit (centred on a wide monitor).
    pub fn fit(&self) -> bool {
        self.picture.iter().any(|p| p.starts_with("Fullscreen fit: ") && p.contains(" drawn at "))
    }
}

/// Game sessions in Ember log text, oldest first.
pub fn parse_sessions(text: &str) -> Vec<Session> {
    static TS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\[(\d{4})-(\d\d)-(\d\d) (\d\d):(\d\d):(\d\d)[^\]]*\]").unwrap());
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\[[^\]]*\]\s*){1,3}").unwrap());
    static REV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Sidecar build: revision=(\w+)").unwrap());
    static RATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Frame rate: .* over (\d+) s, (\d+) of").unwrap());
    struct Cur {
        s: Session,
        start: i64,
        end: i64,
        loads: Vec<i64>,
    }
    let mut out: Vec<Cur> = Vec::new();
    for l in text.lines() {
        let Some(c) = TS.captures(l) else { continue };
        let n = |i: usize| c[i].parse::<i64>().unwrap_or(0);
        let t = super::days_from_ymd(n(1), n(2) as u32, n(3) as u32) * 86_400 + n(4) * 3600 + n(5) * 60 + n(6);
        let stamp = format!("{}-{}-{} {}:{}:{}", &c[1], &c[2], &c[3], &c[4], &c[5], &c[6]);
        if l.contains("Welcome to sf4e") || out.is_empty() {
            out.push(Cur {
                s: Session { start: stamp.clone(), ..Default::default() },
                start: t,
                end: t,
                loads: Vec::new(),
            });
        }
        let cur = out.last_mut().unwrap();
        cur.end = t;
        cur.s.end = stamp;
        let msg = PREFIX.replace(l, "").to_string();
        if let Some(r) = REV.captures(l) {
            cur.s.revision = Some(r[1].to_string());
        } else if msg.starts_with("Fullscreen fit: ") || msg.starts_with("Overlay: game draws at ") {
            if !cur.s.picture.contains(&msg) {
                cur.s.picture.push(msg);
            }
        } else if msg.starts_with("Battle load:") || msg.starts_with("Overlay: initialize") {
            cur.loads.push(t);
        } else if let Some(r) = RATE.captures(&msg) {
            let from = t - r[1].parse::<i64>().unwrap_or(60);
            let loading = cur.loads.iter().any(|&x| x >= from && x <= t);
            cur.s.rates.push(RateLine { text: msg.clone(), late: r[2].parse().unwrap_or(0), loading });
        }
    }
    out.into_iter()
        .map(|mut c| {
            c.s.minutes = ((c.end - c.start).max(0) / 60) as u64;
            c.s
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines from a real report (12-02, 32:9 monitor, release 1.7.1) and a fit build.
    const LOG: &str = "\
[2026-12-02 16:44:05.377] [sf4e] [info] Welcome to sf4e
[2026-12-02 16:44:05.377] [sf4e] [info] Sidecar build: revision=7bd5862e7abc
[2026-12-02 16:44:05.377] [sf4e] [info] Overlay: initialize on thread 27104
[2026-12-02 16:44:05.408] [sf4e] [info] Fullscreen fit: 2560x1440 drawn at 2560x1440 at 1280,0 on the monitor's 5120x1440 at 240 Hz
[2026-12-02 16:47:30.000] [sf4e] [info] Frame rate: 60.00 fps over 60 s, 0 of 3600 frames late (over 25.0 ms), longest 17.0 ms; render thread off
[2026-12-02 18:44:05.377] [sf4e] [info] Welcome to sf4e
[2026-12-02 18:44:05.377] [sf4e] [info] Sidecar build: revision=ee1d2425277b
[2026-12-02 18:44:05.377] [sf4e] [info] Overlay: initialize on thread 27104
[2026-12-02 18:44:05.408] [sf4e] [info] Overlay: game draws at 2560x1440, window client area 2560x1440
[2026-12-02 18:44:05.408] [sf4e] [info] Overlay: game draws at 2560x1440, window client area 2560x1440
[2026-12-02 18:44:23.815] [sf4e] [info] Battle load: mode=native training
[2026-12-02 18:45:05.625] [sf4e] [info] Frame rate: 59.77 fps over 60 s, 22 of 3587 frames late (over 25.0 ms), longest 178.9 ms; render thread off
[2026-12-02 18:45:20.942] [sf4e] [info] Overlay: free on thread 27104
";

    #[test]
    fn sessions_tell_builds_apart_and_mark_loading_minutes() {
        let s = parse_sessions(LOG);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].revision.as_deref(), Some("7bd5862e7abc"));
        assert!(s[0].fit());
        assert_eq!(s[0].minutes, 3);
        assert!(!s[0].rates[0].loading);
        assert_eq!(s[1].revision.as_deref(), Some("ee1d2425277b"));
        assert!(!s[1].fit());
        assert_eq!(s[1].picture.len(), 1, "repeats once");
        assert_eq!(s[1].rates[0].late, 22);
        assert!(s[1].rates[0].loading);
        assert_eq!(s[1].start, "2026-12-02 18:44:05");
    }

    #[test]
    fn config_ini_keys_and_values_are_upper_case() {
        let c = parse_config_ini(
            "[DISPLAY]\nResolution=2560x1440\nRefreshRate=120Hz\nFullScreen=ON\n; x=y\n[GRAPHICS]\nStageQuality=low\n",
        );
        assert_eq!(c["REFRESHRATE"], "120HZ");
        assert_eq!(c["STAGEQUALITY"], "LOW");
        assert!(!c.contains_key("; X"));
    }

    #[test]
    fn ember_settings_keep_only_known_keys() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"netplay":{"borderless":false,"interfaceScale":1.1499998569488525,"inputDelay":0,"token":"secret"}}"#,
        )
        .unwrap();
        let s = ember_settings(&v);
        assert_eq!(s["borderless"], "false");
        assert_eq!(s["interfaceScale"], "1.15");
        assert_eq!(s["inputDelay"], "0");
        assert!(!s.contains_key("token"));
    }
}
