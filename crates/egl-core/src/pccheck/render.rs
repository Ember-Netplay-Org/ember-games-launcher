//! The report as plain text: summary first, then the facts per area.

use super::{Facts, Finding, Level};
use std::fmt::Write;

fn kv(s: &mut String, k: &str, v: impl std::fmt::Display) {
    let _ = writeln!(s, "  {:<34} {v}", format!("{k}:"));
}

fn opt<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref().map(|x| x.to_string()).unwrap_or_else(|| "?".into())
}

fn yes(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "On",
        Some(false) => "Off",
        None => "?",
    }
}

fn section(s: &mut String, title: &str) {
    let _ = writeln!(s, "\n{}\n  {title}\n{}", "=".repeat(78), "=".repeat(78));
}

pub fn render(f: &Facts, found: &[Finding], took: std::time::Duration) -> String {
    let mut s = String::new();
    let (y, m, d) = super::ymd(super::today());
    let secs = crate::install::now() % 86_400;
    let _ = writeln!(
        s,
        "EMBER PC CHECK - Ember Games Launcher {} - {y}-{m:02}-{d:02} {:02}:{:02} UTC - took {} ms",
        env!("CARGO_PKG_VERSION"),
        secs / 3600,
        secs / 60 % 60,
        took.as_millis()
    );
    let _ = writeln!(
        s,
        "No user or PC names, serial numbers, IP or MAC addresses, Wi-Fi names or Steam IDs are in this file."
    );
    let problems = found.iter().filter(|x| x.level == Level::Problem).count();
    let checks = found.iter().filter(|x| x.level == Level::Check).count();
    section(&mut s, &format!("SUMMARY: {problems} problem(s), {checks} thing(s) to check"));
    for x in found {
        let tag = match x.level {
            Level::Problem => "[PROBLEM]",
            Level::Check => "[CHECK]",
            Level::Ok => "[OK]",
        };
        let _ = writeln!(s, "{tag:<9} {}: {}", x.area, x.text);
        if !x.fix.is_empty() {
            let _ = writeln!(s, "          Fix: {}", x.fix);
        }
    }

    section(&mut s, "SYSTEM");
    let os = &f.os;
    kv(
        &mut s,
        "System",
        format!("{} {}{}", os.name, os.version, os.build.map(|b| format!(" (build {b})")).unwrap_or_default()),
    );
    if let Some(w) = &os.wine {
        kv(&mut s, "Wine / Proton", w);
    }
    if os.steam_deck {
        kv(&mut s, "Steam Deck", "yes");
    }
    if let Some(h) = os.uptime_hours {
        kv(&mut s, "Time since restart", format!("{} days {} hours", h / 24, h % 24));
    }
    kv(&mut s, "Processor", format!("{} ({} threads)", f.cpu.name.trim(), f.cpu.threads));
    if let (Some(fam), Some(model)) = (f.cpu.family, f.cpu.model) {
        kv(&mut s, "Processor family / model", format!("{fam} / 0x{model:X}"));
    }
    kv(
        &mut s,
        "RAM",
        format!("{:.1} GB, {:.1} GB free", f.ram.total_mb as f64 / 1024.0, f.ram.free_mb as f64 / 1024.0),
    );
    if f.ram.commit_limit_mb > 0 {
        kv(&mut s, "RAM + page file", format!("{:.1} GB", f.ram.commit_limit_mb as f64 / 1024.0));
    }
    kv(&mut s, "Page file", opt(&f.ram.pagefile));
    if cfg!(windows) || f.power.plan.is_some() {
        kv(&mut s, "Power plan", opt(&f.power.plan));
    }
    kv(
        &mut s,
        "Power",
        match (f.power.on_battery, f.power.laptop) {
            (Some(true), _) => "battery",
            (Some(false), Some(true)) if os.steam_deck => "on the charger",
            (Some(false), Some(true)) => "laptop on the charger",
            (Some(false), _) => "mains",
            _ => "?",
        },
    );
    if let Some(q) = f.qpc_hz {
        kv(&mut s, "Timer frequency", format!("{q} Hz"));
    }

    section(&mut s, "GRAPHICS AND MONITORS");
    for (i, g) in f.gpus.iter().enumerate() {
        kv(&mut s, &format!("Graphics {}", i + 1), format!("{} ({})", g.name, g.vendor));
        kv(&mut s, "  Driver", format!("{}, dated {}", g.driver, opt(&g.driver_date)));
        if let Some(v) = g.vram_mb {
            kv(&mut s, "  Video memory", format!("{:.1} GB", v as f64 / 1024.0));
        }
        if let Some(h) = g.has_screen {
            kv(&mut s, "  Monitor attached", if h { "yes" } else { "no" });
        }
    }
    for (i, m) in f.monitors.iter().enumerate() {
        let _ = writeln!(s);
        kv(
            &mut s,
            &format!("Monitor {}{}", i + 1, if m.primary { " (main)" } else { "" }),
            format!("{}{}", m.name, m.code.as_deref().map(|c| format!(" [{c}]")).unwrap_or_default()),
        );
        kv(&mut s, "  Resolution / refresh", format!("{}x{} @ {:.3} Hz", m.width, m.height, m.hz));
        kv(&mut s, "  Aspect ratio", format!("{:.2}:1", m.aspect()));
        if let Some(x) = m.max_hz_at_res {
            kv(&mut s, "  Highest refresh at this size", format!("{x} Hz"));
        }
        if let Some((w, h, hz)) = m.max_mode {
            kv(&mut s, "  Highest mode offered", format!("{w}x{h} up to {hz} Hz"));
        }
        if let Some(c) = &m.connection {
            kv(&mut s, "  Connected by", c);
        }
        if let Some(c) = &m.scaling {
            kv(&mut s, "  Scaling", c);
        }
        if cfg!(windows) || m.hdr.is_some() {
            kv(&mut s, "  HDR", yes(m.hdr));
        }
        if let Some(p) = m.scale_percent {
            kv(&mut s, "  Windows scaling", format!("{p}%"));
        }
    }
    let g = &f.graphics;
    if cfg!(windows) {
        let _ = writeln!(s);
        kv(&mut s, "GPU scheduling (HAGS)", yes(g.hags));
        kv(&mut s, "Game Mode", yes(g.game_mode));
        kv(
            &mut s,
            "Game Bar capture / background",
            format!("{} / {}", yes(g.game_bar_capture), yes(g.background_recording)),
        );
        kv(
            &mut s,
            "Windows VRR / windowed optimizations",
            format!("{} / {}", yes(g.windows_vrr), yes(g.windowed_optimizations)),
        );
        if g.mpo_disabled {
            kv(&mut s, "Multiplane overlay", "disabled by a registry tweak");
        }
        if let Some(p) = g.gpu_preference {
            kv(
                &mut s,
                "Windows GPU choice for the game",
                match p {
                    1 => "power saving",
                    2 => "high performance",
                    _ => "Windows decides",
                },
            );
        }
    }

    section(&mut s, "SECURITY, NETWORK, BACKGROUND");
    for a in &f.antivirus {
        kv(
            &mut s,
            "Antivirus",
            format!(
                "{} ({}{})",
                a.name,
                if a.enabled { "on" } else { "off" },
                if a.up_to_date { "" } else { ", out of date" }
            ),
        );
    }
    let n = &f.network;
    kv(&mut s, "Internet goes through", format!("{} ({})", opt(&n.kind), opt(&n.adapter)));
    if let Some(l) = n.link_mbps {
        kv(&mut s, "Link speed", format!("{l} Mbps"));
    }
    if let Some(c) = &n.category {
        kv(&mut s, "Network profile", c);
    }
    for v in &n.vpn_up {
        kv(&mut s, "Other VPN / virtual adapter up", v);
    }
    kv(
        &mut s,
        "Known programs running",
        if f.apps.is_empty() {
            "none".into()
        } else {
            f.apps.iter().map(|a| a.label.as_str()).collect::<Vec<_>>().join(", ")
        },
    );

    if let Some(c) = f.connection.as_ref().filter(|c| !c.relays.is_empty() || !c.services.is_empty()) {
        section(&mut s, "CONNECTION TO THE MODS' SERVERS");
        let ms = |v: Option<f64>| v.map(|x| format!("{x:.0} ms")).unwrap_or_else(|| "-".into());
        for r in &c.relays {
            match &r.error {
                Some(e) => kv(&mut s, &r.name, format!("not measured: {e}")),
                None => kv(
                    &mut s,
                    &r.name,
                    format!(
                        "{} ping, {:.0}% loss ({} of {}), {} jitter (UDP)",
                        ms(r.ms),
                        r.loss_percent(),
                        r.sent - r.received.min(r.sent),
                        r.sent,
                        ms(r.jitter_ms)
                    ),
                ),
            }
        }
        for x in &c.services {
            kv(
                &mut s,
                &x.name,
                match x.ms {
                    Some(v) => format!("answers, {v:.0} ms (TCP connect)"),
                    None => format!("no answer: {}", x.error.as_deref().unwrap_or("?")),
                },
            );
        }
    }

    if let Some(gm) = &f.game {
        section(&mut s, &format!("GAME: {}", gm.name));
        kv(&mut s, "Exe", &gm.exe_name);
        if let Some(d) = &gm.drive {
            kv(&mut s, "Drive", d);
        }
        kv(
            &mut s,
            "In a Steam library / Program Files",
            format!(
                "{} / {}",
                if gm.in_steamapps { "yes" } else { "no" },
                if gm.in_program_files { "yes" } else { "no" }
            ),
        );
        if let Some(l) = gm.exe_large_address_aware {
            kv(&mut s, "Exe may use 4 GB (large address aware)", if l { "yes" } else { "no" });
        }
        kv(
            &mut s,
            "Compatibility settings",
            if gm.compat_flags.is_empty() { "none".into() } else { gm.compat_flags.join(" ") },
        );
        kv(&mut s, "Steam launch options", gm.launch_options.as_deref().unwrap_or("none"));
        if let Some(p) = &gm.proton {
            kv(&mut s, "Proton", p);
        }
        let _ = writeln!(s, "  Extra files in the game folder:");
        if gm.extra_files.is_empty() {
            let _ = writeln!(s, "    none");
        }
        for x in &gm.extra_files {
            let _ = writeln!(
                s,
                "    {:<28} {:>10}  {}",
                x.name,
                if x.size > 0 { format!("{} KB", x.size.div_ceil(1024)) } else { String::new() },
                x.note
            );
        }
        kv(
            &mut s,
            "Mod folder",
            if gm.mod_folder_found { "found" } else { "not found (not installed by the launcher?)" },
        );
        if gm.mod_folder_found {
            kv(
                &mut s,
                "  Missing mod files",
                if gm.mod_missing.is_empty() { "none".into() } else { gm.mod_missing.join(", ") },
            );
            kv(&mut s, "  Read-only files", gm.mod_read_only);
        }
        if let Some(u) = &gm.usf4 {
            let _ = writeln!(
                s,
                "\n  Game config.ini ({} cop{} found):",
                u.config_copies,
                if u.config_copies == 1 { "y" } else { "ies" }
            );
            for l in &u.config_lines {
                let _ = writeln!(s, "    {l}");
            }
            let _ = writeln!(s, "\n  Ember settings (settings.json):");
            if u.ember.is_empty() {
                let _ = writeln!(s, "    not found");
            }
            for (k, v) in &u.ember {
                let _ = writeln!(s, "    {k:<22} {v}");
            }
            let _ = writeln!(s, "\n  Game sessions in Ember's logs (newest first; another build revision = another Ember build), from {}:", if u.logs_read.is_empty() { "no logs".into() } else { u.logs_read.join(", ") });
            for x in u.sessions.iter().rev().take(8) {
                let _ = writeln!(
                    s,
                    "    {} to {} ({} min)  build {}",
                    x.start,
                    &x.end[x.end.len().saturating_sub(8)..],
                    x.minutes,
                    x.revision.as_deref().unwrap_or("?")
                );
                for p in &x.picture {
                    let _ = writeln!(s, "      {}", crate::logs::redact(p));
                }
                if !x.rates.is_empty() {
                    let mut worst: Vec<_> = x.rates.iter().collect();
                    worst.sort_by_key(|r| std::cmp::Reverse(r.late));
                    let _ = writeln!(
                        s,
                        "      {} frame-rate line(s), one per minute{}:",
                        x.rates.len(),
                        if x.rates.len() > 3 { ", the 3 with most late frames" } else { "" }
                    );
                    for r in worst.into_iter().take(3) {
                        let _ = writeln!(
                            s,
                            "        {}{}",
                            r.text,
                            if r.loading { "  [start-up or loading screen in this minute]" } else { "" }
                        );
                    }
                }
            }
        }
    }
    if !f.unreadable.is_empty() {
        section(&mut s, "NOT READABLE");
        for u in &f.unreadable {
            let _ = writeln!(s, "  {}", crate::logs::redact(u));
        }
    }
    crate::logs::redact(&s)
}
