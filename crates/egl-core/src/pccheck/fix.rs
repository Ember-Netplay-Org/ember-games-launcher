//! Fix buttons: the PC check findings the launcher can change itself, each with an undo.
//!
//! A fix records what was there before in `<data>/pc-fixes.json`; undo puts exactly that back. The first
//! "before" of a fix is kept, so fixing twice and undoing once returns to the player's own setting.
//! Settings files (config.ini, Ember's settings.json, files in the game folder) are only changed with the
//! game closed; the app checks that before calling `apply`.

use super::GameRef;
use crate::install::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What was there before a fix.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Before {
    /// One ini key in each config.ini copy, with its old value (`None` = the key was not there).
    Ini { section: String, key: String, files: Vec<(PathBuf, Option<String>)> },
    /// One `true`/`false` in a JSON file, by text.
    JsonBool { path: PathBuf, key: String, old: bool },
    /// A file renamed to `<name>.off`.
    Renamed { from: PathBuf, to: PathBuf },
    /// A registry string under HKCU; `None` = the value did not exist.
    RegString { key: String, name: String, old: Option<String> },
    /// A registry DWORD under HKCU; `None` = the value did not exist.
    RegDword { key: String, name: String, old: Option<u32> },
    /// Nothing to put back (making mod files writable).
    Nothing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub id: String,
    pub game: Option<String>,
    pub label: String,
    pub at: u64,
    pub before: Before,
}

/// Whether a fix changes files the running game rewrites or holds open.
pub fn needs_game_closed(id: &str) -> bool {
    matches!(id, "frame-rate-fixed" | "stage-high" | "msaa-none" | "faster-display") || id.starts_with("file-off:")
}

/// What the button does, in the player's words.
pub fn label(id: &str) -> String {
    match id {
        "frame-rate-fixed" => "Set the game's frame rate to FIXED".into(),
        "stage-high" => "Set Stage Detail to HIGH".into(),
        "msaa-none" => "Set anti-aliasing (MSAA) to NONE".into(),
        "faster-display" => "Turn on Ember's Faster display".into(),
        "fso-off" => "Disable fullscreen optimizations for the game".into(),
        "no-admin" => "Stop running the game as administrator".into(),
        "gpu-high" => "Run the game on the high-performance graphics".into(),
        "gamebar-history-off" => "Turn off Game Bar background recording".into(),
        "gamebar-capture-off" => "Turn off Game Bar capture".into(),
        "mod-writable" => "Make the mod's files writable".into(),
        x if x.starts_with("file-off:") => format!("Rename {} to {}.off", &x[9..], &x[9..]),
        x => x.into(),
    }
}

fn journal(data: &Path) -> PathBuf {
    data.join("pc-fixes.json")
}

/// The fixes that can still be undone, newest first.
pub fn applied(data: &Path) -> Vec<Applied> {
    let mut v: Vec<Applied> =
        std::fs::read(journal(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    v.sort_by_key(|a| std::cmp::Reverse(a.at));
    v
}

fn save(data: &Path, v: &[Applied]) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    write_atomic(&journal(data), &text).map_err(|e| e.to_string())
}

fn remember(data: &Path, a: Applied) -> Result<(), String> {
    let mut v = applied(data);
    // Keep the first "before": undo then returns to the player's own setting.
    if !v.iter().any(|x| x.id == a.id && x.game == a.game) {
        v.push(a);
    }
    save(data, &v)
}

/// Does the fix. Returns what was done, for a toast.
pub fn apply(id: &str, game: Option<GameRef>, data: &Path) -> Result<String, String> {
    let gid = game.map(|(g, _, _)| g.id.clone());
    let before = match id {
        "frame-rate-fixed" => ini(game, "DISPLAY", "FrameRate", "FIXED")?,
        "stage-high" => ini(game, "GRAPHICS", "StageQuality", "HIGH")?,
        "msaa-none" => ini(game, "GRAPHICS", "MSAA", "NONE")?,
        "faster-display" => faster_display(game)?,
        "mod-writable" => {
            let dir = game.and_then(|(_, _, d)| d).ok_or("the mod folder was not found")?;
            let n = make_writable(dir)?;
            return Ok(format!("{n} file(s) made writable."));
        }
        x if x.starts_with("file-off:") => rename_off(game, &x[9..])?,
        #[cfg(windows)]
        "fso-off" | "no-admin" | "gpu-high" | "gamebar-history-off" | "gamebar-capture-off" => reg::apply(id, game)?,
        _ => return Err(format!("no fix called {id}")),
    };
    if before != Before::Nothing {
        remember(data, Applied { id: id.into(), game: gid, label: label(id), at: crate::install::now(), before })?;
    }
    Ok(format!("Done: {}.", first_lower(&label(id))))
}

/// Puts back what the fix replaced.
pub fn undo(id: &str, game: Option<&str>, data: &Path) -> Result<String, String> {
    let mut v = applied(data);
    let i = v
        .iter()
        .position(|a| a.id == id && a.game.as_deref() == game)
        .ok_or("this change was not made by the launcher, or was already undone")?;
    match &v[i].before {
        Before::Ini { section, key, files } => {
            for (p, old) in files {
                let text = std::fs::read_to_string(p).map_err(|e| format!("config.ini: {e}"))?;
                write_atomic(p, set_ini(&text, section, key, old.as_deref()).as_bytes())
                    .map_err(|e| format!("config.ini: {e}"))?;
            }
        }
        Before::JsonBool { path, key, old } => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("settings.json: {e}"))?;
            let new =
                set_json_bool(&text, key, *old).ok_or_else(|| format!("{key} is not in settings.json any more"))?;
            write_atomic(path, new.as_bytes()).map_err(|e| format!("settings.json: {e}"))?;
        }
        Before::Renamed { from, to } => {
            if from.exists() {
                return Err(format!("{} exists again; not renaming over it", file_name(from)));
            }
            std::fs::rename(to, from).map_err(|e| e.to_string())?;
        }
        #[cfg(windows)]
        b @ (Before::RegString { .. } | Before::RegDword { .. }) => reg::put_back(b)?,
        #[cfg(not(windows))]
        Before::RegString { .. } | Before::RegDword { .. } => return Err("Windows setting".into()),
        Before::Nothing => {}
    }
    let a = v.remove(i);
    save(data, &v)?;
    Ok(format!("Undone: {}.", first_lower(&a.label)))
}

fn first_lower(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Sets `key=value` in `[section]` of every config.ini copy the game may read.
fn ini(game: Option<GameRef>, section: &str, key: &str, value: &str) -> Result<Before, String> {
    let install = game.and_then(|(_, i, _)| i);
    let paths = super::usf4::config_paths(install);
    if paths.is_empty() {
        return Err("the game's config.ini was not found; start the game once first".into());
    }
    let mut files = Vec::new();
    for p in paths {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("config.ini: {e}"))?;
        let new = set_ini(&text, section, key, Some(value));
        if new != text {
            write_atomic(&p, new.as_bytes()).map_err(|e| format!("config.ini: {e}"))?;
            files.push((p, get_ini(&text, section, key)));
        }
    }
    Ok(if files.is_empty() { Before::Nothing } else { Before::Ini { section: section.into(), key: key.into(), files } })
}

/// The value of `key` in `[section]`, as written.
pub fn get_ini(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            inside = t[1..t.len() - 1].eq_ignore_ascii_case(section);
        } else if inside {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// The ini text with `key=value` in `[section]` (`None` takes the key out): the key is matched without
/// case, line endings kept, and a missing key is added at the end of its section (or a new section).
pub fn set_ini(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let header = |l: &str| l.trim().starts_with('[') && l.trim().ends_with(']');
    let is_section = |l: &str| l.trim().trim_start_matches('[').trim_end_matches(']').eq_ignore_ascii_case(section);
    let start = lines.iter().position(|l| header(l) && is_section(l));
    match start {
        Some(s) => {
            let end = lines[s + 1..].iter().position(|l| header(l)).map(|e| s + 1 + e).unwrap_or(lines.len());
            let found = (s + 1..end)
                .find(|&i| lines[i].split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key)));
            match (found, value) {
                (Some(i), None) => {
                    lines.remove(i);
                }
                (Some(i), Some(value)) => {
                    let k = lines[i].split_once('=').map(|(k, _)| k.to_string()).unwrap_or_default();
                    lines[i] = format!("{k}={value}");
                }
                (None, None) => {}
                (None, Some(value)) => {
                    // After the section's last non-empty line.
                    let mut at = end;
                    while at > s + 1 && lines[at - 1].trim().is_empty() {
                        at -= 1;
                    }
                    lines.insert(at, format!("{key}={value}"));
                }
            }
        }
        None => {
            if let Some(value) = value {
                lines.push(format!("[{section}]"));
                lines.push(format!("{key}={value}"));
            }
        }
    }
    let mut out = lines.join(nl);
    if text.ends_with('\n') || text.is_empty() {
        out.push_str(nl);
    }
    out
}

/// `"fasterDisplay": false` -> true in Ember's settings.json, by text so the rest stays as it was.
fn faster_display(game: Option<GameRef>) -> Result<Before, String> {
    let install = game.and_then(|(_, i, _)| i);
    let p = super::usf4::ember_settings_path(install).ok_or("Ember's settings.json was not found")?;
    let text = std::fs::read_to_string(&p).map_err(|e| format!("settings.json: {e}"))?;
    let new = set_json_bool(&text, "fasterDisplay", true).ok_or("fasterDisplay is not in Ember's settings.json")?;
    if new == text {
        return Ok(Before::Nothing);
    }
    serde_json::from_str::<serde_json::Value>(&new).map_err(|e| format!("settings.json would break: {e}"))?;
    write_atomic(&p, new.as_bytes()).map_err(|e| format!("settings.json: {e}"))?;
    Ok(Before::JsonBool { path: p, key: "fasterDisplay".into(), old: false })
}

/// The text with the first `"key": true|false` set to `value`; `None` when the key is not there once.
pub fn set_json_bool(text: &str, key: &str, value: bool) -> Option<String> {
    let re = regex::Regex::new(&format!(r#""{}"(\s*):(\s*)(true|false)"#, regex::escape(key))).ok()?;
    if re.find_iter(text).count() != 1 {
        return None;
    }
    Some(re.replace(text, format!(r#""{key}"${{1}}:${{2}}{value}"#)).into_owned())
}

/// `<game folder>/<name>` -> `<name>.off`.
fn rename_off(game: Option<GameRef>, name: &str) -> Result<Before, String> {
    if name.contains(['/', '\\']) || name.starts_with('.') {
        return Err("not a file in the game folder".into());
    }
    let dir = game.and_then(|(_, i, _)| i).map(|i| i.dir.clone()).ok_or("the game folder was not found")?;
    let from = dir.join(name);
    let to = dir.join(format!("{name}.off"));
    if !from.is_file() {
        return Err(format!("{name} is not in the game folder any more"));
    }
    if to.exists() {
        return Err(format!("{name}.off already exists"));
    }
    std::fs::rename(&from, &to).map_err(|e| format!("{name}: {e}"))?;
    Ok(Before::Renamed { from, to })
}

/// Clears read-only on every file under the mod folder; returns how many changed.
fn make_writable(dir: &Path) -> Result<usize, String> {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                stack.push(p);
            } else if meta.permissions().readonly() {
                let mut perm = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                std::fs::set_permissions(&p, perm).map_err(|e| format!("{}: {e}", file_name(&p)))?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// Compatibility tab tokens: `~ A B` with `add` added and `drop` removed, other tokens kept in order.
pub fn layers_with(existing: Option<&str>, add: Option<&str>, drop: &[&str]) -> Option<String> {
    let mut toks: Vec<String> = existing
        .unwrap_or("")
        .split_whitespace()
        .filter(|t| *t != "~" && *t != "$")
        .filter(|t| !drop.iter().any(|d| t.eq_ignore_ascii_case(d)))
        .map(String::from)
        .collect();
    if let Some(a) = add {
        if !toks.iter().any(|t| t.eq_ignore_ascii_case(a)) {
            toks.push(a.to_string());
        }
    }
    (!toks.is_empty()).then(|| format!("~ {}", toks.join(" ")))
}

#[cfg(windows)]
mod reg {
    use super::{Before, GameRef};
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
    const GPU: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const DVR: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";

    fn exe(game: Option<GameRef>) -> Result<String, String> {
        let i = game.and_then(|(_, i, _)| i).ok_or("the game was not found")?;
        Ok(i.exe.to_string_lossy().into_owned())
    }

    /// The value name already used for this exe (any case), else the path as given.
    fn name_for(k: &RegKey, exe: &str) -> String {
        k.enum_values().flatten().map(|(n, _)| n).find(|n| n.eq_ignore_ascii_case(exe)).unwrap_or_else(|| exe.into())
    }

    fn set_string(key: &str, name: &str, new: Option<String>) -> Result<Before, String> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key).map_err(|e| e.to_string())?;
        let old: Option<String> = k.get_value(name).ok();
        if old == new {
            return Ok(Before::Nothing);
        }
        match &new {
            Some(v) => k.set_value(name, v).map_err(|e| e.to_string())?,
            None => k.delete_value(name).map_err(|e| e.to_string())?,
        }
        Ok(Before::RegString { key: key.into(), name: name.into(), old })
    }

    fn set_dword(key: &str, name: &str, new: u32) -> Result<Before, String> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key).map_err(|e| e.to_string())?;
        let old: Option<u32> = k.get_value(name).ok();
        if old == Some(new) {
            return Ok(Before::Nothing);
        }
        k.set_value(name, &new).map_err(|e| e.to_string())?;
        Ok(Before::RegDword { key: key.into(), name: name.into(), old })
    }

    pub fn apply(id: &str, game: Option<GameRef>) -> Result<Before, String> {
        match id {
            "fso-off" | "no-admin" => {
                let exe = exe(game)?;
                let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(LAYERS).map_err(|e| e.to_string())?;
                let name = name_for(&k, &exe);
                let old: Option<String> = k.get_value(&name).ok();
                let add = (id == "fso-off").then_some("DISABLEDXMAXIMIZEDWINDOWEDMODE");
                let before = set_string(LAYERS, &name, super::layers_with(old.as_deref(), add, &["RUNASADMIN"]))?;
                if id == "no-admin" && machine_wide_admin(&exe) {
                    return Err("It is also set for all users of this PC, which needs administrator rights: \
                        right-click SSFIV.exe > Properties > Compatibility > Change settings for all users, \
                        untick Run as administrator."
                        .into());
                }
                Ok(before)
            }
            "gpu-high" => {
                let exe = exe(game)?;
                let k = RegKey::predef(HKEY_CURRENT_USER).create_subkey(GPU).map_err(|e| e.to_string())?.0;
                set_string(GPU, &name_for(&k, &exe), Some("GpuPreference=2;".into()))
            }
            "gamebar-history-off" => set_dword(DVR, "HistoricalCaptureEnabled", 0),
            "gamebar-capture-off" => set_dword(DVR, "AppCaptureEnabled", 0),
            _ => Err(format!("no fix called {id}")),
        }
    }

    fn machine_wide_admin(exe: &str) -> bool {
        let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(LAYERS, KEY_READ) else {
            return false;
        };
        k.enum_values().flatten().any(|(n, _)| {
            n.eq_ignore_ascii_case(exe)
                && k.get_value::<String, _>(&n)
                    .is_ok_and(|v| v.split_whitespace().any(|t| t.eq_ignore_ascii_case("RUNASADMIN")))
        })
    }

    pub fn put_back(b: &Before) -> Result<(), String> {
        let hk = RegKey::predef(HKEY_CURRENT_USER);
        match b {
            Before::RegString { key, name, old } => {
                let (k, _) = hk.create_subkey(key).map_err(|e| e.to_string())?;
                match old {
                    Some(v) => k.set_value(name, v).map_err(|e| e.to_string()),
                    None => {
                        let _ = k.delete_value(name); // already gone is fine
                        Ok(())
                    }
                }
            }
            Before::RegDword { key, name, old } => {
                let (k, _) = hk.create_subkey(key).map_err(|e| e.to_string())?;
                match old {
                    Some(v) => k.set_value(name, v).map_err(|e| e.to_string()),
                    None => {
                        let _ = k.delete_value(name); // already gone is fine
                        Ok(())
                    }
                }
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_sets_existing_keys_keeps_case_and_line_ends() {
        let t = "[DISPLAY]\r\nFrameRate=VARIABLE\r\nVSync=OFF\r\n[GRAPHICS]\r\nStageQuality=LOW\r\n";
        let a = set_ini(t, "DISPLAY", "FRAMERATE", Some("FIXED"));
        assert_eq!(a, "[DISPLAY]\r\nFrameRate=FIXED\r\nVSync=OFF\r\n[GRAPHICS]\r\nStageQuality=LOW\r\n");
        let b = set_ini(&a, "GRAPHICS", "StageQuality", Some("HIGH"));
        assert!(b.ends_with("StageQuality=HIGH\r\n"));
        assert_eq!(set_ini(&b, "GRAPHICS", "StageQuality", Some("HIGH")), b, "no change the second time");
    }

    #[test]
    fn ini_adds_missing_keys_and_sections() {
        let t = "[DISPLAY]\nVSync=OFF\n\n[GAME]\nFPS=ON\n";
        assert_eq!(
            set_ini(t, "DISPLAY", "FrameRate", Some("FIXED")),
            "[DISPLAY]\nVSync=OFF\nFrameRate=FIXED\n\n[GAME]\nFPS=ON\n"
        );
        assert_eq!(set_ini(t, "GRAPHICS", "MSAA", Some("NONE")), format!("{t}[GRAPHICS]\nMSAA=NONE\n"));
    }

    #[test]
    fn ini_undo_in_any_order_returns_the_original() {
        let orig = "[DISPLAY]\r\nFrameRate=VARIABLE\r\n[GRAPHICS]\r\nStageQuality=LOW\r\n";
        let old_rate = get_ini(orig, "DISPLAY", "framerate");
        let a = set_ini(orig, "DISPLAY", "FrameRate", Some("FIXED"));
        let old_stage = get_ini(&a, "GRAPHICS", "StageQuality");
        let old_msaa = get_ini(&a, "GRAPHICS", "MSAA");
        let b = set_ini(&set_ini(&a, "GRAPHICS", "StageQuality", Some("HIGH")), "GRAPHICS", "MSAA", Some("NONE"));
        // Undo in the order the fixes were made (the order that broke whole-file undo).
        let c = set_ini(&b, "DISPLAY", "FrameRate", old_rate.as_deref());
        let d = set_ini(&c, "GRAPHICS", "StageQuality", old_stage.as_deref());
        assert_eq!(set_ini(&d, "GRAPHICS", "MSAA", old_msaa.as_deref()), orig);
    }

    #[test]
    fn json_bool_by_text() {
        let t = "{\n  \"netplay\": {\n    \"fasterDisplay\": false,\n    \"inputDelay\": 2\n  }\n}\n";
        let n = set_json_bool(t, "fasterDisplay", true).unwrap();
        assert_eq!(n, t.replace("false", "true"));
        assert!(set_json_bool(t, "borderless", true).is_none());
        assert!(set_json_bool("{\"a\":{\"x\":false},\"b\":{\"x\":true}}", "x", true).is_none(), "twice: refuse");
    }

    #[test]
    fn layer_tokens() {
        assert_eq!(
            layers_with(None, Some("DISABLEDXMAXIMIZEDWINDOWEDMODE"), &["RUNASADMIN"]).as_deref(),
            Some("~ DISABLEDXMAXIMIZEDWINDOWEDMODE")
        );
        assert_eq!(
            layers_with(Some("~ RUNASADMIN HIGHDPIAWARE"), Some("DISABLEDXMAXIMIZEDWINDOWEDMODE"), &["RUNASADMIN"])
                .as_deref(),
            Some("~ HIGHDPIAWARE DISABLEDXMAXIMIZEDWINDOWEDMODE")
        );
        assert_eq!(layers_with(Some("~ RUNASADMIN"), None, &["RUNASADMIN"]), None, "nothing left: delete the value");
        assert_eq!(
            layers_with(Some("$ ~ disabledxmaximizedwindowedmode"), Some("DISABLEDXMAXIMIZEDWINDOWEDMODE"), &[])
                .as_deref(),
            Some("~ disabledxmaximizedwindowedmode")
        );
    }

    #[test]
    fn rename_and_undo_with_journal() {
        use crate::catalog::Game;
        let tmp = tempfile::tempdir().unwrap();
        let gamedir = tmp.path().join("game");
        std::fs::create_dir_all(&gamedir).unwrap();
        std::fs::write(gamedir.join("d3d9.dll"), b"x").unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let g: Game = crate::catalog::Catalog::bundled().game("usf4").unwrap().clone();
        let i = crate::steam::GameInstall {
            appid: 45760,
            library: tmp.path().into(),
            dir: gamedir.clone(),
            exe: gamedir.join("SSFIV.exe"),
            manual: true,
        };
        let r = apply("file-off:d3d9.dll", Some((&g, Some(&i), None)), &data).unwrap();
        assert!(r.contains("d3d9.dll"), "{r}");
        assert!(gamedir.join("d3d9.dll.off").is_file() && !gamedir.join("d3d9.dll").exists());
        assert_eq!(applied(&data).len(), 1);
        assert!(apply("file-off:..\\x", Some((&g, Some(&i), None)), &data).is_err());
        undo("file-off:d3d9.dll", Some("usf4"), &data).unwrap();
        assert!(gamedir.join("d3d9.dll").is_file() && !gamedir.join("d3d9.dll.off").exists());
        assert!(applied(&data).is_empty());
        assert!(undo("file-off:d3d9.dll", Some("usf4"), &data).is_err(), "second undo refused");
    }
}
