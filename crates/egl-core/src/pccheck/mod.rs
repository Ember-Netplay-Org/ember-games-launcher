//! PC check: facts about this PC and one game that explain most of the
//! problems players report (input lag, stutter, a stretched picture, crashes,
//! no connection), with a finding and a one-line fix for each known case.
//! The text goes into the log bundle as `<game>/pc-check.txt`.
//!
//! Read only, no administrator, no child processes, no network traffic.
//! Never collected: user or PC names, serial numbers, MAC or IP addresses,
//! Wi-Fi names, Steam account IDs, paths in the user folder.

mod files;
pub mod fix;
pub mod net;
mod render;
mod rules;
mod usf4;

#[cfg(not(windows))]
mod linux;
#[cfg(windows)]
mod win;

pub use render::render;
pub use rules::findings;
pub use usf4::{parse_config_ini, parse_sessions, Session};

use crate::catalog::Game;
use crate::steam::GameInstall;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Facts {
    pub os: Os,
    pub cpu: Cpu,
    pub ram: Ram,
    pub power: Power,
    pub gpus: Vec<Gpu>,
    pub monitors: Vec<Monitor>,
    pub graphics: Graphics,
    /// QueryPerformanceFrequency: 10 MHz is normal, 14.318 MHz means HPET is forced.
    pub qpc_hz: Option<u64>,
    pub antivirus: Vec<Antivirus>,
    pub network: Network,
    /// Known programs that add lag or hook the game, by label.
    pub apps: Vec<App>,
    pub game: Option<GameFacts>,
    /// Steps that could not be read, with the reason.
    pub unreadable: Vec<String>,
    /// Latency and loss to the mods' servers, when measured.
    pub connection: Option<net::Connection>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Os {
    pub name: String,
    pub version: String,
    pub build: Option<u32>,
    pub insider: bool,
    /// Wine version when the launcher runs under Wine / Proton.
    pub wine: Option<String>,
    pub steam_deck: bool,
    pub uptime_hours: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cpu {
    pub name: String,
    pub vendor: String,
    pub family: Option<u32>,
    pub model: Option<u32>,
    pub threads: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Ram {
    pub total_mb: u64,
    pub free_mb: u64,
    /// RAM plus page file: what all programs together may allocate.
    pub commit_limit_mb: u64,
    /// "system managed", "off", or the sizes per drive.
    pub pagefile: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Power {
    pub plan: Option<String>,
    pub on_battery: Option<bool>,
    pub battery_saver: Option<bool>,
    pub laptop: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub driver: String,
    /// yyyy-mm-dd
    pub driver_date: Option<String>,
    pub driver_age_days: Option<u32>,
    pub vram_mb: Option<u64>,
    /// Whether a monitor in use is attached to it (None when unknown).
    pub has_screen: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Monitor {
    pub name: String,
    /// EDID maker and product code, e.g. SAM 0x705C (no serial).
    pub code: Option<String>,
    pub width: u32,
    pub height: u32,
    pub hz: f64,
    pub max_hz_at_res: Option<u32>,
    pub max_mode: Option<(u32, u32, u32)>,
    pub primary: bool,
    pub connection: Option<String>,
    pub scaling: Option<String>,
    pub hdr: Option<bool>,
    pub scale_percent: Option<u32>,
}

impl Monitor {
    pub fn aspect(&self) -> f64 {
        if self.height == 0 {
            0.0
        } else {
            self.width as f64 / self.height as f64
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Graphics {
    pub hags: Option<bool>,
    pub game_mode: Option<bool>,
    pub game_bar_capture: Option<bool>,
    pub background_recording: Option<bool>,
    /// Windows "Variable refresh rate" / "Optimizations for windowed games".
    pub windows_vrr: Option<bool>,
    pub windowed_optimizations: Option<bool>,
    pub mpo_disabled: bool,
    /// Windows per-app GPU choice for the game exe (0 Windows decides, 1 power saving, 2 high performance).
    pub gpu_preference: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Antivirus {
    pub name: String,
    pub enabled: bool,
    pub up_to_date: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Network {
    /// Ethernet, Wi-Fi, VPN, Phone (USB tether), Other.
    pub kind: Option<String>,
    pub adapter: Option<String>,
    pub link_mbps: Option<u64>,
    pub wifi_band: Option<String>,
    /// Other VPN or virtual LAN adapters that are up.
    pub vpn_up: Vec<String>,
    /// Windows network profile of the connected network: Public, Private, Domain.
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct App {
    pub label: String,
    pub severity: Level,
    pub fix: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct GameFacts {
    pub id: String,
    pub name: String,
    pub exe_name: String,
    pub in_program_files: bool,
    pub in_steamapps: bool,
    pub drive: Option<String>,
    /// Large Address Aware bit of the game exe (lets a 32-bit game use 4 GB).
    pub exe_large_address_aware: Option<bool>,
    /// Compatibility tab settings for the game exe (flags only, no path).
    pub compat_flags: Vec<String>,
    /// Files in the game folder that change drawing or input, or do not belong.
    pub extra_files: Vec<ExtraFile>,
    pub launch_options: Option<String>,
    pub proton: Option<String>,
    pub mod_folder_found: bool,
    /// Mod helper programs the catalog expects that are missing (quarantined?).
    pub mod_missing: Vec<String>,
    pub mod_read_only: usize,
    pub usf4: Option<Usf4Facts>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ExtraFile {
    pub name: String,
    pub size: u64,
    pub note: String,
    pub severity: Option<Level>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Usf4Facts {
    /// The game's own config.ini, key -> value with keys upper case.
    pub config: BTreeMap<String, String>,
    pub config_lines: Vec<String>,
    pub config_copies: usize,
    /// Ember's settings.json `netplay` values that matter for lag and display.
    pub ember: BTreeMap<String, String>,
    pub sessions: Vec<Session>,
    pub logs_read: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Problem,
    Check,
    Ok,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Finding {
    pub level: Level,
    pub area: &'static str,
    pub text: String,
    pub fix: String,
    /// A fix the launcher can make itself (`fix::apply`), when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}

/// The PC's own facts (no game).
pub fn pc() -> Facts {
    #[cfg(windows)]
    return win::collect();
    #[cfg(not(windows))]
    return linux::collect();
}

/// A game this report is about: its catalog entry, where Steam has it, and the mod folder.
pub type GameRef<'a> = (&'a Game, Option<&'a GameInstall>, Option<&'a Path>);

/// The PC facts plus one game's.
pub fn with_game(base: &Facts, game: Option<GameRef>) -> Facts {
    let mut f = base.clone();
    if let Some((g, install, mod_dir)) = game {
        f.game = Some(game_facts(g, install, mod_dir, &mut f.unreadable));
        #[cfg(windows)]
        {
            f.graphics.gpu_preference = win::gpu_preference(&f.game.as_ref().unwrap().exe_name);
        }
    }
    f
}

/// Facts and findings as the text that goes into a bundle. `base` is the PC's
/// facts collected once for all games of a bundle.
pub fn report_with(base: &Facts, game: Option<GameRef>) -> String {
    let started = std::time::Instant::now();
    let facts = with_game(base, game);
    let found = findings(&facts);
    render(&facts, &found, started.elapsed())
}

/// The whole report for one game, collected now.
pub fn report(game: Option<GameRef>) -> String {
    let started = std::time::Instant::now();
    let facts = with_game(&pc(), game);
    let found = findings(&facts);
    render(&facts, &found, started.elapsed())
}

fn exe_file(exe: &str) -> String {
    exe.rsplit(['/', '\\']).next().unwrap_or(exe).to_string()
}

fn game_facts(
    game: &Game,
    install: Option<&GameInstall>,
    mod_dir: Option<&Path>,
    unreadable: &mut Vec<String>,
) -> GameFacts {
    let mut g = GameFacts {
        id: game.id.clone(),
        name: game.name.clone(),
        exe_name: game.steam.first().map(|s| exe_file(&s.exe)).unwrap_or_default(),
        ..Default::default()
    };
    if let Some(i) = install {
        let dir = i.dir.to_string_lossy().to_lowercase().replace('\\', "/");
        g.in_program_files = dir.contains("/program files");
        g.in_steamapps = dir.contains("/steamapps/common/");
        g.drive =
            i.dir.components().next().map(|c| c.as_os_str().to_string_lossy().trim_end_matches('\\').to_uppercase());
        if !cfg!(windows) {
            g.drive = None;
        }
        // SF4 Ember runs a large-address-aware copy of the exe when it made one.
        let laa_copy = i.exe.with_extension("ember-laa.exe");
        g.exe_large_address_aware = files::large_address_aware(if laa_copy.is_file() { &laa_copy } else { &i.exe });
        g.extra_files = files::extra_files(&i.dir, &g.exe_name);
        #[cfg(windows)]
        {
            g.compat_flags = win::compat_flags(&g.exe_name);
        }
        let steam = crate::steam::steam_roots();
        g.launch_options = files::launch_options(&steam, i.appid);
        if !cfg!(windows) {
            let last = files::proton_last_run(&i.dir, i.appid).map(|v| format!("Proton {v} last ran the game"));
            g.proton = match (files::proton_for(&steam, i.appid), last) {
                (Some(p), Some(l)) => Some(format!("{p}; {l}")),
                (p, l) => p.or(l),
            };
        }
    }
    if let Some(m) = mod_dir.filter(|m| m.is_dir()) {
        g.mod_folder_found = true;
        g.mod_missing = files::missing(m, &game.module.launcher, &game.id);
        g.mod_read_only = files::read_only_count(m);
    }
    if game.id == "usf4" {
        g.usf4 = Some(usf4::collect(install, unreadable));
    }
    g
}

/// Days since 1970-01-01 as yyyy-mm-dd (civil calendar, UTC).
pub(crate) fn ymd(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// yyyy-mm-dd to days since 1970-01-01.
pub(crate) fn days_from_ymd(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn today() -> i64 {
    (crate::install::now() / 86_400) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(days_from_ymd(2026, 12, 3), 20_790);
        assert_eq!(ymd(20_790), (2026, 12, 3));
        assert_eq!(ymd(days_from_ymd(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn report_runs_on_this_pc_without_a_game() {
        let text = report(None);
        assert!(text.contains("SUMMARY"), "{text}");
        let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
        if user.len() > 2 {
            assert!(!text.to_lowercase().contains(&format!("/{}/", user.to_lowercase())), "{text}");
            assert!(!text.to_lowercase().contains(&format!("\\{}\\", user.to_lowercase())), "{text}");
        }
    }
}
