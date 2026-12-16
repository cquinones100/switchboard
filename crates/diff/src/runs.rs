//! What the change does when it runs: one to three commands run on the
//! branch and on its merge base by the tab's Claude (the `behavior-diff`
//! skill, which the Story view's menu sends), read for the chapter "When it
//! runs" (app/runs.rs) and the story's Markdown.
//!
//! The skill writes each side's output and images into the folder
//! `switchboard diff-story --behavior-dir` prints, then `runs.json`, last,
//! so it is whole once it is there. Each time, its files get names of their
//! own (`Of::prefix`), so running again writes over nothing the last
//! `runs.json` names, which stays as it was until it is replaced. The folder is named by the story's key
//! under one of the checkout's branch (`folder`): the key changes with each
//! commit, and the chapter stays, out of date, until the commands run again.
//!
//! Everything in the folder is another program's words: a file is taken
//! only by a plain name inside the folder, an output only so long, its
//! colors and control characters taken out before any of it is drawn.

use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffTag, capture_diff_slices, group_diff_ops};

use crate::sides::CONTEXT;
use crate::story::{HunkLine, said_at, short_commit};
use crate::{tell, util};

/// The file that names the runs, beside their outputs and images.
pub const FILE: &str = "runs.json";
/// What the runs are to be of, which `--behavior-dir` writes for the skill.
pub const CHANGE: &str = "change.json";
/// The chapter's name.
pub const TITLE: &str = "When it runs";

/// The most of one output that is read, and the most of its lines.
const MOST_BYTES: usize = 256 * 1024;
const MOST_LINES: usize = 2000;
/// The most lines of one run's output drawn; the rest are counted.
const MOST_SHOWN: usize = 400;
/// The most runs read, past what the skill is told to choose.
const MOST_RUNS: usize = 10;

/// What the runs are of: HEAD, the merge base and whether the worktree held
/// edits not committed, as the skill copies it into `runs.json`, and where
/// the merge base is to be checked out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Of {
    pub commit: String,
    pub base: String,
    pub uncommitted: bool,
    pub base_worktree: PathBuf,
    /// What this time's files are to be named after.
    pub prefix: String,
}

/// `runs.json` as the skill writes it.
#[derive(Deserialize)]
struct Written {
    commit: String,
    base: String,
    uncommitted: bool,
    runs: Vec<WrittenRun>,
}

#[derive(Deserialize)]
struct WrittenRun {
    command: String,
    #[serde(default)]
    why: String,
    before: Option<WrittenSide>,
    after: Option<WrittenSide>,
    #[serde(default)]
    images: Vec<WrittenPair>,
}

#[derive(Deserialize)]
struct WrittenSide {
    status: Option<i64>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct WrittenPair {
    name: String,
    before: Option<String>,
    after: Option<String>,
}

/// The runs of a change, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runs {
    /// When they were written, in milliseconds since the epoch.
    pub at: i64,
    pub commit: String,
    pub base: String,
    pub uncommitted: bool,
    /// The change's merge base, where it is now another than theirs (a PR
    /// opened onto another branch moves it with no new commit).
    pub base_now: Option<String>,
    pub runs: Vec<Run>,
}

/// One command, run on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub command: String,
    pub why: String,
    pub before: Status,
    pub after: Status,
    pub output: Output,
    pub images: Vec<Pair>,
}

/// How a command ended on one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Exit(i64),
    /// It never ended by itself (stopped, or not run there).
    Unfinished,
}

impl Status {
    pub fn words(self) -> String {
        match self {
            Status::Exit(n) => format!("exit {n}"),
            Status::Unfinished => "didn't finish".into(),
        }
    }
}

/// What a command printed, its two sides diffed by line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Nothing on either side.
    Silent,
    /// The same lines on both, this many.
    Same(usize),
    /// The same as far as either side was read, so many lines.
    SameSoFar(usize),
    /// Each part that changed with the lines around it, how many more lines
    /// there were than are kept here, and whether the outputs go on past
    /// what was read of them.
    Differs {
        hunks: Vec<Vec<HunkLine>>,
        more: usize,
        cut: bool,
    },
}

/// An image a command made, on the side or sides that made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub name: String,
    pub before: Option<PathBuf>,
    pub after: Option<PathBuf>,
}

/// The folder holding the runs of the branch checked out in `top`, one
/// folder in it for each story key they were run for.
pub fn folder(top: &Path, branch: Option<&str>) -> PathBuf {
    let of = format!("{}\n{}", top.display(), branch.unwrap_or(""));
    let name: String = crate::sha256(of.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    tell::story_dir().join("behavior").join(name)
}

/// The `runs.json` in `folder` to show at `head`: the newest run at that
/// commit, one against `base` before any other, else the newest of all, one
/// that can't be read (being mended) only where no other can.
pub fn file_in(folder: &Path, head: &str, base: &str) -> Option<(PathBuf, SystemTime)> {
    let mut found: Vec<(PathBuf, SystemTime)> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|dir| dir.path().join(FILE))
        .filter_map(|file| {
            let at = std::fs::metadata(&file).ok()?.modified().ok()?;
            Some((file, at))
        })
        .collect();
    found.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let of: Vec<Option<(String, String)>> = found.iter().map(|(file, _)| whole(file)).collect();
    let first = |fits: &dyn Fn(&(String, String)) -> bool| {
        of.iter().position(|of| of.as_ref().is_some_and(fits))
    };
    let at_head = first(&|(commit, against)| commit == head && against == base)
        .or_else(|| first(&|(commit, _)| commit == head))
        .or_else(|| first(&|_| true))
        .unwrap_or(0);
    (at_head < found.len()).then(|| found.swap_remove(at_head))
}

/// The commit a `runs.json` is of and its merge base, where it and every output it names are
/// there to read.
fn whole(file: &Path) -> Option<(String, String)> {
    let text = util::read_text(file)?;
    let written = serde_json::from_str::<Written>(&text).ok()?;
    let dir = file.parent()?;
    let there = |name: &String| inside(dir, name).is_ok_and(|f| f.is_file());
    let whole = !written.runs.is_empty()
        && written.runs.iter().all(|run| {
            let sides = [&run.before, &run.after].into_iter().flatten();
            let images = run.images.iter().flat_map(|p| [&p.before, &p.after]);
            sides.filter_map(|s| s.text.as_ref()).all(there)
                && images.flatten().all(|name| inside(dir, name).is_ok())
        });
    whole.then_some((written.commit, written.base))
}

/// The runs to show at `head` against `base`, read whole, or why they can't be.
pub fn read_at(folder: &Path, head: &str, base: &str) -> Option<Result<Runs, String>> {
    file_in(folder, head, base).map(|(file, at)| Ok(read(&file, at)?.against(base)))
}

/// A `runs.json` and the outputs it names.
pub fn read(file: &Path, at: SystemTime) -> Result<Runs, String> {
    let text = util::read_text(file).ok_or("it can't be read")?;
    let written: Written = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if written.runs.is_empty() {
        return Err("it names no runs".into());
    }
    let dir = file.parent().unwrap_or(Path::new(""));
    let runs = written
        .runs
        .into_iter()
        .take(MOST_RUNS)
        .map(|run| read_run(dir, run))
        .collect::<Result<_, _>>()?;
    Ok(Runs {
        at: at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64),
        commit: plain(&written.commit),
        base: plain(&written.base),
        uncommitted: written.uncommitted,
        base_now: None,
        runs,
    })
}

fn read_run(dir: &Path, run: WrittenRun) -> Result<Run, String> {
    let status = |side: &Option<WrittenSide>| {
        side.as_ref()
            .and_then(|s| s.status)
            .map_or(Status::Unfinished, Status::Exit)
    };
    let lines = |side: &Option<WrittenSide>| match side.as_ref().and_then(|s| s.text.as_ref()) {
        Some(name) => read_lines(&inside(dir, name)?),
        None => Ok((Vec::new(), false)),
    };
    let (before, before_cut) = lines(&run.before)?;
    let (after, after_cut) = lines(&run.after)?;
    let output = diffed(&before, &after, before_cut || after_cut);
    let image = |name: &Option<String>| match name {
        Some(name) => inside(dir, name).map(|file| file.is_file().then_some(file)),
        None => Ok(None),
    };
    let images = run
        .images
        .iter()
        .map(|pair| {
            Ok(Pair {
                name: plain(&pair.name),
                before: image(&pair.before)?,
                after: image(&pair.after)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Run {
        command: plain(&run.command),
        why: plain(&run.why),
        before: status(&run.before),
        after: status(&run.after),
        output,
        // One neither side has on disk has nothing to show.
        images: images
            .into_iter()
            .filter(|p| p.before.is_some() || p.after.is_some())
            .collect(),
    })
}

/// `name` as a file of `dir`, refused unless it is one name alone.
fn inside(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let mut parts = Path::new(name).components();
    let one_name =
        matches!((parts.next(), parts.next()), (Some(Component::Normal(n)), None) if n == name);
    let file = dir.join(name);
    let is_a_link = std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_symlink());
    if one_name && !is_a_link {
        Ok(file)
    } else {
        Err(format!("{name:?} isn't a file of its folder"))
    }
}

/// An output's lines, cleaned (`clean`), up to the most that is read, and
/// whether that cut it.
fn read_lines(file: &Path) -> Result<(Vec<String>, bool), String> {
    use std::io::Read;
    let name = || file.file_name().unwrap_or_default().to_string_lossy();
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(MOST_BYTES as u64).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", name()))?;
    let text = clean(&String::from_utf8_lossy(&bytes));
    let lines = text.lines().take(MOST_LINES).map(str::to_string).collect();
    let cut = bytes.len() == MOST_BYTES || text.lines().nth(MOST_LINES).is_some();
    Ok((lines, cut))
}

/// A terminal's text as lines to read: escape sequences and control
/// characters out, and of a line drawn over itself (a progress bar) only
/// what it ended as.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut line_start = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // A sequence ends at its first letter or symbol past `?`.
                Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                // A title or a link ends at a bell, or at ESC and `\`.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                // A character set's own name follows it.
                Some('(' | ')') => {
                    chars.next();
                }
                _ => {}
            },
            '\r' if chars.peek().is_some_and(|&c| c != '\n' && c != '\r') => {
                out.truncate(line_start);
            }
            '\n' => {
                out.push(c);
                line_start = out.len();
            }
            '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// `text` on one line, with nothing a terminal would act on.
fn plain(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Two outputs diffed by line, `cut` where one goes on past what was read.
fn diffed(before: &[String], after: &[String], cut: bool) -> Output {
    if before == after {
        return match before.len() {
            n if cut => Output::SameSoFar(n),
            0 => Output::Silent,
            n => Output::Same(n),
        };
    }
    let ops = capture_diff_slices(Algorithm::Myers, before, after);
    let (mut shown, mut more) = (0, 0);
    let mut hunks = Vec::new();
    for group in group_diff_ops(ops, CONTEXT) {
        let mut hunk: Vec<HunkLine> = Vec::new();
        for op in group {
            let (old, new) = (op.old_range(), op.new_range());
            if op.tag() == DiffTag::Equal {
                hunk.extend(
                    old.zip(new)
                        .map(|(o, n)| (' ', after[n].clone(), Some(o + 1), Some(n + 1))),
                );
                continue;
            }
            hunk.extend(old.map(|o| ('-', before[o].clone(), Some(o + 1), None)));
            hunk.extend(new.map(|n| ('+', after[n].clone(), None, Some(n + 1))));
        }
        let room = MOST_SHOWN - shown;
        more += hunk.len().saturating_sub(room);
        hunk.truncate(room);
        shown += hunk.len();
        if !hunk.is_empty() {
            hunks.push(hunk);
        }
    }
    Output::Differs { hunks, more, cut }
}

impl Runs {
    /// These, for a change from `base` ("" while it isn't known).
    pub fn against(mut self, base: &str) -> Runs {
        self.base_now = (!base.is_empty() && self.base != base).then(|| base.to_string());
        self
    }

    /// What makes them out of date with the branch at `head`: it moved on
    /// from the commit they were run on, or its merge base is another.
    pub fn out_of_date(&self, head: &str) -> Option<String> {
        let words = if !head.is_empty() && self.commit != head {
            format!(
                "run on {}, the branch is now at {}",
                short_commit(&self.commit),
                short_commit(head)
            )
        } else {
            format!(
                "run against {}, the merge base is now {}",
                short_commit(&self.base),
                short_commit(self.base_now.as_ref()?)
            )
        };
        Some(format!("Out of date: {words}"))
    }

    /// When and on what they were run, for the line under the title; what
    /// makes them less than the branch as it is now is said apart.
    pub fn provenance(&self) -> String {
        format!(
            "Run at {}: before on {}, the merge base; after on {}",
            said_at(self.at),
            short_commit(&self.base),
            short_commit(&self.commit)
        )
    }

    /// As they leave the computer (the story's Markdown and its page): none
    /// run with edits not committed, which nothing of the story carries.
    pub fn to_share(&self) -> Option<&Runs> {
        (!self.uncommitted).then_some(self)
    }

    /// The chapter as Markdown, at `head`.
    pub fn markdown(&self, head: &str) -> Vec<String> {
        let mut out = vec![format!("## {TITLE}"), String::new()];
        if let Some(words) = self.out_of_date(head) {
            out.extend([format!("{words}."), String::new()]);
        }
        out.extend([format!("{}.", self.provenance()), String::new()]);
        for run in &self.runs {
            out.push(format!("### {}", code(&run.command)));
            out.push(String::new());
            if !run.why.is_empty() {
                out.extend([run.why.clone(), String::new()]);
            }
            out.push(format!(
                "Before: {}. After: {}. {}",
                run.before.words(),
                run.after.words(),
                run.output.words().unwrap_or_default()
            ));
            out.push(String::new());
            if let Output::Differs { hunks, more, .. } = &run.output {
                let lines: Vec<String> = hunks
                    .iter()
                    .enumerate()
                    .flat_map(|(i, hunk)| {
                        let apart = (i > 0).then(|| "…".to_string());
                        apart
                            .into_iter()
                            .chain(hunk.iter().map(|(mark, text, ..)| format!("{mark}{text}")))
                    })
                    .chain((*more > 0).then(|| format!("… {more} more lines")))
                    .collect();
                let fence = fence_for(&lines);
                out.push(format!("{fence}diff"));
                out.extend(lines);
                out.extend([fence, String::new()]);
            }
            for pair in &run.images {
                let side = |file: &Option<PathBuf>| {
                    let name = file.as_deref().and_then(Path::file_name);
                    name.map_or("none".into(), |n| code(&n.to_string_lossy()))
                };
                out.push(format!(
                    "- {}: before {}, after {}",
                    pair.name,
                    side(&pair.before),
                    side(&pair.after)
                ));
            }
            if !run.images.is_empty() {
                out.push(String::new());
            }
        }
        out
    }
}

impl Output {
    /// What is said of it: in place of a diff, where there is none to draw,
    /// or over one of only a part.
    pub fn words(&self) -> Option<String> {
        match self {
            Output::Silent => Some("It printed nothing on either side.".into()),
            Output::Same(1) => Some("The same output on both sides, 1 line.".into()),
            Output::Same(n) => Some(format!("The same output on both sides, {n} lines.")),
            Output::SameSoFar(n) => Some(format!(
                "The first {n} lines are the same on both sides; the rest isn't compared."
            )),
            Output::Differs { cut: true, .. } => Some(format!(
                "The outputs are compared only in their first {MOST_LINES} lines or less."
            )),
            Output::Differs { .. } => None,
        }
    }
}

/// `text` as a Markdown code span, whatever backticks it holds.
fn code(text: &str) -> String {
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

/// A fence longer than any run of backticks in `lines`.
fn fence_for(lines: &[String]) -> String {
    let longest = lines
        .iter()
        .flat_map(|l| l.split(|c| c != '`').map(str::len))
        .max()
        .unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

/// Makes the folder for the runs of the story under `key` ready, with what
/// they are `of` in it, and takes out the branch's older ones, keeping the
/// newest that has runs, which the chapter shows until these are there, and
/// any made ready within the day, whose runs may still be going.
/// Files an earlier time left that the runs there don't name go once they
/// are a day old, past any run still being made.
pub fn prepare(folder: &Path, key: &str, of: &Of) -> std::io::Result<PathBuf> {
    let dir = folder.join(key);
    std::fs::create_dir_all(&dir)?;
    let shown = file_in(folder, &of.commit, &of.base)
        .and_then(|(file, _)| Some(file.parent()?.to_path_buf()));
    for old in std::fs::read_dir(folder)?.flatten().map(|d| d.path()) {
        let may_be_going = old.join(CHANGE).exists() && !a_day_old(&old.join(CHANGE));
        if old != dir && Some(&old) != shown.as_ref() && !may_be_going {
            let _ = std::fs::remove_dir_all(old);
        }
    }
    clear_left_over(&dir);
    let text = serde_json::to_string_pretty(of).map_err(std::io::Error::other)?;
    util::write_atomic(dir.join(CHANGE), text + "\n")?;
    Ok(dir)
}

/// Takes out the files of `dir` its `runs.json` doesn't name, once a day
/// old; none while it can't be read.
fn clear_left_over(dir: &Path) {
    let written = util::read_text(dir.join(FILE))
        .and_then(|text| serde_json::from_str::<Written>(&text).ok());
    let (Some(written), Ok(files)) = (written, std::fs::read_dir(dir)) else {
        return;
    };
    let mut named: Vec<String> = vec![FILE.into(), CHANGE.into()];
    for run in written.runs {
        let sides = [run.before, run.after].into_iter().flatten();
        named.extend(sides.filter_map(|s| s.text));
        let images = run.images.into_iter();
        named.extend(images.flat_map(|p| [p.before, p.after]).flatten());
    }
    for file in files.flatten() {
        if a_day_old(&file.path())
            && !named
                .iter()
                .any(|n| *n == *file.file_name().to_string_lossy())
        {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn a_day_old(file: &Path) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|e| e.as_secs() > 24 * 60 * 60))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of its own, gone with the test.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("sbd-runs-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        /// Runs written for `key` at `commit`: a command that failed before
        /// and works now, and an image only the branch makes.
        pub(crate) fn write(&self, key: &str, commit: &str) -> PathBuf {
            let dir = self.0.join(key);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("1-before.txt"),
                "supper\n\u{1b}[31merror: no list\u{1b}[0m\n",
            )
            .unwrap();
            std::fs::write(dir.join("1-after.txt"), "supper\narrivals 3\nwalk-ins 1\n").unwrap();
            std::fs::write(dir.join("1-after.png"), "png").unwrap();
            let runs = json!({
                "commit": commit,
                "base": "1a2b3c4d5e",
                "uncommitted": false,
                "runs": [{
                    "command": "bin/desk arrivals",
                    "why": "What the desk reads.",
                    "before": {"status": 1, "text": "1-before.txt"},
                    "after": {"status": 0, "text": "1-after.txt"},
                    "images": [{"name": "Desk", "before": null, "after": "1-after.png"}],
                }],
            });
            let file = dir.join(FILE);
            std::fs::write(&file, runs.to_string()).unwrap();
            file
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn each_side_s_status_text_and_images_are_read() {
        let folder = Folder::new("read");
        folder.write("k1", "d4e5f6a7b8");
        let runs = read_at(&folder.0, "d4e5f6a7b8", "1a2b3c4d5e")
            .unwrap()
            .unwrap();
        assert!(runs.out_of_date("d4e5f6a7b8").is_none());
        assert!(runs.out_of_date("ffffffffff").is_some());
        // A PR opened onto another branch moves the base under the same HEAD.
        let moved = read_at(&folder.0, "d4e5f6a7b8", "0f0f0f0f0f")
            .unwrap()
            .unwrap();
        assert_eq!(
            moved.out_of_date("d4e5f6a7b8").as_deref(),
            Some("Out of date: run against 1a2b3c4, the merge base is now 0f0f0f0")
        );
        let run = &runs.runs[0];
        assert_eq!((run.before, run.after), (Status::Exit(1), Status::Exit(0)));
        let Output::Differs {
            hunks,
            more: 0,
            cut: false,
        } = &run.output
        else {
            panic!("{:?}", run.output);
        };
        let lines: Vec<(char, &str)> = hunks[0].iter().map(|(m, t, ..)| (*m, t.as_str())).collect();
        assert_eq!(
            lines,
            [
                (' ', "supper"),
                ('-', "error: no list"),
                ('+', "arrivals 3"),
                ('+', "walk-ins 1")
            ]
        );
        assert_eq!(run.images[0].before, None);
        assert!(run.images[0].after.is_some());
    }

    #[test]
    fn a_side_that_never_ran_leaves_the_other_to_show() {
        let folder = Folder::new("one-side");
        let file = folder.write("k1", "c");
        let text = std::fs::read_to_string(&file).unwrap();
        let mut runs: serde_json::Value = serde_json::from_str(&text).unwrap();
        runs["runs"][0]["before"] = serde_json::Value::Null;
        std::fs::write(&file, runs.to_string()).unwrap();
        let run = read_at(&folder.0, "c", "1a2b3c4d5e")
            .unwrap()
            .unwrap()
            .runs
            .remove(0);
        assert_eq!(run.before, Status::Unfinished);
        assert!(matches!(run.output, Output::Differs { .. }));
    }

    #[test]
    fn a_file_outside_the_folder_is_refused() {
        let dir = Path::new("/f");
        assert!(inside(dir, "1-after.txt").is_ok());
        for name in ["../x", "/etc/hosts", "a/b", "..", ".", ""] {
            assert!(inside(dir, name).is_err(), "{name}");
        }
    }

    #[test]
    fn the_run_at_this_commit_is_shown_before_a_newer_one() {
        let folder = Folder::new("choose");
        let here = folder.write("k1", "here");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let newer = folder.write("k2", "there");
        assert_eq!(file_in(&folder.0, "here", "1a2b3c4d5e").unwrap().0, here);
        assert_eq!(
            file_in(&folder.0, "moved on", "1a2b3c4d5e").unwrap().0,
            newer
        );
        assert!(file_in(&folder.0.join("none"), "here", "1a2b3c4d5e").is_none());
    }

    #[test]
    fn what_a_terminal_acts_on_is_taken_out() {
        assert_eq!(clean("\u{1b}[1;31mred\u{1b}[0m\tx\u{7}\n"), "red\tx\n");
        assert_eq!(clean("10%\r50%\rdone\r\nnext"), "done\nnext");
        assert_eq!(
            clean("\u{1b}]8;;https://x\u{1b}\\link\u{1b}]8;;\u{7}"),
            "link"
        );
        assert_eq!(plain("a\n  b\u{1b}[0m"), "a b");
    }

    #[test]
    fn a_long_output_is_cut_and_the_rest_counted() {
        let after: Vec<String> = (0..MOST_SHOWN + 25).map(|i| i.to_string()).collect();
        let Output::Differs { hunks, more, .. } = diffed(&[], &after, false) else {
            panic!();
        };
        assert_eq!((hunks[0].len(), more), (MOST_SHOWN, 25));
        assert_eq!(diffed(&after, &after, false), Output::Same(MOST_SHOWN + 25));
        assert_eq!(diffed(&[], &[], false), Output::Silent);
    }

    #[test]
    fn the_markdown_tells_each_run_and_leaves_out_one_with_uncommitted_edits() {
        let folder = Folder::new("markdown");
        folder.write("k1", "d4e5f6a7b8");
        let mut runs = read_at(&folder.0, "x", "1a2b3c4d5e").unwrap().unwrap();
        let text = runs.markdown("e5f6a7b8c9").join("\n");
        assert!(text.contains("Out of date: run on d4e5f6a, the branch is now at e5f6a7b."));
        assert!(text.contains("### `bin/desk arrivals`"), "{text}");
        assert!(text.contains("Before: exit 1. After: exit 0."), "{text}");
        assert!(text.contains("-error: no list\n+arrivals 3"), "{text}");
        assert!(
            text.contains("- Desk: before none, after `1-after.png`"),
            "{text}"
        );
        assert!(!text.contains(&folder.0.display().to_string()), "{text}");
        assert!(runs.to_share().is_some());
        runs.uncommitted = true;
        assert!(runs.to_share().is_none());
    }

    #[test]
    fn preparing_keeps_the_runs_shown_until_new_ones_are_there() {
        let folder = Folder::new("prepare");
        folder.write("oldest", "a");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let shown = folder.write("old", "b");
        let of = Of {
            commit: "c".into(),
            base: "base".into(),
            uncommitted: true,
            base_worktree: "/cache/base".into(),
            prefix: "1".into(),
        };
        let going = prepare(&folder.0, "going", &of).unwrap();
        let dir = prepare(&folder.0, "new", &of).unwrap();
        assert!(going.is_dir(), "another base's runs may still be going");
        assert!(shown.is_file() && !folder.0.join("oldest").exists());
        let text = std::fs::read_to_string(dir.join(CHANGE)).unwrap();
        assert_eq!(serde_json::from_str::<Of>(&text).unwrap(), of);
        // New ones that can't be read yet take nothing from them.
        for broken in [
            "{".to_string(),
            json!({"commit": "c", "base": "b", "uncommitted": false, "runs": [
                {"command": "x", "before": null, "after": {"status": 0, "text": "gone.txt"}}]})
            .to_string(),
        ] {
            std::fs::write(dir.join(FILE), broken).unwrap();
            prepare(&folder.0, "new", &of).unwrap();
            assert!(shown.is_file());
            assert_eq!(file_in(&folder.0, "c", "base").unwrap().0, shown);
        }
    }

    #[test]
    fn only_old_files_the_runs_dont_name_are_cleared() {
        let folder = Folder::new("left-over");
        let runs = folder.write("k", "a");
        let dir = runs.parent().unwrap();
        let aged = |name: &str| {
            let file = std::fs::File::options()
                .append(true)
                .create(true)
                .open(dir.join(name))
                .unwrap();
            let two_days = std::time::Duration::from_secs(2 * 24 * 60 * 60);
            file.set_modified(SystemTime::now() - two_days).unwrap();
        };
        aged("1-after.txt");
        aged("stopped-1-after.txt");
        std::fs::write(dir.join("being-made.txt"), "x").unwrap();
        clear_left_over(dir);
        assert!(dir.join("1-after.txt").exists() && dir.join("being-made.txt").exists());
        assert!(!dir.join("stopped-1-after.txt").exists());
        // While the runs can't be read, nothing goes.
        aged("stopped-1-after.txt");
        std::fs::write(&runs, "{").unwrap();
        clear_left_over(dir);
        assert!(dir.join("stopped-1-after.txt").exists());
    }

    #[test]
    fn outputs_cut_where_they_are_the_same_dont_say_the_whole_is() {
        let folder = Folder::new("cut");
        let runs = folder.write("k", "c");
        let long = "a line\n".repeat(MOST_LINES);
        for (side, last) in [("before", "1 failed"), ("after", "all passed")] {
            let file = runs.with_file_name(format!("1-{side}.txt"));
            std::fs::write(file, format!("{long}{last}\n")).unwrap();
        }
        let run = read_at(&folder.0, "c", "1a2b3c4d5e")
            .unwrap()
            .unwrap()
            .runs
            .remove(0);
        assert_eq!(run.output, Output::SameSoFar(MOST_LINES));
        // Nor does a diff of what was read stand for the whole.
        std::fs::write(runs.with_file_name("1-after.txt"), format!("early\n{long}")).unwrap();
        let run = read_at(&folder.0, "c", "1a2b3c4d5e")
            .unwrap()
            .unwrap()
            .runs
            .remove(0);
        assert!(run.output.words().unwrap().contains("compared only"));
    }
}
