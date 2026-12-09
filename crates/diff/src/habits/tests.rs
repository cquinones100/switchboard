use super::*;
use crate::git::{Change, Entry, Section};
use crate::place;
use serde_json::json;

fn entry(path: &str, additions: usize, deletions: usize) -> Entry {
    Entry {
        path: path.into(),
        additions,
        deletions,
        section: Section::Committed,
        old_path: None,
        status: 'M',
        binary: false,
    }
}

const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\n@@ -1 +1 @@\n-x\n+y\n@@ -9 +9,2 @@\n-p\n+q\n+r\n\
diff --git a/src/b.rs b/src/b.rs\n@@ -1 +1 @@\n-m\n+n\n\
diff --git a/src/c.rs b/src/c.rs\n@@ -3,0 +4 @@\n+// adds one\n\
diff --git a/tests/a.rs b/tests/a.rs\n@@ -1,0 +1,3 @@\n+fn a() {\n+    y();\n+}\n";

fn change(diff: &str) -> Change {
    Change {
        diff: diff.into(),
        entries: vec![
            entry("src/a.rs", 3, 2),
            entry("src/b.rs", 1, 1),
            entry("src/c.rs", 1, 0),
            entry("tests/a.rs", 3, 0),
        ],
        right: "abc123".into(),
        ..Default::default()
    }
}

/// The story told of `change`: c.rs told in chapter 2 with a.rs#2, so
/// nothing is in Also changed unless the look moves it.
fn told(change: &Change, also: bool) -> Story {
    let (entries, files, hunks) = story::told_of(change);
    let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let mut second = vec!["src/a.rs#2"];
    if !also {
        second.push("src/c.rs#1");
    }
    let answer = json!({
        "title": "Do it", "chapters": [
            { "id": "c1", "title": "Show it", "claim": "It shows.", "hunks": ["src/a.rs#1", "src/b.rs#1"] },
            { "id": "c2", "title": "Keep it", "claim": "It keeps.", "hunks": second },
        ],
        "tests": [{ "id": "tests/a.rs#1", "covers": ["src/a.rs#1"] }],
    });
    story::parse(&answer.to_string(), &paths, &files, &hunks).unwrap()
}

#[test]
fn the_look_is_told_each_chapter_its_claim_and_hunks_and_the_diff_with_no_plan() {
    let change = change(DIFF);
    let told = told(&change, false);
    let input = input(&told, &change);
    assert!(input.starts_with(
        "<chapters>\n1. Show it: It shows.\n   hunks: src/a.rs#1, src/b.rs#1\n2. Keep it: It keeps.\n   hunks: src/a.rs#2, src/c.rs#1\n</chapters>\n\n<diff>\n"
    ));
    assert!(input.contains("[src/c.rs#1] @@"));
    assert!(!input.contains("<commits>") && !input.contains("<context>"));
}

#[test]
fn an_answer_is_read_into_findings_of_told_chapters_and_hunks_of_the_story() {
    let change = change(DIFF);
    let told = told(&change, false);
    let answer = json!({
        "findings": [
            { "chapter": 1, "kind": "duplicate", "says": "  It repeats\npartition(). ",
              "places": [{ "path": "src/lib/array.rs", "line": 14, "code": "fn partition(" },
                         { "path": "/etc/passwd", "line": 1, "code": "root" },
                         { "path": "../out.rs", "line": 1, "code": "x" }] },
            { "chapter": 2, "kind": "route", "says": "One filter would do." },
            { "chapter": 2, "kind": "departure", "says": "No place, so dropped.", "places": [] },
            { "chapter": 9, "kind": "route", "says": "No such chapter." },
            { "chapter": 1, "kind": "style", "says": "Not a habit." },
        ],
        "cut": [
            { "id": "c.rs#1", "why": "A comment restating the code." },
            { "id": "tests/a.rs#1", "why": "A test is never cut." },
            { "id": "src/z.rs#1", "why": "Not this diff's." },
        ],
    });
    let habits = parse(&format!("Here: {answer} done"), &told).unwrap();
    assert_eq!(habits.look, Look::Found);
    assert_eq!(
        habits.findings,
        vec![
            Finding {
                chapter: 1,
                habit: Habit::Duplicate,
                says: "It repeats partition().".into(),
                places: vec![Place {
                    path: "src/lib/array.rs".into(),
                    line: 14,
                    code: "fn partition(".into(),
                }],
            },
            Finding {
                chapter: 2,
                habit: Habit::Route,
                says: "One filter would do.".into(),
                places: vec![],
            },
        ]
    );
    assert_eq!(
        habits.cut,
        vec![Cut {
            id: "src/c.rs#1".into(),
            why: "A comment restating the code.".into(),
        }],
        "resolved without its folders; tests and others' hunks left out"
    );
    assert_eq!(parse("not JSON", &told), None);
    assert_eq!(parse("{\"title\": \"x\"}", &told), None);
}

#[test]
fn an_unneeded_hunk_matched_whole_goes_in_could_be_cut_and_no_other_chapter() {
    let change = change(DIFF);
    let mut told = told(&change, false);
    told.habits = Habits {
        look: Look::Found,
        findings: vec![],
        cut: vec![
            Cut {
                id: "src/c.rs#1".into(),
                why: "A comment restating the code.".into(),
            },
            Cut {
                id: "tests/a.rs#1".into(),
                why: "Kept in Tests.".into(),
            },
        ],
    };
    let placed = place::place(&told, &change);
    let titles: Vec<&str> = placed.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["Show it", "Keep it", story::CUT, story::TESTS]);
    let c = &placed.hunks["src/c.rs"][0];
    assert_eq!(
        (c.chapter, c.note.as_str()),
        (3, "A comment restating the code.")
    );
    assert!(placed.hunks_of(2).iter().all(|(p, _)| *p != "src/c.rs"));
    assert_eq!(
        placed.hunks["tests/a.rs"][0].chapter, 4,
        "a test stays in Tests"
    );
    assert_eq!(cut_chapter(&placed), Some(3));
    assert_eq!(
        case_words(&placed).as_deref(),
        Some("1 habit: 1 could be cut")
    );
}

#[test]
fn could_be_cut_comes_after_also_changed() {
    let change = change(DIFF);
    let mut told = told(&change, true);
    told.habits.look = Look::Found;
    told.habits.cut = vec![Cut {
        id: "src/a.rs#2".into(),
        why: "Dead code.".into(),
    }];
    let placed = place::place(&told, &change);
    let titles: Vec<&str> = placed.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Show it", "Keep it", story::ALSO, story::CUT, story::TESTS]
    );
    assert_eq!(placed.hunks["src/c.rs"][0].chapter, 3);
    assert_eq!(placed.hunks["src/a.rs"][1].chapter, 4);
    let mut sum = story::Count::default();
    for c in &placed.counts {
        sum.add(*c);
    }
    assert_eq!(sum, placed.total, "the chapters still add up");
}

#[test]
fn a_hunk_matched_in_part_or_twice_stays_in_its_chapter() {
    let told_change = change(DIFF);
    let mut told = told(&told_change, false);
    told.habits.look = Look::Found;
    told.habits.cut = vec![
        Cut {
            id: "src/c.rs#1".into(),
            why: "Edited since.".into(),
        },
        Cut {
            id: "src/b.rs#1".into(),
            why: "Twice.".into(),
        },
    ];
    // c.rs's hunk edited since it was told (matched in part), and b.rs's
    // lines made twice.
    let shown = DIFF
        .replace(
            "@@ -3,0 +4 @@\n+// adds one\n",
            "@@ -3,0 +4,2 @@\n+// adds one\n+// and two\n",
        )
        .replace(
            "@@ -1 +1 @@\n-m\n+n\n",
            "@@ -1 +1 @@\n-m\n+n\n@@ -7 +7 @@\n-m\n+n\n",
        );
    let mut shown = change(&shown);
    shown.entries[1].additions = 2;
    shown.entries[2].additions = 2;
    let placed = place::place(&told, &shown);
    assert_eq!(placed.hunks["src/c.rs"][0].chapter, 2);
    assert!(placed.hunks["src/b.rs"].iter().all(|h| h.chapter == 1));
    assert_eq!(cut_chapter(&placed), None);
}

#[test]
fn a_place_is_kept_only_where_its_file_still_holds_its_code() {
    let top = std::env::temp_dir().join(format!("habits-check-{}", std::process::id()));
    std::fs::create_dir_all(top.join("src")).unwrap();
    std::fs::write(
        top.join("src/array.rs"),
        "// head\n\nfn partition(list: &[u8]) {}\nlet x = load()  // cached\n",
    )
    .unwrap();
    let place = |path: &str, line: usize, code: &str| Place {
        path: path.into(),
        line,
        code: code.into(),
    };
    let mut habits = Habits {
        look: Look::Found,
        findings: vec![
            Finding {
                chapter: 1,
                habit: Habit::Duplicate,
                says: "Repeats it.".into(),
                places: vec![
                    place("src/array.rs", 14, "fn partition(list"),
                    place("src/array.rs", 1, "fn gone("),
                    place("src/missing.rs", 1, "x"),
                ],
            },
            Finding {
                chapter: 1,
                habit: Habit::Departure,
                says: "Its file changed.".into(),
                places: vec![place("src/array.rs", 2, "useSettings()")],
            },
            Finding {
                chapter: 1,
                habit: Habit::Duplicate,
                says: "Its quote's spaces made one.".into(),
                places: vec![place("src/array.rs", 4, "load() // cached")],
            },
            Finding {
                chapter: 2,
                habit: Habit::Route,
                says: "Needs no place.".into(),
                places: vec![],
            },
        ],
        cut: vec![],
    };
    check(&top, &mut habits);
    let _ = std::fs::remove_dir_all(&top);
    assert_eq!(
        habits.findings.len(),
        3,
        "the departure left with no place goes"
    );
    assert_eq!(
        habits.findings[1].places,
        vec![place("src/array.rs", 4, "load() // cached")],
        "a line aligned with two spaces still holds the quote"
    );
    assert_eq!(
        habits.findings[0].places,
        vec![place("src/array.rs", 3, "fn partition(list")],
        "at the line that holds it now"
    );
    assert_eq!(habits.findings[2].habit, Habit::Route);
}

#[test]
fn the_case_and_the_markdown_say_what_was_found_and_where_the_look_stands() {
    let change = change(DIFF);
    let mut told = told(&change, false);
    told.habits = Habits {
        look: Look::Found,
        findings: vec![
            Finding {
                chapter: 1,
                habit: Habit::Duplicate,
                says: "Repeats partition().".into(),
                places: vec![Place {
                    path: "src/lib/array.rs".into(),
                    line: 14,
                    code: "fn partition(".into(),
                }],
            },
            Finding {
                chapter: 2,
                habit: Habit::Departure,
                says: "Reads the floor from the environment.".into(),
                places: vec![Place {
                    path: "src/legend.rs".into(),
                    line: 12,
                    code: "let floor = settings.floor;".into(),
                }],
            },
        ],
        cut: vec![Cut {
            id: "src/c.rs#1".into(),
            why: "A comment restating the code.".into(),
        }],
    };
    let placed = place::place(&told, &change);
    assert_eq!(
        case_words(&placed).as_deref(),
        Some("3 habits: 1 duplicate, 1 departure, 1 could be cut")
    );
    let md = story::markdown(&placed);
    assert!(md.contains("**Habits:** 3 habits: 1 duplicate, 1 departure, 1 could be cut"));
    assert!(md.contains(
        "- **Repeats:** Repeats partition().\n  - `src/lib/array.rs:14` `fn partition(`"
    ));
    assert!(md.contains("## 3. Could be cut ("));
    assert!(md.contains("`src/c.rs:4` A comment restating the code."));
    let mut placed = placed;
    for (look, said) in [
        (Look::Running, "Looking for habits in the repository…"),
        (
            Look::Skipped("the worktree holds someone else's code".into()),
            "Not looked for: the worktree holds someone else's code.",
        ),
        (
            Look::Failed("claude exited with code 1".into()),
            "The look for habits failed: claude exited with code 1.",
        ),
    ] {
        placed.habits.look = look;
        assert_eq!(case_words(&placed).as_deref(), Some(said));
    }
    placed.habits.look = Look::Unasked;
    assert_eq!(case_words(&placed), None);
}

#[test]
fn the_look_reads_the_worktree_alone_and_none_of_what_git_ignores() {
    let rules = permissions(
        Path::new("/w/repo"),
        &denied(&["target/".into(), ".env.local".into()]).unwrap(),
    );
    let allow = rules["permissions"]["allow"].as_array().unwrap();
    assert_eq!(
        allow,
        &vec![
            json!("Read(//w/repo/**)"),
            json!("Grep(//w/repo/**)"),
            json!("Glob(//w/repo/**)")
        ]
    );
    let deny: Vec<&str> = rules["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for rule in [
        "Read(//w/repo/.git/**)",
        "Read(//w/repo/**/.env)",
        "Read(//w/repo/target)",
        "Read(//w/repo/target/**)",
        "Read(//w/repo/.env.local)",
    ] {
        assert!(deny.contains(&rule), "{rule}");
    }
    assert_eq!(rules["permissions"]["defaultMode"], "dontAsk");

    // Past 400, the folders at the top that hold them, whole; past 400 of
    // those, no look.
    let many: Vec<String> = (0..500)
        .map(|i| format!("pkg/p{i}/dist/"))
        .chain(["config/master.key".to_string(), ".envrc".to_string()])
        .collect();
    assert_eq!(
        denied(&many).unwrap(),
        vec![".envrc".to_string(), "config".into(), "pkg".into()]
    );
    let tops: Vec<String> = (0..500).map(|i| format!("p{i}/")).collect();
    assert_eq!(denied(&tops), None);
}

#[test]
fn alone_the_look_is_skipped() {
    // The diff alone (no workspace answering for trust) never looks.
    assert_eq!(
        may_look(Path::new("/")),
        Err("only the workspace looks, where it checks whose code this is".into())
    );
}

#[test]
fn a_failed_answer_says_why() {
    assert_eq!(
        answer_of(124, "", ""),
        Err("it took longer than 300 seconds".into())
    );
    assert_eq!(
        answer_of(1, "", "Error: no auth\nmore"),
        Err("claude exited with code 1: Error: no auth".into())
    );
    assert_eq!(
        answer_of(
            0,
            r#"{"type":"result","is_error":false,"result":"{\"findings\":[]}"}"#,
            ""
        ),
        Ok("{\"findings\":[]}".into())
    );
    assert_eq!(
        answer_of(0, r#"{"is_error":true,"subtype":"error_max_turns"}"#, ""),
        Err("Claude answered with error_max_turns".into())
    );
}

#[test]
fn one_program_takes_the_looking_file_and_a_stale_one_is_taken_over() {
    let dir = std::env::temp_dir().join(format!("sb-habits-claim-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mark = dir.join("k.h.h1.looking");
    let _ = std::fs::remove_file(&mark);
    assert!(claim(&mark), "the first takes it");
    assert!(!claim(&mark), "a second while it is fresh doesn't");
    let stale = SystemTime::now() - LOOKING_FRESH - Duration::from_secs(1);
    std::fs::File::options()
        .write(true)
        .open(&mark)
        .unwrap()
        .set_modified(stale)
        .unwrap();
    assert!(claim(&mark), "one left by a program gone is taken over");
    let _ = std::fs::remove_dir_all(&dir);
}
