//! What the cursor is on, as a reference the workspace pastes into the
//! tab's Claude when `M-c` is pressed over the diff
//! (`switchboard_plugin_api::Here`): what the diff is of, the chapter
//! where the cursor is in one (its number, title and claim), and the
//! places, each a file and its lines on the side the cursor is on, read
//! from where that side comes from, with the definition the lines are in
//! and the name under the cursor. The file list names a file alone; a
//! selection names each file's lines, its prose left out.
//!
//! It is worked out after every draw and told only when it has changed,
//! so `M-c` reads it from the pane without waiting on the diff. A side's
//! definitions are read off the screen's thread, the first time the
//! cursor is on it (`switchboard_highlight::definitions`, as `gd` reads
//! them), so a reference made before they come names none. Only in a pane
//! of the workspace: alone, nothing is worked out or told.

use std::collections::BTreeMap;

use switchboard_highlight::definitions;
use switchboard_plugin_api::{Here, Place};

use super::reading::{Does, Item};
use super::{App, Focus, Msg};
use crate::git::{self, Entry};
use crate::host::host;
use crate::sides;

/// How much of a commit's hash a reference names.
const SHORT: usize = 12;

impl App {
    /// Tells the workspace what the cursor is on, when it has changed since
    /// it was last told.
    pub(super) fn tell_here(&mut self) {
        if !self.opts.server {
            return;
        }
        let here = self.here_now();
        if self.here_told.as_ref() == Some(&here) {
            return;
        }
        self.here_told = Some(here.clone());
        host().here(here, false);
    }

    /// The menus' Paste into Claude's prompt: what M-c would paste (a
    /// drag's lines named as `v`'s are, `take_choice`), told to the
    /// workspace and waited on, then pasted as M-c pastes it (`press
    /// focus-claude`).
    pub(super) fn paste_into_claude(&mut self) {
        let Some(here) = self.here_now() else {
            return self.say("Nothing under the cursor to paste into Claude's prompt.");
        };
        // Kept on the pane before the press, or the press would paste
        // whatever was kept before it; one not kept is told again after
        // the next draw.
        if !host().here(Some(here.clone()), true) {
            self.here_told = None;
            return self.say("Couldn't reach the tab's Claude.");
        }
        self.here_told = Some(Some(here));
        let pasted = host()
            .command(&["press", "focus-claude"])
            .is_some_and(|(code, ..)| code == 0);
        if !pasted {
            self.say("Couldn't reach the tab's Claude.");
        }
    }

    /// What the cursor is on now, `None` when it is on nothing it can
    /// name: the change not read yet, or the case.
    pub(super) fn here_now(&mut self) -> Option<Here> {
        if let Some(h) = &mut self.history {
            return h.app.here_now();
        }
        if self.loading.is_some() || self.failed.is_some() || self.nothing.is_some() {
            return None;
        }
        let dir = self.change.as_ref()?.top.clone();
        let (places, chapter) = if self.on_story() {
            self.story_places()
        } else {
            self.diff_places()
        };
        if places.is_empty() && chapter.is_none() {
            return None;
        }
        Some(Here {
            dir,
            about: self.about(chapter),
            places,
        })
    }

    /// What the diff is of, and the chapter `chapter` where it is one:
    /// `In the diff of x against origin/main, chapter 2 "Title": claim`.
    fn about(&self, chapter: Option<usize>) -> String {
        let Some(change) = &self.change else {
            return String::new();
        };
        let of = change
            .branch
            .as_ref()
            .map_or(String::new(), |b| format!(" of {b}"));
        let mut about = if self.in_history {
            let subject = self.title.as_ref().map_or("", |(_, s)| s.as_str());
            let short: String = change.right.chars().take(SHORT).collect();
            format!("In commit {short} \"{subject}\"{of}")
        } else if change.working() {
            format!("In the uncommitted changes{of}")
        } else {
            format!("In the diff{of} against {}", change.base)
        };
        let told = chapter.and_then(|n| Some((n, self.told_story()?.chapter(n)?)));
        if let Some((n, c)) = told {
            about.push_str(&format!(", chapter {n} \"{}\"", c.title));
            if !c.claim.is_empty() {
                about.push_str(&format!(": {}", c.claim));
            }
        }
        about
    }

    /// Where a side of `entry` is read from when it isn't the working
    /// tree: the index (""), HEAD, or the commit (the merge base, a
    /// commit of the history).
    fn rev_of(&self, entry: &Entry, new_side: bool) -> Option<String> {
        let change = self.change.as_ref()?;
        let (left, right) = change.sides(entry);
        let side = if new_side { right } else { left };
        match side.as_str() {
            git::WORK_TREE => None,
            git::INDEX => Some(String::new()),
            s if change.working() && s == change.right => Some("HEAD".into()),
            s => Some(s.chars().take(SHORT).collect()),
        }
    }

    /// The file whose path a line of the Story view names, in its run.
    fn entry_named(&self, path: &str, run: usize) -> Option<Entry> {
        self.change
            .as_ref()?
            .entries
            .iter()
            .find(|e| e.path == path && self.run_of(e).is_none_or(|r| r == run))
            .cloned()
    }

    /// A place of `entry`'s side: its path there (a rename's old one on
    /// its old side) and where it is read from.
    fn place_of(&self, entry: &Entry, new_side: bool, lines: Option<(usize, usize)>) -> Place {
        Place {
            path: if new_side { &entry.path } else { entry.old() }.to_string(),
            lines,
            rev: self.rev_of(entry, new_side),
            within: None,
            name: None,
        }
    }

    /// Forgets what the files' sides define, the change read again: an
    /// answer asked before is dropped as it comes.
    pub(super) fn forget_defs(&mut self) {
        self.defs.clear();
        self.defs_read += 1;
    }

    /// The name of the definition line `line` (from 1) of `entry`'s side
    /// is in: the last one starting on or before it. Its definitions are
    /// asked for the first time, off the screen's thread.
    fn within(&mut self, entry: &Entry, new_side: bool, line: usize) -> Option<String> {
        let key = (entry.key(), new_side);
        if let Some(read) = self.defs.get(&key) {
            return read
                .as_ref()?
                .iter()
                .rfind(|d| d.line < line)
                .map(|d| d.name.clone());
        }
        self.defs.insert(key.clone(), None);
        let change = self.change.as_ref()?;
        let (left, right) = change.sides(entry);
        let commit = if new_side { right } else { left };
        let path = if new_side { &entry.path } else { entry.old() }.to_string();
        let top = change.top.clone();
        let shown = self.files.get(&key.0).map(|s| {
            if new_side {
                s.new.clone()
            } else {
                s.old.clone()
            }
        });
        let tx = self.tx.clone();
        let reading = self.defs_read;
        std::thread::spawn(move || {
            let lines = match shown {
                Some(lines) => lines,
                None => match git::text_at(&top, &commit, &path) {
                    Some(text) => sides::lines_of(&text),
                    None => Vec::new(),
                },
            };
            let defs = definitions(&path, &lines);
            let _ = tx.send(Msg::Defs {
                reading,
                key: key.0,
                new_side,
                defs,
            });
        });
        None
    }

    /// The Diff view's: the file list's file (or each file selected), or
    /// the file's lines under the cursor (or selected) on its side, with
    /// the definition they are in, the name under the cursor and the
    /// chapter their hunk is in.
    fn diff_places(&mut self) -> (Vec<Place>, Option<usize>) {
        let Some(entry) = self.current().cloned() else {
            return (Vec::new(), None);
        };
        if self.focus == Focus::List {
            let (from, to) = match self.list_visual {
                Some(v) => (v.min(self.at), v.max(self.at)),
                None => (self.at, self.at),
            };
            let places = (from..=to)
                .filter_map(|k| self.order.get(k).and_then(|&i| self.entry(i)).cloned())
                // A file deleted is named as it was, on its old side.
                .map(|e| self.place_of(&e, e.status != 'D', None))
                .collect();
            let chapter = (from == to)
                .then(|| self.told_story()?.home.get(&entry.path).copied())
                .flatten();
            return (places, chapter);
        }
        let new_side = self.focus == Focus::New;
        let Some(line) = self.line_under(new_side) else {
            return (vec![self.place_of(&entry, new_side, None)], None);
        };
        let other = self
            .visual
            .and_then(|from| self.line_at(new_side, from))
            .unwrap_or(line);
        let (first, last) = (line.min(other), line.max(other));
        let mut place = self.place_of(&entry, new_side, Some((first, last)));
        place.within = self.within(&entry, new_side, first);
        if self.visual.is_none() {
            place.name = self.name_under_cursor().map(|(name, _)| name);
        }
        let chapter = self.chapter_at(&entry, new_side, first);
        (vec![place], chapter)
    }

    /// The chapter whose hunk holds line `line` of `entry`'s side.
    fn chapter_at(&self, entry: &Entry, new_side: bool, line: usize) -> Option<usize> {
        let run = self.run_of(entry);
        let story = self.told_story()?;
        story
            .hunks
            .get(&entry.path)?
            .iter()
            .filter(|h| run.is_none_or(|r| r == h.run))
            .find(|h| {
                let (start, count) = if new_side {
                    (h.new_start, h.new_count)
                } else {
                    (h.old_start, h.old_count)
                };
                line >= start && line < start + count.max(1)
            })
            .map(|h| h.chapter)
    }

    /// The Story view's: the outline's chapter or file left out, or the
    /// column's line under the cursor (a change's place, with the
    /// definition and the name, or a file's header) in its chapter, or
    /// each file's lines selected, the prose left out.
    fn story_places(&mut self) -> (Vec<Place>, Option<usize>) {
        if self.focus == Focus::List {
            return match self.items().get(self.reader.item) {
                Some(Item::Chapter(n)) => (Vec::new(), Some(*n)),
                Some(Item::LeftOut(i)) => {
                    let path = self.told_story().and_then(|s| s.left_out.get(*i));
                    let entry = path.and_then(|l| {
                        let entries = &self.change.as_ref()?.entries;
                        entries.iter().find(|e| e.path == l.path).cloned()
                    });
                    let places = entry.map(|e| self.place_of(&e, e.status != 'D', None));
                    (places.into_iter().collect(), None)
                }
                _ => (Vec::new(), None),
            };
        }
        let cur = self.reader.cur;
        let (from, to) = match self.reader.visual {
            Some(v) => (v.min(cur), v.max(cur)),
            None => (cur, cur),
        };
        let cols = self.column_cols();
        let rows: Vec<_> = self
            .column(cols)
            .get(from..=to)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        // A row laid side by side has both sides' lines: the one the
        // cursor's half shows, the old at the left.
        let left = self.reader.col < cols.saturating_sub(1) / 2;
        let sections: Vec<usize> = rows.iter().map(|r| r.section).collect();
        let chapter = sections
            .first()
            .filter(|&&s| s > 0 && s != super::runs::RUNS && sections.iter().all(|t| t == &s))
            .copied();
        // Each file's side, in the order first met, and its lines.
        let mut order: Vec<(String, usize, bool)> = Vec::new();
        let mut spans: BTreeMap<(String, usize, bool), Option<(usize, usize)>> = BTreeMap::new();
        for row in &rows {
            let (key, line) = match &row.does {
                Does::Change {
                    path,
                    run,
                    new,
                    old,
                    ..
                } => match (new, old) {
                    (Some(_), Some(o)) if row.code == Some(true) && left => {
                        ((path.clone(), *run, false), Some(*o))
                    }
                    (Some(n), _) => ((path.clone(), *run, true), Some(*n)),
                    (None, Some(o)) => ((path.clone(), *run, false), Some(*o)),
                    (None, None) => continue,
                },
                // A file deleted is named as it was, on its old side.
                Does::File { path, run } => {
                    let gone = self
                        .entry_named(path, *run)
                        .is_some_and(|e| e.status == 'D');
                    ((path.clone(), *run, !gone), None)
                }
                // A habit's place is in the repository, not the diff's files.
                // Nor are a run's images.
                Does::Nothing | Does::Open { .. } | Does::Images { .. } => continue,
            };
            if !spans.contains_key(&key) {
                order.push(key.clone());
            }
            let span = spans.entry(key).or_insert(None);
            if let Some(n) = line {
                *span = Some(span.map_or((n, n), |(a, b)| (a.min(n), b.max(n))));
            }
        }
        let mut places = Vec::new();
        for key in order {
            let lines = spans[&key];
            let (path, run, new_side) = key;
            let Some(entry) = self.entry_named(&path, run) else {
                places.push(Place {
                    path,
                    ..Place::default()
                });
                continue;
            };
            let mut place = self.place_of(&entry, new_side, lines);
            if let (Some((first, _)), true) = (lines, from == to) {
                place.within = self.within(&entry, new_side, first);
                // A word of a line of code, never of a hunk's note.
                if rows.first().is_some_and(|r| r.code.is_some()) {
                    place.name = self.name_under_cursor().map(|(name, _)| name);
                }
            }
            places.push(place);
        }
        (places, chapter)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, enter, press, story_app};
    use super::super::{App, Cell, Focus, Line};
    use switchboard_highlight::definitions;
    use switchboard_plugin_api::Place;

    /// The list's cursor on `path`.
    fn show(app: &mut App, path: &str) {
        for _ in 0..app.order.len() {
            if app.current().is_some_and(|e| e.path == path) {
                return;
            }
            press(app, "j");
        }
        panic!("{path} isn't listed");
    }

    /// The diff's cursor on the line of `side` numbered `line` (from 1).
    fn on_line(app: &mut App, new_side: bool, line: usize) {
        app.focus = if new_side { Focus::New } else { Focus::Old };
        let lines = app.screen_lines().to_vec();
        app.cur = lines
            .iter()
            .position(|l| match l {
                Line::Pair { old, new, .. } => {
                    matches!(if new_side { new } else { old }, Cell::Text { line: n, .. } if n + 1 == line)
                }
                _ => false,
            })
            .expect("the line is shown");
    }

    /// What `path` defines on a side, as its definitions are read.
    fn read_defs(app: &mut App, path: &str, new_side: bool, text: &str) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        app.defs
            .insert((path.into(), new_side), Some(definitions(path, &lines)));
    }

    #[test]
    fn an_added_line_names_its_file_and_line_the_definition_it_is_in_and_the_name_on_it() {
        let mut app = app();
        show(&mut app, "src/a.js");
        read_defs(
            &mut app,
            "src/a.js",
            true,
            "function f() {\n  return 2;\n}\n",
        );
        on_line(&mut app, true, 2);
        app.col = 2;
        let here = app.here_now().expect("something to name");
        assert_eq!(here.about, "In the diff against origin/main");
        assert_eq!(here.dir, std::path::PathBuf::from("/repo"));
        assert_eq!(
            here.places,
            vec![Place {
                path: "src/a.js".into(),
                lines: Some((2, 2)),
                rev: Some("R".into()),
                within: Some("f".into()),
                name: Some("return".into()),
            }]
        );
        // Running to the working tree, its new side is the file on disk:
        // mentioned, with no revision.
        app.change.as_mut().unwrap().uncommitted = Some(Default::default());
        app.change.as_mut().unwrap().branch = Some("feature".into());
        let here = app.here_now().unwrap();
        assert_eq!(here.about, "In the diff of feature against origin/main");
        assert_eq!(here.places[0].rev, None);
    }

    #[test]
    fn a_line_taken_out_is_its_old_side_s_read_from_the_merge_base() {
        let mut app = app();
        show(&mut app, "README.md");
        on_line(&mut app, false, 2);
        let here = app.here_now().unwrap();
        assert_eq!(here.places[0].path, "README.md");
        assert_eq!(here.places[0].lines, Some((2, 2)));
        assert_eq!(here.places[0].rev.as_deref(), Some("L"));
        // The definitions are asked for, so none is named until they come.
        assert_eq!(here.places[0].within, None);
    }

    #[test]
    fn the_file_list_names_the_file_alone() {
        let mut app = app();
        show(&mut app, "src/new.js");
        app.focus = Focus::List;
        let here = app.here_now().unwrap();
        assert_eq!(
            here.places,
            vec![Place {
                path: "src/new.js".into(),
                rev: Some("R".into()),
                ..Place::default()
            }]
        );
    }

    #[test]
    fn the_story_view_names_the_chapter_with_its_claim_and_the_change_under_the_cursor() {
        let mut app = story_app();
        // On the case, nothing to name.
        assert_eq!(app.here_now(), None);
        enter(&mut app);
        press(&mut app, "]");
        assert_eq!(app.section(), 1);
        let rows = app.column(app.column_cols()).to_vec();
        let change = (app.reader.cur..rows.len())
            .find(|&i| matches!(rows[i].does, super::Does::Change { new: Some(_), .. }))
            .expect("a change in chapter 1");
        app.reader.cur = change;
        let here = app.here_now().unwrap();
        let chapter = app.story.as_ref().unwrap().chapters[0].clone();
        assert_eq!(
            here.about,
            format!(
                "In the diff against origin/main, chapter 1 \"{}\": {}",
                chapter.title, chapter.claim
            )
        );
        assert_eq!(here.places.len(), 1);
        assert!(here.places[0].lines.is_some());
        // A selection from the chapter's heading leaves its prose out and
        // names each file's lines.
        let heading = (0..change)
            .rfind(|&i| rows[i].section == 1 && rows[i].does == super::Does::Nothing)
            .unwrap();
        app.reader.visual = Some(heading);
        let here = app.here_now().unwrap();
        assert!(here.about.contains("chapter 1"));
        assert!(here.places.iter().all(|p| p.name.is_none()));
        assert!(!here.places.is_empty());
        // From the outline, the chapter alone.
        app.reader.visual = None;
        app.focus = Focus::List;
        app.reader.item = 2;
        let here = app.here_now().unwrap();
        assert!(here.about.contains("chapter 2"), "{}", here.about);
        assert!(here.places.is_empty());
    }

    #[test]
    fn a_changed_pair_side_by_side_names_the_side_the_cursor_is_on() {
        let mut app = story_app();
        app.resize(200, 48);
        enter(&mut app);
        let cols = app.column_cols();
        // src/fmt.rs's, in Also changed.
        app.go_to_section(5);
        let rows = app.column(cols).to_vec();
        let pair = rows
            .iter()
            .position(|r| {
                r.code == Some(true)
                    && matches!(
                        r.does,
                        super::Does::Change {
                            new: Some(_),
                            old: Some(_),
                            ..
                        }
                    )
            })
            .expect("a changed pair laid side by side");
        app.reader.cur = pair;
        app.reader.col = cols - 4;
        let here = app.here_now().unwrap();
        assert_eq!(here.places[0].rev.as_deref(), Some("R"), "the new side's");
        app.reader.col = 8;
        let here = app.here_now().unwrap();
        assert_eq!(here.places[0].path, "src/fmt.rs");
        assert_eq!(here.places[0].rev.as_deref(), Some("L"), "the old side's");
    }
}
