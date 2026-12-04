//! The game folder and the mod folder: files that hook drawing or input, the
//! exe's PE header, Steam launch options and the Proton version.

use super::{ExtraFile, Level};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Files of the Steam game itself (USF4), so the rest can be listed as extra.
const USF4_FILES: [&str; 12] = [
    "ssfiv.exe",
    "steam_api.dll",
    "cryptopp.dll",
    "curllib.dll",
    "libeay32.dll",
    "libsasl.dll",
    "openldap.dll",
    "sdkencryptedappticket.dll",
    "ssleay32.dll",
    "steam_appid.txt",
    "signature",
    "binkw32.dll",
];

/// File names that load into the game and change drawing, sound or input.
static HOOK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(d3d8|d3d9|d3d10(_1)?|d3d11|d3d12|dxgi|ddraw|opengl32|dinput8?|xinput1_[34]|xinput9_1_0|dsound|winmm|version|winhttp|wininet|msacm32|vorbisfile)\.dll$|^dxvk.*|\.asi$|^reshade|^specialk|^dgvoodoo|^d3d9\.ini$|\.addon(32|64)?$",
    )
    .unwrap()
});

/// Hook DLLs the check knows by a text inside them: (marker, what it is, level). `None` = wanted,
/// listed without a finding or a Fix.
const KNOWN: [(&str, &str, Option<Level>); 3] = [
    ("USF4_Round_BGM.log", "Tom's Round BGM mod: round 2 and 3 music (EX More Stuff puts it in)", None),
    (
        "the benchmark's own numbers",
        "EX More Stuff's benchmark helper, left from a test; it only belongs there while a test runs",
        Some(Level::Check),
    ),
    (
        "ember_d3d9_proxy.log",
        "an Ember test build's drawing proxy (sends the game through DXVK); no SF4 Ember release has it",
        Some(Level::Check),
    ),
];

/// What a hook DLL is, from a marker in its first 4 MB.
fn known(path: &Path) -> Option<(&'static str, Option<Level>)> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(path).ok()?.take(4 << 20).read_to_end(&mut b).ok()?;
    KNOWN.iter().find(|(m, _, _)| b.windows(m.len()).any(|w| w == m.as_bytes())).map(|&(_, note, level)| (note, level))
}

/// The machine and characteristics fields of a PE file's header.
fn pe_header(path: &Path) -> Option<(u16, u16)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let at = u32::from_le_bytes(dos[60..64].try_into().ok()?) as u64;
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut h = [0u8; 24];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"PE\0\0" {
        return None;
    }
    Some((u16::from_le_bytes([h[4], h[5]]), u16::from_le_bytes([h[22], h[23]])))
}

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;
const IMAGE_FILE_LARGE_ADDRESS_AWARE: u16 = 0x0020;

/// Whether a 32-bit exe may use 4 GB of address space (None for 64-bit or unreadable).
pub fn large_address_aware(exe: &Path) -> Option<bool> {
    let (machine, ch) = pe_header(exe)?;
    (machine == IMAGE_FILE_MACHINE_I386).then_some(ch & IMAGE_FILE_LARGE_ADDRESS_AWARE != 0)
}

/// Hook files, mod-loader folders, 64-bit DLLs beside a 32-bit game, and (for
/// USF4) any other file that is not the Steam game's own. Names only.
pub fn extra_files(dir: &Path, exe_name: &str) -> Vec<ExtraFile> {
    let game_is_32 = pe_header(&dir.join(exe_name)).is_some_and(|(m, _)| m == IMAGE_FILE_MACHINE_I386);
    let usf4 = exe_name.eq_ignore_ascii_case("SSFIV.exe");
    let mut out = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let lower = name.to_lowercase();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if matches!(lower.as_str(), "scripts" | "plugins" | "reshade-shaders" | "shaders" | "specialk" | "dxvk") {
                out.push(ExtraFile {
                    name: format!("{name}/"),
                    size: 0,
                    note: "mod loader or shader folder".into(),
                    severity: None,
                });
            }
            continue;
        }
        let size = meta.len();
        let dll = lower.ends_with(".dll") || lower.ends_with(".asi");
        let wrong_bits = dll && game_is_32 && pe_header(&e.path()).is_some_and(|(m, _)| m == IMAGE_FILE_MACHINE_AMD64);
        if wrong_bits {
            out.push(ExtraFile {
                name,
                size,
                note: "64-bit file beside a 32-bit game".into(),
                severity: Some(Level::Problem),
            });
        } else if let Some((note, severity)) = HOOK.is_match(&name).then(|| known(&e.path())).flatten() {
            out.push(ExtraFile { name, size, note: note.into(), severity });
        } else if HOOK.is_match(&name) {
            let note = if lower.starts_with("dxvk") {
                "DXVK (Vulkan drawing)"
            } else if lower == "d3d9.dll" {
                "replaces the game's drawing (ReShade, Special K, DXVK, ...)"
            } else if lower.starts_with("reshade") || lower.contains(".addon") {
                "ReShade"
            } else if lower.starts_with("specialk") {
                "Special K"
            } else if lower.ends_with(".asi") {
                "ASI mod (loaded into the game)"
            } else {
                "loads into the game"
            };
            out.push(ExtraFile { name, size, note: note.into(), severity: Some(Level::Check) });
        } else if usf4 && !USF4_FILES.contains(&lower.as_str()) {
            let note = if lower.contains(".ember-laa.") && lower.ends_with(".exe") {
                "SF4 Ember's large-address copy of the game"
            } else if lower.ends_with("_d3d9.log") {
                "DXVK log"
            } else {
                ""
            };
            out.push(ExtraFile { name, size, note: note.into(), severity: None });
        }
    }
    out
}

/// Files the mod needs that are not in its folder (antivirus quarantine).
pub fn missing(mod_dir: &Path, launcher: &str, game_id: &str) -> Vec<String> {
    let mut need = vec![launcher.to_string()];
    if game_id == "usf4" {
        need.extend(["Sidecar.dll", "sf4-net.exe"].map(String::from));
    }
    need.into_iter().filter(|n| !mod_dir.join(n).is_file()).collect()
}

/// Read-only files in the mod folder (they stop updates).
pub fn read_only_count(mod_dir: &Path) -> usize {
    let mut n = 0;
    let mut stack = vec![mod_dir.to_path_buf()];
    let mut seen = 0;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 20_000 {
                return n;
            }
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else if m.permissions().readonly() {
                n += 1;
            }
        }
    }
    n
}

/// localconfig.vdf files of the Steam accounts on this PC, newest first.
fn localconfigs(steam: &[PathBuf]) -> Vec<PathBuf> {
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = steam
        .iter()
        .flat_map(|s| crate::steam::users(s))
        .map(|u| u.join("config/localconfig.vdf"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter().map(|(_, p)| p).collect()
}

/// The game's Steam launch options for the account that used Steam last.
pub fn launch_options(steam: &[PathBuf], appid: u32) -> Option<String> {
    let text = std::fs::read_to_string(localconfigs(steam).first()?).ok()?;
    launch_options_in(&text, appid)
}

pub fn launch_options_in(text: &str, appid: u32) -> Option<String> {
    let root = crate::vdf::parse_text(text).ok()?;
    let store = root.map("UserLocalConfigStore")?;
    let app = store.path(&["Software", "Valve", "Steam", "apps", &appid.to_string()])?;
    app.str("LaunchOptions").map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// The compatibility tool Steam runs the game with (Linux): Proton version.
pub fn proton_for(steam: &[PathBuf], appid: u32) -> Option<String> {
    steam.iter().find_map(|s| {
        let text = std::fs::read_to_string(s.join("config/config.vdf")).ok()?;
        proton_in(&text, appid)
    })
}

/// The Proton that last ran the game's prefix (`compatdata/<appid>/version`, e.g. 11.0-100).
pub fn proton_last_run(game_dir: &Path, appid: u32) -> Option<String> {
    let lib = game_dir.ancestors().find(|a| a.file_name().is_some_and(|n| n == "steamapps"))?;
    let v = std::fs::read_to_string(lib.join("compatdata").join(appid.to_string()).join("version")).ok()?;
    Some(v.trim().to_string()).filter(|v| !v.is_empty() && v.len() < 40)
}

pub fn proton_in(text: &str, appid: u32) -> Option<String> {
    let root = crate::vdf::parse_text(text).ok()?;
    let map = root.path(&["InstallConfigStore", "Software", "Valve", "Steam", "CompatToolMapping"])?;
    let pick = |id: &str| map.map(id).and_then(|m| m.str("name")).filter(|n| !n.is_empty()).map(String::from);
    // "0" is the default tool for every game.
    pick(&appid.to_string()).or_else(|| pick("0").map(|n| format!("{n} (Steam default)")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(machine: u16, ch: u16) -> Vec<u8> {
        let mut b = vec![0u8; 0x80 + 24];
        b[0] = b'M';
        b[1] = b'Z';
        b[60..64].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        b[0x80 + 22..0x80 + 24].copy_from_slice(&ch.to_le_bytes());
        b
    }

    #[test]
    fn game_folder_lists_hooks_wrong_bits_and_strangers() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("SSFIV.exe"), pe(IMAGE_FILE_MACHINE_I386, 0x0102)).unwrap();
        std::fs::write(t.path().join("steam_api.dll"), pe(IMAGE_FILE_MACHINE_I386, 0)).unwrap();
        std::fs::write(t.path().join("d3d9.dll"), pe(IMAGE_FILE_MACHINE_I386, 0)).unwrap();
        std::fs::write(t.path().join("helper.dll"), pe(IMAGE_FILE_MACHINE_AMD64, 0)).unwrap();
        std::fs::write(t.path().join("imgui.ini"), "x").unwrap();
        std::fs::create_dir(t.path().join("reshade-shaders")).unwrap();
        let x = extra_files(t.path(), "SSFIV.exe");
        let get = |n: &str| x.iter().find(|f| f.name == n).cloned();
        assert_eq!(get("d3d9.dll").unwrap().severity, Some(Level::Check));
        assert_eq!(get("helper.dll").unwrap().severity, Some(Level::Problem));
        assert_eq!(get("imgui.ini").unwrap().severity, None);
        assert!(get("reshade-shaders/").is_some());
        assert!(get("steam_api.dll").is_none() && get("SSFIV.exe").is_none());
        assert_eq!(large_address_aware(&t.path().join("SSFIV.exe")), Some(false));
        std::fs::write(t.path().join("SSFIV.exe"), pe(IMAGE_FILE_MACHINE_I386, 0x0122)).unwrap();
        assert_eq!(large_address_aware(&t.path().join("SSFIV.exe")), Some(true));
    }

    #[test]
    fn known_hooks_are_named_and_round_bgm_is_left_alone() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("SSFIV.exe"), pe(IMAGE_FILE_MACHINE_I386, 0)).unwrap();
        let with = |text: &str| [pe(IMAGE_FILE_MACHINE_I386, 0), b"..\\".to_vec(), text.as_bytes().to_vec()].concat();
        std::fs::write(t.path().join("dinput8.dll"), with("USF4_Round_BGM.log")).unwrap();
        std::fs::write(t.path().join("d3d9.dll"), with("ember_d3d9_proxy.log")).unwrap();
        let x = extra_files(t.path(), "SSFIV.exe");
        let get = |n: &str| x.iter().find(|f| f.name == n).cloned().unwrap();
        assert_eq!(get("dinput8.dll").severity, None, "the round music mod gets no Fix");
        assert!(get("dinput8.dll").note.starts_with("Tom's Round BGM"));
        assert_eq!(get("d3d9.dll").severity, Some(Level::Check));
        assert!(get("d3d9.dll").note.contains("Ember test build"));
        std::fs::write(t.path().join("dinput8.dll"), with("the benchmark's own numbers")).unwrap();
        let x = extra_files(t.path(), "SSFIV.exe");
        assert!(x
            .iter()
            .any(|f| f.name == "dinput8.dll" && f.severity == Some(Level::Check) && f.note.contains("benchmark")));
    }

    #[test]
    fn missing_helper_is_named() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("Launcher.exe"), "x").unwrap();
        std::fs::write(t.path().join("Sidecar.dll"), "x").unwrap();
        assert_eq!(missing(t.path(), "Launcher.exe", "usf4"), vec!["sf4-net.exe"]);
        assert!(missing(t.path(), "Launcher.exe", "sfv").is_empty());
    }

    #[test]
    fn steam_launch_options_and_proton() {
        let lc = r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" { "45760" { "LaunchOptions" "-dx9 %command%" } } } } } }"#;
        assert_eq!(launch_options_in(lc, 45760).as_deref(), Some("-dx9 %command%"));
        assert_eq!(launch_options_in(lc, 1), None);
        let cfg = r#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "CompatToolMapping" {
            "0" { "name" "proton_experimental" }
            "45760" { "name" "proton_9" } } } } } }"#;
        assert_eq!(proton_in(cfg, 45760).as_deref(), Some("proton_9"));
        assert_eq!(proton_in(cfg, 357190).as_deref(), Some("proton_experimental (Steam default)"));
    }
}
