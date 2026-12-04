//! Read-only checks against the real world, for development:
//!   egl-check releases   newest release per catalog channel, from GitHub
//!   egl-check scan       which games this PC has, and where their logs are
//!   egl-check pc [game]  the PC check text (as it goes into a bundle) for this PC and a game
//!   egl-check pc-fix <game> <fix> / pc-undo <game> <fix> / pc-fixes   the PC check's fix buttons
//!   egl-check unpack     install_zip on a real package (writes only <dest>)
//!   egl-check identify <game> <dir> [cache]
//!                        which release a copy is (GitHub, range requests) and how its files compare
//! Nothing is written or installed.

use egl_core::catalog::Catalog;
use egl_core::{existing, install, logs, releases, status, steam};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let catalog = Catalog::bundled();
    match std::env::args().nth(1).as_deref() {
        Some("releases") => {
            let http = install::client();
            let mut failed = false;
            for g in &catalog.games {
                for ch in &g.module.channels {
                    let text = install::fetch_text(&http, &releases::api_url(&ch.repo)).await;
                    let list: Vec<releases::GhRelease> = match text.map(|t| serde_json::from_str(&t)) {
                        Ok(Ok(l)) => l,
                        other => {
                            println!("{:6} {:8} ERROR {:?}", g.id, ch.id, other.err());
                            failed = true;
                            continue;
                        }
                    };
                    match releases::pick(ch, &list) {
                        Some(r) => {
                            let sha = install::expected_sha256(&http, &r).await;
                            println!(
                                "{:6} {:8} {:42} {:55} {:>6.1} MB  sha256 {}",
                                g.id,
                                ch.id,
                                r.tag,
                                r.asset,
                                r.size as f64 / 1048576.0,
                                sha.as_deref().map(|s| &s[..12]).unwrap_or("MISSING")
                            );
                            failed |= sha.is_err();
                        }
                        None => {
                            println!("{:6} {:8} NO RELEASE MATCHES", g.id, ch.id);
                            failed = true;
                        }
                    }
                }
            }
            std::process::exit(failed as i32);
        }
        Some("identify") => {
            let args: Vec<String> = std::env::args().collect();
            let (Some(id), Some(dir)) = (args.get(2), args.get(3)) else {
                eprintln!("usage: egl-check identify <game> <dir> [cache]");
                std::process::exit(2);
            };
            let game = catalog.game(id).expect("unknown game");
            let dir = std::path::Path::new(dir);
            let cache =
                args.get(4).map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("egl-packages"));
            let http = install::client();
            let mut lists = Vec::new();
            for ch in &game.module.channels {
                let text = install::fetch_text(&http, &releases::api_url(&ch.repo)).await.expect("GitHub");
                lists.push((ch.clone(), serde_json::from_str(&text).expect("release list")));
            }
            println!(
                "mod folder: {}  build info: {:?}",
                existing::is_mod_folder(game, dir),
                existing::version_from_files(dir)
            );
            let t = std::time::Instant::now();
            match existing::identify(&http, game, dir, &lists, &cache).await {
                Ok(Some((ch, r))) => {
                    println!("release: {} ({ch}) in {:?}", r.tag, t.elapsed());
                    let c = existing::check_against(&http, dir, &r, &cache).await.expect("check");
                    println!("files {} missing {:?} changed {:?}", c.files, c.missing, c.changed);
                }
                Ok(None) => println!("no release matches ({:?})", t.elapsed()),
                Err(e) => {
                    println!("ERROR {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(cmd @ ("pc" | "pc-fix" | "pc-undo" | "pc-fixes")) => {
            let id = std::env::args().nth(2);
            let state = install::State::load(&install::data_dir().join("state.json"));
            let game = id.as_deref().map(|id| catalog.game(id).expect("unknown game"));
            let found = game.and_then(|g| status::locate(g, &state, &steam::steam_roots()));
            let dir = game.and_then(|g| {
                state
                    .mods
                    .get(&g.id)
                    .map(|m| m.dir.clone())
                    .or_else(|| found.as_ref().map(|f| egl_core::launch::mod_dir(&install::data_dir(), g, f)))
            });
            let gref = game.map(|g| (g, found.as_ref(), dir.as_deref()));
            let data = install::data_dir();
            let fix = std::env::args().nth(3).unwrap_or_default();
            match cmd {
                "pc-fix" => println!("{:?}", egl_core::pccheck::fix::apply(&fix, gref, &data)),
                "pc-undo" => println!("{:?}", egl_core::pccheck::fix::undo(&fix, id.as_deref(), &data)),
                "pc-fixes" => {
                    let facts = egl_core::pccheck::with_game(&egl_core::pccheck::pc(), gref);
                    for f in egl_core::pccheck::findings(&facts).into_iter().filter(|f| f.action.is_some()) {
                        println!("{:<22} {}", f.action.unwrap(), f.text);
                    }
                    for a in egl_core::pccheck::fix::applied(&data) {
                        println!("undo: {} ({}) {}", a.id, a.game.unwrap_or_default(), a.label);
                    }
                }
                _ => {
                    let started = std::time::Instant::now();
                    let mut base = egl_core::pccheck::pc();
                    base.connection = Some(egl_core::pccheck::net::measure(&catalog.network.for_game(id.as_deref())));
                    println!("{}", egl_core::pccheck::report_with(&base, gref));
                    eprintln!("pc check: {} ms", started.elapsed().as_millis());
                }
            }
        }
        Some(cmd @ ("ember-settings" | "ember-set")) => {
            // ember-settings <game> | ember-set <game> <key> <json value>
            let id = std::env::args().nth(2).expect("game id");
            let state = install::State::load(&install::data_dir().join("state.json"));
            let g = catalog.game(&id).expect("unknown game");
            let found = status::locate(g, &state, &steam::steam_roots());
            let file = egl_core::embercfg::file_for(found.as_ref()).expect("no settings folder");
            println!("{}", file.display());
            if cmd == "ember-set" {
                let key = std::env::args().nth(3).expect("key");
                let value: serde_json::Value =
                    serde_json::from_str(&std::env::args().nth(4).expect("value")).expect("json");
                println!("{:?}", egl_core::embercfg::write(&file, &key, &value));
            }
            match egl_core::embercfg::read(&file) {
                Ok(rows) => rows.iter().for_each(|r| println!("{:<28} {}", r.key, r.value)),
                Err(e) => println!("{e}"),
            }
        }
        Some("running") => {
            // running <exe>...: which of these exe names run now, and how long the look took.
            let names: Vec<String> = std::env::args().skip(2).collect();
            let t = std::time::Instant::now();
            let found = steam::running(&names);
            println!("{found:?} in {} ms; steam running: {}", t.elapsed().as_millis(), steam::steam_running());
        }
        Some("launch-option") => {
            // launch-option <appid> on|off: Ember's wrapper in front of the game's launch option, or out (Steam closed).
            let appid: u32 = std::env::args().nth(2).expect("appid").parse().expect("appid");
            let on = std::env::args().nth(3).as_deref() == Some("on");
            let root = steam::steam_roots().into_iter().next().expect("Steam not found");
            let wrapper = install::data_dir().join("steam-wrapper.sh");
            println!("{:?}", egl_core::launch::set_launch_option(&root, appid, &wrapper, on));
        }
        Some("deck-layout") => {
            // deck-layout [template <valve file> | set | remove]: status without an argument.
            if std::env::args().nth(2).as_deref() == Some("template") {
                let valve = std::fs::read_to_string(std::env::args().nth(3).expect("valve template")).unwrap();
                print!("{}", egl_core::decklayout::make_template(&valve).unwrap());
                return;
            }
            let root = steam::steam_roots().into_iter().next().expect("Steam not found");
            match std::env::args().nth(2).as_deref() {
                Some("set") => {
                    let state = install::State::load(&install::data_dir().join("state.json"));
                    let ids: Vec<u32> = catalog
                        .games
                        .iter()
                        .filter_map(|g| status::locate(g, &state, &steam::steam_roots()))
                        .map(|f| f.appid)
                        .collect();
                    println!("set for {ids:?}: {:?}", egl_core::decklayout::set(&root, &ids));
                }
                Some("remove") => println!("remove: {:?}", egl_core::decklayout::remove(&root)),
                _ => {}
            }
            println!("on for {:?}", egl_core::decklayout::status(&root));
        }
        Some("scan") => {
            println!("steam roots: {:?}", steam::steam_roots());
            println!("steam running: {}", steam::steam_running());
            for r in steam::steam_roots() {
                println!("libraries of {}: {:?}", r.display(), steam::libraries(&r));
                println!("users: {}", steam::users(&r).len());
            }
            let data = install::data_dir();
            let state = install::State::load(&data.join("state.json"));
            for s in status::scan(&catalog, &state, &data) {
                let game = catalog.game(&s.id).unwrap();
                let found = s.game.as_ref();
                let logs = logs::find_logs(game, s.mod_dir.as_deref(), found);
                println!(
                    "{:6} game: {:60} app {:>6} {:5}  mod dir: {}  logs: {}  steam entry: {}",
                    s.id,
                    found.map(|f| f.dir.display().to_string()).unwrap_or_else(|| "not found".into()),
                    found.map(|f| f.appid).unwrap_or(0),
                    s.version_label.unwrap_or_default(),
                    s.mod_dir.map(|d| d.display().to_string()).unwrap_or_default(),
                    logs.len(),
                    s.steam_entry
                );
            }
        }
        Some("edition") => {
            // egl-check edition <manifest.json> <game folder> [full]: read-only.
            let a: Vec<String> = std::env::args().skip(2).collect();
            let (Some(man), Some(game)) = (a.first(), a.get(1)) else {
                eprintln!("usage: egl-check edition <manifest.json> <game folder> [full]");
                std::process::exit(2);
            };
            let m = egl_core::edition::Manifest::load(std::path::Path::new(man)).expect("manifest");
            let t = std::time::Instant::now();
            let full = a.get(2).map(String::as_str) == Some("full");
            let r = egl_core::edition::validate(std::path::Path::new(game), "SFTK.exe", &m, &[], full, |_, _| true)
                .expect("validate");
            println!("exe: {:?} (unknown sha256 {:?})", r.exe.as_ref().map(|e| &e.name), r.exe_unknown);
            for v in &r.versions {
                println!("  looks like {:<6} {}/{}", v.id, v.matching, v.total);
            }
            println!(
                "lined up {}/{}, gameplay ok {}, rollback {}",
                r.lined_up, r.total, r.gameplay_ok, r.rollback_allowed
            );
            println!("problems {} ({} MB to write), xlln {:?}", r.problems.len(), r.needed_bytes / 1_000_000, r.xlln);
            for p in r.problems.iter().take(10) {
                println!("  {:?} {:?} {} (as {:?})", p.status, p.class, p.path, p.found_as);
            }
            println!("({:?})", t.elapsed());
        }
        Some("pack") => {
            // egl-check pack <manifest.json> <pack zip or folder>: which manifest files the pack has (read-only).
            let a: Vec<String> = std::env::args().skip(2).collect();
            let (Some(man), Some(pack)) = (a.first(), a.get(1)) else {
                eprintln!("usage: egl-check pack <manifest.json> <pack zip or folder>");
                std::process::exit(2);
            };
            let m = egl_core::edition::Manifest::load(std::path::Path::new(man)).expect("manifest");
            let p = egl_core::edition::Pack::open(std::path::Path::new(pack), &m).expect("pack");
            let has = m.files.iter().filter(|f| p.has(f)).count();
            let steam_target = |f: &&egl_core::edition::MFile| matches!(f.states.get("steam"), Some(egl_core::edition::Has::Word(w)) if w == "target");
            let need: Vec<_> =
                m.files.iter().filter(|f| !steam_target(f) && f.class != egl_core::edition::Class::Media).collect();
            let got = need.iter().filter(|f| p.has(f)).count();
            println!(
                "pack has {has}/{} manifest files; {got}/{} of what a Steam copy needs (movies left out)",
                m.files.len(),
                need.len()
            );
        }
        Some("patch") => {
            // egl-check patch <manifest.json> <game folder> <pack> <work dir>: what the Patch button does.
            let a: Vec<String> = std::env::args().skip(2).collect();
            let [man, game, pack, work] = &a[..] else {
                eprintln!("usage: egl-check patch <manifest.json> <game folder> <pack zip or folder> <work dir>");
                std::process::exit(2);
            };
            let m = egl_core::edition::Manifest::load(std::path::Path::new(man)).expect("manifest");
            let t = std::time::Instant::now();
            let r = egl_core::edition::validate(std::path::Path::new(game), "SFTK.exe", &m, &[], true, |_, _| true)
                .expect("validate");
            println!("before: {}/{} lined up, {} to fix ({:?})", r.lined_up, r.total, r.problems.len(), t.elapsed());
            let mut last = String::new();
            match egl_core::edition::apply(
                &r,
                &m,
                std::path::Path::new(pack),
                std::path::Path::new(work),
                |step, d, n| {
                    if step != last || d % 500 == 0 {
                        println!("  {step} {d}/{n} ({:?})", t.elapsed());
                        last = step.to_string();
                    }
                    true
                },
            ) {
                Ok(done) => println!("patched: {done:?} ({:?})", t.elapsed()),
                Err(e) => {
                    eprintln!("patch refused: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("rollback") => {
            // egl-check rollback <work dir>: what the Rollback button does.
            let work = std::env::args().nth(2).expect("work dir");
            match egl_core::edition::rollback(std::path::Path::new(&work)) {
                Ok(r) => println!("rolled back: {r:?}"),
                Err(e) => {
                    eprintln!("rollback refused: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("unpack") => {
            // egl-check unpack <zip> <dest> <launcher>: install_zip on a real package.
            let a: Vec<String> = std::env::args().skip(2).collect();
            let (zip, dest, launcher) = (std::path::Path::new(&a[0]), std::path::Path::new(&a[1]), &a[2]);
            match install::install_zip(zip, dest, launcher) {
                Ok(()) => println!("ok: {} has {}", dest.display(), launcher),
                Err(e) => {
                    println!("failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("bundle") => {
            // egl-check bundle <data dir>: a real log bundle of every game, into <data dir> only.
            let out = std::path::PathBuf::from(std::env::args().nth(2).expect("data dir"));
            let state = install::State::load(&install::data_dir().join("state.json"));
            let roots = steam::steam_roots();
            let sets: Vec<_> = catalog
                .games
                .iter()
                .map(|g| {
                    let found = status::locate(g, &state, &roots);
                    let dir = found.as_ref().map(|f| egl_core::launch::mod_dir(&out, g, f));
                    let files = logs::find_logs(g, dir.as_deref(), found.as_ref());
                    let info = logs::BundleGame {
                        id: g.id.clone(),
                        mod_tag: None,
                        channel: None,
                        appid: found.map(|f| f.appid),
                    };
                    logs::GameLogs { game: g, info, files, pc_check: None }
                })
                .collect();
            match logs::make_bundle(&out, &sets) {
                Ok(Some(b)) => println!("bundle {} : {} parts, {} KB", b.path.display(), b.parts, b.size / 1024),
                Ok(None) => println!("nothing new"),
                Err(e) => println!("failed: {e}"),
            }
        }
        _ => eprintln!("usage: egl-check releases|scan|unpack <zip> <dest> <launcher>"),
    }
}
