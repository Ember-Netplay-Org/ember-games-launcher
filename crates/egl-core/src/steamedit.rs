//! Steam edits made while Steam restarts (Linux). Steam rewrites localconfig.vdf from memory when
//! it exits, so an edit has to land after it is gone. When the launcher runs under Steam (Game
//! Mode, or started from a Steam entry), closing Steam closes the launcher too, so the edit goes to
//! a helper outside Steam's process tree: it waits for Steam to exit, makes the edit before the
//! new Steam reads its files (Game Mode starts Steam again about half a second later; it reads
//! and rewrites localconfig.vdf seconds after that), and starts Steam itself when nothing else does.

use crate::shortcuts::{self, Entry, Pictures};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)] // a handful per job, written to a file once
pub enum Edit {
    /// Ember's wrapper in front of (`on`) or out of a game's launch option.
    LaunchOption {
        appid: u32,
        wrapper: PathBuf,
        on: bool,
    },
    AddShortcut {
        entry: Entry,
        pictures: Pictures,
    },
    RemoveShortcut {
        name: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub steam_root: PathBuf,
    pub edits: Vec<Edit>,
}

/// What the helper did, next to the job file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub error: Option<String>,
}

/// How long the helper waits for Steam to close, and then for it to come back by itself.
const CLOSE_WAIT: Duration = Duration::from_secs(90);
const BACK_WAIT: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(20);

/// Makes the edits. Steam must be closed.
pub fn apply(root: &Path, edits: &[Edit]) -> Result<(), String> {
    for e in edits {
        match e {
            Edit::LaunchOption { appid, wrapper, on } => {
                crate::launch::set_launch_option(root, *appid, wrapper, *on).map(|_| ())
            }
            Edit::AddShortcut { entry, pictures } => shortcuts::add(root, entry, pictures).map(|_| ()),
            Edit::RemoveShortcut { name } => shortcuts::remove_all(root, name),
        }
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The file the helper writes when it started and waits for Steam to close.
pub fn waiting_file(job: &Path) -> PathBuf {
    job.with_extension("waiting")
}

/// The file with the helper's Outcome.
pub fn outcome_file(job: &Path) -> PathBuf {
    job.with_extension("outcome")
}

/// The helper: `ember-games-launcher --steam-edit <job.json>`. Waits for Steam to close, makes the
/// edits, writes the outcome, and starts Steam when it did not come back by itself.
pub fn helper(job_path: &Path) -> i32 {
    let job: Job = match std::fs::read(job_path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(j) => j,
        Err(e) => {
            eprintln!("steam-edit: {e}");
            return 2;
        }
    };
    let _ = std::fs::write(waiting_file(job_path), b"");
    let end = Instant::now() + CLOSE_WAIT;
    while crate::steam::steam_running() && Instant::now() < end {
        std::thread::sleep(POLL);
    }
    let error = if crate::steam::steam_running() {
        Some("Steam did not close; nothing was changed. Try again.".to_string())
    } else {
        apply(&job.steam_root, &job.edits).err()
    };
    let out = serde_json::to_vec(&Outcome { error }).unwrap_or_default();
    let _ = crate::install::write_atomic(&outcome_file(job_path), &out);
    let _ = std::fs::remove_file(waiting_file(job_path));
    let _ = std::fs::remove_file(job_path);
    // Game Mode starts Steam again by itself; a desktop does not.
    let end = Instant::now() + BACK_WAIT;
    while !crate::steam::steam_running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(250));
    }
    if !crate::steam::steam_running() {
        crate::steam::start_steam(&job.steam_root);
    }
    0
}

/// Outcomes of helpers that finished while no launcher was waiting (it closed with Steam): read
/// once, then removed.
pub fn finished(dir: &Path) -> Vec<Outcome> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "outcome") {
            if let Some(o) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
                out.push(o);
            }
            let _ = std::fs::remove_file(&p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_round_trips_through_its_file() {
        let job = Job {
            steam_root: "/home/deck/.local/share/Steam".into(),
            edits: vec![
                Edit::LaunchOption { appid: 45760, wrapper: "/w.sh".into(), on: true },
                Edit::AddShortcut {
                    entry: Entry {
                        name: "SF4 Ember Netplay".into(),
                        exe: "\"/x/play.sh\"".into(),
                        start_dir: "\"/x\"".into(),
                        launch_options: String::new(),
                        icon: String::new(),
                    },
                    pictures: Pictures { hero: Some("/h.png".into()), ..Default::default() },
                },
                Edit::RemoveShortcut { name: "Old".into() },
            ],
        };
        let back: Job = serde_json::from_slice(&serde_json::to_vec(&job).unwrap()).unwrap();
        assert_eq!(back.edits, job.edits);
    }

    #[test]
    fn finished_outcomes_are_read_once() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("1.outcome"), br#"{"error":"Steam did not close"}"#).unwrap();
        std::fs::write(t.path().join("2.json"), b"{}").unwrap();
        let o = finished(t.path());
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].error.as_deref(), Some("Steam did not close"));
        assert!(finished(t.path()).is_empty());
        assert!(t.path().join("2.json").exists(), "a job still waiting stays");
    }
}
