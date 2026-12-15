use super::*;
use serde_json::json;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn split_reads_renamed_and_conflicted_files_and_the_input_labels_hunks() {
    let (diffs, hunks) = split(&[
        "diff --git a/src/a.js b/src/a.js\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/old.js b/new.js\nrename\ndiff --cc src/both.js\n@@@ -1,1 -1,1 +1,5 @@@\n",
    ]);
    assert!(
        diffs.contains_key("new.js"),
        "a renamed file by its new path"
    );
    assert_eq!(diffs["src/both.js"].len(), 3);
    assert_eq!(diffs["new.js"].len(), 2, "and not under the file before it");
    assert_eq!(
        (hunks["src/a.js"][0].added, hunks["src/a.js"][0].deleted),
        (1, 1)
    );
    let entries = [Entry {
        path: "src/a.js".into(),
        additions: 1,
        deletions: 1,
    }];
    assert_eq!(
        input(&entries, &diffs, &hunks, "", ""),
        "<diff>\n### src/a.js (+1 -1)\ndiff --git a/src/a.js b/src/a.js\n[src/a.js#1] @@ -1 +1 @@\n-x\n+y\n</diff>",
    );
}

#[test]
fn an_answer_cut_short_shows_its_whole_titles_on_the_cover() {
    let cut = r#"{"title": "Do it", "problem": "Today, \"title\": no.", "chapters": [{"id": "c1", "title": "Add the \"pick\" column", "claim": "Says \"title\": \"no\"."}, {"id": "c2", "title": "Default it on"}, {"id": "c3", "title": "Sho"#;
    assert_eq!(
        partial(cut),
        Partial {
            titles: strings(&["Add the \"pick\" column", "Default it on"]),
            started: 3,
        }
    );
    let p = Progress {
        text: cut.into(),
        started: 100,
        ..Progress::default()
    };
    let reading = Reading {
        files: 3,
        additions: 12,
        deletions: 4,
        estimate: None,
        model: "sonnet",
    };
    assert_eq!(
        progress(Some(&p), Some(&reading), "*", 175),
        strings(&[
            "* Sonnet is telling the change as a story   1:15",
            "  Read 3 files (+12 −4)",
            "  ✓ 1. Add the \"pick\" column",
            "  ✓ 2. Default it on",
            "  * 3. …"
        ])
    );
}

#[test]
fn the_cover_says_about_how_long_the_story_should_take() {
    let mut text = String::new();
    for h in 1..=3 {
        text.push_str(&format!(
            "diff --git a/f{h}.js b/f{h}.js\n@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d\n"
        ));
    }
    let (_, hunks) = split(&[&text]);
    assert_eq!(count(&hunks), 6);
    assert_eq!([estimate(0), estimate(100), estimate(474)], [25, 52, 153]);
    let reading = Reading {
        files: 3,
        additions: 6,
        deletions: 6,
        estimate: Some(153),
        model: "",
    };
    let p = Progress {
        text: String::new(),
        started: 100,
        ..Progress::default()
    };
    assert_eq!(
        progress(Some(&p), Some(&reading), "*", 142)[0],
        "* Telling the change as a story   0:42 of about 2:33"
    );
    assert_eq!(
        progress(None, Some(&reading), "*", 142)[0],
        "* Telling the change as a story"
    );
}

#[test]
fn the_model_reads_every_hunk_of_a_long_file_and_the_key_holds_the_generated_files() {
    let mut long = strings(&[
        "diff --git a/src/big.js b/src/big.js",
        "--- a/src/big.js",
        "+++ b/src/big.js",
    ]);
    for h in 1..=20 {
        long.push(format!(
            "@@ -{},30 +{},30 @@ function f{h}()",
            h * 100,
            h * 100
        ));
        for i in 1..=30 {
            long.push(format!("+{}{i}", "x".repeat(200)));
        }
    }
    let small = "diff --git a/src/small.js b/src/small.js\n@@ -1 +1,2 @@\n-a\n+b\n+b2\n";
    let staged = format!("{}\n{small}", long.join("\n"));
    let unstaged = "diff --git a/src/small.js b/src/small.js\n@@ -5,0 +6,2 @@\n+c\n+d\n";
    let (diffs, hunks) = split(&[&staged, unstaged]);
    let runs: Vec<(String, usize, usize, usize, usize)> = hunks["src/small.js"]
        .iter()
        .map(|h| (h.id.clone(), h.run, h.new_start, h.new_count, h.size))
        .collect();
    assert_eq!(
        runs,
        vec![
            ("src/small.js#1".into(), 1, 1, 2, 3),
            ("src/small.js#2".into(), 2, 6, 2, 2)
        ],
    );
    let raw = format!(
        "aaa\0Add the field\0Because the API needs it.\n\nCo-Authored-By: X <x@y>\n\x1e\nbbb\0Fix it\0{}\x1e\n",
        "y".repeat(2000)
    );
    let messages = commits(&raw);
    let entries = [
        Entry {
            path: "src/big.js".into(),
            additions: 600,
            deletions: 0,
        },
        Entry {
            path: "src/small.js".into(),
            additions: 3,
            deletions: 1,
        },
    ];
    let text = input_within(&entries, &diffs, &hunks, &messages, "", 20_000);
    assert!(text.len() <= 20_000, "under the limit ({})", text.len());
    for h in 1..=20 {
        assert!(text.contains(&format!("[src/big.js#{h}] @@ -{},30", h * 100)));
    }
    assert!(
        Regex::new(r"… \d+ more lines in this hunk")
            .unwrap()
            .is_match(&text)
    );
    assert!(
        text.starts_with("<commits>\n- Add the field\n  Because the API needs it.\n- Fix it\n")
    );
    assert!(!messages.contains("Co-Authored-By"), "trailers left out");
    assert!(messages.len() < 1600 + 60, "a long body cut");
    let a = strings(&["a"]);
    let k1 = key("/r", &a, "diff", &messages, &[]);
    assert_ne!(
        k1,
        key("/r", &a, "diff", &commits("aaa\0Add it\0\x1e"), &[])
    );
    assert_ne!(
        k1,
        key("/r", &a, "diff", &messages, &strings(&["a"])),
        "a file newly marked generated"
    );
    assert_eq!(k1, key("/r", &a, "diff", &messages, &[]));
}

#[test]
fn the_plan_is_given_as_context_only_when_there_is_one() {
    let diff = "diff --git a/src/a.js b/src/a.js\n@@ -1 +1 @@\n-x\n+y\n";
    let (diffs, hunks) = split(&[diff]);
    let entries = [Entry {
        path: "src/a.js".into(),
        additions: 1,
        deletions: 1,
    }];
    let plan = context("# Plan\n\nSolve the thing.\n");
    assert_eq!(plan, "<context>\n# Plan\n\nSolve the thing.\n</context>");
    let with = input(
        &entries,
        &diffs,
        &hunks,
        "<commits>\n- Do it\n</commits>",
        &plan,
    );
    assert!(with.starts_with("<commits>\n- Do it\n</commits>\n\n<context>\n# Plan"));
    assert!(with.contains("</context>\n\n<diff>\n"));
    let without = input(&entries, &diffs, &hunks, "", &context("  \n"));
    assert!(without.starts_with("<diff>\n"));
    let long = context(&"x".repeat(CONTEXT_CHARS + 50));
    assert!(long.contains(&format!("{} …\n</context>", "x".repeat(CONTEXT_CHARS))));
    assert_eq!(plan_context(Some("Plans/Plan - x.md")), "");
    assert_eq!(plan_context(None), "");
}

const DIFF: &str = "diff --git a/src/map.ts b/src/map.ts\n@@ -1 +1,2 @@\n-a\n+b\n+c\n@@ -9 +10 @@\n-p\n+q\n\
diff --git a/src/server.ts b/src/server.ts\n@@ -1 +1 @@\n-m\n+n\n\
diff --git a/tests/map.spec.ts b/tests/map.spec.ts\n@@ -1,0 +1,4 @@\n+test(\"draws Other last\", () => {\n+  const zips = [1, 2];\n+  expect(draw(zips)).toBe(\"Other\");\n+});\n";

fn parsed(answer: serde_json::Value) -> Story {
    let (files, hunks) = split(&[DIFF]);
    let paths = strings(&["src/map.ts", "src/server.ts", "tests/map.spec.ts"]);
    let mut story = parse(&answer.to_string(), &paths, &files, &hunks).unwrap();
    check_example(&mut story, &files, &hunks);
    story
}

fn answer() -> serde_json::Value {
    json!({
        "title": "Fold small ZIPs into Other", "problem": "Today,  a ZIP shows alone.", "before": "Each shows.", "after": "Other shows.",
        "why": "Privacy.", "instead": "of hiding them, since counts matter.", "watch": "The floor.",
        "example": { "file": "tests/map.spec.ts", "test": "draws Other last", "name": "two ZIPs", "input": "Two ZIPs.", "output": "One Other." },
        "chapters": [
            { "id": "c1", "title": "Map draws Other", "claim": "The map draws it.", "how": "draw() folds.", "why": "", "decided": "Last.", "instead": "of first", "watch": "",
              "hunks": [{ "id": "src/map.ts#1", "note": "Folds them." }, "map.ts#2"], "files": [] },
            { "id": "c2", "title": "Server folds", "hunks": ["src/server.ts#1"] },
        ],
        "flow": true, "edges": [{ "from": "c2", "to": "c1", "says": "floor 5" }, { "from": "c1", "to": "you", "says": "Other: 3" }],
        "tests": [{ "id": "tests/map.spec.ts#1", "covers": ["src/map.ts#1"] }],
    })
}

#[test]
fn the_answer_becomes_the_case_the_chapters_the_plan_and_the_tests() {
    let story = parsed(answer());
    assert_eq!(story.case.problem, "Today, a ZIP shows alone.");
    let titles: Vec<&str> = story.chapters.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["Map draws Other", "Server folds"]);
    assert_eq!(
        story.hunks["src/map.ts"][1].chapter, 1,
        "an id without its folders"
    );
    assert!(story.hunks["tests/map.spec.ts"][0].test);
    assert_eq!(story.hunks["tests/map.spec.ts"][0].chapter, 0);
    assert_eq!(
        story.hunks["src/map.ts"][0].tested_by.as_deref(),
        Some("tests/map.spec.ts#1")
    );
    assert_eq!(story.hunks["src/map.ts"][0].lines, ["-a", "+b", "+c"]);
    assert!(story.flow);
    let edges: Vec<(usize, usize, &str)> = story
        .edges
        .iter()
        .map(|e| (e.from, e.to, e.says.as_str()))
        .collect();
    assert_eq!(edges, [(2, 1, "floor 5"), (1, 0, "Other: 3")]);
    assert!(
        story.example.is_some(),
        "its test is in a changed test hunk"
    );
}

#[test]
fn a_long_sentence_is_kept_whole_and_only_a_runaway_line_or_a_long_title_is_cut() {
    let sentence = |n: usize| format!("{}.", "word ".repeat(n / 5).trim_end());
    let long = sentence(350);
    let runaway = sentence(700);
    let mut a = answer();
    a["chapters"][0]["how"] = json!(long);
    a["chapters"][0]["why"] = json!(long);
    a["watch"] = json!(long);
    a["chapters"][0]["claim"] = json!(runaway);
    a["title"] = json!(sentence(300));
    let story = parsed(a);
    let chapter = &story.chapters[0];
    assert_eq!(chapter.how, long, "a 350-character how shows whole");
    assert_eq!(chapter.why, long);
    assert_eq!(story.case.watch, long);
    assert!(chapter.claim.ends_with("word…"), "cut at a word");
    assert!(chapter.claim.chars().count() <= LINE_CHARS + 1);
    assert!(story.case.title.ends_with("word…"));
    assert!(story.case.title.chars().count() <= TITLE_CHARS + 1);
}

#[test]
fn an_example_whose_test_is_not_in_a_changed_test_hunk_is_dropped() {
    let mut a = answer();
    a["example"]["test"] = json!("draws Other first");
    assert_eq!(parsed(a).example, None, "a test the diff doesn't change");
    let mut a = answer();
    a["example"]["file"] = json!("src/map.ts");
    a["example"]["test"] = json!("b");
    assert_eq!(parsed(a).example, None, "a line of the code, not of a test");
}

#[test]
fn the_markdown_tells_the_case_the_plan_and_each_chapter() {
    let story = parsed(answer());
    let read = Read::default();
    let md = markdown(&story, &read, None);
    assert!(md.starts_with("# Fold small ZIPs into Other\n"), "{md}");
    assert!(md.contains("**Problem:** Today, a ZIP shows alone."));
    assert!(md.contains(
        "- 2. Server folds → 1. Map draws Other (floor 5)\n- 1. Map draws Other → you (Other: 3)"
    ));
    assert!(md.contains("## 1. Map draws Other"));
    assert!(md.contains("Decided: Last.\nInstead of first"));
    assert!(
        md.contains("  - `src/map.ts:1` Folds them.; tested at `tests/map.spec.ts:1`"),
        "{md}"
    );
    let mut flat = story.clone();
    flat.flow = false;
    assert!(
        markdown(&flat, &read, None).contains("**Plan:**\n\n1. Map draws Other\n2. Server folds\n")
    );
}

#[test]
fn the_markdown_says_when_the_story_was_told_and_the_change_read() {
    let at = 1_700_000_000_000;
    let read = Read {
        at: at + 60_000,
        commit: "a1b2c3d4e5f6".into(),
        uncommitted: false,
    };
    let mut story = parsed(answer());
    story.model = "sonnet".into();
    story.told_at = Some(at);
    story.told_on = Some("a1b2c3d4e5f6".into());
    let (told, then) = (said_at(at), said_at(at + 60_000));
    let line = |story: &Story| {
        markdown(story, &read, None)
            .lines()
            .nth(2)
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(
        line(&story),
        format!("Told by Sonnet at {told} on a1b2c3d. Read at {then} on a1b2c3d.")
    );
    // Told at another commit, after a rebase that left the diff as it was.
    story.told_on = Some("9f8e7d6c5b4a".into());
    assert_eq!(
        line(&story),
        format!(
            "Told by Sonnet at {told} on 9f8e7d6 · the same change. Read at {then} on a1b2c3d."
        )
    );
    // One kept before its commit was: no "on".
    story.told_on = None;
    story.model.clear();
    assert_eq!(
        line(&story),
        format!("Told at {told}. Read at {then} on a1b2c3d.")
    );
}

#[test]
fn an_answer_naming_no_hunk_of_this_diff_is_none() {
    let (files, hunks) = split(&[DIFF]);
    let paths = strings(&["src/map.ts"]);
    let answer =
        json!({ "chapters": [{ "title": "", "hunks": ["x.rs#1", "y.rs#2"] }] }).to_string();
    let err = parse(&answer, &paths, &files, &hunks).unwrap_err();
    assert!(err.unwrap().contains("0 of 2 ids matched"));
    assert_eq!(parse("not json", &paths, &files, &hunks), Err(None));
}

#[test]
fn the_model_is_sonnet_past_twenty_files_or_1500_lines_by_size_or_as_chosen() {
    assert_eq!(model_by(Some("size"), 21, 10, false), "sonnet");
    assert_eq!(model_by(Some("size"), 5, 1501, false), "sonnet");
    assert_eq!(model_by(Some("size"), 5, 200, false), "haiku");
    assert_eq!(model_by(None, 20, 1500, false), "haiku");
    assert_eq!(model_by(Some("haiku"), 40, 9000, false), "haiku");
    assert_eq!(model_by(Some("sonnet"), 1, 2, false), "sonnet");
    assert_eq!(model_by(Some("sonnet"), 40, 9000, true), "haiku");
    assert_eq!(model_name("sonnet"), "Sonnet");
}
