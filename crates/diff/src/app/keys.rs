//! The keys of the table of actions (actions.rs) as the diff takes them,
//! and the box of every key (boards 209 and 210): `?` in the file list and
//! the outline, `F1` anywhere, every row of the table under its group,
//! drawn as every menu is, its keys dim at the end of each row, `/`
//! filtering it and the box scrolling while it is taller than the pane.
//!
//! `[` and `]` step the story's chapters in both views: the Story view's
//! column to the chapter's heading, the Diff view's cursor to the
//! chapter's first change, as the outline orders them.

use crossterm::event::KeyEvent;
use switchboard_ui::{Menu, MenuOption};

use super::actions::{self, Do, Where};
use super::own::Choice;
use super::{Act, App, Focus, Wants};

/// A change the story places in a chapter: the chapter, its file's place
/// in the list, and its new lines and old, each a start and a count.
#[derive(Clone, Copy)]
struct Placed {
    chapter: usize,
    k: usize,
    new: (usize, usize),
    old: (usize, usize),
}

impl App {
    /// Which part of the diff has the keys, as the table names it.
    pub(super) fn keys_at(&self) -> Where {
        match (self.on_story(), self.focus) {
            (true, Focus::List) => Where::Outline,
            (true, _) => Where::Column,
            (false, Focus::List) => Where::List,
            (false, _) => Where::Side,
        }
    }

    /// A key of the table done where it works; `None` for any other, or
    /// one the code of its place does (the trail's H, L, ^o and ^t are
    /// taken before every other key, trail.rs).
    pub(super) fn table_key(&mut self, key: &KeyEvent) -> Option<Act> {
        match actions::bound(key, self.keys_at())? {
            // With no views to step, { and } stay Vim's paragraph
            // motions in a side and the column.
            Do::ViewBefore | Do::ViewAfter
                if !self.has_story_view()
                    && matches!(self.keys_at(), Where::Side | Where::Column) =>
            {
                return None;
            }
            Do::ViewBefore => self.step_view(-1),
            Do::ViewAfter => self.step_view(1),
            Do::ChapterBefore => self.chapter_key(-1),
            Do::ChapterAfter => self.chapter_key(1),
            Do::Back | Do::Forward => return None,
            Do::Menu => self.open_menu(None),
            Do::Keys => self.open_keys(),
            Do::Refresh => self.refresh(),
            Do::Commits if self.in_history => self.wants = Some(Wants::Leave),
            Do::Commits => self.open_history(),
            Do::Close => return Some(Act::Quit),
            Do::Definition => self.go_to_name(true),
        }
        Some(Act::Redraw)
    }

    /// `{` and `}`: the view before the one in front, or after it, coming
    /// round; with no story told, the Diff view is the only one.
    pub(super) fn step_view(&mut self, step: isize) {
        if !self.has_story_view() {
            return self.no_story_view();
        }
        let views = self.views();
        let at = views
            .iter()
            .position(|(_, mode)| *mode == self.mode)
            .unwrap_or(0);
        let to = (at as isize + step).rem_euclid(views.len() as isize) as usize;
        // A view switched is a jump wherever the keys are, the column's
        // Vim steps included.
        self.trail_jump_moved(|app| app.choose_mode(views[to].1));
    }

    /// `[` and `]`: the chapter before or after, in either view.
    fn chapter_key(&mut self, step: i32) {
        self.habit = "cpf";
        if !self.has_story_view() {
            return self.no_story_view();
        }
        self.trail_jump_moved(|app| {
            if app.on_story() {
                app.chapter_step(step);
            } else {
                app.diff_chapter_step(step);
            }
        });
    }

    /// The Diff view's `[` and `]`: the cursor on the first change of the
    /// next chapter after the one it is in, or of its own chapter when it
    /// is past that, else the one before's, among the files listed.
    fn diff_chapter_step(&mut self, step: i32) {
        let Some(story) = self.told_story() else {
            return;
        };
        // Each change the story places in a chapter, in the chapters'
        // order and the list's within each.
        let mut changes: Vec<Placed> = Vec::new();
        for (k, &i) in self.order.iter().enumerate() {
            let entry = &self.entries()[i];
            let run = self.run_of(entry);
            for h in story.hunks.get(&entry.path).into_iter().flatten() {
                if h.chapter > 0 && run.is_none_or(|r| h.run == r) {
                    changes.push(Placed {
                        chapter: h.chapter,
                        k,
                        new: (h.new_start, h.new_count),
                        old: (h.old_start, h.old_count),
                    });
                }
            }
        }
        changes.sort_by_key(|c| (c.chapter, c.k, c.new, c.old));
        let in_side = self.focus != Focus::List;
        // From the list, the diff's cursor on its main side.
        let side = if in_side {
            self.focus
        } else {
            self.main_side()
        };
        let new_side = side == Focus::New;
        let line = self.line_under(new_side);
        // A change's lines on the side the cursor is in.
        let lines = |c: &Placed| if new_side { c.new } else { c.old };
        // Whether the cursor is on a change: its file, and in a side its
        // lines on that side.
        let holds = |c: &&Placed| {
            c.k == self.at
                && line.is_none_or(|l| {
                    let (start, count) = lines(c);
                    l >= start && l < start + count.max(1)
                })
        };
        let file = || changes.iter().filter(|c| c.k == self.at);
        // Off a change, the chapter of the change before the cursor in its
        // file.
        let before_cursor = || {
            let l = line?;
            file()
                .filter(|c| lines(c).0 <= l)
                .max_by_key(|c| lines(c).0)
                .map(|c| c.chapter)
        };
        let path = self.current().map(|e| e.path.clone());
        let landed = self
            .chapter_landed
            .clone()
            .filter(|(p, chapter, cur)| {
                !in_side
                    && *cur == self.cur
                    && Some(p) == path.as_ref()
                    && changes
                        .iter()
                        .any(|c| c.k == self.at && c.chapter == *chapter)
            })
            .map(|(_, chapter, _)| chapter);
        let here = landed
            .or_else(|| changes.iter().find(holds).map(|c| c.chapter))
            .or_else(before_cursor);
        // Above the file's first change, the cursor is just before it:
        // ] goes to that change, [ to the chapter before its chapter.
        let above = here
            .is_none()
            .then(|| file().min_by_key(|c| lines(c).0))
            .flatten();
        let first_of = |chapter: usize| changes.iter().find(|c| c.chapter == chapter);
        let to = if let Some(next) = above.filter(|_| step > 0) {
            Some(next)
        } else if let Some(c) = above {
            let before = changes.iter().rev().find(|b| b.chapter < c.chapter);
            before.and_then(|b| first_of(b.chapter))
        } else if step > 0 {
            let here = here.unwrap_or(0);
            changes.iter().find(|c| c.chapter > here)
        } else {
            let here = here.unwrap_or(0);
            let own = first_of(here).filter(|c| here > 0 && landed.is_none() && !holds(c));
            own.or_else(|| {
                let before = changes.iter().rev().find(|c| c.chapter < here)?.chapter;
                first_of(before)
            })
        };
        let Some(&Placed {
            chapter,
            k,
            new,
            old,
        }) = to
        else {
            return self.say(if step > 0 {
                "No chapter after this one among the files listed."
            } else {
                "No chapter before this one among the files listed."
            });
        };
        self.moved = true;
        self.show_at(k);
        let was = self.focus;
        self.at_hunk(new, old);
        self.chapter_landed = self.current().map(|e| (e.path.clone(), chapter, self.cur));
        self.focus = if in_side { was } else { Focus::List };
        if in_side {
            self.keep_side();
        }
        self.keep_cursor();
    }

    /// `?` or `F1`: every key of the diff in one box, under the table's
    /// groups, `/` filtering it.
    pub(super) fn open_keys(&mut self) {
        self.pending = None;
        self.selection = None;
        self.count = None;
        let sections: Vec<(String, Vec<MenuOption>)> = actions::groups()
            .into_iter()
            .map(|(group, rows)| {
                let options = rows
                    .into_iter()
                    .map(|(keys, words)| MenuOption::new(words).aside(keys))
                    .collect();
                (group.title().to_string(), options)
            })
            .collect();
        let n = sections.iter().map(|(_, o)| o.len()).sum();
        let menu = Menu::sections("Keys in the diff", sections);
        self.open_box(menu, vec![Choice::Nothing; n]);
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::super::tests::{app, choose, enter, press, screen, story_app};
    use super::super::{Act, App, Focus, Mode};

    fn key(app: &mut App, code: KeyCode, mods: KeyModifiers) -> Act {
        app.key(KeyEvent::new(code, mods))
    }

    fn said(app: &mut App) -> String {
        app.message.take().map(|(t, _)| t).unwrap_or_default()
    }

    /// The lowest chapter the story places the chosen file's changes in.
    fn chapter_of(app: &App) -> usize {
        let path = &app.current().unwrap().path;
        app.story.as_ref().unwrap().hunks[path]
            .iter()
            .map(|h| h.chapter)
            .filter(|c| *c > 0)
            .min()
            .unwrap_or(0)
    }

    #[test]
    fn the_two_press_keys_are_gone_and_the_brackets_step_the_chapters_in_diff() {
        let mut app = story_app();
        // In the outline, a habitual yl leaves the keys there.
        assert!(app.on_story() && app.focus == Focus::List);
        press(&mut app, "yl");
        assert_eq!(app.focus, Focus::List);
        app.show_files();
        let start = (app.mode, app.at);
        for keys in ["gs", "gf", "yS", "yp", "yl"] {
            press(&mut app, keys);
            app.message = None;
            assert_eq!(
                (app.mode, app.at, app.focus),
                (start.0, start.1, Focus::List),
                "{keys}"
            );
        }
        // ] and [ step the story's chapters among the files.
        let first = chapter_of(&app);
        press(&mut app, "]");
        let next = chapter_of(&app);
        assert!(next > first, "{first} then {next}");
        press(&mut app, "[");
        assert!(chapter_of(&app) < next);
        // Past the last, it says so.
        for _ in 0..10 {
            press(&mut app, "]");
        }
        assert!(said(&mut app).contains("No chapter after"));
        // In a side too, the focus staying there.
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        let side = app.focus;
        press(&mut app, "[");
        assert_eq!(app.focus, side);
        // A c, p or f after a bracket, from the habit of ]c, ]p and ]f,
        // does nothing: it opens no commits.
        let mut habit = story_app();
        habit.show_files();
        press(&mut habit, "]");
        habit.message = None;
        press(&mut habit, "c");
        assert_eq!(said(&mut habit), "");
        // A c alone goes to the commits (this fixture has none).
        press(&mut habit, "c");
        assert!(said(&mut habit).contains("commits"));
        // With no story, they say why, and the c after one does nothing.
        let mut plain = super::super::tests::app();
        press(&mut plain, "]");
        assert!(said(&mut plain).contains("No story"));
        press(&mut plain, "c");
        assert_eq!(said(&mut plain), "");
        // There, { and } in a side are Vim's paragraphs, saying nothing.
        press(&mut plain, "l");
        assert_ne!(plain.focus, Focus::List);
        press(&mut plain, "}");
        assert_eq!(said(&mut plain), "");
        // } from the Story view's column is a jump H comes back from.
        let mut column = story_app();
        enter(&mut column);
        assert!(column.on_story() && column.focus != Focus::List);
        press(&mut column, "}");
        assert!(!column.on_story());
        press(&mut column, "H");
        assert!(column.on_story() && column.focus != Focus::List);
        // Past the last chapter, ] leaves the trail as it was: L still
        // goes forward after H.
        let mut trail = story_app();
        trail.show_files();
        press(&mut trail, "]");
        trail.message = None;
        press(&mut trail, "H");
        for _ in 0..10 {
            press(&mut trail, "]");
        }
        trail.message = None;
        let end = (trail.mode, trail.at);
        press(&mut trail, "]");
        assert_eq!((trail.mode, trail.at), end);
        press(&mut trail, "H");
        assert_ne!((trail.mode, trail.at), end, "H goes back at once");
    }

    #[test]
    fn the_brackets_step_on_from_the_list_past_a_file_in_several_chapters() {
        let mut app = story_app();
        app.show_files();
        app.focus = Focus::List;
        // The file holding the first chapter holds the second as well.
        let story = app.story.as_mut().unwrap();
        let (path, first) = story
            .hunks
            .iter()
            .find_map(|(p, hs)| {
                hs.iter()
                    .find(|h| h.chapter == 1)
                    .map(|h| (p.clone(), h.clone()))
            })
            .unwrap();
        let mut second = first;
        second.chapter = 2;
        story.hunks.get_mut(&path).unwrap().push(second);
        let last = story
            .hunks
            .values()
            .flatten()
            .map(|h| h.chapter)
            .max()
            .unwrap();
        assert!(last > 2);
        let mut landed = Vec::new();
        for _ in 0..10 {
            press(&mut app, "]");
            if app.message.take().is_some() {
                break;
            }
            landed.push(app.chapter_landed.as_ref().unwrap().1);
        }
        assert!(landed.windows(2).all(|w| w[0] < w[1]), "{landed:?}");
        assert_eq!(landed.last(), Some(&last), "{landed:?}");
        // And back down the same way.
        let mut back = Vec::new();
        for _ in 0..10 {
            press(&mut app, "[");
            if app.message.take().is_some() {
                break;
            }
            back.push(app.chapter_landed.as_ref().unwrap().1);
        }
        assert!(back.windows(2).all(|w| w[0] > w[1]), "{back:?}");
        assert_eq!(back.last(), Some(&1), "{back:?}");
    }

    #[test]
    fn leaving_the_switcher_by_a_window_key_gives_the_keys_back() {
        let mut app = story_app();
        app.show_files();
        app.focus = Focus::List;
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert!(app.switching.is_some());
        // A key the switcher doesn't take leaves the focus where it was.
        let side = app.focus;
        press(&mut app, "j");
        assert_eq!(app.focus, side);
        key(&mut app, KeyCode::Left, KeyModifiers::ALT);
        assert!(app.switching.is_none());
    }

    #[test]
    fn ctrl_bracket_goes_to_a_definition_and_ctrl_t_back() {
        let mut app = app();
        press(&mut app, "j");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_ne!(app.focus, Focus::List);
        let act = key(&mut app, KeyCode::Char(']'), KeyModifiers::CONTROL);
        assert_eq!(act, Act::Redraw);
        let first = said(&mut app);
        assert!(
            first.contains("Reading the diff's files") || first.contains("name"),
            "{first:?}"
        );
        // A terminal without the kitty protocol sends it as C-5.
        key(&mut app, KeyCode::Char('5'), KeyModifiers::CONTROL);
        assert!(app.message.is_some());
        app.message = None;
        // C-t is back along the trail, as C-o.
        assert_eq!(
            key(&mut app, KeyCode::Char('t'), KeyModifiers::CONTROL),
            Act::Redraw
        );
        // From the list, C-] is nothing of the diff's.
        let mut list = super::super::tests::app();
        assert_eq!(
            key(&mut list, KeyCode::Char(']'), KeyModifiers::CONTROL),
            Act::Same
        );
    }

    #[test]
    fn the_menu_lists_the_copies_and_takes_them() {
        let mut app = app();
        press(&mut app, "m");
        let text = screen(&mut app).join("\n");
        for label in [
            "Copy path:line",
            "Copy a link on GitHub",
            "Copy the story as Markdown",
        ] {
            assert!(text.contains(label), "{label}: {text}");
        }
        key(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        choose(&mut app, "Copy path:line");
        assert!(said(&mut app).starts_with("Copied README.md"));
        // From a side, its definition and uses too.
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        key(&mut app, KeyCode::F(10), KeyModifiers::SHIFT);
        let text = screen(&mut app).join("\n");
        assert!(text.contains("Go to its definition") && text.contains("List its uses"));
    }

    #[test]
    fn the_palettes_copy_of_the_story_finds_it_in_the_menu() {
        // What the workspace's copy-diff-story types: S-F10, then the
        // menu's search for markdown, then Enter.
        let mut app = story_app();
        key(&mut app, KeyCode::F(10), KeyModifiers::SHIFT);
        press(&mut app, "/markdown");
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.menu.is_none());
        assert!(
            said(&mut app).starts_with("Copied the story as Markdown"),
            "copied"
        );
    }

    #[test]
    fn the_box_opens_on_question_mark_and_f1_and_its_slash_filters_it() {
        // ? from the list and the outline, F1 from a side and the column,
        // where ? is Vim's search back.
        let opens = |app: &mut App, code: KeyCode| {
            key(app, code, KeyModifiers::NONE);
            let open = screen(app).join("\n").contains("Keys in the diff");
            key(app, KeyCode::Esc, KeyModifiers::NONE);
            open
        };
        let mut list = app();
        assert!(opens(&mut list, KeyCode::Char('?')));
        let mut outline = story_app();
        assert!(opens(&mut outline, KeyCode::Char('?')));
        let mut side = app();
        key(&mut side, KeyCode::Tab, KeyModifiers::NONE);
        assert!(!opens(&mut side, KeyCode::Char('?')));
        side.prompt = None;
        assert!(opens(&mut side, KeyCode::F(1)));
        let mut column = story_app();
        key(&mut column, KeyCode::Tab, KeyModifiers::NONE);
        assert!(opens(&mut column, KeyCode::F(1)));
        // Its groups, the keys at the end of each row.
        let mut app = app();
        app.resize(120, 80);
        press(&mut app, "?");
        let text = screen(&mut app).join("\n");
        for group in [
            "EVERYWHERE",
            "FILE LIST",
            "A SIDE OF THE DIFF",
            "STORY VIEW",
            "COPYING",
        ] {
            assert!(text.to_uppercase().contains(group), "{group}: {text}");
        }
        // / filters it to the rows whose words match.
        press(&mut app, "/copy");
        let shown = screen(&mut app);
        let text = shown.join("\n");
        assert!(text.contains("copy what is selected"), "{text}");
        assert!(!text.contains("close the diff"), "{text}");
    }

    #[test]
    fn the_switcher_heads_every_view_and_braces_a_click_and_tab_reach_another() {
        let mut app = story_app();
        let top = screen(&mut app).remove(0);
        assert!(
            top.contains("{") && top.contains("Story  Diff") && top.contains("}"),
            "{top:?}"
        );
        // { and } step the views, from the outline and from a side.
        press(&mut app, "}");
        assert_eq!(app.mode, Mode::Diff);
        assert!(screen(&mut app)[0].contains("Story  Diff"));
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, "{");
        assert_eq!(app.mode, Mode::Story);
        // A click on Diff.
        screen(&mut app);
        let (_, at) = *app
            .bar
            .iter()
            .find(|(b, _)| *b == super::super::Button::Mode(Mode::Diff))
            .unwrap();
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: at.x + 1,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        };
        app.mouse(click);
        assert_eq!(app.mode, Mode::Diff);
        // Tab from the list to the side, then the switcher, where → and
        // Enter show the other view.
        app.focus = Focus::List;
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        key(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(app.switching, Some(1));
        key(&mut app, KeyCode::Left, KeyModifiers::NONE);
        key(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!((app.mode, app.switching), (Mode::Story, None));
        // Below 42 columns, the view in front alone between its braces.
        app.resize(40, 30);
        let top = screen(&mut app).remove(0);
        assert!(top.contains("Story") && !top.contains("Diff"), "{top:?}");
        // With no story, no switcher.
        let mut plain = super::super::tests::app();
        assert!(!screen(&mut plain)[0].contains("Story"));
    }

    #[test]
    fn each_focus_s_footer_names_its_keys_then_the_box_and_claude() {
        let footer = |app: &mut App| screen(app).pop().unwrap();
        let mut outline = story_app();
        outline.opts.server = true;
        let f = footer(&mut outline);
        assert!(
            f.contains("↑↓ outline  ↵ read from here  [ ] chapter  tab the column  m menu  ? keys  M-c Claude"),
            "{f:?}"
        );
        key(&mut outline, KeyCode::Tab, KeyModifiers::NONE);
        let f = footer(&mut outline);
        assert!(
            f.contains(
                "[ ] chapter  ↵ menu  / search  tab views  m view actions  F1 keys  M-c Claude"
            ),
            "{f:?}"
        );
    }
}
