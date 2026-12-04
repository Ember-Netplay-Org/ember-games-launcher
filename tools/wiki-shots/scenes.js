// The wiki's screenshots: mock data (made up, no real names, paths or ids) and the
// steps that bring the launcher page to each state. `shot` is "window" or "dialog";
// `viewport` overrides the 1280x800 window.

const WIN_STEAM = "C:\\Program Files (x86)\\Steam";
const WIN_COMMON = WIN_STEAM + "\\steamapps\\common\\";
const WIN_MODS = "C:\\Users\\Player\\AppData\\Local\\EmberGames\\mods\\";
const DECK_STEAM = "/home/deck/.local/share/Steam";
const DECK_COMMON = DECK_STEAM + "/steamapps/common/";
const DECK_MODS = "/home/deck/.local/share/EmberGames/mods/";

const CHANNELS = [{ id: "stable", label: "Stable" }, { id: "beta", label: "Beta" }];

function game(id, name, short, modName, appid, folder, extra) {
  return {
    id, name, short, modName, blurb: "",
    game: folder ? { dir: folder, appid } : null,
    versionLabel: null,
    installed: null,
    existing: [],
    changedOutside: false,
    steamEntry: false,
    channels: CHANNELS,
    channel: "stable",
    prefixReady: true,
    launchReady: true,
    edition: null,
    ...extra,
  };
}

const installed = (tag, dir) => ({ tag, dir, adopted: false });

function release(tag, title, notes, published) {
  return { tag, title, notes, published, page: "https://github.com/ember-games/releases/tag/" + tag };
}

const NOTES_161 = "- Rematches after a desync start cleanly again\n- Training mode keeps the dummy settings between matches\n- Smaller download";
const NOTES_162 = "- Fixes a freeze on stage select with some controllers\n- Lobby list refreshes faster";

function latest(usf4Tag) {
  return {
    usf4: usf4Tag === "v1.6.2"
      ? release("v1.6.2", "SF4 Ember Netplay v1.6.2", NOTES_162, "2026-12-01T18:00:00Z")
      : release("v1.6.1", "SF4 Ember Netplay v1.6.1", NOTES_161, "2026-11-20T18:00:00Z"),
    sfxt: release("v0.14.0-beta.2", "SFxT Ember Netplay v0.14.0-beta.2", "- Beta: new rollback timing", "2026-11-29T12:00:00Z"),
    umvc3: release("v0.9.4", "UMvC3 Ember Netplay v0.9.4", "- Fixes assist inputs online", "2026-11-15T12:00:00Z"),
    sfv: release("v0.3.0", "SFV Ember Netplay v0.3.0", "- First public build", "2026-10-30T12:00:00Z"),
  };
}

// The Windows PC of most shots: USF4 and UMvC3 set up, SFxT found, SFV missing.
function windowsGames() {
  return [
    game("usf4", "Ultra Street Fighter IV", "USF4", "SF4 Ember Netplay", 45760,
      WIN_COMMON + "Super Street Fighter IV - Arcade Edition",
      { installed: installed("v1.6.1", WIN_MODS + "usf4"), steamEntry: true }),
    game("sfxt", "Street Fighter X Tekken", "SFxT", "SFxT Ember Netplay", 55550,
      WIN_COMMON + "Street Fighter X Tekken", { versionLabel: "GFWL", channel: "beta" }),
    game("umvc3", "Ultimate Marvel vs. Capcom 3", "UMvC3", "UMvC3 Ember Netplay", 357190,
      WIN_COMMON + "ULTIMATE MARVEL VS. CAPCOM 3",
      { installed: installed("v0.9.4", WIN_MODS + "umvc3"), steamEntry: true }),
    game("sfv", "Street Fighter V", "SFV", "SFV Ember Netplay", 310950, null),
  ];
}

const FR_FIXED = { level: "Problem", area: "Game settings", text: "Frame rate is VARIABLE, not FIXED.",
  fix: "In the game: Options > Display > Frame rate: FIXED. Matches desync without it.", action: "frame-rate-fixed" };
const GAMEBAR = { level: "Problem", area: "Background", text: "Xbox Game Bar records in the background.",
  fix: "Settings > Gaming > Captures > turn off \"Record what happened\": it records the game all the time.", action: "gamebar-history-off" };
const FSO = { level: "Check", area: "Game settings", text: "The game runs in Full Screen with Windows' fullscreen optimizations on.",
  fix: "Windows then composes the picture, which measured about a frame slower.", action: "fso-off" };
const WIFI = { level: "Problem", area: "Network", text: "You are on Wi-Fi (5 GHz).",
  fix: "Use an Ethernet cable to the router: Wi-Fi lag spikes show up as teleports and stutter." };

function pcCheckResult(problems, undo) {
  return {
    findings: [{ level: "Ok", area: "Game settings", text: "Stage Detail is HIGH.", fix: "" }, ...problems],
    undo,
    text: [
      "Ember PC check",
      "Windows        Windows 11 Home 24H2",
      "CPU            AMD Ryzen 5 5600",
      "GPU            NVIDIA GeForce RTX 3060",
      "Monitor 1      2560x1440, 144 Hz (game)",
      "Game           Ultra Street Fighter IV (Steam app 45760)",
      "Mod            SF4 Ember Netplay v1.6.1",
      "Relay EU       31 ms, 0% loss",
    ].join("\n"),
  };
}

function windows(tweak) {
  const cfg = {
    welcome: false,
    appVersion: "0.3.0",
    ov: {
      platform: "windows", steam: WIN_STEAM, steamRunning: false, catalogSource: "online",
      reportsConfigured: true, keepInTray: true, deckLayout: null, gameMode: false,
      games: windowsGames(),
    },
    latest: latest("v1.6.1"),
    launcherUpdate: null,
    logs: {
      found: [["usf4", 6], ["sfxt", 2], ["umvc3", 0], ["sfv", 0]],
      outbox: [{ file: "logs-2026-12-04-2114.zip", games: ["Ultra Street Fighter IV"], parts: 6, size: 412 * 1024, sent: false, pcCheck: true }],
      sent: [{ file: "logs-2026-11-28-1930.zip", games: ["Street Fighter X Tekken"], parts: 2, size: 96 * 1024, sent: true, code: "EMB-3F9A-8C" }],
      folder: "C:\\Users\\Player\\AppData\\Local\\EmberGames\\logs",
    },
  };
  if (tweak) tweak(cfg);
  return cfg;
}

const g = (cfg, id) => cfg.ov.games.find((x) => x.id === id);

// Steam Deck (Linux): USF4 ready, SFxT installed but Steam not set up yet.
function deck(tweak) {
  return windows((cfg) => {
    cfg.ov.platform = "linux";
    cfg.ov.steam = DECK_STEAM;
    cfg.ov.keepInTray = null;
    cfg.ov.deckLayout = [];
    for (const x of cfg.ov.games) {
      if (x.game) x.game.dir = x.game.dir.replace(WIN_COMMON, DECK_COMMON);
      if (x.installed) x.installed.dir = DECK_MODS + x.id;
    }
    g(cfg, "sfxt").installed = installed("v0.14.0-beta.2", DECK_MODS + "sfxt");
    g(cfg, "sfxt").launchReady = false;
    if (tweak) tweak(cfg);
  });
}

// Page helpers (strings run in the page, where app.js's globals live).
const select = (id) => `sel = ${JSON.stringify(id)}; renderList(); renderDetail();`;
const focus = (css) => `document.querySelector(${JSON.stringify(css)}).focus();`;
const blur = `document.activeElement && document.activeElement.blur();`;

module.exports = [
  {
    id: "library-overview", shot: "window",
    cfg: windows(),
    steps: [blur],
  },
  {
    id: "welcome-dialog", shot: "window",
    cfg: windows((cfg) => {
      cfg.welcome = true;
      g(cfg, "usf4").installed = null;
      g(cfg, "usf4").steamEntry = false;
      g(cfg, "usf4").existing = [{ source: "setup", version: "v1.6.0", dir: "C:\\Users\\Player\\AppData\\Local\\Programs\\SF4 Ember Netplay" }];
      g(cfg, "sfxt").versionLabel = "Steam";
      g(cfg, "umvc3").installed = null;
      g(cfg, "umvc3").steamEntry = false;
    }),
    steps: [],
  },
  {
    id: "game-not-found", shot: "window",
    cfg: windows(),
    steps: [select("sfv"), focus("#detail .btn.primary")],
  },
  {
    id: "install-mod", shot: "window",
    cfg: windows(),
    steps: [select("sfxt"), focus("#detail .btn.primary")],
  },
  {
    id: "installing-progress", shot: "dialog",
    cfg: windows(),
    steps: [
      select("sfxt"),
      `install("sfxt");`,
      `__shot.emit("install-progress", { id: "sfxt", step: 1, done: Math.round(21.3 * 1048576), total: Math.round(46.2 * 1048576) });`,
    ],
  },
  {
    id: "play", shot: "window",
    cfg: windows(),
    steps: [select("usf4"), focus("#detail .btn.primary"), `play("usf4");`],
  },
  {
    id: "update-ready", shot: "window",
    cfg: windows((cfg) => { cfg.latest = latest("v1.6.2"); }),
    steps: [select("usf4"), focus("#detail .btn.primary")],
  },
  {
    id: "previous-version", shot: "dialog",
    cfg: windows((cfg) => {
      cfg.latest = latest("v1.6.2");
      g(cfg, "usf4").installed.tag = "v1.6.2";
      cfg.previous = release("v1.6.1", "SF4 Ember Netplay v1.6.1", NOTES_161, "2026-11-20T18:00:00Z");
    }),
    steps: [select("usf4"), `goBack("usf4");`],
  },
  {
    id: "launcher-update-bar", shot: "window",
    cfg: windows((cfg) => {
      cfg.appVersion = "0.2.0";
      cfg.launcherUpdate = { version: "0.3.0", current: "0.2.0", page: "https://github.com/ember-games/launcher/releases", canInstall: true };
    }),
    steps: [select("usf4"), focus('[data-launcher-update="install"]')],
  },
  {
    id: "add-to-steam", shot: "dialog",
    cfg: windows((cfg) => {
      cfg.ov.steamRunning = true;
      g(cfg, "usf4").steamEntry = false;
      cfg.steamEntry = { name: "SF4 Ember Netplay", exe: '"' + WIN_MODS + 'usf4\\Ember.exe"', launchOptions: "", icon: WIN_MODS + "usf4\\icon.png" };
    }),
    steps: [select("usf4"), `addToSteam("usf4");`],
  },
  {
    id: "steam-setup-deck", shot: "window",
    cfg: deck((cfg) => { cfg.ov.steamRunning = true; }),
    steps: [select("sfxt"), `steamSetup("sfxt");`],
  },
  {
    id: "deck-back-buttons", shot: "window",
    cfg: deck(),
    steps: [`showTab("settings"); renderSettings();`, focus('[data-deck="on"]')],
  },
  {
    id: "crash-dialog", shot: "dialog",
    cfg: windows((cfg) => {
      // Thursday 2026-12-03 21:14 in the shot's time zone (Europe/London).
      cfg.crashes = [{ id: "usf4", name: "Ultra Street Fighter IV", at: Date.UTC(2026, 11, 3, 21, 14) / 1000 }];
    }),
    steps: [`crashCheck();`],
  },
  {
    id: "report-code", shot: "dialog",
    cfg: windows((cfg) => { cfg.reportCode = "EMB-7Q4K-2M"; }),
    steps: [`showTab("logs");`, `send("logs-2026-12-04-2114.zip");`, `sendNow("logs-2026-12-04-2114.zip");`],
  },
  {
    id: "logs-page", shot: "window",
    viewport: { width: 1280, height: 900 },  // taller, so the Sent list fits
    cfg: windows(),
    steps: [`showTab("logs");`, blur],
  },
  // PC check: real findings and fixes (crates/egl-core/src/pccheck/rules.rs, fix.rs).
  {
    id: "pc-check", shot: "dialog",
    viewport: { width: 1280, height: 1000 },  // taller, so the whole list and its title fit
    cfg: windows((cfg) => { cfg.pcCheck = pcCheckResult([FR_FIXED, GAMEBAR, FSO, WIFI], []); }),
    steps: [`pcCheck("usf4");`],
  },
  {
    id: "pc-check-undo", shot: "dialog",
    cfg: windows((cfg) => {
      cfg.pcCheck = pcCheckResult([WIFI], [
        { id: "frame-rate-fixed", label: "Set the game's frame rate to FIXED" },
        { id: "gamebar-history-off", label: "Turn off Game Bar background recording" },
        { id: "fso-off", label: "Disable fullscreen optimizations for the game" },
      ]);
    }),
    steps: [`pcCheck("usf4");`],
  },
  {
    id: "pc-check-clear", shot: "dialog",
    cfg: windows((cfg) => { cfg.pcCheck = pcCheckResult([], []); }),
    steps: [`pcCheck("usf4");`],
  },
];
