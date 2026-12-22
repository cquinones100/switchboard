//! What the commands that open a worktree for a piece of work share
//! (`worktree-from-ticket`, `worktree-from-branch`, `worktree-from-pr`,
//! `worktree-resume`, and those that find one again): the branch's slug and
//! an item's worktree name, the main clone, the local settings linked in,
//! `git worktree add` for `work::tab::make_worktree`, git's list of
//! worktrees, fetching a branch, the arguments every one of them takes
//! (`--cd-file`, `--no-claude`), the shell functions they print for `init`,
//! written from one template (`shell_function`), starting Claude
//! in the worktree, and a pull request's details from GitHub. Errors are
//! returned, for each command's own `fail` to print.

use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use regex::Regex;
use serde_json::{Value, json};

use crate::integrations::github::{self, Repo};
use crate::ui::when::{Said, ago};
use crate::{paths, requests, util};

/// Where a new worktree goes, under the main clone, unless a path is given.
pub const DEFAULT_WORKTREE_DIR: &str = ".claude/worktrees";

/// A branch name short enough to read in a tab and a prompt.
const SLUG_LENGTH: usize = 50;

/// What an item's branch and worktree are named after: its first line made
/// a slug, cut to `SLUG_LENGTH`; empty when nothing in it names one.
pub fn slug_of(first: &str) -> String {
    let slug: String = slugify(first).chars().take(SLUG_LENGTH).collect();
    slug.trim_end_matches('-').to_string()
}

/// The worktree wt makes for an item, by its first line: `note-<slug>`,
/// its branch `note/<slug>` made flat.
pub fn worktree_name(first: &str) -> String {
    format!("note-{}", slug_of(first))
}

/// A branch-name slug: lowercase letters, digits and single hyphens.
pub fn slugify(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let kept: String = lower
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c.is_whitespace() || *c == '-')
        .collect();
    let mut out = String::new();
    let mut last_hyphen = false;
    for c in kept.chars() {
        let c = if c.is_whitespace() { '-' } else { c };
        if c == '-' {
            if !last_hyphen {
                out.push('-');
            }
            last_hyphen = true;
        } else {
            out.push(c);
            last_hyphen = false;
        }
    }
    out.trim_matches('-').to_string()
}

/// The main clone: `--git-common-dir` rather than `--show-toplevel`, since
/// inside an existing worktree the latter is that worktree, and new worktrees
/// belong beside the main repository.
pub fn repo_root() -> Result<PathBuf> {
    let common = git(Path::new("."), &["rev-parse", "--git-common-dir"])
        .map_err(|_| anyhow!("not inside a git repository"))?;
    let common = std::env::current_dir()?.join(common);
    let resolved = common.parent().map(Path::to_path_buf).unwrap_or(common);
    Ok(normalize(&resolved))
}

/// A path with `.` and `..` resolved without touching the disk, as Node's
/// `path.resolve` does.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Claude Code reads `.claude/settings.local.json` from the worktree root,
/// not the main clone, and git never copies it because it is gitignored.
/// Symlinking the main clone's file keeps one source of truth for personal
/// permissions and the auto mode environment profile. Skipped when the
/// worktree already has its own.
pub fn link_local_settings(root: &Path, worktree: &Path) -> Result<()> {
    let source = root.join(".claude/settings.local.json");
    let target = worktree.join(".claude/settings.local.json");
    if !source.exists() || target.exists() {
        return Ok(());
    }
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    std::os::unix::fs::symlink(&source, &target)?;
    Ok(())
}

/// The title the session picker shows: a name given with /rename, else the
/// title Claude Code generated from the first prompt. Both live in files
/// Claude Code does not document, so anything unreadable leaves it blank.
pub fn session_title(session: &Value) -> String {
    let name = session.get("name").and_then(Value::as_str);
    let source = session.get("nameSource").and_then(Value::as_str);
    if let (Some(name), Some(source)) = (name, source)
        && !name.is_empty()
        && !source.is_empty()
        && source != "derived"
    {
        return name.to_string();
    }
    let id = session
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let projects = paths::claude_dir().join("projects");
    let transcript = fs::read_dir(&projects).ok().and_then(|dirs| {
        dirs.flatten()
            .map(|d| d.path().join(format!("{id}.jsonl")))
            .find(|f| f.exists())
    });
    let Some(transcript) = transcript else {
        return name.unwrap_or("").to_string();
    };
    let text = fs::read_to_string(transcript).unwrap_or_default();
    text.split('\n')
        .filter(|line| line.contains(r#""type":"ai-title""#))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|v| {
            v.get("aiTitle")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
        })
        .next_back()
        .unwrap_or_else(|| name.unwrap_or("").to_string())
}

/// The running Claude sessions working in a directory or below it. Claude
/// Code writes `~/.claude/sessions/<pid>.json` for every running session,
/// naming its working directory; a file whose process is gone is left over
/// from a session that ended without cleaning up, and is ignored.
pub fn live_sessions_in(worktree: &Path) -> Vec<Value> {
    let root = worktree.to_string_lossy().into_owned();
    live_sessions()
        .filter(|s| {
            let cwd = s.get("cwd").and_then(Value::as_str).unwrap_or("");
            !cwd.is_empty() && (cwd == root || cwd.starts_with(&format!("{root}/")))
        })
        .collect()
}

/// Whether the Claude session with this id is running, wherever it works.
pub fn session_runs(session_id: &str) -> bool {
    live_sessions().any(|s| s.get("sessionId").and_then(Value::as_str) == Some(session_id))
}

// The session files in `~/.claude/sessions` that name a session and whose
// process is alive.
fn live_sessions() -> impl Iterator<Item = Value> {
    let dir = paths::claude_dir().join("sessions");
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .filter_map(|e| util::read_json(e.path()))
        .filter(|s| {
            s.get("sessionId").is_some_and(util::truthy)
                && s.get("pid")
                    .and_then(Value::as_i64)
                    .is_some_and(util::is_alive)
        })
}

/// The tab a process runs in, as `<session>:<number> <name>`, from the
/// running server's panes and their process trees, for the refusal to say
/// where the session already working is, as `ensureWorktree` named its tmux
/// window. `None` with no server, or when no pane holds it.
pub(crate) fn tab_holding(pid: u32) -> Option<String> {
    let list: Value = serde_json::from_str(&crate::mux::socket::ask_ok(&["list"]).ok()?).ok()?;
    let under = |root: u32| {
        let mut stack = vec![root];
        let mut seen = 0;
        while let Some(p) = stack.pop() {
            if p == pid {
                return true;
            }
            seen += 1;
            if seen > 4096 {
                break;
            }
            stack.extend(crate::mux::procinfo::children_of(p));
        }
        false
    };
    for session in list["sessions"].as_array()? {
        for tab in session["tabs"].as_array().into_iter().flatten() {
            let holds = tab["panes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["pid"].as_u64())
                .any(|root| under(root as u32));
            if holds {
                return Some(format!(
                    "{}:{} {}",
                    session["name"].as_str().unwrap_or(""),
                    tab["index"].as_i64().unwrap_or(0),
                    tab["label"].as_str().unwrap_or("")
                ));
            }
        }
    }
    None
}

/// Where a new worktree's branch starts: `at`, the commit a new branch is
/// made from (else the current HEAD), and `tracks`, the remote branch it
/// tracks, by its remote and its name there (none: no upstream until its
/// first push).
#[derive(Clone, Copy, Default)]
pub struct Start<'a> {
    pub at: Option<&'a str>,
    pub tracks: Option<(&'a str, &'a str)>,
}

/// `git worktree add` at `path`, for `work::tab::make_worktree` alone,
/// on `branch`. A local branch already there keeps its own commits, caught
/// up with the branch it `tracks` when it only falls behind (`--ff-only`,
/// so unpushed work is reported, never rewritten); a new one is made from
/// `start.at`, tracking `start.tracks` when it names one.
pub(crate) fn add_worktree(
    root: &Path,
    path: &Path,
    branch: &str,
    start: &Start,
) -> Result<(), String> {
    let existing = branch_exists(root, branch);
    let at = path.to_string_lossy();
    let mut args = vec!["worktree", "add"];
    if existing {
        args.extend([&*at, branch]);
    } else {
        if start.tracks.is_none() {
            args.push("--no-track");
        }
        args.extend(["-b", branch, &*at]);
        args.extend(start.at);
    }
    if !git_loud(root, &args, true) {
        return Err("git worktree creation failed (see output above)".into());
    }
    let Some((remote, remote_branch)) = start.tracks else {
        return Ok(());
    };
    if !existing {
        set_upstream(root, branch, remote, remote_branch);
    } else if !git_ok(
        path,
        &["merge", "--ff-only", &format!("{remote}/{remote_branch}")],
    ) {
        eprintln!("Note: {branch} has diverged from {remote}/{remote_branch} and was left as-is.");
    }
    Ok(())
}

// ── Running in a repository ─────────────────────────────────────────────────

pub use switchboard_plugin_api::sdk::{
    GIT_SAFE, git, git_as_is, git_async, git_bytes, git_command, git_isolated, git_ok, git_safe,
    git_said, git_scratch, git_text,
};

/// How long a config write waits on another process's lock of the file.
const CONFIG_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// `git config <args>` in `dir`, tried again while another process holds
/// the config file's lock (several `wt` started at once each write the
/// main clone's), for up to 10 seconds; whether it succeeded. Any other
/// failure, as an `--unset` of a key that isn't there, is answered at once.
pub fn git_config(dir: &Path, args: &[&str]) -> bool {
    let deadline = std::time::Instant::now() + CONFIG_LOCK_WAIT;
    loop {
        // In English whatever the locale, so the lock's message reads alike.
        let Ok(out) = Command::new("git")
            .arg("-C")
            .arg(dir)
            .arg("config")
            .args(args)
            .env("LC_ALL", "C")
            .env_remove("LANGUAGE")
            .stdin(Stdio::null())
            .output()
        else {
            return false;
        };
        if out.status.success() {
            return true;
        }
        let locked = String::from_utf8_lossy(&out.stderr).contains("could not lock config file");
        if !locked || std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// What a start is about to make, so a failure before Claude starts can
/// take back the worktree and the branch it made, leaving a second run to
/// start clean; a worktree or branch that was there before is kept.
pub struct Making {
    root: PathBuf,
    path: PathBuf,
    branch: String,
    new_worktree: bool,
    new_branch: bool,
}

impl Making {
    /// Read before the worktree is made.
    pub fn before(root: &Path, path: &Path, branch: &str) -> Making {
        Making {
            root: root.to_path_buf(),
            path: path.to_path_buf(),
            branch: branch.to_string(),
            new_worktree: !path.exists(),
            new_branch: !branch_exists(root, branch),
        }
    }

    /// Removes what this start made.
    pub fn undo(&self) {
        if self.new_worktree {
            git_ok(
                &self.root,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    &self.path.to_string_lossy(),
                ],
            );
        }
        if self.new_branch {
            git_ok(&self.root, &["branch", "-D", &self.branch]);
        }
    }
}

/// Runs git in `dir` with its output on this program's stderr, so it can't
/// pollute anything a caller parses, and its own errors shown or not;
/// whether it succeeded.
pub fn git_loud(dir: &Path, args: &[&str], show_errors: bool) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(std::io::stderr())
        .stderr(if show_errors {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .status()
        .is_ok_and(|s| s.success())
}

/// The main clone of the repository `dir` is in, from `--git-common-dir`,
/// or `None` outside one.
pub fn repo_root_of(dir: &Path) -> Option<PathBuf> {
    let common = git(dir, &["rev-parse", "--git-common-dir"]).ok()?;
    let common = dir.join(common);
    Some(normalize(
        &common.parent().map(Path::to_path_buf).unwrap_or(common),
    ))
}

/// One of git's worktrees, from `git worktree list --porcelain`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// The branch checked out, without `refs/heads/`; `None` when detached.
    pub branch: Option<String>,
    pub detached: bool,
    /// Its directory is gone, and git would prune it.
    pub prunable: bool,
    pub bare: bool,
}

/// Every worktree of the repository at `root`, the main clone first.
pub fn worktrees(root: &Path) -> Result<Vec<Worktree>> {
    let porcelain = git(root, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktrees(&porcelain))
}

/// `git worktree list --porcelain`, read: records are blank-line separated,
/// `worktree <path>` opens each one, and `branch refs/heads/<name>` appears
/// in it only when a branch is checked out.
pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    porcelain
        .split("\n\n")
        .filter_map(|record| {
            let lines: Vec<&str> = record.lines().collect();
            let path = lines.iter().find_map(|l| l.strip_prefix("worktree "))?;
            let word = |w: &str| {
                lines
                    .iter()
                    .any(|l| *l == w || l.starts_with(&format!("{w} ")))
            };
            Some(Worktree {
                path: PathBuf::from(path),
                branch: lines
                    .iter()
                    .find_map(|l| l.strip_prefix("branch refs/heads/"))
                    .map(str::to_string),
                detached: word("detached"),
                prunable: word("prunable"),
                bare: word("bare"),
            })
        })
        .collect()
}

/// The worktree a branch is checked out in, if any.
pub fn holding_branch(root: &Path, branch: &str) -> Option<PathBuf> {
    worktrees(root)
        .ok()?
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(branch))
        .map(|w| w.path)
}

/// The repository's remotes, in git's order.
pub fn remotes(root: &Path) -> Vec<String> {
    git(root, &["remote"])
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// `origin`, else the first remote; `None` for a repository with none.
pub fn default_remote(root: &Path) -> Option<String> {
    let all = remotes(root);
    if all.iter().any(|r| r == "origin") {
        return Some("origin".into());
    }
    all.into_iter().next()
}

/// Whether a local branch of that name exists.
pub fn branch_exists(root: &Path, branch: &str) -> bool {
    git_ok(
        root,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
}

/// The host a remote's URL reaches, for the request audit: a URL with a
/// scheme (not `file://`) or git's scp form (`host:path`, no `/` before the
/// colon); `None` for a path on this computer.
pub fn remote_host(url: &str) -> Option<String> {
    static SCHEME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9+.-]*://").unwrap());
    static SCP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^/]+:").unwrap());
    if url.starts_with("file:") {
        return None;
    }
    let rest = if SCHEME.is_match(url) {
        url.split_once("://").map(|(_, r)| r)?
    } else if SCP.is_match(url) {
        url
    } else {
        return None;
    };
    let rest = match rest.find(['@', '/']) {
        Some(at) if rest.as_bytes()[at] == b'@' => &rest[at + 1..],
        _ => rest,
    };
    let host = rest.split(['/', ':']).next().unwrap_or("");
    (!host.is_empty()).then(|| host.to_string())
}

/// Counts a fetch from a remote in the request audit, under its host
/// (GitHub for github.com), and not at all for a remote on this computer.
pub fn count_fetch(root: &Path, remote: &str, source: &str) {
    let url = git(root, &["remote", "get-url", remote]).unwrap_or_default();
    if let Some(host) = remote_host(&url) {
        let service = if host == "github.com" || host == "gist.github.com" {
            "GitHub".to_string()
        } else {
            host
        };
        requests::count(&service, "git", source);
    }
}

/// Fetches one branch from a remote with an explicit refspec, so the
/// remote-tracking ref is always written whatever the remote's configured
/// refspec is. Whether the remote has the branch.
pub fn fetch_branch(root: &Path, remote: &str, branch: &str, source: &str) -> bool {
    fetch_branch_answer(root, remote, branch, source) == Fetched::Yes
}

/// What a fetch of one branch found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetched {
    Yes,
    /// The remote answered that it has no such branch.
    NoSuchBranch,
    /// The request failed: the network, the remote's host, its sign-in.
    Failed,
}

/// `fetch_branch`, telling a branch the remote answered it lacks from a
/// request that failed, by git's own words for the first ("couldn't find
/// remote ref"), read in the C locale so a translation can't hide them.
pub fn fetch_branch_answer(root: &Path, remote: &str, branch: &str, source: &str) -> Fetched {
    count_fetch(root, remote, source);
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "fetch",
            remote,
            &format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}"),
        ])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(std::io::stderr())
        .stderr(Stdio::piped())
        .output();
    match out {
        Ok(o) if o.status.success() => Fetched::Yes,
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains("couldn't find remote ref") => {
            Fetched::NoSuchBranch
        }
        _ => Fetched::Failed,
    }
}

/// The commit a new branch starts from: origin's default branch (from
/// `refs/remotes/origin/HEAD`, else main or master) as it is now, fetched
/// first, as `refs/remotes/origin/<name>` (in full, so no local ref named
/// `origin/<name>` stands in for it); the main clone's HEAD only with no origin. A
/// fetch that fails is an error rather than the clone's HEAD, whose unpushed
/// commits would otherwise land with the new branch's work.
pub fn default_start(root: &Path, source: &str) -> Result<String, String> {
    if !remotes(root).iter().any(|r| r == "origin") {
        return git(root, &["rev-parse", "HEAD"]).map_err(|e| e.to_string());
    }
    let fetched = |base: &str| fetch_branch(root, "origin", base, source);
    let named = git(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .ok()
    .map(|n| n.strip_prefix("origin/").unwrap_or(&n).to_string());
    let base = match &named {
        Some(name) => fetched(name).then(|| name.clone()),
        None => ["main", "master"]
            .into_iter()
            .find(|b| fetched(b))
            .map(str::to_string),
    };
    match base {
        Some(base) => Ok(format!("refs/remotes/origin/{base}")),
        None => Err(format!(
            "couldn't fetch origin's {}, which the new branch starts from",
            named.as_deref().unwrap_or("main or master")
        )),
    }
}

/// How long a worktree command waits before each further try at fetching
/// the branch it starts from, in seconds, since a failed fetch is most often a moment's network.
/// `SWITCHBOARD_FETCH_RETRY_MS` sets every wait, for the tests.
pub const FETCH_RETRIES_S: [u64; 2] = [5, 15];

pub fn fetch_waits() -> Vec<std::time::Duration> {
    let given = std::env::var("SWITCHBOARD_FETCH_RETRY_MS")
        .ok()
        .and_then(|v| v.parse().ok());
    FETCH_RETRIES_S
        .iter()
        .map(|s| match given {
            Some(ms) => std::time::Duration::from_millis(ms),
            None => std::time::Duration::from_secs(*s),
        })
        .collect()
}

/// `attempt` until it succeeds, waiting `waits` between tries (one more try
/// than waits), `again` called before each further one; the last error.
pub fn with_retries<T>(
    waits: &[std::time::Duration],
    again: impl Fn(),
    mut attempt: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    let mut waits = waits.iter();
    loop {
        match attempt() {
            Ok(done) => return Ok(done),
            Err(e) => match waits.next() {
                Some(wait) => {
                    std::thread::sleep(*wait);
                    again();
                }
                None => return Err(e),
            },
        }
    }
}

/// The branch origin's `HEAD` names in the clone, without `origin/`.
pub fn origin_head(root: &Path) -> Option<String> {
    let head = git(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .ok()?;
    Some(head.strip_prefix("origin/").unwrap_or(&head).to_string())
}

/// Origin's default branch as last fetched (the landing's `default` alone
/// when it names one, else the branch origin's `HEAD` names alone, as
/// `default_start` fetches it, else main or master), said on stderr with
/// when a fetch last moved it, which is all the ref's reflog knows (a fetch
/// finding it unchanged writes nothing): the ref and those words
/// ("origin/main, last updated 2h ago"); none when the clone has none
/// of them.
pub fn last_fetched(root: &Path, default: Option<&str>) -> Option<(String, String)> {
    // A default the landing names is the only branch to start from: another
    // cached one would bring that branch's commits into the item.
    let names: Vec<String> = match default {
        Some(d) => vec![d.to_string()],
        None => match origin_head(root) {
            Some(head) => vec![head],
            None => vec!["main".to_string(), "master".to_string()],
        },
    };
    let (name, fetched) = names
        .into_iter()
        .map(|n| {
            let r = format!("refs/remotes/origin/{n}");
            (n, r)
        })
        .find(|(_, r)| git_ok(root, &["show-ref", "--verify", "--quiet", r]))?;
    // The ref's reflog says when it was last moved, which a fetch does.
    let at = git(
        root,
        &["log", "-g", "-1", "--date=unix", "--format=%gd", &fetched],
    )
    .ok()
    .and_then(|d| {
        d.rsplit_once("@{")?
            .1
            .strip_suffix('}')?
            .parse::<i64>()
            .ok()
    });
    let when = match at {
        Some(at) => format!(
            ", last updated {}",
            ago(Some(at), util::now_secs(), Said::Ago)
        ),
        None => " as last fetched".to_string(),
    };
    let words = format!("origin/{name}{when}");
    eprintln!("Starting from {words}: couldn't reach origin");
    Some((fetched, words))
}

/// The upstream written by hand rather than with `worktree add --track`:
/// `--track` insists the start point be covered by the remote's fetch
/// refspec, which a single-branch or partial clone's is not.
pub fn set_upstream(root: &Path, branch: &str, remote: &str, remote_branch: &str) {
    git_config(root, &[&format!("branch.{branch}.remote"), remote]);
    git_config(
        root,
        &[
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{remote_branch}"),
        ],
    );
}

// ── What is asked for ───────────────────────────────────────────────────────

// The one reading of a ticket and a PR as someone gives one (a word typed,
// a link pasted, an item's link), which `shape`, `shape-batch`, M-p's work
// box and mission control's menus use too: a ticket's identifier in any
// case, alone; a ticket from any URL's `/issue/`; a PR's URL, alone, with
// a path, query or fragment after its number allowed. Finding one inside
// other text (a branch's leading ticket, a link to shorten in a line) is a
// different question, asked where it is.

/// A ticket's identifier, alone, in any case.
pub static TICKET_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9]*-\d+$").unwrap());
/// A ticket in a URL's `/issue/`, any host.
pub static ISSUE_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/issue/([A-Za-z][A-Za-z0-9]*-\d+)").unwrap());
/// A PR's URL, alone: its owner, name and number.
pub static PR_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:https?://)?(?:www\.)?github\.com/([A-Za-z0-9._-]+)/([A-Za-z0-9._-]+)/pull/(\d+)(?:[/?#].*)?$",
    )
    .unwrap()
});
/// A PR's number, alone, with or without its `#`.
pub static PR_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#?(\d+)$").unwrap());

/// Whether the text is a Linear ticket: its identifier or an issue URL.
pub fn looks_like_ticket(input: &str) -> bool {
    ISSUE_URL.is_match(input) || TICKET_ID.is_match(input)
}

/// The ticket's identifier as written (`abc-123` stays so), from an
/// identifier or an issue URL.
pub fn ticket_from(input: &str) -> Option<String> {
    if let Some(m) = ISSUE_URL.captures(input) {
        return Some(m[1].to_string());
    }
    TICKET_ID.is_match(input).then(|| input.to_string())
}

/// Whether the text is a pull request: its number (`123`, `#123`) or URL.
pub fn looks_like_pr(input: &str) -> bool {
    PR_URL.is_match(input) || PR_NUMBER.is_match(input)
}

/// A pull request's number, and the `owner/name` a URL names.
pub fn pr_from(input: &str) -> Option<(u64, Option<String>)> {
    if let Some(m) = PR_URL.captures(input) {
        return Some((m[3].parse().ok()?, Some(format!("{}/{}", &m[1], &m[2]))));
    }
    let m = PR_NUMBER.captures(input)?;
    Some((m[1].parse().ok()?, None))
}

/// Whether `text` holds `token` bounded on both sides, so ABC-12 doesn't
/// match abc-123: the identifier is a token inside a longer name, not the
/// whole of it. Both lowercased, as the names `wt` and `wtpr` make are.
pub fn mentions(text: &str, token: &str) -> bool {
    let text = text.to_lowercase();
    let token = token.to_lowercase();
    if token.is_empty() {
        return false;
    }
    let bounded =
        |c: Option<char>| c.is_none_or(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit()));
    text.match_indices(&token).any(|(at, _)| {
        bounded(text[..at].chars().next_back()) && bounded(text[at + token.len()..].chars().next())
    })
}

/// What a worktree command was given besides its own flags: `--cd-file
/// <path>` (where the shell function reads the worktree back), `--no-claude`
/// (the function starts Claude itself, after its cd), each value flag's
/// values in order, and the rest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub cd_file: Option<String>,
    pub no_claude: bool,
    pub values: Vec<(String, String)>,
    pub positional: Vec<String>,
    pub help: bool,
}

impl Given {
    /// Reads the arguments. Each value flag in `value_flags` and its value
    /// come out first, wherever they are, so text that reads as a flag
    /// (`--prompt --help`) is only ever its value; then `--cd-file` and its
    /// path, `--no-claude` and `-h`/`--help`. The error names a flag given
    /// no value.
    pub fn parse(args: &[String], value_flags: &[&str]) -> Result<Given, String> {
        let mut given = Given::default();
        let mut rest = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if value_flags.contains(&a.as_str()) {
                let Some(v) = args.get(i + 1) else {
                    return Err(a.clone());
                };
                given.values.push((a.clone(), v.clone()));
                i += 2;
                continue;
            }
            rest.push(a.clone());
            i += 1;
        }
        given.help = rest.iter().any(|a| a == "--help" || a == "-h");
        let mut j = 0;
        while j < rest.len() {
            match rest[j].as_str() {
                "--cd-file" => {
                    let Some(path) = rest.get(j + 1) else {
                        return Err("--cd-file".into());
                    };
                    given.cd_file = Some(path.clone());
                    j += 2;
                    continue;
                }
                "--no-claude" => given.no_claude = true,
                other => given.positional.push(other.to_string()),
            }
            j += 1;
        }
        Ok(given)
    }

    /// Every value given for a flag, in order.
    pub fn all(&self, flag: &str) -> Vec<&str> {
        self.values
            .iter()
            .filter(|(f, _)| f == flag)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// The last value given for a flag.
    pub fn last(&self, flag: &str) -> Option<&str> {
        self.all(flag).last().copied()
    }
}

/// Text made one line, its runs of whitespace one space, as a prompt the
/// shell function reads back as a line of the cd-file.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A word quoted for a POSIX shell.
pub fn shell_quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:@%+,".contains(&b))
    {
        return word.to_string();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// This program as a shell runs it, `'<switchboard>' <name>`: the binary's
/// own path, so the shell function works whether or not `<name>` is linked
/// onto the PATH.
pub fn self_command(name: &str) -> String {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "switchboard".into());
    format!("{} {name}", shell_quote(&exe))
}

/// The program each worktree command's shell function runs.
fn program_of(function: &str) -> &'static str {
    match function {
        "wt" => "worktree-from-ticket",
        "wtb" => "worktree-from-branch",
        "wtpr" => "worktree-from-pr",
        _ => "worktree-resume",
    }
}

/// The shell function `init` writes for `wt`, `wtb`, `wtpr` or `wtr`, one
/// template for all four: it runs the command with `--no-claude`, reads
/// the worktree back from the cd-file (line 1, the path, which comes back
/// through a file rather than stdout since what it starts needs the
/// terminal), cd's into it and starts Claude there. `rc`, not `status`:
/// `status` is a read-only special variable in zsh.
///
/// What differs by command: `wt` passes `WT_PROMPT` and `WT_NOTE` on as
/// `--prompt` and `--note`, takes the rest of the cd-file as Claude's
/// prompt, since an item it carries can run to several lines, and comes
/// with the `claude` function (`claude_function`). `wtb` and `wtpr` start
/// Claude with the settings that function would pass, Switchboard's
/// statusline, asked of `claude-plugin-dirs` as it asks. `wtb` takes
/// the cd-file's second line, `--prompt`'s text, as Claude's prompt.
/// `wtpr` reads exit code 3 as an untrusted PR's worktree, which no shell
/// or Claude goes into, and starts Claude with WTPR_PROMPT when set
/// (mission control's CI view starts /ci-loop this way), else the
/// command's own prompt. `wtr` resumes the worktree's session with
/// `claude-here`, whose session picker needs the terminal.
pub fn shell_function(function: &str) -> String {
    let wt = function == "wt";
    let prompt = function != "wtr";
    // `wtb` and `wtpr` start Claude with the settings `wt`'s `claude`
    // function would add, asked of the same command while the shell's
    // plugin directories, which stay as they are, name the plugin.
    let settings = matches!(function, "wtb" | "wtpr");
    let mut s = format!(
        "{function}() {{\n  local cdfile rc dir{}{}\n",
        if prompt { " prompt" } else { "" },
        if settings {
            " switchboard_settings="
        } else {
            ""
        }
    );
    if wt {
        s.push_str(
            "  local -a extra\n  extra=()\n  [ -n \"${WT_PROMPT:-}\" ] && extra+=(--prompt \"$WT_PROMPT\")\n  [ -n \"${WT_NOTE:-}\" ] && extra+=(--note \"$WT_NOTE\")\n  unset WT_PROMPT WT_NOTE\n",
        );
    }
    s.push_str("  cdfile=$(mktemp) || return 1\n");
    s.push_str(&format!(
        "  {} --no-claude --cd-file \"$cdfile\"{} \"$@\"\n  rc=$?\n",
        self_command(program_of(function)),
        if wt { " \"${extra[@]}\"" } else { "" }
    ));
    if function == "wtpr" {
        s.push_str("  if [ $rc -eq 3 ]; then\n    rm -f \"$cdfile\"\n    return 0\n  fi\n");
    }
    s.push_str(
        "  if [ $rc -ne 0 ]; then\n    rm -f \"$cdfile\"\n    return $rc\n  fi\n  dir=$(sed -n 1p \"$cdfile\")\n",
    );
    if prompt {
        let lines = if wt { "'2,$p'" } else { "2p" };
        s.push_str(&format!("  prompt=$(sed -n {lines} \"$cdfile\")\n"));
    }
    s.push_str(&format!(
        "  rm -f \"$cdfile\"\n  if [ ! -d \"$dir\" ]; then\n    echo \"{function}: expected a worktree directory, got: $dir\" >&2\n    return 1\n  fi\n  cd \"$dir\" || return 1\n"
    ));
    if settings {
        // Claude's arguments in the function's own "$@", which an empty
        // list expands to nothing under `set -u` in any bash.
        s.push_str(&format!(
            "  if [ -n \"${{SWITCHBOARD:-}}\" ]; then\n    switchboard_settings=$({} --with-settings --as-is 2>/dev/null | sed -n 1p) || switchboard_settings=\n  fi\n  set --\n  if [ -n \"$switchboard_settings\" ]; then\n    set -- --settings \"$switchboard_settings\"\n  fi\n",
            self_command("claude-plugin-dirs")
        ));
    }
    s.push_str(&match function {
        "wt" => "  claude \"$prompt\"\n}".to_string(),
        "wtb" => "  if [ -n \"$prompt\" ]; then\n    set -- \"$@\" -- \"$prompt\"\n  fi\n  claude \"$@\"\n}".to_string(),
        "wtpr" => "  if [ -n \"${WTPR_PROMPT:-}\" ]; then set -- \"$@\" \"$WTPR_PROMPT\"\n  elif [ -n \"$prompt\" ]; then set -- \"$@\" \"$prompt\"; fi\n  claude \"$@\"\n}".to_string(),
        _ => format!("  {}\n}}", self_command("claude-here")),
    });
    if wt {
        s.push_str("\n\n");
        s.push_str(&claude_function());
    }
    s
}

/// The `claude` function `wt` comes with, so the Claude it starts, and
/// any other started in its shell, has it: in one
/// of Switchboard's panes, each Claude it starts takes Switchboard's
/// plugin as it should now (`claude-plugin-dirs`), since a shell open
/// from before keeps the value its pane started with, and Switchboard's
/// statusline by `--settings` (`plugin::pane_settings`, asked of the
/// same process), merged into the JSON of a `--settings` it is given (a
/// file's path left as it is), which a managed plugin answering Claude
/// Code's settings first can't pass over. Claude Code's subcommands get
/// no flag. Only Switchboard's entry changes; one process a launch, none
/// outside the workspace.
fn claude_function() -> String {
    format!(
        r#"claude() {{
  if [ -n "${{SWITCHBOARD:-}}" ]; then
    local out settings dirs arg given at=0 i=0 eq= next= sub=
    local -a ask words
    case ${{1:-}} in
      {subcommands}) sub=1 ;;
    esac
    for arg in "$@"; do
      i=$((i + 1))
      if [ -n "$next" ]; then given=$arg; at=$i; break; fi
      case $arg in
        --) break ;;
        --settings) next=1 ;;
        --settings=*) given=${{arg#--settings=}}; at=$i; eq=1; break ;;
      esac
    done
    ask=(--with-settings)
    [ "$at" -gt 0 ] && ask+=(--given "$given")
    if out=$({dirs} "${{ask[@]}}" 2>/dev/null); then
      settings=${{out%%$'\n'*}}
      case $out in
        *$'\n'*) dirs=${{out#*$'\n'}} ;;
        *) dirs= ;;
      esac
      if [ -n "$dirs" ]; then export CLAUDE_CODE_PLUGIN_DIRS="$dirs"; else unset CLAUDE_CODE_PLUGIN_DIRS; fi
      [ -n "$sub" ] && settings=
      if [ -n "$settings" ] && [ "$at" -eq 0 ]; then
        command claude --settings "$settings" "$@"
        return
      fi
      if [ -n "$settings" ]; then
        words=()
        i=0
        for arg in "$@"; do
          i=$((i + 1))
          if [ "$i" -ne "$at" ]; then words+=("$arg")
          elif [ -n "$eq" ]; then words+=("--settings=$settings")
          else words+=("$settings"); fi
        done
        command claude "${{words[@]}}"
        return
      fi
    fi
  fi
  command claude "$@"
}}"#,
        dirs = self_command("claude-plugin-dirs"),
        subcommands = crate::setup::plugin::CLAUDE_SUBCOMMANDS.join("|"),
    )
}

/// For `<command> init <zsh|bash>`, the one handler every worktree command
/// shares: prints `function`'s shell function and gives the exit code, or
/// fails for any other shell; `None` when the arguments aren't an `init`.
pub fn init_shell(args: &[String], function: &str) -> Option<ExitCode> {
    if args.first().map(String::as_str) != Some("init") {
        return None;
    }
    Some(match args.get(1).map(String::as_str) {
        Some("zsh" | "bash") => {
            println!("{}", shell_function(function));
            ExitCode::SUCCESS
        }
        _ => fail(&format!(
            "init requires a shell: {} init <zsh|bash>",
            program_of(function)
        )),
    })
}

/// The shell a tab that starts work runs: yours (`$SHELL`) when it is zsh
/// or bash, which the functions `init` writes are for; else zsh or bash,
/// whichever is there.
pub fn work_shell() -> String {
    let yours = std::env::var("SHELL").unwrap_or_default();
    let name = Path::new(&yours)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if matches!(name.as_str(), "zsh" | "bash") {
        return yours;
    }
    ["zsh", "bash"]
        .iter()
        .find_map(|s| util::which(s))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bash".into())
}

/// A new tab's command that runs `script` with `args` (its `"$@"`) in an
/// interactive shell, which reads your rc for the PATH Claude is on, and
/// stays a shell when it ends, in whatever directory it left the shell in:
/// a worktree's, after `wt`. The arguments are words of their own, never
/// read as shell, so a ticket or an idea can hold anything. tmux's version
/// typed `wt <ticket>` into the new tab's shell, which raced the shell's
/// start and lost its Enter when the prompt wasn't ready (shape-batch's
/// comment); a command has nothing to race.
pub fn tab_command(script: &str, name: &str, args: &[String]) -> Vec<String> {
    let shell = work_shell();
    let line = format!("{script}; exec {} -i", shell_quote(&shell));
    let mut command = vec![shell, "-i".into(), "-c".into(), line, name.to_string()];
    command.extend(args.iter().cloned());
    command
}

/// `command` (a program and its arguments, as `new-tab`, `split` and
/// `respawn-pane` are given one) started through an interactive shell, which
/// reads your rc for the PATH: the server keeps the environment it started
/// with, whose PATH may lack `~/.local/bin` or your Node, and Claude's hooks
/// need both. The stand-ins for cargo, npm and pnpm go first on that PATH
/// again, since a program named here has no session-start hook to put them
/// back. The shell gives way to the program (`exec`), so the pane runs the
/// program itself and closes when it ends; one the PATH lacks leaves the
/// shell there under its error, so a mistyped `respawn-pane` doesn't close
/// the pane. A command that is an interactive shell already
/// (`tab_command`'s) is left as it is: it reads your rc itself, and
/// `opens_work` reads its words.
pub fn through_shell(command: Vec<String>) -> Vec<String> {
    let reads_your_rc = matches!(
        command.as_slice(),
        [shell, i, c, ..]
            if i == "-i"
                && c == "-c"
                && crate::mux::persist::is_shell(crate::mux::persist::program_name(shell))
    );
    if reads_your_rc {
        return command;
    }
    let shell = work_shell();
    // The program's file is looked up and run by its path, since zsh's
    // `exec` would take a function (`init`'s `claude`) or a builtin
    // (`log`) of its name first. The words are run as they are only when
    // there is no file: an interactive bash goes on past an `exec` that
    // fails, and mustn't run the arguments as a command.
    let file_of = if shell.ends_with("bash") {
        "type -P"
    } else {
        "whence -p"
    };
    let line = format!(
        "PATH={}:\"$PATH\"; \
         if sb_file=$({file_of} -- \"$1\"); then shift; exec \"$sb_file\" \"$@\"; \
         else \"$@\"; fi; exec {} -i",
        shell_quote(&crate::cmd::slot::bin_dir().to_string_lossy()),
        shell_quote(&shell)
    );
    let name = shell.clone();
    let mut words = vec![shell, "-i".into(), "-c".into(), line, name];
    words.extend(command);
    words
}

/// A new tab's command that defines a worktree command's shell function
/// from its `init` (`wt` from `worktree-from-ticket`), so it is there
/// whether or not your rc defines it, and runs it with `args`.
pub fn tab_running(program: &str, function: &str, args: &[String]) -> Vec<String> {
    let shell = work_shell();
    let kind = if shell.ends_with("bash") {
        "bash"
    } else {
        "zsh"
    };
    let script = format!(
        "eval \"$({} init {kind})\"; {function} \"$@\"",
        self_command(program)
    );
    tab_command(&script, function, args)
}

/// A new tab's command that starts Claude with `args`: as `claude` in
/// its shell, so a `claude` function of your own still starts it, with
/// Switchboard's statusline by `--settings` while it is wanted
/// (`plugin::statusline_wanted`), since a managed plugin answering Claude
/// Code's settings first can pass the plugin's hook over.
pub fn claude_tab(args: &[String]) -> Vec<String> {
    let args = crate::setup::plugin::settings_args(
        args.to_vec(),
        crate::setup::plugin::statusline_wanted(),
    );
    tab_command("claude \"$@\"", "claude", &args)
}

/// `claude_tab`, its Claude waiting for claude.ai's connectors before its
/// first turn (`MCP_CONNECTION_NONBLOCKING=false`), for a handoff whose
/// prompt reads through one. The variable is set on that command alone,
/// so the shell the tab is left at when Claude exits never has it.
pub fn claude_tab_waiting_for_connectors(args: &[String]) -> Vec<String> {
    let args = crate::setup::plugin::settings_args(
        args.to_vec(),
        crate::setup::plugin::statusline_wanted(),
    );
    tab_command(
        "MCP_CONNECTION_NONBLOCKING=false claude \"$@\"",
        "claude",
        &args,
    )
}

/// Whether a tab's command, as `tab_running` builds it, opens a worktree's
/// work in it (`wt` or `wtb`, not `wtpr`'s review of someone else's
/// PR), so the tab takes Settings' `land_without_asking` as it opens.
/// A leading `env NAME=value...` (a note's item, `WT_NOTE`) is passed over.
pub fn opens_work(command: &[String]) -> bool {
    let command = match command {
        [env, rest @ ..] if env == "env" => {
            let set = rest.iter().take_while(|w| w.contains('=')).count();
            &rest[set..]
        }
        _ => command,
    };
    match command {
        [_, i, c, line, function, ..] => {
            i == "-i"
                && c == "-c"
                && ["wt", "wtb"].contains(&function.as_str())
                && line.contains(" init ")
                && line.contains(&format!("; {function} \"$@\";"))
        }
        _ => false,
    }
}

/// Says what went wrong as every worktree command does, `Error: ...`, and
/// gives the exit code 1.
pub fn fail(message: &str) -> ExitCode {
    eprintln!("Error: {message}");
    ExitCode::from(1)
}

/// The tab this runs in takes up a worktree's work, so a landing left there
/// before (`@tab_landed`) no longer files it under Merged. Outside a
/// Switchboard pane it does nothing.
fn take_up_work() {
    if crate::mux::socket::in_pane() {
        let _ = crate::mux::socket::ask(&["set", "-u", crate::sidebar::model::LANDED]);
    }
}

/// Writes the cd-file the shell function reads back, which then starts
/// Claude in the worktree itself, so the tab takes up its work here.
pub fn write_cd_file(path: &str, contents: &str) -> Result<()> {
    take_up_work();
    fs::write(path, contents).map_err(|e| anyhow!("couldn't write {path}: {e}"))
}

/// Starts `program` (Claude, or `claude-here`) in the worktree with these
/// arguments, the terminal its own, and gives its exit code; one that isn't
/// on the PATH is said, with where the worktree is, and is no failure. The
/// tab it runs in takes up this work (`take_up_work`).
pub fn run_in(program: &str, args: &[String], dir: &Path) -> ExitCode {
    take_up_work();
    match Command::new(program).args(args).current_dir(dir).status() {
        Ok(status) => match status.code() {
            Some(0) | None => ExitCode::SUCCESS,
            Some(code) => ExitCode::from(code.clamp(1, 255) as u8),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "\n{program} not found on PATH. The worktree is ready at:\n  {}",
                dir.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => fail(&format!("couldn't start {program}: {e}")),
    }
}

/// Asks for one of `count` numbered choices on a line of stdin, the prompt
/// on stderr: Enter alone, or stdin closed, is the first; anything else is
/// asked again. Gives its index. Numbered rather than a raw-mode picker,
/// since the cases it is for (two worktrees or tabs matching) are rare.
pub fn choose_numbered(prompt: &str, count: usize) -> usize {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
        let Some(Ok(answer)) = lines.next() else {
            return 0;
        };
        let answer = answer.trim();
        if answer.is_empty() {
            return 0;
        }
        match answer.parse::<usize>() {
            Ok(n) if (1..=count).contains(&n) => return n - 1,
            _ => eprintln!("enter a number between 1 and {count}"),
        }
    }
}

// ── Pull requests ───────────────────────────────────────────────────────────

/// A pull request as `gh pr view --json` gave the worktree commands it:
/// enough to check out its branch (a fork's included), to say whose it is
/// and how big, and, for codex-review, its description and base.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrDetails {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub url: String,
    /// "OPEN", "MERGED" or "CLOSED".
    pub state: String,
    pub author: Option<String>,
    pub base_ref_name: String,
    pub head_ref_name: String,
    /// The fork's (or this repository's) name, `None` when the fork is gone.
    pub head_repository: Option<String>,
    pub head_owner: Option<String>,
    pub is_cross_repository: bool,
    pub maintainer_can_modify: bool,
    /// When the author's GitHub account was made (RFC 3339), when it is a
    /// person's: how long they have been on GitHub, for someone else's PR.
    pub author_since: Option<String>,
    /// Its size: the files it changes, and the lines it adds and takes out.
    pub changed_files: u64,
    pub additions: u64,
    pub deletions: u64,
}

const PR_DETAILS: &str = "query($owner: String!, $name: String!, $number: Int!) { \
     repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
     number title body url state author { login ... on User { createdAt } } \
     baseRefName headRefName headRepository { name } headRepositoryOwner { login } \
     isCrossRepository maintainerCanModify changedFiles additions deletions } } }";

/// A pull request's details, or `None` when the repository has no such PR.
pub async fn pr_details(repo: &Repo, number: u64, source: &str) -> Result<Option<PrDetails>> {
    let result = github::graphql(
        PR_DETAILS,
        json!({ "owner": repo.owner, "name": repo.name, "number": number }),
        source,
    )
    .await;
    let data = match result {
        Ok(data) => data,
        // A number with no PR is GitHub's NOT_FOUND on the pullRequest
        // field: an answer, not a failure (github::pr_by_number).
        Err(e)
            if crate::net::kind_of(&e) == Some(&crate::net::ErrorKind::NotFound)
                && e.to_string().contains("PullRequest") =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    Ok(data
        .pointer("/repository/pullRequest")
        .filter(|pr| pr.is_object())
        .map(pr_details_from))
}

/// The details out of GitHub's `pullRequest`.
pub fn pr_details_from(pr: &Value) -> PrDetails {
    let text = |path: &str| {
        pr.pointer(path)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let some = |path: &str| {
        pr.pointer(path)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    PrDetails {
        number: pr.get("number").and_then(Value::as_u64).unwrap_or(0),
        title: text("/title"),
        body: text("/body"),
        url: text("/url"),
        state: text("/state"),
        author: some("/author/login"),
        base_ref_name: text("/baseRefName"),
        head_ref_name: text("/headRefName"),
        head_repository: some("/headRepository/name"),
        head_owner: some("/headRepositoryOwner/login"),
        is_cross_repository: pr
            .get("isCrossRepository")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        maintainer_can_modify: pr
            .get("maintainerCanModify")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        author_since: some("/author/createdAt"),
        changed_files: pr.get("changedFiles").and_then(Value::as_u64).unwrap_or(0),
        additions: pr.get("additions").and_then(Value::as_u64).unwrap_or(0),
        deletions: pr.get("deletions").and_then(Value::as_u64).unwrap_or(0),
    }
}

/// Who the GitHub token belongs to, or `None` when it can't be told.
pub async fn viewer_login(source: &str) -> Option<String> {
    let data = github::graphql("query { viewer { login } }", json!({}), source)
        .await
        .ok()?;
    data.pointer("/viewer/login")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The `owner/name` a remote URL points at on GitHub, lowercased, or `None`.
pub fn github_slug(url: &str) -> Option<String> {
    github::parse_remote(url).map(|r| format!("{}/{}", r.owner, r.name).to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_running_a_worktree_command_opens_work_but_a_prs_review() {
        let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (program, function) in [
            ("worktree-from-ticket", "wt"),
            ("worktree-from-branch", "wtb"),
        ] {
            assert!(
                opens_work(&tab_running(program, function, &words(&["x"]))),
                "{function}"
            );
        }
        assert!(!opens_work(&tab_running(
            "worktree-from-pr",
            "wtpr",
            &words(&["x"])
        )));
        let mut item = words(&["env", "WT_NOTE=Today"]);
        item.extend(tab_running(
            "worktree-from-ticket",
            "wt",
            &words(&["--item", "3"]),
        ));
        assert!(
            opens_work(&item),
            "a note's item, its note in the environment"
        );
        assert!(!opens_work(&tab_command("echo hi", "wt", &[])));
        assert!(!opens_work(&words(&["claude", "--resume", "s"])));
    }

    #[test]
    fn a_named_program_starts_through_your_shell_its_words_kept() {
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let named = words(&["claude", "an \"idea\" and $(dollars)"]);
        let through = through_shell(named.clone());
        assert_eq!(through[1..3], words(&["-i", "-c"]));
        assert!(!through[3].contains("idea"), "{}", through[3]);
        assert!(
            through[3].contains("else \"$@\"; fi; exec "),
            "{}",
            through[3]
        );
        assert_eq!(through[5..], named);
        // A shell that reads your rc already isn't put in another.
        let wt = tab_running("worktree-from-ticket", "wt", &words(&["x"]));
        assert_eq!(through_shell(wt.clone()), wt);
        assert!(opens_work(&through_shell(wt)));
    }

    #[test]
    fn the_worktree_list_is_read_record_by_record() {
        let porcelain = "worktree /r\nHEAD abc\nbranch refs/heads/main\n\nworktree /r/.claude/worktrees/x\nHEAD def\ndetached\n\nworktree /gone\nHEAD 123\nbranch refs/heads/old\nprunable gitdir file points to non-existent location\n";
        let all = parse_worktrees(porcelain);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].branch.as_deref(), Some("main"));
        assert!(all[1].detached && all[1].branch.is_none());
        assert!(all[2].prunable);
    }

    #[test]
    fn hosts_of_remotes_for_the_audit() {
        assert_eq!(
            remote_host("git@github.com:o/r.git").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            remote_host("https://x:y@gitlab.com/o/r").as_deref(),
            Some("gitlab.com")
        );
        assert_eq!(
            remote_host("ssh://git@host.example:22/o/r").as_deref(),
            Some("host.example")
        );
        assert_eq!(remote_host("/tmp/origin.git"), None);
        assert_eq!(remote_host("file:///tmp/origin.git"), None);
    }

    #[test]
    fn tickets_and_prs_as_written() {
        assert_eq!(ticket_from("abc-12").as_deref(), Some("abc-12"));
        assert_eq!(
            ticket_from("https://linear.app/w/issue/ENG-5/title").as_deref(),
            Some("ENG-5")
        );
        assert_eq!(ticket_from("eng 5"), None);
        assert_eq!(pr_from("#12"), Some((12, None)));
        assert_eq!(
            pr_from("https://github.com/o/r/pull/7/files"),
            Some((7, Some("o/r".into())))
        );
        assert!(!looks_like_pr("12a"));
    }

    #[test]
    fn every_reader_of_a_ticket_or_pr_takes_the_same_inputs() {
        use crate::cmd::{shape, shape_batch};
        use crate::work::serve;
        let linear = "https://linear.app/w/issue/ENG-5/title";
        let elsewhere = "https://example.com/x/issue/ENG-5";
        let pr = "https://github.com/o/r/pull/7";
        // Each input, the ticket it names and whether it is a PR's URL.
        let table: &[(&str, Option<&str>, bool)] = &[
            ("ABC-12", Some("ABC-12"), false),
            ("abc-12", Some("abc-12"), false),
            ("abc-12 and more", None, false),
            (linear, Some("ENG-5"), false),
            (elsewhere, Some("ENG-5"), false),
            (pr, None, true),
            ("https://github.com/o/r/pull/7/files", None, true),
            ("https://github.com/o/r/pull/7?x=1", None, true),
            ("https://github.com/o/r/pull/7#c", None, true),
            ("https://github.com/o/r/issues/7", None, false),
            ("see https://github.com/o/r/pull/7", None, false),
        ];
        for &(input, ticket, is_pr) in table {
            assert_eq!(
                ticket_from(input).as_deref(),
                ticket,
                "ticket_from {input:?}"
            );
            assert_eq!(looks_like_ticket(input), ticket.is_some(), "{input:?}");
            assert_eq!(
                shape::ticket_in(input).as_deref(),
                ticket,
                "shape {input:?}"
            );
            if !input.contains(' ') {
                let batch = shape_batch::items_from(&format!("{input} ABC-1"));
                assert_eq!(batch.len() == 2, ticket.is_some(), "shape-batch {input:?}");
            }
            assert_eq!(PR_URL.is_match(input), is_pr, "PR_URL {input:?}");
            assert_eq!(pr_from(input).is_some_and(|(_, r)| r.is_some()), is_pr);
            assert_eq!(
                matches!(serve::parse_pr(input), Some(serve::PrAsked::Url(..))),
                is_pr,
                "the work box {input:?}"
            );
        }
        assert_eq!(pr_from(pr), Some((7, Some("o/r".into()))));
    }

    #[test]
    fn mentions_are_bounded_on_both_sides() {
        assert!(mentions("abc-12-fix", "abc-12"));
        assert!(mentions("pr-7-feat", "pr-7"));
        assert!(!mentions("abc-123-fix", "abc-12"));
        assert!(!mentions("xabc-12", "abc-12"));
        assert!(mentions("ABC-12", "abc-12"));
    }

    #[test]
    fn flags_with_values_come_out_first() {
        let args: Vec<String> = [
            "--prompt",
            "--help",
            "--cd-file",
            "/f",
            "ABC-1",
            "--no-claude",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let g = Given::parse(&args, &["--prompt"]).unwrap();
        assert_eq!(g.all("--prompt"), vec!["--help"]);
        assert!(!g.help);
        assert_eq!(g.cd_file.as_deref(), Some("/f"));
        assert!(g.no_claude);
        assert_eq!(g.positional, vec!["ABC-1".to_string()]);
        assert_eq!(
            Given::parse(&["--prompt".into()], &["--prompt"]),
            Err("--prompt".into())
        );
    }

    #[test]
    fn words_are_quoted_for_the_shell() {
        assert_eq!(shell_quote("/usr/bin/x"), "/usr/bin/x");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn slugs_are_lowercase_words_joined_by_hyphens() {
        assert_eq!(slugify("  Fix the Thing: now!  "), "fix-the-thing-now");
        assert_eq!(slugify("a -- b"), "a-b");
        assert_eq!(slugify("-Café-"), "caf");
    }
}
