//! What is left running once a terminal closes or a test ends: each program
//! of ours that waits for keys in a pane ends with its terminal and on
//! SIGTERM, and a test run takes everything it started with it, passing,
//! failing or killed (`common::reap`).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{TempDir, TestServer};
use switchboard::mux::procinfo;

/// How a run started by a test here is to end, in its environment.
const RUN_ENDS: &str = "SWITCHBOARD_TEST_RUN_ENDS";
/// Where that run writes the processes it started.
const RUN_PIDS: &str = "SWITCHBOARD_TEST_RUN_PIDS";

/// The settings without which one of the programs closes by itself.
const ALL_ON: &str = r#"{"behavior_map": true}"#;

/// A process, told from a later one with its pid.
type Started = (u32, std::time::SystemTime);

fn started(pid: u32) -> Started {
    (pid, procinfo::started_at(pid).expect("it runs"))
}

fn runs((pid, at): Started) -> bool {
    procinfo::started_at(pid) == Some(at)
}

fn wait_until(what: &str, within: Duration, mut done: impl FnMut() -> bool) {
    let deadline = common::deadline(within);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Each program of ours that waits for keys in a pane, as typed in one, and
/// a word it has drawn once it waits.
fn programs(dir: &Path) -> Vec<(String, &'static str)> {
    std::fs::write(dir.join("page.md"), "# A page\n\nWords in it.\n").unwrap();
    let notes = dir.join("home/Notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("Groceries.md"), "# Groceries\n\napples\n").unwrap();
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let bin = common::BIN;
    let page = dir.join("page.md").display().to_string();
    let repo = repo.display();
    [
        (format!("diff {repo}"), "repo"),
        ("notes".into(), "Groceries"),
        // The terminal by its other name, which macOS's poll can't look at.
        ("notes < /dev/tty".into(), "Groceries"),
        (format!("code {page}"), "Words in it"),
        (format!("view {page}"), "Words in it"),
        (format!("pr-image {repo}"), "image"),
        (format!("behavior-map view {repo}"), "Behavior map"),
        #[cfg(feature = "browser")]
        ("browse-view".into(), "A key or a click closes this"),
    ]
    .into_iter()
    .map(|(command, word)| (format!("{bin} {command}"), word))
    .collect()
}

/// Every program running in a tab of its own, each past what it draws first.
fn all_running(server: &TestServer) -> Vec<(String, Started)> {
    programs(server.dir.path())
        .into_iter()
        .map(|(command, word)| {
            let opened = server.ok(&["new-tab", "-d", "-n", "waits"]);
            let pane = opened
                .split_whitespace()
                .find(|w| w.starts_with('%'))
                .expect("new-tab prints its pane")
                .to_string();
            server.ok(&[
                "send-keys",
                "-t",
                &pane,
                "-l",
                &format!("clear; exec {command}"),
            ]);
            server.ok(&["send-keys", "-t", &pane, "Enter"]);
            let pid = pane_pid(server, &pane);
            let screen = || server.ok(&["capture-pane", "-t", &pane]);
            let deadline = common::deadline(Duration::from_secs(20));
            loop {
                // Its own words, once the command typed is off the screen.
                let shown = screen();
                let is_waiting = procinfo::command_of(pid).as_deref() == Some("switchboard")
                    && shown.contains(word)
                    && !shown.contains("exec ");
                if is_waiting {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "{command} never drew {word:?}: {}",
                    screen()
                );
                std::thread::sleep(Duration::from_millis(50));
            }
            (command, started(pid))
        })
        .collect()
}

fn pane_pid(server: &TestServer, pane: &str) -> u32 {
    let list = server.list();
    list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["tabs"].as_array().unwrap())
        .flat_map(|t| t["panes"].as_array().unwrap())
        .find(|p| p["id"] == pane)
        .and_then(|p| p["pid"].as_u64())
        .expect("the pane's pid") as u32
}

fn assert_all_end(what: &str, programs: &[(String, Started)]) {
    let deadline = common::deadline(Duration::from_secs(1));
    let left = || -> Vec<&str> {
        programs
            .iter()
            .filter(|(_, p)| runs(*p))
            .map(|(command, _)| command.as_str())
            .collect()
    };
    while !left().is_empty() {
        assert!(Instant::now() < deadline, "{what}: {:?} still run", left());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn each_program_ends_once_its_terminal_is_gone() {
    let server = TestServer::start_with_settings(ALL_ON);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let programs = all_running(&server);
    // The server gone with no goodbye: every pane's terminal closes.
    let pid = server.pid().unwrap() as libc::pid_t;
    // SAFETY: a signal to this test's own server.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    assert_all_end("their terminals closed", &programs);
}

#[test]
fn each_program_ends_when_told_to() {
    let server = TestServer::start_with_settings(ALL_ON);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let programs = all_running(&server);
    for (_, (pid, _)) in &programs {
        // SAFETY: a signal to a program this test's server runs.
        unsafe { libc::kill(*pid as libc::pid_t, libc::SIGTERM) };
    }
    assert_all_end("they were sent SIGTERM", &programs);
}

#[test]
fn a_view_told_to_end_gives_the_terminal_back() {
    let server = TestServer::start_with_settings(ALL_ON);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let views = ["view", "pr-image", "behavior-map", "browse-view"];
    let all = programs(server.dir.path());
    for (command, word) in all
        .iter()
        .filter(|(command, _)| views.iter().any(|v| command.split(' ').nth(1) == Some(v)))
    {
        client.type_text(&format!("clear; echo before the view; {command}\r"));
        client.wait_for("the view drawn", |s| {
            s.iter().any(|l| l.contains(word)) && !s.iter().any(|l| l.contains("before the view"))
        });
        let shell = server.list()["sessions"][0]["tabs"][0]["panes"][0]["pid"]
            .as_u64()
            .unwrap() as u32;
        let view = procinfo::children_of(shell);
        assert_eq!(view.len(), 1, "{command}");
        // SAFETY: a signal to a program this test's server runs.
        unsafe { libc::kill(view[0] as libc::pid_t, libc::SIGTERM) };
        client.wait_for("the shell's own screen back", |s| {
            s.iter().any(|l| l.trim_end().ends_with("│before the view"))
        });
    }
}

/// Not a test: what the two below run in a test binary of its own, which
/// passes at once in any other run. A server with a job that takes no notice
/// of its terminal closing and one busy in the background, then the end it
/// was asked for.
#[test]
fn a_run_that_ends_early() {
    let (Ok(end), Some(file)) = (std::env::var(RUN_ENDS), std::env::var_os(RUN_PIDS)) else {
        return;
    };
    let server = TestServer::start();
    let pids = server.dir.path().join("pids");
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    client.type_text(&format!(
        "yes > /dev/null & echo $! > {0}; nohup sleep 3000 > /dev/null 2>&1 & echo $! >> {0}\r",
        pids.display()
    ));
    let read = || std::fs::read_to_string(&pids).unwrap_or_default();
    wait_until("the jobs start", Duration::from_secs(10), || {
        read().lines().count() == 2
    });
    // Seen by the reaper, as anything running for a second is.
    std::thread::sleep(Duration::from_secs(1) * common::patience());
    let all = format!("{}{}\n", read(), server.pid().unwrap());
    switchboard::util::write_atomic(Path::new(&file), all).unwrap();
    assert_ne!(end, "failing", "failing as asked");
    std::thread::sleep(Duration::from_secs(600));
}

/// That run in a process of its own, once it has started everything.
fn run_ending(dir: &TempDir, end: &str) -> (Child, Vec<Started>) {
    let file: PathBuf = dir.path().join("started");
    let run = Command::new(std::env::current_exe().unwrap())
        .args(["leftovers::a_run_that_ends_early", "--exact"])
        .env(RUN_ENDS, end)
        .env(RUN_PIDS, &file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut all = Vec::new();
    wait_until(
        "the run starts its programs",
        Duration::from_secs(60),
        || {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            all = text
                .lines()
                .filter_map(|pid| pid.trim().parse().ok())
                .collect::<Vec<u32>>();
            all.len() == 3
        },
    );
    let all = all
        .into_iter()
        .filter_map(|pid| Some((pid, procinfo::started_at(pid)?)))
        .collect();
    (run, all)
}

#[test]
fn a_failing_test_leaves_nothing_running() {
    let dir = TempDir::new("sblf");
    let (mut run, started) = run_ending(&dir, "failing");
    assert!(!run.wait().unwrap().success(), "it was made to fail");
    wait_until("what it started still runs", Duration::from_secs(5), || {
        !started.iter().any(|p| runs(*p))
    });
}

#[test]
fn a_killed_run_leaves_nothing_running_and_nothing_else_is_touched() {
    let dir = TempDir::new("sblk");
    let mut other = Command::new("sleep").arg("600").spawn().unwrap();
    let (mut run, started) = run_ending(&dir, "killed");
    assert_eq!(started.len(), 3);
    run.kill().unwrap();
    run.wait().unwrap();
    wait_until("what it started still runs", Duration::from_secs(5), || {
        !started.iter().any(|p| runs(*p))
    });
    assert!(other.try_wait().unwrap().is_none(), "not the run's to end");
    other.kill().unwrap();
    other.wait().unwrap();
}
