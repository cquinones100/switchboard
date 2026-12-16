//! A behavior map of what Claude is building: the outcome it is after, the
//! behaviors it has found, how they relate, which one it is on and how
//! each stands, drawn beside the tab's pane as the work goes and kept as a
//! history to step back through. Adapted from a Codex skill whose map was a
//! web page served by a local server: here Claude records each meaningful
//! moment with `switchboard behavior-map event` (`history`), following the
//! `/switchboard:behavior-map` skill, and the view (`view`) draws the map as
//! a Mermaid flowchart (`diagram`) beside the pane (`serve`), M-m's key shown
//! while a tab has one (`look`), behind
//! Settings' `behavior_map`. New, with no tmux-version file behind it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::settings::{self, Key};

pub mod diagram;
pub mod history;
pub mod look;
pub mod serve;
pub mod view;

const USAGE: &str =
    "Usage: switchboard behavior-map event [--pr <n>] [dir] (--json '<event>' | < event.json)
       switchboard behavior-map show [dir]
       switchboard behavior-map path [--pr <n>] [dir]";

/// What the setting being off says.
pub const OFF: &str =
    "The behavior map is off: turn on \"Behavior map\" (behavior_map) in Settings to show it";

/// The task's folder and the PR named, from `[--pr <n>] [dir]`.
fn place(args: &[String]) -> Result<(PathBuf, Option<u64>), String> {
    let mut pr = None;
    let mut dir = None;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        if a == "--pr" {
            let n = rest
                .next()
                .and_then(|n| n.trim_start_matches('#').parse().ok());
            pr = Some(n.ok_or("--pr takes the PR's number")?);
        } else if dir.is_none() && !a.starts_with('-') {
            dir = Some(PathBuf::from(a));
        } else {
            return Err(format!("unexpected {a}"));
        }
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let dir = dir.map_or(cwd.clone(), |d| cwd.join(d));
    Ok((resolved(&dir)?, pr))
}

/// `dir` with its links and `..` resolved: the real path of the part that
/// is there, with the folders not made yet after it, which may not hold a
/// `..`.
fn resolved(dir: &Path) -> Result<PathBuf, String> {
    let mut missing = Vec::new();
    let mut at = dir;
    loop {
        if let Ok(real) = at.canonicalize() {
            return Ok(missing.iter().rev().fold(real, |p, name| p.join(name)));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_os_string());
                at = parent;
            }
            _ => return Err(format!("{} names no folder", dir.display())),
        }
    }
}

/// `switchboard behavior-map <event | show | path | view>`.
pub fn main(args: Vec<String>) -> ExitCode {
    let Some((what, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    // The event as an argument, which a permission can read, rather than
    // from stdin.
    let mut rest = rest.to_vec();
    let json = match rest.iter().position(|a| a == "--json") {
        Some(i) if i + 1 < rest.len() => {
            let text = rest.remove(i + 1);
            rest.remove(i);
            Some(text)
        }
        Some(_) => {
            eprintln!("switchboard behavior-map: --json takes the event\n{USAGE}");
            return ExitCode::from(2);
        }
        None => None,
    };
    let (dir, pr) = match place(&rest) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("switchboard behavior-map: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let file = history::folder(&dir, pr).join(history::HISTORY);
    match what.as_str() {
        "event" => {
            // A write goes to the task's own history, never the one a PR's
            // map holds unless that PR is named, and only below the folder
            // Claude works in, so the command's permission writes nowhere
            // else.
            let Ok(cwd) = std::env::current_dir().and_then(|c| c.canonicalize()) else {
                eprintln!("switchboard behavior-map: couldn't read the current folder");
                return ExitCode::FAILURE;
            };
            if !dir.starts_with(&cwd) {
                eprintln!(
                    "switchboard behavior-map: {} isn't in the current folder, {}: run event from the task's folder or one above it",
                    dir.display(),
                    cwd.display()
                );
                return ExitCode::FAILURE;
            }
            let file = history::write_folder(&dir, pr).join(history::HISTORY);
            let mut text = json.clone().unwrap_or_default();
            if json.is_none()
                && let Err(e) = std::io::stdin().read_to_string(&mut text)
            {
                eprintln!("switchboard behavior-map: couldn't read the event: {e}");
                return ExitCode::FAILURE;
            }
            let event = match history::parse(&text) {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("switchboard behavior-map: not an event, nothing recorded: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let at = jiff::Timestamp::now().as_millisecond();
            match history::append(&file, event, at) {
                Ok(r) => {
                    println!("Recorded event {} in {}", r.seq, file.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("switchboard behavior-map: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "path" => {
            println!("{}", file.display());
            ExitCode::SUCCESS
        }
        "show" if !settings::is_on(Key::BEHAVIOR_MAP) => {
            eprintln!("{OFF}");
            ExitCode::FAILURE
        }
        "show" if pr.is_some() => {
            eprintln!(
                "switchboard behavior-map: show takes no --pr: the view reads the history written last\n{USAGE}"
            );
            ExitCode::from(2)
        }
        "show" => {
            if !crate::mux::socket::in_pane() {
                eprintln!(
                    "switchboard behavior-map: show runs in a Switchboard pane, beside which it opens"
                );
                return ExitCode::FAILURE;
            }
            let dir = dir.to_string_lossy();
            match crate::mux::socket::ask(&["behavior-map-show", &dir]) {
                Ok((0, out, _)) => {
                    print!("{out}");
                    ExitCode::SUCCESS
                }
                Ok((_, _, err)) => {
                    eprint!("{err}");
                    ExitCode::FAILURE
                }
                Err(e) => {
                    eprintln!("switchboard behavior-map: couldn't ask the workspace: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "view" if !settings::is_on(Key::BEHAVIOR_MAP) => {
            eprintln!("{OFF}");
            ExitCode::FAILURE
        }
        "view" => view::run(&dir, pr),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
