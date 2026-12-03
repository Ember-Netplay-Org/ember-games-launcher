//! Windows: registry reads and Win32 / COM calls a normal user may make.
//! No WMI, no PowerShell, no child processes, no administrator.

use super::{Antivirus, App, Cpu, Facts, Gpu, Level, Monitor, Os};
use regex::Regex;
use std::sync::LazyLock;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;

fn hklm(path: &str) -> Option<RegKey> {
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY).ok()
}

fn hkcu(path: &str) -> Option<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_READ).ok()
}

fn s(k: &Option<RegKey>, name: &str) -> Option<String> {
    k.as_ref()?.get_value::<String, _>(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn dw(k: &Option<RegKey>, name: &str) -> Option<u32> {
    k.as_ref()?.get_value::<u32, _>(name).ok()
}

fn wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub fn collect() -> Facts {
    let mut f = Facts { os: os(), cpu: cpu(), ..Default::default() };
    memory(&mut f);
    power(&mut f);
    let (gpus, adapters) = gpus();
    f.gpus = gpus;
    f.monitors = monitors();
    let _ = adapters;
    graphics(&mut f);
    f.qpc_hz = {
        let mut q = 0i64;
        unsafe { windows::Win32::System::Performance::QueryPerformanceFrequency(&mut q) }.ok().map(|_| q as u64)
    };
    com(&mut f);
    network(&mut f);
    f.apps = apps();
    f
}

fn os() -> Os {
    let cv = hklm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build: Option<u32> = s(&cv, "CurrentBuild").and_then(|b| b.parse().ok());
    let mut name = s(&cv, "ProductName").unwrap_or_else(|| "Windows".into());
    if build.is_some_and(|b| b >= 22000) {
        name = name.replace("Windows 10", "Windows 11");
    }
    let ubr = dw(&cv, "UBR");
    let insider = s(&hklm(r"SOFTWARE\Microsoft\WindowsSelfHost\Applicability"), "BranchName").is_some();
    Os {
        name,
        version: format!(
            "{}{}",
            s(&cv, "DisplayVersion").unwrap_or_default(),
            ubr.map(|u| format!(" ({}.{u})", build.unwrap_or(0))).unwrap_or_default()
        ),
        build,
        insider,
        wine: wine_version(),
        steam_deck: false,
        uptime_hours: Some(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 3_600_000),
    }
}

/// Wine's version when running under Wine / Proton (ntdll exports it).
fn wine_version() -> Option<String> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let p = GetProcAddress(ntdll, s!("wine_get_version"))?;
        let f: extern "C" fn() -> *const std::ffi::c_char = std::mem::transmute(p);
        let v = f();
        (!v.is_null()).then(|| std::ffi::CStr::from_ptr(v).to_string_lossy().into_owned())
    }
}

fn cpu() -> Cpu {
    let k = hklm(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let id = s(&k, "Identifier").unwrap_or_default();
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Family (\d+) Model (\d+)").unwrap());
    let (family, model) = ID.captures(&id).map(|c| (c[1].parse().ok(), c[2].parse().ok())).unwrap_or((None, None));
    Cpu {
        name: s(&k, "ProcessorNameString").unwrap_or_default(),
        vendor: match s(&k, "VendorIdentifier").as_deref() {
            Some("GenuineIntel") => "Intel".into(),
            Some("AuthenticAMD") => "AMD".into(),
            other => other.unwrap_or_default().to_string(),
        },
        family,
        model,
        threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
    }
}

fn memory(f: &mut Facts) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        f.ram.total_mb = m.ullTotalPhys >> 20;
        f.ram.free_mb = m.ullAvailPhys >> 20;
        f.ram.commit_limit_mb = m.ullTotalPageFile >> 20;
    }
    let k = hklm(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management");
    f.ram.pagefile =
        k.as_ref().and_then(|k| k.get_value::<Vec<String>, _>("PagingFiles").ok()).map(|v| pagefile_text(&v));
}

/// PagingFiles: "?:\pagefile.sys" = automatic on all drives, "C:\pagefile.sys 0 0" = system managed,
/// "C:\pagefile.sys 4096 8192" = fixed sizes, nothing = off.
pub(super) fn pagefile_text(v: &[String]) -> String {
    let parts: Vec<String> = v
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut w = l.split_whitespace();
            let drive = w.next().unwrap_or("").chars().next().unwrap_or('?');
            match (w.next(), w.next()) {
                _ if drive == '?' => "automatic (all drives)".to_string(),
                (Some("0"), Some("0")) | (None, _) => format!("system managed on {drive}:"),
                (Some(a), Some(b)) => format!("{drive}: {a}-{b} MB"),
                (Some(a), None) => format!("{drive}: {a} MB"),
            }
        })
        .collect();
    if parts.is_empty() {
        "off".into()
    } else {
        parts.join(", ")
    }
}

fn power(f: &mut Facts) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, PowerGetActiveScheme, SYSTEM_POWER_STATUS};
    unsafe {
        let mut g: *mut windows::core::GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut g).is_ok() && !g.is_null() {
            let id = format!("{:?}", *g).to_lowercase();
            f.power.plan = Some(match id.as_str() {
                "381b4222-f694-41f0-9685-ff5bb260df2e" => "Balanced".into(),
                "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" => "High performance".into(),
                "a1841308-3541-4fab-bc81-f71556f20b4a" => "Power saver".into(),
                "e9a42b02-d5df-448d-aa00-03f14749eb61" => "Ultimate performance".into(),
                _ => "custom plan".into(),
            });
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(g as _)));
        }
        let mut p = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut p).is_ok() {
            // BatteryFlag 128 = no battery, 255 = unknown.
            let battery = p.BatteryFlag != 128 && p.BatteryFlag != 255;
            f.power.laptop = Some(battery);
            f.power.on_battery = match p.ACLineStatus {
                0 => Some(true),
                1 => Some(false),
                _ => None,
            };
            f.power.battery_saver = Some(p.SystemStatusFlag == 1);
        }
    }
}

/// Display adapters Windows lists now (name, attached to the desktop), so
/// old driver entries of removed cards stay out.
fn adapters() -> Vec<(String, bool)> {
    use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP};
    let mut out: Vec<(String, bool)> = Vec::new();
    for i in 0..16 {
        let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(windows::core::PCWSTR::null(), i, &mut d, 0) }.as_bool() {
            break;
        }
        let name = wide(&d.DeviceString);
        let attached = d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 != 0;
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 |= attached,
            None => out.push((name, attached)),
        }
    }
    out
}

fn gpus() -> (Vec<Gpu>, Vec<(String, bool)>) {
    let live = adapters();
    let class = hklm(r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}");
    let mut out: Vec<Gpu> = Vec::new();
    let Some(class) = class else { return (out, live) };
    for sub in class.enum_keys().flatten().filter(|k| k.len() == 4 && k.bytes().all(|b| b.is_ascii_digit())) {
        let k = class.open_subkey_with_flags(&sub, KEY_READ).ok();
        let Some(name) = s(&k, "DriverDesc") else { continue };
        let Some(&(_, attached)) = live.iter().find(|(n, _)| *n == name) else { continue };
        if out.iter().any(|g| g.name == name) {
            continue;
        }
        let id = s(&k, "MatchingDeviceId").unwrap_or_default().to_lowercase();
        let vendor = if id.contains("ven_10de") {
            "NVIDIA"
        } else if id.contains("ven_1002") {
            "AMD"
        } else if id.contains("ven_8086") {
            "Intel"
        } else if id.contains("ven_1414") || name.contains("Microsoft") {
            "Microsoft"
        } else {
            "other"
        };
        // DriverDate is m-d-yyyy.
        let date = s(&k, "DriverDate").and_then(|d| {
            let p: Vec<u32> = d.split('-').filter_map(|x| x.parse().ok()).collect();
            (p.len() == 3).then(|| (p[2] as i64, p[0], p[1]))
        });
        let vram = k
            .as_ref()
            .and_then(|k| k.get_raw_value("HardwareInformation.qwMemorySize").ok())
            .and_then(|v| v.bytes.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap())));
        out.push(Gpu {
            name: name.clone(),
            vendor: vendor.into(),
            driver: s(&k, "DriverVersion").unwrap_or_default(),
            driver_date: date.map(|(y, m, d)| format!("{y}-{m:02}-{d:02}")),
            driver_age_days: date.map(|(y, m, d)| (super::today() - super::days_from_ymd(y, m, d)).max(0) as u32),
            vram_mb: vram.map(|v| v >> 20),
            has_screen: Some(attached),
        });
    }
    (out, live)
}

fn monitors() -> Vec<Monitor> {
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_DISPLAY_SETTINGS_MODE};
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None)
            .is_err()
        {
            return out;
        }
        paths.truncate(np as usize);
        for p in &paths {
            let t = &p.targetInfo;
            let mut m = Monitor::default();
            if t.refreshRate.Denominator > 0 {
                m.hz = t.refreshRate.Numerator as f64 / t.refreshRate.Denominator as f64;
            }
            let idx = p.sourceInfo.Anonymous.modeInfoIdx as usize;
            if let Some(mi) = modes.get(idx).filter(|mi| mi.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE) {
                let sm = mi.Anonymous.sourceMode;
                m.width = sm.width;
                m.height = sm.height;
                m.primary = sm.position.x == 0 && sm.position.y == 0;
            }
            m.connection = Some(connection(t.outputTechnology.0).into());
            m.scaling = Some(
                match t.scaling {
                    DISPLAYCONFIG_SCALING_IDENTITY => "none (native)",
                    DISPLAYCONFIG_SCALING_CENTERED => "centred",
                    DISPLAYCONFIG_SCALING_STRETCHED => "stretched",
                    DISPLAYCONFIG_SCALING_ASPECTRATIOCENTEREDMAX => "keep aspect ratio",
                    _ => "other",
                }
                .into(),
            );
            let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: t.adapterId,
                    id: t.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut name.header) == 0 {
                m.name = wide(&name.monitorFriendlyDeviceName);
                let id = name.edidManufactureId.swap_bytes();
                let letter = |shift: u16| (b'A' - 1 + ((id >> shift) & 0x1f) as u8) as char;
                if id != 0 {
                    m.code = Some(format!("{}{}{} 0x{:04X}", letter(10), letter(5), letter(0), name.edidProductCodeId));
                }
            }
            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: t.adapterId,
                    id: t.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut color.header) == 0 {
                let v = color.Anonymous.value;
                // bit 0 supported, bit 1 enabled
                m.hdr = Some(v & 2 != 0);
            }
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut src.header) == 0 {
                let dev = windows::core::PCWSTR(src.viewGdiDeviceName.as_ptr());
                let (mut best_here, mut best) = (0u32, (0u32, 0u32, 0u32));
                for i in 0..2000 {
                    let mut d = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
                    if !EnumDisplaySettingsW(dev, ENUM_DISPLAY_SETTINGS_MODE(i), &mut d).as_bool() {
                        break;
                    }
                    let (w, h, hz) = (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency);
                    if w == m.width && h == m.height {
                        best_here = best_here.max(hz);
                    }
                    if (w as u64 * h as u64, hz) > (best.0 as u64 * best.1 as u64, best.2) {
                        best = (w, h, hz);
                    }
                }
                m.max_hz_at_res = (best_here > 0).then_some(best_here);
                m.max_mode = (best.0 > 0).then_some(best);
            }
            out.push(m);
        }
    }
    out
}

fn connection(tech: i32) -> &'static str {
    match tech {
        0 => "VGA",
        4 => "DVI",
        5 => "HDMI",
        6 | 11 | i32::MIN => "built-in panel",
        10 => "DisplayPort",
        15 => "Miracast (wireless)",
        16 | 17 => "indirect / virtual display",
        18 => "DisplayPort over USB-C",
        _ => "other",
    }
}

fn graphics(f: &mut Facts) {
    let g = &mut f.graphics;
    g.hags = dw(&hklm(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"), "HwSchMode").map(|v| v == 2);
    // Missing means on (the Windows default).
    g.game_mode = Some(dw(&hkcu(r"Software\Microsoft\GameBar"), "AutoGameModeEnabled") != Some(0));
    let dvr = hkcu(r"Software\Microsoft\Windows\CurrentVersion\GameDVR");
    g.game_bar_capture = dw(&dvr, "AppCaptureEnabled").map(|v| v == 1);
    g.background_recording = dw(&dvr, "HistoricalCaptureEnabled").map(|v| v == 1);
    let prefs = hkcu(r"Software\Microsoft\DirectX\UserGpuPreferences");
    let global = s(&prefs, "DirectXUserGlobalSettings").unwrap_or_default();
    let flag = |k: &str| global.split(';').find_map(|p| p.strip_prefix(&format!("{k}="))).map(|v| v == "1");
    g.windows_vrr = flag("VRROptimizeEnable");
    g.windowed_optimizations = flag("SwapEffectUpgradeEnable");
    g.mpo_disabled = dw(&hklm(r"SOFTWARE\Microsoft\Windows\Dwm"), "OverlayTestMode") == Some(5);
}

/// Windows' per-app graphics choice for the exe (Settings > Display > Graphics).
pub fn gpu_preference(exe: &str) -> Option<u32> {
    let prefs = hkcu(r"Software\Microsoft\DirectX\UserGpuPreferences")?;
    let tail = format!("\\{}", exe.to_lowercase());
    let (name, _) = prefs.enum_values().flatten().find(|(n, _)| n.to_lowercase().ends_with(&tail))?;
    let v: String = prefs.get_value(&name).ok()?;
    v.split(';').find_map(|p| p.strip_prefix("GpuPreference=")).and_then(|x| x.parse().ok())
}

/// Compatibility tab flags for the exe, this user's and all users' (no path).
pub fn compat_flags(exe: &str) -> Vec<String> {
    let tail = format!("\\{}", exe.to_lowercase());
    let path = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
    let mut out: Vec<String> = Vec::new();
    for k in [hkcu(path), hklm(path)].into_iter().flatten() {
        for (name, _) in k.enum_values().flatten() {
            if name.to_lowercase().ends_with(&tail) {
                let v: String = k.get_value(&name).unwrap_or_default();
                for flag in v.split_whitespace().filter(|x| *x != "~" && *x != "$") {
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(flag)) {
                        out.push(flag.to_string());
                    }
                }
            }
        }
    }
    out
}

/// Antivirus from Windows Security Center and the network profile, both COM.
fn com(f: &mut Facts) {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    match antivirus() {
        Ok(v) => f.antivirus = v,
        Err(e) => f.unreadable.push(format!("antivirus (Security Center): {e}")),
    }
    let category = || -> windows::core::Result<Option<String>> {
        use windows::Win32::Networking::NetworkListManager::*;
        unsafe {
            let nlm: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let nets = nlm.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)?;
            let mut cats: Vec<&str> = Vec::new();
            loop {
                let mut one = [None];
                let mut got = 0u32;
                if nets.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                    break;
                }
                let Some(n) = one[0].take() else { break };
                let c = match n.GetCategory()? {
                    NLM_NETWORK_CATEGORY_PUBLIC => "Public",
                    NLM_NETWORK_CATEGORY_PRIVATE => "Private",
                    _ => "Domain",
                };
                if !cats.contains(&c) {
                    cats.push(c);
                }
            }
            Ok((!cats.is_empty()).then(|| cats.join(" + ")))
        }
    };
    match category() {
        Ok(c) => f.network.category = c,
        Err(e) => f.unreadable.push(format!("network profile: {e}")),
    }
    if init.is_ok() {
        unsafe { CoUninitialize() };
    }
}

fn antivirus() -> windows::core::Result<Vec<Antivirus>> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::SecurityCenter::*;
    unsafe {
        let list: IWSCProductList = CoCreateInstance(&WSCProductList, None, CLSCTX_INPROC_SERVER)?;
        list.Initialize(WSC_SECURITY_PROVIDER_ANTIVIRUS)?;
        let mut out = Vec::new();
        for i in 0..list.Count()?.max(0) as u32 {
            let p = list.get_Item(i)?;
            out.push(Antivirus {
                name: p.ProductName()?.to_string(),
                enabled: p.ProductState()? == WSC_SECURITY_PRODUCT_STATE_ON,
                up_to_date: p.SignatureStatus()? == WSC_SECURITY_PRODUCT_UP_TO_DATE,
            });
        }
        Ok(out)
    }
}

static VPN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(tap|tun|wintun|wireguard|vpn|openvpn|tailscale|zerotier|hamachi|nordlynx|expressvpn|proton|anyconnect|fortinet|pangp|mullvad|radmin|warp|cloudflare)\b").unwrap()
});
static PHONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)rndis|remote ndis|apple mobile device|mobile broadband|wireless wan").unwrap());

fn network(f: &mut Facts) {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 32_768u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..3 {
        buf = vec![0u64; size as usize / 8 + 1];
        let r = unsafe {
            GetAdaptersAddresses(0, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size)
        };
        if r == 0 {
            break;
        }
        if r != 111 {
            // not ERROR_BUFFER_OVERFLOW
            f.unreadable.push(format!("network adapters: error {r}"));
            return;
        }
    }
    let mut best: Option<(u32, String, u32, u64)> = None; // metric, description, if type, speed
    let mut up_vpn = Vec::new();
    let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    unsafe {
        while !p.is_null() {
            let a = &*p;
            p = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == 24 {
                continue; // down, or loopback
            }
            let desc = a.Description.to_string().unwrap_or_default();
            if !a.FirstGatewayAddress.is_null() {
                let metric = a.Ipv4Metric.min(a.Ipv6Metric);
                if best.as_ref().is_none_or(|b| metric < b.0) {
                    best = Some((metric, desc.clone(), a.IfType, a.TransmitLinkSpeed));
                }
            }
            if VPN.is_match(&desc) {
                up_vpn.push(desc);
            }
        }
    }
    if let Some((_, desc, iftype, speed)) = best {
        let kind = if VPN.is_match(&desc) {
            "VPN"
        } else if PHONE.is_match(&desc) || iftype == 243 {
            "Phone"
        } else if iftype == 71 {
            "Wi-Fi"
        } else if iftype == 6 {
            "Ethernet"
        } else {
            "Other"
        };
        f.network.kind = Some(kind.into());
        f.network.link_mbps = (speed > 0 && speed != u64::MAX).then_some(speed / 1_000_000);
        up_vpn.retain(|v| *v != desc);
        f.network.adapter = Some(desc);
    }
    f.network.vpn_up = up_vpn;
}

/// Known programs that add lag, cap frames, record or hook the game.
fn apps() -> Vec<App> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut names: Vec<String> = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Vec::new() };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                names.push(wide(&e.szExeFile).to_lowercase());
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    known_apps(&names)
}

/// Process names (lower case, with .exe) -> the known programs among them.
pub(super) fn known_apps(names: &[String]) -> Vec<App> {
    const LIST: &[(&str, &str, Level, &str)] = &[
        (r"^rtss\.exe$", "RivaTuner Statistics Server (frame limiter / overlay)", Level::Problem, "Close it, or make sure it has no frame limit and no overlay for the game: a limiter on top of the game's 60 fps adds lag."),
        (r"^losslessscaling\.exe$", "Lossless Scaling", Level::Problem, "Do not use Lossless Scaling or frame generation with fighting games: it adds frames of lag."),
        (r"^(medal|medalencoder)\.exe$", "Medal (clip recording)", Level::Problem, "Close Medal while playing: it records the game all the time."),
        (r"^msiafterburner\.exe$", "MSI Afterburner", Level::Check, "Close it while playing, or turn its on-screen display off."),
        (r"^obs(32|64)?\.exe$", "OBS Studio", Level::Check, "Close OBS unless you are streaming or recording; game capture hooks the game."),
        (r"^streamlabs", "Streamlabs", Level::Check, "Close it unless you are streaming."),
        (r"^xsplit", "XSplit", Level::Check, "Close it unless you are streaming."),
        (r"^(bandicam|bdcam)\.exe$", "Bandicam", Level::Check, "Close it unless you are recording."),
        (r"^fraps\.exe$", "Fraps", Level::Check, "Close Fraps while playing."),
        (r"^overwolf", "Overwolf", Level::Check, "Close Overwolf while playing."),
        (r"^(specialk|skif)", "Special K", Level::Check, "Special K changes how the game draws; turn it off for the game to compare."),
        (r"^(parsec|parsecd)\.exe$", "Parsec", Level::Check, "Close Parsec unless you are using it."),
        (r"^(ds4windows|x360ce|rewasd\w*|joytokey|antimicrox|dsx)\.exe$", "Controller remapper", Level::Check, "A remapper puts a virtual controller between your pad and the game. If inputs feel late, close it and use the pad directly."),
    ];
    let mut out: Vec<App> = Vec::new();
    for (rx, label, level, fix) in LIST {
        let re = Regex::new(rx).unwrap();
        if names.iter().any(|n| re.is_match(n)) && !out.iter().any(|a| a.label == *label) {
            out.push(App { label: label.to_string(), severity: *level, fix: fix.to_string() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagefile_values() {
        assert_eq!(pagefile_text(&[]), "off");
        assert_eq!(pagefile_text(&["".into()]), "off");
        assert_eq!(pagefile_text(&[r"?:\pagefile.sys".into()]), "automatic (all drives)");
        assert_eq!(pagefile_text(&[r"C:\pagefile.sys 0 0".into()]), "system managed on C:");
        assert_eq!(pagefile_text(&[r"D:\pagefile.sys 4096 8192".into()]), "D: 4096-8192 MB");
    }

    #[test]
    fn known_apps_match_whole_names() {
        let a = known_apps(&["rtss.exe".into(), "obs64.exe".into(), "notrtss.exe".into(), "explorer.exe".into()]);
        let labels: Vec<_> = a.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(labels.len(), 2, "{labels:?}");
        assert!(labels[0].starts_with("RivaTuner"));
    }

    #[test]
    fn collect_runs_on_this_pc() {
        let f = collect();
        assert!(!f.os.name.is_empty());
        assert!(f.ram.total_mb > 0);
        assert!(!f.monitors.is_empty() || std::env::var("CI").is_ok());
    }
}
