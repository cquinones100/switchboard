//! Vim's search in the file view and the Story view's column, the
//! column's Vim, and gd, gr and Ctrl-O over the diff's files.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::tests::{enter, entry, opts, press, story_app};
use super::{App, Focus, Msg};
use crate::git::{self, Change};

const LIB: &str = "pub fn limit(n: u32) -> u32 {\n    n.min(10)\n}\n";
const MAIN: &str = "fn main() {\n    let a = limit(3);\n    let b = limit(4);\n    println!(\"{a} {b}\");\n    twice();\n}\nfn twice() {}\n";
const OTHER: &str = "fn twice() {}\n";

/// A change adding three Rust files, and what it sends back.
fn rust_app() -> (App, Receiver<Msg>) {
    let (tx, rx) = channel();
    let mut app = App::new(opts(), 120, 30, tx);
    let mut diff = String::new();
    let mut entries = Vec::new();
    for (p, text) in [
        ("src/main.rs", MAIN),
        ("src/lib.rs", LIB),
        ("src/other.rs", OTHER),
    ] {
        let n = text.lines().count();
        diff.push_str(&format!(
            "diff --git a/{p} b/{p}\n--- /dev/null\n+++ b/{p}\n@@ -0,0 +1,{n} @@\n"
        ));
        for line in text.lines() {
            diff.push_str(&format!("+{line}\n"));
        }
        app.give_text("R", p, Some(text.into()));
        entries.push(entry(p, 'A', n, 0));
    }
    app.loaded(Change {
        top: PathBuf::from("/repo"),
        base: "origin/main".into(),
        why: git::Why::default(),
        left: "L".into(),
        right: "R".into(),
        entries,
        diff,
        staged: None,
        raw_commits: String::new(),
        uncommitted: None,
        marked: Default::default(),
        unmerged: false,
        branch: None,
    });
    (app, rx)
}

/// `path` shown, its side with the keys, the cursor on its first line.
fn show(app: &mut App, path: &str) {
    let at = app
        .order
        .iter()
        .position(|&i| app.entries()[i].path == path)
        .expect("listed");
    app.show_at(at);
    app.focus = app.main_side();
    press(app, "gg");
}

/// The shown side's line under the cursor.
fn cursor_line(app: &mut App) -> String {
    let text = app.side_text(app.focus == Focus::New);
    text[app.cur].clone()
}

fn said(app: &App) -> String {
    app.message
        .as_ref()
        .map(|(m, _)| m.clone())
        .unwrap_or_default()
}

/// The files gd and gr read, taken in as they come back.
fn settle(app: &mut App, rx: &Receiver<Msg>) {
    while let Ok(msg) = rx.recv_timeout(Duration::from_secs(10)) {
        let read = matches!(msg, Msg::Sources(..));
        app.event(msg);
        if read {
            return;
        }
    }
    panic!("the files were never read");
}

fn ctrl(app: &mut App, c: char) {
    app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

#[test]
fn slash_searches_the_side_with_the_keys_and_n_and_n_step_through_wrapping() {
    let (mut app, _rx) = rust_app();
    show(&mut app, "src/main.rs");
    press(&mut app, "/limit");
    assert!(app.prompt.is_some(), "the search line is open");
    enter(&mut app);
    assert!(app.prompt.is_none());
    assert!(cursor_line(&mut app).contains("limit(3)"));
    press(&mut app, "n");
    assert!(cursor_line(&mut app).contains("limit(4)"));
    press(&mut app, "n");
    assert!(
        cursor_line(&mut app).contains("limit(3)"),
        "wraps to the top"
    );
    press(&mut app, "N");
    assert!(cursor_line(&mut app).contains("limit(4)"));
    press(&mut app, "gg?limit");
    enter(&mut app);
    assert!(
        cursor_line(&mut app).contains("limit(4)"),
        "? searches back"
    );
    press(&mut app, "/nowhere");
    enter(&mut app);
    assert_eq!(said(&app), "E486: Pattern not found: nowhere");
    // Esc closes the line with nothing searched; H is typed into it.
    press(&mut app, "/H");
    assert_eq!(
        app.prompt.as_ref().map(|(p, _)| p.line()),
        Some("/H".into())
    );
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.prompt.is_none());
}

#[test]
fn slash_in_the_file_list_still_filters_it() {
    let (mut app, _rx) = rust_app();
    assert_eq!(app.focus, Focus::List);
    press(&mut app, "/lib");
    assert!(app.filtering && app.prompt.is_none());
    assert_eq!(app.path_filter, "lib");
}

#[test]
fn gd_goes_to_a_definition_in_another_file_and_ctrl_o_comes_back() {
    let (mut app, rx) = rust_app();
    show(&mut app, "src/main.rs");
    press(&mut app, "/limit");
    enter(&mut app);
    press(&mut app, "gd");
    settle(&mut app, &rx);
    assert_eq!(app.current().map(|e| e.path.as_str()), Some("src/lib.rs"));
    assert!(cursor_line(&mut app).contains("pub fn limit"));
    assert_eq!(app.col, "pub fn ".len(), "on the name");
    ctrl(&mut app, 'o');
    assert_eq!(app.current().map(|e| e.path.as_str()), Some("src/main.rs"));
    assert!(cursor_line(&mut app).contains("limit(3)"));
    // Defined twice: a picker of both.
    press(&mut app, "/twice");
    enter(&mut app);
    press(&mut app, "gd");
    let shown = super::tests::screen(&mut app);
    assert!(app.menu.is_some());
    assert!(
        shown.iter().any(|l| l.contains("src/main.rs:7")),
        "{shown:#?}"
    );
    assert!(shown.iter().any(|l| l.contains("src/other.rs:1")));
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    // Defined nowhere in the diff.
    press(&mut app, "/min");
    enter(&mut app);
    show(&mut app, "src/lib.rs");
    press(&mut app, "j/min");
    enter(&mut app);
    press(&mut app, "gd");
    assert_eq!(said(&app), "min isn't defined in this diff");
}

#[test]
fn gr_lists_every_whole_word_use_across_the_files_and_says_when_there_are_none() {
    let (mut app, rx) = rust_app();
    show(&mut app, "src/main.rs");
    press(&mut app, "/limit");
    enter(&mut app);
    press(&mut app, "gr");
    settle(&mut app, &rx);
    let shown = super::tests::screen(&mut app);
    assert!(app.menu.is_some());
    assert!(
        shown.iter().any(|l| l.contains("src/main.rs:3")),
        "{shown:#?}"
    );
    assert!(shown.iter().any(|l| l.contains("src/lib.rs:1")));
    assert!(
        !shown.iter().any(|l| l.contains("src/main.rs:2")),
        "not the cursor's own"
    );
    // Enter goes to the one chosen, which Ctrl-O comes back from.
    enter(&mut app);
    assert!(app.menu.is_none());
    let line = cursor_line(&mut app);
    assert!(
        line.contains("limit") && !line.contains("limit(3)"),
        "{line}"
    );
    ctrl(&mut app, 'o');
    assert!(cursor_line(&mut app).contains("limit(3)"));
    press(&mut app, "gg/main");
    enter(&mut app);
    press(&mut app, "gr");
    assert_eq!(said(&app), "No other uses of main in this diff");
}

#[test]
fn the_story_column_moves_by_vim_with_a_cursor_that_has_a_column() {
    let mut app = story_app();
    assert!(app.on_story());
    super::tests::screen(&mut app);
    ctrl(&mut app, 'w');
    press(&mut app, "l");
    assert_eq!(app.focus, Focus::New);
    let lines = app.column_lines();
    let row = lines
        .iter()
        .position(|l| l.contains("The event page lists signups"))
        .expect("the case's Before");
    // To the row, then w and $ along it.
    app.reader.cur = row;
    app.reader.col = 0;
    press(&mut app, "0w");
    assert_eq!(app.reader.cur, row);
    let after_w = app.reader.col;
    assert!(after_w > 0);
    press(&mut app, "$");
    assert!(app.reader.col > after_w);
    // / finds a word further down the column.
    let want = lines
        .iter()
        .position(|l| l.contains("Decision"))
        .expect("the plan");
    press(&mut app, "gg/Decision");
    enter(&mut app);
    assert_eq!(app.reader.cur, want);
    assert!(super::tests::screen(&mut app).len() > 1);
}
