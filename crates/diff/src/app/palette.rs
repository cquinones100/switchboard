//! M-p with the diff in front: what the diff offers the workspace's
//! palette where it is now, and one of them run as its key or its menu
//! entry would. The workspace asks through the plugin API
//! (`Host::wanted`, answered with `Host::offer`), on each turn of the
//! diff's loop, never waiting.
//!
//! The offers are the diff's menu as it would open now (`menu_choices`),
//! each with the key the table of actions gives it there (the views `{ }`,
//! a definition `^] gd`, the uses `gr`; the copies none), then every key
//! of the table that does something where the keys are (actions.rs's
//! `works`) and that the menu doesn't already hold: a row added to the
//! table with a key shows in M-p with no change to the workspace. The
//! moves (the trail's back and forward) and the menu's own key are left
//! out, as is a view's step with no story to step between.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use switchboard_plugin_api::{Offered, Wanted};

use super::actions::{self, ACTIONS, Do, Group};
use super::own::Choice;
use super::{Act, App, BUTTONS, Press};
use crate::host::host;

/// A tag for what an offer is about, from its group of the table.
fn tag(group: Group) -> &'static str {
    match group {
        Group::Everywhere => "anywhere",
        Group::FileList => "files",
        Group::ASide => "code",
        Group::StoryView => "story",
        Group::Copying => "copy",
    }
}

/// What one of the offers runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Runs {
    Choice(Choice),
    Key(Do),
}

impl App {
    /// Answers what M-p wants of the diff, if anything: the offers, or one
    /// run. What running it came to, when it ran one.
    pub(super) fn answer_palette(&mut self) -> Option<Act> {
        if !self.opts.server {
            return None;
        }
        let mut act = None;
        while let Some(wanted) = host().wanted() {
            match wanted {
                Wanted::Palette => host().offer(self.offered()),
                Wanted::Run { words } => {
                    let ran = self.run_offered(&words);
                    act = match (act, ran) {
                        (_, Act::Quit) | (Some(Act::Quit), _) => Some(Act::Quit),
                        _ => Some(Act::Redraw),
                    };
                }
            }
        }
        act
    }

    /// What M-p lists for the diff where it is now.
    pub(super) fn offered(&mut self) -> Vec<Offered> {
        self.offers()
            .into_iter()
            .map(|(words, key, tag, _)| Offered {
                words,
                key,
                tag: tag.to_string(),
            })
            .collect()
    }

    /// The offer with these words run as its key or its menu entry would;
    /// one no longer offered says so.
    pub(super) fn run_offered(&mut self, words: &str) -> Act {
        if let Some(h) = &mut self.history {
            let act = h.app.run_offered(words);
            return self.after_history(act);
        }
        let runs = self
            .offers()
            .into_iter()
            .find(|(w, ..)| w == words)
            .map(|(.., runs)| runs);
        // Back to the diff's own keys from wherever typing is (Vim's search
        // line, the path filter, a pair begun), as the palette's other
        // commands press C-\ C-n first.
        self.key(KeyEvent::new(KeyCode::Char('\\'), KeyModifiers::CONTROL));
        self.settings = None;
        match runs {
            Some(Runs::Choice(choice)) => self.take_choice(Some(choice)),
            Some(Runs::Key(does)) => match key_of(does, self.keys_at()) {
                Some(bind) => self.key(bind.event()),
                None => Act::Same,
            },
            None => {
                self.say("That isn't in the diff where it is now.");
                Act::Redraw
            }
        }
    }

    /// Each offer: its words, its key, its tag and what it runs.
    fn offers(&mut self) -> Vec<(String, String, &'static str, Runs)> {
        if let Some(h) = &mut self.history {
            return h.app.offers();
        }
        let here = self.keys_at();
        let row_keys = |id: &str| {
            actions::by_id(id)
                .filter(|row| row.works.contains(&here) || id == "views")
                .map(|row| (row.keys.to_string(), tag(row.group)))
        };
        let menu = self.menu_choices();
        let mut offers: Vec<(String, String, &'static str, Runs)> = menu
            .iter()
            .map(|(choice, words)| {
                let row = match choice {
                    Choice::Mode(_) => row_keys("views"),
                    Choice::Definition => row_keys("definition"),
                    Choice::Uses => row_keys("uses"),
                    Choice::GoTest => row_keys("file-test").or_else(|| row_keys("chapter-test")),
                    Choice::Keys(i) => match BUTTONS.get(*i).map(|(_, press)| *press) {
                        Some(Press::Widen) => row_keys("widen"),
                        Some(Press::Refresh) => row_keys("refresh"),
                        Some(Press::Close) => row_keys("close"),
                        _ => None,
                    },
                    Choice::CopyPath | Choice::CopyLink | Choice::CopyStory => {
                        Some((String::new(), "copy"))
                    }
                    _ => None,
                };
                let (key, tag) = row.unwrap_or((String::new(), "menu"));
                // The menu's "Story" and "Diff", named as views among the
                // workspace's commands.
                let words = match choice {
                    Choice::Mode(_) => format!("The {words} view"),
                    _ => words.clone(),
                };
                (words, key, tag, Runs::Choice(*choice))
            })
            .collect();
        let in_menu = |does: Do| {
            menu.iter().any(|(choice, _)| match (choice, does) {
                (Choice::Mode(_), Do::ViewBefore | Do::ViewAfter) => true,
                (Choice::Definition, Do::Definition) => true,
                (Choice::Keys(i), _) => BUTTONS.get(*i).is_some_and(|(_, press)| {
                    matches!(
                        (press, does),
                        (Press::Refresh, Do::Refresh) | (Press::Close, Do::Close)
                    )
                }),
                _ => false,
            })
        };
        for row in ACTIONS.iter().filter(|row| row.works.contains(&here)) {
            for (bind, does) in row.binds {
                let left_out = matches!(does, Do::Back | Do::Forward | Do::Menu)
                    || (matches!(does, Do::ViewBefore | Do::ViewAfter) && !self.has_story_view())
                    || in_menu(*does)
                    || offers.iter().any(|(.., runs)| *runs == Runs::Key(*does));
                if !left_out {
                    offers.push((
                        does.words().to_string(),
                        bind.shown(),
                        tag(row.group),
                        Runs::Key(*does),
                    ));
                }
            }
        }
        offers
    }
}

/// The first key of the table that does `does` where `here` has the keys.
fn key_of(does: Do, here: actions::Where) -> Option<actions::Bind> {
    ACTIONS
        .iter()
        .filter(|row| row.works.contains(&here))
        .flat_map(|row| row.binds.iter())
        .find(|(_, d)| *d == does)
        .map(|(bind, _)| *bind)
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    fn words(app: &mut App) -> Vec<String> {
        app.offered().into_iter().map(|o| o.words).collect()
    }

    #[test]
    fn the_list_offers_its_menu_and_the_table_s_keys_that_act_there() {
        let mut app = app();
        let offered = app.offered();
        let named = |w: &str| offered.iter().find(|o| o.words == w).cloned();
        let copy = named("Copy the story as Markdown").expect("the story's copy");
        assert_eq!(copy.key, "", "a copy is the menu's, with no key");
        assert_eq!(named("Every key of the diff").unwrap().key, "?");
        assert_eq!(named("The chapter after").unwrap().key, "]");
        assert!(named("Close").is_some(), "the menu's Close, not q's twice");
        assert!(named("Close the diff").is_none());
        assert!(named("Back to before the jump").is_none(), "no moves");
        assert!(named("The diff's menu").is_none());
        assert!(
            named("Go to its definition").is_none(),
            "a side's, not the list's"
        );
    }

    #[test]
    fn every_key_of_the_table_that_acts_is_offered_where_it_works() {
        let mut app = app();
        let offered = words(&mut app);
        for row in ACTIONS.iter().filter(|r| r.works.contains(&app.keys_at())) {
            for (_, does) in row.binds {
                let moves = matches!(
                    does,
                    Do::Back | Do::Forward | Do::Menu | Do::ViewBefore | Do::ViewAfter
                );
                let in_menu = matches!(does, Do::Refresh | Do::Close);
                if !moves && !in_menu {
                    assert!(offered.iter().any(|w| w == does.words()), "{does:?}");
                }
            }
        }
    }

    #[test]
    fn with_a_story_its_views_are_offered_with_the_keys_that_step_them() {
        let mut app = super::super::tests::story_app();
        app.choose_mode(super::super::Mode::Diff);
        let offered = app.offered();
        let story = offered
            .iter()
            .find(|o| o.words == "The Story view")
            .unwrap();
        assert_eq!(story.key, "{ }");
        assert!(offered.iter().any(|o| o.words == "The Diff view"));
        assert!(!offered.iter().any(|o| o.words == "The view after"), "once");
        app.run_offered("The Story view");
        assert!(app.on_story(), "shown as its key shows it");
    }

    #[test]
    fn a_pick_runs_as_its_key_or_menu_entry_would() {
        let mut app = app();
        assert_eq!(app.run_offered("Every key of the diff"), Act::Redraw);
        assert!(app.menu.is_some(), "the box of every key is up");
        assert_eq!(app.run_offered("Close"), Act::Quit);
        app.run_offered("Nothing of the diff's");
        assert!(app.menu.is_none());
    }

    #[test]
    fn a_pick_made_while_typing_in_the_filter_runs_rather_than_being_typed() {
        let mut app = app();
        super::super::tests::press(&mut app, "/");
        assert!(app.filtering);
        app.run_offered("Every key of the diff");
        assert!(!app.filtering, "the filter left");
        assert!(app.menu.is_some(), "the box of every key is up");
    }
}
