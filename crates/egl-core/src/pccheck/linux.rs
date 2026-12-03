//! Linux and Steam Deck: what /proc and /sys say. The game itself runs in
//! Proton; its own facts (config.ini, Ember settings) come from the prefix.

use super::{Cpu, Facts, Gpu, Os};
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
        f.gpus.push(Gpu {
            name: format!("{vendor_name} {}", device.trim_start_matches("0x")),
            vendor: vendor_name.into(),
            driver: format!("{driver}{}", version.map(|v| format!(" {v}")).unwrap_or_default()),
            has_screen: Some(has_screen),
            ..Default::default()
        });
    }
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
