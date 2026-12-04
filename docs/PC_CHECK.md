# PC check

The Logs page has a **PC check** button per game, and every log bundle carries a fresh `pc-check.txt` in each game's
folder (`<game>/pc-check.txt`). It answers the questions support asks first: which Windows, graphics card and driver,
monitor and refresh rate, game and Ember settings, antivirus, connection. Each known problem comes with a finding
(Problem / Check / OK) and a one-line fix. Code: `crates/egl-core/src/pccheck/`.

It replaces the PowerShell one-liner (`ember-diag.ps1`) for players who have the launcher. The script stays for
players whose launcher or game will not start.

## How it reads

Read only, as a normal user: registry, Win32 and COM calls (Windows), `/proc` and `/sys` (Linux). No WMI, no
PowerShell, no child processes, no administrator. The only network traffic is the connection check below. The PC
part is read once per bundle; the game part per game.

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

## Connection check

Measured with every PC check and log bundle, about 3 seconds, against the servers in the catalog's `network` list
(relays and room services, each tagged with the games that use them):

- **Relays** (UDP 7842): 20 QUIC packets of a version nobody speaks, 100 ms apart, 1200 bytes each. A QUIC server
  answers each with a version negotiation (RFC 9000 6.1), without a login, a session or anything it keeps. That
  gives ping (median), loss and jitter over UDP, the way matches go. ICMP ping is not used: Ember's US server drops it.
- **Room services** (TCP 443): three TCP connects, no TLS and no request, so no rate limit and no log line.

Rules: no relay answers over UDP while a service answers over TCP = UDP blocked (firewall, VPN, router); nothing
answers = no connection; loss to the best relay from 5% (Check) or 10% (Problem); jitter from 15 ms; a room service
that does not answer. When no server name can be looked up at all (no network yet, as right after waking from
sleep), it waits 3 seconds and measures again, up to 3 times; if the names still do not resolve, the report says
there was no network instead of listing every server as down. The report lists each server with its numbers, never an address.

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

## Fix buttons

A finding the launcher can change itself has a **Fix** button in the PC check dialog, and **Fix all** does every
one of them. Each change is listed under "Changed by the launcher" with **Undo**. Code: `pccheck/fix.rs`.

| Fix | What changes | Undo puts back |
|---|---|---|
| Frame rate FIXED, Stage Detail HIGH, MSAA NONE | that key in every config.ini copy the game may read | that key's old value (or takes it out) |
| Faster display | `"fasterDisplay": true` in Ember's settings.json, by text | `false` |
| Rename `<file>` to `<file>.off` | a hook DLL or 64-bit DLL in the game folder | the old name |
| Disable fullscreen optimizations, stop running as administrator | the exe's Compatibility tab value in HKCU (`~ ... DISABLEDXMAXIMIZEDWINDOWEDMODE`, `RUNASADMIN` dropped) | the old value |
| High-performance graphics | `GpuPreference=2;` for the exe (HKCU, Settings > Display > Graphics) | the old value |
| Game Bar background recording / capture off | HKCU GameDVR `HistoricalCaptureEnabled` / `AppCaptureEnabled` = 0 | the old value |
| Make mod files writable | clears read-only in the mod folder | nothing |
| Check files (missing mod files) | runs the Library's Check files | - |

- What a fix replaced is kept in `<data>/pc-fixes.json`; the first "before" is kept, so undo returns to the
  player's own setting. Each undo restores only its own key, so undoing in any order gives the original back.
- Changes to config.ini, settings.json and the game folder are refused while that game runs: the game writes
  its settings when it closes, over the change.
- Everything is the player's own: HKCU and their files. "Run as administrator" set for all users (HKLM) needs
  administrator rights; the fix says so and changes only the player's own setting.
- `egl-check pc-fixes <game>` lists the fixable findings and what can be undone; `pc-fix <game> <fix>` and
  `pc-undo <game> <fix>` do the same as the buttons.

## Testing

- `cargo test -p egl-core pccheck` (rules from real reports, parsers, the bundle and the upload contract).
- `cargo run -p egl-core --example egl-check -- pc [game]` prints the text for this PC.
