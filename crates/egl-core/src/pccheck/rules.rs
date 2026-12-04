//! Facts -> findings. Each rule comes from a case players reported.

use super::{Facts, Finding, Level, Monitor, Usf4Facts};

struct Out(Vec<Finding>);

impl Out {
    fn add(&mut self, level: Level, area: &'static str, text: impl Into<String>, fix: impl Into<String>) {
        self.0.push(Finding { level, area, text: text.into(), fix: fix.into(), action: None });
    }
    fn problem(&mut self, area: &'static str, text: impl Into<String>, fix: impl Into<String>) {
        self.add(Level::Problem, area, text, fix);
    }
    fn check(&mut self, area: &'static str, text: impl Into<String>, fix: impl Into<String>) {
        self.add(Level::Check, area, text, fix);
    }
    fn ok(&mut self, area: &'static str, text: impl Into<String>) {
        self.add(Level::Ok, area, text, "");
    }
    /// The launcher can fix the finding just added (`fix::apply(id)`).
    fn act(&mut self, id: impl Into<String>) {
        if let Some(last) = self.0.last_mut() {
            last.action = Some(id.into());
        }
    }
}

/// All findings, problems first.
pub fn findings(f: &Facts) -> Vec<Finding> {
    let mut o = Out(Vec::new());
    system(f, &mut o);
    graphics(f, &mut o);
    let main = f.monitors.iter().find(|m| m.primary).or(f.monitors.first());
    if let Some(m) = main {
        display(f, m, &mut o);
    }
    security_and_network(f, &mut o);
    connection(f, &mut o);
    for a in &f.apps {
        o.add(a.severity, "Background", format!("{} is running.", a.label), a.fix.clone());
    }
    if let Some(g) = &f.game {
        game(f, g, &mut o);
        if let Some(u) = &g.usf4 {
            usf4(f, g, u, main, &mut o);
        }
    }
    let mut v = o.0;
    v.sort_by_key(|x| x.level);
    v
}

fn system(f: &Facts, o: &mut Out) {
    let p = &f.power;
    if p.on_battery == Some(true) {
        o.problem(
            "Power",
            "The PC runs on battery.",
            "Plug in the charger: on battery Windows slows the processor and graphics, and frames come late.",
        );
    } else if p.on_battery == Some(false) && p.laptop == Some(true) {
        o.ok("Power", if f.os.steam_deck { "Steam Deck on the charger." } else { "Laptop on the charger." });
    }
    if p.battery_saver == Some(true) {
        o.problem("Power", "Battery saver is on.", "Turn it off while playing (Settings > System > Power & battery).");
    }
    if let Some(plan) = &p.plan {
        if plan.to_lowercase().contains("power saver") {
            o.check("Power", format!("Power plan: {plan}."), "Choose Balanced or High performance while playing.");
        }
    }
    if f.os.insider {
        o.check(
            "Windows",
            format!("Windows Insider (preview) build {}.", f.os.build.unwrap_or(0)),
            "Insider builds have come with graphics driver crashes for Ember players. If the game crashes, a normal Windows release is the first thing to try.",
        );
    }
    // 13th/14th gen Intel desktop (Raptor Lake, family 6 model 0xB7 / 0xBF): unstable without the microcode fix.
    if f.cpu.vendor.contains("Intel") && f.cpu.family == Some(6) && matches!(f.cpu.model, Some(0xB7 | 0xBF)) {
        o.check(
            "PC",
            format!("{} is a 13th/14th gen Intel desktop processor.", f.cpu.name.trim()),
            "Update the motherboard BIOS (Intel microcode 0x12B or newer): without it these processors can become unstable and crash games, often inside the graphics driver.",
        );
    }
    match f.ram.pagefile.as_deref() {
        Some("off") => o.problem(
            "Memory",
            "The page file is off.",
            "Set it back to \"System managed\" (System > About > Advanced system settings > Performance > Advanced > Virtual memory): without it the game can crash when it asks for memory.",
        ),
        _ if f.ram.commit_limit_mb > 0 && f.ram.commit_limit_mb < 8192 => o.check(
            "Memory",
            format!("RAM plus page file is only {} GB.", f.ram.commit_limit_mb / 1024),
            "Let Windows manage the page file size; a small fixed page file can make the game crash when saving or loading.",
        ),
        _ => {}
    }
    match f.qpc_hz {
        Some(14_318_180) => o.check(
            "Timing",
            "Windows uses the HPET timer for all timing (useplatformclock).",
            "This usually adds stutter. In an administrator command prompt: bcdedit /deletevalue useplatformclock, then restart.",
        ),
        Some(3_579_545) => o.check("Timing", "Windows uses the slow ACPI timer.", "Ask support: this is unusual and can cause stutter."),
        _ => {}
    }
}

fn graphics(f: &Facts, o: &mut Out) {
    let with_screen = f.gpus.iter().any(|g| g.has_screen == Some(true));
    for g in &f.gpus {
        if g.vendor == "Microsoft" || g.name.contains("Basic Display") {
            o.problem(
                "Graphics",
                format!("Windows uses the basic display driver ({}).", g.name),
                "Install the graphics driver from NVIDIA, AMD or Intel; without it the game runs badly.",
            );
            continue;
        }
        // A desktop's built-in graphics with no screen does not run the game.
        if g.has_screen == Some(false) && with_screen && f.power.laptop != Some(true) {
            continue;
        }
        match g.driver_age_days {
            Some(d) if d > 730 => o.problem(
                "Graphics",
                format!("{} driver is {:.1} years old.", g.name, d as f64 / 365.0),
                format!("Update the graphics driver from the {} website or app.", g.vendor),
            ),
            Some(d) if d > 365 => o.check(
                "Graphics",
                format!("{} driver is over a year old.", g.name),
                format!("Update the graphics driver from the {} website or app.", g.vendor),
            ),
            _ => {}
        }
    }
    let gr = &f.graphics;
    if gr.background_recording == Some(true) {
        o.problem(
            "Background",
            "Xbox Game Bar records in the background.",
            "Settings > Gaming > Captures > turn off \"Record what happened\": it records the game all the time.",
        );
        if cfg!(windows) {
            o.act("gamebar-history-off");
        }
    } else if gr.game_bar_capture == Some(true) {
        o.check(
            "Background",
            "Xbox Game Bar capture is on.",
            "If you never record with it: Settings > Gaming > Captures > turn it off.",
        );
        if cfg!(windows) {
            o.act("gamebar-capture-off");
        }
    }
    if gr.gpu_preference == Some(1) && f.gpus.len() > 1 {
        o.problem(
            "Graphics",
            "Windows is set to run the game on the power-saving graphics.",
            "Settings > Display > Graphics > the game > High performance.",
        );
        if cfg!(windows) {
            o.act("gpu-high");
        }
    }
}

fn display(f: &Facts, m: &Monitor, o: &mut Out) {
    let who = format!("Monitor ({})", if m.name.is_empty() { "no name" } else { &m.name });
    let rounded = m.hz.round() as u32;
    if rounded > 0 && rounded.is_multiple_of(60) {
        if (m.hz - rounded as f64).abs() > 0.05 {
            o.check(
                "Display",
                format!("{who} runs at {:.2} Hz instead of {rounded} Hz.", m.hz),
                format!("Settings > Display > Advanced display > choose {rounded} Hz."),
            );
        } else {
            o.ok("Display", format!("{who} runs at {rounded} Hz, a multiple of the game's 60 fps."));
        }
        if rounded == 60 && m.max_hz_at_res.is_some_and(|x| x >= 120) {
            o.check(
                "Display",
                format!("{who} can do {} Hz but runs at 60 Hz.", m.max_hz_at_res.unwrap()),
                "Choose the highest rate in Settings > Display > Advanced display: with VSync off a newer picture reaches the screen sooner.",
            );
        }
    } else if rounded > 0 {
        o.check(
            "Display",
            format!("{who} runs at {rounded} Hz, not a multiple of the game's 60 fps."),
            "Fine for input lag: the highest refresh rate shows each frame soonest. Only if motion looks uneven, try 120 or 240 Hz or turn on G-SYNC / FreeSync.",
        );
    }
    if m.hdr == Some(true) {
        o.check("Display", format!("HDR is on for {who}."), "Turn HDR off while playing (Settings > Display > Use HDR): the game is SDR and switching modes can add a delay.");
    }
    let mut rates: Vec<u32> = f.monitors.iter().map(|x| x.hz.round() as u32).collect();
    rates.sort();
    rates.dedup();
    if rates.len() > 1 {
        o.check(
            "Display",
            format!(
                "Monitors run at different refresh rates ({} Hz).",
                rates.iter().map(u32::to_string).collect::<Vec<_>>().join(" / ")
            ),
            "If the game stutters, try the same rate on all monitors, or turn the others off while playing.",
        );
    }
}

/// Loss and jitter come before latency: a far relay is only a longer way round, a lossy line rolls
/// back every match. Relays are measured over UDP, the way matches go.
fn connection(f: &Facts, o: &mut Out) {
    let Some(c) = &f.connection else { return };
    if c.no_network() {
        o.problem(
            "Connection",
            "No network when the check ran: not one server name could be looked up, even after waiting.",
            "Wait until the internet is connected (after sleep this can take a moment), then run the check again.",
        );
        return;
    }
    let answered: Vec<_> = c.relays.iter().filter(|r| r.received > 0).collect();
    let reached = c.services.iter().any(|s| s.ms.is_some());
    if !c.relays.is_empty() && answered.is_empty() {
        if reached {
            o.problem(
                "Connection",
                "No relay answered over UDP, while the servers answer over TCP: a firewall, VPN or the router blocks UDP.",
                "Matches then go through a relay over TCP, with more lag and stutter. Allow the mod in the firewall (or antivirus), try without the VPN, or look for a UDP or game filter in the router.",
            );
        } else {
            o.problem(
                "Connection",
                "None of the mod's servers answered: no internet, or something blocks the launcher.",
                "Check the internet connection, then a firewall, VPN or parental filter.",
            );
        }
    } else if let Some(best) =
        answered.iter().min_by(|a, b| a.ms.unwrap_or(f64::MAX).total_cmp(&b.ms.unwrap_or(f64::MAX)))
    {
        let loss = answered.iter().map(|r| r.loss_percent()).fold(f64::MAX, f64::min);
        let jitter = best.jitter_ms.unwrap_or(0.0);
        let wired = f.network.kind.as_deref() == Some("Ethernet");
        let why = if wired {
            "Look for a download or stream on this network, or restart the router."
        } else {
            "Usually Wi-Fi: use a cable, or move closer to the router; also look for a download or stream on this network."
        };
        if loss >= 10.0 {
            o.problem("Connection", format!("{loss:.0}% of packets lost, even to the best server. Lost packets mean rollbacks and stutter in every match."), why);
        } else if loss >= 5.0 {
            o.check(
                "Connection",
                format!("{loss:.0}% of packets lost, even to the best server: some rollbacks and stutter."),
                why,
            );
        }
        if jitter >= 15.0 {
            o.check("Connection", format!("The ping jumps by {jitter:.0} ms from one packet to the next (jitter): input delay has to cover the worst of it."), why);
        }
        if loss < 5.0 && jitter < 15.0 {
            o.ok(
                "Connection",
                format!(
                    "Nearest relay {} at {:.0} ms, {loss:.0}% loss, {jitter:.0} ms jitter.",
                    best.name,
                    best.ms.unwrap_or(0.0)
                ),
            );
        }
    }
    if reached || answered.is_empty() {
        for s in c.services.iter().filter(|s| s.ms.is_none()) {
            o.problem(
                "Connection",
                format!("{} did not answer ({}).", s.name, s.error.as_deref().unwrap_or("no answer")),
                "When it is the only one, the server may be down for a moment: try again later. Otherwise a firewall or filter blocks it.",
            );
        }
    }
}

fn security_and_network(f: &Facts, o: &mut Out) {
    for a in f.antivirus.iter().filter(|a| a.enabled && !a.name.contains("Defender")) {
        o.check(
            "Security",
            format!("Antivirus: {}.", a.name),
            "Add the game folder and the Ember folder as exclusions. If Ember cannot reach the relays, turn its web / HTTPS scanning off once to test.",
        );
    }
    let n = &f.network;
    match n.kind.as_deref() {
        Some("Wi-Fi") => o.problem(
            "Network",
            format!("You are on Wi-Fi{}.", n.wifi_band.as_deref().map(|b| format!(" ({b})")).unwrap_or_default()),
            if f.os.steam_deck {
                "For online matches use a USB-C dock or adapter with Ethernet: Wi-Fi lag spikes show up as teleports and stutter."
            } else {
                "Use an Ethernet cable to the router: Wi-Fi lag spikes show up as teleports and stutter."
            },
        ),
        Some("VPN") => o.check(
            "Network",
            format!("Internet traffic goes through a VPN ({}).", n.adapter.as_deref().unwrap_or("?")),
            "If matches lag, compare with the VPN off. Keep it on if Ember only connects with it: some internet providers block the relays.",
        ),
        Some("Phone") => o.check("Network", "Internet goes through a phone (USB or hotspot).", "Phone connections lag and drop packets; use home internet with a cable for matches."),
        Some("Ethernet") if n.link_mbps.is_some_and(|s| s < 1000) => o.check(
            "Network",
            format!("The cable connection runs at {} Mbps.", n.link_mbps.unwrap()),
            "Usually a worn cable or port; try another cable or router port.",
        ),
        Some("Ethernet") => o.ok("Network", "Wired (Ethernet) connection."),
        _ => {}
    }
    for v in &n.vpn_up {
        o.check(
            "Network",
            format!("VPN or virtual network adapter is up: {v}."),
            "Turn it off while playing unless Ember needs it to connect.",
        );
    }
    if n.category.as_deref() == Some("Public") {
        o.check(
            "Network",
            "Windows treats this network as Public.",
            "If Ember cannot connect: Settings > Network > your connection > Private network, and allow Ember when Windows asks about the firewall.",
        );
    }
}

fn game(_f: &Facts, g: &super::GameFacts, o: &mut Out) {
    let flags: Vec<String> = g.compat_flags.iter().map(|s| s.to_uppercase()).collect();
    if flags.iter().any(|x| x == "RUNASADMIN") {
        o.problem("Game", format!("{} is set to run as administrator.", g.exe_name), "Untick \"Run this program as an administrator\" (right-click the exe > Properties > Compatibility): Steam and Ember then cannot talk to the game.");
        if cfg!(windows) {
            o.act("no-admin");
        }
    }
    if let Some(mode) = flags.iter().find(|x| x.starts_with("WIN") || x.starts_with("VISTA")) {
        o.check(
            "Game",
            format!("{} runs in compatibility mode ({mode}).", g.exe_name),
            "Untick \"Run this program in compatibility mode\" unless support asked for it.",
        );
    }
    for x in &g.extra_files {
        match x.severity {
            Some(Level::Problem) => o.problem(
                "Game",
                format!("{} in the game folder: {}.", x.name, x.note),
                "Move it out of the game folder: the game cannot load it and may not start.",
            ),
            Some(Level::Check) => o.check(
                "Game",
                format!("{} in the game folder ({}).", x.name, x.note),
                format!("Fine if on purpose. It can add lag, stutter or crashes: rename it to {}.off to test.", x.name),
            ),
            _ => continue,
        }
        o.act(format!("file-off:{}", x.name));
    }
    if !g.mod_missing.is_empty() {
        o.problem(
            "Ember",
            format!("Mod files are missing: {}.", g.mod_missing.join(", ")),
            "Your antivirus probably removed them: restore them from its quarantine, add the mod folder as an exclusion, then repair the mod in the launcher.",
        );
        o.act("check-files");
    }
    if g.mod_read_only > 0 {
        o.problem(
            "Ember",
            format!("{} files in the mod folder are read-only.", g.mod_read_only),
            "Updates cannot replace them: right-click the mod folder > Properties > untick Read-only > Apply to all.",
        );
        o.act("mod-writable");
    }
}

fn usf4(f: &Facts, g: &super::GameFacts, u: &Usf4Facts, main: Option<&Monitor>, o: &mut Out) {
    let c = &u.config;
    let e = |k: &str| u.ember.get(k).map(String::as_str);
    let borderless = e("borderless") == Some("true");
    let fit = u.sessions.last().is_some_and(|s| s.fit());
    if c.is_empty() {
        o.check(
            "Game settings",
            "The game's config.ini was not found.",
            "Start the game once; if it was started, tell support where your Documents folder is.",
        );
        return;
    }
    if u.config_copies > 1 {
        o.check(
            "Game settings",
            format!("{} copies of config.ini were found (OneDrive Documents?).", u.config_copies),
            "The game reads one of them; if settings do not stick, tell support.",
        );
    }
    match c.get("FRAMERATE").map(String::as_str) {
        Some("FIXED") => o.ok("Game settings", "Frame rate is FIXED."),
        Some(v) => {
            o.problem(
                "Game settings",
                format!("Frame rate is {v}, not FIXED."),
                "In the game: Options > Display > Frame rate: FIXED. Matches desync without it.",
            );
            o.act("frame-rate-fixed");
        }
        None => {}
    }
    if c.get("STAGEQUALITY").is_some_and(|v| v == "LOW") {
        o.problem("Game settings", "Stage Detail is LOW.", "Set Stage Detail to HIGH in the game's graphics options: LOW draws black or grey stages and has been seen with freezes.");
        o.act("stage-high");
    }
    if c.get("MSAA").is_some_and(|v| v != "NONE" && v != "OFF") {
        o.check(
            "Game settings",
            format!("Anti-aliasing (MSAA) is {}.", c["MSAA"]),
            "Set MSAA to NONE: rollback redraws frames and each MSAA step adds about 8 ms.",
        );
        o.act("msaa-none");
    }
    if c.get("VSYNC").is_some_and(|v| v == "ON") {
        o.check(
            "Game settings",
            "VSync is ON in config.ini.",
            "Ember turns VSync off while it runs, so this is only a note.",
        );
    }
    let fullscreen = c.get("FULLSCREEN").is_some_and(|v| v == "ON") && !borderless;
    let fso_off = g.compat_flags.iter().any(|x| x.eq_ignore_ascii_case("DISABLEDXMAXIMIZEDWINDOWEDMODE"));
    if fullscreen && !fso_off {
        o.check(
            "Game settings",
            "The game runs in Full Screen with Windows' fullscreen optimizations on.",
            "Windows then composes the picture, which measured about a frame slower. Tick \"Disable fullscreen optimizations\" for SSFIV.exe (Properties > Compatibility), or play windowed / with Ember Borderless.",
        );
        if cfg!(windows) {
            o.act("fso-off");
        }
    }
    if let (true, false, Some(m)) = (fullscreen, fit, main) {
        let game_hz: Option<u32> = c.get("REFRESHRATE").and_then(|v| v.trim_end_matches("HZ").trim().parse().ok());
        if let Some(h) = game_hz.filter(|h| m.hz.round() as u32 > *h) {
            o.check(
                "Display",
                format!("In Full Screen the game switches the monitor to {h} Hz; it runs at {} Hz on the desktop.", m.hz.round()),
                "In the game's display options pick the highest refresh rate it offers: a newer picture reaches the screen sooner.",
            );
        }
    }
    // Only Full Screen stretches; a window or Borderless keeps the game's shape.
    if let Some(m) = main.filter(|m| fullscreen && m.aspect() >= 2.3) {
        if fit && !borderless {
            o.ok(
                "Display",
                format!(
                    "Ultrawide monitor ({:.2}:1); Ember keeps the 16:9 picture centred in Full Screen.",
                    m.aspect()
                ),
            );
        } else if !borderless {
            o.check(
                "Display",
                format!("Ultrawide monitor ({:.2}:1); this Ember build stretches the 16:9 picture in Full Screen.", m.aspect()),
                "Update Ember (builds from 2026-12-03 on keep the picture centred), or turn on Borderless in Ember's settings.",
            );
        }
    }
    if c.get("RENDERINGTHREAD").is_some_and(|v| v == "ON") && e("fasterDisplay") == Some("false") {
        o.check(
            "Ember",
            "The game's rendering thread is ON and Ember's Faster display is off.",
            "Turn on Faster display in Ember's settings: it turns the rendering thread off and removes a frame of lag.",
        );
        o.act("faster-display");
    } else if e("fasterDisplay") == Some("false") {
        o.check(
            "Ember",
            "Ember's Faster display is off.",
            "Turn it on in Ember's settings (one frame less), unless the game then drops below 60 fps.",
        );
        o.act("faster-display");
    }
    // Late frames in the newest session, minutes with a loading screen left out.
    if let Some(s) = u.sessions.last() {
        let bad: Vec<_> = s.rates.iter().filter(|r| !r.loading && r.late >= 30).collect();
        if !bad.is_empty() {
            let worst = bad.iter().map(|r| r.late).max().unwrap_or(0);
            o.check(
                "Game",
                format!("In the last game session {} minute(s) had many late frames (up to {worst} in a minute, no loading screen).", bad.len()),
                "Close recording, overlay and browser windows while playing; if it stays, send this report to support.",
            );
        }
    }
    let _ = f;
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn ultrawide_release_build() -> Facts {
        let mut f = Facts::default();
        f.monitors.push(Monitor {
            name: "Odyssey G95SD".into(),
            width: 5120,
            height: 1440,
            hz: 239.999,
            primary: true,
            max_hz_at_res: Some(240),
            ..Default::default()
        });
        f.network.kind = Some("Ethernet".into());
        f.network.link_mbps = Some(1000);
        f.antivirus.push(Antivirus { name: "Avira Security".into(), enabled: true, up_to_date: true });
        f.antivirus.push(Antivirus { name: "Windows Defender".into(), enabled: false, up_to_date: true });
        let mut u = Usf4Facts {
            config: parse_config_ini(
                "FullScreen=ON\nRefreshRate=120Hz\nFrameRate=FIXED\nMSAA=NONE\nRenderingThread=ON\nStageQuality=HIGH\n",
            ),
            config_copies: 1,
            ..Default::default()
        };
        u.ember.insert("borderless".into(), "false".into());
        u.ember.insert("fasterDisplay".into(), "true".into());
        f.game = Some(GameFacts {
            id: "usf4".into(),
            exe_name: "SSFIV.exe".into(),
            compat_flags: vec!["DISABLEDXMAXIMIZEDWINDOWEDMODE".into()],
            usf4: Some(u),
            ..Default::default()
        });
        f
    }

    fn texts(v: &[Finding], level: Level) -> Vec<String> {
        v.iter().filter(|x| x.level == level).map(|x| x.text.clone()).collect()
    }

    #[test]
    fn ultrawide_release_build_gets_refresh_and_stretch_checks() {
        let v = findings(&ultrawide_release_build());
        let checks = texts(&v, Level::Check).join("\n");
        assert!(checks.contains("switches the monitor to 120 Hz; it runs at 240 Hz"), "{checks}");
        assert!(checks.contains("stretches the 16:9 picture"), "{checks}");
        assert!(checks.contains("Avira"), "{checks}");
        assert!(!checks.contains("Defender"));
        assert!(!checks.contains("fullscreen optimizations on"), "FSO already off: {checks}");
        assert!(texts(&v, Level::Problem).is_empty(), "{v:?}");
        assert!(texts(&v, Level::Ok).iter().any(|t| t.contains("240 Hz, a multiple")));
    }

    #[test]
    fn windowed_ultrawide_is_not_stretched() {
        let mut f = ultrawide_release_build();
        let u = f.game.as_mut().unwrap().usf4.as_mut().unwrap();
        u.config.insert("FULLSCREEN".into(), "OFF".into());
        let all = format!("{:?}", findings(&f));
        assert!(!all.contains("stretches") && !all.contains("switches the monitor"), "{all}");
    }

    #[test]
    fn fit_build_session_turns_the_stretch_check_into_ok() {
        let mut f = ultrawide_release_build();
        let u = f.game.as_mut().unwrap().usf4.as_mut().unwrap();
        u.sessions = parse_sessions("[2026-12-03 10:00:00.000] [sf4e] [info] Welcome to sf4e\n[2026-12-03 10:00:01.000] [sf4e] [info] Fullscreen fit: 2560x1440 drawn at 2560x1440 at 1280,0 on the monitor's 5120x1440 at 240 Hz\n");
        let v = findings(&f);
        let all = format!("{v:?}");
        assert!(!all.contains("stretches"), "{all}");
        assert!(!all.contains("switches the monitor"), "fit keeps the monitor's mode: {all}");
        assert!(texts(&v, Level::Ok).iter().any(|t| t.contains("centred")));
    }

    #[test]
    fn fixable_findings_carry_their_fix() {
        let mut f = ultrawide_release_build();
        let g = f.game.as_mut().unwrap();
        g.mod_read_only = 3;
        let u = g.usf4.as_mut().unwrap();
        u.config.insert("FRAMERATE".into(), "VARIABLE".into());
        u.config.insert("STAGEQUALITY".into(), "LOW".into());
        u.config.insert("MSAA".into(), "4X".into());
        let acts: Vec<String> = findings(&f).into_iter().filter_map(|x| x.action).collect();
        for id in ["frame-rate-fixed", "stage-high", "msaa-none", "mod-writable"] {
            assert!(acts.iter().any(|a| a == id), "{id} missing in {acts:?}");
        }
        assert!(
            acts.iter().all(|a| super::super::fix::label(a) != *a || a == "check-files"),
            "every fix has a label: {acts:?}"
        );
    }

    #[test]
    fn known_problem_cases() {
        let mut f = ultrawide_release_build();
        f.network.kind = Some("Wi-Fi".into());
        f.ram.pagefile = Some("off".into());
        f.monitors[0].hz = 144.0;
        let g = f.game.as_mut().unwrap();
        g.compat_flags = vec!["RUNASADMIN".into()];
        g.mod_missing = vec!["sf4-net.exe".into()];
        let u = g.usf4.as_mut().unwrap();
        u.config.insert("FRAMERATE".into(), "VARIABLE".into());
        u.config.insert("STAGEQUALITY".into(), "LOW".into());
        let v = findings(&f);
        let p = texts(&v, Level::Problem).join("\n");
        for want in ["Wi-Fi", "page file is off", "administrator", "sf4-net.exe", "not FIXED", "Stage Detail is LOW"] {
            assert!(p.contains(want), "missing {want}: {p}");
        }
        // 144 Hz is a note, never a problem (Ember's input lag guide).
        assert!(texts(&v, Level::Check).iter().any(|t| t.contains("144 Hz, not a multiple")));
        assert!(!p.contains("144"));
        // Problems come first.
        assert_eq!(v[0].level, Level::Problem);
    }

    #[test]
    fn idle_built_in_graphics_on_a_desktop_is_not_checked() {
        let mut f = Facts::default();
        f.gpus.push(Gpu {
            name: "RTX".into(),
            vendor: "NVIDIA".into(),
            driver_age_days: Some(60),
            has_screen: Some(true),
            ..Default::default()
        });
        f.gpus.push(Gpu {
            name: "Radeon(TM) Graphics".into(),
            vendor: "AMD".into(),
            driver_age_days: Some(430),
            has_screen: Some(false),
            ..Default::default()
        });
        assert!(findings(&f).iter().all(|x| !x.text.contains("Radeon")));
        f.power.laptop = Some(true);
        assert!(findings(&f).iter().any(|x| x.text.contains("Radeon")));
    }

    #[test]
    fn blocked_udp_and_loss_are_told_apart() {
        use crate::pccheck::net::{Connection, Relay, Service};
        let relay = |name: &str, received: u32, ms: f64| Relay {
            name: name.into(),
            sent: 20,
            received,
            ms: (received > 0).then_some(ms),
            jitter_ms: Some(2.0),
            error: None,
        };
        let svc = |ms: Option<f64>| {
            vec![Service { name: "Rooms".into(), ms, error: ms.is_none().then(|| "timed out".into()) }]
        };
        let mut f = Facts::default();
        let conn = |f: &Facts| findings(f).into_iter().filter(|x| x.area == "Connection").collect::<Vec<_>>();

        f.connection =
            Some(Connection { relays: vec![relay("A", 0, 0.0), relay("B", 0, 0.0)], services: svc(Some(30.0)) });
        let c = conn(&f);
        assert_eq!(c.len(), 1);
        assert!(c[0].level == Level::Problem && c[0].text.contains("blocks UDP"), "{c:?}");

        // No name resolves: one finding, not one per server.
        let gone = || Some("name not found (temporary failure)".to_string());
        f.connection = Some(Connection {
            relays: vec![Relay { error: gone(), ..relay("A", 0, 0.0) }],
            services: vec![Service { name: "Rooms".into(), ms: None, error: gone() }],
        });
        let c = conn(&f);
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(c[0].text.starts_with("No network when the check ran"), "{c:?}");

        f.connection = Some(Connection { relays: vec![relay("A", 0, 0.0)], services: svc(None) });
        let c = conn(&f);
        assert!(c[0].text.contains("None of the mod's servers"), "{c:?}");
        assert!(c[1].text.contains("Rooms did not answer"), "{c:?}");

        // Loss counts on the best relay: a far relay losing more does not make it worse.
        f.connection = Some(Connection {
            relays: vec![relay("Near", 19, 30.0), relay("Far", 10, 150.0)],
            services: svc(Some(30.0)),
        });
        let c = conn(&f);
        assert_eq!(c.len(), 1);
        assert!(c[0].level == Level::Check && c[0].text.starts_with("5% of packets lost"), "{c:?}");

        f.connection = Some(Connection { relays: vec![relay("Near", 20, 30.0)], services: svc(Some(30.0)) });
        let c = conn(&f);
        assert!(c[0].level == Level::Ok && c[0].text.contains("Near at 30 ms"), "{c:?}");
    }
}
