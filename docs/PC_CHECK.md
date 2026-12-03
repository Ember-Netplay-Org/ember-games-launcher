# PC check

The Logs page has a **PC check** button per game, and every log bundle carries a fresh `pc-check.txt` in each game's
folder (`<game>/pc-check.txt`). It answers the questions support asks first: which Windows, graphics card and driver,
monitor and refresh rate, game and Ember settings, antivirus, connection. Each known problem comes with a finding
(Problem / Check / OK) and a one-line fix. Code: `crates/egl-core/src/pccheck/`.

It replaces the PowerShell one-liner (`ember-diag.ps1`) for players who have the launcher. The script stays for
players whose launcher or game will not start.

## How it reads

Read only, as a normal user: registry, Win32 and COM calls (Windows), `/proc` and `/sys` (Linux). No WMI, no
PowerShell, no child processes, no administrator, no network traffic. The PC part is read once per bundle; the game
part per game.

| Area | Facts | Source |
|---|---|---|
| System | Windows edition, version and build, Insider, Wine version (Proton), time since restart; Linux distribution, kernel, Steam Deck | registry `CurrentVersion`, ntdll `wine_get_version`, `/etc/os-release` |
| Processor, memory | name, family/model, threads; RAM, free RAM, RAM + page file, page file setting | registry, `GlobalMemoryStatusEx`, `PagingFiles` |
| Power | power plan, battery or mains, battery saver | `PowerGetActiveScheme`, `GetSystemPowerStatus` |
| Graphics | each card Windows lists now: name, vendor, driver version and date, video memory, monitor attached | `EnumDisplayDevices` + display class registry |
| Monitors | name and EDID maker/product code (no serial), resolution, exact refresh, highest refresh at that size, highest mode, connection, scaling, HDR | `QueryDisplayConfig`, `DisplayConfigGetDeviceInfo`, `EnumDisplaySettings` |
| Windows graphics settings | GPU scheduling, Game Mode, Game Bar capture and background recording, Windows VRR and windowed optimizations, MPO tweak, per-app GPU choice | registry |
| Timer | `QueryPerformanceFrequency` (14.318 MHz = HPET forced) | Win32 |
| Antivirus | product names and state | Windows Security Center (`IWSCProductList`) |
| Network | connection type (Ethernet, Wi-Fi, VPN, phone), adapter model, link speed, other VPN adapters up, network profile Public/Private | `GetAdaptersAddresses`, `INetworkListManager` |
| Background | known programs that cap frames, record, overlay or remap pads (RivaTuner, Lossless Scaling, Medal, OBS, DS4Windows, ...) | process names only |
| Game | exe large-address-aware bit, compatibility tab flags (no path), files in the game folder that hook drawing or input, 64-bit DLLs beside a 32-bit game, Steam launch options, Proton version, mod files missing (antivirus quarantine), read-only mod files | PE header, registry, `localconfig.vdf`, `config.vdf` |
| USF4 + SF4 Ember | the game's `config.ini`, Ember's `settings.json` display/lag values, game sessions in `sf4e.log` and its rotated copies (build revision, how the picture was drawn, frame-rate lines, minutes with loading screens marked) | files |

## Never collected

User or PC names (paths go through the same account-name masking as the logs), serial numbers (monitor EDID serials
are not read), MAC or IP addresses, Wi-Fi network names, Steam account IDs, window titles, the full process list,
browser data.

## The rules

`pccheck/rules.rs`; each rule comes from a case players reported in bug reports and support. Examples:
Frame rate not FIXED (desync), Stage Detail LOW (black stages), Full Screen with Windows' fullscreen optimizations
on, the game's fullscreen refresh rate below the monitor's, an ultrawide monitor on an Ember build without
fullscreen fit, Faster display off, page file off (save crashes), 13th/14th gen Intel desktop processors (driver
crashes), mod files quarantined, a d3d9.dll or ReShade in the game folder, run as administrator, Wi-Fi, a Public
network profile, a third-party antivirus. A refresh rate that is not a multiple of 60 and a VPN are notes, never
problems.

## Testing

- `cargo test -p egl-core pccheck` (rules from real reports, parsers, the bundle and the upload contract).
- `cargo run -p egl-core --example egl-check -- pc [game]` prints the text for this PC.
