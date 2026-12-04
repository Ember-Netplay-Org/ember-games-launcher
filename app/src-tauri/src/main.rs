// Ember Games Launcher: the window and the commands the page calls. All the
// work is in egl-core; this file only holds state and turns results into
// messages the page shows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use egl_core::catalog::Catalog;
use egl_core::install::{self, Installed, State};
use egl_core::{
    decklayout, edition, existing, launch, logs, package, pccheck, releases, shortcuts, status, steam, steamedit,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

const CATALOG_URL: &str = "https://raw.githubusercontent.com/FRaccie/ember-games-launcher/main/catalog/catalog.json";

struct App {
    data: PathBuf,
    catalog: Mutex<Catalog>,
    catalog_source: Mutex<String>,
    state: Mutex<State>,
    http: reqwest::Client,
    busy: Mutex<Vec<String>>,
}

impl App {
    fn state_path(&self) -> PathBuf {
        self.data.join("state.json")
    }
    fn save(&self, s: &State) -> Result<(), String> {
        s.save(&self.state_path()).map_err(|e| e.to_string())
    }
    fn game(&self, id: &str) -> Result<egl_core::catalog::Game, String> {
        self.catalog.lock().unwrap().game(id).cloned().ok_or_else(|| format!("unknown game {id}"))
    }
    fn remember(&self, id: &str, rec: Installed) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        s.mods.insert(id.to_string(), rec);
        let snapshot = s.clone();
        drop(s);
        self.save(&snapshot)
    }
    fn located(&self, id: &str) -> Result<(egl_core::catalog::Game, steam::GameInstall), String> {
        let game = self.game(id)?;
        let state = self.state.lock().unwrap().clone();
        let found = status::locate(&game, &state, &steam::steam_roots())
            .ok_or("the game was not found; pick its folder first")?;
        Ok((game, found))
    }
}

type Res<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Overview {
    platform: &'static str,
    steam: Option<PathBuf>,
    steam_running: bool,
    catalog_source: String,
    reports_configured: bool,
    /// Windows only: closing the window keeps the launcher in the tray.
    keep_in_tray: Option<bool>,
    /// Steam Deck only: the games whose back buttons have Ember's layout.
    deck_layout: Option<Vec<String>>,
    /// Steam's Game Mode: restarting Steam closes the launcher too.
    game_mode: bool,
    /// Steam changes that failed while the launcher was closed with Steam (read once).
    steam_edit_errors: Vec<String>,
    games: Vec<status::GameStatus>,
}

#[tauri::command]
fn overview(app: tauri::State<App>) -> Overview {
    let catalog = app.catalog.lock().unwrap().clone();
    let state = app.state.lock().unwrap().clone();
    Overview {
        platform: if cfg!(windows) { "windows" } else { "linux" },
        steam: steam::steam_roots().into_iter().next(),
        steam_running: steam::steam_running(),
        catalog_source: app.catalog_source.lock().unwrap().clone(),
        reports_configured: catalog.reports.url.is_some(),
        keep_in_tray: cfg!(windows).then(|| keep_in_tray(&state)),
        deck_layout: (!cfg!(windows) && decklayout::on_deck()).then(|| {
            let on = steam::steam_roots().first().map(|r| decklayout::status(r)).unwrap_or_default();
            deck_games(&catalog, &state).into_iter().filter(|(_, a)| on.contains(a)).map(|(id, _)| id).collect()
        }),
        game_mode: !cfg!(windows) && decklayout::game_mode(),
        steam_edit_errors: steamedit::finished(&app.data.join("steam-edit"))
            .into_iter()
            .filter_map(|o| o.error)
            .collect(),
        games: status::scan(&catalog, &state, &app.data),
    }
}

/// GitHub's release list for one channel of the game.
async fn channel_releases(
    app: &App,
    id: &str,
    channel: Option<String>,
) -> Res<(egl_core::catalog::Channel, Vec<releases::GhRelease>)> {
    let game = app.game(id)?;
    let channel = channel.unwrap_or_else(|| status::channel_for(&game, &app.state.lock().unwrap()));
    let ch = game.module.channel(&channel).ok_or("unknown channel")?.clone();
    let text = install::fetch_text(&app.http, &releases::api_url(&ch.repo)).await.map_err(|e| e.to_string())?;
    let list = serde_json::from_str(&text).map_err(|e| format!("GitHub answered oddly: {e}"))?;
    Ok((ch, list))
}

#[tauri::command]
async fn latest(app: tauri::State<'_, App>, id: String, channel: Option<String>) -> Res<releases::Release> {
    let (ch, list) = channel_releases(&app, &id, channel).await?;
    releases::pick(&ch, &list).ok_or_else(|| format!("no {} release with a package yet", ch.label))
}

/// The release of the installed channel before the installed one, if GitHub still lists it.
#[tauri::command]
async fn previous_release(app: tauri::State<'_, App>, id: String) -> Res<Option<releases::Release>> {
    let Some(rec) = app.state.lock().unwrap().mods.get(&id).cloned() else { return Ok(None) };
    let (ch, list) = channel_releases(&app, &id, Some(rec.channel)).await?;
    Ok(releases::before(&ch, &list, &rec.tag))
}

#[tauri::command]
fn set_channel(app: tauri::State<App>, id: String, channel: String) -> Res<()> {
    let game = app.game(&id)?;
    game.module.channel(&channel).ok_or("unknown channel")?;
    let mut s = app.state.lock().unwrap();
    s.channels.insert(id.clone(), channel.clone());
    if let Some(m) = s.mods.get_mut(&id) {
        m.channel = channel;
    }
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)
}

#[tauri::command]
fn set_folder(app: tauri::State<App>, id: String, folder: String) -> Res<steam::GameInstall> {
    let game = app.game(&id)?;
    let found = steam::from_folder(Path::new(&folder), &game.steam)
        .ok_or_else(|| format!("{} is not in that folder", game.steam[0].exe))?;
    let mut s = app.state.lock().unwrap();
    s.manual_folders.insert(id, found.dir.clone());
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)?;
    Ok(found)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: String,
    step: usize,
    done: u64,
    total: u64,
}

struct BusyGuard<'a>(&'a App, String);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.busy.lock().unwrap().retain(|b| b != &self.1);
    }
}

#[tauri::command]
async fn install_mod(
    window: tauri::Window,
    app: tauri::State<'_, App>,
    id: String,
    tag: Option<String>,
) -> Res<Installed> {
    {
        let mut busy = app.busy.lock().unwrap();
        if busy.contains(&id) {
            return Err("already installing".into());
        }
        busy.push(id.clone());
    }
    let _guard = BusyGuard(&app, id.clone());
    let (game, found) = app.located(&id)?;
    let step = |n: usize, done: u64, total: u64| {
        let _ = window.emit("install-progress", Progress { id: id.clone(), step: n, done, total });
    };
    if !cfg!(windows) && !steam::proton_prefix(&found).join("drive_c").is_dir() {
        return Err(launch::LaunchError::NoPrefix.to_string());
    }
    step(0, 0, 0);
    let channel = status::channel_for(&game, &app.state.lock().unwrap());
    // A tag is an older release of the same channel (going back); none is the newest.
    let release = match tag {
        None => latest(app.clone(), id.clone(), Some(channel.clone())).await?,
        Some(tag) => {
            let (ch, list) = channel_releases(&app, &id, Some(channel.clone())).await?;
            releases::candidates(&ch, &list)
                .into_iter()
                .find(|r| r.tag == tag)
                .ok_or_else(|| format!("{tag} is not a {} release on GitHub (any more)", ch.label))?
        }
    };
    let want = install::expected_sha256(&app.http, &release).await.map_err(|e| e.to_string())?;
    let zip = app.data.join("downloads").join(&release.asset);
    let have = zip.is_file() && install::sha256_file(&zip).map(|h| h == want).unwrap_or(false);
    if !have {
        step(1, 0, release.size);
        install::download(&app.http, &release, &want, &zip, |d, t| {
            step(1, d, t);
            true
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    step(2, 0, 0);
    let previous = app.state.lock().unwrap().mods.get(&id).cloned();
    let dir = previous.as_ref().map(|m| m.dir.clone()).unwrap_or_else(|| launch::mod_dir(&app.data, &game, &found));
    step(3, 0, 0);
    let (zip2, dir2, launcher) = (zip.clone(), dir.clone(), game.module.launcher.clone());
    tauri::async_runtime::spawn_blocking(move || install::install_zip(&zip2, &dir2, &launcher))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&zip);
    if !cfg!(windows) {
        launch::write_wrapper(&app.data, &game, &found, &dir).map_err(|e| e.to_string())?;
    }
    step(4, 0, 0);
    let rec = Installed {
        channel,
        tag: release.tag.clone(),
        launcher_crc: package::crc_of(&dir.join(&game.module.launcher)).ok(),
        dir,
        installed_at: install::now(),
        game_dir: found.dir.clone(),
        appid: found.appid,
        steam_shortcut: previous.as_ref().is_some_and(|m| m.steam_shortcut),
        adopted: previous.as_ref().is_some_and(|m| m.adopted),
    };
    app.remember(&id, rec.clone())?;
    Ok(rec)
}

/// GitHub's release list of every channel of the game, in catalog order.
async fn release_lists(
    app: &App,
    game: &egl_core::catalog::Game,
) -> Res<Vec<(egl_core::catalog::Channel, Vec<releases::GhRelease>)>> {
    let mut out = Vec::new();
    for ch in &game.module.channels {
        let text = install::fetch_text(&app.http, &releases::api_url(&ch.repo)).await.map_err(|e| e.to_string())?;
        let list = serde_json::from_str(&text).map_err(|e| format!("GitHub answered oddly: {e}"))?;
        out.push((ch.clone(), list));
    }
    Ok(out)
}

/// Takes over a copy the launcher found (installed by the mod's own setup,
/// from the zip or by a Deck installer): from now on it is updated and
/// checked in place. Only a folder the scan lists is accepted.
#[tauri::command]
async fn adopt_mod(app: tauri::State<'_, App>, id: String, dir: String) -> Res<Installed> {
    let (game, found) = app.located(&id)?;
    let roots = steam::steam_roots();
    let listed = existing::find(&game, Some(&found), roots.first().map(PathBuf::as_path), None);
    let copy = listed
        .into_iter()
        .find(|f| steam::same_folder(&f.dir, Path::new(&dir)))
        .ok_or("that folder is not a copy of the mod the launcher found")?;
    // The release it is, when GitHub answers; otherwise it is taken over as "unknown" and the next update fixes that.
    let lists = release_lists(&app, &game).await.unwrap_or_default();
    let known =
        existing::identify(&app.http, &game, &copy.dir, &lists, &app.data.join("packages")).await.ok().flatten();
    let channel = known
        .as_ref()
        .map(|(c, _)| c.clone())
        .unwrap_or_else(|| status::channel_for(&game, &app.state.lock().unwrap()));
    let tag = match (&known, &copy.version) {
        (Some((_, r)), _) => r.tag.clone(),
        (None, Some(v)) => format!("v{v}"),
        (None, None) => "unknown".into(),
    };
    if !cfg!(windows) {
        launch::write_wrapper(&app.data, &game, &found, &copy.dir).map_err(|e| e.to_string())?;
    }
    let rec = Installed {
        channel,
        tag,
        launcher_crc: package::crc_of(&copy.dir.join(&game.module.launcher)).ok(),
        dir: copy.dir,
        installed_at: install::now(),
        game_dir: found.dir.clone(),
        appid: found.appid,
        steam_shortcut: false,
        adopted: true,
    };
    app.remember(&id, rec.clone())?;
    Ok(rec)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckResult {
    /// The release the copy is, when one matches.
    tag: Option<String>,
    channel: Option<String>,
    check: Option<package::Check>,
}

/// Which release the managed copy is and whether its files are the
/// package's. A copy that matches no release is reported as such.
#[tauri::command]
async fn check_mod(app: tauri::State<'_, App>, id: String) -> Res<CheckResult> {
    let game = app.game(&id)?;
    let rec = app.state.lock().unwrap().mods.get(&id).cloned().ok_or("not installed")?;
    let lists = release_lists(&app, &game).await?;
    let cache = app.data.join("packages");
    let Some((channel, release)) =
        existing::identify(&app.http, &game, &rec.dir, &lists, &cache).await.map_err(|e| e.to_string())?
    else {
        return Ok(CheckResult { tag: None, channel: None, check: None });
    };
    let files = package::release_files(&app.http, &release, &cache).await.map_err(|e| e.to_string())?;
    let dir = rec.dir.clone();
    let check =
        tauri::async_runtime::spawn_blocking(move || package::check(&dir, &files)).await.map_err(|e| e.to_string())?;
    let mut now = rec.clone();
    now.tag = release.tag.clone();
    now.channel = channel.clone();
    if check.ok() {
        now.launcher_crc = package::crc_of(&rec.dir.join(&game.module.launcher)).ok();
    }
    app.remember(&id, now)?;
    Ok(CheckResult { tag: Some(release.tag), channel: Some(channel), check: Some(check) })
}

#[tauri::command]
fn uninstall_mod(app: tauri::State<App>, id: String) -> Res<()> {
    let rec = app.state.lock().unwrap().mods.get(&id).cloned().ok_or("not installed")?;
    let game = app.game(&id)?;
    // A copy the launcher took over belongs to its own setup: it is only forgotten.
    if !rec.adopted {
        // Only a folder the launcher made and that holds the mod's launcher.
        if !rec.dir.join(&game.module.launcher).is_file() || !rec.dir.ends_with(&game.module.folder) {
            return Err("that folder does not look like the mod's; leaving it".into());
        }
        std::fs::remove_dir_all(&rec.dir).map_err(|e| e.to_string())?;
    }
    let mut s = app.state.lock().unwrap();
    s.mods.remove(&id);
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)
}

// ------------------------------------------------------------ game data (SFxT)

/// The manifest and the folders an old drop-in may have moved DLC to.
fn edition_setup(
    app: &App,
    id: &str,
) -> Res<(egl_core::catalog::Game, steam::GameInstall, edition::Manifest, Vec<PathBuf>)> {
    let (game, found) = app.located(id)?;
    let ed = game.module.edition.clone().ok_or("this game has no data check")?;
    let rec = app.state.lock().unwrap().mods.get(id).cloned();
    let rec = rec.ok_or_else(|| format!("install {} first: its patch manifest lists the files", game.module.name))?;
    let manifest = edition::Manifest::load(&rec.dir.join(&ed.manifest))
        .map_err(|e| format!("{e} ({} may be older than the patch)", game.module.name))?;
    let mut mod_dirs = vec![rec.dir.clone()];
    mod_dirs.extend(ed.drop_in_folders.iter().map(|f| found.dir.join(f)));
    Ok((game, found, manifest, mod_dirs))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditionView {
    label: String,
    report: edition::Report,
    /// The last patch of this game folder, if any.
    journal: Option<edition::Journal>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EditionProgress {
    id: String,
    step: String,
    done: usize,
    total: usize,
}

/// Compares the game's files with every known version. `full` hashes them all.
#[tauri::command]
async fn edition_check(window: tauri::Window, app: tauri::State<'_, App>, id: String, full: bool) -> Res<EditionView> {
    let (game, found, manifest, mod_dirs) = edition_setup(&app, &id)?;
    let exe =
        steam::exe_in(&found.dir, &game.steam[0]).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let exe = exe.unwrap_or_else(|| game.steam[0].exe.clone());
    let dir = found.dir.clone();
    let id2 = id.clone();
    let label = manifest.target_label().unwrap_or_else(|| game.module.edition.clone().unwrap().label);
    let report = tauri::async_runtime::spawn_blocking(move || {
        edition::validate(&dir, &exe, &manifest, &mod_dirs, full, |done, total| {
            if done % 50 == 0 {
                let _ = window
                    .emit("edition-progress", EditionProgress { id: id2.clone(), step: "check".into(), done, total });
            }
            true
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let journal = edition::Journal::load(&edition::work_dir(&app.data, &found.dir));
    Ok(EditionView { label, report, journal })
}

/// Patches the game's data from a folder or zip the player picked. The
/// report is made again first, so the plan matches the files right now.
#[tauri::command]
async fn edition_patch(
    window: tauri::Window,
    app: tauri::State<'_, App>,
    id: String,
    pack: String,
) -> Res<edition::Applied> {
    let key = format!("{id}:edition");
    {
        let mut busy = app.busy.lock().unwrap();
        if busy.contains(&key) {
            return Err("already patching".into());
        }
        busy.push(key.clone());
    }
    let _guard = BusyGuard(&app, key);
    let (game, found, manifest, mod_dirs) = edition_setup(&app, &id)?;
    let exe =
        steam::exe_in(&found.dir, &game.steam[0]).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let exe = exe.unwrap_or_else(|| game.steam[0].exe.clone());
    let work = edition::work_dir(&app.data, &found.dir);
    let dir = found.dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let emit = |step: &str, done: usize, total: usize| {
            let _ = window.emit("edition-progress", EditionProgress { id: id.clone(), step: step.into(), done, total });
        };
        let report = edition::validate(&dir, &exe, &manifest, &mod_dirs, true, |d, t| {
            if d % 50 == 0 {
                emit("check", d, t);
            }
            true
        })?;
        edition::apply(&report, &manifest, Path::new(&pack), &work, |step, d, t| {
            if d % 20 == 0 {
                emit(step, d, t);
            }
            true
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Undoes the last patch of the Steam version, file for file.
#[tauri::command]
async fn edition_rollback(app: tauri::State<'_, App>, id: String) -> Res<edition::RolledBack> {
    let (_, found) = app.located(&id)?;
    let work = edition::work_dir(&app.data, &found.dir);
    tauri::async_runtime::spawn_blocking(move || edition::rollback(&work))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Moves XLiveLessNess's DLC packs back where they belong, after an old
/// drop-in install moved them into its own folder.
#[tauri::command]
fn xlln_restore(app: tauri::State<App>, id: String) -> Res<String> {
    let (_, found, _, mod_dirs) = edition_setup(&app, &id)?;
    let state = edition::xlln_state(&found.dir, &mod_dirs);
    let from = state.dlc_moved_to.ok_or("nothing to move back")?;
    edition::restore_xlln_dlc(&found.dir, &from).map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

#[tauri::command]
fn play(app: tauri::State<App>, id: String) -> Res<()> {
    let (game, found) = app.located(&id)?;
    let rec = app.state.lock().unwrap().mods.get(&id).cloned().ok_or("install the mod first")?;
    if !cfg!(windows) {
        let root = steam::steam_roots().into_iter().next().ok_or("Steam was not found")?;
        if !launch::launch_option_ready(&root, found.appid, &app.data.join("steam-wrapper.sh")) {
            return Err("steam-setup".into());
        }
    }
    launch::start(&game, &found, &rec.dir).map_err(|e| e.to_string())
}

/// Makes these Steam edits. With Steam closed: now. With Steam running (only when `restart`):
/// Windows closes Steam, edits and starts it again. Linux hands the edits to a helper outside
/// Steam's process tree, because closing Steam also closes a launcher that Steam started (always
/// in Game Mode); see `steamedit`.
fn steam_edit(data: &Path, restart: bool, edits: Vec<steamedit::Edit>) -> Res<()> {
    let root = steam::steam_roots().into_iter().next().ok_or("Steam was not found")?;
    if !steam::steam_running() {
        return steamedit::apply(&root, &edits);
    }
    if !restart {
        return Err("steam-running".into());
    }
    if cfg!(windows) {
        if !steam::shutdown_steam(&root, std::time::Duration::from_secs(30)) {
            return Err("Steam did not close; close it and try again".into());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        let out = steamedit::apply(&root, &edits);
        steam::start_steam(&root);
        return out;
    }
    hand_off(data, root, edits)
}

/// Linux: starts the helper (`--steam-edit`) with `systemd-run --user`, so it is not one of
/// Steam's processes, waits until it is ready, then asks Steam to close. A launcher that Steam
/// started closes with it here; otherwise it waits for the helper's outcome.
fn hand_off(data: &Path, root: PathBuf, edits: Vec<steamedit::Edit>) -> Res<()> {
    use std::time::{Duration, Instant};
    let dir = data.join("steam-edit");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let job = dir.join(format!("{stamp}.json"));
    let body = serde_json::to_vec(&steamedit::Job { steam_root: root, edits }).map_err(|e| e.to_string())?;
    install::write_atomic(&job, &body).map_err(|e| e.to_string())?;
    // The AppImage file, not the binary inside its mount: that mount goes when the launcher does.
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| std::env::current_exe().ok())
        .ok_or("the launcher's own file was not found")?;
    let mut run = std::process::Command::new("systemd-run");
    run.args(["--user", "--collect", "--quiet"]);
    for var in ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "PATH", "HOME"] {
        if let Ok(v) = std::env::var(var) {
            run.arg(format!("--setenv={var}={v}"));
        }
    }
    let started = run.arg("--").arg(&exe).arg("--steam-edit").arg(&job).status();
    let gone = |why: &str| {
        let _ = std::fs::remove_file(&job);
        Err(format!("{why} Close Steam and try again."))
    };
    if !started.is_ok_and(|s| s.success()) {
        return gone("Could not start the helper that changes Steam while it restarts.");
    }
    let end = Instant::now() + Duration::from_secs(20);
    while !steamedit::waiting_file(&job).exists() {
        if Instant::now() > end {
            return gone("The helper that changes Steam while it restarts did not start.");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::process::Command::new("steam").arg("-shutdown").spawn();
    let outcome = steamedit::outcome_file(&job);
    let end = Instant::now() + Duration::from_secs(120);
    while !outcome.exists() {
        if Instant::now() > end {
            return Err("Steam did not close in time; nothing was changed.".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let o: steamedit::Outcome =
        std::fs::read(&outcome).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let _ = std::fs::remove_file(&outcome);
    o.error.map_or(Ok(()), Err)
}

/// The Ember games found on this PC, with their Steam appid.
fn deck_games(catalog: &Catalog, state: &State) -> Vec<(String, u32)> {
    let roots = steam::steam_roots();
    catalog.games.iter().filter_map(|g| status::locate(g, state, &roots).map(|f| (g.id.clone(), f.appid))).collect()
}

/// Steam Deck: Ember's back-button layout for every Ember game found (`on`), or removed. Steam
/// reads it only when it starts, so a running Steam is restarted after; in Game Mode the session
/// starts it again, and the launcher closes with it.
#[tauri::command]
async fn deck_layout(app: tauri::State<'_, App>, on: bool) -> Res<usize> {
    let ids: Vec<u32> = {
        let catalog = app.catalog.lock().unwrap().clone();
        let state = app.state.lock().unwrap().clone();
        deck_games(&catalog, &state).into_iter().map(|(_, a)| a).collect()
    };
    let root = steam::steam_roots().into_iter().next().ok_or("Steam was not found")?;
    tauri::async_runtime::spawn_blocking(move || {
        let n = if on { decklayout::set(&root, &ids)? } else { decklayout::remove(&root).map(|_| 1)? };
        if n > 0 && steam::steam_running() {
            if decklayout::game_mode() {
                let _ = std::process::Command::new("steam").arg("-shutdown").spawn();
            } else if steam::shutdown_steam(&root, std::time::Duration::from_secs(30)) {
                steam::start_steam(&root);
            }
        }
        Ok(n)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Linux: puts the wrapper in front of the game's launch option.
#[tauri::command]
async fn steam_setup(app: tauri::State<'_, App>, id: String, restart: bool) -> Res<()> {
    let (_, found) = app.located(&id)?;
    let wrapper = app.data.join("steam-wrapper.sh");
    let data = app.data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        steam_edit(&data, restart, vec![steamedit::Edit::LaunchOption { appid: found.appid, wrapper, on: true }])
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The launcher's own artwork for a game (app/ui/brand/<id>, embedded with the page), written to
/// <data>/brand/<id> so Steam can copy it. Slots the launcher has no picture for stay empty.
fn launcher_pictures(handle: &tauri::AppHandle, data: &Path, id: &str) -> shortcuts::Pictures {
    let dir = data.join("brand").join(id);
    let slot = |name: &str| -> Option<PathBuf> {
        let asset = handle.asset_resolver().get(format!("brand/{id}/{id}-ember-{name}.png"))?;
        let path = dir.join(format!("{id}-ember-{name}.png"));
        let same = std::fs::read(&path).map(|b| b == asset.bytes).unwrap_or(false);
        if !same {
            install::write_atomic(&path, &asset.bytes).ok()?;
        }
        Some(path)
    };
    shortcuts::Pictures {
        icon: slot("icon"),
        wide: slot("wide"),
        portrait: slot("portrait"),
        hero: slot("hero"),
        logo: slot("logo"),
    }
}

/// The launcher's artwork for the game, each missing slot from the mod's own package.
fn pictures_for(
    handle: &tauri::AppHandle,
    app: &App,
    game: &egl_core::catalog::Game,
    dir: &Path,
) -> shortcuts::Pictures {
    launcher_pictures(handle, &app.data, &game.id).or(shortcuts::Pictures::from_package(game, dir))
}

#[tauri::command]
fn steam_entry_preview(handle: tauri::AppHandle, app: tauri::State<App>, id: String) -> Res<shortcuts::Entry> {
    let (game, found) = app.located(&id)?;
    let rec = app.state.lock().unwrap().mods.get(&id).cloned().ok_or("install the mod first")?;
    let pictures = pictures_for(&handle, &app, &game, &rec.dir);
    shortcuts::entry_for(&app.data, &game, &found, &rec.dir, &pictures).map_err(|e| e.to_string())
}

#[tauri::command]
async fn add_to_steam(handle: tauri::AppHandle, app: tauri::State<'_, App>, id: String, restart: bool) -> Res<u32> {
    let (game, found) = app.located(&id)?;
    let rec = app.state.lock().unwrap().mods.get(&id).cloned().ok_or("install the mod first")?;
    let pictures = pictures_for(&handle, &app, &game, &rec.dir);
    let entry = shortcuts::entry_for(&app.data, &game, &found, &rec.dir, &pictures).map_err(|e| e.to_string())?;
    let appid = shortcuts::shortcut_appid(&entry.exe, &entry.name);
    let mut edits = Vec::new();
    if !cfg!(windows) {
        edits.push(steamedit::Edit::LaunchOption {
            appid: found.appid,
            wrapper: app.data.join("steam-wrapper.sh"),
            on: true,
        });
    }
    edits.push(steamedit::Edit::AddShortcut { entry, pictures });
    let data = app.data.clone();
    tauri::async_runtime::spawn_blocking(move || steam_edit(&data, restart, edits))
        .await
        .map_err(|e| e.to_string())??;
    let mut s = app.state.lock().unwrap();
    if let Some(m) = s.mods.get_mut(&id) {
        m.steam_shortcut = true;
    }
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)?;
    Ok(appid)
}

#[tauri::command]
async fn remove_from_steam(app: tauri::State<'_, App>, id: String, restart: bool) -> Res<()> {
    let game = app.game(&id)?;
    let name = game.module.name.clone();
    let data = app.data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        steam_edit(&data, restart, vec![steamedit::Edit::RemoveShortcut { name }])
    })
    .await
    .map_err(|e| e.to_string())??;
    let mut s = app.state.lock().unwrap();
    if let Some(m) = s.mods.get_mut(&id) {
        m.steam_shortcut = false;
    }
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LogsView {
    outbox: Vec<logs::Bundle>,
    sent: Vec<logs::Bundle>,
    /// Log files found now, per game id.
    found: Vec<(String, usize)>,
    folder: PathBuf,
}

type GameSet = (egl_core::catalog::Game, logs::BundleGame, Vec<PathBuf>, Option<steam::GameInstall>, Option<PathBuf>);

fn game_logs(app: &App, ids: &[String]) -> Vec<GameSet> {
    let catalog = app.catalog.lock().unwrap().clone();
    let state = app.state.lock().unwrap().clone();
    let roots = steam::steam_roots();
    catalog
        .games
        .iter()
        .filter(|g| ids.is_empty() || ids.contains(&g.id))
        .map(|g| {
            let found = status::locate(g, &state, &roots);
            let rec = state.mods.get(&g.id);
            let dir = rec.map(|m| m.dir.clone()).or_else(|| found.as_ref().map(|f| launch::mod_dir(&app.data, g, f)));
            let files = logs::find_logs(g, dir.as_deref(), found.as_ref());
            let info = logs::BundleGame {
                id: g.id.clone(),
                mod_tag: rec.map(|m| m.tag.clone()),
                channel: rec.map(|m| m.channel.clone()),
                appid: found.as_ref().map(|f| f.appid),
            };
            (g.clone(), info, files, found, dir)
        })
        .collect()
}

#[tauri::command]
fn logs_view(app: tauri::State<App>) -> LogsView {
    LogsView {
        outbox: logs::outbox(&app.data),
        sent: logs::sent(&app.data),
        found: game_logs(&app, &[]).into_iter().map(|(g, _, f, _, _)| (g.id, f.len())).collect(),
        folder: logs::logs_dir(&app.data),
    }
}

/// Zips what is new for the games (all when `ids` is empty), each with a
/// fresh PC check. The PC's own facts are read once for the bundle.
#[tauri::command]
async fn make_log_bundle(app: tauri::State<'_, App>, ids: Vec<String>) -> Res<Option<logs::Bundle>> {
    let sets = game_logs(&app, &ids);
    let data = app.data.clone();
    let targets = net_targets(&app).for_game(match ids.as_slice() {
        [one] => Some(one.as_str()),
        _ => None,
    });
    tauri::async_runtime::spawn_blocking(move || {
        let net = std::thread::spawn(move || pccheck::net::measure(&targets));
        let mut base = pccheck::pc();
        base.connection = net.join().ok();
        let refs: Vec<logs::GameLogs> = sets
            .iter()
            .map(|(g, info, files, found, dir)| logs::GameLogs {
                game: g,
                info: info.clone(),
                files: files.clone(),
                pc_check: Some(pccheck::report_with(&base, Some((g, found.as_ref(), dir.as_deref())))),
            })
            .collect();
        logs::make_bundle(&data, &refs).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PcCheckView {
    findings: Vec<pccheck::Finding>,
    text: String,
    /// Changes the launcher made for this game (or the PC) that can be undone.
    undo: Vec<pccheck::fix::Applied>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Crash {
    id: String,
    name: String,
    /// When the crash dump was written (Unix seconds).
    at: u64,
}

/// Games whose newest crash dump is newer than the last one the player was asked about, and that are
/// not running now. The first look at a game only remembers its newest dump: old crashes are not asked.
fn new_crashes(app: &App) -> Vec<Crash> {
    let installed: Vec<String> = app.state.lock().unwrap().mods.keys().cloned().collect();
    if installed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut first_look = Vec::new();
    for (g, _, files, _, _) in game_logs(app, &installed) {
        let newest = logs::newest_dump(&files).map(|(_, at)| at);
        let seen = app.state.lock().unwrap().crash_seen.get(&g.id).copied();
        match (seen, newest) {
            // No dump yet counts as seen at 0, so the first crash is asked too.
            (None, _) => first_look.push((g.id.clone(), newest.unwrap_or(0))),
            (Some(seen), Some(at)) if at > seen && running_for(app, Some(&g.id)).is_empty() => {
                out.push(Crash { id: g.id.clone(), name: g.name.clone(), at });
            }
            _ => {}
        }
    }
    if !first_look.is_empty() {
        let mut s = app.state.lock().unwrap();
        s.crash_seen.extend(first_look);
        let snapshot = s.clone();
        drop(s);
        let _ = app.save(&snapshot);
    }
    out
}

#[tauri::command]
async fn crash_check(app: tauri::State<'_, App>) -> Res<Vec<Crash>> {
    Ok(new_crashes(&app))
}

/// The player answered about this crash (sent or not now): do not ask again for it.
#[tauri::command]
fn crash_ack(app: tauri::State<App>, id: String, at: u64) -> Res<()> {
    let mut s = app.state.lock().unwrap();
    let seen = s.crash_seen.entry(id).or_default();
    *seen = (*seen).max(at);
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)
}

/// The servers to measure: the catalog's, or the built-in list when the catalog fetched is older.
fn net_targets(app: &App) -> pccheck::net::Targets {
    let t = app.catalog.lock().unwrap().network.clone();
    if t.is_empty() {
        Catalog::bundled().network
    } else {
        t
    }
}

fn ember_file(app: &App, id: &str) -> Res<PathBuf> {
    if !egl_core::embercfg::supported(id) {
        return Err("the launcher cannot change this mod's settings yet".into());
    }
    let (_, found) = app.located(id)?;
    egl_core::embercfg::file_for(Some(&found)).ok_or_else(|| "Ember's settings folder was not found".into())
}

#[tauri::command]
async fn ember_settings(app: tauri::State<'_, App>, id: String) -> Res<Vec<egl_core::embercfg::Row>> {
    let file = ember_file(&app, &id)?;
    tauri::async_runtime::spawn_blocking(move || egl_core::embercfg::read(&file)).await.map_err(|e| e.to_string())?
}

/// One Ember setting, only with the game closed: Ember writes all of them back when it saves.
#[tauri::command]
async fn ember_setting_set(
    app: tauri::State<'_, App>,
    id: String,
    key: String,
    value: serde_json::Value,
) -> Res<Vec<egl_core::embercfg::Row>> {
    let running = running_for(&app, Some(&id));
    if !running.is_empty() {
        return Err(format!("Close {} first: Ember writes its settings back while it runs.", running.join(", ")));
    }
    let file = ember_file(&app, &id)?;
    tauri::async_runtime::spawn_blocking(move || {
        egl_core::embercfg::write(&file, &key, &value)?;
        egl_core::embercfg::read(&file)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The PC check for one game (or the PC alone), to show before anything is sent.
#[tauri::command]
async fn pc_check(app: tauri::State<'_, App>, id: Option<String>) -> Res<PcCheckView> {
    let sets = match &id {
        Some(id) => game_logs(&app, std::slice::from_ref(id)),
        None => Vec::new(),
    };
    let data = app.data.clone();
    let targets = net_targets(&app).for_game(id.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        let started = std::time::Instant::now();
        let net = std::thread::spawn(move || pccheck::net::measure(&targets));
        let game = sets.first().map(|(g, _, _, found, dir)| (g, found.as_ref(), dir.as_deref()));
        let mut facts = pccheck::with_game(&pccheck::pc(), game);
        facts.connection = net.join().ok();
        let findings = pccheck::findings(&facts);
        let text = pccheck::render(&facts, &findings, started.elapsed());
        let undo = pccheck::fix::applied(&data).into_iter().filter(|a| a.game.is_none() || a.game == id).collect();
        PcCheckView { findings, text, undo }
    })
    .await
    .map_err(|e| e.to_string())
}

/// The running games a fix for `id` must wait for: that game only (mod launchers share file names).
fn running_for(app: &App, id: Option<&str>) -> Vec<String> {
    let name = id.and_then(|id| app.game(id).ok()).map(|g| g.name.clone());
    games_running(app).into_iter().filter(|n| name.as_ref().is_none_or(|x| x == n)).collect()
}

/// A PC check fix button. Settings files only with the game closed: it rewrites them when it closes.
#[tauri::command]
async fn pc_fix(app: tauri::State<'_, App>, id: Option<String>, fix: String) -> Res<String> {
    if pccheck::fix::needs_game_closed(&fix) {
        let running = running_for(&app, id.as_deref());
        if !running.is_empty() {
            return Err(format!(
                "Close {} first: the game writes its settings when it closes, over this change.",
                running.join(", ")
            ));
        }
    }
    let sets = match &id {
        Some(id) => game_logs(&app, std::slice::from_ref(id)),
        None => Vec::new(),
    };
    let data = app.data.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let game = sets.first().map(|(g, _, _, found, dir)| (g, found.as_ref(), dir.as_deref()));
        pccheck::fix::apply(&fix, game, &data)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Puts back what a fix button changed.
#[tauri::command]
fn pc_undo(app: tauri::State<App>, id: Option<String>, fix: String) -> Res<String> {
    let running = running_for(&app, id.as_deref());
    if pccheck::fix::needs_game_closed(&fix) && !running.is_empty() {
        return Err(format!("Close {} first.", running.join(", ")));
    }
    pccheck::fix::undo(&fix, id.as_deref(), &app.data)
}

#[tauri::command]
async fn send_log_bundle(app: tauri::State<'_, App>, file: String, note: String) -> Res<String> {
    let path = logs::logs_dir(&app.data).join("outbox").join(&file);
    if file.contains(['/', '\\']) || !path.is_file() {
        return Err("no such bundle".into());
    }
    let url = app.catalog.lock().unwrap().reports.url.clone();
    logs::upload(&app.http, url.as_deref(), &app.data, &path, &note).await.map_err(|e| e.to_string())
}

/// Opens one of the launcher's known folders in the file manager. The page
/// names it by kind, never by path.
#[tauri::command]
fn open_folder(app: tauri::State<App>, kind: String, id: Option<String>) -> Res<()> {
    let path = match (kind.as_str(), id) {
        ("data", _) => app.data.clone(),
        ("logs", _) => logs::logs_dir(&app.data),
        ("mod", Some(id)) => app.state.lock().unwrap().mods.get(&id).map(|m| m.dir.clone()).ok_or("not installed")?,
        ("game", Some(id)) => app.located(&id)?.1.dir,
        _ => return Err("unknown folder".into()),
    };
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_release_page(app: tauri::State<App>, url: String) -> Res<()> {
    // Only a GitHub release page of the launcher or of a repo the catalog names.
    let ok = url.starts_with(&format!("{RELEASES}/"))
        || app
            .catalog
            .lock()
            .unwrap()
            .games
            .iter()
            .flat_map(|g| g.module.channels.iter())
            .any(|c| url.starts_with(&format!("https://github.com/{}/releases/", c.repo)));
    if !ok {
        return Err("not a release page".into());
    }
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(|e| e.to_string())
}

/// The newest catalog: the launcher repo's when it answers and parses, else
/// the last one fetched, else the copy built in. EMBER_GAMES_CATALOG names a
/// catalog file to use instead, to try a catalog change before publishing it.
async fn load_catalog(http: &reqwest::Client, data: &Path) -> (Catalog, String) {
    if let Some(file) = std::env::var_os("EMBER_GAMES_CATALOG") {
        match std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|t| Catalog::parse(&t).map_err(|e| e.to_string()))
        {
            Ok(c) => return (c, "file".into()),
            Err(e) => eprintln!("EMBER_GAMES_CATALOG {}: {e}; using the usual catalog", Path::new(&file).display()),
        }
    }
    let cache = data.join("catalog.json");
    if let Ok(text) = install::fetch_text(http, CATALOG_URL).await {
        if let Ok(c) = Catalog::parse(&text) {
            let _ = install::write_atomic(&cache, text.as_bytes());
            return (c, "online".into());
        }
    }
    if let Some(c) = std::fs::read_to_string(&cache).ok().and_then(|t| Catalog::parse(&t).ok()) {
        return (c, "saved".into());
    }
    (Catalog::bundled(), "built in".into())
}

// ------------------------------------------------------------ the launcher's own update

/// The release page of a launcher version.
const RELEASES: &str = "https://github.com/FRaccie/ember-games-launcher/releases";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LauncherUpdate {
    version: String,
    current: String,
    /// The release page, for "What changed" and for installs that cannot
    /// update themselves.
    page: String,
    /// False for a Linux install from the .deb (or run outside an AppImage):
    /// it is replaced by the package manager, so the page only links to it.
    can_install: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    done: u64,
    total: Option<u64>,
}

/// Windows installs update themselves; on Linux only the AppImage does.
fn self_updatable() -> bool {
    cfg!(windows) || std::env::var_os("APPIMAGE").is_some()
}

/// The update check, from the published release's latest.json, or from
/// EMBER_GAMES_UPDATE_URL (a test endpoint). The signature is checked against
/// the key built in either way.
async fn find_update(app: &tauri::AppHandle) -> Result<Option<tauri_plugin_updater::Update>, String> {
    let mut b = app.updater_builder();
    if let Some(url) = std::env::var_os("EMBER_GAMES_UPDATE_URL") {
        let url = url.to_string_lossy().parse().map_err(|e| format!("EMBER_GAMES_UPDATE_URL: {e}"))?;
        b = b.endpoints(vec![url]).map_err(|e| e.to_string())?;
    }
    b.build().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())
}

/// A newer launcher, or None.
#[tauri::command]
async fn launcher_update_check(app: tauri::AppHandle) -> Res<Option<LauncherUpdate>> {
    Ok(find_update(&app).await?.map(|u| LauncherUpdate {
        page: format!("{RELEASES}/tag/v{}", u.version),
        version: u.version,
        current: u.current_version,
        can_install: self_updatable(),
    }))
}

/// The games (and mod launchers) of the catalog that are running now.
fn games_running(app: &App) -> Vec<String> {
    let catalog = app.catalog.lock().unwrap().clone();
    let mut names = Vec::new();
    let mut label = std::collections::HashMap::new();
    for g in &catalog.games {
        let file = |p: &str| p.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
        for exe in g.steam.iter().map(|a| file(&a.exe)).chain([file(&g.module.launcher)]) {
            if !exe.is_empty() {
                label.insert(exe.clone(), g.name.clone());
                names.push(exe);
            }
        }
    }
    let mut out: Vec<String> = steam::running(&names).iter().filter_map(|n| label.get(n).cloned()).collect();
    out.dedup();
    out
}

/// Downloads the newer launcher, checks its signature, installs it and
/// restarts. Refused while a game or a mod install is running.
#[tauri::command]
async fn launcher_update_install(window: tauri::Window, app: tauri::AppHandle) -> Res<()> {
    if !self_updatable() {
        return Err(
            "This install is updated by your package manager; get the new version from the release page.".into()
        );
    }
    {
        let st = app.state::<App>();
        let running = games_running(&st);
        if !running.is_empty() {
            return Err(format!("Close {} first: the launcher restarts to update.", running.join(" and ")));
        }
        if !st.busy.lock().unwrap().is_empty() {
            return Err("Wait for the mod install to finish first.".into());
        }
    }
    let update = find_update(&app).await?.ok_or("No newer launcher any more.")?;
    let mut done = 0u64;
    update
        .download_and_install(
            |chunk, total| {
                done += chunk as u64;
                let _ = window.emit("launcher-update-progress", UpdateProgress { done, total });
            },
            || {},
        )
        .await
        .map_err(|e| format!("Not updated, nothing was installed: {e}."))?;
    // Windows: the installer has closed the launcher by now. Linux: the
    // AppImage was replaced; start the new one.
    app.restart();
}

fn keep_in_tray(state: &State) -> bool {
    cfg!(windows) && state.keep_in_tray.unwrap_or(true)
}

#[tauri::command]
fn set_keep_in_tray(app: tauri::State<App>, on: bool) -> Res<()> {
    let mut s = app.state.lock().unwrap();
    s.keep_in_tray = Some(on);
    let snapshot = s.clone();
    drop(s);
    app.save(&snapshot)
}

/// Shows the window, making it again when it was closed to the tray.
#[cfg(windows)]
fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Some(cfg) = app.config().app.windows.first().cloned() {
        match tauri::WebviewWindowBuilder::from_config(app, &cfg).and_then(|b| b.build()) {
            Ok(w) => {
                let _ = w.set_focus();
            }
            Err(e) => eprintln!("window: {e}"),
        }
    }
}

/// The tray icon: Open and Quit. Closing the window destroys it and its WebView2 (the memory); the
/// launcher keeps running here.
#[cfg(windows)]
fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let open = MenuItem::with_id(app, "open", "Open Ember Games Launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &PredefinedMenuItem::separator(app)?, &quit])?;
    let mut t = TrayIconBuilder::with_id("main")
        .tooltip("Ember Games Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(t.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        t = t.icon(icon.clone());
    }
    t.build(app)?;
    Ok(())
}

fn main() {
    // The helper that changes Steam's files while Steam restarts (Linux; see steamedit).
    #[cfg(not(windows))]
    {
        let a: Vec<std::ffi::OsString> = std::env::args_os().collect();
        if a.len() == 3 && a[1] == "--steam-edit" {
            std::process::exit(steamedit::helper(Path::new(&a[2])));
        }
    }
    let data = install::data_dir();
    let _ = std::fs::create_dir_all(&data);
    let state = State::load(&data.join("state.json"));
    let http = install::client();
    let builder = tauri::Builder::default();
    // Must come first: a second start only shows the running launcher and exits.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)));
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(App {
            data: data.clone(),
            catalog: Mutex::new(Catalog::bundled()),
            catalog_source: Mutex::new("built in".into()),
            state: Mutex::new(state),
            http: http.clone(),
            busy: Mutex::new(Vec::new()),
        })
        .setup(move |app| {
            #[cfg(windows)]
            if let Err(e) = tray(app) {
                eprintln!("tray: {e}");
            }
            // A game that crashed while the window was closed to the tray brings the window back, where
            // the page asks whether to send the logs.
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_secs(20));
                    if handle.get_webview_window("main").is_none() && !new_crashes(&handle.state::<App>()).is_empty() {
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || show_main(&h));
                    }
                });
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let (c, source) = load_catalog(&http, &data).await;
                let st = handle.state::<App>();
                *st.catalog.lock().unwrap() = c;
                *st.catalog_source.lock().unwrap() = source;
                let _ = handle.emit("catalog-updated", ());
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            overview,
            latest,
            previous_release,
            set_channel,
            set_folder,
            install_mod,
            adopt_mod,
            check_mod,
            uninstall_mod,
            edition_check,
            edition_patch,
            edition_rollback,
            xlln_restore,
            play,
            steam_setup,
            steam_entry_preview,
            add_to_steam,
            remove_from_steam,
            logs_view,
            make_log_bundle,
            pc_check,
            pc_fix,
            pc_undo,
            send_log_bundle,
            open_folder,
            open_release_page,
            launcher_update_check,
            launcher_update_install,
            set_keep_in_tray,
            deck_layout,
            crash_check,
            crash_ack,
            ember_settings,
            ember_setting_set
        ])
        .build(tauri::generate_context!())
        .expect("error while starting the Ember Games Launcher")
        .run(|handle, event| {
            // The last window closed: stay in the tray when that is on. Quit (exit code set) always quits.
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
                if keep_in_tray(&handle.state::<App>().state.lock().unwrap()) && handle.tray_by_id("main").is_some() {
                    api.prevent_exit();
                }
            }
        });
}
