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
//! - A part's commands: declared in its manifest and run through
//!   `Action::Part`, never an `Action` variant of their own (issue 482
//!   moved every part onto it, so its list is empty).
//! - Ticks: `Event::Tick`'s arm calls `parts_tick` alone (issue 481).
//! - Times in words: only `switchboard_ui::when` writes AM/PM, a `strftime`
//!   display format or seconds split into minutes, hours and days (issue
//!   491), and nothing writes a `"%H:%M"` strftime clock.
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
use std::sync::LazyLock;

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

/// The `Action` variants with a payload that are the core's own.
const CORE_ACTIONS: &[&str] = &["SelectPane", "SelectTab", "Split", "Resize", "Part"];

/// Where times are written in words.
const WHEN_HOME: &str = "crates/ui/src/when.rs";

/// The functions that write a time of their own today, `<file> <fn>`.
const TIME_FORMATTERS: &[(&str, u32)] = &[
    ("src/autopilot/pilot.rs weekly_said", 491),
    ("src/cmd/claude_here.rs local_date_time", 491),
    ("src/day/calendar.rs clock", 491),
    ("src/day/calendar.rs meeting_notice", 491),
    ("src/history/timeline.rs span_words", 491),
    ("src/mission/calendar.rs countdown", 491),
    ("src/mission/calendar.rs day", 491),
    ("src/mission/calendar.rs next_day_lines", 491),
    ("src/mission/grid.rs clock", 491),
    ("src/mission/grid.rs label", 491),
    ("src/mission/history.rs day_name", 491),
    ("src/mission/inbox_board.rs day_label", 491),
    ("src/mission/remind.rs twelve", 491),
    ("src/mission/reminders.rs list_row", 491),
    ("src/mission/reminders.rs pane_lines", 491),
    ("src/mission/render.rs ran_for", 491),
    ("src/mission/reopen_board.rs clock", 491),
    ("src/mission/slack_board.rs from_your_work", 491),
    ("src/mission/slack_board.rs started", 491),
    ("src/mission/usage_board.rs axis", 491),
    ("src/mission/usage_board.rs chart_and_tabs", 491),
    ("src/mux/build_row.rs took", 491),
    ("src/phone/cli.rs main", 491),
    ("src/routines/schedule.rs clock_words", 491),
    ("src/routines/view.rs length", 491),
    ("src/routines/view.rs run_line", 491),
    ("src/sources/queues.rs eta", 491),
    ("src/usage/sessions.rs resets", 491),
    ("src/views/search.rs slack_row", 491),
];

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
    ("src/autopilot/serve.rs", 3287),
    ("src/autopilot/settings_box.rs", 1654),
    ("src/cmd/codex_review.rs", 3314),
    ("src/day/serve.rs", 1676),
    ("src/mission/choices.rs", 1868),
    ("src/mission/mod.rs", 1873),
    ("src/mission/render.rs", 6459),
    ("src/mission/serve.rs", 9475),
    ("src/mission/slack_board.rs", 2162),
    ("src/mission/views.rs", 1567),
    ("src/mux/commands.rs", 1543),
    ("src/mux/pane.rs", 1588),
    ("src/mux/persist.rs", 1633),
    ("src/mux/server.rs", 5073),
    ("src/repos.rs", 1929),
    ("src/sidebar/claude.rs", 1737),
    ("src/sidebar/serve.rs", 3632),
    ("src/ui/images.rs", 1640),
    ("src/ui/serve.rs", 2200),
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
    let tests = Regex::new(r"(?m)^#\[cfg\(test\)\]\s*\n(pub(\([^)]*\))? )?mod ").unwrap();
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

/// The `Action` variants with a payload but the core's.
fn part_actions(files: &[(String, String)]) -> Vec<String> {
    let action = Regex::new(r"(?s)\benum Action \{(.*?)\n\}").unwrap();
    let variant = Regex::new(r"(?m)^\s*(\w+)\s*[({]").unwrap();
    files
        .iter()
        .filter(|(name, _)| name == "src/mux/keys.rs")
        .filter_map(|(_, text)| action.captures(text))
        .flat_map(|body| {
            variant
                .captures_iter(body.get(1).unwrap().as_str())
                .map(|c| c[1].to_string())
                .collect::<Vec<_>>()
        })
        .filter(|v| !CORE_ACTIONS.contains(&v.as_str()))
        .map(|v| format!("Action::{v}"))
        .collect()
}

/// The statements of `Event::Tick`'s arm in the server but one
/// `parts_tick`, comments (nested ones too) aside: a block ends at its brace, one expression at its first
/// comma outside brackets (or the match's own brace).
fn tick_calls(files: &[(String, String)]) -> Vec<String> {
    let Some((_, text)) = files.iter().find(|(name, _)| name == "src/mux/server.rs") else {
        return Vec::new();
    };
    let (mut code, mut nested, mut chars) = (String::new(), 0, text.chars().peekable());
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('*')) => nested += usize::from(chars.next().is_some()),
            ('*', Some('/')) if nested > 0 => nested -= usize::from(chars.next().is_some()),
            ('/', Some('/')) if nested == 0 => while chars.next_if(|&c| c != '\n').is_some() {},
            _ if nested == 0 => code.push(c),
            _ => {}
        }
    }
    let text = code;
    let Some(start) = Regex::new(r"Event::Tick\s*=>").unwrap().find(&text) else {
        return vec!["no Event::Tick arm found".to_string()];
    };
    let arm = text[start.end()..].trim_start();
    let mut depth = 0;
    let end = arm.char_indices().find(|&(_, c)| {
        depth += match c {
            '(' | '[' | '{' => 1,
            ')' | ']' | '}' => -1,
            _ => 0,
        };
        depth < 0 || depth == 0 && (c == ',' || c == '}')
    });
    let arm = &arm[..end.map_or(arm.len(), |(i, _)| i)];
    let space = Regex::new(r"\s+").unwrap();
    let statements = arm.trim_start_matches('{').split(';');
    let mut calls: Vec<String> = statements
        .map(|s| space.replace_all(s.trim(), " ").into_owned())
        .filter(|s| !s.is_empty())
        .collect();
    let ticks = calls.iter().filter(|s| *s == "self.parts_tick()").count();
    calls.retain(|s| s != "self.parts_tick()");
    if ticks != 1 {
        calls.push(format!("self.parts_tick() {ticks} times"));
    }
    calls
}

/// Whether a string literal is a `strftime` format for people to read: a
/// time code, but for an ISO stamp, a file name or a log line (`%Y` first,
/// with no space or ending in seconds, and no name or 12-hour clock) and
/// git's `--format=`.
fn display_format(s: &str) -> bool {
    static CODE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"%[-_0^#]?[IHMpPaAbBhlkrcxRTZ]").unwrap());
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"%[-_0^#]?[IpPaAbBhlrcxZ]").unwrap());
    let machine = (s.starts_with("%Y") || s.starts_with("%F"))
        && !WORDS.is_match(s)
        && (!s.contains(' ') || s.ends_with("%S") || s.ends_with('z') || s.ends_with('Z'));
    CODE.is_match(s) && !machine && !s.contains("--format=") && !s.contains("--pretty=")
}

/// Each `<file> <function>` outside `when.rs` that writes a time of its
/// own: `AM`/`PM`, a `strftime` format for people to read wherever it is
/// passed, or a division by a minute, an hour or a day where a placeholder
/// is followed by `m`, `h` or `d`.
fn time_formatters(files: &[(String, String)]) -> Vec<String> {
    let literal = Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
    let am_pm = Regex::new(r"^\s*[AP]M\s*$|\}\s?[AP]M\b").unwrap();
    let divide =
        Regex::new(r"/\s*\(?(60|3_?600|86_?400|60_000|3_600_000|86_400_000)(\.0)?\b").unwrap();
    let unit = Regex::new(r"\}[mhd]\b").unwrap();
    let function = Regex::new(r"\bfn (\w+)").unwrap();
    let mut found = Vec::new();
    for (name, text) in files.iter().filter(|(name, _)| name != WHEN_HOME) {
        // Each function: whether it divides, writes a unit, writes a clock.
        let mut functions: Vec<(String, [bool; 3])> = vec![(String::new(), [false; 3])];
        for line in before_tests(text).lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if let Some(f) = function.captures(line) {
                functions.push((f[1].to_string(), [false; 3]));
            }
            let strings: Vec<&str> = literal
                .captures_iter(line)
                .map(|c| c.get(1).unwrap().as_str())
                .collect();
            let seen = &mut functions.last_mut().unwrap().1;
            seen[0] |= divide.is_match(line);
            seen[1] |= strings.iter().any(|s| unit.is_match(s));
            seen[2] |= strings
                .iter()
                .any(|s| am_pm.is_match(s) || display_format(s));
        }
        for (function, [divides, units, clock]) in functions {
            let at = format!("{name} {function}");
            if (clock || divides && units) && !found.contains(&at) {
                found.push(at);
            }
        }
    }
    found
}

/// The files that write a 24-hour clock, anywhere in them.
fn twenty_four_hour_clocks(files: &[(String, String)]) -> Vec<String> {
    let clock = ["\"%H:%M\"", concat!("%-", "H:%M")];
    files
        .iter()
        .filter(|(_, text)| clock.iter().any(|c| text.contains(c)))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Fails on what `found` holds beyond `list`, and on what `list` holds
/// that `found` no longer does.
fn check(rule: &str, found: Vec<String>, list: &[(&str, u32)]) {
    let mut bad = stale(&found, list);
    bad.extend(new_copies(rule, found, list));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn parts_bring_their_commands_through_action_part() {
    check(
        "a new `Action` variant with a payload; declare a part's commands in its manifest, run through `Action::Part`",
        part_actions(&sources()),
        &[],
    );
}

#[test]
fn subsystems_tick_as_parts() {
    check(
        "a new call in `Event::Tick`'s arm; tick it as a part, through `parts_tick`",
        tick_calls(&sources()),
        &[],
    );
}

#[test]
fn times_are_written_by_when() {
    check(
        &format!("a time written in words of its own; write it through {WHEN_HOME}"),
        time_formatters(&sources()),
        TIME_FORMATTERS,
    );
    let found = twenty_four_hour_clocks(&sources());
    assert!(
        found.is_empty(),
        "a 24-hour clock in {found:?}; write it through {WHEN_HOME}"
    );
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
        (
            "src/mux/keys.rs".to_string(),
            "pub enum Action {\n    Quit,\n    SelectPane(Direction),\n    Part(String),\n    Thing(crate::thing::Cmd),\n    Other { what: Box<Other> },\n}".to_string(),
        ),
        (
            "src/mux/server.rs".to_string(),
            "match event {\n    Event::Tick => {\n        // Things first.\n        self.thing_tick(); // the thing\n        other::tick(self);\n        self.parts_tick();\n    }\n}"
                .to_string(),
        ),
        (
            "src/clock.rs".to_string(),
            [
                r#"fn half(h: u8) -> &'static str { if h < 12 { "AM" } else { "PM" } }"#,
                r#"fn shown(t: Zoned) -> String { t.strftime("%-I:%M %p").to_string() }"#,
                r#"fn iso(t: Zoned) -> String { t.strftime("%Y-%m-%dT%H:%M:%S").to_string() }"#,
                r#"fn dated(t: Zoned) -> String { t.strftime("%h %-d %Y").to_string() }"#,
                r#"fn twelve(t: Zoned) -> String { t.strftime("%r").to_string() }"#,
                r#"fn padded(t: Zoned) -> String { t.strftime("%l:%M").to_string() }"#,
                r#"fn stamp(t: Zoned) -> String { t.strftime("%FT%T%.3f%:z").to_string() }"#,
                r#"fn log(t: Zoned) -> String { t.strftime("%Y-%m-%d %H:%M:%S").to_string() }"#,
                r#"fn listed(t: Zoned) -> String { t.strftime("%Y-%m-%d %H:%M").to_string() }"#,
                r#"fn named(t: Zoned) -> String { t.strftime("%Y-%b-%d").to_string() }"#,
                r#"fn axis(at: i64) -> String { clock(at, tz, "%-I%P") }"#,
                r#"fn commits() -> String { git(&["log", "--format=%H %s%n%b"]) }"#,
                r#"fn hm(t: Zoned) -> String { t.strftime("%H:%M").to_string() }"#,
                r#"fn took(s: i64) -> String { format!("{}m", s / 60) }"#,
                "fn hours(s: i64) -> String {\n    let h = s / 3600;\n    format!(\"{h}h\")\n}",
            ]
            .join("\n"),
        ),
        (WHEN_HOME.to_string(), r#"pub fn span(s: i64) -> String { format!("{}m", s / 60) }"#.to_string()),
    ];
    assert_eq!(git_copies(&files), ["src/new.rs"]);
    assert_eq!(transcript_copies(&files), ["src/agent/new.rs"]);
    assert_eq!(mission_item_keys(&files), ["src/mission/new.rs new_key"]);
    assert_eq!(part_actions(&files), ["Action::Thing", "Action::Other"]);
    assert_eq!(
        tick_calls(&files),
        ["self.thing_tick()", "other::tick(self)"]
    );
    let arm = |arm: &str| {
        let server = format!(
            "/* /**/ Event::Tick => self.parts_tick(), */\nEvent::Tick /* each */ => {arm}\nQuit => x,"
        );
        tick_calls(&[("src/mux/server.rs".to_string(), server)])
    };
    assert!(arm("self.parts_tick() /* the parts */, // the parts").is_empty());
    assert_eq!(
        arm("self.thing_tick(), // the thing"),
        ["self.thing_tick()", "self.parts_tick() 0 times"]
    );
    assert_eq!(arm("{}"), ["self.parts_tick() 0 times"]);
    assert_eq!(
        time_formatters(&files),
        [
            "src/clock.rs half",
            "src/clock.rs shown",
            "src/clock.rs dated",
            "src/clock.rs twelve",
            "src/clock.rs padded",
            "src/clock.rs listed",
            "src/clock.rs named",
            "src/clock.rs axis",
            "src/clock.rs hm",
            "src/clock.rs took",
            "src/clock.rs hours"
        ]
    );
    assert_eq!(twenty_four_hour_clocks(&files), ["src/clock.rs"]);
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
