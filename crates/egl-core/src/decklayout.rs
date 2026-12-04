//! Steam Deck back buttons for Ember's games. Steam's "Gamepad" layout leaves L4, L5, R4 and R5
//! empty; this layout is that same Valve template, read from the player's own Steam, with the
//! back buttons copying LB, LT, RB and RT (3P, 3K, HP and HK in USF4's default buttons). It is
//! chosen per game in Steam's Deck configset, only for games the player has not picked a layout
//! for, and every entry carries a mark so removing it never touches the player's own choices.
//! Steam reads the configset only when it starts, and leaves an unchanged one alone when it
//! exits, so the files are written while it runs and Steam is restarted after (Game Mode starts
//! it again by itself).

use crate::vdf::{self, Map, Value};
use std::path::{Path, PathBuf};

/// The layout's file in Steam's template folder.
pub const TEMPLATE: &str = "ember_neptune_gamepad_back_buttons.vdf";
/// Valve's template Steam gives Ember's games on the Deck ("Gamepad with joystick trackpad").
const VALVE: &str = "controller_neptune_gamepad_fps.vdf";
/// Key on our own configset entries.
const MARK: &str = "emberLauncher";
/// Back button → the Xbox button it copies. Upper = L4/R4, lower = L5/R5.
pub const BACK: [(&str, &str); 4] = [
    ("button_back_left_upper", "xinput_button shoulder_left"),
    ("button_back_left", "xinput_button TRIGGER_LEFT"),
    ("button_back_right_upper", "xinput_button shoulder_right"),
    ("button_back_right", "xinput_button TRIGGER_RIGHT"),
];
const TITLE: &str = "Ember: Gamepad + back buttons";
const DESCRIPTION: &str =
    "Steam's Gamepad layout with the back buttons added: L4 = LB, L5 = LT, R4 = RB, R5 = RT. Set by the Ember Games Launcher.";

/// A Steam Deck: Steam's own flag in Game Mode, or Valve's board in desktop mode.
pub fn on_deck() -> bool {
    std::env::var("SteamDeck").is_ok_and(|v| v == "1")
        || std::fs::read_to_string("/sys/class/dmi/id/board_vendor").is_ok_and(|v| v.trim() == "Valve")
}

/// Steam's Game Mode: a session that starts Steam again whenever it exits.
pub fn game_mode() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v == "gamescope")
        || std::env::var("SteamGamepadUI").is_ok_and(|v| v == "1")
}

fn templates(steam: &Path) -> PathBuf {
    steam.join("controller_base/templates")
}

/// The Deck configset of every Steam account on this PC.
fn configsets(steam: &Path) -> Vec<PathBuf> {
    crate::steam::users(steam)
        .iter()
        .filter_map(|u| u.file_name())
        .map(|id| {
            steam
                .join("steamapps/common/Steam Controller Configs")
                .join(id)
                .join("config/configset_controller_neptune.vdf")
        })
        .collect()
}

/// Valve's template with the back buttons bound, our title, and no translations of Valve's.
pub fn make_template(valve: &str) -> Result<String, String> {
    let mut m = vdf::parse_text(valve.trim_start_matches('\u{feff}')).map_err(|e| format!("Steam's layout: {e}"))?;
    let root = match m.0.first_mut() {
        Some((k, Value::Map(r))) if k.eq_ignore_ascii_case("controller_mappings") => r,
        _ => return Err("Steam's layout is not a controller layout".into()),
    };
    root.set("title", TITLE);
    root.set("description", DESCRIPTION);
    root.remove("localization");
    let mut bound = 0;
    for (k, v) in root.0.iter_mut() {
        let (true, Value::Map(group)) = (k.eq_ignore_ascii_case("group"), v) else { continue };
        let Some(Value::Map(inputs)) = group.0.iter_mut().find(|(k, _)| k == "inputs").map(|(_, v)| v) else {
            continue;
        };
        for (button, binding) in BACK {
            if inputs.get(button).is_some() {
                inputs.child_path(&[button, "activators", "Full_Press", "bindings"]).set("binding", binding);
                bound += 1;
            }
        }
    }
    if bound != BACK.len() {
        return Err(format!("Steam's layout has {bound} of the 4 back buttons"));
    }
    Ok(vdf::format_text(&m))
}

/// Our entries added to a configset for these appids: only where none is set.
pub fn add_entries(text: &str, appids: &[u32]) -> Result<(String, usize), String> {
    let mut m =
        if text.trim().is_empty() { Map::default() } else { vdf::parse_text(text).map_err(|e| e.to_string())? };
    let cfg = m.child("controller_config");
    let mut added = 0;
    for id in appids {
        let key = id.to_string();
        if cfg.get(&key).is_none() {
            let e = cfg.child(&key);
            e.set("template", TEMPLATE);
            e.set(MARK, "1");
            added += 1;
        }
    }
    Ok((vdf::format_text(&m), added))
}

/// The configset without our entries.
pub fn remove_entries(text: &str) -> Result<String, String> {
    let mut m = vdf::parse_text(text).map_err(|e| e.to_string())?;
    if let Some(Value::Map(cfg)) = m.0.iter_mut().find(|(k, _)| k == "controller_config").map(|(_, v)| v) {
        cfg.0.retain(|(_, v)| !matches!(v, Value::Map(e) if e.str(MARK).is_some()));
    }
    Ok(vdf::format_text(&m))
}

/// Appids that have our layout in some account's configset.
pub fn status(steam: &Path) -> Vec<u32> {
    if !templates(steam).join(TEMPLATE).is_file() {
        return Vec::new();
    }
    let mut out: Vec<u32> = configsets(steam)
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| vdf::parse_text(&t).ok())
        .flat_map(|m| {
            m.map("controller_config")
                .map(|c| {
                    c.0.iter()
                        .filter(|(_, v)| matches!(v, Value::Map(e) if e.str(MARK).is_some()))
                        .filter_map(|(k, _)| k.parse().ok())
                        .collect::<Vec<u32>>()
                })
                .unwrap_or_default()
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

fn backup_once(path: &Path) {
    let bak = path.with_extension("vdf.ember-bak");
    if path.is_file() && !bak.exists() {
        let _ = std::fs::copy(path, bak);
    }
}

/// Writes the layout and chooses it for these games in every account; Steam uses it from its
/// next start. Returns how many entries were added (games that already had a layout keep theirs).
pub fn set(steam: &Path, appids: &[u32]) -> Result<usize, String> {
    let valve = std::fs::read_to_string(templates(steam).join(VALVE))
        .map_err(|e| format!("Steam's Gamepad layout was not found ({e})"))?;
    let made = make_template(&valve)?;
    crate::install::write_atomic(&templates(steam).join(TEMPLATE), made.as_bytes()).map_err(|e| e.to_string())?;
    let sets = configsets(steam);
    if sets.is_empty() {
        return Err("no Steam account found on this PC".into());
    }
    let mut added = 0;
    for p in sets {
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        let (out, n) = add_entries(&text, appids)?;
        if n > 0 {
            backup_once(&p);
            if let Some(dir) = p.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            crate::install::write_atomic(&p, out.as_bytes()).map_err(|e| e.to_string())?;
            added += n;
        }
    }
    Ok(added)
}

/// Removes our entries from every account and the layout file; Steam drops it at its next start.
pub fn remove(steam: &Path) -> Result<(), String> {
    for p in configsets(steam) {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let out = remove_entries(&text)?;
        if vdf::parse_text(&out).ok() != vdf::parse_text(&text).ok() {
            crate::install::write_atomic(&p, out.as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    match std::fs::remove_file(templates(steam).join(TEMPLATE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALVE_SAMPLE: &str = "\u{feff}\"controller_mappings\"\n{\n\t\"version\" \"3\"\n\t\"title\" \"#Title\"\n\t\"localization\"\n\t{\n\t\t\"english\"\n\t\t{\n\t\t\t\"title\" \"Gamepad\"\n\t\t}\n\t}\n\t\"group\"\n\t{\n\t\t\"id\" \"0\"\n\t\t\"inputs\"\n\t\t{\n\t\t\t\"button_a\" { \"activators\" { \"Full_Press\" { \"bindings\" { \"binding\" \"xinput_button A\" } } } }\n\t\t}\n\t}\n\t\"group\"\n\t{\n\t\t\"id\" \"7\"\n\t\t\"inputs\"\n\t\t{\n\t\t\t\"button_back_left\" { \"activators\" { \"Full_Press\" { \"bindings\" { } } } }\n\t\t\t\"button_back_right\" { \"activators\" { \"Full_Press\" { \"bindings\" { } } } }\n\t\t\t\"button_back_left_upper\" { \"activators\" { \"Full_Press\" { \"bindings\" { } } } }\n\t\t\t\"button_back_right_upper\" { \"activators\" { \"Full_Press\" { \"bindings\" { } } } }\n\t\t}\n\t}\n\t\"preset\" { \"id\" \"0\" }\n}\n";

    #[test]
    fn the_template_binds_the_four_back_buttons_and_keeps_the_rest() {
        let out = make_template(VALVE_SAMPLE).unwrap();
        let m = vdf::parse_text(&out).unwrap();
        let root = m.map("controller_mappings").unwrap();
        assert_eq!(root.str("title"), Some(TITLE));
        assert!(root.get("localization").is_none());
        assert_eq!(root.0.iter().filter(|(k, _)| k == "group").count(), 2, "both groups kept");
        assert!(out.contains("xinput_button A"));
        let switches = root
            .0
            .iter()
            .filter_map(|(k, v)| match v {
                Value::Map(g) if k == "group" && g.str("id") == Some("7") => Some(g),
                _ => None,
            })
            .next()
            .unwrap();
        for (button, binding) in BACK {
            let b = switches.path(&["inputs", button, "activators", "Full_Press", "bindings"]).unwrap();
            assert_eq!(b.str("binding"), Some(binding), "{button}");
        }
        assert!(make_template("\"controller_mappings\" { \"group\" { \"inputs\" { } } }").is_err(), "no back buttons");
    }

    #[test]
    fn entries_go_only_where_the_player_has_none_and_come_out_alone() {
        let mine = "\"controller_config\"\n{\n\t\"310950\"\n\t{\n\t\t\"template\"\t\t\"controller_generic_gamepad_joystick.vdf\"\n\t}\n}\n";
        let (out, n) = add_entries(mine, &[45760, 310950]).unwrap();
        assert_eq!(n, 1, "the player's own choice for 310950 stays");
        let m = vdf::parse_text(&out).unwrap();
        let cfg = m.map("controller_config").unwrap();
        assert_eq!(cfg.path(&["45760"]).unwrap().str("template"), Some(TEMPLATE));
        assert_eq!(cfg.path(&["310950"]).unwrap().str("template"), Some("controller_generic_gamepad_joystick.vdf"));
        assert_eq!(add_entries(&out, &[45760]).unwrap().1, 0, "added once");
        assert_eq!(vdf::parse_text(&remove_entries(&out).unwrap()), vdf::parse_text(mine));

        let (empty, n) = add_entries("\"controller_config\"\n{\n}\n", &[209120]).unwrap();
        assert_eq!(n, 1);
        assert!(empty.contains("\"209120\""));
        assert_eq!(add_entries("", &[1]).unwrap().1, 1, "no file yet");
    }
}
