//! A reader's Vim in a side of the diff and the Story view's column, the
//! menus' Paste into Claude's prompt, and what a right click and a drag do.

use std::path::PathBuf;
use std::sync::mpsc::channel;

use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use ratatui::style::Color;

use super::actions::Where;
use super::reading::Does;
use super::tests::{
    DOWN, DRAG, UP, app, clipboard, draw, enter, entry, mouse, opts, place_of, press, screen,
    special, story_app,
};
use super::{App, Focus};
use crate::git::{self, Change};

const RIGHT: MouseEventKind = MouseEventKind::Down(MouseButton::Right);

/// The diff with a side of a file having the keys, or the story's column.
fn reading(column: bool) -> App {
    let mut app = if column { story_app() } else { app() };
    if !column {
        press(&mut app, "j");
    }
    special(&mut app, KeyCode::Tab);
    let at = if column { Where::Column } else { Where::Side };
    assert_eq!(app.keys_at(), at);
    app
}

/// The column's cursor on chapter 1's first line of a change, which has a
/// menu.
fn on_a_change(app: &mut App) {
    app.go_to_section(1);
    for _ in 0..200 {
        if matches!(
            app.row_at_cur().map(|r| r.does),
            Some(Does::Change { .. } | Does::File { .. })
        ) {
            return;
        }
        press(app, "j");
    }
    panic!("no change in the column");
}

fn menu_text(app: &mut App) -> String {
    assert!(app.menu.is_some(), "no menu");
    screen(app).join("\n")
}

fn said(app: &App) -> String {
    app.message
        .as_ref()
        .map(|(m, _)| m.clone())
        .unwrap_or_default()
}

#[test]
fn a_dropped_key_marks_nothing_and_edits_nothing_and_m_opens_the_views_menu() {
    for column in [false, true] {
        let mut app = reading(column);
        press(&mut app, "l");
        let before = (app.cur, app.col, app.reader.cur, app.reader.col);
        let shown = screen(&mut app);
        for k in [
            "i", "a", "o", "I", "A", "O", ":", "p", "P", ".", "x", "d", "u", "r", "\"", "@",
        ] {
            press(&mut app, k);
            assert!(app.menu.is_none(), "{k} opened a menu");
            assert!(app.prompt.is_none(), "{k} opened the command line");
            assert_eq!(said(&app), "", "{k} said something");
            assert!(!app.vim_waiting(), "{k} waits for another key");
            let now = (app.cur, app.col, app.reader.cur, app.reader.col);
            assert_eq!(now, before, "{k} moved the cursor");
        }
        assert_eq!(screen(&mut app), shown, "nothing changed on the screen");
        // m is the view's menu, never a mark: the letter after it goes to
        // the menu's search.
        press(&mut app, "m");
        let text = menu_text(&mut app);
        assert!(text.contains("Go to its definition"), "{text}");
        press(&mut app, "a");
        assert!(app.menu.is_some());
        special(&mut app, KeyCode::Esc);
        assert!(app.menu.is_none());
        // A reader's keys still move.
        press(&mut app, "gg");
        press(&mut app, "w");
        assert!(
            app.col > 0 || app.reader.col > 0,
            "w moves in the {}",
            if column { "column" } else { "side" }
        );
    }
}

#[test]
fn yy_yj_and_v_with_a_motion_copy_the_lines_and_slash_searches() {
    let mut app = app();
    special(&mut app, KeyCode::Tab);
    press(&mut app, "gg");
    let lines = app.side_text(true);
    press(&mut app, "yy");
    assert_eq!(said(&app), "Copied 1 line");
    assert_eq!(clipboard(&mut app), lines[0]);
    press(&mut app, "yj");
    assert_eq!(said(&app), "Copied 2 lines");
    assert_eq!(clipboard(&mut app), lines[..2].join("\n"));
    press(&mut app, "vjy");
    assert_eq!(said(&app), "Copied 2 lines");
    press(&mut app, "/");
    assert!(app.prompt.is_some(), "/ opens the search");
    special(&mut app, KeyCode::Esc);

    let mut column = reading(true);
    press(&mut column, "gg");
    press(&mut column, "yy");
    assert_eq!(said(&column), "Copied 1 line");
    press(&mut column, "Vjy");
    assert_eq!(said(&column), "Copied 2 lines");
    press(&mut column, "/");
    assert!(column.prompt.is_some(), "/ opens the column's search");
}

#[test]
fn the_line_s_menu_and_the_view_s_menu_offer_paste_into_claude_s_prompt_in_the_workspace() {
    const PASTE: &str = "Paste into Claude's prompt";
    // A side's line: Enter opens its menu, titled with its place.
    let mut side = reading(false);
    side.opts.server = true;
    enter(&mut side);
    let text = menu_text(&mut side);
    let place = format!("{}:", side.current().unwrap().path);
    for label in [
        place.as_str(),
        "Copy its place (path:line)",
        "Copy a link on GitHub",
        PASTE,
        "M-c",
    ] {
        assert!(text.contains(label), "{label}: {text}");
    }
    special(&mut side, KeyCode::Esc);
    press(&mut side, "m/paste");
    assert!(menu_text(&mut side).contains(PASTE));
    side.menu = None;
    // Taking it with no workspace to answer says so.
    enter(&mut side);
    press(&mut side, "/paste");
    enter(&mut side);
    assert!(side.menu.is_none());
    assert_eq!(said(&side), "Couldn't reach the tab's Claude.");

    // A change's line in the column.
    let mut column = reading(true);
    column.opts.server = true;
    on_a_change(&mut column);
    enter(&mut column);
    let text = menu_text(&mut column);
    assert!(
        text.contains("Show it in Diff") && text.contains(PASTE),
        "{text}"
    );
    special(&mut column, KeyCode::Esc);
    press(&mut column, "m/paste");
    assert!(menu_text(&mut column).contains(PASTE));

    // Alone, with no Claude to paste into, no menu lists it.
    let mut alone = reading(false);
    enter(&mut alone);
    assert!(!menu_text(&mut alone).contains(PASTE));
}

#[test]
fn a_right_click_opens_the_menu_of_what_it_lands_on() {
    // On a side's line: that line's menu, the cursor on it.
    let mut app = app();
    press(&mut app, "j");
    let shown = screen(&mut app);
    let (_, y) = place_of(&shown, "return 2;");
    let x = app.diff_area().x + app.side_widths().0 + 8;
    mouse(&mut app, RIGHT, x, y);
    let text = menu_text(&mut app);
    assert!(
        text.contains("src/a.js:2") && text.contains("Copy a link on GitHub"),
        "{text}"
    );
    assert_eq!(app.focus, Focus::New);
    special(&mut app, KeyCode::Esc);

    // On a selection: Copy, which copies it.
    draw(&mut app);
    mouse(&mut app, DOWN, x, y);
    mouse(&mut app, DRAG, x + 3, y);
    mouse(&mut app, UP, x + 3, y);
    clipboard(&mut app);
    app.message = None;
    mouse(&mut app, RIGHT, x + 1, y);
    let text = menu_text(&mut app);
    assert!(
        text.contains("Selection") && text.contains("Copy"),
        "{text}"
    );
    assert!(
        app.selection.is_some(),
        "the selection stays while the menu is up"
    );
    enter(&mut app);
    assert!(said(&app).starts_with("Copied"), "{}", said(&app));
    assert!(!clipboard(&mut app).is_empty());

    // On a file of the list: chosen, and the view's menu.
    app.selection = None;
    let shown = screen(&mut app);
    let (lx, ly) = place_of(&shown, "new.js");
    mouse(&mut app, RIGHT, lx, ly);
    assert_eq!(app.current().map(|e| e.path.as_str()), Some("src/new.js"));
    assert!(menu_text(&mut app).contains("Copy path:line"));

    // On an entry of the outline: chosen, and the view's menu.
    let mut story = story_app();
    let item = story.reader.item;
    let shown = screen(&mut story);
    let top = story
        .hits
        .iter()
        .find(|(h, _)| matches!(h, super::reading::Hit::Item(i) if *i != item));
    let (hit, rect) = top.cloned().expect("another entry");
    let super::reading::Hit::Item(i) = hit else {
        unreachable!()
    };
    let lead = story.lead();
    mouse(&mut story, RIGHT, rect.x + 1, rect.y + lead);
    assert_eq!(story.reader.item, i, "{shown:?}");
    assert!(menu_text(&mut story).contains("Copy the story as Markdown"));
    special(&mut story, KeyCode::Esc);

    // On a change's line of the column: that line's menu.
    special(&mut story, KeyCode::Tab);
    on_a_change(&mut story);
    screen(&mut story);
    let line = story
        .hits
        .iter()
        .find(|(h, _)| matches!(h, super::reading::Hit::Line(l) if *l == story.reader.cur))
        .map(|(_, r)| *r)
        .expect("the change's line is drawn");
    special(&mut story, KeyCode::Esc);
    let lead = story.lead();
    mouse(&mut story, RIGHT, line.x + 2, line.y + lead);
    assert!(menu_text(&mut story).contains("Show it in Diff"));
}

#[test]
fn paste_into_claude_s_prompt_on_a_drag_names_the_lines_it_covers() {
    let mut app = long_file();
    app.opts.server = true;
    let shown = screen(&mut app);
    let (_, y) = place_of(&shown, "first");
    let x = app.diff_area().x + app.side_widths().0 + 8;
    mouse(&mut app, DOWN, x, y);
    mouse(&mut app, DRAG, x + 2, y + 2);
    mouse(&mut app, UP, x + 2, y + 2);
    mouse(&mut app, RIGHT, x + 1, y + 1);
    assert!(menu_text(&mut app).contains("Paste into Claude's prompt"));
    // What Paste names: the drag's lines, as v's.
    app.selection_to_lines();
    let here = app.here_now().expect("a reference");
    assert_eq!(here.places[0].lines, Some((1, 3)), "the drag's three lines");
    assert_eq!(app.focus, Focus::New);
    // Taken, with no workspace to keep it, it says so and lets the
    // selection go.
    app.visual = None;
    app.menu = None;
    mouse(&mut app, DOWN, x, y);
    mouse(&mut app, DRAG, x + 2, y + 2);
    mouse(&mut app, UP, x + 2, y + 2);
    mouse(&mut app, RIGHT, x + 1, y + 1);
    press(&mut app, "/paste");
    enter(&mut app);
    assert_eq!(said(&app), "Couldn't reach the tab's Claude.");
    assert!(app.selection.is_none() && app.visual.is_none());
    assert_eq!(app.here_told, None, "told again after the next draw");
}

#[test]
fn yy_copies_the_file_s_lines_a_tab_a_tab() {
    let mut app = app();
    press(&mut app, "j");
    enter(&mut app);
    app.give_text("R", "src/a.js", Some("if (x) {\n\treturn 2;\n}\n".into()));
    app.files.clear();
    app.lines.clear();
    press(&mut app, "ggyj");
    assert_eq!(clipboard(&mut app), "if (x) {\n\treturn 2;");
    assert_eq!(app.visual, None);
}

#[test]
fn a_right_click_on_v_s_lines_offers_their_place_and_a_list_drag_pastes_its_files() {
    let mut app = app();
    app.opts.server = true;
    press(&mut app, "j");
    enter(&mut app);
    press(&mut app, "ggVj");
    let shown = screen(&mut app);
    let (_, y) = place_of(&shown, "function f() {");
    let x = app.diff_area().x + app.side_widths().0 + 8;
    mouse(&mut app, RIGHT, x, y);
    let text = menu_text(&mut app);
    for label in [
        "Selection",
        "Copy its place (path:line)",
        "Copy a link on GitHub",
        "Paste into Claude's prompt",
    ] {
        assert!(text.contains(label), "{label}: {text}");
    }
    press(&mut app, "/place");
    enter(&mut app);
    assert_eq!(said(&app), "Copied src/a.js:1-2");

    // A drag over the list's files: Paste names them as v there would.
    let mut app = app_listed();
    let shown = screen(&mut app);
    let (x, y) = place_of(&shown, "  README.md   ");
    let x = x + 3;
    let (_, y2) = place_of(&shown, "   src/new.js");
    mouse(&mut app, DOWN, x, y);
    mouse(&mut app, DRAG, x + 4, y2);
    mouse(&mut app, UP, x + 4, y2);
    mouse(&mut app, RIGHT, x + 1, y + 1);
    assert!(menu_text(&mut app).contains("Paste into Claude's prompt"));
    app.selection_to_lines();
    assert_eq!(app.focus, Focus::List);
    let here = app.here_now().expect("a reference");
    assert_eq!(here.places.len(), 3, "the files dragged over: {here:?}");
}

/// The diff in the workspace, the file list with the keys.
fn app_listed() -> App {
    let mut app = app();
    app.opts.server = true;
    app
}

#[test]
fn a_drag_lights_what_it_covers_in_the_column_and_the_outline() {
    for (x, column) in [(40, true), (2, false)] {
        let mut app = story_app();
        draw(&mut app);
        let y = app.column_rect().y + 2;
        mouse(&mut app, DOWN, x, y);
        mouse(&mut app, DRAG, x + 6, y + 1);
        assert!(app.selection.is_some(), "column {column}");
        let lit = Color::Indexed(239);
        let drawn = draw(&mut app);
        let lead = app.lead();
        assert!(
            (x..x + 6).any(|c| drawn[(c, y + lead)].bg == lit),
            "the drag's cells are lit (column {column})"
        );
        mouse(&mut app, UP, x + 6, y + 1);
    }
}

#[test]
fn zc_closes_the_fold_zo_opened_and_za_toggles_it() {
    let mut app = long_file();
    let folds = |app: &mut App| {
        app.screen_lines()
            .iter()
            .filter(|l| matches!(l, super::Line::Fold { .. }))
            .count()
    };
    let before = folds(&mut app);
    assert!(before > 0, "a long file folds");
    // To the first fold, opened.
    while !app.on_fold() {
        press(&mut app, "j");
    }
    press(&mut app, "zo");
    assert_eq!(folds(&mut app), before - 1);
    press(&mut app, "j");
    press(&mut app, "zc");
    assert_eq!(folds(&mut app), before);
    assert!(app.on_fold(), "the cursor on the fold closed");
    press(&mut app, "za");
    assert_eq!(folds(&mut app), before - 1);
    press(&mut app, "za");
    assert_eq!(folds(&mut app), before);
    // The line menu closes it too, for the mouse.
    press(&mut app, "zoj");
    enter(&mut app);
    assert!(menu_text(&mut app).contains("Close its fold"));
    press(&mut app, "/close");
    enter(&mut app);
    assert_eq!(folds(&mut app), before);
}

#[test]
fn the_outline_s_footer_shows_tab() {
    let mut app = story_app();
    let footer = screen(&mut app).pop().unwrap();
    assert!(footer.contains("tab the column"), "{footer:?}");
}

/// A file of 30 lines changed at its first and last, its side with the
/// keys, so the lines between fold.
fn long_file() -> App {
    let old: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    let new = old
        .replace("line 1\n", "first\n")
        .replace("line 30\n", "last\n");
    let mut hunks = String::from("@@ -1,4 +1,4 @@\n-line 1\n+first\n line 2\n line 3\n line 4\n");
    hunks.push_str("@@ -27,4 +27,4 @@\n line 27\n line 28\n line 29\n-line 30\n+last\n");
    file_of(old, new, hunks)
}

/// f.txt changed from `old` to `new` by `hunks`, its side with the keys,
/// the cursor on its first line.
fn file_of(old: String, new: String, hunks: String) -> App {
    let (tx, _rx) = channel();
    let mut app = App::new(opts(), 100, 30, tx);
    let diff = format!("diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n{hunks}");
    app.give_text("L", "f.txt", Some(old));
    app.give_text("R", "f.txt", Some(new));
    app.loaded(Change {
        top: PathBuf::from("/repo"),
        base: "origin/main".into(),
        why: git::Why::default(),
        left: "L".into(),
        right: "R".into(),
        entries: vec![entry("f.txt", 'M', 2, 2)],
        diff,
        staged: None,
        raw_commits: String::new(),
        uncommitted: None,
        marked: Default::default(),
        unmerged: false,
        branch: None,
    });
    special(&mut app, KeyCode::Tab);
    press(&mut app, "gg");
    app
}

#[test]
fn e_in_a_side_and_the_column_is_vim_s_and_widens_no_list() {
    for column in [false, true] {
        let mut app = reading(column);
        let widened = app.list_widened;
        press(&mut app, "ggE");
        assert_eq!(app.list_widened, widened, "column {column}");
        assert!(
            app.col > 0 || app.reader.col > 0,
            "E moves (column {column})"
        );
    }
}

#[test]
fn yy_on_a_fold_copies_no_line_from_outside_it() {
    let mut app = long_file();
    while !app.on_fold() {
        press(&mut app, "j");
    }
    clipboard(&mut app);
    press(&mut app, "yy");
    assert_eq!(clipboard(&mut app), "");
    assert_eq!(app.visual, None);
}

#[test]
fn the_gap_facing_the_other_side_s_line_has_no_line_menu_of_its_own() {
    let old = "a\nb\n".to_string();
    let new = "a\nadded\nb\n".to_string();
    let mut app = file_of(old, new, "@@ -1,2 +1,3 @@\n a\n+added\n b\n".into());
    app.focus = Focus::Old;
    press(&mut app, "ggj");
    enter(&mut app);
    let text = menu_text(&mut app);
    assert!(!text.contains("f.txt:1"), "no borrowed line: {text}");
    assert!(text.contains("Copy path:line"), "the view's menu: {text}");
}

#[test]
fn closing_the_selection_s_menu_lets_v_s_selection_go() {
    let mut app = app();
    press(&mut app, "j");
    enter(&mut app);
    press(&mut app, "ggVj");
    let shown = screen(&mut app);
    let (_, y) = place_of(&shown, "function f() {");
    let x = app.diff_area().x + app.side_widths().0 + 8;
    mouse(&mut app, RIGHT, x, y);
    assert!(menu_text(&mut app).contains("Selection"));
    special(&mut app, KeyCode::Esc);
    assert!(app.menu.is_none());
    assert_eq!(app.visual, None);
}

#[test]
fn a_drag_over_the_case_s_prose_gets_no_paste() {
    let mut app = story_app();
    app.opts.server = true;
    draw(&mut app);
    let y = app.column_rect().y + 2;
    mouse(&mut app, DOWN, 40, y);
    mouse(&mut app, DRAG, 46, y + 1);
    mouse(&mut app, UP, 46, y + 1);
    let focus = app.focus;
    mouse(&mut app, RIGHT, 42, y);
    let text = menu_text(&mut app);
    assert!(text.contains("Copy"), "the selection's menu: {text}");
    assert!(
        !text.contains("Paste into Claude"),
        "the case names nothing: {text}"
    );
    assert_eq!(app.focus, focus, "opening the menu moves no keys");
}

/// The story's column on chapter 2 with the keys, on a screen a chapter
/// runs past the bottom of.
fn in_chapter_2() -> App {
    let mut app = reading(true);
    app.resize(120, 12);
    app.go_to_section(2);
    screen(&mut app);
    app
}

fn rows_of(app: &mut App) -> usize {
    app.column_lines().len()
}

#[test]
fn the_column_s_cursor_and_wheel_stop_at_the_chapter_s_ends() {
    let mut app = in_chapter_2();
    let n = rows_of(&mut app);
    let h = app.column_rect().height as usize;
    assert!(n > h, "{n} rows in {h}");
    let item = app.reader.item;
    // j on the last line stays there, as G, PageDown and the wheel do.
    for _ in 0..n + 5 {
        press(&mut app, "j");
    }
    let end = (app.section(), app.reader.item, app.reader.cur);
    assert_eq!(end, (2, item, n - 1));
    press(&mut app, "gg");
    assert_eq!((app.section(), app.reader.cur), (2, 0));
    press(&mut app, "k");
    assert_eq!((app.section(), app.reader.cur), (2, 0));
    press(&mut app, "G");
    assert_eq!((app.section(), app.reader.cur), (2, n - 1));
    press(&mut app, "gg");
    for _ in 0..n {
        special(&mut app, KeyCode::PageDown);
    }
    assert_eq!((app.section(), app.reader.cur), (2, n - 1));
    press(&mut app, "gg");
    let x = app.column_rect().x + 5;
    for _ in 0..n {
        app.story_wheel(x, true);
    }
    assert_eq!((app.section(), app.reader.top), (2, n - h));
    screen(&mut app);
    assert_eq!(app.reader.top, n - h, "the last line at the bottom");
    for _ in 0..n {
        app.story_wheel(x, false);
    }
    assert_eq!((app.section(), app.reader.top), (2, 0));
    // A chapter shorter than the column stays at its top.
    app.resize(120, 90);
    app.story_wheel(x, true);
    screen(&mut app);
    assert_eq!((app.section(), app.reader.top), (2, 0));
}

#[test]
fn the_brackets_the_outline_and_the_strip_open_a_chapter_at_its_heading() {
    let mut app = in_chapter_2();
    let on = |app: &App, n: usize| {
        assert_eq!((app.section(), app.reader.cur, app.reader.top), (n, 0, 0));
    };
    press(&mut app, "G]");
    on(&app, 3);
    press(&mut app, "[G[");
    on(&app, 1);
    press(&mut app, "[[");
    on(&app, 0);
    // Past the last, nothing moves.
    app.go_to_section(6);
    press(&mut app, "G");
    let cur = app.reader.cur;
    press(&mut app, "]");
    assert_eq!((app.section(), app.reader.cur), (6, cur));
    // The wheel over the outline.
    app.go_to_section(2);
    press(&mut app, "G");
    app.story_wheel(2, true);
    on(&app, 3);
    // A click on a chapter of the strip, which H comes back from.
    press(&mut app, "j");
    screen(&mut app);
    let (_, chip) = *app
        .hits
        .iter()
        .find(|(h, _)| *h == super::reading::Hit::Chapter(1))
        .expect("chapter 1 on the strip");
    let y = chip.y + app.lead();
    mouse(&mut app, DOWN, chip.x + 1, y);
    mouse(&mut app, UP, chip.x + 1, y);
    on(&app, 1);
    press(&mut app, "H");
    assert_eq!((app.section(), app.reader.cur), (3, 1));
}

#[test]
fn search_stays_in_the_chapter_shown() {
    let mut app = in_chapter_2();
    // Drawn in the third chapter alone.
    press(&mut app, "/callout");
    enter(&mut app);
    assert!(said(&app).contains("E486"), "{}", said(&app));
    assert_eq!((app.section(), app.reader.cur), (2, 0));
    // n wraps within it.
    press(&mut app, "/count_signups");
    enter(&mut app);
    let first = app.reader.cur;
    let uses = app
        .column_lines()
        .iter()
        .map(|l| l.matches("count_signups").count())
        .sum();
    for _ in 0..uses {
        press(&mut app, "n");
        assert_eq!(app.section(), 2);
    }
    assert_eq!(app.reader.cur, first);
}

#[test]
fn the_scroll_bar_is_the_chapter_s_and_all_thumb_where_it_fits() {
    let bar = |app: &mut App| {
        let rect = app.column_rect();
        let lead = app.lead();
        let buf = draw(app);
        (rect.y..rect.bottom())
            .map(|y| buf[(rect.right() - 1, y + lead)].symbol().to_string())
            .collect::<String>()
    };
    let mut app = in_chapter_2();
    let shown = bar(&mut app);
    assert!(shown.starts_with('┃') && shown.ends_with('│'), "{shown}");
    press(&mut app, "G");
    let shown = bar(&mut app);
    assert!(shown.starts_with('│') && shown.ends_with('┃'), "{shown}");
    app.resize(120, 90);
    let shown = bar(&mut app);
    assert!(shown.chars().all(|c| c == '┃'), "{shown}");
}
