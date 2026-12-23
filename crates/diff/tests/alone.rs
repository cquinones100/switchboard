//! `switchboard-diff` alone: the binary run in a terminal of its own (a
//! PTY), in a repository, with no Switchboard server, no settings file and
//! no Claude, under a home made for the test. It draws the branch's changes
//! against the default branch, keeps its files in its own folders, and
//! leaves nothing of a workspace behind.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use switchboard_plugin_api::sdk::git_scratch;

const BINARY: &str = env!("CARGO_BIN_EXE_switchboard-diff");

/// How long anything is waited for, on a computer however busy.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long the diff may take to end: a second, and what a busy computer
/// adds to it.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// A folder for the test under `/tmp`, removed when it ends.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let dir = PathBuf::from(format!("/tmp/sbd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        Tmp(dir)
    }

    fn home(&self) -> PathBuf {
        self.0.join("home")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The environment of everything the test runs: the home made for it, the
/// system's own programs on the PATH (git among them), no workspace to
/// reach, and settings that turn off everything the diff would ask Claude
/// for, so no `claude` is ever started, whatever the computer has.
fn env(home: &Path) -> Vec<(&'static str, String)> {
    let settings = home.join("diff-settings.json");
    // Written once: a test that changes them keeps what it wrote.
    if !settings.exists() {
        std::fs::write(&settings, r#"{"diff_story": false}"#).unwrap();
    }
    vec![
        ("HOME", home.to_string_lossy().into_owned()),
        ("PATH", "/usr/bin:/bin".into()),
        (
            "SWITCHBOARD_DIFF_SETTINGS",
            settings.to_string_lossy().into_owned(),
        ),
        ("TERM", "xterm-256color".into()),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ("GIT_AUTHOR_NAME", "Test".into()),
        ("GIT_AUTHOR_EMAIL", "test@example.com".into()),
        ("GIT_COMMITTER_NAME", "Test".into()),
        ("GIT_COMMITTER_EMAIL", "test@example.com".into()),
    ]
}

/// A repository on a branch that changes one file of main's and adds one.
fn repository(tmp: &Tmp) -> PathBuf {
    let repo = tmp.0.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git_scratch(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("alpha.txt"), "one\ntwo\n").unwrap();
    git_scratch(&repo, &["add", "."]);
    git_scratch(&repo, &["commit", "-q", "-m", "Start"]);
    git_scratch(&repo, &["checkout", "-q", "-b", "feature"]);
    std::fs::write(repo.join("alpha.txt"), "one\nthree\n").unwrap();
    std::fs::write(repo.join("beta.txt"), "new\n").unwrap();
    git_scratch(&repo, &["add", "."]);
    git_scratch(&repo, &["commit", "-q", "-m", "Change alpha, add beta"]);
    repo
}

/// What sets a terminal's mouse pointer to a shape, by its CSS name.
fn pointer(name: &str) -> String {
    format!("\x1b]22;{name}\x1b\\")
}

#[test]
fn alone_it_sets_the_pointer_in_a_terminal_that_takes_it_and_puts_the_beam_back() {
    let tmp = Tmp::new("pointer");
    let home = tmp.home();
    let repo = repository(&tmp);
    let mut diff = Running::start(&repo, &home, &[("TERM", "xterm-ghostty".into())]);
    diff.wait_drawn("listed the branch's files", &["alpha.txt", "beta.txt"]);
    // The mouse down the list's rows: a hand over a file's.
    for row in 1..=12 {
        diff.send(format!("\x1b[<35;4;{row}M").as_bytes());
    }
    diff.wait_drawn(
        "made the pointer a hand over a file's row",
        &[&pointer("pointer")],
    );
    let drawn = diff.quit_reading();
    let (beam, hand) = (
        drawn.rfind(&pointer("text")),
        drawn.rfind(&pointer("pointer")),
    );
    assert!(beam > hand, "the beam is put back as it quits: {drawn:?}");
}

#[test]
fn it_shows_a_branch_s_changes_in_a_terminal_with_no_server() {
    let tmp = Tmp::new("alone");
    let home = tmp.home();
    let repo = repository(&tmp);

    // A cache folder left open to other users is tightened as it starts.
    {
        use std::os::unix::fs::PermissionsExt;
        let cache = home.join(".cache/switchboard-diff");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Both files of the branch's change are listed, drawn by the diff itself.
    let mut diff = Running::start(&repo, &home, &[]);
    diff.wait_drawn("listed the branch's files", &["alpha.txt", "beta.txt"]);
    // A terminal that doesn't say it takes the pointer's shapes is sent none.
    for row in 1..=12 {
        diff.send(format!("\x1b[<35;4;{row}M").as_bytes());
    }

    // q ends it, the terminal given back.
    let drawn = diff.quit_reading();
    assert!(!drawn.contains("\x1b]22;"), "{drawn:?}");

    // Its files are its own, and nothing of a workspace was made: no
    // server was started, asked or needed.
    assert!(
        home.join(".cache/switchboard-diff/diff-base").is_dir(),
        "the base it compared with is kept in its own cache"
    );
    // Its folders are its owner's alone, so what a story says of the
    // repository is no other user's to read.
    for own in [".cache/switchboard-diff", ".local/state/switchboard-diff"] {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(home.join(own))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{own}");
    }
    for workspace in [
        ".local/state/switchboard",
        ".cache/switchboard",
        ".config/switchboard",
    ] {
        assert!(!home.join(workspace).exists(), "{workspace} was made");
    }
}

/// What ends the diff under a test.
type End = fn(&mut Running);

#[test]
fn it_ends_within_a_second_of_its_terminal_closing_or_of_sigterm() {
    let tmp = Tmp::new("ends");
    let home = tmp.home();
    let repo = repository(&tmp);
    let ends: [(&str, End); 3] = [
        ("its terminal closed", Running::close_terminal),
        // Closed in the middle of a key's bytes, which crossterm waits for
        // the rest of.
        ("its terminal closed mid-key", |diff| {
            diff.send(b"\x1b[<35;4");
            std::thread::sleep(Duration::from_millis(200));
            diff.close_terminal();
        }),
        ("SIGTERM", |diff| {
            let pid = diff.child.process_id().unwrap();
            // SAFETY: a signal to this test's own child.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }),
    ];
    for (what, end) in ends {
        let mut diff = Running::start(&repo, &home, &[]);
        diff.wait_drawn("listed the branch's files", &["alpha.txt", "beta.txt"]);
        end(&mut diff);
        let took = diff.wait_gone();
        assert!(took < ENDS_WITHIN, "{what}: it took {took:?}");
    }
}

#[test]
fn it_names_itself_and_its_usage() {
    let tmp = Tmp::new("usage");
    let run = |args: &[&str]| {
        Command::new(BINARY)
            .args(args)
            .env_clear()
            .envs(env(&tmp.home()))
            .output()
            .expect("it runs")
    };
    let version = run(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8_lossy(&version.stdout).starts_with("switchboard-diff "),
        "{version:?}"
    );
    let bad = run(&["--no-such-flag"]);
    assert_eq!(bad.status.code(), Some(2));
    let said = String::from_utf8_lossy(&bad.stderr);
    assert!(said.starts_with("Usage: switchboard-diff "), "{said}");
    assert!(run(&["--help"]).status.success());
}

#[test]
fn of_the_workspace_s_crates_it_depends_on_the_api_the_drawing_the_highlighting_and_vim_alone() {
    let manifest =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let mut by_path: Vec<&str> = manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') && line.contains("path = \"../"))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    by_path.sort_unstable();
    assert_eq!(
        by_path,
        [
            "switchboard-highlight",
            "switchboard-plugin-api",
            "switchboard-ui",
            "switchboard-vim"
        ]
    );
    assert!(
        !manifest
            .lines()
            .any(|line| line.starts_with("switchboard = ")),
        "the diff never depends on the multiplexer"
    );
}

/// The diff running in a terminal of its own, and what it has drawn.
struct Running {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    rx: mpsc::Receiver<Vec<u8>>,
    drawn: String,
    master: Option<Box<dyn portable_pty::MasterPty + Send>>,
    /// Set for the thread that reads the terminal to let it go.
    let_go: Arc<AtomicBool>,
}

impl Drop for Running {
    /// Ends the diff when a test failed before it could.
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            if let Some(pid) = self.child.process_id() {
                // SAFETY: a signal to the group of a child not yet reaped,
                // which leads it.
                unsafe { libc::killpg(pid as libc::pid_t, libc::SIGKILL) };
            }
            let _ = self.child.wait();
        }
    }
}

impl Running {
    /// `switchboard-diff` on the repository, with `extra` in its environment.
    fn start(repo: &Path, home: &Path, extra: &[(&str, String)]) -> Running {
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: 50,
                cols: 160,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("a PTY");
        let mut command = CommandBuilder::new(BINARY);
        command.arg(repo);
        command.cwd(repo);
        command.env_clear();
        for (key, value) in env(home) {
            command.env(key, value);
        }
        for (key, value) in extra {
            command.env(key, value);
        }
        let child = pty.slave.spawn_command(command).expect("it starts");
        drop(pty.slave);
        let mut reader = pty.master.try_clone_reader().unwrap();
        let fd = pty.master.as_raw_fd().expect("a PTY's descriptor");
        let let_go = Arc::new(AtomicBool::new(false));
        let is_let_go = let_go.clone();
        let writer = pty.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                // The terminal is held open until this thread ends, so it
                // looks at whether to between short waits.
                let mut poll = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: one pollfd, owned here; the descriptor is open for
                // as long as this thread isn't let go.
                let ready = unsafe { libc::poll(&raw mut poll, 1, 20) };
                if is_let_go.load(Ordering::SeqCst) {
                    break;
                }
                if ready == 0 {
                    continue;
                }
                let Ok(n) = reader.read(&mut buf) else {
                    break;
                };
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Running {
            child,
            writer,
            rx,
            drawn: String::new(),
            master: Some(pty.master),
            let_go,
        }
    }

    /// Waits until it has drawn `text` since the last wait.
    fn wait_for(&mut self, text: &str) {
        let deadline = Instant::now() + PATIENCE;
        while !self.drawn.contains(text) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left.max(Duration::from_millis(1))) {
                Ok(bytes) => self.drawn.push_str(&String::from_utf8_lossy(&bytes)),
                Err(_) => panic!("it never drew {text:?}; it drew: {:?}", self.drawn),
            }
        }
        self.drawn.clear();
    }

    /// Closes the terminal under the diff, every descriptor of it this
    /// process holds.
    fn close_terminal(&mut self) {
        self.let_go.store(true, Ordering::SeqCst);
        while let Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) =
            self.rx.recv_timeout(Duration::from_millis(20))
        {}
        self.writer = Box::new(std::io::sink());
        self.master = None;
    }

    /// How long the diff took to end.
    fn wait_gone(&mut self) -> Duration {
        let start = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < PATIENCE, "the diff still runs");
            std::thread::sleep(Duration::from_millis(10));
        }
        start.elapsed()
    }

    fn send(&mut self, keys: &[u8]) {
        self.writer.write_all(keys).unwrap();
        self.writer.flush().unwrap();
    }

    /// Waits until what it has written holds each of `words`, keeping it.
    fn wait_drawn(&mut self, what: &str, words: &[&str]) {
        let deadline = Instant::now() + PATIENCE;
        while !words.iter().all(|w| self.drawn.contains(w)) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left.max(Duration::from_millis(1))) {
                Ok(bytes) => self.drawn.push_str(&String::from_utf8_lossy(&bytes)),
                Err(_) => panic!("the diff never {what}; it drew: {:?}", self.drawn),
            }
        }
    }

    /// q, the program ended, and everything it wrote, read until the
    /// terminal's reader ends with it.
    fn quit_reading(mut self) -> String {
        self.send(b"q");
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left.max(Duration::from_millis(1))) {
                Ok(bytes) => self.drawn.push_str(&String::from_utf8_lossy(&bytes)),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = self.child.kill();
                    panic!("q didn't end the diff");
                }
            }
        }
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{status:?}");
        std::mem::take(&mut self.drawn)
    }

    /// q, and the program ended.
    fn quit(mut self) {
        self.send(b"q");
        let deadline = Instant::now() + PATIENCE;
        loop {
            match self.child.try_wait().unwrap() {
                Some(status) => {
                    assert!(status.success(), "{status:?}");
                    return;
                }
                None if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    panic!("q didn't end the diff");
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn alone_m_m_opens_its_settings_and_a_change_is_kept_in_the_settings_file() {
    let tmp = Tmp::new("settings");
    let home = tmp.home();
    let repo = repository(&tmp);
    // A setting Switchboard removed is taken out of the file as it starts.
    std::fs::write(
        home.join("diff-settings.json"),
        r#"{"diff_story": false, "diff_list_wide": false}"#,
    )
    .unwrap();
    let mut diff = Running::start(&repo, &home, &[]);
    // Its own header, and the row of buttons with Settings in it.
    diff.wait_for("alpha.txt");
    let kept = std::fs::read_to_string(home.join("diff-settings.json")).unwrap();
    assert!(!kept.contains("diff_list_wide"), "{kept}");
    assert!(kept.contains("diff_story"), "{kept}");
    // M-m: the settings view, its options by their names.
    diff.send(b"\x1bm");
    diff.wait_for("Diff side by side");
    // Side by side, turned off: written at once, beside what the file
    // held, the version before kept.
    let settings = home.join("diff-settings.json");
    diff.send(b"j\r");
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap_or_default())
            .unwrap_or_default()
    };
    wait_until("the setting was never written", || {
        read()["diff_side_by_side"] == false
    });
    assert_eq!(read()["diff_story"], false, "the file's other keys stay");
    assert!(home.join("diff-settings.json.bak").exists());
    diff.wait_for("changed");
    // Enter again: back to its default, the key left out.
    diff.send(b"\r");
    wait_until("the setting was never put back", || {
        read().get("diff_side_by_side").is_none()
    });
    // Esc goes back to the diff, and q ends it.
    diff.send(b"\x1b");
    diff.wait_for("alpha.txt");
    diff.quit();
}
