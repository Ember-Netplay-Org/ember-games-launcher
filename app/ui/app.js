// Ember Games Launcher page. Talks to the Rust side through invoke(); every
// string from outside (paths, release titles) goes through esc().
"use strict";

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (s) => document.querySelector(s);
const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

let ov = null;          // overview from Rust
let sel = null;         // selected game id
const latest = {};      // id -> { release } | { error }
let installing = null;  // id being installed

function toast(text) {
  const t = $("#toast");
  t.textContent = text;
  t.classList.add("on");
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => t.classList.remove("on"), 5000);
}

function errText(e) {
  return typeof e === "string" ? e : (e && e.message) || String(e);
}

// ---- status of one game ----

function gameState(g) {
  if (!g.game) return { tone: "bad", chip: "Game not found", primary: "Find game folder", act: "find" };
  if (ov.platform === "linux" && !g.prefixReady)
    return { tone: "wait", chip: "Start the game once from Steam", primary: "Find game folder", act: "prefix" };
  if (!g.installed && g.existing.length)
    return { tone: "wait", chip: "Found a copy installed outside the launcher", primary: "Use this copy", act: "adopt" };
  if (!g.installed) return { tone: "", chip: "Game found · mod not installed", primary: "Install mod", act: "install" };
  if (g.changedOutside)
    return { tone: "wait", chip: "Changed outside the launcher", primary: "Check files", act: "check" };
  const l = latest[g.id];
  if (l && l.release && l.release.tag !== g.installed.tag)
    return { tone: "wait", chip: "Update ready · " + l.release.tag, primary: "Update and play", act: "update" };
  if (ov.platform === "linux" && !g.launchReady)
    return { tone: "wait", chip: "Needs Steam setup", primary: "Finish Steam setup", act: "setup" };
  return { tone: "ok", chip: "Ready · " + g.installed.tag, primary: "Play", act: "play" };
}

const SOURCES = {
  setup: "Installed by its own setup",
  steamEntry: "Started by a Steam entry",
  linkHandler: "Opens Ember links",
  usualFolder: "In the usual folder",
};
function copyVersion(c) {
  return c.version || c.setupVersion || "version unknown";
}

function channelLabel(g) {
  const c = g.channels.find((c) => c.id === g.channel);
  return c ? c.label : g.channel;
}

// ---- rendering ----

function renderList() {
  $("#game-list").innerHTML = ov.games.map((g) => {
    const s = gameState(g);
    return `<button class="game ${g.id === sel ? "on" : ""}" data-game="${esc(g.id)}">
      <span class="tile"><img class="art" src="brand/${esc(g.id)}/${esc(g.id)}-ember-icon.png" alt="" data-fallback="${esc(g.short)}"></span>
      <span class="txt"><span class="nm">${esc(g.name)}</span><span class="chip ${s.tone}">${esc(s.chip)}</span></span>
    </button>`;
  }).join("");
}

function row(k, v, action, data) {
  const btn = action ? `<button class="link" ${data}>${esc(action)}</button>` : "";
  return `<div class="row"><span class="k">${esc(k)}</span><span class="v" title="${esc(v)}">${esc(v)}</span>${btn}</div>`;
}

function renderDetail() {
  const g = ov.games.find((g) => g.id === sel);
  if (!g) { $("#detail").innerHTML = ""; return; }
  const s = gameState(g);
  const l = latest[g.id];
  const rows = [];
  rows.push(row("Game folder", g.game ? g.game.dir : "Not found in any Steam library", g.game ? "Change" : "Pick folder", 'data-do="find"'));
  if (g.versionLabel) rows.push(row("Version found", g.versionLabel + " (app " + g.game.appid + ")"));
  const have = g.installed ? g.installed.tag : "Not installed";
  const avail = l ? (l.release ? l.release.tag : "Could not check: " + l.error) : "Checking…";
  rows.push(row("Mod version", g.installed ? `${have} installed · newest ${avail}` : `${have} · newest ${avail}`, l && l.release ? "What changed" : "", 'data-do="notes"'));
  rows.push(row("Channel", channelLabel(g), g.channels.length > 1 ? "‹ " + channelLabel(g) + " ›" : "", 'data-do="channel"'));
  if (g.installed) rows.push(row("Mod folder", g.installed.dir + (g.installed.adopted ? " (taken over)" : ""), "Open", 'data-folder="mod"'));
  if (g.installed && g.existing.length) rows.push(row("Other copies", g.existing.map((c) => c.dir).join(" · ")));
  if (g.installed) rows.push(row("Steam entry", g.steamEntry ? `Added as "${g.modName}"` : "Not added", g.steamEntry ? "Remove" : "Add", g.steamEntry ? 'data-do="unsteam"' : 'data-do="steam"'));
  if (g.edition && g.game) rows.push(row("Game data needed", g.edition, "Check", 'data-do="data"'));
  rows.push(row("Runs with", ov.platform === "linux" ? "Proton, in the game's own prefix" : "Windows, direct"));

  let note = "";
  if (s.act === "prefix") note = `<div class="note warn">Proton has not made this game's folder yet. Start ${esc(g.name)} once from Steam, quit it, then come back.</div>`;
  if (s.act === "adopt") note = `<div class="note stacked">
      <p>${esc(g.modName)} is already on this PC. The launcher can take that copy over: it updates and checks it in place, keeps your settings, and adds no second copy.</p>
      <div class="rows">${g.existing.map((c, i) => `<div class="row"><span class="k">${esc(SOURCES[c.source] || c.source)}</span>
        <span class="v" title="${esc(c.dir)}">${esc(copyVersion(c))} · ${esc(c.dir)}</span>
        <button class="link" data-adopt="${i}">Use this one</button></div>`).join("")}</div>
      <div class="buttons"><button class="btn ghost" data-do="install">Install a separate copy</button></div></div>`;
  if (s.act === "check") note = `<div class="note warn">The mod's files changed since the launcher last saw them, maybe by the mod's own updater. Check files finds out which release this copy is and whether any file is damaged.</div>`;
  if (s.act === "setup") note = `<div class="note warn">Steam needs one change so it can start the mod: the game's launch option gets Ember's wrapper. The game's own Play button still starts the plain game. Steam closes for a moment and opens again.</div>`;

  $("#detail").innerHTML = `
    <div class="hero"><img class="hero-art art" src="brand/${esc(g.id)}/${esc(g.id)}-ember-hero.png" alt=""><div>
      <span class="chip ${s.tone}">${esc(s.chip)}</span>
      <h1>${esc(g.name)}</h1><div class="rule"></div>
      <p>${esc(g.modName)}${g.blurb ? " · " + esc(g.blurb) : ""}</p>
    </div></div>
    <div class="actions">
      <button class="btn primary" data-do="${s.act}" ${installing ? "disabled" : ""}><span class="glyph">A</span>${esc(s.primary)}</button>
      ${g.installed && !g.steamEntry ? `<button class="btn" data-do="steam">Add to Steam</button>` : ""}
      ${g.installed && s.act !== "check" ? `<button class="btn" data-do="check">Check files</button>` : ""}
      ${g.installed ? `<button class="btn" data-do="install">Reinstall</button>` : ""}
      <button class="btn ghost" data-do="options"><span class="glyph">Y</span>Game options</button>
    </div>
    ${note}
    <div class="rows">${rows.join("")}</div>`;
}

function renderHeader() {
  const dot = $("#steam-dot");
  dot.className = "dot " + (ov.steam ? "ok" : "bad");
  $("#steam-text").textContent = (ov.steam ? "Steam found" : "Steam not found") + " · " + (ov.platform === "linux" ? "Linux" : "Windows");
}

async function refresh() {
  ov = await invoke("overview");
  for (const e of ov.steamEditErrors || []) toast("Steam was not changed: " + e);
  if (!sel || !ov.games.some((g) => g.id === sel)) sel = (ov.games.find((g) => g.installed) || ov.games.find((g) => g.game) || ov.games[0] || {}).id;
  renderHeader();
  renderList();
  renderDetail();
  renderSettings();
}

async function checkLatest(id) {
  try { latest[id] = { release: await invoke("latest", { id }) }; }
  catch (e) { latest[id] = { error: errText(e) }; }
  if (ov) { renderList(); renderDetail(); }
}

function checkAll() {
  ov.games.forEach((g) => checkLatest(g.id));
}

// A game the launcher has no artwork for keeps a text tile (and a plain hero).
document.addEventListener("error", (ev) => {
  const img = ev.target;
  if (!(img instanceof HTMLImageElement) || !img.classList.contains("art")) return;
  if (img.dataset.fallback) img.replaceWith(document.createTextNode(img.dataset.fallback));
  else img.remove();
}, true);

// ---- dialogs ----

let dialogBack = null;
function openDialog(html, onBack) {
  $("#dialog").innerHTML = html;
  $("#scrim").classList.add("on");
  dialogBack = onBack || closeDialog;
  const first = $("#dialog [data-primary]") || $("#dialog button");
  if (first) first.focus();
}
function closeDialog() {
  $("#scrim").classList.remove("on");
  $("#dialog").innerHTML = "";
  dialogBack = null;
  focusSelected();
}

const STEPS = ["Read the catalog and pick the release", "Download the package", "Check the file against its checksum", "Unpack it into its own folder", "Done"];

async function install(id, thenPlay, tag) {
  const g = ov.games.find((g) => g.id === id);
  installing = id;
  renderDetail();
  openDialog(`
    <span class="eyebrow">${esc(g.name)}</span>
    <h1>Installing ${esc(g.modName)}</h1><div class="rule"></div>
    <div><div class="muted" id="dl-text">Starting…</div></div>
    <div class="bar" role="progressbar" aria-label="Download progress"><div id="dl-bar"></div></div>
    <ol class="steps">${STEPS.map((s, i) => `<li data-step="${i}"><span class="d"></span>${esc(s)}</li>`).join("")}</ol>
    <p class="muted">${g.installed && g.installed.adopted
      ? "This updates the copy the launcher took over, in its own folder."
      : "The mod goes in a folder of its own, never into the game's folder."} Updating keeps the files the mod wrote there (settings, logs).</p>
    <div class="buttons"><button class="btn" data-close>Run in background</button></div>`);
  try {
    await invoke("install_mod", { id, tag: tag || null });
    closeDialog();
    toast(tag ? `${g.modName} ${tag} is installed. Update brings the newest back.` : g.modName + " is installed.");
    await refresh();
    const now = ov.games.find((x) => x.id === id);
    if (thenPlay && now) await play(id);
    else if (ov.platform === "linux" && now && !now.launchReady) steamSetup(id);
  } catch (e) {
    $("#dialog").innerHTML = `<span class="eyebrow">${esc(g.name)}</span><h1>Install did not finish</h1><div class="rule"></div>
      <div class="note err">${esc(errText(e))}</div><p class="muted">Nothing in the game's folder was changed, and a mod that was already installed is still there.</p>
      <div class="buttons"><button class="btn" data-close>Close</button><button class="btn primary" data-primary data-retry="${esc(id)}" data-retrytag="${esc(tag || "")}">Try again</button></div>`;
  } finally {
    installing = null;
    renderDetail();
  }
}

function onProgress(p) {
  if (!$("#dl-bar")) return;
  document.querySelectorAll("ol.steps li").forEach((li) => {
    const i = +li.dataset.step;
    li.className = i < p.step ? "done" : i === p.step ? "now" : "";
    li.querySelector(".d").textContent = i < p.step ? "✓" : i === p.step ? "•" : "";
  });
  if (p.step === 1 && p.total) {
    const pct = Math.floor((p.done / p.total) * 100);
    $("#dl-bar").style.width = pct + "%";
    $("#dl-text").textContent = `Downloading · ${pct}% · ${(p.done / 1048576).toFixed(1)} of ${(p.total / 1048576).toFixed(1)} MB`;
  } else if (p.step > 1) {
    $("#dl-bar").style.width = "100%";
    $("#dl-text").textContent = STEPS[p.step];
  }
}

async function play(id) {
  try {
    await invoke("play", { id });
    toast("Starting " + ov.games.find((g) => g.id === id).modName + "…");
  } catch (e) {
    if (errText(e) === "steam-setup") steamSetup(id);
    else toast(errText(e));
  }
}

function steamWarn() {
  return ov.steamRunning
    ? `<div class="note warn">Steam is running. It must close for a moment to save this, then it opens again by itself.${ov.gameMode ? " The launcher closes with it; start it again from your library." : ""}</div>`
    : "";
}

function steamSetup(id) {
  const g = ov.games.find((g) => g.id === id);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Finish Steam setup</h1><div class="rule"></div>
    <p class="muted">On Linux the mod runs in the game's own Proton session. Ember's wrapper goes in front of ${esc(g.name)}'s launch option; it starts the mod only when the launcher asks, so the game's own Play button still starts the plain game.</p>
    ${steamWarn()}
    <div class="buttons"><button class="btn" data-close>Not now</button>
    <button class="btn primary" data-primary data-setup="${esc(id)}">${ov.steamRunning ? "Restart Steam and set up" : "Set up"}</button></div>`);
}

async function doSetup(id) {
  $("#dialog .buttons").innerHTML = `<span class="muted">Working… Steam may close and open again.</span>`;
  try {
    await invoke("steam_setup", { id, restart: true });
    closeDialog();
    toast("Steam is set up for " + ov.games.find((g) => g.id === id).modName + ".");
    await refresh();
  } catch (e) {
    closeDialog();
    toast(errText(e));
  }
}

async function addToSteam(id) {
  const g = ov.games.find((g) => g.id === id);
  let entry;
  try { entry = await invoke("steam_entry_preview", { id }); } catch (e) { toast(errText(e)); return; }
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Add ${esc(g.modName)} to Steam</h1><div class="rule"></div>
    <p class="muted">Adds its own entry to your Steam library, so it starts from Big Picture, Steam Deck Game Mode and Steam Input layouts. The normal game entry stays as it is.</p>
    <div class="rows">
      ${row("Name in Steam", entry.name)}
      ${row("Starts", entry.exe.replace(/"/g, "") + (entry.launchOptions ? " " + entry.launchOptions : ""))}
      ${row("Collection", "Ember")}
      ${row("Pictures", entry.icon ? "From the mod's own artwork" : "Steam's default (the mod has no artwork yet)")}
    </div>
    ${steamWarn()}
    <div class="buttons"><button class="btn" data-close>Not now</button>
    <button class="btn primary" data-primary data-addsteam="${esc(id)}">${ov.steamRunning ? "Restart Steam and add" : "Add"}</button></div>`);
}

function removeFromSteam(id) {
  const g = ov.games.find((g) => g.id === id);
  if (!ov.steamRunning) return doAddSteam(id, true);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Remove ${esc(g.modName)} from Steam</h1><div class="rule"></div>
    <p class="muted">Takes its entry out of your Steam library. The game and the mod stay installed.</p>
    ${steamWarn()}
    <div class="buttons"><button class="btn" data-close>Not now</button>
    <button class="btn primary" data-primary data-unsteamyes="${esc(id)}">Restart Steam and remove</button></div>`);
}

async function doAddSteam(id, remove) {
  $("#dialog .buttons") && ($("#dialog .buttons").innerHTML = `<span class="muted">Working… Steam may close and open again.</span>`);
  try {
    await invoke(remove ? "remove_from_steam" : "add_to_steam", { id, restart: true });
    closeDialog();
    toast(remove ? "Removed from Steam." : "Added to Steam.");
    await refresh();
  } catch (e) {
    closeDialog();
    toast(errText(e));
  }
}

async function findFolder(id) {
  const dir = await T.dialog.open({ directory: true, title: "Pick the game's folder" });
  if (!dir) return;
  try { await invoke("set_folder", { id, folder: dir }); await refresh(); toast("Game folder saved."); }
  catch (e) { toast(errText(e)); }
}

async function cycleChannel(id) {
  const g = ov.games.find((g) => g.id === id);
  const i = g.channels.findIndex((c) => c.id === g.channel);
  const next = g.channels[(i + 1) % g.channels.length];
  await invoke("set_channel", { id, channel: next.id });
  delete latest[id];
  await refresh();
  checkLatest(id);
  if (g.installed) toast(`Channel is ${next.label}. Update to switch the installed build.`);
}

function options(id) {
  const g = ov.games.find((g) => g.id === id);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Game options</h1><div class="rule"></div>
    <div class="grid">
      ${g.installed ? `<button class="btn" data-folder="mod">Open mod folder</button>` : ""}
      ${g.game ? `<button class="btn" data-folder="game">Open game folder</button>` : ""}
      <button class="btn" data-do-dialog="find">Change game folder</button>
      ${g.installed ? `<button class="btn" data-bundle="${esc(id)}">Zip new logs</button>` : ""}
      ${g.installed ? `<button class="btn" data-back="${esc(id)}">Previous version…</button>` : ""}
      ${g.installed && id === "usf4" ? `<button class="btn" data-ecfg-open="${esc(id)}">Ember settings…</button>` : ""}
      ${g.installed ? `<button class="btn ghost" data-uninstall="${esc(id)}">${g.installed.adopted ? "Stop managing" : "Uninstall mod"}</button>` : ""}
    </div>
    <div class="buttons"><button class="btn" data-close>Back</button></div>`);
}

// Ember's own settings, changed while the game is closed. Rows come from the launcher (embercfg.rs).
let ecfg = { id: null, rows: [] };
function ecfgValue(r, v) {
  const k = r.kind;
  if (k.type === "toggle") return v ? "On" : "Off";
  if (k.type === "choice") return (k.options.find((o) => o[0] === v) || [v, String(v)])[1];
  if (k.type === "number") return k.unit === "x" ? Number(v).toFixed(2) + "x" : v + k.unit;
  return String(v);
}
function ecfgControls(r) {
  const k = r.kind, key = esc(r.key);
  const btn = (val, text, dir, off) => `<button class="link" data-ecfg="${key}" data-ecfgdir="${dir}" data-ecfgval='${esc(JSON.stringify(val))}'${off ? " disabled" : ""}>${text}</button>`;
  if (k.type === "toggle") return btn(!r.value, r.value ? "Turn off" : "Turn on", "t");
  if (k.type === "text") return `<input class="ecfg-name" maxlength="31" value="${esc(r.value)}" aria-label="${esc(r.label)}"><button class="link" data-ecfg-name="${key}">Save</button>`;
  let prev, next;
  if (k.type === "choice") {
    const i = k.options.findIndex((o) => o[0] === r.value);
    prev = i > 0 ? k.options[i - 1][0] : null;
    next = i >= 0 && i < k.options.length - 1 ? k.options[i + 1][0] : null;
  } else {
    prev = r.value - k.step >= k.min - 1e-9 ? r.value - k.step : null;
    next = r.value + k.step <= k.max + 1e-9 ? r.value + k.step : null;
  }
  return btn(prev, "‹", "p", prev === null) + btn(next, "›", "n", next === null);
}
function ecfgRender(focusKey, focusDir) {
  const g = ov.games.find((g) => g.id === ecfg.id);
  let group = "";
  const rows = ecfg.rows.map((r) => {
    const head = r.group !== group ? `<div class="row ecfg-group"><span class="k">${esc((group = r.group))}</span></div>` : "";
    return head + `<div class="row" title="${esc(r.help)}"><span class="k">${esc(r.label)}</span>${r.kind.type === "text" ? "" : `<span class="v">${esc(ecfgValue(r, r.value))}</span>`}${ecfgControls(r)}</div>`;
  }).join("");
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Ember settings</h1><div class="rule"></div>
    <p class="muted">The same settings as in the game's Ember menu. Change them with the game closed; they apply the next time it starts.</p>
    <div class="rows ecfg">${rows}</div>
    <div class="buttons"><button class="btn" data-close data-primary>Done</button></div>`);
  const f = focusKey && document.querySelector(`[data-ecfg="${CSS.escape(focusKey)}"][data-ecfgdir="${focusDir}"]:not(:disabled)`);
  if (f) f.focus();
}
async function ecfgOpen(id) {
  try { ecfg = { id, rows: await invoke("ember_settings", { id }) }; } catch (e) { return toast(errText(e)); }
  ecfgRender();
}
// One change at a time: a press while one is saving waits, and only the newest waiting one is sent.
let ecfgBusy = false, ecfgNext = null;
async function ecfgSet(key, value, dir) {
  if (ecfgBusy) { ecfgNext = [key, value, dir]; return; }
  ecfgBusy = true;
  try {
    ecfg.rows = await invoke("ember_setting_set", { id: ecfg.id, key, value });
    ecfgRender(key, dir);
  } catch (e) { toast(errText(e)); }
  ecfgBusy = false;
  if (ecfgNext) { const n = ecfgNext; ecfgNext = null; ecfgSet(...n); }
}

// Back to the release before the installed one, same channel: for an update that broke something.
async function goBack(id) {
  const g = ov.games.find((g) => g.id === id);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Previous version</h1><div class="rule"></div><p class="muted">Looking on GitHub…</p>`);
  let r;
  try { r = await invoke("previous_release", { id }); } catch (e) { closeDialog(); return toast(errText(e)); }
  if (!r) return openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Previous version</h1><div class="rule"></div>
    <p class="muted">GitHub lists no ${esc(channelLabel(g))} release before ${esc(g.installed.tag)}.</p>
    <div class="buttons"><button class="btn" data-close data-primary>Back</button></div>`);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Go back to ${esc(r.tag)}?</h1><div class="rule"></div>
    <p>You have ${esc(g.installed.tag)}. ${esc(r.tag)} is the ${esc(channelLabel(g))} release before it${r.published ? `, from ${esc(r.published.slice(0, 10))}` : ""}.</p>
    <p class="muted">Its files replace the mod's; your settings, replays and logs stay. Update brings the newest back.</p>
    <div class="note notes-box">${esc(r.notes || "No notes on this release.")}</div>
    <div class="buttons"><button class="btn" data-close>Keep ${esc(g.installed.tag)}</button>
    <button class="btn primary" data-primary data-back-yes="${esc(id)}" data-backtag="${esc(r.tag)}">Install ${esc(r.tag)}</button></div>`);
}

function notes(id) {
  const l = latest[id];
  if (!l || !l.release) return;
  const r = l.release;
  openDialog(`<span class="eyebrow">${esc(r.tag)}</span><h1>${esc(r.title)}</h1><div class="rule"></div>
    <div class="note notes-box">${esc(r.notes || "No notes on this release.")}</div>
    <div class="buttons"><button class="btn ghost" data-page="${esc(r.page)}">Open release page</button><button class="btn" data-close>Back</button></div>`);
}

async function uninstall(id) {
  const g = ov.games.find((g) => g.id === id);
  if (g.installed && g.installed.adopted) return openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Stop managing ${esc(g.modName)}?</h1><div class="rule"></div>
    <p class="muted">The launcher forgets this copy and stops updating it. The folder stays as it is; remove it with its own uninstaller if you want it gone.</p>
    <div class="buttons"><button class="btn" data-close data-primary>Keep managing</button><button class="btn ghost" data-uninstall-yes="${esc(id)}">Stop managing</button></div>`);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Uninstall ${esc(g.modName)}?</h1><div class="rule"></div>
    <p class="muted">Its folder is removed. The game itself and the mod's settings in your user folder stay.</p>
    <div class="buttons"><button class="btn" data-close data-primary>Keep it</button><button class="btn ghost" data-uninstall-yes="${esc(id)}">Uninstall</button></div>`);
}

async function adopt(id, index, quiet) {
  const g = ov.games.find((g) => g.id === id);
  const c = g.existing[index];
  if (!c) return;
  try {
    const rec = await invoke("adopt_mod", { id, dir: c.dir });
    if (!quiet) toast(`${g.modName} ${rec.tag === "unknown" ? "" : rec.tag + " "}is now managed by the launcher.`);
  } catch (e) { toast(errText(e)); }
  await refresh();
  checkLatest(id);
}

async function checkFiles(id) {
  const g = ov.games.find((g) => g.id === id);
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Checking ${esc(g.modName)}</h1><div class="rule"></div>
    <div class="muted">Finding which release this copy is, then comparing every file with it…</div>
    <div class="buttons"><button class="btn" data-close>Close</button></div>`);
  let r;
  try { r = await invoke("check_mod", { id }); }
  catch (e) {
    openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Could not check</h1><div class="rule"></div>
      <div class="note err">${esc(errText(e))}</div><div class="buttons"><button class="btn" data-close data-primary>Close</button></div>`);
    return;
  }
  await refresh();
  const repair = `<button class="btn primary" data-primary data-repair="${esc(id)}">Repair</button>`;
  if (!r.check) {
    openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>No release matches this copy</h1><div class="rule"></div>
      <p class="muted">It may be a test build or changed by hand. Repair installs the newest ${esc(channelLabel(g))} release over it and keeps your settings and logs.</p>
      <div class="buttons"><button class="btn" data-close>Leave it</button>${repair}</div>`);
    return;
  }
  const c = r.check;
  if (!c.missing.length && !c.changed.length) {
    openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>All files are fine</h1><div class="rule"></div>
      <p class="muted">All ${c.files} files are the ones in ${esc(r.tag)}.</p>
      <div class="buttons"><button class="btn primary" data-primary data-close>Done</button></div>`);
    return;
  }
  const list = [...c.missing.map((f) => "Missing · " + f), ...c.changed.map((f) => "Changed · " + f)];
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>${list.length} of ${c.files} files differ from ${esc(r.tag)}</h1><div class="rule"></div>
    <div class="note notes-box">${list.slice(0, 12).map(esc).join("<br>")}${list.length > 12 ? "<br>… and " + (list.length - 12) + " more" : ""}</div>
    <p class="muted">Repair installs the newest ${esc(channelLabel(g))} release over this copy. Your settings and logs stay.</p>
    <div class="buttons"><button class="btn" data-close>Leave it</button>${repair}</div>`);
}

async function firstRun() {
  const found = ov.games.filter((g) => g.game);
  const picks = new Set(found.filter((g) => !g.installed && (g.existing.length || ov.platform !== "linux" || g.prefixReady)).map((g) => g.id));
  const label = () => {
    const take = [...picks].filter((id) => ov.games.find((g) => g.id === id).existing.length).length;
    const add = picks.size - take;
    const parts = [];
    if (add) parts.push(`Install ${add} mod${add === 1 ? "" : "s"}`);
    if (take) parts.push(`${add ? "take over" : "Take over"} ${take}`);
    return parts.join(", ") || "Install";
  };
  const draw = () => openDialog(`
    <span class="eyebrow">Welcome</span>
    <h1>We found ${found.length} of your ${ov.games.length} games</h1><div class="rule"></div>
    <p class="muted">Pick which Ember mods to set up. A mod that is already on this PC is taken over: the launcher updates that copy instead of installing a second one. You can change this later in the Library.</p>
    <div class="stack">
    ${ov.games.map((g) => {
      const can = g.game && !g.installed;
      const chip = !g.game ? `<span class="chip bad">Not found</span>` : g.installed ? `<span class="chip wait">Already set up</span>`
        : g.existing.length ? `<span class="chip wait">Installed · ${esc(copyVersion(g.existing[0]))}</span>`
        : `<span class="chip ok">Found${g.versionLabel ? " · " + esc(g.versionLabel) : ""}</span>`;
      const where = g.existing.length && !g.installed ? "Mod in " + g.existing[0].dir : g.game ? g.game.dir : "Not in any Steam library";
      return `<button class="pick ${picks.has(g.id) ? "on" : ""}" data-pick="${esc(g.id)}" ${can ? "" : "disabled"}>
        <span class="box" aria-hidden="true">${picks.has(g.id) ? "✓" : ""}</span>
        <span class="txt"><span>${esc(g.name)}</span><span class="where">${esc(where)}</span></span>${chip}</button>`;
    }).join("")}</div>
    <div class="buttons"><button class="btn" data-close>Skip for now</button>
    <button class="btn primary" data-primary data-installpicks ${picks.size ? "" : "disabled"}>${esc(label())}</button></div>`);
  firstRun.picks = picks;
  firstRun.draw = draw;
  draw();
}

// ---- logs page ----

let logsView = {};

async function renderLogs() {
  const v = await invoke("logs_view");
  logsView = v;
  const counts = Object.fromEntries(v.found);
  $("#logs-games").innerHTML = ov.games.map((g) => `<div class="card"><span class="nm">${esc(g.name)}</span>
    <span class="muted">${counts[g.id] ? counts[g.id] + " log file" + (counts[g.id] === 1 ? "" : "s") : "No logs yet"}</span>
    <button class="btn small" data-pccheck="${esc(g.id)}">PC check</button>
    <button class="btn small" data-bundle="${esc(g.id)}" ${counts[g.id] ? "" : "disabled"}>Zip new logs</button></div>`).join("");
  const line = (b) => `<div class="row"><span class="k">${esc(b.games.join(", "))}</span>
    <span class="v">${esc(b.file)} · ${b.parts} file${b.parts === 1 ? "" : "s"} · ${(b.size / 1024).toFixed(0)} KB</span>
    ${b.sent ? (b.code ? `<span class="code">${esc(b.code)}</span>` : "") : `<button class="link" data-send="${esc(b.file)}" ${ov.reportsConfigured ? "" : "disabled"}>Send</button>`}</div>`;
  $("#outbox").innerHTML = v.outbox.length ? v.outbox.map(line).join("") : `<div class="row"><span class="v muted">Nothing waiting.</span></div>`;
  $("#sent").innerHTML = v.sent.length ? v.sent.slice(0, 20).map(line).join("") : `<div class="row"><span class="v muted">Nothing sent yet.</span></div>`;
  $("#logs-note").innerHTML = ov.reportsConfigured ? "" :
    `<div class="note warn">Sending is not set up yet. Bundles are saved in the logs folder; attach one to a bug report by hand for now.</div>`;
}

async function bundle(ids) {
  try {
    const b = await invoke("make_log_bundle", { ids });
    toast(b ? `Zipped ${b.parts} new log file${b.parts === 1 ? "" : "s"}: ${b.file}` : "No new logs since the last bundle you sent.");
  } catch (e) { toast(errText(e)); }
  if ($("#view-logs").classList.contains("on")) renderLogs();
}

// Crash notice: a game wrote a new crash dump since the player was last asked. Asked once per crash.
let crashAsking = false;
async function crashCheck() {
  if (crashAsking || dialogBack) return;
  let list = [];
  try { list = await invoke("crash_check"); } catch (_) { return; }
  const c = list[0];
  if (!c) return;
  crashAsking = true;
  const when = new Date(c.at * 1000).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
  openDialog(`
    <span class="eyebrow">${esc(c.name)}</span>
    <h1>The game crashed</h1><div class="rule"></div>
    <p>${esc(c.name)} crashed (${esc(when)}). Its logs and the small crash report help the Ember developers find out why.</p>
    <p class="muted">You see what goes before anything is sent. No names or addresses are in it.</p>
    <div class="buttons"><button class="btn" data-crash="later" data-crashid="${esc(c.id)}" data-crashat="${c.at}">Not now</button>
    <button class="btn primary" data-primary data-crash="send" data-crashid="${esc(c.id)}" data-crashat="${c.at}">Send the logs…</button></div>`,
    () => crashAnswer(c.id, c.at, false));
}

async function crashAnswer(id, at, sendIt) {
  try { await invoke("crash_ack", { id, at }); } catch (_) { /* asked again next time */ }
  crashAsking = false;
  closeDialog();
  if (!sendIt) return;
  let b = null;
  try { b = await invoke("make_log_bundle", { ids: [id] }); } catch (e) { return toast(errText(e)); }
  if (!b) return toast("No new logs since the last bundle you sent.");
  await renderLogs();
  send(b.file);
}
setInterval(crashCheck, 15000);
window.addEventListener("focus", crashCheck);

// PC check: what is found on this PC for a game, shown in full before anything is sent.
async function pcCheck(id) {
  openDialog(`<span class="eyebrow">PC check</span><h1>Checking this PC…</h1><div class="rule"></div>`);
  let v;
  try { v = await invoke("pc_check", { id }); } catch (e) { closeDialog(); return toast(errText(e)); }
  const tag = { Problem: "Problem", Check: "Check", Ok: "OK" };
  const items = v.findings.filter((f) => f.level !== "Ok");
  const game = id ? ` data-pcgame="${esc(id)}"` : "";
  const fixBtn = (f) => f.action
    ? `<div class="buttons"><button class="btn small" data-pcfix="${esc(f.action)}"${game}>${f.action === "check-files" ? "Check files" : "Fix"}</button></div>` : "";
  const list = items.length ? items.map((f) => `<div class="note ${f.level === "Problem" ? "err" : "warn"} stacked">
      <p><b>${tag[f.level]}</b> · ${esc(f.area)}: ${esc(f.text)}</p>${f.fix ? `<p class="muted">${esc(f.fix)}</p>` : ""}${fixBtn(f)}</div>`).join("")
    : `<div class="note">Nothing to fix was found.</div>`;
  const fixable = items.filter((f) => f.action && f.action !== "check-files");
  const undo = (v.undo || []).length ? `<span class="eyebrow">Changed by the launcher</span><div class="rows">${v.undo.map((a) => `
      <div class="row"><span class="v">${esc(a.label)}</span><button class="btn small" data-pcundo="${esc(a.id)}"${game}>Undo</button></div>`).join("")}</div>` : "";
  openDialog(`
    <span class="eyebrow">PC check</span>
    <h1>${items.length ? items.length + " thing" + (items.length === 1 ? "" : "s") + " to look at" : "All clear"}</h1><div class="rule"></div>
    ${list}
    ${undo}
    <details><summary class="muted">Everything it read (this text goes with your logs)</summary><pre class="notes-box">${esc(v.text)}</pre></details>
    <div class="buttons"><button class="btn" data-copy="${esc(v.text)}">Copy</button>
    ${fixable.length > 1 ? `<button class="btn" data-pcfixall="${esc(fixable.map((f) => f.action).join("|"))}"${game}>Fix all ${fixable.length}</button>` : ""}
    <button class="btn primary" data-primary data-close>Done</button></div>`);
}

// Fix buttons: each change is made by the launcher and can be undone from the same dialog.
async function pcFix(id, fixes) {
  const done = [], failed = [];
  for (const fix of fixes) {
    try { done.push(await invoke("pc_fix", { id, fix })); } catch (e) { failed.push(errText(e)); }
  }
  toast([...done, ...failed].join(" ") || "Nothing to change.");
  await pcCheck(id);
}

async function pcUndo(id, fix) {
  try { toast(await invoke("pc_undo", { id, fix })); } catch (e) { toast(errText(e)); }
  await pcCheck(id);
}

// Send asks first: what goes, an optional note, and who reads it. Then it shows the report code.
function send(file) {
  const b = (logsView.outbox || []).find((x) => x.file === file);
  if (!b) return;
  openDialog(`
    <span class="eyebrow">Send logs</span>
    <h1>Send to the Ember developers</h1><div class="rule"></div>
    <div class="rows"><div class="row"><span class="k">Games</span><span class="v">${esc(b.games.join(", "))}</span></div>
    <div class="row"><span class="k">Files</span><span class="v">${b.parts} file${b.parts === 1 ? "" : "s"} · ${(b.size / 1024).toFixed(0)} KB</span></div>
    ${b.pcCheck ? `<div class="row"><span class="k">PC check</span><span class="v">included: PC, monitors, game settings (no names or addresses)</span></div>` : ""}</div>
    <label class="field"><span>What went wrong? (optional)</span>
    <textarea id="send-note" maxlength="1000" rows="4" placeholder="For example: the game froze on stage select after a rematch."></textarea></label>
    <div class="muted">Your account name is taken out of file paths. Logs are kept 90 days and read only by the Ember developers.</div>
    <div class="buttons"><button class="btn" data-close>Cancel</button>
    <button class="btn primary" data-primary data-sendyes="${esc(file)}">Send</button></div>`);
}

async function sendNow(file) {
  const note = ($("#send-note") || {}).value || "";
  const btn = $("#dialog [data-sendyes]");
  if (btn) { btn.disabled = true; btn.textContent = "Sending…"; }
  try {
    const code = await invoke("send_log_bundle", { file, note });
    openDialog(`
      <span class="eyebrow">Sent</span>
      <h1>Your report code</h1><div class="rule"></div>
      <div class="report-code">${esc(code || "sent")}</div>
      <div class="muted">Paste this code in the Ember Discord's #support channel so the developers can find your logs.</div>
      <div class="buttons"><button class="btn" data-copy="${esc(code)}">Copy code</button>
      <button class="btn primary" data-primary data-close>Done</button></div>`);
  } catch (e) {
    closeDialog();
    toast(errText(e));
  }
  renderLogs();
}

// ---- settings page ----

let appVersion = "";
if (T.app) T.app.getVersion().then((v) => { appVersion = v; }, () => {});

function renderSettings() {
  $("#settings-rows").innerHTML = [
    row("Steam", ov.steam || "Not found"),
    row("Catalog", ov.catalogSource === "online" ? "Newest, from the launcher's repo" : ov.catalogSource === "saved" ? "Last one fetched (offline)" : ov.catalogSource === "file" ? "A local file (EMBER_GAMES_CATALOG)" : "The copy built into this launcher"),
    row("Launcher data", "Mods, downloads and logs", "Open", 'data-folder-global="data"'),
    ...(ov.keepInTray == null ? [] : [row("Closing the window",
      ov.keepInTray ? "Keeps the launcher in the tray (it uses almost no memory there)" : "Quits the launcher",
      ov.keepInTray ? "Quit instead" : "Keep in the tray", `data-tray="${ov.keepInTray ? "off" : "on"}"`)]),
    ...(ov.deckLayout == null ? [] : [row("Steam Deck back buttons",
      ov.deckLayout.length
        ? "L4 = LB, L5 = LT, R4 = RB, R5 = RT in " + ov.deckLayout.map((id) => ov.games.find((g) => g.id === id)?.name || id).join(", ")
        : "Not set: L4, L5, R4 and R5 do nothing in Steam's default layout",
      ov.deckLayout.length ? "Remove…" : "Set up…", `data-deck="${ov.deckLayout.length ? "off" : "on"}"`)]),
    row("Version", "Ember Games Launcher " + (appVersion || "")),
  ].join("");
}

// Steam Deck: Ember's back-button layout in Steam, for every Ember game found.
function deckLayout(on) {
  openDialog(`<span class="eyebrow">Steam Deck</span><h1>${on ? "Set up the back buttons" : "Remove the back buttons"}</h1><div class="rule"></div>
    ${on
      ? `<p class="muted">Steam's Gamepad layout with the back buttons added: L4 = LB, L5 = LT, R4 = RB, R5 = RT. In USF4's default buttons that is 3P, 3K, HP and HK; change what the buttons do in each game's own button settings.</p>
         <p class="muted">It is set for each Ember game found, except games where you already picked a layout in Steam. You can change it any time in Steam: the game → Controller settings.</p>`
      : `<p class="muted">The games go back to Steam's default layout. Layouts you picked yourself are not touched.</p>`}
    ${ov.steamRunning ? `<div class="note warn">Steam reads controller layouts when it starts, so it restarts after this.${ov.gameMode ? " In Game Mode the launcher closes with it; start it again from your library." : ""}</div>` : ""}
    <div class="buttons"><button class="btn" data-close>Not now</button>
    <button class="btn primary" data-primary data-deckyes="${on ? "on" : "off"}">${ov.steamRunning ? "Restart Steam and " + (on ? "set up" : "remove") : on ? "Set up" : "Remove"}</button></div>`);
}

async function deckLayoutDo(on) {
  $("#dialog .buttons").innerHTML = `<span class="muted">Working… Steam closes and opens again.</span>`;
  try {
    const n = await invoke("deck_layout", { on });
    closeDialog();
    toast(on ? (n ? "Back buttons set." : "Every game already had a layout you picked; nothing changed.") : "Back buttons removed.");
  } catch (e) {
    closeDialog();
    toast(errText(e));
  }
  await refresh();
  renderSettings();
}

// ---- tabs and input ----

function showTab(name) {
  document.querySelectorAll("nav button").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === name)));
  document.querySelectorAll(".view").forEach((v) => v.classList.toggle("on", v.id === "view-" + name));
  if (name === "logs") renderLogs();
  const first = document.querySelector(".view.on button:not(:disabled)");
  if (first) first.focus();
}

function focusSelected() {
  const b = document.querySelector(`.game[data-game="${CSS.escape(sel || "")}"]`);
  if (b && $("#view-library").classList.contains("on")) b.focus();
}

document.addEventListener("click", async (ev) => {
  const t = ev.target.closest("button");
  if (!t) return;
  const d = t.dataset;
  if (d.tab) return showTab(d.tab);
  if (d.launcherUpdate === "install") return installLauncherUpdate();
  if (d.launcherUpdate === "notes") return invoke("open_release_page", { url: launcherUpdate.page }).catch((e) => toast(errText(e)));
  if (d.game) { sel = d.game; renderList(); renderDetail(); focusSelected(); return; }
  if (d.close !== undefined) return closeDialog();
  if (d.retry) return install(d.retry, false, d.retrytag || null);
  if (d.setup) return doSetup(d.setup);
  if (d.addsteam) return doAddSteam(d.addsteam, false);
  if (d.unsteamyes) return doAddSteam(d.unsteamyes, true);
  if (d.pick) { const p = firstRun.picks; p.has(d.pick) ? p.delete(d.pick) : p.add(d.pick); return firstRun.draw(); }
  if (d.installpicks !== undefined) {
    closeDialog();
    for (const id of firstRun.picks) {
      const g = ov.games.find((g) => g.id === id);
      if (g.existing.length) await adopt(id, 0, true); else await install(id);
    }
    return;
  }
  if (d.adopt !== undefined) return adopt(sel, +d.adopt);
  if (d.datafull) return dataCheck(sel, true);
  if (d.patch) return dataPatch(sel, d.patch);
  if (d.rollback) return dataRollback(sel, false);
  if (d.rollbackYes) return dataRollback(sel, true);
  if (d.xlln) return xllnRestore(sel);
  if (d.repair) { closeDialog(); return install(d.repair); }
  if (d.folder) return invoke("open_folder", { kind: d.folder, id: sel }).catch((e) => toast(errText(e)));
  if (d.tray) {
    try { await invoke("set_keep_in_tray", { on: d.tray === "on" }); } catch (e) { return toast(errText(e)); }
    await refresh();
    return renderSettings();
  }
  if (d.deck) return deckLayout(d.deck === "on");
  if (d.deckyes) return deckLayoutDo(d.deckyes === "on");
  if (d.folderGlobal) return invoke("open_folder", { kind: d.folderGlobal }).catch((e) => toast(errText(e)));
  if (d.page) return invoke("open_release_page", { url: d.page }).catch((e) => toast(errText(e)));
  if (d.bundle) { closeDialog(); return bundle([d.bundle]); }
  if (d.ecfgOpen) return ecfgOpen(d.ecfgOpen);
  if (d.ecfg) return ecfgSet(d.ecfg, JSON.parse(d.ecfgval), d.ecfgdir);
  if (d.ecfgName) return ecfgSet(d.ecfgName, t.previousElementSibling.value, "t");
  if (d.back) return goBack(d.back);
  if (d.backYes) { closeDialog(); return install(d.backYes, false, d.backtag); }
  if (d.crash) return crashAnswer(d.crashid, Number(d.crashat), d.crash === "send");
  if (d.pccheck) return pcCheck(d.pccheck);
  if (d.pcfix === "check-files") { closeDialog(); return checkFiles(d.pcgame); }
  if (d.pcfix) return pcFix(d.pcgame || null, [d.pcfix]);
  if (d.pcfixall) return pcFix(d.pcgame || null, d.pcfixall.split("|"));
  if (d.pcundo) return pcUndo(d.pcgame || null, d.pcundo);
  if (d.send) return send(d.send);
  if (d.sendyes) return sendNow(d.sendyes);
  if (d.copy) return navigator.clipboard.writeText(d.copy).then(() => toast("Copied."), () => toast("Copy failed; select the code instead."));
  if (d.uninstall) return uninstall(d.uninstall);
  if (d.uninstallYes) { closeDialog(); const was = ov.games.find((g) => g.id === d.uninstallYes); try { await invoke("uninstall_mod", { id: d.uninstallYes }); toast(was && was.installed && was.installed.adopted ? "The launcher no longer manages it." : "Uninstalled."); } catch (e) { toast(errText(e)); } return refresh(); }
  if (d.doDialog === "find") { closeDialog(); return findFolder(sel); }
  if (t.id === "rescan") { await refresh(); checkAll(); return toast("Scanned again."); }
  if (t.id === "bundle-all") return bundle([]);
  if (t.id === "open-logs") return invoke("open_folder", { kind: "logs" });
  switch (d.do) {
    case "find": case "prefix": return findFolder(sel);
    case "install": return install(sel);
    case "adopt": return adopt(sel, 0);
    case "check": return checkFiles(sel);
    case "update": return install(sel, true);
    case "play": return play(sel);
    case "setup": return steamSetup(sel);
    case "steam": return addToSteam(sel);
    case "unsteam": return removeFromSteam(sel);
    case "channel": return cycleChannel(sel);
    case "notes": return notes(sel);
    case "options": return options(sel);
    case "data": return dataCheck(sel, false);
  }
});

// ---- game data (SFxT): which version, what is missing, patch, rollback ----

const CLASS = { gameplay: "Gameplay", content: "Content", media: "Movie" };
const VERSION = { steam: "Steam", cp12: "Community Patch 1.2", fix11: "Community Fix v1.1", fix12: "Community Fix v1.2" };
let dataView = null;

function dataProgress(p) {
  const el = $("#data-text");
  if (!el || p.id !== sel) return;
  const what = { check: "Checking files", write: "Writing files" }[p.step] || "Working";
  el.textContent = `${what} · ${p.done} of ${p.total}`;
  const bar = $("#data-bar");
  if (bar && p.total) bar.style.width = Math.floor((p.done / p.total) * 100) + "%";
}

function dataBusy(g, title, text) {
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>${esc(title)}</h1><div class="rule"></div>
    <div class="muted" id="data-text">${esc(text)}</div>
    <div class="bar" role="progressbar" aria-label="Progress"><div id="data-bar"></div></div>`);
}

async function dataCheck(id, full) {
  const g = ov.games.find((g) => g.id === id);
  dataBusy(g, "Checking the game's files", full ? "Hashing every file…" : "Hashing gameplay files, sizes for the rest…");
  try {
    dataView = await invoke("edition_check", { id, full });
    renderData(g);
  } catch (e) {
    openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Check did not finish</h1><div class="rule"></div>
      <div class="note err">${esc(errText(e))}</div><div class="buttons"><button class="btn" data-close>Close</button></div>`);
  }
}

function renderData(g) {
  const v = dataView, r = v.report, j = v.journal;
  const best = r.versions[0];
  const exe = r.exe ? `${r.exe.name}${r.exe.supported ? "" : " (not supported by the mod)"}` : r.exeUnknown ? "Not a known SFTK.exe (sha256 " + r.exeUnknown.slice(0, 12) + "…)" : "SFTK.exe not found";
  const rows = [
    row("Game exe", exe),
    row("Data looks like", best ? `${VERSION[best.id] || best.title} (${best.matching} of ${best.total} files)` : "Unknown"),
    row("Target", `${v.label}: ${r.linedUp} of ${r.total} files right`),
    row("Gameplay files", r.gameplayOk ? "All right (rooms will match)" : "Some differ (rooms refuse a mismatch)"),
    row("XLiveLessNess", r.xlln.folder ? (r.xlln.dlc ? "Folder and DLC packs present" : "Folder present, no DLC packs") : r.xlln.dlcMovedTo ? "Folder gone; its DLC packs are in " + r.xlln.dlcMovedTo : "Not in this copy"),
  ];
  if (j && j.phase !== "rolledBack") rows.push(row("Last patch", `${j.written.length} files from ${j.pack}` + (j.phase === "applying" ? " (not finished)" : "")));
  const problems = r.problems.filter((p) => p.class !== "media");
  const byKind = {};
  for (const p of r.problems) {
    const k = (p.status === "missing" ? "Missing" : "Wrong") + " · " + CLASS[p.class];
    (byKind[k] = byKind[k] || []).push(p);
  }
  const list = Object.entries(byKind).map(([k, ps]) => `<details><summary>${esc(k)} (${ps.length})</summary><ul class="files">${ps.slice(0, 200).map((p) =>
    `<li title="${esc(p.path)}">${esc(p.path)}${p.foundAs ? ` <span class="muted">· ${esc(VERSION[p.foundAs] || p.foundAs)}'s file</span>` : ""}${p.status === "wrong" && !p.foundAs ? ` <span class="muted">· ${p.foundSize} bytes, want ${p.size}</span>` : ""}</li>`).join("")}${ps.length > 200 ? `<li class="muted">… ${ps.length - 200} more</li>` : ""}</ul></details>`).join("");
  const canRollback = j && j.phase !== "rolledBack" && j.rollback;
  const status = problems.length
    ? `<div class="note warn">${problems.length} file(s) to fix, ${(r.neededBytes / 1048576).toFixed(0)} MB. Patch takes them from a folder or zip you have (the Community Fix download of the target version, its unpacked folder, or a pack); only files whose checksum is the patch manifest's are used, and nothing is written until all of them check out.${r.rollbackAllowed ? " On Steam every file it replaces is kept first, so Rollback puts your Steam files back exactly." : " This is not the Steam version, so there is no rollback: only missing or damaged files are written."}</div>`
    : `<div class="note ok">This copy has every ${esc(v.label)} file${r.full ? " (every file hashed)" : " (gameplay hashed, the rest by size)"}.</div>`;
  const xlln = r.xlln.dlcMovedTo ? `<div class="note warn">An older SFxT Ember drop-in moved XLiveLessNess's DLC packs into its own folder and removed XLiveLessNess\\. Move them back so XLiveLessNess and Ember both find them.</div>` : "";
  openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Game data</h1><div class="rule"></div>
    ${status}${xlln}<div class="rows">${rows.join("")}</div>${list}
    <div class="buttons">
      <button class="btn" data-close>Close</button>
      ${r.full ? "" : `<button class="btn" data-datafull="1">Check every file</button>`}
      ${r.xlln.dlcMovedTo ? `<button class="btn" data-xlln="1">Move DLC back</button>` : ""}
      ${canRollback ? `<button class="btn" data-rollback="1">Rollback</button>` : ""}
      ${problems.length ? `<button class="btn" data-patch="zip">Patch from a zip…</button><button class="btn primary" data-primary data-patch="folder">Patch from a folder…</button>` : ""}
    </div>`);
}

async function dataPatch(id, kind) {
  const g = ov.games.find((g) => g.id === id);
  const pack = await T.dialog.open(kind === "zip"
    ? { title: "Pick the pack (.zip)", filters: [{ name: "Zip", extensions: ["zip"] }] }
    : { directory: true, title: "Pick a Complete Edition folder of the target version or an unpacked pack" });
  if (!pack) return;
  dataBusy(g, "Patching the game's data", "Checking the pack…");
  try {
    const a = await invoke("edition_patch", { id, pack });
    toast(`Patched: ${a.written} files (${a.fromOwnFiles} from your own files)${a.backedUp ? `, ${a.backedUp} Steam files kept for rollback` : ""}.`);
    return dataCheck(id, false);
  } catch (e) {
    openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Patch did not run</h1><div class="rule"></div>
      <div class="note err">${esc(errText(e))}</div><p class="muted">When the pack is short or a file in it is wrong, nothing in the game's folder is changed.</p>
      <div class="buttons"><button class="btn" data-close>Close</button><button class="btn primary" data-primary data-do="data">Check again</button></div>`);
  }
}

async function dataRollback(id, sure) {
  const g = ov.games.find((g) => g.id === id);
  if (!sure) return openDialog(`<span class="eyebrow">${esc(g.name)}</span><h1>Roll back to Steam's files?</h1><div class="rule"></div>
    <p class="muted">Removes the files the patch added and puts every file it replaced back, checking each one. Files you changed since the patch are left as they are.</p>
    <div class="buttons"><button class="btn" data-close>Cancel</button><button class="btn primary" data-primary data-rollback-yes="1">Roll back</button></div>`);
  dataBusy(g, "Rolling back", "Restoring Steam's files…");
  try {
    const r = await invoke("edition_rollback", { id });
    toast(`Rolled back: ${r.restored} restored, ${r.removed} removed${r.left.length ? `, ${r.left.length} changed since and left` : ""}.`);
    return dataCheck(id, false);
  } catch (e) { closeDialog(); toast(errText(e)); }
}

async function xllnRestore(id) {
  try { const to = await invoke("xlln_restore", { id }); toast("DLC packs moved back to " + to + "."); return dataCheck(id, false); }
  catch (e) { toast(errText(e)); }
}

// Spatial focus for D-pad, stick and arrow keys: the nearest focusable
// control in that direction, inside the open dialog when there is one.
function focusables() {
  const root = $("#scrim").classList.contains("on") ? $("#dialog") : document;
  return [...root.querySelectorAll("button:not(:disabled)")].filter((b) => b.offsetParent !== null);
}
function move(dir) {
  const items = focusables();
  const cur = document.activeElement && items.includes(document.activeElement) ? document.activeElement : null;
  if (!cur) { items[0] && items[0].focus(); return; }
  const a = cur.getBoundingClientRect();
  const ax = a.left + a.width / 2, ay = a.top + a.height / 2;
  let best = null, bestScore = Infinity;
  const sideways = dir === "left" || dir === "right";
  const inNav = !!cur.closest("nav");
  const col = cur.closest("aside, #detail");
  for (const b of items) {
    if (b === cur) continue;
    // Left/right stays out of the tab bar: from a game card it otherwise beats the buttons beside it.
    // The tabs are reached with LB/RB or up.
    if (sideways && !inNav && b.closest("nav")) continue;
    // Up/down stays in its column (game list or details); left/right crosses between them.
    if (!sideways && col && b.closest("aside, #detail") && b.closest("aside, #detail") !== col) continue;
    const r = b.getBoundingClientRect();
    const bx = r.left + r.width / 2, by = r.top + r.height / 2;
    const dx = bx - ax, dy = by - ay;
    const main = dir === "left" ? -dx : dir === "right" ? dx : dir === "up" ? -dy : dy;
    if (main <= 1) continue;
    const side = dir === "left" || dir === "right" ? Math.abs(dy) : Math.abs(dx);
    const score = main + side * 2;
    if (score < bestScore) { bestScore = score; best = b; }
  }
  // Back into the game list: the selected game, not whichever card is level with the button.
  if (best && dir === "left" && best.classList.contains("game") && !cur.classList.contains("game")) {
    best = document.querySelector(".game.on") || best;
  }
  if (best) { best.focus(); best.scrollIntoView({ block: "nearest" }); }
}
function back() {
  if (dialogBack) dialogBack();
}
function cycleTab(step) {
  const tabs = [...document.querySelectorAll("nav button")];
  const i = tabs.findIndex((b) => b.getAttribute("aria-selected") === "true");
  showTab(tabs[(i + step + tabs.length) % tabs.length].dataset.tab);
}

document.addEventListener("keydown", (e) => {
  // Typing in a text field keeps its keys; only Escape still goes back.
  if (e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement) {
    if (e.key === "Escape") { e.preventDefault(); back(); }
    return;
  }
  const map = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
  if (map[e.key]) { e.preventDefault(); move(map[e.key]); }
  else if (e.key === "Escape" || e.key === "Backspace") { e.preventDefault(); back(); }
  else if (e.key === "PageUp" || e.key === "q") cycleTab(-1);
  else if (e.key === "PageDown" || e.key === "e") cycleTab(1);
  else if (e.key === "y" && sel && !dialogBack) options(sel);
});

// Gamepad: A=0 B=1 Y=3 LB=4 RB=5 D-pad 12-15, left stick with repeat.
// The pad drives the launcher only while its window has focus: the browser keeps reporting the pad
// to a window behind the game. What is held when focus comes back waits for its release.
const pad = { held: {}, next: 0 };
function pollPads(t) {
  const active = document.hasFocus() && !document.hidden;
  for (const gp of navigator.getGamepads ? navigator.getGamepads() : []) {
    if (!gp) continue;
    const press = (i) => gp.buttons[i] && gp.buttons[i].pressed;
    if (!active) {
      for (let i = 0; i < gp.buttons.length; i++) pad.held[i] = press(i);
      pad.dir = "away";
      continue;
    }
    const edge = (i, fn) => { const p = press(i); if (p && !pad.held[i]) fn(); pad.held[i] = p; };
    edge(0, () => document.activeElement && document.activeElement.click());
    edge(1, back);
    edge(3, () => sel && !dialogBack && options(sel));
    edge(4, () => cycleTab(-1));
    edge(5, () => cycleTab(1));
    const x = gp.axes[0] || 0, y = gp.axes[1] || 0;
    const dir = press(12) || y < -0.6 ? "up" : press(13) || y > 0.6 ? "down" : press(14) || x < -0.6 ? "left" : press(15) || x > 0.6 ? "right" : null;
    if (pad.dir === "away" && dir) continue;  // still held from the game: wait for neutral
    if (dir && (dir !== pad.dir || t >= pad.next)) { move(dir); pad.next = t + (dir === pad.dir ? 120 : 380); }
    pad.dir = dir;
  }
  requestAnimationFrame(pollPads);
}
requestAnimationFrame(pollPads);

// ---- the launcher's own update ----

let launcherUpdate = null;  // { version, current, page, canInstall } or null
let updating = false;

function renderUpdateBar(msg) {
  const bar = $("#update-bar");
  const u = launcherUpdate;
  if (!u) { bar.hidden = true; return; }
  bar.hidden = false;
  const what = `<span class="grow">Ember Games Launcher <b>${esc(u.version)}</b> is out (you have ${esc(u.current)}).${msg ? " " + esc(msg) : ""}</span>`;
  const notes = `<button class="btn ghost small" data-launcher-update="notes">What changed</button>`;
  const act = updating ? ""
    : u.canInstall ? `<button class="btn primary small" data-launcher-update="install">Update and restart</button>`
    : `<button class="btn primary small" data-launcher-update="notes">Get it</button>`;
  bar.innerHTML = what + notes + act;
}

async function checkLauncherUpdate() {
  try { launcherUpdate = await invoke("launcher_update_check"); } catch (_) { launcherUpdate = null; }
  renderUpdateBar();
}

async function installLauncherUpdate() {
  if (updating) return;
  updating = true;
  renderUpdateBar("Downloading…");
  try {
    await invoke("launcher_update_install");  // the launcher restarts when it worked
  } catch (e) {
    updating = false;
    renderUpdateBar(errText(e));
  }
}

function onLauncherProgress(p) {
  if (!updating) return;
  const mb = (n) => (n / 1048576).toFixed(1);
  renderUpdateBar(p.total ? `Downloading ${mb(p.done)} of ${mb(p.total)} MB…` : `Downloading ${mb(p.done)} MB…`);
}

// ---- start ----

(async () => {
  T.event.listen("install-progress", (e) => onProgress(e.payload));
T.event.listen("edition-progress", (e) => dataProgress(e.payload));
  T.event.listen("catalog-updated", async () => { await refresh(); checkAll(); });
  T.event.listen("launcher-update-progress", (e) => onLauncherProgress(e.payload));
  checkLauncherUpdate();
  await refresh();
  checkAll();
  let seen = null;
  try { seen = localStorage.getItem("welcomed"); } catch (_) { /* private storage */ }
  if (!seen && !ov.games.some((g) => g.installed)) {
    firstRun();
    try { localStorage.setItem("welcomed", "1"); } catch (_) { /* fine */ }
  } else {
    focusSelected();
  }
})();
