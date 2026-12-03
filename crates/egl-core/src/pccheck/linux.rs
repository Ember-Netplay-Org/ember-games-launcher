//! Linux and Steam Deck: what /proc and /sys say. The game itself runs in
//! Proton; its own facts (config.ini, Ember settings) come from the prefix.

use super::{Cpu, Facts, Gpu, Monitor, Os};
use std::path::Path;

fn read(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

pub fn collect() -> Facts {
    let mut f = Facts::default();
    let release = read("/etc/os-release").unwrap_or_default();
    let field = |k: &str| {
        release.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(|v| v.trim_matches('"').to_string())
    };
    let board = read("/sys/devices/virtual/dmi/id/board_name").unwrap_or_default();
    f.os = Os {
        name: field("PRETTY_NAME").or_else(|| field("NAME")).unwrap_or_else(|| "Linux".into()),
        version: format!("kernel {}", read("/proc/sys/kernel/osrelease").unwrap_or_default()),
        steam_deck: std::env::var("SteamDeck").is_ok_and(|v| v == "1")
            || matches!(board.as_str(), "Jupiter" | "Galileo"),
        uptime_hours: read("/proc/uptime").and_then(|u| u.split('.').next()?.parse::<u64>().ok()).map(|s| s / 3600),
        ..Default::default()
    };
    let cpuinfo = read("/proc/cpuinfo").unwrap_or_default();
    let cpu = |k: &str| {
        cpuinfo.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_once(':')).map(|(_, v)| v.trim().to_string())
    };
    f.cpu = Cpu {
        name: cpu("model name").unwrap_or_default(),
        vendor: match cpu("vendor_id").as_deref() {
            Some("GenuineIntel") => "Intel".into(),
            Some("AuthenticAMD") => "AMD".into(),
            other => other.unwrap_or_default().to_string(),
        },
        family: cpu("cpu family").and_then(|v| v.parse().ok()),
        model: cpu("model\t").or_else(|| cpu("model ")).and_then(|v| v.parse().ok()),
        threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
    };
    let mem = read("/proc/meminfo").unwrap_or_default();
    let kb = |k: &str| {
        mem.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    f.ram.total_mb = kb("MemTotal:") / 1024;
    f.ram.free_mb = kb("MemAvailable:") / 1024;
    f.ram.commit_limit_mb = (kb("MemTotal:") + kb("SwapTotal:")) / 1024;
    f.ram.pagefile =
        Some(if kb("SwapTotal:") == 0 { "off".into() } else { format!("swap {} MB", kb("SwapTotal:") / 1024) });
    // Power: any battery discharging.
    for e in std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten() {
        let p = e.path();
        match read(p.join("type")).as_deref() {
            Some("Battery") => {
                f.power.laptop = Some(true);
                if read(p.join("status")).as_deref() == Some("Discharging") {
                    f.power.on_battery = Some(true);
                } else if f.power.on_battery.is_none() {
                    f.power.on_battery = Some(false);
                }
            }
            Some("Mains") if f.power.on_battery.is_none() => {
                f.power.on_battery = Some(read(p.join("online")).as_deref() == Some("0"))
            }
            _ => {}
        }
    }
    f.power.plan = read("/sys/firmware/acpi/platform_profile");
    // Graphics: PCI display devices and their kernel driver.
    for e in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let dev = e.path().join("device");
        let vendor = read(dev.join("vendor")).unwrap_or_default();
        let device = read(dev.join("device")).unwrap_or_default();
        let driver = std::fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        if vendor.is_empty() {
            continue; // not a PCI card (WSL's virtual device, simple framebuffers)
        }
        let vendor_name = match vendor.as_str() {
            "0x10de" => "NVIDIA",
            "0x1002" => "AMD",
            "0x8086" => "Intel",
            _ => "other",
        };
        let version = match driver.as_str() {
            "nvidia" => read("/sys/module/nvidia/version"),
            _ => None,
        };
        let has_screen = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().any(|c| {
            let n = c.file_name().to_string_lossy().into_owned();
            n.starts_with(&format!("{name}-")) && read(c.path().join("status")).as_deref() == Some("connected")
        });
        let id = device.trim_start_matches("0x");
        f.gpus.push(Gpu {
            name: if f.os.steam_deck && vendor_name == "AMD" {
                format!("Steam Deck graphics ({id})")
            } else {
                format!("{vendor_name} {id}")
            },
            vendor: vendor_name.into(),
            driver: format!("{driver}{}", version.map(|v| format!(" {v}")).unwrap_or_default()),
            has_screen: Some(has_screen),
            ..Default::default()
        });
    }
    f.monitors = monitors();
    // Network: the interface of the default route.
    let route = read("/proc/net/route").unwrap_or_default();
    if let Some(iface) = route
        .lines()
        .skip(1)
        .find(|l| l.split_whitespace().nth(1) == Some("00000000"))
        .and_then(|l| l.split_whitespace().next())
    {
        let sys = Path::new("/sys/class/net").join(iface);
        f.network.kind = Some(
            if sys.join("wireless").exists() || sys.join("phy80211").exists() {
                "Wi-Fi"
            } else if iface.starts_with("tun") || iface.starts_with("wg") || iface.starts_with("tailscale") {
                "VPN"
            } else if iface.starts_with("usb") || iface.starts_with("rndis") {
                "Phone"
            } else if sys.join("device").exists() {
                "Ethernet"
            } else {
                "Other"
            }
            .into(),
        );
        f.network.adapter = Some(iface.to_string());
        f.network.link_mbps =
            read(sys.join("speed")).and_then(|s| s.parse::<i64>().ok()).filter(|s| *s > 0).map(|s| s as u64);
    }
    f
}

/// Connected screens from DRM: EDID name and maker code, preferred mode, connection.
fn monitors() -> Vec<Monitor> {
    let mut out: Vec<(String, Monitor)> = Vec::new();
    for c in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let n = c.file_name().to_string_lossy().into_owned();
        let Some((_, port)) = n.split_once('-') else { continue };
        if read(c.path().join("status")).as_deref() != Some("connected") {
            continue;
        }
        let edid = std::fs::read(c.path().join("edid")).unwrap_or_default();
        let mut m = parse_edid(&edid).unwrap_or_default();
        let kind = port.rsplit_once('-').map(|(k, _)| k).unwrap_or(port);
        m.connection = Some(
            match kind {
                "eDP" | "LVDS" | "DSI" => "built-in screen",
                k if k.starts_with("DP") => "DisplayPort",
                k if k.starts_with("HDMI") => "HDMI",
                k if k.starts_with("DVI") => "DVI",
                k => k,
            }
            .into(),
        );
        if m.name.is_empty() {
            m.name = port.to_string();
        }
        // A portrait panel turned sideways (the Steam Deck LCD): show it as the player sees it.
        if m.connection.as_deref() == Some("built-in screen") && m.height > m.width {
            (m.width, m.height) = (m.height, m.width);
            m.scaling = Some("portrait panel, turned".into());
        }
        out.push((n, m));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    let mut v: Vec<Monitor> = out.into_iter().map(|(_, m)| m).collect();
    // The built-in screen counts as the main one, else the first.
    let main = v.iter().position(|m| m.connection.as_deref() == Some("built-in screen")).unwrap_or(0);
    if let Some(m) = v.get_mut(main) {
        m.primary = true;
    }
    v
}

/// Name, maker/product code (never the serial) and the preferred mode of an EDID block.
pub fn parse_edid(e: &[u8]) -> Option<Monitor> {
    if e.len() < 128 || e[..8] != [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0] {
        return None;
    }
    let maker = u16::from_be_bytes([e[8], e[9]]);
    let letter = |s: u16| char::from(b'A' - 1 + (s & 0x1F) as u8);
    let code = format!(
        "{}{}{} 0x{:04X}",
        letter(maker >> 10),
        letter(maker >> 5),
        letter(maker),
        u16::from_le_bytes([e[10], e[11]])
    );
    let mut m = Monitor { code: Some(code), ..Default::default() };
    for d in e[54..126].chunks(18) {
        let clock = u16::from_le_bytes([d[0], d[1]]) as f64 * 10_000.0;
        if clock > 0.0 {
            if m.width == 0 {
                let ha = d[2] as u32 | ((d[4] as u32 >> 4) << 8);
                let hb = d[3] as u32 | ((d[4] as u32 & 0xF) << 8);
                let va = d[5] as u32 | ((d[7] as u32 >> 4) << 8);
                let vb = d[6] as u32 | ((d[7] as u32 & 0xF) << 8);
                if ha > 0 && va > 0 {
                    m.width = ha;
                    m.height = va;
                    m.hz = clock / ((ha + hb) as f64 * (va + vb) as f64);
                }
            }
        } else if d[3] == 0xFC {
            m.name = String::from_utf8_lossy(&d[5..18]).trim_end_matches(['\n', ' ', '\0']).trim().to_string();
        }
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edid_name_code_and_mode() {
        // 1920x1080 @ 60 Hz: 148.5 MHz, 2200 x 1125 total.
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        e[8..10].copy_from_slice(&[0x4C, 0x2D]); // SAM
        e[10..12].copy_from_slice(&0x71ACu16.to_le_bytes());
        e[12..16].copy_from_slice(&[1, 2, 3, 4]); // serial, never shown
        e[54..72].copy_from_slice(&[0x02, 0x3A, 0x80, 0x18, 0x71, 0x38, 0x2D, 0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        e[72..90].copy_from_slice(&[
            0, 0, 0, 0xFC, 0, b'T', b'E', b'S', b'T', b' ', b'M', b'O', b'N', b'\n', b' ', b' ', b' ', b' ',
        ]);
        let m = parse_edid(&e).unwrap();
        assert_eq!(
            (m.width, m.height, m.name.as_str(), m.code.as_deref()),
            (1920, 1080, "TEST MON", Some("SAM 0x71AC"))
        );
        assert!((m.hz - 60.0).abs() < 0.01, "{}", m.hz);
        assert!(parse_edid(&e[..100]).is_none());
    }
}
