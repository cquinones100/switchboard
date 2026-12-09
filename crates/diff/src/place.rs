//! The story told of the committed part placed against the diff M-d
//! shows, uncommitted changes included: each of the diff's hunks that
//! isn't generated goes in exactly one chapter, matched to the hunk the
//! story told by its changed lines rather than its number, since a hunk
//! added above it renumbers it. A hunk the story marks as a test, or one
//! of a file of tests, goes in Tests; one no chapter explains, in Also
//! changed. A file is counted in the chapter holding most of its changed
//! lines, the earlier on a tie, so the chapters' counts add up to the
//! header's, and the generated files go under Left out with theirs.
//!
//! A test covering a hunk holds only when both ends match exactly one of
//! the diff's hunks by their lines: "Go to its test" is left out rather
//! than land on the wrong one.
//!
//! A hunk the look for habits calls unneeded (habits.rs) goes in Could be
//! cut, after Also changed (last before Tests when there is no Also
//! changed), only where it and the hunk the story told match each other
//! whole and only each other, and it is no test: one matched in part, or
//! more than once, stays in its chapter, and a test stays in Tests.

use std::collections::{BTreeMap, HashMap};

use super::git::Change;
use super::order::{self, Kind as FileKind};
use super::schema;
use super::story::{
    self, ALSO, CUT, Chapter, Count, Files, Hunk, HunkNote, Hunks, Kind, LeftOut, Story, TESTS,
};

/// Where a hunk of the diff shown goes before Also changed and Tests are
/// numbered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goes {
    Told(usize),
    Also,
    Cut,
    Tests,
}

/// How many lines two hunks' changed lines share, in order.
fn shared(a: &[String], b: &[String]) -> usize {
    let mut left: HashMap<&str, usize> = HashMap::new();
    for line in a {
        *left.entry(line.as_str()).or_default() += 1;
    }
    b.iter()
        .filter(|line| {
            left.get_mut(line.as_str())
                .filter(|n| **n > 0)
                .map(|n| *n -= 1)
                .is_some()
        })
        .count()
}

/// The story `told` (of the committed part, its generated files left out)
/// placed against `change`, the diff M-d shows.
pub fn place(told: &Story, change: &Change) -> Story {
    let (files, hunks) = story::split(&change.runs());
    place_split(told, change, &files, &hunks)
}

/// As `place`, the diff already split.
pub fn place_split(told: &Story, change: &Change, files: &Files, hunks: &Hunks) -> Story {
    // Each path's changed lines as the entries count them.
    let mut totals: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for e in &change.entries {
        let t = totals.entry(e.path.clone()).or_default();
        t.0 += e.additions;
        t.1 += e.deletions;
    }
    for path in hunks.keys() {
        totals.entry(path.clone()).or_default();
    }
    let none: Vec<Hunk> = Vec::new();
    let no_lines: Vec<String> = Vec::new();

    // Each shown hunk's changed lines, and the told hunks each matches
    // exactly, both ways.
    let mut shown_lines: HashMap<&str, Vec<String>> = HashMap::new();
    let mut exact: HashMap<String, Vec<String>> = HashMap::new();
    let mut matched_by: HashMap<String, Vec<String>> = HashMap::new();
    for (path, list) in hunks {
        if change.generated(path) {
            continue;
        }
        let text = files.get(path).unwrap_or(&no_lines);
        let theirs = told.hunks.get(path);
        for hunk in list {
            let lines = story::changed_lines(text, hunk);
            for t in theirs.into_iter().flatten() {
                if t.lines == lines {
                    exact.entry(t.id.clone()).or_default().push(hunk.id.clone());
                    matched_by
                        .entry(hunk.id.clone())
                        .or_default()
                        .push(t.id.clone());
                }
            }
            shown_lines.insert(hunk.id.as_str(), lines);
        }
    }
    let only = |list: Option<&Vec<String>>| -> Option<String> {
        match list.map(Vec::as_slice) {
            Some([one]) => Some(one.clone()),
            _ => None,
        }
    };

    let mut goes: Vec<(String, Goes, HunkNote)> = Vec::new();
    let mut left_out: Vec<LeftOut> = Vec::new();
    let mut left = Count::default();
    for (path, &(added, deleted)) in &totals {
        let list = hunks.get(path).unwrap_or(&none);
        if let Some(made) = change.made(path) {
            left_out.push(LeftOut {
                path: path.clone(),
                why: made.word().to_string(),
            });
            left.add(Count {
                files: 1,
                hunks: list.len(),
                added,
                deleted,
            });
            continue;
        }
        let of_tests = order::kind(path) == FileKind::Tests;
        let theirs = told.hunks.get(path);
        for hunk in list {
            let lines = &shown_lines[hunk.id.as_str()];
            // Of told hunks alike, the one of its own id first, so two
            // identical edits keep the chapters each was given.
            let same = matched_by
                .get(&hunk.id)
                .and_then(|ids| ids.iter().find(|id| **id == hunk.id).or(ids.first()))
                .and_then(|id| theirs.into_iter().flatten().find(|t| t.id == *id));
            // Else the told hunk sharing the most lines, half of this one's
            // at least: its chapter, but not its note.
            let near = || {
                theirs
                    .into_iter()
                    .flatten()
                    .map(|t| (shared(&t.lines, lines), t))
                    .filter(|(n, _)| *n > 0 && n * 2 >= lines.len())
                    .max_by_key(|(n, _)| *n)
                    .map(|(_, t)| t)
            };
            let (from, note) = match same {
                Some(t) => (Some(t), t.note.clone()),
                None => (near(), String::new()),
            };
            let test = of_tests || from.is_some_and(|t| t.test);
            // Unneeded, by the look, where this hunk and the one told
            // match each other whole and only each other.
            let cut = only(matched_by.get(&hunk.id))
                .filter(|t| only(exact.get(t)).as_deref() == Some(hunk.id.as_str()))
                .and_then(|t| told.habits.cut.iter().find(|c| c.id == t));
            let place = match from {
                _ if test => Goes::Tests,
                _ if cut.is_some() => Goes::Cut,
                Some(t) if t.chapter > 0 => Goes::Told(t.chapter),
                _ => Goes::Also,
            };
            // Its test, where this hunk and the test each match exactly one
            // hunk shown.
            let tested_by = only(matched_by.get(&hunk.id))
                .filter(|t| only(exact.get(t)).as_deref() == Some(hunk.id.as_str()))
                .and_then(|t| theirs.into_iter().flatten().find(|h| h.id == t))
                .and_then(|t| t.tested_by.clone())
                .and_then(|test| {
                    only(exact.get(&test))
                        .filter(|shown| only(matched_by.get(shown)).as_ref() == Some(&test))
                });
            goes.push((
                path.clone(),
                place,
                HunkNote {
                    id: hunk.id.clone(),
                    run: hunk.run,
                    old_start: hunk.old_start,
                    old_count: hunk.old_count,
                    new_start: hunk.new_start,
                    new_count: hunk.new_count,
                    chapter: 0,
                    note: match cut {
                        _ if place == Goes::Also || test => String::new(),
                        Some(c) if place == Goes::Cut => c.why.clone(),
                        _ => note,
                    },
                    test,
                    tested_by,
                    lines: lines.clone(),
                    added: hunk.added,
                    deleted: hunk.deleted,
                },
            ));
        }
    }
    // Files with no hunk: in the chapter that names them, else Tests or
    // Also changed.
    let mut whole: Vec<(String, Goes)> = Vec::new();
    for path in totals.keys() {
        if change.generated(path) || hunks.get(path).is_some_and(|l| !l.is_empty()) {
            continue;
        }
        let place = match told.named.get(path) {
            Some(&n) if n > 0 && n <= told.told() => Goes::Told(n),
            _ if order::kind(path) == FileKind::Tests => Goes::Tests,
            _ => Goes::Also,
        };
        whole.push((path.clone(), place));
    }

    // Number Also changed and Tests after the chapters told, each only
    // when it holds something.
    // A schema entity stays only while each hunk it cites matches one
    // shown by their changed lines, which its facts were checked against:
    // the one of its own id, so two identical edits to two tables keep
    // both, else the one that matches it alone.
    let shown_as = |id: &str| -> Option<String> {
        let same = exact
            .get(id)
            .is_some_and(|shown| shown.iter().any(|s| s == id));
        if same {
            return Some(id.to_string());
        }
        only(exact.get(id)).filter(|shown| only(matched_by.get(shown)).as_deref() == Some(id))
    };
    // A shown hunk's lines, each with its mark, led by its header's.
    let lines_of = |id: &str| -> Option<String> {
        let (path, hunk) = hunks
            .iter()
            .find_map(|(path, list)| list.iter().find(|h| h.id == id).map(|h| (path, h)))?;
        Some(story::marked_lines(files.get(path)?, hunk))
    };
    let mut chapters: Vec<Chapter> = told
        .chapters
        .iter()
        .filter(|c| c.kind == Kind::Told)
        .map(|c| Chapter {
            schema: c
                .schema
                .iter()
                .filter_map(|e| schema::place(e, &shown_as, &lines_of))
                .collect(),
            ..c.clone()
        })
        .collect();
    let holds =
        |g: Goes| goes.iter().any(|(_, x, _)| *x == g) || whole.iter().any(|(_, x)| *x == g);
    let mut number = |g: Goes, title: &str, kind: Kind| -> usize {
        if !holds(g) {
            return 0;
        }
        chapters.push(Chapter {
            title: title.into(),
            kind,
            ..Default::default()
        });
        chapters.len()
    };
    let also = number(Goes::Also, ALSO, Kind::Also);
    let cut = number(Goes::Cut, CUT, Kind::Cut);
    let tests = number(Goes::Tests, TESTS, Kind::Tests);
    let to_n = |g: Goes| match g {
        Goes::Told(n) => n,
        Goes::Also => also,
        Goes::Cut => cut,
        Goes::Tests => tests,
    };

    let mut out = Story {
        case: told.case.clone(),
        chapters,
        flow: told.flow,
        edges: told.edges.clone(),
        example: told.example.clone(),
        missed: told.missed,
        model: told.model.clone(),
        from_plan: told.from_plan,
        told_at: told.told_at,
        told_on: told.told_on.clone(),
        habits: told.habits.clone(),
        left_out,
        left,
        ..Default::default()
    };
    out.counts = vec![Count::default(); out.chapters.len()];
    for (path, g, mut note) in goes {
        note.chapter = to_n(g);
        out.hunks.entry(path).or_default().push(note);
    }
    for (path, g) in &whole {
        out.named.insert(path.clone(), to_n(*g));
    }
    // Each file's home: the chapter holding most of its changed lines,
    // the earlier on a tie; its lines the hunks don't count counted
    // there.
    for (path, &(added, deleted)) in &totals {
        if change.generated(path) {
            continue;
        }
        let home = match out.hunks.get(path).filter(|l| !l.is_empty()) {
            Some(list) => {
                let mut by: BTreeMap<usize, usize> = BTreeMap::new();
                for h in list {
                    *by.entry(h.chapter).or_default() += h.added + h.deleted;
                }
                let most = by.values().copied().max().unwrap_or(0);
                by.into_iter()
                    .find(|(_, n)| *n == most)
                    .map_or(0, |(c, _)| c)
            }
            None => out.named.get(path).copied().unwrap_or(0),
        };
        out.home.insert(path.clone(), home);
        let list = out.hunks.get(path).map(Vec::as_slice).unwrap_or(&[]);
        let (mut a, mut d) = (0, 0);
        for h in list {
            let c = &mut out.counts[h.chapter - 1];
            c.hunks += 1;
            c.added += h.added;
            c.deleted += h.deleted;
            a += h.added;
            d += h.deleted;
        }
        let c = &mut out.counts[home - 1];
        c.files += 1;
        c.added = (c.added + added).saturating_sub(a);
        c.deleted = (c.deleted + deleted).saturating_sub(d);
    }
    for c in &out.counts {
        out.total.add(*c);
    }
    // The example kept only where its test case is still in a test hunk
    // of the diff shown, which may be newer than the one told.
    story::check_example(&mut out, files, hunks);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Entry, Section};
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

    fn change(diff: &str, entries: Vec<Entry>) -> Change {
        Change {
            diff: diff.into(),
            entries,
            ..Default::default()
        }
    }

    fn told(change: &Change, answer: serde_json::Value) -> Story {
        let (entries, files, hunks) = story::told_of(change);
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        story::parse(&answer.to_string(), &paths, &files, &hunks).unwrap()
    }

    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\n@@ -1 +1 @@\n-x\n+y\n@@ -9 +9,2 @@\n-p\n+q\n+r\n\
diff --git a/src/b.rs b/src/b.rs\n@@ -1 +1 @@\n-m\n+n\n\
diff --git a/src/c.rs b/src/c.rs\n@@ -3,0 +4 @@\n+odd\n\
diff --git a/tests/a.rs b/tests/a.rs\n@@ -1,0 +1,3 @@\n+fn a() {\n+    y();\n+}\n\
diff --git a/Cargo.lock b/Cargo.lock\n@@ -1 +1 @@\n-v1\n+v2\n";

    fn entries() -> Vec<Entry> {
        vec![
            entry("src/a.rs", 3, 2),
            entry("src/b.rs", 1, 1),
            entry("src/c.rs", 1, 0),
            entry("tests/a.rs", 3, 0),
            entry("Cargo.lock", 1, 1),
        ]
    }

    fn answer() -> serde_json::Value {
        json!({
            "title": "Do it", "chapters": [
                { "id": "c1", "title": "Show it", "hunks": [{ "id": "src/a.rs#1", "note": "Shows it." }, "src/b.rs#1"] },
                { "id": "c2", "title": "Keep it", "hunks": ["src/a.rs#2"] },
            ],
            "tests": [{ "id": "tests/a.rs#1", "covers": ["src/a.rs#1"] }],
            "flow": true, "edges": [{ "from": "c2", "to": "c1", "says": "it" }, { "from": "c1", "to": "you", "says": "y" }],
        })
    }

    #[test]
    fn the_chapters_counts_add_up_to_the_header_with_an_unexplained_hunk_and_a_generated_file() {
        let change = change(DIFF, entries());
        let story = place(&told(&change, answer()), &change);
        let titles: Vec<&str> = story.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Show it", "Keep it", ALSO, TESTS]);
        assert_eq!(
            story.hunks["src/c.rs"][0].chapter, 3,
            "unexplained: Also changed"
        );
        assert_eq!(story.hunks["tests/a.rs"][0].chapter, 4);
        assert!(
            !story.hunks.contains_key("Cargo.lock"),
            "its hunks reach no chapter"
        );
        assert_eq!(
            story.total,
            Count {
                files: 4,
                hunks: 5,
                added: 8,
                deleted: 3
            },
            "everything but the generated file"
        );
        let mut sum = Count::default();
        for c in &story.counts {
            sum.add(*c);
        }
        assert_eq!(sum, story.total, "the chapters add up to the header");
        assert_eq!(
            story.left,
            Count {
                files: 1,
                hunks: 1,
                added: 1,
                deleted: 1
            }
        );
        assert_eq!(story.left_out[0].why, "lockfile");
        // src/a.rs has 2 lines in chapter 1 and 3 in chapter 2.
        assert_eq!(story.home["src/a.rs"], 2, "most of its lines");
        assert_eq!(story.counts[0].files, 1, "src/b.rs alone");
        assert_eq!(story.hunks["src/a.rs"][0].note, "Shows it.");
    }

    #[test]
    fn a_tie_goes_to_the_earlier_chapter() {
        let diff = "diff --git a/src/a.rs b/src/a.rs\n@@ -1 +1 @@\n-x\n+y\n@@ -9 +9 @@\n-p\n+q\n\
diff --git a/src/b.rs b/src/b.rs\n@@ -1 +1 @@\n-m\n+n\n";
        let change = change(diff, vec![entry("src/a.rs", 2, 2), entry("src/b.rs", 1, 1)]);
        let story = place(
            &told(
                &change,
                json!({ "chapters": [
                    { "id": "c1", "title": "A", "hunks": ["src/a.rs#2"] },
                    { "id": "c2", "title": "B", "hunks": ["src/a.rs#1", "src/b.rs#1"] },
                ]}),
            ),
            &change,
        );
        assert_eq!(story.home["src/a.rs"], 1);
    }

    #[test]
    fn go_to_its_test_holds_after_an_earlier_hunk_is_added_to_its_test_file() {
        let change_told = change(DIFF, entries());
        let story_told = told(&change_told, answer());
        // Uncommitted: a hunk above the test's, in its file, renumbers it.
        let shown = DIFF.replace(
            "diff --git a/tests/a.rs b/tests/a.rs\n",
            "diff --git a/tests/a.rs b/tests/a.rs\n@@ -0,0 +1 @@\n+use x;\n",
        );
        let mut entries = entries();
        entries[3].additions = 4;
        let shown = change(&shown, entries);
        let story = place(&story_told, &shown);
        let (path, test) = story.test_of("src/a.rs", "src/a.rs#1").expect("its test");
        assert_eq!((path, test.id.as_str()), ("tests/a.rs", "tests/a.rs#2"));
        assert!(story.test_of("src/a.rs", "src/a.rs#2").is_none());
        // Two hunks with the test's lines: neither is taken.
        let twice = DIFF.replace(
            "diff --git a/Cargo.lock",
            "@@ -20,0 +20,3 @@\n+fn a() {\n+    y();\n+}\ndiff --git a/Cargo.lock",
        );
        let story = place(&story_told, &change(&twice, self::entries()));
        assert!(story.test_of("src/a.rs", "src/a.rs#1").is_none());
    }
}
