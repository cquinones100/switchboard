//! The 1.0 refactor's guardrails. One way to do each thing: a change that
//! adds another copy of a helper the refactor is bringing down to one fails
//! here. Each of those checks has an allowlist of the copies there are
//! today, every entry naming the refactor issue that removes it, and the
//! issue empties its entries as it lands; nothing is added to one.
//!
//! - git's wrapper: `fn git(` only in plugin-api's `sdk`.
//! - Claude's transcripts: read only by `agent::transcript` (issue 400
//!   moved every reader onto it, so its list is empty).
//! - Mission control: a view acts on an item through its menus, never a
//!   key of its own (issue 396).
//!
//! Beside them, the long files: a file of `src/` or `crates/` over
//! 1,500 lines before its tests fails unless it is on `LONG_FILES`, whose
//! entries carry a line count rather than an issue. A listed file above
//! its count fails too, so growing one raises its entry in a reviewed
//! diff, while one that shrinks leaves its entry alone; a listed file at
//! 1,500 lines or fewer, or gone, fails until its entry is taken out, so
//! the list only shrinks.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// Where git's one wrapper lives.
const GIT_HOME: &str = "crates/plugin-api/src/sdk";

/// The files with a `fn git(` of their own today: none, since issue 399.
const GIT_COPIES: &[(&str, u32)] = &[];

/// Where Claude's transcripts are read.
const TRANSCRIPT_HOME: &str = "src/agent/transcript.rs";

/// Mission control's boxes, which take answers rather than act on a view's
/// item.
const MISSION_BOXES: &[&str] = &[
    "src/mission/answer.rs",
    "src/mission/ask.rs",
    "src/mission/find_key.rs",
    "src/mission/remind_box.rs",
    "src/mission/reply_box.rs",
    "src/mission/views_box.rs",
];

/// The keys every view shares: moving, mission control's own, and its
/// filter's and menu's. `n`, `p`, `c` and `u` are among them only with
/// Ctrl.
const MISSION_KEYS: &str = "hjklHLJKgGwWmqiv/?[] 0123456789";
const MISSION_CTRL_KEYS: &str = "npcu";

/// The functions whose keys act on a view's item today.
const MISSION_ITEM_KEYS: &[(&str, &str, u32)] = &[("src/routines/mission_view.rs", "key", 396)];

/// The most lines a file's code before its tests may have.
const LONG_FILE_LINES: usize = 1500;

/// The files over `LONG_FILE_LINES` today, each with the most lines its
/// code before its tests may have.
const LONG_FILES: &[(&str, usize)] = &[
    ("crates/diff/src/app/reading.rs", 3459),
    ("crates/diff/src/app/talk.rs", 2227),
    ("crates/diff/src/story.rs", 2289),
    ("crates/notes/src/app.rs", 5782),
    ("crates/ui/src/input.rs", 1505),
    ("crates/ui/src/kit.rs", 2080),
    ("crates/ui/src/markdown.rs", 1862),
    ("crates/ui/src/mermaid.rs", 1513),
    ("crates/vim/src/editor.rs", 4038),
    ("src/autopilot/issues.rs", 1575),
    ("src/autopilot/serve.rs", 3286),
    ("src/autopilot/settings_box.rs", 1654),
    ("src/cmd/codex_review.rs", 3314),
    ("src/day/serve.rs", 1673),
    ("src/mission/choices.rs", 1868),
    ("src/mission/mod.rs", 1873),
    ("src/mission/render.rs", 6459),
    ("src/mission/serve.rs", 9471),
    ("src/mission/slack_board.rs", 2162),
    ("src/mission/views.rs", 1567),
    ("src/mux/commands.rs", 1505),
    ("src/mux/pane.rs", 1588),
    ("src/mux/persist.rs", 1628),
    ("src/mux/server.rs", 5049),
    ("src/repos.rs", 1929),
    ("src/sidebar/claude.rs", 1737),
    ("src/sidebar/serve.rs", 3597),
    ("src/ui/images.rs", 1640),
    ("src/ui/serve.rs", 2185),
    ("src/views/pager.rs", 2321),
    ("src/views/serve.rs", 2287),
    ("src/work/serve.rs", 2109),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust file of src/ and crates/, by its path from the repository,
/// with its text.
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("crates"), &mut files);
    files
        .iter()
        .map(|f| {
            let name = f.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(f).unwrap())
        })
        .collect()
}

/// A file's code before its test module.
fn before_tests(text: &str) -> &str {
    let tests = Regex::new(r"(?m)^#\[cfg\(test\)\]\s*\nmod ").unwrap();
    tests.find(text).map_or(text, |m| &text[..m.start()])
}

/// A file's lines before its first line starting `#[cfg(test)]`, as CI
/// counted them: unlike `before_tests`, whatever follows that line.
fn lines_before_tests(text: &str) -> usize {
    text.lines()
        .take_while(|line| !line.starts_with("#[cfg(test)]"))
        .count()
}

/// Whether a file is a test's own, which the long-file check leaves out:
/// one under a `tests` directory or named `tests.rs`.
fn is_test_file(name: &str) -> bool {
    name.split('/')
        .any(|part| part == "tests" || part == "tests.rs")
}

/// The long files that break the rule, as lines for a failure: one over
/// `LONG_FILE_LINES` and not on the list, one on it above its entry's
/// count, and an entry whose file is no longer over the limit or is gone.
fn long_files(files: &[(String, String)], list: &[(&str, usize)]) -> Vec<String> {
    let counts: Vec<(&str, usize)> = files
        .iter()
        .filter(|(name, _)| !is_test_file(name))
        .map(|(name, text)| (name.as_str(), lines_before_tests(text)))
        .collect();
    let mut bad = Vec::new();
    for (name, count) in &counts {
        match list.iter().find(|(listed, _)| listed == name) {
            None if *count > LONG_FILE_LINES => bad.push(format!(
                "{name}: {count} lines before its tests, over {LONG_FILE_LINES}; split it"
            )),
            Some((_, most)) if count > most => bad.push(format!(
                "{name}: {count} lines before its tests, above its entry's {most}; shorten it, or raise its entry in LONG_FILES"
            )),
            _ => {}
        }
    }
    for (listed, most) in list {
        match counts.iter().find(|(name, _)| name == listed) {
            None => bad.push(format!(
                "{listed}: no longer exists, so take its entry ({most}) out of LONG_FILES"
            )),
            Some((_, count)) if *count <= LONG_FILE_LINES => bad.push(format!(
                "{listed}: {count} lines before its tests, no longer over {LONG_FILE_LINES}, so take its entry ({most}) out of LONG_FILES"
            )),
            _ => {}
        }
    }
    bad
}

fn allowed<'a>(list: impl IntoIterator<Item = &'a str>, name: &str) -> bool {
    list.into_iter().any(|a| a == name)
}

/// The files that would break a rule, but the allowlist's, as lines for a
/// failure.
fn new_copies(rule: &str, found: Vec<String>, list: &[(&str, u32)]) -> Vec<String> {
    found
        .into_iter()
        .filter(|name| !allowed(list.iter().map(|(a, _)| *a), name))
        .map(|name| format!("{name}: {rule}"))
        .collect()
}

/// Allowlist entries that no longer match anything, which the issue that
/// removed them should have taken out.
fn stale(found: &[String], list: &[(&str, u32)]) -> Vec<String> {
    list.iter()
        .filter(|(a, _)| !found.iter().any(|f| f == a))
        .map(|(a, issue)| {
            format!("{a}: no longer a copy, so take it out of the allowlist (issue {issue})")
        })
        .collect()
}

fn git_copies(files: &[(String, String)]) -> Vec<String> {
    let def = Regex::new(r"\bfn git\s*[(<]").unwrap();
    files
        .iter()
        .filter(|(name, text)| !name.starts_with(GIT_HOME) && def.is_match(text))
        .map(|(name, _)| name.clone())
        .collect()
}

fn transcript_copies(files: &[(String, String)]) -> Vec<String> {
    let entry_type = Regex::new(
        r#"Some\("(assistant|user)"\)|"(assistant|user)"\s*(\|[^=]*)?=>|"type":"(assistant|user)""#,
    )
    .unwrap();
    let transcript = Regex::new(r"(?i)transcript|jsonl").unwrap();
    files
        .iter()
        .filter(|(name, text)| {
            let code = before_tests(text);
            name != TRANSCRIPT_HOME && entry_type.is_match(code) && transcript.is_match(code)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Each `<file> <function>` in mission control, or in a view's own module
/// (`impl MissionView for`), whose `KeyCode::Char` is
/// none of the keys every view shares.
fn mission_item_keys(files: &[(String, String)]) -> Vec<String> {
    let char_key = Regex::new(r"KeyCode::Char\(\s*'([^']+)'((?:\s*\|\s*'[^']+')*)").unwrap();
    let quoted = Regex::new(r"'([^']+)'").unwrap();
    let function = Regex::new(r"\bfn (\w+)").unwrap();
    let mut found = Vec::new();
    for (name, text) in files {
        let in_mission = name.starts_with("src/mission/") || text.contains("impl MissionView for");
        if !in_mission || allowed(MISSION_BOXES.iter().copied(), name) {
            continue;
        }
        let mut current = String::new();
        for line in before_tests(text).lines() {
            if let Some(f) = function.captures(line) {
                current = f[1].to_string();
            }
            let ctrl = line.to_lowercase().contains("ctrl");
            let item_key = char_key.find_iter(line).any(|m| {
                quoted.captures_iter(m.as_str()).any(|c| {
                    let key = &c[1];
                    let shared = key.chars().count() == 1
                        && (MISSION_KEYS.contains(key) || ctrl && MISSION_CTRL_KEYS.contains(key));
                    !shared
                })
            });
            let at = format!("{name} {current}");
            if item_key && !found.contains(&at) {
                found.push(at);
            }
        }
    }
    found
}

#[test]
fn git_has_one_wrapper() {
    let found = git_copies(&sources());
    let mut bad = new_copies(
        &format!("a new `fn git(`; use git's one wrapper in {GIT_HOME}"),
        found.clone(),
        GIT_COPIES,
    );
    bad.extend(stale(&found, GIT_COPIES));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn transcripts_have_one_reader() {
    let bad = new_copies(
        "a new reader of Claude's transcripts; read them through agent::transcript",
        transcript_copies(&sources()),
        &[],
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn mission_views_act_through_menus() {
    let found = mission_item_keys(&sources());
    let list: Vec<String> = MISSION_ITEM_KEYS
        .iter()
        .map(|(f, func, _)| format!("{f} {func}"))
        .collect();
    let mut bad: Vec<String> = found
        .iter()
        .filter(|at| !list.contains(at))
        .map(|at| {
            format!("{at}: a key that acts on a view's item; make it an option of the item's menu")
        })
        .collect();
    bad.extend(
        MISSION_ITEM_KEYS
            .iter()
            .zip(&list)
            .filter(|(_, at)| !found.contains(at))
            .map(|((_, _, issue), at)| {
                format!("{at}: no longer acts on an item, so take it out of the allowlist (issue {issue})")
            }),
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn long_files_stay_capped() {
    let bad = long_files(&sources(), LONG_FILES);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_new_copy_fails() {
    let files = vec![
        ("src/new.rs".to_string(), "fn git(args: &[&str]) {}".to_string()),
        (
            "src/agent/new.rs".to_string(),
            r#"fn read(transcript: &Path) { if e.get("type").and_then(Value::as_str) == Some("assistant") {} }"#
                .to_string(),
        ),
        (
            "src/mission/new.rs".to_string(),
            "fn new_key(k: Key) { match k.code { KeyCode::Char('j') => {} KeyCode::Char('d') => {} } }".to_string(),
        ),
        (
            "src/mission/moves.rs".to_string(),
            "fn moves(k: Key) { KeyCode::Char('n') if ctrl => {} }\n#[cfg(test)]\nmod tests { fn t() { KeyCode::Char('d'); } }"
                .to_string(),
        ),
        (format!("{GIT_HOME}/git.rs"), "pub fn git(args: &[&str]) {}".to_string()),
    ];
    assert_eq!(git_copies(&files), ["src/new.rs"]);
    assert_eq!(transcript_copies(&files), ["src/agent/new.rs"]);
    assert_eq!(mission_item_keys(&files), ["src/mission/new.rs new_key"]);
}

#[test]
fn a_new_long_file_fails() {
    let lines = |n: usize| "x\n".repeat(n) + "#[cfg(test)]\nmod tests {}\n";
    let files = vec![
        ("src/new.rs".to_string(), lines(1501)),
        ("src/grown.rs".to_string(), lines(1601)),
        ("src/same.rs".to_string(), lines(1600)),
        ("src/shorter.rs".to_string(), lines(1599)),
        ("src/shrunk.rs".to_string(), lines(1500)),
        ("src/tests/long.rs".to_string(), lines(2000)),
        ("crates/x/src/tests.rs".to_string(), lines(2000)),
    ];
    let list = [
        ("src/grown.rs", 1600),
        ("src/same.rs", 1600),
        ("src/shorter.rs", 1600),
        ("src/shrunk.rs", 1600),
        ("src/gone.rs", 1600),
    ];
    let bad = long_files(&files, &list);
    assert_eq!(bad.len(), 4, "{bad:#?}");
    assert!(bad[0].starts_with("src/new.rs: 1501 lines"), "{}", bad[0]);
    assert!(
        bad[1].starts_with("src/grown.rs: 1601 lines before its tests, above its entry's 1600"),
        "{}",
        bad[1]
    );
    assert!(
        bad[2].starts_with("src/shrunk.rs: 1500 lines"),
        "{}",
        bad[2]
    );
    assert!(
        bad[3].starts_with("src/gone.rs: no longer exists"),
        "{}",
        bad[3]
    );
}
